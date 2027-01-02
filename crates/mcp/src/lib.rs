//! MCP server: tool catalog, JSON-RPC 2.0 transport, discovery card and client detection.
//! Every tool maps onto `memora_core::MemoryStore`.

use memora_core::privacy::PathView;
use memora_core::vault::Sources;
use memora_core::MemoryStore;
use memora_gateway::{KeyPermissions, ToolDenial};
use memora_state::automation::Automation;
use memora_state::Db;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, RwLock};

pub mod activity;
pub mod links;
pub mod merge;
pub mod outside;
pub mod pins;
pub mod privacy;
pub mod relay_tools;
pub mod review;
pub mod signal;
pub mod tools;
pub mod toolset;

pub const SERVER_NAME: &str = "memora";
pub const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Sent with `initialize` (MCP `instructions`): a short orientation for agents.
const INSTRUCTIONS: &str = "Memora is the owner's vault of Markdown notes. Search or list before you write, and \
use the note and folder tools rather than guessing paths. Notes and folders can also change in the vault folder \
outside Memora (by hand, a sync app or a script): list_outside shows those changes until they are marked as seen; \
when asked to sort them out, file, tag or link them with the other tools, then call mark_seen for what you handled. \
Whenever you create or edit a note, say where it comes from in `sources`: every URL, file or note path you used; for \
progress or a recap, a few words on how you know it or what happened when. To point the owner at what matters in a \
note, highlight it: ==text==, =={blue}text== in any color, or =={blue: what this means}text== to explain it; =={underline}text== or =={underline red: why}text== draws a line under it instead.";
/// Added for an agent whose owner requires sources.
const SOURCES_REQUIRED: &str =
    " The owner requires `sources` from you on every note you create or edit; without \
any, the note is saved as not verified yet.";

/// Added for an agent that gets its tools on demand.
const TOOLS_ON_DEMAND: &str =
    " You see the most used tools; find_tools lists the others by group and gives \
their definitions, and use_tool runs them.";

/// The `sources` argument of the tools that write notes.
pub(crate) fn sources_schema() -> Value {
    json!({
        "type": "array", "items": {"type": "string"},
        "description": "Where this comes from, one per item: a URL, a file or note path, or a few words on how you know it. Added to the note's sources."
    })
}

/// Full catalog: the base tools plus the additional ones defined in `tools`.
pub fn catalog() -> Vec<ToolSpec> {
    let mut v = base_catalog();
    v.extend(tools::extra_specs());
    v.extend(relay_tools::specs());
    v
}

/// A ready-made per-key tool list and the scopes that go with it.
pub struct KeyPreset {
    pub name: &'static str,
    pub description: &'static str,
    /// `None` = the whole catalog.
    pub tools: Option<Vec<&'static str>>,
    pub scopes: &'static [&'static str],
}

/// Ready-made per-key tool lists, so a typical agent does not start with the whole tool
/// catalog in its context.
pub fn key_presets() -> Vec<KeyPreset> {
    use KeyPreset as P;
    vec![
        P {
            name: "reader",
            description: "Read-only agent: search, read, graph and lists, with nothing that changes the vault.",
            tools: Some(vec![
                "get_stats", "list_memory", "read_memory", "search_memory", "get_graph",
                "get_neighbors", "broken_links", "get_tags", "search_by_tag", "list_folders",
                "query_memory", "find_similar", "suggest_links", "list_tags", "get_subgraph",
                "find_path", "get_hubs", "get_isolated", "link_stats", "get_history",
                "get_note_at", "diff", "list_trash", "list_images", "list_pins", "get_todos",
                "follow_ups", "validate_memory", "stale_detection", "healthcheck", "digest",
                "get_logs", "search_logs", "get_events", "presence", "get_folder_meta",
                "folder_stats", "kanban_list_boards", "kanban_get_board", "kanban_due",
                "list_outside", "get_locks",
                "list_agents", "get_reply",
            ]),
            scopes: &["mcp", "read"],
        },
        P {
            name: "notes",
            description: "Notes agent: everything a reader has, plus creating, editing, tagging, moving and pinning notes.",
            tools: Some(vec![
                "get_stats", "list_memory", "read_memory", "create_memory", "save_memory",
                "patch_memory", "move_memory", "rename_memory", "search_memory", "get_graph",
                "get_neighbors", "broken_links", "get_tags", "add_tags", "remove_tags", "set_tags",
                "rename_tag", "merge_tag", "search_by_tag", "list_folders", "create_folder",
                "query_memory", "find_similar", "suggest_links", "list_tags",
                "get_subgraph", "find_path", "get_hubs", "get_isolated", "link_stats",
                "get_history", "get_note_at", "diff", "restore_memory", "snapshot", "soft_delete",
                "restore_trash", "list_trash", "batch_create", "duplicate_memory", "merge_memory",
                "template_create", "upload_image", "list_images", "get_todos", "follow_ups",
                "validate_memory", "stale_detection", "healthcheck", "digest", "get_logs",
                "search_logs", "get_events", "presence", "get_folder_meta", "folder_stats",
                "kanban_list_boards", "kanban_due", "kanban_get_board", "kanban_add_card",
                "kanban_move_card",
                "kanban_update_card", "kanban_card", "kanban_lane", "kanban_board", "kanban_embed",
                "pin", "unpin", "list_pins",
                "list_outside", "mark_seen", "lock_node", "release_lock", "get_locks",
                "mention_agent", "get_assignments", "set_my_name", "set_my_color",
                "list_agents", "ask", "check_inbox", "reply", "get_reply", "cancel",
            ]),
            scopes: &["mcp", "read", "write"],
        },
        P {
            name: "kanban",
            description: "Board agent: reads notes and works on the cards and lanes of existing boards. Making, converting or deleting boards needs the notes preset.",
            tools: Some(vec![
                "get_stats", "list_memory", "read_memory", "list_folders",
                "search_memory", "kanban_list_boards", "kanban_due", "kanban_get_board",
                "kanban_add_card", "kanban_move_card", "kanban_update_card", "kanban_card",
                "kanban_lane", "get_todos", "list_pins",
            ]),
            scopes: &["mcp", "read", "write"],
        },
        P {
            name: "full",
            description: "Every tool the server offers, including admin tools when the key has the admin scope.",
            tools: None,
            scopes: &["mcp", "read", "write"],
        },
    ]
}

// ---------------------------------------------------------------------------
// Tool catalog
// ---------------------------------------------------------------------------

/// Memora's own documentation, searched: the server fills this in, as it has the pages.
#[allow(clippy::type_complexity)]
pub static DOCS: std::sync::OnceLock<Box<dyn Fn(&str, usize) -> Vec<Value> + Send + Sync>> =
    std::sync::OnceLock::new();

/// Tools that answer with lists of notes: there each carries its own title when the file name does
/// not say it (`MemoryStore::name_titles`). `search_memory` does so itself.
const NAMES_NOTES: [&str; 16] = [
    "list_memory",
    "query_memory",
    "search_by_tag",
    "find_similar",
    "suggest_links",
    "get_neighbors",
    "get_subgraph",
    "find_path",
    "get_hubs",
    "get_isolated",
    "link_stats",
    "stale_detection",
    "follow_ups",
    "get_assignments",
    "list_pins",
    "list_outside",
];

#[derive(Debug, Clone, Serialize)]
pub struct ToolSpec {
    pub name: &'static str,
    pub category: &'static str,
    pub description: &'static str,
    /// When to use the tool, to help an agent pick the right one.
    pub when: &'static str,
    pub input_schema: Value,
}

/// Whether a list was asked for with any argument (one sent as null counts as left out).
fn asks(args: &Value) -> bool {
    args.as_object()
        .is_some_and(|o| o.values().any(|v| !v.is_null()))
}

/// The arguments of `list_memory` and `list_folders`.
fn list_query(args: &Value, deep: bool, limit: usize) -> memora_core::listing::ListQuery {
    let text = |k: &str| args[k].as_str().unwrap_or("").to_string();
    let n = |k: &str, d: usize| args[k].as_u64().map_or(d, |v| v as usize);
    memora_core::listing::ListQuery {
        folder: text("folder"),
        deep: args["deep"].as_bool().unwrap_or(deep),
        sort: text("sort"),
        order: text("order"),
        from: n("from", 1),
        limit: n("limit", limit),
        created_by: text("created_by"),
        updated_by: text("updated_by"),
    }
}

/// Argument names a tool accepts besides its schema: `(tool, alias, canonical)`.
const ARG_ALIASES: &[(&str, &str, &str)] = &[
    ("search_memory", "query", "q"),
    ("move_memory", "to_folder", "folder"),
];

/// A notice the server adds to tool results: `(tool name) -> value` (set once at start).
pub type ResultNote = dyn Fn(&str) -> Option<Value> + Send + Sync;
static RESULT_NOTE: std::sync::OnceLock<Box<ResultNote>> = std::sync::OnceLock::new();

/// Add `storage` (or whatever the server knows the caller should hear) to tool results.
pub fn set_result_note(f: Box<ResultNote>) {
    let _ = RESULT_NOTE.set(f);
}

/// Read numbers and yes or no sent as text (`"25"`, `"true"`), as some clients do, the way the
/// tool's `inputSchema` wants them. What does not read stays, and `check_args` says so.
pub fn read_args(schema: &Value, args: &mut Value) {
    let Some(given) = args.as_object_mut() else {
        return;
    };
    for (k, v) in given {
        let Some(s) = v.as_str().map(str::trim) else {
            continue;
        };
        let read = match schema["properties"][k.as_str()]["type"].as_str() {
            Some("integer") => s.parse::<i64>().ok().map(|n| json!(n)),
            Some("number") => s.parse::<f64>().ok().map(|n| json!(n)),
            Some("boolean") => s.parse::<bool>().ok().map(|b| json!(b)),
            _ => None,
        };
        if let Some(read) = read {
            *v = read;
        }
    }
}

