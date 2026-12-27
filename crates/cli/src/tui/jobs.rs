//! What Memora does by itself, set up from the console: `/schedules` (prompts Mnemo runs),
//! `/webhooks`, `/backup auto`, and `/outside` (what changed in the vault folder without Memora).
//! The same routes and checks as in the browser.

use super::approvals::{clean, text};
use super::link::Link;
use super::mnemo::{parse_tokens, pick_model, stream_reply, tokens, tool_words, NAME};
use super::pick::{self, enc};
use crate::{manage::ago, ok, Ctx};
use anyhow::{bail, Result};
use console::style;
use dialoguer::theme::ColorfulTheme;
use dialoguer::{Confirm, Input, MultiSelect, Password, Select};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
/// How long the console watches a backup before it leaves it to the server.
const WATCH: Duration = Duration::from_secs(120);

pub(super) fn with_link(ctx: &Ctx, what: &str, f: impl FnOnce(&Link) -> Result<()>) -> Result<()> {
    let link = Link::open(ctx, what)?;
    let res = f(&link);
    link.close(ctx);
    res
}

pub(super) fn rows(v: &Value) -> Vec<Value> {
    v.as_array().cloned().unwrap_or_default()
}

pub(super) fn choose<S: ToString>(
    theme: &ColorfulTheme,
    prompt: &str,
    items: &[S],
) -> Result<Option<usize>> {
    Ok(Select::with_theme(theme)
        .with_prompt(prompt)
        .items(items)
        .default(0)
        .max_length(15)
        .interact_opt()?)
}

pub(super) fn line(theme: &ColorfulTheme, prompt: &str, now: &str, empty: bool) -> Result<String> {
    let s: String = Input::with_theme(theme)
        .with_prompt(prompt)
        .with_initial_text(now)
        .allow_empty(empty)
        .interact_text()?;
    Ok(s.trim().to_string())
}

pub(super) fn sure(theme: &ColorfulTheme, prompt: &str) -> Result<bool> {
    Ok(Confirm::with_theme(theme)
        .with_prompt(prompt)
        .default(false)
        .interact_opt()?
        == Some(true))
}

// ---------------- when it runs ----------------

/// "every day at 07:00 (Asia/Jakarta)".
fn when(c: &Value) -> String {
    let at = c["at"].as_i64().unwrap_or(0);
    let days: Vec<i64> = rows(&c["days"]).iter().filter_map(Value::as_i64).collect();
    let on = match text(c, "every") {
        "week" if days.len() < 7 => days
            .iter()
            .filter_map(|d| DAYS.get((*d - 1) as usize).copied())
            .collect::<Vec<_>>()
            .join(", "),
        "month" => format!("day {} of every month", days.first().unwrap_or(&1)),
        _ => "every day".into(),
    };
    format!("{on} at {:02}:{:02} ({})", at / 60, at % 60, text(c, "tz"))
}

/// `7:30` as minutes after midnight.
fn minutes(s: &str) -> Option<i64> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m): (i64, i64) = (h.parse().ok()?, m.parse().ok()?);
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some(h * 60 + m)
}

/// This machine's time zone, as an IANA name.
pub(super) fn zone() -> String {
    let named = |s: String| {
        let s = s.trim().trim_start_matches(':').to_string();
        (!s.is_empty() && !s.starts_with('/')).then_some(s)
    };
    std::env::var("TZ")
        .ok()
        .and_then(named)
        .or_else(|| {
            let to = std::fs::read_link("/etc/localtime").ok()?;
            let to = to.to_string_lossy().into_owned();
            to.split_once("zoneinfo/").map(|(_, z)| z.to_string())
        })
        .or_else(|| {
            std::fs::read_to_string("/etc/timezone")
                .ok()
                .and_then(named)
        })
        .unwrap_or_else(|| "UTC".into())
}

/// Ask when it runs; `None` when cancelled.
fn ask_when(theme: &ColorfulTheme, now: &Value) -> Result<Option<Value>> {
    let at = match text(now, "every") {
        "week" => 1,
        "month" => 2,
        _ => 0,
    };
    let Some(every) = Select::with_theme(theme)
        .with_prompt("How often")
        .items(&["Every day", "On some weekdays", "Once a month"])
        .default(at)
        .interact_opt()?
    else {
        return Ok(None);
    };
    let had: Vec<i64> = rows(&now["days"])
        .iter()
        .filter_map(Value::as_i64)
        .collect();
    let days: Vec<i64> = match every {
        1 => {
            let ticked: Vec<bool> = (1..=7).map(|d| at == 1 && had.contains(&d)).collect();
            let Some(on) = MultiSelect::with_theme(theme)
                .with_prompt("Which days (Space ticks, Enter goes on)")
                .items(&DAYS)
                .defaults(&ticked)
                .interact_opt()?
            else {
                return Ok(None);
            };
            if on.is_empty() {
                println!("No day ticked.");
                return Ok(None);
            }
            on.iter().map(|i| *i as i64 + 1).collect()
        }
        2 => {
            let day: i64 = Input::with_theme(theme)
                .with_prompt("Day of the month (31 = the last day)")
                .default(if at == 2 {
                    had.first().copied().unwrap_or(1)
                } else {
                    1
                })
                .validate_with(|d: &i64| {
                    if (1..=31).contains(d) {
                        Ok(())
                    } else {
                        Err("1 to 31")
                    }
                })
                .interact_text()?;
            vec![day]
        }
        _ => Vec::new(),
    };
    let was = now["at"].as_i64().unwrap_or(420);
    let time: String = Input::with_theme(theme)
        .with_prompt("At what time")
        .default(format!("{:02}:{:02}", was / 60, was % 60))
        .validate_with(|s: &String| minutes(s).map(|_| ()).ok_or("a time such as 07:30"))
        .interact_text()?;
    let tz: String = Input::with_theme(theme)
        .with_prompt("Time zone (a city such as Asia/Jakarta, or UTC+7)")
        .default(now["tz"].as_str().map_or_else(zone, str::to_string))
        .validate_with(|s: &String| {
            let known = memora_state::cadence::zone(s.trim());
            known.map(|_| ()).ok_or("not a time zone")
        })
        .interact_text()?;
    let there = memora_state::cadence::local(memora_state::now(), tz.trim());
    println!("  It is {} there now.", there.get(11..).unwrap_or(""));
    let every = ["day", "week", "month"][every];
    Ok(Some(json!({
        "every": every,
        "days": days,
        "at": minutes(&time),
        "tz": tz.trim(),
    })))
}

pub(super) fn local(ts: i64) -> String {
    let left = ts - memora_state::now();
    match left {
        i64::MIN..=0 => "now".into(),
        1..=5399 => format!("in {} min", (left + 59) / 60),
        5400..=172_799 => format!("in {} hours", (left + 1800) / 3600),
        _ => format!("in {} days", (left + 43_200) / 86_400),
    }
}

// ---------------- /schedules ----------------

const ACCESS: [(&str, &str); 3] = [
    ("read", "Can only read"),
    ("ask", "Asks first: changes wait for you"),
    ("write", "Can read and change"),
];
const SCHEDULES: &str = "/api/assistant/schedules";

pub(super) fn schedules(ctx: &Ctx, theme: &ColorfulTheme) -> Result<()> {
    with_link(ctx, "Schedules", |link| loop {
        let v = link.get(SCHEDULES)?;
        let list = rows(&v["schedules"]);
        if list.is_empty() {
            println!("No schedules yet. Give Mnemo a job once and it does it by itself; each has a log of its own.");
        }
        let mut items: Vec<String> = list
            .iter()
            .map(|s| {
                let on = s["enabled"] == true;
                let next = match (on, s["next_run"].as_i64()) {
                    _ if s["running"] == true => "running now".to_string(),
                    (true, Some(t)) => format!("next {}", local(t)),
                    _ => "off".into(),
                };
                format!(
                    "{} {}  {}",
                    if on {
                        style("●").green()
                    } else {
                        style("○").dim()
                    },
                    clean(text(s, "name")),
                    style(format!("{} · {next}", when(&s["cadence"]))).dim()
                )
            })
            .collect();
        items.push(format!("{} Add a schedule", style("+").green().bold()));
        items.push("History of them all".into());
        items.push("Back".into());
        match choose(theme, "Schedules", &items)? {
            Some(i) if i < list.len() => one_schedule(link, theme, &list[i], &v["tokens"])?,
            Some(i) if i == list.len() => add_schedule(link, theme)?,
            Some(i) if i == list.len() + 1 => history(&list),
            _ => return Ok(()),
        }
    })
}

