# memora-relay Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a local, Tincan-free agent relay to Memora: six MCP tools over a SQLite-backed request queue in `memora.db`, with server-derived identity from the caller's API key.

**Architecture:** SQL + migration 0010 live in `memora-state` (`relay` repo), status/limit/policy logic lives in a new workspace crate `memora-relay`, and `memora-mcp` exposes the six tools and routes them to the relay before any vault work. `memora-http` only passes the `Mcp-Session-Id` into `Caller`.

**Tech Stack:** Rust (edition 2021), rusqlite (SQLite WAL, `BEGIN IMMEDIATE` via `Db::write`), serde_json, anyhow, existing `memora-state`/`memora-gateway`/`memora-mcp`/`memora-http` crates. No new external dependencies, no network, no Tincan.

**Spec:** `docs/superpowers/specs/2027-01-01-memora-relay-design.md`

## Global Constraints

- Repo: `C:\Users\BerkahGreenShop\memora\repo` (local clone of `Codrihub/memora` v3.5.3, AGPL-3.0-or-later). Do not push.
- All SQL lives in `crates/state`; `memora-relay` and `memora-mcp` call state functions only.
- No dependency on Tincan, Tailscale, or any external service.
- Server-derived identity: the sender is always the authenticated caller's API key id (`Caller.id`). No `from` tool argument exists anywhere.
- Relay messages live only in `memora.db`; never write them into the vault.
- Exact constants: `MAX_DEPTH = 4`, `MAX_QUEUED = 20`, `MAX_BODY_CHARS = 4000`, `MAX_WAIT_SECONDS = 20`, `MIN_TTL_SECONDS = 60`, `DEFAULT_TTL_SECONDS = 3600`, `MAX_TTL_SECONDS = 86400`, `MIN_LEASE_SECONDS = 30`, `DEFAULT_LEASE_SECONDS = 120`, `MAX_LEASE_SECONDS = 600`, `MAX_ATTEMPTS = 3`, `PRUNE_AFTER_SECONDS = 7 * 86400`.
- Tool names: `list_agents`, `ask`, `check_inbox`, `reply`, `get_reply`, `cancel`. Status strings in JSON: `queued`, `claimed`, `answered`, `failed`, `expired`, `cancelled`.
- Follow repo conventions: doc comments on modules/functions, one commit per task, run tests before each commit.

## Review Focus

- Two agents call `check_inbox` at the same moment: each queued request is claimed by exactly one of them, oldest first (Task 1 concurrent test).
- A reply arrives with a wrong claim token, or after the lease expired and another agent re-claimed: the reply is refused and no answer is overwritten (Task 1 tests, Task 3 test).
- Target resolution and identity: asking by an ambiguous name or a disabled/missing key is refused with a useful message; passing `from` in arguments cannot change the sender; a third key cannot read or cancel someone else's request (Task 2 and Task 3 tests).
- Boundaries: whitespace-only or >4000-character (counted in `chars()`, multibyte safe) bodies rejected; self-ask, depth >4 and the 21st queued request rejected (Task 2 test).
- `ask` with `wait_seconds`: returns `answered` + reply when a reply lands in time, otherwise returns the request id with its current status, never blocks past 20 s (Task 2 wait test).

---

### Task 1: State queue storage (migration 0010 + `memora_state::relay`)

**Files:**
- Create: `crates/state/migrations/0010_relay.sql`
- Create: `crates/state/src/relay.rs`
- Modify: `crates/state/src/migrate.rs` (append `0010_relay.sql` to `MIGRATIONS`)
- Modify: `crates/state/src/lib.rs` (add `pub mod relay;`)
- Test: `crates/state/tests/relay.rs`

**Interfaces:**
- Produces: `memora_state::relay::{Status, Request, NewRequest, insert, get, sweep, claim_next, reply, cancel, queued_by, prune, MAX_BODY_CHARS}` with the signatures below.

- [ ] **Step 1: Write the failing test**

Create `crates/state/tests/relay.rs`. Helper `db()` opens `Db::open_temp()` and creates keys `k_a`/`k_b` via `memora_state::keys::create` (same `NewApiKey` shape as `crates/mcp/tests/collab.rs:34`). Helper `new(id, from, to, now, expires_at) -> NewRequest`. Tests:

