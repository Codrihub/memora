//! `/activity ai`: what agents and Mnemo read, changed and tried, in plain words, as on the
//! Activity page in the browser; with the text of a change, and the way back to before it.

use super::approvals::{change_lines, clean, text};
use super::jobs::{choose, rows, sure, with_link};
use super::link::Link;
use super::pick::{enc, page, title};
use crate::{ok, Ctx};
use anyhow::Result;
use console::style;
use dialoguer::theme::ColorfulTheme;
use dialoguer::Select;
use serde_json::{json, Value};

/// Entries offered in the list, newest first.
const SHOWN: usize = 200;

/// What `/activity ai …` asks for.
#[derive(Debug, PartialEq)]
struct Want {
    range: String,
    refused: bool,
    who: String,
}

fn parse(arg: &str) -> Want {
    let mut w = Want {
        range: "today".into(),
        refused: false,
        who: String::new(),
    };
    let mut name = Vec::new();
    for x in arg.split_whitespace() {
        let days = x.strip_suffix('d').and_then(|n| n.parse::<u32>().ok());
        match x {
            _ if days.is_some() || matches!(x, "today" | "yesterday" | "all") => w.range = x.into(),
            "refused" => w.refused = true,
            _ => name.push(x),
        }
    }
    w.who = name.join(" ");
    w
}

/// `/activity ai [AGENT] [refused] [today|yesterday|7d|all]`.
pub(super) fn run(ctx: &Ctx, theme: &ColorfulTheme, arg: &str) -> Result<()> {
    let mut want = parse(arg);
    with_link(ctx, "Activity", |link| {
        if !want.who.is_empty() {
            want.who = agent_name(link, &want.who)?;
        }
        show(link, theme, &want)
    })
}

/// The agent meant by `who`, however it is written.
fn agent_name(link: &Link, who: &str) -> Result<String> {
    let low = who.to_lowercase();
    let mut names: Vec<String> = rows(&link.get("/api/keys")?["keys"])
        .iter()
        .map(|k| text(k, "name").to_string())
        .collect();
    names.push("Mnemo".into());
    let is = |f: &dyn Fn(&str) -> bool| names.iter().find(|n| f(&n.to_lowercase())).cloned();
    Ok(is(&|n| n == low)
        .or_else(|| is(&|n| n.starts_with(&low)))
        .unwrap_or_else(|| who.to_string()))
}

/// The calls of agents in `range`, newest first.
pub(super) fn calls(link: &Link, range: &str, who: &str) -> Result<Vec<Value>> {
    let v = link.get(&format!(
        "/api/logs?range={}&actor={}&limit=2000",
        enc(range),
        enc(who)
    ))?;
    Ok(rows(&v["events"])
        .into_iter()
        .filter(|e| e["type"] == "ai_activity" && e["phase"] == "start")
        .collect())
}

fn show(link: &Link, theme: &ColorfulTheme, want: &Want) -> Result<()> {
    let mut list = calls(link, &want.range, &want.who)?;
    if want.refused {
        list.retain(|e| e["refused"] == true);
    }
    let when = match want.range.as_str() {
        "today" => "today".to_string(),
        "yesterday" => "yesterday".into(),
        "all" => "since the log began".into(),
        r => format!("in the last {} days", r.trim_end_matches('d')),
    };
    let who = if want.who.is_empty() {
        "Agents".to_string()
    } else {
        clean(&want.who)
    };
    println!("{} {}", style(who).bold(), style(&when).dim());
    if list.is_empty() {
        println!(
            "  {}",
            if want.refused {
                "Nothing was refused."
            } else {
                "Nothing happened."
            }
        );
        println!(
            "  {}",
            style("Longer: /activity ai 7d. One agent: /activity ai NAME.").dim()
        );
        return Ok(());
    }
    for l in summary(&list) {
        println!("  {l}");
    }
    println!();
    let mut items: Vec<String> = list
        .iter()
        .take(SHOWN)
        .map(|e| line_of(e, want.range == "today", want.who.is_empty()))
        .collect();
    items.push("Back".into());
    let mut at = 0;
    loop {
        let Some(i) = Select::with_theme(theme)
            .with_prompt("Newest first; pick one to see more")
            .items(&items)
            .default(at)
            .max_length(15)
            .interact_opt()?
        else {
            return Ok(());
        };
        if i + 1 == items.len() {
            return Ok(());
        }
        at = i;
        one(link, theme, &list[i])?;
    }
}