/// Every run of every schedule, newest first.
fn history(list: &[Value]) {
    let mut runs: Vec<(i64, String, Value)> = Vec::new();
    for s in list {
        for r in rows(&s["runs"]) {
            runs.push((r["at"].as_i64().unwrap_or(0), clean(text(s, "name")), r));
        }
    }
    if runs.is_empty() {
        println!("  Nothing has run yet.");
    }
    runs.sort_by_key(|r| std::cmp::Reverse(r.0));
    for (at, name, r) in runs.iter().take(40) {
        println!(
            "  {:<18} {:<8} {:>6} tokens  {name}  {}",
            ago(*at),
            text(r, "status"),
            tokens(r["tokens"].as_i64().unwrap_or(0)),
            style(clean(text(r, "error"))).dim()
        );
    }
}

fn ask_access(theme: &ColorfulTheme, now: &str) -> Result<Option<&'static str>> {
    let at = ACCESS.iter().position(|a| a.0 == now).unwrap_or(0);
    Ok(Select::with_theme(theme)
        .with_prompt("What it may do")
        .items(&ACCESS.map(|a| a.1))
        .default(at)
        .interact_opt()?
        .map(|i| ACCESS[i].0))
}

fn n_of(s: &Value) -> i64 {
    s["max_tokens"].as_i64().unwrap_or(0)
}

/// The log of a schedule: each run's steps and what Mnemo wrote, newest first.
fn what_it_did(link: &Link, theme: &ColorfulTheme, id: &str) -> Result<()> {
    let log = link.get(&format!("{SCHEDULES}/{id}/log"))?;
    let mut out = Vec::new();
    for r in rows(&log["runs"]) {
        out.push(String::new());
        out.push(format!(
            "{}  {}",
            style(ago(r["at"].as_i64().unwrap_or(0))).bold(),
            style(format!(
                "{} · {} tokens",
                text(&r, "status"),
                tokens(r["tokens"].as_i64().unwrap_or(0))
            ))
            .dim()
        ));
        let messages = rows(&r["messages"]);
        for call in messages.iter().flat_map(|m| rows(&m["tool_calls"])) {
            let about = ["path", "query", "folder", "title", "name"]
                .iter()
                .map(|k| text(&call["arguments"], k))
                .find(|v| !v.is_empty())
                .unwrap_or("");
            let done = messages
                .iter()
                .find(|m| m["tool_call_id"] == call["id"])
                .and_then(|m| serde_json::from_str::<Value>(text(m, "content")).ok())
                .unwrap_or(Value::Null);
            let end = match (done["waiting"] == true, done["id"].as_i64()) {
                (true, Some(n)) => format!("  waits for you: /approvals ({n})"),
                _ if done.get("error").is_some() => "  did not work".into(),
                _ => String::new(),
            };
            let line = format!(
                "  {} {}{end}",
                tool_words(text(&call, "name")),
                clean(about)
            );
            out.push(style(line).dim().to_string());
        }
        if !text(&r, "error").is_empty() {
            out.push(format!(
                "  {} {}",
                style("!").yellow(),
                clean(text(&r, "error"))
            ));
        }
        for m in messages.iter().filter(|m| text(m, "role") == "assistant") {
            out.extend(pick::markdown(text(m, "content")));
        }
    }
    if out.is_empty() {
        println!("  It has not run yet.");
        return Ok(());
    }
    pick::page(theme, &out)
}

