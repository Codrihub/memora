//! Web addresses of notes and folders, added to tool answers as `url` so an agent can
//! hand the owner a link that opens the note or folder in the web app.
//!
//! A note opens at `/node/<path>` (the vault-relative path, `.md` included) and a folder
//! at `/nodes/<Folder>/<Sub>`, every segment encoded like JavaScript's
//! `encodeURIComponent`, the same addresses the web app's router builds. With a known
//! public base URL the address is absolute (`https://host/node/...`), else it is the
//! path alone.

use serde_json::Value;

/// Encode one path segment like `encodeURIComponent`: everything but `A-Z a-z 0-9
/// - _ . ! ~ * ' ( )` becomes `%XX` of its UTF-8 bytes.
pub fn encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            )
        {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `base` when it is a plain `http(s)://host[:port]` origin (optionally with a path
/// prefix), without its trailing `/`; anything else is dropped.
pub fn clean_base(base: &str) -> Option<String> {
    let b = base.trim().trim_end_matches('/');
    let rest = b
        .strip_prefix("https://")
        .or_else(|| b.strip_prefix("http://"))?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host_ok = !host.is_empty()
        && host.len() <= 255
        && host
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b':' | b'[' | b']'));
    let path_ok = path.len() <= 200
        && path
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'/' | b'-' | b'_' | b'.' | b'~'));
    (host_ok && path_ok).then(|| b.to_string())
}

/// `MEMORA_BASE_URL` (read once) when it is a plain origin: the base for callers that
/// reach the server without a request of their own (Mnemo, local use).
pub fn configured_base() -> Option<&'static str> {
    static BASE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    BASE.get_or_init(|| {
        std::env::var("MEMORA_BASE_URL")
            .ok()
            .and_then(|v| clean_base(&v))
    })
    .as_deref()
}

fn join(base: Option<&str>, path: String) -> String {
    match base {
        Some(b) => format!("{b}{path}"),
        None => path,
    }
}

fn segments(path: &str) -> String {
    path.split('/')
        .filter(|s| !s.is_empty())
        .map(encode_component)
        .collect::<Vec<_>>()
        .join("/")
}

/// The web address of the note at vault-relative `path`.
pub fn note_url(base: Option<&str>, path: &str) -> String {
    join(base, format!("/node/{}", segments(path)))
}

/// The web address of `folder` (vault-relative; `""` or `Root` is the top level).
pub fn folder_url(base: Option<&str>, folder: &str) -> String {
    let f = folder.trim().trim_matches('/');
    if f.is_empty() || f == "Root" {
        return join(base, "/nodes".to_string());
    }
    join(base, format!("/nodes/{}", segments(f)))
}

/// Tools whose answers get no `url`: the note is gone, sits in the Trash, or the answer
/// is a bulk dump or a log where links would only add weight.
const SKIP: &[&str] = &[
    "get_graph",
    "delete_memory",
    "soft_delete",
    "bulk_delete",
    "delete_folder",
    "list_trash",
    "export_memory",
    "get_logs",
    "search_logs",
    "get_events",
    "bulk_replace",
];

fn is_note(p: &str) -> bool {
    p.to_ascii_lowercase().ends_with(".md") && !p.starts_with('.') && !p.contains("/.")
}

/// Add `url` to every note and folder in the answer of tool `tool`.
pub fn annotate(tool: &str, v: &mut Value, base: Option<&str>) {
    if SKIP.contains(&tool) {
        return;
    }
    if let Some(o) = v.as_object_mut() {
        // Folder tools name their folder at the top.
        let folder_key = match tool {
            "create_folder" | "folder_stats" | "get_folder_meta" | "set_folder_meta" => {
                Some("folder")
            }
            "rename_folder" | "move_folder" | "move_folder_contents" => Some("to"),
            _ => None,
        };
        if let Some(k) = folder_key {
            if let Some(f) = o.get(k).and_then(Value::as_str) {
                let url = folder_url(base, f);
                o.entry("url").or_insert(Value::String(url));
            }
        }
        // move_memory: {from, to}.
        if !o.contains_key("path") && !o.contains_key("url") {
            if let Some(to) = o.get("to").and_then(Value::as_str).filter(|p| is_note(p)) {
                let url = note_url(base, to);
                o.insert("url".into(), Value::String(url));
            }
        }
        if tool == "list_folders" {
            if let Some(list) = o.get_mut("folders").and_then(Value::as_array_mut) {
                for f in list {
                    if let Some(fo) = f.as_object_mut() {
                        if let Some(name) = fo.get("name").and_then(Value::as_str) {
                            let url = folder_url(base, name);
                            fo.entry("url").or_insert(Value::String(url));
                        }
                    }
                }
            }
        }
    }
    walk(v, base, 0);
}

