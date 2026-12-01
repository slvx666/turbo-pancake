//! Chat history export from the local cache (FEATURES_PLAN 6.4): a plain text file or a
//! self-contained HTML page (no scripts, no remote resources, every value escaped).

/// One message of the export, already prepared by the caller.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// "26.11.2026 16:44".
    pub when: String,
    pub author: String,
    pub text: String,
    /// File names of the message's attachments.
    pub files: Vec<String>,
    /// A centred service line (calls, group events).
    pub service: bool,
}

pub fn to_txt(title: &str, exported: &str, lines: &[Line]) -> String {
    let mut out = format!("{title}\nЭкспорт истории turbo-pancake · {exported}\n\n");
    for l in lines {
        if l.service {
            out.push_str(&format!("[{}] — {} —\n", l.when, l.text));
            continue;
        }
        out.push_str(&format!("[{}] {}:", l.when, l.author));
        if l.text.contains('\n') {
            out.push('\n');
            for t in l.text.lines() {
                out.push_str("    ");
                out.push_str(t);
                out.push('\n');
            }
        } else if !l.text.is_empty() {
            out.push(' ');
            out.push_str(&l.text);
            out.push('\n');
        } else {
            out.push('\n');
        }
        for f in &l.files {
            out.push_str(&format!("    📎 {f}\n"));
        }
    }
    out
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

pub fn to_html(title: &str, exported: &str, lines: &[Line]) -> String {
    let mut out = String::from(
        "<!doctype html>\n<html lang=\"ru\"><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'\">",
    );
    out.push_str(&format!("<title>{}</title>", esc(title)));
    out.push_str(
        "<style>body{font:14px/1.45 'Segoe UI',system-ui,sans-serif;background:#111214;color:#d7dbe0;\
         max-width:760px;margin:0 auto;padding:24px}h1{font-size:20px;color:#f2f4f7;margin:0}\
         .sub{color:#a3a9b2;font-size:12px;margin:2px 0 20px}.m{margin:6px 0;padding:6px 10px;\
         background:#1e2125;border-radius:10px}.a{font-weight:700;color:#f2ac5c}.t{color:#777f8a;\
         font-size:11px;margin-left:6px}.b{white-space:pre-wrap;word-wrap:break-word}.f{color:#a3a9b2;\
         font-size:12px}.s{text-align:center;color:#a3a9b2;font-size:12px;margin:10px 0}</style></head><body>",
    );
    out.push_str(&format!(
        "<h1>{}</h1><div class=\"sub\">Экспорт истории turbo-pancake · {}</div>",
        esc(title),
        esc(exported)
    ));
    for l in lines {
        if l.service {
            out.push_str(&format!(
                "<div class=\"s\">{} · {}</div>",
                esc(&l.text),
                esc(&l.when)
            ));
            continue;
        }
        out.push_str(&format!(
            "<div class=\"m\"><span class=\"a\">{}</span><span class=\"t\">{}</span>",
            esc(&l.author),
            esc(&l.when)
        ));
        if !l.text.is_empty() {
            out.push_str(&format!("<div class=\"b\">{}</div>", esc(&l.text)));
        }
        for f in &l.files {
            out.push_str(&format!("<div class=\"f\">📎 {}</div>", esc(f)));
        }
        out.push_str("</div>");
    }
    out.push_str("</body></html>\n");
    out
}

/// A file name for the export from the chat title (no characters Windows refuses).
pub fn file_name(title: &str, html: bool) -> String {
    let clean: String = title
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .take(60)
        .collect();
    let clean = clean.trim().trim_end_matches('.');
    let base = if clean.is_empty() { "chat" } else { clean };
    format!("{base} — история.{}", if html { "html" } else { "txt" })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines() -> Vec<Line> {
        vec![
            Line {
                when: "01.11.2026 10:00".into(),
                author: "Вера <b>".into(),
                text: "привет\n<script>alert(1)</script>".into(),
                files: vec!["план.pdf".into()],
                service: false,
            },
            Line {
                when: "01.11.2026 10:05".into(),
                author: String::new(),
                text: "Вера добавила Глеба".into(),
                files: Vec::new(),
                service: true,
            },
        ]
    }

    #[test]
    fn text_export_keeps_every_line() {
        let t = to_txt("Команда", "30.11.2026", &lines());
        assert!(t.starts_with("Команда\n"));
        assert!(t.contains("[01.11.2026 10:00] Вера <b>:\n    привет\n    <script>"));
        assert!(t.contains("📎 план.pdf"));
        assert!(t.contains("— Вера добавила Глеба —"));
    }

    #[test]
    fn html_export_escapes_everything_and_loads_nothing() {
        let h = to_html("A & B", "30.11.2026", &lines());
        assert!(!h.contains("<script>"));
        assert!(h.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(h.contains("Вера &lt;b&gt;"));
        assert!(h.contains("<title>A &amp; B</title>"));
        assert!(h.contains("default-src 'none'"));
        assert!(!h.contains("http://") && !h.contains("https://"));
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(file_name("a/b:c?", true), "a_b_c_ — история.html");
        assert_eq!(file_name("  ", false), "chat — история.txt");
    }
}
