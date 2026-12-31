# Memora Relay UI (viewer + owner cancel) — design

Date: 2027-01-01
Status: approved in conversation (approach B), short design for a small change

## Intent and why

The relay is real and tested over MCP, but the owner cannot see what agents are
asking each other. The web UI should show the `relay_request` queue and let the
owner withdraw a stuck `queued` request. This is a test/inspection surface for
the new feature; the relay stays an MCP feature underneath.

## Goals

- An owner-only web page **Relay** under the Agents panel (`/agents/relay`).
- List `relay_request` rows newest first with sender/recipient names, status,
  body, reply, attempts, depth and times.
- Status filter chips with counts (`all`, plus each of `queued`, `claimed`,
  `answered`, `failed`, `expired`, `cancelled`).
- Owner can cancel a `queued` request from the page (button + confirm).
- Small additive polish: add the `relay` tool category label/description to
  the web tool catalogue (`web/src/views/tools.ts`).

## Non-goals

- No sending or replying from the browser (browser callers remain refused by
  the relay tools; the design rule "only API-key callers may use the relay
  tools" is unchanged).
- No change to MCP relay tool semantics, limits, or storage schema.
- No realtime push; the page refreshes on open, on demand, and while visible.

## Constraints

- Owner browser session only (`owner_only` for GET, `owner_acts` for POST,
  copied from `crates/http/src/review.rs`); API keys get 403.
- Never expose `claim_token` in the HTTP/UI payload.
- Relay rows live in `memora.db` (`relay_request`), never in the vault.
- Lazy sweep/prune before listing so expired leases/TTLs show correctly.
- Keep the existing cargo tests and `web` typecheck/build green.

## Approaches considered

- **A** — read-only Relay page (list + detail, no actions). Smallest.
- **B** — A + owner cancel for queued requests. **Chosen**: the owner gets a way
  to clear a request that is stuck before a recipient claims it, still without
  giving the browser any send/reply power.
- **C** — B + owner send form. Rejected: needs a new identity/security rule for
  browser-sent requests, which the relay intentionally forbids.

## Design

### State (`crates/state/src/relay.rs`)
- `list(conn, status: Option<Status>, limit: usize) -> Result<Vec<Request>>`:
  newest first (`created_at DESC, rowid DESC`), optional status filter.
- `counts(conn) -> Result<HashMap<Status, i64>>` (or fixed struct/array) for
  the filter chips.

### Relay policy (`crates/relay/src/lib.rs`)
- `owner_requests(&self, status: Option<&str>, limit: i64) -> anyhow::Result<Value>`:
  inside `db.write`, run `sweep` + `prune`, then `list`/`counts`; resolve key
  ids to display names via `keys::list` (fallback to the id); validate status
  and limit (default 100, 1..=500). Returns
  `{requests: [{id, status, from:{id,name}, to:{id,name}, body, reply, depth,
  root_id, attempts, created_at, expires_at, claimed_at, lease_expires_at,
  answered_at, updated_at}], counts: {"all": n, "queued": n, ...}}`.
- `owner_cancel(&self, request_id: &str) -> anyhow::Result<Value>`: inside
  `db.write`, load the row; 404-style error (`request not found`) when missing;
  reuse `state::relay::cancel(tx, id, &row.from_key, now)` so only a `queued`
  row becomes `cancelled`; conflict error ("cannot cancel: request is <status>")
  otherwise. Returns the updated request in the same shape as above.
- Expose both through `McpServer` wrappers (`st.mcp.relay_*`) like the existing
  approval helpers, or hold a `Relay` on `AppState`; plan decides the smallest
  touch.

### HTTP (`crates/http/src/relay.rs`, new module, router merged in `lib.rs`)
- `GET /api/relay/requests?status=&limit=` — `owner_only`.
  `status` validated against the six values (empty/absent = all); bad
  status/limit -> 400. Returns the `owner_requests` JSON.
- `POST /api/relay/requests/{id}/cancel` — `owner_acts` (CSRF). Returns
  `{ok:true, ...}` with the updated row; 404 when missing; 409 on conflict.
- No new auth, no-store/no caching headers as the other owner endpoints do.

### Web
- `Page` union in `web/src/state.ts` gains `'relay'`.
- `PAGE_META.relay`: label/title `Relay`, hint "Requests agents sent each
  other", icon `agents` (existing), group `system`, path `/agents/relay`.
  Router resolves `/agents/relay` to the new page (must not collide with the
  `/agents/approvals` rule).
- `NAV_GROUPS` and `PANELS.agents.pages` include `relay` (Agents panel, next to
  Approvals/Activity).
- `web/src/views/relay.ts` (registered in `web/src/main.ts`):
  - Header + filter chips with counts + Refresh button.
  - Request list; selecting one opens a detail pane: full body, reply,
    metadata, and for `queued` rows a **Cancel request** button with confirm
    calling the POST route; after cancel, refresh list and detail.
  - Empty state ("No relay requests yet"), error banner on failure, poll while
    page visible (existing `whileVisible` helper, ~5s) and stop when hidden.
- Add `relay` to `CATEGORIES` in `web/src/views/tools.ts` with label `Relay`
  and a one-line description (six tools already carry category `relay`).

### Tests
- State: list order/filter/limit, counts, cancel only when queued.
- Relay policy: owner_requests shape + names + counts + sweep, owner_cancel
  queued -> cancelled, conflict for answered/claimed, not found.
- HTTP: owner GET list and POST cancel work; API key refused (403); CSRF
  missing refused; 404/409 paths; claim_token absent from JSON.
- Web: `npm run typecheck` and `npm run build`; manual check on 8401.

## Open items for the builder

- Check how `AppState` reaches `McpServer`/db and pick the smallest wiring.
- Follow existing test helpers for HTTP owner-session tests.
- Rebuild web assets + release binary and restart the 8401 test instance to
  verify the page in a browser (without touching the npm server on 8400).
- Commit the design + plan + implementation locally on `main`; do not push.