/// Watch the run of schedule `id` that is going on, as it happens.
fn watch_run(link: &Link, id: &str) -> Result<()> {
    println!("  {}", style("As it happens; Ctrl+C stops the run.").dim());
    // It takes a moment before there is something to watch.
    for _ in 0..25 {
        let v = link.get(SCHEDULES)?;
        let list = rows(&v["schedules"]);
        let run = list
            .iter()
            .find(|s| text(s, "id") == id)
            .map(|s| &s["runs"][0])
            .filter(|r| text(r, "status") == "running");
        if let Some(chat) = run.map(|r| text(r, "session_id")) {
            let path = format!("/api/assistant/sessions/{chat}/live");
            if stream_reply(link, &path, Value::Null)? {
                return Ok(());
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    ok("Nothing is running now. \"What it did\" has the last run.");
    Ok(())
}

/// Where the tokens of the last run went.
fn run_tokens(link: &Link, s: &Value) -> Result<()> {
    let chat = text(&s["runs"][0], "session_id");
    if chat.is_empty() {
        println!("  It has not run yet.");
        return Ok(());
    }
    let cx = &link.get(&format!("/api/assistant/sessions/{chat}"))?["context"];
    let n = |k: &str| cx[k].as_i64().unwrap_or(0);
    println!(
        "  {} of {} tokens held at its end",
        style(tokens(n("used"))).bold(),
        tokens(n("window"))
    );
    super::chat::memory_parts(cx);
    let sum = |k: &str| -> i64 {
        rows(&cx["spent"])
            .iter()
            .filter_map(|r| r[k].as_i64())
            .sum()
    };
    println!(
        "  {}",
        style(format!(
            "{} requests: {} sent ({} from the provider's cache), {} written",
            sum("requests"),
            tokens(sum("input")),
            tokens(sum("cached")),
            tokens(sum("output"))
        ))
        .dim()
    );
    Ok(())
}

/// The model of a schedule: the default one when there is one, or one picked for it.
fn ask_model(link: &Link, theme: &ColorfulTheme, now: &str) -> Result<Option<String>> {
    let state = link.get("/api/assistant/state")?;
    let v = link.get(SCHEDULES)?;
    let def = text(&v, "default_model");
    if def.is_empty() {
        println!("  No model is set as default or pinned, so choose one.");
        return pick_model(theme, &state, now);
    }
    let first = format!("Default model ({})", clean(def));
    match choose(theme, "Which model", &[first.as_str(), "Another one"])? {
        Some(0) => Ok(Some(String::new())),
        Some(_) => pick_model(theme, &state, now),
        None => Ok(None),
    }
}

fn add_schedule(link: &Link, theme: &ColorfulTheme) -> Result<()> {
    let name = line(theme, "Name (empty = back)", "", true)?;
    if name.is_empty() {
        return Ok(());
    }
    let prompt = line(theme, "What Mnemo should do", "", false)?;
    let Some(access) = ask_access(theme, "read")? else {
        return Ok(());
    };
    let Some(cadence) = ask_when(theme, &Value::Null)? else {
        return Ok(());
    };
    let Some(model) = ask_model(link, theme, "")? else {
        return Ok(());
    };
    link.post(
        SCHEDULES,
        json!({ "name": name, "prompt": prompt, "access": access, "cadence": cadence, "model": model }),
    )?;
    ok("Saved. It uses tokens every time it runs, whether you look or not.");
    Ok(())
}

fn one_schedule(link: &Link, theme: &ColorfulTheme, s: &Value, limit: &Value) -> Result<()> {
    let id = text(s, "id");
    let on = s["enabled"] == true;
    println!("\n{}", style(clean(text(s, "name"))).bold());
    println!("  {}", clean(text(s, "prompt")));
    let access = ACCESS.iter().find(|a| a.0 == text(s, "access"));
    println!(
        "  {}",
        style(format!(
            "{} · {} · {} · at most {} tokens a run",
            when(&s["cadence"]),
            access.map_or("", |a| a.1),
            match text(s, "model") {
                "" => "the default model",
                m => m,
            },
            tokens(s["max_tokens"].as_i64().unwrap_or(0))
        ))
        .dim()
    );
    if !text(s, "note").is_empty() {
        println!(
            "  {} {}",
            style("!").yellow().bold(),
            clean(text(s, "note"))
        );
    }
    for r in rows(&s["runs"]).iter().take(5) {
        println!(
            "  {:<12} {:<8} {:>6} tokens  {}",
            ago(r["at"].as_i64().unwrap_or(0)),
            text(r, "status"),
            tokens(r["tokens"].as_i64().unwrap_or(0)),
            clean(text(r, "error"))
        );
    }
    println!();
    let busy = s["running"] == true;
    let acts = [
        "What it did",
        "Where the tokens of the last run went",
        if busy {
            "Watch the run going on"
        } else {
            "Run it now"
        },
        if on { "Turn off" } else { "Turn on" },
        "Change when it runs",
        "Change what it does",
        "Change what it may do",
        "Change the model",
        "Change the token limit",
        "Delete (with what it did)",
        "Back",
    ];
    let mut change = json!({ "id": id });
    // Reading comes first in the list; the rest keep their places after it.
    let picked = match choose(theme, "Action", &acts)? {
        Some(0) => return what_it_did(link, theme, text(s, "id")),
        Some(1) => return run_tokens(link, s),
        n => n.map(|n| n - 2),
    };
    match picked {
        Some(0) => {
            if !busy {
                link.post(&format!("{SCHEDULES}/{id}/run"), json!({}))?;
            }
            return watch_run(link, id);
        }
        Some(1) => change["enabled"] = json!(!on),
        Some(2) => match ask_when(theme, &s["cadence"])? {
            Some(c) => change["cadence"] = c,
            None => return Ok(()),
        },
        Some(3) => {
            change["name"] = json!(line(theme, "Name", text(s, "name"), false)?);
            change["prompt"] = json!(line(
                theme,
                "What Mnemo should do",
                text(s, "prompt"),
                false
            )?);
        }
        Some(4) => match ask_access(theme, text(s, "access"))? {
            Some(a) => change["access"] = json!(a),
            None => return Ok(()),
        },
        Some(5) => match ask_model(link, theme, text(s, "model"))? {
            Some(m) => change["model"] = json!(m),
            None => return Ok(()),
        },
        Some(6) => {
            let n = |k: &str| limit[k].as_i64().unwrap_or(0);
            let ask = format!(
                "Tokens a run, {} to {}, or \"model\" for as many as it holds",
                tokens(n("min")),
                tokens(n("max"))
            );
            let now = match n_of(s) {
                0 => "model".to_string(),
                n => n.to_string(),
            };
            let said = line(theme, &ask, &now, false)?;
            let t = match said.trim() {
                "model" => 0,
                n => match parse_tokens(n) {
                    Some(t) => t,
                    None => bail!("a number of tokens, such as 200k, or model"),
                },
            };
            change["max_tokens"] = json!(t);
        }
        Some(7) => {
            if sure(theme, "Delete this schedule?")? {
                link.post(&format!("{SCHEDULES}/{id}/delete"), json!({}))?;
                ok("Deleted.");
            }
            return Ok(());
        }
        _ => return Ok(()),
    }
    link.post(SCHEDULES, change)?;
    ok("Saved.");
    Ok(())
}

// ---------------- /webhooks ----------------

const HOOKS: &str = "/api/webhooks";

/// The categories, in the words of the web interface.
const HOOK_CATEGORIES: [(&str, &str); 10] = [
    ("notes", "Notes"),
    ("folders", "Folders"),
    ("boards", "Boards"),
    ("images", "Images"),
    ("approvals", "Approvals"),
    ("mnemo", NAME),
    ("agents", "Agents"),
    ("access", "Sign-in and security"),
    ("backups", "Backups"),
    ("server", "Server"),
];
const HOOK_FIELDS: [(&str, &str); 6] = [
    (
        "title",
        "Name: what the note, card, schedule or agent is called",
    ),
    (
        "folder",
        "Folder: where it is, and where it was before a move",
    ),
    ("link", "Link: opens it in Memora, after signing in"),
    ("by", "Who did it: the agent, you, or outside Memora"),
    (
        "text",
        "Beginning of the note: its first 1,000 characters leave your server",
    ),
    ("reason", "Reason: why an agent asks, or what went wrong"),
];

pub(super) fn webhooks(ctx: &Ctx, theme: &ColorfulTheme) -> Result<()> {
    with_link(ctx, "Webhooks", |link| loop {
        let v = link.get(HOOKS)?;
        let list = rows(&v["webhooks"]);
        if list.is_empty() {
            println!(
                "No webhooks yet. One tells your phone or another app that something happened."
            );
        }
        let mut items: Vec<String> = list
            .iter()
            .map(|w| {
                let state = text(w, "state");
                format!(
                    "{} {}  {}",
                    if state == "active" {
                        style("●").green()
                    } else {
                        style("○").dim()
                    },
                    clean(text(w, "name")),
                    style(format!(
                        "{state} · {} · {}",
                        clean(text(w, "host")),
                        every_words(w)
                    ))
                    .dim()
                )
            })
            .collect();
        items.push(format!("{} New webhook", style("+").green().bold()));
        items.push("Back".into());
        match choose(theme, "Webhooks", &items)? {
            Some(i) if i < list.len() => one_webhook(link, theme, &v, &list[i])?,
            Some(i) if i == list.len() => add_webhook(link, theme, &v)?,
            _ => return Ok(()),
        }
    })
}

fn every_words(w: &Value) -> String {
    match w["every"].as_i64().unwrap_or(0) {
        0 => "at once".into(),
        1 => "a summary every minute".into(),
        n => format!("a summary every {n} minutes"),
    }
}

/// `Notes, Boards (2 of 5)`.
fn told_words(v: &Value, w: &Value) -> String {
    let on = rows(&w["events"]);
    let mut out = Vec::new();
    for c in rows(&v["categories"]) {
        let all = rows(&c["events"]);
        let n = all.iter().filter(|e| on.contains(&e["id"])).count();
        let id = text(&c, "id");
        let name = HOOK_CATEGORIES
            .iter()
            .find(|x| x.0 == id)
            .map_or(id, |x| x.1);
        if n == all.len() {
            out.push(name.to_string());
        } else if n > 0 {
            out.push(format!("{name} ({n} of {})", all.len()));
        }
    }
    out.join(", ")
}

/// What it is told: whole categories first, then single events for those who want to pick.
/// `None` when nothing is ticked.
fn ask_events(theme: &ColorfulTheme, v: &Value, now: &[Value]) -> Result<Option<Vec<Value>>> {
    // One list with a row for each category and its events under it: a ticked category is all
    // of it.
    let mut rows_: Vec<(String, Vec<Value>, bool)> = Vec::new();
    for c in rows(&v["categories"]) {
        let id = text(&c, "id").to_string();
        let name = HOOK_CATEGORIES
            .iter()
            .find(|x| x.0 == id)
            .map_or(id.as_str(), |x| x.1);
        let ids: Vec<Value> = rows(&c["events"]).iter().map(|e| e["id"].clone()).collect();
        let all = ids.iter().all(|i| now.contains(i));
        rows_.push((format!("{name}: all of it"), ids, all));
        for e in rows(&c["events"]) {
            let one = clean(text(&e, "one"));
            let on = !all && now.contains(&e["id"]);
            rows_.push((format!("    {one}"), vec![e["id"].clone()], on));
        }
    }
    let on = MultiSelect::with_theme(theme)
        .with_prompt("Told about (space ticks, a category is all of it, enter goes on)")
        .items(&rows_.iter().map(|r| r.0.as_str()).collect::<Vec<_>>())
        .defaults(&rows_.iter().map(|r| r.2).collect::<Vec<_>>())
        .max_length(18)
        .interact_opt()?;
    let mut out: Vec<Value> = Vec::new();
    for i in on.into_iter().flatten() {
        for id in &rows_[i].1 {
            if !out.contains(id) {
                out.push(id.clone());
            }
        }
    }
    Ok((!out.is_empty()).then_some(out))
}

/// Whose doings, `None` to go back.
fn ask_sources(link: &Link, theme: &ColorfulTheme, now: &Value) -> Result<Option<Value>> {
    let who = MultiSelect::with_theme(theme)
        .with_prompt("Whose changes to notes, folders, boards and images")
        .items(&["You", "Outside Memora (a sync app, a script, by hand)"])
        .defaults(&[now["you"] == true, now["outside"] == true])
        .interact_opt()?;
    let Some(who) = who else { return Ok(None) };
    let modes = ["all", "only", "except", "none"];
    let labels = [
        "All agents, new ones included",
        "Only some agents",
        "All agents but some",
        "No agent",
    ];
    let at = modes.iter().position(|m| text(now, "agents") == *m);
    let Some(i) = Select::with_theme(theme)
        .with_prompt("Agents")
        .items(&labels)
        .default(at.unwrap_or(0))
        .interact_opt()?
    else {
        return Ok(None);
    };
    let mut ids: Vec<String> = Vec::new();
    if matches!(modes[i], "only" | "except") {
        let mut all = vec![("mnemo".to_string(), NAME.to_string())];
        for k in rows(&link.get("/api/keys")?["keys"]) {
            all.push((text(&k, "id").into(), clean(text(&k, "name"))));
        }
        let on: Vec<bool> = all
            .iter()
            .map(|a| rows(&now["ids"]).iter().any(|x| *x == a.0.as_str()))
            .collect();
        let picked = MultiSelect::with_theme(theme)
            .with_prompt("Which agents")
            .items(&all.iter().map(|a| a.1.as_str()).collect::<Vec<_>>())
            .defaults(&on)
            .interact_opt()?;
        ids.extend(picked.into_iter().flatten().map(|i| all[i].0.clone()));
        if ids.is_empty() {
            println!("No agent ticked.");
            return Ok(None);
        }
    }
    Ok(Some(json!({
        "you": who.contains(&0), "outside": who.contains(&1), "agents": modes[i], "ids": ids,
    })))
}

fn ask_fields(theme: &ColorfulTheme, now: &[Value]) -> Result<Option<Vec<&'static str>>> {
    println!("How many is always said. What you do not tick is never sent.");
    let on = MultiSelect::with_theme(theme)
        .with_prompt("What a message may say")
        .items(&HOOK_FIELDS.map(|f| f.1))
        .defaults(&HOOK_FIELDS.map(|f| now.iter().any(|x| x == f.0)))
        .interact_opt()?;
    Ok(on.map(|on| on.iter().map(|i| HOOK_FIELDS[*i].0).collect()))
}

/// Minutes gathered into one message; 0 sends at once.
fn ask_every(theme: &ColorfulTheme, v: &Value, now: i64) -> Result<Option<i64>> {
    let ways = [
        "At once: a message for each kind of thing",
        "A summary every few minutes",
    ];
    let Some(i) = Select::with_theme(theme)
        .with_prompt("When it is sent")
        .items(&ways)
        .default(usize::from(now > 0))
        .interact_opt()?
    else {
        return Ok(None);
    };
    if i == 0 {
        return Ok(Some(0));
    }
    let max = v["every_max"].as_i64().unwrap_or(1440);
    let n: i64 = Input::with_theme(theme)
        .with_prompt("Every how many minutes")
        .default(if now > 0 { now } else { 5 })
        .validate_with(move |n: &i64| {
            if (1..=max).contains(n) {
                Ok(())
            } else {
                Err(format!("1 to {max}"))
            }
        })
        .interact_text()?;
    Ok(Some(n))
}

fn ask_folders(theme: &ColorfulTheme, now: &[String]) -> Result<Vec<String>> {
    let f = line(
        theme,
        "Only in these folders, with commas between them (empty = all)",
        &now.join(", "),
        true,
    )?;
    Ok(f.split(',')
        .map(|x| x.trim().to_string())
        .filter(|x| !x.is_empty())
        .collect())
}

/// Save it; an address in the owner's own network needs their word first.
fn save_webhook(link: &Link, theme: &ColorfulTheme, mut b: Value) -> Result<Option<Value>> {
    loop {
        let (code, r) = link.ask(HOOKS, b.clone())?;
        if code < 300 {
            return Ok(Some(r));
        }
        if r["needs"] != "local" || b["confirm"].is_string() {
            bail!("{}", clean(text(&r, "error")));
        }
        let phrase = text(&r, "phrase").to_string();
        println!("  {}", clean(text(&r, "error")));
        let typed = line(
            theme,
            &format!("Type \"{phrase}\" to go on (empty = back)"),
            "",
            true,
        )?;
        if typed != phrase {
            println!("Nothing changed.");
            return Ok(None);
        }
        b["confirm"] = json!(phrase);
    }
}

fn show_secret(r: &Value) {
    if let Some(s) = r["secret"].as_str() {
        println!("\n  {} {}", style("Key:").bold(), style(s).green().bold());
        println!(
            "  {}",
            style("For a receiver that checks signatures (Standard Webhooks). Most chat apps do not need it.").dim()
        );
    }
    if let Some(u) = r["url"].as_str() {
        println!("  {} {}", style("Address:").bold(), clean(u));
    }
}

fn add_webhook(link: &Link, theme: &ColorfulTheme, v: &Value) -> Result<()> {
    let Some(goes) = super::hook_apps::ask(theme)? else {
        return Ok(());
    };
    let start = super::hook_apps::name_of(text(&goes, "app")).unwrap_or("");
    let name = line(theme, "Name (empty = back)", start, true)?;
    if name.is_empty() {
        return Ok(());
    }
    let about = line(theme, "What it is for (may stay empty)", "", true)?;
    let Some(events) = ask_events(theme, v, &[])? else {
        println!("Nothing ticked.");
        return Ok(());
    };
    let Some(sources) = ask_sources(link, theme, &Value::Null)? else {
        return Ok(());
    };
    let folders = ask_folders(theme, &[])?;
    let Some(fields) = ask_fields(theme, &[])? else {
        return Ok(());
    };
    let Some(every) = ask_every(theme, v, 0)? else {
        return Ok(());
    };
    let mut b = json!({
        "name": name, "about": about, "app": goes["app"], "url": goes["url"],
        "headers": goes["headers"], "events": events, "sources": sources,
        "folders": folders, "fields": fields, "every": every,
    });
    // A wrong address does not cost the other answers.
    let r = loop {
        match save_webhook(link, theme, b.clone()) {
            Ok(Some(r)) => break r,
            Ok(None) => return Ok(()),
            Err(e) => {
                println!("  {} {e}", style("!").yellow().bold());
                println!("  Where should it go instead?");
                let Some(goes) = super::hook_apps::ask(theme)? else {
                    return Ok(());
                };
                for k in ["app", "url", "headers"] {
                    b[k] = goes[k].clone();
                }
            }
        }
    };
    ok("Saved. It starts as a test.");
    show_secret(&r);
    if Confirm::with_theme(theme)
        .with_prompt("Send a test now?")
        .default(true)
        .interact_opt()?
        == Some(true)
    {
        test_webhook(link, theme, &r["webhook"])?;
    }
    Ok(())
}

fn test_webhook(link: &Link, theme: &ColorfulTheme, w: &Value) -> Result<()> {
    let path = format!("{HOOKS}/{}", text(w, "id"));
    let r = link.post(&format!("{path}/test"), json!({}))?;
    if r["ok"] != true {
        let d = &r["delivery"];
        println!(
            "{} It did not arrive: {}",
            style("✗").red().bold(),
            clean(
                d["error"]
                    .as_str()
                    .or(d["note"].as_str())
                    .unwrap_or("no answer")
            )
        );
        return Ok(());
    }
    ok("The test arrived.");
    if text(w, "status") == "test"
        && Confirm::with_theme(theme)
            .with_prompt("Turn the webhook on?")
            .default(true)
            .interact_opt()?
            == Some(true)
    {
        link.post(&path, json!({ "action": "activate" }))?;
        ok("On.");
    }
    Ok(())
}

/// The owner's own headers: added, changed or taken off one at a time.
fn change_headers(theme: &ColorfulTheme, w: &Value) -> Result<Option<Value>> {
    let names: Vec<String> = rows(&w["headers"])
        .iter()
        .filter_map(|h| h.as_str().map(str::to_string))
        .collect();
    println!("A name and a value the receiver checks, the same two on both sides.");
    let mut items: Vec<String> = names
        .iter()
        .map(|n| format!("Remove {}", clean(n)))
        .collect();
    items.push("Add or change one".into());
    items.push("Back".into());
    let Some(i) = choose(theme, "Headers of your own", &items)? else {
        return Ok(None);
    };
    let keep = |n: &String| json!({ "name": n });
    if i < names.len() {
        let left = names.iter().enumerate().filter(|(n, _)| *n != i);
        return Ok(Some(left.map(|(_, n)| keep(n)).collect()));
    }
    if i > names.len() {
        return Ok(None);
    }
    let name = line(theme, "Name, such as X-Api-Key (empty = back)", "", true)?;
    if name.is_empty() {
        return Ok(None);
    }
    let value = Password::with_theme(theme)
        .with_prompt("Value")
        .interact()?;
    let mut all: Vec<Value> = names
        .iter()
        .filter(|n| !n.eq_ignore_ascii_case(&name))
        .map(keep)
        .collect();
    all.push(json!({"name": name, "value": value}));
    Ok(Some(json!(all)))
}

fn one_webhook(link: &Link, theme: &ColorfulTheme, v: &Value, w: &Value) -> Result<()> {
    let id = text(w, "id");
    let path = format!("{HOOKS}/{id}");
    println!("\n{}", style(clean(text(w, "name"))).bold());
    if !text(w, "about").is_empty() {
        println!("  {}", clean(text(w, "about")));
    }
    let folders: Vec<String> = rows(&w["folders"])
        .iter()
        .filter_map(Value::as_str)
        .map(clean)
        .collect();
    let s = &w["sources"];
    let count = rows(&s["ids"]).len();
    let mut who = Vec::new();
    if s["you"] == true {
        who.push("you".to_string());
    }
    if s["outside"] == true {
        who.push("outside Memora".into());
    }
    match text(s, "agents") {
        "all" => who.push("all agents".into()),
        "only" => who.push(format!("{count} agents")),
        "except" => who.push(format!("all agents but {count}")),
        _ => {}
    }
    let fields: Vec<&str> = HOOK_FIELDS
        .iter()
        .filter(|f| rows(&w["fields"]).iter().any(|x| x == f.0))
        .map(|f| f.1.split(':').next().unwrap_or(f.0))
        .collect();
    let row = |label: &str, v: String| println!("  {:<12} {v}", style(label).dim());
    row("State", text(w, "state").into());
    row(
        "Goes to",
        match super::hook_apps::name_of(text(w, "app")) {
            Some(a) => format!("{a} · {}", clean(text(w, "host"))),
            None => clean(text(w, "host")),
        },
    );
    row("Told about", told_words(v, w));
    row("Whose", who.join(", "));
    row(
        "Folders",
        if folders.is_empty() {
            "all".into()
        } else {
            folders.join(", ")
        },
    );
    row(
        "May say",
        if fields.is_empty() {
            "only how many".into()
        } else {
            fields.join(", ")
        },
    );
    row("Sent", every_words(w));
    if let Some(t) = w["expires_at"].as_i64() {
        row("Ends", local(t));
    }
    if let Some(t) = w["old_until"].as_i64() {
        row("Old key", format!("signs along, ends {}", local(t)));
    }
    if !text(w, "note").is_empty() {
        println!(
            "  {} {}",
            style("!").yellow().bold(),
            clean(text(w, "note"))
        );
    }
    for d in rows(&w["deliveries"]).iter().take(5) {
        println!(
            "  {:<12} {} {} {}",
            ago(d["at"].as_i64().unwrap_or(0)),
            if d["ok"] == true {
                style("✓").green()
            } else {
                style("✗").red()
            },
            clean(text(d, "event")),
            style(clean(text(d, "error"))).dim()
        );
    }
    println!();
    if text(w, "status") == "revoked" {
        if choose(theme, "Action", &["Delete", "Back"])? == Some(0) && sure(theme, "Delete it?")? {
            link.post(&path, json!({ "action": "delete" }))?;
            ok("Deleted.");
        }
        return Ok(());
    }
    let active = text(w, "status") == "active";
    let acts = [
        "Send a test",
        if active { "Pause" } else { "Turn on" },
        "Change the name",
        "Change the app or its address",
        "Change what it is told about",
        "Change whose doings, and in which folders",
        "Change what a message may say",
        "Change when it is sent",
        "Token it sends along",
        "Headers of your own",
        "End date",
        "Certificate of your own",
        "Show the key and address",
        "New key",
        "Revoke (off for good)",
        "Delete",
        "Back",
    ];
    let mut b = json!({ "id": id });
    match choose(theme, "Action", &acts)? {
        Some(0) => return test_webhook(link, theme, w),
        Some(1) => {
            let action = if active { "pause" } else { "activate" };
            link.post(&path, json!({ "action": action }))?;
            ok(if active { "Paused." } else { "On." });
            return Ok(());
        }
        Some(2) => {
            b["name"] = json!(line(theme, "Name", text(w, "name"), false)?);
            b["about"] = json!(line(theme, "What it is for", text(w, "about"), true)?);
        }
        Some(3) => {
            let Some(goes) = super::hook_apps::ask(theme)? else {
                return Ok(());
            };
            b["app"] = goes["app"].clone();
            b["url"] = goes["url"].clone();
            // Another server never gets the headers of this one; the same one keeps them.
            let theirs = rows(&goes["headers"]);
            let kept = rows(&w["headers"]).into_iter().filter(|n| {
                !theirs
                    .iter()
                    .any(|h| text(h, "name").eq_ignore_ascii_case(n.as_str().unwrap_or("")))
            });
            let same = goes["url"]
                .as_str()
                .is_some_and(|u| u.contains(text(w, "host")));
            let mut all: Vec<Value> = kept.filter(|_| same).map(|n| json!({"name": n})).collect();
            all.extend(theirs.clone());
            b["headers"] = json!(all);
        }
        Some(4) => {
            let Some(e) = ask_events(theme, v, &rows(&w["events"]))? else {
                println!("Nothing ticked, nothing changed.");
                return Ok(());
            };
            b["events"] = json!(e);
        }
        Some(5) => {
            let Some(s) = ask_sources(link, theme, s)? else {
                return Ok(());
            };
            b["sources"] = s;
            b["folders"] = json!(ask_folders(theme, &folders)?);
        }
        Some(6) => {
            let Some(f) = ask_fields(theme, &rows(&w["fields"]))? else {
                return Ok(());
            };
            b["fields"] = json!(f);
        }
        Some(7) => {
            let Some(n) = ask_every(theme, v, w["every"].as_i64().unwrap_or(0))? else {
                return Ok(());
            };
            b["every"] = json!(n);
        }
        Some(8) => {
            b["token"] = json!(Password::with_theme(theme)
                .with_prompt("Token, sent as Authorization: Bearer (empty = none)")
                .allow_empty_password(true)
                .interact()?);
        }
        Some(9) => {
            let Some(h) = change_headers(theme, w)? else {
                return Ok(());
            };
            b["headers"] = h;
        }
        Some(10) => {
            let days = line(theme, "Ends after how many days (empty = never)", "", true)?;
            b["expires_at"] = match days.as_str() {
                "" => Value::Null,
                d => match d.parse::<i64>() {
                    Ok(n) if (1..=3650).contains(&n) => json!(memora_state::now() + n * 86_400),
                    _ => bail!("a number of days, 1 to 3650"),
                },
            };
        }
        Some(11) => {
            let at = json!({ "webhook": id });
            return super::certificates::for_server(link, theme, text(w, "host"), at);
        }
        Some(12) => {
            let pw = Password::with_theme(theme)
                .with_prompt("Your Memora password (empty = back)")
                .allow_empty_password(true)
                .interact()?;
            if !pw.is_empty() {
                show_secret(&link.post(&format!("{path}/secret"), json!({ "current": pw }))?);
            }
            return Ok(());
        }
        Some(13) => {
            let ways = [
                "End the old key at once (someone may have seen it)",
                "Let the old key sign along for a day",
                "Let the old key sign along for a week",
                "Back",
            ];
            if let Some(i @ 0..=2) = choose(theme, "New key", &ways)? {
                let hours = [0, 24, 168][i];
                let b = json!({"action": "rotate", "keep_hours": hours});
                show_secret(&link.post(&path, b)?);
            }
            return Ok(());
        }
        Some(i @ (14 | 15)) => {
            let (action, ask) = [
                ("revoke", "Revoke it? It never sends again."),
                ("delete", "Delete it?"),
            ][i - 14];
            if sure(theme, ask)? {
                link.post(&path, json!({ "action": action }))?;
                ok("Done.");
            }
            return Ok(());
        }
        _ => return Ok(()),
    }
    if save_webhook(link, theme, b)?.is_some() {
        ok("Saved. A new address starts as a test.");
    }
    Ok(())
}

// ---------------- /backup auto ----------------

const PLAN: &str = "/api/backups/auto";

pub(super) fn auto_backup(ctx: &Ctx, theme: &ColorfulTheme) -> Result<()> {
    with_link(ctx, "Automatic backups", |link| loop {
        let v = link.get(PLAN)?;
        let p = &v["plan"];
        println!("{}", style("Automatic backups").bold());
        if p.is_null() {
            println!(
                "  Not set up. What you choose, in one checked file, in a folder on the server,"
            );
            println!("  such as one on another drive.");
            if choose(theme, "Action", &["Set it up", "Back"])? != Some(0) {
                return Ok(());
            }
            plan(link, theme, &v)?;
            continue;
        }
        let on = p["enabled"] == true;
        println!(
            "  {} · {} · {} · {}",
            if on {
                style("on").green()
            } else {
                style("off").dim()
            },
            when(&p["cadence"]),
            kept_words(p),
            clean(text(p, "folder"))
        );
        if v["connected"] == false {
            println!(
                "  {} The folder is not there: is the drive connected?",
                style("!").yellow().bold()
            );
        } else if v["same_disk"] == true {
            println!(
                "  {} It is on the same disk as your notes; both would go with it.",
                style("!").yellow().bold()
            );
        }
        if let Some(t) = p["next_run"].as_i64().filter(|_| on) {
            println!("  next {}", local(t));
        }
        if v["locked"] == true {
            println!("  locked with a password of their own; the stored keys are in them");
        } else if let Some(seal) = v["key_seal"].as_str() {
            println!(
                "  Keep a copy of {} apart from these backups: without it, the keys of",
                clean(seal)
            );
            println!("  model providers and webhooks are entered again after a restore.");
        }
        show_last(&p["last"]);
        for f in rows(&v["files"]).iter().take(5) {
            println!("  {}", backup_line(f));
        }
        println!();
        let acts = [
            "Back up now",
            "Open a backup: what is in it, how long it is kept",
            if on { "Turn off" } else { "Turn on" },
            "Change the folder, the time, what goes in, how long it stays or the password",
            "Delete a backup",
            "Back",
        ];
        match choose(theme, "Action", &acts)? {
            Some(0) => run_backup(link)?,
            Some(1) => open_backup(link, theme, &rows(&v["files"]))?,
            Some(2) => {
                let folder = text(p, "folder").to_string();
                save_plan(link, theme, json!({ "enabled": !on, "folder": folder }))?;
            }
            Some(3) => plan(link, theme, &v)?,
            Some(4) => delete_auto(link, theme, &rows(&v["files"]))?,
            _ => return Ok(()),
        }
    })
}

fn mega(bytes: &Value) -> String {
    super::server::size(bytes.as_u64().unwrap_or(0))
}

fn backup_line(f: &Value) -> String {
    format!(
        "{:<12} {:>9}  {}{}",
        ago(f["at"].as_i64().unwrap_or(0)),
        mega(&f["size"]),
        clean(text(f, "name")),
        if f["pinned"] == true {
            "  (always kept)"
        } else {
            ""
        }
    )
}

/// The parts of a backup, in the same words as the web interface.
fn show_parts(parts: &Value) {
    for p in rows(parts) {
        let (name, holds) = match text(&p, "id") {
            "settings" => (
                "Settings and agents",
                "your account, agents and their keys, access rules, the activity log",
            ),
            "mnemo" => (
                NAME,
                "its chats, what it knows about you, models, schedules, webhooks, approvals",
            ),
            "notes" => ("Notes and files", "every note, board and picture"),
            "history" => (
                "Earlier versions",
                "how each note was before, so you can go back to it",
            ),
            other => (other, ""),
        };
        println!(
            "  {:<20} {:>9}  {}",
            clean(name),
            mega(&p["size"]),
            style(holds).dim()
        );
    }
}

/// One backup: what is in it, how long it stays, and keeping it for good.
fn open_backup(link: &Link, theme: &ColorfulTheme, files: &[Value]) -> Result<()> {
    if files.is_empty() {
        println!("No backups yet.");
        return Ok(());
    }
    let mut items: Vec<String> = files.iter().map(backup_line).collect();
    items.push("Back".into());
    let Some(f) = choose(theme, "Backup", &items)?.and_then(|i| files.get(i)) else {
        return Ok(());
    };
    let name = text(f, "name");
    println!("{}", style(clean(name)).bold());
    show_parts(&link.get(&format!("{PLAN}/holds?name={}", enc(name)))?["parts"]);
    let pinned = f["pinned"] == true;
    if pinned {
        println!("  Always kept: it has no end date, and new backups never replace it.");
    } else if let Some(t) = f["until"].as_i64() {
        println!("  Goes {}, when a newer one takes its place.", local(t));
    } else {
        println!("  Kept as it is while automatic backups are off.");
    }
    let act = if pinned {
        "Let it go when its time comes"
    } else {
        "Always keep this one"
    };
    if choose(theme, "Action", &[act, "Back"])? == Some(0) {
        link.post(
            &format!("{PLAN}/keep"),
            json!({ "name": name, "on": !pinned }),
        )?;
        ok(if pinned {
            "It is replaced in turn again."
        } else {
            "Kept for good."
        });
    }
    Ok(())
}

fn delete_auto(link: &Link, theme: &ColorfulTheme, files: &[Value]) -> Result<()> {
    let mut items: Vec<String> = files.iter().map(backup_line).collect();
    items.push("Back".into());
    let Some(f) = choose(theme, "Delete", &items)?.and_then(|i| files.get(i)) else {
        return Ok(());
    };
    let pw = Password::with_theme(theme)
        .with_prompt("Your Memora password, to delete it for good (empty = back)")
        .allow_empty_password(true)
        .interact()?;
    if !pw.is_empty() {
        link.post(
            &format!("{PLAN}/delete"),
            json!({ "name": f["name"], "current": pw }),
        )?;
        ok("Deleted.");
    }
    Ok(())
}

fn show_last(l: &Value) {
    if l.is_null() {
        return;
    }
    let at = ago(l["at"].as_i64().unwrap_or(0));
    if l["ok"] == true {
        println!(
            "  last {at}: {} {}",
            style("✓").green(),
            clean(text(l, "file"))
        );
    } else {
        println!(
            "  last {at}: {} {}",
            style("✗").red(),
            clean(text(l, "error"))
        );
    }
    for w in rows(&l["warnings"]) {
        println!(
            "  {} {}",
            style("!").yellow(),
            clean(w.as_str().unwrap_or(""))
        );
    }
}

/// The server asks for the owner's password for every change of the plan.
fn save_plan(link: &Link, theme: &ColorfulTheme, mut b: Value) -> Result<()> {
    let pw = Password::with_theme(theme)
        .with_prompt("Your Memora password (empty = back)")
        .allow_empty_password(true)
        .interact()?;
    if pw.is_empty() {
        println!("Nothing changed.");
        return Ok(());
    }
    b["current"] = json!(pw);
    link.post(PLAN, b)?;
    ok("Saved.");
    Ok(())
}

fn plan(link: &Link, theme: &ColorfulTheme, v: &Value) -> Result<()> {
    let p = &v["plan"];
    let folder = line(
        theme,
        "Folder on the server, such as /mnt/usb/memora (empty = back)",
        text(p, "folder"),
        true,
    )?;
    if folder.is_empty() {
        return Ok(());
    }
    let now = if p.is_null() {
        json!({ "at": 180 })
    } else {
        p["cadence"].clone()
    };
    let Some(cadence) = ask_when(theme, &now)? else {
        return Ok(());
    };
    let Some(mut b) = ask_backup(link, theme, p, v["has_history"] == true, false)? else {
        return Ok(());
    };
    b["enabled"] = json!(true);
    b["folder"] = json!(folder);
    b["cadence"] = json!(cadence);
    if let Some(lock) = ask_lock(theme, v["locked"] == true)? {
        b["lock"] = json!(lock);
    }
    save_plan(link, theme, b)
}

fn kept_words(p: &Value) -> String {
    match text(p, "keep_by") {
        "days" => format!("each kept {} days", p["keep"]),
        "always" => "all kept".into(),
        _ => format!("keeps {}", p["keep"]),
    }
}

/// What goes in and how long it stays, starting from `was`; `one` is a single backup made now.
/// `None` to go back.
fn ask_backup(
    link: &Link,
    theme: &ColorfulTheme,
    was: &Value,
    history: bool,
    one: bool,
) -> Result<Option<Value>> {
    println!("As they are on the disk now:");
    show_parts(&link.get("/api/backups/parts")?["parts"]);
    let ids = ["settings", "mnemo", "vault", "history"];
    let ids = &ids[..if history { 4 } else { 3 }];
    let names: Vec<&str> = ids
        .iter()
        .map(|id| crate::db::part_name(if *id == "vault" { "notes" } else { id }))
        .collect();
    let on: Vec<bool> = ids.iter().map(|id| was[*id] == true).collect();
    let picked = loop {
        let Some(p) = MultiSelect::with_theme(theme)
            .with_prompt("What goes in (space to tick, enter to go on, esc = back)")
            .items(&names)
            .defaults(&on)
            .interact_opt()?
        else {
            return Ok(None);
        };
        if !p.is_empty() {
            break p;
        }
        println!("Tick at least one.");
    };
    let mut b = json!({ "history": false });
    for (i, id) in ids.iter().enumerate() {
        b[*id] = json!(picked.contains(&i));
    }
    let mut ways = vec![
        ("days", "For a number of days"),
        ("always", "Until I delete it"),
    ];
    if !one {
        ways.insert(0, ("count", "The newest ones; one more deletes the oldest"));
    }
    let labels: Vec<&str> = ways.iter().map(|w| w.1).collect();
    let Some((by, _)) = choose(theme, "How long to keep", &labels)?.and_then(|i| ways.get(i))
    else {
        return Ok(None);
    };
    b["keep_by"] = json!(by);
    if *by != "always" {
        let (ask, max, usual) = if *by == "count" {
            ("How many", 365, 7)
        } else {
            ("How many days", 3650, 30)
        };
        let same = text(was, "keep_by") == *by;
        let n: u64 = Input::with_theme(theme)
            .with_prompt(ask)
            .default(was["keep"].as_u64().filter(|_| same).unwrap_or(usual))
            .validate_with(move |n: &u64| {
                if (1..=max).contains(n) {
                    Ok(())
                } else {
                    Err(format!("1 to {max}"))
                }
            })
            .interact_text()?;
        b["keep"] = json!(n);
    }
    Ok(Some(b))
}

/// `/backup`: one now, with whatever the owner wants in it. Without a running server only the
/// databases can be copied.
pub(super) fn backup_now(ctx: &Ctx, theme: &ColorfulTheme) -> Result<()> {
    if ctx.server.is_none() {
        println!("The server is not running, so this copies the settings and {NAME} only.");
        return crate::db::console_backup(ctx);
    }
    with_link(ctx, "Backing up", |link| {
        let history = link.get(RESTORE)?["history"] == true;
        let Some(mut b) = ask_backup(link, theme, &Value::Null, history, true)? else {
            return Ok(());
        };
        if let Some(lock) = ask_lock(theme, false)? {
            b["lock"] = json!(lock);
        }
        b["days"] = b["keep"].clone();
        link.post("/api/backups/make", b)?;
        println!("Backing up…");
        let from = Instant::now();
        while from.elapsed() < WATCH {
            std::thread::sleep(Duration::from_millis(500));
            let v = link.get("/api/backups")?;
            if v["running"] != true {
                show_last(&v["made"]);
                if v["made"]["ok"] == true {
                    let dir = std::path::absolute(ctx.state.join("backups"))?;
                    println!("  in {}", dir.display());
                }
                return Ok(());
            }
        }
        println!("It goes on in the server; /backup list shows it when it is done.");
        Ok(())
    })
}

/// The password of the backups: a new one, `""` to leave them open, `None` for as it is.
fn ask_lock(theme: &ColorfulTheme, locked: bool) -> Result<Option<String>> {
    println!("Locked backups are encrypted with a password of their own. The stored keys of model");
    println!("providers and webhooks go in only then. Without the password nobody opens them.");
    let mut acts = vec![if locked {
        "Keep them locked"
    } else {
        "Leave them open"
    }];
    acts.push(if locked {
        "Another password"
    } else {
        "Lock them"
    });
    if locked {
        acts.push("Leave them open from now on");
    }
    match choose(theme, "Password", &acts)? {
        Some(1) => {}
        Some(2) => return Ok(Some(String::new())),
        _ => return Ok(None),
    }
    let pw = Password::with_theme(theme)
        .with_prompt("Password of the backups (12 characters or more)")
        .with_confirmation("Once more", "They are not the same")
        .interact()?;
    Ok(Some(pw))
}

// ---------------- /restore ----------------

const RESTORE: &str = "/api/restore";

/// Follow a restore until it needs something. The answer is how it is getting on.
fn wait_job(link: &Link, id: &str) -> Result<Value> {
    loop {
        let j = link.get(&format!("{RESTORE}/job/{id}"))?;
        if j["state"] != "working" {
            return Ok(j);
        }
        std::thread::sleep(Duration::from_millis(400));
    }
}

/// Open a backup, asking for its password as often as it takes. `None` to go back.
fn open_for_restore(link: &Link, theme: &ColorfulTheme, mut b: Value) -> Result<Option<Value>> {
    loop {
        println!("Opening…");
        let id = link.post(&format!("{RESTORE}/look"), b.clone())?["id"].clone();
        let j = wait_job(link, id.as_str().unwrap_or(""))?;
        match text(&j, "state") {
            "open" => return Ok(Some(j["look"].clone())),
            "failed" => bail!("{}", clean(text(&j, "error"))),
            state => {
                if state == "password" {
                    println!("That is not the password of this backup.");
                }
                let pw = Password::with_theme(theme)
                    .with_prompt("Password of this backup (empty = back)")
                    .allow_empty_password(true)
                    .interact()?;
                if pw.is_empty() {
                    link.post(&format!("{RESTORE}/cancel"), json!({ "id": id }))?;
                    return Ok(None);
                }
                b["id"] = id;
                b["password"] = json!(pw);
            }
        }
    }
}

pub(super) fn restore(ctx: &Ctx, theme: &ColorfulTheme) -> Result<()> {
    with_link(ctx, "Restoring", |link| {
        let auto = rows(&link.get(PLAN)?["files"]);
        let here = rows(&link.get("/api/backups")?["backups"]);
        let mut items: Vec<String> = auto.iter().map(backup_line).collect();
        items.extend(here.iter().map(|b| {
            format!(
                "{:<12} {:>9}  {}{}",
                ago(b["modified"].as_i64().unwrap_or(0)),
                mega(&b["size"]),
                clean(text(b, "name")),
                if text(b, "kind") == "zip" {
                    ""
                } else {
                    "  (settings and Mnemo)"
                }
            )
        }));
        items.push("Another file on the server…".into());
        items.push("Back".into());
        let Some(i) = choose(theme, "Restore from", &items)? else {
            return Ok(());
        };
        let from = if let Some(f) = auto.get(i) {
            json!({"from": "auto", "name": f["name"]})
        } else if let Some(f) = here.get(i - auto.len()) {
            json!({"from": "server", "name": f["name"]})
        } else if i == items.len() - 2 {
            let path = line(theme, "Its whole path (empty = back)", "", true)?;
            if path.is_empty() {
                return Ok(());
            }
            json!({"from": "path", "name": path})
        } else {
            return Ok(());
        };
        let Some(look) = open_for_restore(link, theme, from)? else {
            return Ok(());
        };
        let id = text(&look, "id").to_string();
        crate::db::describe(&look);
        match start_restore(link, theme, &look)? {
            Some(at) => follow_restore(ctx, link, &id, at),
            None => {
                link.post(&format!("{RESTORE}/cancel"), json!({ "id": id }))?;
                println!("Nothing changed.");
                Ok(())
            }
        }
    })
}

/// What comes back, how, and the password. The answer is when it started.
fn start_restore(link: &Link, theme: &ColorfulTheme, look: &Value) -> Result<Option<i64>> {
    let now = link.get(RESTORE)?;
    let has_vault = !now["vault"].is_null();
    let ids: Vec<String> = rows(&look["parts"])
        .iter()
        .map(|p| text(p, "id").to_string())
        .filter(|id| has_vault || !matches!(id.as_str(), "notes" | "history"))
        .collect();
    let names: Vec<&str> = ids.iter().map(|id| crate::db::part_name(id)).collect();
    let Some(picked) = MultiSelect::with_theme(theme)
        .with_prompt("What comes back (space to tick, enter to go on)")
        .items(&names)
        .defaults(&vec![true; names.len()])
        .interact_opt()?
        .filter(|p| !p.is_empty())
    else {
        return Ok(None);
    };
    let parts: Vec<&String> = picked.iter().map(|i| &ids[*i]).collect();
    let has = |id: &str| parts.iter().any(|p| *p == id);
    let mut notes = "add";
    if has("notes") {
        let ways = [
            "Add what is missing; the notes that are there stay as they are",
            "Also replace the notes that changed since",
            "Make everything as in the backup; newer notes are moved away",
        ];
        match choose(theme, "The notes that are there now", &ways)? {
            Some(0) => {}
            Some(1) => notes = "replace",
            Some(2) => notes = "exact",
            _ => return Ok(None),
        }
    }
    let mut keep = true;
    if let (true, Some(account)) = (has("settings"), now["account"].as_str()) {
        let ways = [
            format!("Go on signing in as {}, as now", clean(account)),
            format!(
                "Sign in with the account from the backup ({})",
                clean(look["account"].as_str().unwrap_or("none"))
            ),
        ];
        match choose(theme, "Your account", &ways)? {
            Some(0) => {}
            Some(1) => keep = false,
            _ => return Ok(None),
        }
    }
    if has("settings") {
        println!(
            "The notes folder, address, port and backup plan of this server stay as they are."
        );
    }
    println!("The server starts again, which takes a moment. What is replaced is kept.");
    loop {
        let pw = Password::with_theme(theme)
            .with_prompt("Your Memora password, to restore now (empty = back)")
            .allow_empty_password(true)
            .interact()?;
        if pw.is_empty() {
            return Ok(None);
        }
        let b = json!({
            "id": look["id"], "parts": parts, "notes": notes, "keep_account": keep, "current": pw,
        });
        match link.post(&format!("{RESTORE}/start"), b) {
            Ok(v) => return Ok(Some(v["at"].as_i64().unwrap_or(0))),
            Err(e) => println!("{}", style(format!("{e:#}")).red()),
        }
    }
}

/// The server stops, restores and starts again; what it wrote about it is in the state folder.
fn follow_restore(ctx: &Ctx, link: &Link, id: &str, at: i64) -> Result<()> {
    println!("Restoring…");
    let from = Instant::now();
    loop {
        if from.elapsed() > WATCH {
            println!(
                "It goes on in the server; how it went is in the web interface, under Backups."
            );
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(500));
        if let Ok(j) = link.get(&format!("{RESTORE}/job/{id}")) {
            if j["state"] == "open" {
                bail!("nothing was changed: {}", clean(text(&j, "error")));
            }
        }
        let state = ctx.state.clone();
        let last = crate::db::as_owner(&ctx.state, move || {
            Ok(json!(memora_state::restore::last(&state)))
        })?;
        if last["at"].as_i64().is_some_and(|t| t >= at) {
            crate::db::tell(&last);
            return Ok(());
        }
    }
}

fn run_backup(link: &Link) -> Result<()> {
    link.post(&format!("{PLAN}/run"), json!({}))?;
    println!("Backing up…");
    let from = Instant::now();
    while from.elapsed() < WATCH {
        std::thread::sleep(Duration::from_millis(700));
        let v = link.get(PLAN)?;
        if v["running"] != true {
            show_last(&v["plan"]["last"]);
            return Ok(());
        }
    }
    println!("It goes on in the server; look again with /backup auto.");
    Ok(())
}

// ---------------- /outside ----------------

pub(super) fn outside(ctx: &Ctx, theme: &ColorfulTheme) -> Result<()> {
    with_link(ctx, "Changes from outside", |link| loop {
        let list = rows(&link.get("/api/outside")?["items"]);
        if list.is_empty() {
            println!("No changes made outside Memora.");
            return Ok(());
        }
        println!(
            "{} {}",
            style("New changes from outside Memora").bold(),
            style("(by hand or by another app, such as a sync tool)").dim()
        );
        let mut items: Vec<String> = list
            .iter()
            .map(|i| {
                let (mark, what) = match text(i, "kind") {
                    "added" => (style("+").green(), "new".to_string()),
                    "removed" => (style("−").red(), "deleted".into()),
                    _ => (
                        style("→").cyan(),
                        format!("from {}", clean(text(i, "from"))),
                    ),
                };
                let notes = match (text(i, "what"), i["notes"].as_i64()) {
                    ("folder", Some(n)) => format!(", folder with {n} notes"),
                    _ => String::new(),
                };
                format!(
                    "{mark} {}  {}",
                    clean(text(i, "path")),
                    style(format!("{what}{notes}")).dim()
                )
            })
            .collect();
        items.push(format!("Mark all {} as seen", list.len()));
        items.push("Back".into());
        let body = match choose(theme, "Pick one to mark it as seen", &items)? {
            Some(i) if i < list.len() => json!({ "paths": list[i]["paths"] }),
            Some(i) if i == list.len() => json!({ "all": true }),
            _ => return Ok(()),
        };
        link.post("/api/outside/seen", body)?;
        ok("Marked as seen.");
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_when_something_runs() {
        let c = |every: &str, days: &[i64]| {
            when(&json!({"every": every, "days": days, "at": 450, "tz": "UTC"}))
        };
        assert_eq!(c("day", &[]), "every day at 07:30 (UTC)");
        assert_eq!(c("week", &[1, 5]), "Mon, Fri at 07:30 (UTC)");
        assert_eq!(c("month", &[31]), "day 31 of every month at 07:30 (UTC)");
    }

    #[test]
    fn reads_a_time_of_day() {
        assert_eq!(minutes("7:05"), Some(425));
        assert_eq!(minutes("23:59"), Some(1439));
        for bad in ["24:00", "7", "7:60", "x:10", ""] {
            assert_eq!(minutes(bad), None, "{bad}");
        }
    }
}
