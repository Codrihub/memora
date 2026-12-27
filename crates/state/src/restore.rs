//! Restoring a backup, shared by the web UI, the console and `memora-cli db restore`.
//!
//! A backup is one of: the zip automatic backups write (plain, or locked: then everything is in
//! an encrypted `backup.zip` inside it), the zip the web UI downloads, or a bare `memora.db`
//! copy with its files beside it. Restoring takes three steps:
//!
//! 1. [`look`] opens it in a work folder (`state/restore/<id>`) and says what it holds.
//! 2. [`stage`] checks and prepares what the owner picked, next to the live files. Nothing the
//!    server uses has changed yet.
//! 3. [`apply`] puts it in place, before the server opens its databases. What it replaces is
//!    kept: the databases as a backup, notes and history in `state/before-restore/<time>`.
//!
//! What belongs to this server stays as it is: the notes folder, the address and port, and the
//! plan for automatic backups. Stored keys are sealed again with this server's seal.

use crate::backup::{self, sidecar, with_suffix, MNEMO_SUFFIX, SEAL_FILE};
use crate::{assistant, secrets, Connection, Db, DB_FILE};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::File;
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use zip::result::ZipError;
use zip::ZipArchive;

/// Work folders, in the state folder.
const WORK: &str = "restore";
/// What restores replaced, in the state folder.
const KEPT: &str = "before-restore";
/// Restores whose replaced files are kept.
const KEPT_MAX: usize = 3;
/// How the last restore went, in the state folder.
const LAST: &str = "restore-last.json";
const READY: &str = "ready.json";
const RUNNING: &str = "running.json";
/// Work folders nobody came back to.
const STALE: std::time::Duration = std::time::Duration::from_secs(24 * 3600);

/// The encrypted zip in a locked backup.
pub const LOCKED: &str = "backup.zip";
/// What a backup says about itself without its password.
pub const ABOUT: &str = "about.json";
/// Pictures and files sent to Mnemo.
pub const UPLOADS: &str = "assistant-uploads";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    Settings,
    Mnemo,
    Notes,
    History,
}

impl Part {
    /// In the order the owner reads them.
    pub const ALL: [Part; 4] = [Part::Settings, Part::Mnemo, Part::Notes, Part::History];

    pub fn id(self) -> &'static str {
        match self {
            Part::Settings => "settings",
            Part::Mnemo => "mnemo",
            Part::Notes => "notes",
            Part::History => "history",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.id() == s)
    }
}

/// What happens to the notes that are there now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Notes {
    /// Only what is missing comes back.
    #[default]
    Add,
    /// What changed since is replaced too.
    Replace,
    /// And what is not in the backup is moved away.
    Exact,
}

impl Notes {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "add" => Some(Self::Add),
            "replace" => Some(Self::Replace),
            "exact" => Some(Self::Exact),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartSize {
    pub id: Part,
    pub files: u64,
    pub size: u64,
}

/// [`ABOUT`]: readable without the password, so it names no note.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct About {
    pub made: i64,
    pub version: String,
    pub parts: Vec<PartSize>,
}

/// What a file in a backup is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Settings,
    Mnemo,
    /// Below [`UPLOADS`].
    Upload(String),
    /// Below the notes folder.
    Note(String),
    History,
    Seal,
}

impl Item {
    /// `None` for anything Memora did not put there, and for a path that leads elsewhere.
    pub fn of(name: &str) -> Option<Self> {
        if name.ends_with('/') {
            return None;
        }
        if name == "history.bundle" {
            return Some(Self::History);
        }
        if let Some(r) = name.strip_prefix("vault/") {
            return inside(r).then(|| Self::Note(r.into()));
        }
        let n = name.strip_prefix("database/").unwrap_or(name);
        if let Some(r) = n.strip_prefix(UPLOADS).and_then(|r| r.strip_prefix('/')) {
            return inside(r).then(|| Self::Upload(r.into()));
        }
        if n.contains(['/', '\\']) {
            None
        } else if n.ends_with(SEAL_FILE) {
            Some(Self::Seal)
        } else if n.ends_with(MNEMO_SUFFIX) {
            Some(Self::Mnemo)
        } else {
            n.ends_with(".db").then_some(Self::Settings)
        }
    }

    pub fn part(&self) -> Option<Part> {
        match self {
            Self::Settings => Some(Part::Settings),
            Self::Mnemo | Self::Upload(_) => Some(Part::Mnemo),
            Self::Note(_) => Some(Part::Notes),
            Self::History => Some(Part::History),
            Self::Seal => None,
        }
    }
}

/// Whether a relative path stays below its folder, and out of a git repository's own files.
fn inside(rel: &str) -> bool {
    !rel.contains('\0')
        && !(cfg!(windows) && rel.contains(['\\', ':']))
        && rel
            .split('/')
            .all(|c| !matches!(c, "" | "." | "..") && !c.eq_ignore_ascii_case(".git"))
}

/// Why a backup was not opened.
#[derive(Debug, thiserror::Error)]
pub enum Refused {
    #[error("this backup is locked: enter its password")]
    Locked(Option<About>),
    #[error("that is not the password of this backup")]
    Password,
    #[error("{0:#}")]
    Other(#[from] anyhow::Error),
}

/// What [`look`] found.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Look {
    pub id: String,
    /// The name of the file it came from.
    pub name: String,
    pub made: Option<i64>,
    pub version: Option<String>,
    pub locked: bool,
    pub parts: Vec<PartSize>,
    /// Who signs in once the settings are restored.
    pub account: Option<String>,
    pub agents: u64,
    pub chats: u64,
    pub schedules: u64,
    pub notes: u64,
    /// Stored keys and secrets, and how many of them can be opened on this server.
    pub keys: u64,
    pub keys_open: u64,
    /// The zip its files are read from; `None` for a bare database.
    from: Option<PathBuf>,
}

/// What the owner picked, ready to be put in place.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Job {
    id: String,
    name: String,
    from: Option<PathBuf>,
    parts: Vec<Part>,
    how: Notes,
    vault: Option<PathBuf>,
    account: Option<String>,
    keys_lost: u64,
}

