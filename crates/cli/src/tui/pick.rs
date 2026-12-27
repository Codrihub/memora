//! Shared by the commands that work on notes: find one, read a long text, write one in the
//! owner's editor, and the small questions they all ask.

use super::approvals::{clean, text};
use super::link::Link;
use crate::Ctx;
use anyhow::{bail, Context, Result};
use console::{measure_text_width, style, truncate_str, Term};
use dialoguer::theme::ColorfulTheme;
use dialoguer::{Confirm, Input, Select};
use serde_json::{json, Value};
use std::io::Write;

/// Notes offered for one search.
const FOUND: usize = 30;

/// `s` as part of an address.
pub(super) fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// `Work/Launch_plan.md` as `Launch plan`, for a heading.
pub(super) fn title(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    clean(name.strip_suffix(".md").unwrap_or(name)).replace('_', " ")
}

/// Notes, and what else was asked for with `more` (`&docs=1`): sections of the
/// documentation, and words that were taken for others.
fn ask(
    link: &Link,
    words: &str,
    limit: usize,
    more: &str,
) -> Result<(Vec<Value>, Vec<Value>, Vec<Value>)> {
    let v = link.get(&format!("/api/search?q={}&limit={limit}{more}", enc(words)))?;
    let list = |k: &str| v[k].as_array().cloned().unwrap_or_default();
    Ok((list("hits"), list("docs"), list("corrected")))
}

/// Why a note was found, when it is more than its name or text.
fn why(h: &Value) -> String {
    let lane = clean(text(&h["place"], "lane"));
    match text(h, "matched") {
        "card" if !lane.is_empty() => format!("card in {lane}: "),
        "card" => "card: ".into(),
        "lane" => "lane: ".into(),
        "heading" => "heading: ".into(),
        _ => String::new(),
    }
}

/// The path of the note meant by `arg`: an exact path, or one picked from a search. Asks for
/// words when `arg` is empty; `None` when cancelled.
pub(super) fn note(link: &Link, theme: &ColorfulTheme, arg: &str) -> Result<Option<String>> {
    found(link, theme, &mut arg.trim().to_string())
}

/// [`note`], leaving in `words` what was searched for: empty when it named a note exactly.
pub(super) fn found(
    link: &Link,
    theme: &ColorfulTheme,
    words: &mut String,
) -> Result<Option<String>> {
    loop {
        if words.is_empty() {
            let asked = line(theme, "Which note? Words, #tag or a path (empty = back)")?;
            let Some(w) = asked else { return Ok(None) };
            *words = w;
        }
        if words.contains('/') || words.ends_with(".md") {
            for path in [words.clone(), format!("{words}.md")] {
                if link
                    .get(&format!("/api/note?path={}", enc(&path)))
                    .is_ok_and(|n| n["path"].is_string())
                {
                    words.clear();
                    return Ok(Some(path));
                }
            }
        }
        let (hits, docs, corrected) = ask(link, words, FOUND, "&docs=1")?;
        for c in &corrected {
            let [a, b] = [0, 1].map(|i| clean(c[i].as_str().unwrap_or("")));
            println!("  {}", style(format!("{a}: searched for {b}")).dim());
        }
        if hits.is_empty() && docs.is_empty() {
            println!("Nothing found for {}.", clean(words));
            words.clear();
            continue;
        }
        let mut items: Vec<String> = hits
            .iter()
            .map(|h| {
                let path = text(h, "path");
                let near = snippet(text(h, "snippet"));
                // Most notes begin with their title again.
                let near = near
                    .strip_prefix(&format!("# {}", title(path)))
                    .unwrap_or(&near);
                let about = format!("{}  {}{}", clean(path), why(h), near.trim());
                format!("{}  {}", title(path), style(about).dim())
            })
            .collect();
        let docs = &docs[..docs.len().min(3)];
        for d in docs {
            let about = format!("documentation, {}", clean(text(d, "page")));
            items.push(format!(
                "{}  {}",
                clean(text(d, "name")),
                style(about).dim()
            ));
        }
        items.push("Search again".into());
        items.push("Back".into());
        let mut prompt = format!("Notes for {}", clean(words));
        if hits.len() == FOUND {
            prompt += &format!(" (the best {FOUND})");
        }
        match menu(theme, &prompt, &items, 0)? {
            Some(i) if i < hits.len() => return Ok(Some(text(&hits[i], "path").to_string())),
            Some(i) if i < hits.len() + docs.len() => {
                let d = &docs[i - hits.len()];
                println!("\n{}", style(clean(text(d, "name"))).bold());
                println!("{}", clean(text(d, "text")));
                println!("  {}\n", style(clean(text(d, "link"))).dim());
            }
            Some(i) if i == hits.len() + docs.len() => words.clear(),
            _ => return Ok(None),
        }
    }
}

