# Memora Relay UI (viewer + owner cancel) — implementation plan

Spec: `docs/superpowers/specs/2027-01-01-memora-relay-ui-design.md`
Repo: `C:\Users\BerkahGreenShop\memora\repo`, branch `main` (local only; do not push).
Working rules: keep changes local, TDD-ish (write/extend tests with each layer), run
`cargo test --workspace` and the web checks at the end, rebuild the web assets and the
release binary, restart only the 8401 test instance (never touch the npm server on 8400).

Architecture in one paragraph: relay rows stay in `memora.db`. A new state query
(`list`, `counts`) feeds new policy methods on `memora_relay::Relay` (`owner_requests`,
`owner_cancel`) that resolve API-key names and never expose `claim_token`. `McpServer`
gains two thin wrappers. A new `crates/http/src/relay.rs` module serves two owner-only
routes (`GET /api/relay/requests`, `POST /api/relay/requests/{id}/cancel`) using the
same browser-only guard and CSRF check as approvals. The web app gets a Relay page
under the Agents panel (`/agents/relay`) with status filter tabs + counts, list +
detail, a 5-second visible-only poll, and a Cancel button with confirm for `queued`
requests. The Tools page gets the missing `relay` category label.

---

## Task 1 — State: `list` and `counts`

Files: `crates/state/src/relay.rs`, `crates/state/tests/relay.rs`.

1. In `crates/state/src/relay.rs`:
   - Add `use std::collections::HashMap;` and derive `Hash` on `Status`:
     `#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]`.
   - Add below `get`:

```rust
/// List requests newest first (`created_at DESC, rowid DESC`), optionally only one
/// status, at most `limit` rows.
pub fn list(conn: &Connection, status: Option<Status>, limit: i64) -> Result<Vec<Request>> {
    let mut out = Vec::new();
    match status {
        Some(s) => {
            let sql = format!(
                "SELECT {COLS} FROM relay_request WHERE status = ?1 \
                 ORDER BY created_at DESC, rowid DESC LIMIT ?2"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params![s.as_str(), limit], row)?;
            for r in rows {
                out.push(r?);
            }
        }
        None => {
            let sql = format!(
                "SELECT {COLS} FROM relay_request \
                 ORDER BY created_at DESC, rowid DESC LIMIT ?1"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params![limit], row)?;
            for r in rows {
                out.push(r?);
            }
        }
    }
    Ok(out)
}

/// Number of requests per status (statuses with no rows are absent).
pub fn counts(conn: &Connection) -> Result<HashMap<Status, i64>> {
    let mut stmt = conn.prepare("SELECT status, count(*) FROM relay_request GROUP BY status")?;
    let rows = stmt.query_map([], |r| {
        let s: String = r.get(0)?;
        let n: i64 = r.get(1)?;
        Ok((s, n))
    })?;
    let mut out = HashMap::new();
    for r in rows {
        let (s, n) = r?;
        let st = Status::from_str(&s).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(
                0,
                rusqlite::types::Type::Text,
                Box::new(e),
            )
        })?;
        out.insert(st, n);
    }
    Ok(out)
}
```

2. Extend `crates/state/tests/relay.rs` with one test covering order, same-second
   tie-break, filter, limit and counts:

```rust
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
    let queued = db.read(|c| relay::list(c, Some(Status::Queued), 10)).unwrap();
    assert_eq!(ids(queued), ["r5", "r4", "r3"]);
    let answered = db.read(|c| relay::list(c, Some(Status::Answered), 10)).unwrap();
    assert_eq!(ids(answered), ["r1"]);

    let counts = db.read(relay::counts).unwrap();
    assert_eq!(counts.get(&Status::Queued), Some(&3));
    assert_eq!(counts.get(&Status::Answered), Some(&1));
    assert_eq!(counts.get(&Status::Cancelled), Some(&1));
    assert_eq!(counts.values().sum::<i64>(), 5);
}
```

Run: `cargo test -p memora-state --test relay`.

---

## Task 2 — Relay policy: `owner_requests` and `owner_cancel`

Files: `crates/relay/src/lib.rs`, `crates/relay/tests/relay_logic.rs`.

1. In `crates/relay/src/lib.rs` add the public outcome type near `Actor`:

```rust
/// What an owner's cancel from the web page did.
#[derive(Debug)]
pub enum OwnerCancel {
    /// The request is now `cancelled`, in the same shape as [`Relay::owner_requests`] entries.
    Cancelled(Value),
    /// No request has this id.
    NotFound,
    /// The request is no longer queued; the message says which status it has.
    Conflict(String),
}
```

