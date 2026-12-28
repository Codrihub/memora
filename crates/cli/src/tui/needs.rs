//! `/needs`: what waits for the owner, each with what to do about it, as Needs you in the
//! browser. The start screen says how many there are.

use super::agents::{all_sources, has};
use super::ai::{calls, sentence};
use super::approvals::{clean, set_level, text};
use super::jobs::{choose, rows, sure, with_link};
use super::link::Link;
use crate::{manage, ok, store, Ctx};
use anyhow::Result;
use console::style;
use dialoguer::theme::ColorfulTheme;
use serde_json::{json, Value};
use std::time::Duration;

/// Most the start screen waits for one answer.
const QUICK: Duration = Duration::from_millis(1500);

/// What to do about it.
#[derive(Clone, Debug, PartialEq)]
enum Act {
    Changes,
    /// A sub-agent no model answered for: chat id, its name, the model that failed.
    Stuck(String, String, String),
    Backups,
    /// It may only read and wanted to change something: key id.
    AskFirst(String),
    /// Key id.
    Permissions(String),
    Refused,
    /// Key id.
    Connect(String),
    Agents,
    Sources,
    Outside,
    Storage,
    Update,
}

#[derive(Debug)]
struct Need {
    what: String,
    /// What Enter does.
    go: &'static str,
    act: Act,
}

/// The answers it is worked out from; one that could not be read is null.
struct Facts {
    approvals: Value,
    stuck: Vec<Value>,
    backup: Value,
    keys: Vec<Value>,
    refused: Vec<Value>,
    /// Key ids of apps that signed in by themselves.
    signed_in: Vec<String>,
    sources: Value,
    config: Value,
    outside: Value,
    storage: Value,
}

fn facts(link: &Link) -> Facts {
    let get = |p: &str| link.get(p).unwrap_or(Value::Null);
    Facts {
        approvals: get("/api/approvals"),
        stuck: rows(&get("/api/assistant/stuck")["stuck"]),
        backup: get("/api/backups/auto"),
        keys: rows(&get("/api/keys")["keys"]),
        refused: calls(link, "today", "")
            .unwrap_or_default()
            .into_iter()
            .filter(|e| e["refused"] == true)
            .collect(),
        signed_in: rows(&get("/api/oauth/clients")["connections"])
            .iter()
            .map(|c| text(c, "key_id").to_string())
            .collect(),
        sources: get("/api/keys/sources"),
        config: get("/api/config"),
        outside: get("/api/outside"),
        storage: get("/api/storage/health"),
    }
}

/// Whether agent `k` may use `tool` now, or ask for it.
fn may(k: &Value, tool: &str) -> bool {
    let listed = k["tools"]
        .as_array()
        .is_none_or(|t| t.iter().any(|x| x == tool));
    let allowed = if tool.starts_with("admin_") || tool.starts_with("privacy_") {
        has(k, "admin")
    } else {
        memora_mcp::activity::is_read_only(tool)
            || has(k, "write")
            || (k["ask_first"] == true && memora_mcp::review::can_ask(tool))
    };
    k["enabled"] != false && has(k, "mcp") && listed && allowed
}

