//! `/folders` and `/pins`: walk through the vault, and what the owner keeps at hand.

use super::approvals::{clean, text};
use super::link::Link;
use super::pick::{act, count, dir_of, line, or_root, place, tell, title, yes};
use super::{boards, notes, pick, privacy};
use crate::{manage::ago, ok, Ctx};
use anyhow::Result;
use console::style;
use dialoguer::theme::ColorfulTheme;
use dialoguer::MultiSelect;
use serde_json::{json, Value};

/// `/folders [PATH]`.
pub(super) fn run(ctx: &Ctx, theme: &ColorfulTheme, arg: Option<&str>) -> Result<()> {
    pick::with(ctx, "Folders", |link| {
        let at = arg.unwrap_or("").trim_matches('/');
        let all = pick::folders(link)?;
        // `work` finds `Work`, as long as only its case differs.
        let same = |f: &&String| f.to_lowercase() == at.to_lowercase();
        match all.iter().find(same) {
            Some(f) => browse(link, theme, f),
            None if at.is_empty() => browse(link, theme, ""),
            None => {
                println!("No folder {}. These are there:", clean(at));
                browse(link, theme, "")
            }
        }
    })
}

/// Every note, newest first.
fn all_notes(link: &Link) -> Result<Vec<Value>> {
    let v = link.get("/api/tree")?;
    let mut all: Vec<Value> = v
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .filter_map(Value::as_array)
        .flatten()
        .cloned()
        .collect();
    all.sort_by_key(|n| std::cmp::Reverse(n["mtime"].as_i64().unwrap_or(0)));
    Ok(all)
}

/// What a folder can be sorted by, as the server names it and as it is said here.
const SORTS: [(&str, &str); 6] = [
    ("updated", "Last updated"),
    ("created", "Created"),
    ("title", "Title"),
    ("name", "File name"),
    ("folder", "Folder"),
    ("size", "Size"),
];

/// "Newest first" and the other way round, for what is sorted.
fn way(sort: &str, down: bool) -> &'static str {
    match (sort, down) {
        ("updated" | "created", true) => "newest first",
        ("updated" | "created", false) => "oldest first",
        ("size", true) => "largest first",
        ("size", false) => "smallest first",
        (_, true) => "Z to A",
        (_, false) => "A to Z",
    }
}

fn order_words(sort: &str, down: bool) -> String {
    let name = SORTS.iter().find(|s| s.0 == sort).map_or(sort, |s| s.1);
    format!("{name}, {}", way(sort, down))
}

/// The order kept for a folder: its own, or that of the nearest folder above it.
/// `(sort, down, the folder it comes from)`.
fn kept_order(meta: &Value, folder: &str) -> Option<(String, bool, String)> {
    let mut at = folder;
    loop {
        let m = &meta[if at.is_empty() { "Root" } else { at }];
        if let Some(s) = m["sort"].as_str() {
            return Some((s.into(), m["order"] == "desc", at.into()));
        }
        if at.is_empty() {
            return None;
        }
        at = dir_of(at);
    }
}

/// Put the sub folders and notes of one place in the order kept for it.
fn arrange(subs: &mut [String], here: &mut [&Value], all: &[Value], sort: &str, down: bool) {
    use memora_core::listing::natural_cmp;
    let n = |v: &Value, k: &str| v[k].as_i64().unwrap_or(0);
    let turn = |o: std::cmp::Ordering| if down { o.reverse() } else { o };
    here.sort_by(|a, b| {
        let by = match sort {
            "updated" => n(a, "mtime").cmp(&n(b, "mtime")),
            "created" | "size" => n(a, sort).cmp(&n(b, sort)),
            "name" => natural_cmp(text(a, "name"), text(b, "name")),
            _ => natural_cmp(text(a, "title"), text(b, "title")),
        };
        turn(by).then_with(|| natural_cmp(text(a, "title"), text(b, "title")))
    });
    let holds = |f: &str| all.iter().filter(|n| inside(text(n, "path"), f)).count();
    let latest = |f: &str, k: &str| {
        let below = all.iter().filter(|v| inside(text(v, "path"), f));
        below.map(|v| n(v, k)).max().unwrap_or(0)
    };
    subs.sort_by(|a, b| {
        let by = match sort {
            "updated" => latest(a, "mtime").cmp(&latest(b, "mtime")),
            "created" => latest(a, "created").cmp(&latest(b, "created")),
            "size" => holds(a).cmp(&holds(b)),
            _ => natural_cmp(a, b),
        };
        turn(by).then_with(|| natural_cmp(a, b))
    });
}