/// Check a `tools/call` against the tool's `inputSchema`: an object of known argument
/// names, required ones present (not null), and matching JSON types and enum values.
pub fn check_args(tool: &str, schema: &Value, args: &Value) -> Result<(), String> {
    let usage = || usage_line(tool, schema);
    let Some(given) = args.as_object() else {
        return Err(format!(
            "{tool}: arguments must be a JSON object. {}",
            usage()
        ));
    };
    let props = schema.get("properties").and_then(|p| p.as_object());
    let alias_of = |k: &str| {
        ARG_ALIASES
            .iter()
            .find(|(t, a, _)| *t == tool && *a == k)
            .map(|(_, _, c)| *c)
    };
    let mut unknown: Vec<&str> = given
        .keys()
        .map(String::as_str)
        .filter(|k| !props.is_some_and(|p| p.contains_key(*k)) && alias_of(k).is_none())
        .collect();
    unknown.sort_unstable();
    if !unknown.is_empty() {
        let list = unknown
            .iter()
            .map(|k| format!("`{k}`"))
            .collect::<Vec<_>>()
            .join(", ");
        let s = if unknown.len() == 1 { "" } else { "s" };
        return Err(format!("{tool}: unknown argument{s} {list}. {}", usage()));
    }
    let present = |k: &str| {
        given.get(k).is_some_and(|v| !v.is_null())
            || ARG_ALIASES.iter().any(|(t, a, c)| {
                *t == tool && *c == k && given.get(*a).is_some_and(|v| !v.is_null())
            })
    };
    let missing: Vec<&str> = schema
        .get("required")
        .and_then(|r| r.as_array())
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .filter(|k| !present(k))
        .collect();
    if !missing.is_empty() {
        let list = missing
            .iter()
            .map(|k| format!("`{k}`"))
            .collect::<Vec<_>>()
            .join(", ");
        let s = if missing.len() == 1 { "" } else { "s" };
        return Err(format!(
            "{tool}: missing required argument{s} {list}. {}",
            usage()
        ));
    }
    for (k, v) in given {
        if v.is_null() {
            continue;
        }
        let key = alias_of(k).unwrap_or(k);
        let Some(spec) = props.and_then(|p| p.get(key)) else {
            continue;
        };
        if let Some(want) = spec.get("type").and_then(|t| t.as_str()) {
            let fits = match want {
                "string" => v.is_string(),
                "integer" => v.is_i64() || v.is_u64(),
                "number" => v.is_number(),
                "boolean" => v.is_boolean(),
                "array" => v.is_array(),
                "object" => v.is_object(),
                _ => true,
            };
            if !fits {
                return Err(format!(
                    "{tool}: `{k}` must be {} (got {}). {}",
                    article(want),
                    json_kind(v),
                    usage()
                ));
            }
        }
        if let (Some(allowed), Some(s)) = (spec.get("enum").and_then(|e| e.as_array()), v.as_str())
        {
            if !allowed.iter().any(|a| a.as_str() == Some(s)) {
                let list = allowed
                    .iter()
                    .filter_map(|a| a.as_str())
                    .map(|a| format!("'{a}'"))
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(format!("{tool}: `{k}` must be one of {list} (got '{s}')."));
            }
        }
        if let (Some(min), Some(n)) = (spec.get("minimum").and_then(|m| m.as_i64()), v.as_i64()) {
            if n < min {
                return Err(format!("{tool}: `{k}` must be at least {min} (got {n})."));
            }
        }
    }
    Ok(())
}

/// "Arguments: path (string, required), limit (integer)." for error messages.
fn usage_line(tool: &str, schema: &Value) -> String {
    let required: Vec<&str> = schema
        .get("required")
        .and_then(|r| r.as_array())
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .collect();
    let Some(props) = schema.get("properties").and_then(|p| p.as_object()) else {
        return format!("{tool} takes no arguments.");
    };
    if props.is_empty() {
        return format!("{tool} takes no arguments.");
    }
    let parts: Vec<String> = props
        .iter()
        .map(|(k, s)| {
            let ty = s.get("type").and_then(|t| t.as_str()).unwrap_or("any");
            if required.contains(&k.as_str()) {
                format!("{k} ({ty}, required)")
            } else {
                format!("{k} ({ty})")
            }
        })
        .collect();
    format!("Arguments: {}.", parts.join(", "))
}

fn article(ty: &str) -> String {
    match ty {
        "integer" | "array" | "object" => format!("an {ty}"),
        _ => format!("a {ty}"),
    }
}

fn json_kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(n) if n.is_i64() || n.is_u64() => "an integer",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

fn obj(props: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":props,"required":required})
}

/// Names of every registered tool (base + additional). Used by the coverage test.
pub fn all_tool_names() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = base_catalog().iter().map(|t| t.name).collect();
    v.extend(tools::extra_names());
    v.extend(relay_tools::specs().iter().map(|t| t.name));
    v.sort_unstable();
    v
}

/// Base catalog. The remaining tools live in `tools.rs`.
pub fn base_catalog() -> Vec<ToolSpec> {
    use serde_json::json as j;
    vec![
        ToolSpec {
            name: "get_stats",
            category: "search",
            description: "Counts of notes, links, and folders in the vault. `links` = unique resolved wikilinks between two different notes (A->B counted once; self-links and broken links do not count).",
            when: "First call to size up the vault before exploring.",
            input_schema: obj(j!({}), &[]),
        },
        ToolSpec {
            name: "list_memory",
            category: "note",
            description: "Notes in any order, a part at a time, with how many there are (`total`): newest or oldest, by \
                creation, title, file name, folder or size, in the whole vault or one folder. `next` is the `from` of the \
                next part. Without arguments: every note grouped by its full folder path ('Root' = top level), newest \
                first, which is long in a big vault.",
            when: "For the newest or oldest notes, the last ones an agent made, what a folder holds, or browsing without a keyword.",
            input_schema: obj(
                j!({
                    "sort": {"type":"string","enum":memora_core::listing::NOTE_SORTS,"description":"Default: the order kept for the folder, else updated"},
                    "order": {"type":"string","enum":["asc","desc"],"description":"Default: newest or biggest first, names A to Z"},
                    "folder": {"type":"string","description":"Only this folder; 'Root' = the top level alone"},
                    "deep": {"type":"boolean","default":true,"description":"Its sub folders too"},
                    "created_by": {"type":"string","description":"Only notes this agent made"},
                    "updated_by": {"type":"string","description":"Only notes this agent changed last"},
                    "from": {"type":"integer","default":1,"minimum":1,"description":"First entry to give"},
                    "limit": {"type":"integer","default":50,"minimum":1,"maximum":memora_core::listing::LIST_MAX}
                }),
                &[],
            ),
        },
        ToolSpec {
            name: "read_memory",
            category: "note",
            description: "Read one note: markdown body, frontmatter, tags, backlinks, and `boards` (the Kanban boards it puts in with ![[...]]).",
            when: "After search or list gives you a path.",
            input_schema: obj(
                j!({"path": {"type":"string","description":"Relative path, e.g. 'Tech/foo.md'"}}),
                &["path"],
            ),
        },
        ToolSpec {
            name: "create_memory",
            category: "note",
            description: "Create a new note in a folder. The title is also the file name: a trailing '.md' is dropped, '/' and '\\' are refused, spaces are kept, the characters : * ? \" < > | # ^ [ ] and a leading dot are removed and names are cut at 80 characters (the reply then has `renamed_from` and a `note`). Refused when a note of the same name exists, compared without case.",
            when: "To store new information.",
            input_schema: obj(
                j!({
                    "title": {"type":"string","description":"Note title; also the file name"},
                    "folder": {"type":"string","description":"Folder path relative to the vault, e.g. 'Tech' ('Root' = top level; omitted or empty = Memory)","default":"Memory"},
                    "content": {"type":"string","description":"Markdown body (omit for a stub with frontmatter)"},
                    "sources": sources_schema()
                }),
                &["title"],
            ),
        },
        ToolSpec {
            name: "save_memory",
            category: "note",
            description: "Replace the entire content of an existing note.",
            when: "For a full rewrite; use patch_memory for small edits.",
            input_schema: obj(
                j!({"path": {"type":"string"}, "content": {"type":"string"}, "sources": sources_schema()}),
                &["path", "content"],
            ),
        },
        ToolSpec {
            name: "patch_memory",
            category: "note",
            description: "Apply partial edits. Each op is one object: {op:\"append\"|\"prepend\", text}, {op:\"replace\", find, with} (literal text, not regex; replaces every occurrence; find must occur; with \"\" deletes), {op:\"highlight\", find, color?, note?} (marks text inside one line: color is a name such as yellow, green, blue, red, purple, a hex code, underline (alone or with a color) to draw a line under it instead, or none to unmark; note says in a few words what it means and is shown numbered under the note), {op:\"set_field\", field, value} (field: letters, digits, _ - .; value: one line), {op:\"add_tag\"|\"remove_tag\", tag} (letters, digits, - _ / .; matching ignores case). Other keys are refused. All ops apply together or none do.",
            when: "Cheaper than save_memory for small changes.",
            input_schema: obj(
                j!({"path": {"type":"string"}, "ops": {"type":"array","items":{"type":"object"}}, "sources": sources_schema()}),
                &["path", "ops"],
            ),
        },
        ToolSpec {
            name: "delete_memory",
            category: "note",
            description: "Delete a note: it moves to the Trash (.Trash), where list_trash shows it and restore_trash brings it back to where it was. `permanent: true` deletes it for good instead and needs an admin key: with version history on, every earlier version is erased from the history too (under every name the note had), so no one, agents included, can read it again.",
            when: "To discard a note you no longer need.",
            input_schema: obj(
                j!({"path": {"type":"string"}, "permanent": {"type":"boolean","description":"Delete for good, erasing its earlier versions from the history too, instead of moving to the Trash (admin keys only; default false)"}}),
                &["path"],
            ),
        },
        ToolSpec {
            name: "move_memory",
            category: "note",
            description: "Move a note into another folder ('Root' = top level; a missing folder \
                is created). Wikilinks to the note that name its path ([[Folder/Note]], with \
                |alias or #heading) are rewritten in every note; links_updated counts the notes \
                changed.",
            when: "To tidy the vault without breaking links to the note.",
            input_schema: obj(
                j!({"path": {"type":"string"}, "folder": {"type":"string","description":"Destination folder relative to the vault, e.g. 'Work/Plans'; 'Root' = top level"}}),
                &["path", "folder"],
            ),
        },
        ToolSpec {
            name: "rename_memory",
            category: "note",
            description: "Rename a note in place, keeping its folder. Wikilinks to it, by bare \
                name ([[Ideas]]) or by path ([[Notes/Ideas]], with |alias or #heading), are \
                rewritten in every note; links_updated counts the notes changed.",
            when: "To fix a title without moving the note.",
            input_schema: obj(
                j!({"path": {"type":"string"}, "new_name": {"type":"string"}}),
                &["path", "new_name"],
            ),
        },
        ToolSpec {
            name: "search_memory",
            category: "search",
            description: "Search notes: file names, titles, headings, board names, lanes and cards, folders, tags, frontmatter and text, best first. A plain question works; slips of spelling and other forms of a word are found too. Filters: `tag:x` / `#x` and `in:folder` (`in:\"two words\"`). `matched` says why (name, card, lane, heading, path, tag, content), `place` the card, lane or heading; `snippet` is HTML-escaped with the match in <b>...</b>; `url` opens the note. `docs: true` adds sections of Memora's own documentation. For how notes are written rather than what they say (numbered lists, lines that begin with a date), give `pattern` in place of `q`: every note is looked through at once, and the answer counts the matching notes per folder.",
            when: "Main entry point for finding information.",
            input_schema: obj(
                j!({"q": {"type":"string","description":"Words to find (or give pattern)"}, "limit": {"type":"integer","default":12,"minimum":0}, "docs": {"type":"boolean","description":"Also how Memora itself works"}, "pattern": {"type":"string","description":"A regular expression that a line must match, e.g. '^\\s*\\d+\\. ' for numbered lists"}, "folder": {"type":"string","description":"With pattern: only this folder and the ones in it"}}),
                &[],
            ),
        },
        ToolSpec {
            name: "get_graph",
            category: "graph",
            description: "The whole memory graph: nodes (notes) and resolved wikilink edges (source -> target note paths, once per pair and direction, no self-links). A node's `degree` = number of distinct other notes linked to or from it.",
            when: "To understand how notes relate to each other.",
            input_schema: obj(j!({}), &[]),
        },
        ToolSpec {
            name: "get_neighbors",
            category: "graph",
            description: "Notes within N hops of a given note, following links in either direction.",
            when: "To explore the context around one topic.",
            input_schema: obj(
                j!({"path": {"type":"string","description":"Note path ('Folder/Note.md', .md optional) or note name"}, "depth": {"type":"integer","default":1,"minimum":0}}),
                &["path"],
            ),
        },
        ToolSpec {
            name: "broken_links",
            category: "graph",
            description: "Wikilinks that point at notes that do not exist.",
            when: "Vault health check.",
            input_schema: obj(j!({}), &[]),
        },
        ToolSpec {
            name: "get_tags",
            category: "tag",
            description: "Every tag in the vault with its usage count.",
            when: "To see the existing taxonomy before adding a new tag.",
            input_schema: obj(
                j!({"path": {"type":"string","description":"A note: only its tags (omit for every tag in the vault)"}}),
                &[],
            ),
        },
        ToolSpec {
            name: "search_by_tag",
            category: "tag",
            description: "Every note carrying a given tag; a slip or another form of the tag finds it too.",
            when: "To collect notes that share a theme.",
            input_schema: obj(
                j!({"tag": {"type":"string"}, "limit": {"type":"integer","default":50,"minimum":0}}),
                &["tag"],
            ),
        },
        ToolSpec {
            name: "list_folders",
            category: "folder",
            description: "Top-level folders with their note counts (sub folders included) and color. With any argument: \
                the folders in one folder, or at every level, sorted by name, note count or last change, each with `notes`, \
                `here` (notes right in it), `folders` and `updated`.",
            when: "Before creating or moving notes, or to see which folders are biggest or busiest.",
            input_schema: obj(
                j!({
                    "folder": {"type":"string","description":"The folders in this one (default: the top level)"},
                    "deep": {"type":"boolean","default":false,"description":"Every level below, not only the first"},
                    "sort": {"type":"string","enum":memora_core::listing::FOLDER_SORTS,"description":"Default name"},
                    "order": {"type":"string","enum":["asc","desc"],"description":"Default: names A to Z, most or latest first"},
                    "from": {"type":"integer","default":1,"minimum":1},
                    "limit": {"type":"integer","default":100,"minimum":1,"maximum":memora_core::listing::LIST_MAX}
                }),
                &[],
            ),
        },
        ToolSpec {
            name: "create_folder",
            category: "folder",
            description: "Create a new folder; name may be nested ('Work/Plans'). A new folder \
                gets an Index.md note titled after it so it shows in the tree. An existing \
                folder is left untouched (existed: true). Spaces become _ and characters other \
                than letters, digits, _ and - are dropped (note says so); 'Root' is reserved \
                for the top level; at most 255 bytes per folder name.",
            when: "To set up a home for a new topic.",
            input_schema: obj(
                j!({"name": {"type":"string","description":"Folder path relative to the vault, e.g. 'Work/Plans'"}}),
                &["name"],
            ),
        },
    ]
}

