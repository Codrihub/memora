//! `/mnemo`: chat with Mnemo, the notes agent, from the console.
//!
//! There is one Mnemo. The console talks to the running server's own Mnemo routes
//! (`/api/assistant/*`), so chats, models, keys and settings are the same ones the
//! browser shows, and every action Mnemo takes is recorded in Activity under its name.
//! For that the console opens a short-lived owner session on this machine
//! (shown in /sessions as "console") and ends it when you leave the chat.

use super::approvals::clean;
use super::link::{Link, Replying};
use super::pick::enc;
use super::{behaviour, chat};
use crate::{ok, Ctx};
use anyhow::{anyhow, bail, Context, Result};
use console::style;
use dialoguer::theme::ColorfulTheme;
use dialoguer::{Confirm, Input, Password, Select};
use serde_json::{json, Value};
use std::io::Write;
use std::sync::{Arc, Mutex};

pub(super) const NAME: &str = "Mnemo";

/// `/mnemo [setup|about|usage]`.
pub(crate) fn run(ctx: &Ctx, theme: &ColorfulTheme, arg: Option<&str>) -> Result<()> {
    let link = Link::open(ctx, NAME)?;
    let (arg, rest) = match arg.and_then(|a| a.split_once(char::is_whitespace)) {
        Some((a, rest)) => (Some(a), rest.trim()),
        None => (arg, ""),
    };
    let res = match arg {
        Some("setup" | "settings" | "models") => setup(&link, theme),
        Some("about" | "me") => behaviour::about(&link, theme),
        Some("usage" | "tokens") => usage(&link, rest),
        Some(_) => {
            println!(
                "{} {} takes {}, {}, {} or nothing.",
                style("?").yellow().bold(),
                style("/mnemo").cyan(),
                style("setup").cyan(),
                style("about").cyan(),
                style("usage").cyan()
            );
            Ok(())
        }
        None => chat(&link, theme),
    };
    link.close(ctx);
    res
}

// ---------------- chat ----------------

pub(super) struct Chat {
    pub(super) id: Option<String>,
    pub(super) title: String,
    pub(super) model: String,
    /// Notes, folders and images attached to the next message.
    pub(super) attach: Vec<Value>,
    /// Gone when the owner leaves it.
    pub(super) fleeting: bool,
}

impl Chat {
    /// A chat that starts with the next message, on the default model.
    pub(super) fn new(state: &Value) -> Chat {
        Chat {
            id: None,
            title: "New chat".into(),
            model: default_model(state),
            attach: Vec::new(),
            fleeting: false,
        }
    }

    /// An earlier chat, from the server's `session`.
    fn open(sess: &Value, state: &Value) -> Chat {
        Chat {
            id: sess["id"].as_str().map(str::to_string),
            title: clean(sess["title"].as_str().unwrap_or("Chat")),
            model: sess["model"]
                .as_str()
                .filter(|m| !m.is_empty())
                .map_or_else(|| default_model(state), str::to_string),
            ..Chat::new(state)
        }
    }
}

pub(super) fn usable_models(state: &Value) -> Vec<(String, String, bool)> {
    let providers = state["providers"].as_array().cloned().unwrap_or_default();
    let ok = |p: &str| {
        providers.iter().any(|x| {
            x["id"] == p
                && x["enabled"] == true
                && (x["key_hint"].as_str().is_some_and(|h| !h.is_empty()) || x["kind"] == "custom")
        })
    };
    let mut out: Vec<(String, String, bool)> = state["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["hidden"] != true && ok(m["provider_id"].as_str().unwrap_or("")))
        .map(|m| {
            let key = format!(
                "{}/{}",
                m["provider_id"].as_str().unwrap_or(""),
                m["model_id"].as_str().unwrap_or("")
            );
            let label = m["label"]
                .as_str()
                .filter(|l| !l.is_empty())
                .or(m["model_id"].as_str())
                .unwrap_or("")
                .to_string();
            (key, label, m["pinned"] == true)
        })
        .collect();
    // Pinned first, then provider and model: the order the server and the browser use.
    let parts = |k: &str| {
        k.split_once('/')
            .map(|(p, m)| (p.to_string(), m.to_string()))
    };
    out.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| parts(&a.0).cmp(&parts(&b.0))));
    out
}

pub(super) fn default_model(state: &Value) -> String {
    let list = usable_models(state);
    let d = state["prefs"]["default_model"].as_str().unwrap_or("");
    if list.iter().any(|m| m.0 == d) {
        return d.to_string();
    }
    list.first().map(|m| m.0.clone()).unwrap_or_default()
}

fn chat(link: &Link, theme: &ColorfulTheme) -> Result<()> {
    let mut state = link.get("/api/assistant/state")?;
    if usable_models(&state).is_empty() {
        println!(
            "{} {NAME} has no model yet. Connect OpenAI, Anthropic or an OpenAI-compatible server first.",
            style("!").yellow().bold()
        );
        let go = Confirm::with_theme(theme)
            .with_prompt("Set one up now?")
            .default(true)
            .interact_opt()?;
        if go != Some(true) {
            return Ok(());
        }
        setup(link, theme)?;
        state = link.get("/api/assistant/state")?;
        if usable_models(&state).is_empty() {
            return Ok(());
        }
    }
    let Some(mut c) = pick_chat(link, theme, &state, "")? else {
        return Ok(());
    };
    banner(&c, &state);
    let mut draft = String::new();
    while let Ok(line) = Input::<String>::with_theme(theme)
        .with_prompt(style("you").cyan().bold().to_string())
        .with_initial_text(std::mem::take(&mut draft))
        .allow_empty(true)
        .interact_text()
    {
        let text = line.trim();
        if text.is_empty() {
            continue;
        }
        // A refusal is about this one message or command, not about the chat.
        match turn(link, theme, &mut state, &mut c, text) {
            Ok(true) => {}
            Ok(false) => break,
            Err(e) => {
                println!(
                    "{} {}",
                    style("error:").red().bold(),
                    clean(&format!("{e:#}"))
                );
                if !text.starts_with('/') {
                    draft = text.to_string();
                }
            }
        }
    }
    chat::leave(link, &c);
    Ok(())
}

pub(super) fn refresh(link: &Link, state: &mut Value) {
    if let Ok(s) = link.get("/api/assistant/state") {
        *state = s;
    }
}

