//! `schedule_log`: how Mnemo looks up what scheduled runs did, in a run (its own schedule only)
//! or in a chat with the owner (any of them).
//!
//! A run starts afresh, so earlier ones cost nothing until they are asked for, and then only
//! what is asked: a list with a line each, the runs that wrote some words, or one run a page
//! at a time. What tools answered back then is never repeated, only which steps were taken.

use super::*;
use memora_state::automation::{Automation, Run, Schedule};
use memora_state::cadence;

pub(crate) const LOG_TOOL: &str = "schedule_log";
/// Runs in one answer.
const PAGE: usize = 10;
/// Characters of a run's text in one answer.
const TEXT: usize = 6_000;
/// Characters of the line a run has in a list.
const LINE: usize = 160;
const STEPS: usize = 40;

pub(crate) fn def() -> ToolDef {
    ToolDef {
        name: LOG_TOOL.into(),
        description:
            "What scheduled runs of yours did before. No arguments: the schedules (in a scheduled run: \
the earlier runs of this one). With schedule: its newest runs, one line each. With words: only the runs that wrote \
all of them. With run: what that run wrote and the steps it took. Look at the list first and open the one run you \
need, never all of them."
                .into(),
        parameters: json!({
            "type": "object",
            "properties": {
                "schedule": {"type": "string", "description": "Id or name of a schedule (a scheduled run always means its own)"},
                "run": {"type": "integer", "description": "The number of one run, to read it"},
                "from": {"type": "integer", "description": "With run: go on from this character (an answer says when there is more)"},
                "words": {"type": "string", "description": "Only runs that wrote these words"},
                "before": {"type": "integer", "description": "Runs older than this number"}
            },
            "additionalProperties": false
        }),
    }
}

/// Whether there is anything to look up.
pub(crate) fn any(st: &AppState) -> bool {
    let has = |a: &Automation| a.schedules().map(|s| !s.is_empty());
    st.mcp.automation().and_then(has).unwrap_or(false)
}

/// Everything a run wrote, its closing words last.
fn wrote(msgs: &[Message]) -> Vec<&str> {
    msgs.iter()
        .filter(|m| m.role == "assistant")
        .map(|m| m.content.trim())
        .filter(|t| !t.is_empty())
        .collect()
}

/// The steps a run took, without what came back.
fn steps(msgs: &[Message]) -> Vec<String> {
    let result = |id: &str| -> Value {
        msgs.iter()
            .find(|m| m.tool_call_id.as_deref() == Some(id))
            .and_then(|m| serde_json::from_str(&m.content).ok())
            .unwrap_or(Value::Null)
    };
    let mut out: Vec<String> = Vec::new();
    let calls = msgs
        .iter()
        .filter_map(|m| m.tool_calls.as_ref()?.as_array());
    for c in calls.flatten() {
        let about = ["path", "query", "folder", "tag", "name", "title"]
            .iter()
            .find_map(|k| c["arguments"][*k].as_str().filter(|v| !v.is_empty()));
        let r = result(c["id"].as_str().unwrap_or(""));
        let end = if r["waiting"] == true {
            " (waited for the owner's approval)"
        } else if r.get("error").is_some() {
            " (did not work)"
        } else {
            ""
        };
        let name = c["name"].as_str().unwrap_or("");
        let line = format!("{name} {}", clip(about.unwrap_or(""), 80));
        let line = format!("{}{end}", line.trim_end());
        if out.last() != Some(&line) {
            out.push(line);
        }
    }
    out
}

