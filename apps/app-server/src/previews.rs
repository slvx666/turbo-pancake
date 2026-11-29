//! Link previews fetched by the server (2.x phase 4, FEATURES_PLAN 4.7).
//!
//! The server reads a page so that clients never contact third-party sites by
//! themselves. Guards against abuse of the server as a proxy (SSRF):
//! * only `http` / `https` URLs without user info, on ports 80 / 443;
//! * every address the host name resolves to must be public (no loopback, private,
//!   link-local, CGNAT, multicast, documentation, NAT64 / 6to4 / Teredo ranges, …); the
//!   connection is pinned to the checked address, so DNS cannot change it in between;
//! * at most 3 redirects, each checked the same way; no proxies;
//! * 3 s for everything, at most 1 MiB read, only `text/html`;
//! * answers (and failures) are cached; fetches are rate limited per user and at most 4
//!   run at once; the administrator can switch the feature off (`--no-link-previews`).

use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use axum::extract::{Query, State};
use reqwest::Url;
use turbo_pancake_protocol::{self as proto, v1};

use crate::AppState;
use crate::api::{ApiError, ApiResult, AuthUser, Code, Db, Proto};

const TIMEOUT: Duration = Duration::from_secs(3);
const MAX_BYTES: usize = 1024 * 1024;
const MAX_REDIRECTS: usize = 3;
/// Cached answers are reused this long (failures for an hour).
const FRESH_HOURS: i64 = 24;
const FAILED_HOURS: i64 = 1;

static FETCHES: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

/// An address a preview may be fetched from: global unicast only.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            !(v4.is_unspecified()
                || v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                || a == 0
                || (a == 100 && (64..128).contains(&b)) // CGNAT 100.64/10
                || (a == 192 && b == 0 && c == 0) // IETF protocol assignments
                || (a == 198 && (18..20).contains(&b)) // benchmarking 198.18/15
                || a >= 240) // reserved
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public(IpAddr::V4(v4));
            }
            let s = v6.segments();
            let global_unicast = (s[0] & 0xe000) == 0x2000; // 2000::/3
            global_unicast
                && !(s[0] == 0x2001 && s[1] == 0x0db8) // documentation
                && !(s[0] == 0x2001 && s[1] == 0) // Teredo
                && s[0] != 0x2002 // 6to4 (embeds any IPv4 address)
                && !(s[0] == 0x0064 && s[1] == 0xff9b) // NAT64 (not in 2000::/3 anyway)
        }
    }
}

/// The URL to preview, normalised (no fragment), or why it is refused.
pub fn checked_url(raw: &str) -> Result<Url, &'static str> {
    if raw.is_empty() || raw.len() > proto::MAX_LINK_URL_LEN {
        return Err("url must be 1..=2048 bytes");
    }
    let mut url = Url::parse(raw).map_err(|_| "malformed url")?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("only http and https links are previewed");
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("links with user names are not previewed");
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err("the link has no host");
    }
    url.set_fragment(None);
    Ok(url)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub title: String,
    pub description: String,
    pub site_name: String,
}

/// Fetches and parses a page under the rules above. `allow_private` lets tests use a
/// server on loopback (never set from the command line).
pub async fn fetch(url: Url, allow_private: bool) -> Option<Page> {
    let deadline = Instant::now() + TIMEOUT;
    tokio::time::timeout(TIMEOUT, fetch_inner(url, allow_private, deadline))
        .await
        .ok()
        .flatten()
}

async fn fetch_inner(mut url: Url, allow_private: bool, deadline: Instant) -> Option<Page> {
    for _ in 0..=MAX_REDIRECTS {
        let host = url.host_str()?.trim_matches(['[', ']']).to_owned();
        let port = url.port_or_known_default()?;
        if !allow_private && !matches!(port, 80 | 443) {
            return None;
        }
        let addrs: Vec<SocketAddr> = match host.parse::<IpAddr>() {
            Ok(ip) => vec![SocketAddr::new(ip, port)],
            Err(_) => tokio::net::lookup_host((host.as_str(), port))
                .await
                .ok()?
                .collect(),
        };
        // Every address must be acceptable: a name that also points inside is refused.
        if addrs.is_empty() || (!allow_private && !addrs.iter().all(|a| is_public(a.ip()))) {
            return None;
        }
        let remaining = deadline.checked_duration_since(Instant::now())?;
        let mut builder = reqwest::Client::builder()
            .use_preconfigured_tls((*turbo_pancake_tls::client_config(None).ok()?).clone())
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .timeout(remaining)
            .user_agent("turbo-pancake link preview");
        if host.parse::<IpAddr>().is_err() {
            builder = builder.resolve(&host, addrs[0]);
        }
        let client = builder.build().ok()?;
        let mut resp = client
            .get(url.clone())
            .header("accept", "text/html,application/xhtml+xml")
            .send()
            .await
            .ok()?;
        if resp.status().is_redirection() {
            let next = resp.headers().get("location")?.to_str().ok()?;
            url = checked_url(url.join(next).ok()?.as_str()).ok()?;
            continue;
        }
        if !resp.status().is_success() {
            return None;
        }
        let html_type = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|t| {
                let t = t.to_ascii_lowercase();
                t.starts_with("text/html") || t.starts_with("application/xhtml")
            });
        if !html_type {
            return None;
        }
        let mut body = Vec::new();
        while let Some(chunk) = resp.chunk().await.ok()? {
            let room = MAX_BYTES - body.len();
            body.extend_from_slice(&chunk[..chunk.len().min(room)]);
            if body.len() >= MAX_BYTES {
                break;
            }
        }
        let page = parse(&String::from_utf8_lossy(&body));
        return (!page.title.is_empty() || !page.description.is_empty()).then_some(page);
    }
    None
}