/// Pick the order of a folder. It is kept on the server, for every device and every AI.
fn sort_menu(link: &Link, theme: &ColorfulTheme, folder: &str, meta: &Value) -> Result<()> {
    let now = kept_order(meta, folder);
    let mut acts: Vec<(&str, String)> = SORTS.iter().map(|(k, n)| (*k, n.to_string())).collect();
    if now.as_ref().is_some_and(|n| n.2 == folder) {
        let back = if folder.is_empty() {
            "Back to the usual order"
        } else {
            "Same as the folder above"
        };
        acts.push(("reset", back.into()));
    }
    acts.push(("back", "Back".into()));
    let sort = act(theme, "Sort by", &acts)?;
    let at = or_root(folder);
    if sort == "back" {
        return Ok(());
    }
    if sort == "reset" {
        link.post("/api/folder-meta", json!({ "folder": at, "sort": "" }))?;
        ok("Its own order is gone.");
        return Ok(());
    }
    let first = matches!(sort, "updated" | "created" | "size");
    let ways = [
        (
            if first { "desc" } else { "asc" },
            way(sort, first).to_string(),
        ),
        (
            if first { "asc" } else { "desc" },
            way(sort, !first).to_string(),
        ),
        ("back", "Back".into()),
    ];
    let order = act(theme, "Which way", &ways)?;
    if order == "back" {
        return Ok(());
    }
    let body = json!({ "folder": at, "sort": sort, "order": order });
    link.post("/api/folder-meta", body)?;
    let words = order_words(sort, order == "desc");
    ok(&format!(
        "{} is sorted by {words}, everywhere.",
        place(folder)
    ));
    Ok(())
}

fn inside(path: &str, folder: &str) -> bool {
    folder.is_empty()
        || path
            .strip_prefix(folder)
            .is_some_and(|r| r.starts_with('/'))
}

