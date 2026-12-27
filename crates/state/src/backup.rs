//! Backups of the state database, shared by `memora-cli db backup` and the web UI.
//!
//! A backup is a consistent online copy (`VACUUM INTO`), checked with `integrity_check`
//! and owner-only (0600), in `state/backups/memora-<UTC time>.db`. Mnemo's database
//! goes beside it as `<backup>.mnemo.sqlite3` and, only when asked, the key seal as
//! `<backup>.key-seal.bin`. The newest backups in the default folder are kept; older
//! ones go with the files beside them.

use crate::{Connection, APPLICATION_ID, DB_FILE, SCHEMA_VERSION};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Backups kept in `state/backups/` by default.
pub const BACKUP_DIR: &str = "backups";
/// How many backups in [`BACKUP_DIR`] are kept by default.
pub const DEFAULT_KEEP: usize = 10;
/// Mnemo's database beside a backup: `memora-<time>.db` -> `memora-<time>.mnemo.sqlite3`.
pub const MNEMO_SUFFIX: &str = "mnemo.sqlite3";
/// The key seal, in the state folder and (as a suffix) beside a backup that includes it.
pub const SEAL_FILE: &str = "key-seal.bin";

/// An empty file beside a backup the owner wants kept for good: rotation passes it by.
pub const KEEP_MARK: &str = "keep";

/// Beside a zip the owner made by hand: when it may go, as unix time. Without it, and without
/// [`KEEP_MARK`], nothing deletes the zip but the owner.
const UNTIL_MARK: &str = "until";

/// Every file that may lie beside a backup.
const BESIDE: [&str; 4] = [MNEMO_SUFFIX, SEAL_FILE, KEEP_MARK, UNTIL_MARK];

/// `dir/stem.suffix` for the backup at `db`: the files that travel with it.
pub fn sidecar(db: &Path, suffix: &str) -> PathBuf {
    let stem = db.file_stem().unwrap_or_default().to_string_lossy();
    db.with_file_name(format!("{stem}.{suffix}"))
}

/// Back up the state database in `state` to `to` (a file or a folder) or, by default,
/// to [`BACKUP_DIR`], keeping the newest `keep` there. Mnemo's database is copied
/// beside it and, with `with_seal`, the key seal. The files beside the backup are
/// extras: when one cannot be copied the backup still stands and `warnings` says why.
/// Returns `{path, size, mnemo, key_seal, key_seal_exists, warnings, keep, removed}`.
pub fn create(state: &Path, to: Option<&Path>, keep: usize, with_seal: bool) -> Result<Value> {
    let src = state.join(DB_FILE);
    std::fs::metadata(state).with_context(|| format!("state dir {}", state.display()))?;
    if !src.is_file() {
        bail!(
            "no state database at {} (the memora server creates it on its first start)",
            src.display()
        );
    }
    let default_dir = state.join(BACKUP_DIR);
    let stamp = utc_stamp(crate::now());
    let target = match to {
        Some(p) if p.is_dir() => unique(&p.join(format!("memora-{stamp}.db"))),
        Some(p) => {
            if p.exists() {
                bail!("{} already exists; choose another name", p.display());
            }
            p.to_path_buf()
        }
        None => {
            std::fs::create_dir_all(&default_dir)?;
            make_private_dir(&default_dir)?;
            unique(&default_dir.join(format!("memora-{stamp}.db")))
        }
    };
    copy_db(&src, &target)?;
    let size = std::fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
    let mut warnings = Vec::new();
    // Mnemo's chats, providers and models live in a database of their own.
    let mnemo_src = state.join(crate::assistant::FILE);
    let mnemo = mnemo_src
        .is_file()
        .then(|| sidecar(&target, MNEMO_SUFFIX))
        .and_then(|to| match copy_db(&mnemo_src, &to) {
            Ok(()) => Some(to.display().to_string()),
            Err(e) => {
                let _ = std::fs::remove_file(&to);
                warnings.push(format!("Mnemo's database was not copied: {e:#}"));
                None
            }
        });
    let seal_src = state.join(SEAL_FILE);
    let seal = (with_seal && seal_src.is_file())
        .then(|| sidecar(&target, SEAL_FILE))
        .and_then(|to| {
            match std::fs::read(&seal_src)
                .context("reading the key seal")
                .and_then(|b| write_new_private(&to, &b))
            {
                Ok(()) => Some(to.display().to_string()),
                Err(e) => {
                    warnings.push(format!("the key seal was not copied: {e:#}"));
                    None
                }
            }
        });
    let mut removed = Vec::new();
    let rotated = target.parent() == Some(default_dir.as_path());
    if rotated {
        let mut all = rotation_set(&default_dir);
        // oldest first: by modification time, then name
        all.sort_by_key(|p| {
            (
                std::fs::metadata(p).and_then(|m| m.modified()).ok(),
                p.clone(),
            )
        });
        while all.len() > keep.max(1) {
            let old = all.remove(0);
            if std::fs::remove_file(&old).is_ok() {
                removed.push(old.display().to_string());
                // Its files beside it go with it, so no stray key seal is left behind.
                for suffix in BESIDE {
                    let _ = std::fs::remove_file(sidecar(&old, suffix));
                }
            }
        }
    }
    Ok(json!({
        "path": target.display().to_string(),
        "size": size,
        "mnemo": mnemo,
        "key_seal": seal,
        "key_seal_exists": seal_src.is_file(),
        "warnings": warnings,
        "keep": rotated.then_some(keep),
        "removed": removed,
    }))
}