/// Decodes the HTML entities that matter in titles.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest[..rest.len().min(12)].find(';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let ch = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            n if n.starts_with("#x") || n.starts_with("#X") => u32::from_str_radix(&n[2..], 16)
                .ok()
                .and_then(char::from_u32),
            n if n.starts_with('#') => n[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// One line, no control characters, at most `max` characters.
fn clean(s: &str, max: usize) -> String {
    let text = unescape(s);
    let words: Vec<&str> = text.split_whitespace().collect();
    let line = words.join(" ");
    let mut out: String = line.chars().filter(|c| !c.is_control()).take(max).collect();
    if line.chars().count() > max {
        out.push('…');
    }
    out
}

/// `name="value"` pairs of one tag (attribute names lowercase).
fn attributes(tag: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let b = tag.as_bytes();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && !(b[i].is_ascii_alphabetic()) {
            i += 1;
        }
        let start = i;
        while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'-' || b[i] == b':') {
            i += 1;
        }
        let name = tag[start..i].to_ascii_lowercase();
        while i < b.len() && b[i] == b' ' {
            i += 1;
        }
        if i >= b.len() || b[i] != b'=' {
            continue;
        }
        i += 1;
        while i < b.len() && b[i] == b' ' {
            i += 1;
        }
        let value = if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
            let q = b[i];
            let s = i + 1;
            let e = tag[s..].find(q as char).map_or(tag.len(), |e| s + e);
            i = e + 1;
            &tag[s..e.min(tag.len())]
        } else {
            let s = i;
            while i < b.len() && !b[i].is_ascii_whitespace() {
                i += 1;
            }
            &tag[s..i]
        };
        out.push((name, value.to_owned()));
    }
    out
}

/// Title, description and site name from `<meta property="og:…">`, `<meta name=…>` and
/// `<title>`; Open Graph wins.
pub fn parse(html: &str) -> Page {
    let lower = html.to_ascii_lowercase();
    let (mut og_title, mut og_desc, mut site, mut desc) = (None, None, None, None);
    let mut from = 0;
    while let Some(i) = lower[from..].find("<meta") {
        let start = from + i;
        let Some(end) = lower[start..].find('>') else {
            break;
        };
        let tag = &html[start + 5..start + end];
        from = start + end;
        let attrs = attributes(tag);
        let key = attrs
            .iter()
            .find(|(n, _)| n == "property" || n == "name")
            .map(|(_, v)| v.to_ascii_lowercase());
        let content = attrs
            .iter()
            .find(|(n, _)| n == "content")
            .map(|(_, v)| v.clone());
        match (key.as_deref(), content) {
            (Some("og:title" | "twitter:title"), Some(c)) if og_title.is_none() => {
                og_title = Some(c)
            }
            (Some("og:description" | "twitter:description"), Some(c)) if og_desc.is_none() => {
                og_desc = Some(c)
            }
            (Some("og:site_name"), Some(c)) => site = Some(c),
            (Some("description"), Some(c)) => desc = Some(c),
            _ => {}
        }
    }
    let title = og_title.or_else(|| {
        let s = lower.find("<title")?;
        let open = s + lower[s..].find('>')? + 1;
        let close = open + lower[open..].find("</title")?;
        Some(html[open..close].to_owned())
    });
    Page {
        title: clean(title.as_deref().unwrap_or(""), 200),
        description: clean(og_desc.or(desc).as_deref().unwrap_or(""), 300),
        site_name: clean(site.as_deref().unwrap_or(""), 100),
    }
}

#[derive(serde::Deserialize)]
pub struct PreviewQuery {
    url: String,
}

