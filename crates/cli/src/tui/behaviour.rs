//! `/mnemo setup` beyond its models, and `/mnemo about`: how Mnemo works, the models for each
//! job and to fall back on, its tools, and what it knows about the owner.

use super::approvals::{clean, text};
use super::jobs::{choose, line, rows, sure};
use super::link::Link;
use super::mnemo::{pick_model, Chat};
use super::{agents, chat, pick};
use crate::{manage::ago, ok};
use anyhow::{bail, Result};
use console::style;
use dialoguer::theme::ColorfulTheme;
use dialoguer::{MultiSelect, Select};
use serde_json::{json, Value};

const STATE: &str = "/api/assistant/state";
const PREFS: &str = "/api/assistant/prefs";
const ABOUT: &str = "/api/assistant/memory";

/// Pages of `/mnemo setup`, in the order `open` takes them.
pub(super) const PAGES: [&str; 6] = [
    "Behaviour: permission, instructions, sources, thinking",
    "Jobs: who reads and makes pictures, speaks, listens",
    "Fallback models: when a model does not answer",
    "Sub-agents: which models they run on, and whether they ask",
    "Tools: what Mnemo and its sub-agents can use",
    "About you: what Mnemo knows",
];

pub(super) fn open(link: &Link, theme: &ColorfulTheme, page: usize) -> Result<()> {
    match page {
        0 => behaviour(link, theme),
        1 => jobs(link, theme),
        2 => fallbacks(link, theme),
        3 => subs(link, theme),
        4 => tools(link, theme),
        _ => about(link, theme),
    }
}

fn set(link: &Link, key: &str, v: Value) -> Result<()> {
    link.post(PREFS, json!({ key: v }))?;
    ok("Saved.");
    Ok(())
}

/// What Mnemo may do without asking, from the most careful to the freest.
const MAY: [(&str, &str); 5] = [
    ("read", "Read only: it never changes notes"),
    ("ask", "Ask first: it asks before every change"),
    (
        "big",
        "Ask for big changes: only small edits go ahead by themselves",
    ),
    (
        "free",
        "Never ask: notes change freely, sub-agents still ask",
    ),
    ("auto", "Full auto: nothing asks, a few sub-agents included"),
];

/// A mode in words.
pub(super) fn may(mode: &str) -> &'static str {
    MAY.iter().find(|m| m.0 == mode).map_or("", |m| m.1)
}

fn behaviour(link: &Link, theme: &ColorfulTheme) -> Result<()> {
    loop {
        let mut state = link.get(STATE)?;
        let p = &state["prefs"];
        let may = p["permission"].as_str().unwrap_or("ask").to_string();
        let own = text(p, "system_prompt").to_string();
        let v = link.get(agents::SOURCES)?;
        let sources = v["agents"]["mnemo"]
            .as_bool()
            .unwrap_or(v["others"] == true);
        let first = own.lines().next().unwrap_or("");
        let items = [
            format!(
                "Permission          {}",
                MAY.iter()
                    .find(|m| m.0 == may)
                    .map_or("", |m| m.1.split(':').next().unwrap_or(""))
            ),
            format!(
                "Your instructions   {}",
                if first.is_empty() {
                    "none".into()
                } else {
                    console::truncate_str(&clean(first), 40, "…").into_owned()
                }
            ),
            format!("Gives sources       {}", if sources { "yes" } else { "no" }),
            format!(
                "Thinking            {}",
                p["thinking"].as_str().unwrap_or("auto")
            ),
            "Back".into(),
        ];
        match choose(theme, "How Mnemo works, in every chat", &items)? {
            Some(0) => {
                let at = MAY.iter().position(|m| m.0 == may).unwrap_or(0);
                if let Some(i) = Select::with_theme(theme)
                    .with_prompt("Permission")
                    .items(&MAY.map(|m| m.1))
                    .default(at)
                    .interact_opt()?
                {
                    set(link, "permission", json!(MAY[i].0))?;
                }
            }
            Some(1) => instructions(link, theme, &own)?,
            Some(2) => agents::source_of(link, theme, "mnemo", "Mnemo")?,
            Some(3) => {
                let c = Chat::new(&state);
                chat::think(link, theme, &mut state, &c, "")?;
            }
            _ => return Ok(()),
        }
    }
}

