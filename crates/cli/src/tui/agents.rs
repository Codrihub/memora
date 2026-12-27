//! `/keys`, the rest of an agent's page in the browser: a new secret, showing the key again, its
//! name, ready-made tool lists, tools on demand, sources, and the setup steps of each app.

use super::approvals::{clean, text};
use super::jobs::{choose, line, rows, sure, with_link};
use super::link::Link;
use super::mnemo::tokens;
use crate::store::{self, KeyView};
use crate::{manage, ok, Ctx};
use anyhow::{bail, Result};
use console::style;
use dialoguer::theme::ColorfulTheme;
use dialoguer::{MultiSelect, Password};
use memora_state::keys;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// How long "wait until it connects" looks.
const WAIT: Duration = Duration::from_secs(60);

/// The ready-made lists side by side, as the browser names them.
const LISTS: [(&str, &str); 3] = [
    ("reader", "Reader: searches and reads, changes nothing"),
    ("notes", "Notes: also writes, tags, moves and pins notes"),
    ("kanban", "Boards: reads notes, works on cards and lanes"),
];

/// Scopes and tools (`None`: every tool) of the ready-made lists the owner ticks, together;
/// `None` when nothing was picked.
#[allow(clippy::type_complexity)]
pub(crate) fn ready_made(
    theme: &ColorfulTheme,
) -> Result<Option<(Vec<String>, Option<Vec<String>>)>> {
    let Some(on) = MultiSelect::with_theme(theme)
        .with_prompt("What it is for (Space ticks, several go together, Enter goes on)")
        .items(&LISTS.map(|l| l.1))
        .interact_opt()?
    else {
        return Ok(None);
    };
    Ok(mix(&on.iter().map(|i| LISTS[*i].0).collect::<Vec<_>>()))
}

/// The lists in `names` as one: all of their tools and scopes. All three together is every tool.
#[allow(clippy::type_complexity)]
fn mix(names: &[&str]) -> Option<(Vec<String>, Option<Vec<String>>)> {
    let picked: Vec<_> = memora_mcp::key_presets()
        .into_iter()
        .filter(|p| names.contains(&p.name))
        .collect();
    if picked.is_empty() {
        return None;
    }
    let scopes = ["mcp", "read", "write", "admin"]
        .iter()
        .filter(|s| picked.iter().any(|p| p.scopes.contains(s)))
        .map(|s| s.to_string())
        .collect();
    let every = picked.len() == LISTS.len() || picked.iter().any(|p| p.tools.is_none());
    let mut tools: Vec<String> = picked
        .iter()
        .flat_map(|p| p.tools.iter().flatten().map(|t| t.to_string()))
        .collect();
    tools.sort();
    tools.dedup();
    Some((scopes, (!every).then_some(tools)))
}

/// `tools` is what one or more of the ready-made lists give together.
pub(crate) fn is_ready_made(tools: &[String]) -> bool {
    let mut have = tools.to_vec();
    have.sort();
    (1..1 << LISTS.len()).any(|set| {
        let names: Vec<_> = LISTS
            .iter()
            .enumerate()
            .filter(|(i, _)| set & (1 << i) != 0)
            .map(|(_, l)| l.0)
            .collect();
        mix(&names).is_some_and(|(_, t)| t.as_ref() == Some(&have))
    })
}

/// Make a key through the running server, which can keep it sealed and show it again later.
/// `None` when no server answers.
pub(crate) fn create(
    ctx: &Ctx,
    name: &str,
    scopes: &[String],
    tools: &Option<Vec<String>>,
    ask_first: bool,
) -> Result<Option<(String, String)>> {
    // An empty list means "the usual ones" to the server, not "nothing".
    if ctx.server.is_none() || scopes.is_empty() {
        return Ok(None);
    }
    let Ok(link) = Link::open(ctx, "New agent") else {
        return Ok(None);
    };
    let made = link.post(
        "/api/keys",
        json!({
            "name": name, "scopes": scopes, "ask_first": ask_first,
            "tools": tools.as_ref().map_or(json!("*"), |t| json!(t)),
        }),
    );
    link.close(ctx);
    let made = made?;
    Ok(Some((
        text(&made, "id").to_string(),
        text(&made, "key").to_string(),
    )))
}

