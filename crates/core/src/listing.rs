//! Notes and folders in an order the caller picks, a part at a time: what `list_memory` and
//! `list_folders` answer with, and where a note's creation time comes from.

use crate::vault::{err, in_folder, is_root_alias, MResult};
use crate::{MemoryStore, NoteMeta};
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone};
use serde_json::{json, Value};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

/// What notes can be sorted by.
pub const NOTE_SORTS: [&str; 6] = ["updated", "created", "title", "name", "folder", "size"];
/// What folders can be sorted by.
pub const FOLDER_SORTS: [&str; 3] = ["name", "notes", "updated"];
/// The most entries one answer holds.
pub const LIST_MAX: usize = 500;

/// Which part of a list to give, and in what order.
#[derive(Debug, Clone, Default)]
pub struct ListQuery {
    /// Only this folder (`""` = the whole vault, `Root` = the top level alone).
    pub folder: String,
    /// Sub folders too.
    pub deep: bool,
    /// One of [`NOTE_SORTS`] or [`FOLDER_SORTS`]; empty = for notes the order kept for the
    /// folder, else the first of them.
    pub sort: String,
    /// `asc` or `desc`; empty = newest or biggest first, names from A to Z.
    pub order: String,
    /// The first entry to give, counted from 1.
    pub from: usize,
    pub limit: usize,
    /// Only notes this agent made.
    pub created_by: String,
    /// Only notes this agent changed last.
    pub updated_by: String,
}

struct Row {
    path: String,
    name: String,
    title: String,
    updated: i64,
    created: i64,
    size: u64,
}

/// Compare names as people order them: letters whatever their case, and numbers by their value
/// (`Week 2` before `Week 10`).
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (la, lb) = (a.to_lowercase(), b.to_lowercase());
    let (mut x, mut y) = (la.chars().peekable(), lb.chars().peekable());
    let number = |it: &mut std::iter::Peekable<std::str::Chars>| {
        let mut n = String::new();
        while let Some(c) = it.next_if(char::is_ascii_digit) {
            if !(n.is_empty() && c == '0') {
                n.push(c);
            }
        }
        n
    };
    loop {
        let next = match (x.peek(), y.peek()) {
            (None, None) => return a.cmp(b),
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(p), Some(q)) if p.is_ascii_digit() && q.is_ascii_digit() => {
                let (m, n) = (number(&mut x), number(&mut y));
                m.len().cmp(&n.len()).then(m.cmp(&n))
            }
            _ => x.next().cmp(&y.next()),
        };
        if next.is_ne() {
            return next;
        }
    }
}

/// `2026-12-28T09:12+07:00`, or null when the time is not known.
fn when(secs: i64) -> Value {
    match Local.timestamp_opt(secs, 0).single() {
        Some(t) if secs > 0 => json!(t.format("%Y-%m-%dT%H:%M%:z").to_string()),
        _ => Value::Null,
    }
}

/// A `created` date of the frontmatter in epoch seconds; a time without an offset is local.
fn date_secs(s: &str) -> Option<i64> {
    let s = s.trim();
    if let Ok(t) = DateTime::parse_from_rfc3339(s) {
        return Some(t.timestamp());
    }
    let naive = [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M",
    ]
    .iter()
    .find_map(|f| NaiveDateTime::parse_from_str(s, f).ok())
    .or_else(|| {
        NaiveDate::parse_from_str(s, "%Y-%m-%d")
            .ok()?
            .and_hms_opt(0, 0, 0)
    })?;
    Some(Local.from_local_datetime(&naive).earliest()?.timestamp())
}

/// When each note was first committed and by whom, and who changed it last; read once and then
/// only what is new.
#[derive(Default)]
struct Births {
    head: String,
    at: HashMap<String, (i64, String)>,
    last: HashMap<String, String>,
}

