//! `/approvals`: what agents want to change and the owner decides, as on the Approvals page
//! in the browser. The server does the work and the checks; this shows it and asks.

use super::link::Link;
use crate::{manage::ago, ok, Ctx};
use anyhow::Result;
use console::style;
use dialoguer::theme::ColorfulTheme;
use dialoguer::{Confirm, Input, Select};
use serde_json::{json, Value};

/// Lines of a change shown at first, and unchanged lines around each difference.
const LINES: usize = 40;
const AROUND: usize = 2;

/// `/approvals [history|agents]`.
pub(super) fn run(ctx: &Ctx, theme: &ColorfulTheme, arg: Option<&str>) -> Result<()> {
    let link = Link::open(ctx, "Approvals")?;
    let res = match arg {
        None => waiting(&link, theme),
        Some("history") => history(&link, theme),
        Some("agents") => agents(&link, theme),
        Some(_) => {
            println!(
                "{} takes {}, {} or nothing.",
                style("/approvals").cyan(),
                style("history").cyan(),
                style("agents").cyan()
            );
            Ok(())
        }
    };
    link.close(ctx);
    res
}

/// Text from an agent, safe to print: nothing in it can move the cursor or change colours.
pub(crate) fn clean(s: &str) -> String {
    s.chars()
        .map(|c| if c == '\t' { ' ' } else { c })
        .filter(|c| {
            !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .collect()
}

pub(super) fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}

/// `Work/Launch_plan.md` as `Launch plan`.
fn title(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    clean(name.strip_suffix(".md").unwrap_or(name)).replace('_', " ")
}

/// "change Launch plan": what an approval would do, from its tool and the notes it names.
fn wants(p: &Value) -> String {
    let paths: Vec<&str> = p["paths"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let first = title(paths.first().copied().unwrap_or(""));
    match text(p, "tool") {
        "create_folder" => {
            let mut parts = paths.first().copied().unwrap_or("").rsplit('/');
            let last = parts.next().unwrap_or("");
            format!("create the folder {}", clean(parts.next().unwrap_or(last)))
        }
        "create_memory" | "batch_create" if paths.len() > 1 => {
            format!("create {} notes", paths.len())
        }
        "create_memory" | "batch_create" => format!("create {first}"),
        "soft_delete" | "delete_memory" => format!("move {first} to Trash"),
        "move_memory" => format!("move {first}"),
        "rename_memory" if paths.len() > 1 => format!("rename {first}"),
        _ => format!("change {first}"),
    }
}

fn row(p: &Value) -> String {
    let (when, state) = match p["decided_at"].as_i64() {
        Some(t) => (t, format!("{} ", status(p))),
        None => (p["created_at"].as_i64().unwrap_or(0), String::new()),
    };
    format!(
        "{} wants to {}  {}",
        clean(text(p, "agent_name")),
        wants(p),
        style(format!("{state}{}", ago(when))).dim()
    )
}

fn status(p: &Value) -> &str {
    match text(p, "status") {
        "withdrawn" => "taken back",
        s => s,
    }
}

fn list(link: &Link, key: &str) -> Result<Vec<Value>> {
    let v = link.get("/api/approvals")?;
    Ok(v[key].as_array().cloned().unwrap_or_default())
}

fn waiting(link: &Link, theme: &ColorfulTheme) -> Result<()> {
    loop {
        let rows = list(link, "waiting")?;
        if rows.is_empty() {
            println!("Nothing waits for you.");
            println!(
                "  {}",
                style("Let an agent ask first with /approvals agents; what it wants to change shows up here first.").dim()
            );
        }
        let all = rows.len() > 1;
        let mut items: Vec<String> = rows.iter().map(row).collect();
        if all {
            items.push(format!("Approve all {}", rows.len()));
        }
        items.push("History".into());
        items.push("Which agents ask first".into());
        items.push("Back".into());
        let Some(i) = Select::with_theme(theme)
            .with_prompt("Approvals")
            .items(&items)
            .default(0)
            .max_length(15)
            .interact_opt()?
        else {
            return Ok(());
        };
        if let Some(p) = rows.get(i) {
            decide(link, theme, p["id"].as_i64().unwrap_or(0))?;
            continue;
        }
        match i - rows.len() + usize::from(!all) {
            0 => approve_all(link, theme, &rows)?,
            1 => history(link, theme)?,
            2 => agents(link, theme)?,
            _ => return Ok(()),
        }
    }
}

/// What the notes became since the agent asked, in a sentence.
fn since(d: &Value) -> Option<&'static str> {
    if d["merged"] == true {
        Some("The note changed after the agent asked, in another place. Both changes are kept.")
    } else if d["overwrites"] == true {
        let trash = d["changes"]
            .as_array()
            .is_some_and(|c| c.iter().all(|c| c["after"].is_null()));
        Some(if trash {
            "The note changed after the agent asked. If you approve, the newer version goes to the Trash."
        } else {
            "The note changed after the agent asked, in the same place. If you approve, the newer text there is replaced."
        })
    } else if d["changed_since"] == true {
        Some("These notes changed after the agent asked. What you see is compared with the text they have now.")
    } else {
        None
    }
}

/// One change as lines: unchanged ones only around a difference.
pub(super) fn change_lines(c: &Value) -> Vec<String> {
    let path = clean(text(c, "path"));
    let what = if c["before"].is_null() {
        "  new note".to_string()
    } else if c["after"].is_null() {
        "  goes to the Trash, where you can bring it back".to_string()
    } else if let Some(to) = c["to"].as_str() {
        format!("  moves to {}; links to it follow", clean(to))
    } else {
        String::new()
    };
    let mut out = vec![format!("{}{}", style(path).bold(), style(what).dim())];
    if c["after"].is_null() {
        return out;
    }
    out.extend(diff_lines(text(c, "before"), text(c, "after")));
    out
}

/// How one text became another, coloured: unchanged lines only around a difference.
pub(super) fn diff_lines(before: &str, after: &str) -> Vec<String> {
    let mut out = Vec::new();
    let lines = memora_mcp::merge::lines(before, after);
    let near = |i: usize| {
        let from = i.saturating_sub(AROUND);
        lines[from..lines.len().min(i + AROUND + 1)]
            .iter()
            .any(|l| l.0 != ' ')
    };
    let mut skipped = false;
    for (i, (sign, line)) in lines.iter().enumerate() {
        if *sign == ' ' && !near(i) {
            if !skipped && lines.iter().any(|l| l.0 != ' ') {
                out.push(style("  ⋯").dim().to_string());
            }
            skipped = true;
            continue;
        }
        skipped = false;
        let l = format!("{sign} {}", clean(line));
        out.push(match sign {
            '+' => style(l).green().to_string(),
            '-' => style(l).red().to_string(),
            _ => l,
        });
    }
    out
}

/// Show approval `id` in full; returns the lines that did not fit.
fn show(d: &Value) -> Vec<String> {
    println!();
    println!(
        "{} wants to {}",
        style(clean(text(d, "agent_name"))).bold(),
        wants(d)
    );
    println!(
        "  {}",
        style(ago(d["created_at"].as_i64().unwrap_or(0))).dim()
    );
    for (key, label) in [("why", "What it is for"), ("reason", "Your reason")] {
        if !text(d, key).is_empty() {
            println!("  {} {}", style(label).dim(), clean(text(d, key)));
        }
    }
    if let Some(why) = d["problem"].as_str() {
        println!(
            "  {} This cannot be done any more: {}",
            style("!").yellow().bold(),
            clean(why)
        );
    }
    if let Some(s) = since(d) {
        let mark = if d["merged"] == true {
            style("✓").green().bold()
        } else {
            style("!").yellow().bold()
        };
        println!("  {mark} {s}");
    }
    if d["overwrote"] == true {
        println!("  It replaced a newer version of the note.");
    }
    println!();
    let mut lines: Vec<String> = Vec::new();
    for c in d["changes"].as_array().into_iter().flatten() {
        lines.extend(change_lines(c));
        lines.push(String::new());
    }
    let rest = lines.split_off(lines.len().min(LINES));
    lines.iter().for_each(|l| println!("  {l}"));
    rest
}

fn decide(link: &Link, theme: &ColorfulTheme, id: i64) -> Result<()> {
    loop {
        let d = link.get(&format!("/api/approvals/{id}"))?;
        if text(&d, "status") != "waiting" {
            println!("This was already decided.");
            return Ok(());
        }
        let mut rest = show(&d);
        let possible = d["problem"].is_null() && d["state"].is_string();
        loop {
            let mut acts = Vec::new();
            if !rest.is_empty() {
                acts.push(("more", format!("Show the other {} lines", rest.len())));
            }
            if possible {
                acts.push(("yes", "Approve".into()));
            }
            acts.push(("no", "Reject".into()));
            acts.push(("back", "Back (it keeps waiting)".into()));
            let labels: Vec<&String> = acts.iter().map(|a| &a.1).collect();
            let picked = Select::with_theme(theme)
                .with_prompt("Your decision")
                .items(&labels)
                .default(acts.len() - 1)
                .interact_opt()?;
            match picked.map(|i| acts[i].0) {
                Some("more") => {
                    std::mem::take(&mut rest)
                        .iter()
                        .for_each(|l| println!("  {l}"));
                }
                Some("yes") => {
                    if approve(link, theme, &d)? {
                        return Ok(());
                    }
                    // It is not what was shown any more: look again.
                    break;
                }
                Some("no") => return reject(link, theme, &d),
                _ => return Ok(()),
            }
        }
    }
}

/// Approve what was shown. `false` when the notes changed meanwhile.
fn approve(link: &Link, theme: &ColorfulTheme, d: &Value) -> Result<bool> {
    let mut body = json!({ "state": d["state"] });
    if d["overwrites"] == true {
        println!(
            "  {} {}",
            style("!").yellow().bold(),
            style("This note has a newer version.").bold()
        );
        let i = Select::with_theme(theme)
            .with_prompt(since(d).unwrap_or(""))
            .items(&["Back", "Reject", "Approve anyway"])
            .default(0)
            .interact_opt()?;
        match i {
            Some(1) => return reject(link, theme, d).map(|()| true),
            Some(2) => body["overwrite"] = json!(true),
            _ => return Ok(true),
        }
    }
    let (code, r) = link.ask(&format!("/api/approvals/{}/approve", d["id"]), body)?;
    if code < 300 {
        ok(&format!("Approved: {}.", wants(d)));
        return Ok(true);
    }
    println!(
        "{} {}",
        style("Not approved:").yellow().bold(),
        clean(text(&r, "error"))
    );
    Ok(code != 409 || r["closed"] == true)
}

fn reject(link: &Link, theme: &ColorfulTheme, d: &Value) -> Result<()> {
    let why: String = Input::with_theme(theme)
        .with_prompt("Reason (the agent reads this; empty = none)")
        .allow_empty(true)
        .interact_text()?;
    let why = match why.trim() {
        "" if d["overwrites"] == true => "The note has a newer version. Read it again first.",
        w => w,
    };
    link.post(
        &format!("/api/approvals/{}/reject", d["id"]),
        json!({ "reason": why }),
    )?;
    ok("Rejected. Nothing was changed.");
    Ok(())
}

/// Approve everything that waits, oldest first. What would replace a newer version, or cannot be
/// done any more, stays for a look of its own.
fn approve_all(link: &Link, theme: &ColorfulTheme, rows: &[Value]) -> Result<()> {
    let load = |p: &Value| link.get(&format!("/api/approvals/{}", p["id"]));
    let plain = |d: &Value| {
        text(d, "status") == "waiting"
            && d["problem"].is_null()
            && d["overwrites"] != true
            && d["state"].is_string()
    };
    let (mut yes, mut stay) = (Vec::new(), Vec::new());
    for p in rows {
        if load(p).is_ok_and(|d| plain(&d)) {
            yes.push(p);
        } else {
            stay.push(p);
        }
    }
    if !stay.is_empty() {
        println!("  These stay: their notes have newer versions, or they cannot be done any more.");
        stay.iter().for_each(|p| println!("    {}", row(p)));
    }
    if yes.is_empty() {
        return Ok(());
    }
    println!("  These are approved:");
    yes.iter().for_each(|p| println!("    {}", row(p)));
    if Confirm::with_theme(theme)
        .with_prompt(format!("Approve {}?", yes.len()))
        .default(false)
        .interact_opt()?
        != Some(true)
    {
        println!("Nothing changed.");
        return Ok(());
    }
    let mut done = 0;
    for p in yes {
        // Each one is checked against what the last one left.
        let Ok(d) = load(p) else { continue };
        if !plain(&d) {
            continue;
        }
        let path = format!("/api/approvals/{}/approve", d["id"]);
        done += usize::from(link.post(&path, json!({ "state": d["state"] })).is_ok());
    }
    ok(&format!("{done} approved."));
    Ok(())
}

fn history(link: &Link, theme: &ColorfulTheme) -> Result<()> {
    let rows = list(link, "decided")?;
    if rows.is_empty() {
        println!("Nothing was approved or rejected yet.");
        return Ok(());
    }
    let mut items: Vec<String> = rows.iter().map(row).collect();
    items.push("Back".into());
    while let Some(i) = Select::with_theme(theme)
        .with_prompt("History, newest first")
        .items(&items)
        .default(0)
        .max_length(15)
        .interact_opt()?
    {
        let Some(p) = rows.get(i) else { break };
        println!();
        println!("{}", row(p));
        for path in p["paths"].as_array().into_iter().flatten() {
            println!("  {}", clean(path.as_str().unwrap_or("")));
        }
        for (key, label) in [("why", "What it is for"), ("reason", "Your reason")] {
            if !text(p, key).is_empty() {
                println!("  {} {}", style(label).dim(), clean(text(p, key)));
            }
        }
        if p["overwrote"] == true {
            println!("  It replaced a newer version of the note.");
        }
        println!();
    }
    Ok(())
}

/// For each agent: is what it wants to change refused, does it wait, or does it go through.
fn agents(link: &Link, theme: &ColorfulTheme) -> Result<()> {
    loop {
        let v = link.get("/api/keys")?;
        let has = |k: &Value, s: &str| {
            k["scopes"]
                .as_array()
                .is_some_and(|a| a.iter().any(|x| x == s))
        };
        // It works from AI apps and does not manage Memora.
        let rows: Vec<Value> = v["keys"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|k| has(k, "mcp") && !has(k, "admin"))
            .cloned()
            .collect();
        if rows.is_empty() {
            println!("No agents yet. Make a key with /keys.");
            return Ok(());
        }
        let level = |k: &Value| {
            if has(k, "write") {
                2
            } else {
                usize::from(k["ask_first"] == true)
            }
        };
        const WORDS: [&str; 3] = ["refused", "waits for you", "goes through"];
        let mut items: Vec<String> = rows
            .iter()
            .map(|k| {
                format!(
                    "{:<24} {}",
                    console::truncate_str(&clean(text(k, "name")), 24, "…"),
                    WORDS[level(k)]
                )
            })
            .collect();
        items.push("Back".into());
        let Some(k) = Select::with_theme(theme)
            .with_prompt("What happens when an agent wants to change a note?")
            .items(&items)
            .default(0)
            .max_length(15)
            .interact_opt()?
            .and_then(|i| rows.get(i))
        else {
            return Ok(());
        };
        let now = level(k);
        let Some(to) = Select::with_theme(theme)
            .with_prompt(clean(text(k, "name")))
            .items(&[
                "Refused: it can only read",
                "Waits for you: it asks, you approve or reject",
                "Goes through: it changes notes by itself",
            ])
            .default(now)
            .interact_opt()?
            .filter(|to| *to != now)
        else {
            continue;
        };
        set_level(link, k, to)?;
        ok(&format!(
            "{}: what it wants to change {}.",
            clean(text(k, "name")),
            ["is refused", "waits for you", "goes through"][to]
        ));
    }
}

/// What happens when agent `k` wants to change a note: refused (0), waits for the owner (1) or
/// goes through (2).
pub(super) fn set_level(link: &Link, k: &Value, to: usize) -> Result<()> {
    let mut body = json!({ "id": k["id"] });
    if to == 1 {
        body["ask_first"] = json!(true);
    } else {
        let mut scopes: Vec<&str> = k["scopes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|s| *s != "write")
            .collect();
        if to == 2 {
            scopes.push("write");
        }
        body["scopes"] = json!(scopes);
    }
    // A tool list that could never change anything would make the choice a lie.
    let reads_only = k["tools"].as_array().is_some_and(|t| {
        !t.iter()
            .filter_map(Value::as_str)
            .any(memora_mcp::review::can_ask)
    });
    if to > 0 && reads_only {
        body["tools"] = json!("*");
    }
    link.post("/api/keys/update", body)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_an_approval_would_do() {
        let p = |tool: &str, paths: &[&str]| wants(&json!({ "tool": tool, "paths": paths }));
        assert_eq!(
            p("patch_memory", &["Work/Launch_plan.md"]),
            "change Launch plan"
        );
        assert_eq!(p("delete_memory", &["Work/Old.md"]), "move Old to Trash");
        assert_eq!(p("batch_create", &["a.md", "b.md"]), "create 2 notes");
        assert_eq!(p("create_memory", &["Home/A.md"]), "create A");
    }

    #[test]
    fn an_agents_text_cannot_steer_the_terminal() {
        assert_eq!(clean("a\x1b[2Jb\r\nc\td"), "a[2Jbc d");
        assert_eq!(clean("safe\u{202e}txt"), "safetxt");
    }

    #[test]
    fn a_change_shows_only_what_is_near_a_difference() {
        let before: String = (0..30).map(|i| format!("line {i}\n")).collect();
        let after = before.replace("line 15\n", "line fifteen\n");
        let c = json!({ "path": "a.md", "to": null, "before": before, "after": after });
        let l: Vec<String> = change_lines(&c)
            .iter()
            .map(|l| console::strip_ansi_codes(l).into_owned())
            .collect();
        assert!(l.contains(&"- line 15".to_string()) && l.contains(&"+ line fifteen".to_string()));
        assert!(l.contains(&"  line 13".to_string()) && !l.contains(&"  line 11".to_string()));
        assert_eq!(l.iter().filter(|x| x.contains('⋯')).count(), 2);
    }
}
