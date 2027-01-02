//! Relay queue storage: atomic oldest-first claims, lease expiry and retry limits,
//! token-checked replies, sender-only cancellation, TTL sweep and pruning.

use memora_state::relay::{self, NewRequest, Status};
use memora_state::{Db, Error};

fn db() -> Db {
    let db = Db::open_temp().unwrap();
    db.write(|tx| {
        for (i, (id, name)) in [("k_a", "full-agent"), ("k_b", "other-agent")]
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
        Ok(())
    })
    .unwrap();
    db
}

fn new<'a>(id: &'a str, from: &'a str, to: &'a str, expires_at: i64) -> NewRequest<'a> {
    NewRequest {
        id,
        from_key: from,
        to_key: to,
        from_session: None,
        body: "hello",
        depth: 0,
        root_id: None,
        expires_at,
        idempotency_key: None,
        kind: "ask",
        risk_hint: None,
        policy_risk: None,
        needs_approval: false,
        action: None,
    }
}

#[test]
fn approval_gates_claims_and_events_complete_without_a_lease() {
    let db = db();
    db.write(|tx| {
        let held = NewRequest {
            id: "r_held",
            from_key: "k_a",
            to_key: "k_b",
            from_session: None,
            body: "deploy",
            depth: 0,
            root_id: None,
            expires_at: 1000,
            idempotency_key: None,
            kind: "task",
            risk_hint: None,
            policy_risk: Some("high"),
            needs_approval: true,
            action: Some("deploy"),
        };
        relay::insert(tx, &held, 100)?;
        let event = NewRequest {
            id: "r_event",
            from_key: "k_a",
            to_key: "k_b",
            from_session: None,
            body: "changed",
            depth: 0,
            root_id: None,
            expires_at: 1000,
            idempotency_key: None,
            kind: "event",
            risk_hint: None,
            policy_risk: Some("low"),
            needs_approval: false,
            action: None,
        };
        relay::insert(tx, &event, 101)?;
        assert_eq!(
            relay::claim_next(tx, "k_b", "token-1", 120, 110)?
                .unwrap()
                .id,
            "r_event"
        );
        assert!(relay::claim_next(tx, "k_b", "token-2", 120, 110)?.is_none());
        let event_row = relay::get(tx, "r_event")?.unwrap();
        assert_eq!(event_row.status, Status::Answered);
        assert_eq!(event_row.claim_token, None);
        assert_eq!(event_row.lease_expires_at, None);
        let approved = relay::approve(tx, "r_held", 120)?;
        assert_eq!(approved.approved_at, Some(120));
        assert_eq!(
            relay::claim_next(tx, "k_b", "token-3", 120, 121)?
                .unwrap()
                .id,
            "r_held"
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn existing_rows_default_to_ask_without_approval() {
    let db = db();
    let request = db
        .write(|tx| {
            tx.execute(
                "INSERT INTO relay_request (id, from_key, to_key, body, expires_at, created_at, updated_at)
                 VALUES ('r_old', 'k_a', 'k_b', 'legacy', 1000, 90, 90)",
                [],
            )?;
            relay::get(tx, "r_old")?.ok_or_else(|| memora_state::Error::NotFound("request".into()))
        })
        .unwrap();
    assert_eq!(request.kind, "ask");
    assert_eq!(request.needs_approval, false);
    assert_eq!(request.policy_risk, None);
    assert_eq!(request.approved_at, None);
}

#[test]
fn idempotency_keys_are_sender_scoped_and_reusable_after_cancellation() {
    let db = db();
    db.write(|tx| {
        let mut first = new("r1", "k_a", "k_b", 1000);
        first.idempotency_key = Some("retry");
        let inserted = relay::insert(tx, &first, 100)?;
        assert_eq!(inserted.idempotency_key.as_deref(), Some("retry"));
        assert_eq!(
            relay::get_by_idempotency_key(tx, "k_a", "retry")?
                .unwrap()
                .id,
            "r1"
        );

        let mut other_sender = new("r2", "k_b", "k_a", 1000);
        other_sender.idempotency_key = Some("retry");
        relay::insert(tx, &other_sender, 101)?;

        let mut duplicate = new("r3", "k_a", "k_b", 1000);
        duplicate.idempotency_key = Some("retry");
        assert!(relay::insert(tx, &duplicate, 102).is_err());

        relay::cancel(tx, "r1", "k_a", 103)?;
        relay::release_terminal_idempotency_key(tx, "k_a", "retry")?;
        let mut reused = new("r4", "k_a", "k_b", 1000);
        reused.idempotency_key = Some("retry");
        relay::insert(tx, &reused, 104)?;
        assert_eq!(
            relay::get_by_idempotency_key(tx, "k_a", "retry")?
                .unwrap()
                .id,
            "r4"
        );
        assert_eq!(
            relay::get_by_idempotency_key(tx, "k_b", "retry")?
                .unwrap()
                .id,
            "r2"
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn claim_is_oldest_first_and_concurrent_claims_take_each_once() {
    let db = db();
    db.write(|tx| {
        relay::insert(tx, &new("r1", "k_a", "k_b", 1000), 100)?;
        relay::insert(tx, &new("r2", "k_a", "k_b", 1000), 101)?;
        Ok(())
    })
    .unwrap();

    let d1 = db.clone();
    let t1 = std::thread::spawn(move || {
        d1.write(|tx| {
            relay::sweep(tx, 200, 3)?;
            relay::claim_next(tx, "k_b", "tok-1", 120, 200)
        })
        .unwrap()
    });
    let d2 = db.clone();
    let t2 = std::thread::spawn(move || {
        d2.write(|tx| {
            relay::sweep(tx, 200, 3)?;
            relay::claim_next(tx, "k_b", "tok-2", 120, 200)
        })
        .unwrap()
    });
    let c1 = t1.join().unwrap().expect("first thread must claim one");
    let c2 = t2.join().unwrap().expect("second thread must claim one");
    let mut ids = vec![c1.id.clone(), c2.id.clone()];
    ids.sort();
    assert_eq!(ids, vec!["r1".to_string(), "r2".to_string()]);
    assert_ne!(c1.claim_token, c2.claim_token);

    let third = db
        .write(|tx| relay::claim_next(tx, "k_b", "tok-3", 120, 200))
        .unwrap();
    assert!(third.is_none());

    // Oldest first for a single caller too.
    db.write(|tx| {
        relay::insert(tx, &new("r3", "k_a", "k_b", 1000), 300)?;
        relay::insert(tx, &new("r4", "k_a", "k_b", 1000), 301)?;
        Ok(())
    })
    .unwrap();
    let first = db
        .write(|tx| relay::claim_next(tx, "k_b", "tok-4", 120, 302))
        .unwrap()
        .unwrap();
    assert_eq!(first.id, "r3");
}

#[test]
fn lease_expiry_requeues_then_expires_after_max_attempts() {
    let db = db();
    db.write(|tx| {
        relay::insert(tx, &new("r1", "k_a", "k_b", 1000), 100)?;
        Ok(())
    })
    .unwrap();

    let claimed = db
        .write(|tx| relay::claim_next(tx, "k_b", "c1", 10, 100))
        .unwrap()
        .unwrap();
    assert_eq!(claimed.status, Status::Claimed);
    assert_eq!(claimed.attempts, 1);
    assert_eq!(claimed.lease_expires_at, Some(110));

    let swept = db.write(|tx| relay::sweep(tx, 111, 3)).unwrap();
    assert_eq!(swept, 1);
    let r = db.read(|c| relay::get(c, "r1")).unwrap().unwrap();
    assert_eq!(r.status, Status::Queued);
    assert_eq!(r.attempts, 1);
    assert_eq!(r.claim_token, None);
    assert_eq!(r.claimed_at, None);
    assert_eq!(r.lease_expires_at, None);
    assert_eq!(r.updated_at, 111);

    let c2 = db
        .write(|tx| relay::claim_next(tx, "k_b", "c2", 10, 112))
        .unwrap()
        .unwrap();
    assert_eq!(c2.attempts, 2);

    // The stale token from the expired claim cannot answer once another claim holds the row.
    let err = db
        .write(|tx| relay::reply(tx, "r1", "k_b", "c1", Status::Answered, "late", 113))
        .unwrap_err();
    assert!(matches!(err, Error::Conflict(_)), "got {err:?}");
    let r = db.read(|c| relay::get(c, "r1")).unwrap().unwrap();
    assert_eq!(r.status, Status::Claimed);
    assert_eq!(r.claim_token.as_deref(), Some("c2"));
    assert_eq!(r.reply, None);

    assert_eq!(db.write(|tx| relay::sweep(tx, 200, 3)).unwrap(), 1);
    let r = db.read(|c| relay::get(c, "r1")).unwrap().unwrap();
    assert_eq!(r.status, Status::Queued);
    assert_eq!(r.attempts, 2);

    let c3 = db
        .write(|tx| relay::claim_next(tx, "k_b", "c3", 10, 201))
        .unwrap()
        .unwrap();
    assert_eq!(c3.attempts, 3);
    assert_eq!(db.write(|tx| relay::sweep(tx, 300, 3)).unwrap(), 1);
    let r = db.read(|c| relay::get(c, "r1")).unwrap().unwrap();
    assert_eq!(r.status, Status::Expired);
    assert_eq!(r.claim_token, None);
    assert_eq!(r.attempts, 3);
    // Expired rows cannot be claimed again.
    assert!(db
        .write(|tx| relay::claim_next(tx, "k_b", "c4", 10, 301))
        .unwrap()
        .is_none());
}

#[test]
fn ttl_outranks_a_running_lease() {
    let db = db();
    db.write(|tx| {
        // TTL at 150; the claim below starts at 100 with a 60 s lease (until 160).
        relay::insert(tx, &new("r1", "k_a", "k_b", 150), 100)?;
        Ok(())
    })
    .unwrap();

    let claimed = db
        .write(|tx| relay::claim_next(tx, "k_b", "c1", 60, 100))
        .unwrap()
        .unwrap();
    assert_eq!(claimed.status, Status::Claimed);
    assert_eq!(claimed.lease_expires_at, Some(160));

    // Lease still alive, but the request is past its TTL: it must not be answerable.
    let err = db
        .write(|tx| relay::reply(tx, "r1", "k_b", "c1", Status::Answered, "late", 150))
        .unwrap_err();
    assert!(matches!(err, Error::Conflict(_)), "got {err:?}");
    let r = db.read(|c| relay::get(c, "r1")).unwrap().unwrap();
    assert_eq!(r.status, Status::Claimed);
    assert_eq!(r.reply, None);

    // The sweep expires it even though the lease runs until 160.
    assert_eq!(db.write(|tx| relay::sweep(tx, 150, 3)).unwrap(), 1);
    let r = db.read(|c| relay::get(c, "r1")).unwrap().unwrap();
    assert_eq!(r.status, Status::Expired);
    assert_eq!(r.claim_token, None);
    assert_eq!(r.lease_expires_at, None);

    // And it cannot be claimed again.
    assert!(db
        .write(|tx| relay::claim_next(tx, "k_b", "c2", 60, 151))
        .unwrap()
        .is_none());
}

#[test]
fn reply_requires_matching_token_and_claimed_state() {
    let db = db();
    db.write(|tx| {
        relay::insert(tx, &new("r1", "k_a", "k_b", 1000), 100)?;
        Ok(())
    })
    .unwrap();

    // Still queued: no reply allowed.
    let err = db
        .write(|tx| relay::reply(tx, "r1", "k_b", "whatever", Status::Answered, "hi", 100))
        .unwrap_err();
    assert!(matches!(err, Error::Conflict(_)), "got {err:?}");

    db.write(|tx| relay::claim_next(tx, "k_b", "tok", 120, 100))
        .unwrap()
        .unwrap();

    // Wrong recipient key: hidden as not found.
    let err = db
        .write(|tx| relay::reply(tx, "r1", "k_a", "tok", Status::Answered, "hi", 101))
        .unwrap_err();
    assert!(matches!(err, Error::NotFound(_)), "got {err:?}");

    // Wrong token: conflict, row untouched.
    let err = db
        .write(|tx| relay::reply(tx, "r1", "k_b", "bad", Status::Answered, "hi", 101))
        .unwrap_err();
    assert!(matches!(err, Error::Conflict(_)), "got {err:?}");
    let r = db.read(|c| relay::get(c, "r1")).unwrap().unwrap();
    assert_eq!(r.status, Status::Claimed);
    assert_eq!(r.reply, None);

    let done = db
        .write(|tx| relay::reply(tx, "r1", "k_b", "tok", Status::Answered, "done", 120))
        .unwrap();
    assert_eq!(done.status, Status::Answered);
    assert_eq!(done.reply.as_deref(), Some("done"));
    assert_eq!(done.answered_at, Some(120));
    assert_eq!(done.updated_at, 120);

    // One reply only.
    let err = db
        .write(|tx| relay::reply(tx, "r1", "k_b", "tok", Status::Failed, "again", 121))
        .unwrap_err();
    assert!(matches!(err, Error::Conflict(_)), "got {err:?}");
    let r = db.read(|c| relay::get(c, "r1")).unwrap().unwrap();
    assert_eq!(r.reply.as_deref(), Some("done"));
}

#[test]
fn cancel_only_queued_and_only_by_sender() {
    let db = db();
    db.write(|tx| {
        relay::insert(tx, &new("r1", "k_a", "k_b", 1000), 100)?;
        relay::insert(tx, &new("r2", "k_a", "k_b", 1000), 101)?;
        Ok(())
    })
    .unwrap();

    let err = db
        .write(|tx| relay::cancel(tx, "r1", "k_b", 102))
        .unwrap_err();
    assert!(matches!(err, Error::NotFound(_)), "got {err:?}");

    let cancelled = db.write(|tx| relay::cancel(tx, "r1", "k_a", 102)).unwrap();
    assert_eq!(cancelled.status, Status::Cancelled);
    assert_eq!(cancelled.updated_at, 102);

    db.write(|tx| relay::claim_next(tx, "k_b", "tok", 120, 103))
        .unwrap()
        .unwrap();
    let err = db
        .write(|tx| relay::cancel(tx, "r2", "k_a", 104))
        .unwrap_err();
    assert!(matches!(err, Error::Conflict(_)), "got {err:?}");
    let r = db.read(|c| relay::get(c, "r2")).unwrap().unwrap();
    assert_eq!(r.status, Status::Claimed);

    let err = db
        .write(|tx| relay::cancel(tx, "r_nope", "k_a", 105))
        .unwrap_err();
    assert!(matches!(err, Error::NotFound(_)), "got {err:?}");
}

#[test]
fn sweep_expires_old_queued_and_prune_keeps_open_rows() {
    let db = db();
    db.write(|tx| {
        relay::insert(tx, &new("r_exp", "k_a", "k_b", 50), 10)?;
        Ok(())
    })
    .unwrap();
    assert_eq!(db.write(|tx| relay::sweep(tx, 60, 3)).unwrap(), 1);
    let r = db.read(|c| relay::get(c, "r_exp")).unwrap().unwrap();
    assert_eq!(r.status, Status::Expired);

    db.write(|tx| {
        // Inserted in the same second as r_q; rowid order makes r_ans the oldest.
        relay::insert(tx, &new("r_ans", "k_a", "k_b", 1000), 10)?;
        relay::insert(tx, &new("r_q", "k_a", "k_b", 1000), 10)?;
        relay::claim_next(tx, "k_b", "tok", 120, 10)?;
        relay::reply(tx, "r_ans", "k_b", "tok", Status::Answered, "ok", 10)?;
        Ok(())
    })
    .unwrap();

    let pruned = db.write(|tx| relay::prune(tx, 20)).unwrap();
    assert_eq!(pruned, 1);
    assert!(db.read(|c| relay::get(c, "r_ans")).unwrap().is_none());
    assert_eq!(
        db.read(|c| relay::get(c, "r_q")).unwrap().unwrap().status,
        Status::Queued
    );
    assert_eq!(
        db.read(|c| relay::get(c, "r_exp")).unwrap().unwrap().status,
        Status::Expired
    );

    // Only queued rows count toward the sender's open queue.
    db.write(|tx| {
        relay::insert(tx, &new("r_claimed", "k_a", "k_b", 1000), 30)?;
        relay::claim_next(tx, "k_b", "tok2", 120, 30)?;
        Ok(())
    })
    .unwrap();
    assert_eq!(db.read(|c| relay::queued_by(c, "k_a")).unwrap(), 1);
    assert_eq!(db.read(|c| relay::queued_by(c, "k_b")).unwrap(), 0);
}

#[test]
fn purging_a_key_removes_its_relay_requests() {
    for victim in ["k_a", "k_b"] {
        let db = db();
        db.write(|tx| {
            relay::insert(tx, &new("r1", "k_a", "k_b", 1000), 100)?;
            Ok(())
        })
        .unwrap();
        assert!(
            db.write(|tx| memora_state::keys::purge(tx, victim))
                .unwrap(),
            "purging {victim} must succeed"
        );
        assert!(db.read(|c| relay::get(c, "r1")).unwrap().is_none());
        // The other endpoint can be purged too: no dangling reference remains.
        let other = if victim == "k_a" { "k_b" } else { "k_a" };
        assert!(db.write(|tx| memora_state::keys::purge(tx, other)).unwrap());
    }
}

#[test]
fn list_orders_filters_limits_and_counts_by_status() {
    let db = db();
    db.write(|tx| {
        relay::insert(tx, &new("r1", "k_a", "k_b", 1000), 100)?;
        relay::insert(tx, &new("r2", "k_a", "k_b", 1000), 101)?;
        relay::insert(tx, &new("r3", "k_b", "k_a", 1000), 102)?;
        relay::insert(tx, &new("r4", "k_a", "k_b", 1000), 300)?;
        relay::insert(tx, &new("r5", "k_a", "k_b", 1000), 300)?;
        // r1 becomes answered, r2 becomes cancelled, r3 stays queued.
        let c = relay::claim_next(tx, "k_b", "tok", 120, 200)?.unwrap();
        assert_eq!(c.id, "r1");
        relay::reply(tx, "r1", "k_b", "tok", Status::Answered, "ok", 201)?;
        relay::cancel(tx, "r2", "k_a", 202)?;
        Ok(())
    })
    .unwrap();

    let ids = |rows: Vec<relay::Request>| rows.into_iter().map(|r| r.id).collect::<Vec<_>>();
    let all = db.read(|c| relay::list(c, None, 10)).unwrap();
    assert_eq!(ids(all), ["r5", "r4", "r3", "r2", "r1"]);
    let top2 = db.read(|c| relay::list(c, None, 2)).unwrap();
    assert_eq!(ids(top2), ["r5", "r4"]);
    let queued = db
        .read(|c| relay::list(c, Some(Status::Queued), 10))
        .unwrap();
    assert_eq!(ids(queued), ["r5", "r4", "r3"]);
    let answered = db
        .read(|c| relay::list(c, Some(Status::Answered), 10))
        .unwrap();
    assert_eq!(ids(answered), ["r1"]);

    let counts = db.read(relay::counts).unwrap();
    assert_eq!(counts.get(&Status::Queued), Some(&3));
    assert_eq!(counts.get(&Status::Answered), Some(&1));
    assert_eq!(counts.get(&Status::Cancelled), Some(&1));
    assert_eq!(counts.values().sum::<i64>(), 5);
}