fn births() -> &'static Mutex<HashMap<PathBuf, Births>> {
    static ALL: OnceLock<Mutex<HashMap<PathBuf, Births>>> = OnceLock::new();
    ALL.get_or_init(Default::default)
}

/// Follow `git log --name-status -z` from the oldest commit on: added notes start their life,
/// renamed ones keep it, deleted ones end it.
fn follow(log: &str, at: &mut HashMap<String, (i64, String)>, last: &mut HashMap<String, String>) {
    let (mut secs, mut who) = (0i64, String::new());
    let mut parts = log.split('\0').map(|p| p.trim_start_matches('\n'));
    while let Some(p) = parts.next() {
        if let Some(t) = p.strip_prefix('@') {
            let (t, name) = t.split_once(' ').unwrap_or((t, ""));
            secs = t.trim().parse().unwrap_or(secs);
            who = name.trim().to_string();
            continue;
        }
        match p.as_bytes().first() {
            Some(b'A') => {
                if let Some(path) = parts.next() {
                    at.insert(path.to_string(), (secs, who.clone()));
                    last.insert(path.to_string(), who.clone());
                }
            }
            Some(b'M') => {
                if let Some(path) = parts.next() {
                    last.insert(path.to_string(), who.clone());
                }
            }
            Some(b'D') => {
                if let Some(path) = parts.next() {
                    at.remove(path);
                    last.remove(path);
                }
            }
            Some(b'R') => {
                if let (Some(old), Some(new)) = (parts.next(), parts.next()) {
                    let born = at.remove(old).unwrap_or_else(|| (secs, who.clone()));
                    at.insert(new.to_string(), born);
                    last.remove(old);
                    last.insert(new.to_string(), who.clone());
                }
            }
            _ => {}
        }
    }
}

impl MemoryStore {
    /// What `read` takes from the lives of the notes; `None` without a history.
    fn lives<T>(&self, read_out: impl FnOnce(&Births) -> T) -> Option<T> {
        let (ok, head) = self.git(&["rev-parse", "HEAD"]);
        if !ok {
            return None;
        }
        let head = head.trim();
        let mut all = births().lock().unwrap_or_else(|e| e.into_inner());
        let b = all.entry(self.root().to_path_buf()).or_default();
        if b.head != head {
            let read = |range: &str| {
                self.git(&[
                    "log",
                    "--reverse",
                    "--no-merges",
                    "-M",
                    "--diff-filter=ADMR",
                    "--format=@%ct %an",
                    "--name-status",
                    "-z",
                    range,
                    "--",
                    "*.md",
                ])
            };
            let since =
                !b.head.is_empty() && self.git(&["merge-base", "--is-ancestor", &b.head, head]).0;
            let (ok, log) = if since {
                read(&format!("{}..{head}", b.head))
            } else {
                b.at.clear();
                b.last.clear();
                read(head)
            };
            if ok {
                follow(&log, &mut b.at, &mut b.last);
                b.head = head.to_string();
            }
        }
        Some(read_out(b))
    }

    /// When the notes in `paths` were first committed (none without a history).
    fn born(&self, paths: &[&str]) -> HashMap<String, i64> {
        self.lives(|b| {
            paths
                .iter()
                .filter_map(|p| Some((p.to_string(), b.at.get(*p)?.0)))
                .collect()
        })
        .unwrap_or_default()
    }

    /// Who made each note and who changed it last: from the history, else from the log.
    fn made_and_changed(&self) -> (HashMap<String, String>, HashMap<String, String>) {
        self.lives(|b| {
            let made = b.at.iter().map(|(p, (_, who))| (p.clone(), who.clone()));
            (made.collect(), b.last.clone())
        })
        .unwrap_or_else(|| self.authors_logged())
    }

    /// Every name the history knows for a note that is still there.
    pub(crate) fn authors(&self) -> Vec<String> {
        let (made, changed) = self.made_and_changed();
        made.into_values().chain(changed.into_values()).collect()
    }