/// One line of the owner: a command, or a message for Mnemo. `false` leaves the chat.
fn turn(
    link: &Link,
    theme: &ColorfulTheme,
    state: &mut Value,
    c: &mut Chat,
    text: &str,
) -> Result<bool> {
    match text {
        "/exit" | "/quit" | "/q" | "/back" => return Ok(false),
        "/help" | "/?" => {
            chat_help();
            return Ok(true);
        }
        "/new" => {
            // A new chat starts with the default (pinned) model, like in the browser.
            refresh(link, state);
            chat::switch(link, c, Chat::new(state));
            ok(&format!(
                "New chat with {}: your next message starts it.",
                c.model
            ));
            return Ok(true);
        }
        "/read" | "/ask" | "/big" | "/free" | "/auto" => {
            link.post("/api/assistant/prefs", json!({ "permission": &text[1..] }))?;
            refresh(link, state);
            ok(&format!("{}.", super::behaviour::may(&text[1..])));
            return Ok(true);
        }
        "/pin" | "/default" | "/unpin" => {
            let model = if c.model.is_empty() {
                default_model(state)
            } else {
                c.model.clone()
            };
            let off = text == "/unpin";
            link.post(
                "/api/assistant/prefs",
                json!({ "default_model": if off { Value::Null } else { json!(model) } }),
            )?;
            refresh(link, state);
            if off {
                ok("New chats use the first pinned model again.");
            } else {
                ok(&format!(
                    "New chats now start with {model}, here and in the browser."
                ));
            }
            return Ok(true);
        }
        t if t == "/search" || t.starts_with("/search ") => {
            let q = t.strip_prefix("/search").unwrap_or("").trim();
            if q.is_empty() {
                println!(
                    "  {} /search words from any earlier chat",
                    style("usage:").dim()
                );
                return Ok(true);
            }
            if let Some(next) = search_chats(link, theme, state, q)? {
                chat::switch(link, c, next);
                banner(c, state);
            }
            return Ok(true);
        }
        t if t == "/export" || t.starts_with("/export ") => {
            // The chat as a Markdown file, in this folder unless a path is given.
            let Some(id) = c.id.clone() else {
                ok("Nothing to export yet: send a message first.");
                return Ok(true);
            };
            let md = link.get_text(&format!("/api/assistant/sessions/{id}/export"))?;
            let given = t.strip_prefix("/export").unwrap_or("").trim();
            let file = if given.is_empty() {
                let stem: String = c
                    .title
                    .chars()
                    .map(|ch| {
                        if ch.is_alphanumeric() || ch == '-' {
                            ch
                        } else {
                            ' '
                        }
                    })
                    .collect::<String>()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join("-");
                format!(
                    "{}.md",
                    if stem.is_empty() {
                        "mnemo-chat".into()
                    } else {
                        stem.chars().take(60).collect::<String>()
                    }
                )
            } else {
                given.to_string()
            };
            match std::fs::write(&file, md) {
                Ok(()) => ok(&format!("Saved the chat to {file}")),
                Err(e) => println!(
                    "{} could not write {file}: {e}",
                    style("error:").red().bold()
                ),
            }
            return Ok(true);
        }
        "/details" => {
            match last_error().lock().ok().and_then(|e| e.clone()) {
                Some(e) if !e.is_empty() => println!("{}", safe(&e)),
                _ => ok("No error in this session."),
            }
            return Ok(true);
        }
        "/retry" | "/regenerate" => {
            // The last message again; the reply it had stays as a version (/version).
            let Some(id) = c.id.clone() else {
                ok("Nothing to run again yet: send a message first.");
                return Ok(true);
            };
            let mut body = json!({});
            if !c.model.is_empty() {
                body["model"] = json!(c.model);
            }
            stream_reply(link, &format!("/api/assistant/sessions/{id}/rerun"), body)?;
            return Ok(true);
        }
        "/activity" => {
            // What Mnemo did lately, and who it was for (the same log as the browser).
            let r = link.get("/api/logs?range=7d&actor=Mnemo&limit=60")?;
            let rows: Vec<&Value> = r["events"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|e| e["type"] == "ai_activity" && e["phase"] == "start")
                .take(15)
                .collect();
            if rows.is_empty() {
                ok("Mnemo has done nothing in the last 7 days.");
            }
            for e in rows {
                println!(
                    "  {}  {}  {}",
                    style(clean(&e["time"].as_str().unwrap_or("").replace('T', " "))).dim(),
                    super::ai::sentence(e),
                    style(clean(
                        &e["for"]
                            .as_str()
                            .map(|f| format!("for {f}"))
                            .unwrap_or_default()
                    ))
                    .dim()
                );
            }
            return Ok(true);
        }
        t if t.starts_with("/memory ") => {
            let pct = match t["/memory ".len()..].trim().trim_end_matches('%') {
                "auto" => json!(null),
                "75" => json!(75),
                "50" => json!(50),
                "25" => json!(25),
                _ => {
                    ok("Compact at which point? /memory auto, 75, 50 or 25 (percent of the model's memory).");
                    return Ok(true);
                }
            };
            link.post(
                "/api/assistant/prefs",
                json!({ "compact_pct": pct.clone() }),
            )?;
            ok(&match pct.as_i64() {
                Some(p) => format!("Chats are compacted at {p}% of the model's memory."),
                None => format!("{NAME} compacts a chat when its memory is nearly full."),
            });
            return Ok(true);
        }
        "/compact" | "/memory" => {
            let Some(id) = c.id.clone() else {
                ok("Nothing to compact yet: this chat has no messages.");
                return Ok(true);
            };
            if text == "/compact" {
                println!("  {}", style("compacting the chat's memory…").dim());
                match link.post(&format!("/api/assistant/sessions/{id}/compact"), json!({})) {
                    Ok(r) if r["ok"] == true => ok(&format!(
                        "{} older messages compacted into a summary.",
                        r["messages"].as_u64().unwrap_or(0)
                    )),
                    Ok(r) => ok(r["reason"].as_str().unwrap_or("Nothing to compact yet.")),
                    Err(e) => println!("{} {e:#}", style("error:").red().bold()),
                }
            }
            let r = link.get(&format!("/api/assistant/sessions/{id}"))?;
            let cx = &r["context"];
            if let (Some(u), Some(w)) = (cx["used"].as_i64(), cx["window"].as_i64()) {
                println!(
                    "  {} {} of {} tokens ({}%) with {}. Near {} the older messages are compacted into a summary{}.",
                    style("memory").cyan(),
                    tokens(u),
                    tokens(w),
                    if w > 0 { u * 100 / w } else { 0 },
                    clean(cx["model"].as_str().unwrap_or("")),
                    tokens(cx["compact_at"].as_i64().unwrap_or(0)),
                    match cx["compactions"].as_u64().unwrap_or(0) {
                        0 => String::new(),
                        1 => " (compacted once so far)".into(),
                        n => format!(" (compacted {n} times so far)"),
                    }
                );
                chat::memory_parts(cx);
            }
            return Ok(true);
        }
        t if t == "/chats" || t.starts_with("/chats ") => {
            let which = t.strip_prefix("/chats").unwrap_or("").trim();
            if let Some(days) = which.strip_prefix("clean") {
                chat::clean_up(link, theme, c, state, days.trim())?;
            } else if let Some(next) = pick_chat(link, theme, state, which)? {
                chat::switch(link, c, next);
                banner(c, state);
            }
            return Ok(true);
        }
        "/model" => {
            *state = link.get("/api/assistant/state")?;
            if let Some(m) = pick_model(theme, state, &c.model)? {
                c.model = m;
                if let Some(id) = &c.id {
                    let _ = link.post(
                        &format!("/api/assistant/sessions/{id}"),
                        json!({ "model": c.model }),
                    );
                }
                ok(&format!("Model: {}", c.model));
            }
            return Ok(true);
        }
        "/setup" => {
            setup(link, theme)?;
            *state = link.get("/api/assistant/state")?;
            return Ok(true);
        }
        "/detach" => {
            c.attach.clear();
            ok("Nothing attached.");
            return Ok(true);
        }
        t if t.starts_with("/attach") || t.starts_with("/image") => {
            let arg = t.split_once(' ').map(|(_, a)| a.trim()).unwrap_or("");
            if arg.is_empty() {
                println!(
                    "  {} /attach Folder/Note.md, /attach Folder (a whole folder) or /image /path/to/picture.png",
                    style("usage:").dim()
                );
                return Ok(true);
            }
            match attach_item(link, t.starts_with("/image"), arg) {
                Ok(item) => {
                    println!(
                        "  {} {} {}",
                        style("+").green().bold(),
                        item["title"].as_str().unwrap_or(arg),
                        style("goes with your next message (/detach to drop)").dim()
                    );
                    c.attach.push(item);
                }
                Err(e) => println!("{} {e:#}", style("error:").red().bold()),
            }
            return Ok(true);
        }
        t if t.starts_with('/') => {
            match chat::command(link, theme, state, c, t)? {
                chat::Next::Stay => {}
                chat::Next::Say(text, edit) => say(link, theme, c, &text, edit, None)?,
                chat::Next::Answer(text, to) => say(link, theme, c, &text, None, Some(to))?,
                chat::Next::Unknown => println!(
                    "{} No command or skill {}. {} lists them all.",
                    style("?").yellow().bold(),
                    style(clean(t.split_whitespace().next().unwrap_or(t))).cyan(),
                    style("/help").cyan()
                ),
            }
            return Ok(true);
        }
        _ => {}
    }
    say(link, theme, c, text, None, None)?;
    Ok(true)
}

/// Send a message and show the reply. `edit`: the owner's earlier message it takes the place of.
fn say(
    link: &Link,
    theme: &ColorfulTheme,
    c: &mut Chat,
    text: &str,
    edit: Option<i64>,
    reply: Option<i64>,
) -> Result<()> {
    if c.id.is_none() {
        let r = link.post(
            "/api/assistant/sessions",
            json!({ "scope": "global", "model": c.model, "fleeting": c.fleeting }),
        )?;
        c.id = r["session"]["id"].as_str().map(str::to_string);
    }
    let id =
        c.id.clone()
            .ok_or_else(|| anyhow!("the chat could not be started"))?;
    let mut body = json!({ "text": text });
    chat::add_zone(&mut body);
    if !c.model.is_empty() {
        body["model"] = json!(c.model);
    }
    if !c.attach.is_empty() {
        body["attach"] = c
            .attach
            .iter()
            .map(|a| json!({"kind": a["kind"], "path": a["path"]}))
            .collect();
    }
    if let Some(e) = edit {
        body["edit"] = json!(e);
    }
    if let Some(r) = reply {
        body["reply_to"] = json!(r);
    }
    let path = format!("/api/assistant/sessions/{id}/chat");
    match stream_reply(link, &path, body.clone()) {
        // Answering in the browser, or for a schedule.
        Err(e) if edit.is_none() && e.to_string().contains("still answering") => {
            chat::while_busy(link, theme, &id, body)?
        }
        r => drop(r?),
    }
    c.attach.clear();
    answer_asks(link, theme, &id, &c.model)?;
    if c.title == "New chat" {
        // The name the chat got meanwhile, the same one the browser shows.
        let named = link.get(&format!("/api/assistant/sessions/{id}")).ok();
        c.title = named
            .map(|r| clean(r["session"]["title"].as_str().unwrap_or("")))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| clean(text).chars().take(60).collect());
    }
    Ok(())
}