/// A folder: what is in it, one level at a time.
fn browse(link: &Link, theme: &ColorfulTheme, folder: &str) -> Result<()> {
    let mut at = folder.to_string();
    loop {
        let all = all_notes(link)?;
        let meta = link.get("/api/folder-meta")?;
        let order = kept_order(&meta, &at);
        let mut subs: Vec<String> = pick::folders(link)?
            .into_iter()
            .filter(|f| dir_of(f) == at)
            .collect();
        let mut here: Vec<&Value> = all
            .iter()
            .filter(|n| dir_of(text(n, "path")) == at)
            .collect();
        if let Some((sort, down, _)) = &order {
            arrange(&mut subs, &mut here, &all, sort, *down);
        }
        let mut items: Vec<String> = subs
            .iter()
            .map(|f| {
                let n = all.iter().filter(|n| inside(text(n, "path"), f)).count();
                let name = clean(f.rsplit('/').next().unwrap_or(f));
                format!("{name}/  {}", style(count(n, "note")).dim())
            })
            .collect();
        items.extend(here.iter().map(|n| {
            let what = if n["board"] == true { "board, " } else { "" };
            let sort = order.as_ref().map_or("", |o| o.0.as_str());
            let made = n["created"].as_i64().filter(|_| sort == "created");
            let when = ago(made.or(n["mtime"].as_i64()).unwrap_or(0));
            // Sorted by file name it shows the file names, or the order would look random.
            let called = match sort {
                "name" => clean(text(n, "name")),
                "" => title(text(n, "path")),
                _ => clean(text(n, "title")),
            };
            format!("{}  {}", called, style(format!("{what}{when}")).dim())
        }));
        items.push(match &order {
            Some((sort, down, _)) => format!("Sort: {}", order_words(sort, *down)),
            None => "Sort".into(),
        });
        items.push("Select several".into());
        items.push(if at.is_empty() {
            "Add something here".into()
        } else {
            "Add something, or change this folder".into()
        });
        items.push("Back".into());
        let prompt = if at.is_empty() {
            "Your notes".to_string()
        } else {
            clean(&at)
        };
        match pick::menu(theme, &prompt, &items, 0)? {
            Some(i) if i < subs.len() => at = subs[i].clone(),
            Some(i) if i == items.len() - 4 => tell(sort_menu(link, theme, &at, &meta)),
            Some(i) if i == items.len() - 3 => {
                let names = items[..items.len() - 4].to_vec();
                let notes: Vec<String> = here.iter().map(|n| text(n, "path").to_string()).collect();
                tell(several(link, theme, &names, &subs, &notes));
            }
            Some(i) if i < items.len() - 4 => {
                tell(notes::open(link, theme, text(here[i - subs.len()], "path")));
            }
            Some(i) if i == items.len() - 2 => {
                let n = all.iter().filter(|n| inside(text(n, "path"), &at)).count();
                match change(link, theme, &at, n) {
                    Ok(now) => at = now,
                    Err(e) => tell(Err(e)),
                }
            }
            // Back goes one folder up before it leaves.
            _ if at.is_empty() || at == folder => return Ok(()),
            _ => at = dir_of(&at).to_string(),
        }
    }
}

/// Tick folders and notes of one place, then do one thing with all of them.
fn several(
    link: &Link,
    theme: &ColorfulTheme,
    names: &[String],
    subs: &[String],
    notes: &[String],
) -> Result<()> {
    if names.is_empty() {
        println!("  Nothing here to select.");
        return Ok(());
    }
    let picked = MultiSelect::with_theme(theme)
        .with_prompt("Space ticks, Enter goes on")
        .items(names)
        .interact_opt()?
        .unwrap_or_default();
    let dirs: Vec<&String> = subs
        .iter()
        .enumerate()
        .filter(|(i, _)| picked.contains(i))
        .map(|(_, f)| f)
        .collect();
    let files: Vec<&String> = notes
        .iter()
        .enumerate()
        .filter(|(i, _)| picked.contains(&(i + subs.len())))
        .map(|(_, n)| n)
        .collect();
    if dirs.is_empty() && files.is_empty() {
        return Ok(());
    }
    let what = match (dirs.len(), files.len()) {
        (0, n) => count(n, "note"),
        (d, 0) => count(d, "folder"),
        (d, n) => format!("{} and {}", count(d, "folder"), count(n, "note")),
    };
    let mut acts = vec![("move", "Move to another folder".to_string())];
    if dirs.is_empty() {
        acts.push(("tag", "Add tags".into()));
    }
    acts.push(("pin", "Pin".into()));
    acts.push(("trash", "Move to the Trash".into()));
    acts.push(("back", "Back".into()));
    // One that fails does not keep the others from going on.
    let mut failed: Vec<String> = Vec::new();
    let mut each = |r: Result<Value>| {
        if let Err(e) = r {
            failed.push(format!("{e:#}"));
        }
    };
    let done = match act(theme, &what, &acts)? {
        "move" => {
            let at = dirs.first().or(files.first()).map_or("", |p| dir_of(p));
            let fits = |f: &str| f != at && !dirs.iter().any(|d| inside(f, d));
            let Some(to) = pick::folder(link, theme, "Move them to", fits)? else {
                return Ok(());
            };
            for f in &dirs {
                let body = json!({ "folder": f, "into": or_root(&to) });
                each(link.post("/api/folder/move", body));
            }
            for n in &files {
                let body = json!({ "path": n, "folder": or_root(&to) });
                each(link.post("/api/move", body));
            }
            format!("Moved {what} to {}. Links follow.", place(&to))
        }
        "tag" => {
            let Some(tags) = line(theme, "Tags, with commas between them (empty = back)")? else {
                return Ok(());
            };
            for n in &files {
                each(link.tool("add_tags", json!({ "path": n, "tags": tags })));
            }
            format!("Tagged {what}.")
        }
        "pin" => {
            for (kind, path) in dirs
                .iter()
                .map(|d| ("folder", d))
                .chain(files.iter().map(|n| ("note", n)))
            {
                each(link.post("/api/pins/pin", json!({ "kind": kind, "path": path })));
            }
            format!("Pinned {what}.")
        }
        "trash" => {
            if !dirs.is_empty() {
                println!("  The notes in the folders go to the Trash too. Other files in them, such as pictures, are deleted for good.");
            }
            if !yes(theme, &format!("Move {what} to the Trash?"))? {
                return Ok(());
            }
            for n in &files {
                each(link.post("/api/delete", json!({ "path": n, "mode": "trash" })));
            }
            for f in &dirs {
                let body = json!({ "folder": f, "mode": "trash" });
                each(link.post("/api/delete-folder", body));
            }
            "In the Trash. /trash brings notes back.".into()
        }
        _ => return Ok(()),
    };
    if failed.is_empty() {
        ok(&done);
    } else {
        println!("  {} did not work: {}", failed.len(), clean(&failed[0]));
    }
    Ok(())
}