```rust
#[test]
fn claim_is_oldest_first_and_concurrent_claims_take_each_once() {
    // Insert r1, r2 (both k_a -> k_b). In two std::thread::spawn threads, each running
    // db.write(|tx| { sweep(tx, now, 3)?; claim_next(tx, "k_b", token, 120, now) }),
    // claim once. Collect the two claimed ids: exactly one Some(r1), one Some(r2),
    // never the same id twice, never None. A third claim_next returns Ok(None).
}

#[test]
fn lease_expiry_requeues_then_expires_after_max_attempts() {
    // Claim with lease 10 at t=100. sweep(tx, 111, 3) -> status Queued, attempts 1,
    // claim_token None. Claim again with token "c2" -> attempts 2. sweep at 200 -> Queued.
    // Claim with "c3" -> attempts 3. sweep at 300 -> Expired.
}

#[test]
fn reply_requires_matching_token_and_claimed_state() {
    // r1 unanswered (Queued): reply(..., "answered", "hi") -> Err Conflict.
    // Claim as k_b with token "tok": reply from k_a or wrong token "bad" -> Err Conflict,
    // row still Claimed. reply with ("k_b", "tok", Status::Answered, "done", 120) -> Ok,
    // status Answered, replied text "done". Second reply -> Err Conflict.
}

#[test]
fn cancel_only_queued_and_only_by_sender() {
    // Queued r1: cancel by k_b -> Err NotFound, cancel by k_a -> Cancelled.
    // Claimed r2: cancel by k_a -> Err Conflict, status still Claimed.
}

#[test]
fn sweep_expires_old_queued_and_prune_keeps_open_rows() {
    // Queued r with expires_at 50: sweep(now 60) -> Expired.
    // Answered row updated_at 10, queued row updated_at 10: prune(updated_before 20)
    // returns 1 and only the queued row remains. queued_by counts only status='queued'
    // for that from_key.
}
```

- [ ] **Step 2: Run it and see it fail**

Run: `cargo test -p memora-state --test relay`
Expected: compile error (`unresolved import memora_state::relay`).

- [ ] **Step 3: Add the migration and repository**

`crates/state/migrations/0010_relay.sql`:

```sql
CREATE TABLE relay_request (
  id               TEXT PRIMARY KEY,
  from_key         TEXT NOT NULL REFERENCES api_key(id),
  to_key           TEXT NOT NULL REFERENCES api_key(id),
  from_session     TEXT,
  body             TEXT NOT NULL,
  status           TEXT NOT NULL DEFAULT 'queued'
                   CHECK (status IN ('queued','claimed','answered','failed','expired','cancelled')),
  depth            INTEGER NOT NULL DEFAULT 0,
  root_id          TEXT,
  claim_token      TEXT,
  claimed_at       INTEGER,
  lease_expires_at INTEGER,
  attempts         INTEGER NOT NULL DEFAULT 0,
  expires_at       INTEGER NOT NULL,
  reply            TEXT,
  answered_at      INTEGER,
  created_at       INTEGER NOT NULL,
  updated_at       INTEGER NOT NULL
);
CREATE INDEX relay_inbox ON relay_request(to_key, status, created_at);
CREATE INDEX relay_outbox ON relay_request(from_key, created_at);
```

Append `include_str!("../migrations/0010_relay.sql"),` to `MIGRATIONS` in `crates/state/src/migrate.rs` (no triggers, so `REVISION_TRIGGERS` stays unchanged). Add `pub mod relay;` in `crates/state/src/lib.rs`.

`crates/state/src/relay.rs` exact public API:

