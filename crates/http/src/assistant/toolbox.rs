//! Mnemo's tools on demand: the ones nearly every reply needs are always there, the rest is
//! opened by group (see `memora_mcp::toolset`). A tool run through `use_tool` is checked,
//! shown and stored under its own name; only the model sees the detour it wrote.

use super::providers::{ToolCall, ToolDef};
use memora_mcp::toolset::{self, Entry};
use memora_state::assistant::Store;
use serde_json::{json, Value};

pub(crate) use toolset::FIND;

/// The preference: `false` sends every tool with every request.
pub(crate) const ON_DEMAND: &str = "tools_on_demand";

/// Mnemo's own tools that stay in sight beside [`toolset::CORE`].
const CORE: &[&str] = &[
    super::SHOW_ITEMS,
    super::ANSWER_MESSAGE,
    super::ASK_OWNER,
    super::UPDATE_PLAN,
    super::CURRENT_TIME,
    super::owner::REMEMBER,
    super::roles::ASK_MAIN,
];

pub(crate) fn on_demand(store: &Store) -> bool {
    store
        .prefs()
        .unwrap_or_default()
        .get(ON_DEMAND)
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

fn is_core(name: &str) -> bool {
    toolset::CORE.contains(&name) || CORE.contains(&name)
}

fn group(name: &str) -> &'static str {
    match name {
        "list_chats"
        | "search_chats"
        | "read_chat"
        | "list_artifacts"
        | "read_artifact"
        | super::schedule_log::LOG_TOOL => "chats",
        "search_docs" | "read_docs" => "docs",
        "delegate" | "agents" => "sub-agents",
        "view_image" | "place_image" | "describe_image" | "generate_image" => "images",
        super::owner::UPDATE | super::owner::FORGET => "chats",
        _ => memora_mcp::catalog()
            .iter()
            .find(|t| t.name == name)
            .map_or("find", |t| toolset::group_of(t.name, t.category)),
    }
}

fn entries(tools: &[ToolDef]) -> Vec<Entry<'_>> {
    tools
        .iter()
        .filter(|t| !is_core(&t.name))
        .map(|t| Entry {
            name: &t.name,
            group: group(&t.name),
            text: t.description.clone(),
            schema: &t.parameters,
        })
        .collect()
}

/// The tools to send: the core ones and the two that open the rest.
pub(crate) fn short(tools: &[ToolDef]) -> Vec<ToolDef> {
    let rest = entries(tools);
    let mut out: Vec<ToolDef> = tools.iter().filter(|t| is_core(&t.name)).cloned().collect();
    if rest.is_empty() {
        return out;
    }
    out.push(ToolDef {
        name: FIND.into(),
        description: toolset::find_text(&rest),
        parameters: toolset::find_schema(),
    });
    out.push(ToolDef {
        name: toolset::USE.into(),
        description: toolset::use_text(),
        parameters: toolset::use_schema(true),
    });
    out
}

/// Answer a `find_tools` call from the tools this chat has.
pub(crate) fn find(tools: &[ToolDef], args: &Value) -> Result<Value, String> {
    toolset::find(&entries(tools), args["what"].as_str().unwrap_or(""))
}

/// The call the model meant: a `use_tool` call becomes the call of the tool inside it. One
/// that cannot be read stays as it is and is answered with what is wrong.
pub(crate) fn meant(c: ToolCall) -> ToolCall {
    if c.name != toolset::USE {
        return c;
    }
    match toolset::unwrap(&c.arguments) {
        Ok((name, arguments)) => ToolCall {
            id: c.id,
            name,
            arguments,
            via: true,
        },
        Err(_) => c,
    }
}

/// The call as the model wrote it, for its history.
pub(crate) fn written(c: ToolCall) -> ToolCall {
    if !c.via {
        return c;
    }
    ToolCall {
        id: c.id,
        name: toolset::USE.into(),
        arguments: json!({"name": c.name, "arguments": c.arguments.to_string()}),
        via: false,
    }
}

/// What is wrong with a `use_tool` call that [`meant`] could not read.
pub(crate) fn unreadable(c: &ToolCall) -> Option<String> {
    (c.name == toolset::USE).then(|| {
        toolset::unwrap(&c.arguments)
            .err()
            .unwrap_or_else(|| "not a tool call".into())
    })
}