/// How a restore went.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Last {
    pub at: i64,
    pub ok: bool,
    #[serde(default)]
    pub error: String,
    pub name: String,
    pub parts: Vec<Part>,
    #[serde(default)]
    pub notes: Counts,
    /// Stored keys that could not be opened and have to be entered again.
    #[serde(default)]
    pub keys_lost: u64,
    /// Who signs in now, when that came from the backup.
    #[serde(default)]
    pub account: Option<String>,
    /// The backup of the databases as they were, by name.
    #[serde(default)]
    pub copy: Option<String>,
    /// The folder with the notes and history that were replaced.
    #[serde(default)]
    pub kept: Option<String>,
    /// The owner put the message about it away.
    #[serde(default)]
    pub seen: bool,
    /// The history still has to take note of the restored files.
    #[serde(default)]
    pub commit: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub added: u64,
    pub replaced: u64,
    /// Moved away because the backup does not have them.
    pub moved: u64,
    pub same: u64,
    /// Different from the backup and left alone.
    pub left: u64,
    /// Not written: a link or a folder is in the way.
    pub skipped: u64,
}

// ---------------- opening one ----------------

/// A new work folder; an upload can be put in it before [`look`].
pub fn begin(state: &Path) -> Result<(String, PathBuf)> {
    let all = state.join(WORK);
    std::fs::create_dir_all(&all)?;
    backup::make_private_dir(&all)?;
    for e in std::fs::read_dir(&all)?.flatten() {
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().is_ok_and(|d| d > STALE));
        if old && e.path().is_dir() {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
    let id = secrets::random_id();
    let dir = all.join(&id);
    std::fs::create_dir(&dir)?;
    backup::make_private_dir(&dir)?;
    Ok((id, dir))
}

/// The work folder `id`, when there is one.
pub fn work(state: &Path, id: &str) -> Option<PathBuf> {
    let ok = !id.is_empty() && id.chars().all(|c| c.is_ascii_hexdigit());
    let dir = state.join(WORK).join(id);
    (ok && dir.is_dir()).then_some(dir)
}

/// Forget a restore that was not started.
pub fn forget(state: &Path, id: &str) {
    if let Some(dir) = work(state, id) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

fn open_zip(path: &Path) -> Result<ZipArchive<BufReader<File>>> {
    let f = File::open(path).with_context(|| format!("reading {}", path.display()))?;
    ZipArchive::new(BufReader::new(f)).context("this is not a Memora backup, or it is damaged")
}

fn is_sqlite(path: &Path) -> Result<bool> {
    let mut head = Vec::new();
    File::open(path)
        .with_context(|| format!("reading {}", path.display()))?
        .take(16)
        .read_to_end(&mut head)?;
    Ok(head == b"SQLite format 3\0")
}

/// What a backup says about itself. An old one says nothing.
pub fn about(path: &Path) -> Option<About> {
    let mut zip = open_zip(path).ok()?;
    let f = zip.by_name(ABOUT).ok()?;
    serde_json::from_reader(f.take(64 * 1024)).ok()
}

/// Whether `path` is locked with a password.
pub fn is_locked(path: &Path) -> bool {
    open_zip(path).is_ok_and(|z| z.index_for_name(LOCKED).is_some())
}

/// Free bytes of the disk holding `p`, and all of them; `None` where the system does not say.
#[cfg(unix)]
pub fn disk(p: &Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a valid NUL-terminated path and `s` a writable statvfs.
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    let unit = s.f_frsize as u64;
    Some((s.f_bavail as u64 * unit, s.f_blocks as u64 * unit))
}

#[cfg(not(unix))]
pub fn disk(_p: &Path) -> Option<(u64, u64)> {
    None
}

/// Left free on the disk whatever is unpacked.
const SPARE: u64 = 64 << 20;

fn room(dir: &Path, need: u64) -> Result<()> {
    match disk(dir) {
        Some((free, _)) if free < need.saturating_add(SPARE) => bail!(
            "not enough space on the server: {} MB free, about {} MB needed",
            free >> 20,
            (need.saturating_add(SPARE) >> 20) + 1
        ),
        _ => Ok(()),
    }
}

/// Copy one file of a zip to a new private file, never more than it said it holds.
fn unpack(from: &mut impl Read, size: u64, to: &Path) -> Result<()> {
    let _ = std::fs::remove_file(to);
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut out = backup::new_private(to)?;
    let n = std::io::copy(&mut from.take(size.saturating_add(1)), &mut out)?;
    if n != size {
        bail!("the backup is damaged: a file is not as long as it says");
    }
    out.sync_all()?;
    Ok(())
}

/// Decrypt the inner zip of a locked backup into the work folder.
fn unlock(file: &Path, dir: &Path, password: Option<&str>) -> Result<PathBuf, Refused> {
    let Some(password) = password.filter(|p| !p.is_empty()) else {
        return Err(Refused::Locked(about(file)));
    };
    let to = dir.join("inner.zip");
    let mut zip = open_zip(file)?;
    let mut f = match zip.by_name_decrypt(LOCKED, password.as_bytes()) {
        Ok(f) => f,
        Err(ZipError::InvalidPassword) => return Err(Refused::Password),
        Err(e) => return Err(anyhow::Error::from(e).into()),
    };
    let size = f.size();
    room(dir, size)?;
    // A wrong password passes the first check once in 65,536 times; the seal at the end of the
    // file never lets it through.
    unpack(&mut f, size, &to).map_err(|e| {
        let _ = std::fs::remove_file(&to);
        Refused::Other(e.context("the backup could not be unlocked"))
    })?;
    Ok(to)
}

/// Open the backup at `file` in the work folder `id`. `name` is what the owner knows it by.
pub fn look(
    state: &Path,
    id: &str,
    file: &Path,
    name: &str,
    password: Option<&str>,
) -> Result<Look, Refused> {
    let dir = work(state, id).context("this restore is gone; start again")?;
    if !file.is_file() {
        return Err(anyhow::anyhow!("there is no such file on the server").into());
    }
    let (db, mnemo, seal) = (
        dir.join("settings.db"),
        dir.join(MNEMO_SUFFIX),
        dir.join(SEAL_FILE),
    );
    let mut out = Look {
        id: id.into(),
        name: name.into(),
        made: None,
        version: None,
        locked: false,
        parts: Vec::new(),
        account: None,
        agents: 0,
        chats: 0,
        schedules: 0,
        notes: 0,
        keys: 0,
        keys_open: 0,
        from: None,
    };
    if is_sqlite(file)? {
        let size = |from: &Path, to: &Path| -> Result<u64> {
            let len = from.metadata()?.len();
            room(&dir, len)?;
            unpack(&mut File::open(from)?, len, to)?;
            Ok(len)
        };
        let n = size(file, &db)?;
        out.parts.push(PartSize {
            id: Part::Settings,
            files: 1,
            size: n,
        });
        // The files the server left beside it. An upload has none.
        if sidecar(file, MNEMO_SUFFIX).is_file() {
            let n = size(&sidecar(file, MNEMO_SUFFIX), &mnemo)?;
            out.parts.push(PartSize {
                id: Part::Mnemo,
                files: 1,
                size: n,
            });
        }
        if sidecar(file, SEAL_FILE).is_file() {
            size(&sidecar(file, SEAL_FILE), &seal)?;
        }
        out.made = stamp_in(name);
    } else {
        let about = about(file);
        out.locked = is_locked(file);
        let from = if out.locked {
            unlock(file, &dir, password)?
        } else {
            file.to_path_buf()
        };
        let mut zip = open_zip(&from)?;
        let mut sizes = [(0, 0); 4];
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).map_err(anyhow::Error::from)?;
            let (entry, size) = (f.name().map_err(anyhow::Error::from)?.to_string(), f.size());
            let Some(item) = Item::of(&entry) else {
                continue;
            };
            if let Some(p) = item.part() {
                sizes[p as usize].0 += 1;
                sizes[p as usize].1 += size;
            }
            let to = match &item {
                Item::Settings => &db,
                Item::Mnemo => &mnemo,
                Item::Seal => &seal,
                Item::Note(n) => {
                    out.notes += u64::from(n.ends_with(".md"));
                    continue;
                }
                _ => continue,
            };
            if to == &db {
                out.made = stamp_in(&entry);
            }
            room(&dir, size)?;
            unpack(&mut f, size, to)?;
        }
        out.parts = Part::ALL
            .into_iter()
            .zip(sizes)
            .filter(|(_, (files, _))| *files > 0)
            .map(|(id, (files, size))| PartSize { id, files, size })
            .collect();
        if let Some(a) = about {
            out.made = Some(a.made);
            out.version = Some(a.version);
        }
        out.from = Some(from);
    }
    if out.parts.is_empty() {
        return Err(anyhow::anyhow!("there is nothing of Memora in this file").into());
    }
    let seal = std::fs::read(&seal).ok();
    if db.is_file() {
        backup::verify_state(&db)?;
        let c = backup::raw_conn(&db)?;
        out.account = crate::owner::owner_name(&c).ok().flatten();
        out.agents = count(&c, "SELECT COUNT(*) FROM api_key WHERE deleted_at IS NULL");
        weigh_keys(state, &c, seal.as_deref(), &mut out);
    }
    if mnemo.is_file() {
        verify_mnemo(&mnemo)?;
        let c = backup::raw_conn(&mnemo)?;
        out.chats = count(&c, "SELECT COUNT(*) FROM sessions");
        out.schedules = count(&c, "SELECT COUNT(*) FROM schedules");
        weigh_keys(state, &c, seal.as_deref(), &mut out);
    }
    let text = serde_json::to_vec(&out).map_err(anyhow::Error::from)?;
    let note = dir.join("look.json");
    let _ = std::fs::remove_file(&note);
    backup::write_new_private(&note, &text)?;
    Ok(out)
}

