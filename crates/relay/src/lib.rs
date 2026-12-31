//! `memora-relay`: the local agent-to-agent request queue policy for Memora.
//!
//! No SQL lives here — `memora_state::relay` owns the `relay_request` table. This crate
//! resolves agent targets from API keys, enforces limits (depth, queued count, message
//! length, wait time), and shapes the JSON the MCP tools return. Identity always comes
//! from the caller's API key; there is no sender argument.

use memora_state::keys::{ApiKey, Scope};
use memora_state::relay::{self, Request, Status};
use memora_state::Db;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Deepest allowed `parent_id` chain (depth 0..=4; depth 5 is refused).
pub const MAX_DEPTH: i64 = 4;
/// Most queued requests one sender may have open at once.
pub const MAX_QUEUED: i64 = 20;
/// Longest message, in characters.
pub const MAX_BODY_CHARS: usize = 4000;
/// Longest `ask` wait for a reply, in seconds (under the 30 s HTTP timeout).
pub const MAX_WAIT_SECONDS: u64 = 20;
/// Shortest request TTL, in seconds.
pub const MIN_TTL_SECONDS: i64 = 60;
/// Default request TTL, in seconds.
pub const DEFAULT_TTL_SECONDS: i64 = 3600;
/// Longest request TTL, in seconds.
pub const MAX_TTL_SECONDS: i64 = 86400;
/// Shortest claim lease, in seconds.
pub const MIN_LEASE_SECONDS: i64 = 30;
/// Default claim lease, in seconds.
pub const DEFAULT_LEASE_SECONDS: i64 = 120;
/// Longest claim lease, in seconds.
pub const MAX_LEASE_SECONDS: i64 = 600;
/// Claim attempts before an expired lease turns the request `expired`.
pub const MAX_ATTEMPTS: i64 = 3;
/// Finished requests older than this are pruned lazily.
pub const PRUNE_AFTER_SECONDS: i64 = 7 * 86400;

/// Names of the MCP tools served by the relay.
pub const TOOL_NAMES: &[&str] = &[
    "list_agents",
    "ask",
    "check_inbox",
    "reply",
    "get_reply",
    "cancel",
];

/// True when `name` is one of the relay tools.
pub fn is_tool(name: &str) -> bool {
    TOOL_NAMES.contains(&name)
}

/// The calling agent: its API key id, display name and the MCP session on this request.
#[derive(Debug, Clone)]
pub struct Actor {
    pub id: String,
    pub name: String,
    pub session: Option<String>,
}

impl Actor {
    /// An actor with no session attached.
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            session: None,
        }
    }

    /// Attach the `Mcp-Session-Id` of the current request (trimmed; blank means none).
    pub fn in_session(mut self, session: Option<&str>) -> Self {
        let s = session.map(str::trim).unwrap_or("");
        self.session = (!s.is_empty()).then(|| s.to_string());
        self
    }
}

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

/// The relay, backed by the shared state database.
#[derive(Clone)]
pub struct Relay {
    db: Db,
}

fn any_err(e: memora_state::Error) -> anyhow::Error {
    anyhow::anyhow!("{e}")
}

fn state_err(e: anyhow::Error) -> memora_state::Error {
    memora_state::Error::Conflict(e.to_string())
}

/// Stored reply as JSON text, with empty text reported as `null`.
fn reply_text(r: &Request) -> Option<&str> {
    r.reply.as_deref().filter(|s| !s.is_empty())
}

fn check_message(field: &str, text: &str, required: bool) -> anyhow::Result<()> {
    if required && text.trim().is_empty() {
        anyhow::bail!("{field} is required");
    }
    if text.chars().count() > MAX_BODY_CHARS {
        anyhow::bail!("{field} must be at most {MAX_BODY_CHARS} characters");
    }
    Ok(())
}

/// Enabled API keys that can take part in the relay: MCP and write scopes, allowed
/// by their tool grant to claim (`check_inbox`) and answer (`reply`), and not blocked
/// by a global tool switch on either.
fn relay_keys(conn: &memora_state::Connection) -> memora_state::Result<Vec<ApiKey>> {
    let disabled = memora_state::tools::disabled(conn)?;
    if disabled.contains("check_inbox") || disabled.contains("reply") {
        return Ok(Vec::new());
    }
    Ok(memora_state::keys::list(conn)?
        .into_iter()
        .filter(|k| {
            k.enabled
                && k.has_scope(Scope::Mcp)
                && k.has_scope(Scope::Write)
                && k.tools.allows("check_inbox")
                && k.tools.allows("reply")
        })
        .collect())
}