/// `GET /v1/link-preview?url=…`.
pub async fn link_preview(
    State(state): State<AppState>,
    Db(pool): Db,
    me: AuthUser,
    Query(query): Query<PreviewQuery>,
) -> ApiResult<Proto<v1::LinkPreview>> {
    if !state.config.link_previews {
        return Err(ApiError::new(
            Code::Unavailable,
            "link previews are switched off on this server",
        ));
    }
    let url = checked_url(&query.url).map_err(ApiError::bad_request)?;
    let key = url.to_string();
    let cached: Option<(bool, String, String, String)> = sqlx::query_as(
        "SELECT ok, title, description, site_name FROM link_previews
          WHERE url = $1 AND fetched_at > now() - make_interval(hours =>
                CASE WHEN ok THEN $2 ELSE $3 END)",
    )
    .bind(&key)
    .bind(FRESH_HOURS as i32)
    .bind(FAILED_HOURS as i32)
    .fetch_optional(&pool)
    .await?;
    let page = match cached {
        Some((ok, title, description, site_name)) => ok.then_some(Page {
            title,
            description,
            site_name,
        }),
        None => {
            if !state.limiters.link_previews.check(&me.user_id) {
                return Err(ApiError::rate_limited());
            }
            let page = {
                let _permit = FETCHES.acquire().await.map_err(|_| ApiError::internal())?;
                fetch(url, state.config.link_preview_private).await
            };
            let p = page.clone().unwrap_or_default();
            sqlx::query(
                "INSERT INTO link_previews (url, ok, title, description, site_name)
                 VALUES ($1, $2, $3, $4, $5)
                 ON CONFLICT (url) DO UPDATE SET fetched_at = now(), ok = excluded.ok,
                     title = excluded.title, description = excluded.description,
                     site_name = excluded.site_name",
            )
            .bind(&key)
            .bind(page.is_some())
            .bind(&p.title)
            .bind(&p.description)
            .bind(&p.site_name)
            .execute(&pool)
            .await?;
            page
        }
    };
    let page = page.ok_or_else(ApiError::not_found)?;
    Ok(Proto(v1::LinkPreview {
        url: key,
        title: page.title,
        description: page.description,
        site_name: page.site_name,
    }))
}

/// Forgets old previews (hourly maintenance).
pub async fn prune(pool: &sqlx::PgPool) -> sqlx::Result<u64> {
    Ok(
        sqlx::query("DELETE FROM link_previews WHERE fetched_at < now() - interval '7 days'")
            .execute(pool)
            .await?
            .rows_affected(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_addresses_are_fetched() {
        for bad in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "224.0.0.1",
            "255.255.255.255",
            "198.18.0.1",
            "192.0.2.1",
            "::1",
            "::",
            "fe80::1",
            "fc00::1",
            "fd12::1",
            "ff02::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "2001:db8::1",
            "2002:7f00:1::1",
            "2001::1",
            "64:ff9b::7f00:1",
        ] {
            assert!(!is_public(bad.parse().unwrap()), "{bad}");
        }
        for good in [
            "1.1.1.1",
            "8.8.8.8",
            "93.184.216.34",
            "2606:4700::1111",
            "::ffff:8.8.8.8",
        ] {
            assert!(is_public(good.parse().unwrap()), "{good}");
        }
    }

    #[test]
    fn urls_are_checked() {
        assert!(checked_url("https://example.com/a?b=1#frag").is_ok());
        assert_eq!(
            checked_url("https://example.com/a#x").unwrap().as_str(),
            "https://example.com/a"
        );
        for bad in [
            "ftp://example.com/",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://user:pw@example.com/",
            "http://",
            "",
        ] {
            assert!(checked_url(bad).is_err(), "{bad}");
        }
        assert!(checked_url(&format!("https://e.com/{}", "a".repeat(2100))).is_err());
    }

    #[test]
    fn open_graph_then_title() {
        let html = r#"<html><head><title>Plain &amp; simple</title>
            <meta property="og:title" content="Видео &quot;котики&quot;">
            <meta name='description' content='Описание'>
            <meta property=og:site_name content=Example>
            </head></html>"#;
        let p = parse(html);
        assert_eq!(p.title, "Видео \"котики\"");
        assert_eq!(p.description, "Описание");
        assert_eq!(p.site_name, "Example");
        let p = parse("<title>\n  Only\ta  title &#x41;&#66; </title>");
        assert_eq!(p.title, "Only a title AB");
        assert_eq!(parse("<p>nothing</p>"), Page::default());
        assert!(
            parse(&format!("<title>{}</title>", "я".repeat(500)))
                .title
                .chars()
                .count()
                <= 201
        );
    }
}
