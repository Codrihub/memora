//! Instance settings (realm, session lifetimes, password policy, vault), table `settings`
//! (one row, always present).

use crate::{Error, Result};
use rusqlite::{params, Connection, Transaction};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Vault folder used when neither the DB nor `MEMORA_VAULT` names one.
pub const DEFAULT_VAULT: &str = "data";

/// The settings row. Bounds are enforced by the schema (see DDL); the repository
/// validates first to return a readable `Error::Invalid`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Settings {
    /// 1-64 chars. Default `Memora`.
    pub realm: String,
    /// Idle timeout in seconds, 300..=2_592_000. Default 10_800 (3 h).
    pub session_ttl: i64,
    /// Absolute cap in seconds; 0 = none, else >= `session_ttl`.
    pub session_max_age: i64,
    /// 10..=256. Default 10.
    pub min_password_len: i64,
    /// Absolute vault folder; `None` until one is chosen.
    pub vault_path: Option<String>,
    pub updated_at: i64,
}

/// Partial update; `None` fields are left unchanged.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SettingsPatch {
    pub realm: Option<String>,
    pub session_ttl: Option<i64>,
    pub session_max_age: Option<i64>,
    pub min_password_len: Option<i64>,
}

/// Bounds mirrored from the DDL, for readable errors before the CHECK fires.
pub const REALM_MAX: usize = 64;
pub const SESSION_TTL_RANGE: std::ops::RangeInclusive<i64> = 300..=2_592_000;
pub const MIN_PASSWORD_LEN_RANGE: std::ops::RangeInclusive<i64> = 10..=256;
pub const VAULT_PATH_MAX: usize = 4096;

pub fn get(conn: &Connection) -> Result<Settings> {
    Ok(conn.query_row(
        "SELECT realm, session_ttl, session_max_age, min_password_len, vault_path, updated_at
         FROM settings WHERE id = 1",
        [],
        |r| {
            Ok(Settings {
                realm: r.get(0)?,
                session_ttl: r.get(1)?,
                session_max_age: r.get(2)?,
                min_password_len: r.get(3)?,
                vault_path: r.get(4)?,
                updated_at: r.get(5)?,
            })
        },
    )?)
}

/// Apply `patch` and return the new row. Fields are validated against the merged result;
/// nothing is written when any field is invalid.
pub fn update(tx: &Transaction<'_>, patch: &SettingsPatch, now: i64) -> Result<Settings> {
    let mut s = get(tx)?;
    if let Some(realm) = &patch.realm {
        let realm = realm.trim();
        let n = realm.chars().count();
        if n == 0 || n > REALM_MAX || realm.chars().any(char::is_control) {
            return Err(Error::invalid("realm", "1-64 printable characters"));
        }
        s.realm = realm.to_string();
    }
    if let Some(ttl) = patch.session_ttl {
        if !SESSION_TTL_RANGE.contains(&ttl) {
            return Err(Error::invalid("session_ttl", "300-2592000 seconds"));
        }
        s.session_ttl = ttl;
    }
    if let Some(max_age) = patch.session_max_age {
        s.session_max_age = max_age;
    }
    if s.session_max_age != 0 && s.session_max_age < s.session_ttl {
        return Err(Error::invalid(
            "session_max_age",
            format!("0 (no cap) or at least session_ttl ({})", s.session_ttl),
        ));
    }
    if let Some(len) = patch.min_password_len {
        if !MIN_PASSWORD_LEN_RANGE.contains(&len) {
            return Err(Error::invalid("min_password_len", "10-256"));
        }
        s.min_password_len = len;
    }
    tx.execute(
        "UPDATE settings SET realm = ?1, session_ttl = ?2, session_max_age = ?3,
           min_password_len = ?4, updated_at = ?5 WHERE id = 1",
        params![
            s.realm,
            s.session_ttl,
            s.session_max_age,
            s.min_password_len,
            now
        ],
    )?;
    s.updated_at = now;
    Ok(s)
}

/// The configured vault folder. `None` means no vault has been chosen yet: the server then
/// serves only the account and settings surface.
pub fn configured_vault(conn: &Connection) -> Result<Option<String>> {
    Ok(
        conn.query_row("SELECT vault_path FROM settings WHERE id = 1", [], |r| {
            r.get(0)
        })?,
    )
}