/// The backups in `state/backups/`, newest first: `{name, size, modified, kind, mnemo,
/// mnemo_size, key_seal, pinned, until}`, where `kind` is `backup`, `pre-restore` (the copy a
/// restore keeps of what it replaced) or `zip` (one file with the parts the owner picked).
pub fn list(state: &Path) -> Vec<Value> {
    let Ok(rd) = std::fs::read_dir(state.join(BACKUP_DIR)) else {
        return Vec::new();
    };
    let mut rows: Vec<(i64, Value)> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            if !is_backup_name(&name) {
                return None;
            }
            let meta = e.metadata().ok().filter(|m| m.is_file())?;
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs() as i64);
            let path = e.path();
            let mnemo = std::fs::metadata(sidecar(&path, MNEMO_SUFFIX)).ok();
            let row = json!({
                "name": name,
                "size": meta.len(),
                "modified": modified,
                "kind": if name.ends_with(".zip") {
                    "zip"
                } else if name.contains("pre-restore") {
                    "pre-restore"
                } else {
                    "backup"
                },
                "until": until(&path),
                "mnemo": mnemo.is_some(),
                "mnemo_size": mnemo.map(|m| m.len()),
                "key_seal": sidecar(&path, SEAL_FILE).is_file(),
                "pinned": sidecar(&path, KEEP_MARK).is_file(),
            });
            Some((modified, row))
        })
        .collect();
    rows.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1["name"].as_str().cmp(&a.1["name"].as_str()))
    });
    rows.into_iter().map(|(_, v)| v).collect()
}

/// The backup named `name` in `state/backups/` (a plain `memora-*` file name, never a
/// path), or `None` when there is no such backup.
pub fn find(state: &Path, name: &str) -> Option<PathBuf> {
    if !is_backup_name(name) {
        return None;
    }
    let path = state.join(BACKUP_DIR).join(name);
    std::fs::symlink_metadata(&path)
        .ok()
        .filter(|m| m.is_file())
        .map(|_| path)
}

/// Keep the backup `name` for good, or let it go with the others again.
pub fn pin(state: &Path, name: &str, on: bool) -> Result<()> {
    let db = find(state, name).with_context(|| format!("no backup named {name}"))?;
    let mark = sidecar(&db, KEEP_MARK);
    if on && !mark.exists() {
        create_private(&mark)?;
    } else if !on && mark.exists() {
        std::fs::remove_file(&mark)?;
    }
    Ok(())
}

fn until(path: &Path) -> Option<i64> {
    let text = std::fs::read_to_string(sidecar(path, UNTIL_MARK)).ok()?;
    text.trim().parse().ok()
}

/// How long the zip `name` stays: until `at`, or with `None` until the owner deletes it.
pub fn stay(state: &Path, name: &str, at: Option<i64>) -> Result<()> {
    let zip = find(state, name).with_context(|| format!("no backup named {name}"))?;
    for mark in [KEEP_MARK, UNTIL_MARK] {
        let _ = std::fs::remove_file(sidecar(&zip, mark));
    }
    match at {
        Some(t) => write_new_private(&sidecar(&zip, UNTIL_MARK), t.to_string().as_bytes()),
        None => create_private(&sidecar(&zip, KEEP_MARK)),
    }
}