/// What can be done with a folder; returns where to go on.
fn change(link: &Link, theme: &ColorfulTheme, folder: &str, holds: usize) -> Result<String> {
    let mut acts = vec![
        ("note", "New note here".to_string()),
        ("board", "New board here".into()),
        ("sub", "New folder here".into()),
    ];
    let pinned = !folder.is_empty() && is_pinned(link, "folder", folder)?;
    if !folder.is_empty() {
        acts.extend([
            ("rename", "Rename".to_string()),
            ("move", "Move it into another folder".into()),
            ("contents", "Move everything in it somewhere else".into()),
            ("about", "What it is for".into()),
            ("pin", if pinned { "Unpin" } else { "Pin" }.into()),
            ("privacy", "Who can see it".into()),
            ("delete", "Delete".into()),
        ]);
    }
    acts.push(("back", "Back".into()));
    let same = Ok(folder.to_string());
    let head = if folder.is_empty() {
        "Top level".to_string()
    } else {
        clean(folder)
    };
    match act(theme, &head, &acts)? {
        "note" => notes::new(link, theme, "", Some(folder)).and(same),
        "board" => boards::new(link, theme, "", Some(folder)).and(same),
        "sub" => {
            let Some(name) = line(theme, "Its name (empty = back)")? else {
                return same;
            };
            let name = if folder.is_empty() {
                name
            } else {
                format!("{folder}/{name}")
            };
            let r = link.post("/api/folder", json!({ "name": name }))?;
            ok(&format!("Created {}.", clean(text(&r, "path"))));
            same
        }
        "rename" => {
            let Some(name) = line(theme, "New name (empty = back)")? else {
                return same;
            };
            let body = json!({ "folder": folder, "name": name });
            moved(link.post("/api/folder/rename", body)?)
        }
        "move" => {
            let fits = |f: &str| f != folder && f != dir_of(folder) && !inside(f, folder);
            let Some(to) = pick::folder(link, theme, "Move it into", fits)? else {
                return same;
            };
            let body = json!({ "folder": folder, "into": or_root(&to) });
            moved(link.post("/api/folder/move", body)?)
        }
        "contents" => {
            let fits = |f: &str| f != folder && !inside(f, folder);
            let Some(to) = pick::folder(link, theme, "Move everything to", fits)? else {
                return same;
            };
            println!(
                "  Every note and folder in {} goes to {}. {} is then removed.",
                clean(folder),
                place(&to),
                clean(folder)
            );
            println!("  A name that is taken there gets a number.");
            if !yes(theme, "Move it all?")? {
                return same;
            }
            let body = json!({ "folder": folder, "into": or_root(&to) });
            let r = link.post("/api/folder/move-contents", body)?;
            let n = r["moved"].as_array().map_or(0, Vec::len);
            ok(&format!("{} moved to {}.", count(n, "thing"), place(&to)));
            Ok(to)
        }
        "about" => {
            let meta = link.get(&format!("/api/folder-meta?folder={}", pick::enc(folder)))?;
            if !text(&meta, "desc").is_empty() {
                println!("  Now: {}", clean(text(&meta, "desc")));
            }
            let ask = "What it is for; agents read it (- = nothing, empty = back)";
            let Some(d) = line(theme, ask)? else {
                return same;
            };
            let d = if d == "-" { "" } else { &d };
            link.post("/api/folder-meta", json!({ "folder": folder, "desc": d }))?;
            ok("Saved.");
            same
        }
        "pin" => pin(link, "folder", folder, !pinned).and(same),
        "privacy" => privacy::of(link, theme, folder, "folder").and(same),
        "delete" => delete(link, theme, folder, holds),
        _ => same,
    }
}

