//! `/find` and `/note`: the owner's notes, read and changed over the same routes as the browser.

use super::approvals::{clean, diff_lines, text};
use super::link::Link;
use super::pick::{act, count, dir_of, enc, line, or_root, place, tell, title, typed, yes};
use super::{boards, folders, history, links, pick, privacy};
use crate::{manage::ago, ok, Ctx};
use anyhow::{Context, Result};
use console::style;
use dialoguer::theme::ColorfulTheme;
use serde_json::{json, Value};
use std::io::Write;

/// `/find [WORDS]`: search, read, and back to what was found.
pub(super) fn find(ctx: &Ctx, theme: &ColorfulTheme, arg: Option<&str>) -> Result<()> {
    pick::with(ctx, "Notes", |link| {
        let mut words = arg.unwrap_or("").to_string();
        while let Some(path) = pick::found(link, theme, &mut words)? {
            open(link, theme, &path)?;
            if words.is_empty() {
                break;
            }
        }
        Ok(())
    })
}

/// `/note [PATH|new [TITLE]]`.
pub(super) fn run(ctx: &Ctx, theme: &ColorfulTheme, arg: Option<&str>) -> Result<()> {
    pick::with(ctx, "Notes", |link| {
        let arg = arg.unwrap_or("");
        if let Some(rest) = arg.strip_prefix("new") {
            if rest.is_empty() || rest.starts_with(' ') {
                return new(link, theme, rest.trim(), None);
            }
        }
        match pick::note(link, theme, arg)? {
            Some(path) => open(link, theme, &path),
            None => Ok(()),
        }
    })
}

fn read(link: &Link, path: &str) -> Result<Value> {
    link.get(&format!("/api/note?path={}", enc(path)))
}

/// A frontmatter value as a list of texts.
fn list(v: &Value) -> Vec<String> {
    match v {
        Value::Array(a) => a
            .iter()
            .map(|x| x.as_str().map_or_else(|| x.to_string(), str::to_string))
            .collect(),
        Value::String(s) if !s.is_empty() => vec![s.clone()],
        _ => Vec::new(),
    }
}

/// Where the note says it comes from: `None` when it says nothing, empty when it is not known.
fn sources(n: &Value) -> Option<Vec<String>> {
    let v = &n["frontmatter"]["sources"];
    (!v.is_null()).then(|| list(v).into_iter().filter(|s| s != "-").collect())
}

pub(super) fn show(theme: &ColorfulTheme, n: &Value) -> Result<()> {
    let dim = |s: &str| style(s.to_string()).dim();
    let path = text(n, "path");
    let mut out = vec![
        String::new(),
        style(title(path)).bold().to_string(),
        format!(
            "  {}",
            dim(&format!(
                "{} · changed {}",
                clean(path),
                ago(n["mtime"].as_f64().unwrap_or(0.0) as i64)
            ))
        ),
    ];
    let tags = list(&n["tags"]);
    if !tags.is_empty() {
        let tags: Vec<String> = tags.iter().map(|t| format!("#{}", clean(t))).collect();
        out.push(format!("  {}  {}", dim("Tags"), tags.join(" ")));
    }
    if let Some(from) = sources(n) {
        let from = match from.is_empty() {
            true => "not known yet".into(),
            false => clean(&from.join(" · ")),
        };
        out.push(format!("  {}  {from}", dim("Sources")));
    }
    for (k, v) in n["frontmatter"].as_object().into_iter().flatten() {
        let v = list(v).join(", ");
        if !matches!(k.as_str(), "tags" | "sources") && !v.is_empty() {
            out.push(format!("  {}  {}", dim(&clean(k)), clean(&v)));
        }
    }
    out.push(String::new());
    let body = pick::markdown(text(n, "content"));
    if body.is_empty() {
        out.push(format!("  {}", dim("This note is empty.")));
    }
    out.extend(body);
    out.push(String::new());
    pick::page(theme, &out)
}