    /// When each note was made, in epoch seconds: `created` (or `date`) in its frontmatter,
    /// else its first version in the history, else the file's own dates.
    pub(crate) fn created_of(
        &self,
        files: &[(String, String, PathBuf)],
        metas: &[(std::sync::Arc<NoteMeta>, i64)],
    ) -> Vec<i64> {
        let said: Vec<Option<i64>> = metas
            .iter()
            .map(|(m, _)| {
                ["created", "date"]
                    .iter()
                    .find_map(|k| date_secs(m.fm.get(k)?.as_str()?))
            })
            .collect();
        let silent: Vec<&str> = files
            .iter()
            .zip(&said)
            .filter(|(_, s)| s.is_none())
            .map(|((rel, _, _), _)| rel.as_str())
            .collect();
        let born = if silent.is_empty() {
            HashMap::new()
        } else {
            self.born(&silent)
        };
        files
            .iter()
            .zip(metas)
            .zip(said)
            .map(|(((rel, _, fp), (_, mtime)), said)| {
                said.unwrap_or_else(|| {
                    // A file older than its first commit was there before the history began.
                    let first = born.get(rel).copied().or_else(|| {
                        let t = std::fs::metadata(fp).ok()?.created().ok()?;
                        Some(t.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64)
                    });
                    first.map_or(*mtime, |t| if *mtime > 0 { t.min(*mtime) } else { t })
                })
            })
            .collect()
    }

    /// The folder a list is about: `""` for the whole vault, `Root` for the top level alone.
    fn listed_folder(&self, folder: &str) -> MResult<String> {
        let f = folder.trim().trim_matches('/');
        if f.is_empty() {
            return Ok(String::new());
        }
        if is_root_alias(f) {
            return Ok("Root".into());
        }
        let all = self.folders();
        all.iter()
            .find(|x| x.as_str() == f)
            .or_else(|| all.iter().find(|x| x.to_lowercase() == f.to_lowercase()))
            .cloned()
            .map_or_else(|| err(format!("folder not found: {f}")), Ok)
    }