fn moved(r: Value) -> Result<String> {
    let to = text(&r, "to").to_string();
    ok(&format!(
        "It is {} now. Links to its notes follow.",
        clean(&to)
    ));
    Ok(to)
}

fn delete(link: &Link, theme: &ColorfulTheme, folder: &str, holds: usize) -> Result<String> {
    let same = Ok(folder.to_string());
    let up = dir_of(folder);
    let mut body = json!({ "folder": folder, "into": or_root(up) });
    println!("  Its folders go too. Other files in it, such as images, are deleted for good.");
    if holds > 0 {
        println!("  It holds {}. They are not lost:", count(holds, "note"));
        match act(
            theme,
            "What happens to them?",
            &[
                ("up", format!("Move them to {}", place(up))),
                ("other", "Move them to another folder".into()),
                ("trash", "Move them to the Trash".into()),
                ("back", "Back".into()),
            ],
        )? {
            "up" => {}
            "other" => {
                let fits = |f: &str| f != folder && !inside(f, folder);
                match pick::folder(link, theme, "Move them to", fits)? {
                    Some(f) => body["into"] = json!(or_root(&f)),
                    None => return same,
                }
            }
            "trash" => body = json!({ "folder": folder, "mode": "trash" }),
            _ => return same,
        }
    }
    if !yes(theme, &format!("Delete the folder {}?", clean(folder)))? {
        return same;
    }
    link.post("/api/delete-folder", body)?;
    ok("The folder is deleted.");
    Ok(up.to_string())
}

// ---------------------------------------------------------------------------
// Pins
// ---------------------------------------------------------------------------

fn pins(link: &Link) -> Result<Vec<Value>> {
    let v = link.get("/api/pins")?;
    Ok(v["pins"].as_array().cloned().unwrap_or_default())
}

pub(super) fn is_pinned(link: &Link, kind: &str, path: &str) -> Result<bool> {
    Ok(pins(link)?
        .iter()
        .any(|p| text(p, "kind") == kind && text(p, "path") == path))
}

pub(super) fn pin(link: &Link, kind: &str, path: &str, on: bool) -> Result<()> {
    let what = if on { "pin" } else { "unpin" };
    let body = json!({ "kind": kind, "path": path });
    link.post(&format!("/api/pins/{what}"), body)?;
    ok(if on {
        "Pinned. /pins shows it."
    } else {
        "Unpinned. It stays where it is."
    });
    Ok(())
}

