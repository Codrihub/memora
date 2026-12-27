//! `/links`: how notes hang together, as text; and `/image add`, a picture put into a note.

use super::approvals::{clean, text};
use super::link::Link;
use super::pick::{act, count, dir_of, enc, tell, title, yes};
use super::tags::note_rows;
use super::{notes, pick};
use crate::{ok, Ctx};
use anyhow::{bail, Context, Result};
use console::style;
use dialoguer::theme::ColorfulTheme;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// `/links [PATH]`: of one note, or of the whole vault.
pub(super) fn run(ctx: &Ctx, theme: &ColorfulTheme, arg: Option<&str>) -> Result<()> {
    pick::with(ctx, "Links", |link| match arg {
        Some(a) => match pick::note(link, theme, a)? {
            Some(path) => of(link, theme, &path),
            None => Ok(()),
        },
        None => vault(link, theme),
    })
}

fn paths(v: &Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str().or_else(|| x["path"].as_str()))
        .map(str::to_string)
        .collect()
}

/// A list of notes to open one after another.
fn list(link: &Link, theme: &ColorfulTheme, prompt: &str, paths: &[String]) -> Result<()> {
    if paths.is_empty() {
        println!("{prompt}: none.");
        return Ok(());
    }
    let mut items = note_rows(paths);
    items.push("Back".into());
    let prompt = format!("{prompt}, {}", count(paths.len(), "note"));
    while let Some(p) = pick::menu(theme, &prompt, &items, 0)?.and_then(|i| paths.get(i)) {
        tell(notes::open(link, theme, p));
    }
    Ok(())
}

/// What links to a note, what it links to, and the links that lead nowhere.
pub(super) fn of(link: &Link, theme: &ColorfulTheme, path: &str) -> Result<()> {
    loop {
        let v = link.tool("link_stats", json!({ "path": path }))?;
        let (from, to) = (paths(&v["linked_from_paths"]), paths(&v["links_to_paths"]));
        let missing: Vec<String> = v["unresolved"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_str().or_else(|| x["target"].as_str()))
            .map(str::to_string)
            .collect();
        let row = |what: &str, n: usize| format!("{what}  {}", style(n).dim());
        let picked = act(
            theme,
            &title(path),
            &[
                ("from", row("Notes that link here", from.len())),
                ("to", row("Notes it links to", to.len())),
                (
                    "missing",
                    row("Links to notes that do not exist", missing.len()),
                ),
                ("like", "Notes it could link to".into()),
                ("way", "How it is connected to another note".into()),
                ("back", "Back".into()),
            ],
        )?;
        let done = match picked {
            "from" => list(link, theme, "They link here", &from),
            "to" => list(link, theme, "It links to", &to),
            "missing" => create_missing(link, theme, path, &missing),
            "like" => link
                .tool("suggest_links", json!({ "path": path }))
                .and_then(|v| list(link, theme, "Notes like it", &paths(&v))),
            "way" => way(link, theme, path),
            _ => return Ok(()),
        };
        tell(done);
    }
}

fn create_missing(link: &Link, theme: &ColorfulTheme, from: &str, names: &[String]) -> Result<()> {
    if names.is_empty() {
        println!("Every link leads somewhere.");
        return Ok(());
    }
    let mut items: Vec<String> = names.iter().map(|n| clean(n)).collect();
    items.push("Back".into());
    let prompt = "Pick one to create that note";
    let picked = pick::menu(theme, prompt, &items, names.len())?;
    let Some(name) = picked.and_then(|i| names.get(i)) else {
        return Ok(());
    };
    create(link, theme, from, name)
}

fn create(link: &Link, theme: &ColorfulTheme, from: &str, name: &str) -> Result<()> {
    // `[[Folder/Name]]` says where it belongs; a bare name goes beside the note that links.
    let (folder, title) = name.rsplit_once('/').unwrap_or((dir_of(from), name));
    notes::new(link, theme, title.trim(), Some(folder))
}

/// The shortest way between two notes, over their links.
fn way(link: &Link, theme: &ColorfulTheme, from: &str) -> Result<()> {
    let Some(to) = pick::note(link, theme, "")? else {
        return Ok(());
    };
    let v = link.tool("find_path", json!({ "source": from, "target": to }))?;
    if v["found"] != true {
        println!("No links lead from {} to {}.", title(from), title(&to));
        return Ok(());
    }
    list(link, theme, "The way over links", &paths(&v["path"]))
}

fn vault(link: &Link, theme: &ColorfulTheme) -> Result<()> {
    let h = link.tool("healthcheck", json!({}))?;
    println!(
        "{}, {} without any link, {} to a note that does not exist.",
        count(h["notes"].as_u64().unwrap_or(0) as usize, "note"),
        h["isolated"],
        count(h["broken_links"].as_u64().unwrap_or(0) as usize, "link")
    );
    loop {
        let ask = |tool: &str, args: Value, head: &str| {
            let v = link.tool(tool, args)?;
            list(link, theme, head, &paths(&v))
        };
        let done = match act(
            theme,
            "Links",
            &[
                ("one", "The links of one note".into()),
                ("hubs", "Most linked notes".into()),
                ("alone", "Notes without any link".into()),
                ("broken", "Links to notes that do not exist".into()),
                ("old", "Notes nobody changed for 90 days".into()),
                ("way", "How two notes are connected".into()),
                ("back", "Back".into()),
            ],
        )? {
            "one" => match pick::note(link, theme, "")? {
                Some(p) => of(link, theme, &p),
                None => Ok(()),
            },
            "hubs" => ask("get_hubs", json!({ "limit": 20 }), "Most linked"),
            "alone" => ask("get_isolated", json!({}), "Without links"),
            "broken" => broken(link, theme),
            "old" => ask(
                "stale_detection",
                json!({ "days": 90 }),
                "Not changed lately",
            ),
            "way" => match pick::note(link, theme, "")? {
                Some(p) => {
                    println!("From {} to which note?", title(&p));
                    way(link, theme, &p)
                }
                None => Ok(()),
            },
            _ => return Ok(()),
        };
        tell(done);
    }
}