/// Read a note, then do something with it until the owner goes back. A board opens as a board.
pub(super) fn open(link: &Link, theme: &ColorfulTheme, path: &str) -> Result<()> {
    let n = read(link, path)?;
    if !n["frontmatter"]["kanban-plugin"].is_null() {
        return boards::open(link, theme, path);
    }
    show(theme, &n)?;
    manage(link, theme, path)
}

/// What can be done with a note, a board too.
pub(super) fn manage(link: &Link, theme: &ColorfulTheme, path: &str) -> Result<()> {
    let mut path = path.to_string();
    loop {
        let pinned = folders::is_pinned(link, "note", &path)?;
        let picked = act(
            theme,
            &title(&path),
            &[
                ("read", "Read it".into()),
                ("edit", "Edit".into()),
                ("append", "Add a line at the end".into()),
                ("rename", "Rename".into()),
                ("move", "Move to another folder".into()),
                ("tags", "Tags".into()),
                ("sources", "Sources".into()),
                ("pin", if pinned { "Unpin" } else { "Pin" }.into()),
                ("history", "Earlier versions".into()),
                ("links", "Links".into()),
                ("privacy", "Who can see it".into()),
                ("copy", "Duplicate".into()),
                ("trash", "Move to the Trash".into()),
                ("back", "Back".into()),
            ],
        )?;
        let done = match picked {
            "read" => read(link, &path).and_then(|n| show(theme, &n)),
            "edit" => edit(link, theme, &path),
            "append" => append(link, theme, &path),
            "rename" => rename(link, theme, &mut path),
            "move" => relocate(link, theme, &mut path),
            "tags" => tags(link, theme, &path),
            "sources" => edit_sources(link, theme, &path),
            "pin" => folders::pin(link, "note", &path, !pinned),
            "history" => history::of(link, theme, &path),
            "links" => links::of(link, theme, &path),
            "privacy" => privacy::of(link, theme, &path, "node"),
            "copy" => link
                .tool("duplicate_memory", json!({ "path": path }))
                .map(|r| ok(&format!("Copied to {}.", clean(text(&r, "path"))))),
            "trash" => match trash(link, theme, &path) {
                Ok(true) => return Ok(()),
                r => r.map(|_| ()),
            },
            _ => return Ok(()),
        };
        tell(done);
    }
}

/// A new note: its title, its folder, then its text in the editor.
pub(super) fn new(
    link: &Link,
    theme: &ColorfulTheme,
    given: &str,
    folder: Option<&str>,
) -> Result<()> {
    let name = match given {
        "" => line(theme, "Title of the new note (empty = back)")?,
        t => Some(t.to_string()),
    };
    let Some(name) = name else { return Ok(()) };
    let (within, name) = pick::split_name(&name);
    let folder = match folder.or(within) {
        Some(f) => f.to_string(),
        None => match pick::folder(link, theme, "In which folder?", |_| true)? {
            Some(f) => f,
            None => return Ok(()),
        },
    };
    let start = format!("# {name}\n\n");
    let body = match act(
        theme,
        &format!("{} in {}", clean(name), place(&folder)),
        &[
            ("write", "Write it in your editor".into()),
            ("empty", "Create it with only its title".into()),
            ("back", "Back".into()),
        ],
    )? {
        "write" => pick::edit(&start)?.unwrap_or(start.clone()),
        "empty" => start.clone(),
        _ => return Ok(()),
    };
    match create(link, name, &folder, &body) {
        Ok(path) => open(link, theme, &path),
        Err(e) if body == start => Err(e),
        Err(e) => rescue(link, theme, name, &folder, None, body, &format!("{e:#}")),
    }
}

fn create(link: &Link, name: &str, folder: &str, body: &str) -> Result<String> {
    let r = link.post(
        "/api/create",
        json!({ "title": name, "folder": or_root(folder), "content": body }),
    )?;
    let path = text(&r, "path").to_string();
    ok(&format!("Created {}.", clean(&path)));
    Ok(path)
}