fn instructions(link: &Link, theme: &ColorfulTheme, own: &str) -> Result<()> {
    println!("  In your own words: the language to answer in, how to name notes, folders to");
    println!("  leave alone. At most 4000 characters.");
    let mut acts = vec!["Write them in your editor", "Type one line here"];
    if !own.is_empty() {
        acts.push("Remove them");
    }
    acts.push("Back");
    let new = match choose(theme, "Your instructions", &acts)? {
        Some(0) => match pick::edit(own)? {
            Some(t) => t.trim().to_string(),
            None => {
                println!("Nothing changed.");
                return Ok(());
            }
        },
        Some(1) => {
            let l = line(theme, "Instructions (empty = back)", "", true)?;
            if l.is_empty() {
                return Ok(());
            }
            l
        }
        Some(2) if !own.is_empty() => String::new(),
        _ => return Ok(()),
    };
    if new.chars().count() > 4000 {
        bail!(
            "that is {} characters; at most 4000 fit",
            new.chars().count()
        );
    }
    set(
        link,
        "system_prompt",
        if new.is_empty() {
            Value::Null
        } else {
            json!(new)
        },
    )
}

/// `provider/model` as it is listed, or a word when there is none.
fn model_name(key: &str, none: &str) -> String {
    match key {
        "" => none.into(),
        k => clean(k),
    }
}

fn jobs(link: &Link, theme: &ColorfulTheme) -> Result<()> {
    const JOBS: [(&str, &str); 4] = [
        ("vision", "Reads pictures"),
        ("image", "Makes pictures"),
        ("tts", "Reads replies aloud"),
        ("stt", "Turns speech into text"),
    ];
    const VOICES: [&str; 11] = [
        "alloy", "ash", "ballad", "coral", "echo", "fable", "nova", "onyx", "sage", "shimmer",
        "verse",
    ];
    loop {
        let state = link.get(STATE)?;
        let p = &state["prefs"];
        let voice = p["voice"].as_str().unwrap_or("alloy");
        let asks = p["confirm_subagents"].as_bool().unwrap_or(true);
        let mut items: Vec<String> = JOBS
            .iter()
            .map(|(k, w)| format!("{w:<24} {}", model_name(text(&p["roles"], k), "nobody")))
            .collect();
        items.push(format!("{:<24} {voice}", "Voice"));
        items.push(format!(
            "{:<24} {}",
            "Ask before sub-agents",
            if asks { "yes" } else { "no" }
        ));
        items.push("Back".into());
        match choose(theme, "What the chat's model may not do itself", &items)? {
            Some(i) if i < JOBS.len() => {
                let now = text(&p["roles"], JOBS[i].0);
                let to = match choose(theme, JOBS[i].1, &["Pick a model", "Nobody", "Back"])? {
                    Some(0) => pick_model(theme, &state, now)?,
                    Some(1) => Some(String::new()),
                    _ => None,
                };
                if let Some(to) = to {
                    // The four are saved together.
                    let mut roles = p["roles"].as_object().cloned().unwrap_or_default();
                    roles.insert(JOBS[i].0.into(), json!(to));
                    set(link, "roles", json!(roles))?;
                }
            }
            Some(4) => {
                let at = VOICES.iter().position(|v| *v == voice).unwrap_or(0);
                if let Some(i) = Select::with_theme(theme)
                    .with_prompt("Voice")
                    .items(&VOICES)
                    .default(at)
                    .interact_opt()?
                {
                    set(link, "voice", json!(VOICES[i]))?;
                }
            }
            Some(5) => {
                println!("  Sub-agents use tokens of their own. In Auto they never ask.");
                if let Some(i) = Select::with_theme(theme)
                    .with_prompt("Ask before sub-agents run")
                    .items(&["Yes", "No"])
                    .default(usize::from(!asks))
                    .interact_opt()?
                {
                    set(link, "confirm_subagents", json!(i == 0))?;
                }
            }
            _ => return Ok(()),
        }
    }
}

fn fallbacks(link: &Link, theme: &ColorfulTheme) -> Result<()> {
    println!("  When a chat's model fails, Mnemo carries on with these, in this order.");
    order(link, theme, "fallback_models", "Fallback models")
}

