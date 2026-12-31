//! `ai_activity` realtime events for MCP tool calls: a `start` and an `end` event sharing
//! one `call_id`, with `actor`, `action`, `label` and up to [`MAX_PATHS`] note `paths`;
//! `end` adds `ok` and `ms`. Read-only tools publish both after running; mutating tools
//! publish `start` first. `end` events are realtime only (not persisted).

use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use crate::Caller;

/// Most paths carried by one event.
pub const MAX_PATHS: usize = 20;
/// Longest path carried (bytes); longer strings are dropped, not truncated.
pub const MAX_PATH_LEN: usize = 512;
/// Longest `label` (chars).
pub const MAX_LABEL: usize = 160;
/// Longest `error` on a failed `end` event (chars).
pub const MAX_ERROR: usize = 200;

/// Tools that do not change the vault or server state: their `start` event is
/// published after the call so it can carry the result paths.
const READ_ONLY: &[&str] = &[
    "get_stats",
    "list_memory",
    "read_memory",
    "search_memory",
    "get_graph",
    "get_neighbors",
    "broken_links",
    "get_tags",
    "search_by_tag",
    "list_folders",
    "get_subgraph",
    "find_path",
    "get_hubs",
    "get_isolated",
    "link_stats",
    "query_memory",
    "find_similar",
    "suggest_links",
    "list_tags",
    "get_history",
    "get_note_at",
    "diff",
    "list_trash",
    "get_locks",
    "get_assignments",
    "get_events",
    "presence",
    "get_logs",
    "search_logs",
    "digest",
    "healthcheck",
    "folder_stats",
    "stale_detection",
    "get_folder_meta",
    "list_actors",
    "list_agents",
    "check_inbox",
    "get_reply",
    "get_todos",
    "list_images",
    "follow_ups",
    "validate_memory",
    "list_pins",
    "list_outside",
    "kanban_list_boards",
    "kanban_due",
    "kanban_get_board",
    "admin_list_tools",
    "privacy_list",
    crate::review::ASK,
    crate::review::LIST,
    crate::review::WITHDRAW,
];

/// Whole-vault overviews: their results list notes the call did not really "touch",
/// so no result paths are taken from them.
const NO_RESULT_PATHS: &[&str] = &[
    "get_stats",
    "list_trash",
    "list_memory",
    "get_graph",
    "broken_links",
    "list_folders",
    "get_hubs",
    "get_isolated",
    "link_stats",
    "list_tags",
    "get_locks",
    "get_assignments",
    "get_events",
    "presence",
    "get_logs",
    "search_logs",
    "digest",
    "healthcheck",
    "folder_stats",
    "stale_detection",
    "list_actors",
    "follow_ups",
    "export_memory",
    "list_pins",
    "list_outside",
    "kanban_list_boards",
    "kanban_due",
    "admin_list_tools",
    "admin_set_tool",
];

/// Whether `tool` only reads.
pub fn is_read_only(tool: &str) -> bool {
    READ_ONLY.contains(&tool)
}

/// A new id shared by the `start` and `end` events of one call.
pub fn new_call_id() -> String {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    static BOOT: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let boot = *BOOT.get_or_init(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_micros() as u64)
            .unwrap_or(0)
    });
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    format!("c{:x}-{n:x}", boot & 0xffff_ffff_ffff)
}

/// Collects distinct paths up to [`MAX_PATHS`].
#[derive(Debug, Default, Clone)]
pub struct Paths(Vec<String>);

impl Paths {
    pub fn push(&mut self, p: &str) {
        let p = memora_core::vault::norm_note_path(p);
        if p.is_empty() || p.len() > MAX_PATH_LEN || self.full() {
            return;
        }
        if !self.0.contains(&p) {
            self.0.push(p);
        }
    }

    fn full(&self) -> bool {
        self.0.len() >= MAX_PATHS
    }

    pub fn as_slice(&self) -> &[String] {
        &self.0
    }
}

