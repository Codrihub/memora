//! Relay request queue (`relay_request`): agent-to-agent requests stored in `memora.db`.
//! Status transitions and ownership checks live here so callers cannot skip them; every
//! write takes a transaction so it composes inside [`crate::Db::write`].

use crate::{Error, Result};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;

/// Longest relay message body (characters; schema has no CHECK, policy crate enforces it).
pub const MAX_BODY_CHARS: usize = 4000;

/// Columns of `relay_request` in [`row`] order.
const COLS: &str = "id, from_key, to_key, from_session, body, status, depth, root_id, \
claim_token, claimed_at, lease_expires_at, attempts, expires_at, reply, answered_at, \
created_at, updated_at, idempotency_key, kind, risk_hint, policy_risk, needs_approval, \
approved_at, action";

/// Lifecycle of a relay request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    /// Waiting for the recipient to claim it.
    Queued,
    /// Claimed by the recipient, waiting for a reply within the lease.
    Claimed,
    /// Answered by the recipient.
    Answered,
    /// The recipient reported failure.
    Failed,
    /// TTL passed or the retry limit was reached.
    Expired,
    /// Cancelled by the sender while still queued.
    Cancelled,
}

impl Status {
    /// Lowercase name stored in the database and shown in JSON.
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Queued => "queued",
            Status::Claimed => "claimed",
            Status::Answered => "answered",
            Status::Failed => "failed",
            Status::Expired => "expired",
            Status::Cancelled => "cancelled",
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Status {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        match s {
            "queued" => Ok(Status::Queued),
            "claimed" => Ok(Status::Claimed),
            "answered" => Ok(Status::Answered),
            "failed" => Ok(Status::Failed),
            "expired" => Ok(Status::Expired),
            "cancelled" => Ok(Status::Cancelled),
            other => Err(Error::invalid(
                "status",
                format!("unknown relay status {other:?}"),
            )),
        }
    }
}

/// One row of `relay_request`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub id: String,
    pub from_key: String,
    pub to_key: String,
    pub from_session: Option<String>,
    pub body: String,
    pub status: Status,
    pub depth: i64,
    pub root_id: Option<String>,
    pub claim_token: Option<String>,
    pub claimed_at: Option<i64>,
    pub lease_expires_at: Option<i64>,
    pub attempts: i64,
    pub expires_at: i64,
    pub reply: Option<String>,
    pub answered_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub idempotency_key: Option<String>,
    pub kind: String,
    pub risk_hint: Option<String>,
    pub policy_risk: Option<String>,
    pub needs_approval: bool,
    pub approved_at: Option<i64>,
    pub action: Option<String>,
}

/// Input for [`insert`].
pub struct NewRequest<'a> {
    pub id: &'a str,
    pub from_key: &'a str,
    pub to_key: &'a str,
    pub from_session: Option<&'a str>,
    pub body: &'a str,
    pub depth: i64,
    pub root_id: Option<&'a str>,
    pub expires_at: i64,
    pub idempotency_key: Option<&'a str>,
    pub kind: &'a str,
    pub risk_hint: Option<&'a str>,
    pub policy_risk: Option<&'a str>,
    pub needs_approval: bool,
    pub action: Option<&'a str>,
}

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Request> {
    let status: String = r.get(5)?;
    let status = Status::from_str(&status).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok(Request {
        id: r.get(0)?,
        from_key: r.get(1)?,
        to_key: r.get(2)?,
        from_session: r.get(3)?,
        body: r.get(4)?,
        status,
        depth: r.get(6)?,
        root_id: r.get(7)?,
        claim_token: r.get(8)?,
        claimed_at: r.get(9)?,
        lease_expires_at: r.get(10)?,
        attempts: r.get(11)?,
        expires_at: r.get(12)?,
        reply: r.get(13)?,
        answered_at: r.get(14)?,
        created_at: r.get(15)?,
        updated_at: r.get(16)?,
        idempotency_key: r.get(17)?,
        kind: r.get(18)?,
        risk_hint: r.get(19)?,
        policy_risk: r.get(20)?,
        needs_approval: r.get(21)?,
        approved_at: r.get(22)?,
        action: r.get(23)?,
    })
}

