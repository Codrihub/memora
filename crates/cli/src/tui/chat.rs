//! What a chat with Mnemo can do besides talking (`mnemo.rs`): its name, versions, plan and
//! queue, skills, putting it away, keeping it as a note, and chats that leave nothing behind.

use super::approvals::{clean, text};
use super::jobs::{choose, line, rows, sure, zone};
use super::link::Link;
use super::mnemo::{answer_asks, refresh, replay, safe, stream_reply, tokens, Chat};
use super::pick;
use crate::ok;
use anyhow::{bail, Result};
use console::style;
use dialoguer::theme::ColorfulTheme;
use serde_json::{json, Value};
use std::time::Duration;

const CHATS: &str = "/api/assistant/sessions";
const PREFS: &str = "/api/assistant/prefs";
/// Messages offered by `/edit`, newest first.
const EDIT: usize = 15;

/// What the chat does after a command.
pub(super) enum Next {
    Stay,
    /// Send this, in place of an earlier message when there is one.
    Say(String, Option<i64>),
    /// Send this as an answer to one message of the chat.
    Answer(String, i64),
    Unknown,
}

/// The commands that are not in `mnemo.rs`, and the owner's skills.
pub(super) fn command(
    link: &Link,
    theme: &ColorfulTheme,
    state: &mut Value,
    c: &mut Chat,
    typed: &str,
) -> Result<Next> {
    let (name, arg) = typed.split_once(char::is_whitespace).unwrap_or((typed, ""));
    let arg = arg.trim();
    // Before anything that needs a chat with something in it.
    match name {
        "/think" => think(link, theme, state, c, arg)?,
        "/skills" => return skills(link, theme),
        "/fleeting" => {
            let mut new = Chat::new(state);
            new.fleeting = true;
            switch(link, c, new);
            ok("A fleeting chat: it is in no list, Mnemo learns nothing about you from it, and it is gone when you leave it.");
        }
        "/rename" | "/keep" | "/archive" | "/delete" | "/save" | "/edit" | "/reply"
        | "/version" | "/queue" | "/plan" | "/stop" | "/now" => {
            let Some(id) = c.id.clone() else {
                ok("This chat is still empty: send a message first.");
                return Ok(Next::Stay);
            };
            return of_chat(link, theme, state, c, &id, name, arg);
        }
        _ => {
            let is_skill = skill_list(link)?
                .iter()
                .any(|s| text(s, "name").eq_ignore_ascii_case(&name[1..]));
            return Ok(if is_skill {
                Next::Say(typed.to_string(), None)
            } else {
                Next::Unknown
            });
        }
    }
    Ok(Next::Stay)
}