/// Note paths named by the tool arguments.
pub fn arg_paths(tool: &str, args: &Value) -> Paths {
    let mut out = Paths::default();
    let str_of = |k: &str| args.get(k).and_then(|v| v.as_str());
    let mut keys: Vec<&str> = vec!["path", "from", "to", "old_path", "new_path"];
    match tool {
        "find_path" => keys.extend(["source", "target"]),
        "merge_memory" => keys.push("into"),
        "kanban_embed" => keys.extend(["note", "board"]),
        // `to` is a new name or a folder there, not a note.
        "kanban_board" => keys.retain(|k| *k != "to"),
        _ => {}
    }
    for k in keys {
        if let Some(p) = str_of(k) {
            out.push(p);
        }
    }
    if let Some(arr) = args.get("paths").and_then(|v| v.as_array()) {
        for p in arr.iter().filter_map(|v| v.as_str()) {
            out.push(p);
        }
    }
    out
}

/// Folders named by the tool arguments (`folder`, `into`, `batch_create` folders), carried
/// on the stored `start` event so the privacy filter can hide labels inside them.
pub fn arg_folders(args: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |v: Option<&Value>| {
        if let Some(f) = v.and_then(|v| v.as_str()).map(str::trim) {
            if !f.is_empty() && f.len() <= MAX_PATH_LEN && !out.iter().any(|x| x == f) {
                out.push(f.to_string());
            }
        }
    };
    add(args.get("folder"));
    add(args.get("into"));
    if let Some(items) = args.get("notes").and_then(|v| v.as_array()) {
        for it in items.iter().take(MAX_PATHS) {
            add(it.get("folder"));
        }
    }
    out
}

/// Add note paths found in a tool result (bounded walk, stops once full).
pub fn add_result_paths(tool: &str, result: &Value, out: &mut Paths) {
    if NO_RESULT_PATHS.contains(&tool) {
        return;
    }
    walk(result, 0, out);
}

fn walk(v: &Value, depth: usize, out: &mut Paths) {
    if out.full() || depth > 3 {
        return;
    }
    match v {
        Value::Object(m) => {
            for k in ["path", "to", "new_path"] {
                if let Some(p) = m.get(k).and_then(|x| x.as_str()) {
                    out.push(p);
                }
            }
            if let Some(arr) = m.get("paths").and_then(|x| x.as_array()) {
                for p in arr.iter().filter_map(|x| x.as_str()) {
                    out.push(p);
                }
            }
            for (k, child) in m {
                // `content`, `frontmatter` etc. are note bodies, not references.
                if matches!(k.as_str(), "content" | "frontmatter" | "body" | "text") {
                    continue;
                }
                if child.is_object() || child.is_array() {
                    walk(child, depth + 1, out);
                }
                if out.full() {
                    return;
                }
            }
        }
        Value::Array(a) => {
            for child in a.iter().take(200) {
                if child.is_object() || child.is_array() {
                    walk(child, depth + 1, out);
                }
                if out.full() {
                    return;
                }
            }
        }
        _ => {}
    }
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
        t.push('…');
        t
    }
}

/// The fields shared by both phases.
fn base(caller: &Caller, call_id: &str, tool: &str, label: &str, paths: &[String]) -> Value {
    let mut v = json!({
        "type": "ai_activity",
        "call_id": call_id,
        "actor": caller.actor(),
        "actor_kind": caller.actor_kind(),
        "actor_id": caller.id,
        "action": tool,
        "label": clip(label, MAX_LABEL),
        "paths": paths,
    });
    if let Some(w) = &caller.on_behalf {
        v["for"] = json!(w);
    }
    v
}

/// The `start` event.
pub fn start_event(
    caller: &Caller,
    call_id: &str,
    tool: &str,
    label: &str,
    paths: &[String],
) -> Value {
    let mut v = base(caller, call_id, tool, label, paths);
    v["phase"] = json!("start");
    v
}

/// The `end` event. `error` is the failure message (clipped), if any.
pub fn end_event(
    caller: &Caller,
    call_id: &str,
    tool: &str,
    label: &str,
    paths: &[String],
    ms: u64,
    error: Option<&str>,
) -> Value {
    let mut v = base(caller, call_id, tool, label, paths);
    v["phase"] = json!("end");
    v["ok"] = json!(error.is_none());
    v["ms"] = json!(ms);
    if let Some(e) = error {
        v["error"] = json!(clip(e, MAX_ERROR));
    }
    v
}