/// The text around a hit, on one line and without the marks the browser shows.
fn snippet(s: &str) -> String {
    let mut s = s.replace(['\n', '\r'], " ");
    for (from, to) in [
        ("<b>", ""),
        ("</b>", ""),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&#x27;", "'"),
        ("&amp;", "&"),
    ] {
        s = s.replace(from, to);
    }
    clean(&s).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Run a command that works on notes over a link to the server.
pub(super) fn with(ctx: &Ctx, what: &str, run: impl FnOnce(&Link) -> Result<()>) -> Result<()> {
    let link = Link::open(ctx, what)?;
    // Without a notes folder this says so before anything is asked.
    let res = link.get("/api/folders").and_then(|_| run(&link));
    link.close(ctx);
    res
}

/// Pick from a list; `None` with Esc. Each row is cut to one line of the terminal.
pub(super) fn menu(
    theme: &ColorfulTheme,
    prompt: &str,
    items: &[String],
    default: usize,
) -> Result<Option<usize>> {
    let room = (Term::stdout().size().1 as usize).max(24) - 4;
    let cut = |s: &str| truncate_str(s, room, "…").into_owned();
    let items: Vec<String> = items.iter().map(|s| cut(s)).collect();
    Ok(Select::with_theme(theme)
        .with_prompt(cut(prompt))
        .items(&items)
        .default(default)
        .max_length(15)
        .interact_opt()?)
}

/// Pick something to do. The last one is the way back: the default, and what Esc means.
pub(super) fn act<'a>(
    theme: &ColorfulTheme,
    prompt: &str,
    acts: &[(&'a str, String)],
) -> Result<&'a str> {
    let labels: Vec<String> = acts.iter().map(|a| a.1.clone()).collect();
    let last = acts.len() - 1;
    let i = menu(theme, prompt, &labels, last)?.unwrap_or(last);
    Ok(acts[i].0)
}

/// One line typed by the owner; `None` when left empty.
pub(super) fn line(theme: &ColorfulTheme, prompt: &str) -> Result<Option<String>> {
    let s: String = Input::with_theme(theme)
        .with_prompt(prompt)
        .allow_empty(true)
        .interact_text()?;
    Ok(Some(s.trim().to_string()).filter(|s| !s.is_empty()))
}

/// A question whose answer is No unless the owner says otherwise.
pub(super) fn yes(theme: &ColorfulTheme, question: &str) -> Result<bool> {
    let said = Confirm::with_theme(theme)
        .with_prompt(question)
        .default(false)
        .interact_opt()?
        == Some(true);
    if !said {
        println!("Nothing changed.");
    }
    Ok(said)
}

/// For what cannot be undone: the owner types `word`.
pub(super) fn typed(theme: &ColorfulTheme, word: &str) -> Result<bool> {
    let said = line(
        theme,
        &format!("Type {word} to go on (anything else = back)"),
    )?;
    let said = said.as_deref() == Some(word);
    if !said {
        println!("Nothing changed.");
    }
    Ok(said)
}

/// Say why something was not done, and stay where the owner is.
pub(super) fn tell(r: Result<()>) {
    if let Err(e) = r {
        println!(
            "{} {}",
            style("Not done:").yellow().bold(),
            clean(&format!("{e:#}"))
        );
    }
}

/// `1 note`, `3 notes`.
pub(super) fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// The folder a path is in; empty for the top level.
pub(super) fn dir_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(d, _)| d)
}