/// Discovery card served at `/.well-known/mcp.json`.
/// `disabled` are the globally switched-off tools ([`McpServer::disabled_tools`]).
pub fn discovery_card(endpoint: &str, disabled: &BTreeSet<String>) -> Value {
    let tools = tools_status(disabled)["tools"].clone();
    json!({
        "name": SERVER_NAME,
        "version": SERVER_VERSION,
        "description": "Memora: a markdown vault with graph, search, and history, fully controllable over MCP.",
        "mcp": {
            "endpoint": endpoint,
            "transports": ["streamable-http"],
            "protocolVersion": "2025-06-18"
        },
        "auth": {
            "type": "api-key",
            "headers": ["Authorization: Bearer <key>", "X-API-Key: <key>"],
            "oauth": "/.well-known/oauth-authorization-server"
        },
        "capabilities": {"tools": true, "resources": true, "prompts": false},
        "tools": tools,
        "resources": [{"uri":"memory://catalog","name":"Tool catalog"},{"uri":"memory://schema","name":"Data schema"},{"uri":"memory://guide","name":"Agent guide"}]
    })
}

// ---------------------------------------------------------------------------
// MCP client detection
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub enum ClientKind {
    Mcp,
    Web,
    Api,
}

/// Classify a request as an MCP client, a browser, or a plain API call.
/// Order: path, then headers (MCP session id, user-agent), then JSON-RPC shape.
pub fn detect_client(path: &str, headers: &[(String, String)], body: Option<&Value>) -> ClientKind {
    if path.starts_with("/mcp") {
        return ClientKind::Mcp;
    }
    for (k, v) in headers {
        let k = k.to_lowercase();
        if k == "mcp-session-id" {
            return ClientKind::Mcp;
        }
        if k == "user-agent" {
            let v = v.to_lowercase();
            for marker in [
                "claude", "cursor", "cline", "mcp", "hermes", "continue", "zed",
            ] {
                if v.contains(marker) {
                    return ClientKind::Mcp;
                }
            }
        }
    }
    if let Some(b) = body {
        if let Some(m) = b.get("method").and_then(|m| m.as_str()) {
            if matches!(
                m,
                "initialize" | "tools/list" | "tools/call" | "resources/list"
            ) {
                return ClientKind::Mcp;
            }
        }
    }
    ClientKind::Web
}

// ---------------------------------------------------------------------------
// JSON-RPC
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct RpcRequest {
    pub jsonrpc: Option<String>,
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Serialize)]
pub struct RpcResponse {
    pub jsonrpc: &'static str,
    pub id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

#[derive(Debug, Serialize)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
}

pub fn ok(id: Value, result: Value) -> RpcResponse {
    RpcResponse {
        jsonrpc: "2.0",
        id,
        result: Some(result),
        error: None,
    }
}

pub fn err(id: Value, code: i64, message: impl Into<String>) -> RpcResponse {
    RpcResponse {
        jsonrpc: "2.0",
        id,
        result: None,
        error: Some(RpcError {
            code,
            message: message.into(),
        }),
    }
}

// ---------------------------------------------------------------------------
// Server
// ---------------------------------------------------------------------------

/// Actor/alias record for per-connection tracking.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AliasRecord {
    pub alias: String,
    pub key_id: String,
    /// The API key's name when it was registered (`None` for older records).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_name: Option<String>,
    pub first_seen: i64,
    pub last_seen: i64,
    pub connections: u64,
}

/// MCP protocol revisions this server speaks, newest first.
pub const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

/// The client's requested revision when supported, else the newest one.
fn negotiate_version(params: &Value) -> &'static str {
    let want = params
        .get("protocolVersion")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    PROTOCOL_VERSIONS
        .iter()
        .find(|v| **v == want)
        .copied()
        .unwrap_or(PROTOCOL_VERSIONS[0])
}

/// 64-bit FNV-1a: a tiny hash that stays the same across builds and restarts (unlike
/// `DefaultHasher`), for the catalog epoch.
struct Fnv64(u64);

impl Fnv64 {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 ^= u64::from(*b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// Who is calling the MCP server, and with which permissions.
#[derive(Debug, Clone)]
pub struct Caller {
    /// Actor id for activity tracking (key id for API keys, user name for browser sessions).
    pub id: String,
    /// Display name: the API key's name. `None` for browser sessions and local use.
    pub name: Option<String>,
    /// `None` = full access (browser session, local stdio). Global tool switches still apply.
    pub perms: Option<KeyPermissions>,
    /// Caller IP, for the activity log.
    pub ip: Option<String>,
    /// Who an agent acts for and how it was asked (Mnemo: "owner · chat",
    /// "owner · @mnemo in Inbox.md"), shown with its activity.
    pub on_behalf: Option<String>,
    /// The web app's public address as this caller reaches it (`https://host`), for the
    /// `url` of notes and folders in tool answers; `None` gives path-only URLs.
    pub base_url: Option<String>,
    /// Whether its writes are held to the owner's rule on sources (not a reply put into
    /// someone's own note).
    pub asks_sources: bool,
    /// The client's `Mcp-Session-Id` on this request, for correlation only.
    pub session: Option<String>,
}

impl Caller {
    /// A full-access caller (browser session or local use).
    pub fn full(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: None,
            perms: None,
            ip: None,
            on_behalf: None,
            base_url: None,
            asks_sources: true,
            session: None,
        }
    }

    /// An API key caller.
    pub fn key(id: impl Into<String>, perms: KeyPermissions, ip: Option<String>) -> Self {
        Self {
            id: id.into(),
            name: None,
            perms: Some(perms),
            ip,
            on_behalf: None,
            base_url: None,
            asks_sources: true,
            session: None,
        }
    }

    /// Attach the `Mcp-Session-Id` of this request (trimmed; blank means none).
    pub fn in_session(mut self, session: Option<&str>) -> Self {
        let s = session.map(str::trim).unwrap_or("");
        self.session = (!s.is_empty()).then(|| s.to_string());
        self
    }

    /// Set the display name (an API key's name). Blank names are ignored.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        let n: String = name.into();
        let n = n.trim();
        self.name = (!n.is_empty()).then(|| n.to_string());
        self
    }

    /// Write without being asked where it comes from.
    pub fn without_sources(mut self) -> Self {
        self.asks_sources = false;
        self
    }

    /// Set the public base URL tool answers link to; anything but a plain
    /// `http(s)://host[:port]` address is ignored (see [`links::clean_base`]).
    pub fn at_base(mut self, base: Option<&str>) -> Self {
        self.base_url = base.and_then(links::clean_base);
        self
    }

    /// Say who the caller acts for (one line, clipped); blank clears it.
    pub fn on_behalf_of(mut self, who: impl Into<String>) -> Self {
        let w: String = who.into();
        let w: String = w
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(160)
            .collect();
        self.on_behalf = (!w.is_empty()).then_some(w);
        self
    }

    /// Who the realtime events and the vault event log name: the key's name for an
    /// API key (falling back to its id), the user name for a browser session.
    pub fn actor(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }

    /// The caller, for whoever is told what happened.
    pub(crate) fn by(&self) -> signal::By {
        if self.perms.is_some() {
            signal::By::Agent {
                id: self.id.clone(),
                name: self.actor().to_string(),
            }
        } else {
            signal::By::You(self.actor().to_string())
        }
    }

    /// `"agent"` for API keys, `"user"` for browser sessions and local use.
    pub fn actor_kind(&self) -> &'static str {
        if self.perms.is_some() {
            "agent"
        } else {
            "user"
        }
    }

    /// Whether the caller may use the MCP admin tools (`admin` + `mcp` scopes
    /// on an enabled key, or a full-access caller).
    pub fn is_admin(&self) -> bool {
        match &self.perms {
            None => true,
            Some(p) => p.enabled && p.has_scope("mcp") && p.has_scope("admin"),
        }
    }

    /// Name written to the activity log's `user` field.
    pub fn log_name(&self) -> String {
        match self.perms {
            Some(_) => format!("key:{}", self.id),
            None => self.id.clone(),
        }
    }
}

/// The key scope catalog tool `name` needs besides `mcp`: `write` for every tool not
/// listed as read-only (fail closed).
pub fn required_scope(name: &str) -> Option<&'static str> {
    (!activity::is_read_only(name)).then_some("write")
}