/// Delete the zips whose time has come.
pub fn sweep(state: &Path, now: i64) {
    for v in list(state) {
        let due = v["until"].as_i64().is_some_and(|t| t <= now) && v["pinned"] != true;
        if let Some(name) = v["name"].as_str().filter(|_| due && v["kind"] == "zip") {
            let _ = remove(state, Some(name));
        }
    }
}

/// A free name for a new zip in `state/backups/`, which is made when missing.
pub fn zip_name(state: &Path, now: i64) -> Result<PathBuf> {
    let dir = state.join(BACKUP_DIR);
    std::fs::create_dir_all(&dir)?;
    make_private_dir(&dir)?;
    let stamp = utc_stamp(now);
    (1..1000)
        .map(|n| match n {
            1 => dir.join(format!("memora-{stamp}.zip")),
            n => dir.join(format!("memora-{stamp}-{n}.zip")),
        })
        // A database copy of the same second would share the files beside it.
        .find(|p| !p.exists() && !p.with_extension("db").exists())
        .context("no free name for the backup")
}

/// Delete the backup `name` in `state/backups/` (or, with `None`, every backup there,
/// pre-restore copies included) with the files beside it. Returns the names removed;
/// an unknown name is an error.
pub fn remove(state: &Path, name: Option<&str>) -> Result<Vec<String>> {
    let targets: Vec<PathBuf> = match name {
        Some(n) => vec![find(state, n).with_context(|| format!("no backup named {n}"))?],
        None => list(state)
            .iter()
            .filter_map(|v| find(state, v["name"].as_str()?))
            .collect(),
    };
    let mut removed = Vec::new();
    for db in targets {
        std::fs::remove_file(&db).with_context(|| format!("deleting {}", db.display()))?;
        for suffix in BESIDE {
            let _ = std::fs::remove_file(sidecar(&db, suffix));
        }
        let _ = std::fs::remove_file(with_suffix(&db, "-journal"));
        removed.push(
            db.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string(),
        );
    }
    fsync_dir(&state.join(BACKUP_DIR));
    Ok(removed)
}

/// `memora-<letters, digits, '-'>.db` or `.zip`: the names Memora writes here.
fn is_backup_name(name: &str) -> bool {
    name.strip_prefix("memora-")
        .and_then(|n| n.strip_suffix(".db").or_else(|| n.strip_suffix(".zip")))
        .is_some_and(|mid| {
            !mid.is_empty() && mid.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
}

/// The newest backup in `state/backups/` and its age in seconds.
pub fn last(state: &Path) -> Option<(PathBuf, i64)> {
    let newest = std::fs::read_dir(state.join(BACKUP_DIR))
        .ok()?
        .flatten()
        .filter(|e| is_backup_name(&e.file_name().to_string_lossy()))
        .filter_map(|e| Some((e.path(), e.metadata().ok()?.modified().ok()?)))
        .max_by_key(|(_, t)| *t)?;
    let age = newest.1.elapsed().map(|d| d.as_secs() as i64).unwrap_or(0);
    Some((newest.0, age))
}

/// Backups subject to rotation: `memora-<stamp>.db` (pre-restore copies and those the owner
/// keeps for good stay).
pub fn rotation_set(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    let n = p.file_name().unwrap_or_default().to_string_lossy();
                    n.starts_with("memora-")
                        && n.ends_with(".db")
                        && !n.contains("pre-restore")
                        && !sidecar(p, KEEP_MARK).is_file()
                })
                .collect()
        })
        .unwrap_or_default()
}