/// The words around the first of `words` in `text`, when it has them all.
fn around(text: &str, words: &[String]) -> Option<String> {
    let low = text.to_lowercase();
    if words.is_empty() || !words.iter().all(|w| low.contains(w.as_str())) {
        return None;
    }
    let at = low[..low.find(words[0].as_str())?].chars().count();
    let from = at.saturating_sub(LINE / 2);
    let piece: String = text.chars().skip(from).take(LINE).collect();
    Some(piece.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn line(s: &Schedule, r: &Run, says: String) -> Value {
    let mut v = json!({"run": r.id, "at": cadence::local(r.at, &s.cadence.tz), "status": r.status, "wrote": says});
    if !r.error.is_empty() {
        v["error"] = json!(clip(&r.error, LINE));
    }
    v
}

/// Part of what a run wrote, from character `from` on.
fn read(s: &Schedule, r: &Run, msgs: &[Message], from: usize) -> Value {
    let text = wrote(msgs).join("\n\n");
    let all = text.chars().count();
    let mut v = line(s, r, text.chars().skip(from).take(TEXT).collect());
    if from == 0 {
        let took = steps(msgs);
        if took.len() > STEPS {
            v["more_steps"] = json!(took.len() - STEPS);
        }
        v["steps"] = json!(took.into_iter().take(STEPS).collect::<Vec<_>>());
    }
    if from + TEXT < all {
        v["more"] = json!(format!(
            "{all} characters in all; go on with from: {}",
            from + TEXT
        ));
    }
    v
}

pub(crate) fn run(st: &AppState, store: &Store, chat: &str, args: &Value) -> Result<Value, String> {
    let a = st.mcp.automation().map_err(|e| e.to_string())?;
    let all = a.schedules().map_err(|e| e.to_string())?;
    let own = schedules::Task::of(store, chat).map(|t| t.id);
    let messages = |r: &Run| store.messages(&r.session_id).unwrap_or_default();
    let last_words = |r: &Run| {
        let msgs = messages(r);
        let words = wrote(&msgs).last().copied().unwrap_or("");
        clip(
            &words.split_whitespace().collect::<Vec<_>>().join(" "),
            LINE,
        )
    };
    // A run knows its own past, not that of others.
    let runs_of = |s: &Schedule| -> Result<Vec<Run>, String> {
        let mut runs = a.runs(&s.id).map_err(|e| e.to_string())?;
        runs.retain(|r| r.session_id != chat);
        Ok(runs)
    };
    let one = args["run"].as_i64();
    let named = own.as_deref().or_else(|| args["schedule"].as_str());
    let Some(named) = named.map(str::trim).filter(|n| !n.is_empty()) else {
        if let Some(n) = one {
            for s in &all {
                if let Some(r) = runs_of(s)?.iter().find(|r| r.id == n) {
                    let from = args["from"].as_u64().unwrap_or(0) as usize;
                    return Ok(read(s, r, &messages(r), from));
                }
            }
            return Err(format!("no run {n}; the list has their numbers"));
        }
        let rows = all
            .iter()
            .map(|s| {
                let last = runs_of(s)?.first().map(|r| line(s, r, last_words(r)));
                Ok(json!({"schedule": s.id, "name": s.name, "on": s.enabled, "last": last}))
            })
            .collect::<Result<Vec<_>, String>>()?;
        return Ok(json!({ "schedules": rows }));
    };
    let s = all
        .iter()
        .find(|s| s.id == named)
        .or_else(|| {
            let low = named.to_lowercase();
            all.iter().find(|s| s.name.to_lowercase() == low)
        })
        .ok_or("no such schedule; call it without arguments for the list")?;
    let mut runs = runs_of(s)?;
    if let Some(n) = one {
        let r = runs
            .iter()
            .find(|r| r.id == n)
            .ok_or_else(|| format!("no run {n}; the list has their numbers"))?;
        let from = args["from"].as_u64().unwrap_or(0) as usize;
        return Ok(read(s, r, &messages(r), from));
    }
    if let Some(b) = args["before"].as_i64() {
        runs.retain(|r| r.id < b);
    }
    let words: Vec<String> = args["words"]
        .as_str()
        .unwrap_or("")
        .to_lowercase()
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let mut rows = Vec::new();
    let mut older = false;
    for r in &runs {
        let says = if words.is_empty() {
            None
        } else {
            match around(&wrote(&messages(r)).join("\n\n"), &words) {
                Some(t) => Some(t),
                None => continue,
            }
        };
        if rows.len() == PAGE {
            older = true;
            break;
        }
        rows.push(line(s, r, says.unwrap_or_else(|| last_words(r))));
    }
    Ok(json!({"schedule": s.id, "name": s.name, "runs": rows, "older": older}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msgs() -> Vec<Message> {
        let store = Store::open_memory().unwrap();
        store
            .create_session("c1", "Recap", "global", "p/m", 1)
            .unwrap();
        let add = |role: &str, content: &str, calls: Option<Value>, of: Option<&str>| {
            store
                .append(
                    "c1",
                    &NewMessage {
                        role: role.into(),
                        content: content.into(),
                        tool_calls: calls,
                        tool_call_id: of.map(str::to_string),
                        ..Default::default()
                    },
                    2,
                )
                .unwrap();
        };
        add("user", "Sum up the week", None, None);
        let calls = json!([{"id": "t1", "name": "read_memory", "arguments": {"path": "Work/Plan.md"}},
            {"id": "t2", "name": "patch_memory", "arguments": {"path": "Work/Plan.md"}}]);
        add("assistant", "Looking.", Some(calls), None);
        add("tool", "{\"content\": \"a secret line\"}", None, Some("t1"));
        add("tool", "{\"waiting\": true, \"id\": 4}", None, Some("t2"));
        add(
            "assistant",
            &format!("Budget is late. {}", "é".repeat(7_000)),
            None,
            None,
        );
        store.messages("c1").unwrap()
    }

    fn pair() -> (Schedule, Run) {
        let s = Schedule {
            id: "s1".into(),
            name: "Recap".into(),
            prompt: String::new(),
            model: String::new(),
            access: "read".into(),
            cadence: serde_json::from_value(
                json!({"every": "day", "days": [], "at": 420, "tz": "UTC"}),
            )
            .unwrap(),
            max_tokens: 0,
            enabled: true,
            failures: 0,
            note: String::new(),
            next_run: None,
            created_at: 0,
            updated_at: 0,
        };
        let r = Run {
            id: 7,
            schedule_id: "s1".into(),
            session_id: "c1".into(),
            at: 60,
            ended_at: Some(90),
            status: "done".into(),
            error: String::new(),
            tokens: 10,
        };
        (s, r)
    }

    #[test]
    fn a_run_is_read_in_pages_without_what_its_tools_answered() {
        let (msgs, (s, r)) = (msgs(), pair());
        let first = read(&s, &r, &msgs, 0);
        assert_eq!(first["wrote"].as_str().unwrap().chars().count(), TEXT);
        assert_eq!(first["steps"][0], "read_memory Work/Plan.md");
        assert!(first["steps"][1].as_str().unwrap().contains("approval"));
        assert!(first["more"].as_str().unwrap().contains("from: 6000"));
        assert!(!first.to_string().contains("secret"));
        let rest = read(&s, &r, &msgs, TEXT);
        assert!(rest.get("more").is_none() && rest.get("steps").is_none());
    }

    #[test]
    fn words_are_found_with_what_is_around_them() {
        let words = |w: &str| w.split(' ').map(str::to_string).collect::<Vec<_>>();
        let text = "İstanbul: the budget is late again, ask Ana.";
        assert!(around(text, &words("budget ana")).unwrap().contains("late"));
        assert!(around(text, &words("budget moon")).is_none());
        assert!(around(text, &[]).is_none());
    }
}