    /// Notes in the order asked for: `{folder, sort, order, total, from, to, notes, next}`.
    /// `next` is where the next part starts, and is left out at the end of the list.
    pub fn list_notes(&self, q: &ListQuery) -> MResult<Value> {
        let folder = self.listed_folder(&q.folder)?;
        let named = |name: &str| match name.trim() {
            "" => Ok(None),
            n => self.agents_named(n).map(Some),
        };
        let (made_by, changed_by) = (named(&q.created_by)?, named(&q.updated_by)?);
        let kept = if q.sort.trim().is_empty() && !folder.is_empty() {
            self.folder_order(&folder)
        } else {
            None
        };
        let (sort, down) = match &kept {
            Some((s, o)) if q.order.trim().is_empty() => note_order(s, o)?,
            Some((s, _)) => note_order(s, &q.order)?,
            // What an agent made, by when it was made.
            None if q.sort.trim().is_empty() && made_by.is_some() => {
                note_order("created", &q.order)?
            }
            None => note_order(&q.sort, &q.order)?,
        };
        let deep = q.deep && folder != "Root";
        let (made, changed) = if made_by.is_some() || changed_by.is_some() {
            self.made_and_changed()
        } else {
            Default::default()
        };
        let is_by = |by: &Option<Vec<String>>, of: &HashMap<String, String>, rel: &str| {
            by.as_ref()
                .is_none_or(|names| of.get(rel).is_some_and(|w| names.contains(w)))
        };
        let files: Vec<_> = self
            .walk()
            .into_iter()
            .filter(|(rel, _, _)| is_by(&made_by, &made, rel) && is_by(&changed_by, &changed, rel))
            .filter(|(rel, _, _)| {
                if deep {
                    in_folder(rel, &folder)
                } else {
                    let at = crate::vault::parent_folder(rel);
                    at == if folder == "Root" { "" } else { &folder }
                }
            })
            .collect();
        let metas = self.scan_stamped(&files);
        let created = if sort == "created" {
            self.created_of(&files, &metas)
        } else {
            vec![0; files.len()]
        };
        let mut rows: Vec<Row> = files
            .into_iter()
            .zip(metas)
            .zip(created)
            .map(|(((path, name, fp), (m, updated)), created)| Row {
                title: m
                    .title
                    .clone()
                    .unwrap_or_else(|| crate::vault::stem_title(&name)),
                size: if sort == "size" {
                    std::fs::metadata(&fp).map_or(0, |m| m.len())
                } else {
                    0
                },
                path,
                name,
                updated,
                created,
            })
            .collect();
        let dir = |r: &Row| crate::vault::parent_folder(&r.path).to_string();
        rows.sort_by(|a, b| {
            let by = match sort {
                "updated" => a.updated.cmp(&b.updated),
                "created" => a.created.cmp(&b.created),
                "size" => a.size.cmp(&b.size),
                "title" => natural_cmp(&a.title, &b.title),
                "folder" => natural_cmp(&dir(a), &dir(b)),
                _ => natural_cmp(&a.name, &b.name),
            };
            let by = if down { by.reverse() } else { by };
            by.then_with(|| natural_cmp(&a.title, &b.title))
                .then_with(|| a.path.cmp(&b.path))
        });
        let (total, from, to) = part(rows.len(), q);
        let notes: Vec<Value> = rows[from..to]
            .iter()
            .map(|r| {
                let mut v = json!({"path": r.path, "name": r.name, "updated": when(r.updated)});
                match sort {
                    "created" => v["created"] = when(r.created),
                    "size" => v["bytes"] = json!(r.size),
                    _ => {}
                }
                v
            })
            .collect();
        let mut v = answer(&folder, deep, sort, down, (total, from, to));
        v["notes"] = json!(notes);
        for (k, names) in [("created_by", made_by), ("updated_by", changed_by)] {
            if let Some(names) = names {
                v[k] = json!(names);
            }
        }
        Ok(v)
    }

    /// Folders in the order asked for, each with how many notes it holds (`notes`, sub folders
    /// included; `here`, the ones right in it), how many folders are right in it, and when
    /// anything in it last changed.
    pub fn list_folders_in(&self, q: &ListQuery) -> MResult<Value> {
        let sort = pick(&q.sort, &FOLDER_SORTS)?;
        let down = descending(&q.order, sort != "name")?;
        let at = match self.listed_folder(&q.folder)?.as_str() {
            "Root" => String::new(),
            f => f.to_string(),
        };
        #[derive(Default, Clone)]
        struct Holds {
            notes: usize,
            here: usize,
            folders: usize,
            updated: i64,
        }
        let mut all: HashMap<String, Holds> = self
            .folders()
            .into_iter()
            .map(|f| (f, Holds::default()))
            .collect();
        let names: Vec<String> = all.keys().cloned().collect();
        for f in &names {
            if let Some(h) = all.get_mut(crate::vault::parent_folder(f)) {
                h.folders += 1;
            }
        }
        let files = self.walk();
        let metas = self.scan_stamped(&files);
        for ((rel, _, _), (_, mtime)) in files.iter().zip(metas) {
            let mut dir = crate::vault::parent_folder(rel);
            if let Some(h) = all.get_mut(dir) {
                h.here += 1;
            }
            while !dir.is_empty() {
                if let Some(h) = all.get_mut(dir) {
                    h.notes += 1;
                    h.updated = h.updated.max(mtime);
                }
                dir = crate::vault::parent_folder(dir);
            }
        }
        let mut rows: Vec<(String, Holds)> = all
            .into_iter()
            .filter(|(f, _)| {
                if q.deep {
                    in_folder(f, &at)
                } else {
                    crate::vault::parent_folder(f) == at
                }
            })
            .collect();
        rows.sort_by(|(a, x), (b, y)| {
            let by = match sort {
                "notes" => x.notes.cmp(&y.notes),
                "updated" => x.updated.cmp(&y.updated),
                _ => by_path(a, b),
            };
            let by = if down { by.reverse() } else { by };
            by.then_with(|| by_path(a, b))
        });
        let (total, from, to) = part(rows.len(), q);
        let folders: Vec<Value> = rows[from..to]
            .iter()
            .map(|(f, h)| {
                json!({"path": f, "notes": h.notes, "here": h.here, "folders": h.folders,
                       "updated": when(h.updated)})
            })
            .collect();
        let mut v = answer(&at, q.deep, sort, down, (total, from, to));
        v["folders"] = json!(folders);
        Ok(v)
    }
}

