//! Message text formatting for the feed (FEATURES_PLAN 2.9 and 2.3): `**жирный**`,
//! `__курсив__`, `~~зачёркнутый~~`, `` `код` ``, ```` ```блок``` ````, `||спойлер||`,
//! highlighted `@упоминания` and clickable links. The text is stored as typed (older
//! clients show the source); this module turns it into the markup of Slint's
//! `StyledText` (a CommonMark subset with `<font color>`), escaping everything else so
//! nothing the author typed can become markup by accident.
//!
//! Only messages that contain something to format go through here ([`needs_markup`]);
//! the rest keep the plain `Text` element (cheaper on a long feed).

/// The link a spoiler carries in the markup: a click reveals the message's spoilers.
pub const SPOILER_LINK: &str = "tp-spoiler:reveal";

/// Colours of the highlights (hex `#rrggbb`, from the theme).
#[derive(Clone, Copy, Debug)]
pub struct Colors<'a> {
    pub mention: &'a str,
    pub mention_me: &'a str,
}

/// Whether `text` has anything this module would draw differently from plain text.
pub fn needs_markup(text: &str) -> bool {
    text.contains("**")
        || text.contains("__")
        || text.contains("~~")
        || text.contains('`')
        || text.contains("||")
        || text.contains('@')
        || text.contains("http://")
        || text.contains("https://")
}

