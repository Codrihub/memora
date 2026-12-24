//! Highlighted text in a note: `==text==`, in a colour with `=={blue}text==`, and with what it
//! means: `=={blue: why it matters}text==`. `underline` draws a line under the text instead, in
//! its own colour or another one: `=={underline red: due Friday}text==`. A highlight with a meaning gets a small number, and
//! the note ends with the list of them.

use super::*;

/// Colours by name; any other one is written as `#rrggbb` (or `#rgb`).
const COLORS: &[(&str, &str)] = &[
    ("yellow", "#facc15"),
    ("orange", "#fb923c"),
    ("red", "#f87171"),
    ("pink", "#f472b6"),
    ("purple", "#a78bfa"),
    ("blue", "#60a5fa"),
    ("cyan", "#22d3ee"),
    ("teal", "#2dd4bf"),
    ("green", "#4ade80"),
    ("lime", "#a3e635"),
    ("brown", "#b08968"),
    ("gray", "#94a3b8"),
    ("grey", "#94a3b8"),
];
const DEFAULT: &str = "#facc15";
/// The words of a highlight shown beside its meaning.
const EXCERPT: usize = 80;

fn re_highlight() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| Regex::new(r"==(?:\{([^{}\n]*)\})?([^\s=](?:=?[^=])*)==").unwrap())
}

/// The opening tag of a highlight that has a meaning, as [`open_tag`] writes it.
fn re_noted() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r##"<mark class="(hl(?: ul)?)" style="--hl:(#[0-9a-f]{6}|currentcolor)" data-note="([^"]*)">"##)
            .unwrap()
    })
}

/// A colour's name or hex code as `#rrggbb`.
fn color(name: &str) -> Option<String> {
    let n = name.trim().to_ascii_lowercase();
    if let Some((_, hex)) = COLORS.iter().find(|(k, _)| *k == n) {
        return Some((*hex).to_string());
    }
    let hex = n.strip_prefix('#')?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        3 => Some(format!(
            "#{}",
            hex.chars().flat_map(|c| [c, c]).collect::<String>()
        )),
        6 => Some(format!("#{hex}")),
        _ => None,
    }
}

/// The word in the braces that draws a line under the text instead of a background.
const UNDERLINE: &str = "underline";
/// An underline without a colour of its own has the text's.
const TEXT_COLOR: &str = "currentcolor";

/// How a highlight looks and what it means.
pub(super) struct Look {
    color: String,
    underline: bool,
    pub(super) note: String,
}

/// A colour, `underline`, or both in any order.
fn look(s: &str) -> Option<(String, bool)> {
    let mut hue = None;
    let mut underline = false;
    for w in s.split_whitespace() {
        if w.eq_ignore_ascii_case(UNDERLINE) {
            underline = true;
        } else {
            hue = Some(color(w).filter(|_| hue.is_none())?);
        }
    }
    let hue = match (hue, underline) {
        (Some(c), _) => c,
        (None, true) => TEXT_COLOR.into(),
        (None, false) => return None,
    };
    Some((hue, underline))
}

/// What stands in the braces: a look, a look and a meaning, or only a meaning.
fn spec(s: &str) -> Look {
    let s = s.trim();
    let of = |(color, underline): (String, bool), note: &str| Look {
        color,
        underline,
        note: note.trim().to_string(),
    };
    if let Some(l) = look(s) {
        return of(l, "");
    }
    let (head, rest) = s.split_once(':').unwrap_or((s, ""));
    match look(head) {
        Some(l) => of(l, rest),
        None => of((DEFAULT.into(), false), s.trim_start_matches(':')),
    }
}