2. Add a private helper `request_json(req: &Request, names: &HashMap<String, String>) -> Value`
   with exactly these keys (never `claim_token`, never `from_session`):

```rust
fn request_json(req: &Request, names: &HashMap<String, String>) -> Value {
    json!({
        "id": req.id,
        "status": req.status.as_str(),
        "from": {"id": req.from_key, "name": name_of(names, &req.from_key)},
        "to": {"id": req.to_key, "name": name_of(names, &req.to_key)},
        "body": req.body,
        "reply": reply_text(req),
        "depth": req.depth,
        "root_id": req.root_id,
        "attempts": req.attempts,
        "created_at": req.created_at,
        "updated_at": req.updated_at,
        "expires_at": req.expires_at,
        "claimed_at": req.claimed_at,
        "lease_expires_at": req.lease_expires_at,
        "answered_at": req.answered_at,
    })
}
```

3. Add two methods on `impl Relay`:

```rust
/// Every request in the queue (optionally one `status`), newest first, with sender and
/// recipient names and per-status counts. For the owner's Relay page only.
pub fn owner_requests(&self, status: Option<&str>, limit: i64) -> anyhow::Result<Value> {
    let st = match status.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => Some(s.parse::<Status>().map_err(|_| {
            anyhow::anyhow!(
                "status must be queued, claimed, answered, failed, expired, or cancelled"
            )
        })?),
        None => None,
    };
    if !(1..=500).contains(&limit) {
        anyhow::bail!("limit must be 1-500");
    }
    let now = memora_state::now();
    let (rows, counts, names) = self
        .db
        .write(|tx| {
            relay::sweep(tx, now, MAX_ATTEMPTS)?;
            relay::prune(tx, now - PRUNE_AFTER_SECONDS)?;
            let rows = relay::list(tx, st, limit)?;
            let counts = relay::counts(tx)?;
            let names = key_names(tx)?;
            Ok((rows, counts, names))
        })
        .map_err(any_err)?;
    let requests: Vec<Value> = rows.iter().map(|r| request_json(r, &names)).collect();
    let count = |s: Status| counts.get(&s).copied().unwrap_or(0);
    Ok(json!({
        "requests": requests,
        "counts": {
            "all": counts.values().sum::<i64>(),
            "queued": count(Status::Queued),
            "claimed": count(Status::Claimed),
            "answered": count(Status::Answered),
            "failed": count(Status::Failed),
            "expired": count(Status::Expired),
            "cancelled": count(Status::Cancelled),
        }
    }))
}

/// Cancel a request as the owner from the web page: only a still-`queued` request can
/// be withdrawn, whoever sent it.
pub fn owner_cancel(&self, request_id: &str) -> anyhow::Result<OwnerCancel> {
    let now = memora_state::now();
    let outcome = self
        .db
        .write(|tx| {
            relay::sweep(tx, now, MAX_ATTEMPTS)?;
            relay::prune(tx, now - PRUNE_AFTER_SECONDS)?;
            let Some(row) = relay::get(tx, request_id)? else {
                return Ok(OwnerCancel::NotFound);
            };
            match relay::cancel(tx, request_id, &row.from_key, now) {
                Ok(updated) => {
                    let names = key_names(tx)?;
                    Ok(OwnerCancel::Cancelled(request_json(&updated, &names)))
                }
                Err(memora_state::Error::Conflict(why)) => Ok(OwnerCancel::Conflict(why)),
                Err(e) => Err(e),
            }
        })
        .map_err(any_err)?;
    Ok(outcome)
}
```

4. Add tests to `crates/relay/tests/relay_logic.rs` (import `memora_relay::OwnerCancel`
   and `memora_state::relay::{self as relay_state, NewRequest}`):