/// `/pins`: open one, change their order.
pub(super) fn pinned(ctx: &Ctx, theme: &ColorfulTheme) -> Result<()> {
    pick::with(ctx, "Pins", |link| loop {
        let rows = pins(link)?;
        if rows.is_empty() {
            println!("Nothing is pinned. Pin what you use often; it shows in the browser too.");
        }
        let mut items: Vec<String> = rows
            .iter()
            .map(|p| {
                let path = text(p, "path");
                let gone = if p["missing"] == true {
                    "  not there any more"
                } else {
                    ""
                };
                let name = if text(p, "kind") == "folder" {
                    format!("{}/", clean(path))
                } else {
                    format!("{}  {}", title(path), style(clean(path)).dim())
                };
                format!("{name}{}", style(gone).yellow())
            })
            .collect();
        items.push("Pin a note".into());
        items.push("Pin a folder".into());
        items.push("Back".into());
        let last = items.len() - 1;
        let default = if rows.is_empty() { last } else { 0 };
        match pick::menu(theme, "Pinned", &items, default)? {
            Some(i) if i < rows.len() => tell(one_pin(link, theme, &rows, i)),
            Some(i) if i == rows.len() => {
                if let Some(p) = pick::note(link, theme, "")? {
                    tell(pin(link, "note", &p, true));
                }
            }
            Some(i) if i + 1 == last => {
                if let Some(f) = pick::folder(link, theme, "Pin which?", |f| !f.is_empty())? {
                    tell(pin(link, "folder", &f, true));
                }
            }
            _ => return Ok(()),
        }
    })
}

fn one_pin(link: &Link, theme: &ColorfulTheme, rows: &[Value], i: usize) -> Result<()> {
    let (kind, path) = (text(&rows[i], "kind"), text(&rows[i], "path"));
    let mut acts = Vec::new();
    if rows[i]["missing"] != true {
        acts.push(("open", "Open".to_string()));
    }
    if i > 0 {
        acts.push(("up", "Move up".into()));
        acts.push(("top", "Move to the top".into()));
    }
    if i + 1 < rows.len() {
        acts.push(("down", "Move down".into()));
    }
    acts.push(("off", "Unpin".into()));
    acts.push(("back", "Back".into()));
    let to = match act(theme, &title(path), &acts)? {
        "open" if kind == "folder" => return browse(link, theme, path),
        "open" => return notes::open(link, theme, path),
        "off" => return pin(link, kind, path, false),
        "up" => i - 1,
        "top" => 0,
        "down" => i + 1,
        _ => return Ok(()),
    };
    let mut list: Vec<Value> = rows
        .iter()
        .map(|p| json!({ "kind": p["kind"], "path": p["path"] }))
        .collect();
    let it = list.remove(i);
    list.insert(to, it);
    link.send("PUT", "/api/pins", json!({ "pins": list }))?;
    ok("Moved.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_comes_in_the_order_kept_for_it() {
        let meta = json!({"Root": {"sort": "title", "order": "desc"},
            "Work": {"sort": "created", "order": "asc"}});
        let of = |f: &str| kept_order(&meta, f).map(|(s, d, _)| order_words(&s, d));
        assert_eq!(of("Work/Deep").as_deref(), Some("Created, oldest first"));
        assert_eq!(of("Else").as_deref(), Some("Title, Z to A"));
        assert!(kept_order(&json!({}), "Work").is_none());
        let all = [
            json!({"path": "B/x.md", "name": "x", "title": "Week 10", "mtime": 5, "created": 1}),
            json!({"path": "a.md", "name": "a", "title": "Week 10", "mtime": 1, "created": 9}),
            json!({"path": "b.md", "name": "b", "title": "Week 2", "mtime": 2, "created": 3}),
        ];
        let mut subs = vec!["A".to_string(), "B".into()];
        let mut here: Vec<&Value> = all[1..].iter().collect();
        arrange(&mut subs, &mut here, &all, "updated", true);
        assert_eq!((subs[0].as_str(), text(here[0], "path")), ("B", "b.md"));
        arrange(&mut subs, &mut here, &all, "title", false);
        assert_eq!((subs[0].as_str(), text(here[0], "path")), ("A", "b.md"));
    }

    #[test]
    fn inside_means_below_not_beside() {
        assert!(inside("Work/Money/B.md", "Work") && inside("a.md", ""));
        assert!(!inside("Workshop/B.md", "Work") && !inside("Work", "Work"));
    }
}