/// `VACUUM INTO target` (0600), switch the copy to rollback journal mode so it
/// is self-contained, then `integrity_check` it. Removes the target on failure.
pub fn copy_db(src: &Path, target: &Path) -> Result<()> {
    create_private(target)?;
    let res = (|| -> Result<()> {
        let conn = raw_conn(src)?;
        conn.execute("VACUUM INTO ?1", [target.to_string_lossy()])
            .context("VACUUM INTO")?;
        drop(conn);
        let copy = raw_conn(target)?;
        let _: String = copy.query_row("PRAGMA journal_mode=DELETE", [], |r| r.get(0))?;
        let ic: String = copy.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        if ic != "ok" {
            bail!("integrity_check of the copy failed: {ic}");
        }
        drop(copy);
        // Opened for writing: Windows refuses to flush a read-only handle.
        std::fs::OpenOptions::new()
            .write(true)
            .open(target)?
            .sync_all()?;
        Ok(())
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(target);
        let _ = std::fs::remove_file(with_suffix(target, "-journal"));
    }
    if let Some(dir) = target.parent() {
        fsync_dir(dir);
    }
    res
}

/// A plain connection, for statements that cannot run inside the transactions
/// [`crate::Db`] uses (VACUUM, VACUUM INTO, some pragmas).
pub fn raw_conn(path: &Path) -> Result<Connection> {
    let c = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
    c.busy_timeout(crate::db::BUSY_TIMEOUT)?;
    Ok(c)
}

/// The size of the data in a database, 0 without one. The file alone says too little while the
/// newest pages are still in the log beside it (`-wal`), and the two together say too much:
/// SQLite keeps that log at its largest size.
pub fn db_bytes(path: &Path) -> u64 {
    let Ok(file) = path.metadata() else {
        return 0;
    };
    raw_conn(path)
        .and_then(|c| {
            Ok(c.query_row(
                "SELECT (page_count - freelist_count) * page_size
                 FROM pragma_page_count, pragma_freelist_count, pragma_page_size",
                [],
                |r| r.get::<_, i64>(0),
            )?)
        })
        .map_or(file.len(), |n| n.max(0) as u64)
}

/// `integrity_check` rows (`["ok"]` when healthy).
pub fn integrity(c: &Connection) -> Result<Vec<String>> {
    let mut st = c.prepare("PRAGMA integrity_check(20)")?;
    let rows = st.query_map([], |r| r.get::<_, String>(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Number of `foreign_key_check` violations.
pub fn fk_errors(c: &Connection) -> Result<usize> {
    let mut st = c.prepare("PRAGMA foreign_key_check")?;
    let mut rows = st.query([])?;
    let mut n = 0;
    while rows.next()?.is_some() {
        n += 1;
    }
    Ok(n)
}

/// Verify a candidate database file: `Ok(user_version)` or a plain-language error.
pub fn verify_state(path: &Path) -> Result<i64> {
    let c = raw_conn(path)?;
    c.pragma_update(None, "query_only", true)?;
    let app: i64 = c
        .query_row("PRAGMA application_id", [], |r| r.get(0))
        .context("not an SQLite database (or badly damaged)")?;
    if app != APPLICATION_ID {
        bail!(
            "not a Memora state database (application_id {app:#x}, expected {APPLICATION_ID:#x})"
        );
    }
    let ver: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if ver > SCHEMA_VERSION {
        bail!(
            "it was made by a newer Memora (schema version {ver}, this one supports \
             {SCHEMA_VERSION}): update this server first"
        );
    }
    let ic = integrity(&c)?;
    if ic != ["ok"] {
        bail!("integrity_check failed: {}", ic.join("; "));
    }
    let fk = fk_errors(&c)?;
    if fk > 0 {
        bail!("foreign_key_check found {fk} broken reference(s)");
    }
    Ok(ver)
}

/// Create an empty 0600 file (VACUUM INTO accepts an existing empty file and keeps its mode).
pub fn create_private(path: &Path) -> Result<()> {
    new_private(path).map(|_| ())
}

/// A new owner-only file, open for writing; never one that exists, or a link.
pub fn new_private(path: &Path) -> Result<std::fs::File> {
    private_options()
        .open(path)
        .with_context(|| format!("creating {}", path.display()))
}

/// Write `bytes` to a new owner-only file (never over an existing one), synced.
pub fn write_new_private(target: &Path, bytes: &[u8]) -> Result<()> {
    let mut f = private_options()
        .open(target)
        .with_context(|| format!("creating {}", target.display()))?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    if let Some(dir) = target.parent() {
        fsync_dir(dir);
    }
    Ok(())
}

/// Options for a new file only its owner may read (0600 on Unix).
fn private_options() -> std::fs::OpenOptions {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o
}

/// Make `dir` owner-only (0700 on Unix; Windows keeps the folder's own ACL).
pub fn make_private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        Ok(())
    }
}

/// `path`, or `path` with `-2`, `-3`, ... before its extensions when it already exists
/// (`memora-<time>.mnemo.sqlite3` -> `memora-<time>-2.mnemo.sqlite3`).
pub fn unique(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let (base, ext) = name.split_once('.').unwrap_or((&name, ""));
    let mut p = path.to_path_buf();
    let mut n = 2;
    while p.exists() {
        p = path.with_file_name(format!("{base}-{n}.{ext}"));
        n += 1;
    }
    p
}

/// `path` with `suffix` appended to the file name.
pub fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(suffix);
    PathBuf::from(p)
}

/// Flush a folder's entries (a new or renamed file) to disk; best effort.
pub fn fsync_dir(dir: &Path) {
    if let Ok(f) = std::fs::File::open(dir) {
        let _ = f.sync_all();
    }
}

/// `YYYYMMDD-HHMMSS` in UTC.
pub fn utc_stamp(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    // civil_from_days (H. Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        sod / 3600,
        sod % 3600 / 60,
        sod % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A young database is one page in its file and the rest in the log beside it: the page
    /// said 4 KB where the backup held 242 (#73).
    #[test]
    fn a_database_weighs_what_its_backup_does() {
        let dir = std::env::temp_dir().join(format!("memora-weigh-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (live, copy) = (dir.join("live.db"), dir.join("copy.db"));
        assert_eq!(db_bytes(&live), 0);
        assert!(!live.exists(), "asking for the size made a database");
        let c = raw_conn(&live).unwrap();
        c.execute_batch(
            "PRAGMA journal_mode=WAL; CREATE TABLE t (x BLOB);
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 200)
             INSERT INTO t SELECT randomblob(1000) FROM n;",
        )
        .unwrap();
        assert!(live.metadata().unwrap().len() < 10_000);
        copy_db(&live, &copy).unwrap();
        let (now, kept) = (db_bytes(&live), copy.metadata().unwrap().len());
        assert!(
            now.abs_diff(kept) <= 8192,
            "{now} on the page, {kept} in the backup"
        );
        drop(c);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_backup_names_are_found() {
        let state = std::env::temp_dir().join(format!("memora-bk-{}", std::process::id()));
        let dir = state.join(BACKUP_DIR);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("memora-20261222-010203.db"), b"x").unwrap();
        std::fs::write(state.join("memora.db"), b"x").unwrap();
        assert!(find(&state, "memora-20261222-010203.db").is_some());
        for bad in [
            "../memora.db",
            "memora-../../memora.db",
            "memora-20261222-010203.mnemo.sqlite3",
            "memora-.db",
            "/etc/passwd",
            "memora-x/y.db",
            "memora-missing.db",
        ] {
            assert!(find(&state, bad).is_none(), "{bad} was found");
        }
        let names: Vec<String> = list(&state)
            .iter()
            .map(|v| v["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(names, ["memora-20261222-010203.db"]);
        // Deleting takes the files beside a backup with it, and nothing else.
        std::fs::write(dir.join("memora-20261222-010203.mnemo.sqlite3"), b"x").unwrap();
        std::fs::write(dir.join("memora-20261222-040506-pre-restore.db"), b"x").unwrap();
        assert!(remove(&state, Some("../memora.db")).is_err());
        assert_eq!(
            remove(&state, Some("memora-20261222-010203.db"))
                .unwrap()
                .len(),
            1
        );
        assert!(!dir.join("memora-20261222-010203.mnemo.sqlite3").exists());
        assert_eq!(
            remove(&state, None).unwrap(),
            ["memora-20261222-040506-pre-restore.db"]
        );
        assert!(state.join("memora.db").exists());
        // A zip stays as long as it was told to.
        let zip = zip_name(&state, 1_000).unwrap();
        std::fs::write(&zip, b"x").unwrap();
        let name = zip.file_name().unwrap().to_string_lossy().to_string();
        assert_ne!(zip_name(&state, 1_000).unwrap(), zip);
        stay(&state, &name, Some(2_000)).unwrap();
        assert_eq!(list(&state)[0]["until"], 2_000);
        sweep(&state, 1_999);
        stay(&state, &name, None).unwrap();
        sweep(&state, 9_999);
        assert!(zip.exists());
        stay(&state, &name, Some(2_000)).unwrap();
        sweep(&state, 2_000);
        assert!(!zip.exists() && !zip.with_extension("until").exists());
        std::fs::remove_dir_all(&state).unwrap();
    }
}