fn edit(link: &Link, theme: &ColorfulTheme, path: &str) -> Result<()> {
    let n = read(link, path)?;
    let base = text(&n, "content");
    let Some(mine) = pick::edit(base)? else {
        println!("Nothing changed.");
        return Ok(());
    };
    save(link, theme, path, base, mine)
}

/// Save `mine`, written from the version `base`. The server does not check for a newer version,
/// so this does, and asks.
fn save(link: &Link, theme: &ColorfulTheme, path: &str, base: &str, mine: String) -> Result<()> {
    let now = link.try_get(&format!("/api/note?path={}", enc(path)));
    let why = match &now {
        Ok(n) if n["content"] == base => {
            let body = json!({ "path": path, "content": mine });
            match link.post("/api/save", body) {
                Ok(_) => {
                    ok("Saved.");
                    return Ok(());
                }
                Err(e) => format!("It could not be saved: {e:#}"),
            }
        }
        Ok(n) if n["content"].is_string() => "This note changed while you wrote.".into(),
        Ok(n) => format!("It could not be saved: {}", text(n, "error")),
        Err(e) => format!("It could not be saved: {e:#}"),
    };
    rescue(
        link,
        theme,
        path,
        dir_of(path),
        Some((path, base)),
        mine,
        &why,
    )
}

/// The text could not simply be saved. It stays here until it is somewhere, or thrown away on
/// purpose. `at` is the note and the version it was written from; none for a new note.
fn rescue(
    link: &Link,
    theme: &ColorfulTheme,
    name: &str,
    folder: &str,
    at: Option<(&str, &str)>,
    mut mine: String,
    why: &str,
) -> Result<()> {
    let bang = style("!").yellow().bold();
    println!("{bang} {}", clean(why));
    loop {
        // The note as it is now, when it is there and differs from what the owner started from.
        let newer = at.and_then(|(path, base)| {
            let n = read(link, path).ok()?;
            n["content"]
                .as_str()
                .filter(|c| *c != base)
                .map(str::to_string)
        });
        let both = newer
            .as_deref()
            .zip(at)
            .and_then(|(theirs, (_, base))| memora_mcp::merge::merge(base, &mine, theirs));
        let mut acts = Vec::new();
        if both.is_some() {
            acts.push(("both", "Keep both changes".to_string()));
        }
        if newer.is_some() {
            acts.push(("diff", "See how mine differs from it".into()));
            acts.push(("mine", "Save mine in its place".into()));
        } else if at.is_some() {
            acts.push(("again", "Try again".into()));
        }
        acts.push(("edit", "Go on writing".into()));
        acts.push(("file", "Keep mine in a file on this machine".into()));
        acts.push(("drop", "Throw mine away".into()));
        acts.push(("new", "Save mine as a new note".into()));
        match act(theme, "What about your text?", &acts)? {
            "diff" => {
                let mut lines = vec![String::new()];
                lines.extend(
                    diff_lines(newer.as_deref().unwrap_or(""), &mine)
                        .iter()
                        .map(|l| format!("  {l}")),
                );
                lines.push(String::new());
                pick::page(theme, &lines)?;
            }
            k @ ("both" | "mine" | "again") => {
                let Some((path, base)) = at else { continue };
                let text = both.filter(|_| k == "both").unwrap_or(mine);
                return save(link, theme, path, newer.as_deref().unwrap_or(base), text);
            }
            "edit" => match pick::edit(&mine) {
                Ok(Some(t)) if at.is_some() => {
                    let (path, base) = at.unwrap_or_default();
                    return save(link, theme, path, base, t);
                }
                Ok(t) => mine = t.unwrap_or(mine),
                Err(e) => tell(Err(e)),
            },
            "new" => {
                let asked = line(theme, "Its title (empty = back)")?;
                let Some(name) = asked else { continue };
                match create(link, &name, folder, &mine) {
                    Ok(_) => return Ok(()),
                    Err(e) => tell(Err(e)),
                }
            }
            "file" => match keep(&title(name), &mine) {
                Ok(file) => {
                    ok(&format!("Your text is in {}.", file.display()));
                    return Ok(());
                }
                Err(e) => tell(Err(e)),
            },
            _ => {
                if yes(theme, "Throw your text away?")? {
                    return Ok(());
                }
            }
        }
    }
}