/// Run `f` as tool call `tool` by `caller`, publishing its `start` and `end` events.
pub fn traced(
    caller: &Caller,
    tool: &str,
    args: &Value,
    label: &str,
    f: impl FnOnce() -> anyhow::Result<Value>,
) -> anyhow::Result<Value> {
    let hub = memora_core::events::hub();
    let call_id = new_call_id();
    let mut paths = arg_paths(tool, args);
    let read_only = is_read_only(tool);
    let folders = arg_folders(args);
    let with_folders = |mut v: Value| {
        if !folders.is_empty() {
            v["folders"] = json!(folders);
        }
        // Who put a folder in which order.
        if tool == "set_folder_meta" {
            for k in ["sort", "order"] {
                if let Some(x) = args[k].as_str() {
                    v[k] = json!(clip(x, 20));
                }
            }
        }
        v
    };
    if !read_only {
        hub.publish(with_folders(start_event(
            caller,
            &call_id,
            tool,
            label,
            paths.as_slice(),
        )));
    }
    let t0 = Instant::now();
    let res = f();
    let ms = t0.elapsed().as_millis() as u64;
    if let Ok(v) = &res {
        add_result_paths(tool, v, &mut paths);
    }
    let err = res.as_ref().err().map(|e| e.to_string());
    if read_only {
        // Published after the call, so the stored start row already says how it went.
        let mut v = with_folders(start_event(caller, &call_id, tool, label, paths.as_slice()));
        v["ok"] = json!(err.is_none());
        v["ms"] = json!(ms);
        if let Some(n) = res.as_ref().ok().and_then(result_count) {
            v["count"] = json!(n);
        }
        hub.publish(v);
    }
    hub.publish(end_event(
        caller,
        &call_id,
        tool,
        label,
        paths.as_slice(),
        ms,
        err.as_deref(),
    ));
    res
}

/// How many results a read-only call returned (search hits, listed notes), when its
/// result is a list or holds one.
fn result_count(v: &Value) -> Option<usize> {
    if let Some(a) = v.as_array() {
        return Some(a.len());
    }
    for k in ["results", "hits", "items", "notes", "matches"] {
        if let Some(a) = v.get(k).and_then(|x| x.as_array()) {
            return Some(a.len());
        }
    }
    None
}