/// The chat's own model, in the order for sub-agents.
const PARENT: &str = "parent";

fn subs(link: &Link, theme: &ColorfulTheme) -> Result<()> {
    loop {
        let ask = link.get(STATE)?["prefs"]["confirm_subagents"] != false;
        let items = [
            "Which models they run on, in order".to_string(),
            format!("Ask before they run  {}", if ask { "yes" } else { "no" }),
            "Back".into(),
        ];
        match choose(theme, "Sub-agents", &items)? {
            Some(0) => {
                println!("  The next one takes over only when the one before does not answer. With none left,");
                println!("  the sub-agent stops and waits in /needs until you pick a model.");
                order(link, theme, "sub_order", "Models of sub-agents")?;
            }
            Some(1) => set(link, "confirm_subagents", json!(!ask))?,
            _ => return Ok(()),
        }
    }
}

/// Change a list of models kept in the owner's order under the preference `key`.
fn order(link: &Link, theme: &ColorfulTheme, key: &str, title: &str) -> Result<()> {
    let sub = key == "sub_order";
    loop {
        let state = link.get(STATE)?;
        let mut list: Vec<String> = rows(&state["prefs"][key])
            .iter()
            .filter_map(|m| m.as_str().map(str::to_string))
            .collect();
        if sub && list.is_empty() {
            list.push(PARENT.into());
        }
        let mut items: Vec<String> = list
            .iter()
            .enumerate()
            .map(|(i, m)| match m.as_str() {
                PARENT => format!("{}  the chat's own model", i + 1),
                m => format!("{}  {}", i + 1, clean(m)),
            })
            .collect();
        let n = list.len();
        let own = sub && n < 5 && !list.iter().any(|m| m == PARENT);
        if n < 5 {
            items.push(format!("{} Add a model", style("+").green().bold()));
        }
        if own {
            items.push(format!(
                "{} Add the chat's own model",
                style("+").green().bold()
            ));
        }
        items.push("Back".into());
        let Some(i) = choose(theme, title, &items)? else {
            return Ok(());
        };
        if i < n {
            let mut acts = Vec::new();
            if i > 0 {
                acts.push("Move up");
            }
            if i + 1 < n {
                acts.push("Move down");
            }
            if !sub || n > 1 {
                acts.push("Remove");
            }
            acts.push("Back");
            match choose(theme, &items[i], &acts)?.map(|a| acts[a]) {
                Some("Move up") => list.swap(i, i - 1),
                Some("Move down") => list.swap(i, i + 1),
                Some("Remove") => {
                    list.remove(i);
                }
                _ => continue,
            }
        } else if i == n && n < 5 {
            match pick_model(theme, &state, "")? {
                Some(m) if list.contains(&m) => {
                    println!("It is in the list already.");
                    continue;
                }
                Some(m) => list.push(m),
                None => continue,
            }
        } else if own && i == n + 1 {
            list.push(PARENT.into());
        } else {
            return Ok(());
        }
        let v = if list.is_empty() || (sub && list == [PARENT]) {
            Value::Null
        } else {
            json!(list)
        };
        set(link, key, v)?;
    }
}

/// Tools of Mnemo's own that a sub-agent never has.
const MAIN_ONLY: [&str; 5] = [
    "delegate",
    "ask_owner",
    "update_plan",
    "view_image",
    "answer_message",
];

