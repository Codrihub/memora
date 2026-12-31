//! Tools on demand: a short list an agent always sees, and groups it opens when a job needs
//! them. The whole catalog costs an agent its description on every request; this way it pays
//! for a tool once, when it looks it up.
//!
//! Two tools carry it. `find_tools` answers with the full definition of a group, of tools by
//! name, or of the best matches for a few words. `use_tool` runs any of them. The list of
//! tools itself never changes during a conversation, so a provider's prompt cache keeps
//! working and a client that reads the list only once misses nothing.

use memora_core::near::{rank, Ranked};
use serde_json::{json, Value};

pub const FIND: &str = "find_tools";
pub const USE: &str = "use_tool";

/// What nearly every job starts with: finding, reading and writing notes.
pub const CORE: &[&str] = &[
    "search_memory",
    "read_memory",
    "list_memory",
    "list_folders",
    "create_memory",
    "save_memory",
    "patch_memory",
    "move_memory",
];

/// Every group and what it is for, in the order the index lists them.
const GROUPS: &[(&str, &str)] = &[
    ("find", "count, filter and compare notes"),
    (
        "organise",
        "rename, copy, merge, delete and write several notes",
    ),
    ("folders", "make, move, rename, sort and describe folders"),
    ("tags", "read and change tags"),
    ("links", "the graph between notes"),
    ("boards", "Kanban boards, cards and lanes"),
    ("images", "pictures"),
    ("history", "earlier versions and the Trash"),
    (
        "review",
        "to-dos, follow-ups, pins, stale notes and changes made outside Memora",
    ),
    ("chats", "earlier chats and the pages made in them"),
    ("docs", "Memora's own documentation"),
    ("sub-agents", "hand work to other models"),
    ("agents", "other agents, locks and activity"),
    ("files", "import and export"),
    ("admin", "keys, tools and server settings"),
];

/// A tool as the index and the search see it.
pub struct Entry<'a> {
    pub name: &'a str,
    pub group: &'static str,
    pub text: String,
    pub schema: &'a Value,
}

/// The group of a catalog tool, by its category and, where a category mixes jobs, its name.
pub fn group_of(name: &str, category: &str) -> &'static str {
    match name {
        "upload_image" | "list_images" => return "images",
        "digest" | "stale_detection" => return "review",
        "healthcheck" | "get_events" | "get_logs" | "search_logs" | "presence" => return "agents",
        "list_tags" | "merge_tag" | "rename_tag" => return "tags",
        _ => {}
    }
    match category {
        "folder" | "ops" => "folders",
        "tag" => "tags",
        "graph" => "links",
        "version" => "history",
        "ux" => "review",
        "relay" | "collab" | "identity" => "agents",
        "interop" => "files",
        "admin" => "admin",
        "search" | "query" => "find",
        c if c.starts_with("kanban") => "boards",
        _ => "organise",
    }
}

/// A tool with the names of its arguments, required ones first and marked: enough to call a
/// plain one without guessing.
fn signature(e: &Entry) -> String {
    let required = |name: &str| {
        e.schema["required"]
            .as_array()
            .is_some_and(|r| r.iter().any(|v| v == name))
    };
    let names = e.schema["properties"].as_object();
    let (must, may): (Vec<&String>, Vec<&String>) = names
        .into_iter()
        .flat_map(|p| p.keys())
        .partition(|k| required(k));
    let args: Vec<String> = must
        .into_iter()
        .map(|k| format!("{k}*"))
        .chain(may.into_iter().cloned())
        .collect();
    format!("{}({})", e.name, args.join(", "))
}