fn password(theme: &ColorfulTheme) -> Result<Option<String>> {
    let pw = Password::with_theme(theme)
        .with_prompt("Your Memora password (empty = back)")
        .allow_empty_password(true)
        .interact()?;
    Ok((!pw.is_empty()).then_some(pw))
}

/// Show the key again: only one the server kept sealed, and only for the owner's password.
fn reveal(ctx: &Ctx, theme: &ColorfulTheme, k: &KeyView) -> Result<Option<String>> {
    let kept = store::read(ctx, keys::sealed_ids)?.contains(&k.id);
    if !kept {
        println!(
            "Only its fingerprint was kept, so it cannot be shown. Make a new secret instead."
        );
        return Ok(None);
    }
    let Some(pw) = password(theme)? else {
        return Ok(None);
    };
    let mut key = None;
    with_link(ctx, "Show a key", |link| {
        let (code, r) = link.ask("/api/keys/reveal", json!({ "id": k.id, "current": pw }))?;
        if code >= 300 {
            bail!(
                "{}",
                clean(r["message"].as_str().unwrap_or(text(&r, "error")))
            );
        }
        key = r["key"].as_str().map(str::to_string);
        Ok(())
    })?;
    Ok(key)
}

pub(crate) fn print_key(raw: &str) {
    println!(
        "\n  {} {}",
        style("API key:").bold(),
        style(raw).green().bold()
    );
}

/// "Show the key" in `/keys`.
pub(crate) fn show_key(ctx: &Ctx, theme: &ColorfulTheme, k: &KeyView) -> Result<()> {
    if let Some(raw) = reveal(ctx, theme, k)? {
        print_key(&raw);
        println!(
            "  {}",
            style("It stays in this terminal's scrollback; clear it when others use this screen.")
                .dim()
        );
    }
    Ok(())
}

pub(crate) fn new_secret(ctx: &Ctx, theme: &ColorfulTheme, k: &KeyView) -> Result<()> {
    if !sure(
        theme,
        &format!(
            "Make a new secret for {}? The old one stops working at once.",
            clean(&k.name)
        ),
    )? {
        println!("Nothing changed.");
        return Ok(());
    }
    let mut raw = String::new();
    with_link(ctx, "New secret", |link| {
        let r = link.post("/api/keys/roll", json!({ "id": k.id }))?;
        raw = text(&r, "key").to_string();
        Ok(())
    })?;
    print_key(&raw);
    println!(
        "  {}",
        style("Copy it now and put it in the app in place of the old one.").yellow()
    );
    offer_steps(ctx, theme, k, Some(&raw))
}

pub(crate) fn rename(ctx: &Ctx, theme: &ColorfulTheme, k: &KeyView) -> Result<()> {
    let name = line(theme, "Name (empty = back)", &k.name, true)?;
    if name.is_empty() || name == k.name {
        println!("Nothing changed.");
        return Ok(());
    }
    if name.chars().count() > 80 {
        bail!("a name has at most 80 characters");
    }
    let patch = keys::KeyPatch {
        name: Some(name.clone()),
        ..Default::default()
    };
    store::write(ctx, |tx| {
        keys::update(tx, &k.id, &patch)?;
        store::log(
            tx,
            "key_updated",
            &format!("{} is now {name} ({})", k.name, k.id),
        )
    })?;
    ok(&format!("It is called {} now.", clean(&name)));
    Ok(())
}