/// The scope an API key caller lacks for catalog tool `name`, if any. Full-access
/// callers lack nothing.
fn missing_scope(caller: &Caller, name: &str) -> Option<&'static str> {
    let p = caller.perms.as_ref()?;
    required_scope(name).filter(|s| !p.has_scope(s))
}

/// Admin tools: only listed and callable for keys with the `admin` scope. Not part of
/// `catalog()`, so they cannot be switched off or granted per key.
pub fn admin_catalog() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "admin_list_tools",
            category: "admin",
            description: "Every MCP tool on this server with its global on/off switch.",
            when: "Before changing which tools are available.",
            input_schema: obj(json!({}), &[]),
        },
        ToolSpec {
            name: "admin_set_tool",
            category: "admin",
            description: "Switch one tool on or off for every API key on this server.",
            when: "To disable a risky tool (e.g. delete_memory) server-wide, or re-enable it.",
            input_schema: obj(
                json!({"name": {"type":"string"}, "enabled": {"type":"boolean"}}),
                &["name", "enabled"],
            ),
        },
        ToolSpec {
            name: "privacy_list",
            category: "admin",
            description: "Privacy rules that hide notes or folders from agents. With `path`: \
                that note or folder's own rule, the folder rules it inherits, and which agents \
                can see it. Without: every rule.",
            when: "Before changing which agents may see a note or folder.",
            input_schema: obj(
                json!({"path": {"type":"string","description":"Vault path of a note (with .md) or folder"},
                       "kind": {"type":"string","enum":["node","folder"]}}),
                &[],
            ),
        },
        ToolSpec {
            name: "privacy_set",
            category: "admin",
            description: "Hide a note (kind node) or a folder and everything in it (kind \
                folder) from agents. mode deny (default): hidden from the listed agents. \
                mode allow_only: only the listed agents can see it. Agents are key ids or \
                names. Replaces the path's rule; a node rule follows the note when it is \
                renamed or moved. The owner always sees everything.",
            when: "When the owner asks to keep a note or folder away from some agents.",
            input_schema: obj(
                json!({"path": {"type":"string"},
                       "kind": {"type":"string","enum":["node","folder"]},
                       "mode": {"type":"string","enum":["deny","allow_only"],"default":"deny"},
                       "agents": {"type":"array","items":{"type":"string"}}}),
                &["path", "agents"],
            ),
        },
        ToolSpec {
            name: "privacy_clear",
            category: "admin",
            description: "Remove the privacy rule of a note or folder (rules of parent \
                folders still apply).",
            when: "When a note or folder should be visible to every agent again.",
            input_schema: obj(
                json!({"path": {"type":"string"}, "kind": {"type":"string","enum":["node","folder"]}}),
                &["path"],
            ),
        },
    ]
}

/// `{tools: [{name, category, description, enabled}]}` (GET /api/tools,
/// `admin_list_tools`).
pub fn tools_status(disabled: &BTreeSet<String>) -> Value {
    json!({"tools": catalog().iter().map(|t| json!({
        "name": t.name, "category": t.category, "description": t.description,
        "enabled": !disabled.contains(t.name),
    })).collect::<Vec<_>>()})
}

/// Whether `name` is a tool in the (switchable) catalog.
pub fn is_catalog_tool(name: &str) -> bool {
    catalog().iter().any(|t| t.name == name)
}

/// A tool's description as agents read it.
fn tool_text(t: &ToolSpec) -> String {
    format!("{} When to use: {}", t.description, t.when)
}

fn entries<'a>(tools: impl IntoIterator<Item = &'a ToolSpec>) -> Vec<toolset::Entry<'a>> {
    tools
        .into_iter()
        .map(|t| toolset::Entry {
            name: t.name,
            group: toolset::group_of(t.name, t.category),
            text: tool_text(t),
            schema: &t.input_schema,
        })
        .collect()
}

/// The tool a `tools/call` runs and its arguments: the one inside a `use_tool` call, so its
/// permissions, checks and place in Activity are those of the tool itself.
pub fn called(params: &Value) -> Result<(String, Value), String> {
    let name = params["name"].as_str().unwrap_or("");
    let args = params.get("arguments").cloned().unwrap_or(json!({}));
    if name == toolset::USE {
        toolset::unwrap(&args)
    } else {
        Ok((name.to_string(), args))
    }
}

fn tool_answer(text: String, is_error: bool) -> Value {
    json!({"content": [{"type": "text", "text": text}], "isError": is_error})
}

/// Mirror the MCP catalog into the state database (table `tool`). Run once at server
/// start, before the caches load and before the legacy import.
pub fn sync_catalog(db: &Db) -> memora_state::Result<memora_state::tools::CatalogSync> {
    let names: Vec<&'static str> = catalog().iter().map(|t| t.name).collect();
    db.write(|tx| memora_state::tools::sync_catalog(tx, &names))
}

/// The store's path hook: privacy rules and pins follow every rename, move and delete in
/// one transaction; browsers hear `pins_changed` when a pin moved or went.
pub fn path_hook(db: Db) -> memora_core::privacy::PathHook {
    Arc::new(move |ev: &memora_core::privacy::PathEvent| {
        for attempt in 0..3 {
            match db.write(|tx| {
                privacy::apply_event(tx, ev)?;
                pins::apply_event(tx, ev)
            }) {
                Ok(n) => {
                    if n > 0 {
                        pins::publish_changed();
                    }
                    return;
                }
                Err(e) if attempt == 2 => {
                    eprintln!("memora: privacy rules and pins not updated for {ev:?}: {e}");
                }
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(50)),
            }
        }
    })
}

fn open_automation<'a>(
    cell: &'a std::sync::OnceLock<Automation>,
    db: &Db,
) -> memora_state::Result<&'a Automation> {
    if let Some(a) = cell.get() {
        return Ok(a);
    }
    let a = Automation::open(db.state_dir())?;
    Ok(cell.get_or_init(|| a))
}

pub struct McpServer {
    store: Arc<Mutex<MemoryStore>>,
    aliases: Arc<Mutex<Vec<AliasRecord>>>,
    db: Db,
    /// Agent-to-agent request queue (`relay_request` in the same state database).
    relay: memora_relay::Relay,
    /// Approvals, webhooks and schedules, opened on first use.
    automation: Arc<std::sync::OnceLock<Automation>>,
    /// Globally disabled tools (table `tool_disabled`), refreshed by [`McpServer::reload_tools`].
    disabled: RwLock<BTreeSet<String>>,
    /// Sessions told of a newer catalog: session id -> (epoch last sent, last use). Bounded
    /// by [`SEEN_MAX`]; an unlisted session last saw the epoch its id carries.
    seen: Mutex<HashMap<String, (String, u64)>>,
}

/// At most this many sessions are remembered in [`McpServer`]'s `seen` map; the least
/// recently used eighth goes when it is full.
const SEEN_MAX: usize = 4096;

impl McpServer {
    /// MCP server over `store`; tool switches live in `db`. The catalog must already be
    /// synced into `db` ([`sync_catalog`]).
    pub fn new(store: Arc<Mutex<MemoryStore>>, db: Db) -> Self {
        let relay = memora_relay::Relay::new(db.clone());
        memora_relay::listen(Box::new(|ev| {
            signal::relay(signal::RelaySignal {
                event: ev.event,
                request_id: ev.request_id,
                from_id: ev.from_id,
                from_name: ev.from_name,
                to_id: ev.to_id,
                to_name: ev.to_name,
                status: ev.status,
                depth: ev.depth,
                held: ev.held,
            });
        }));
        let srv = Self {
            store,
            aliases: Arc::new(Mutex::new(Vec::new())),
            db,
            relay,
            automation: Arc::default(),
            disabled: RwLock::new(BTreeSet::new()),
            seen: Mutex::new(HashMap::new()),
        };
        srv.store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_path_hook(Some(srv.follow_hook()));
        srv.reload_tools();
        srv
    }

    /// The state database this server reads its tool switches from.
    pub fn db(&self) -> &Db {
        &self.db
    }

    /// Approvals, webhooks and schedules (see [`memora_state::automation`]).
    pub fn automation(&self) -> memora_state::Result<&Automation> {
        open_automation(&self.automation, &self.db)
    }

    /// Requests in the relay queue, for the owner's Relay page (browser only; no claim tokens).
    pub fn relay_owner_requests(&self, status: Option<&str>, limit: i64) -> anyhow::Result<Value> {
        self.relay.owner_requests(status, limit)
    }

    /// Cancel a queued relay request from the owner's Relay page.
    pub fn relay_owner_cancel(
        &self,
        request_id: &str,
    ) -> anyhow::Result<memora_relay::OwnerCancel> {
        self.relay.owner_cancel(request_id)
    }

    /// Approve a held relay request from the owner's browser.
    pub fn relay_owner_approve(
        &self,
        request_id: &str,
    ) -> anyhow::Result<memora_relay::OwnerApprove> {
        self.relay.owner_approve(request_id)
    }

    /// [`path_hook`], and approvals that wait for a note or folder wait for it at its new place.
    fn follow_hook(&self) -> memora_core::privacy::PathHook {
        let rules = path_hook(self.db.clone());
        let (cell, db) = (self.automation.clone(), self.db.clone());
        Arc::new(move |ev| {
            rules(ev);
            let memora_core::privacy::PathEvent::Moved { from, to, .. } = ev else {
                return;
            };
            // Out of the Trash a note comes back to the place the approval knows.
            if [from, to].iter().any(|p| p.starts_with(".Trash")) {
                return;
            }
            if let Err(e) = open_automation(&cell, &db).and_then(|a| a.follow(from, to)) {
                tracing::warn!("approvals did not follow {from} -> {to}: {e}");
            }
        })
    }

    /// The paths `caller` may see: `None` (everything) for full-access callers and for
    /// keys no privacy rule restricts; a filtering view otherwise (fail closed).
    pub fn view_for(&self, caller: &Caller) -> Option<Arc<dyn PathView>> {
        match caller.perms {
            None => None,
            Some(_) => privacy::view_for_key(&self.db, &caller.id),
        }
    }

    /// Re-read the global tool switches from the database. Keeps the previous set when
    /// the read fails (the database is busy for longer than its busy timeout).
    pub fn reload_tools(&self) -> bool {
        match self.db.read(memora_state::tools::disabled) {
            Ok(set) => {
                *self.disabled.write().unwrap_or_else(|e| e.into_inner()) = set;
                true
            }
            Err(_) => false,
        }
    }