```rust
pub const MAX_BODY_CHARS: usize = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status { Queued, Claimed, Answered, Failed, Expired, Cancelled }
impl Status { pub fn as_str(self) -> &'static str; } // lowercase names above
impl std::str::FromStr for Status { type Err = Error; } // unknown -> Error::invalid("status", ...)

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub id: String, pub from_key: String, pub to_key: String,
    pub from_session: Option<String>, pub body: String, pub status: Status,
    pub depth: i64, pub root_id: Option<String>, pub claim_token: Option<String>,
    pub claimed_at: Option<i64>, pub lease_expires_at: Option<i64>, pub attempts: i64,
    pub expires_at: i64, pub reply: Option<String>, pub answered_at: Option<i64>,
    pub created_at: i64, pub updated_at: i64,
}

pub struct NewRequest<'a> {
    pub id: &'a str, pub from_key: &'a str, pub to_key: &'a str,
    pub from_session: Option<&'a str>, pub body: &'a str, pub depth: i64,
    pub root_id: Option<&'a str>, pub expires_at: i64,
}

pub fn insert(tx: &Transaction<'_>, new: &NewRequest<'_>, now: i64) -> Result<Request>;
pub fn get(conn: &Connection, id: &str) -> Result<Option<Request>>;
pub fn sweep(tx: &Transaction<'_>, now: i64, max_attempts: i64) -> Result<usize>;
pub fn claim_next(tx: &Transaction<'_>, to_key: &str, claim_token: &str, lease_seconds: i64, now: i64) -> Result<Option<Request>>;
pub fn reply(tx: &Transaction<'_>, id: &str, to_key: &str, claim_token: &str, status: Status, message: &str, now: i64) -> Result<Request>;
pub fn cancel(tx: &Transaction<'_>, id: &str, from_key: &str, now: i64) -> Result<Request>;
pub fn queued_by(conn: &Connection, from_key: &str) -> Result<i64>;
pub fn prune(tx: &Transaction<'_>, updated_before: i64) -> Result<usize>;
```

Notes for the body: one private `row(&rusqlite::Row) -> rusqlite::Result<Request>` maps all 17 columns; `insert` sets `status='queued'`, timestamps `now`, and returns `get(tx, id)`; `sweep` runs two UPDATEs — `status='expired'` for `status='queued' AND expires_at <= now`, and for `status='claimed' AND lease_expires_at <= now` set `status = CASE WHEN attempts >= max_attempts THEN 'expired' ELSE 'queued' END`, clearing `claim_token`/`claimed_at`/`lease_expires_at`, always `updated_at = now`; `claim_next` uses `UPDATE ... WHERE id = (SELECT id FROM relay_request WHERE to_key=?4 AND status='queued' ORDER BY created_at, id LIMIT 1) RETURNING ...` fetched with `.optional()`; `reply` treats missing row or wrong `to_key` as `Error::NotFound("request not found")`, non-`Claimed` as `Error::Conflict(format!("request is {}; only a claimed request can be answered", r.status.as_str()))`, and token mismatch (compare with `crate::constant_time_eq`) as `Error::Conflict("claim token does not match".into())`, then updates only `WHERE id=? AND status='claimed' AND claim_token=?`; `cancel` does the same ownership check against `from_key` and refuses non-`Queued` with `Error::Conflict(format!("cannot cancel: request is {}", r.status.as_str()))`; `prune` deletes finished rows (`answered/failed/expired/cancelled`) with `updated_at < updated_before`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p memora-state --test relay`
Expected: 5 passed. Also run `cargo test -p memora-state` (schema tests must still pass).

- [ ] **Step 5: Commit**

```powershell
git add crates/state/migrations/0010_relay.sql crates/state/src/relay.rs crates/state/src/migrate.rs crates/state/src/lib.rs crates/state/tests/relay.rs
git commit -m "feat(state): relay_request queue table and repository"
```

---

### Task 2: `memora-relay` policy crate

**Files:**
- Create: `crates/relay/Cargo.toml`
- Create: `crates/relay/src/lib.rs`
- Modify: `Cargo.toml` (root workspace `members`: add `"crates/relay"`)
- Test: `crates/relay/tests/relay_logic.rs`

**Interfaces:**
- Consumes: Task 1 `memora_state::relay::*`, `memora_state::keys::{list, ApiKey, Scope}`, `memora_state::Db`, `memora_gateway::random_token`.
- Produces: constants listed in Global Constraints plus `memora_relay::{is_tool, Actor, Relay}` with methods:

```rust
pub fn is_tool(name: &str) -> bool; // TOOL_NAMES contains name