/// Pairs of delimiters, longest first.
const PAIRS: [(&str, Style); 5] = [
    ("```", Style::Block),
    ("**", Style::Bold),
    ("__", Style::Italic),
    ("~~", Style::Strike),
    ("||", Style::Spoiler),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style {
    Block,
    Bold,
    Italic,
    Strike,
    Spoiler,
}

/// The `StyledText` markup of `text`. `me` is this user's username (their mentions are
/// bold), `revealed` shows spoilers instead of hiding them behind a clickable bar.
pub fn markup(text: &str, me: &str, revealed: bool, colors: Colors<'_>) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    render(text, me, revealed, colors, &mut out);
    out
}

fn render(text: &str, me: &str, revealed: bool, colors: Colors<'_>, out: &mut String) {
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut line_start = true;
    while i < text.len() {
        let rest = &text[i..];
        // Inline code: no formatting inside.
        if let Some((style, d)) = PAIRS
            .iter()
            .find(|(d, _)| rest.starts_with(*d))
            .map(|(d, s)| (*s, *d))
            && let Some(end) = rest[d.len()..].find(d)
            && end > 0
        {
            let inner = &rest[d.len()..d.len() + end];
            if !inner.trim().is_empty() {
                styled(style, inner, me, revealed, colors, out);
                i += d.len() * 2 + end;
                line_start = false;
                continue;
            }
        }
        if rest.starts_with('`')
            && let Some(end) = rest[1..].find(['`', '\n'])
            && end > 0
            && rest.as_bytes()[1 + end] == b'`'
        {
            code(&rest[1..1 + end], out);
            i += end + 2;
            line_start = false;
            continue;
        }
        if rest.starts_with("http://") || rest.starts_with("https://") {
            let end = rest
                .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`'))
                .unwrap_or(rest.len());
            // A trailing full stop or comma belongs to the sentence, not the link.
            let url = rest[..end].trim_end_matches(['.', ',', '!', '?', ')', ';', ':']);
            if url.len() > "https://".len() {
                out.push('[');
                escape(url, out, false);
                out.push_str("](<");
                out.push_str(url);
                out.push_str(">)");
                i += url.len();
                line_start = false;
                continue;
            }
        }
        if rest.starts_with('@') && (i == 0 || !is_word(bytes[i - 1])) {
            let name: String = rest[1..]
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if !name.is_empty() {
                let mine = name.eq_ignore_ascii_case(me)
                    || ["все", "всем", "all", "everyone"].contains(&name.to_lowercase().as_str());
                if mine {
                    out.push_str("**");
                }
                out.push_str("<font color=\"");
                out.push_str(if mine {
                    colors.mention_me
                } else {
                    colors.mention
                });
                out.push_str("\">@");
                escape(&name, out, false);
                out.push_str("</font>");
                if mine {
                    out.push_str("**");
                }
                i += 1 + name.len();
                line_start = false;
                continue;
            }
        }
        let c = rest.chars().next().unwrap_or(' ');
        if c == '\n' {
            out.push('\n');
            line_start = true;
        } else if line_start && (c == ' ' || c == '\t') {
            // Leading blanks would start an indented code block: keep them as hard spaces.
            out.push('\u{a0}');
        } else {
            let mut buf = [0u8; 4];
            escape(c.encode_utf8(&mut buf), out, false);
            line_start = false;
        }
        i += c.len_utf8();
    }
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

fn styled(
    style: Style,
    inner: &str,
    me: &str,
    revealed: bool,
    colors: Colors<'_>,
    out: &mut String,
) {
    match style {
        Style::Block => {
            for (n, line) in inner.trim_matches('\n').lines().enumerate() {
                if n > 0 {
                    out.push('\n');
                }
                if !line.is_empty() {
                    code(line, out);
                }
            }
        }
        Style::Spoiler if !revealed => {
            let n = inner.chars().count().clamp(3, 16);
            out.push('[');
            out.extend(std::iter::repeat_n('▒', n));
            out.push_str("](");
            out.push_str(SPOILER_LINK);
            out.push(')');
        }
        Style::Spoiler => render(inner, me, revealed, colors, out),
        _ => {
            // Blanks at the edges stay outside the marks (CommonMark would not open them).
            let lead = inner.len() - inner.trim_start().len();
            let trail = inner.len() - inner.trim_end().len();
            let core = &inner[lead..inner.len() - trail];
            let mark = match style {
                Style::Bold => "**",
                Style::Italic => "*",
                _ => "~~",
            };
            out.extend(std::iter::repeat_n(' ', lead));
            out.push_str(mark);
            render(core, me, revealed, colors, out);
            out.push_str(mark);
            out.extend(std::iter::repeat_n(' ', trail));
        }
    }
}

/// An inline code span: a fence of backticks longer than any run inside.
fn code(text: &str, out: &mut String) {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest + 1);
    let pad = text.starts_with('`') || text.ends_with('`');
    out.push_str(&fence);
    if pad {
        out.push(' ');
    }
    out.push_str(text);
    if pad {
        out.push(' ');
    }
    out.push_str(&fence);
}

/// Backslash-escapes ASCII punctuation (CommonMark) so typed text stays text.
fn escape(text: &str, out: &mut String, _in_link: bool) {
    for c in text.chars() {
        if c.is_ascii_punctuation() {
            out.push('\\');
        }
        out.push(c);
    }
}

/// The text without the formatting marks (notifications, previews, copy as plain text).
pub fn plain(text: &str) -> String {
    let mut out = text.to_owned();
    for d in ["```", "**", "__", "~~", "||"] {
        out = out.replace(d, "");
    }
    out
}

/// The `@word` being typed right before `cursor` (a byte offset in `text`): its start
/// offset and the word without `@`. `None` when the cursor is not in a mention.
pub fn mention_at(text: &str, cursor: usize) -> Option<(usize, String)> {
    let cursor = cursor.min(text.len());
    if !text.is_char_boundary(cursor) {
        return None;
    }
    let before = &text[..cursor];
    let start = before.rfind('@')?;
    let word = &before[start + 1..];
    if word.chars().any(|c| !(c.is_alphanumeric() || c == '_')) || word.chars().count() > 32 {
        return None;
    }
    if start > 0 && is_word(before.as_bytes()[start - 1]) {
        return None;
    }
    Some((start, word.to_owned()))
}

/// Wraps the selection `[a, b)` (byte offsets, any order) in `mark` (Ctrl+B / Ctrl+I);
/// without a selection the marks go around nothing at the cursor. Returns the new text
/// and the new cursor position (after the closing mark, or between empty marks).
pub fn wrap_selection(text: &str, a: usize, b: usize, mark: &str) -> (String, usize) {
    let (mut s, mut e) = (a.min(b).min(text.len()), a.max(b).min(text.len()));
    while !text.is_char_boundary(s) {
        s -= 1;
    }
    while !text.is_char_boundary(e) {
        e += 1;
    }
    let out = format!("{}{mark}{}{mark}{}", &text[..s], &text[s..e], &text[e..]);
    let cursor = if s == e {
        s + mark.len()
    } else {
        e + mark.len() * 2
    };
    (out, cursor)
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: Colors<'static> = Colors {
        mention: "#6fb3e0",
        mention_me: "#f2ac5c",
    };

    fn parses(markup: &str) {
        slint::StyledText::from_markdown(markup)
            .unwrap_or_else(|e| panic!("markup {markup:?} does not parse: {e}"));
    }

    #[test]
    fn formatting_marks_become_markup_and_the_rest_is_escaped() {
        let m = markup("**ж** __к__ ~~з~~ `a*b` 1. #x <b>", "me", false, C);
        assert_eq!(m, "**ж** *к* ~~з~~ `a*b` 1\\. \\#x \\<b\\>");
        parses(&m);
        // Unpaired marks stay text.
        let m = markup("2 ** 3 and a__b", "me", false, C);
        assert!(m.contains("\\*\\*"));
        parses(&m);
    }

    #[test]
    fn spoilers_hide_until_revealed_and_code_blocks_keep_lines() {
        let hidden = markup("да ||секрет|| нет", "me", false, C);
        assert!(hidden.contains(SPOILER_LINK) && !hidden.contains("секрет"));
        parses(&hidden);
        let shown = markup("да ||секрет|| нет", "me", true, C);
        assert!(shown.contains("секрет"));
        let block = markup("```\nfn a() {}\n  b`c\n```", "me", false, C);
        assert_eq!(block, "`fn a() {}`\n``  b`c``");
        parses(&block);
    }

    #[test]
    fn mentions_and_links_are_highlighted() {
        let m = markup(
            "@bob, @Me и @все: https://example.com/a_(b). ok",
            "me",
            false,
            C,
        );
        assert!(m.contains("<font color=\"#6fb3e0\">@bob</font>"));
        assert!(m.contains("**<font color=\"#f2ac5c\">@Me</font>**"));
        assert!(m.contains("**<font color=\"#f2ac5c\">@все</font>**"));
        assert!(m.contains("](<https://example.com/a_(b>)"));
        parses(&m);
        // An address is not a mention.
        assert!(!markup("a@b.c", "b", false, C).contains("font"));
        // Leading blanks never make a code block.
        parses(&markup(
            "    four spaces\n\n- dash\n> quote",
            "me",
            false,
            C,
        ));
    }

    #[test]
    fn mention_at_the_cursor_and_selection_wrapping() {
        assert_eq!(mention_at("привет @бо", 18), Some((13, "бо".into())));
        assert_eq!(mention_at("@", 1), Some((0, String::new())));
        assert_eq!(mention_at("a@b", 3), None);
        assert_eq!(mention_at("@bob ok", 7), None);
        assert_eq!(wrap_selection("abc", 1, 2, "**"), ("a**b**c".into(), 6));
        assert_eq!(wrap_selection("abc", 3, 3, "__"), ("abc____".into(), 5));
        assert_eq!(plain("**a** ||b||"), "a b");
        assert!(needs_markup("x @y") && !needs_markup("просто текст"));
    }
}
