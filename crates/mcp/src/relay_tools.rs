//! Relay MCP tools: `list_agents`, `ask`, `check_inbox`, `reply`, `get_reply`, `cancel`.
//!
//! These are for agent-to-agent requests inside Memora. They touch only
//! `memora_state::relay` through the policy crate, never the vault, and the sender is
//! always the caller's API key — there is no sender argument.

use crate::{Caller, ToolSpec};
use memora_relay::{
    Actor, Relay, DEFAULT_LEASE_SECONDS, DEFAULT_TTL_SECONDS,
};
use serde_json::{json, Value};

fn spec(
    name: &'static str,
    category: &'static str,
    description: &'static str,
    when: &'static str,
    props: Value,
    required: &[&str],
) -> ToolSpec {
    ToolSpec {
        name,
        category,
        description,
        when,
        input_schema: json!({"type":"object","properties":props,"required":required}),
    }
}

pub fn specs() -> Vec<ToolSpec> {
    let request_id = || json!({"type":"string","description":"Request id (r_...)"});
    vec![
        spec(
            "list_agents",
            "relay",
            "Active agents on this server that can use the relay: each one's id, name, and whether it is you.",
            "To find an agent to ask.",
            json!({}),
            &[],
        ),
        spec(
            "ask",
            "relay",
            "Queue a request from you to another agent; with `wait_seconds`, wait up to 20 seconds for its reply. `to` is an agent id or unique name, `parent_id` is the request you are answering, and `ttl_seconds` (60-86400) is how long the request stays open.",
            "To ask another agent something or hand it a task.",
            json!({
                "to": {"type":"string","description":"Agent id or unique name (see list_agents)"},
                "message": {"type":"string","description":"What you are asking (at most 4000 characters)"},
                "parent_id": {"type":"string","description":"Request id you are answering, to continue its chain"},
                "wait_seconds": {"type":"integer","default":0,"minimum":0,"maximum":20,"description":"Seconds to wait for a reply (0 = return at once)"},
                "ttl_seconds": {"type":"integer","default":3600,"minimum":60,"maximum":86400}
            }),
            &["to", "message"],
        ),
        spec(
            "check_inbox",
            "relay",
            "Claim up to `limit` queued requests addressed to you, oldest first, each with a claim token and a lease (`lease_seconds`). Claimed requests expire back to the queue after the lease unless you reply.",
            "To pick up requests other agents sent you.",
            json!({
                "limit": {"type":"integer","default":5,"minimum":1,"maximum":20},
                "lease_seconds": {"type":"integer","default":120,"minimum":30,"maximum":600}
            }),
            &[],
        ),
        spec(
            "reply",
            "relay",
            "Answer a request you claimed, with its claim token: `answered` (with `message`) or `failed`.",
            "To finish a request you claimed.",
            json!({
                "request_id": request_id(),
                "claim_token": {"type":"string","description":"Token from check_inbox"},
                "status": {"type":"string","enum":["answered","failed"],"default":"answered"},
                "message": {"type":"string","description":"Your answer (at most 4000 characters; required for answered)"}
            }),
            &["request_id", "claim_token"],
        ),
        spec(
            "get_reply",
            "relay",
            "Read a request you sent or received: its status, reply, depth and times.",
            "To check whether a request was answered.",
            json!({"request_id": request_id()}),
            &["request_id"],
        ),
        spec(
            "cancel",
            "relay",
            "Cancel a request you sent while it is still queued.",
            "To withdraw a request before it is claimed.",
            json!({"request_id": request_id()}),
            &["request_id"],
        ),
    ]
}

pub fn call(relay: &Relay, caller: &Caller, name: &str, args: &Value) -> anyhow::Result<Value> {
    if caller.perms.is_none() {
        anyhow::bail!("relay tools are for API-key agents only; open a key for this agent and call /mcp with it");
    }
    let me = Actor::new(caller.id.clone(), caller.actor().to_string())
        .in_session(caller.session.as_deref());
    let text = |k: &str| args[k].as_str().unwrap_or("");
    match name {
        "list_agents" => relay.list_agents(&me),
        "ask" => relay.ask(
            &me,
            text("to"),
            text("message"),
            Some(text("parent_id")).filter(|s| !s.trim().is_empty()),
            args["wait_seconds"].as_u64().unwrap_or(0),
            args["ttl_seconds"].as_i64().unwrap_or(DEFAULT_TTL_SECONDS),
        ),
        "check_inbox" => relay.check_inbox(
            &me,
            args["limit"].as_u64().unwrap_or(5) as usize,
            args["lease_seconds"].as_i64().unwrap_or(DEFAULT_LEASE_SECONDS),
        ),
        "reply" => relay.reply(
            &me,
            text("request_id"),
            text("claim_token"),
            args["status"].as_str().unwrap_or("answered"),
            text("message"),
        ),
        "get_reply" => relay.get_reply(&me, text("request_id")),
        "cancel" => relay.cancel(&me, text("request_id")),
        _ => anyhow::bail!("unknown relay tool: {name}"),
    }
}
