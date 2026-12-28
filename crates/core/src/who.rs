//! Who did what: the activity of one agent, and the notes it made or last changed. A name is
//! taken as people write it (`scout 2` for `Scout2`), and one nobody has comes back with the
//! names there are.

use crate::vault::{err, in_folder, now_secs, MResult};
use crate::MemoryStore;
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashMap};

/// What `LogQuery::what` takes.
pub const LOG_KINDS: [&str; 6] = ["all", "changes", "created", "updated", "deleted", "moved"];

/// Most names an error lists.
const NAMES: usize = 25;

/// Which part of the activity log to give.
#[derive(Debug, Clone, Default)]
pub struct LogQuery {
    /// One of [`MemoryStore::LOG_RANGES`].
    pub range: String,
    /// Words every entry has to have.
    pub q: String,
    /// Agents by the names in the log (see [`MemoryStore::agents_named`]); none = everyone.
    pub who: Vec<String>,
    /// One of [`LOG_KINDS`]; empty = all.
    pub what: String,
    /// Only this folder, sub folders included.
    pub folder: String,
    /// Oldest first.
    pub oldest: bool,
    /// The first entry to give, counted from 1.
    pub from: usize,
    pub limit: usize,
}

/// A name without what people leave out or write differently.
fn bare(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn text<'a>(e: &'a Value, key: &str) -> &'a str {
    e[key].as_str().unwrap_or("")
}

fn at(e: &Value) -> f64 {
    e["_ts"].as_f64().unwrap_or(0.0)
}