/// Set or clear the vault folder. Must be absolute; surrounding whitespace is trimmed and
/// an empty path clears it like `None`.
pub fn set_vault(tx: &Transaction<'_>, path: Option<&str>, now: i64) -> Result<()> {
    let path = path.map(str::trim).filter(|p| !p.is_empty());
    if let Some(p) = path {
        if !crate::is_absolute_path(p) {
            return Err(Error::invalid(
                "vault_path",
                format!("{p} is not an absolute path"),
            ));
        }
        if p.len() > VAULT_PATH_MAX || p.contains('\0') {
            return Err(Error::invalid("vault_path", "too long or contains NUL"));
        }
    }
    tx.execute(
        "UPDATE settings SET vault_path = ?1, updated_at = ?2 WHERE id = 1",
        params![path, now],
    )?;
    Ok(())
}

/// The vault folder offered as the default when choosing one: effective `MEMORA_VAULT` (a
/// `server_config` row, else the process environment), trimmed, `None` when unset or empty.
pub fn suggested_vault(conn: &Connection) -> Result<Option<String>> {
    Ok(crate::config::effective(conn, "MEMORA_VAULT")?
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty()))
}

/// DB vault, else `MEMORA_VAULT` (a `server_config` row, else the process environment),
/// else [`DEFAULT_VAULT`].
pub fn resolve_vault(conn: &Connection) -> Result<String> {
    if let Some(v) = configured_vault(conn)? {
        return Ok(v);
    }
    Ok(suggested_vault(conn)?.unwrap_or_else(|| DEFAULT_VAULT.to_string()))
}

/// Vault event log limits: `(max_mb, max_days)`; days 0 = keep by size only.
pub fn log_limits(conn: &Connection) -> Result<(i64, i64)> {
    Ok(conn.query_row(
        "SELECT log_max_mb, log_max_days FROM settings WHERE id = 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

pub const LOG_MAX_MB_RANGE: std::ops::RangeInclusive<i64> = 1..=512;
pub const LOG_MAX_DAYS_RANGE: std::ops::RangeInclusive<i64> = 0..=3650;

/// Set the event log limits (bumps the `settings` revision).
pub fn set_log_limits(
    tx: &Transaction<'_>,
    max_mb: i64,
    max_days: i64,
    now: i64,
) -> Result<(i64, i64)> {
    if !LOG_MAX_MB_RANGE.contains(&max_mb) {
        return Err(Error::invalid("log_max_mb", "1-512 MB"));
    }
    if !LOG_MAX_DAYS_RANGE.contains(&max_days) {
        return Err(Error::invalid("log_max_days", "0 (no limit) to 3650 days"));
    }
    tx.execute(
        "UPDATE settings SET log_max_mb = ?1, log_max_days = ?2, updated_at = ?3 WHERE id = 1",
        params![max_mb, max_days, now],
    )?;
    Ok((max_mb, max_days))
}

/// The interface language a new device starts in (`auto`: its browser's), chosen at setup
/// or in Settings; a device's own pick wins. Kept in `meta` (no schema change).
const UI_LANGUAGE: &str = "ui_language";

/// Whether `code` is a language code the web app could offer (`id`, `zh-TW`), or `auto`.
pub fn language_ok(code: &str) -> bool {
    code == "auto"
        || ((2..=8).contains(&code.len())
            && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            && !code.starts_with('-'))
}

/// The server's default interface language: English until the owner picks one (`auto` then
/// means each browser's own language).
pub fn ui_language(conn: &Connection) -> String {
    conn.query_row(
        "SELECT value FROM meta WHERE key = ?1",
        [UI_LANGUAGE],
        |r| r.get::<_, String>(0),
    )
    .ok()
    .filter(|v| language_ok(v))
    .unwrap_or_else(|| "en".into())
}

/// Which agents must give sources for the notes they write.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceRules {
    /// The owner has chosen; until then nobody must, and the web app asks.
    #[serde(default)]
    pub chosen: bool,
    /// For agents without a choice of their own (added later).
    #[serde(default)]
    pub others: bool,
    /// By key id; `mnemo` is Mnemo.
    #[serde(default)]
    pub agents: BTreeMap<String, bool>,
}

impl SourceRules {
    pub fn required(&self, id: &str) -> bool {
        self.agents.get(id).copied().unwrap_or(self.others)
    }
}

/// Kept in `meta` (no schema change).
const SOURCE_RULES: &str = "source_rules";

pub fn source_rules(conn: &Connection) -> SourceRules {
    conn.query_row(
        "SELECT value FROM meta WHERE key = ?1",
        [SOURCE_RULES],
        |r| r.get::<_, String>(0),
    )
    .ok()
    .and_then(|v| serde_json::from_str(&v).ok())
    .unwrap_or_default()
}

pub fn set_source_rules(conn: &Connection, rules: &SourceRules) -> Result<()> {
    let value = serde_json::to_string(rules)
        .map_err(|_| Error::invalid("sources", "a choice for each agent"))?;
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![SOURCE_RULES, value],
    )?;
    Ok(())
}

/// Which agents get their tools on demand: a short list with `find_tools` and `use_tool`
/// instead of every definition (see `memora_mcp::toolset`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolLists {
    /// For agents without a choice of their own.
    #[serde(default)]
    pub others: bool,
    /// By key id.
    #[serde(default)]
    pub agents: BTreeMap<String, bool>,
}