/// The call with numbers and yes or no sent as text read as what the tool takes.
pub(crate) fn read(tools: &[ToolDef], c: &ToolCall) -> ToolCall {
    let mut c = c.clone();
    if let Some(t) = tools.iter().find(|t| t.name == c.name) {
        memora_mcp::read_args(&t.parameters, &mut c.arguments);
    }
    c
}

/// Check the arguments of a tool the model only knows from its definition, so a slip comes
/// back with the arguments it takes.
pub(crate) fn check(tools: &[ToolDef], c: &ToolCall) -> Result<(), String> {
    match tools.iter().find(|t| c.via && t.name == c.name) {
        Some(t) => memora_mcp::check_args(&t.name, &t.parameters, &c.arguments),
        None => Ok(()),
    }
}

pub(crate) fn weight(t: &ToolDef) -> i64 {
    toolset::weight(&t.name, &t.description, &t.parameters)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str, arguments: Value) -> ToolCall {
        ToolCall {
            id: "c1".into(),
            name: name.into(),
            arguments,
            via: false,
        }
    }

    #[test]
    fn a_call_through_use_tool_reads_as_the_tool_and_goes_back_as_written() {
        let raw = json!({"name": "pin", "arguments": "{\"path\":\"A.md\"}"});
        let c = meant(call("use_tool", raw.clone()));
        assert_eq!(
            (c.name.as_str(), &c.arguments["path"]),
            ("pin", &json!("A.md"))
        );
        assert!(c.via);
        let back = written(c);
        assert_eq!((back.name.as_str(), back.arguments), ("use_tool", raw));
        // Wrapped twice, as some models do.
        for inner in [
            json!({"name": "pin", "arguments": "{\"path\":\"A.md\"}"}),
            json!({"name": "pin", "arguments": {"path": "A.md"}}),
        ] {
            let c = meant(call("use_tool", json!({"name": "pin", "arguments": inner})));
            assert_eq!(c.arguments, json!({"path": "A.md"}));
        }
        let bare = meant(call(
            "use_tool",
            json!({"name": "pin", "arguments": {"name": "pin"}}),
        ));
        assert_eq!(bare.arguments, json!({}));
        // A direct call passes through both ways.
        let direct = written(meant(call("read_memory", json!({"path": "A.md"}))));
        assert_eq!(direct.name, "read_memory");
        let broken = meant(call("use_tool", json!({"name": "pin", "arguments": "{"})));
        assert!(unreadable(&broken).unwrap().contains("valid JSON"));
    }

    #[test]
    fn the_short_list_keeps_the_core_and_names_the_rest() {
        let tool = |name: &str| ToolDef {
            name: name.into(),
            description: "Does it.".into(),
            parameters: json!({"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}),
        };
        let all: Vec<ToolDef> = ["read_memory", "ask_owner", "pin", "delegate"]
            .map(tool)
            .to_vec();
        let short = short(&all);
        let names: Vec<&str> = short.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(
            names,
            ["read_memory", "ask_owner", "find_tools", "use_tool"]
        );
        assert!(short[2].description.contains("sub-agents"));
        assert!(find(&all, &json!({"what": "pin"})).unwrap()["tools"][0]["arguments"].is_object());
        let mut c = meant(call("use_tool", json!({"name": "pin", "arguments": "{}"})));
        assert!(check(&all, &c).unwrap_err().contains("path"));
        let count = [ToolDef {
            parameters: json!({"type": "object", "properties": {"n": {"type": "integer"}, "deep": {"type": "boolean"}, "q": {"type": "string"}}}),
            ..tool("count")
        }];
        let sent = call("count", json!({"n": "25", "deep": "true", "q": "7"}));
        assert_eq!(
            read(&count, &sent).arguments,
            json!({"n": 25, "deep": true, "q": "7"})
        );
        let odd = call("count", json!({"n": "many"}));
        assert_eq!(read(&count, &odd).arguments, odd.arguments);
        // Only a tool the model never saw in full is checked here.
        c.via = false;
        assert!(check(&all, &c).is_ok());
    }
}