/// Write a text to a new private file in the owner's home folder.
fn keep(name: &str, body: &str) -> Result<std::path::PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(std::env::temp_dir, Into::into);
    let name = name.replace(['/', '\\', ':'], "-");
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    let mut n = 1;
    loop {
        let file = home.join(format!("{name} (not saved {n}).md"));
        match open.open(&file) {
            Ok(mut f) => {
                f.write_all(body.as_bytes()).context("writing the file")?;
                return Ok(file);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e).with_context(|| format!("writing {}", file.display())),
        }
    }
}

fn append(link: &Link, theme: &ColorfulTheme, path: &str) -> Result<()> {
    if let Some(l) = line(theme, "The line (empty = back)")? {
        add_text(link, path, &l)?;
        ok("Added at the end.");
    }
    Ok(())
}

/// Add text at the end of a note, whatever else changed in it.
pub(super) fn add_text(link: &Link, path: &str, more: &str) -> Result<()> {
    let ops = json!([{ "op": "append", "text": more }]);
    link.tool("patch_memory", json!({ "path": path, "ops": ops }))
        .map(|_| ())
}

fn rename(link: &Link, theme: &ColorfulTheme, path: &mut String) -> Result<()> {
    let Some(name) = line(theme, "New name (empty = back)")? else {
        return Ok(());
    };
    let r = link.post("/api/rename", json!({ "path": path, "name": name }))?;
    *path = text(&r, "path").to_string();
    ok(&format!("It is {} now. Links to it follow.", clean(path)));
    Ok(())
}

fn relocate(link: &Link, theme: &ColorfulTheme, path: &mut String) -> Result<()> {
    let here = dir_of(path).to_string();
    let Some(to) = pick::folder(link, theme, "Move it to", |f| f != here)? else {
        return Ok(());
    };
    let body = json!({ "path": path, "folder": or_root(&to) });
    let r = link.post("/api/move", body)?;
    *path = text(&r, "path").to_string();
    ok(&format!("It is {} now. Links to it follow.", clean(path)));
    Ok(())
}

fn tags(link: &Link, theme: &ColorfulTheme, path: &str) -> Result<()> {
    loop {
        let tags = list(&read(link, path)?["tags"]);
        let mut items: Vec<String> = tags.iter().map(|t| format!("#{}", clean(t))).collect();
        items.push("Add tags".into());
        items.push("Back".into());
        let picked = pick::menu(theme, "Tags (pick one to take it off)", &items, tags.len())?;
        let r = match picked {
            Some(i) if i < tags.len() => link.tool(
                "remove_tags",
                json!({ "path": path, "tags": tags[i].clone() }),
            ),
            Some(i) if i == tags.len() => {
                match line(theme, "Tags, with commas between them (empty = back)")? {
                    Some(t) => link.tool("add_tags", json!({ "path": path, "tags": t })),
                    None => continue,
                }
            }
            _ => return Ok(()),
        };
        match r {
            Ok(r) if r["note"].is_string() => println!("  {}", clean(text(&r, "note"))),
            r => tell(r.map(|_| ok("Saved."))),
        }
    }
}