fn banner(c: &Chat, state: &Value) {
    println!();
    println!(
        "  {}  {}",
        style(NAME).cyan().bold(),
        style("· your notes agent, the same one as in the browser").dim()
    );
    println!(
        "  {} {}   {} {}",
        style("chat").dim(),
        c.title,
        style("model").dim(),
        if c.model.is_empty() {
            default_model(state)
        } else {
            c.model.clone()
        }
    );
    println!(
        "  {}",
        style(format!(
            "Type a message. /help lists the commands. While it thinks, {NOW_KEY} has it answer now and Ctrl+C stops it. /exit leaves."
        ))
        .dim()
    );
    println!();
}

const CHAT_HELP: &[(&str, &[(&str, &str)])] = &[
    (
        "Your message",
        &[
            (
                "/attach",
                "attach a note (Folder/Note.md) or a folder to the next message",
            ),
            (
                "/image",
                "attach a picture file; Mnemo can put it beside a note",
            ),
            ("/detach", "drop what you attached"),
            ("/skills", "your skills; /NAME runs one"),
            (
                "/edit",
                "change one of your messages; the old one stays as a version",
            ),
            (
                "/version",
                "the next version of an edited message or a new reply",
            ),
            (
                "/retry",
                "run your last message again; the old reply stays as a version",
            ),
            (
                "/reply",
                "answer one message of this chat, Mnemo's or your own",
            ),
            (
                "/queue",
                "messages that wait for a reply to end: change, send, drop",
            ),
        ],
    ),
    (
        "How it answers",
        &[
            ("/model", "choose the model for this chat (pinned first)"),
            (
                "/pin",
                "use this chat's model for new chats too; /unpin undoes it",
            ),
            (
                "/think",
                "how hard it thinks: auto, off, low, medium, high…",
            ),
            ("/read", "it only reads, and never changes notes"),
            ("/ask", "it asks before every change"),
            ("/big", "small edits go ahead, it asks before big changes"),
            ("/free", "it never asks about notes; sub-agents still ask"),
            ("/auto", "nothing asks, a few sub-agents included"),
            ("/plan", "its plan for this chat; /plan clear puts it away"),
            (
                "/stop",
                "stop a reply that runs elsewhere (Ctrl+C stops the one on screen)",
            ),
            ("/now", NOW_HELP),
        ],
    ),
    (
        "This chat",
        &[
            (
                "/memory",
                "how full its memory is; /memory 50 (or 75, 25, auto) sets when it is compacted",
            ),
            ("/compact", "fold the older messages into a summary now"),
            ("/rename", "give it a name: /rename Trip to Lisbon"),
            ("/keep", "keep it at the top of your chats; again undoes it"),
            ("/archive", "put it away; again brings it back"),
            ("/save", "keep it as a note in the folder Mnemo chats"),
            (
                "/export",
                "save it as a Markdown file (here, or /export path.md)",
            ),
            ("/delete", "delete it"),
        ],
    ),
    (
        "Other chats",
        &[
            ("/new", "start a new chat"),
            ("/fleeting", "start one that is gone when you leave it"),
            (
                "/chats",
                "open another; also /chats all, archived, clean 30",
            ),
            ("/search", "find words in any earlier chat and open it"),
        ],
    ),
    (
        "More",
        &[
            ("/activity", "what Mnemo did lately, and who it was for"),
            ("/details", "the full error of the last failed reply"),
            ("/setup", "models, behaviour, jobs, tools"),
            (
                "/exit",
                "leave the chat (Ctrl+C at an empty line ends the console)",
            ),
        ],
    ),
];

fn chat_help() {
    for (group, list) in CHAT_HELP {
        println!("{}", style(group).bold());
        for (c, d) in *list {
            println!("  {} {d}", style(format!("{c:<10}")).cyan());
        }
    }
}

/// Text of several lines from the server, safe to print.
pub(super) fn safe(s: &str) -> String {
    s.split('\n').map(clean).collect::<Vec<_>>().join("\n")
}

/// Show an opened chat; a reply still running in it (left in the browser, or an @mnemo
/// request) shows up to its question, then streams live.
fn open_replay(link: &Link, id: &str, full: &Value) -> Result<()> {
    if full["running"] != true {
        replay(&full["messages"]);
        return Ok(());
    }
    let msgs = full["messages"].as_array().cloned().unwrap_or_default();
    let upto = msgs
        .iter()
        .rposition(|m| m["role"] == "user")
        .map_or(msgs.len(), |i| i + 1);
    replay(&Value::Array(msgs[..upto].to_vec()));
    println!(
        "  {}",
        style(format!("{NAME} is still working on this…")).dim()
    );
    stream_reply(
        link,
        &format!("/api/assistant/sessions/{id}/live"),
        Value::Null,
    )
    .map(drop)
}

/// `/search`: every chat that said the words; pick a hit to open its chat.
fn search_chats(
    link: &Link,
    theme: &ColorfulTheme,
    state: &Value,
    q: &str,
) -> Result<Option<Chat>> {
    let r = link.get(&format!("/api/assistant/search?q={}&limit=40", enc(q)))?;
    let hits: Vec<&Value> = r["hits"].as_array().into_iter().flatten().collect();
    if hits.is_empty() {
        ok(&format!("Nothing in your chats says \"{q}\"."));
        return Ok(None);
    }
    let items: Vec<String> = hits
        .iter()
        .map(|h| {
            let who = match h["role"].as_str() {
                Some("user") => "you",
                Some("assistant") => NAME,
                _ => "title",
            };
            format!(
                "{}  {}",
                clean(h["title"].as_str().unwrap_or("Chat")),
                style(format!(
                    "{who}: {}",
                    clean(h["snippet"].as_str().unwrap_or(""))
                ))
                .dim()
            )
        })
        .collect();
    let Some(i) = Select::with_theme(theme)
        .with_prompt(format!("{} hits for \"{q}\" (Esc to go back)", hits.len()))
        .items(&items)
        .default(0)
        .interact_opt()?
    else {
        return Ok(None);
    };
    let id = hits[i]["chat"].as_str().unwrap_or("").to_string();
    let full = link.get(&format!("/api/assistant/sessions/{id}"))?;
    open_replay(link, &id, &full)?;
    Ok(Some(Chat::open(&full["session"], state)))
}

/// Chats the picker shows at first.
const RECENT: usize = 15;

/// Pick a chat or start one. `which`: "" (the newest), "all" or "archived".
fn pick_chat(
    link: &Link,
    theme: &ColorfulTheme,
    state: &Value,
    which: &str,
) -> Result<Option<Chat>> {
    let list = link.get("/api/assistant/sessions")?;
    let mut sessions: Vec<Value> = list["sessions"].as_array().cloned().unwrap_or_default();
    let away = sessions.iter().filter(|s| s["archived"] == true).count();
    match which {
        "" => sessions.retain(|s| s["archived"] != true),
        "archived" => sessions.retain(|s| s["archived"] == true),
        "all" => {}
        _ => {
            println!(
                "  {} /chats, /chats all, /chats archived, /chats clean 30",
                style("usage:").dim()
            );
            return Ok(None);
        }
    }
    sessions.sort_by(|a, b| {
        (b["pinned"] == true)
            .cmp(&(a["pinned"] == true))
            .then(b["updated_at"].as_i64().cmp(&a["updated_at"].as_i64()))
    });
    let total = sessions.len();
    if which.is_empty() {
        sessions.truncate(RECENT);
    }
    let mut items = vec![format!("{}  New chat", style("+").green().bold())];
    for s in &sessions {
        let scope = s["scope"].as_str().unwrap_or("global");
        let about = if let Some(p) = scope.strip_prefix("note:") {
            format!("note {}", p.trim_end_matches(".md"))
        } else if let Some(f) = scope.strip_prefix("folder:") {
            format!("folder {f}")
        } else {
            "whole vault".into()
        };
        let state = match (s["running"] == true, s["archived"] == true) {
            (true, _) => " · answering now",
            (_, true) => " · archived",
            _ => "",
        };
        items.push(format!(
            "{}  {}  {}",
            if s["pinned"] == true { "★" } else { " " },
            clean(s["title"].as_str().unwrap_or("Chat")),
            style(clean(&format!(
                "· {} · {about} · {} messages{state}",
                crate::manage::ago(s["updated_at"].as_i64().unwrap_or(0)),
                s["messages"].as_i64().unwrap_or(0)
            )))
            .dim()
        ));
    }
    let more = [("all", total), ("archived", away)]
        .into_iter()
        .filter(|(w, n)| which.is_empty() && *n > if *w == "all" { RECENT } else { 0 })
        .collect::<Vec<_>>();
    for (w, n) in &more {
        items.push(format!("   {}", style(format!("{w} chats ({n})")).cyan()));
    }
    let Some(i) = Select::with_theme(theme)
        .with_prompt(format!("{NAME}: pick a chat (Esc to go back)"))
        .items(&items)
        .default(0)
        .max_length(18)
        .interact_opt()?
    else {
        return Ok(None);
    };
    if i == 0 {
        return Ok(Some(Chat::new(state)));
    }
    let Some(s) = sessions.get(i - 1) else {
        return pick_chat(link, theme, state, more[i - 1 - sessions.len()].0);
    };
    let id = s["id"].as_str().unwrap_or("").to_string();
    let full = link.get(&format!("/api/assistant/sessions/{id}"))?;
    open_replay(link, &id, &full)?;
    Ok(Some(Chat::open(s, state)))
}