fn of_chat(
    link: &Link,
    theme: &ColorfulTheme,
    state: &Value,
    c: &mut Chat,
    id: &str,
    name: &str,
    arg: &str,
) -> Result<Next> {
    let at = format!("{CHATS}/{id}");
    let chat = || link.get(&at);
    match name {
        "/rename" => {
            let to = match arg {
                "" => line(theme, "Name (empty = back)", &c.title, true)?,
                a => a.to_string(),
            };
            if !to.is_empty() {
                let r = link.post(&at, json!({ "title": to }))?;
                c.title = clean(text(&r["session"], "title"));
                ok(&format!("This chat is called {} now.", c.title));
            }
        }
        "/keep" => {
            let on = chat()?["session"]["pinned"] != true;
            link.post(&at, json!({ "pinned": on }))?;
            ok(if on {
                "Kept at the top of your chats."
            } else {
                "No longer kept at the top."
            });
        }
        "/archive" => {
            let on = chat()?["session"]["archived"] != true;
            link.post(&at, json!({ "archived": on }))?;
            ok(if on {
                "Put away: still searchable, and in /chats archived."
            } else {
                "Back among your chats."
            });
        }
        "/delete" => {
            if sure(theme, "Delete this chat? It cannot come back.")? {
                link.post(&format!("{at}/delete"), json!({}))?;
                *c = Chat::new(state);
                ok("Deleted. Your next message starts a new chat.");
            } else {
                println!("Nothing changed.");
            }
        }
        "/save" => {
            let content = link.get_text(&format!("{at}/export"))?;
            let title: String = format!("Chat - {}", c.title).chars().take(100).collect();
            let r = link.post(
                "/api/create",
                json!({ "title": title, "folder": "Mnemo chats", "content": content }),
            )?;
            ok(&format!("Saved as {}.", clean(text(&r, "path"))));
        }
        "/edit" => {
            let v = chat()?;
            let mine: Vec<Value> = rows(&v["messages"])
                .into_iter()
                .rev()
                .filter(|m| text(m, "role") == "user")
                .take(EDIT)
                .collect();
            let items: Vec<String> = mine
                .iter()
                .map(|m| console::truncate_str(&clean(text(m, "content")), 70, "…").into_owned())
                .chain(["Back".to_string()])
                .collect();
            let Some(m) =
                choose(theme, "Which message, newest first", &items)?.and_then(|i| mine.get(i))
            else {
                return Ok(Next::Stay);
            };
            let old = text(m, "content");
            // One line is changed here, more of them in the owner's editor.
            let new = if old.contains('\n') {
                pick::edit(old)?.unwrap_or_default().trim().to_string()
            } else {
                line(theme, "New text (empty = back)", &clean(old), true)?
            };
            if new.is_empty() || new == old {
                println!("Nothing changed.");
                return Ok(Next::Stay);
            }
            return Ok(Next::Say(new, m["id"].as_i64()));
        }
        "/reply" => {
            let v = chat()?;
            let said: Vec<Value> = rows(&v["messages"])
                .into_iter()
                .rev()
                .filter(|m| {
                    matches!(text(m, "role"), "user" | "assistant")
                        && !text(m, "content").is_empty()
                })
                .take(EDIT)
                .collect();
            let items: Vec<String> = said
                .iter()
                .map(|m| {
                    let who = if text(m, "role") == "user" {
                        "you  "
                    } else {
                        "Mnemo"
                    };
                    let words = clean(text(m, "content"));
                    format!("{who}  {}", console::truncate_str(&words, 64, "…"))
                })
                .chain(["Back".to_string()])
                .collect();
            let Some(m) = choose(theme, "Answer which message, newest first", &items)?
                .and_then(|i| said.get(i))
            else {
                return Ok(Next::Stay);
            };
            let words = match arg {
                "" => line(theme, "Your answer (empty = back)", "", true)?,
                a => a.to_string(),
            };
            return Ok(match m["id"].as_i64() {
                Some(to) if !words.is_empty() => Next::Answer(words, to),
                _ => Next::Stay,
            });
        }
        "/version" => {
            let v = chat()?;
            let last = rows(&v["messages"])
                .into_iter()
                .rev()
                .find(|m| m["branch"].is_object());
            let Some(b) = last.map(|m| m["branch"].clone()) else {
                ok("There is only one version. /edit and /retry make another.");
                return Ok(Next::Stay);
            };
            let ids = rows(&b["ids"]);
            let next = (b["index"].as_u64().unwrap_or(0) as usize + 1) % ids.len().max(1);
            let r = link.post(
                &format!("{at}/branch"),
                json!({ "message_id": ids.get(next) }),
            )?;
            println!(
                "  {}",
                style(format!("version {} of {}", next + 1, ids.len())).dim()
            );
            replay(&r["messages"]);
        }
        "/queue" => queue(link, theme, id, &c.model)?,
        "/plan" if arg == "clear" => {
            link.post(&format!("{at}/plan/clear"), json!({}))?;
            ok("The plan is put away.");
        }
        "/plan" => {
            let steps = rows(&chat()?["plan"]);
            if steps.is_empty() {
                println!("No plan in this chat. Mnemo makes one for a job of several steps.");
            }
            for s in steps {
                println!(
                    "  {} {}",
                    match text(&s, "status") {
                        "done" => style("✓").green(),
                        "in_progress" => style("›").cyan(),
                        _ => style("○").dim(),
                    },
                    clean(text(&s, "text"))
                );
            }
        }
        "/now" => {
            let r = link.post(&format!("{at}/now"), json!({}))?;
            ok(if r["ok"] == true {
                "It answers now, with what it has."
            } else {
                "No reply is running in this chat."
            });
        }
        _ => {
            let r = link.post(&format!("{at}/stop"), json!({}))?;
            ok(if r["stopped"] == true {
                "Stopped."
            } else {
                "Nothing runs in this chat."
            });
        }
    }
    Ok(Next::Stay)
}

/// Go to another chat; a fleeting one is gone once left.
pub(super) fn switch(link: &Link, c: &mut Chat, to: Chat) {
    leave(link, c);
    *c = to;
}