```rust
#[test]
fn owner_requests_resolves_names_counts_and_hides_claim_tokens() {
    let (db, relay) = setup();
    let asked = relay.ask(&a(), "other-agent", "ping", None, 0, 3600).unwrap();
    let id = asked["id"].as_str().unwrap().to_string();
    let inbox = relay.check_inbox(&b(), 5, 120).unwrap();
    let token = inbox["items"][0]["claim_token"].as_str().unwrap().to_string();
    assert_eq!(inbox["items"][0]["id"], id);

    // A queued row past its TTL is swept to `expired` before listing.
    let now = memora_state::now();
    db.write(|tx| {
        relay_state::insert(
            tx,
            &NewRequest {
                id: "r_old",
                from_key: "k_a",
                to_key: "k_b",
                from_session: None,
                body: "old",
                depth: 0,
                root_id: None,
                expires_at: now - 1,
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
    let asked = relay.ask(&a(), "other-agent", "ping", None, 0, 3600).unwrap();
    let id = asked["id"].as_str().unwrap();
    match relay.owner_cancel(id).unwrap() {
        OwnerCancel::Cancelled(v) => {
            assert_eq!(v["id"], id);
            assert_eq!(v["status"], "cancelled");
            assert_eq!(v["from"]["name"], "full-agent");
            assert_eq!(v["to"]["name"], "other-agent");
            assert!(v.get("claim_token").is_none());
        }
        other => panic!("expected Cancelled, got {other:?}"),
    }
    match relay.owner_cancel(id).unwrap() {
        OwnerCancel::Conflict(why) => assert!(why.contains("cancelled"), "{why}"),
        other => panic!("expected Conflict, got {other:?}"),
    }
    assert!(matches!(
        relay.owner_cancel("r_missing").unwrap(),
        OwnerCancel::NotFound
    ));

    let asked = relay.ask(&a(), "other-agent", "pong", None, 0, 3600).unwrap();
    let id = asked["id"].as_str().unwrap();
    relay.check_inbox(&b(), 5, 120).unwrap();
    match relay.owner_cancel(id).unwrap() {
        OwnerCancel::Conflict(why) => assert!(why.contains("claimed"), "{why}"),
        other => panic!("expected Conflict, got {other:?}"),
    }
    let still = relay.owner_requests(Some("claimed"), 10).unwrap();
    assert_eq!(still["requests"][0]["id"], id);
}
```

Run: `cargo test -p memora-relay`.

---

## Task 3 — MCP wrappers + HTTP owner routes + tests

Files: `crates/mcp/src/lib.rs`, `crates/http/Cargo.toml`, `crates/http/src/lib.rs`,
new `crates/http/src/relay.rs`, new `crates/http/tests/relay.rs`.

1. `crates/mcp/src/lib.rs` — on `impl McpServer` after `automation()`:

```rust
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
```

2. `crates/http/Cargo.toml` — add `memora-relay = { path = "../relay" }` under dependencies.

3. New `crates/http/src/relay.rs`:

```rust
//! The owner's view of the relay queue (`relay_request`, stored in `memora.db`).
//! Browser session only: API keys, whatever they may do, are refused; agents talk to
//! the relay over MCP, the browser only watches and may withdraw a queued request.
//!
//! * `GET /api/relay/requests?status=&limit=` -> `{requests:[..], counts:{all, queued,
//!   claimed, answered, failed, expired, cancelled}}`
//! * `POST /api/relay/requests/{id}/cancel` -> `{ok:true, request:{..}}`; `404` when
//!   missing, `409` when the request is no longer queued

use std::collections::HashMap;

use axum::{
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json, Response},
    routing::{get, post},
    Extension, Router,
};
use memora_relay::OwnerCancel;
use serde_json::{json, Value};

use crate::api::{act, bad};
use crate::review::{failed, owner_acts, owner_only};
use crate::{cache, ApiKeyCaller, AppState};

const BODY_LIMIT: usize = 8 * 1024;
const DEFAULT_LIMIT: i64 = 100;
const MAX_LIMIT: i64 = 500;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/relay/requests", get(h_list))
        .route("/api/relay/requests/{id}/cancel", post(h_cancel))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
}

fn not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(json!({"error": "no such relay request"})),
    )
        .into_response()
}

async fn h_list(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Err(r) = owner_only(&key) {
        return r;
    }
    let status = q
        .get("status")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let limit = match q.get("limit").map(|s| s.trim()).filter(|s| !s.is_empty()) {
        Some(raw) => match raw.parse::<i64>() {
            Ok(n) if (1..=MAX_LIMIT).contains(&n) => n,
            _ => return bad("limit must be 1-500"),
        },
        None => DEFAULT_LIMIT,
    };
    match crate::blocking(move || st.mcp.relay_owner_requests(status.as_deref(), limit)).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => failed(e),
    }
}