fn tools(link: &Link, theme: &ColorfulTheme) -> Result<()> {
    loop {
        let state = link.get(STATE)?;
        let p = &state["prefs"];
        let demand = p["tools_on_demand"].as_bool().unwrap_or(true);
        let off = |k: &str| rows(&p[k]);
        let count = |k: &str| match off(k).len() {
            0 => "all on".to_string(),
            n => format!("{n} off"),
        };
        let items = [
            format!("Mnemo's tools         {}", count("tools_off_main")),
            format!("Its sub-agents' tools  {}", count("tools_off_sub")),
            format!(
                "Opens tools when needed  {}",
                if demand {
                    "yes"
                } else {
                    "no, all in every request"
                }
            ),
            "Back".into(),
        ];
        println!(
            "  {}",
            style("It never deletes for good, reads keys, changes settings, browses or runs commands.")
                .dim()
        );
        match choose(theme, "Tools", &items)? {
            Some(i @ (0 | 1)) => {
                let key = ["tools_off_main", "tools_off_sub"][i];
                let was = off(key);
                let names: Vec<String> = rows(&state["tools"])
                    .iter()
                    .chain(&rows(&state["own_tools"]))
                    .filter_map(|t| t.as_str().map(str::to_string))
                    .filter(|t| i == 0 || !MAIN_ONLY.contains(&t.as_str()))
                    .collect();
                let labels: Vec<String> = names
                    .iter()
                    .map(|t| {
                        let reads = memora_mcp::activity::is_read_only(t);
                        let own = !memora_mcp::is_catalog_tool(t);
                        let kind = match (own, reads) {
                            (true, _) => "Mnemo's own",
                            (_, true) => "reads",
                            _ => "changes notes",
                        };
                        format!("{t:<24} {}", style(kind).dim())
                    })
                    .collect();
                let on: Vec<bool> = names
                    .iter()
                    .map(|t| !was.iter().any(|w| w == t.as_str()))
                    .collect();
                let Some(picked) = MultiSelect::with_theme(theme)
                    .with_prompt("Ticked = on (Space ticks, a = all, Enter saves, Esc leaves it)")
                    .items(&labels)
                    .defaults(&on)
                    .max_length(15)
                    .report(false)
                    .interact_opt()?
                else {
                    continue;
                };
                let now: Vec<&String> = names
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !picked.contains(i))
                    .map(|(_, t)| t)
                    .collect();
                let v = if now.is_empty() {
                    Value::Null
                } else {
                    json!(now)
                };
                set(link, key, v)?;
            }
            Some(2) => set(link, "tools_on_demand", json!(!demand))?,
            _ => return Ok(()),
        }
    }
}

/// `/mnemo about`: what Mnemo noted about the owner, and whether it may.
pub(super) fn about(link: &Link, theme: &ColorfulTheme) -> Result<()> {
    loop {
        let v = link.get(ABOUT)?;
        let mut list = rows(&v["items"]);
        list.sort_by_key(|i| std::cmp::Reverse(i["at"].as_i64()));
        let learn = v["learn"] != false;
        if list.is_empty() {
            println!("Mnemo knows nothing about you yet.");
        }
        let mut items: Vec<String> = list
            .iter()
            .map(|i| {
                let by = if text(i, "by") == "owner" {
                    "added by you"
                } else {
                    "learned"
                };
                format!(
                    "{}  {}",
                    clean(text(i, "text")),
                    style(format!("{by} {}", ago(i["at"].as_i64().unwrap_or(0)))).dim()
                )
            })
            .collect();
        items.push(format!("{} Tell it something", style("+").green().bold()));
        items.push(format!(
            "Learns about you from chats: {}",
            if learn { "yes" } else { "no" }
        ));
        items.push("Back".into());
        let n = list.len();
        let Some(i) = choose(theme, "What Mnemo knows about you", &items)? else {
            return Ok(());
        };
        if let Some(m) = list.get(i) {
            let at = format!("{ABOUT}/{}", text(m, "id"));
            match choose(theme, &items[i], &["Change it", "Forget it", "Back"])? {
                Some(0) => {
                    let to = line(
                        theme,
                        "New text (empty = back)",
                        &clean(text(m, "text")),
                        true,
                    )?;
                    if !to.is_empty() {
                        link.post(&at, json!({ "text": to }))?;
                        ok("Saved.");
                    }
                }
                Some(1) if sure(theme, "Forget it?")? => {
                    link.post(&format!("{at}/delete"), json!({}))?;
                    ok("Forgotten.");
                }
                _ => {}
            }
        } else if i == n {
            let t = line(
                theme,
                "Something Mnemo should know (empty = back)",
                "",
                true,
            )?;
            if !t.is_empty() {
                link.post(ABOUT, json!({ "text": t }))?;
                ok("Noted. Mnemo reads it in every chat.");
            }
        } else if i == n + 1 {
            set(link, "learn_me", json!(!learn))?;
        } else {
            return Ok(());
        }
    }
}
