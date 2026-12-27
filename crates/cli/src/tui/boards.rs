//! `/boards` and `/due`: boards as text, one lane below the other. A board is a note whose
//! headings are lanes and whose list items are cards.

use super::approvals::{clean, text};
use super::link::Link;
use super::pick::{act, count, enc, line, or_root, tell, title, yes};
use super::{notes, pick};
use crate::{ok, Ctx};
use anyhow::{bail, Result};
use console::style;
use dialoguer::theme::ColorfulTheme;
use dialoguer::Input;
use serde_json::{json, Value};

/// Cards of a lane shown at first.
const FIRST: usize = 10;

fn rows(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

/// `/boards [PATH|new [TITLE]]`.
pub(super) fn run(ctx: &Ctx, theme: &ColorfulTheme, arg: Option<&str>) -> Result<()> {
    pick::with(ctx, "Boards", |link| {
        let arg = arg.unwrap_or("");
        if let Some(rest) = arg.strip_prefix("new") {
            if rest.is_empty() || rest.starts_with(' ') {
                return new(link, theme, rest.trim(), None);
            }
        }
        list(link, theme, &arg.to_lowercase())
    })
}

fn list(link: &Link, theme: &ColorfulTheme, words: &str) -> Result<()> {
    loop {
        let v = link.get("/api/kanban/boards")?;
        let mut boards: Vec<&Value> = rows(&v["boards"]).iter().collect();
        if boards.is_empty() {
            println!("No boards yet.");
        }
        if !words.is_empty() {
            let wanted = words.strip_suffix(".md").unwrap_or(words);
            boards.retain(|b| {
                text(b, "path").to_lowercase().contains(wanted)
                    || text(b, "title").to_lowercase().contains(wanted)
            });
            match boards.as_slice() {
                [] => {
                    println!(
                        "No board for {}. Type /boards to see them all.",
                        clean(words)
                    );
                    return Ok(());
                }
                [one] => return open(link, theme, text(one, "path")),
                _ => {}
            }
        }
        let mut items: Vec<String> = boards
            .iter()
            .map(|b| {
                let due = rows(&b["due"]).iter().filter_map(Value::as_str).min();
                let due = due.map_or(String::new(), |d| format!(", next due {}", clean(d)));
                let cards = b["cards"].as_u64().unwrap_or(0) as usize;
                let about = format!("{}, {} done{due}", count(cards, "card"), b["done"]);
                format!("{}  {}", clean(text(b, "title")), style(about).dim())
            })
            .collect();
        items.push("Cards that are due".into());
        items.push("A new board".into());
        items.push("Back".into());
        match pick::menu(theme, "Boards", &items, 0)? {
            Some(i) if i < boards.len() => tell(open(link, theme, text(boards[i], "path"))),
            Some(i) if i == boards.len() => tell(due_list(link, theme)),
            Some(i) if i == boards.len() + 1 => tell(new(link, theme, "", None)),
            _ => return Ok(()),
        }
    }
}

pub(super) fn new(
    link: &Link,
    theme: &ColorfulTheme,
    given: &str,
    folder: Option<&str>,
) -> Result<()> {
    let name = match given {
        "" => line(theme, "Name of the new board (empty = back)")?,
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
    let lanes = line(theme, "Its lanes (empty = To do, Doing, Done)")?.unwrap_or_default();
    let lanes: Vec<&str> = lanes
        .split(',')
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let mut args = json!({ "action": "create", "title": name, "folder": or_root(&folder) });
    if !lanes.is_empty() {
        args["lanes"] = json!(lanes);
    }
    let r = link.tool("kanban_board", args)?;
    ok(&format!("Created {}.", clean(text(&r, "path"))));
    open(link, theme, text(&r, "path"))
}

// ---------------------------------------------------------------------------
// One board
// ---------------------------------------------------------------------------

fn load(link: &Link, path: &str) -> Result<Value> {
    link.get(&format!("/api/kanban?path={}", enc(path)))
}

/// Make an edit. When the board changed meanwhile the server sends it as it is now, and the
/// edit is worked out again for that one: `op` says how, or `None` when it makes no sense there.
fn apply(link: &Link, b: &mut Value, op: impl Fn(&Value) -> Option<Value>) -> Result<()> {
    for _ in 0..5 {
        let Some(op) = op(b) else {
            bail!("someone else changed or removed that meanwhile");
        };
        let body = json!({ "path": b["path"], "version": b["version"], "op": op });
        let (code, r) = link.ask("/api/kanban", body)?;
        if code == 409 && r["board"].is_object() {
            *b = r["board"].clone();
            continue;
        }
        if code >= 300 {
            bail!("{}", text(&r, "error"));
        }
        *b = r;
        return Ok(());
    }
    bail!("the board keeps changing; try again in a moment")
}

/// The card `id`: the lane it is in, its place there, and itself.
fn find<'a>(b: &'a Value, id: &str) -> Option<(usize, usize, &'a Value)> {
    rows(&b["lanes"]).iter().enumerate().find_map(|(l, lane)| {
        let at = rows(&lane["cards"])
            .iter()
            .position(|c| text(c, "id") == id)?;
        Some((l, at, &lane["cards"][at]))
    })
}

/// Where the lane that was number `i` is now: it may have moved, and two can share a name.
fn lane_at(b: &Value, i: usize, name: &str) -> Option<usize> {
    let lanes = rows(&b["lanes"]);
    let is = |l: &Value| text(l, "title") == name;
    if lanes.get(i).is_some_and(is) {
        return Some(i);
    }
    lanes.iter().position(is)
}

/// An edit of the card `id`, as long as it is there.
fn on_card(id: &str, op: Value) -> impl Fn(&Value) -> Option<Value> {
    let id = id.to_string();
    move |b| {
        find(b, &id)?;
        let mut op = op.clone();
        op["card"] = json!(id);
        Some(op)
    }
}

/// An edit of a lane, wherever it is now.
fn on_lane(b: &Value, i: usize, op: Value) -> impl Fn(&Value) -> Option<Value> {
    let name = text(&b["lanes"][i], "title").to_string();
    move |b| {
        let mut op = op.clone();
        op["lane"] = json!(lane_at(b, i, &name)?);
        Some(op)
    }
}

fn card_row(c: &Value) -> String {
    let f = &c["fields"];
    let first = match text(f, "text").lines().next().unwrap_or("").trim() {
        "" => text(c, "title"),
        t => t,
    };
    let mut about = Vec::new();
    if !text(f, "date").is_empty() {
        about.push(
            format!("{} {}", text(f, "date"), text(f, "time"))
                .trim()
                .to_string(),
        );
    }
    let steps = rows(&c["checklist"]);
    if !steps.is_empty() {
        let done = steps.iter().filter(|s| s["done"] == true).count();
        about.push(format!("{done}/{}", steps.len()));
    }
    about.extend(
        rows(&f["tags"])
            .iter()
            .filter_map(Value::as_str)
            .map(|t| format!("#{}", t.trim_start_matches('#'))),
    );
    let mark = if c["checked"] == true { "[x]" } else { "[ ]" };
    let row = format!("{mark} {}", clean(first));
    if about.is_empty() {
        return row;
    }
    format!("{row}  {}", style(clean(&about.join(" · "))).dim())
}

fn lane_head(l: &Value) -> String {
    let n = rows(&l["cards"]).len();
    let max = l["max_items"].as_u64().unwrap_or(0) as usize;
    let mut about = match max {
        0 => count(n, "card"),
        m => format!("{n} of {m} cards"),
    };
    if max > 0 && n > max {
        about += ", over the limit";
    }
    if l["complete"] == true {
        about += ", cards here are done";
    }
    format!(
        "{}  {}",
        style(clean(text(l, "title"))).bold(),
        style(about).dim()
    )
}

fn show(theme: &ColorfulTheme, b: &Value, first: usize) -> Result<()> {
    let mut out = vec![
        String::new(),
        style(title(text(b, "path"))).bold().to_string(),
        format!("  {}", style(clean(text(b, "path"))).dim()),
    ];
    for l in rows(&b["lanes"]) {
        out.push(String::new());
        out.push(format!("  {}", lane_head(l)));
        let cards = rows(&l["cards"]);
        out.extend(
            cards
                .iter()
                .take(first)
                .map(|c| format!("    {}", card_row(c))),
        );
        if cards.len() > first {
            let more = format!("and {} more", cards.len() - first);
            out.push(format!("    {}", style(more).dim()));
        }
    }
    out.push(String::new());
    pick::page(theme, &out)
}

pub(super) fn open(link: &Link, theme: &ColorfulTheme, path: &str) -> Result<()> {
    let mut b = load(link, path)?;
    show(theme, &b, FIRST)?;
    loop {
        let lanes = rows(&b["lanes"]).len();
        let archived = rows(&b["archive"]).len();
        let mut items: Vec<String> = rows(&b["lanes"]).iter().map(lane_head).collect();
        items.push("Add a lane".into());
        items.push("Show every card".into());
        items.push("Find a card".into());
        items.push(format!("Archive  {}", style(archived).dim()));
        items.push("Rename, move, privacy and more".into());
        items.push("Back".into());
        let last = items.len() - 1;
        let picked = pick::menu(theme, &title(text(&b, "path")), &items, last)?;
        let done = match picked {
            Some(i) if i < lanes => lane(link, theme, &mut b, i),
            Some(i) if i == last => return Ok(()),
            Some(i) => match i - lanes {
                0 => add_lane(link, theme, &mut b),
                1 => load(link, path).and_then(|now| {
                    b = now;
                    show(theme, &b, usize::MAX)
                }),
                2 => search(link, theme, &mut b),
                3 => archive(link, theme, &mut b),
                // It is a note too, and may be somewhere else afterwards.
                _ => return notes::manage(link, theme, path),
            },
            None => return Ok(()),
        };
        tell(done);
    }
}

fn add_lane(link: &Link, theme: &ColorfulTheme, b: &mut Value) -> Result<()> {
    if let Some(name) = line(theme, "Name of the lane (empty = back)")? {
        let op = json!({ "type": "add_lane", "title": name });
        apply(link, b, |_| Some(op.clone()))?;
        ok("Lane added.");
    }
    Ok(())
}

fn search(link: &Link, theme: &ColorfulTheme, b: &mut Value) -> Result<()> {
    let Some(words) = line(theme, "Words on the card (empty = back)")? else {
        return Ok(());
    };
    let words = words.to_lowercase();
    let hits: Vec<Value> = rows(&b["lanes"])
        .iter()
        .flat_map(|l| rows(&l["cards"]))
        .filter(|c| text(c, "text").to_lowercase().contains(&words))
        .cloned()
        .collect();
    if hits.is_empty() {
        println!("No card says that.");
        return Ok(());
    }
    let mut items: Vec<String> = hits.iter().map(card_row).collect();
    items.push("Back".into());
    match pick::menu(theme, &count(hits.len(), "card"), &items, 0)?.and_then(|i| hits.get(i)) {
        Some(c) => card(link, theme, b, text(c, "id")),
        None => Ok(()),
    }
}

fn archive(link: &Link, theme: &ColorfulTheme, b: &mut Value) -> Result<()> {
    loop {
        let cards = rows(&b["archive"]).to_vec();
        if cards.is_empty() {
            println!("The archive is empty.");
            return Ok(());
        }
        let mut items: Vec<String> = cards.iter().map(card_row).collect();
        items.push("Back".into());
        let picked = pick::menu(theme, "Archive", &items, 0)?.and_then(|i| cards.get(i));
        let Some(c) = picked else { return Ok(()) };
        let id = text(c, "id").to_string();
        // Still in the archive; its lane may be gone, then the first one takes it.
        let there = |b: &Value| rows(&b["archive"]).iter().any(|c| text(c, "id") == id);
        let from = text(c, "archived_from").to_string();
        let what = act(
            theme,
            &card_row(c),
            &[
                ("restore", "Bring it back".into()),
                ("delete", "Delete it".into()),
                ("back", "Back".into()),
            ],
        )?;
        if what == "delete" && !yes(theme, "Delete this card?")? {
            continue;
        }
        let kind = match what {
            "restore" => "restore_card",
            "delete" => "delete_card",
            _ => continue,
        };
        apply(link, b, |b| {
            there(b).then(|| {
                let mut op = json!({ "type": kind, "card": id });
                if let Some(i) = lane_at(b, usize::MAX, &from) {
                    op["lane"] = json!(i);
                }
                op
            })
        })?;
        ok(if kind == "restore_card" {
            "It is back on the board."
        } else {
            "Deleted."
        });
    }
}

// ---------------------------------------------------------------------------
// One lane
// ---------------------------------------------------------------------------

fn lane(link: &Link, theme: &ColorfulTheme, b: &mut Value, at: usize) -> Result<()> {
    let mut at = at;
    loop {
        let Some(l) = b["lanes"].get(at).cloned() else {
            return Ok(());
        };
        let cards = rows(&l["cards"]);
        let mut items = vec!["Add a card".to_string()];
        items.extend(cards.iter().map(card_row));
        items.push("Change this lane".into());
        items.push("Back".into());
        let default = usize::from(!cards.is_empty());
        let done = match pick::menu(theme, &lane_head(&l), &items, default)? {
            Some(0) => add_card(link, theme, b, at),
            Some(i) if i <= cards.len() => card(link, theme, b, text(&cards[i - 1], "id")),
            Some(i) if i == cards.len() + 1 => match change_lane(link, theme, b, at) {
                Ok(Some(now)) => {
                    at = now;
                    Ok(())
                }
                Ok(None) => return Ok(()),
                Err(e) => Err(e),
            },
            _ => return Ok(()),
        };
        tell(done);
        // Others may have moved it.
        match lane_at(b, at, text(&l, "title")) {
            Some(i) => at = i,
            None if b["lanes"].get(at).is_none() => return Ok(()),
            None => {}
        }
    }
}

fn add_card(link: &Link, theme: &ColorfulTheme, b: &mut Value, at: usize) -> Result<()> {
    let Some(words) = line(theme, "What the card says (empty = back)")? else {
        return Ok(());
    };
    let date = ask_date(theme, "Due")?.unwrap_or_default();
    let op = json!({ "type": "add_card", "text": words, "date": date });
    let op = on_lane(b, at, op);
    apply(link, b, op)?;
    ok("Card added.");
    Ok(())
}

/// A day, checked by its shape; the server checks it is a real one. `None` = left empty.
fn ask_date(theme: &ColorfulTheme, what: &str) -> Result<Option<String>> {
    let s: String = Input::with_theme(theme)
        .with_prompt(format!("{what} (such as 2027-01-31, empty = none)"))
        .allow_empty(true)
        .validate_with(|s: &String| match s.trim() {
            "" => Ok(()),
            d if is_day(d) => Ok(()),
            _ => Err("Write it as 2027-01-31"),
        })
        .interact_text()?;
    Ok(Some(s.trim().to_string()).filter(|s| !s.is_empty()))
}

fn is_day(s: &str) -> bool {
    let p: Vec<Option<u32>> = s
        .split('-')
        .map(|x| x.parse().ok().filter(|_| x.len() == 2 || x.len() == 4))
        .collect();
    matches!(p[..], [Some(_), Some(1..=12), Some(1..=31)]) && s.len() == 10
}

/// Where the lane is afterwards; `None` when it is gone.
fn change_lane(
    link: &Link,
    theme: &ColorfulTheme,
    b: &mut Value,
    at: usize,
) -> Result<Option<usize>> {
    let l = b["lanes"][at].clone();
    let n = rows(&l["cards"]).len();
    let last = rows(&b["lanes"]).len() - 1;
    let mut acts = vec![("rename", "Rename".to_string())];
    if at > 0 {
        acts.push(("up", "Move it before the one above".into()));
    }
    if at < last {
        acts.push(("down", "Move it after the one below".into()));
    }
    acts.push(("limit", "Most cards it should hold".into()));
    if n > 0 {
        acts.push(("archive", format!("Archive {}", count(n, "card"))));
        acts.push(("clear", format!("Delete {}", count(n, "card"))));
    }
    acts.push(("delete", "Delete this lane".into()));
    acts.push(("back", "Back".into()));
    let mut go = |op: Value| {
        let op = on_lane(b, at, op);
        apply(link, b, op)
    };
    match act(theme, &clean(text(&l, "title")), &acts)? {
        "rename" => {
            if let Some(name) = line(theme, "New name (empty = back)")? {
                go(json!({ "type": "rename_lane", "title": name }))?;
                ok("Renamed.");
            }
        }
        k @ ("up" | "down") => {
            let to = if k == "up" { at - 1 } else { at + 1 };
            go(json!({ "type": "move_lane", "position": to }))?;
            ok("Moved.");
            return Ok(Some(to));
        }
        "limit" => {
            let Some(max) = line(theme, "A number (0 = no limit, empty = back)")? else {
                return Ok(Some(at));
            };
            let Ok(max) = max.parse::<u64>() else {
                bail!("that is not a number");
            };
            go(json!({ "type": "set_lane_limit", "max": max }))?;
            ok("Saved.");
        }
        "archive" => {
            if yes(theme, &format!("Archive {}?", count(n, "card")))? {
                go(json!({ "type": "archive_lane_cards" }))?;
                ok("They are in the archive of this board.");
            }
        }
        "clear" => {
            if yes(theme, &format!("Delete {}?", count(n, "card")))? {
                go(json!({ "type": "clear_lane" }))?;
                ok("Deleted.");
            }
        }
        "delete" => {
            let question = match n {
                0 => "Delete this lane?".to_string(),
                n => format!("Archive {} and delete the lane?", count(n, "card")),
            };
            if !yes(theme, &question)? {
                return Ok(Some(at));
            }
            if n > 0 {
                go(json!({ "type": "archive_lane_cards" }))?;
            }
            go(json!({ "type": "delete_lane" }))?;
            ok("The lane is deleted.");
            return Ok(None);
        }
        _ => {}
    }
    Ok(Some(at))
}

// ---------------------------------------------------------------------------
// One card
// ---------------------------------------------------------------------------

fn show_card(b: &Value, l: usize, c: &Value) {
    let f = &c["fields"];
    println!();
    let mut body = pick::markdown(text(f, "text")).into_iter();
    if let Some(head) = body.next() {
        println!("{}", style(head.trim_start()).bold());
    }
    body.for_each(|l| println!("{l}"));
    let place = format!(
        "{} · {}{}",
        title(text(b, "path")),
        clean(text(&b["lanes"][l], "title")),
        if c["checked"] == true { " · done" } else { "" }
    );
    println!("  {}", style(place).dim());
    let words = |k: &str| {
        let all: Vec<String> = rows(&f[k])
            .iter()
            .filter_map(Value::as_str)
            .map(clean)
            .collect();
        all.join(", ")
    };
    let due = format!("{} {}", text(f, "date"), text(f, "time"));
    for (label, value) in [
        ("Due", clean(due.trim())),
        ("Tags", words("tags")),
        ("Links", words("links")),
    ] {
        if !value.is_empty() {
            println!("  {}  {value}", style(label).dim());
        }
    }
    for s in rows(&c["checklist"]) {
        let mark = if s["done"] == true { "[x]" } else { "[ ]" };
        println!("  {mark} {}", clean(text(s, "text")));
    }
    println!();
}

/// Read a card and change it until the owner goes back, or it leaves the board.
fn card(link: &Link, theme: &ColorfulTheme, b: &mut Value, id: &str) -> Result<()> {
    let mut id = id.to_string();
    let mut again = true;
    loop {
        let Some((l, at, c)) = find(b, &id) else {
            bail!("someone else changed or removed that card meanwhile");
        };
        let c = c.clone();
        if std::mem::take(&mut again) {
            show_card(b, l, &c);
        }
        let done = c["checked"] == true;
        let in_lane = rows(&b["lanes"][l]["cards"]).len();
        let mut acts = vec![(
            "tick",
            if done {
                "Mark as not done"
            } else {
                "Mark as done"
            }
            .to_string(),
        )];
        acts.push(("lane", "Move to another lane".into()));
        if at > 0 {
            acts.push(("up", "Move up".into()));
        }
        if at + 1 < in_lane {
            acts.push(("down", "Move down".into()));
        }
        acts.extend([
            ("text", "Change the text".to_string()),
            ("date", "Change the date".into()),
            ("tags", "Change the tags".into()),
            ("steps", "Checklist".into()),
            ("copy", "Duplicate".into()),
            ("archive", "Archive".into()),
            ("delete", "Delete".into()),
            ("back", "Back".into()),
        ]);
        let picked = act(theme, "This card", &acts)?;
        let op = match picked {
            "tick" => Ok(Some(json!({ "type": "update_card", "checked": !done }))),
            "lane" => pick_lane(theme, b, l),
            "up" => Ok(Some(
                json!({ "type": "move_card", "lane": l, "position": at - 1 }),
            )),
            "down" => Ok(Some(
                json!({ "type": "move_card", "lane": l, "position": at + 1 }),
            )),
            "text" => edit_text(theme, text(&c["fields"], "text")),
            "date" => {
                let time = text(&c["fields"], "time").to_string();
                ask_date(theme, "Due").map(|d| {
                    let time = if d.is_some() { time } else { String::new() };
                    let date = d.unwrap_or_default();
                    Some(json!({ "type": "edit_card", "date": date, "time": time }))
                })
            }
            "tags" => {
                let ask = "All its tags, with commas (- = none, empty = back)";
                line(theme, ask)
                    .map(|t| t.map(|t| json!({ "type": "edit_card", "tags": split(&t) })))
            }
            "steps" => steps(theme, rows(&c["checklist"])),
            "copy" => Ok(Some(json!({ "type": "duplicate_card" }))),
            "archive" => Ok(Some(json!({ "type": "archive_card" }))),
            "delete" => {
                yes(theme, "Delete this card?").map(|y| y.then(|| json!({ "type": "delete_card" })))
            }
            _ => return Ok(()),
        };
        let made = match op {
            Ok(Some(op)) => {
                // A lane is found by its name again when the board changed.
                let to = op["lane"].as_u64().map(|i| i as usize);
                let name = to.map(|i| text(&b["lanes"][i], "title").to_string());
                let edit = on_card(&id, op);
                apply(link, b, |b| {
                    let mut op = edit(b)?;
                    if let (Some(i), Some(name)) = (to, &name) {
                        op["lane"] = json!(lane_at(b, i, name)?);
                    }
                    Some(op)
                })
            }
            Ok(None) => continue,
            Err(e) => Err(e),
        };
        if let Err(e) = made {
            tell(Err(e));
            if find(b, &id).is_none() {
                return Ok(());
            }
            continue;
        }
        ok(match picked {
            "tick" if done => "Not done.",
            "tick" => "Done.",
            "archive" => "Archived.",
            "delete" => "Deleted.",
            "copy" => "Copied just below.",
            "lane" | "up" | "down" => "Moved.",
            _ => "Saved.",
        });
        match picked {
            "archive" | "delete" => return Ok(()),
            // The copy is the server's answer; stay on the first one.
            "copy" => {}
            _ => {
                if let Some(now) = b["card"].as_str() {
                    id = now.to_string();
                }
            }
        }
        again = !matches!(picked, "tick" | "up" | "down" | "copy");
    }
}

fn split(tags: &str) -> Vec<String> {
    tags.split(',')
        .map(|t| t.trim().trim_start_matches('#').to_string())
        .filter(|t| !t.is_empty() && t != "-")
        .collect()
}

fn pick_lane(theme: &ColorfulTheme, b: &Value, now: usize) -> Result<Option<Value>> {
    let others: Vec<usize> = (0..rows(&b["lanes"]).len()).filter(|i| *i != now).collect();
    let mut items: Vec<String> = others.iter().map(|i| lane_head(&b["lanes"][*i])).collect();
    items.push("Back".into());
    let picked = pick::menu(theme, "Move it to", &items, 0)?;
    Ok(picked
        .and_then(|i| others.get(i))
        .map(|i| json!({ "type": "move_card", "lane": i })))
}

/// One line is typed here; a longer text opens in the editor.
fn edit_text(theme: &ColorfulTheme, now: &str) -> Result<Option<Value>> {
    let new = if now.contains('\n') || now.chars().count() > 50 {
        pick::edit(now)?.map(|t| t.trim_end().to_string())
    } else {
        let s: String = Input::with_theme(theme)
            .with_prompt("Text")
            .with_initial_text(clean(now))
            .allow_empty(true)
            .interact_text()?;
        Some(s.trim().to_string())
    };
    Ok(new
        .filter(|t| !t.is_empty() && t != now)
        .map(|t| json!({ "type": "edit_card", "text": t })))
}

/// Tick a step, or add one.
fn steps(theme: &ColorfulTheme, now: &[Value]) -> Result<Option<Value>> {
    let mut list = now.to_vec();
    let mut items: Vec<String> = now
        .iter()
        .map(|s| {
            let mark = if s["done"] == true { "[x]" } else { "[ ]" };
            format!("{mark} {}", clean(text(s, "text")))
        })
        .collect();
    items.push("Add a step".into());
    items.push("Back".into());
    let prompt = "Checklist (pick a step to tick it)";
    match pick::menu(theme, prompt, &items, now.len())? {
        Some(i) if i < now.len() => list[i]["done"] = json!(now[i]["done"] != true),
        Some(i) if i == now.len() => match line(theme, "The step (empty = back)")? {
            Some(s) => list.push(json!({ "text": s, "done": false })),
            None => return Ok(None),
        },
        _ => return Ok(None),
    }
    Ok(Some(json!({ "type": "edit_card", "checklist": list })))
}

// ---------------------------------------------------------------------------
// Due
// ---------------------------------------------------------------------------

/// `/due`: open cards that are late, for today, or for the next 7 days.
pub(super) fn due(ctx: &Ctx, theme: &ColorfulTheme) -> Result<()> {
    pick::with(ctx, "Due cards", |link| due_list(link, theme))
}

fn due_list(link: &Link, theme: &ColorfulTheme) -> Result<()> {
    loop {
        let v = link.get("/api/kanban/due?days=7")?;
        let mut cards: Vec<&Value> = Vec::new();
        let mut items: Vec<String> = Vec::new();
        for (key, when) in [
            ("overdue", "late"),
            ("due_today", "today"),
            ("upcoming", ""),
        ] {
            for c in rows(&v[key]) {
                let day = match when {
                    "" => clean(text(c, "date")),
                    "today" => "today".into(),
                    w => format!("{w}, {}", clean(text(c, "date"))),
                };
                let day = match when {
                    "late" => style(day).red(),
                    "today" => style(day).yellow(),
                    _ => style(day).dim(),
                };
                let from = format!("{} / {}", text(c, "board_title"), text(c, "lane"));
                items.push(format!(
                    "{}  {day}  {}",
                    clean(text(c, "title")),
                    style(clean(&from)).dim()
                ));
                cards.push(c);
            }
        }
        if cards.is_empty() {
            println!("No card is due in the next 7 days.");
            return Ok(());
        }
        items.push("Back".into());
        let n = |k: &str| v["counts"][k].as_u64().unwrap_or(0);
        let prompt = format!(
            "{} late, {} today, {} in the next 7 days",
            n("overdue"),
            n("today"),
            n("upcoming")
        );
        let Some(c) = pick::menu(theme, &prompt, &items, 0)?.and_then(|i| cards.get(i)) else {
            return Ok(());
        };
        let one = load(link, text(c, "board"))
            .and_then(|mut b| card(link, theme, &mut b, text(c, "card")));
        tell(one);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board() -> Value {
        json!({ "lanes": [
            { "title": "To do", "cards": [{ "id": "a" }, { "id": "b" }] },
            { "title": "Done", "cards": [] },
        ] })
    }

    #[test]
    fn an_edit_finds_its_card_and_lane_on_a_newer_board() {
        let old = board();
        let op = on_lane(&old, 1, json!({ "type": "clear_lane" }));
        let newer = json!({ "lanes": [old["lanes"][1], old["lanes"][0]] });
        assert_eq!(op(&newer).unwrap()["lane"], 0);
        assert!(op(&json!({ "lanes": [] })).is_none());
        let op = on_card("b", json!({ "type": "delete_card" }));
        assert_eq!(op(&newer).unwrap()["card"], "b");
        assert_eq!(find(&newer, "b").map(|f| (f.0, f.1)), Some((1, 1)));
        assert!(on_card("z", json!({}))(&newer).is_none());
    }

    #[test]
    fn a_card_is_one_line() {
        let c = json!({
            "checked": true,
            "fields": { "text": "Call\nthem", "date": "2027-01-02", "time": "09:30", "tags": ["x"] },
            "checklist": [{ "done": true }, { "done": false }],
        });
        let row = card_row(&c);
        let row = console::strip_ansi_codes(&row);
        assert_eq!(row, "[x] Call  2027-01-02 09:30 · 1/2 · #x");
        assert_eq!(split("#a, b ,-,"), ["a", "b"]);
    }

    #[test]
    fn a_day_is_written_one_way() {
        assert!(is_day("2027-01-31"));
        for d in ["2027-13-01", "31-01-2027", "2027-1-3", "tomorrow"] {
            assert!(!is_day(d), "{d}");
        }
    }
}