#[derive(Debug, Clone)]
pub struct Actor { pub id: String, pub name: String, pub session: Option<String> }
impl Actor {
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self;          // session: None
    pub fn in_session(self, session: Option<&str>) -> Self;                      // trims; blank -> None
}

#[derive(Clone)]
pub struct Relay { db: Db }
impl Relay {
    pub fn new(db: Db) -> Self;
    pub fn list_agents(&self, me: &Actor) -> anyhow::Result<Value>;
    pub fn ask(&self, from: &Actor, to: &str, message: &str, parent_id: Option<&str>, wait_seconds: u64, ttl_seconds: i64) -> anyhow::Result<Value>;
    pub fn check_inbox(&self, me: &Actor, limit: usize, lease_seconds: i64) -> anyhow::Result<Value>;
    pub fn reply(&self, me: &Actor, request_id: &str, claim_token: &str, status: &str, message: &str) -> anyhow::Result<Value>;
    pub fn get_reply(&self, me: &Actor, request_id: &str) -> anyhow::Result<Value>;
    pub fn cancel(&self, me: &Actor, request_id: &str) -> anyhow::Result<Value>;
}
```

JSON shapes produced (exact keys):

- `list_agents`: `{"agents":[{"id":"k_a","name":"full-agent","self":true}, ...]}` — enabled keys with `Scope::Mcp`, sorted by name then id.
- `ask`: `{"id":"r_...","status":"queued|claimed|answered|failed|expired","reply":null|"text","to":{"id","name"}}`.
- `check_inbox`: `{"items":[{"id","from":{"id","name"},"body","depth","claim_token","lease_expires_at","attempts"}]}`.
- `reply`: `{"id","status":"answered|failed"}`.
- `get_reply`: `{"id","status","reply":null|"text","from":{"id","name"},"to":{"id","name"},"depth","created_at","expires_at","answered_at"}`.
- `cancel`: `{"id","status":"cancelled"}`.

- [ ] **Step 1: Write the failing tests**

Create `crates/relay/tests/relay_logic.rs` with the same key-seeding helper shape as `crates/mcp/tests/collab.rs` (keys `k_a` "full-agent", `k_b` "other-agent", plus `k_c` "third-agent", and a disabled key `k_off` "off-agent" with `enabled: false` set via `keys::update` or direct SQL). Tests:

```rust
#[test]
fn list_agents_lists_enabled_relay_capable_keys() {
    // a() = Actor::new("k_a", "full-agent").
    // v["agents"] == [{"id":"k_a","name":"full-agent","self":true},
    //                 {"id":"k_b","name":"other-agent","self":false},
    //                 {"id":"k_c","name":"third-agent","self":false}]; k_off absent.
}

#[test]
fn ask_resolves_target_by_id_or_unique_name_and_rejects_bad_targets() {
    // ask(a, "k_b", "hi", None, 0, 3600) -> status "queued", id starts with "r_".
    // ask(a, "Other-Agent", ...) resolves to {"id":"k_b","name":"other-agent"}.
    // ask(a, "nobody", ..) -> Err message contains "agent not found".
    // ask(a, "off-agent", ..) -> Err "agent not found".
    // ask(a, "full-agent", ..) (self by name) and ask(a, "k_a", ..) -> Err contains "cannot ask yourself".
    // Add a second enabled key named "other-agent" (K_dup): ask(a, "other-agent", ..) -> Err contains
    // "ambiguous" and lists the matching ids.
}

#[test]
fn limits_reject_long_body_deep_chain_self_and_full_queue() {
    // message "   " -> Err "message is required".
    // message = "😀".repeat(4001) -> Err contains "4000" (chars, not bytes); 4000 emoji accepted.
    // parent_id from a request of depth 4 -> Err contains "depth limit".
    // 20 queued asks from k_a -> Ok; 21st -> Err contains "too many open queued requests".
    // wait_seconds 21 -> Err; ttl_seconds 59 or 86401 -> Err.
}