async fn h_cancel(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(r) = owner_acts(&key, &headers) {
        return r;
    }
    let st2 = st.clone();
    let rid = id.clone();
    match crate::blocking(move || st2.mcp.relay_owner_cancel(&rid)).await {
        Ok(OwnerCancel::Cancelled(request)) => {
            let owner = cache::session_of(&st, &headers).map(|s| s.user);
            act(&st, &headers, "relay_request_cancelled", owner.as_deref(), &id);
            Json(json!({"ok": true, "request": request})).into_response()
        }
        Ok(OwnerCancel::NotFound) => not_found(),
        Ok(OwnerCancel::Conflict(why)) => (
            StatusCode::CONFLICT,
            Json(json!({"error": why})),
        )
            .into_response(),
        Err(e) => failed(e),
    }
}
```

(`Value` import is only needed if referenced; drop it if unused.)

4. `crates/http/src/lib.rs`:
   - `mod relay;` in the module list (alphabetical, next to `mod review;`).
   - `.merge(relay::router())` right after `.merge(review::router())`.
   - `required_scope`: add `"relay"` to the `admin` array (alongside `"tools"`, `"keys"`).
   - `needs_vault`: add `|| rest == "relay" || rest.starts_with("relay/")` to `free`
     (relay rows live in `memora.db`; nothing touches the vault, so relay works even
     before a vault is picked and owner cancels are not tracked as vault writes).
   - Unit tests in `mod tests`:
     - `vault_gate_covers_vault_routes_only`: add `"/api/relay/requests"` to the "works
       without a vault" list.
     - `key_scope_per_route`: assert
       `required_scope(&Method::GET, "/api/relay/requests") == Some("admin")` and
       `required_scope(&Method::POST, "/api/relay/requests/r_1/cancel") == Some("admin")`.

5. New `crates/http/tests/relay.rs` with a trimmed copy of the harness from
   `automation.rs` (`Env`, `env(tag)` with host `localhost:8477`, `cli`, `arm`, `Resp`,
   `Opts`, `call`, `bootstrap`, `owner`, `own`, `see`). Tests:

```rust
fn insert_request(
    e: &Env,
    id: &str,
    from: &str,
    to: &str,
    body: &str,
    created_at: i64,
    expires_at: i64,
) {
    e.st
        .db
        .write(|tx| {
            memora_state::relay::insert(
                tx,
                &memora_state::relay::NewRequest {
                    id,
                    from_key: from,
                    to_key: to,
                    from_session: None,
                    body,
                    depth: 0,
                    root_id: Some(id),
                    expires_at,
                },
                created_at,
            )?;
            Ok(())
        })
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn owner_lists_and_cancels_relay_requests_but_never_keys() {
    let mut e = env("relay");
    let sid = owner(&mut e).await;
    let alpha = own(&mut e, &sid, "/api/keys", json!({"name": "Alpha", "scopes": ["mcp", "read", "write"]}))
        .await;
    assert_eq!(alpha.status, StatusCode::OK, "{}", alpha.body);
    let alpha_id = alpha.body["id"].as_str().unwrap().to_string();
    let beta = own(&mut e, &sid, "/api/keys", json!({"name": "Beta", "scopes": ["mcp", "read", "write"]}))
        .await;
    assert_eq!(beta.status, StatusCode::OK, "{}", beta.body);
    let beta_id = beta.body["id"].as_str().unwrap().to_string();

    let now = memora_state::now();
    insert_request(&e, "r_queued", &alpha_id, &beta_id, "first question", now - 30, now + 3600);
    insert_request(&e, "r_claimed", &alpha_id, &beta_id, "second question", now - 20, now + 3600);
    insert_request(&e, "r_stale", &alpha_id, &beta_id, "too late", now - 10, now - 1);
    e.st
        .db
        .write(|tx| {
            memora_state::relay::sweep(tx, now, 3)?;
            Ok(())
        })
        .unwrap();
    // Claim r_queued so one row is claimed in the listing.
    e.st
        .db
        .write(|tx| {
            memora_state::relay::claim_next(tx, &beta_id, "tok-1", 120, now)?;
            Ok(())
        })
        .unwrap();

    let get = |path: &'static str| {
        let mut e2 = ... // cannot borrow; use call directly below
    };
```

Simpler: write the actual calls directly in the test body:

- `GET /api/relay/requests` with owner cookie:
  - 200; `body["counts"]["all"] == 3`, `queued == 1`, `claimed == 1`,
    `expired == 1`; `requests` len 3, first id `"r_stale"` (created_at newest first
    order: r_stale(now-10), r_claimed(now-20), r_queued(now-30));
  - names `Alpha` / `Beta`, `body` text present;
  - raw body string does **not** contain `"tok-1"` and no entry has a `claim_token` key.
- `GET /api/relay/requests?status=expired` -> 200, one request `r_stale`, counts still all 3.
- `GET /api/relay/requests?status=bogus` -> 400; `?limit=0` -> 400; `?limit=abc` -> 400;
  `?limit=9999` -> 400.
- `POST /api/relay/requests/r_queued/cancel` via `own(&mut e, &sid, ...)`:
  wait, `r_queued` was claimed by `claim_next` (oldest first = r_queued? order by created_at ascending among queued non-expired: r_queued now-30, r_claimed now-20 -> claim_next claims r_queued). So name the rows accordingly: let `r_claim` be the one claimed, and `r_open` the other queued one. Plan: insert `r_open` (now-30), `r_claim` (now-20), `r_stale` (now-10); claim_next claims `r_open`; then cancel `r_claim` (queued) -> 200 `{ok:true, request:{id:"r_claim", status:"cancelled"}}`; second cancel -> 409; cancel `r_open` (claimed) -> 409; cancel `r_nope` -> 404.
- CSRF: POST cancel with cookie but no same-origin -> 403.
- API key: create Root key with `["mcp","read","write","admin"]`; GET with `Opts{key: Some(&key), ..}` -> 403; POST cancel with key + same_origin -> 403.
- No auth GET (no cookie, no key) -> 401.

6. Run: `cargo test -p memora-http --test relay` and `cargo test -p memora-http --lib`.

---

## Task 4 — Web UI

Files:
- `web/src/state.ts` — add `| 'relay'` to `Page`.
- `web/src/router.ts` — `PAGE_META.relay`:
  `{ label: t('Relay'), title: t('Relay'), hint: t('Requests agents sent each other'), icon: 'agents', group: 'system', path: '/agents/relay' }`;
  in `parseLocation`, after the `/agents/approvals` block and before the `/webhooks`/`ks`
  rules: `if (path === '/agents/relay') return { page: 'relay' };`.
- `web/src/ui/nav-model.ts` — add `'relay'` to `NAV_GROUPS` agents pages (after
  `'approvals'`) and to `PANELS.agents.pages` (`['keys', 'approvals', 'relay', 'logs',
  'access', 'tools']`).
- `web/src/control/ui.ts` — add `'relay'` to the `SystemPage` union.
- `web/src/pages/index.page.ts` — add
  `<section id="view-relay" class="view hidden" data-page="relay" aria-label="Relay"></section>`
  next to the other sections in `#views`.
- `web/src/main.ts` — `import { renderRelay } from './views/relay';` and
  `registerView('relay', renderRelay);`.
- `web/src/views/tools.ts` — append to `CATEGORIES`:
  `relay: { label: t('Relay'), desc: t('Agent-to-agent requests: list agents, ask, check the inbox, reply and cancel.') },`
- New `web/src/views/relay-model.ts` — pure model (testable in node):
  - `RelayStatus`, `RelayFilter = 'all' | RelayStatus`, `RELAY_STATUSES` (queued, claimed,
    answered, failed, expired, cancelled).
  - `isRelayStatus(v)`, `isRelayFilter(v)`.
  - interfaces `RelayActor { id, name }`, `RelayRequest { id, status, from, to, body,
    reply, depth, root_id, attempts, created_at, updated_at, expires_at, claimed_at,
    lease_expires_at, answered_at }`, `RelayCounts { all, queued, claimed, answered,
    failed, expired, cancelled }`, `RelayList { requests, counts }`.
  - `snippet(text, max = 80)`: collapse whitespace, trim, cut with `…`.
  - `canCancel(r)`: `r.status === 'queued'`.
  - `pillClass(s)`: queued→`acc`, claimed→`warn`, answered→`ok`, failed→`err`, else `''`.
  - `countOf(counts, filter)`: finite non-negative number for the tab badge, else 0.
- New `web/src/views/relay.ts` — the page:
  - Shell: `useControlStyles()`, `useStyles('relay-css', CSS)`,
    `host.innerHTML = <div class="cc rl-page"> + systemHeader('relay', t('Relay'), <one-line
    description>, refresh button with ICO.refresh) + <div id="rlTabs"></div><div
    id="rlBody"></div></div>`.
  - `whileVisible(host, ...)`: 5-second `setInterval` calling `load()` when
    `!document.hidden`; cleanup clears it. Manual Refresh button also calls `load()`.
  - `load(reset)`: `apiGet<RelayList>('/api/relay/requests' + (filter === 'all' ? '' :
    '?status=' + encodeURIComponent(filter)))`; latest call wins (`seq`); only repaint
    when the JSON changed (avoids losing focus on identical polls) or on error change;
    drop `selected` when the request is no longer in the list.
  - `paint()`: tabs via `pageTabs(t('Show'), [...])` with labels `All / Queued / Claimed /
    Answered / Failed / Expired / Cancelled` and `countOf` badges, rewired with
    `wirePageTabs`. Body:
    - loading (`data === null` and no error): `.rl[data-empty]` "Loading…".
    - error with no data: error banner + empty state.
    - empty list: error banner + empty state with "No relay requests yet" (all) or
      "No {status} requests" + one-line explanation.
    - list: `.rl` grid with `.rl-list` rows (`.rl-i` buttons: sender → recipient,
      `.cc-pill` status, snippet, relative time) and `.rl-d` detail of the selected row
      (or "Select a request to see its full message and reply."). Row click selects and
      repaints; `.rl-back` clears selection (shown on narrow screens).
  - Detail: title `from → to` + pill, Message `<pre>` (escaped), Reply `<pre>` or "No
    reply yet.", metadata `<dl class="cc-kv">` for status, request id, from/to (name +
    id), created, expires, claimed, lease ends, answered, updated (relative `<time>` with
    full local-time `title`), attempts, depth (and root id when different from id). A
    **Cancel request** button appears only when `canCancel(r)`; clicking opens
    `Modal.open` confirm ("Cancel this request?" with Keep it / Cancel request danger),
    then `POST /api/relay/requests/{encodeURIComponent(id)}/cancel` via `apiPost`; toast
    success or error message; then `load(true)` to refresh counts/list/detail.
  - CSS: adapt approvals' `.rv` layout to `.rl` (two columns desktop 360px + 1fr with
    scroll inside; single column ≤900px where selecting shows detail and hides list, back
    button visible; error banner; pre styling; empty state centered).