/// The last few turns of a chat, so you know where it stands.
pub(super) fn replay(messages: &Value) {
    let msgs: Vec<&Value> = messages
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["role"] != "tool" && !m["content"].as_str().unwrap_or("").is_empty())
        .collect();
    let start = msgs.len().saturating_sub(6);
    if start > 0 {
        println!("  {}", style(format!("… {start} earlier messages")).dim());
    }
    for m in &msgs[start..] {
        let text = safe(m["content"].as_str().unwrap_or(""));
        if m["role"] == "user" {
            println!("{} {}", style("you").cyan().bold(), text);
        } else {
            println!("{} {}", style(NAME).magenta().bold(), text);
        }
    }
}

pub(super) fn pick_model(
    theme: &ColorfulTheme,
    state: &Value,
    current: &str,
) -> Result<Option<String>> {
    let list = usable_models(state);
    if list.is_empty() {
        println!("No model is ready. Use /setup.");
        return Ok(None);
    }
    let def = default_model(state);
    let items: Vec<String> = list
        .iter()
        .map(|(k, l, pinned)| {
            format!(
                "{} {}  {}{}",
                if *pinned { "★" } else { " " },
                clean(l),
                style(clean(k)).dim(),
                if *k == def {
                    style("  default").cyan().to_string()
                } else {
                    String::new()
                }
            )
        })
        .collect();
    let at = list.iter().position(|m| m.0 == current).unwrap_or(0);
    Ok(Select::with_theme(theme)
        .with_prompt("Model")
        .items(&items)
        .default(at)
        .max_length(15)
        .interact_opt()?
        .map(|i| list[i].0.clone()))
}

pub(super) fn tool_words(name: &str) -> &str {
    match name {
        "search_memory" => "Searched notes",
        "read_memory" => "Read a note",
        "list_memory" => "Listed notes",
        "create_memory" => "Created a note",
        "save_memory" => "Saved a note",
        "patch_memory" => "Edited a note",
        "move_memory" => "Moved a note",
        "rename_memory" => "Renamed a note",
        "soft_delete" => "Moved to the Trash",
        "restore_trash" => "Restored from the Trash",
        "add_tags" | "set_tags" => "Tagged",
        "schedule_log" => "Looked at earlier runs",
        "list_folders" => "Listed folders",
        "get_stats" => "Checked the vault",
        other => other,
    }
}

fn subject(args: &Value) -> String {
    if let Some(q) = args["query"].as_str() {
        return clean(&format!("“{q}”"));
    }
    for k in ["path", "folder", "tag", "name", "title"] {
        if let Some(v) = args[k].as_str().filter(|v| !v.is_empty()) {
            return clean(v.trim_end_matches(".md"));
        }
    }
    String::new()
}

/// A note (`.md`), a folder, or (`image`) a picture file on this machine, ready to attach.
fn attach_item(link: &Link, image: bool, arg: &str) -> Result<Value> {
    if image {
        let path = std::path::Path::new(arg);
        let bytes = std::fs::read(path).with_context(|| format!("could not read {arg}"))?;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("image.png");
        let r = link.upload(
            &format!("/api/assistant/uploads?name={}", enc(name)),
            &bytes,
        )?;
        let id = r["id"]
            .as_str()
            .ok_or_else(|| anyhow!("the server kept no image"))?;
        return Ok(
            json!({"kind": "image", "path": id, "title": r["name"].as_str().unwrap_or(name)}),
        );
    }
    let p = arg.trim_matches('/');
    if p.to_ascii_lowercase().ends_with(".md") {
        link.get(&format!("/api/note?path={}", enc(p)))?;
        Ok(
            json!({"kind": "note", "path": p, "title": p.rsplit('/').next().unwrap_or(p).trim_end_matches(".md")}),
        )
    } else {
        Ok(
            json!({"kind": "folder", "path": p, "title": if p.is_empty() { "All notes" } else { p.rsplit('/').next().unwrap_or(p) }}),
        )
    }
}

/// The full error of the last failed reply, shown by `/details`.
fn last_error() -> &'static std::sync::Mutex<Option<String>> {
    static ERR: std::sync::OnceLock<std::sync::Mutex<Option<String>>> = std::sync::OnceLock::new();
    ERR.get_or_init(Default::default)
}

/// A provider error in plain words (HTTP codes and raw bodies stay in `/details`).
fn friendly_error(msg: &str) -> String {
    let m = msg.to_ascii_lowercase();
    // The status the provider answered with decides first: numbers inside a body can be anything.
    let status: u16 = m
        .split("answered ")
        .nth(1)
        .and_then(|r| r.get(..3))
        .and_then(|d| d.parse().ok())
        .unwrap_or(0);
    let head: String = m.chars().take(400).collect();
    let code = |c: &str| {
        let n = c.parse::<u16>().ok();
        match n {
            Some(n) => status == n || (status == 0 && head.contains(c)),
            None => head.contains(c),
        }
    };
    if status >= 500 {
        "The AI provider is not answering right now. Try again in a moment.".into()
    } else if code("401")
        || code("403")
        || code("unauthori")
        || code("forbidden")
        || code("api key")
        || code("invalid key")
    {
        "The AI provider did not accept the key. Check it in /setup.".into()
    } else if code("404") || code("not found") || code("no such model") || code("model_not_found") {
        "The AI provider could not find this model or address. Check it in /setup.".into()
    } else if code("429") || code("rate limit") || code("quota") || code("too many") {
        "The AI provider is busy or out of quota. Try again in a moment.".into()
    } else if code("500")
        || code("502")
        || code("503")
        || code("504")
        || code("overload")
        || code("unavailable")
        || code("bad gateway")
    {
        "The AI provider is not answering right now. Try again in a moment.".into()
    } else if code("certificate") {
        "The AI provider's certificate is not trusted. See Certificate in /setup.".into()
    } else if code("timed out")
        || code("timeout")
        || code("connect")
        || code("network")
        || code("dns")
        || code("unreachable")
    {
        "Could not reach the AI provider. Check the connection and try again.".into()
    } else if m.trim().is_empty() {
        "No reply came back.".into()
    } else if status == 0
        && msg.trim().chars().count() <= 160
        && !msg.contains(['{', '}', '<', '>'])
        && !msg
            .split(|c: char| !c.is_ascii_digit())
            .any(|d| d.len() == 3)
    {
        // Memora's own short messages are already plain; raw provider bodies are not.
        msg.trim().to_string()
    } else {
        "Something went wrong with this reply.".into()
    }
}

/// The question Mnemo asked in the last reply (answered right after it).
fn last_ask() -> &'static std::sync::Mutex<Option<Value>> {
    static ASK: std::sync::OnceLock<std::sync::Mutex<Option<Value>>> = std::sync::OnceLock::new();
    ASK.get_or_init(Default::default)
}

/// Mnemo asked something: pick an option (or type another answer) and send it, as often as
/// it asks again.
pub(super) fn answer_asks(link: &Link, theme: &ColorfulTheme, id: &str, model: &str) -> Result<()> {
    loop {
        let Some(q) = last_ask().lock().ok().and_then(|mut a| a.take()) else {
            return Ok(());
        };
        let opts: Vec<&Value> = q["options"].as_array().into_iter().flatten().collect();
        let mut items: Vec<String> = opts
            .iter()
            .map(|o| {
                let label = clean(o["label"].as_str().unwrap_or(""));
                match o["description"].as_str() {
                    Some(d) if !d.is_empty() => format!("{label}  {}", style(clean(d)).dim()),
                    _ => label,
                }
            })
            .collect();
        if q["allow_other"] != false {
            items.push("Other (type your answer)".into());
        }
        let Some(i) = Select::with_theme(theme)
            .with_prompt(clean(q["question"].as_str().unwrap_or("Mnemo asks")))
            .items(&items)
            .default(0)
            .interact_opt()?
        else {
            return Ok(());
        };
        let to = q["id"].as_str().unwrap_or("");
        let (text, answer) = if i < opts.len() {
            (
                opts[i]["label"].as_str().unwrap_or("").to_string(),
                json!({"to": to, "approve": opts[i]["approve"] == true}),
            )
        } else {
            let t: String = Input::with_theme(theme)
                .with_prompt("your answer")
                .interact_text()?;
            (t, json!({"to": to, "other": true}))
        };
        let mut body = json!({"text": text, "answer": answer});
        if !model.is_empty() {
            body["model"] = json!(model);
        }
        stream_reply(link, &format!("/api/assistant/sessions/{id}/chat"), body)?;
    }
}