/// `s` with every highlight replaced by `wrap(look, text)`. `==` inside a word or with spaces inside it (`a == b`) is text.
pub(super) fn replace(s: &str, mut wrap: impl FnMut(Look, &str) -> String) -> String {
    let mut out = String::with_capacity(s.len());
    let mut at = 0;
    for c in re_highlight().captures_iter(s) {
        let m = c.get(0).expect("whole match");
        let text = &c[2];
        let glued = s[at..m.start()]
            .chars()
            .next_back()
            .is_some_and(|p| p.is_alphanumeric() || p == '=');
        if glued || text.ends_with(char::is_whitespace) {
            continue;
        }
        out.push_str(&s[at..m.start()]);
        out.push_str(&wrap(spec(c.get(1).map_or("", |x| x.as_str())), text));
        at = m.end();
    }
    out.push_str(&s[at..]);
    out
}

/// `s` without the marks of its highlights, for titles and other plain lines.
pub fn without_highlights(s: &str) -> String {
    replace(s, |_, text| text.to_string())
}

/// The opening tag of a highlight; [`number`] turns `data-note` into its number.
pub(super) fn open_tag(l: &Look) -> String {
    let note = if l.note.is_empty() {
        String::new()
    } else {
        format!(r#" data-note="{}""#, attr(&l.note))
    };
    let class = if l.underline { "hl ul" } else { "hl" };
    format!(r#"<mark class="{class}" style="--hl:{}"{note}>"#, l.color)
}

/// Number the highlights that say what they mean and list them at the end. The same colour and
/// meaning keep one number, so a colour can be explained once for all its highlights.
pub(super) fn number(html: String, ctx: &RenderCtx) -> String {
    let re = re_noted();
    if !re.is_match(&html) {
        return html;
    }
    let mut out = String::with_capacity(html.len() + 256);
    // The class and style of a highlight, its meaning (as in the tag) and its first words.
    let mut list: Vec<(String, String, String)> = Vec::new();
    let mut at = 0;
    for c in re.captures_iter(&html) {
        let m = c.get(0).expect("whole match");
        let Some(len) = html[m.end()..].find("</mark>") else {
            break;
        };
        let (inner, note) = (&html[m.end()..m.end() + len], &c[3]);
        let looks = format!(r#"class="{}" style="--hl:{}""#, &c[1], &c[2]);
        let known = list.iter().position(|(k, n, _)| *k == looks && n == note);
        let n = known.unwrap_or_else(|| {
            list.push((looks.clone(), note.into(), excerpt(inner)));
            list.len() - 1
        }) + 1;
        out.push_str(&html[at..m.start()]);
        out.push_str(&format!(
            r#"<mark {looks} data-n="{n}" title="{note}">{inner}<sup data-n="{n}"></sup>"#
        ));
        at = m.end() + len;
    }
    out.push_str(&html[at..]);
    out.push_str("\n<section class=\"hl-notes\"><ol>");
    for (i, (looks, note, words)) in list.iter().enumerate() {
        let note = unesc(&note.replace("&quot;", "\"").replace("&#39;", "'"));
        out.push_str(&format!(
            r#"<li {looks} data-n="{}"><q>{words}</q><span>{}</span></li>"#,
            i + 1,
            inline_md(&note, ctx)
        ));
    }
    out.push_str("</ol></section>");
    out
}

/// The first words of some HTML, without its tags.
fn excerpt(html: &str) -> String {
    let mut text = String::new();
    let mut tag = false;
    for c in html.chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            c if !tag => text.push(c),
            _ => {}
        }
    }
    let text = unesc(&text);
    let mut cut: String = text.chars().take(EXCERPT).collect();
    if cut.len() < text.len() {
        cut = format!("{}…", cut.trim_end());
    }
    esc_text(&cut)
}

/// Patch op `highlight`: mark the first place `find` stands in `body` that is not marked yet,
/// or take its highlight away (`color` "none").
/// `hue` may be `underline`, with or without a colour.
pub(super) fn patch(body: &str, find: &str, hue: &str, note: &str) -> MResult<String> {
    if find.trim().is_empty() || find.contains('\n') || find.contains("==") {
        return err(
            "patch op `highlight`: `find` is text inside one line, without `==`; use one op per line",
        );
    }
    let marked: Vec<std::ops::Range<usize>> =
        re_highlight().find_iter(body).map(|m| m.range()).collect();
    if hue == "none" {
        for c in re_highlight().captures_iter(body) {
            if c[2].contains(find) {
                let m = c.get(0).expect("whole match");
                return Ok(format!(
                    "{}{}{}",
                    &body[..m.start()],
                    &c[2],
                    &body[m.end()..]
                ));
            }
        }
        return err(format!("patch op `highlight`: {find:?} is not highlighted"));
    }
    if !hue.is_empty() && look(hue).is_none() {
        let names: Vec<&str> = COLORS.iter().map(|c| c.0).collect();
        return err(format!(
            "patch op `highlight`: unknown color {hue:?}; use {}, a hex code such as #60a5fa, underline (alone or with a color), or none",
            names.join(", ")
        ));
    }
    if note.contains(['{', '}']) || note.chars().any(char::is_control) {
        return err("patch op `highlight`: `note` is one line without { or }");
    }
    let Some((at, _)) = body
        .match_indices(find)
        .find(|(i, _)| !marked.iter().any(|m| m.contains(i)))
    else {
        return err(if body.contains(find) {
            format!("patch op `highlight`: {find:?} is already highlighted")
        } else {
            format!("patch op `highlight`: `find` text not found: {find:?}")
        });
    };
    let braces = match (hue, note.trim()) {
        ("", "") => String::new(),
        (c, "") => format!("{{{c}}}"),
        ("", n) => format!("{{yellow: {n}}}"),
        (c, n) => format!("{{{c}: {n}}}"),
    };
    Ok(format!(
        "{}=={braces}{find}=={}",
        &body[..at],
        &body[at + find.len()..]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn html(text: &str) -> String {
        render_markdown(text, &|_| None).0
    }

    #[test]
    fn a_highlight_has_any_colour() {
        assert_eq!(
            html("a ==b **c**== d"),
            r#"<p>a <mark class="hl" style="--hl:#facc15">b <strong>c</strong></mark> d</p>"#
        );
        assert!(html("=={blue}x==").contains("--hl:#60a5fa"));
        assert!(html("=={#0Fa}x==").contains("--hl:#00ffaa"));
        assert!(html("==a==== =={red}b==").contains("--hl:#f87171"));
        for (spec, hue) in [
            ("underline", "currentcolor"),
            ("underline red", "#f87171"),
            ("#0fa underline", "#00ffaa"),
        ] {
            let want = format!(r#"<mark class="hl ul" style="--hl:{hue}">x</mark>"#);
            assert!(html(&format!("=={{{spec}}}x==")).contains(&want), "{spec}");
        }
        for plain in ["a == b == c", "x==1==2", "== a==", "`==a==`", r"\==a=="] {
            assert!(!html(plain).contains("<mark"), "{plain}");
        }
    }

    #[test]
    fn meanings_are_numbered_and_listed_once() {
        let h = html("=={blue: from the report}one== two\n\n=={blue: from the report}three==\n\n=={red: check \"this\" https://e.com}four==");
        assert_eq!(h.matches(r#"data-n="1""#).count(), 5, "{h}");
        assert_eq!(h.matches("<li ").count(), 2);
        assert!(h.contains("<q>one</q><span>from the report</span>"), "{h}");
        assert!(h.contains("check \"this\" <a href="), "{h}");
        assert!(!h.contains("data-note"));
        let u = html("=={underline blue: due}a== =={blue: due}b==");
        assert!(
            u.contains(r#"<li class="hl ul" style="--hl:#60a5fa" data-n="1">"#),
            "{u}"
        );
        assert!(
            u.contains(r#"data-n="2""#),
            "a line and a background differ: {u}"
        );
        assert!(inline_tags("=={#60a5fa: ask #sales}x== #real") == ["real"]);
        let bad = html(r#"=={red: "><img src=x onerror=alert(1)>}x=="#);
        assert!(!bad.contains("<img"), "{bad}");
    }

    /// A note is text: whatever is written in a link, a highlight or its meaning, the page only
    /// ever gets the reader's own tags, and links only to the web.
    #[test]
    fn nothing_written_in_a_note_becomes_code() {
        let own = Regex::new(concat!(
            r#"^(?:<a href="https?://[^"<>]*" target="_blank" rel="noopener noreferrer">|"#,
            r##"<mark class="hl(?: ul)?" style="--hl:(?:#[0-9a-f]{6}|currentcolor)"(?: data-n="\d+" title="[^"<>]*")?>|"##,
            r#"<sup data-n="\d+">|<section class="hl-notes">|"#,
            r##"<li class="hl(?: ul)?" style="--hl:(?:#[0-9a-f]{6}|currentcolor)" data-n="\d+">|"##,
            r#"</?(?:p|li|ul|ol|q|span|strong|em|del|code|mark|a|sup|section)>)$"#
        ))
        .unwrap();
        let tag = Regex::new("<[^>]*>").unwrap();
        for bad in [
            "javascript:alert(1)",
            "<javascript:alert(1)>",
            "[x](javascript:alert(1))",
            "[x](data:text/html,<script>alert(1)</script>)",
            "[x](https://e.com/\"onclick=\"alert(1))",
            "https://e.com/\"><script>alert(1)</script>",
            "https://e.com/'onmouseover='alert(1)",
            "<https://e.com/\"onload=alert(1)>",
            "https://e.com/<img src=x onerror=alert(1)>",
            "https://e.com/&quot;onclick=&quot;alert(1)",
            "https://e.com/`\"onclick=\"`x",
            r#"https://e.com/\"onclick=\"alert(1)"#,
            "<script>alert(1)</script>",
            "=={blue: <script>alert(1)</script>}x==",
            "=={blue: \"onclick=\"alert(1)}x==",
            "=={blue: &quot; onclick=&quot;alert(1)}x==",
            "=={blue: [x](javascript:alert(1))}x==",
            "=={#fff\"onclick=\"alert(1)}x==",
            "=={#fff;background:url(https://e.com/x)}x==",
            "==<img src=x onerror=alert(1)>==",
            "=={underline \"onclick=\"alert(1)}x==",
            "=={underline red\"><script>: x}x==",
            "=={red: a}**https://e.com/\"onclick=\"x**==",
            "- =={red: \u{0}H0\u{0}}x== \u{0}H0\u{0}",
        ] {
            let h = html(bad);
            for t in tag.find_iter(&h) {
                assert!(
                    own.is_match(t.as_str()),
                    "{bad:?} gave {:?} in {h}",
                    t.as_str()
                );
            }
        }
    }

    #[test]
    fn plain_lines_drop_the_marks() {
        let s = without_highlights("Done. =={green: saved}Note== and ==this==, a == b");
        assert_eq!(s, "Done. Note and this, a == b");
    }

    #[test]
    fn the_patch_op_marks_and_unmarks_text() {
        let body = "Pay on Friday. Pay on Friday.\n";
        let one = patch(body, "on Friday", "blue", "agreed by phone").unwrap();
        assert_eq!(
            one,
            "Pay =={blue: agreed by phone}on Friday==. Pay on Friday.\n"
        );
        let two = patch(&one, "on Friday", "", "").unwrap();
        assert!(two.ends_with("Pay ==on Friday==.\n"), "{two}");
        assert!(patch(&two, "on Friday", "red", "").is_err());
        assert_eq!(patch(&one, "on Friday", "none", "").unwrap(), body);
        assert!(patch(body, "Monday", "blue", "").is_err());
        assert!(patch(body, "Pay", "blurple", "").is_err());
        assert_eq!(
            patch(body, "Pay", "underline red", "now").unwrap(),
            "=={underline red: now}Pay== on Friday. Pay on Friday.\n"
        );
    }
}