fn count(c: &Connection, sql: &str) -> u64 {
    c.query_row(sql, [], |r| r.get::<_, i64>(0))
        .ok()
        .and_then(|n| u64::try_from(n).ok())
        .unwrap_or(0)
}

/// `YYYYMMDD-HHMMSS` in a file name, as unix time.
fn stamp_in(name: &str) -> Option<i64> {
    let b = name.as_bytes();
    let at = (0..b.len().saturating_sub(14)).find(|&i| {
        b[i..i + 15].iter().enumerate().all(|(n, c)| {
            if n == 8 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
    })?;
    let s = &name[at..at + 15];
    let n = |r: std::ops::Range<usize>| s[r].parse::<i8>().ok();
    let t = jiff::civil::date(s[..4].parse().ok()?, 1, 1)
        .with()
        .month(n(4..6)?)
        .day(n(6..8)?)
        .build()
        .ok()?
        .at(0, 0, 0, 0)
        .with()
        .hour(n(9..11)?)
        .minute(n(11..13)?)
        .second(n(13..15)?)
        .build()
        .ok()?;
    Some(
        t.to_zoned(jiff::tz::TimeZone::UTC)
            .ok()?
            .timestamp()
            .as_second(),
    )
}

fn verify_mnemo(path: &Path) -> Result<()> {
    let c = backup::raw_conn(path)?;
    let found = backup::integrity(&c).context("Mnemo's database in the backup is damaged")?;
    if found != ["ok"] {
        bail!(
            "Mnemo's database in the backup is damaged: {}",
            found.join("; ")
        );
    }
    if !has(&c, "messages", "content") {
        bail!("the backup holds a database that is not Mnemo's");
    }
    Ok(())
}

// ---------------- stored keys ----------------

/// Every place a sealed value is stored.
const SEALED: [(&str, &str); 7] = [
    ("api_key_secret", "sealed"),
    ("providers", "api_key"),
    ("webhooks", "url"),
    ("webhooks", "secret"),
    ("webhooks", "token"),
    ("webhooks", "headers"),
    ("webhooks", "old_secret"),
];

fn has(c: &Connection, table: &str, col: &str) -> bool {
    c.query_row(
        "SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name = ?2",
        [table, col],
        |r| r.get::<_, i64>(0),
    )
    .is_ok_and(|n| n > 0)
}

/// The sealed values of a database: table, column, row and value.
fn sealed_values(c: &Connection) -> Vec<(&'static str, &'static str, i64, String)> {
    let mut out = Vec::new();
    for (table, col) in SEALED {
        if !has(c, table, col) {
            continue;
        }
        let Ok(mut st) = c.prepare(&format!(
            "SELECT rowid, {col} FROM {table} WHERE {col} <> ''"
        )) else {
            continue;
        };
        let Ok(rows) = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))) else {
            continue;
        };
        out.extend(rows.flatten().map(|(id, v)| (table, col, id, v)));
    }
    out
}