/// Resolve `to` (a key id, or a unique case-insensitive key name) to `(id, name)`.
fn resolve_target(
    conn: &memora_state::Connection,
    to: &str,
    self_id: &str,
) -> anyhow::Result<(String, String)> {
    let keys = relay_keys(conn).map_err(any_err)?;
    if let Some(k) = keys.iter().find(|k| k.id == to) {
        if k.id == self_id {
            anyhow::bail!("cannot ask yourself");
        }
        return Ok((k.id.clone(), k.name.clone()));
    }
    let name = to.trim();
    let matches: Vec<&ApiKey> = keys
        .iter()
        .filter(|k| k.name.eq_ignore_ascii_case(name))
        .collect();
    match matches.len() {
        0 => anyhow::bail!("agent not found: {to}"),
        1 => {
            let k = matches[0];
            if k.id == self_id {
                anyhow::bail!("cannot ask yourself");
            }
            Ok((k.id.clone(), k.name.clone()))
        }
        _ => {
            let ids: Vec<&str> = matches.iter().map(|k| k.id.as_str()).collect();
            anyhow::bail!(
                "agent name {to} is ambiguous; use its id: {}",
                ids.join(", ")
            )
        }
    }
}

fn key_names(
    conn: &memora_state::Connection,
) -> memora_state::Result<HashMap<String, String>> {
    Ok(memora_state::keys::list(conn)?
        .into_iter()
        .map(|k| (k.id, k.name))
        .collect())
}

fn name_of(names: &HashMap<String, String>, id: &str) -> String {
    names.get(id).cloned().unwrap_or_else(|| id.to_string())
}

/// One request as the owner's Relay page sees it (never `claim_token`, never `from_session`).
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

impl Relay {
    /// Relay over `db` (the same `memora.db` the rest of the server uses).
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    /// List active agents that can use the relay.
    pub fn list_agents(&self, me: &Actor) -> anyhow::Result<Value> {
        let mut agents = self.db.read(relay_keys).map_err(any_err)?;
        agents.sort_by(|x, y| x.name.cmp(&y.name).then_with(|| x.id.cmp(&y.id)));
        let list: Vec<Value> = agents
            .into_iter()
            .map(|k| {
                json!({
                    "id": k.id,
                    "name": k.name,
                    "self": k.id == me.id,
                })
            })
            .collect();
        Ok(json!({"agents": list}))
    }

    /// Queue a request from `from` to `to`, optionally waiting up to `wait_seconds` for
    /// a reply. `parent_id` is the request being answered; it sets `depth` and `root_id`.
    pub fn ask(
        &self,
        from: &Actor,
        to: &str,
        message: &str,
        parent_id: Option<&str>,
        wait_seconds: u64,
        ttl_seconds: i64,
    ) -> anyhow::Result<Value> {
        if wait_seconds > MAX_WAIT_SECONDS {
            anyhow::bail!("wait_seconds must be 0-{MAX_WAIT_SECONDS}");
        }
        if !(MIN_TTL_SECONDS..=MAX_TTL_SECONDS).contains(&ttl_seconds) {
            anyhow::bail!("ttl_seconds must be {MIN_TTL_SECONDS}-{MAX_TTL_SECONDS}");
        }
        let body = message.trim();
        check_message("message", body, true)?;

        let now = memora_state::now();
        let id = memora_gateway::random_token("r");
        let (created, to_id, to_name) = self
            .db
            .write(|tx| {
                relay::sweep(tx, now, MAX_ATTEMPTS)?;
                relay::prune(tx, now - PRUNE_AFTER_SECONDS)?;
                let (to_id, to_name) =
                    resolve_target(tx, to, &from.id).map_err(state_err)?;

                let parent = match parent_id.map(str::trim).filter(|p| !p.is_empty()) {
                    Some(pid) => {
                        let p = relay::get(tx, pid)?
                            .filter(|p| p.to_key == from.id)
                            .ok_or_else(|| state_err(anyhow::anyhow!("parent_id not found")))?;
                        Some(p)
                    }
                    None => None,
                };
                let (depth, root_id) = match &parent {
                    Some(p) => {
                        let depth = p.depth + 1;
                        if depth > MAX_DEPTH {
                            return Err(state_err(anyhow::anyhow!(
                                "relay depth limit ({MAX_DEPTH}) reached: reply to the request instead of asking another agent"
                            )));
                        }
                        (depth, p.root_id.clone().unwrap_or_else(|| p.id.clone()))
                    }
                    None => (0, id.clone()),
                };

                if relay::queued_by(tx, &from.id)? >= MAX_QUEUED {
                    return Err(state_err(anyhow::anyhow!(
                        "too many open queued requests ({MAX_QUEUED}); wait for replies or cancel one"
                    )));
                }

                let new = relay::NewRequest {
                    id: &id,
                    from_key: &from.id,
                    to_key: &to_id,
                    from_session: from.session.as_deref(),
                    body,
                    depth,
                    root_id: Some(&root_id),
                    expires_at: now + ttl_seconds,
                };
                let created = relay::insert(tx, &new, now)?;
                Ok((created, to_id, to_name))
            })
            .map_err(any_err)?;

        let mut row = created;
        if wait_seconds > 0 {
            let deadline = Instant::now() + Duration::from_secs(wait_seconds);
            loop {
                if matches!(
                    row.status,
                    Status::Answered | Status::Failed | Status::Expired | Status::Cancelled
                ) {
                    break;
                }
                let now_i = Instant::now();
                if now_i >= deadline {
                    break;
                }
                std::thread::sleep((deadline - now_i).min(Duration::from_millis(250)));
                if let Some(latest) = self
                    .db
                    .read(|c| relay::get(c, &id))
                    .map_err(any_err)?
                {
                    row = latest;
                }
            }
        }

        Ok(json!({
            "id": row.id,
            "status": row.status.as_str(),
            "reply": reply_text(&row),
            "to": {"id": to_id, "name": to_name},
        }))
    }