    /// Globally disabled tools (cached; see [`McpServer::reload_tools`]).
    pub fn disabled_tools(&self) -> BTreeSet<String> {
        self.disabled
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Switch a catalog tool on or off, invalidate the cache and log it.
    pub fn set_tool_enabled(
        &self,
        name: &str,
        enabled: bool,
        ip: Option<&str>,
        user: Option<&str>,
    ) -> anyhow::Result<()> {
        if !is_catalog_tool(name) {
            anyhow::bail!("unknown tool: {name}");
        }
        let event = if enabled {
            "tool_enabled"
        } else {
            "tool_disabled"
        };
        self.db.write(|tx| {
            let now = memora_state::now();
            memora_state::tools::set_enabled(tx, name, enabled, now)?;
            let ev = memora_state::activity::NewActivity {
                event,
                ip,
                actor: user,
                detail: name,
            };
            memora_state::activity::log(tx, &ev, now)?;
            Ok(())
        })?;
        self.reload_tools();
        Ok(())
    }

    /// Whether the owner requires `caller` to say where a note comes from. People (browser
    /// sessions, local use) never have to.
    pub fn needs_sources(&self, caller: &Caller) -> bool {
        caller.perms.is_some()
            && caller.asks_sources
            && self
                .db
                .read(|c| Ok(memora_state::settings::source_rules(c)))
                .is_ok_and(|r| r.required(&caller.id))
    }

    fn instructions(&self, caller: &Caller) -> String {
        let more = if self.needs_sources(caller) {
            SOURCES_REQUIRED
        } else {
            ""
        };
        let on_demand = if self.on_demand(caller) {
            TOOLS_ON_DEMAND
        } else {
            ""
        };
        let ask_first = if self.asks_first(caller) {
            review::INSTRUCTIONS
        } else {
            ""
        };
        format!("{INSTRUCTIONS}{more}{ask_first}{on_demand}")
    }

    /// Whether `caller` gets a short tool list and opens the rest when a job needs it. An
    /// agent with few tools always sees them all.
    pub fn on_demand(&self, caller: &Caller) -> bool {
        caller.perms.is_some()
            && self
                .db
                .read(|c| Ok(memora_state::settings::tool_lists(c)))
                .is_ok_and(|l| l.on_demand(&caller.id))
            && self.visible_tools(caller).len() > 2 * toolset::CORE.len()
    }

    /// What `tools/list` answers: every tool, or the core ones and the two that open the rest.
    fn listed_tools(&self, caller: &Caller, on_demand: bool) -> Vec<Value> {
        let tools = self.visible_tools(caller);
        let one = |t: &ToolSpec| {
            json!({
                "name": t.name,
                "description": tool_text(t),
                "inputSchema": t.input_schema,
                "_meta": {"category": t.category}
            })
        };
        if !on_demand {
            return tools.iter().map(one).collect();
        }
        let (core, rest): (Vec<_>, Vec<_>) =
            tools.iter().partition(|t| toolset::CORE.contains(&t.name));
        let mut out: Vec<Value> = core.into_iter().map(one).collect();
        out.push(json!({
            "name": toolset::FIND,
            "description": toolset::find_text(&entries(rest)),
            "inputSchema": toolset::find_schema(),
        }));
        out.push(json!({
            "name": toolset::USE,
            "description": toolset::use_text(),
            "inputSchema": toolset::use_schema(false),
        }));
        out
    }

    /// About how many tokens `caller`'s tools cost per request: all of them, and on demand.
    pub fn tool_tokens(&self, caller: &Caller) -> (i64, i64) {
        let sum = |on_demand| {
            self.listed_tools(caller, on_demand)
                .iter()
                .map(|t| {
                    toolset::weight(
                        t["name"].as_str().unwrap_or(""),
                        t["description"].as_str().unwrap_or(""),
                        &t["inputSchema"],
                    )
                })
                .sum()
        };
        (sum(false), sum(true))
    }

    /// Catalog entries the caller may use (plus admin tools for admins).
    pub fn visible_tools(&self, caller: &Caller) -> Vec<ToolSpec> {
        let disabled = self.disabled_tools();
        let ask_first = self.asks_first(caller);
        let mut v: Vec<ToolSpec> = catalog()
            .into_iter()
            .filter(|t| {
                memora_gateway::tool_access(caller.perms.as_ref(), &disabled, t.name).is_ok()
                    && (missing_scope(caller, t.name).is_none()
                        || ask_first && review::can_ask(t.name))
            })
            .map(|t| if ask_first { review::with_why(t) } else { t })
            .collect();
        if ask_first {
            v.extend(review::catalog());
        }
        if caller.is_admin() {
            v.extend(admin_catalog());
        }
        v
    }

    /// The caller's catalog epoch: 16 hex digits of an FNV-1a hash over the server version
    /// and the caller's visible tool names. Stable across restarts.
    pub fn catalog_epoch(&self, caller: &Caller) -> String {
        let mut h = Fnv64::new();
        h.write(SERVER_VERSION.as_bytes());
        for t in self.visible_tools(caller) {
            h.write(b"\n");
            h.write(t.name.as_bytes());
        }
        if self.on_demand(caller) {
            h.write(b"\non demand");
        }
        format!("{:016x}", h.0)
    }

    /// A new `Mcp-Session-Id` for `caller`: `<epoch>.<32 random hex>` (visible ASCII).
    pub fn new_session_id(&self, caller: &Caller) -> String {
        let token = memora_gateway::random_token("s");
        let rand = token.get(2..34).unwrap_or("0");
        format!("{}.{rand}", self.catalog_epoch(caller))
    }

    /// The catalog epoch a well-formed session id (`<hex epoch>.<hex random>`) carries;
    /// `None` for anything else (treated like no session at all).
    pub fn session_epoch(session_id: &str) -> Option<&str> {
        let (epoch, rand) = session_id.split_once('.')?;
        let hex =
            |s: &str| !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
        (hex(epoch) && hex(rand)).then_some(epoch)
    }

    /// The caller's current epoch when the client behind `session_id` last saw another one
    /// (so it should hear `notifications/tools/list_changed`), else `None`.
    pub fn list_changed_due(&self, caller: &Caller, session_id: &str) -> Option<String> {
        let issued = Self::session_epoch(session_id)?;
        let current = self.catalog_epoch(caller);
        let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let last = seen.get(session_id).map_or(issued, |(e, _)| e.as_str());
        (last != current).then_some(current)
    }

    /// Remember that the client behind `session_id` was told about `epoch`.
    pub fn mark_seen(&self, session_id: &str, epoch: &str) {
        if Self::session_epoch(session_id).is_none() {
            return;
        }
        static TICK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let tick = TICK.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        if seen.len() >= SEEN_MAX && !seen.contains_key(session_id) {
            let mut ticks: Vec<u64> = seen.values().map(|(_, t)| *t).collect();
            ticks.sort_unstable();
            let cut = ticks[SEEN_MAX / 8];
            seen.retain(|_, (_, t)| *t > cut);
        }
        seen.insert(session_id.to_string(), (epoch.to_string(), tick));
    }

    /// Refusal for `tools/call`, if any. Unknown names return `None` and fall
    /// through to the normal "unknown tool" result.
    fn refusal(&self, caller: &Caller, name: &str) -> Option<String> {
        if admin_catalog().iter().any(|t| t.name == name) {
            if caller.is_admin() {
                return None;
            }
            let lacks_admin = caller
                .perms
                .as_ref()
                .is_some_and(|p| p.enabled && p.has_scope("mcp") && !p.has_scope("admin"));
            return Some(if lacks_admin {
                format!("API key lacks the 'admin' scope for tool: {name}")
            } else {
                ToolDenial::NotAllowed.message(name)
            });
        }
        if !is_catalog_tool(name) {
            return None;
        }
        let ask_first = self.asks_first(caller);
        if let Err(d) =
            memora_gateway::tool_access(caller.perms.as_ref(), &self.disabled_tools(), name)
        {
            return Some(d.message(name));
        }
        let scope = missing_scope(caller, name)?;
        match (ask_first, review::can_ask(name)) {
            (true, true) => None,
            (true, false) => Some(review::cannot(name)),
            _ => Some(format!(
                "API key lacks the '{scope}' scope for tool: {name}"
            )),
        }
    }

    fn call_admin(&self, caller: &Caller, name: &str, args: &Value) -> anyhow::Result<Value> {
        match name {
            "admin_list_tools" => Ok(tools_status(&self.disabled_tools())),
            "privacy_list" | "privacy_set" | "privacy_clear" => {
                self.call_privacy(caller, name, args)
            }
            "admin_set_tool" => {
                let tool = args
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                if tool.is_empty() {
                    anyhow::bail!(
                        "name is required: the tool to switch; admin_list_tools lists them"
                    );
                }
                if admin_catalog().iter().any(|t| t.name == tool) {
                    anyhow::bail!(
                        "admin tools cannot be switched off ({tool} is one); admin_list_tools lists the tools you can switch"
                    );
                }
                if !is_catalog_tool(tool) {
                    anyhow::bail!("unknown tool: {tool}; admin_list_tools lists the tool names");
                }
                let Some(enabled) = args.get("enabled").and_then(|v| v.as_bool()) else {
                    anyhow::bail!("enabled (boolean) is required");
                };
                self.set_tool_enabled(
                    tool,
                    enabled,
                    caller.ip.as_deref(),
                    Some(&caller.log_name()),
                )?;
                Ok(json!({"ok": true, "name": tool, "enabled": enabled}))
            }
            _ => anyhow::bail!("unknown tool: {name}"),
        }
    }

    /// The privacy admin tools.
    fn call_privacy(&self, caller: &Caller, name: &str, args: &Value) -> anyhow::Result<Value> {
        use memora_state::privacy::{Kind, Mode};
        let path = args
            .get("path")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        let root = self
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .root()
            .to_path_buf();
        // What the path is on disk: a folder, a note (`.md` optional), or nothing yet.
        let on_disk = |norm: &str| -> Option<Kind> {
            let full = root.join(norm);
            if full.is_dir() {
                Some(Kind::Folder)
            } else if full.is_file() || root.join(format!("{norm}.md")).is_file() {
                Some(Kind::Node)
            } else {
                None
            }
        };
        if name == "privacy_list" && path.is_empty() {
            return Ok(self.db.read(privacy::list_json)?);
        }
        if path.is_empty() {
            anyhow::bail!("path is required: a note (with .md) or a folder in the vault");
        }
        if path.starts_with('/') || path.starts_with('\\') || path.get(1..2) == Some(":") {
            anyhow::bail!(
                "path must be relative to the vault (like Private or Notes/Secret.md), not an absolute path: {path}"
            );
        }
        let norm = memora_state::privacy::normalize_path(path)?;
        if norm.eq_ignore_ascii_case("root") && on_disk(&norm).is_none() {
            anyhow::bail!("the vault root cannot be private; name a note or a folder inside it");
        }
        let disk = on_disk(&norm);
        // Kind: as given (it must match what the path is on disk), else what it is on disk.
        let kind = match args.get("kind").and_then(|v| v.as_str()) {
            Some(k) => {
                let k: Kind = k.parse()?;
                match disk {
                    Some(d) if d != k => anyhow::bail!(
                        "{path} is a {} on disk, not a {}; use kind \"{}\" or leave kind out",
                        d.as_str(),
                        k.as_str(),
                        d.as_str()
                    ),
                    _ => k,
                }
            }
            None => disk.unwrap_or(Kind::Node),
        };
        let actor = caller.log_name();
        match name {
            "privacy_list" => Ok(self.db.read(|c| privacy::describe(c, path, kind))?),
            "privacy_set" => {
                let mode: Mode = args
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("deny")
                    .parse()?;
                let agents: Vec<String> = match args.get("agents") {
                    Some(Value::Array(a)) => a
                        .iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect(),
                    Some(Value::String(s)) => s.split(',').map(str::to_string).collect(),
                    _ => Vec::new(),
                };
                let named = agents.iter().any(|a| !a.trim().is_empty());
                // A deny rule without agents would hide nothing; refuse rather than drop it.
                if mode == Mode::Deny && !named {
                    anyhow::bail!(
                        "agents is empty: name the agents to hide {path} from (key names or ids); use privacy_clear to remove the rule"
                    );
                }
                let mut out = privacy::set_rule(
                    &self.db,
                    kind,
                    path,
                    mode,
                    &agents,
                    Some(&actor),
                    caller.ip.as_deref(),
                )?;
                let mut warnings: Vec<String> = Vec::new();
                if mode == Mode::AllowOnly && !named {
                    warnings.push(format!(
                        "allow_only with no agents hides {path} from every agent (the owner still sees it)"
                    ));
                }
                if disk.is_none() {
                    warnings.push(format!(
                        "{path} does not exist yet; the rule applies once a {} with this path is created",
                        kind.as_str()
                    ));
                }
                if !warnings.is_empty() {
                    if let Some(o) = out.as_object_mut() {
                        o.insert("warning".into(), json!(warnings.join("; ")));
                    }
                }
                Ok(out)
            }
            _ => {
                let mut out =
                    privacy::clear_rule(&self.db, kind, path, Some(&actor), caller.ip.as_deref())?;
                if out.get("removed") == Some(&json!(false)) {
                    if let Some(o) = out.as_object_mut() {
                        o.insert(
                            "note".into(),
                            json!(format!(
                                "no rule to remove: {path} has no {} rule of its own",
                                kind.as_str()
                            )),
                        );
                    }
                }
                Ok(out)
            }
        }
    }

    /// Register the alias for an MCP connection (one alias per connection).
    pub fn register_alias(&self, alias: &str, key_id: &str) -> AliasRecord {
        self.register_alias_named(alias, key_id, None)
    }

    /// [`McpServer::register_alias`] with the API key's name.
    pub fn register_alias_named(
        &self,
        alias: &str,
        key_id: &str,
        key_name: Option<&str>,
    ) -> AliasRecord {
        let now = now_secs();
        let mut list = self.aliases.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(r) = list
            .iter_mut()
            .find(|r| r.alias == alias && r.key_id == key_id)
        {
            r.last_seen = now;
            r.connections += 1;
            if key_name.is_some() {
                r.key_name = key_name.map(str::to_string);
            }
            return r.clone();
        }
        // Bounded: the oldest record goes once 200 are tracked.
        if list.len() >= 200 {
            if let Some(i) = list
                .iter()
                .enumerate()
                .min_by_key(|(_, r)| r.last_seen)
                .map(|(i, _)| i)
            {
                list.remove(i);
            }
        }
        let rec = AliasRecord {
            alias: alias.to_string(),
            key_id: key_id.to_string(),
            key_name: key_name.map(str::to_string),
            first_seen: now,
            last_seen: now,
            connections: 1,
        };
        list.push(rec.clone());
        rec
    }

    pub fn aliases(&self) -> Vec<AliasRecord> {
        self.aliases
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Handle a single MCP JSON-RPC request with full access (local use).
    pub fn handle(&self, req: &RpcRequest) -> RpcResponse {
        self.handle_as(req, &Caller::full("local"))
    }

    /// Handle a single MCP JSON-RPC request on behalf of `caller`, applying its permissions
    /// and the global tool switches.
    pub fn handle_as(&self, req: &RpcRequest, caller: &Caller) -> RpcResponse {
        let id = req.id.clone().unwrap_or(Value::Null);
        match req.method.as_str() {
            "initialize" => {
                // One alias record per API-key connection, named after the key.
                if caller.perms.is_some() {
                    self.register_alias_named(caller.actor(), &caller.id, caller.name.as_deref());
                }
                // Clients that saw an older catalog hear `notifications/tools/list_changed`.
                ok(
                    id,
                    json!({
                        "protocolVersion": negotiate_version(&req.params),
                        "serverInfo": {"name": SERVER_NAME, "version": SERVER_VERSION},
                        "capabilities": {"tools": {"listChanged": true}, "resources": {"listChanged": false}},
                        "instructions": self.instructions(caller)
                    }),
                )
            }
            "notifications/initialized" => ok(id, json!({})),
            "tools/list" => {
                let tools = self.listed_tools(caller, self.on_demand(caller));
                ok(id, json!({"tools": tools}))
            }
            "tools/call" => {
                let (name, args) = match called(&req.params) {
                    Ok(x) => x,
                    Err(msg) => return ok(id, tool_answer(msg, true)),
                };
                let name = name.as_str();
                if name == toolset::FIND {
                    let tools = self.visible_tools(caller);
                    let what = args["what"].as_str().unwrap_or("");
                    return ok(
                        id,
                        match toolset::find(&entries(&tools), what) {
                            Ok(v) => tool_answer(v.to_string(), false),
                            Err(msg) => tool_answer(msg, true),
                        },
                    );
                }
                if review::is_own_tool(name) && self.asks_first(caller) {
                    let res = self.review_tool(caller, name, &args);
                    return ok(
                        id,
                        match res {
                            Ok(v) => tool_answer(v.to_string(), false),
                            Err(e) => tool_answer(format!("{name}: {e:#}"), true),
                        },
                    );
                }
                if let Some(msg) = self.refusal(caller, name) {
                    activity::refused(caller, name, &args, activity_label(name, &args), &msg);
                    // Off for everyone: the caller hears what it would about a tool that was
                    // never there. The owner still sees the real reason in Activity.
                    if self.disabled_tools().contains(name) {
                        let msg = format!("{name}: {}", unknown_tool(name));
                        return ok(id, tool_answer(msg, true));
                    }
                    return err(id, -32003, msg);
                }
                let admin = admin_catalog();
                let spec = admin
                    .iter()
                    .find(|t| t.name == name)
                    .map(|t| (t.input_schema.clone(), true))
                    .or_else(|| {
                        catalog()
                            .into_iter()
                            .find(|t| t.name == name)
                            .map(|t| (t.input_schema, false))
                    });
                let mut args = if args.is_null() { json!({}) } else { args };
                if let Some(s) = args.get_mut("sources") {
                    *s = Sources::as_list(s);
                }
                // Without the `write` scope a write only gets this far to wait for the owner.
                let waits = missing_scope(caller, name).is_some();
                let why = if waits {
                    review::take_why(&mut args)
                } else {
                    String::new()
                };
                if let Some((schema, _)) = &spec {
                    read_args(schema, &mut args);
                }
                let checked = match &spec {
                    None => Err(unknown_tool(name)),
                    Some((schema, _)) => check_args(name, schema, &args),
                };
                let is_admin = spec.as_ref().is_some_and(|(_, a)| *a);
                let result = if let Err(msg) = checked {
                    // Logged as a failed call too, so the agent's mistake shows in Activity.
                    activity::traced(caller, name, &args, activity_label(name, &args), || {
                        Err(anyhow::anyhow!(msg))
                    })
                } else if is_admin {
                    activity::traced(caller, name, &args, activity_label(name, &args), || {
                        self.call_admin(caller, name, &args)
                    })
                } else if waits {
                    self.ask_owner(caller, name, &args, &why)
                } else {
                    self.call_tool_by(name, &args, caller)
                };
                match result {
                    Ok(v) => ok(id, tool_answer(v.to_string(), false)),
                    Err(e) => {
                        // Every tool error names the tool, so batched results show which failed.
                        let raw = format!("{e:#}");
                        let msg = if raw.starts_with(&format!("{name}:")) {
                            raw
                        } else {
                            format!("{name}: {raw}")
                        };
                        tracing::warn!(
                            tool = name,
                            caller = caller.actor(),
                            "MCP tool call failed: {msg}"
                        );
                        ok(id, tool_answer(msg, true))
                    }
                }
            }
            "resources/list" => ok(
                id,
                json!({"resources":[
                    {"uri":"memory://catalog","name":"Tool catalog","mimeType":"application/json","description":"Every MCP tool and what it is for"},
                    {"uri":"memory://schema","name":"Data schema","mimeType":"application/json","description":"Shape of note, folder, and graph data"},
                    {"uri":"memory://guide","name":"Agent guide","mimeType":"text/markdown","description":"How to use this server as an agent"}
                ]}),
            ),
            "resources/read" => {
                let uri = req.params.get("uri").and_then(|v| v.as_str()).unwrap_or("");
                let mime = if uri == "memory://guide" {
                    "text/markdown"
                } else {
                    "application/json"
                };
                let text = match uri {
                    "memory://catalog" => serde_json::to_string_pretty(
                        &catalog()
                            .iter()
                            .map(|t| {
                                json!({"name":t.name,"category":t.category,
                                       "description":t.description,"when":t.when,
                                       "inputSchema":t.input_schema})
                            })
                            .collect::<Vec<_>>(),
                    )
                    .unwrap_or_default(),
                    "memory://schema" => json!({
                        "note": {"path":"string","name":"string","folder":"string","content":"markdown","tags":["string"],"frontmatter":"object"},
                        "folder": {"name":"string","count":"integer","color":"hex","icon":"emoji"},
                        "graph": {"nodes":["GraphNode"],"links":[{"source":"note path","target":"note path"}]},
                        "activity": {"ts":"unix","actor":"alias","tool":"string","action":"string","path":"string"}
                    })
                    .to_string(),
                    "memory://guide" => GUIDE.to_string(),
                    _ => {
                        return err(id, -32602, format!("unknown resource: {uri}"));
                    }
                };
                ok(
                    id,
                    json!({"contents":[{"uri":uri,"mimeType":mime,"text":text}]}),
                )
            }
            other => err(id, -32601, format!("unsupported method: {other}")),
        }
    }

    /// Execute a tool on behalf of `caller`, publishing an `ai_activity` start/end pair for
    /// every call. Permissions are NOT checked here (see `handle_as`).
    pub fn call_tool_by(&self, name: &str, args: &Value, caller: &Caller) -> anyhow::Result<Value> {
        let r = self.call_tool_inner(name, args, caller);
        // The server's notice for the caller (storage almost full, say) rides on the result.
        match r {
            Ok(mut v) => {
                // Every note and folder in the answer carries the address that opens it.
                let base: Option<&str> = match caller.base_url.as_deref() {
                    Some(b) => Some(b),
                    None => links::configured_base(),
                };
                links::annotate(name, &mut v, base);
                if let (Some(note), Some(o)) =
                    (RESULT_NOTE.get().and_then(|f| f(name)), v.as_object_mut())
                {
                    o.insert("storage".into(), note);
                }
                Ok(v)
            }
            e => e,
        }
    }

    fn call_tool_inner(&self, name: &str, args: &Value, caller: &Caller) -> anyhow::Result<Value> {
        // Relay tools live in the state database, never in the vault.
        if memora_relay::is_tool(name) {
            return self.call_tool_traced(name, args, caller);
        }
        // What a write tool changes in the vault is Memora's own change, not one made outside.
        if !activity::is_read_only(name) {
            return outside::tracked(&self.db, &self.store, caller.by(), || {
                self.call_tool_traced(name, args, caller)
            });
        }
        self.call_tool_traced(name, args, caller)
    }

    fn call_tool_traced(&self, name: &str, args: &Value, caller: &Caller) -> anyhow::Result<Value> {
        activity::traced(caller, name, args, activity_label(name, args), || {
            let mut v = self.answer(name, args, caller)?;
            if NAMES_NOTES.contains(&name) {
                memora_core::privacy::lock_as(&self.store, self.view_for(caller))
                    .name_titles(&mut v);
            }
            Ok(v)
        })
    }

    fn answer(&self, name: &str, args: &Value, caller: &Caller) -> anyhow::Result<Value> {
        if memora_relay::is_tool(name) {
            return relay_tools::call(&self.relay, caller, name, args);
        }
        if name == "set_my_color" {
            return self.set_my_color(caller, args);
        }
        if name == "set_my_name" {
            return self.set_my_name(caller, args);
        }
        if matches!(name, "list_pins" | "pin" | "unpin") {
            return self.call_pins(caller, name, args);
        }
        if matches!(name, "list_outside" | "mark_seen") {
            return self.call_outside(caller, name, args);
        }
        if name == "search_memory" {
            return self.search(args, caller);
        }
        self.exec_tool(name, args, caller)
    }

    /// `search_memory`: notes, and sections of the documentation with `docs`. On a snapshot, so
    /// nobody waits for the lock meanwhile.
    fn search(&self, args: &Value, caller: &Caller) -> anyhow::Result<Value> {
        // `q` per the schema; `query` is accepted too.
        let text = |k: &str| args[k].as_str().map(str::trim).filter(|s| !s.is_empty());
        let q = text("query").or_else(|| text("q")).unwrap_or("");
        let limit = args["limit"].as_u64().map_or(12, |n| n as usize);
        let store = memora_core::privacy::lock_as(&self.store, self.view_for(caller)).snapshot();
        // As written: a space at its end may matter.
        if let Some(p) = args["pattern"].as_str().filter(|p| !p.trim().is_empty()) {
            return store
                .lines_like(p, text("folder").unwrap_or(""), limit)
                .map_err(|e| anyhow::anyhow!(e));
        }
        if q.is_empty() {
            anyhow::bail!("give q (words to find) or pattern (how a line looks)");
        }
        let mut out = serde_json::to_value(store.search(q, limit))?;
        if args["docs"] == true {
            let docs = DOCS.get().map(|f| f(q, limit.min(6)));
            if let Some(a) = out.as_array_mut() {
                a.extend(docs.unwrap_or_default());
            }
        }
        Ok(out)
    }

    /// `list_outside`, `mark_seen`: changes made in the vault folder outside Memora, under
    /// the caller's privacy view (a change that names a hidden path is neither listed nor
    /// marked).
    fn call_outside(&self, caller: &Caller, name: &str, args: &Value) -> anyhow::Result<Value> {
        let view = self.view_for(caller);
        let visible = |p: &str| view.as_ref().is_none_or(|v| v.visible(p));
        if name == "list_outside" {
            return outside::list_json(&self.db, &self.store, visible)
                .ok_or_else(|| anyhow::anyhow!(outside::BUSY));
        }
        let all = args.get("all").and_then(Value::as_bool).unwrap_or(false);
        let wanted: Vec<String> = match args.get("paths") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(a)) => a
                .iter()
                .map(|v| {
                    v.as_str()
                        .map(str::to_string)
                        .ok_or_else(|| anyhow::anyhow!("paths must be strings"))
                })
                .collect::<anyhow::Result<_>>()?,
            Some(_) => anyhow::bail!("paths must be a list of note or folder paths"),
        };
        outside::mark_json(&self.db, &self.store, &wanted, all, view.is_none(), visible)
            .map_err(|e| anyhow::anyhow!(e))
    }