/// "Laptop  12 looks · 3 changes · 1 refused", the busiest first.
fn summary(list: &[Value]) -> Vec<String> {
    let mut by: Vec<(&str, [usize; 4])> = Vec::new();
    for e in list {
        let name = text(e, "actor");
        let at = by.iter().position(|b| b.0 == name).unwrap_or_else(|| {
            by.push((name, [0; 4]));
            by.len() - 1
        });
        let kind = if e["refused"] == true {
            2
        } else if e["ok"] == false {
            3
        } else {
            usize::from(!memora_mcp::activity::is_read_only(text(e, "action")))
        };
        by[at].1[kind] += 1;
    }
    by.sort_by_key(|b| std::cmp::Reverse(b.1.iter().sum::<usize>()));
    by.iter()
        .map(|(name, n)| {
            let words = [
                ("look", "looks"),
                ("change", "changes"),
                ("refused", "refused"),
                ("did not work", "did not work"),
            ];
            let parts: Vec<String> = n
                .iter()
                .zip(words)
                .filter(|(n, _)| **n > 0)
                .map(|(n, w)| format!("{n} {}", if *n == 1 { w.0 } else { w.1 }))
                .collect();
            format!(
                "{:<20} {}",
                console::truncate_str(&clean(name), 20, "…"),
                parts.join(" · ")
            )
        })
        .collect()
}

/// `2026-12-26T13:20:20+09:00` as `13:20`, with the day in front when it matters.
fn clock(e: &Value, today: bool) -> String {
    let t = text(e, "time");
    let (day, time) = (t.get(5..10).unwrap_or(""), t.get(11..16).unwrap_or(""));
    if today {
        clean(time)
    } else {
        clean(&format!("{day} {time}"))
    }
}

fn line_of(e: &Value, today: bool, name: bool) -> String {
    let (mark, said) = (
        if e["refused"] == true {
            style("✗").red()
        } else if e["ok"] == false {
            style("!").yellow()
        } else if memora_mcp::activity::is_read_only(text(e, "action")) {
            style("·").dim()
        } else {
            style("+").green()
        },
        sentence(e),
    );
    let who = if name {
        format!("{} ", clean(text(e, "actor")))
    } else {
        String::new()
    };
    format!("{} {mark} {who}{said}", style(clock(e, today)).dim())
}

fn paths(e: &Value) -> Vec<String> {
    rows(&e["paths"])
        .iter()
        .filter_map(|p| p.as_str().map(str::to_string))
        .collect()
}