/// Insert a new queued request and return the stored row.
pub fn insert(tx: &Transaction<'_>, new: &NewRequest<'_>, now: i64) -> Result<Request> {
    tx.execute(
        "INSERT INTO relay_request
           (id, from_key, to_key, from_session, body, status, depth, root_id, expires_at,
            created_at, updated_at, idempotency_key, kind, risk_hint, policy_risk,
            needs_approval, action)
         VALUES (?1, ?2, ?3, ?4, ?5, 'queued', ?6, ?7, ?8, ?9, ?9, ?10, ?11, ?12,
            ?13, ?14, ?15)",
        params![
            new.id,
            new.from_key,
            new.to_key,
            new.from_session,
            new.body,
            new.depth,
            new.root_id,
            new.expires_at,
            now,
            new.idempotency_key,
            new.kind,
            new.risk_hint,
            new.policy_risk,
            new.needs_approval,
            new.action
        ],
    )?;
    get(tx, new.id)?.ok_or_else(|| Error::NotFound("request".into()))
}

/// Find the request associated with one sender's idempotency key.
pub fn get_by_idempotency_key(
    conn: &Connection,
    from_key: &str,
    idempotency_key: &str,
) -> Result<Option<Request>> {
    let sql =
        format!("SELECT {COLS} FROM relay_request WHERE from_key = ?1 AND idempotency_key = ?2");
    Ok(conn
        .query_row(&sql, params![from_key, idempotency_key], row)
        .optional()?)
}

/// Make a terminal expired/cancelled request's key available for a new attempt.
pub fn release_terminal_idempotency_key(
    tx: &Transaction<'_>,
    from_key: &str,
    idempotency_key: &str,
) -> Result<()> {
    tx.execute(
        "UPDATE relay_request SET idempotency_key = NULL
         WHERE from_key = ?1 AND idempotency_key = ?2
           AND status IN ('expired', 'cancelled')",
        params![from_key, idempotency_key],
    )?;
    Ok(())
}

/// Read one request by id.
pub fn get(conn: &Connection, id: &str) -> Result<Option<Request>> {
    let sql = format!("SELECT {COLS} FROM relay_request WHERE id = ?1");
    Ok(conn.query_row(&sql, params![id], row).optional()?)
}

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
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
        })?;
        out.insert(st, n);
    }
    Ok(out)
}

/// Apply lazy expiry at `now`: queued requests past `expires_at` become `expired`;
/// claimed requests past `expires_at` become `expired` even under a lease that is still
/// running (the TTL bounds the request's whole life, so it outranks the lease); claimed
/// requests whose lease ran out return to `queued` (attempts kept) or become `expired`
/// once `attempts >= max_attempts`. Returns how many rows changed.
pub fn sweep(tx: &Transaction<'_>, now: i64, max_attempts: i64) -> Result<usize> {
    let ttl = tx.execute(
        "UPDATE relay_request
         SET status = 'expired', claim_token = NULL, claimed_at = NULL,
             lease_expires_at = NULL, updated_at = ?1
         WHERE status = 'claimed' AND expires_at <= ?1",
        params![now],
    )?;
    let queued = tx.execute(
        "UPDATE relay_request SET status = 'expired', updated_at = ?1
         WHERE status = 'queued' AND expires_at <= ?1",
        params![now],
    )?;
    let leased = tx.execute(
        "UPDATE relay_request
         SET status = CASE WHEN attempts >= ?2 THEN 'expired' ELSE 'queued' END,
             claim_token = NULL, claimed_at = NULL, lease_expires_at = NULL,
             updated_at = ?1
         WHERE status = 'claimed' AND lease_expires_at IS NOT NULL AND lease_expires_at <= ?1",
        params![now, max_attempts],
    )?;
    Ok(ttl + queued + leased)
}

/// Atomically take the oldest eligible queued request for `to_key`. ASK/TASK rows
/// receive a lease; EVENT rows complete as answered without a claim token.
pub fn claim_next(
    tx: &Transaction<'_>,
    to_key: &str,
    claim_token: &str,
    lease_seconds: i64,
    now: i64,
) -> Result<Option<Request>> {
    let sql = format!(
        "UPDATE relay_request
         SET status = CASE WHEN kind = 'event' THEN 'answered' ELSE 'claimed' END,
             claim_token = CASE WHEN kind = 'event' THEN NULL ELSE ?1 END,
             claimed_at = CASE WHEN kind = 'event' THEN NULL ELSE ?2 END,
             lease_expires_at = CASE WHEN kind = 'event' THEN NULL ELSE ?3 END,
             answered_at = CASE WHEN kind = 'event' THEN ?2 ELSE answered_at END,
             attempts = attempts + CASE WHEN kind = 'event' THEN 0 ELSE 1 END,
             updated_at = ?2
         WHERE id = (
             SELECT id FROM relay_request
             WHERE to_key = ?4 AND status = 'queued' AND expires_at > ?2
               AND (needs_approval = 0 OR approved_at IS NOT NULL)
             ORDER BY created_at, rowid LIMIT 1
         )
         RETURNING {COLS}"
    );
    Ok(tx
        .query_row(
            &sql,
            params![claim_token, now, now + lease_seconds, to_key],
            row,
        )
        .optional()?)
}

