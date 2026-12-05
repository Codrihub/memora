//! The notes Memora knows (`vault_known`, `vault_known_base`), per vault folder: path,
//! size, modified time and a content hash. Comparing them with the vault folder tells the
//! changes made outside Memora. Only a marker: nothing is moved, changed or hidden because
//! of these rows.

use crate::Result;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use std::collections::HashMap;

/// Longest vault folder or note path stored (characters; schema CHECK).
pub const MAX_PATH: usize = 4096;

/// What Memora last knew of one note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    pub size: i64,
    /// Modified time, unix milliseconds.
    pub mtime: i64,
    /// Content hash (hex).
    pub hash: String,
}

fn fits(s: &str) -> bool {
    !s.is_empty() && s.chars().count() <= MAX_PATH
}

/// Whether every note of `vault` was taken as known once.
pub fn has_base(c: &Connection, vault: &str) -> Result<bool> {
    Ok(c.query_row(
        "SELECT 1 FROM vault_known_base WHERE vault = ?1",
        [vault],
        |_| Ok(()),
    )
    .optional()?
    .is_some())
}

/// Take `notes` (every note now in `vault`) as the known set: earlier rows of that vault
/// are replaced and the vault is marked as having a base.
pub fn set_base<'a>(
    tx: &Transaction<'_>,
    vault: &str,
    notes: impl IntoIterator<Item = (&'a str, &'a Known)>,
    now: i64,
) -> Result<()> {
    if !fits(vault) {
        return Ok(());
    }
    tx.execute("DELETE FROM vault_known WHERE vault = ?1", [vault])?;
    put(tx, vault, notes)?;
    tx.execute(
        "INSERT INTO vault_known_base (vault, at) VALUES (?1, ?2)
         ON CONFLICT (vault) DO UPDATE SET at = excluded.at",
        params![vault, now],
    )?;
    Ok(())
}

/// Add or update notes of `vault`. Returns how many rows were written.
pub fn put<'a>(
    tx: &Transaction<'_>,
    vault: &str,
    notes: impl IntoIterator<Item = (&'a str, &'a Known)>,
) -> Result<usize> {
    if !fits(vault) {
        return Ok(0);
    }
    let mut stmt = tx.prepare_cached(
        "INSERT INTO vault_known (vault, path, size, mtime, hash) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (vault, path) DO UPDATE
           SET size = excluded.size, mtime = excluded.mtime, hash = excluded.hash",
    )?;
    let mut n = 0;
    for (p, k) in notes {
        if fits(p) && !k.hash.is_empty() && k.hash.len() <= 128 {
            n += stmt.execute(params![vault, p, k.size.max(0), k.mtime, k.hash])?;
        }
    }
    Ok(n)
}

/// Drop notes of `vault` (moved away or deleted). Returns how many went.
pub fn remove<'a>(
    tx: &Transaction<'_>,
    vault: &str,
    paths: impl IntoIterator<Item = &'a str>,
) -> Result<usize> {
    let mut stmt = tx.prepare_cached("DELETE FROM vault_known WHERE vault = ?1 AND path = ?2")?;
    let mut n = 0;
    for p in paths {
        n += stmt.execute(params![vault, p])?;
    }
    Ok(n)
}

/// Every known note of `vault`.
pub fn list(c: &Connection, vault: &str) -> Result<HashMap<String, Known>> {
    let mut stmt =
        c.prepare_cached("SELECT path, size, mtime, hash FROM vault_known WHERE vault = ?1")?;
    let rows = stmt.query_map([vault], |r| {
        Ok((
            r.get::<_, String>(0)?,
            Known {
                size: r.get(1)?,
                mtime: r.get(2)?,
                hash: r.get(3)?,
            },
        ))
    })?;
    let mut out = HashMap::new();
    for r in rows {
        let (p, k) = r?;
        out.insert(p, k);
    }
    Ok(out)
}