/// Publish a refused `tools/call` as a failed call marked `refused`, so Activity shows
/// the attempt.
pub fn refused(caller: &Caller, tool: &str, args: &Value, label: &str, msg: &str) {
    let hub = memora_core::events::hub();
    let call_id = new_call_id();
    let paths = arg_paths(tool, args);
    let folders = arg_folders(args);
    let mut start = start_event(caller, &call_id, tool, label, paths.as_slice());
    start["ok"] = json!(false);
    start["ms"] = json!(0);
    start["error"] = json!(clip(msg, MAX_ERROR));
    let mut end = end_event(
        caller,
        &call_id,
        tool,
        label,
        paths.as_slice(),
        0,
        Some(msg),
    );
    for v in [&mut start, &mut end] {
        v["refused"] = json!(true);
        if !folders.is_empty() {
            v["folders"] = json!(folders);
        }
    }
    hub.publish(start);
    hub.publish(end);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `create_memory` logs the title as its label; the folder rides along so
    /// an agent that may not see the folder never reads the title in the logs.
    #[test]
    fn folders_ride_along_so_hidden_titles_stay_hidden() {
        assert_eq!(
            arg_folders(&json!({"title": "t", "folder": "Private/Deals"})),
            ["Private/Deals"]
        );
        assert_eq!(
            arg_folders(
                &json!({"notes": [{"folder": "A"}, {"folder": "B"}, {"folder": "A"}], "into": "C"})
            ),
            ["C", "A", "B"]
        );
        assert!(arg_folders(&json!({"folder": "  "})).is_empty());

        struct HidePrivate;
        impl memora_core::privacy::PathView for HidePrivate {
            fn visible(&self, rel: &str) -> bool {
                !rel.to_lowercase().starts_with("private")
            }
            fn mentions_hidden(&self, text: &str) -> bool {
                text.to_lowercase().contains("private")
            }
        }
        let store = std::sync::Mutex::new(memora_core::MemoryStore::new(std::env::temp_dir()));
        let view = memora_core::privacy::lock_as(&store, Some(std::sync::Arc::new(HidePrivate)));
        let caller = Caller::full("k_x");
        let mut ev = start_event(&caller, "c1", "create_memory", "Merger plan", &[]);
        assert!(view.value_visible(&ev));
        ev["folders"] = json!(arg_folders(&json!({"folder": "Private"})));
        assert!(!view.value_visible(&ev));
    }

    #[test]
    fn arg_paths_cover_path_fields() {
        let p = arg_paths(
            "merge_memory",
            &json!({"paths": ["A/x.md", "B/y.md", "A/x.md"], "into": "C/z.md"}),
        );
        assert_eq!(p.as_slice(), ["C/z.md", "A/x.md", "B/y.md"]);
        let p = arg_paths("find_path", &json!({"source": "a.md", "target": "b.md"}));
        assert_eq!(p.as_slice(), ["a.md", "b.md"]);
        // `into` of other tools is a folder, not a note.
        assert!(arg_paths("restore_trash", &json!({"into": "Root"}))
            .as_slice()
            .is_empty());
        let many: Vec<String> = (0..50).map(|i| format!("n{i}.md")).collect();
        assert_eq!(
            arg_paths("bulk_delete", &json!({ "paths": many }))
                .as_slice()
                .len(),
            MAX_PATHS
        );
        let long = "x".repeat(MAX_PATH_LEN + 1);
        assert!(arg_paths("read_memory", &json!({ "path": long }))
            .as_slice()
            .is_empty());
    }

    #[test]
    fn result_paths_are_bounded_and_skip_bodies() {
        let mut p = Paths::default();
        let hits: Vec<Value> = (0..40)
            .map(|i| json!({"path": format!("h{i}.md"), "content": {"path": "no.md"}}))
            .collect();
        add_result_paths("search_memory", &json!(hits), &mut p);
        assert_eq!(p.as_slice().len(), MAX_PATHS);
        assert!(!p.as_slice().iter().any(|x| x == "no.md"));
        let mut p = Paths::default();
        add_result_paths(
            "move_memory",
            &json!({"ok": true, "from": "a.md", "to": "B/a.md"}),
            &mut p,
        );
        assert_eq!(p.as_slice(), ["B/a.md"]);
        let mut p = Paths::default();
        add_result_paths("get_graph", &json!({"nodes": [{"path": "a.md"}]}), &mut p);
        assert!(p.as_slice().is_empty());
    }

    #[test]
    fn event_shapes() {
        let c = Caller::key("k_1", memora_gateway::KeyPermissions::default(), None).named("bot");
        let s = start_event(&c, "c1", "read_memory", "x.md", &["x.md".into()]);
        assert_eq!(
            s,
            json!({"type":"ai_activity","phase":"start","call_id":"c1","actor":"bot",
                   "actor_kind":"agent","actor_id":"k_1","action":"read_memory",
                   "label":"x.md","paths":["x.md"]})
        );
        let e = end_event(&c, "c1", "read_memory", "x.md", &[], 7, Some("boom"));
        assert_eq!(e["phase"], "end");
        assert_eq!(e["ok"], false);
        assert_eq!(e["ms"], 7);
        assert_eq!(e["error"], "boom");
        let u = start_event(&Caller::full("owner"), "c2", "get_stats", "", &[]);
        assert_eq!(
            (u["actor"].as_str(), u["actor_kind"].as_str()),
            (Some("owner"), Some("user"))
        );
        // Label is clipped.
        let l = start_event(&c, "c3", "search_memory", &"q".repeat(1000), &[]);
        assert_eq!(l["label"].as_str().unwrap().chars().count(), MAX_LABEL);
    }

    #[test]
    fn result_counts() {
        assert_eq!(result_count(&json!([1, 2, 3])), Some(3));
        assert_eq!(result_count(&json!({"results": [1], "total": 9})), Some(1));
        assert_eq!(result_count(&json!({"path": "a.md"})), None);
    }

    #[test]
    fn call_ids_are_unique() {
        let a = new_call_id();
        let b = new_call_id();
        assert_ne!(a, b);
    }
}
