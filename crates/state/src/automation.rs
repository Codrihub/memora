//! What Memora does with nobody watching: changes agents ask for (the owner decides), webhooks
//! it calls when something happens, and Mnemo's scheduled runs.
//!
//! The tables sit in the file Mnemo already has ([`crate::assistant::FILE`]): the state schema
//! does not change for them, an older binary ignores them, and every backup and restore
//! already carries the file.

use crate::cadence::Cadence;
use crate::{Error, Result};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

const DDL: &str = "
CREATE TABLE IF NOT EXISTS approvals (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  agent_id TEXT NOT NULL,
  agent_name TEXT NOT NULL,
  tool TEXT NOT NULL,
  args TEXT NOT NULL,
  paths TEXT NOT NULL,
  state TEXT NOT NULL,
  why TEXT NOT NULL DEFAULT '',
  status TEXT NOT NULL DEFAULT 'waiting'
    CHECK (status IN ('waiting','approved','rejected','withdrawn')),
  reason TEXT NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL,
  decided_at INTEGER,
  base TEXT,
  overwrote INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS approvals_by_status ON approvals(status, id);
CREATE TABLE IF NOT EXISTS webhooks (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  about TEXT NOT NULL DEFAULT '',
  app TEXT NOT NULL DEFAULT '',
  host TEXT NOT NULL,
  url TEXT NOT NULL,
  events TEXT NOT NULL,
  folders TEXT NOT NULL,
  sources TEXT NOT NULL,
  fields TEXT NOT NULL,
  every INTEGER NOT NULL DEFAULT 0,
  secret TEXT NOT NULL,
  secret_at INTEGER NOT NULL DEFAULT 0,
  old_secret TEXT NOT NULL DEFAULT '',
  old_until INTEGER,
  token TEXT NOT NULL DEFAULT '',
  headers TEXT NOT NULL DEFAULT '',
  local TEXT NOT NULL DEFAULT '[]',
  status TEXT NOT NULL CHECK (status IN ('test','active','paused','revoked')),
  note TEXT NOT NULL DEFAULT '',
  failures INTEGER NOT NULL DEFAULT 0,
  expires_at INTEGER,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS certificates (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  pem TEXT NOT NULL,
  hosts TEXT NOT NULL,
  everywhere INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS webhook_pending (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  webhook_id TEXT NOT NULL REFERENCES webhooks(id) ON DELETE CASCADE,
  at INTEGER NOT NULL,
  item TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS webhook_pending_by_webhook ON webhook_pending(webhook_id, id);
CREATE TABLE IF NOT EXISTS webhook_deliveries (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  webhook_id TEXT NOT NULL REFERENCES webhooks(id) ON DELETE CASCADE,
  at INTEGER NOT NULL,
  event TEXT NOT NULL,
  count INTEGER NOT NULL,
  ok INTEGER NOT NULL,
  code INTEGER,
  error TEXT NOT NULL DEFAULT '',
  ms INTEGER NOT NULL,
  tries INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS deliveries_by_webhook ON webhook_deliveries(webhook_id, id);
CREATE TABLE IF NOT EXISTS schedules (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  prompt TEXT NOT NULL,
  model TEXT NOT NULL DEFAULT '',
  access TEXT NOT NULL CHECK (access IN ('read','ask','write')),
  cadence TEXT NOT NULL,
  max_tokens INTEGER NOT NULL,
  enabled INTEGER NOT NULL,
  failures INTEGER NOT NULL DEFAULT 0,
  note TEXT NOT NULL DEFAULT '',
  next_run INTEGER,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS schedule_runs (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  schedule_id TEXT NOT NULL REFERENCES schedules(id) ON DELETE CASCADE,
  session_id TEXT NOT NULL,
  at INTEGER NOT NULL,
  ended_at INTEGER,
  status TEXT NOT NULL CHECK (status IN ('running','done','failed','stopped')),
  error TEXT NOT NULL DEFAULT '',
  tokens INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS runs_by_schedule ON schedule_runs(schedule_id, id);
";

/// Approvals one agent may have waiting at a time.
pub const WAITING_MAX: i64 = 100;
/// How much text they may hold together.
const WAITING_BYTES_MAX: i64 = 5 * 1024 * 1024;
/// Decided approvals kept to look back on, over all agents.
const DECIDED_KEEP: i64 = 300;
/// Deliveries kept per webhook, and runs per schedule.
const DELIVERIES_KEEP: i64 = 50;
pub const RUNS_KEEP: i64 = 30;
pub const WEBHOOKS_MAX: usize = 50;
pub const TRUSTED_MAX: usize = 50;

/// A certificate the owner trusts besides those of public authorities.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Trusted {
    pub id: String,
    pub name: String,
    /// One certificate or a few (PEM).
    pub pem: String,
    /// The servers it counts for.
    pub hosts: Vec<String>,
    /// Or whatever Memora connects to.
    pub everywhere: bool,
    pub created_at: i64,
    pub updated_at: i64,
}
/// Most things kept for one webhook until it is told.
const PENDING_MAX: i64 = 5000;
pub const SCHEDULES_MAX: usize = 20;

/// A change an agent wants to make, kept until the owner decides.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Approval {
    pub id: i64,
    pub agent_id: String,
    pub agent_name: String,
    pub tool: String,
    #[serde(skip)]
    pub args: Value,
    /// The notes and folders it is about.
    pub paths: Vec<String>,
    /// What those notes looked like when it was asked for (a digest).
    #[serde(skip)]
    pub state: String,
    /// The note's text when it was asked for, for a change that writes all of it anew.
    #[serde(skip)]
    pub base: Option<String>,
    /// What the agent says it is for.
    pub why: String,
    /// `waiting`, `approved`, `rejected` or `withdrawn`.
    pub status: String,
    /// Why the owner said no.
    pub reason: String,
    /// It was approved over a newer text.
    pub overwrote: bool,
    pub created_at: i64,
    pub decided_at: Option<i64>,
}

pub struct NewApproval<'a> {
    pub agent_id: &'a str,
    pub agent_name: &'a str,
    pub tool: &'a str,
    pub args: &'a Value,
    pub base: Option<&'a str>,
    pub paths: &'a [String],
    pub state: &'a str,
    pub why: &'a str,
}

/// Which agents' doings a webhook is told, Mnemo (`mnemo`) being one of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Agents {
    #[default]
    None,
    All,
    /// Those in `ids`.
    Only,
    /// All but those in `ids`, new ones included.
    Except,
}

/// Whose doings a webhook is told.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Sources {
    #[serde(default)]
    pub you: bool,
    /// Changes in the vault folder without Memora.
    #[serde(default)]
    pub outside: bool,
    #[serde(default)]
    pub agents: Agents,
    /// Ids of API keys.
    #[serde(default)]
    pub ids: Vec<String>,
}

impl Sources {
    pub fn agent(&self, id: &str) -> bool {
        let named = self.ids.iter().any(|i| i == id);
        match self.agents {
            Agents::None => false,
            Agents::All => true,
            Agents::Only => named,
            Agents::Except => !named,
        }
    }

    pub fn nobody(&self) -> bool {
        !self.you && !self.outside && self.agents == Agents::None
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Webhook {
    pub id: String,
    pub name: String,
    /// What it is for, in the owner's words.
    pub about: String,
    /// The app the owner picked for the receiver, for its name and icon; empty is any other.
    pub app: String,
    /// The server's name, to show; the rest of the address may be as good as a password.
    pub host: String,
    /// Sealed, like the token.
    #[serde(skip)]
    pub url: String,
    pub events: Vec<String>,
    /// Only notes in these folders; empty for all.
    pub folders: Vec<String>,
    pub sources: Sources,
    /// What a message may say besides how many: `title`, `folder`, `link`, `by`, `text`,
    /// `reason`.
    pub fields: Vec<String>,
    /// Minutes that are gathered into one message; 0 sends at once.
    pub every: i64,
    /// Sealed, like the token.
    #[serde(skip)]
    pub secret: String,
    /// When the secret was made.
    pub secret_at: i64,
    /// The secret before it, which signs along until `old_until`.
    #[serde(skip)]
    pub old_secret: String,
    pub old_until: Option<i64>,
    #[serde(skip)]
    pub token: String,
    /// Headers of the owner's own, `[[name, value], …]` as JSON, sealed; empty for none.
    #[serde(skip)]
    pub headers: String,
    /// The addresses in their own network the owner said yes to.
    pub local: Vec<std::net::IpAddr>,
    /// `test` until a trial message arrived, then `active`; `paused`; `revoked` for good.
    pub status: String,
    /// Why Memora paused it by itself.
    pub note: String,
    pub failures: i64,
    pub expires_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Delivery {
    pub at: i64,
    pub event: String,
    pub count: i64,
    pub ok: bool,
    pub code: Option<i64>,
    pub error: String,
    pub ms: i64,
    pub tries: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Schedule {
    pub id: String,
    pub name: String,
    pub prompt: String,
    /// `<provider>/<model>`, or empty for Mnemo's default.
    pub model: String,
    /// `read`, `ask` (changes wait for the owner) or `write`.
    pub access: String,
    pub cadence: Cadence,
    /// A run stops once it used this many tokens.
    pub max_tokens: i64,
    pub enabled: bool,
    pub failures: i64,
    /// Why Memora switched it off by itself.
    pub note: String,
    pub next_run: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Run {
    pub id: i64,
    pub schedule_id: String,
    pub session_id: String,
    pub at: i64,
    pub ended_at: Option<i64>,
    /// `running`, `done`, `failed` or `stopped`.
    pub status: String,
    pub error: String,
    pub tokens: i64,
}

pub struct Automation {
    conn: Mutex<Connection>,
}

fn json_of<T: Serialize>(v: &T) -> String {
    serde_json::to_string(v).unwrap_or_default()
}

/// A JSON column. What cannot be read is an error, never an empty default: an empty folder
/// list, say, would mean every folder.
fn from_json<T: serde::de::DeserializeOwned>(r: &Row<'_>, i: usize) -> rusqlite::Result<T> {
    let text: String = r.get(i)?;
    serde_json::from_str(&text).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, Box::new(e))
    })
}

const APPROVAL_COLS: &str =
    "id, agent_id, agent_name, tool, args, paths, state, why, status, reason, created_at, decided_at, base, overwrote";

fn approval(r: &Row<'_>) -> rusqlite::Result<Approval> {
    Ok(Approval {
        id: r.get(0)?,
        agent_id: r.get(1)?,
        agent_name: r.get(2)?,
        tool: r.get(3)?,
        args: from_json(r, 4)?,
        paths: from_json(r, 5)?,
        state: r.get(6)?,
        why: r.get(7)?,
        status: r.get(8)?,
        reason: r.get(9)?,
        created_at: r.get(10)?,
        decided_at: r.get(11)?,
        base: r.get(12)?,
        overwrote: r.get(13)?,
    })
}

/// `s` after `from` (a note, or a folder with everything in it) went to `to`.
fn followed(s: &str, from: &str, to: &str) -> Option<String> {
    if s == from || from.strip_suffix(".md") == Some(s) {
        return Some(to.to_string());
    }
    let rest = s.strip_prefix(from)?.strip_prefix('/')?;
    Some(format!("{to}/{rest}"))
}

/// Point the notes and folders a waiting call names at their new place.
fn follow_args(tool: &str, args: &mut Value, from: &str, to: &str) {
    let fix = |v: Option<&mut Value>| {
        if let Some(v) = v {
            if let Some(new) = v.as_str().and_then(|s| followed(s, from, to)) {
                *v = Value::String(new);
            }
        }
    };
    fix(args.get_mut("path"));
    fix(args.get_mut("folder"));
    if tool == "create_folder" {
        fix(args.get_mut("name"));
    }
    for list in ["paths", "notes"] {
        for v in args
            .get_mut(list)
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            if v.is_string() {
                fix(Some(v));
            } else {
                fix(v.get_mut("folder"));
            }
        }
    }
}

const WEBHOOK_COLS: &str =
    "id, name, about, host, url, events, folders, sources, fields, every, secret, secret_at, \
     old_secret, old_until, token, headers, local, status, note, failures, expires_at, created_at, updated_at, app";

fn webhook(r: &Row<'_>) -> rusqlite::Result<Webhook> {
    Ok(Webhook {
        id: r.get(0)?,
        name: r.get(1)?,
        about: r.get(2)?,
        host: r.get(3)?,
        url: r.get(4)?,
        events: from_json(r, 5)?,
        folders: from_json(r, 6)?,
        sources: from_json(r, 7)?,
        fields: from_json(r, 8)?,
        every: r.get(9)?,
        secret: r.get(10)?,
        secret_at: r.get(11)?,
        old_secret: r.get(12)?,
        old_until: r.get(13)?,
        token: r.get(14)?,
        headers: r.get(15)?,
        local: from_json(r, 16)?,
        status: r.get(17)?,
        note: r.get(18)?,
        failures: r.get(19)?,
        expires_at: r.get(20)?,
        created_at: r.get(21)?,
        updated_at: r.get(22)?,
        app: r.get(23)?,
    })
}

const SCHEDULE_COLS: &str = "id, name, prompt, model, access, cadence, max_tokens, enabled, \
     failures, note, next_run, created_at, updated_at";

fn schedule(r: &Row<'_>) -> rusqlite::Result<Schedule> {
    Ok(Schedule {
        id: r.get(0)?,
        name: r.get(1)?,
        prompt: r.get(2)?,
        model: r.get(3)?,
        access: r.get(4)?,
        cadence: from_json(r, 5)?,
        max_tokens: r.get(6)?,
        enabled: r.get(7)?,
        failures: r.get(8)?,
        note: r.get(9)?,
        next_run: r.get(10)?,
        created_at: r.get(11)?,
        updated_at: r.get(12)?,
    })
}

fn run(r: &Row<'_>) -> rusqlite::Result<Run> {
    Ok(Run {
        id: r.get(0)?,
        schedule_id: r.get(1)?,
        session_id: r.get(2)?,
        at: r.get(3)?,
        ended_at: r.get(4)?,
        status: r.get(5)?,
        error: r.get(6)?,
        tokens: r.get(7)?,
    })
}

const RUN_COLS: &str = "id, schedule_id, session_id, at, ended_at, status, error, tokens";

impl Automation {
    pub fn open(state_dir: &Path) -> Result<Self> {
        let path = state_dir.join(crate::assistant::FILE);
        let conn = Connection::open(&path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        }
        Self::init(conn)
    }

    pub fn open_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "PRAGMA foreign_keys=ON; PRAGMA journal_mode=WAL; PRAGMA busy_timeout=5000;",
        )?;
        // Webhooks before their events had categories: never released, so they start over.
        let old: bool = conn.query_row(
            "SELECT count(*) > 0 AND sum(name = 'headers') = 0 FROM pragma_table_info('webhooks')",
            [],
            |r| Ok(r.get::<_, Option<bool>>(0)?.unwrap_or(false)),
        )?;
        if old {
            conn.execute_batch(
                "DROP TABLE IF EXISTS webhook_pending; DROP TABLE webhook_deliveries;
                 DROP TABLE webhooks;",
            )?;
        }
        conn.execute_batch(DDL)?;
        // Tables made before these columns were thought of.
        for (table, name, kind) in [
            ("approvals", "base", "TEXT"),
            ("approvals", "overwrote", "INTEGER NOT NULL DEFAULT 0"),
            ("webhooks", "app", "TEXT NOT NULL DEFAULT ''"),
        ] {
            let there: bool = conn.query_row(
                "SELECT count(*) FROM pragma_table_info(?1) WHERE name = ?2",
                [table, name],
                |r| r.get(0),
            )?;
            if !there {
                conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {name} {kind}"))?;
            }
        }
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn c(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    // ---- approvals ----

    pub fn ask(&self, p: &NewApproval<'_>, now: i64) -> Result<i64> {
        let c = self.c();
        let args = p.args.to_string();
        let (waiting, bytes): (i64, i64) = c.query_row(
            "SELECT count(*), COALESCE(sum(length(CAST(args AS BLOB))
                 + COALESCE(length(CAST(base AS BLOB)), 0)), 0) FROM approvals
             WHERE agent_id = ?1 AND status = 'waiting'",
            [p.agent_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let size = args.len() + p.base.map_or(0, str::len);
        if waiting >= WAITING_MAX || bytes + size as i64 > WAITING_BYTES_MAX {
            return Err(Error::Conflict(format!(
                "{waiting} of your changes already wait for the owner, and there is no room for this one until they decide"
            )));
        }
        c.execute(
            "INSERT INTO approvals (agent_id, agent_name, tool, args, paths, state, why, created_at, base)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                p.agent_id,
                p.agent_name,
                p.tool,
                args,
                json_of(&p.paths),
                p.state,
                p.why,
                now,
                p.base
            ],
        )?;
        Ok(c.last_insert_rowid())
    }

    pub fn approval(&self, id: i64) -> Result<Option<Approval>> {
        Ok(self
            .c()
            .query_row(
                &format!("SELECT {APPROVAL_COLS} FROM approvals WHERE id = ?1"),
                [id],
                approval,
            )
            .optional()?)
    }

    /// Waiting ones oldest first, decided ones newest first; `agent` limits both to one agent.
    pub fn approvals(
        &self,
        waiting: bool,
        agent: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Approval>> {
        let (is, order) = if waiting {
            ("=", "id")
        } else {
            ("<>", "decided_at DESC, id DESC")
        };
        let c = self.c();
        // Without what each would write: up to a megabyte each, and no list shows it.
        let cols = APPROVAL_COLS
            .replace("args", "'{}'")
            .replace("base", "NULL");
        let mut st = c.prepare(&format!(
            "SELECT {cols} FROM approvals
             WHERE status {is} 'waiting' AND (?1 IS NULL OR agent_id = ?1)
             ORDER BY {order} LIMIT ?2"
        ))?;
        let rows = st.query_map(params![agent, limit as i64], approval)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn waiting(&self) -> Result<i64> {
        Ok(self.c().query_row(
            "SELECT count(*) FROM approvals WHERE status = 'waiting'",
            [],
            |r| r.get(0),
        )?)
    }

    /// Close an approval that was carried out: it was about `paths`, wherever they are now.
    pub fn approved(&self, id: i64, paths: &[String], overwrote: bool, now: i64) -> Result<bool> {
        self.c().execute(
            "UPDATE approvals SET paths = ?2, overwrote = ?3 WHERE id = ?1 AND status = 'waiting'",
            params![id, json_of(&paths), overwrote],
        )?;
        self.decide(id, "approved", "", now)
    }

    /// `from` (a note, or a folder with everything in it) is now at `to`: the changes that
    /// wait for it wait for it there.
    pub fn follow(&self, from: &str, to: &str) -> Result<()> {
        let c = self.c();
        let mut st = c.prepare("SELECT id, tool, paths FROM approvals WHERE status = 'waiting'")?;
        let rows = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    from_json::<Vec<String>>(r, 2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (id, tool, paths) in rows {
            if !paths.iter().any(|p| followed(p, from, to).is_some()) {
                continue;
            }
            let paths: Vec<String> = paths
                .into_iter()
                .map(|p| followed(&p, from, to).unwrap_or(p))
                .collect();
            let mut args: Value =
                c.query_row("SELECT args FROM approvals WHERE id = ?1", [id], |r| {
                    from_json(r, 0)
                })?;
            follow_args(&tool, &mut args, from, to);
            c.execute(
                "UPDATE approvals SET paths = ?2, args = ?3 WHERE id = ?1",
                params![id, json_of(&paths), args.to_string()],
            )?;
        }
        Ok(())
    }

    /// Close a waiting approval. `false` when it was already decided.
    pub fn decide(&self, id: i64, status: &str, reason: &str, now: i64) -> Result<bool> {
        let c = self.c();
        // What it wanted to write is no longer needed: only what it was about is kept.
        let n = c.execute(
            "UPDATE approvals SET status = ?2, reason = ?3, decided_at = ?4, args = '{}', base = NULL
             WHERE id = ?1 AND status = 'waiting'",
            params![id, status, reason, now],
        )?;
        c.execute(
            "DELETE FROM approvals WHERE status <> 'waiting' AND id NOT IN
               (SELECT id FROM approvals WHERE status <> 'waiting'
                ORDER BY decided_at DESC, id DESC LIMIT ?1)",
            [DECIDED_KEEP],
        )?;
        Ok(n > 0)
    }

    // ---- webhooks ----

    pub fn trusted(&self) -> Result<Vec<Trusted>> {
        let c = self.c();
        let mut st = c.prepare(
            "SELECT id, name, pem, hosts, everywhere, created_at, updated_at
             FROM certificates ORDER BY created_at, rowid",
        )?;
        let rows = st.query_map([], |r| {
            Ok(Trusted {
                id: r.get(0)?,
                name: r.get(1)?,
                pem: r.get(2)?,
                hosts: from_json(r, 3)?,
                everywhere: r.get(4)?,
                created_at: r.get(5)?,
                updated_at: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn save_trusted(&self, t: &Trusted) -> Result<()> {
        self.c().execute(
            "INSERT INTO certificates (id, name, pem, hosts, everywhere, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET name=?2, pem=?3, hosts=?4, everywhere=?5, updated_at=?7",
            params![
                t.id,
                t.name,
                t.pem,
                json_of(&t.hosts),
                t.everywhere,
                t.created_at,
                t.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn delete_trusted(&self, id: &str) -> Result<()> {
        self.c()
            .execute("DELETE FROM certificates WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn webhooks(&self) -> Result<Vec<Webhook>> {
        let c = self.c();
        let mut st = c.prepare(&format!(
            "SELECT {WEBHOOK_COLS} FROM webhooks ORDER BY created_at, rowid"
        ))?;
        let rows = st.query_map([], webhook)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn webhook(&self, id: &str) -> Result<Option<Webhook>> {
        Ok(self
            .c()
            .query_row(
                &format!("SELECT {WEBHOOK_COLS} FROM webhooks WHERE id = ?1"),
                [id],
                webhook,
            )
            .optional()?)
    }

    /// Store `w` whole, new or not.
    pub fn save_webhook(&self, w: &Webhook) -> Result<()> {
        self.c().execute(
            "INSERT INTO webhooks (id, name, about, host, url, events, folders, sources, fields, every,
               secret, secret_at, old_secret, old_until, token, headers, local,
               status, note, failures, expires_at, created_at, updated_at, app)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
               ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24)
             ON CONFLICT(id) DO UPDATE SET name=?2, about=?3, host=?4, url=?5, events=?6, folders=?7, sources=?8,
               fields=?9, every=?10, secret=?11, secret_at=?12, old_secret=?13,
               old_until=?14, token=?15, headers=?16, local=?17, status=?18,
               note=?19, failures=?20, expires_at=?21, updated_at=?23, app=?24",
            params![
                w.id,
                w.name,
                w.about,
                w.host,
                w.url,
                json_of(&w.events),
                json_of(&w.folders),
                json_of(&w.sources),
                json_of(&w.fields),
                w.every,
                w.secret,
                w.secret_at,
                w.old_secret,
                w.old_until,
                w.token,
                w.headers,
                json_of(&w.local),
                w.status,
                w.note,
                w.failures,
                w.expires_at,
                w.created_at,
                w.updated_at,
                w.app
            ],
        )?;
        Ok(())
    }

    /// Keep what a webhook is to be told until its time comes: `items` as JSON.
    pub fn await_webhook(&self, id: &str, items: &[String], now: i64) -> Result<()> {
        let mut c = self.c();
        let tx = c.transaction()?;
        for item in items {
            tx.execute(
                "INSERT INTO webhook_pending (webhook_id, at, item) VALUES (?1, ?2, ?3)",
                params![id, now, item],
            )?;
        }
        tx.execute(
            "DELETE FROM webhook_pending WHERE webhook_id = ?1 AND id NOT IN
               (SELECT id FROM webhook_pending WHERE webhook_id = ?1 ORDER BY id LIMIT ?2)",
            params![id, PENDING_MAX],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Since when each webhook has something to be told.
    pub fn awaited(&self) -> Result<Vec<(String, i64)>> {
        let c = self.c();
        let mut st =
            c.prepare("SELECT webhook_id, min(at) FROM webhook_pending GROUP BY webhook_id")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Take everything a webhook is to be told, oldest first; it is gone afterwards.
    pub fn take_awaited(&self, id: &str) -> Result<Vec<String>> {
        let mut c = self.c();
        let tx = c.transaction()?;
        let items = {
            let mut st =
                tx.prepare("SELECT item FROM webhook_pending WHERE webhook_id = ?1 ORDER BY id")?;
            let rows = st.query_map([id], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<Vec<String>>>()?
        };
        tx.execute("DELETE FROM webhook_pending WHERE webhook_id = ?1", [id])?;
        tx.commit()?;
        Ok(items)
    }

    /// Note how a delivery went. Only the counters move, so a setting saved meanwhile stays;
    /// after `limit` failures in a row an active webhook is paused with `note`.
    pub fn delivered(&self, id: &str, d: &Delivery, limit: i64, note: &str) -> Result<()> {
        let mut c = self.c();
        let tx = c.transaction()?;
        let known = tx.execute(
            "UPDATE webhooks SET failures = CASE WHEN ?2 THEN 0 ELSE failures + 1 END WHERE id = ?1",
            params![id, d.ok],
        )?;
        if known == 0 {
            return Ok(());
        }
        tx.execute(
            "INSERT INTO webhook_deliveries (webhook_id, at, event, count, ok, code, error, ms, tries)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![id, d.at, d.event, d.count, d.ok, d.code, d.error, d.ms, d.tries],
        )?;
        tx.execute(
            "UPDATE webhooks SET status = 'paused', note = ?3
             WHERE id = ?1 AND status = 'active' AND failures >= ?2",
            params![id, limit, note],
        )?;
        tx.execute(
            "DELETE FROM webhook_deliveries WHERE webhook_id = ?1 AND id NOT IN
               (SELECT id FROM webhook_deliveries WHERE webhook_id = ?1 ORDER BY id DESC LIMIT ?2)",
            params![id, DELIVERIES_KEEP],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn deliveries(&self, id: &str) -> Result<Vec<Delivery>> {
        let c = self.c();
        let mut st = c.prepare(
            "SELECT at, event, count, ok, code, error, ms, tries FROM webhook_deliveries
             WHERE webhook_id = ?1 ORDER BY id DESC",
        )?;
        let rows = st.query_map([id], |r| {
            Ok(Delivery {
                at: r.get(0)?,
                event: r.get(1)?,
                count: r.get(2)?,
                ok: r.get(3)?,
                code: r.get(4)?,
                error: r.get(5)?,
                ms: r.get(6)?,
                tries: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn delete_webhook(&self, id: &str) -> Result<bool> {
        Ok(self
            .c()
            .execute("DELETE FROM webhooks WHERE id = ?1", [id])?
            > 0)
    }

    // ---- schedules ----

    pub fn schedules(&self) -> Result<Vec<Schedule>> {
        let c = self.c();
        let mut st = c.prepare(&format!(
            "SELECT {SCHEDULE_COLS} FROM schedules ORDER BY created_at, rowid"
        ))?;
        let rows = st.query_map([], schedule)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn schedule(&self, id: &str) -> Result<Option<Schedule>> {
        Ok(self
            .c()
            .query_row(
                &format!("SELECT {SCHEDULE_COLS} FROM schedules WHERE id = ?1"),
                [id],
                schedule,
            )
            .optional()?)
    }

    pub fn save_schedule(&self, s: &Schedule) -> Result<()> {
        self.c().execute(
            "INSERT INTO schedules (id, name, prompt, model, access, cadence, max_tokens, enabled,
               failures, note, next_run, created_at, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
             ON CONFLICT(id) DO UPDATE SET name=?2, prompt=?3, model=?4, access=?5, cadence=?6,
               max_tokens=?7, enabled=?8, failures=?9, note=?10, next_run=?11, updated_at=?13",
            params![
                s.id,
                s.name,
                s.prompt,
                s.model,
                s.access,
                json_of(&s.cadence),
                s.max_tokens,
                s.enabled,
                s.failures,
                s.note,
                s.next_run,
                s.created_at,
                s.updated_at
            ],
        )?;
        Ok(())
    }

    /// Move an enabled schedule on to `next`, only from the run time the caller saw: of two
    /// callers one gets `true`, so a run never starts twice.
    pub fn take_run(&self, id: &str, seen: i64, next: Option<i64>) -> Result<bool> {
        Ok(self.c().execute(
            "UPDATE schedules SET next_run = ?3 WHERE id = ?1 AND enabled = 1 AND next_run = ?2",
            params![id, seen, next],
        )? > 0)
    }

    pub fn delete_schedule(&self, id: &str) -> Result<bool> {
        Ok(self
            .c()
            .execute("DELETE FROM schedules WHERE id = ?1", [id])?
            > 0)
    }

    pub fn start_run(&self, schedule: &str, session: &str, now: i64) -> Result<i64> {
        let c = self.c();
        c.execute(
            "INSERT INTO schedule_runs (schedule_id, session_id, at, status)
             VALUES (?1, ?2, ?3, 'running')",
            params![schedule, session, now],
        )?;
        Ok(c.last_insert_rowid())
    }

    /// Close a run. After `limit` failures in a row the schedule is switched off with `note`.
    #[allow(clippy::too_many_arguments)]
    pub fn end_run(
        &self,
        id: i64,
        status: &str,
        error: &str,
        tokens: i64,
        now: i64,
        limit: i64,
        note: &str,
    ) -> Result<()> {
        let mut c = self.c();
        let tx = c.transaction()?;
        tx.execute(
            "UPDATE schedule_runs SET status = ?2, error = ?3, tokens = ?4, ended_at = ?5 WHERE id = ?1",
            params![id, status, error, tokens, now],
        )?;
        tx.execute(
            "UPDATE schedules SET failures = CASE ?2 WHEN 'failed' THEN failures + 1 ELSE 0 END
             WHERE id = (SELECT schedule_id FROM schedule_runs WHERE id = ?1)",
            params![id, status],
        )?;
        tx.execute(
            "UPDATE schedules SET enabled = 0, next_run = NULL, note = ?3
             WHERE id = (SELECT schedule_id FROM schedule_runs WHERE id = ?1)
               AND enabled = 1 AND failures >= ?2",
            params![id, limit, note],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Runs a stopped server left open: they ended with it.
    pub fn close_open_runs(&self, why: &str, now: i64) -> Result<usize> {
        Ok(self.c().execute(
            "UPDATE schedule_runs SET status = 'stopped', error = ?1, ended_at = ?2
             WHERE status = 'running'",
            params![why, now],
        )?)
    }

    pub fn runs(&self, schedule: &str) -> Result<Vec<Run>> {
        let c = self.c();
        let mut st = c.prepare(&format!(
            "SELECT {RUN_COLS} FROM schedule_runs WHERE schedule_id = ?1 ORDER BY id DESC"
        ))?;
        let rows = st.query_map([schedule], run)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Forget the runs beyond the newest [`RUNS_KEEP`]; returns their chats.
    pub fn trim_runs(&self, schedule: &str) -> Result<Vec<String>> {
        let c = self.c();
        let mut st = c.prepare(
            "DELETE FROM schedule_runs WHERE schedule_id = ?1 AND id NOT IN
               (SELECT id FROM schedule_runs WHERE schedule_id = ?1 ORDER BY id DESC LIMIT ?2)
             RETURNING session_id",
        )?;
        let rows = st.query_map(params![schedule, RUNS_KEEP], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cadence::Every;
    use serde_json::json;

    fn ask(a: &Automation, agent: &str) -> Result<i64> {
        a.ask(
            &NewApproval {
                agent_id: agent,
                agent_name: "Bot",
                tool: "save_memory",
                args: &json!({"path": "A.md", "content": "new"}),
                base: None,
                paths: &["A.md".into()],
                state: "x",
                why: "",
            },
            1,
        )
    }

    #[test]
    fn an_approval_is_decided_once_and_forgets_its_text() {
        let a = Automation::open_memory().unwrap();
        let id = ask(&a, "k_1").unwrap();
        ask(&a, "k_2").unwrap();
        assert_eq!(a.waiting().unwrap(), 2);
        assert_eq!(a.approvals(true, Some("k_1"), 10).unwrap().len(), 1);
        assert!(a.decide(id, "rejected", "not now", 2).unwrap());
        assert!(!a.decide(id, "approved", "", 3).unwrap());
        let p = a.approval(id).unwrap().unwrap();
        assert_eq!(
            (p.status.as_str(), p.reason.as_str()),
            ("rejected", "not now")
        );
        assert_eq!(p.args, json!({}));
        assert_eq!(a.approvals(false, None, 10).unwrap(), vec![p]);
    }

    #[test]
    fn what_waits_follows_a_moved_note_and_folder() {
        let a = Automation::open_memory().unwrap();
        let add = |tool: &str, args: Value, paths: &[&str]| {
            let paths: Vec<String> = paths.iter().map(|p| p.to_string()).collect();
            a.ask(
                &NewApproval {
                    agent_id: "k",
                    agent_name: "Bot",
                    tool,
                    args: &args,
                    base: Some("old"),
                    paths: &paths,
                    state: "x",
                    why: "",
                },
                1,
            )
            .unwrap()
        };
        let short = add(
            "add_tags",
            json!({"path": "Plan/A", "tags": "x"}),
            &["Plan/A.md"],
        );
        let new = add(
            "create_memory",
            json!({"title": "Plan/A.md", "folder": "Plan/Sub", "content": "Plan/A.md"}),
            &["Plan/Sub/T.md"],
        );
        let other = add("add_tags", json!({"path": "Planet/A.md"}), &["Planet/A.md"]);
        a.follow("Plan/A.md", "Done/B.md").unwrap();
        let p = a.approval(short).unwrap().unwrap();
        assert_eq!(p.args["path"], "Done/B.md");
        assert_eq!(p.paths, ["Done/B.md"]);
        a.follow("Plan", "Work/Plan").unwrap();
        let p = a.approval(new).unwrap().unwrap();
        assert_eq!(
            p.args,
            json!({"title": "Plan/A.md", "folder": "Work/Plan/Sub", "content": "Plan/A.md"})
        );
        assert_eq!(p.paths, ["Work/Plan/Sub/T.md"]);
        assert_eq!(
            a.approval(other).unwrap().unwrap().args["path"],
            "Planet/A.md"
        );
        // Decided: where it was when it was made, no text kept.
        assert!(a.approved(short, &["Plan/A.md".into()], true, 2).unwrap());
        let p = a.approval(short).unwrap().unwrap();
        assert!(p.overwrote && p.base.is_none());
        assert_eq!(p.paths, ["Plan/A.md"]);
    }

    #[test]
    fn a_table_from_before_gets_the_new_columns() {
        let conn = Connection::open_in_memory().unwrap();
        let old = DDL.replace(
            ",\n  base TEXT,\n  overwrote INTEGER NOT NULL DEFAULT 0",
            "",
        );
        assert_ne!(old, DDL);
        conn.execute_batch(&old).unwrap();
        let a = Automation::init(conn).unwrap();
        let id = ask(&a, "k_1").unwrap();
        assert!(!a.approval(id).unwrap().unwrap().overwrote);
    }

    #[test]
    fn one_agent_cannot_flood_the_queue() {
        let a = Automation::open_memory().unwrap();
        for _ in 0..WAITING_MAX {
            ask(&a, "k_1").unwrap();
        }
        assert!(matches!(ask(&a, "k_1"), Err(Error::Conflict(_))));
        assert!(ask(&a, "k_2").is_ok());
        let args = json!({"content": "x".repeat(1024 * 1024)});
        let big = |agent| {
            a.ask(
                &NewApproval {
                    agent_id: agent,
                    agent_name: "Bot",
                    tool: "create_memory",
                    args: &args,
                    base: None,
                    paths: &[],
                    state: "x",
                    why: "",
                },
                1,
            )
        };
        assert_eq!((0..9).filter(|_| big("k_3").is_ok()).count(), 4);
        // A list never carries what they would write.
        assert!(a
            .approvals(true, None, 1000)
            .unwrap()
            .iter()
            .all(|p| p.args == json!({})));
    }

    fn hook(id: &str) -> Webhook {
        Webhook {
            id: id.into(),
            name: "Phone".into(),
            about: "New notes in the Inbox".into(),
            app: String::new(),
            host: "push.example.com".into(),
            url: "sealed".into(),
            events: vec!["note.created".into()],
            folders: vec![],
            sources: Sources {
                you: true,
                outside: false,
                agents: Agents::Except,
                ids: vec!["k_1".into()],
            },
            fields: vec!["title".into()],
            every: 5,
            secret: "s".into(),
            secret_at: 1,
            old_secret: "o".into(),
            old_until: Some(9),
            token: String::new(),
            headers: "h".into(),
            local: vec![],
            status: "active".into(),
            note: String::new(),
            failures: 0,
            expires_at: None,
            created_at: 1,
            updated_at: 1,
        }
    }

    #[test]
    fn a_webhook_that_keeps_failing_is_paused_and_its_history_stays_short() {
        let a = Automation::open_memory().unwrap();
        a.save_webhook(&hook("w1")).unwrap();
        assert_eq!(a.webhook("w1").unwrap().unwrap(), hook("w1"));
        let mut d = Delivery {
            at: 1,
            event: "note.created".into(),
            count: 1,
            ok: false,
            code: Some(500),
            error: "the server answered 500".into(),
            ms: 3,
            tries: 3,
        };
        a.delivered("w1", &d, 3, "failed").unwrap();
        d.ok = true;
        a.delivered("w1", &d, 3, "failed").unwrap();
        assert_eq!(a.webhook("w1").unwrap().unwrap().failures, 0);
        d.ok = false;
        for _ in 0..60 {
            a.delivered("w1", &d, 3, "failed").unwrap();
        }
        let w = a.webhook("w1").unwrap().unwrap();
        assert_eq!((w.status.as_str(), w.note.as_str()), ("paused", "failed"));
        assert_eq!(a.deliveries("w1").unwrap().len() as i64, DELIVERIES_KEEP);
        let items: Vec<String> = (0..3).map(|n| format!("{{\"n\":{n}}}")).collect();
        a.await_webhook("w1", &items[..2], 7).unwrap();
        a.await_webhook("w1", &items[2..], 9).unwrap();
        assert_eq!(a.awaited().unwrap(), [("w1".to_string(), 7)]);
        assert_eq!(a.take_awaited("w1").unwrap(), items);
        assert!(a.take_awaited("w1").unwrap().is_empty());
        a.await_webhook("w1", &items, 7).unwrap();
        assert!(a.delete_webhook("w1").unwrap());
        assert!(a.awaited().unwrap().is_empty());
        assert!(a.deliveries("w1").unwrap().is_empty());
        // A late answer for a webhook that is gone is dropped.
        a.delivered("w1", &d, 3, "failed").unwrap();
        assert!(a.deliveries("w1").unwrap().is_empty());
    }

    #[test]
    fn a_run_is_taken_once_and_failures_switch_a_schedule_off() {
        let a = Automation::open_memory().unwrap();
        let cadence = Cadence {
            every: Every::Day,
            days: vec![],
            at: 0,
            tz: "UTC".into(),
        };
        a.save_schedule(&Schedule {
            id: "s1".into(),
            name: "Recap".into(),
            prompt: "Recap".into(),
            model: String::new(),
            access: "read".into(),
            cadence,
            max_tokens: 1000,
            enabled: true,
            failures: 0,
            note: String::new(),
            next_run: Some(10),
            created_at: 1,
            updated_at: 1,
        })
        .unwrap();
        assert!(a.take_run("s1", 10, Some(20)).unwrap());
        assert!(!a.take_run("s1", 10, Some(20)).unwrap());
        for i in 0..2 {
            let r = a.start_run("s1", &format!("c{i}"), 10).unwrap();
            a.end_run(r, "failed", "no answer", 0, 11, 2, "failed twice")
                .unwrap();
        }
        let s = a.schedule("s1").unwrap().unwrap();
        assert!(!s.enabled && s.next_run.is_none());
        assert_eq!(s.note, "failed twice");
        for i in 2..RUNS_KEEP + 5 {
            a.start_run("s1", &format!("c{i}"), 12).unwrap();
        }
        assert_eq!(a.trim_runs("s1").unwrap().len(), 5);
        assert_eq!(a.runs("s1").unwrap().len() as i64, RUNS_KEEP);
        assert!(a.close_open_runs("the server stopped", 13).unwrap() > 0);
    }
}