pub(super) fn leave(link: &Link, c: &Chat) {
    if let (true, Some(id)) = (c.fleeting, &c.id) {
        if link
            .post(&format!("{CHATS}/{id}/delete"), json!({}))
            .is_ok()
        {
            println!("  {}", style("The fleeting chat is gone.").dim());
        }
    }
}

/// How hard the model thinks before it answers, for every chat.
pub(super) fn think(
    link: &Link,
    theme: &ColorfulTheme,
    state: &mut Value,
    c: &Chat,
    arg: &str,
) -> Result<()> {
    const ALL: [&str; 7] = ["auto", "off", "low", "medium", "high", "xhigh", "max"];
    let of = |m: &Value| format!("{}/{}", text(m, "provider_id"), text(m, "model_id")) == c.model;
    let model = rows(&state["models"]).into_iter().find(of);
    let model = model.unwrap_or(Value::Null);
    let levels: Vec<String> = match model["think_levels"].as_array() {
        Some(l) if !l.is_empty() => l
            .iter()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect(),
        _ => ALL.map(str::to_string).to_vec(),
    };
    let now = state["prefs"]["thinking"].as_str().unwrap_or("auto");
    let to = if arg.is_empty() {
        if model["thinks"] == false {
            println!("  This model does not think first, so the level changes nothing for it.");
        }
        let at = levels.iter().position(|l| l == now).unwrap_or(0);
        let items: Vec<String> = levels
            .iter()
            .map(|l| match l.as_str() {
                "auto" => "auto: up to the model".into(),
                "off" => "off: answers at once".into(),
                l => l.to_string(),
            })
            .collect();
        let Some(i) = dialoguer::Select::with_theme(theme)
            .with_prompt("How hard it thinks, in every chat")
            .items(&items)
            .default(at)
            .interact_opt()?
        else {
            return Ok(());
        };
        levels[i].clone()
    } else {
        arg.to_lowercase()
    };
    if !ALL.contains(&to.as_str()) {
        bail!("one of {}", levels.join(", "));
    }
    link.post(PREFS, json!({ "thinking": to }))?;
    refresh(link, state);
    ok(&format!("Thinking: {to}."));
    Ok(())
}

fn skill_list(link: &Link) -> Result<Vec<Value>> {
    Ok(rows(&link.get("/api/assistant/skills")?["skills"]))
}

fn skills(link: &Link, theme: &ColorfulTheme) -> Result<Next> {
    let v = link.get("/api/assistant/skills")?;
    let list = rows(&v["skills"]);
    if list.is_empty() {
        println!(
            "No skills yet. A skill is a note in the folder {} with steps for Mnemo.",
            clean(text(&v, "folder"))
        );
        return Ok(Next::Stay);
    }
    let items: Vec<String> = list
        .iter()
        .map(|s| {
            format!(
                "/{}  {}",
                clean(text(s, "name")),
                style(clean(text(s, "description"))).dim()
            )
        })
        .chain(["Back".to_string()])
        .collect();
    let Some(s) = choose(theme, "Skills", &items)?.and_then(|i| list.get(i)) else {
        return Ok(Next::Stay);
    };
    let more = line(theme, "Anything to add (may be empty)", "", true)?;
    Ok(Next::Say(
        format!("/{} {more}", text(s, "name")).trim().to_string(),
        None,
    ))
}

/// `/chats clean [DAYS]`: delete the chats nobody touched for that long.
pub(super) fn clean_up(
    link: &Link,
    theme: &ColorfulTheme,
    c: &mut Chat,
    state: &Value,
    days: &str,
) -> Result<()> {
    let days = match days {
        "" => line(
            theme,
            "Delete chats not touched for how many days (empty = back)",
            "30",
            true,
        )?,
        d => d.to_string(),
    };
    if days.is_empty() {
        return Ok(());
    }
    let Some(n) = days.parse::<i64>().ok().filter(|n| (1..=3650).contains(n)) else {
        bail!("a number of days, 1 to 3650");
    };
    let before = memora_state::now() - n * 86_400;
    let old = rows(&link.get(CHATS)?["sessions"])
        .iter()
        .filter(|s| s["pinned"] != true && s["updated_at"].as_i64().unwrap_or(0) < before)
        .count();
    if old == 0 {
        println!("No chat is that old. Those you keep at the top never go.");
        return Ok(());
    }
    if !sure(
        theme,
        &format!("Delete {old} chats, archived ones too? They cannot come back."),
    )? {
        println!("Nothing changed.");
        return Ok(());
    }
    let r = link.post(&format!("{CHATS}/prune"), json!({ "older_than_days": n }))?;
    ok(&format!("{} deleted.", r["deleted"]));
    let gone = |id: &String| link.get(&format!("{CHATS}/{id}")).is_err();
    if c.id.as_ref().is_some_and(gone) {
        *c = Chat::new(state);
        println!("The chat you were in was one of them; your next message starts a new one.");
    }
    Ok(())
}