fn needs(f: &Facts) -> Vec<Need> {
    let mut out = Vec::new();
    let mut add = |what: String, go: &'static str, act: Act| out.push(Need { what, go, act });
    match rows(&f.approvals["waiting"]).as_slice() {
        [] => {}
        [p] => add(
            format!(
                "{} wants to change something and waits for you",
                clean(text(p, "agent_name"))
            ),
            "review",
            Act::Changes,
        ),
        all => add(
            format!("{} changes wait for your approval", all.len()),
            "review",
            Act::Changes,
        ),
    }
    for s in &f.stuck {
        let of = |k: &str| text(s, k).to_string();
        add(
            format!(
                "{} stopped: its model did not answer",
                clean(text(s, "agent"))
            ),
            "pick a model",
            Act::Stuck(of("chat"), of("agent"), of("model")),
        );
    }
    let last = &f.backup["plan"]["last"];
    if last["ok"] == false && f.backup["plan"]["enabled"] == true {
        add(
            format!(
                "The last automatic backup failed: {}",
                clean(text(last, "error"))
            ),
            "backups",
            Act::Backups,
        );
    }
    // Refused today, one line for each agent; not what it may do by now.
    let key = |id: &str| f.keys.iter().find(|k| text(k, "id") == id);
    let still: Vec<&Value> = f
        .refused
        .iter()
        .filter(|e| !key(text(e, "actor_id")).is_some_and(|k| may(k, text(e, "action"))))
        .collect();
    let mut seen: Vec<&str> = Vec::new();
    for e in &still {
        let id = text(e, "actor_id");
        let who = if id.is_empty() { text(e, "actor") } else { id };
        if seen.contains(&who) {
            continue;
        }
        seen.push(who);
        let all: Vec<&&Value> = still
            .iter()
            .filter(|x| [text(x, "actor_id"), text(x, "actor")].contains(&who))
            .collect();
        let what = match all.len() {
            1 => format!("{} {}", clean(text(e, "actor")), sentence(e)),
            n => format!(
                "{} was refused {n} times today; the last time it {}",
                clean(text(e, "actor")),
                sentence(e)
            ),
        };
        match key(id) {
            Some(k)
                if has(k, "mcp")
                    && !has(k, "write")
                    && k["ask_first"] != true
                    && all.iter().any(|x| {
                        !memora_mcp::activity::is_read_only(text(x, "action"))
                            && !text(x, "action").starts_with("admin_")
                    }) =>
            {
                add(what, "let it ask first", Act::AskFirst(id.into()))
            }
            Some(_) => add(what, "what it may do", Act::Permissions(id.into())),
            None => add(what, "see it", Act::Refused),
        }
    }
    let new: Vec<&Value> = f
        .keys
        .iter()
        .filter(|k| {
            k["enabled"] != false
                && k["last_used"].is_null()
                && k["uses"].as_u64().unwrap_or(0) == 0
                && !f.signed_in.iter().any(|id| text(k, "id") == id)
        })
        .collect();
    match new.as_slice() {
        [] => {}
        [k] => add(
            format!(
                "{} is set up but has not connected yet",
                clean(text(k, "name"))
            ),
            "setup steps",
            Act::Connect(text(k, "id").into()),
        ),
        all => add(
            format!("{} agents are set up but have not connected yet", all.len()),
            "your agents",
            Act::Agents,
        ),
    }
    let writes = |k: &&Value| k["enabled"] != false && has(k, "write");
    if f.sources["chosen"] == false && f.keys.iter().any(|k| writes(&k)) {
        add(
            "Should agents always say where a note comes from?".into(),
            "choose",
            Act::Sources,
        );
    }
    match f.outside["count"].as_u64().unwrap_or(0) {
        0 => {}
        n => add(
            format!(
                "{n} change{} made outside Memora",
                if n == 1 { "" } else { "s" }
            ),
            "look",
            Act::Outside,
        ),
    }
    for w in rows(&f.storage["warnings"]) {
        add(
            format!("{} storage is {}% full", text(&w, "kind"), w["percent"]),
            "storage",
            Act::Storage,
        );
    }
    let up = &f.config["update"];
    if up["available"] == true {
        add(
            format!("Memora {} is out", clean(text(up, "latest"))),
            "update",
            Act::Update,
        );
    }
    out
}

/// One line for the start screen: how many things wait. Nothing when the server is off, slow or
/// has nothing.
pub(super) fn waiting(ctx: &Ctx) -> Option<String> {
    ctx.server.as_ref()?;
    let link = Link::glance(ctx, "Start screen", QUICK).ok()?;
    let list = needs(&facts(&link));
    link.close(ctx);
    match list.as_slice() {
        [] => None,
        [one] => Some(one.what.clone()),
        all => Some(format!("{} things wait for you", all.len())),
    }
}

pub(super) fn run(ctx: &Ctx, theme: &ColorfulTheme) -> Result<()> {
    let mut at = 0;
    loop {
        let mut list = Vec::new();
        with_link(ctx, "Needs you", |link| {
            list = needs(&facts(link));
            Ok(())
        })?;
        if list.is_empty() {
            println!("Nothing needs you right now.");
            return Ok(());
        }
        let mut items: Vec<String> = list
            .iter()
            .map(|n| format!("{}  {}", n.what, style(format!("› {}", n.go)).cyan()))
            .collect();
        items.push("Back".into());
        let Some(i) = dialoguer::Select::with_theme(theme)
            .with_prompt("Needs you")
            .items(&items)
            .default(at)
            .max_length(15)
            .interact_opt()?
            .filter(|i| *i < list.len())
        else {
            return Ok(());
        };
        at = i.min(list.len() - 1);
        println!();
        if let Err(e) = act(ctx, theme, &list[i].act) {
            println!("{} {e:#}", style("error:").red().bold());
        }
        println!();
        at = at.min(list.len().saturating_sub(2));
        if matches!(list[i].act, Act::Update) {
            return Ok(());
        }
    }
}

fn act(ctx: &Ctx, theme: &ColorfulTheme, a: &Act) -> Result<()> {
    match a {
        Act::Changes => super::approvals::run(ctx, theme, None),
        Act::Stuck(chat, agent, model) => with_link(ctx, "Needs you", |link| {
            unstick(link, theme, chat, agent, model)
        }),
        Act::Backups => super::jobs::auto_backup(ctx, theme),
        Act::AskFirst(id) => ask_first(ctx, theme, id),
        Act::Permissions(id) => manage::open_key(ctx, theme, id),
        Act::Refused => super::ai::run(ctx, theme, "refused"),
        Act::Connect(id) => match store::key_list(ctx)?.live.iter().find(|k| k.id == *id) {
            Some(k) => super::agents::steps(ctx, theme, k, None),
            None => Ok(()),
        },
        Act::Agents => manage::keys(ctx, theme),
        Act::Sources => with_link(ctx, "Sources", |link| all_sources(link, theme)),
        Act::Outside => super::jobs::outside(ctx, theme),
        Act::Storage => super::server::storage(ctx, theme),
        Act::Update => {
            crate::update::run(Some(theme), false, false);
            Ok(())
        }
    }
}

