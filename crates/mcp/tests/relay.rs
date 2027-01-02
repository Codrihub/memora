//! Relay tools as agents see them: server-derived identity, target resolution, claim/reply
//! roundtrip, argument limits, depth cap and bounded waiting.

use memora_core::MemoryStore;
use memora_gateway::{KeyPermissions, ToolGrant};
use memora_mcp::{Caller, McpServer, RpcRequest};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const RELAY_TOOLS: [&str; 6] = [
    "list_agents",
    "ask",
    "check_inbox",
    "reply",
    "get_reply",
    "cancel",
];

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("memora-relay-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("vault/Notes")).unwrap();
    std::fs::create_dir_all(dir.join("state")).unwrap();
    std::fs::write(dir.join("vault/Notes/Ideas.md"), "# Ideas\n").unwrap();
    dir
}

fn server(dir: &Path) -> McpServer {
    let store = MemoryStore::new(dir.join("vault").to_string_lossy().to_string());
    let db = memora_state::Db::open(&dir.join("state")).unwrap();
    memora_mcp::sync_catalog(&db).unwrap();
    let srv = McpServer::new(Arc::new(Mutex::new(store)), db);
    srv.db()
        .write(|tx| {
            for (i, (id, name)) in [
                ("k_a", "full-agent"),
                ("k_b", "other-agent"),
                ("k_c", "third-agent"),
            ]
            .iter()
            .enumerate()
            {
                memora_state::keys::create(
                    tx,
                    &memora_state::keys::NewApiKey {
                        id: id.to_string(),
                        name: name.to_string(),
                        hash: format!("{:064x}", i + 1),
                        prefix: format!("mem_{i}x"),
                        scopes: memora_state::keys::Scope::default_set(),
                        tools: memora_state::keys::ToolGrant::All,
                    },
                    1,
                )?;
            }
            memora_state::owner::set_owner(
                tx,
                "alice",
                "$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$aGFzaEE",
                1,
            )
        })
        .unwrap();
    srv
}

fn perms() -> KeyPermissions {
    KeyPermissions {
        enabled: true,
        scopes: ["mcp", "read", "write"]
            .iter()
            .map(|s| s.to_string())
            .collect(),
        tools: ToolGrant::All,
    }
}

fn agent(id: &str, name: &str) -> Caller {
    Caller::key(id, perms(), None).named(name)
}

fn a() -> Caller {
    agent("k_a", "full-agent")
}

fn b() -> Caller {
    agent("k_b", "other-agent")
}

fn c() -> Caller {
    agent("k_c", "third-agent")
}

fn owner() -> Caller {
    Caller::full("alice")
}