/// Where the owner is, so "today" means their day.
pub(super) fn add_zone(body: &mut Value) {
    body["tz"] = json!(zone());
    #[cfg(unix)]
    {
        let now = memora_state::now() as libc::time_t;
        let mut t = std::mem::MaybeUninit::<libc::tm>::uninit();
        // SAFETY: both pointers are valid for the call, which fills `t` or returns null.
        if unsafe { !libc::localtime_r(&now, t.as_mut_ptr()).is_null() } {
            body["tz_offset"] = json!(unsafe { t.assume_init() }.tm_gmtoff / 60);
        }
    }
}

/// One colour for each part of the memory, the same in the bar and in the list under it.
const PART_COLORS: [u8; 8] = [245, 33, 208, 98, 36, 178, 168, 34];
const BAR: usize = 48;

/// How many cells of the bar each part takes: every part shows, and they never outgrow it.
fn cells(parts: &[i64], window: i64) -> Vec<usize> {
    let mut left = BAR;
    parts
        .iter()
        .map(|n| {
            let share = (*n as f64 / window.max(1) as f64 * BAR as f64).round() as usize;
            let c = share.max(1).min(left);
            left -= c;
            c
        })
        .collect()
}

/// What fills the chat's memory: a bar in the colours of its parts, then what each one is.
pub(super) fn memory_parts(cx: &Value) {
    let parts = &cx["parts"];
    let list: Vec<(&str, i64)> = [
        ("provider", "the provider's own"),
        ("instructions", "instructions"),
        ("tools", "tools"),
        ("added", "notes on you, time"),
        ("messages", "your messages"),
        ("answers", "answers"),
        ("results", "tool results"),
        ("pictures", "pictures"),
    ]
    .iter()
    .map(|(k, w)| (*w, parts[*k].as_i64().unwrap_or(0)))
    .filter(|p| p.1 > 0)
    .collect();
    let sizes: Vec<i64> = list.iter().map(|p| p.1).collect();
    let taken = cells(&sizes, cx["window"].as_i64().unwrap_or(0));
    let mut bar = String::new();
    for (i, n) in taken.iter().enumerate() {
        let part = style("█".repeat(*n)).color256(PART_COLORS[i % PART_COLORS.len()]);
        bar.push_str(&part.to_string());
    }
    let free = BAR - taken.iter().sum::<usize>();
    println!("    {bar}{}", style("░".repeat(free)).dim());
    for (i, (what, n)) in list.iter().enumerate() {
        println!(
            "    {} {} {:>6}",
            style("■").color256(PART_COLORS[i % PART_COLORS.len()]),
            style(format!("{what:<19}")).dim(),
            tokens(*n)
        );
    }
}

// ---------------- the queue ----------------

/// A message came while Mnemo answers in this chat somewhere else: wait in line, or go first.
pub(super) fn while_busy(link: &Link, theme: &ColorfulTheme, id: &str, body: Value) -> Result<()> {
    println!("  Mnemo is answering in this chat already, in the browser or on a schedule.");
    let acts = [
        "Wait in line: it goes out when that reply ends",
        "Send it now: that reply stops where it is",
        "Back",
    ];
    let path = match choose(theme, "Your message", &acts)? {
        Some(0) => "queue",
        Some(1) => "steer",
        _ => bail!("your message was not sent"),
    };
    link.post(&format!("{CHATS}/{id}/{path}"), body)?;
    follow(link, id)
}