/// Open a value with the backup's seal, or with this server's when it is from here.
fn open_value(state: &Path, seal: Option<&[u8]>, v: &str) -> Option<String> {
    seal.and_then(|s| secrets::open_with(s, v)).or_else(|| {
        let here = state.join(SEAL_FILE);
        secrets::open_with(&std::fs::read(here).ok()?, v)
    })
}

fn weigh_keys(state: &Path, c: &Connection, seal: Option<&[u8]>, out: &mut Look) {
    for (.., v) in sealed_values(c) {
        out.keys += 1;
        out.keys_open += u64::from(open_value(state, seal, &v).is_some());
    }
}

/// Seal every stored value with this server's seal; returns how many could not be opened.
fn reseal(state: &Path, c: &Connection, seal: Option<&[u8]>) -> Result<u64> {
    let mut lost = 0;
    for (table, col, id, v) in sealed_values(c) {
        let Some(new) = open_value(state, seal, &v).and_then(|raw| secrets::seal(state, &raw))
        else {
            lost += 1;
            continue;
        };
        c.execute(
            &format!("UPDATE {table} SET {col} = ?1 WHERE rowid = ?2"),
            rusqlite::params![new, id],
        )?;
    }
    Ok(lost)
}

// ---------------- getting it ready ----------------

/// What the owner picked.
#[derive(Debug, Clone)]
pub struct Want {
    pub parts: Vec<Part>,
    pub how: Notes,
    /// With the settings: go on signing in with the name and password of this server, not
    /// with those in the backup.
    pub keep_account: bool,
}

/// Prepare the restore `id`; `vault` is this server's notes folder. After this the next
/// [`apply`] carries it out.
pub fn stage(state: &Path, id: &str, want: &Want, vault: Option<&Path>) -> Result<()> {
    let dir = work(state, id).context("this restore is gone; start again")?;
    let look: Look = serde_json::from_slice(
        &std::fs::read(dir.join("look.json")).context("open the backup first")?,
    )?;
    let parts: Vec<Part> = Part::ALL
        .into_iter()
        .filter(|p| want.parts.contains(p))
        .collect();
    if parts.is_empty() {
        bail!("choose what to restore");
    }
    if let Some(p) = parts
        .iter()
        .find(|p| !look.parts.iter().any(|x| x.id == **p))
    {
        bail!("the backup holds no {}", p.id());
    }
    let files = parts.contains(&Part::Notes) || parts.contains(&Part::History);
    let vault = match vault.map(crate::canonical_path) {
        Some(Ok(v)) if v.is_dir() => Some(v),
        _ if files => bail!("choose the notes folder of this server first"),
        _ => None,
    };
    let new = dir.join("new");
    let _ = std::fs::remove_dir_all(&new);
    std::fs::create_dir(&new)?;
    let seal = std::fs::read(dir.join(SEAL_FILE)).ok();
    let mut keys_lost = 0;
    if parts.contains(&Part::Settings) {
        keys_lost += ready_settings(state, &dir, &new, seal.as_deref(), want.keep_account)?;
    }
    if parts.contains(&Part::Mnemo) {
        let to = new.join(assistant::FILE);
        std::fs::copy(dir.join(MNEMO_SUFFIX), &to)?;
        // Brings an older one up to date.
        drop(assistant::Store::open(&new).map_err(anyhow::Error::msg)?);
        let c = backup::raw_conn(&to)?;
        keys_lost += reseal(state, &c, seal.as_deref())?;
        settle(c, &to)?;
    }
    if let Some(from) = &look.from {
        let mut zip = open_zip(from)?;
        let mut size = [0u64; 2];
        for i in 0..zip.len() {
            let f = zip.by_index(i)?;
            match Item::of(&f.name()?) {
                Some(Item::Note(_)) if parts.contains(&Part::Notes) => size[1] += f.size(),
                Some(Item::Upload(_)) if parts.contains(&Part::Mnemo) => size[0] += f.size(),
                Some(Item::History) if parts.contains(&Part::History) => size[0] += 3 * f.size(),
                _ => {}
            }
        }
        room(&dir, size[0])?;
        if let Some(v) = &vault {
            room(v, size[1])?;
        }
        for i in 0..zip.len() {
            let mut f = zip.by_index(i)?;
            let size = f.size();
            match Item::of(&f.name()?) {
                Some(Item::Upload(rel)) if parts.contains(&Part::Mnemo) => {
                    unpack(&mut f, size, &new.join(UPLOADS).join(rel))?;
                }
                Some(Item::History) if parts.contains(&Part::History) => {
                    let bundle = new.join("history.bundle");
                    unpack(&mut f, size, &bundle)?;
                    clone_history(&bundle, &new.join("history"), vault.as_deref())?;
                    std::fs::remove_file(&bundle)?;
                }
                // Read whole now, so a damaged file stops this before anything is replaced.
                Some(Item::Note(_)) if parts.contains(&Part::Notes) => {
                    std::io::copy(&mut f, &mut std::io::sink())
                        .context("a note in the backup is damaged")?;
                }
                _ => {}
            }
        }
    }
    let job = Job {
        id: id.into(),
        name: look.name,
        from: look.from,
        account: look
            .account
            .filter(|_| parts.contains(&Part::Settings) && !want.keep_account),
        parts,
        how: want.how,
        vault,
        keys_lost,
    };
    let ready = state.join(WORK).join(READY);
    let part = with_suffix(&ready, ".part");
    let _ = std::fs::remove_file(&part);
    backup::write_new_private(&part, &serde_json::to_vec(&job)?)?;
    std::fs::rename(&part, &ready)?;
    backup::fsync_dir(&state.join(WORK));
    Ok(())
}