/// Whether the app gets every tool with each request, or the most used ones and a way to the rest.
pub(crate) fn on_demand(ctx: &Ctx, theme: &ColorfulTheme, k: &KeyView) -> Result<()> {
    with_link(ctx, "Tools on demand", |link| {
        let v = link.get("/api/keys/tool-list")?;
        let now = v["agents"][&k.id].as_bool().unwrap_or(v["others"] == true);
        let cost = |which: &str| {
            v["tokens"][&k.id][which]
                .as_i64()
                .map_or(String::new(), |n| format!(", about {} tokens", tokens(n)))
        };
        println!("  On demand, it sees its most used tools and opens the others when a job needs");
        println!("  them. Apps that already do this themselves, such as Claude Code, work best");
        println!("  with every tool.");
        let items = [
            format!("Every tool in each request{}", cost("all")),
            format!("On demand{}", cost("on_demand")),
        ];
        let Some(to) = dialoguer::Select::with_theme(theme)
            .with_prompt("How it gets its tools")
            .items(&items)
            .default(usize::from(now))
            .interact_opt()?
            .map(|i| i == 1)
            .filter(|to| *to != now)
        else {
            println!("Nothing changed.");
            return Ok(());
        };
        link.post("/api/keys/tool-list", json!({ "agents": { &k.id: to } }))?;
        ok("Saved. The app sees it the next time it reads its tools.");
        Ok(())
    })
}

pub(super) const SOURCES: &str = "/api/keys/sources";

/// "Always give sources" for one agent.
pub(crate) fn sources(ctx: &Ctx, theme: &ColorfulTheme, k: &KeyView) -> Result<()> {
    with_link(ctx, "Sources", |link| {
        source_of(link, theme, &k.id, &clean(&k.name))
    })
}

/// Must agent `id` (`mnemo` is Mnemo) say where a note comes from?
pub(super) fn source_of(link: &Link, theme: &ColorfulTheme, id: &str, name: &str) -> Result<()> {
    let v = link.get(SOURCES)?;
    let now = v["agents"][id].as_bool().unwrap_or(v["others"] == true);
    source_help();
    let Some(to) = dialoguer::Select::with_theme(theme)
        .with_prompt(format!("Must {name} say where a note comes from?"))
        .items(&["No", "Yes"])
        .default(usize::from(now))
        .interact_opt()?
        .map(|i| i == 1)
        .filter(|to| *to != now)
    else {
        println!("Nothing changed.");
        return Ok(());
    };
    link.post(SOURCES, json!({ "agents": { id: to } }))?;
    ok(if to {
        "Sources are required."
    } else {
        "Sources are optional."
    });
    Ok(())
}

fn source_help() {
    println!("  A note saved without a source is then marked as not verified yet. Nothing is");
    println!("  refused.");
}

/// The same for every agent that writes, Mnemo and agents added later, at once.
pub(super) fn all_sources(link: &Link, theme: &ColorfulTheme) -> Result<()> {
    let v = link.get(SOURCES)?;
    let mut who: Vec<(String, String)> = rows(&link.get("/api/keys")?["keys"])
        .iter()
        .filter(|k| k["enabled"] != false && has(k, "write"))
        .map(|k| (text(k, "id").to_string(), clean(text(k, "name"))))
        .collect();
    who.push(("mnemo".into(), "Mnemo".into()));
    who.push((String::new(), "Agents added later".into()));
    source_help();
    let ticked: Vec<bool> = who
        .iter()
        .map(|(id, _)| {
            v["chosen"] != true || v["agents"][id].as_bool().unwrap_or(v["others"] == true)
        })
        .collect();
    let names: Vec<&String> = who.iter().map(|w| &w.1).collect();
    let Some(on) = MultiSelect::with_theme(theme)
        .with_prompt("Who must say where a note comes from (Space ticks, Enter saves)")
        .items(&names)
        .defaults(&ticked)
        .max_length(15)
        .interact_opt()?
    else {
        println!("Nothing changed.");
        return Ok(());
    };
    let last = who.len() - 1;
    let agents: serde_json::Map<String, Value> = who[..last]
        .iter()
        .enumerate()
        .map(|(i, (id, _))| (id.clone(), json!(on.contains(&i))))
        .collect();
    link.post(
        SOURCES,
        json!({ "agents": agents, "others": on.contains(&last) }),
    )?;
    ok("Saved.");
    Ok(())
}