    /// `list_pins`, `pin`, `unpin`: the owner's pinned notes and folders, under the
    /// caller's privacy view (hidden pins are neither listed nor changed).
    fn call_pins(&self, caller: &Caller, name: &str, args: &Value) -> anyhow::Result<Value> {
        let store = memora_core::privacy::lock_as(&self.store, self.view_for(caller));
        if name == "list_pins" {
            return Ok(pins::list_json(&self.db, &store)?);
        }
        let path = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
        if path.trim().is_empty() {
            anyhow::bail!("path is required");
        }
        let kind = args.get("kind").and_then(|v| v.as_str());
        if name == "unpin" {
            return Ok(pins::unpin_item(
                &self.db,
                &store,
                path,
                kind,
                Some(caller),
            )?);
        }
        let position = match args.get("position") {
            None | Some(Value::Null) => None,
            Some(v) => match v.as_u64() {
                Some(n) => Some(usize::try_from(n).unwrap_or(usize::MAX)),
                None => anyhow::bail!("position must be a whole number from 0"),
            },
        };
        Ok(pins::pin_item(
            &self.db,
            &store,
            path,
            kind,
            position,
            Some(caller),
        )?)
    }

    /// `set_my_name`: the caller's display alias. Names other agents (key names and
    /// aliases) or the owner already use are refused, so no one can pass as someone else.
    fn set_my_name(&self, caller: &Caller, args: &Value) -> anyhow::Result<Value> {
        let name = args
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        let me = caller.actor();
        let (keys, owner) = self
            .db
            .read(|c| Ok((memora_state::keys::list(c)?, memora_state::owner::get(c)?)))?;
        let store = memora_core::privacy::lock_as(&self.store, self.view_for(caller));
        let mut taken: Vec<String> = vec!["owner".to_string()];
        if let Some(o) = owner {
            taken.push(o.username);
            taken.push(o.display_name);
        }
        taken.extend(
            keys.into_iter()
                .filter(|k| k.id != caller.id)
                .map(|k| k.name),
        );
        for (actor, alias) in store.get_actor_aliases() {
            if actor != me {
                taken.push(actor);
                taken.extend(alias.as_str().map(str::to_string));
            }
        }
        if let Some(t) = taken
            .iter()
            .map(|t| t.trim())
            .find(|t| !t.is_empty() && t.to_lowercase() == name.to_lowercase() && *t != me)
        {
            anyhow::bail!(
                "the name {t:?} is already used by another agent or the owner; pick another"
            );
        }
        Ok(store.set_actor_alias(me, name)?)
    }