/// One self-contained file, with nothing left beside it.
fn settle(c: Connection, path: &Path) -> Result<()> {
    let _: String = c.query_row("PRAGMA journal_mode=DELETE", [], |r| r.get(0))?;
    drop(c);
    for s in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(with_suffix(path, s));
    }
    Ok(())
}

/// The state database of the backup, brought up to date, with what belongs to this server.
fn ready_settings(
    state: &Path,
    dir: &Path,
    new: &Path,
    seal: Option<&[u8]>,
    keep_account: bool,
) -> Result<u64> {
    let to = new.join(DB_FILE);
    std::fs::copy(dir.join("settings.db"), &to)?;
    let db = Db::open(new).context("bringing the settings in the backup up to date")?;
    drop(db);
    let c = backup::raw_conn(&to)?;
    let here = state.join(DB_FILE);
    let lost = reseal(state, &c, seal)?;
    c.execute_batch(
        "BEGIN;
         DELETE FROM session;
         DELETE FROM oauth_code;
         DELETE FROM server_config;
         DELETE FROM vault_known;
         DELETE FROM vault_known_base;
         UPDATE settings SET vault_path = NULL;
         COMMIT;",
    )?;
    if here.is_file() {
        c.execute("ATTACH DATABASE ?1 AS here", [here.to_string_lossy()])?;
        c.execute_batch(
            "BEGIN;
             INSERT INTO server_config SELECT * FROM here.server_config;
             INSERT INTO vault_known_base SELECT * FROM here.vault_known_base;
             INSERT INTO vault_known SELECT * FROM here.vault_known;
             UPDATE settings SET vault_path = (SELECT vault_path FROM here.settings WHERE id = 1);
             INSERT OR REPLACE INTO meta (key, value)
               SELECT key, value FROM here.meta WHERE key = 'backup_plan';
             COMMIT;",
        )
        .context("keeping what belongs to this server")?;
        if keep_account && count(&c, "SELECT COUNT(*) FROM here.owner") > 0 {
            c.execute_batch(
                "BEGIN;
                 DELETE FROM owner;
                 INSERT INTO owner SELECT * FROM here.owner;
                 INSERT INTO session SELECT * FROM here.session;
                 COMMIT;",
            )
            .context("keeping your account")?;
        }
        c.execute_batch("DETACH DATABASE here;")?;
    }
    let own_plan =
        here.is_file() && crate::settings::backup_plan(&backup::raw_conn(&here)?).is_some();
    if let Some(plan) = crate::settings::backup_plan(&c).filter(|_| !own_plan) {
        // From another server: its folder may not be here, so it waits for the owner.
        if let Ok(mut p) = serde_json::from_str::<serde_json::Value>(&plan) {
            p["enabled"] = false.into();
            p["next_run"] = serde_json::Value::Null;
            p["lock"] = p["lock"]
                .as_str()
                .and_then(|v| open_value(state, seal, v))
                .and_then(|raw| secrets::seal(state, &raw))
                .into();
            crate::settings::set_backup_plan(&c, &p.to_string())?;
        }
    }
    settle(c, &to)?;
    backup::verify_state(&to)?;
    Ok(lost)
}