/// "read Launch plan", "tried to create Budget, but can only read".
pub(super) fn sentence(e: &Value) -> String {
    let p = paths(e);
    let label = clean(text(e, "label"));
    let own_label = !label.is_empty() && !p.contains(&label);
    let note = p
        .first()
        .map(|x| title(x))
        .or_else(|| own_label.then(|| title(&label)));
    if e["ok"] == false {
        let what = tried(text(e, "action"), note.as_deref());
        if e["refused"] != true {
            return format!("tried to {what}, but it did not work");
        }
        let why = text(e, "error");
        let why = if why.contains("'write' scope") {
            "can only read"
        } else if why.contains("'admin' scope") {
            "does not have full control"
        } else if why.contains("disabled on this server") {
            "that is switched off on this server"
        } else if why.contains("not allowed") {
            "is not allowed to"
        } else {
            "was refused"
        };
        return format!("tried to {what}, but {why}");
    }
    let n = |one: &str, some: &str| match &note {
        Some(x) => one.replace("{}", x),
        None => some.to_string(),
    };
    let quoted = || {
        let q = console::truncate_str(&label, 60, "…").into_owned();
        let found = e["count"].as_u64().map_or(String::new(), |c| {
            format!(" ({c} result{})", if c == 1 { "" } else { "s" })
        });
        format!("“{q}”{found}")
    };
    match text(e, "action") {
        "create_memory" | "duplicate_memory" | "template_create" | "import_memory" => {
            n("created {}", "created a note")
        }
        "batch_create" => match p.len() {
            0 | 1 => n("created {}", "created notes"),
            k => format!("created {k} notes"),
        },
        "create_folder" => format!("created the folder {label}"),
        "save_memory" | "patch_memory" => n("edited {}", "edited a note"),
        "add_tags" | "remove_tags" | "set_tags" => n("changed the tags of {}", "changed tags"),
        "rename_tag" | "merge_tag" => format!("renamed the tag {label}"),
        "bulk_replace" => format!("replaced text in {} notes", p.len()),
        "merge_memory" => n("merged notes into {}", "merged notes"),
        "restore_memory" => n(
            "brought back an earlier version of {}",
            "brought back a version",
        ),
        "mention_agent" => n("left a message in {}", "left a message for another agent"),
        "kanban_add_card" => n("added a card to the board {}", "added a card to a board"),
        "kanban_embed" => n("put a board in {}", "put a board in a note"),
        "kanban_move_card" | "kanban_update_card" | "kanban_card" | "kanban_lane"
        | "kanban_board" => n("changed the board {}", "changed a board"),
        "move_memory" | "rename_memory" => match p.get(1) {
            Some(to) => format!("moved {} to {}", title(&p[0]), clean(to)),
            None => n("moved {}", "moved a note"),
        },
        "rename_folder" | "move_folder" | "move_folder_contents" => {
            format!("moved the folder {label}")
        }
        "set_folder_meta" if e["sort"].as_str().is_some_and(|s| !s.is_empty()) => format!(
            "sorted the folder {label} by {}{}",
            match text(e, "sort") {
                "updated" => "last change",
                "created" => "creation",
                "name" => "file name",
                other => other,
            },
            match text(e, "order") {
                "asc" => " (ascending)",
                "desc" => " (descending)",
                _ => "",
            }
        ),
        "set_folder_meta" => format!("changed the details of the folder {label}"),
        "soft_delete" | "bulk_delete" if p.len() > 1 => {
            format!("moved {} notes to the Trash", p.len())
        }
        "soft_delete" | "bulk_delete" => n("moved {} to the Trash", "moved notes to the Trash"),
        "delete_folder" => format!("deleted the folder {label}"),
        "delete_memory" => n("deleted {}", "deleted a note"),
        "restore_trash" => n("brought back {} from the Trash", "brought back a note"),
        "pin" => n("pinned {}", "pinned something"),
        "unpin" => n("unpinned {}", "unpinned something"),
        "search_memory" | "query_memory" | "search_logs" if own_label => {
            format!("searched {}", quoted())
        }
        "search_by_tag" if own_label => format!("looked for the tag {}", quoted()),
        "find_similar" => n("looked for notes like {}", "looked for similar notes"),
        "read_memory" => n("read {}", "read a note"),
        "kanban_get_board" => n("read the board {}", "read a board"),
        "kanban_list_boards" | "kanban_due" => "looked at your boards".into(),
        "list_tags" | "get_tags" => "looked at your tags".into(),
        "list_folders" | "folder_stats" => "looked at your folders".into(),
        "get_history" | "get_note_at" | "diff" => {
            n("looked at the history of {}", "looked at a history")
        }
        "ask_approval" => n("asked to change {}", "asked to change something"),
        "withdraw_approval" => "took back a change that waited".into(),
        "list_approvals" => "checked on the changes it asked for".into(),
        "lock_node" => n("reserved {} while it works on it", "reserved a note"),
        "release_lock" => n("let go of {}", "let go of a note"),
        a if a.starts_with("privacy_") && !memora_mcp::activity::is_read_only(a) => {
            "changed who can see what".into()
        }
        a if a.starts_with("admin_") && !memora_mcp::activity::is_read_only(a) => {
            "changed a server setting".into()
        }
        a if memora_mcp::activity::is_read_only(a) => match p.first() {
            Some(x) => format!("looked at {}", title(x)),
            None => "looked through your notes".into(),
        },
        _ => n("worked on {}", "did something in your notes"),
    }
}

/// "create Budget": what an agent wanted, for a call that did not go through.
fn tried(action: &str, note: Option<&str>) -> String {
    let (verb, some) = match action {
        "create_memory" | "batch_create" | "duplicate_memory" | "create_folder" => {
            ("create", "a note")
        }
        "move_memory" | "rename_memory" | "move_folder" | "rename_folder" => ("move", "a note"),
        "soft_delete" | "bulk_delete" | "delete_folder" | "delete_memory" => ("delete", "notes"),
        a if a.starts_with("search") || a.starts_with("query") => {
            return note.map_or("search your notes".into(), |n| format!("search “{n}”"))
        }
        a if a.starts_with("admin_") || a.starts_with("privacy_") => {
            return "change a server setting".into()
        }
        a if memora_mcp::activity::is_read_only(a) => ("read", "your notes"),
        _ => ("change", "your notes"),
    };
    format!("{verb} {}", note.unwrap_or(some))
}

fn one(link: &Link, theme: &ColorfulTheme, e: &Value) -> Result<()> {
    println!(
        "\n{} {}",
        style(clean(text(e, "actor"))).bold(),
        sentence(e)
    );
    let say = |k: &str, v: String| {
        if !v.is_empty() {
            println!("  {} {v}", style(format!("{k:<6}")).dim());
        }
    };
    say(
        "when",
        clean(
            &text(e, "time")
                .replace('T', " ")
                .chars()
                .take(19)
                .collect::<String>(),
        ),
    );
    say("tool", clean(text(e, "action")));
    say("for", clean(text(e, "for")));
    say("why", clean(text(e, "error")));
    let notes = paths(e);
    for (i, p) in notes.iter().enumerate() {
        say(if i == 0 { "notes" } else { "" }, clean(p));
    }
    println!();
    if e["ok"] == false || memora_mcp::activity::is_read_only(text(e, "action")) {
        return Ok(());
    }
    for p in &notes {
        if let Err(why) = changed(link, theme, e, p) {
            // Without version history there is no text to show, and the entry still stands.
            println!("  {}", style(clean(&format!("{why:#}"))).dim());
            break;
        }
    }
    Ok(())
}