    /// `set_my_color`: the calling API key's display color.
    fn set_my_color(&self, caller: &Caller, args: &Value) -> anyhow::Result<Value> {
        if caller.perms.is_none() {
            anyhow::bail!(
                "only API keys have a display color; the owner's color is set in the web UI"
            );
        }
        let color = args.get("color").and_then(|v| v.as_str()).unwrap_or("");
        let key = self
            .db
            .write(|tx| memora_state::keys::set_color(tx, &caller.id, Some(color)))
            .map_err(|e| match e {
                memora_state::Error::Invalid { .. } => anyhow::anyhow!(
                    "color must be a hex color like #f59e0b (#rgb or #rrggbb), or '' to reset (got {color:?})"
                ),
                other => other.into(),
            })?;
        memora_core::events::hub().publish(json!({
            "type": "key_color", "actor": caller.actor(), "actor_id": caller.id, "color": key.color,
        }));
        Ok(json!({"ok": true, "id": key.id, "name": key.name, "color": key.color}))
    }

    fn exec_tool(&self, name: &str, args: &Value, caller: &Caller) -> anyhow::Result<Value> {
        let actor = caller.actor();
        // Locked for this caller: an agent's view hides its private paths everywhere.
        let store = memora_core::privacy::lock_as(&self.store, self.view_for(caller));
        // Notes this call moves to the trash remember who deleted them.
        let _by = memora_core::vault::DeletedBy::set(&caller.id, actor, caller.actor_kind());
        // Agents may not write notes another holder locked (checked under the store lock);
        // the owner is not held up by agents' locks.
        if caller.perms.is_some() {
            if let Some(why) = lock_conflict(&store, name, args, caller) {
                anyhow::bail!("{why}");
            }
        }
        // Vault commits made by this call name the caller as their author.
        let _author = memora_core::vault::CommitAuthor::set(actor);
        self.exec_on(&store, name, args, caller)
    }