fn git(args: &[&str], dir: &Path) -> Result<()> {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .context("git is needed to restore earlier versions of notes, and it is not installed")?;
    if !out.status.success() {
        bail!(
            "git could not unpack the earlier versions: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

/// Turn the bundle into a repository whose own files are in `to/.git`.
fn clone_history(bundle: &Path, to: &Path, vault: Option<&Path>) -> Result<()> {
    let dir = bundle.parent().unwrap_or(bundle);
    let (from, into) = (bundle.to_string_lossy(), to.to_string_lossy());
    git(&["clone", "-q", "--no-checkout", &from, &into], dir)?;
    git(&["remote", "remove", "origin"], to)?;
    // The name on commits and the like, as set for this server.
    if let Some(cfg) = vault.map(|v| v.join(".git/config")).filter(|c| c.is_file()) {
        std::fs::copy(cfg, to.join(".git/config"))?;
    }
    Ok(())
}

// ---------------- putting it in place ----------------

/// Whether a restore waits for the next start.
pub fn is_ready(state: &Path) -> bool {
    state.join(WORK).join(READY).is_file()
}

pub fn last(state: &Path) -> Option<Last> {
    serde_json::from_slice(&std::fs::read(state.join(LAST)).ok()?).ok()
}

pub fn put_last(state: &Path, last: &Last) -> Result<()> {
    let to = state.join(LAST);
    let part = with_suffix(&to, ".part");
    let _ = std::fs::remove_file(&part);
    backup::write_new_private(&part, &serde_json::to_vec(last)?)?;
    std::fs::rename(&part, &to)?;
    Ok(())
}

/// Carry out the restore that waits, if there is one. Call this before anything opens the
/// databases. It is tried once: a restore that was cut off is reported, never started again.
pub fn apply(state: &Path) -> Option<Last> {
    let dir = state.join(WORK);
    let (ready, running) = (dir.join(READY), dir.join(RUNNING));
    let cut = running.is_file();
    if cut {
        let _ = std::fs::remove_file(&ready);
    } else {
        if !ready.is_file() {
            return None;
        }
        if let Err(e) = std::fs::rename(&ready, &running) {
            eprintln!("the restore was not started: {e}");
            return None;
        }
    }
    let job = std::fs::read(&running)
        .ok()
        .and_then(|b| serde_json::from_slice::<Job>(&b).ok());
    let mut out = Last {
        at: crate::now(),
        ..Default::default()
    };
    match &job {
        Some(job) => {
            out.name = job.name.clone();
            out.parts = job.parts.clone();
            out.keys_lost = job.keys_lost;
            out.account = job.account.clone();
            if cut {
                out.error = "it was cut off before it was done. Restore the backup again".into();
            } else {
                match carry_out(state, job, &mut out) {
                    Ok(()) => out.ok = true,
                    Err(e) => out.error = format!("{e:#}"),
                }
            }
            forget(state, &job.id);
        }
        None => out.error = "what to restore could not be read".into(),
    }
    let _ = std::fs::remove_file(&running);
    if let Err(e) = put_last(state, &out) {
        eprintln!("how the restore went was not recorded: {e}");
    }
    Some(out)
}

fn carry_out(state: &Path, job: &Job, out: &mut Last) -> Result<()> {
    let new = state.join(WORK).join(&job.id).join("new");
    let stamp = backup::utc_stamp(crate::now());
    let kept = state.join(KEPT).join(&stamp);
    std::fs::create_dir_all(&kept)?;
    backup::make_private_dir(&state.join(KEPT))?;
    let databases = [Part::Settings, Part::Mnemo]
        .iter()
        .any(|p| job.parts.contains(p));
    if databases && state.join(DB_FILE).is_file() {
        let to = state.join(backup::BACKUP_DIR);
        std::fs::create_dir_all(&to)?;
        backup::make_private_dir(&to)?;
        let copy = backup::unique(&to.join(format!("memora-{stamp}-pre-restore.db")));
        let made = backup::create(state, Some(&copy), backup::DEFAULT_KEEP, false)
            .context("nothing was changed: the databases could not be copied first")?;
        if let Some(w) = made["warnings"].as_array().and_then(|w| w.first()) {
            bail!(
                "nothing was changed: {}",
                w.as_str().unwrap_or("copy failed")
            );
        }
        out.copy = copy.file_name().map(|n| n.to_string_lossy().into());
    }
    if job.parts.contains(&Part::Settings) {
        swap(&new.join(DB_FILE), &state.join(DB_FILE))?;
    }
    if job.parts.contains(&Part::Mnemo) {
        swap(&new.join(assistant::FILE), &state.join(assistant::FILE))?;
        // Opened once here, so the parts of the server that open it all at once find it ready.
        drop(assistant::Store::open(state).map_err(anyhow::Error::msg)?);
        let (from, to) = (new.join(UPLOADS), state.join(UPLOADS));
        if to.exists() {
            carry(&to, &kept.join(UPLOADS))?;
        }
        if from.exists() {
            carry(&from, &to)?;
        }
    }
    backup::fsync_dir(state);
    if let Some(vault) = &job.vault {
        if job.parts.contains(&Part::Notes) {
            let from = job.from.as_deref().context("the backup holds no notes")?;
            put_notes(&mut open_zip(from)?, vault, job.how, &kept, &mut out.notes)?;
        }
        if job.parts.contains(&Part::History) {
            let git_dir = vault.join(".git");
            if git_dir.exists() {
                carry(&git_dir, &kept.join("history.git"))?;
            }
            carry(&new.join("history/.git"), &git_dir)?;
            // The files are ahead of the history that just came back; keep them that way.
            let _ = git(&["reset", "-q"], vault);
        }
        out.commit = git_wanted(vault);
        forget_known(state, vault);
    }
    // Goes only when nothing was put in it.
    if std::fs::remove_dir(&kept).is_err() {
        out.kept = Some(kept.to_string_lossy().into());
        prune_kept(state);
    }
    Ok(())
}

fn git_wanted(vault: &Path) -> bool {
    vault.join(".git").exists()
}

/// The restored notes are not a surprise from outside: what is there now is what is known.
fn forget_known(state: &Path, vault: &Path) {
    let gone = Db::open(state).and_then(|db| {
        db.write(|tx| {
            let v = crate::settings::configured_vault(tx)?
                .unwrap_or_else(|| vault.to_string_lossy().into());
            tx.execute("DELETE FROM vault_known WHERE vault = ?1", [&v])?;
            tx.execute("DELETE FROM vault_known_base WHERE vault = ?1", [&v])?;
            Ok(())
        })
    });
    if let Err(e) = gone {
        eprintln!("the restored notes may be listed as changed outside Memora: {e}");
    }
}

/// Put a database in the place of another. The old one's log must not be read into it.
fn swap(from: &Path, to: &Path) -> Result<()> {
    for s in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(with_suffix(to, s));
    }
    std::fs::rename(from, to).with_context(|| format!("putting {} in place", to.display()))
}

/// Move a file or folder, also to another disk.
fn carry(from: &Path, to: &Path) -> Result<()> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let what = || format!("moving {} to {}", from.display(), to.display());
    if from.is_file() {
        std::fs::copy(from, to).with_context(what)?;
        std::fs::remove_file(from).with_context(what)?;
        return Ok(());
    }
    for e in walkdir::WalkDir::new(from).follow_links(false) {
        let e = e?;
        let at = to.join(e.path().strip_prefix(from)?);
        if e.file_type().is_dir() {
            std::fs::create_dir_all(&at).with_context(what)?;
        } else if e.file_type().is_file() {
            std::fs::copy(e.path(), &at).with_context(what)?;
        }
    }
    std::fs::remove_dir_all(from).with_context(what)
}

/// Whether the file at `path` is `size` long and has the checksum `crc`.
fn same_file(path: &Path, size: u64, crc: u32) -> std::io::Result<bool> {
    let mut f = File::open(path)?;
    if f.metadata()?.len() != size {
        return Ok(false);
    }
    let mut sum = crc32fast::Hasher::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(sum.finalize() == crc);
        }
        sum.update(&buf[..n]);
    }
}

/// Make the folder `rel` below `root`, never through a link. `false` when something is in
/// the way.
fn folder(root: &Path, rel: &Path) -> std::io::Result<bool> {
    let mut at = root.to_path_buf();
    for c in rel.components() {
        at.push(c);
        match at.symlink_metadata() {
            Ok(m) if m.is_dir() => {}
            Ok(_) => return Ok(false),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::fs::create_dir(&at)?,
            Err(e) => return Err(e),
        }
    }
    Ok(true)
}