/// `Work/Plan` as the folder and the name of something new.
pub(super) fn split_name(s: &str) -> (Option<&str>, &str) {
    match s.rsplit_once('/') {
        Some((folder, name)) if !name.trim().is_empty() => (Some(folder), name.trim()),
        _ => (None, s),
    }
}

/// A folder as the owner reads it.
pub(super) fn place(folder: &str) -> String {
    if folder.is_empty() {
        "the top level".into()
    } else {
        clean(folder)
    }
}

/// How the server names the top level.
pub(super) fn or_root(folder: &str) -> &str {
    if folder.is_empty() {
        "Root"
    } else {
        folder
    }
}

/// Every folder of the vault.
pub(super) fn folders(link: &Link) -> Result<Vec<String>> {
    let v = link.get("/api/folders")?;
    let mut all: Vec<String> = v["folders"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    all.sort_by_key(|f| f.to_lowercase());
    Ok(all)
}

/// Choose a folder, or make one. Empty = the top level; `None` = back. `fits` leaves out the
/// places that make no sense.
pub(super) fn folder(
    link: &Link,
    theme: &ColorfulTheme,
    prompt: &str,
    fits: impl Fn(&str) -> bool,
) -> Result<Option<String>> {
    let mut all: Vec<String> = folders(link)?;
    all.insert(0, String::new());
    all.retain(|f| fits(f));
    let mut part = String::new();
    loop {
        let shown: Vec<&String> = all
            .iter()
            .filter(|f| f.to_lowercase().contains(&part))
            .collect();
        let mut items: Vec<String> = shown
            .iter()
            .map(|f| match f.as_str() {
                "" => "Top level".into(),
                f => clean(f),
            })
            .collect();
        items.push("A new folder".into());
        items.push("Find a folder by name".into());
        items.push("Back".into());
        let Some(i) = menu(theme, prompt, &items, 0)? else {
            return Ok(None);
        };
        if let Some(f) = shown.get(i) {
            return Ok(Some(f.to_string()));
        }
        match i - shown.len() {
            0 => {
                let asked = line(theme, "Its name, such as Work/Plans (empty = back)")?;
                let Some(name) = asked else { continue };
                match link.post("/api/folder", json!({ "name": name })) {
                    Ok(r) => return Ok(Some(text(&r, "path").to_string())),
                    Err(e) => tell(Err(e)),
                }
            }
            1 => {
                part = line(theme, "Part of its name (empty = all)")?
                    .unwrap_or_default()
                    .to_lowercase();
            }
            _ => return Ok(None),
        }
    }
}

/// How wide a text is written: the terminal, but not wider than reads well.
fn width() -> usize {
    (Term::stdout().size().1 as usize).clamp(24, 100) - 4
}

/// Break a line at its spaces; what follows a list mark or an indent stays in line with it.
fn fold(l: &str, width: usize) -> Vec<String> {
    if measure_text_width(l) <= width {
        return vec![l.to_string()];
    }
    let body = l.trim_start();
    let mark = ["- [ ] ", "- [x] ", "- ", "* ", "+ ", "> "]
        .iter()
        .find(|m| body.starts_with(**m))
        .map_or(0, |m| m.len());
    let indent = (l.len() - body.len() + mark).min(width / 2);
    let mut out = Vec::new();
    let mut cur = l[..l.len() - body.len()].to_string();
    let mut fresh = true;
    for word in body.split_whitespace() {
        if !fresh && measure_text_width(&cur) + 1 + measure_text_width(word) > width {
            out.push(std::mem::replace(&mut cur, " ".repeat(indent)));
            fresh = true;
        }
        if !fresh {
            cur.push(' ');
        }
        cur.push_str(word);
        fresh = false;
    }
    out.push(cur);
    out
}

/// The text of a note as lines to print: without its frontmatter, headings bold, long lines
/// broken at their spaces and code as it is.
pub(super) fn markdown(content: &str) -> Vec<String> {
    let mut lines: Vec<&str> = content.lines().collect();
    if lines.first().is_some_and(|l| l.trim_end() == "---") {
        if let Some(end) = lines.iter().skip(1).position(|l| l.trim_end() == "---") {
            lines.drain(..end + 2);
        }
    }
    let width = width();
    let mut code = false;
    let mut out = Vec::new();
    for l in lines
        .iter()
        .map(|l| clean(l))
        .skip_while(|l| l.trim().is_empty())
    {
        let fence = l.trim_start().starts_with("```") || l.trim_start().starts_with("~~~");
        if code || fence {
            code ^= fence;
            out.push(format!("  {}", style(l).dim()));
        } else if l.starts_with('#') && l.trim_start_matches('#').starts_with(' ') {
            out.extend(
                fold(&l, width)
                    .iter()
                    .map(|l| format!("  {}", style(l).bold())),
            );
        } else {
            out.extend(fold(&l, width).iter().map(|l| format!("  {l}")));
        }
    }
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    out
}

/// Print a text a screen at a time. Lines are already safe to print.
pub(super) fn page(theme: &ColorfulTheme, lines: &[String]) -> Result<()> {
    let room = (Term::stdout().size().0 as usize).max(12) - 4;
    for (i, part) in lines.chunks(room).enumerate() {
        if i > 0 {
            let left = lines.len() - i * room;
            let more = Select::with_theme(theme)
                .with_prompt(count(left, "more line"))
                .items(&["Go on", "Stop here"])
                .default(0)
                .interact_opt()?;
            if more != Some(0) {
                break;
            }
        }
        part.iter().for_each(|l| println!("{l}"));
    }
    Ok(())
}

/// Open `text` in the owner's editor (`$VISUAL`, `$EDITOR`, else nano or vi); the new text, or
/// `None` when nothing changed. The file is private and gone afterwards.
pub(super) fn edit(text: &str) -> Result<Option<String>> {
    struct Gone(std::path::PathBuf);
    impl Drop for Gone {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let name = memora_gateway::random_token("memora");
    let file = Gone(std::env::temp_dir().join(format!("{name}.md")));
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    open.open(&file.0)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .context("writing a temporary file")?;
    let set = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
    let given = set("VISUAL").or_else(|| set("EDITOR"));
    let choices: Vec<String> = match given {
        Some(e) => vec![e],
        None if cfg!(windows) => vec!["notepad".into()],
        None => vec!["nano".into(), "vi".into()],
    };
    for editor in &choices {
        // `code --wait` and the like: a program and its arguments.
        let mut words = editor.split_whitespace();
        let Some(program) = words.next() else {
            continue;
        };
        match std::process::Command::new(program)
            .args(words)
            .arg(&file.0)
            .status()
        {
            Ok(s) if s.success() => {
                let new = std::fs::read_to_string(&file.0).context("reading what you wrote")?;
                return Ok((new != text).then_some(new));
            }
            Ok(_) => bail!("{editor} ended with an error; nothing was changed"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => bail!("could not start {editor}: {e}"),
        }
    }
    bail!("no editor found; set EDITOR, such as EDITOR=nano")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_encoded() {
        assert_eq!(enc("Work/Año 1.md"), "Work%2FA%C3%B1o%201.md");
        assert_eq!(title("Work/Launch_plan.md"), "Launch plan");
    }

    #[test]
    fn long_lines_break_at_spaces_and_keep_their_indent() {
        assert_eq!(fold("- one two three", 9), ["- one two", "  three"]);
        assert_eq!(fold("  short", 20), ["  short"]);
        assert_eq!(fold("averyveryverylongword", 5), ["averyveryverylongword"]);
    }

    #[test]
    fn a_note_reads_without_its_frontmatter_and_escapes() {
        let l = markdown("---\ntags: [a]\n---\n\n# One\nte\x1b[2Jxt\n```\na  b\n```\n\n");
        let l: Vec<String> = l
            .iter()
            .map(|l| console::strip_ansi_codes(l).into_owned())
            .collect();
        assert_eq!(l, ["  # One", "  te[2Jxt", "  ```", "  a  b", "  ```"]);
        assert_eq!(snippet("a <b>x</b>\n &lt;i&gt;"), "a x <i>");
    }
}