/// The notes and folders an entry is about.
fn places(e: &Value) -> impl Iterator<Item = &str> {
    [&e["node"]["path"], &e["path"], &e["folder"]]
        .into_iter()
        .chain(e["paths"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .filter(|p| !p.is_empty())
}

fn is_kind(e: &Value, what: &str) -> bool {
    let ty = text(e, "type");
    match what {
        "changes" => ty != "ai_activity",
        "created" => ty == "node_created",
        "updated" => ty == "node_updated",
        "deleted" => ty == "node_deleted",
        "moved" => ty == "node_renamed",
        _ => true,
    }
}

/// An entry without what only the app needs: when, who, what and where.
fn brief(e: Value) -> Value {
    let time = chrono::DateTime::from_timestamp(at(&e) as i64, 0).map(|d| {
        d.with_timezone(&chrono::Local)
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
    });
    let mut out = Map::new();
    out.insert("time".into(), json!(time));
    if let Some(path) = e["node"]["path"].as_str() {
        out.insert("path".into(), json!(path));
    }
    let Value::Object(all) = e else {
        return Value::Object(out);
    };
    const APP: [&str; 10] = [
        "_ts",
        "actor_id",
        "actor_kind",
        "call_id",
        "phase",
        "count",
        "ms",
        "for",
        "node",
        "time",
    ];
    for (k, v) in all {
        let empty = v.is_null() || v == "" || v == json!([]) || (k == "ok" && v == true);
        if !empty && !APP.contains(&k.as_str()) {
            out.entry(k).or_insert(v);
        }
    }
    Value::Object(out)
}

impl MemoryStore {
    /// Every entry of the log this store may see, oldest first.
    fn whole_log(&self) -> Vec<Value> {
        std::fs::read_to_string(self.events_path())
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter(|e| self.value_visible(e))
            .collect()
    }

    /// The names in the log and the history that `name` stands for: the same one, whatever its
    /// case and signs or its display name, else those that contain it.
    pub fn agents_named(&self, name: &str) -> MResult<Vec<String>> {
        let want = bare(name);
        if want.is_empty() {
            return err("give the name of an agent");
        }
        let aliases = self.get_actor_aliases();
        let mut known: BTreeSet<String> = aliases.keys().cloned().collect();
        known.extend(
            self.whole_log()
                .iter()
                .map(|e| text(e, "actor").to_string()),
        );
        known.extend(self.authors());
        known.remove("");
        let names = |a: &str| {
            let alias = aliases.get(a).and_then(Value::as_str).unwrap_or("");
            [bare(a), bare(alias)]
        };
        let pick = |fits: &dyn Fn(&str) -> bool| -> Vec<String> {
            known
                .iter()
                .filter(|a| names(a).iter().any(|n| fits(n)))
                .cloned()
                .collect()
        };
        let same = pick(&|n| n == want);
        if !same.is_empty() {
            return Ok(same);
        }
        let near = pick(&|n| n.contains(&want));
        if !near.is_empty() {
            return Ok(near);
        }
        let list: Vec<&str> = known.iter().take(NAMES).map(String::as_str).collect();
        err(format!(
            "no agent is called {name:?}. Known: {}",
            list.join(", ")
        ))
    }

    /// The activity log in the order asked for, a part at a time:
    /// `{range, order, total, from, to, next, count, events}`, newest first unless asked.
    pub fn activity(&self, q: &LogQuery) -> MResult<Value> {
        let what = q.what.trim().to_lowercase();
        if !what.is_empty() && !LOG_KINDS.contains(&what.as_str()) {
            return err(format!(
                "unknown what {:?}: use {}",
                q.what,
                LOG_KINDS.join(", ")
            ));
        }
        let (range, since, until) = Self::log_window(&q.range);
        let words = q.q.trim().to_lowercase();
        let folder = q.folder.trim().trim_matches('/');
        let mut found: Vec<Value> = self
            .whole_log()
            .into_iter()
            .filter(|e| {
                since.is_none_or(|s| at(e) >= s)
                    && until.is_none_or(|u| at(e) < u)
                    && (q.who.is_empty() || q.who.iter().any(|w| w == text(e, "actor")))
                    && is_kind(e, &what)
                    && (folder.is_empty() || places(e).any(|p| in_folder(p, folder)))
                    && Self::log_says(e, &words)
            })
            .collect();
        found.sort_by(|a, b| {
            let by = at(a).total_cmp(&at(b));
            if q.oldest {
                by
            } else {
                by.reverse()
            }
        });
        let total = found.len();
        let from = q.from.max(1).saturating_sub(1).min(total);
        let to = (from + q.limit).min(total);
        let events: Vec<Value> = found.drain(from..to).map(brief).collect();
        let mut v = json!({
            "range": range, "order": if q.oldest { "asc" } else { "desc" }, "total": total,
            "from": if to > from { from + 1 } else { 0 }, "to": to,
            "count": events.len(), "events": events,
        });
        if to < total && to > from {
            v["next"] = json!(to + 1);
        }
        Ok(v)
    }

    /// Who has been here, the latest first: `[{name, alias, last, seconds_ago, did}]`.
    pub fn agents_seen(&self) -> Vec<Value> {
        let aliases = self.get_actor_aliases();
        let mut last: HashMap<String, Value> = HashMap::new();
        for e in self.whole_log() {
            let name = text(&e, "actor");
            if !name.is_empty() && last.get(name).is_none_or(|l| at(&e) >= at(l)) {
                last.insert(name.to_string(), e);
            }
        }
        let mut all: Vec<(String, Value)> = last.into_iter().collect();
        all.sort_by(|a, b| at(&b.1).total_cmp(&at(&a.1)).then_with(|| a.0.cmp(&b.0)));
        let now = now_secs();
        all.into_iter()
            .map(|(name, e)| {
                let mut v = json!({"name": name, "seconds_ago": (now - at(&e)).max(0.0).round() as i64,
                    "did": e["action"].as_str().unwrap_or(text(&e, "type"))});
                if let Some(a) = aliases.get(&name).filter(|a| a.as_str() != Some(&name)) {
                    v["alias"] = a.clone();
                }
                v["last"] = brief(e)["time"].clone();
                v
            })
            .collect()
    }

    /// Who made each note and who changed it last, from the log: for a vault without a history.
    pub(crate) fn authors_logged(&self) -> (HashMap<String, String>, HashMap<String, String>) {
        let (mut made, mut changed) = (HashMap::new(), HashMap::new());
        for e in self.whole_log() {
            let (Some(path), who) = (e["node"]["path"].as_str(), text(&e, "actor")) else {
                continue;
            };
            match text(&e, "type") {
                "node_created" => {
                    made.insert(path.to_string(), who.to_string());
                }
                "node_updated" => {}
                "node_renamed" => {
                    if let Some(by) = made.remove(text(&e, "old_path")) {
                        made.insert(path.to_string(), by);
                    }
                }
                _ => continue,
            }
            changed.insert(path.to_string(), who.to_string());
        }
        (made, changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::listing::ListQuery;

    fn vault(name: &str) -> (std::path::PathBuf, MemoryStore) {
        let d = std::env::temp_dir().join(format!("memora-who-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("Work")).unwrap();
        for p in ["Work/A.md", "Work/B.md", "C.md"] {
            std::fs::write(d.join(p), "x").unwrap();
        }
        let day = now_secs() - 40.0 * 86_400.0;
        let ev = |n: f64, ty: &str, who: &str, path: &str| {
            json!({"_ts": day + n, "type": ty, "actor": who, "call_id": "c", "node": {"path": path, "links": []}}).to_string()
        };
        let log = [
            ev(1.0, "node_created", "Scout2", "Work/Old.md"),
            json!({"_ts": day + 2.0, "type": "node_renamed", "actor": "admin", "old_path": "Work/Old.md", "node": {"path": "Work/A.md"}}).to_string(),
            ev(3.0, "node_created", "Scout2", "Work/B.md"),
            ev(4.0, "node_updated", "Claude Desktop", "Work/B.md"),
            ev(5.0, "node_created", "Claude Desktop", "C.md"),
            json!({"_ts": day + 6.0, "type": "ai_activity", "action": "read_memory", "actor": "Scout2", "paths": ["C.md"], "label": "", "ok": true}).to_string(),
        ];
        std::fs::write(d.join(".events.jsonl"), log.join("\n")).unwrap();
        std::fs::write(d.join(".actors.json"), r#"{"Scout2": "Night shift"}"#).unwrap();
        let s = MemoryStore::new(&d);
        (d, s)
    }

    #[test]
    fn an_agent_is_found_by_the_name_people_write() {
        let (d, s) = vault("name");
        for n in ["scout 2", "SCOUT2", "night-shift", "scou"] {
            assert_eq!(s.agents_named(n).unwrap(), ["Scout2"], "{n}");
        }
        assert_eq!(s.agents_named("claude").unwrap(), ["Claude Desktop"]);
        let e = s.agents_named("bob").unwrap_err().0;
        assert!(e.contains("Claude Desktop, Scout2"), "{e}");
        let seen = s.agents_seen();
        assert_eq!(
            (&seen[0]["name"], &seen[0]["did"]),
            (&json!("Scout2"), &json!("read_memory"))
        );
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn what_an_agent_did_in_any_order_and_in_parts() {
        let (d, s) = vault("did");
        let q = |what: &str, oldest: bool, limit: usize| LogQuery {
            range: "all".into(),
            who: vec!["Scout2".into()],
            what: what.into(),
            oldest,
            limit,
            ..Default::default()
        };
        let v = s.activity(&q("", false, 1)).unwrap();
        assert_eq!((&v["total"], &v["next"]), (&json!(3), &json!(2)));
        let first = &v["events"][0];
        assert_eq!(first["action"], "read_memory");
        assert!(first["time"].is_string() && first["call_id"].is_null());
        let v = s.activity(&q("created", true, 9)).unwrap();
        assert_eq!(v["events"][0]["path"], "Work/Old.md");
        assert_eq!(v["events"][1]["path"], "Work/B.md");
        let mut top = q("changes", false, 9);
        (top.who, top.folder) = (Vec::new(), "Work".into());
        assert_eq!(s.activity(&top).unwrap()["total"], 4);
        assert!(s.activity(&q("eaten", false, 1)).is_err());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn notes_by_who_made_or_last_changed_them() {
        let (d, s) = vault("notes");
        let list = |made: &str, changed: &str| {
            let v = s
                .list_notes(&ListQuery {
                    deep: true,
                    sort: "name".into(),
                    from: 1,
                    limit: 9,
                    created_by: made.into(),
                    updated_by: changed.into(),
                    ..Default::default()
                })
                .unwrap();
            let names: Vec<String> = v["notes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|n| n["name"].as_str().unwrap().to_string())
                .collect();
            names.join(" ")
        };
        assert_eq!(list("scout 2", ""), "A B");
        assert_eq!(list("", "claude"), "B C");
        assert_eq!(list("scout 2", "claude"), "B");
        let _ = std::fs::remove_dir_all(d);
    }
}