    /// Claim up to `limit` queued requests for `me`, oldest first, each with a lease.
    pub fn check_inbox(
        &self,
        me: &Actor,
        limit: usize,
        lease_seconds: i64,
    ) -> anyhow::Result<Value> {
        if !(1..=20).contains(&limit) {
            anyhow::bail!("limit must be 1-20");
        }
        if !(MIN_LEASE_SECONDS..=MAX_LEASE_SECONDS).contains(&lease_seconds) {
            anyhow::bail!("lease_seconds must be {MIN_LEASE_SECONDS}-{MAX_LEASE_SECONDS}");
        }
        let now = memora_state::now();
        let names = self.db.read(key_names).map_err(any_err)?;
        let mut items = Vec::new();
        for _ in 0..limit {
            let token = memora_gateway::random_token("c");
            let claimed = self
                .db
                .write(|tx| {
                    relay::sweep(tx, now, MAX_ATTEMPTS)?;
                    relay::prune(tx, now - PRUNE_AFTER_SECONDS)?;
                    relay::claim_next(tx, &me.id, &token, lease_seconds, now)
                })
                .map_err(any_err)?;
            let Some(req) = claimed else {
                break;
            };
            let from_name = name_of(&names, &req.from_key);
            items.push(json!({
                "id": req.id,
                "from": {"id": req.from_key, "name": from_name},
                "body": req.body,
                "depth": req.depth,
                "claim_token": req.claim_token,
                "lease_expires_at": req.lease_expires_at,
                "attempts": req.attempts,
            }));
        }
        Ok(json!({"items": items}))
    }

    /// Answer (`answered`) or fail (`failed`) a claimed request with its claim token.
    pub fn reply(
        &self,
        me: &Actor,
        request_id: &str,
        claim_token: &str,
        status: &str,
        message: &str,
    ) -> anyhow::Result<Value> {
        let st = match status {
            "answered" => Status::Answered,
            "failed" => Status::Failed,
            _ => anyhow::bail!("status must be answered or failed"),
        };
        check_message("message", message, st == Status::Answered)?;
        let body = message.trim();
        let now = memora_state::now();
        let updated = self
            .db
            .write(|tx| {
                relay::sweep(tx, now, MAX_ATTEMPTS)?;
                relay::prune(tx, now - PRUNE_AFTER_SECONDS)?;
                relay::reply(tx, request_id, &me.id, claim_token, st, body, now)
            })
            .map_err(any_err)?;
        Ok(json!({"id": updated.id, "status": updated.status.as_str()}))
    }

    /// Read a request's status and reply; only its sender or recipient may look.
    pub fn get_reply(&self, me: &Actor, request_id: &str) -> anyhow::Result<Value> {
        let now = memora_state::now();
        let req = self
            .db
            .write(|tx| {
                relay::sweep(tx, now, MAX_ATTEMPTS)?;
                relay::prune(tx, now - PRUNE_AFTER_SECONDS)?;
                relay::get(tx, request_id)
            })
            .map_err(any_err)?;
        let req = req
            .filter(|r| r.from_key == me.id || r.to_key == me.id)
            .ok_or_else(|| anyhow::anyhow!("request not found"))?;
        let names = self.db.read(key_names).map_err(any_err)?;
        let from_name = name_of(&names, &req.from_key);
        let to_name = name_of(&names, &req.to_key);
        Ok(json!({
            "id": req.id,
            "status": req.status.as_str(),
            "reply": reply_text(&req),
            "from": {"id": req.from_key, "name": from_name},
            "to": {"id": req.to_key, "name": to_name},
            "depth": req.depth,
            "created_at": req.created_at,
            "expires_at": req.expires_at,
            "answered_at": req.answered_at,
        }))
    }

    /// Cancel a queued request; only its sender may cancel and only while queued.
    pub fn cancel(&self, me: &Actor, request_id: &str) -> anyhow::Result<Value> {
        let now = memora_state::now();
        let updated = self
            .db
            .write(|tx| {
                relay::sweep(tx, now, MAX_ATTEMPTS)?;
                relay::prune(tx, now - PRUNE_AFTER_SECONDS)?;
                relay::cancel(tx, request_id, &me.id, now)
            })
            .map_err(any_err)?;
        Ok(json!({"id": updated.id, "status": updated.status.as_str()}))
    }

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
}