/// Shows that a reply is still going while nothing comes in: a turning sign after the last thing
/// written, gone before the next one, so a pause never looks like the end.
struct Pulse(Arc<Mutex<Beat>>);

struct Beat {
    since: std::time::Instant,
    /// The sign is on screen.
    shown: bool,
    /// The last thing written ended its line.
    fresh: bool,
    over: bool,
}

impl Pulse {
    const QUIET: std::time::Duration = std::time::Duration::from_millis(900);
    /// Mnemo's face while it works, as in the browser: it looks one way, blinks, looks the other.
    /// All as wide as each other.
    const FACE: [&'static str; 6] = ["(•‿• )", "(•‿• )", "(-‿- )", "( •‿•)", "( •‿•)", "( -‿-)"];

    fn start() -> Self {
        let beat = Arc::new(Mutex::new(Beat {
            since: std::time::Instant::now(),
            shown: false,
            fresh: true,
            over: !console::Term::stdout().is_term(),
        }));
        let shared = Arc::clone(&beat);
        std::thread::spawn(move || {
            for (n, frame) in "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏".chars().cycle().enumerate() {
                std::thread::sleep(std::time::Duration::from_millis(120));
                let Ok(mut b) = shared.lock() else { return };
                if b.over {
                    return;
                }
                if b.since.elapsed() < Self::QUIET {
                    continue;
                }
                let mut out = std::io::stdout();
                // The cursor stays where the reply goes on; behind a half-written line only the sign fits.
                let sign = if b.fresh {
                    format!(
                        "  {} still working {frame}",
                        Self::FACE[n / 5 % Self::FACE.len()]
                    )
                } else {
                    format!(" {frame}")
                };
                let _ = write!(out, "\x1b[J\x1b7{}\x1b8", style(sign).dim());
                let _ = out.flush();
                b.shown = true;
            }
        });
        Self(beat)
    }

    /// Clear the way for something to be written.
    fn hush(&self) {
        if let Ok(mut b) = self.0.lock() {
            if b.shown {
                let mut out = std::io::stdout();
                let _ = write!(out, "\x1b[J");
                let _ = out.flush();
                b.shown = false;
            }
            b.since = std::time::Instant::now();
        }
    }

    fn wrote(&self, fresh: bool) {
        if let Ok(mut b) = self.0.lock() {
            b.fresh = fresh;
            b.since = std::time::Instant::now();
        }
    }
}

impl Drop for Pulse {
    fn drop(&mut self) {
        self.hush();
        if let Ok(mut b) = self.0.lock() {
            b.over = true;
        }
    }
}

/// Stream one reply (from `/chat`, `/rerun` or `/live`) to the terminal. `false`: there was none.
pub(super) fn stream_reply(link: &Link, path: &str, body: Value) -> Result<bool> {
    let on_screen = Replying::to(path);
    let mut heard = false;
    let mut out = std::io::stdout();
    let mut started = false;
    let mut at_line_start = true;
    let head = |out: &mut std::io::Stdout, started: &mut bool| {
        if !*started {
            let _ = write!(out, "{} ", style(NAME).magenta().bold());
            *started = true;
        }
    };
    // What the reply did, for the one-line summary at the end.
    let (mut steps, mut failed, mut thinking) = (0u32, 0u32, false);
    let started_at = std::time::Instant::now();
    let pulse = Pulse::start();
    let res = link.stream(path, body, |ev| {
        heard = true;
        pulse.hush();
        // Nothing in an event can move the cursor or change colours.
        let of = |v: &Value| safe(v.as_str().unwrap_or(""));
        match ev["type"].as_str().unwrap_or("") {
            "text" => {
                if thinking {
                    let _ = writeln!(out);
                    at_line_start = true;
                    thinking = false;
                }
                head(&mut out, &mut started);
                let d = of(&ev["delta"]);
                let _ = write!(out, "{d}");
                at_line_start = d.ends_with('\n');
                let _ = out.flush();
            }
            "thinking" => {
                let d = of(&ev["delta"]);
                if !thinking {
                    if !at_line_start {
                        let _ = writeln!(out);
                    }
                    let _ = write!(out, "  {} ", style("thinking:").dim().italic());
                    thinking = true;
                }
                let _ = write!(out, "{}", style(d.replace('\n', "\n  ")).dim());
                at_line_start = false;
                let _ = out.flush();
            }
            "now" => {
                if !at_line_start {
                    let _ = writeln!(out);
                }
                let _ = writeln!(out, "  {}", style("answering now").dim().italic());
                (at_line_start, thinking) = (true, false);
            }
            "again" => {
                if !at_line_start {
                    let _ = writeln!(out);
                }
                let _ = writeln!(
                    out,
                    "  {} {}",
                    style("↻").yellow(),
                    style("the model's answer came out broken; asking it again").dim()
                );
                (at_line_start, thinking) = (true, false);
            }
            // Notes, folders and images Mnemo hands over: a list under the reply, not a step.
            "tool_start" if ev["name"] == "show_items" => {}
            // The message its answer is about, quoted above it.
            "tool_start" if ev["name"] == "answer_message" => {}
            "tool_end" if ev["name"] == "answer_message" => {
                if ev["ok"] == true {
                    if !at_line_start {
                        let _ = writeln!(out);
                    }
                    let said = of(&ev["output"]["text"]);
                    let words = said.split_whitespace().collect::<Vec<_>>().join(" ");
                    let line = console::truncate_str(&words, 80, "…").into_owned();
                    let _ = writeln!(out, "  {} {}", style("┃").cyan(), style(line).dim());
                    at_line_start = true;
                }
            }
            "tool_end" if ev["name"] == "show_items" => {
                if !at_line_start {
                    let _ = writeln!(out);
                }
                for it in ev["shown"].as_array().into_iter().flatten() {
                    let kind = it["kind"].as_str().unwrap_or("");
                    let path = of(&it["path"]);
                    let _ = writeln!(
                        out,
                        "  {} {:<6} {}",
                        style("↳").cyan(),
                        kind,
                        if kind == "vault" {
                            "your notes"
                        } else if path.is_empty() {
                            "All notes"
                        } else {
                            &path
                        }
                    );
                }
                at_line_start = true;
            }
            "tool_start" => {
                steps += 1;
                thinking = false;
                if !at_line_start {
                    let _ = writeln!(out);
                }
                let name = ev["name"].as_str().unwrap_or("");
                let sub = subject(&ev["args"]);
                let _ = write!(
                    out,
                    "  {} {}{}",
                    style("⚙").dim(),
                    style(clean(tool_words(name))).dim(),
                    if sub.is_empty() {
                        String::new()
                    } else {
                        style(format!(" {sub}")).dim().to_string()
                    }
                );
                let _ = out.flush();
                at_line_start = false;
            }
            "tool_end" => {
                let ok = ev["ok"] == true;
                if !ok {
                    failed += 1;
                }
                let line = of(&ev["summary"]);
                let ms = ev["ms"].as_u64().unwrap_or(0);
                let mark = if ok {
                    style("✓").green()
                } else {
                    style("✗").red()
                };
                let _ = writeln!(out, "  {mark} {}", style(format!("{line} · {ms} ms")).dim());
                at_line_start = true;
            }
            "ask" => {
                if !at_line_start {
                    let _ = writeln!(out);
                }
                let _ = writeln!(
                    out,
                    "  {} {}",
                    style("?").cyan().bold(),
                    style(of(&ev["question"])).bold()
                );
                if let Ok(mut a) = last_ask().lock() {
                    *a = Some(ev.clone());
                }
                at_line_start = true;
            }
            "steered" => {
                if !at_line_start {
                    let _ = writeln!(out);
                }
                let _ = writeln!(out, "  {} {}", style("↪ you").cyan(), of(&ev["text"]));
                at_line_start = true;
            }
            "compacting" | "compacted" => {
                if !at_line_start {
                    let _ = writeln!(out);
                }
                let line = if ev["type"] == "compacting" {
                    "compacting the chat's memory…".to_string()
                } else {
                    format!(
                        "{} older messages compacted into a summary",
                        ev["messages"].as_u64().unwrap_or(0)
                    )
                };
                let _ = writeln!(out, "  {} {}", style("↻").cyan(), style(line).dim());
                at_line_start = true;
            }
            "notice" => {
                if !at_line_start {
                    let _ = writeln!(out);
                }
                let _ = writeln!(out, "  {}", style(of(&ev["text"])).dim());
                at_line_start = true;
            }
            // A sub-agent at work: one dim line for each thing it does.
            "sub" => {
                let agent = ev["agent"].as_str().unwrap_or("sub-agent");
                let line = match ev["phase"].as_str().unwrap_or("") {
                    "start" => Some(format!(
                        "{agent} ({}) starts",
                        ev["model"].as_str().unwrap_or("")
                    )),
                    "tool" => Some(format!("{agent}: {}", ev["name"].as_str().unwrap_or(""))),
                    "ask" => Some(format!(
                        "{agent} asks: {}",
                        ev["question"].as_str().unwrap_or("")
                    )),
                    "answer" => Some(format!(
                        "Mnemo answers {agent}: {}",
                        ev["answer"].as_str().unwrap_or("")
                    )),
                    "done" => Some(format!("{agent} is done ({} steps)", ev["steps"])),
                    "error" if ev["needs"] == true => Some(format!(
                        "{agent} stopped, its model did not answer: pick another in /needs"
                    )),
                    "error" => Some(format!(
                        "{agent} failed: {}",
                        ev["message"].as_str().unwrap_or("")
                    )),
                    "fallback" => Some(format!(
                        "{agent} goes on with {}",
                        ev["to"].as_str().unwrap_or("the next model")
                    )),
                    _ => None,
                };
                if let Some(line) = line.map(|l| clean(&l)) {
                    if !at_line_start {
                        let _ = writeln!(out);
                    }
                    let _ = writeln!(out, "    {} {}", style("·").dim(), style(line).dim());
                    at_line_start = true;
                }
            }
            "fallback" => {
                if !at_line_start {
                    let _ = writeln!(out);
                }
                let line = format!(
                    "{} did not answer ({}); carrying on with {}",
                    ev["from"].as_str().unwrap_or("the model"),
                    ev["reason"].as_str().unwrap_or("error"),
                    ev["model"].as_str().unwrap_or("the next model")
                );
                let _ = writeln!(
                    out,
                    "  {} {}",
                    style("↪").yellow(),
                    style(clean(&line)).dim()
                );
                at_line_start = true;
            }
            "error" => {
                if !at_line_start {
                    let _ = writeln!(out);
                }
                // A short, plain message; the provider's full error waits for /details.
                let full = ev["message"].as_str().unwrap_or("").to_string();
                let short = friendly_error(&full);
                if let Ok(mut e) = last_error().lock() {
                    *e = Some(full);
                }
                let _ = writeln!(out, "{} {}", style("error:").red().bold(), clean(&short));
                let _ = writeln!(
                    out,
                    "  {}",
                    style("/retry to try again · /details for the full error").dim()
                );
                at_line_start = true;
            }
            "done" => {
                if !at_line_start {
                    let _ = writeln!(out);
                }
                let (i, o) = (
                    ev["input_tokens"].as_u64().unwrap_or(0),
                    ev["output_tokens"].as_u64().unwrap_or(0),
                );
                let mut bits = Vec::new();
                if steps > 0 {
                    bits.push(format!("{steps} step{}", if steps == 1 { "" } else { "s" }));
                }
                if failed > 0 {
                    bits.push(format!("{failed} failed"));
                }
                // The server's own time for the reply (the same the web app shows), else since asked.
                let secs = ev["ms"].as_u64().filter(|ms| *ms > 0).map_or_else(
                    || started_at.elapsed().as_secs_f64(),
                    |ms| ms as f64 / 1000.0,
                );
                bits.push(format!("{secs:.1} s"));
                if let (Some(u), Some(w)) = (
                    ev["context"]["used"].as_i64(),
                    ev["context"]["window"].as_i64(),
                ) {
                    // Against the point picked for compacting, when there is one, as in the web app.
                    let w = match ev["context"]["compact_at"].as_i64() {
                        Some(at) if ev["context"]["compact_pct"].is_number() => at.min(w),
                        _ => w,
                    };
                    if w > 0 {
                        bits.push(format!(
                            "context {} of {} ({}%)",
                            tokens(u),
                            tokens(w),
                            u * 100 / w
                        ));
                    }
                }
                // Added up over the requests, each of which sends the whole chat again.
                if i + o > 0 {
                    bits.push(format!("used {}", tokens((i + o) as i64)));
                }
                if let Some(n) = ev["requests"].as_u64().filter(|n| *n > 0) {
                    bits.push(format!("{n} request{}", if n == 1 { "" } else { "s" }));
                }
                let _ = writeln!(out, "  {}", style(bits.join(" · ")).dim());
                at_line_start = true;
            }
            _ => {}
        }
        pulse.wrote(at_line_start);
    });
    drop(pulse);
    if !at_line_start {
        println!();
    }
    if super::reply_stopped() {
        println!("  {}", style("Stopped. What it wrote so far stays.").dim());
    }
    drop(on_screen);
    match res {
        // Its message went out: what broke was only watching the reply.
        Err(e) if heard => {
            println!(
                "{} {}",
                style("error:").red().bold(),
                clean(&format!("{e:#}"))
            );
            println!(
                "  {}",
                style("The reply goes on in the server; /chats opens it again.").dim()
            );
        }
        r => r?,
    }
    Ok(heard)
}

// ---------------- setup ----------------

/// Which key has the reply on screen answer now.
const NOW_KEY: &str = if cfg!(windows) {
    "Ctrl+Break"
} else {
    "Ctrl+\\"
};
const NOW_HELP: &str = if cfg!(windows) {
    "have a reply that runs elsewhere stop thinking and answer (Ctrl+Break for the one on screen)"
} else {
    "have a reply that runs elsewhere stop thinking and answer (Ctrl+\\ for the one on screen)"
};

/// 128000 -> "128k", 1000000 -> "1M".
pub(super) fn tokens(n: i64) -> String {
    if n >= 1_000_000 {
        format!("{}M", (n as f64 / 1_000_000.0 * 10.0).round() / 10.0)
    } else if n >= 1000 {
        format!("{}k", n / 1000)
    } else {
        n.to_string()
    }
}

fn kind_name(kind: &str) -> &'static str {
    match kind {
        "openai" => "OpenAI",
        "anthropic" => "Anthropic",
        _ => "OpenAI-compatible",
    }
}