    /// Run a tool on `store`, already locked and seen through the caller's view.
    fn exec_on(
        &self,
        store: &MemoryStore,
        name: &str,
        args: &Value,
        caller: &Caller,
    ) -> anyhow::Result<Value> {
        let actor = caller.actor();
        let s = |k: &str| {
            args.get(k)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        };
        let i = |k: &str, d: usize| {
            args.get(k)
                .and_then(|v| v.as_i64())
                .map(|v| v as usize)
                .unwrap_or(d)
        };
        let ops = || {
            args.get("ops")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default()
        };

        let needs = self.needs_sources(caller);
        let sources = || Sources::from_arg(args.get("sources"), needs);

        Ok(match name {
            "patch_memory" => {
                let v = store.patch_sourced(&s("path"), ops().as_slice(), &sources()?)?;
                publish_node("node_updated", actor, store, &s("path"));
                source_note(v, store, needs)
            }
            "get_stats" => serde_json::to_value(store.stats())?,
            "list_memory" if asks(args) => store.list_notes(&list_query(args, true, 50))?,
            "list_memory" => {
                // Shape: {folder: [{path, name, folder, mtime}, ...]}, keyed by full parent folder;
                // `Root` is the top level.
                let mut groups: std::collections::BTreeMap<String, Vec<Value>> = Default::default();
                for n in store.tree().into_values().flatten() {
                    let folder = match memora_core::vault::parent_folder(&n.path) {
                        "" => "Root".to_string(),
                        f => f.to_string(),
                    };
                    groups.entry(folder.clone()).or_default().push(
                        json!({"path": n.path, "name": n.name, "folder": folder, "mtime": n.mtime}),
                    );
                }
                let mut obj = serde_json::Map::new();
                for (folder, mut notes) in groups {
                    notes.sort_by_key(|n| std::cmp::Reverse(n["mtime"].as_i64().unwrap_or(0)));
                    obj.insert(folder, json!(notes));
                }
                Value::Object(obj)
            }
            "read_memory" => store.read_note_impl(&s("path"))?,
            "create_memory" => {
                let title = s("title");
                let content = args.get("content").and_then(|v| v.as_str());
                if title.trim().is_empty() {
                    anyhow::bail!("title is required");
                }
                let folder = {
                    let f = s("folder");
                    if f.trim().is_empty() {
                        "Memory".to_string()
                    } else {
                        f
                    }
                };
                let path = store.create_sourced(&title, &folder, content, &sources()?)?;
                publish_node("node_created", actor, store, &path);
                let v = with_title_notice(json!({"ok": true, "path": path}), &title, &path);
                source_note(v, store, needs)
            }
            "save_memory" => {
                let path = memora_core::vault::norm_note_path(&s("path"));
                store.save_sourced(&path, &s("content"), &sources()?)?;
                publish_node("node_updated", actor, store, &path);
                source_note(json!({"ok": true, "path": path}), store, needs)
            }
            "delete_memory" => {
                let path = memora_core::vault::norm_note_path(&s("path"));
                let id = std::path::Path::new(&path)
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                if args.get("permanent").and_then(|v| v.as_bool()) == Some(true) {
                    if !caller.is_admin() {
                        anyhow::bail!(
                            "permanent delete needs an admin key; without `permanent` the note moves to the Trash, where restore_trash can bring it back"
                        );
                    }
                    store.delete_impl(&path)?;
                    memora_core::events::hub().publish(json!({
                        "type": "node_deleted", "actor": actor, "id": id, "path": path,
                    }));
                    json!({"ok": true, "path": path, "permanent": true})
                } else {
                    let r = store.soft_delete_impl(&path)?;
                    memora_core::events::hub().publish(json!({
                        "type": "node_deleted", "actor": actor, "id": id, "path": path,
                        "trashed": true, "to": r["to"],
                    }));
                    json!({"ok": true, "path": path, "trashed": true, "to": r["to"]})
                }
            }
            "move_memory" => {
                let from = memora_core::vault::norm_note_path(&s("path"));
                let folder = match s("folder") {
                    f if f.trim().is_empty() => s("to_folder"),
                    f => f,
                };
                if folder.trim().is_empty() {
                    anyhow::bail!(
                        "folder is required: the destination folder ('Root' = top level)"
                    );
                }
                let (to, links) = store.move_note(&from, &folder)?;
                memora_core::events::hub().publish(json!({
                    "type": "node_renamed", "actor": actor,
                    "old_path": from, "node": store.node_payload(&to),
                }));
                json!({"ok": true, "from": from, "to": to, "links_updated": links})
            }
            "rename_memory" => {
                let from = s("path");
                let (to, links) = store.rename_note(&from, &s("new_name"))?;
                memora_core::events::hub().publish(json!({
                    "type": "node_renamed", "actor": actor,
                    "old_path": from, "node": store.node_payload(&to),
                }));
                json!({"ok": true, "path": to, "links_updated": links})
            }
            "search_memory" => anyhow::bail!("search_memory is handled by the server"),
            "get_graph" => {
                let g = store.graph();
                let mt = store.mtimes();
                let nodes: Vec<Value> = g
                    .nodes
                    .iter()
                    .map(|n| {
                        json!({
                            "id": n.id, "path": n.path, "folder": n.folder,
                            "color": n.color, "degree": n.degree, "tags": n.tags,
                            "mtime": mt.get(&n.path).copied().unwrap_or(0.0),
                        })
                    })
                    .collect();
                let links: Vec<Value> = g
                    .links
                    .iter()
                    .map(|l| json!({"source": l.source, "target": l.target}))
                    .collect();
                json!({"nodes": nodes, "links": links})
            }
            "broken_links" => serde_json::to_value(store.broken_links(None))?,
            "get_neighbors" => json!(store.get_neighbors_impl(&s("path"), i("depth", 1))?),
            "get_tags" => {
                // With a path: tags of that note. Without: every tag in the vault.
                let p = s("path");
                if p.is_empty() {
                    json!(store.list_tags_impl())
                } else {
                    store.get_note_tags_impl(&p)?
                }
            }
            "search_by_tag" => json!(store.search_by_tag_impl(&s("tag"), i("limit", 50))?),
            "list_folders" if asks(args) => store.list_folders_in(&list_query(args, false, 100))?,
            "list_folders" => {
                let tree = store.tree();
                let folders: Vec<Value> = tree
                    .iter()
                    .map(|(f, notes)| {
                        json!({"name": f, "count": notes.len(), "color": memora_core::color_of(&format!("{f}/x"))})
                    })
                    .collect();
                json!({"count": folders.len(), "folders": folders})
            }
            "create_folder" => {
                let mut v = store.create_folder(&s("name"))?;
                v["ok"] = json!(true);
                v
            }
            "lock_node" => {
                own_lock_name(caller, args)?;
                let ttl = match args.get("ttl") {
                    None | Some(Value::Null) => 300,
                    Some(v) => match v.as_i64() {
                        Some(n) => n,
                        None => anyhow::bail!("ttl must be 5-86400 seconds (got {v})"),
                    },
                };
                store.lock_node_impl(&s("path"), &caller.id, actor, ttl)?
            }
            "release_lock" => {
                // The owner's session may clear any lock; an agent only its own.
                let force = caller.perms.is_none();
                if !force {
                    own_lock_name(caller, args)?;
                }
                store.release_lock_impl(&s("path"), &caller.id, actor, force)?
            }
            other => match crate::tools::call_extra(
                store,
                other,
                args,
                actor,
                &self.db.state_dir().join("exchange"),
                needs,
            ) {
                Some(Ok(v)) => v,
                Some(Err(e)) => return Err(e),
                None => anyhow::bail!("unknown tool: {other}"),
            },
        })
    }
}

/// `owner` of `lock_node` / `release_lock`, when given, must name the caller: locks are
/// always taken and released in the caller's own name.
fn own_lock_name(caller: &Caller, args: &Value) -> anyhow::Result<()> {
    let owner = args
        .get("owner")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if owner.is_empty() || owner == caller.actor() || owner == caller.id {
        return Ok(());
    }
    anyhow::bail!(
        "owner must be you ({}): locks are always taken and released in your own name; leave owner out",
        caller.actor()
    )
}

/// Why `caller` may not run write tool `name` now: a note it would change is locked by
/// another holder (folder-wide tools check every lock inside their folder).
fn lock_conflict(store: &MemoryStore, name: &str, args: &Value, caller: &Caller) -> Option<String> {
    if activity::is_read_only(name) || matches!(name, "lock_node" | "release_lock") {
        return None;
    }
    let str_of = |k: &str| args.get(k).and_then(|v| v.as_str()).map(str::to_string);
    let mut paths: Vec<String> = ["path", "from", "to", "old_path", "new_path", "into"]
        .iter()
        .filter_map(|k| str_of(k))
        .filter(|p| !p.trim().is_empty())
        .collect();
    if let Some(arr) = args.get("paths").and_then(|v| v.as_array()) {
        paths.extend(arr.iter().filter_map(|v| v.as_str()).map(str::to_string));
    }
    // The note kanban_embed writes.
    if name == "kanban_embed" {
        paths.extend(str_of("note").filter(|p| !p.trim().is_empty()));
    }
    let mut folders: Vec<String> = Vec::new();
    match name {
        "delete_folder" | "rename_folder" | "move_folder" | "move_folder_contents" => {
            folders.extend(str_of("folder").filter(|f| !f.trim().is_empty()));
        }
        "bulk_delete" => folders.extend(str_of("folder").filter(|f| !f.trim().is_empty())),
        "bulk_replace"
            if !args
                .get("dry_run")
                .and_then(|v| v.as_bool())
                .unwrap_or(false) =>
        {
            folders.push(str_of("folder").unwrap_or_default());
        }
        _ => {}
    }
    store.lock_conflict(&paths, &folders, &caller.id, caller.actor())
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// First non-empty string field among `keys` (used for activity labels).
fn pick<'a>(args: &'a Value, keys: &[&str]) -> &'a str {
    for k in keys {
        if let Some(v) = args.get(*k).and_then(|v| v.as_str()) {
            if !v.is_empty() {
                return v;
            }
        }
    }
    ""
}

/// Short label for the `ai_activity` event, taken from the most relevant tool argument.
fn activity_label<'a>(name: &str, args: &'a Value) -> &'a str {
    match name {
        "search_memory" | "query_memory" | "search_by_tag" | "search_logs" | "find_similar"
        | "suggest_links" => pick(args, &["query", "q", "tag", "path"]),
        "create_memory" | "template_create" | "batch_create" => pick(args, &["title", "name"]),
        "set_folder_meta" | "get_folder_meta" | "folder_stats" | "create_folder" => {
            pick(args, &["folder", "name"])
        }
        "set_my_name" => pick(args, &["name"]),
        "kanban_embed" => pick(args, &["note", "board"]),
        "kanban_board" => pick(args, &["path", "title", "folder"]),
        "mention_agent" => pick(args, &["agent", "message"]),
        "get_events" | "get_logs" | "digest" => pick(args, &["range", "q", "folder"]),
        _ => pick(
            args,
            &[
                "path", "title", "name", "query", "tag", "q", "folder", "into", "template",
            ],
        ),
    }
}

/// Publish a node event (`node_created` / `node_updated`) to the realtime hub, with the
/// node payload so a UI can insert it without reloading the graph.
pub(crate) fn publish_node(ty: &str, actor: &str, store: &MemoryStore, path: &str) {
    if path.is_empty() {
        return;
    }
    memora_core::events::hub().publish(json!({
        "type": ty,
        "actor": actor,
        "node": store.node_payload(path),
    }));
}

/// Add `renamed_from` and `note` to a create reply when the title had to change
/// to make the file name, so the agent learns the note's real path.
pub(crate) fn with_title_notice(mut v: Value, title: &str, path: &str) -> Value {
    if let Some((from, note)) = memora_core::vault::title_notice(title, path) {
        v["renamed_from"] = json!(from);
        v["note"] = json!(note);
    }
    v
}

/// Tell an agent that must give sources when the note it wrote has none.
pub(crate) fn source_note(mut v: Value, store: &MemoryStore, needs: bool) -> Value {
    let path = v["path"].as_str().unwrap_or("");
    if needs && store.sources_of(path).is_some_and(|s| s.is_empty()) {
        v["sources_missing"] = json!("Saved, but marked as not verified: no source was given. Add them with patch_memory {path, ops: [], sources: [...]}.");
    }
    v
}

pub const GUIDE: &str = r#"# Memora: agent guide

You are connected to a markdown vault you can both read and write.

## Start here
1. `get_stats`: see how large the vault is.
2. `search_memory`: find relevant notes (supports `tag:x`).
3. `read_memory`: read their content.
4. `create_memory` / `patch_memory`: save your results.

## Identity
Every MCP connection registers an alias. All actions are tracked per alias,
so keep your alias consistent to make your activity trace easy to read.

## Rules
- Do not overwrite someone else's note without a reason.
- A bare wikilink `[[Note Name]]` picks the note of that name in the linking note's own
  folder first, then the shallowest path; write `[[Folder/Note Name]]` (or `[[/Note Name]]`
  for the root) when several notes share the name. Renames and moves rewrite links for you.
- After creating a note, mention its path in your answer.
- Notes and folders in tool answers carry `url`, the web address that opens them; give it
  when the owner wants to open a note or folder in the browser.

## Useful tools
`get_graph`, `get_neighbors`, `broken_links` for understanding how notes relate.
`get_tags`, `search_by_tag` for navigating the taxonomy.
"#;

fn unknown_tool(name: &str) -> String {
    format!("unknown tool: {name}. Call tools/list to see the tools you can use.")
}

/// Render the tool catalog as markdown for the `/tools` page; `disabled` tools are marked.
pub fn catalog_markdown(disabled: &BTreeSet<String>) -> String {
    let mut out = String::from("# MCP tool catalog\n\n");
    let mut by_cat: std::collections::BTreeMap<&str, Vec<&ToolSpec>> =
        std::collections::BTreeMap::new();
    let cat = catalog();
    for t in &cat {
        by_cat.entry(t.category).or_default().push(t);
    }
    for (c, tools) in by_cat {
        out.push_str(&format!("## {c}\n\n"));
        for t in tools {
            let off = if disabled.contains(t.name) {
                " (disabled on this server)"
            } else {
                ""
            };
            out.push_str(&format!(
                "### `{}`{}\n\n{}\n\n_{}_\n\n",
                t.name, off, t.description, t.when
            ));
        }
    }
    out
}