fn edit_sources(link: &Link, theme: &ColorfulTheme, path: &str) -> Result<()> {
    loop {
        let n = read(link, path)?;
        let mut from = sources(&n).unwrap_or_default();
        let mut items: Vec<String> = from.iter().map(|s| clean(s)).collect();
        items.push("Add a source".into());
        items.push("Back".into());
        let prompt = "Where it comes from (pick one to take it off)";
        match pick::menu(theme, prompt, &items, from.len())? {
            Some(i) if i < from.len() => {
                if !yes(theme, "Take this source off?")? {
                    continue;
                }
                from.remove(i);
            }
            Some(i) if i == from.len() => {
                match line(theme, "A web address, a note or a few words (empty = back)")? {
                    Some(s) => from.push(s),
                    None => continue,
                }
            }
            _ => return Ok(()),
        }
        let base = text(&n, "content");
        save(link, theme, path, base, with_sources(base, &from))?;
    }
}

/// `content` with exactly these sources in its frontmatter; without any the field goes. Nothing
/// else changes. The same shape as the browser and the server write.
fn with_sources(content: &str, from: &[String]) -> String {
    let eol = if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut lines: Vec<String> = content
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
        .collect();
    let mut block: Vec<String> = Vec::new();
    if !from.is_empty() {
        block.push("sources:".into());
        block.extend(from.iter().map(|s| format!("  - {}", yaml(s))));
    }
    let fence = |l: &String| l.trim_end() == "---";
    let end = match lines.first().is_some_and(fence) {
        true => lines.iter().skip(1).position(fence).map(|i| i + 1),
        false => None,
    };
    let Some(end) = end else {
        if block.is_empty() {
            return content.to_string();
        }
        block.insert(0, "---".into());
        block.push("---".into());
        block.extend(lines);
        return block.join(eol);
    };
    let is_field = |l: &String| {
        l.strip_prefix("sources")
            .is_some_and(|r| r.trim_start().starts_with(':'))
    };
    let at = (1..end).find(|i| is_field(&lines[*i])).unwrap_or(end);
    let mut to = (at + 1).min(end);
    while to < end && lines[to].starts_with([' ', '\t', '-']) {
        to += 1;
    }
    if block.is_empty() && at == 1 && to == end {
        // The frontmatter held nothing else.
        lines.drain(..=end);
    } else {
        lines.splice(at..to, block);
    }
    lines.join(eol)
}