fn setup(link: &Link, theme: &ColorfulTheme) -> Result<()> {
    loop {
        let state = link.get("/api/assistant/state")?;
        let providers = state["providers"].as_array().cloned().unwrap_or_default();
        let mut items: Vec<String> = providers
            .iter()
            .map(|p| {
                let id = p["id"].as_str().unwrap_or("");
                let hint = p["key_hint"].as_str().unwrap_or("");
                let models = state["models"]
                    .as_array()
                    .map_or(0, |m| m.iter().filter(|x| x["provider_id"] == id).count());
                format!(
                    "{} {}  {}",
                    if p["enabled"] == true {
                        style("●").green()
                    } else {
                        style("○").dim()
                    },
                    clean(p["label"].as_str().unwrap_or(id)),
                    style(format!(
                        "{} · {} · {models} models · {id}",
                        kind_name(p["kind"].as_str().unwrap_or("")),
                        if hint.is_empty() {
                            "no key".to_string()
                        } else {
                            format!("key ••••{hint}")
                        },
                    ))
                    .dim()
                )
            })
            .collect();
        let n = items.len();
        items.push(format!("{}  Add provider", style("+").green().bold()));
        items.push("Models: pin, hide, default, add".to_string());
        items.push(format!(
            "Default model: {}",
            state["prefs"]["default_model"]
                .as_str()
                .unwrap_or("first pinned")
        ));
        items.extend(behaviour::PAGES.map(str::to_string));
        items.push("Done".to_string());
        let Some(i) = Select::with_theme(theme)
            .with_prompt(format!(
                "{NAME} setup (the same settings as Settings, Mnemo in the browser)"
            ))
            .items(&items)
            .default(n)
            .interact_opt()?
        else {
            return Ok(());
        };
        if i < n {
            provider_menu(link, theme, &providers[i])?;
        } else if i == n {
            add_provider(link, theme, None)?;
        } else if i == n + 1 {
            models(link, theme)?;
        } else if i == n + 2 {
            if let Some(m) = pick_model(
                theme,
                &state,
                state["prefs"]["default_model"].as_str().unwrap_or(""),
            )? {
                link.post("/api/assistant/prefs", json!({ "default_model": m }))?;
                ok(&format!("Default model: {m}"));
            }
        } else if i + 1 < items.len() {
            behaviour::open(link, theme, i - n - 3)?;
        } else {
            return Ok(());
        }
    }
}