fn broken(link: &Link, theme: &ColorfulTheme) -> Result<()> {
    loop {
        let v = link.tool("broken_links", json!({}))?;
        let rows = v.as_array().cloned().unwrap_or_default();
        if rows.is_empty() {
            println!("Every link leads somewhere.");
            return Ok(());
        }
        let mut items: Vec<String> = rows
            .iter()
            .map(|r| {
                let from = format!("in {}", clean(text(r, "source_path")));
                format!("{}  {}", clean(text(r, "target")), style(from).dim())
            })
            .collect();
        items.push("Back".into());
        let prompt = format!("Links that lead nowhere, {}", rows.len());
        let Some(r) = pick::menu(theme, &prompt, &items, 0)?.and_then(|i| rows.get(i)) else {
            return Ok(());
        };
        let (from, name) = (text(r, "source_path"), text(r, "target"));
        match act(
            theme,
            &clean(name),
            &[
                ("create", "Create that note".into()),
                ("open", "Open the note with the link".into()),
                ("back", "Back".into()),
            ],
        )? {
            "create" => tell(create(link, theme, from, name)),
            "open" => tell(notes::open(link, theme, from)),
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// Images
// ---------------------------------------------------------------------------

/// `/image add FILE NOTE`: store a picture beside a note and show it at the note's end.
pub(super) fn image(ctx: &Ctx, theme: &ColorfulTheme, arg: Option<&str>) -> Result<()> {
    let rest = arg.unwrap_or("").strip_prefix("add ").unwrap_or("").trim();
    let Some((file, note)) = split_file(rest, &|p| p.is_file()) else {
        println!(
            "{} puts a picture from this machine into a note.",
            style("/image add FILE NOTE").cyan()
        );
        if !rest.is_empty() {
            println!("  No such file: {}", clean(rest));
        }
        println!("  Put quotes around a file name with spaces.");
        return Ok(());
    };
    pick::with(ctx, "Image", |link| {
        let Some(path) = pick::note(link, theme, &note)? else {
            return Ok(());
        };
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        // More than the server ever takes; do not read a film into memory to hear that.
        let size = std::fs::metadata(&file).map_or(0, |m| m.len());
        if size > 64 * 1024 * 1024 {
            bail!("{} is too large for a picture in a note", clean(&name));
        }
        let bytes = std::fs::read(&file).with_context(|| format!("reading {}", file.display()))?;
        if !yes(theme, &format!("Add {} to {}?", clean(&name), title(&path)))? {
            return Ok(());
        }
        let to = format!("/api/vault/image?note={}&name={}", enc(&path), enc(&name));
        let r = link.upload(&to, &bytes)?;
        notes::add_text(link, &path, &format!("\n{}", text(&r, "markdown")))?;
        ok(&format!(
            "Stored as {} and shown at the end of {}.",
            clean(text(&r, "path")),
            title(&path)
        ));
        Ok(())
    })
}

/// `FILE NOTE`, where both may have spaces: quotes end the file, else the longest beginning
/// that is a file. The note may be left out.
fn split_file(s: &str, is_file: &dyn Fn(&Path) -> bool) -> Option<(PathBuf, String)> {
    let home = |f: &str| match (f.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(h)) => Path::new(&h).join(rest),
        _ => PathBuf::from(f),
    };
    for q in ['"', '\''] {
        if let Some((f, note)) = s.strip_prefix(q).and_then(|r| r.split_once(q)) {
            let f = home(f);
            return is_file(&f).then(|| (f, note.trim().to_string()));
        }
    }
    let ends = s
        .char_indices()
        .filter(|(_, c)| c.is_whitespace())
        .map(|(i, _)| i);
    let mut ends: Vec<usize> = ends.chain([s.len()]).collect();
    ends.reverse();
    ends.into_iter()
        .map(|i| (home(&s[..i]), s[i..].trim().to_string()))
        .find(|(f, _)| !f.as_os_str().is_empty() && is_file(f))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_name_may_have_spaces() {
        let is = |p: &Path| matches!(p.to_str(), Some("/a/my pic.png" | "/a/my"));
        let split = |s: &str| split_file(s, &is).map(|(f, n)| (f.display().to_string(), n));
        let two = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
        assert_eq!(
            split("/a/my pic.png Work/Plan.md"),
            two("/a/my pic.png", "Work/Plan.md")
        );
        assert_eq!(
            split("\"/a/my pic.png\" launch plan"),
            two("/a/my pic.png", "launch plan")
        );
        assert_eq!(split("/a/my"), two("/a/my", ""));
        assert_eq!(split("/a/none x"), None);
    }
}