/// Approve a held request. Approval never changes its queue status; it only makes the
/// already-queued row eligible for the recipient's next inbox claim.
pub fn approve(tx: &Transaction<'_>, id: &str, now: i64) -> Result<Request> {
    let request = get(tx, id)?.ok_or_else(|| Error::NotFound("request".into()))?;
    if !request.needs_approval {
        return Err(Error::Conflict("request does not require approval".into()));
    }
    if request.approved_at.is_some() {
        return Err(Error::Conflict("request is already approved".into()));
    }
    if request.status != Status::Queued {
        return Err(Error::Conflict(format!(
            "cannot approve: request is {}",
            request.status.as_str()
        )));
    }
    let changed = tx.execute(
        "UPDATE relay_request SET approved_at = ?1, updated_at = ?1
         WHERE id = ?2 AND status = 'queued' AND needs_approval = 1
           AND approved_at IS NULL",
        params![now, id],
    )?;
    if changed == 0 {
        return Err(Error::Conflict("request changed while approving".into()));
    }
    get(tx, id)?.ok_or_else(|| Error::NotFound("request".into()))
}

/// Answer or fail a claimed ASK/TASK request. Only the recipient holding the current
/// claim token may reply, and only once.
pub fn reply(
    tx: &Transaction<'_>,
    id: &str,
    to_key: &str,
    claim_token: &str,
    status: Status,
    message: &str,
    now: i64,
) -> Result<Request> {
    if !matches!(status, Status::Answered | Status::Failed) {
        return Err(Error::invalid(
            "status",
            "reply status must be answered or failed",
        ));
    }
    let r = get(tx, id)?
        .filter(|r| r.to_key == to_key)
        .ok_or_else(|| Error::NotFound("request".into()))?;
    if r.kind == "event" {
        return Err(Error::Conflict(
            "EVENT requests cannot be replied to".into(),
        ));
    }
    if r.status != Status::Claimed {
        return Err(Error::Conflict(format!(
            "request is {}; only a claimed request can be answered",
            r.status.as_str()
        )));
    }
    if r.expires_at <= now {
        // The request outlived its TTL: the lease does not extend its life, so a late
        // answer must not land. sweep() will mark the row expired on the next pass.
        return Err(Error::Conflict(
            "request expired (TTL passed); it can no longer be answered".into(),
        ));
    }
    let token = r.claim_token.as_deref().unwrap_or("");
    if !crate::constant_time_eq(token.as_bytes(), claim_token.as_bytes()) {
        return Err(Error::Conflict("claim token does not match".into()));
    }
    let changed = tx.execute(
        "UPDATE relay_request
         SET status = ?1, reply = ?2, answered_at = ?3, updated_at = ?3
         WHERE id = ?4 AND status = 'claimed' AND claim_token = ?5 AND expires_at > ?3",
        params![status.as_str(), message, now, id, claim_token],
    )?;
    if changed == 0 {
        return Err(Error::Conflict("request changed while replying".into()));
    }
    get(tx, id)?.ok_or_else(|| Error::NotFound("request".into()))
}

/// Cancel a still-queued request, only from its sender.
pub fn cancel(tx: &Transaction<'_>, id: &str, from_key: &str, now: i64) -> Result<Request> {
    let r = get(tx, id)?
        .filter(|r| r.from_key == from_key)
        .ok_or_else(|| Error::NotFound("request".into()))?;
    if r.status != Status::Queued {
        return Err(Error::Conflict(format!(
            "cannot cancel: request is {}",
            r.status.as_str()
        )));
    }
    let changed = tx.execute(
        "UPDATE relay_request SET status = 'cancelled', updated_at = ?1
         WHERE id = ?2 AND from_key = ?3 AND status = 'queued'",
        params![now, id, from_key],
    )?;
    if changed == 0 {
        return Err(Error::Conflict(
            "cannot cancel: request is no longer queued".into(),
        ));
    }
    get(tx, id)?.ok_or_else(|| Error::NotFound("request".into()))
}

/// Number of queued requests sent by `from_key`.
pub fn queued_by(conn: &Connection, from_key: &str) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT count(*) FROM relay_request WHERE from_key = ?1 AND status = 'queued'",
        params![from_key],
        |r| r.get(0),
    )?)
}

/// Delete finished requests last updated before `updated_before`; open rows stay.
pub fn prune(tx: &Transaction<'_>, updated_before: i64) -> Result<usize> {
    Ok(tx.execute(
        "DELETE FROM relay_request
         WHERE status IN ('answered', 'failed', 'expired', 'cancelled')
           AND updated_at < ?1",
        params![updated_before],
    )?)
}