fn put_notes(
    zip: &mut ZipArchive<BufReader<File>>,
    vault: &Path,
    how: Notes,
    kept: &Path,
    n: &mut Counts,
) -> Result<()> {
    let root = vault.canonicalize()?;
    let kept = kept.join("notes");
    let mut listed = HashSet::new();
    for i in 0..zip.len() {
        let mut f = zip.by_index(i)?;
        let Some(Item::Note(rel)) = Item::of(&f.name()?) else {
            continue;
        };
        let to = root.join(&rel);
        listed.insert(to.clone());
        let parent = Path::new(&rel).parent().unwrap_or(Path::new(""));
        if !folder(&root, parent)? {
            n.skipped += 1;
            continue;
        }
        let there = match to.symlink_metadata() {
            Ok(m) if m.is_file() => true,
            Ok(_) => {
                n.skipped += 1;
                continue;
            }
            Err(_) => false,
        };
        if there {
            if same_file(&to, f.size(), f.crc32())? {
                n.same += 1;
                continue;
            }
            if how == Notes::Add {
                n.left += 1;
                continue;
            }
        }
        let name = to.file_name().unwrap_or_default().to_string_lossy();
        let part = to.with_file_name(format!(".{:.80}.restore", name));
        let written = (|| -> Result<()> {
            let mut out = File::create(&part)?;
            std::io::copy(&mut f, &mut out)?;
            out.flush()?;
            if there {
                carry(&to, &kept.join(&rel))?;
            }
            std::fs::rename(&part, &to)?;
            Ok(())
        })();
        if let Err(e) = written {
            let _ = std::fs::remove_file(&part);
            return Err(e.context(format!("writing {rel}")));
        }
        if there {
            n.replaced += 1;
        } else {
            n.added += 1;
        }
    }
    if how == Notes::Exact {
        let mut folders = Vec::new();
        let walk = walkdir::WalkDir::new(&root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| e.depth() != 1 || e.file_name() != ".git");
        let mut extra = Vec::new();
        for e in walk {
            let e = e?;
            if e.file_type().is_dir() {
                folders.push(e.path().to_path_buf());
            } else if e.file_type().is_file() && !listed.contains(e.path()) {
                extra.push(e.path().to_path_buf());
            }
        }
        for p in extra {
            carry(&p, &kept.join(p.strip_prefix(&root)?))?;
            n.moved += 1;
        }
        // Folders that are empty now; the deepest come last in the walk.
        for d in folders.iter().rev().filter(|d| **d != root) {
            let _ = std::fs::remove_dir(d);
        }
    }
    Ok(())
}