/// Notes (`path` ending in `.md`) and folders (`kind`/`what` = `folder` with a `path`)
/// anywhere in the answer get a `url`, unless they are gone (`missing`, `removed`).
fn walk(v: &mut Value, base: Option<&str>, depth: usize) {
    if depth > 8 {
        return;
    }
    match v {
        Value::Array(a) => a.iter_mut().for_each(|x| walk(x, base, depth + 1)),
        Value::Object(o) => {
            let gone = o.get("missing").and_then(Value::as_bool) == Some(true)
                || o.get("kind").and_then(Value::as_str) == Some("removed");
            if !gone && !o.contains_key("url") {
                let folder = ["kind", "what"]
                    .iter()
                    .any(|k| o.get(*k).and_then(Value::as_str) == Some("folder"));
                let url = match o.get("path").and_then(Value::as_str) {
                    Some(p) if folder => Some(folder_url(base, p)),
                    Some(p) if is_note(p) => Some(note_url(base, p)),
                    _ => None,
                };
                if let Some(u) = url {
                    o.insert("url".into(), Value::String(u));
                }
            }
            for (_, x) in o.iter_mut() {
                walk(x, base, depth + 1);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn encodes_like_encode_uri_component() {
        assert_eq!(encode_component("a b&c/d"), "a%20b%26c%2Fd");
        assert_eq!(encode_component("Ünï-_.!~*'()"), "%C3%9Cn%C3%AF-_.!~*'()");
        assert_eq!(encode_component("#?%"), "%23%3F%25");
    }

    #[test]
    fn note_and_folder_urls() {
        assert_eq!(
            note_url(None, "Projects/My plan.md"),
            "/node/Projects/My%20plan.md"
        );
        assert_eq!(
            note_url(Some("https://m.example"), "a#b.md"),
            "https://m.example/node/a%23b.md"
        );
        assert_eq!(folder_url(None, "Work/Q1 plans"), "/nodes/Work/Q1%20plans");
        assert_eq!(folder_url(None, "Root"), "/nodes");
        assert_eq!(folder_url(Some("http://h:8300"), ""), "http://h:8300/nodes");
    }

    #[test]
    fn bases_must_be_plain_origins() {
        assert_eq!(
            clean_base("https://memora.example/").as_deref(),
            Some("https://memora.example")
        );
        assert_eq!(
            clean_base("http://127.0.0.1:8300").as_deref(),
            Some("http://127.0.0.1:8300")
        );
        assert_eq!(
            clean_base("https://h.example/memora").as_deref(),
            Some("https://h.example/memora")
        );
        for bad in [
            "javascript:alert(1)",
            "https://",
            "https://evil.example\"><script>",
            "https://a.example/x?y=1",
            "ftp://a.example",
            "https://a b.example",
        ] {
            assert!(clean_base(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn annotate_adds_urls_where_notes_and_folders_are() {
        let mut v = json!([{"path": "A/b.md", "name": "b"}, {"path": "A/c.txt"}]);
        annotate("search_memory", &mut v, None);
        assert_eq!(v[0]["url"], "/node/A/b.md");
        assert!(v[1].get("url").is_none());

        let mut v = json!({"ok": true, "from": "x.md", "to": "B/x.md"});
        annotate("move_memory", &mut v, Some("https://m.example"));
        assert_eq!(v["url"], "https://m.example/node/B/x.md");

        let mut v = json!({"count": 1, "folders": [{"name": "Work", "count": 2}]});
        annotate("list_folders", &mut v, None);
        assert_eq!(v["folders"][0]["url"], "/nodes/Work");

        let mut v = json!({"ok": true, "from": "A", "to": "B/A"});
        annotate("move_folder", &mut v, None);
        assert_eq!(v["url"], "/nodes/B/A");

        let mut v = json!({"pins": [
            {"kind": "folder", "path": "Work", "missing": false},
            {"kind": "note", "path": "n.md", "missing": true},
        ]});
        annotate("list_pins", &mut v, None);
        assert_eq!(v["pins"][0]["url"], "/nodes/Work");
        assert!(v["pins"][1].get("url").is_none());

        let mut v = json!({"ok": true, "path": "x.md"});
        annotate("delete_memory", &mut v, None);
        assert!(v.get("url").is_none());
    }
}