/// Folder by folder, so what is in a folder stays right under it.
fn by_path(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.split('/'), b.split('/'));
    loop {
        let next = match (x.next(), y.next()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(p), Some(q)) => natural_cmp(p, q),
        };
        if next.is_ne() {
            return next;
        }
    }
}

fn pick(asked: &str, known: &[&'static str]) -> MResult<&'static str> {
    let asked = asked.trim();
    if asked.is_empty() {
        return Ok(known[0]);
    }
    known
        .iter()
        .find(|k| k.eq_ignore_ascii_case(asked))
        .copied()
        .map_or_else(
            || err(format!("unknown sort {asked:?}: use {}", known.join(", "))),
            Ok,
        )
}

fn descending(order: &str, usual: bool) -> MResult<bool> {
    match order.trim().to_lowercase().as_str() {
        "" => Ok(usual),
        "asc" => Ok(false),
        "desc" => Ok(true),
        o => err(format!("unknown order {o:?}: use asc or desc")),
    }
}

/// A known sort of notes and whether it runs down, each with its usual value when left out.
pub fn note_order(sort: &str, order: &str) -> MResult<(&'static str, bool)> {
    let sort = pick(sort, &NOTE_SORTS)?;
    let down = descending(order, matches!(sort, "updated" | "created" | "size"))?;
    Ok((sort, down))
}

/// `(total, first, past the last)` of the part asked for.
fn part(total: usize, q: &ListQuery) -> (usize, usize, usize) {
    let from = q.from.max(1).saturating_sub(1).min(total);
    (total, from, (from + q.limit.min(LIST_MAX)).min(total))
}

fn answer(
    folder: &str,
    deep: bool,
    sort: &str,
    down: bool,
    (total, from, to): (usize, usize, usize),
) -> Value {
    let mut v = json!({
        "folder": if folder.is_empty() { "All notes" } else { folder },
        "deep": deep, "sort": sort, "order": if down { "desc" } else { "asc" },
        "total": total, "from": if to > from { from + 1 } else { 0 }, "to": to,
    });
    if to < total && to > from {
        v["next"] = json!(to + 1);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn vault(name: &str) -> (PathBuf, MemoryStore) {
        let d = std::env::temp_dir().join(format!("memora-list-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        for (path, text, secs) in [
            ("Week 10.md", "---\ncreated: 2026-01-10\n---\nx", 4_000),
            (
                "Work/week 2.md",
                "---\ncreated: 2026-03-01\n---\nlonger text",
                3_000,
            ),
            (
                "Work/Deep/a.md",
                "---\ntitle: Zebra\ncreated: 2026-02-01\n---\n",
                5_000,
            ),
            ("Archive/b.md", "---\ncreated: 2025-12-01\n---\n", 1_000),
        ] {
            let p = d.join(path);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, text).unwrap();
            let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
            let f = fs::File::options().write(true).open(&p).unwrap();
            f.set_modified(at).unwrap();
        }
        fs::create_dir_all(d.join("Work/Empty")).unwrap();
        let s = MemoryStore::new(&d);
        (d, s)
    }

    fn q(sort: &str, order: &str) -> ListQuery {
        ListQuery {
            deep: true,
            sort: sort.into(),
            order: order.into(),
            from: 1,
            limit: 50,
            ..Default::default()
        }
    }

    fn paths(v: &Value, key: &str) -> Vec<String> {
        v[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n["path"].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn numbers_and_case_sort_the_way_people_read() {
        let mut v = vec!["Week 10", "b", "week 2", "A", "Week 02b", "Week"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["A", "b", "Week", "week 2", "Week 02b", "Week 10"]);
    }

    #[test]
    fn notes_come_in_the_order_asked_for() {
        let (d, s) = vault("order");
        let list =
            |sort: &str, order: &str| paths(&s.list_notes(&q(sort, order)).unwrap(), "notes");
        let newest = [
            "Work/Deep/a.md",
            "Week 10.md",
            "Work/week 2.md",
            "Archive/b.md",
        ];
        assert_eq!(list("", ""), newest);
        assert_eq!(
            list("updated", "asc"),
            newest.iter().rev().copied().collect::<Vec<_>>()
        );
        assert_eq!(
            list("created", ""),
            [
                "Work/week 2.md",
                "Work/Deep/a.md",
                "Week 10.md",
                "Archive/b.md"
            ]
        );
        assert_eq!(
            list("name", ""),
            [
                "Work/Deep/a.md",
                "Archive/b.md",
                "Work/week 2.md",
                "Week 10.md"
            ]
        );
        assert_eq!(list("title", "desc")[0], "Work/Deep/a.md");
        assert_eq!(list("folder", "")[0], "Week 10.md");
        assert!(s.list_notes(&q("colour", "")).is_err());
        assert!(s.list_notes(&q("name", "sideways")).is_err());
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn a_part_says_where_it_is_and_where_the_next_one_starts() {
        let (d, s) = vault("part");
        let v = s
            .list_notes(&ListQuery {
                from: 2,
                limit: 2,
                ..q("", "")
            })
            .unwrap();
        assert_eq!(
            (&v["total"], &v["from"], &v["to"], &v["next"]),
            (&json!(4), &json!(2), &json!(3), &json!(4))
        );
        let v = s
            .list_notes(&ListQuery {
                from: 9,
                ..q("", "")
            })
            .unwrap();
        assert_eq!((&v["from"], &v["to"]), (&json!(0), &json!(4)));
        assert!(v["notes"].as_array().unwrap().is_empty() && v.get("next").is_none());
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn a_folder_is_listed_with_or_without_what_is_below_it() {
        let (d, s) = vault("folder");
        let at = |folder: &str, deep: bool| ListQuery {
            folder: folder.into(),
            deep,
            ..q("", "")
        };
        let total = |x: &ListQuery| s.list_notes(x).unwrap()["total"].as_u64().unwrap();
        assert_eq!(total(&at("work/", true)), 2, "case does not matter");
        assert_eq!(total(&at("Work", false)), 1);
        assert_eq!(total(&at("Root", true)), 1, "Root is the top level alone");
        assert!(s.list_notes(&at("Nowhere", true)).is_err());

        let f = s
            .list_folders_in(&ListQuery {
                sort: "name".into(),
                ..at("", true)
            })
            .unwrap();
        assert_eq!(
            paths(&f, "folders"),
            ["Archive", "Work", "Work/Deep", "Work/Empty"]
        );
        let work = &f["folders"][1];
        assert_eq!(
            (&work["notes"], &work["here"], &work["folders"]),
            (&json!(2), &json!(1), &json!(2))
        );
        let f = s
            .list_folders_in(&ListQuery {
                sort: "notes".into(),
                ..at("", false)
            })
            .unwrap();
        assert_eq!(paths(&f, "folders"), ["Work", "Archive"]);
        assert_eq!(
            paths(&s.list_folders_in(&at("Work", false)).unwrap(), "folders"),
            ["Work/Deep", "Work/Empty"]
        );
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn an_order_is_kept_for_a_folder_and_the_ones_below_it() {
        let (d, s) = vault("kept");
        let of = |f: &str| s.folder_order(f).map(|(s, o)| format!("{s} {o}"));
        assert_eq!(of("Work"), None);
        assert!(s.set_folder_order_impl("Work", None, Some("desc")).is_err());
        s.set_folder_order_impl("Root", Some("title"), None)
            .unwrap();
        s.set_folder_order_impl("work", Some("created"), Some("asc"))
            .ok();
        s.set_folder_order_impl("Work", Some("created"), Some("asc"))
            .unwrap();
        s.set_folder_meta_impl("Work", Some("#112233"), None, None)
            .unwrap();
        assert_eq!(of("Archive").as_deref(), Some("title asc"));
        assert_eq!(of("Work/Deep").as_deref(), Some("created asc"));
        // A list of the folder comes in that order; one of the whole vault stays newest first.
        let list = |folder: &str| {
            let q = ListQuery {
                folder: folder.into(),
                ..q("", "")
            };
            s.list_notes(&q).unwrap()
        };
        assert_eq!(list("Work")["sort"], "created");
        assert_eq!(
            paths(&list("Work"), "notes"),
            ["Work/Deep/a.md", "Work/week 2.md"]
        );
        assert_eq!(list("")["sort"], "updated");
        // Only the direction, then back to what is above; the colour stays.
        s.set_folder_order_impl("Work", None, Some("desc")).unwrap();
        assert_eq!(of("Work").as_deref(), Some("created desc"));
        s.set_folder_order_impl("Work", Some(""), None).unwrap();
        assert_eq!(of("Work").as_deref(), Some("title asc"));
        let m = s.get_folder_meta_impl(Some("Work")).unwrap();
        assert_eq!(
            (&m["color"], &m["inherited"]["sort"]["from"]),
            (&json!("#112233"), &json!("Root"))
        );
        assert!(s.set_folder_order_impl("Work", Some("mood"), None).is_err());
        assert!(s
            .set_folder_order_impl("Nope", Some("title"), None)
            .is_err());
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn a_note_without_a_date_is_as_old_as_its_first_version() {
        let mut at = HashMap::new();
        let mut last = HashMap::new();
        follow(
            "@100 Scout 2\0\nA\0Old name.md\0A\0Gone.md\0@200 admin\0\nR087\0Old name.md\0Work/New.md\0D\0Gone.md\0@300 Claude\0\nA\0Gone.md\0M\0Work/New.md\0",
            &mut at,
            &mut last,
        );
        let was = |p: &str| at.get(p).map(|(t, who)| (*t, who.as_str()));
        assert_eq!(
            was("Work/New.md"),
            Some((100, "Scout 2")),
            "a rename keeps its age"
        );
        assert_eq!(last["Work/New.md"], "Claude");
        assert_eq!(was("Gone.md"), Some((300, "Claude")), "made again");
        assert!(!at.contains_key("Old name.md"));

        let (d, s) = vault("born");
        fs::write(d.join("Plain.md"), "no date").unwrap();
        if s.git(&["init", "-q"]).0 || s.git_cmd().args(["init", "-q"]).status().is_ok() {
            s.git_commit("first");
            assert!(s.born(&["Plain.md"]).contains_key("Plain.md"));
            fs::write(d.join("Second.md"), "x").unwrap();
            s.git_commit("second");
            assert!(s.born(&["Second.md"]).contains_key("Second.md"));
        }
        assert_eq!(date_secs("2026-01-02T03:04:05Z"), Some(1_767_323_045));
        assert!(date_secs("2026-01-02").is_some() && date_secs("soon").is_none());
        fs::remove_dir_all(&d).ok();
    }
}