/// Only the newest [`KEPT_MAX`] restores keep what they replaced.
fn prune_kept(state: &Path) {
    let mut all: Vec<PathBuf> = std::fs::read_dir(state.join(KEPT))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    all.sort();
    for old in all.iter().rev().skip(KEPT_MAX) {
        let _ = std::fs::remove_dir_all(old);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;
    use zip::{AesMode, ZipWriter};

    struct Dirs(PathBuf);

    impl Dirs {
        fn new(tag: &str) -> Self {
            let d = std::env::temp_dir().join(format!("memora-rs-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            for sub in ["old", "here", "vault/Plan"] {
                std::fs::create_dir_all(d.join(sub)).unwrap();
            }
            Self(d)
        }
        fn at(&self, p: &str) -> PathBuf {
            self.0.join(p)
        }
        fn read(&self, p: &str) -> String {
            std::fs::read_to_string(self.at(p)).unwrap_or_else(|_| "(none)".into())
        }
    }

    impl Drop for Dirs {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A server's state: its owner, realm, a provider with a sealed key and a chat.
    fn server(state: &Path, owner: &str, realm: &str, key: &str, vault: Option<&Path>) {
        let db = Db::open(state).unwrap();
        db.write(|tx| {
            crate::owner::set_owner(tx, owner, "$argon2id$x", 1)?;
            tx.execute("UPDATE settings SET realm = ?1", [realm])?;
            if let Some(v) = vault {
                crate::settings::set_vault(tx, Some(&v.to_string_lossy()), 1)?;
            }
            let port = if vault.is_some() { "8111" } else { "8222" };
            crate::config::set(tx, "MEMORA_PORT", Some(port), 1)?;
            Ok(())
        })
        .unwrap();
        let sealed = secrets::seal(state, key).unwrap();
        let s = assistant::Store::open(state).unwrap();
        s.save_provider(
            "p",
            "openai",
            "P",
            "https://x",
            "chat",
            Some((&sealed, key)),
            true,
            1,
        )
        .unwrap();
    }

    fn provider_key(state: &Path) -> Option<String> {
        let c = backup::raw_conn(&state.join(assistant::FILE)).unwrap();
        let v: String = c
            .query_row("SELECT api_key FROM providers", [], |r| r.get(0))
            .unwrap();
        secrets::open(state, &v)
    }

    /// A backup of `state` with two notes; locked when there is a password.
    fn zip_of(d: &Dirs, lock: Option<&str>) -> PathBuf {
        let old = d.at("old");
        let db = d.at("memora-20260102-030405.db");
        backup::create(&old, Some(&db), 1, false).unwrap();
        let mut plain = Vec::new();
        let mut z = ZipWriter::new(std::io::Cursor::new(&mut plain));
        let o = SimpleFileOptions::default();
        let mut put = |n: &str, b: &[u8]| {
            z.start_file(n, o).unwrap();
            z.write_all(b).unwrap();
        };
        put(
            "database/memora-20260102-030405.db",
            &std::fs::read(&db).unwrap(),
        );
        put(
            "database/memora-20260102-030405.mnemo.sqlite3",
            &std::fs::read(sidecar(&db, MNEMO_SUFFIX)).unwrap(),
        );
        put("database/assistant-uploads/a.png", b"pic");
        put("vault/Plan/A.md", b"old A");
        put("vault/B.md", b"only in the backup");
        put("vault/../evil.md", b"no");
        put("vault/.git/hooks/post-commit", b"no");
        if lock.is_some() {
            put(SEAL_FILE, &std::fs::read(old.join(SEAL_FILE)).unwrap());
        }
        z.finish().unwrap();
        let to = d.at("backup.zip");
        let Some(pw) = lock else {
            std::fs::write(&to, plain).unwrap();
            return to;
        };
        let mut z = ZipWriter::new(File::create(&to).unwrap());
        let o = o.with_aes_encryption(AesMode::Aes256, pw);
        z.start_file(LOCKED, o).unwrap();
        z.write_all(&plain).unwrap();
        z.finish().unwrap();
        to
    }

    #[test]
    fn a_locked_backup_from_another_server_comes_back_whole() {
        let d = Dirs::new("whole");
        let (here, vault) = (d.at("here"), d.at("vault"));
        server(&d.at("old"), "ann", "Old home", "sk-old", None);
        server(&here, "bob", "New home", "sk-new", Some(&vault));
        std::fs::write(vault.join("Plan/A.md"), "new A").unwrap();
        std::fs::write(vault.join("C.md"), "only here").unwrap();
        let file = zip_of(&d, Some("a long password"));
        let (id, _) = begin(&here).unwrap();
        let open = |pw| look(&here, &id, &file, "backup.zip", pw);
        assert!(matches!(open(None), Err(Refused::Locked(_))));
        assert!(matches!(open(Some("wrong")), Err(Refused::Password)));
        let l = open(Some("a long password")).unwrap();
        assert_eq!((l.account.as_deref(), l.notes), (Some("ann"), 2));
        assert_eq!((l.keys, l.keys_open), (1, 1));
        assert_eq!(l.made, Some(1_767_323_045));
        let want = |how, keep_account| Want {
            parts: vec![Part::Settings, Part::Mnemo, Part::Notes],
            how,
            keep_account,
        };
        assert!(stage(&here, &id, &want(Notes::Add, true), None).is_err());
        stage(&here, &id, &want(Notes::Exact, false), Some(&vault)).unwrap();
        // Nothing has changed until it is applied.
        assert_eq!(d.read("vault/Plan/A.md"), "new A");
        let r = apply(&here).unwrap();
        assert!(r.ok, "{}", r.error);
        assert_eq!((r.notes.added, r.notes.replaced, r.notes.moved), (1, 1, 1));
        assert_eq!(d.read("vault/Plan/A.md"), "old A");
        assert_eq!(d.read("vault/B.md"), "only in the backup");
        assert!(!vault.join("C.md").exists() && !d.at("evil.md").exists());
        assert!(!vault.join(".git").exists());
        let kept = PathBuf::from(r.kept.unwrap());
        assert_eq!(
            std::fs::read_to_string(kept.join("notes/C.md")).unwrap(),
            "only here"
        );
        assert_eq!(
            std::fs::read_to_string(kept.join("notes/Plan/A.md")).unwrap(),
            "new A"
        );
        // The old key opens with this server's own seal.
        assert_eq!(provider_key(&here).as_deref(), Some("sk-old"));
        assert!(here.join(UPLOADS).join("a.png").is_file());
        let db = Db::open(&here).unwrap();
        db.read(|c| {
            assert_eq!(crate::owner::owner_name(c)?.as_deref(), Some("ann"));
            assert_eq!(crate::settings::get(c)?.realm, "Old home");
            // What belongs to this server stayed.
            assert_eq!(
                crate::config::get(c, "MEMORA_PORT")?.as_deref(),
                Some("8111")
            );
            let v = crate::settings::configured_vault(c)?;
            assert_eq!(v.as_deref(), Some(&*vault.to_string_lossy()));
            Ok(())
        })
        .unwrap();
        // What it replaced can be restored in turn, and it is done only once.
        let copy = here.join(backup::BACKUP_DIR).join(r.copy.unwrap());
        assert!(sidecar(&copy, MNEMO_SUFFIX).is_file());
        assert!(apply(&here).is_none());
        assert!(work(&here, &id).is_none());
        assert!(last(&here).unwrap().ok);
    }

    #[test]
    fn missing_notes_come_back_and_the_account_can_stay() {
        let d = Dirs::new("add");
        let (here, vault) = (d.at("here"), d.at("vault"));
        server(&d.at("old"), "ann", "Old home", "sk-old", None);
        server(&here, "bob", "New home", "sk-new", Some(&vault));
        std::fs::write(vault.join("Plan/A.md"), "new A").unwrap();
        let file = zip_of(&d, None);
        let (id, _) = begin(&here).unwrap();
        let l = look(&here, &id, &file, "backup.zip", None).unwrap();
        // Without the other server's seal its keys stay shut.
        assert_eq!((l.keys, l.keys_open), (1, 0));
        let want = Want {
            parts: vec![Part::Settings, Part::Notes],
            how: Notes::Add,
            keep_account: true,
        };
        stage(&here, &id, &want, Some(&vault)).unwrap();
        let r = apply(&here).unwrap();
        assert!(r.ok, "{}", r.error);
        assert_eq!((r.notes.added, r.notes.left, r.account), (1, 1, None));
        assert_eq!(d.read("vault/Plan/A.md"), "new A");
        let db = Db::open(&here).unwrap();
        db.read(|c| {
            assert_eq!(crate::owner::owner_name(c)?.as_deref(), Some("bob"));
            assert_eq!(crate::settings::get(c)?.realm, "Old home");
            Ok(())
        })
        .unwrap();
        // Mnemo was not picked, so it is as it was.
        assert_eq!(provider_key(&here).as_deref(), Some("sk-new"));
    }

    #[test]
    fn a_restore_that_was_cut_off_is_reported_and_not_repeated() {
        let d = Dirs::new("cut");
        let here = d.at("here");
        std::fs::create_dir_all(here.join(WORK)).unwrap();
        std::fs::write(here.join(WORK).join(RUNNING), "{}").unwrap();
        assert!(!apply(&here).unwrap().ok);
        assert!(apply(&here).is_none());
    }

    #[test]
    fn only_paths_inside_are_taken() {
        for bad in [
            "vault/../x.md",
            "vault//x.md",
            "vault/a/../../x",
            "vault/.git/config",
            "vault/sub/.GIT/config",
            "database/assistant-uploads/../memora.db",
            "database/x/y.db",
            "/etc/passwd",
            "vault/",
            "notes/x.md",
        ] {
            assert_eq!(Item::of(bad), None, "{bad}");
        }
        assert_eq!(
            Item::of("vault/a b/.x.md"),
            Some(Item::Note("a b/.x.md".into()))
        );
        assert_eq!(Item::of("memora-1.mnemo.sqlite3"), Some(Item::Mnemo));
    }
}
