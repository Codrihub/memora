//! Relay policy crate: target resolution, limits, parent chains, claim/reply roundtrip
//! and bounded waiting, all against a temporary state database.

use memora_relay::{Actor, Relay};
use memora_state::keys::{KeyPatch, NewApiKey, Scope, ToolGrant};
use memora_state::{Db, Transaction};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::time::Duration;

fn add_key(
    tx: &Transaction<'_>,
    id: &str,
    name: &str,
    scopes: BTreeSet<Scope>,
    n: u64,
    enabled: bool,
) {
    memora_state::keys::create(
        tx,
        &NewApiKey {
            id: id.to_string(),
            name: name.to_string(),
            hash: format!("{:064x}", n),
            prefix: format!("mem_{n}x"),
            scopes,
            tools: ToolGrant::All,
        },
        1,
    )
    .unwrap();
    if !enabled {
        memora_state::keys::update(
            tx,
            id,
            &KeyPatch {
                enabled: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
    }
}

fn setup() -> (Db, Relay) {
    let db = Db::open_temp().unwrap();
    db.write(|tx| {
        add_key(tx, "k_a", "full-agent", Scope::default_set(), 1, true);
        add_key(tx, "k_b", "other-agent", Scope::default_set(), 2, true);
        add_key(tx, "k_c", "third-agent", Scope::default_set(), 3, true);
        add_key(tx, "k_off", "off-agent", Scope::default_set(), 4, false);
        add_key(
            tx,
            "k_nomcp",
            "no-mcp",
            [Scope::Read].into_iter().collect(),
            5,
            true,
        );
        Ok(())
    })
    .unwrap();
    let relay = Relay::new(db.clone());
    (db, relay)
}

fn a() -> Actor {
    Actor::new("k_a", "full-agent")
}

fn b() -> Actor {
    Actor::new("k_b", "other-agent")
}

fn c() -> Actor {
    Actor::new("k_c", "third-agent")
}

#[test]
fn list_agents_lists_enabled_relay_capable_keys() {
    let (_db, relay) = setup();
    let v = relay.list_agents(&a()).unwrap();
    assert_eq!(
        v,
        json!({
            "agents": [
                {"id": "k_a", "name": "full-agent", "self": true},
                {"id": "k_b", "name": "other-agent", "self": false},
                {"id": "k_c", "name": "third-agent", "self": false}
            ]
        })
    );
}

#[test]
fn list_agents_and_ask_honor_tool_grants_and_global_switches() {
    let (db, relay) = setup();
    // A key restricted to unrelated tools cannot take part in the relay.
    db.write(|tx| {
        memora_state::tools::sync_catalog(tx, &["get_stats"])?;
        add_key(
            tx,
            "k_limited",
            "limited-agent",
            Scope::default_set(),
            6,
            true,
        );
        memora_state::keys::update(
            tx,
            "k_limited",
            &KeyPatch {
                tools: Some(ToolGrant::Only(
                    ["get_stats".to_string()].into_iter().collect(),
                )),
                ..Default::default()
            },
        )
        .unwrap();
        Ok(())
    })
    .unwrap();
    let v = relay.list_agents(&a()).unwrap();
    let ids: Vec<&str> = v["agents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["id"].as_str().unwrap())
        .collect();
    assert!(!ids.contains(&"k_limited"), "{ids:?}");
    let err = relay
        .ask(&a(), "k_limited", "hi", None, 0, 3600)
        .unwrap_err()
        .to_string();
    assert!(err.contains("agent not found"), "{err}");

    // Read-only keys (no write scope) cannot reply, so they are not targets either.
    db.write(|tx| {
        add_key(
            tx,
            "k_ro",
            "read-only",
            [Scope::Mcp, Scope::Read].into_iter().collect(),
            7,
            true,
        );
        Ok(())
    })
    .unwrap();
    let v = relay.list_agents(&a()).unwrap();
    let ids: Vec<&str> = v["agents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["id"].as_str().unwrap())
        .collect();
    assert!(!ids.contains(&"k_ro"), "{ids:?}");
    let err = relay
        .ask(&a(), "k_ro", "hi", None, 0, 3600)
        .unwrap_err()
        .to_string();
    assert!(err.contains("agent not found"), "{err}");

    // A globally disabled relay tool stops every agent from taking part.
    db.write(|tx| {
        memora_state::tools::sync_catalog(tx, &["check_inbox", "reply"])?;
        memora_state::tools::set_enabled(tx, "check_inbox", false, 1)
    })
    .unwrap();
    assert_eq!(relay.list_agents(&a()).unwrap(), json!({"agents": []}));
    let err = relay
        .ask(&a(), "k_b", "hi", None, 0, 3600)
        .unwrap_err()
        .to_string();
    assert!(err.contains("agent not found"), "{err}");
}

#[test]
fn ask_resolves_target_by_id_or_unique_name_and_rejects_bad_targets() {
    let (_db, relay) = setup();
    let v = relay.ask(&a(), "k_b", "hi", None, 0, 3600).unwrap();
    assert_eq!(v["status"], "queued");
    assert_eq!(v["reply"], Value::Null);
    assert_eq!(v["to"], json!({"id": "k_b", "name": "other-agent"}));
    let id = v["id"].as_str().unwrap();
    assert!(id.starts_with("r_"), "id was {id}");

    let v = relay
        .ask(&a(), "Other-Agent", "hi again", None, 0, 3600)
        .unwrap();
    assert_eq!(v["to"], json!({"id": "k_b", "name": "other-agent"}));

    let err = relay
        .ask(&a(), "nobody", "hi", None, 0, 3600)
        .unwrap_err()
        .to_string();
    assert!(err.contains("agent not found"), "{err}");

    let err = relay
        .ask(&a(), "off-agent", "hi", None, 0, 3600)
        .unwrap_err()
        .to_string();
    assert!(err.contains("agent not found"), "{err}");

    let err = relay
        .ask(&a(), "no-mcp", "hi", None, 0, 3600)
        .unwrap_err()
        .to_string();
    assert!(err.contains("agent not found"), "{err}");

    let err = relay
        .ask(&a(), "full-agent", "hi", None, 0, 3600)
        .unwrap_err()
        .to_string();
    assert!(err.contains("cannot ask yourself"), "{err}");

    let err = relay
        .ask(&a(), "k_a", "hi", None, 0, 3600)
        .unwrap_err()
        .to_string();
    assert!(err.contains("cannot ask yourself"), "{err}");

    // A second enabled key with the same name makes the name ambiguous.
    let db = memora_state::Db::open_temp().unwrap();
    let relay = Relay::new(db.clone());
    db.write(|tx| {
        add_key(tx, "k_a", "full-agent", Scope::default_set(), 1, true);
        add_key(tx, "k_b", "other-agent", Scope::default_set(), 2, true);
        add_key(tx, "k_dup", "other-agent", Scope::default_set(), 3, true);
        Ok(())
    })
    .unwrap();
    let err = relay
        .ask(&a(), "other-agent", "hi", None, 0, 3600)
        .unwrap_err()
        .to_string();
    assert!(err.contains("ambiguous"), "{err}");
    assert!(err.contains("k_b") && err.contains("k_dup"), "{err}");
}

#[test]
fn idempotent_asks_return_the_original_and_allow_reuse_after_cancel() {
    let (db, relay) = setup();
    let first = relay
        .ask_with_idempotency(&a(), "k_b", "original", Some(" retry "), None, 0, 3600)
        .unwrap();
    let first_id = first["id"].as_str().unwrap().to_string();

    let retry = relay
        .ask_with_idempotency(&a(), "k_c", "changed", Some("retry"), None, 0, 3600)
        .unwrap();
    assert_eq!(retry["id"], first_id);
    assert_eq!(retry["to"]["id"], "k_b");
    let stored = db
        .read(|conn| memora_state::relay::get(conn, &first_id))
        .unwrap()
        .unwrap();
    assert_eq!(stored.body, "original");
    assert_eq!(stored.idempotency_key.as_deref(), Some("retry"));
    assert_eq!(
        db.read(|conn| memora_state::relay::list(conn, None, 10))
            .unwrap()
            .len(),
        1
    );

    let other_sender = relay
        .ask_with_idempotency(&b(), "k_a", "from b", Some("retry"), None, 0, 3600)
        .unwrap();
    assert_ne!(other_sender["id"], first_id);

    relay.cancel(&a(), &first_id).unwrap();
    let after_cancel = relay
        .ask_with_idempotency(&a(), "k_b", "again", Some("retry"), None, 0, 3600)
        .unwrap();
    let after_cancel_id = after_cancel["id"].as_str().unwrap().to_string();
    assert_ne!(after_cancel_id, first_id);

    let expired_at = memora_state::now() - 1;
    db.write(|tx| {
        tx.execute(
            "UPDATE relay_request SET expires_at = ?1 WHERE id = ?2",
            (expired_at, after_cancel_id.as_str()),
        )?;
        Ok(())
    })
    .unwrap();
    let after_expiry = relay
        .ask_with_idempotency(
            &a(),
            "k_b",
            "retry after expiry",
            Some("retry"),
            None,
            0,
            3600,
        )
        .unwrap();
    assert_ne!(after_expiry["id"], after_cancel_id);
    assert_eq!(
        db.read(|conn| memora_state::relay::get(conn, &after_cancel_id))
            .unwrap()
            .unwrap()
            .status,
        memora_state::relay::Status::Expired
    );

    let unkeyed_1 = relay.ask(&a(), "k_b", "unkeyed", None, 0, 3600).unwrap();
    let unkeyed_2 = relay.ask(&a(), "k_b", "unkeyed", None, 0, 3600).unwrap();
    assert_ne!(unkeyed_1["id"], unkeyed_2["id"]);
}

#[test]
fn idempotency_key_is_trimmed_and_validated_by_character_count() {
    let (_db, relay) = setup();
    let blank = relay
        .ask_with_idempotency(&a(), "k_b", "hello", Some(" \t "), None, 0, 3600)
        .unwrap_err()
        .to_string();
    assert!(blank.contains("must not be empty"), "{blank}");

    let too_long = "😀".repeat(129);
    let err = relay
        .ask_with_idempotency(&a(), "k_b", "hello", Some(&too_long), None, 0, 3600)
        .unwrap_err()
        .to_string();
    assert!(err.contains("128 characters"), "{err}");

    let accepted = "😀".repeat(128);
    let asked = relay
        .ask_with_idempotency(&a(), "k_b", "hello", Some(&accepted), None, 0, 3600)
        .unwrap();
    assert_eq!(asked["status"], "queued");
}

#[test]
fn limits_reject_long_body_deep_chain_self_and_full_queue() {
    let (db, relay) = setup();
    let err = relay
        .ask(&a(), "k_b", "   ", None, 0, 3600)
        .unwrap_err()
        .to_string();
    assert_eq!(err, "message is required");

    let too_long = "😀".repeat(4001);
    let err = relay
        .ask(&a(), "k_b", &too_long, None, 0, 3600)
        .unwrap_err()
        .to_string();
    assert!(err.contains("4000"), "{err}");
    let exact = "😀".repeat(4000);
    assert_eq!(
        relay.ask(&a(), "k_b", &exact, None, 0, 3600).unwrap()["status"],
        "queued"
    );

    let err = relay
        .ask(&a(), "k_b", "hi", None, 21, 3600)
        .unwrap_err()
        .to_string();
    assert!(err.contains("wait_seconds"), "{err}");
    for bad_ttl in [59, 86401] {
        let err = relay
            .ask(&a(), "k_b", "hi", None, 0, bad_ttl)
            .unwrap_err()
            .to_string();
        assert!(err.contains("ttl_seconds"), "{bad_ttl}: {err}");
    }
    // Boundary TTLs are accepted.
    relay.ask(&a(), "k_b", "hi", None, 0, 60).unwrap();
    relay.ask(&a(), "k_b", "hi", None, 0, 86400).unwrap();

    // Queue cap: 20 queued per sender, measured on a fresh database.
    let db2 = memora_state::Db::open_temp().unwrap();
    db2.write(|tx| {
        add_key(tx, "k_a", "full-agent", Scope::default_set(), 1, true);
        add_key(tx, "k_b", "other-agent", Scope::default_set(), 2, true);
        Ok(())
    })
    .unwrap();
    let relay2 = Relay::new(db2.clone());
    for i in 0..20 {
        relay2
            .ask(&a(), "k_b", &format!("m{i}"), None, 0, 3600)
            .unwrap_or_else(|e| panic!("ask {i} failed: {e}"));
    }
    let err = relay2
        .ask(&a(), "k_b", "one too many", None, 0, 3600)
        .unwrap_err()
        .to_string();
    assert!(err.contains("too many open queued requests"), "{err}");

    // Depth limit: depth 0..=4 are allowed, depth 5 is refused.
    let db3 = memora_state::Db::open_temp().unwrap();
    db3.write(|tx| {
        add_key(tx, "k_a", "full-agent", Scope::default_set(), 1, true);
        add_key(tx, "k_b", "other-agent", Scope::default_set(), 2, true);
        add_key(tx, "k_c", "third-agent", Scope::default_set(), 3, true);
        Ok(())
    })
    .unwrap();
    let relay3 = Relay::new(db3.clone());
    let actors = [a(), b(), c()];
    let r0 = relay3.ask(&a(), "k_b", "level 0", None, 0, 3600).unwrap();
    let mut prev = r0["id"].as_str().unwrap().to_string();
    // Walk a->b->c->a->b->c, each caller claiming the parent it answers.
    for level in 1..=4usize {
        let recipient = &actors[level % 3];
        let items = relay3.check_inbox(recipient, 5, 120, 0).unwrap();
        let item = items["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|it| it["id"] == prev.as_str())
            .unwrap_or_else(|| panic!("level {level}: parent {prev} not claimed"));
        assert_eq!(item["depth"], level - 1);
        let token = item["claim_token"].as_str().unwrap();
        relay3
            .reply(recipient, &prev, token, "answered", "carry on")
            .unwrap();
        let next_to = actors[(level + 1) % 3].id.as_str();
        let asked = relay3
            .ask(recipient, next_to, "next", Some(&prev), 0, 3600)
            .unwrap();
        let row = db3
            .read(|conn| memora_state::relay::get(conn, asked["id"].as_str().unwrap()))
            .unwrap()
            .unwrap();
        assert_eq!(row.depth, level as i64);
        assert_eq!(row.root_id.as_deref(), Some(r0["id"].as_str().unwrap()));
        prev = asked["id"].as_str().unwrap().to_string();
    }
    // prev now has depth 4 and belongs to actors[4 % 3 + 1] = k_c.
    let items = relay3.check_inbox(&c(), 5, 120, 0).unwrap();
    assert_eq!(items["items"][0]["id"], prev.as_str());
    let err = relay3
        .ask(&c(), "k_a", "one too deep", Some(&prev), 0, 3600)
        .unwrap_err()
        .to_string();
    assert!(err.contains("depth limit"), "{err}");
    let _ = db;
}

#[test]
fn parent_id_sets_depth_and_root_and_only_for_claimed_recipient() {
    let (db, relay) = setup();
    let r1 = relay.ask(&a(), "k_b", "first", None, 0, 3600).unwrap();
    let r1_id = r1["id"].as_str().unwrap().to_string();
    let row = db
        .read(|conn| memora_state::relay::get(conn, &r1_id))
        .unwrap()
        .unwrap();
    assert_eq!(row.depth, 0);
    assert_eq!(row.root_id.as_deref(), Some(r1_id.as_str()));

    let inbox = relay.check_inbox(&b(), 5, 120, 0).unwrap();
    assert_eq!(inbox["items"][0]["id"], r1_id.as_str());

    let r2 = relay
        .ask(&b(), "k_c", "follow up", Some(&r1_id), 0, 3600)
        .unwrap();
    let r2_id = r2["id"].as_str().unwrap();
    let row2 = db
        .read(|conn| memora_state::relay::get(conn, r2_id))
        .unwrap()
        .unwrap();
    assert_eq!(row2.depth, 1);
    assert_eq!(row2.root_id.as_deref(), Some(r1_id.as_str()));

    let err = relay
        .ask(&a(), "k_c", "not mine", Some(&r1_id), 0, 3600)
        .unwrap_err()
        .to_string();
    assert!(err.contains("parent_id not found"), "{err}");

    let err = relay
        .ask(&b(), "k_c", "missing", Some("r_nope"), 0, 3600)
        .unwrap_err()
        .to_string();
    assert!(err.contains("parent_id not found"), "{err}");
}

#[test]
fn two_agents_claim_queued_once_and_reply_roundtrip() {
    let (_db, relay) = setup();
    let r1 = relay.ask(&a(), "k_b", "one", None, 0, 3600).unwrap();
    let r2 = relay.ask(&a(), "k_b", "two", None, 0, 3600).unwrap();
    let r1_id = r1["id"].as_str().unwrap().to_string();
    let r2_id = r2["id"].as_str().unwrap().to_string();

    let claimed = relay.check_inbox(&b(), 5, 120, 0).unwrap();
    let items = claimed["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["id"], r1_id.as_str());
    assert_eq!(items[1]["id"], r2_id.as_str());
    for (item, body) in items.iter().zip(["one", "two"]) {
        assert_eq!(item["from"], json!({"id": "k_a", "name": "full-agent"}));
        assert_eq!(item["body"], body);
        assert_eq!(item["depth"], 0);
        assert_eq!(item["attempts"], 1);
        let token = item["claim_token"].as_str().unwrap();
        assert!(token.starts_with("c_"), "token was {token}");
        assert!(item["lease_expires_at"].as_i64().unwrap() > 0);
    }
    let tok1 = items[0]["claim_token"].as_str().unwrap().to_string();
    let tok2 = items[1]["claim_token"].as_str().unwrap().to_string();

    assert_eq!(
        relay.check_inbox(&c(), 5, 120, 0).unwrap(),
        json!({"items": []})
    );

    assert_eq!(
        relay
            .reply(&b(), &r1_id, &tok1, "answered", "done")
            .unwrap(),
        json!({"id": r1_id, "status": "answered"})
    );

    let got = relay.get_reply(&a(), &r1_id).unwrap();
    assert_eq!(got["id"], r1_id.as_str());
    assert_eq!(got["status"], "answered");
    assert_eq!(got["reply"], "done");
    assert_eq!(got["from"], json!({"id": "k_a", "name": "full-agent"}));
    assert_eq!(got["to"], json!({"id": "k_b", "name": "other-agent"}));
    assert_eq!(got["depth"], 0);
    assert!(got["created_at"].as_i64().unwrap() > 0);
    assert!(got["expires_at"].as_i64().unwrap() > 0);
    assert!(got["answered_at"].as_i64().unwrap() > 0);

    for err in [
        relay.get_reply(&c(), &r1_id).unwrap_err().to_string(),
        relay.cancel(&c(), &r1_id).unwrap_err().to_string(),
    ] {
        assert!(err.contains("request not found"), "{err}");
    }

    let err = relay
        .reply(&b(), &r2_id, "wrong", "answered", "nope")
        .unwrap_err()
        .to_string();
    assert!(err.contains("claim token does not match"), "{err}");

    assert_eq!(
        relay.reply(&b(), &r2_id, &tok2, "failed", "").unwrap(),
        json!({"id": r2_id, "status": "failed"})
    );
    let got2 = relay.get_reply(&a(), &r2_id).unwrap();
    assert_eq!(got2["status"], "failed");
    assert_eq!(got2["reply"], Value::Null);

    for (limit, lease) in [(0usize, 120i64), (21, 120), (5, 20), (5, 601)] {
        let err = relay
            .check_inbox(&b(), limit, lease, 0)
            .unwrap_err()
            .to_string();
        let expected = if limit == 0 || limit == 21 {
            "limit must be 1-20"
        } else {
            "lease_seconds must be 30-600"
        };
        assert_eq!(err, expected, "limit {limit} lease {lease}");
    }
    let err = relay.check_inbox(&b(), 5, 120, 21).unwrap_err().to_string();
    assert_eq!(err, "wait_seconds must be 0-20");

    let err = relay
        .reply(&b(), &r1_id, &tok1, "bogus", "hi")
        .unwrap_err()
        .to_string();
    assert_eq!(err, "status must be answered or failed");
    let err = relay
        .reply(&b(), &r1_id, &tok1, "answered", "  ")
        .unwrap_err()
        .to_string();
    assert_eq!(err, "message is required");
}

#[test]
fn ask_waits_and_returns_reply_when_it_arrives() {
    let (_db, relay) = setup();
    let responder = relay.clone();
    let handle = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(200));
        let inbox = responder.check_inbox(&b(), 5, 120, 0).unwrap();
        let item = &inbox["items"][0];
        let id = item["id"].as_str().unwrap().to_string();
        let token = item["claim_token"].as_str().unwrap().to_string();
        responder
            .reply(&b(), &id, &token, "answered", "pong")
            .unwrap();
    });

    let replied = relay.ask(&a(), "k_b", "ping", None, 5, 3600).unwrap();
    handle.join().unwrap();
    assert_eq!(replied["status"], "answered");
    assert_eq!(replied["reply"], "pong");
    assert!(replied["id"].as_str().unwrap().starts_with("r_"));

    let unanswered = relay
        .ask(&a(), "k_b", "no one answers", None, 1, 3600)
        .unwrap();
    assert_eq!(unanswered["status"], "queued");
    assert_eq!(unanswered["reply"], Value::Null);
}

#[test]
fn check_inbox_waits_until_a_request_arrives() {
    let (_db, relay) = setup();
    let sender = relay.clone();
    let handle = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        sender.ask(&a(), "k_b", "wake up", None, 0, 3600).unwrap();
    });

    let inbox = relay.check_inbox(&b(), 5, 120, 2).unwrap();
    handle.join().unwrap();
    assert_eq!(inbox["items"].as_array().unwrap().len(), 1);
    assert_eq!(inbox["items"][0]["body"], "wake up");
    assert_eq!(inbox["items"][0]["attempts"], 1);
}

#[test]
fn check_inbox_wait_timeout_returns_empty_without_claiming_other_agents_requests() {
    let (_db, relay) = setup();
    relay.ask(&a(), "k_c", "not for b", None, 0, 3600).unwrap();

    let inbox = relay.check_inbox(&b(), 5, 120, 1).unwrap();
    assert_eq!(inbox, json!({"items": []}));

    let other_inbox = relay.check_inbox(&c(), 5, 120, 0).unwrap();
    assert_eq!(other_inbox["items"][0]["body"], "not for b");
    assert_eq!(other_inbox["items"][0]["attempts"], 1);
}

#[test]
fn crashed_claim_recovers_after_lease_expiry_without_duplicate_reply() {
    // Acceptance scenario (owner review): agent claims (ACK), crashes before replying,
    // the lease expires, the agent returns and reclaims the same request, then replies
    // exactly once. The stale claim token from the crashed attempt must not reply.
    let (db, relay) = setup();
    let asked = relay.ask(&a(), "k_b", "recover me", None, 0, 3600).unwrap();
    let id = asked["id"].as_str().unwrap().to_string();

    let inbox1 = relay.check_inbox(&b(), 5, 30, 0).unwrap();
    assert_eq!(inbox1["items"].as_array().unwrap().len(), 1);
    let token1 = inbox1["items"][0]["claim_token"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(inbox1["items"][0]["attempts"], 1);
    // Crash: no reply happens; the lease lapses and the sweep requeues the row.
    let future = memora_state::now() + 31;
    db.write(|tx| memora_state::relay::sweep(tx, future, 3))
        .unwrap();

    // Agent returns and reclaims the same request with a fresh token.
    let inbox2 = relay.check_inbox(&b(), 5, 120, 0).unwrap();
    assert_eq!(inbox2["items"].as_array().unwrap().len(), 1);
    assert_eq!(inbox2["items"][0]["id"], id);
    assert_eq!(inbox2["items"][0]["attempts"], 2);
    let token2 = inbox2["items"][0]["claim_token"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(token1, token2);

    // The crashed attempt's token can no longer answer; the fresh token replies once.
    assert!(relay
        .reply(&b(), &id, &token1, "answered", "stale")
        .is_err());
    relay
        .reply(&b(), &id, &token2, "answered", "recovered")
        .unwrap();
    assert!(relay
        .reply(&b(), &id, &token2, "answered", "duplicate")
        .is_err());

    // No duplicate delivery remains, and the asker sees the single reply.
    let inbox3 = relay.check_inbox(&b(), 5, 120, 0).unwrap();
    assert_eq!(inbox3, json!({"items": []}));
    let got = relay.get_reply(&a(), &id).unwrap();
    assert_eq!(got["status"], "answered");
    assert_eq!(got["reply"], "recovered");
}

#[test]
fn owner_requests_resolves_names_counts_and_hides_claim_tokens() {
    let (db, relay) = setup();
    let asked = relay
        .ask(&a(), "other-agent", "ping", None, 0, 3600)
        .unwrap();
    let id = asked["id"].as_str().unwrap().to_string();
    let inbox = relay.check_inbox(&b(), 5, 120, 0).unwrap();
    let token = inbox["items"][0]["claim_token"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(inbox["items"][0]["id"], id);

    // A queued row past its TTL is swept to `expired` before listing.
    let now = memora_state::now();
    db.write(|tx| {
        memora_state::relay::insert(
            tx,
            &memora_state::relay::NewRequest {
                id: "r_old",
                from_key: "k_a",
                to_key: "k_b",
                from_session: None,
                body: "old",
                depth: 0,
                root_id: None,
                expires_at: now - 1,
                idempotency_key: None,
                kind: "ask",
                risk_hint: None,
                policy_risk: None,
                needs_approval: false,
                action: None,
            },
            now - 10,
        )?;
        Ok(())
    })
    .unwrap();

    let listed = relay.owner_requests(None, 100).unwrap();
    let text = listed.to_string();
    assert!(!text.contains(&token), "claim token must never be listed");
    assert!(listed["requests"][0].get("claim_token").is_none());
    let rows = listed["requests"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let claimed = rows.iter().find(|r| r["id"] == id.as_str()).unwrap();
    assert_eq!(claimed["status"], "claimed");
    assert_eq!(claimed["from"]["name"], "full-agent");
    assert_eq!(claimed["to"]["name"], "other-agent");
    assert_eq!(claimed["body"], "ping");
    assert_eq!(claimed["reply"], Value::Null);
    assert_eq!(claimed["attempts"], 1);
    assert_eq!(listed["counts"]["all"], 2);
    assert_eq!(listed["counts"]["claimed"], 1);
    assert_eq!(listed["counts"]["expired"], 1);
    assert_eq!(listed["counts"]["queued"], 0);

    let only_expired = relay.owner_requests(Some("expired"), 100).unwrap();
    assert_eq!(only_expired["requests"].as_array().unwrap().len(), 1);
    assert_eq!(only_expired["requests"][0]["id"], "r_old");
    assert_eq!(only_expired["counts"]["all"], 2);
    assert!(relay.owner_requests(Some("bogus"), 100).is_err());
    assert!(relay.owner_requests(None, 0).is_err());
    assert!(relay.owner_requests(None, 501).is_err());
}

#[test]
fn owner_cancel_only_cancels_queued_and_reports_missing_or_conflict() {
    let (_db, relay) = setup();
    let asked = relay
        .ask(&a(), "other-agent", "ping", None, 0, 3600)
        .unwrap();
    let id = asked["id"].as_str().unwrap();
    match relay.owner_cancel(id).unwrap() {
        memora_relay::OwnerCancel::Cancelled(v) => {
            assert_eq!(v["id"], id);
            assert_eq!(v["status"], "cancelled");
            assert_eq!(v["from"]["name"], "full-agent");
            assert_eq!(v["to"]["name"], "other-agent");
            assert!(v.get("claim_token").is_none());
        }
        other => panic!("expected Cancelled, got {other:?}"),
    }
    match relay.owner_cancel(id).unwrap() {
        memora_relay::OwnerCancel::Conflict(why) => assert!(why.contains("cancelled"), "{why}"),
        other => panic!("expected Conflict, got {other:?}"),
    }
    assert!(matches!(
        relay.owner_cancel("r_missing").unwrap(),
        memora_relay::OwnerCancel::NotFound
    ));

    let asked = relay
        .ask(&a(), "other-agent", "pong", None, 0, 3600)
        .unwrap();
    let id = asked["id"].as_str().unwrap();
    relay.check_inbox(&b(), 5, 120, 0).unwrap();
    match relay.owner_cancel(id).unwrap() {
        memora_relay::OwnerCancel::Conflict(why) => assert!(why.contains("claimed"), "{why}"),
        other => panic!("expected Conflict, got {other:?}"),
    }
    let still = relay.owner_requests(Some("claimed"), 10).unwrap();
    assert_eq!(still["requests"][0]["id"], id);
}

#[test]
fn high_risk_tasks_stay_held_until_owner_approval_and_hint_cannot_lower_risk() {
    let (_db, relay) = setup();
    let held = relay
        .ask_with_options(
            &a(),
            "k_b",
            "deploy safely",
            None,
            "task",
            Some("deploy"),
            Some("low"),
            None,
            0,
            3600,
        )
        .unwrap();
    assert_eq!(held["policy_risk"], "high");
    assert_eq!(held["needs_approval"], true);
    let id = held["id"].as_str().unwrap();
    assert_eq!(
        relay.check_inbox(&b(), 5, 120, 0).unwrap(),
        json!({"items": []})
    );

    match relay.owner_approve(id).unwrap() {
        memora_relay::OwnerApprove::Approved(request) => {
            assert_eq!(request["approved_at"].as_i64().is_some(), true);
            assert_eq!(request["needs_approval"], true);
        }
        other => panic!("expected approval, got {other:?}"),
    }
    let inbox = relay.check_inbox(&b(), 5, 120, 0).unwrap();
    assert_eq!(inbox["items"][0]["id"], id);
    assert_eq!(inbox["items"][0]["kind"], "task");
    assert_eq!(inbox["items"][0]["policy_risk"], "high");
    assert_eq!(inbox["items"][0]["needs_approval"], true);
    let token = inbox["items"][0]["claim_token"].as_str().unwrap();
    relay.reply(&b(), id, token, "answered", "done").unwrap();

    let medium = relay
        .ask_with_options(
            &a(),
            "k_b",
            "update code",
            None,
            "task",
            Some("code"),
            Some("low"),
            None,
            0,
            3600,
        )
        .unwrap();
    assert_eq!(medium["policy_risk"], "medium");
    assert_eq!(medium["needs_approval"], false);
    let unknown = relay
        .ask_with_options(
            &a(),
            "k_b",
            "unknown task",
            None,
            "task",
            Some("custom-action"),
            None,
            None,
            0,
            3600,
        )
        .unwrap();
    assert_eq!(unknown["policy_risk"], "high");
    assert_eq!(unknown["needs_approval"], true);
}

#[test]
fn events_are_delivered_once_without_claim_token_and_cannot_wait_or_reply() {
    let (_db, relay) = setup();
    let event = relay
        .ask_with_options(
            &a(),
            "k_b",
            "agent connected",
            None,
            "event",
            None,
            None,
            None,
            0,
            3600,
        )
        .unwrap();
    let id = event["id"].as_str().unwrap();
    let inbox = relay.check_inbox(&b(), 5, 120, 0).unwrap();
    assert_eq!(inbox["items"].as_array().unwrap().len(), 1);
    assert_eq!(inbox["items"][0]["id"], id);
    assert_eq!(inbox["items"][0]["kind"], "event");
    assert_eq!(inbox["items"][0]["claim_token"], Value::Null);
    assert_eq!(inbox["items"][0]["lease_expires_at"], Value::Null);
    assert_eq!(inbox["items"][0]["attempts"], 0);
    let err = relay
        .reply(&b(), id, "", "answered", "not allowed")
        .unwrap_err()
        .to_string();
    assert!(err.contains("EVENT"), "{err}");
    assert_eq!(relay.get_reply(&a(), id).unwrap()["status"], "answered");
    assert_eq!(
        relay.check_inbox(&b(), 5, 120, 0).unwrap(),
        json!({"items": []})
    );
    assert!(relay
        .ask_with_options(
            &a(),
            "k_b",
            "cannot wait",
            None,
            "event",
            None,
            None,
            None,
            1,
            3600,
        )
        .is_err());
}

#[test]
fn relay_listener_receives_asked_answered_and_failed_without_body() {
    use std::sync::{Mutex, OnceLock};
    static EVENTS: OnceLock<Mutex<Vec<memora_relay::RelayEvent>>> = OnceLock::new();
    let store = EVENTS.get_or_init(|| Mutex::new(Vec::new()));
    memora_relay::listen(Box::new(|ev| {
        EVENTS.get().unwrap().lock().unwrap().push(ev);
    }));

    let (_db, relay) = setup();
    let asked = relay
        .ask(&a(), "other-agent", "secret-question", None, 0, 3600)
        .unwrap();
    let id1 = asked["id"].as_str().unwrap().to_string();
    let inbox = relay.check_inbox(&b(), 5, 120, 0).unwrap();
    let tok1 = inbox["items"][0]["claim_token"]
        .as_str()
        .unwrap()
        .to_string();
    relay
        .reply(&b(), &id1, &tok1, "answered", "secret-answer")
        .unwrap();

    let asked2 = relay
        .ask(&a(), "other-agent", "secret-question-2", None, 0, 3600)
        .unwrap();
    let id2 = asked2["id"].as_str().unwrap().to_string();
    let inbox2 = relay.check_inbox(&b(), 5, 120, 0).unwrap();
    let tok2 = inbox2["items"][0]["claim_token"]
        .as_str()
        .unwrap()
        .to_string();
    relay
        .reply(&b(), &id2, &tok2, "failed", "secret-error")
        .unwrap();

    let got = store.lock().unwrap();
    let mine: Vec<&memora_relay::RelayEvent> = got
        .iter()
        .filter(|e| e.request_id == id1 || e.request_id == id2)
        .collect();
    assert_eq!(mine.len(), 4);
    assert_eq!(mine[0].event, "relay.asked");
    assert_eq!(mine[0].status, "queued");
    assert_eq!(mine[1].event, "relay.answered");
    assert_eq!(mine[1].status, "answered");
    assert_eq!(mine[2].event, "relay.asked");
    assert_eq!(mine[3].event, "relay.failed");
    assert_eq!(mine[3].status, "failed");
}
