//! `/privacy`: which agents may see a note or a folder. The owner always sees everything.

use super::approvals::{clean, text};
use super::link::Link;
use super::pick;
use super::pick::{enc, tell, title};
use crate::{ok, Ctx};
use anyhow::Result;
use console::style;
use dialoguer::theme::ColorfulTheme;
use dialoguer::MultiSelect;
use serde_json::{json, Value};

/// `/privacy [PATH]`: without one, every rule there is.
pub(super) fn run(ctx: &Ctx, theme: &ColorfulTheme, arg: Option<&str>) -> Result<()> {
    pick::with(ctx, "Privacy", |link| match arg {
        Some(a) => one(link, theme, a),
        None => rules(link, theme),
    })
}

/// A folder named exactly, else a note.
fn one(link: &Link, theme: &ColorfulTheme, arg: &str) -> Result<()> {
    let folder = arg.trim_matches('/');
    if pick::folders(link)?.iter().any(|f| f == folder) {
        return of(link, theme, folder, "folder");
    }
    match pick::note(link, theme, arg)? {
        Some(path) => of(link, theme, &path, "node"),
        None => Ok(()),
    }
}

fn rows(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn names(v: &[Value]) -> String {
    let all: Vec<String> = v.iter().map(|a| clean(text(a, "name"))).collect();
    match all.as_slice() {
        [] => "nobody".into(),
        [one] => one.clone(),
        [start @ .., last] => format!("{} and {last}", start.join(", ")),
    }
}

fn rules(link: &Link, theme: &ColorfulTheme) -> Result<()> {
    loop {
        let v = link.get("/api/privacy")?;
        let rules = rows(&v["rules"]);
        if rules.is_empty() {
            println!("Every agent can see every note and folder.");
        }
        let mut items: Vec<String> = rules
            .iter()
            .map(|r| {
                let who = names(rows(&r["keys"]));
                let what = match text(r, "mode") {
                    "deny" => format!("hidden from {who}"),
                    _ => format!("only for {who}"),
                };
                format!("{}  {}", clean(text(r, "path")), style(what).dim())
            })
            .collect();
        items.push("Choose for a note".into());
        items.push("Choose for a folder".into());
        items.push("Back".into());
        match pick::menu(theme, "Who can see what", &items, items.len() - 1)? {
            Some(i) if i < rules.len() => {
                let (path, kind) = (text(&rules[i], "path"), text(&rules[i], "kind"));
                tell(of(link, theme, path, kind));
            }
            Some(i) if i == rules.len() => {
                if let Some(p) = pick::note(link, theme, "")? {
                    tell(of(link, theme, &p, "node"));
                }
            }
            Some(i) if i == rules.len() + 1 => {
                if let Some(f) = pick::folder(link, theme, "Which folder?", |f| !f.is_empty())? {
                    tell(of(link, theme, &f, "folder"));
                }
            }
            _ => return Ok(()),
        }
    }
}

/// Who sees it now, in sentences.
fn state(d: &Value) -> Vec<String> {
    let agents = rows(&d["agents"]);
    let hidden: Vec<Value> = agents
        .iter()
        .filter(|a| a["can_see"] == false)
        .cloned()
        .collect();
    let seeing: Vec<Value> = agents
        .iter()
        .filter(|a| a["can_see"] == true)
        .cloned()
        .collect();
    let mut out = vec![if hidden.is_empty() {
        "Every agent can see it.".into()
    } else if seeing.is_empty() {
        "No agent can see it.".into()
    } else {
        format!("Hidden from {}.", names(&hidden))
    }];
    if text(&d["own"], "mode") == "allow_only" {
        out.push("Agents you add later cannot see it either.".into());
    }
    for r in rows(&d["inherited"]) {
        let who = names(rows(&r["keys"]));
        out.push(match text(r, "mode") {
            "deny" => format!(
                "Its folder {} already hides it from {who}.",
                clean(text(r, "path"))
            ),
            _ => format!("Its folder {} is only for {who}.", clean(text(r, "path"))),
        });
    }
    out
}

fn saved(d: &Value) {
    let lines = state(d);
    ok(&lines[0]);
    lines[1..].iter().for_each(|l| println!("  {l}"));
}

/// Who can see one note (`node`) or folder.
pub(super) fn of(link: &Link, theme: &ColorfulTheme, path: &str, kind: &str) -> Result<()> {
    let address = format!("/api/privacy/path?path={}&kind={kind}", enc(path));
    let d = link.get(&address)?;
    println!();
    let name = match kind {
        "folder" => format!("Folder {}, with everything in it", clean(path)),
        _ => title(path),
    };
    println!("{}", style(&name).bold());
    state(&d).iter().for_each(|l| println!("  {l}"));
    println!();
    let mode = match pick::menu(
        theme,
        "Who can see it?",
        &[
            "Every agent".into(),
            "Every agent, except the ones you pick".into(),
            "Only the agents you pick".into(),
            "Back".into(),
        ],
        3,
    )? {
        Some(0) => {
            if d["own"].is_null() {
                println!("It has no rule of its own.");
                return Ok(());
            }
            let r = link.send("DELETE", &address, json!({}))?;
            saved(&r);
            return Ok(());
        }
        Some(1) => "deny",
        Some(2) => "allow_only",
        _ => return Ok(()),
    };
    let agents = rows(&d["agents"]);
    let own = &d["own"];
    let on = |a: &Value| {
        text(own, "mode") == mode
            && rows(&own["keys"])
                .iter()
                .any(|k| k["id"] == a["id"] || *k == a["id"])
    };
    let items: Vec<(String, bool)> = agents
        .iter()
        .map(|a| (clean(text(a, "name")), on(a)))
        .collect();
    let ask = match mode {
        "deny" => "Hide it from (Space ticks, Enter saves)",
        _ => "Only for (Space ticks, Enter saves)",
    };
    let Some(picked) = MultiSelect::with_theme(theme)
        .with_prompt(ask)
        .items_checked(&items)
        .max_length(15)
        .interact_opt()?
    else {
        return Ok(());
    };
    if picked.is_empty() {
        let sure = match mode {
            "deny" => {
                println!("Nobody was ticked. Nothing changed.");
                false
            }
            _ => pick::yes(theme, "Nobody was ticked. Hide it from every agent?")?,
        };
        if !sure {
            return Ok(());
        }
    }
    let keys: Vec<&Value> = picked.iter().map(|i| &agents[*i]["id"]).collect();
    let body = json!({ "path": path, "kind": kind, "mode": mode, "keys": keys });
    let r = link.send("PUT", "/api/privacy/path", body)?;
    saved(&r);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_who_can_see_it() {
        let d = json!({
            "own": { "mode": "allow_only" },
            "inherited": [{ "path": "Work", "mode": "deny", "keys": [{ "name": "B" }] }],
            "agents": [{ "name": "A", "can_see": true }, { "name": "B", "can_see": false }],
        });
        assert_eq!(
            state(&d),
            [
                "Hidden from B.",
                "Agents you add later cannot see it either.",
                "Its folder Work already hides it from B.",
            ]
        );
        assert_eq!(
            names(&[json!({"name":"A"}), json!({"name":"B"})]),
            "A and B"
        );
    }
}