- New `web/scripts/relay-model.test.ts` (import like existing tests:
  `import { test } from 'node:test'; import assert from 'node:assert/strict';` and import
  from `../src/views/relay-model.ts`): tests for `isRelayStatus`, `isRelayFilter`,
  `snippet` (collapse/cut/ellipsis), `canCancel`, `pillClass`, `countOf` (missing /
  negative / `all`).
- `docs/MCP.md` relay section: add a short "Owner view" paragraph: the web page
  `Relay` under Agents (`/agents/relay`) lists requests and lets the signed-in owner
  cancel a still-queued request; the browser still cannot send or reply.

Web verification (in `web/`): `npm ci` (once), `npm run typecheck`,
`node scripts/run-tests.ts`, `npm run build` (updates `crates/http/assets/`; commit the
regenerated assets with the source changes, CI checks they match).

---

## Task 5 — Full verification, release build, restart 8401, browser check

1. `cargo test --workspace`
2. `cargo check --workspace --all-targets`
3. `cargo clippy --workspace --all-targets -- -D warnings` (if available)
4. Web already built; re-run `npm run typecheck` and `node scripts/run-tests.ts`.
5. Stop the 8401 test server (PID of `target\release\memora.exe`), rebuild:
   `cargo build --release --workspace --locked`, restart the 8401 instance with the same
   state/vault/port/admin env vars it had (discover vault/state from `/healthz` and its
   environment before stopping). Never stop or touch the npm binary on 8400.
6. Browser check on the restarted 8401 instance:
   - `/agent/relay` renders generally as `/agents/relay`; log in as owner, open the Relay
     entry in the Agents panel; see the filtered tabs + counts + existing requests
     (if the test vault/state is fresh, create a request through MCP from an agent key
     or a quick direct state insert? Use the MCP `ask` tool between the two configured
     agents to create real rows).
   - Verify list/detail display, `cancel` button visible only for queued rows, cancel
     flow works, refresh/poll works, and the Tools page shows the "Relay" category.
7. Commit locally on `main` (design already committed; commit plan, code, assets, tests).
   Do not push. Clean up temp servers/key state? Leave 8401 running with the new binary.