/// One line per group with its tools, for the description of `find_tools`.
pub fn index(entries: &[Entry]) -> String {
    GROUPS
        .iter()
        .filter_map(|(group, about)| {
            let names: Vec<String> = entries
                .iter()
                .filter(|e| e.group == *group)
                .map(signature)
                .collect();
            (!names.is_empty()).then(|| format!("- {group} ({about}): {}", names.join(", ")))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The description of `find_tools` for these entries.
pub fn find_text(entries: &[Entry]) -> String {
    format!(
        "More tools, by group, each with the only arguments it takes (* marks a required one). Run them with {USE}. \
Look a tool up here first unless its arguments speak for themselves: by name when you can (a whole group is long), \
by group to see all of it, or by describing the job in a few words. Look each tool up once: its definition stays \
valid for the conversation.\n{}",
        index(entries)
    )
}

pub fn find_schema() -> Value {
    json!({
        "type": "object",
        "properties": {"what": {"type": "string", "description": "Tool names separated by commas, one group name, or a few words about the job"}},
        "required": ["what"],
        "additionalProperties": false
    })
}

pub fn use_text() -> String {
    format!("Run a tool found with {FIND}. It works exactly like calling the tool itself.")
}

/// `text`: the arguments travel as JSON text, which every model provider accepts; otherwise as
/// an object.
pub fn use_schema(text: bool) -> Value {
    let arguments = if text {
        json!({"type": "string", "description": "The tool's arguments as a JSON object, e.g. {\"path\": \"Plan.md\"}"})
    } else {
        json!({"type": "object", "additionalProperties": true, "description": "The tool's arguments, as its definition says"})
    };
    json!({
        "type": "object",
        "properties": {"name": {"type": "string", "description": "The tool's name"}, "arguments": arguments},
        "required": ["name"],
        "additionalProperties": false
    })
}

/// The tool and arguments inside a `use_tool` call. Arguments sent as text are read as JSON.
pub fn unwrap(args: &Value) -> Result<(String, Value), String> {
    let name = args["name"].as_str().unwrap_or("").trim();
    if name.is_empty() || name == USE || name == FIND {
        return Err(format!(
            "{USE}: name is the tool to run. {FIND} lists them."
        ));
    }
    let inner = match &args["arguments"] {
        Value::Null => json!({}),
        Value::String(s) if s.trim().is_empty() => json!({}),
        Value::String(s) => serde_json::from_str(s)
            .map_err(|e| format!("{USE}: arguments is not valid JSON ({e})."))?,
        v => v.clone(),
    };
    if !inner.is_object() {
        return Err(format!("{USE}: arguments must be a JSON object."));
    }
    // Wrapped twice: the arguments are the call of the same tool once more.
    let again = inner["name"] == name
        && inner
            .as_object()
            .is_some_and(|o| o.keys().all(|k| k == "name" || k == "arguments"));
    if again {
        return match &inner["arguments"] {
            Value::Null => Ok((name.to_string(), json!({}))),
            _ => unwrap(&inner),
        };
    }
    Ok((name.to_string(), inner))
}

/// Most tools a search in words answers with.
const MATCHES: usize = 5;

/// The definitions `what` asks for: a group, tools by name, or the best matches for its words.
pub fn find(entries: &[Entry], what: &str) -> Result<Value, String> {
    let what = what.trim().to_lowercase();
    let words: Vec<&str> = what
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|w| !w.is_empty())
        .collect();
    let named: Vec<&Entry> = entries.iter().filter(|e| words.contains(&e.name)).collect();
    let group: Vec<&Entry> = entries.iter().filter(|e| e.group == what).collect();
    let hits = if !group.is_empty() {
        group
    } else if !named.is_empty() {
        named
    } else {
        best(entries, &what)
    };
    if hits.is_empty() {
        return Err(format!(
            "No tool matches. The groups and their tools:\n{}",
            index(entries)
        ));
    }
    let tools: Vec<Value> = hits
        .iter()
        .map(|e| json!({"name": e.name, "description": e.text, "arguments": brief(e.schema)}))
        .collect();
    Ok(json!({ "tools": tools }))
}

/// A tool's arguments in few words: `{"path*": "string: The note's path"}`, a star on the
/// required ones. An argument with a structure of its own keeps its schema.
fn brief(schema: &Value) -> Value {
    let required: Vec<&str> = schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mut out = serde_json::Map::new();
    for (name, spec) in schema["properties"].as_object().into_iter().flatten() {
        let star = if required.contains(&name.as_str()) {
            "*"
        } else {
            ""
        };
        out.insert(format!("{name}{star}"), words(spec));
    }
    Value::Object(out)
}

fn words(spec: &Value) -> Value {
    let items = &spec["items"];
    if spec["properties"].is_object() || items["properties"].is_object() {
        return spec.clone();
    }
    let kind = spec["type"].as_str().unwrap_or("any");
    let mut text = match (items["type"].as_str(), spec["enum"].as_array()) {
        (Some(of), _) => format!("{kind} of {of}"),
        (_, Some(list)) => list
            .iter()
            .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_string))
            .collect::<Vec<_>>()
            .join(" | "),
        _ => kind.to_string(),
    };
    if let Some(d) = spec.get("default") {
        text.push_str(&format!(" (default {d})"));
    }
    if let Some(d) = spec["description"].as_str() {
        text.push_str(": ");
        text.push_str(d);
    }
    json!(text)
}