fn provider_menu(link: &Link, theme: &ColorfulTheme, p: &Value) -> Result<()> {
    let id = p["id"].as_str().unwrap_or("").to_string();
    let label = clean(p["label"].as_str().unwrap_or(&id));
    let on = p["enabled"] == true;
    let trusted = p["certificates"].is_array();
    let acts = [
        "Test the connection",
        "Refresh models",
        if on {
            "Turn off (hide its models in chats)"
        } else {
            "Turn on"
        },
        "Edit name, address or key",
        if trusted {
            "Certificate (one of your own is trusted)"
        } else {
            "Certificate (for a server with one of your own)"
        },
        "Delete",
        "Back",
    ];
    let Some(a) = Select::with_theme(theme)
        .with_prompt(&label)
        .items(&acts)
        .default(0)
        .interact_opt()?
    else {
        return Ok(());
    };
    match a {
        0 => {
            let r = link.post("/api/assistant/providers/test", json!({ "id": id }))?;
            if r["ok"] == true {
                ok(&format!(
                    "Connected in {} ms · {} models available",
                    r["ms"].as_u64().unwrap_or(0),
                    r["models"].as_u64().unwrap_or(0)
                ));
            } else {
                println!(
                    "{} {}",
                    style("✗").red().bold(),
                    clean(r["error"].as_str().unwrap_or("the provider did not answer"))
                );
            }
        }
        1 => fetch(link, &id)?,
        2 => {
            link.post(
                "/api/assistant/providers",
                json!({ "id": id, "enabled": !on }),
            )?;
            ok(if on {
                "Off: its models are hidden in chats."
            } else {
                "On."
            });
        }
        3 => add_provider(link, theme, Some(p))?,
        4 => {
            let url = p["base_url"].as_str().unwrap_or("");
            let host = url.split("://").nth(1).unwrap_or("");
            let host = host.split(['/', ':']).next().unwrap_or("");
            super::certificates::for_server(link, theme, host, json!({ "url": url }))?
        }
        5 if Confirm::with_theme(theme)
            .with_prompt(format!("Delete {label}, its key and its models?"))
            .default(false)
            .interact_opt()?
            == Some(true) =>
        {
            link.post("/api/assistant/providers/delete", json!({ "id": id }))?;
            ok("Deleted.");
        }
        _ => {}
    }
    Ok(())
}

/// Add a provider, or edit `prev` (its id stays).
fn add_provider(link: &Link, theme: &ColorfulTheme, prev: Option<&Value>) -> Result<()> {
    let kinds = ["openai", "anthropic", "custom"];
    let names: Vec<&str> = kinds.iter().map(|k| kind_name(k)).collect();
    let cur = prev
        .and_then(|p| kinds.iter().position(|k| p["kind"] == *k))
        .unwrap_or(0);
    let Some(k) = Select::with_theme(theme)
        .with_prompt("Type")
        .items(&names)
        .default(cur)
        .interact_opt()?
    else {
        return Ok(());
    };
    let kind = kinds[k];
    let label: String = Input::with_theme(theme)
        .with_prompt("Name")
        .default(
            prev.and_then(|p| p["label"].as_str())
                .unwrap_or(kind_name(kind))
                .to_string(),
        )
        .interact_text()?;
    let mut body = json!({ "kind": kind, "label": label.trim() });
    if let Some(p) = prev {
        body["id"] = p["id"].clone();
    } else {
        let id: String = Input::with_theme(theme)
            .with_prompt("ID (a-z, 0-9, '-'; empty = made from the name)")
            .allow_empty(true)
            .interact_text()?;
        if !id.trim().is_empty() {
            body["id"] = json!(id.trim().to_lowercase());
        }
    }
    if kind != "anthropic" {
        let styles = ["Chat Completions", "Responses API"];
        let cur = prev.map_or(0, |p| usize::from(p["api_style"] == "responses"));
        let Some(st) = Select::with_theme(theme)
            .with_prompt("API")
            .items(&styles)
            .default(cur)
            .interact_opt()?
        else {
            return Ok(());
        };
        body["api_style"] = json!(if st == 1 { "responses" } else { "chat" });
    }
    let base_default = prev
        .and_then(|p| p["base_url"].as_str())
        .unwrap_or(match kind {
            "openai" => "https://api.openai.com/v1",
            "anthropic" => "https://api.anthropic.com/v1",
            _ => "",
        })
        .to_string();
    let base: String = Input::with_theme(theme)
        .with_prompt(if kind == "custom" {
            "Base URL (the server's /v1 address)"
        } else {
            "Base URL"
        })
        .default(base_default)
        .allow_empty(kind != "custom")
        .interact_text()?;
    body["base_url"] = json!(base.trim());
    let key = Password::with_theme(theme)
        .with_prompt(if prev.is_some() {
            "API key (empty keeps the saved one)"
        } else {
            "API key"
        })
        .allow_empty_password(true)
        .interact()?;
    if !key.trim().is_empty() {
        body["api_key"] = json!(key.trim());
    }
    let r = link.post("/api/assistant/providers", body)?;
    ok("Saved. The key is sealed on the server and never shown again.");
    if prev.is_none() {
        if let Some(id) = r["saved"].as_str() {
            fetch(link, id)?;
        }
    }
    Ok(())
}

fn fetch(link: &Link, id: &str) -> Result<()> {
    match link.post("/api/assistant/models/fetch", json!({ "provider": id })) {
        Ok(v) => ok(&format!(
            "{} models listed, with the limits the provider reports. Pin the ones you use in Models.",
            v["fetched"].as_u64().unwrap_or(0)
        )),
        Err(e) => println!(
            "{} could not list the models: {e:#}. Add them by name in Models.",
            style("!").yellow().bold()
        ),
    }
    Ok(())
}