/// A sub-agent whose model failed goes on with another, or is left as it is.
fn unstick(link: &Link, theme: &ColorfulTheme, chat: &str, agent: &str, model: &str) -> Result<()> {
    println!(
        "  {} did not answer, so {} stopped. What it did so far is kept.",
        clean(model),
        clean(agent)
    );
    let at = format!("/api/assistant/sessions/{chat}/subagent");
    match choose(
        theme,
        "Action",
        &["Go on with another model", "Leave it failed", "Back"],
    )? {
        Some(0) => {
            let state = link.get("/api/assistant/state")?;
            let Some(m) = super::mnemo::pick_model(theme, &state, "")? else {
                return Ok(());
            };
            link.post(&at, json!({ "agent": agent, "op": "run", "model": m }))?;
            ok(&format!(
                "{} goes on with {}, in its chat.",
                clean(agent),
                clean(&m)
            ));
        }
        Some(1) => {
            link.post(&at, json!({ "agent": agent, "op": "let_be" }))?;
            ok("Left as it is.");
        }
        _ => {}
    }
    Ok(())
}

fn ask_first(ctx: &Ctx, theme: &ColorfulTheme, id: &str) -> Result<()> {
    println!("  It may only read. Let it ask first, and what it wants to change waits for you in");
    println!("  /approvals until you approve or reject it.");
    let acts = ["Let it ask first", "Change what else it may do", "Back"];
    match choose(theme, "Action", &acts)? {
        Some(0) => with_link(ctx, "Needs you", |link| {
            let v = link.get("/api/keys")?;
            let Some(k) = rows(&v["keys"]).into_iter().find(|k| text(k, "id") == id) else {
                return Ok(());
            };
            if k["tools"].is_array()
                && !sure(
                    theme,
                    "Its tool list may be opened to every tool, so it has something to ask for. Go on?",
                )?
            {
                println!("Nothing changed.");
                return Ok(());
            }
            set_level(link, &k, 1)?;
            ok(&format!(
                "{} asks first from now on.",
                clean(text(&k, "name"))
            ));
            Ok(())
        }),
        Some(1) => manage::open_key(ctx, theme, id),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none() -> Facts {
        Facts {
            approvals: Value::Null,
            stuck: Vec::new(),
            backup: Value::Null,
            keys: Vec::new(),
            refused: Vec::new(),
            signed_in: Vec::new(),
            sources: Value::Null,
            config: Value::Null,
            outside: Value::Null,
            storage: Value::Null,
        }
    }

    #[test]
    fn a_quiet_server_needs_nothing() {
        assert!(needs(&none()).is_empty());
    }

    #[test]
    fn a_refusal_goes_once_the_agent_may() {
        let mut f = Facts {
            keys: vec![
                json!({"id": "k", "name": "R", "scopes": ["mcp", "read"], "tools": "*", "uses": 1, "last_used": 1}),
            ],
            refused: vec![
                json!({"actor_id": "k", "actor": "R", "action": "create_memory", "ok": false, "refused": true}),
            ],
            ..none()
        };
        assert_eq!(needs(&f).len(), 1);
        f.keys[0]["ask_first"] = json!(true);
        assert!(needs(&f).is_empty());
    }

    #[test]
    fn each_thing_comes_with_its_action() {
        let f = Facts {
            approvals: json!({"waiting": [{"agent_name": "A"}, {"agent_name": "B"}]}),
            backup: json!({"plan": {"enabled": true, "last": {"ok": false, "error": "disk full"}}}),
            keys: vec![
                json!({"id": "k_r", "name": "Reader", "enabled": true, "scopes": ["mcp", "read"], "uses": 3, "last_used": 5}),
                json!({"id": "k_n", "name": "Phone", "enabled": true, "scopes": ["mcp", "write"], "uses": 0, "last_used": null}),
                json!({"id": "k_o", "name": "Signs in", "enabled": true, "scopes": ["mcp"], "uses": 0, "last_used": null}),
            ],
            refused: vec![
                json!({"actor_id": "k_r", "actor": "Reader", "action": "create_memory", "ok": false, "refused": true}),
                json!({"actor_id": "k_r", "actor": "Reader", "action": "patch_memory", "ok": false, "refused": true}),
            ],
            signed_in: vec!["k_o".into()],
            sources: json!({"chosen": false}),
            config: json!({"update": {"available": true, "latest": "9.0.0"}}),
            ..none()
        };
        let acts: Vec<Act> = needs(&f).into_iter().map(|n| n.act).collect();
        assert_eq!(
            acts,
            [
                Act::Changes,
                Act::Backups,
                Act::AskFirst("k_r".into()),
                Act::Connect("k_n".into()),
                Act::Sources,
                Act::Update
            ]
        );
    }
}