/// The tools that `what` is about, ranked and forgiving as the search of notes and of the
/// documentation: a word in the name counts more than one in the text.
fn best<'a, 'b>(entries: &'b [Entry<'a>], what: &str) -> Vec<&'b Entry<'a>> {
    let names: Vec<String> = entries.iter().map(|e| e.name.replace('_', " ")).collect();
    let parts: Vec<[(f64, &str); 2]> = entries
        .iter()
        .zip(&names)
        .map(|(e, name)| [(3.0, name.as_str()), (1.0, &e.text)])
        .collect();
    let texts: Vec<Ranked> = parts.iter().map(|parts| Ranked { parts }).collect();
    let found = rank(&texts, what).into_iter().take(MATCHES);
    found.map(|(i, _)| &entries[i]).collect()
}

/// About how many tokens a tool costs in a request: its words, its schema (JSON packs about
/// three characters to a token) and what a provider wraps around it.
pub fn weight(name: &str, text: &str, schema: &Value) -> i64 {
    (name.len() + text.len()) as i64 / 4 + schema.to_string().len() as i64 / 3 + 12
}

#[cfg(test)]
mod tests {
    use super::*;

    type Tool = (String, &'static str, String, Value);

    fn all() -> Vec<Tool> {
        crate::catalog()
            .into_iter()
            .map(|t| {
                (
                    t.name.to_string(),
                    group_of(t.name, t.category),
                    t.description.to_string(),
                    t.input_schema,
                )
            })
            .collect()
    }

    fn entries(all: &[Tool]) -> Vec<Entry<'_>> {
        all.iter()
            .map(|(name, group, text, schema)| Entry {
                name,
                group,
                text: text.clone(),
                schema,
            })
            .collect()
    }

    fn names(v: &Value) -> Vec<&str> {
        v["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect()
    }

    #[test]
    fn every_tool_is_in_the_index_and_every_core_tool_exists() {
        let a = all();
        let index = index(&entries(&a));
        for (name, group, ..) in &a {
            assert!(GROUPS.iter().any(|(g, _)| g == group), "{name}: {group}");
            assert!(index.contains(&format!("{name}(")), "{name} is not listed");
        }
        // Its arguments with it, the required ones first.
        assert!(index.contains("get_history(path*, limit)"), "{index}");
        for c in CORE {
            assert!(a.iter().any(|(n, ..)| n == c), "{c} is not in the catalog");
        }
    }

    #[test]
    fn finds_by_group_by_name_and_by_words() {
        let a = all();
        let e = entries(&a);
        let boards = find(&e, "boards").unwrap();
        assert!(names(&boards).contains(&"kanban_add_card"));
        let two = find(&e, "add_tags, get_history").unwrap();
        assert_eq!(names(&two).len(), 2);
        let words = find(&e, "restore something from the trash").unwrap();
        assert!(names(&words).contains(&"restore_trash"));
        assert!(names(&words).len() <= MATCHES);
        let path = &two["tools"][0]["arguments"]["path*"];
        assert!(path.as_str().unwrap().starts_with("string"), "{two}");
        // A list of objects keeps its shape.
        let batch = find(&e, "batch_create").unwrap();
        assert!(
            batch["tools"][0]["arguments"]["notes"]["items"].is_object()
                || batch["tools"][0]["arguments"]["notes*"]["items"].is_object()
        );
        assert!(find(&e, "zzz").unwrap_err().contains("boards"));
    }

    #[test]
    fn unwraps_arguments_as_an_object_or_as_text() {
        let want = ("pin".to_string(), json!({"path": "A.md"}));
        let object = json!({"name": "pin", "arguments": {"path": "A.md"}});
        let text = json!({"name": "pin", "arguments": "{\"path\": \"A.md\"}"});
        assert_eq!(unwrap(&object).unwrap(), want);
        assert_eq!(unwrap(&text).unwrap(), want);
        assert_eq!(unwrap(&json!({"name": "pin"})).unwrap().1, json!({}));
        for bad in [
            json!({}),
            json!({"name": USE}),
            json!({"name": "pin", "arguments": "{"}),
            json!({"name": "pin", "arguments": [1]}),
        ] {
            assert!(unwrap(&bad).is_err(), "{bad}");
        }
    }
}