pub(super) fn has(k: &Value, scope: &str) -> bool {
    k["scopes"]
        .as_array()
        .is_some_and(|a| a.iter().any(|x| x == scope))
}

/// Offer the setup steps after a key was made; `raw` is the key, to fill in.
pub(crate) fn offer_steps(
    ctx: &Ctx,
    theme: &ColorfulTheme,
    k: &KeyView,
    raw: Option<&str>,
) -> Result<()> {
    if dialoguer::Confirm::with_theme(theme)
        .with_prompt("Show the setup steps of an app, with this key filled in?")
        .default(true)
        .interact_opt()?
        == Some(true)
    {
        steps(ctx, theme, k, raw)?;
    }
    Ok(())
}

/// The setup steps of one app for agent `k`, and whether it has connected.
pub(crate) fn steps(
    ctx: &Ctx,
    theme: &ColorfulTheme,
    k: &KeyView,
    raw: Option<&str>,
) -> Result<()> {
    let base = manage::public_base(ctx, &ctx.snapshot()?);
    let mut raw = raw.map(str::to_string);
    if raw.is_none() && store::read(ctx, keys::sealed_ids)?.contains(&k.id) {
        let ask = [
            "Leave a gap for the key",
            "Fill the key in (asks for your password)",
        ];
        match choose(theme, "The key in these steps", &ask)? {
            Some(1) => raw = reveal(ctx, theme, k)?,
            Some(_) => {}
            None => return Ok(()),
        }
    }
    let apps = super::docs::apps(&base, raw.as_deref());
    let mut names: Vec<&str> = apps.iter().map(|a| a.0.as_str()).collect();
    names.push("Back");
    let Some((_, lines)) = choose(theme, "Which app", &names)?.and_then(|i| apps.get(i)) else {
        return Ok(());
    };
    println!();
    lines.iter().for_each(|l| println!("{l}"));
    println!();
    if base.contains('<') {
        println!(
            "  {}",
            style(
                "Put this server's address in place of <server-ip>; /config can set it for good."
            )
            .dim()
        );
    }
    if raw.is_some() {
        println!(
            "  {}",
            style("The key is in these steps, and stays in this terminal's scrollback.").dim()
        );
    }
    while choose(theme, "Next", &["Wait until it connects", "Back"])? == Some(0) {
        if connected(ctx, k)? {
            break;
        }
    }
    Ok(())
}

/// Watch the key's last use for a while; the server knows it before the database does.
fn connected(ctx: &Ctx, k: &KeyView) -> Result<bool> {
    let mut seen = false;
    with_link(ctx, "Waiting for an agent", |link| {
        let used = || -> Result<i64> {
            Ok(rows(&link.get("/api/keys")?["keys"])
                .iter()
                .find(|x| text(x, "id") == k.id)
                .map_or(0, |x| x["last_used"].as_i64().unwrap_or(0)))
        };
        let (from, before) = (Instant::now(), used()?);
        println!("Waiting for {}…", clean(&k.name));
        while !seen && from.elapsed() < WAIT {
            std::thread::sleep(Duration::from_secs(1));
            seen = used()? > before;
        }
        Ok(())
    })?;
    if seen {
        ok(&format!("{} is connected.", clean(&k.name)));
    } else {
        println!("Nothing yet. Restart the app, or check the address and the key.");
        println!("Refused keys show in /activity fail.");
    }
    Ok(seen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_made_lists_go_together() {
        let (scopes, tools) = mix(&["reader"]).unwrap();
        assert_eq!(scopes, ["mcp", "read"]);
        assert!(!tools.unwrap().contains(&"create_memory".to_string()));
        let (scopes, tools) = mix(&["reader", "kanban"]).unwrap();
        assert_eq!(scopes, ["mcp", "read", "write"]);
        let tools = tools.unwrap();
        assert!(tools.contains(&"kanban_add_card".into()) && tools.contains(&"get_graph".into()));
        assert!(
            mix(&["reader", "notes", "kanban"]).unwrap().1.is_none(),
            "every tool"
        );
        assert!(mix(&[]).is_none());
    }
}