/// Show the reply running now and those of the messages in line, until the line is empty.
fn follow(link: &Link, id: &str) -> Result<()> {
    let line = || -> Result<(Vec<Value>, bool)> {
        let q = link.get(&format!("{CHATS}/{id}/queue"))?;
        Ok((rows(&q["items"]), q["held"] == true))
    };
    let live = || stream_reply(link, &format!("{CHATS}/{id}/live"), Value::Null);
    let (mut before, _) = line()?;
    let mut quiet = 0;
    // Between two replies there is a moment with none.
    while quiet < 3 {
        quiet = if live()? { 0 } else { quiet + 1 };
        let (now, held) = line()?;
        for m in before
            .iter()
            .filter(|m| !now.iter().any(|x| x["id"] == m["id"]))
        {
            let said = text(m, "text");
            println!("{} {}", style("you").cyan().bold(), safe(said));
            for _ in 0..10 {
                if live()? {
                    break;
                }
                // Answered before there was anything to watch.
                if let Some(a) = answer_to(&link.get(&format!("{CHATS}/{id}"))?["messages"], said) {
                    println!("{} {}", style("Mnemo").magenta().bold(), safe(&a));
                    break;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            quiet = 0;
        }
        before = now;
        if held {
            println!("  The other messages wait: the last reply failed. /queue goes on.");
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(())
}

/// Mnemo's words after the owner said `said`, when that was their last message.
fn answer_to(messages: &Value, said: &str) -> Option<String> {
    let all = messages.as_array()?;
    let at = all.iter().rposition(|m| text(m, "role") == "user")?;
    let words = |m: &&Value| text(m, "role") == "assistant" && !text(m, "content").is_empty();
    let last = all[at + 1..].iter().rev().find(words)?;
    (text(&all[at], "content") == said).then(|| text(last, "content").to_string())
}

fn queue(link: &Link, theme: &ColorfulTheme, id: &str, model: &str) -> Result<()> {
    let at = format!("{CHATS}/{id}/queue");
    loop {
        let q = link.get(&at)?;
        let list = rows(&q["items"]);
        if list.is_empty() {
            println!("No message waits in this chat.");
            return Ok(());
        }
        let held = q["held"] == true;
        if held {
            println!("  Paused: the reply before them failed.");
        }
        let mut items: Vec<String> = list
            .iter()
            .map(|m| console::truncate_str(&clean(text(m, "text")), 70, "…").into_owned())
            .collect();
        items.push(if held { "Go on" } else { "Watch the reply" }.into());
        items.push("Drop them all".into());
        items.push("Back".into());
        let Some(i) = choose(theme, "Messages in line, the next one first", &items)? else {
            return Ok(());
        };
        if let Some(m) = list.get(i) {
            let to = format!("{at}/{}", m["id"]);
            let acts = ["Send it now", "Change it", "Drop it", "Back"];
            match choose(theme, &items[i], &acts)? {
                Some(0) => drop(link.post(&to, json!({ "op": "send" }))?),
                Some(1) => {
                    // It waits meanwhile, also when its turn comes.
                    link.post(&to, json!({ "op": "hold" }))?;
                    let old = text(m, "text");
                    let new = if old.contains('\n') {
                        pick::edit(old)?.unwrap_or_default().trim().to_string()
                    } else {
                        line(theme, "New text (empty = as it was)", &clean(old), true)?
                    };
                    if new.is_empty() || new == old {
                        link.post(&to, json!({ "op": "free" }))?;
                        println!("Nothing changed.");
                    } else {
                        link.post(&to, json!({ "op": "edit", "text": new }))?;
                        ok("Changed.");
                    }
                    continue;
                }
                Some(2) => {
                    link.post(&to, json!({ "op": "del" }))?;
                    ok("Dropped.");
                    continue;
                }
                _ => continue,
            }
        } else if i == list.len() {
            if held {
                link.post(&format!("{at}/resume"), json!({}))?;
            }
        } else if i == list.len() + 1 {
            if sure(theme, "Drop every message in line?")? {
                link.post(&format!("{at}/clear"), json!({}))?;
                ok("Dropped.");
            }
            return Ok(());
        } else {
            return Ok(());
        }
        follow(link, id)?;
        return answer_asks(link, theme, id, model);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_of_the_memory_shows_and_the_bar_never_overflows() {
        assert_eq!(cells(&[500, 1], 1000), [24, 1]);
        assert_eq!(cells(&[900, 900], 1000).iter().sum::<usize>(), BAR);
        assert_eq!(cells(&[5], 0), [BAR]);
    }

    #[test]
    fn finds_the_answer_to_the_last_message() {
        let m = |role: &str, content: &str| json!({ "role": role, "content": content });
        let v = json!([m("user", "a"), m("assistant", "A"), m("user", "b")]);
        assert_eq!(answer_to(&v, "b"), None, "not answered yet");
        let v = json!([m("user", "b"), m("tool", "x"), m("assistant", "B")]);
        assert_eq!(answer_to(&v, "b").as_deref(), Some("B"));
        assert_eq!(answer_to(&v, "a"), None, "someone else asked last");
    }
}
