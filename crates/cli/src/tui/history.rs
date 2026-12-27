//! `/history`: the earlier versions of a note, what each changed, and the way back to one.

use super::approvals::{clean, diff_lines, text};
use super::link::Link;
use super::pick;
use super::pick::{act, count, enc, tell, title};
use crate::{ok, Ctx};
use anyhow::{bail, Result};
use console::style;
use dialoguer::theme::ColorfulTheme;
use serde_json::{json, Value};

/// `/history [PATH]`.
pub(super) fn run(ctx: &Ctx, theme: &ColorfulTheme, arg: Option<&str>) -> Result<()> {
    pick::with(ctx, "Version history", |link| {
        match pick::note(link, theme, arg.unwrap_or(""))? {
            Some(path) => of(link, theme, &path),
            None => Ok(()),
        }
    })
}

/// What a version did, from its commit message: "edit", "restored an earlier version".
fn action(message: &str, path: &str) -> String {
    // "kanban: complete card in Work/Tasks.md"
    if let Some(edit) = message.strip_prefix("kanban: ") {
        return clean(edit.rsplit_once(" in ").map_or(edit, |e| e.0));
    }
    let (what, on) = message.split_once(": ").unwrap_or((message, ""));
    match what {
        // Saved along with a change to another note: this one changed outside Memora.
        "create" | "edit" if on != path => "changed".into(),
        "create" => "created".into(),
        "edit" => "edited".into(),
        "restore" => "went back to an earlier version".into(),
        "rename" => "renamed".into(),
        "move" => "moved".into(),
        w => clean(w),
    }
}

fn row(v: &Value, path: &str) -> String {
    // Its name back then, when it was another one.
    let path = v["path"].as_str().unwrap_or(path);
    let when: String = text(v, "date").chars().take(16).collect();
    let who = match v["owner"] == true {
        true => "you".to_string(),
        false => clean(text(v, "author")),
    };
    let now = if v["version"] == v["total"] {
        ", now"
    } else {
        ""
    };
    let did = match action(text(v, "message"), path) {
        d if d == "changed" && v["version"] == 1 => "the first one kept".into(),
        d => d,
    };
    let about = format!("{} · {who} · {did}", clean(&when));
    format!("version {}{now}  {}", v["version"], style(about).dim())
}

/// The versions of one note.
pub(super) fn of(link: &Link, theme: &ColorfulTheme, path: &str) -> Result<()> {
    loop {
        let v = link.try_get(&format!("/api/history?path={}&limit=500", enc(path)))?;
        if v["history"] == false {
            println!("Version history is off, so there are no earlier versions.");
            println!("  To turn it on, run this once in your notes folder on the server:");
            println!("    {}", style("git init").cyan());
            println!("  From then on every change is kept.");
            return Ok(());
        }
        if let Some(e) = v["error"].as_str() {
            bail!("{e}");
        }
        let rows = v["versions"].as_array().cloned().unwrap_or_default();
        if rows.is_empty() {
            println!("No versions yet. The next change to this note is the first.");
            return Ok(());
        }
        let mut items: Vec<String> = rows.iter().map(|v| row(v, path)).collect();
        items.push("Back".into());
        let total = v["total"].as_u64().unwrap_or(0) as usize;
        let prompt = format!("{}, {}", title(path), count(total, "version"));
        match pick::menu(theme, &prompt, &items, 0)? {
            Some(i) if i < rows.len() => version(link, theme, path, &rows, i)?,
            _ => return Ok(()),
        }
    }
}

/// The note as it was at one version.
fn at(link: &Link, path: &str, v: &Value) -> Result<String> {
    let rev = enc(text(v, "rev"));
    let r = link.get(&format!("/api/note-at?path={}&rev={rev}", enc(path)))?;
    Ok(text(&r, "content").to_string())
}

fn diff(theme: &ColorfulTheme, head: &str, before: &str, after: &str) -> Result<()> {
    let mut out = vec![String::new(), style(head).bold().to_string()];
    if before == after {
        out.push("  The text is the same.".into());
    } else {
        out.extend(diff_lines(before, after).iter().map(|l| format!("  {l}")));
    }
    out.push(String::new());
    pick::page(theme, &out)
}

fn version(link: &Link, theme: &ColorfulTheme, path: &str, rows: &[Value], i: usize) -> Result<()> {
    let v = &rows[i];
    let n = &v["version"];
    loop {
        let mut acts = vec![("changed", "What it changed".to_string())];
        if i > 0 {
            acts.push(("now", "What is different now".into()));
        }
        acts.push(("read", "Read it".into()));
        if i > 0 {
            acts.push(("restore", "Go back to it".into()));
        }
        acts.push(("back", "Back".into()));
        let done = match act(theme, &format!("Version {n}"), &acts)? {
            "changed" => {
                let before = rows
                    .get(i + 1)
                    .map_or(Ok(String::new()), |b| at(link, path, b));
                before.and_then(|b| {
                    let head = format!("What version {n} changed");
                    diff(theme, &head, &b, &at(link, path, v)?)
                })
            }
            "now" => at(link, path, v).and_then(|old| {
                let head = format!("From version {n} to the note as it is now");
                diff(theme, &head, &old, &at(link, path, &rows[0])?)
            }),
            "read" => at(link, path, v).and_then(|t| {
                let mut out = vec![String::new()];
                out.extend(pick::markdown(&t));
                out.push(String::new());
                pick::page(theme, &out)
            }),
            "restore" => {
                println!("  The note gets the text of version {n} again, as a new version. Nothing is lost.");
                if !pick::yes(theme, &format!("Go back to version {n}?"))? {
                    continue;
                }
                let body = json!({ "path": path, "rev": v["rev"] });
                match link.post("/api/history/restore", body) {
                    Ok(r) if r["changed"] == false => {
                        println!("The note already has this text.");
                        return Ok(());
                    }
                    Ok(r) => {
                        ok(&format!("Done. It is version {} now.", r["version"]));
                        return Ok(());
                    }
                    Err(e) => Err(e),
                }
            }
            _ => return Ok(()),
        };
        tell(done);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_says_what_it_did() {
        let action = |m| action(m, "Work/Plan.md");
        assert_eq!(action("edit: Work/Plan.md"), "edited");
        assert_eq!(action("create: Work/Other.md"), "changed");
        assert_eq!(
            action("kanban: delete lane Done in Work/T.md"),
            "delete lane Done"
        );
        assert_eq!(action("folder\x1b look: x"), "folder look");
    }
}