/// A list item as YAML takes it: plain when that is safe, else quoted.
fn yaml(s: &str) -> String {
    const WORDS: [&str; 7] = ["true", "false", "yes", "no", "on", "off", "null"];
    let plain = s.starts_with(|c: char| c.is_alphanumeric() || c == '/')
        && ![": ", " #", "\""].iter().any(|x| s.contains(x))
        && !s.ends_with(':')
        && !WORDS.contains(&s.to_lowercase().as_str())
        && s.parse::<f64>().is_err();
    if plain {
        s.into()
    } else {
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

/// `true` when the note is gone from its place.
fn trash(link: &Link, theme: &ColorfulTheme, path: &str) -> Result<bool> {
    let question = format!("Move {} to the Trash?", title(path));
    if !yes(theme, &question)? {
        return Ok(false);
    }
    // Without `mode` the server deletes for good, history included.
    link.post("/api/delete", json!({ "path": path, "mode": "trash" }))?;
    ok("In the Trash. /trash brings it back.");
    Ok(true)
}

/// `/trash`: bring a note back, or delete it for good.
pub(super) fn trashed(ctx: &Ctx, theme: &ColorfulTheme) -> Result<()> {
    pick::with(ctx, "Trash", |link| loop {
        let v = link.get("/api/trash")?;
        let rows = v["items"].as_array().cloned().unwrap_or_default();
        if rows.is_empty() {
            println!("The Trash is empty.");
            return Ok(());
        }
        let mut items: Vec<String> = rows
            .iter()
            .map(|r| {
                let about = format!("from {} · {}", place(dir_of(origin(r))), deleted(r));
                format!("{}  {}", name_of(r), style(about).dim())
            })
            .collect();
        items.push("Empty the Trash".into());
        items.push("Back".into());
        let prompt = format!("Trash, {}", count(rows.len(), "note"));
        match pick::menu(theme, &prompt, &items, items.len() - 1)? {
            Some(i) if i < rows.len() => tell(one_trashed(link, theme, &rows[i])),
            Some(i) if i == rows.len() => tell(empty(link, theme, rows.len())),
            _ => return Ok(()),
        }
    })
}

fn origin(r: &Value) -> &str {
    r["original"].as_str().unwrap_or(text(r, "name"))
}

fn name_of(r: &Value) -> String {
    match text(r, "title") {
        "" => title(origin(r)),
        t => clean(t),
    }
}

/// "2026-12-26 13:19 by Research agent".
fn deleted(r: &Value) -> String {
    let when: String = text(r, "deleted").chars().take(16).collect();
    let when = match when.as_str() {
        "" => "some time ago".to_string(),
        w => clean(w).replace('T', " "),
    };
    match text(&r["by"], "name") {
        "" => when,
        _ if r["by"]["kind"] == "user" => format!("{when} by you"),
        n => format!("{when} by {}", clean(n)),
    }
}

fn one_trashed(link: &Link, theme: &ColorfulTheme, r: &Value) -> Result<()> {
    println!();
    println!("{}", style(name_of(r)).bold());
    println!("  {}", style(clean(origin(r))).dim());
    println!("  {}", style(format!("deleted {}", deleted(r))).dim());
    println!();
    let old = place(dir_of(origin(r)));
    let into = match act(
        theme,
        "What now?",
        &[
            ("old", format!("Bring it back to {old}")),
            ("other", "Bring it back to another folder".into()),
            ("gone", "Delete it for good".into()),
            ("back", "Back".into()),
        ],
    )? {
        "old" => None,
        "other" => match pick::folder(link, theme, "Bring it back to", |_| true)? {
            Some(f) => Some(f),
            None => return Ok(()),
        },
        "gone" => {
            println!(
                "  It goes for good, with every earlier version of it. Nobody can read it again."
            );
            if typed(theme, "DELETE")? {
                link.post("/api/trash/delete", json!({ "name": r["name"] }))?;
                ok("Deleted for good.");
            }
            return Ok(());
        }
        _ => return Ok(()),
    };
    let mut body = json!({ "name": r["name"] });
    if let Some(f) = into {
        body["into"] = json!(or_root(&f));
    }
    let back = link.post("/api/trash/restore", body)?;
    ok(&format!("It is back: {}.", clean(text(&back, "path"))));
    if back["renamed"] == true {
        println!("  Its old name was taken, so it got a number.");
    }
    Ok(())
}

fn empty(link: &Link, theme: &ColorfulTheme, n: usize) -> Result<()> {
    println!(
        "  This deletes {} for good, with every earlier version. Nobody can read that again.",
        count(n, "note")
    );
    if typed(theme, "DELETE ALL")? {
        let r = link.post("/api/trash/empty", json!({}))?;
        let n = r["count"].as_u64().unwrap_or(0) as usize;
        ok(&format!("{} deleted for good.", count(n, "note")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_change_and_the_rest_of_the_note_stays() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let one = with_sources("# A\n", &s(&["https://a.example/x", "note: said so"]));
        assert_eq!(
            one,
            "---\nsources:\n  - https://a.example/x\n  - \"note: said so\"\n---\n# A\n"
        );
        assert_eq!(with_sources(&one, &[]), "# A\n");
        let two = "---\r\ntags: [x]\r\nsources: \"-\"\r\nk: v\r\n---\r\nB";
        assert_eq!(
            with_sources(two, &s(&["12"])),
            "---\r\ntags: [x]\r\nsources:\r\n  - \"12\"\r\nk: v\r\n---\r\nB"
        );
        assert_eq!(with_sources("plain", &[]), "plain");
    }

    #[test]
    fn says_who_deleted_a_note() {
        let r = json!({ "deleted": "2026-12-26T13:19:29+09:00", "by": { "name": "demo", "kind": "user" } });
        assert_eq!(deleted(&r), "2026-12-26 13:19 by you");
        assert_eq!(deleted(&json!({ "deleted": null })), "some time ago");
    }
}