#[test]
fn parent_id_sets_depth_and_root_and_only_for_claimed_recipient() {
    // a asks b: r1 depth 0, root_id r1. b check_inbox -> claim r1. b asks c with
    // parent_id = r1 -> r2 depth 1, root_id r1. a asks with parent_id = r1 -> Err
    // "parent_id not found". b asks with parent_id "r_nope" -> Err "parent_id not found".
}

#[test]
fn two_agents_claim_queued_once_and_reply_roundtrip() {
    // a asks b "one" and "two"; b check_inbox(limit 5) claims both (oldest first).
    // c check_inbox -> items []. b reply(r1, token, "answered", "done") -> answered.
    // a get_reply(r1) status answered, reply "done"; c get_reply(r1) -> Err
    // "request not found"; c cancel(r1) -> Err "request not found".
    // b reply with wrong token -> Err contains "claim token does not match".
    // failed path: reply(r2, tok, "failed", "") -> status failed, reply null.
    // b check_inbox(limit 0/limit 21/lease 20/lease 601) -> Err.
}

#[test]
fn ask_waits_and_returns_reply_when_it_arrives() {
    // Spawn a thread with Relay clone: sleep 200 ms, check_inbox as b, reply r with "pong".
    // Main: ask(a, "k_b", "ping", None, wait_seconds 5, 3600) -> status "answered", reply "pong".
    // Then ask(a, "k_b", "no one answers", None, wait_seconds 1, 3600) -> status "queued", reply null.
}
```

- [ ] **Step 2: Run and see them fail**

Run: `cargo test -p memora-relay`
Expected: error that package `memora-relay` does not exist (or unresolved imports after adding the stub).

- [ ] **Step 3: Implement crate**

`crates/relay/Cargo.toml`: package `memora-relay`, `version.workspace = true`, `edition.workspace = true`; dependencies `memora-state = { path = "../state" }`, `memora-gateway = { path = "../gateway" }`, `anyhow.workspace = true`, `serde_json.workspace = true`. Add `"crates/relay"` to root `Cargo.toml` `members`.

Implementation rules:
- Every public method first takes `now = memora_state::now()`. Mutating methods run one `db.write(|tx| ...)` that calls `relay::sweep(tx, now, MAX_ATTEMPTS)` and `relay::prune(tx, now - PRUNE_AFTER_SECONDS)` in the same transaction; `ask` inserts in that same closure (context error with `anyhow::Context`).
- Target resolution helper `fn resolve_target(conn, to, self_id) -> anyhow::Result<(String, String)>`: read `keys::list(conn)`, keep `k.enabled && k.has_scope(Scope::Mcp)`, match `k.id == to` else unique case-insensitive `k.name.eq_ignore_ascii_case(to.trim())`; zero matches → `anyhow::bail!("agent not found: {to}")`; >1 → `anyhow::bail!("agent name {to} is ambiguous; use its id: {}", ids.join(", "))`; resolved id == `self_id` → `anyhow::bail!("cannot ask yourself")`.
- Body check `fn check_message(field, text, required)`: trim, if required and empty bail `"{field} is required"`, if `chars().count() > MAX_BODY_CHARS` bail `"{field} must be at most {MAX_BODY_CHARS} characters"`.
- ID/token creation: `memora_gateway::random_token("r_")`, `random_token("c_")`. Parent: `relay::get` must exist and `to_key == from.id`, else bail `"parent_id not found"`; `depth = parent.depth + 1`, `root_id = parent.root_id.unwrap_or(parent.id)`; if `depth > MAX_DEPTH` bail `"relay depth limit (4) reached: reply to the request instead of asking another agent"`. Without parent: `depth = 0`, `root_id = Some(new id)`.
- `ask` admission after sweep: `relay::queued_by(tx, &from.id)? >= MAX_QUEUED` → bail `"too many open queued requests (20); wait for replies or cancel one"`.
- `ask` waiting: if `wait_seconds > 0`, loop `Instant::now() < deadline` reading `db.read(relay::get(id))`; return as soon as status is `Answered`, `Failed`, `Expired` or `Cancelled`; sleep `Duration::from_millis(250)`; after the loop read once more. Final status comes from the row; `reply` maps empty stored text to `null`.
- `check_inbox`: validate `1..=20` limit and `30..=600` lease (`bail!("limit must be 1-20")`, `bail!("lease_seconds must be 30-600")`), then loop `limit` times: one `db.write` calling sweep + `claim_next(tx, &me.id, &random_token("c_"), lease_seconds, now)`; stop at first `None`; map `from_key` through `keys::list` name map (fallback id).
- `reply`: status must be `"answered"` or `"failed"` (`bail!("status must be answered or failed")`); `"answered"` requires non-empty message, `"failed"` allows empty; both `<= 4000` chars; call `relay::reply` mapping `memora_state::Error` to `anyhow` with its message intact.
- `get_reply`: `relay::get` → if `None` or caller is neither `from_key` nor `to_key` bail `"request not found"`. `cancel`: only `from_key` reaches `relay::cancel`, anything else bails `"request not found"`.
- `list_agents`: filter as in resolve_target, map to `{"id","name","self": k.id == me.id}`, sort by `(name, id)`.

- [ ] **Step 4: Run tests**

Run: `cargo test -p memora-relay`
Expected: 6 passed. Run `cargo check -p memora-relay`.

- [ ] **Step 5: Commit**

```powershell
git add Cargo.toml crates/relay
git commit -m "feat(relay): in-Memora agent relay policy crate"
```

---

### Task 3: MCP tools, `Caller.session`, and HTTP session wiring

**Files:**
- Create: `crates/mcp/src/relay_tools.rs`
- Modify: `crates/mcp/Cargo.toml` (add `memora-relay = { path = "../relay" }`)
- Modify: `crates/mcp/src/lib.rs` (add `pub mod relay_tools;`, `catalog()`, `all_tool_names()`, `McpServer` field + `new`, `call_tool_inner`, `answer`, `Caller` field + builder)
- Modify: `crates/http/src/lib.rs` (h_mcp caller construction)
- Test: `crates/mcp/tests/relay.rs`

**Interfaces:**
- Consumes: Task 2 `memora_relay::{Relay, Actor, is_tool}`.
- Produces: `Caller.session: Option<String>` and `Caller::in_session(self, session: Option<&str>) -> Self`; `relay_tools::specs() -> Vec<ToolSpec>`; `relay_tools::call(relay: &memora_relay::Relay, caller: &Caller, name: &str, args: &Value) -> anyhow::Result<Value>`; `McpServer` field `relay: memora_relay::Relay`.

- [ ] **Step 1: Write the failing test**

Create `crates/mcp/tests/relay.rs` reusing the `scratch`/`server`/`agent`/`call`/`ok`/`fails` helpers from `crates/mcp/tests/collab.rs` (keys `k_a`, `k_b`, `k_c`). Tests:

```rust
#[test]
fn relay_tools_are_server_identified_and_require_api_key() {
    // tools/list for an agent contains all six relay tool names.
    // owner() Caller::full("alice") calls list_agents -> isError true, text contains
    // "API-key".
    // a() calls ask {"to":"k_b","message":"hi","from":"k_b"} -> isError true, text contains
    // `unknown argument` and `from` (check_args rejects unknown args; no from argument exists).
    // a() calls ask {"to":"k_b","message":"hi"} -> ok; b() check_inbox ->
    // items[0]["from"] == {"id":"k_a","name":"full-agent"}.
}