/// `(is_error, text)` of a tools/call.
fn call(srv: &McpServer, caller: &Caller, name: &str, args: Value) -> (bool, String) {
    let req = RpcRequest {
        jsonrpc: Some("2.0".into()),
        id: Some(json!(1)),
        method: "tools/call".into(),
        params: json!({"name": name, "arguments": args}),
    };
    let r = serde_json::to_value(srv.handle_as(&req, caller)).unwrap();
    assert!(r.get("error").is_none(), "{name}: unexpected RPC error {r}");
    let text = r["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    (r["result"]["isError"] == true, text)
}

fn ok(srv: &McpServer, caller: &Caller, name: &str, args: Value) -> Value {
    let (e, t) = call(srv, caller, name, args);
    assert!(!e, "{name}: {t}");
    serde_json::from_str(&t).unwrap_or(Value::String(t))
}

fn fails(srv: &McpServer, caller: &Caller, name: &str, args: Value) -> String {
    let (e, t) = call(srv, caller, name, args.clone());
    assert!(e, "{name} {args} should fail: {t}");
    t
}

fn listed_names(srv: &McpServer, caller: &Caller) -> Vec<String> {
    let req = RpcRequest {
        jsonrpc: Some("2.0".into()),
        id: Some(json!(1)),
        method: "tools/list".into(),
        params: json!({}),
    };
    let r = serde_json::to_value(srv.handle_as(&req, caller)).unwrap();
    r["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect()
}

/// What an agent reads when a tool call is refused: refusals arrive either as an RPC error or
/// as `isError` in the result, and both read the same to the agent.
fn refusal(srv: &McpServer, caller: &Caller, name: &str, args: Value) -> String {
    let req = RpcRequest {
        jsonrpc: Some("2.0".into()),
        id: Some(json!(1)),
        method: "tools/call".into(),
        params: json!({"name": name, "arguments": args}),
    };
    let r = serde_json::to_value(srv.handle_as(&req, caller)).unwrap();
    if let Some(e) = r.get("error") {
        return e["message"].as_str().unwrap_or_default().to_string();
    }
    assert_eq!(r["result"]["isError"], true, "{name} was not refused: {r}");
    r["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

#[test]
fn relay_tools_are_server_identified_and_require_api_key() {
    let dir = scratch("ident");
    let srv = server(&dir);
    let names = listed_names(&srv, &a());
    for t in RELAY_TOOLS {
        assert!(
            names.iter().any(|n| n == t),
            "tools/list lacks {t}: {names:?}"
        );
    }

    let t = fails(&srv, &owner(), "list_agents", json!({}));
    assert!(t.contains("API-key"), "{t}");

    let t = fails(
        &srv,
        &a(),
        "ask",
        json!({"to": "k_b", "message": "hi", "from": "k_b"}),
    );
    assert!(t.contains("unknown argument") && t.contains("from"), "{t}");

    ok(&srv, &a(), "ask", json!({"to": "k_b", "message": "hi"}));
    let inbox = ok(&srv, &b(), "check_inbox", json!({}));
    assert_eq!(
        inbox["items"][0]["from"],
        json!({"id": "k_a", "name": "full-agent"})
    );
}

#[test]
fn relay_roundtrip_via_mcp_tools() {
    let dir = scratch("roundtrip");
    let srv = server(&dir);
    let asked = ok(&srv, &a(), "ask", json!({"to": "k_b", "message": "hello"}));
    let id = asked["id"].as_str().unwrap().to_string();

    let inbox = ok(&srv, &b(), "check_inbox", json!({}));
    let item = &inbox["items"][0];
    assert_eq!(item["id"], id.as_str());
    let token = item["claim_token"].as_str().unwrap().to_string();
    let replied = ok(
        &srv,
        &b(),
        "reply",
        json!({"request_id": &id, "claim_token": &token, "status": "answered", "message": "world"}),
    );
    assert_eq!(replied["status"], "answered");

    let got = ok(&srv, &a(), "get_reply", json!({"request_id": &id}));
    assert_eq!(got["status"], "answered");
    assert_eq!(got["reply"], "world");
    // The recipient may read it too.
    let got_b = ok(&srv, &b(), "get_reply", json!({"request_id": &id}));
    assert_eq!(got_b["reply"], "world");

    let t = fails(&srv, &c(), "get_reply", json!({"request_id": &id}));
    assert!(t.contains("not found"), "{t}");
    let t = fails(&srv, &c(), "cancel", json!({"request_id": &id}));
    assert!(t.contains("not found"), "{t}");

    let second = ok(&srv, &a(), "ask", json!({"to": "k_b", "message": "later"}));
    let second_id = second["id"].as_str().unwrap().to_string();
    let cancelled = ok(&srv, &a(), "cancel", json!({"request_id": &second_id}));
    assert_eq!(cancelled["status"], "cancelled");

    let t = fails(
        &srv,
        &b(),
        "reply",
        json!({"request_id": &id, "claim_token": &token, "status": "answered", "message": "again"}),
    );
    assert!(t.contains("claimed") || t.contains("answered"), "{t}");
}

#[test]
fn ask_idempotency_key_is_optional_and_sender_scoped() {
    let dir = scratch("idempotency");
    let srv = server(&dir);
    let first = ok(
        &srv,
        &a(),
        "ask",
        json!({"to": "k_b", "message": "original", "idempotency_key": " retry-1 "}),
    );
    let first_id = first["id"].as_str().unwrap().to_string();

    let retry = ok(
        &srv,
        &a(),
        "ask",
        json!({"to": "k_c", "message": "changed", "idempotency_key": "retry-1"}),
    );
    assert_eq!(retry["id"], first_id);
    assert_eq!(retry["to"]["id"], "k_b");
    let row = srv
        .db()
        .read(|conn| memora_state::relay::get(conn, &first_id))
        .unwrap()
        .unwrap();
    assert_eq!(row.body, "original");
    assert_eq!(row.idempotency_key.as_deref(), Some("retry-1"));

    let from_b = ok(
        &srv,
        &b(),
        "ask",
        json!({"to": "k_a", "message": "from b", "idempotency_key": "retry-1"}),
    );
    assert_ne!(from_b["id"], first_id);

    let unkeyed_1 = ok(
        &srv,
        &a(),
        "ask",
        json!({"to": "k_b", "message": "unkeyed"}),
    );
    let unkeyed_2 = ok(
        &srv,
        &a(),
        "ask",
        json!({"to": "k_b", "message": "unkeyed"}),
    );
    assert_ne!(unkeyed_1["id"], unkeyed_2["id"]);

    fails(
        &srv,
        &a(),
        "ask",
        json!({"to": "k_b", "message": "blank key", "idempotency_key": ""}),
    );
    fails(
        &srv,
        &a(),
        "ask",
        json!({"to": "k_b", "message": "long key", "idempotency_key": "x".repeat(129)}),
    );
}

#[test]
fn ask_risk_fields_validate_and_check_inbox_exposes_policy_metadata() {
    let dir = scratch("risk");
    let srv = server(&dir);
    let held = ok(
        &srv,
        &a(),
        "ask",
        json!({
            "to": "k_b",
            "message": "unknown task",
            "kind": "task",
            "action": "custom"
        }),
    );
    assert_eq!(held["policy_risk"], "high");
    assert_eq!(held["needs_approval"], true);
    assert_eq!(
        ok(&srv, &b(), "check_inbox", json!({}))["items"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let got = ok(&srv, &a(), "get_reply", json!({"request_id": held["id"]}));
    assert_eq!(got["kind"], "task");
    assert_eq!(got["needs_approval"], true);

    for (field, value) in [
        ("kind", json!("other")),
        ("risk_hint", json!("critical")),
        ("action", json!("Deploy")),
        ("action", json!("x".repeat(65))),
    ] {
        let mut args = json!({"to": "k_b", "message": "invalid"});
        args[field] = value;
        let t = fails(&srv, &a(), "ask", args);
        assert!(!t.is_empty());
    }

    let event = ok(
        &srv,
        &a(),
        "ask",
        json!({"to": "k_c", "message": "one-way update", "kind": "event"}),
    );
    assert_eq!(event["kind"], "event");
    let inbox = ok(&srv, &c(), "check_inbox", json!({}));
    assert_eq!(inbox["items"][0]["id"], event["id"]);
    assert_eq!(inbox["items"][0]["claim_token"], Value::Null);
    assert_eq!(inbox["items"][0]["kind"], "event");
    assert_eq!(inbox["items"][0]["status"], "answered");
    assert_eq!(
        ok(&srv, &a(), "get_reply", json!({"request_id": event["id"]}))["status"],
        "answered"
    );
}

#[test]
fn relay_mcp_arguments_and_identity_are_enforced() {
    let dir = scratch("identity");
    let srv = server(&dir);

    let t = fails(&srv, &a(), "ask", json!({"to": "k_b"}));
    assert!(t.contains("message"), "{t}");

    let t = fails(
        &srv,
        &a(),
        "ask",
        json!({"to": "k_b", "message": "hi", "wait_seconds": 99}),
    );
    assert!(t.contains("wait_seconds"), "{t}");
    let t = fails(&srv, &b(), "check_inbox", json!({"wait_seconds": 21}));
    assert!(t.contains("wait_seconds"), "{t}");

    // Identity comes from the key, not the display name or a session id.
    let disguised = Caller::key("k_a", perms(), None)
        .named("other-agent")
        .in_session(Some("sess-1"));
    let asked = ok(
        &srv,
        &disguised,
        "ask",
        json!({"to": "k_b", "message": "who am i"}),
    );
    let id = asked["id"].as_str().unwrap().to_string();
    let row = srv
        .db()
        .read(|conn| memora_state::relay::get(conn, &id))
        .unwrap()
        .unwrap();
    assert_eq!(row.from_key, "k_a");
    assert_eq!(row.from_session.as_deref(), Some("sess-1"));
    let got = ok(&srv, &a(), "get_reply", json!({"request_id": &id}));
    assert_eq!(got["id"], id.as_str());

    // An owner/browser caller is not an agent and cannot cancel.
    let t = fails(&srv, &owner(), "cancel", json!({"request_id": &id}));
    assert!(t.contains("API-key"), "{t}");
}

#[test]
fn relay_reply_rejects_wrong_and_stale_claim_tokens() {
    let dir = scratch("tokens");
    let srv = server(&dir);
    let asked = ok(&srv, &a(), "ask", json!({"to": "k_b", "message": "hold"}));
    let id = asked["id"].as_str().unwrap().to_string();
    let inbox = ok(&srv, &b(), "check_inbox", json!({}));
    let token = inbox["items"][0]["claim_token"]
        .as_str()
        .unwrap()
        .to_string();

    // Wrong token while claimed leaves the request claimed and unanswered.
    let t = fails(
        &srv,
        &b(),
        "reply",
        json!({"request_id": &id, "claim_token": "c_wrong", "status": "answered", "message": "nope"}),
    );
    assert!(t.contains("claim"), "{t}");
    let got = ok(&srv, &a(), "get_reply", json!({"request_id": &id}));
    assert_eq!(got["status"], "claimed");

    // Another claim after the lease expires invalidates the old token.
    let later = memora_state::now() + 121;
    srv.db()
        .write(|tx| {
            memora_state::relay::sweep(tx, later, 3)?;
            memora_state::relay::claim_next(tx, "k_b", "c_new", 120, later)?;
            Ok(())
        })
        .unwrap();
    let t = fails(
        &srv,
        &b(),
        "reply",
        json!({"request_id": &id, "claim_token": &token, "status": "answered", "message": "stale"}),
    );
    assert!(t.contains("claim"), "{t}");
    let got = ok(&srv, &a(), "get_reply", json!({"request_id": &id}));
    assert_eq!(got["status"], "claimed");
    assert_eq!(got["reply"], Value::Null);

    ok(
        &srv,
        &b(),
        "reply",
        json!({"request_id": &id, "claim_token": "c_new", "status": "answered", "message": "fresh"}),
    );
    let got = ok(&srv, &a(), "get_reply", json!({"request_id": &id}));
    assert_eq!(got["reply"], "fresh");
}

#[test]
fn relay_depth_and_wait_through_tools() {
    let dir = scratch("depth");
    let srv = Arc::new(server(&dir));
    let actors = [a(), b(), c()];
    let r0 = ok(
        &srv,
        &actors[0],
        "ask",
        json!({"to": "k_b", "message": "level 0"}),
    );
    let mut prev = r0["id"].as_str().unwrap().to_string();
    // depth 0..=4 are allowed: walk a->b->c->a->b->c with parent_id.
    for level in 1..=4usize {
        let recipient = &actors[level % 3];
        let inbox = ok(&srv, recipient, "check_inbox", json!({}));
        let item = inbox["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|it| it["id"] == prev.as_str())
            .unwrap_or_else(|| panic!("level {level}: parent {prev} not claimed"));
        assert_eq!(item["depth"], level - 1);
        let token = item["claim_token"].as_str().unwrap();
        ok(
            &srv,
            recipient,
            "reply",
            json!({"request_id": &prev, "claim_token": token, "status": "answered", "message": "carry on"}),
        );
        let next_to = actors[(level + 1) % 3].id.clone();
        let asked = ok(
            &srv,
            recipient,
            "ask",
            json!({"to": next_to, "message": "next", "parent_id": &prev}),
        );
        let row = srv
            .db()
            .read(|conn| memora_state::relay::get(conn, asked["id"].as_str().unwrap()))
            .unwrap()
            .unwrap();
        assert_eq!(row.depth, level as i64);
        assert_eq!(row.root_id.as_deref(), Some(r0["id"].as_str().unwrap()));
        prev = asked["id"].as_str().unwrap().to_string();
    }
    // prev has depth 4 and belongs to actors[(4 % 3 + 1) % 3] = c; one more ask is refused.
    let inbox = ok(&srv, &c(), "check_inbox", json!({}));
    assert_eq!(inbox["items"][0]["id"], prev.as_str());
    let t = fails(
        &srv,
        &c(),
        "ask",
        json!({"to": "k_a", "message": "one too deep", "parent_id": &prev}),
    );
    assert!(t.contains("depth limit"), "{t}");

    // Bounded wait: a reply in time comes back from ask itself.
    let responder = srv.clone();
    let handle = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(200));
        let inbox = ok(&responder, &b(), "check_inbox", json!({}));
        let item = inbox["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|it| it["body"] == "ping")
            .expect("ping not claimed");
        ok(
            &responder,
            &b(),
            "reply",
            json!({
                "request_id": item["id"],
                "claim_token": item["claim_token"],
                "status": "answered",
                "message": "pong"
            }),
        );
    });
    let replied = ok(
        &srv,
        &a(),
        "ask",
        json!({"to": "k_b", "message": "ping", "wait_seconds": 5}),
    );
    handle.join().unwrap();
    assert_eq!(replied["status"], "answered");
    assert_eq!(replied["reply"], "pong");
}

#[test]
fn check_inbox_long_poll_claims_a_request_after_it_arrives() {
    let dir = scratch("inbox-wait");
    let srv = Arc::new(server(&dir));
    let sender = srv.clone();
    let handle = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(200));
        ok(
            &sender,
            &a(),
            "ask",
            json!({"to": "k_b", "message": "wake up"}),
        )
    });

    let inbox = ok(&srv, &b(), "check_inbox", json!({"wait_seconds": 2}));
    handle.join().unwrap();
    assert_eq!(inbox["items"].as_array().unwrap().len(), 1);
    assert_eq!(inbox["items"][0]["body"], "wake up");
    assert_eq!(inbox["items"][0]["attempts"], 1);
}

#[test]
fn relay_tools_are_in_presets_groups_and_scopes() {
    for read in ["list_agents", "get_reply"] {
        assert_eq!(memora_mcp::required_scope(read), None, "{read}");
    }
    for write in ["ask", "check_inbox", "reply", "cancel"] {
        assert_eq!(memora_mcp::required_scope(write), Some("write"), "{write}");
    }
    let presets = memora_mcp::key_presets();
    let tools = |name: &str| -> Vec<String> {
        presets
            .iter()
            .find(|p| p.name == name)
            .unwrap()
            .tools
            .as_ref()
            .unwrap()
            .iter()
            .map(|s| s.to_string())
            .collect()
    };
    let reader = tools("reader");
    for t in ["list_agents", "get_reply"] {
        assert!(reader.iter().any(|n| n == t), "reader lacks {t}");
    }
    assert!(!reader.iter().any(|n| n == "ask"));
    assert!(!reader.iter().any(|n| n == "check_inbox"));
    let notes = tools("notes");
    for t in RELAY_TOOLS {
        assert!(notes.iter().any(|n| n == t), "notes lacks {t}");
    }
    let kanban = tools("kanban");
    for t in RELAY_TOOLS {
        assert!(!kanban.iter().any(|n| n == t), "kanban has {t}");
    }

    let reader_key = Caller::key(
        "k_reader",
        KeyPermissions {
            enabled: true,
            scopes: ["mcp", "read"].iter().map(|s| s.to_string()).collect(),
            tools: ToolGrant::All,
        },
        None,
    )
    .named("reader");
    let dir = scratch("presets");
    let srv = server(&dir);
    let names = listed_names(&srv, &reader_key);
    assert!(!names.iter().any(|n| n == "check_inbox"), "{names:?}");
    assert!(!names.iter().any(|n| n == "ask"), "{names:?}");
}

/// An ask-first key holds no `write` scope. Relay needs `write` both to be a target
/// (`relay_keys` filters on it) and to call `check_inbox`/`reply`, so such a key can neither be
/// sent a request nor take one and leave it half-answered: every path is refused before a claim
/// token exists, while its read tools keep working. (In the reviewed snapshot `check_inbox` was
/// still a read tool, which is exactly how an ask-first key could claim but never answer.)
#[test]
fn ask_first_key_is_refused_inbox_and_reply_and_is_not_a_relay_target() {
    let dir = scratch("ask-first");
    let srv = server(&dir);
    srv.db()
        .write(|tx| {
            memora_state::keys::create(
                tx,
                &memora_state::keys::NewApiKey {
                    id: "k_d".to_string(),
                    name: "ask-first-agent".to_string(),
                    hash: format!("{:064x}", 4),
                    prefix: "mem_4x".to_string(),
                    scopes: [
                        memora_state::keys::Scope::Mcp,
                        memora_state::keys::Scope::Read,
                    ]
                    .into(),
                    tools: memora_state::keys::ToolGrant::All,
                },
                1,
            )?;
            memora_state::settings::set_ask_first(tx, "k_d", true)?;
            Ok(())
        })
        .unwrap();
    let d = Caller::key(
        "k_d",
        KeyPermissions {
            enabled: true,
            scopes: ["mcp", "read"].iter().map(|s| s.to_string()).collect(),
            tools: ToolGrant::All,
        },
        None,
    )
    .named("ask-first-agent");

    // Not a relay target: a key without `write` scope cannot be sent a request at all,
    // so nothing ever waits on it half-answered.
    let t = refusal(
        &srv,
        &a(),
        "ask",
        json!({"to": "k_d", "message": "please handle"}),
    );
    assert!(t.contains("agent not found"), "{t}");

    // And it cannot take or answer a request itself: refused before any claim token exists.
    let t = refusal(&srv, &d, "check_inbox", json!({}));
    assert!(t.contains("asks before it changes anything"), "{t}");
    let t = refusal(
        &srv,
        &d,
        "reply",
        json!({
            "request_id": "r_never",
            "claim_token": "never-issued",
            "status": "answered",
            "message": "x"
        }),
    );
    assert!(t.contains("asks before it changes anything"), "{t}");

    // The tools it does have still answer.
    ok(&srv, &d, "list_agents", json!({}));

    // Relay between ordinary keys is unaffected.
    let asked = ok(&srv, &a(), "ask", json!({"to": "k_b", "message": "hi"}));
    assert_eq!(asked["status"], "queued");
}