/// What the call changed in `path`, from the note's version history, and the way back.
fn changed(link: &Link, theme: &ColorfulTheme, e: &Value, path: &str) -> Result<()> {
    let q = enc(path);
    let v = link.get(&format!("/api/history?path={q}&limit=100"))?;
    let list = rows(&v["versions"]);
    let at = e["_ts"].as_f64().unwrap_or(0.0) as i64;
    // A version is written a moment after its call.
    let Some(i) = list.iter().position(|x| {
        text(x, "author") == text(e, "actor")
            && epoch(text(x, "date")).is_some_and(|t| (at - 5..=at + 60).contains(&t))
    }) else {
        println!(
            "  {}",
            style("The version history has no text for this.").dim()
        );
        return Ok(());
    };
    let at_rev = |rev: &str| link.get(&format!("/api/note-at?path={q}&rev={}", enc(rev)));
    let before = list.get(i + 1);
    let old = match before {
        Some(b) => at_rev(text(b, "rev"))?["content"].clone(),
        None => Value::Null,
    };
    let new = at_rev(text(&list[i], "rev"))?["content"].clone();
    let lines = change_lines(&json!({ "path": path, "before": old, "after": new }));
    page(
        theme,
        &lines.iter().map(|l| format!("  {l}")).collect::<Vec<_>>(),
    )?;
    println!();
    let Some(b) = before else { return Ok(()) };
    if choose(theme, "Action", &["Back", "Go back to before this change"])? != Some(1) {
        return Ok(());
    }
    if i > 0 {
        println!("  The note changed again after this; those changes would go too.");
    }
    if sure(
        theme,
        "Go back? The text of now stays in the version history.",
    )? {
        link.post(
            "/api/history/restore",
            json!({ "path": path, "rev": b["rev"] }),
        )?;
        ok(&format!("{} is as it was before.", title(path)));
    }
    Ok(())
}

/// Unix seconds of an ISO time such as `2026-12-26T13:20:20+09:00` (or with `Z`, or a space).
fn epoch(s: &str) -> Option<i64> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let secs = n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?;
    let zone = s.get(19..)?.trim_start();
    let off = match zone.chars().next() {
        Some(c @ ('+' | '-')) => {
            let z: String = zone.chars().filter(char::is_ascii_digit).collect();
            let min = z.get(..2)?.parse::<i64>().ok()? * 60 + z.get(2..4)?.parse::<i64>().ok()?;
            min * if c == '-' { -60 } else { 60 }
        }
        _ => 0,
    };
    // Days since 1970, counting years from March so a leap day comes last.
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + d - 719_469;
    Some(days * 86_400 + secs - off)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_is_asked_for() {
        let w = parse("7d Reader bot refused");
        assert_eq!(
            (w.range.as_str(), w.refused, w.who.as_str()),
            ("7d", true, "Reader bot")
        );
        assert_eq!(parse("").range, "today");
        assert_eq!(parse("d").who, "d");
    }

    #[test]
    fn says_what_an_agent_did() {
        let s = |v: Value| sentence(&v);
        assert_eq!(
            s(
                json!({"action": "read_memory", "ok": true, "paths": ["Work/Launch_plan.md"], "label": "Work/Launch_plan.md"})
            ),
            "read Launch plan"
        );
        assert_eq!(
            s(
                json!({"action": "search_memory", "ok": true, "paths": ["a.md"], "label": "launch", "count": 1})
            ),
            "searched “launch” (1 result)"
        );
        assert_eq!(
            s(
                json!({"action": "create_memory", "ok": false, "refused": true, "label": "Nope", "paths": [],
                "error": "tool not allowed for this API key: create_memory"})
            ),
            "tried to create Nope, but is not allowed to"
        );
        assert_eq!(
            s(json!({"action": "get_stats", "ok": true, "paths": []})),
            "looked through your notes"
        );
    }

    #[test]
    fn reads_times_with_a_zone() {
        assert_eq!(epoch("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(epoch("2026-12-26T13:20:20+09:00"), Some(1_798_258_820));
        assert_eq!(epoch("2024-02-29 12:00:00 -0230"), Some(1_709_217_000));
        assert_eq!(epoch("soon"), None);
    }
}