#[test]
fn relay_roundtrip_via_mcp_tools() {
    // a ask to k_b; b check_inbox claims; b reply answered; a get_reply sees reply;
    // b get_reply works too (recipient). c get_reply and c cancel -> fails "not found".
    // a cancel on a new queued request -> status cancelled.
    // b reply to already answered request -> fails mentioning claimed/answered.
}

#[test]
fn relay_mcp_arguments_and_identity_are_enforced() {
    // a ask missing message -> isError true (schema check).
    // a ask {"to":"k_b","message":"hi","wait_seconds":99} -> fails "wait_seconds".
    // caller constructed with Caller::key("k_a", ...).named("other-agent")
    // .in_session(Some("sess-1")) asking k_b: request is recorded from key id "k_a"
    // (get_reply from "k_a" works), regardless of its display name.
    // owner/browser caller cannot cancel a request.
}

#[test]
fn relay_depth_and_wait_through_tools() {
    // Chain a->b->c->... via parent_id 5 levels: 5th ask fails containing "depth limit".
    // Spawn thread calling b check_inbox+reply after 200ms; a ask wait_seconds 5 returns
    // status "answered" with reply text.
}
```

- [ ] **Step 2: Run and see it fail**

Run: `cargo test -p memora-mcp --test relay`
Expected: compile error / unknown tools.

- [ ] **Step 3: Implement**

1. `Caller` (`crates/mcp/src/lib.rs`): add field `pub session: Option<String>` (doc: the client's `Mcp-Session-Id` on this request; for correlation only). Set `session: None` in `full` and `key`; add builder:

```rust
pub fn in_session(mut self, session: Option<&str>) -> Self {
    let s = session.map(str::trim).unwrap_or("");
    self.session = (!s.is_empty()).then(|| s.to_string());
    self
}
```

2. `crates/http/src/lib.rs` in `h_mcp` after building the caller (before `.at_base(...)`): append `.in_session(session.as_deref())` to the match result.

3. `crates/mcp/src/relay_tools.rs`:
   - `pub fn specs() -> Vec<ToolSpec>` — six specs with `category: "relay"`, using a local `spec(...)` helper identical to `tools.rs:12`. Descriptions must state they are for agent-to-agent requests (brief, one `when` line each):
     - `list_agents`: props `{}`, required `[]`.
     - `ask`: props `to` (string: agent id or unique name), `message` (string), `parent_id` (string, optional: request you are answering), `wait_seconds` (integer default 0 min 0 max 20), `ttl_seconds` (integer default 3600 min 60 max 86400); required `["to","message"]`.
     - `check_inbox`: props `limit` (integer default 5 min 1 max 20), `lease_seconds` (integer default 120 min 30 max 600); required `[]`.
     - `reply`: props `request_id` (string), `claim_token` (string), `status` (string enum `["answered","failed"]` default `"answered"`), `message` (string); required `["request_id","claim_token"]`.
     - `get_reply`: props `request_id`; required `["request_id"]`. `cancel`: same.
   - `pub fn call(relay, caller, name, args) -> anyhow::Result<Value>`: first `if caller.perms.is_none() { anyhow::bail!("relay tools are for API-key agents only; open a key for this agent and call /mcp with it"); }`; build `Actor::new(caller.id.clone(), caller.actor().to_string()).in_session(caller.session.as_deref())`; parse args with `as_str`/`as_u64`/`as_i64` defaults from the schema (clamp-free; relay validates ranges and returns its exact errors); `reply` status defaults `"answered"` and message defaults `""`; dispatch to the matching `Relay` method.
4. `crates/mcp/src/lib.rs`:
   - `pub mod relay_tools;`
   - `catalog()`: `v.extend(relay_tools::specs());`
   - `all_tool_names()`: `v.extend(relay_tools::specs().iter().map(|t| t.name));` (before sort)
   - `McpServer`: add field `relay: memora_relay::Relay`; in `new`, after constructing `db`, `relay: memora_relay::Relay::new(db.clone())` (compute before moving `db` into the struct).
   - `call_tool_inner`: at the very top, `if memora_relay::is_tool(name) { return self.call_tool_traced(name, args, caller); }` so relay tools get activity tracing but skip vault `outside::tracked`.
   - `answer()`: at the very top, `if memora_relay::is_tool(name) { return relay_tools::call(&self.relay, caller, name, args); }`.
   - Check `crates/mcp/Cargo.toml` dependency added.

- [ ] **Step 4: Run tests**

Run: `cargo test -p memora-mcp --test relay` then `cargo test -p memora-mcp --test permissions --test collab --test presets`
Expected: all pass (presets may still pass; Task 4 adds relay tools to presets).

- [ ] **Step 5: Commit**

```powershell
git add crates/mcp crates/http/src/lib.rs
git commit -m "feat(mcp): relay tools (ask, reply, inbox) with server-derived identity"
```

---

### Task 4: Presets, tool groups, scope classification

**Files:**
- Modify: `crates/mcp/src/toolset.rs` (`group_of`: `"relay" => "agents"`)
- Modify: `crates/mcp/src/activity.rs` (`READ_ONLY` += `"list_agents"`, `"check_inbox"`, `"get_reply"`)
- Modify: `crates/mcp/src/lib.rs` (`key_presets()`: `reader` += `list_agents`, `check_inbox`, `get_reply`; `notes` += all six)
- Test: `crates/mcp/tests/relay.rs` (append preset/scope test)

**Interfaces:**
- Consumes: Task 3 tool names; `crates/mcp/src/activity.rs::is_read_only` which `Caller` scope checks use via `required_scope`.

- [ ] **Step 1: Write the failing test**

Append to `crates/mcp/tests/relay.rs`:

```rust
#[test]
fn relay_tools_are_in_presets_groups_and_scopes() {
    // memora_mcp::required_scope("check_inbox") == None; get_reply, list_agents None;
    // required_scope("ask") == Some("write"); reply and cancel Some("write").
    // key_presets(): reader tools contain list_agents/check_inbox/get_reply and not ask;
    // notes tools contain all six; kanban contains none of the six.
    // tools/list for a reader-scoped key lists check_inbox and not ask.
}
```

- [ ] **Step 2: Run and see it fail**

Run: `cargo test -p memora-mcp --test relay relay_tools_are_in_presets_groups_and_scopes`
Expected: FAIL (required_scope("ask") is None today because not in READ_ONLY means write — actually ask returns Some("write") already; the preset assertions fail).

- [ ] **Step 3: Implement the three edits** described in Files above. In `toolset.rs::group_of`, match `category` with `"relay" => "agents"`; the existing `("agents", ...)` entry in `GROUPS` already covers the group, and `toolset`'s index test requires every catalog tool to be listed.

- [ ] **Step 4: Run tests**

Run: `cargo test -p memora-mcp`
Expected: all tests pass, including `toolset` unit tests, `presets`, `permissions`, `relay`.

- [ ] **Step 5: Commit**

```powershell
git add crates/mcp/src/toolset.rs crates/mcp/src/activity.rs crates/mcp/src/lib.rs crates/mcp/tests/relay.rs
git commit -m "feat(mcp): group relay tools under agents and add them to key presets"
```

---

### Task 5: Documentation and full verification

**Files:**
- Modify: `docs/MCP.md` (catalog size 89 → 95 and a `relay` section with the six tools, identity rule, limits, polling guidance)
- Modify: `docs/ARCHITECTURE.md` ("six crates" → seven; add `memora-relay` row; dependencies sentence)
- Modify: `docs/DATABASE.md` (migration 10 row + `relay_request` table description)
- Modify: `docs/superpowers/specs/2027-01-01-memora-relay-design.md` only if implementation names differ (keep it truthful)

**Interfaces:** none.

- [ ] **Step 1: Update the three docs** with exact facts: tool names and JSON shapes from Task 2, constants from Global Constraints, identity from API key id, messages stored in `memora.db` not the vault, polling `check_inbox` (no push stream), browser/owner callers refused, preset membership from Task 4.

- [ ] **Step 2: Run the full workspace checks**

Run: `cargo test --workspace`
Expected: all tests pass (this includes `memora-relay`, `memora-mcp`, `memora-http`, `memora-state`, `memora-cli`). If pre-existing failures appear, record them and confirm they also fail on commit `1603fe1` before attributing them to this work.

Run: `cargo check --workspace`
Expected: success.

- [ ] **Step 3: Smoke test on the local install (optional, report only)**

If the owner wants it live: build the binary from this repo (`cargo build -p memora-http` or the repo's documented build; the installed npm binary at `C:\Users\BerkahGreenShop\AppData\Roaming\npm\node_modules\@codrihub\memora` is a different, prebuilt 3.5.3 — do NOT overwrite it without the owner's explicit go-ahead). The local server on `localhost:8400` keeps running untouched.

- [ ] **Step 4: Commit**

```powershell
git add docs
git commit -m "docs: document memora-relay tools and storage"
```