fn models(link: &Link, theme: &ColorfulTheme) -> Result<()> {
    loop {
        let state = link.get("/api/assistant/state")?;
        let list: Vec<Value> = state["models"].as_array().cloned().unwrap_or_default();
        let def = state["prefs"]["default_model"]
            .as_str()
            .unwrap_or("")
            .to_string();
        let mut items = vec!["+ Add a model by name".to_string()];
        for m in &list {
            let key = format!(
                "{}/{}",
                m["provider_id"].as_str().unwrap_or(""),
                m["model_id"].as_str().unwrap_or("")
            );
            let limits = [
                m["context_window"]
                    .as_i64()
                    .map(|n| format!("{} context", tokens(n))),
                m["max_output"]
                    .as_i64()
                    .map(|n| format!("{} reply", tokens(n))),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            items.push(format!(
                "{} {}{}{}{}",
                if m["pinned"] == true { "★" } else { " " },
                clean(&key),
                if limits.is_empty() {
                    String::new()
                } else {
                    style(format!(" · {limits}")).dim().to_string()
                },
                if m["hidden"] == true {
                    style(" · hidden").dim().to_string()
                } else {
                    String::new()
                },
                if key == def {
                    style(" · default").green().to_string()
                } else {
                    String::new()
                }
            ));
        }
        items.push("Back".into());
        let Some(i) = Select::with_theme(theme)
            .with_prompt("Models")
            .items(&items)
            .default(0)
            .max_length(18)
            .interact_opt()?
        else {
            return Ok(());
        };
        if i == items.len() - 1 {
            return Ok(());
        }
        if i == 0 {
            let providers: Vec<String> = state["providers"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| p["id"].as_str().map(str::to_string))
                .collect();
            if providers.is_empty() {
                println!("Set up a provider first.");
                continue;
            }
            let Some(p) = Select::with_theme(theme)
                .with_prompt("Provider")
                .items(&providers)
                .default(0)
                .interact_opt()?
            else {
                continue;
            };
            let id: String = Input::with_theme(theme)
                .with_prompt("Model id")
                .interact_text()?;
            if !id.trim().is_empty() {
                link.post(
                    "/api/assistant/models",
                    json!({ "provider": providers[p], "model": id.trim(), "pinned": true }),
                )?;
                ok("Added and pinned.");
            }
            continue;
        }
        let m = &list[i - 1];
        let (p, id) = (
            m["provider_id"].as_str().unwrap_or(""),
            m["model_id"].as_str().unwrap_or(""),
        );
        let key = format!("{p}/{id}");
        let pinned = m["pinned"] == true;
        let hidden = m["hidden"] == true;
        let acts = [
            if pinned { "Unpin" } else { "Pin" },
            if hidden {
                "Show in chats"
            } else {
                "Hide from chats"
            },
            if key == def {
                "Stop using as default"
            } else {
                "Make default"
            },
            "Limits and abilities",
            "Remove",
            "Back",
        ];
        let Some(a) = Select::with_theme(theme)
            .with_prompt(clean(&key))
            .items(&acts)
            .default(0)
            .interact_opt()?
        else {
            continue;
        };
        match a {
            0 => {
                link.post(
                    "/api/assistant/models",
                    json!({ "provider": p, "model": id, "pinned": !pinned }),
                )?;
            }
            1 => {
                link.post(
                    "/api/assistant/models",
                    json!({ "provider": p, "model": id, "hidden": !hidden }),
                )?;
            }
            2 => {
                let v = if key == def { Value::Null } else { json!(key) };
                link.post("/api/assistant/prefs", json!({ "default_model": v }))?;
            }
            3 => limits(link, theme, m)?,
            4 => {
                link.post(
                    "/api/assistant/models/delete",
                    json!({ "provider": p, "model": id }),
                )?;
            }
            _ => {}
        }
    }
}

/// Tokens as typed: `128000`, `128k`, `1M` or `1.05m`.
pub(super) fn parse_tokens(text: &str) -> Option<i64> {
    let s = text.trim().to_lowercase().replace([' ', '_'], "");
    let (digits, unit) = match s.chars().last()? {
        'k' => (&s[..s.len() - 1], 1e3),
        'm' => (&s[..s.len() - 1], 1e6),
        _ => return s.replace([',', '.'], "").parse().ok(),
    };
    let n: f64 = digits.replace(',', ".").parse().ok()?;
    (n > 0.0).then_some((n * unit).round() as i64)
}

/// What one model holds and can do. What is set here wins over what the provider says.
fn limits(link: &Link, theme: &ColorfulTheme, m: &Value) -> Result<()> {
    const CAN: [(&str, &str); 4] = [
        ("vision", "Reads pictures"),
        ("tools", "Uses tools"),
        ("thinking", "Thinks before it answers"),
        ("images", "Makes pictures"),
    ];
    let (own, now) = (&m["own"], &m["limits"]);
    let mut change = json!({ "provider": m["provider_id"], "model": m["model_id"] });
    println!(
        "  {}",
        style("Empty = automatic: what the provider or the maker of the model says.").dim()
    );
    for (key, label) in [("context", "Context limit"), ("output", "Reply limit")] {
        let text: String = Input::with_theme(theme)
            .with_prompt(format!(
                "{label}, such as 128k (now {})",
                now[key].as_i64().map_or("unknown".into(), tokens)
            ))
            .with_initial_text(own[key].as_i64().map(|n| n.to_string()).unwrap_or_default())
            .allow_empty(true)
            .validate_with(|s: &String| {
                if s.trim().is_empty() || parse_tokens(s).is_some() {
                    Ok(())
                } else {
                    Err("a number of tokens, such as 32000, 128k or 1M")
                }
            })
            .interact_text()?;
        change[key] = json!(parse_tokens(&text));
    }
    for (key, label) in CAN {
        let at = match own[key].as_bool() {
            None => 0,
            Some(true) => 1,
            Some(false) => 2,
        };
        let Some(i) = Select::with_theme(theme)
            .with_prompt(label)
            .items(&["Automatic", "Yes", "No"])
            .default(at)
            .interact_opt()?
        else {
            println!("Nothing changed.");
            return Ok(());
        };
        change[key] = [Value::Null, json!(true), json!(false)][i].clone();
    }
    link.post("/api/assistant/models", change)?;
    ok("Saved. It stays through Refresh models.");
    Ok(())
}

/// The lines of `rows` whose `key` ends up the same, added up; the largest first.
fn added(rows: &Value, key: impl Fn(&str) -> String) -> Vec<Value> {
    let mut out: std::collections::BTreeMap<String, Value> = Default::default();
    for r in rows.as_array().into_iter().flatten() {
        let name = key(r["model"].as_str().unwrap_or(""));
        let sum = out
            .entry(name.clone())
            .or_insert_with(|| json!({ "name": name }));
        for k in ["requests", "input", "cached", "told", "output"] {
            sum[k] = json!(sum[k].as_i64().unwrap_or(0) + r[k].as_i64().unwrap_or(0));
        }
    }
    let mut out: Vec<Value> = out.into_values().collect();
    let all = |v: &Value| v["input"].as_i64().unwrap_or(0) + v["output"].as_i64().unwrap_or(0);
    out.sort_by_key(|v| std::cmp::Reverse(all(v)));
    out
}

/// Tokens by model, provider and job: `/mnemo usage [today|7|30|90|all]`.
fn usage(link: &Link, span: &str) -> Result<()> {
    let (days, words) = match span {
        "" | "30" => ("30", "in the last 30 days".to_string()),
        "today" | "1" => ("1", "today".into()),
        "all" => ("all", "so far".into()),
        n if n.parse::<u16>().is_ok_and(|n| (1..=366).contains(&n)) => {
            (n, format!("in the last {n} days"))
        }
        _ => bail!("/mnemo usage takes today, a number of days, or all"),
    };
    let v = link.get(&format!("/api/assistant/usage?days={days}"))?;
    let n = |r: &Value, k: &str| r[k].as_i64().unwrap_or(0);
    if n(&v["total"], "requests") == 0 {
        println!("{NAME} has not sent anything {words}.");
        return Ok(());
    }
    let state = link.get("/api/assistant/state")?;
    let provider = |key: &str| {
        let id = key.split('/').next().unwrap_or("");
        let found = state["providers"].as_array().into_iter().flatten();
        let label = found
            .filter(|p| p["id"] == id)
            .find_map(|p| p["label"].as_str());
        label.unwrap_or(id).to_string()
    };
    let model = |key: &str| key.split_once('/').map_or(key, |m| m.1).to_string();
    let table = |title: &str, key: &str, rows: &Value| {
        println!("\n  {}", style(title).bold());
        println!(
            "  {}",
            style(format!(
                "{:<38} {:>9} {:>9} {:>11} {:>9}",
                "", "requests", "sent", "from cache", "written"
            ))
            .dim()
        );
        for r in rows.as_array().into_iter().flatten() {
            let name = match r[key].as_str().unwrap_or("") {
                "sub" => "sub-agents",
                "summary" => "summaries",
                "title" => "titles",
                "vision" => "reading pictures",
                x => x,
            };
            println!(
                "  {:<38} {:>9} {:>9} {:>11} {:>9}",
                console::truncate_str(&clean(name), 38, "…"),
                n(r, "requests"),
                tokens(n(r, "input")),
                if n(r, "told") > 0 {
                    tokens(n(r, "cached"))
                } else {
                    "-".into()
                },
                tokens(n(r, "output"))
            );
        }
    };
    println!("{}", style(format!("Tokens used {words}")).bold());
    table("By model", "name", &json!(added(&v["models"], model)));
    table("By provider", "name", &json!(added(&v["models"], provider)));
    table("By job", "job", &v["jobs"]);
    let t = &v["total"];
    println!(
        "\n  Total: {} requests, {} sent ({} read from cache), {} written.",
        n(t, "requests"),
        tokens(n(t, "input")),
        tokens(n(t, "cached")),
        tokens(n(t, "output"))
    );
    let silent = v["models"].as_array().into_iter().flatten();
    if silent.into_iter().any(|r| n(r, "told") == 0) {
        println!(
            "  {}",
            style("- under from cache: the provider does not say how much it read from its cache.")
                .dim()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{friendly_error, parse_tokens};

    #[test]
    fn tokens_as_people_type_them() {
        assert_eq!(parse_tokens("128k"), Some(128_000));
        assert_eq!(parse_tokens(" 1.05M "), Some(1_050_000));
        assert_eq!(parse_tokens("32,000"), Some(32_000));
        assert_eq!(parse_tokens("lots"), None);
        assert_eq!(parse_tokens(""), None);
    }

    #[test]
    fn provider_errors_read_plainly() {
        assert!(
            friendly_error("provider answered 503 Service Unavailable: {\"error\":\"x\"}")
                .contains("not answering")
        );
        assert!(friendly_error("HTTP 404: model gpt-x not found").contains("could not find"));
        assert!(friendly_error("401 Unauthorized").contains("key"));
        assert!(friendly_error("429 Too Many Requests").contains("busy"));
        assert!(friendly_error("error sending request: connection refused").contains("reach"));
        assert_eq!(
            friendly_error("Stopped before it finished."),
            "Stopped before it finished."
        );
        assert_eq!(
            friendly_error("{\"weird\":true}"),
            "Something went wrong with this reply."
        );
        assert!(friendly_error(
            "the provider answered 503: [x] [502]: proxy.example | 502: Bad gateway, Ray 4011ab"
        )
        .contains("not answering"));
    }
}
