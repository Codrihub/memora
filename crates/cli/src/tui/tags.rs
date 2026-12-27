//! `/tags`: every tag, its notes, and renaming, joining or removing one.

use super::approvals::{clean, text};
use super::link::Link;
use super::pick::{act, count, line, tell, title, yes};
use super::{notes, pick};
use crate::{ok, Ctx};
use anyhow::Result;
use console::style;
use dialoguer::theme::ColorfulTheme;
use serde_json::{json, Value};

/// Tag names and how many notes have each, most used first.
type Tags = Vec<(String, usize)>;

/// `/tags [TAG]`.
pub(super) fn run(ctx: &Ctx, theme: &ColorfulTheme, arg: Option<&str>) -> Result<()> {
    pick::with(ctx, "Tags", |link| match arg {
        Some(t) => one(link, theme, t.trim_start_matches('#')),
        None => all(link, theme),
    })
}

fn load(link: &Link) -> Result<Tags> {
    let v = link.tool("list_tags", json!({}))?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .map(|t| {
            let n = t["count"].as_u64().unwrap_or(0) as usize;
            (text(t, "tag").to_string(), n)
        })
        .collect())
}

fn rows(tags: &Tags) -> Vec<String> {
    tags.iter()
        .map(|(t, n)| format!("#{}  {}", clean(t), style(count(*n, "note")).dim()))
        .collect()
}

fn all(link: &Link, theme: &ColorfulTheme) -> Result<()> {
    let mut part = String::new();
    loop {
        let mut tags = load(link)?;
        if tags.is_empty() {
            println!("No tags yet. Write #tag in a note, or add tags with /note.");
            return Ok(());
        }
        let total = tags.len();
        tags.retain(|(t, _)| t.to_lowercase().contains(&part));
        let mut items = rows(&tags);
        items.push("Find a tag".into());
        items.push("Back".into());
        match pick::menu(theme, &count(total, "tag"), &items, 0)? {
            Some(i) if i < tags.len() => tell(one(link, theme, &tags[i].0)),
            Some(i) if i == tags.len() => {
                part = line(theme, "Part of its name (empty = all)")?
                    .unwrap_or_default()
                    .trim_start_matches('#')
                    .to_lowercase();
            }
            _ => return Ok(()),
        }
    }
}

/// The notes that have exactly this tag, inline or in their frontmatter.
fn having(link: &Link, tag: &str) -> Result<Vec<String>> {
    let v = link.tool("search_by_tag", json!({ "tag": tag, "limit": 10000 }))?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .map(|n| text(n, "path").to_string())
        .collect())
}

fn one(link: &Link, theme: &ColorfulTheme, tag: &str) -> Result<()> {
    loop {
        let paths = having(link, tag)?;
        if paths.is_empty() {
            println!("No note has #{}.", clean(tag));
            return Ok(());
        }
        let mut items = vec!["Change this tag".to_string()];
        items.extend(note_rows(&paths));
        items.push("Back".into());
        let prompt = format!("#{}, {}", clean(tag), count(paths.len(), "note"));
        match pick::menu(theme, &prompt, &items, 1)? {
            Some(0) => {
                if change(link, theme, tag, &paths)? {
                    return Ok(());
                }
            }
            Some(i) if i <= paths.len() => tell(notes::open(link, theme, &paths[i - 1])),
            _ => return Ok(()),
        }
    }
}

pub(super) fn note_rows(paths: &[String]) -> Vec<String> {
    paths
        .iter()
        .map(|p| format!("{}  {}", title(p), style(clean(p)).dim()))
        .collect()
}

/// `true` when the tag is not what it was.
fn change(link: &Link, theme: &ColorfulTheme, tag: &str, paths: &[String]) -> Result<bool> {
    let done = match act(
        theme,
        &format!("#{}", clean(tag)),
        &[
            ("rename", "Rename it".into()),
            ("join", "Join it with another tag".into()),
            ("remove", "Take it off its notes".into()),
            ("back", "Back".into()),
        ],
    )? {
        "rename" => match line(theme, "New name (empty = back)")? {
            Some(to) => rename(link, theme, tag, to.trim_start_matches('#'), paths.len()),
            None => Ok(false),
        },
        "join" => {
            let mut others = load(link)?;
            others.retain(|(t, _)| t != tag);
            let mut items = rows(&others);
            items.push("Back".into());
            let prompt = format!("#{} becomes", clean(tag));
            match pick::menu(theme, &prompt, &items, items.len() - 1)? {
                Some(i) if i < others.len() => rename(link, theme, tag, &others[i].0, paths.len()),
                _ => Ok(false),
            }
        }
        "remove" => remove(link, theme, tag, paths),
        _ => Ok(false),
    };
    done.or_else(|e| {
        tell(Err(e));
        Ok(false)
    })
}

fn rename(link: &Link, theme: &ColorfulTheme, tag: &str, to: &str, notes: usize) -> Result<bool> {
    let there = load(link)?
        .into_iter()
        .map(|t| t.0)
        .find(|t| t.to_lowercase() == to.to_lowercase() && t.to_lowercase() != tag.to_lowercase());
    let sure = match &there {
        Some(t) => {
            println!(
                "  {} #{} is there already. The two become one tag, and that cannot be undone.",
                style("!").yellow().bold(),
                clean(t)
            );
            yes(theme, &format!("Join #{} into #{}?", clean(tag), clean(t)))?
        }
        None => {
            let question = format!(
                "Rename #{} to #{} in {}?",
                clean(tag),
                clean(to),
                count(notes, "note")
            );
            yes(theme, &question)?
        }
    };
    if !sure {
        return Ok(false);
    }
    let r = match &there {
        Some(t) => link.tool("merge_tag", json!({ "a": tag, "b": t }))?,
        None => link.tool("rename_tag", json!({ "old": tag, "new": to }))?,
    };
    let n = r["notes"].as_array().map_or(0, Vec::len);
    ok(&format!("{} changed.", count(n, "note")));
    Ok(true)
}

fn remove(link: &Link, theme: &ColorfulTheme, tag: &str, paths: &[String]) -> Result<bool> {
    println!("  A #{} written inside a text stays there.", clean(tag));
    let question = format!("Take it off {}?", count(paths.len(), "note"));
    if !yes(theme, &question)? {
        return Ok(false);
    }
    let mut inline = Vec::new();
    for p in paths {
        let r = link.tool("remove_tags", json!({ "path": p, "tags": tag }))?;
        let left = r["tags"].as_array().is_some_and(|t| {
            t.iter()
                .filter_map(Value::as_str)
                .any(|t| t.to_lowercase() == tag.to_lowercase())
        });
        if left {
            inline.push(p.clone());
        }
    }
    let n = paths.len() - inline.len();
    ok(&format!("Taken off {}.", count(n, "note")));
    if !inline.is_empty() {
        println!("  Still in the text of:");
        note_rows(&inline).iter().for_each(|l| println!("    {l}"));
    }
    Ok(inline.is_empty())
}