impl ToolLists {
    pub fn on_demand(&self, id: &str) -> bool {
        self.agents.get(id).copied().unwrap_or(self.others)
    }
}

/// Kept in `meta` (no schema change).
const TOOL_LISTS: &str = "tool_lists";

pub fn tool_lists(conn: &Connection) -> ToolLists {
    conn.query_row("SELECT value FROM meta WHERE key = ?1", [TOOL_LISTS], |r| {
        r.get::<_, String>(0)
    })
    .ok()
    .and_then(|v| serde_json::from_str(&v).ok())
    .unwrap_or_default()
}

pub fn set_tool_lists(conn: &Connection, lists: &ToolLists) -> Result<()> {
    let value = serde_json::to_string(lists)
        .map_err(|_| Error::invalid("tool list", "a choice for each agent"))?;
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![TOOL_LISTS, value],
    )?;
    Ok(())
}

/// Agents that ask first: what they write waits for the owner. Such a key holds no `write`
/// scope, so a binary that does not know this list treats it as read-only.
const ASK_FIRST: &str = "ask_first";

pub fn ask_first(conn: &Connection) -> BTreeSet<String> {
    conn.query_row("SELECT value FROM meta WHERE key = ?1", [ASK_FIRST], |r| {
        r.get::<_, String>(0)
    })
    .ok()
    .and_then(|v| serde_json::from_str(&v).ok())
    .unwrap_or_default()
}

pub fn set_ask_first(conn: &Connection, id: &str, on: bool) -> Result<()> {
    let mut all = ask_first(conn);
    if on {
        all.insert(id.to_string());
    } else if !all.remove(id) {
        return Ok(());
    }
    let value = serde_json::to_string(&all).map_err(|_| Error::invalid("agent", "a key id"))?;
    set_meta(conn, ASK_FIRST, &value)
}

/// The automatic backups the owner set up, and how the last one went (JSON, see
/// `memora_http::autobackup`).
const BACKUP_PLAN: &str = "backup_plan";

pub fn backup_plan(conn: &Connection) -> Option<String> {
    conn.query_row(
        "SELECT value FROM meta WHERE key = ?1",
        [BACKUP_PLAN],
        |r| r.get(0),
    )
    .ok()
}

pub fn set_backup_plan(conn: &Connection, json: &str) -> Result<()> {
    set_meta(conn, BACKUP_PLAN, json)
}

/// What webhooks were told already and would hear again after a restart (JSON, see
/// `memora_http::happened`).
const HOOKS_TOLD: &str = "hooks_told";

pub fn hooks_told(conn: &Connection) -> Option<String> {
    conn.query_row("SELECT value FROM meta WHERE key = ?1", [HOOKS_TOLD], |r| {
        r.get(0)
    })
    .ok()
}

pub fn set_hooks_told(conn: &Connection, json: &str) -> Result<()> {
    set_meta(conn, HOOKS_TOLD, json)
}

fn set_meta(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

/// Set the server's default interface language.
pub fn set_ui_language(conn: &Connection, code: &str) -> Result<()> {
    if !language_ok(code) {
        return Err(Error::invalid(
            "language",
            "a language code such as en, id or zh-TW, or auto",
        ));
    }
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![UI_LANGUAGE, code],
    )?;
    Ok(())
}
