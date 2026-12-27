//! Automatic backups: on the owner's schedule, one zip with everything goes to a folder they
//! picked, on another drive if they are careful. It holds both databases, the vault's files
//! and, as a git bundle, the vault's version history. The key seal, which opens the stored keys,
//! only goes in when the backups are locked: then all of it is encrypted (AES-256) with a
//! password the owner chose, and what is left to read is a note on restoring and the sizes.
//!
//! The folder is recognised by a small marker file put there when it is chosen. When the marker
//! is missing (the drive is not connected, so its mount point is an empty folder on this disk)
//! nothing is written. A zip is written under a temporary name, read back whole, and only then
//! gets its own name and pushes out the oldest ones. Only files this very plan made are ever
//! deleted.
//!
//! Browser session only; changing the plan takes the password, since it decides where every
//! note is copied to.
//!
//! * `GET /api/backups/auto` -> the plan, how the last one went, and the files there
//! * `POST /api/backups/auto` `{current, enabled, folder, cadence, settings, mnemo, vault,
//!   history, keep_by, keep, lock}`; `keep_by` is `count`, `days` or `always`; `lock` is the
//!   password of the backups, `""` for none, left out for as it is
//! * `POST /api/backups/auto/delete` `{name, current}` -> deletes that file
//! * `POST /api/backups/auto/run` -> starts one now
//! * `GET /api/backups/auto/holds?name=…` -> `{parts}` of one of the files there
//! * `POST /api/backups/auto/keep` `{name, on}` -> that file stays until the owner deletes it
//! * `GET /api/backups/parts` -> `{parts}` as they would go in now
//!
//! A backup made by hand is the same file with the same choices, but for when; it goes to
//! `state/backups` (see [`crate::backups`]):
//!
//! * `POST /api/backups/make` `{settings, mnemo, vault, history, days, lock}` -> starts one;
//!   `days` is how long it stays, none for until the owner deletes it

use axum::{
    extract::{DefaultBodyLimit, Query, State},
    http::HeaderMap,
    response::{IntoResponse, Json, Response},
    routing::{get, post},
    Extension, Router,
};
use memora_state::backup::{self, sidecar, MNEMO_SUFFIX};
use memora_state::cadence::{Cadence, Every};
use memora_state::restore::{self, About, Item, Part, PartSize};
use memora_state::Db;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::api::{act, bad};
use crate::backups::confirm_owner;
use crate::review::{failed, owner_acts, owner_only};
use crate::{ApiKeyCaller, AppState};

const MARKER: &str = ".memora-backups";
const LOOK_EVERY: Duration = Duration::from_secs(30);
/// Waits before a failed backup is tried again, then the schedule goes on.
const RETRY_AFTER: [i64; 3] = [600, 3600, 4 * 3600];
const KEEP_MAX: usize = 365;
const DAYS_MAX: usize = 3650;
const BODY_LIMIT: usize = 16 * 1024;
/// A zip can be tried against many passwords fast, so it takes a longer one than an account.
const LOCK_MIN: usize = 12;
const LOCK_MAX: usize = 256;

const RESTORE: &str = "\
A Memora backup.

To restore it, open Memora and go to Settings, Backups, Restore. Pick this file, choose what to
bring back and confirm. In a terminal on the server, with Memora stopped, the same is:

    memora-cli db restore <this file>

What is in it:

database/        Memora's databases: settings, agents and keys, and Mnemo's chats
vault/           your notes and files, as they are in the notes folder. They open without Memora
history.bundle   every earlier version of your notes (only if the vault keeps them); a git
                 bundle: git clone history.bundle
";

const RESTORE_LOCKED: &str = "\
A Memora backup, locked with a password.

To restore it, open Memora and go to Settings, Backups, Restore. Pick this file, enter its
password, choose what to bring back and confirm. In a terminal on the server, with Memora
stopped, the same is:

    memora-cli db restore <this file>

Without Memora: backup.zip in here holds everything, encrypted with AES-256. Any program that
opens such zip files (7-Zip, for example) opens it with the password. Your notes are in its
vault folder. Nobody can open it without the password, the makers of Memora included.
";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub enabled: bool,
    /// Absolute path on the server.
    pub folder: String,
    /// What the marker in the folder says.
    pub mark: String,
    /// In every file name, so two Memoras can share a folder and each cleans up its own.
    pub tag: String,
    pub cadence: Cadence,
    #[serde(default)]
    pub keep_by: KeepBy,
    /// How many files, or how many days.
    pub keep: usize,
    /// Files the owner keeps for good: they are not counted and never pushed out.
    #[serde(default)]
    pub pinned: Vec<String>,
    #[serde(flatten)]
    pub what: What,
    /// The password that locks the backups, sealed; none leaves them open.
    #[serde(default)]
    pub lock: Option<String>,
    #[serde(default)]
    pub next_run: Option<i64>,
    /// Failed tries since the last good one.
    #[serde(default)]
    pub failures: usize,
    #[serde(default)]
    pub last: Option<Last>,
}

/// What goes in. The first two were always in until they could be left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct What {
    #[serde(default = "yes")]
    pub settings: bool,
    #[serde(default = "yes")]
    pub mnemo: bool,
    /// The notes and files.
    pub vault: bool,
    /// Their earlier versions.
    pub history: bool,
}

fn yes() -> bool {
    true
}

impl What {
    /// What a request asks for, over what there was; something has to go in.
    fn read(b: &Value, before: Option<What>) -> Result<Self, String> {
        let flag = |k: &str, d: Option<bool>| {
            b.get(k)
                .and_then(Value::as_bool)
                .or(d)
                .unwrap_or(before.is_none())
        };
        let w = Self {
            settings: flag("settings", before.map(|w| w.settings)),
            mnemo: flag("mnemo", before.map(|w| w.mnemo)),
            vault: flag("vault", before.map(|w| w.vault)),
            history: flag("history", before.map(|w| w.history)),
        };
        if w.settings || w.mnemo || w.vault || w.history {
            Ok(w)
        } else {
            Err("choose what goes in".into())
        }
    }
}

/// Which files stay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeepBy {
    /// The newest so many.
    #[default]
    Count,
    /// Each for so many days; the newest one always.
    Days,
    /// All, until the owner deletes them.
    Always,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Last {
    pub at: i64,
    pub ok: bool,
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub error: String,
    /// What was left out of a good one.
    #[serde(default)]
    pub warnings: Vec<String>,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/backups/auto", get(h_get).post(h_set))
        .route("/api/backups/auto/run", post(h_run))
        .route("/api/backups/auto/holds", get(h_holds))
        .route("/api/backups/auto/keep", post(h_keep))
        .route("/api/backups/auto/delete", post(h_delete))
        .route("/api/backups/make", post(h_make))
        .route("/api/backups/parts", get(h_parts))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
}

fn load(db: &Db) -> Option<Plan> {
    let text = db
        .read(|c| Ok(memora_state::settings::backup_plan(c)))
        .ok()??;
    serde_json::from_str(&text).ok()
}

/// Change the stored plan in one transaction, so a finished backup and an edit of the plan
/// cannot undo each other. `None` from `f` leaves it alone.
fn change(db: &Db, f: impl FnOnce(Option<Plan>) -> Option<Plan>) -> memora_state::Result<()> {
    db.write(|tx| {
        let now =
            memora_state::settings::backup_plan(tx).and_then(|t| serde_json::from_str(&t).ok());
        match f(now) {
            Some(p) => {
                let text = serde_json::to_string(&p)
                    .map_err(|_| memora_state::Error::invalid("plan", "a backup plan"))?;
                memora_state::settings::set_backup_plan(tx, &text)
            }
            None => Ok(()),
        }
    })
}

static RUNNING: AtomicBool = AtomicBool::new(false);

/// One backup at a time; released when dropped, a panic included.
pub(crate) struct Turn;

impl Turn {
    pub(crate) fn take() -> Option<Self> {
        (!RUNNING.swap(true, Ordering::SeqCst)).then_some(Self)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::SeqCst);
    }
}

pub fn spawn(st: &AppState) {
    let st = st.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(LOOK_EVERY).await;
            let state = st.db.state_dir().to_path_buf();
            crate::blocking(move || backup::sweep(&state, memora_state::now())).await;
            let due = load(&st.db)
                .is_some_and(|p| p.enabled && p.next_run.is_some_and(|t| t <= memora_state::now()));
            if let Some(turn) = due.then(Turn::take).flatten() {
                let st = st.clone();
                crate::blocking(move || run(&st, turn)).await;
            }
        }
    });
}

/// Make one backup and note how it went.
fn run(st: &AppState, turn: Turn) {
    let Some(plan) = load(&st.db) else { return };
    let vault = st.vault_path().map(PathBuf::from);
    let began = memora_state::now();
    let last = as_last(began, make_planned(st, &plan, vault.as_deref()));
    let ok = last.ok;
    let (failure, file) = (last.error.clone(), last.file.clone());
    let saved = change(&st.db, |p| {
        let mut p = p?;
        let now = memora_state::now();
        let next = p.cadence.next_after(now).ok();
        p.failures = if ok { 0 } else { p.failures + 1 };
        // Try a failed one again soon, unless the next regular one comes first.
        let again = RETRY_AFTER
            .get(p.failures.wrapping_sub(1))
            .map(|wait| now + wait);
        p.next_run = match (next, again) {
            (Some(n), Some(a)) => Some(n.min(a)),
            (n, a) => n.or(a),
        };
        p.last = Some(last);
        Some(p)
    });
    if let Err(e) = saved {
        tracing::warn!("how the backup went was not recorded: {e}");
    }
    let item = |event| crate::happened::Item::new(event).page("/settings/backups");
    crate::happened::tell(if ok {
        item("backup.done").named(&file)
    } else {
        item("backup.failed").because(&failure)
    });
    drop(turn);
    memora_core::events::hub().publish(json!({"type": "auto_backup", "ok": ok}));
}

struct Made {
    file: String,
    size: u64,
    warnings: Vec<String>,
}

/// A file or folder removed when dropped, unless it was moved away before.
struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn marked(folder: &Path, mark: &str) -> bool {
    std::fs::read_to_string(folder.join(MARKER)).is_ok_and(|t| t.trim() == mark)
}

/// How it went, for the owner.
fn as_last(at: i64, made: anyhow::Result<Made>) -> Last {
    match made {
        Ok(m) => Last {
            at,
            ok: true,
            file: m.file,
            size: m.size,
            error: String::new(),
            warnings: m.warnings,
        },
        Err(e) => {
            tracing::warn!("a backup failed: {e:#}");
            Last {
                at,
                ok: false,
                file: String::new(),
                size: 0,
                error: format!("{e:#}"),
                warnings: Vec::new(),
            }
        }
    }
}

fn make_planned(st: &AppState, plan: &Plan, vault: Option<&Path>) -> anyhow::Result<Made> {
    let folder = Path::new(&plan.folder);
    if !marked(folder, &plan.mark) {
        anyhow::bail!(
            "{} is not the folder that was set up. Is the drive connected?",
            plan.folder
        );
    }
    // The vault may have moved since the folder was chosen.
    let real = memora_state::canonical_path(folder)?;
    apart(st, &real).map_err(anyhow::Error::msg)?;
    let lock =
        match &plan.lock {
            Some(sealed) => Some(crate::secrets::open(st.db.state_dir(), sealed).ok_or_else(
                || anyhow::anyhow!("the password of the backups cannot be read; set it again"),
            )?),
            None => None,
        };
    let stamp = backup::utc_stamp(memora_state::now());
    let to = folder.join(format!("{}{stamp}.zip", prefix(plan)));
    let mut made = make(st, &to, plan.what, lock.as_deref(), vault)?;
    rotate(folder, plan, &mut made.warnings);
    Ok(made)
}

/// Write one backup to the new file `to`.
fn make(
    st: &AppState,
    to: &Path,
    what: What,
    lock: Option<&str>,
    vault: Option<&Path>,
) -> anyhow::Result<Made> {
    let folder = to.parent().unwrap_or(to);
    let name = to
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let part = Temp(folder.join(format!(".{name}.part")));
    if to.exists() {
        anyhow::bail!("{name} already exists");
    }
    let state = st.db.state_dir();
    let vault = vault.filter(|v| (what.vault || what.history) && v.is_dir());
    if vault.is_none() && !(what.settings || what.mnemo) {
        anyhow::bail!("the notes folder is not there");
    }
    // The databases are copied to the state folder first: SQLite wants a local disk.
    let work = Temp(state.join("backup-tmp"));
    let _ = std::fs::remove_dir_all(&work.0);
    std::fs::create_dir_all(&work.0)?;
    backup::make_private_dir(&work.0)?;
    let inside = work.0.canonicalize()?;
    let mut warnings: Vec<String> = Vec::new();
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    let db = inside.join(format!(
        "memora-{}.db",
        backup::utc_stamp(memora_state::now())
    ));
    let copies = [
        (what.settings, state.join(memora_state::DB_FILE), db.clone()),
        (
            what.mnemo,
            state.join(memora_state::assistant::FILE),
            sidecar(&db, MNEMO_SUFFIX),
        ),
    ];
    for (_, from, to) in copies.iter().filter(|(on, from, _)| *on && from.is_file()) {
        backup::copy_db(from, to)?;
        let n = to.file_name().unwrap_or_default().to_string_lossy();
        files.push((format!("database/{n}"), to.clone()));
    }
    if what.mnemo {
        gather(
            &state.join(restore::UPLOADS),
            "database/assistant-uploads",
            &mut files,
        )?;
    }
    let seal = state.join(backup::SEAL_FILE);
    if lock.is_some() && (what.settings || what.mnemo) && seal.is_file() {
        files.push((backup::SEAL_FILE.into(), seal));
    }
    if let Some(v) = vault {
        if what.vault {
            gather(v, "vault", &mut files)?;
        }
        if what.history {
            match bundle(v, &inside) {
                Ok(Some(b)) => files.push(("history.bundle".into(), b)),
                Ok(None) if !(what.settings || what.mnemo || what.vault) => {
                    anyhow::bail!(
                        "your notes keep no earlier versions, so there is nothing to back up"
                    )
                }
                Ok(None) => {}
                Err(e) => warnings.push(format!("the version history was left out: {e}")),
            }
        }
    }
    let need: u64 = files
        .iter()
        .filter_map(|(_, p)| p.metadata().ok())
        .map(|m| m.len())
        .sum();
    if let Some((free, _)) = crate::storage::disk(folder) {
        // Notes shrink in a zip, pictures do not: ask for the whole size.
        if free < need {
            anyhow::bail!(
                "not enough space on the drive: {} MB free, up to {} MB needed",
                free >> 20,
                (need >> 20) + 1
            );
        }
    }
    let written = write_zip(&part.0, &files, lock, &mut warnings)?;
    verify(&part.0, written, lock)?;
    std::fs::rename(&part.0, to)?;
    backup::fsync_dir(folder);
    Ok(Made {
        file: name,
        size: to.metadata()?.len(),
        warnings,
    })
}

/// Every regular file below `dir`, dot files too but never `.git` and never through a link.
fn gather(dir: &Path, into: &str, files: &mut Vec<(String, PathBuf)>) -> anyhow::Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    let dir = &dir.canonicalize()?;
    let walk = walkdir::WalkDir::new(dir)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| e.depth() != 1 || e.file_name() != ".git");
    for e in walk {
        let e = match e {
            Ok(e) => e,
            // Gone since the folder was listed: someone deleted it, which is fine.
            Err(e) if e.io_error().is_some_and(gone) => continue,
            Err(e) => return Err(e.into()),
        };
        if e.file_type().is_file() {
            let rel = e
                .path()
                .strip_prefix(dir)?
                .to_string_lossy()
                .replace('\\', "/");
            files.push((format!("{into}/{rel}"), e.path().to_path_buf()));
        }
    }
    Ok(())
}

fn gone(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::NotFound
}

/// The vault's git history in one file, whole even while notes are being saved. `None` when
/// the vault keeps none.
fn bundle(vault: &Path, work: &Path) -> anyhow::Result<Option<PathBuf>> {
    let store = memora_core::MemoryStore::new(vault);
    if !store.history_enabled() || !store.git(&["rev-parse", "--verify", "-q", "HEAD"]).0 {
        return Ok(None);
    }
    let to = work.join("history.bundle");
    let (ok, _) = store.git(&["bundle", "create", "-q", &to.to_string_lossy(), "--all"]);
    if !ok || !to.is_file() {
        anyhow::bail!("git could not pack it");
    }
    Ok(Some(to))
}

/// Open `path` only if it is a regular file reached without following a link anywhere on the
/// way, whoever may write to the folder meanwhile.
fn open_plain(path: &Path) -> std::io::Result<Option<File>> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path);
        let file = match file {
            Err(e) if e.raw_os_error() == Some(libc::ELOOP) => return Ok(None),
            f => f?,
        };
        let here = file.metadata()?;
        // The folders above it are real too when the resolved path is the path itself.
        let dir = path.parent().unwrap_or(path);
        let straight = dir.canonicalize()? == dir;
        let there = path.symlink_metadata()?;
        let same = (here.dev(), here.ino()) == (there.dev(), there.ino());
        Ok((here.is_file() && straight && same).then_some(file))
    }
    #[cfg(not(unix))]
    {
        let plain = path.symlink_metadata()?.is_file();
        plain.then(|| File::open(path)).transpose()
    }
}

/// Files that a zip only grows with.
fn packed(name: &str) -> bool {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "avif"
            | "zip"
            | "gz"
            | "mp4"
            | "webm"
            | "mp3"
            | "bundle"
    )
}

fn options(method: CompressionMethod) -> SimpleFileOptions {
    SimpleFileOptions::default()
        .compression_method(method)
        .large_file(true)
}

/// Write `files` to a new zip only the server's user can read; returns how many files the zip
/// itself has. With a password they all go into an encrypted zip inside it, so not even their
/// names can be read.
fn write_zip(
    to: &Path,
    files: &[(String, PathBuf)],
    lock: Option<&str>,
    warnings: &mut Vec<String>,
) -> anyhow::Result<usize> {
    let _ = std::fs::remove_file(to);
    let file = backup::new_private(to)?;
    let mut zip = ZipWriter::new(std::io::BufWriter::new(file));
    let text = if lock.is_some() {
        RESTORE_LOCKED
    } else {
        RESTORE
    };
    zip.start_file("RESTORE.txt", options(CompressionMethod::Deflated))?;
    zip.write_all(text.as_bytes())?;
    let (count, parts) = match lock {
        Some(password) => {
            let o = options(CompressionMethod::Stored)
                .with_aes_encryption(zip::AesMode::Aes256, password);
            zip.start_file(restore::LOCKED, o)?;
            let mut inner = ZipWriter::new_stream(&mut zip);
            let (_, parts) = fill(&mut inner, files, warnings)?;
            inner.finish()?;
            (1, parts)
        }
        None => fill(&mut zip, files, warnings)?,
    };
    let about = About {
        made: memora_state::now(),
        version: env!("CARGO_PKG_VERSION").into(),
        parts,
    };
    zip.start_file(restore::ABOUT, options(CompressionMethod::Deflated))?;
    zip.write_all(&serde_json::to_vec(&about)?)?;
    let file = zip.finish()?.into_inner().map_err(|e| e.into_error())?;
    file.sync_all()?;
    Ok(count + 2)
}

/// Put `files` in a zip; returns how many went in, and their sizes by part.
fn fill<W: Write + std::io::Seek>(
    zip: &mut ZipWriter<W>,
    files: &[(String, PathBuf)],
    warnings: &mut Vec<String>,
) -> anyhow::Result<(usize, Vec<PartSize>)> {
    let mut got = [(0, 0); 4];
    let mut count = 0;
    let mut lost = 0;
    for (name, path) in files {
        let mut from = match open_plain(path) {
            Ok(Some(f)) => f,
            // It became a link or something else since it was listed: not ours to follow.
            Ok(None) if name.starts_with("vault/") => continue,
            Ok(None) => anyhow::bail!("{name} is not a plain file"),
            Err(e) if gone(&e) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                lost += 1;
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        let method = if packed(name) {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        zip.start_file(name.as_str(), options(method))?;
        let size = std::io::copy(&mut from, zip)?;
        if let Some(p) = Item::of(name).and_then(|i| i.part()) {
            got[p as usize].0 += 1;
            got[p as usize].1 += size;
        }
        count += 1;
    }
    if lost > 0 {
        warnings.push(format!(
            "{lost} files in the vault may not be read by Memora and were left out"
        ));
    }
    Ok((count, sizes(got)))
}

/// Read the whole zip back; every file's checksum must match, and the password must open it.
fn verify(path: &Path, count: usize, lock: Option<&str>) -> anyhow::Result<()> {
    let mut zip = ZipArchive::new(std::io::BufReader::new(File::open(path)?))?;
    if zip.len() != count {
        anyhow::bail!("the file on the drive is not complete");
    }
    let mut buf = vec![0u8; 256 * 1024];
    for i in 0..zip.len() {
        let locked = Some(i) == zip.index_for_name(restore::LOCKED);
        let mut f = match lock.filter(|_| locked) {
            Some(password) => zip.by_index_decrypt(i, password.as_bytes())?,
            None => zip.by_index(i)?,
        };
        while f.read(&mut buf)? > 0 {}
    }
    Ok(())
}

fn prefix(plan: &Plan) -> String {
    format!("memora-backup-{}-", plan.tag)
}

/// Where the plan's backup `name` is, when there is one.
pub(crate) fn find(db: &Db, name: &str) -> Option<PathBuf> {
    let plan = load(db)?;
    existing(&plan).into_iter().find(|f| f.0 == name)?;
    Some(Path::new(&plan.folder).join(name))
}

/// The backups of this plan in its folder, newest first: (name, size, modified).
fn existing(plan: &Plan) -> Vec<(String, u64, i64)> {
    let prefix = prefix(plan);
    let ours = |n: &str| {
        n.strip_prefix(&prefix)
            .and_then(|r| r.strip_suffix(".zip"))
            .is_some_and(|s| s.len() == 15 && s.chars().all(|c| c.is_ascii_digit() || c == '-'))
    };
    let mut out: Vec<(String, u64, i64)> = std::fs::read_dir(&plan.folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let meta = e.metadata().ok().filter(|m| m.is_file() && ours(&name))?;
            let at = meta
                .modified()
                .ok()?
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?;
            Some((name, meta.len(), at.as_secs() as i64))
        })
        .collect();
    // The time is in the name, so the names sort by age.
    out.sort_by(|a, b| b.0.cmp(&a.0));
    out
}

/// Delete the files whose time has come. The newest one stays whatever its age: with the
/// backups failing for a month it is the only one left.
fn rotate(folder: &Path, plan: &Plan, warnings: &mut Vec<String>) {
    let mine = existing(plan)
        .into_iter()
        .filter(|f| !plan.pinned.contains(&f.0));
    let oldest = memora_state::now() - days(plan.keep);
    let old: Vec<String> = match plan.keep_by {
        KeepBy::Always => return,
        KeepBy::Count => mine.skip(plan.keep.max(1)).map(|f| f.0).collect(),
        KeepBy::Days => mine.skip(1).filter(|f| f.2 < oldest).map(|f| f.0).collect(),
    };
    for name in old {
        if let Err(e) = std::fs::remove_file(folder.join(&name)) {
            warnings.push(format!("the old backup {name} could not be deleted: {e}"));
        }
    }
}

fn days(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(0).saturating_mul(86_400)
}

// ---------------- what is in one ----------------

/// Files and bytes by [`Part`], without the parts there are none of.
fn sizes(got: [(u64, u64); 4]) -> Vec<PartSize> {
    Part::ALL
        .into_iter()
        .zip(got)
        .filter(|(_, (files, _))| *files > 0)
        .map(|(id, (files, size))| PartSize { id, files, size })
        .collect()
}

/// What a zip holds, from its list of files (nothing is unpacked). Sizes are as packed, so they
/// add up to the file's own; a locked one only tells them as they were before.
fn holds(path: &Path) -> anyhow::Result<Value> {
    if restore::is_locked(path) {
        let about =
            restore::about(path).ok_or_else(|| anyhow::anyhow!("it does not say what it holds"))?;
        return Ok(json!({"parts": about.parts, "locked": true}));
    }
    let mut zip = ZipArchive::new(std::io::BufReader::new(File::open(path)?))?;
    let mut got = [(0, 0); 4];
    for i in 0..zip.len() {
        let f = zip.by_index_raw(i)?;
        if let Some(p) = Item::of(&f.name()?).and_then(|i| i.part()) {
            got[p as usize].0 += 1;
            got[p as usize].1 += f.compressed_size();
        }
    }
    Ok(json!({ "parts": sizes(got) }))
}

/// The files under `dir` and their size, `.git` left out unless it is `dir` itself.
fn weigh(dir: &Path) -> (u64, u64) {
    walkdir::WalkDir::new(dir)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.depth() != 1 || e.file_name() != ".git")
        .flatten()
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| e.metadata().ok())
        .fold((0, 0), |(n, size), m| (n + 1, size + m.len()))
}

/// What would go in now, as it is on the disk.
fn parts_now(st: &AppState) -> Value {
    let state = st.db.state_dir();
    let file = |name: &str| {
        let size = state.join(name).metadata().map_or(0, |m| m.len());
        (u64::from(size > 0), size)
    };
    let pictures = weigh(&state.join(restore::UPLOADS));
    let mnemo = file(memora_state::assistant::FILE);
    let vault = st.vault_path().map(PathBuf::from);
    let notes = vault.as_deref().map_or((0, 0), weigh);
    // The numbers of the Storage page, so the two can be compared.
    let made_of = crate::store_as(st, None).storage_impl();
    let history = vault
        .as_deref()
        .map(|v| v.join(".git"))
        .filter(|g| g.is_dir())
        .map_or((0, 0), |g| weigh(&g));
    let mut parts = json!(sizes([
        file(memora_state::DB_FILE),
        (mnemo.0 + pictures.0, mnemo.1 + pictures.1),
        notes,
        history,
    ]));
    let folder = parts.as_array_mut().into_iter().flatten();
    for p in folder.filter(|p| p["id"] == "notes") {
        p["notes"] = json!({"files": made_of["notes"], "size": made_of["note_bytes"]});
        p["images"] = json!({"files": made_of["images"], "size": made_of["image_bytes"]});
    }
    json!({ "parts": parts })
}

// ---------------- the owner's page ----------------

#[cfg(unix)]
fn device(p: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    p.metadata().ok().map(|m| m.dev())
}

#[cfg(not(unix))]
fn device(_p: &Path) -> Option<u64> {
    None
}

/// The files of a plan, each with when it goes: the time of the run that pushes it out, or
/// nothing for one kept for good and while the plan is off.
fn files_json(p: &Plan) -> Value {
    if p.keep_by != KeepBy::Count {
        let runs = p.enabled && p.keep_by == KeepBy::Days;
        return existing(p)
            .into_iter()
            .map(|(name, size, made)| {
                let pinned = p.pinned.contains(&name);
                let until = (runs && !pinned).then(|| made + days(p.keep));
                json!({"name": name, "size": size, "at": made, "pinned": pinned, "until": until})
            })
            .collect();
    }
    let mut runs = Vec::new();
    let mut at = p.next_run.filter(|_| p.enabled);
    let mut newer = 0;
    existing(p)
        .into_iter()
        .map(|(name, size, made)| {
            let pinned = p.pinned.contains(&name);
            let mut until = None;
            if !pinned {
                // Pushed out by the run after `keep` newer ones.
                let nth = p.keep.max(1).saturating_sub(newer).max(1);
                newer += 1;
                while let (true, Some(t)) = (runs.len() < nth, at) {
                    runs.push(t);
                    at = p.cadence.next_after(t).ok();
                }
                until = runs.get(nth - 1).copied();
            }
            json!({"name": name, "size": size, "at": made, "pinned": pinned, "until": until})
        })
        .collect()
}

fn view(st: &AppState) -> Value {
    let plan = load(&st.db);
    let vault = st.vault_path();
    let mut v = json!({
        "plan": plan,
        "running": RUNNING.load(Ordering::SeqCst),
        "has_vault": vault.is_some(),
        "has_history": vault.as_deref().is_some_and(|v| Path::new(v).join(".git").exists()),
        "keep_max": KEEP_MAX,
    });
    // It is in no backup, and the owner is told to keep a copy of it.
    let seal = st.db.state_dir().join(backup::SEAL_FILE);
    if seal.is_file() {
        v["key_seal"] = json!(seal.to_string_lossy());
    }
    if let Some(p) = &plan {
        // Whether there is a password, never the password.
        v["locked"] = json!(p.lock.is_some());
        if let Some(o) = v["plan"].as_object_mut() {
            o.remove("lock");
        }
        let folder = Path::new(&p.folder);
        v["connected"] = json!(marked(folder, &p.mark));
        // Both would go with one broken disk. Unknown on systems that do not say.
        let home = vault.as_deref().map(Path::new).unwrap_or(st.db.state_dir());
        v["same_disk"] = json!(device(folder).is_some() && device(folder) == device(home));
        v["files"] = files_json(p);
    }
    v
}

/// Check the folder the owner picked and put the marker in it; returns its path and mark.
fn choose(st: &AppState, asked: &str, before: Option<&Plan>) -> Result<(String, String), String> {
    if !memora_state::is_absolute_path(asked) || asked.len() > 4096 || asked.contains('\0') {
        return Err(
            "enter the whole path of a folder on the server, such as /mnt/usb/memora".into(),
        );
    }
    let folder = memora_state::canonical_path(Path::new(asked)).map_err(|_| {
        "there is no such folder on the server. Create it there first, and check that the drive is connected"
            .to_string()
    })?;
    if !folder.is_dir() {
        return Err("this is a file, not a folder".into());
    }
    apart(st, &folder)?;
    let path = folder.to_string_lossy().to_string();
    if let Some(p) = before.filter(|p| p.folder == path && marked(&folder, &p.mark)) {
        return Ok((path, p.mark.clone()));
    }
    // A folder another plan marked keeps its mark; the files in it are told apart by their tag.
    let old = std::fs::read_to_string(folder.join(MARKER))
        .map(|t| t.trim().to_string())
        .ok()
        .filter(|t| {
            t.len() == 66 && t.starts_with("b_") && t[2..].chars().all(|c| c.is_ascii_hexdigit())
        });
    if let Some(mark) = old {
        let probe = folder.join(format!("{MARKER}-test"));
        let ok = backup::create_private(&probe).is_ok();
        let _ = std::fs::remove_file(&probe);
        return if ok {
            Ok((path, mark))
        } else {
            Err(no_write(&path))
        };
    }
    let mark = memora_gateway::random_token("b");
    let _ = std::fs::remove_file(folder.join(MARKER));
    backup::write_new_private(&folder.join(MARKER), mark.as_bytes())
        .map_err(|_| no_write(&path))?;
    Ok((path, mark))
}

/// The folder is neither in nor around the vault or Memora's own data: a backup would hold the
/// ones before it, or land among the notes.
fn apart(st: &AppState, folder: &Path) -> Result<(), String> {
    let meets = |other: &Path| {
        memora_state::canonical_path(other)
            .is_ok_and(|o| folder.starts_with(&o) || o.starts_with(folder))
    };
    if st.vault_path().is_some_and(|v| meets(Path::new(&v))) || meets(st.db.state_dir()) {
        return Err(
            "choose a folder outside the vault and Memora's own data, not around them either"
                .into(),
        );
    }
    Ok(())
}

fn no_write(path: &str) -> String {
    format!(
        "Memora may not write to {path}. Give its user the right to; a systemd service also needs the folder in ReadWritePaths, and a container needs it mounted"
    )
}

/// The password in a request: none for as it is, empty for no password.
fn new_lock(b: &Value) -> Result<Option<String>, String> {
    let Some(l) = b.get("lock").and_then(Value::as_str) else {
        return Ok(None);
    };
    if !l.is_empty() && (l.chars().count() < LOCK_MIN || l.len() > LOCK_MAX) {
        return Err(format!(
            "the password of the backups takes at least {LOCK_MIN} characters"
        ));
    }
    Ok(Some(l.to_string()))
}

fn set(st: &AppState, b: &Value) -> Result<(), String> {
    let before = load(&st.db);
    let enabled = b.get("enabled").and_then(Value::as_bool).unwrap_or(true);
    let what = What::read(b, before.as_ref().map(|p| p.what))?;
    let keep_by = match b.get("keep_by") {
        None => before.as_ref().map(|p| p.keep_by).unwrap_or_default(),
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|_| "keep_by: count, days or always".to_string())?,
    };
    let most = if keep_by == KeepBy::Count {
        KEEP_MAX
    } else {
        DAYS_MAX
    };
    let cadence = match (b.get("cadence"), &before) {
        (Some(c), _) => serde_json::from_value::<Cadence>(c.clone())
            .map_err(|_| "cadence: when it runs".to_string())?,
        (None, Some(p)) => p.cadence.clone(),
        (None, None) => Cadence {
            every: Every::Day,
            days: Vec::new(),
            at: 180,
            tz: "UTC".into(),
        },
    }
    .checked()
    .map_err(|e| e.to_string())?;
    let keep = match b.get("keep") {
        None => before.as_ref().map_or(7, |p| p.keep),
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| (1..=most).contains(n))
            .ok_or(if keep_by == KeepBy::Count {
                format!("keep 1 to {most} backups")
            } else {
                format!("keep them 1 to {most} days")
            })?,
    };
    let lock = match new_lock(b)? {
        None => before.as_ref().and_then(|p| p.lock.clone()),
        Some(l) if l.is_empty() => None,
        Some(l) => Some(
            crate::secrets::seal(st.db.state_dir(), &l)
                .ok_or("the password could not be stored")?,
        ),
    };
    let asked = b["folder"].as_str().map(str::trim).unwrap_or("");
    // Switching it off works with the drive gone, too.
    let (folder, mark) = match &before {
        Some(p) if !enabled && (asked.is_empty() || asked == p.folder) => {
            (p.folder.clone(), p.mark.clone())
        }
        _ => choose(st, asked, before.as_ref())?,
    };
    let next_run = if enabled {
        Some(
            cadence
                .next_after(memora_state::now())
                .map_err(|e| e.to_string())?,
        )
    } else {
        None
    };
    let tag = match &before {
        Some(p) => p.tag.clone(),
        None => memora_gateway::random_token("t")[2..8].to_string(),
    };
    change(&st.db, |now| {
        Some(Plan {
            enabled,
            folder,
            mark,
            tag,
            cadence,
            keep_by,
            keep,
            pinned: now.as_ref().map(|p| p.pinned.clone()).unwrap_or_default(),
            what,
            lock,
            next_run,
            failures: 0,
            last: now.and_then(|p| p.last),
        })
    })
    .map_err(|e| e.to_string())
}

async fn h_get(State(st): State<AppState>, key: Option<Extension<ApiKeyCaller>>) -> Response {
    if let Err(r) = owner_only(&key) {
        return r;
    }
    Json(crate::blocking(move || view(&st)).await).into_response()
}

async fn h_set(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if let Err(r) = owner_acts(&key, &headers) {
        return r;
    }
    let user = match confirm_owner(&st, &headers, &b, "backup_plan_fail", "").await {
        Ok(u) => u,
        Err(r) => return r,
    };
    let st2 = st.clone();
    match crate::blocking(move || set(&st2, &b).map(|()| view(&st2))).await {
        Ok(v) => {
            let on = v["plan"]["enabled"] == true;
            let detail = if on { "on" } else { "off" };
            act(&st, &headers, "backup_plan", Some(&user), detail);
            Json(v).into_response()
        }
        Err(e) => bad(&e),
    }
}

async fn h_parts(State(st): State<AppState>, key: Option<Extension<ApiKeyCaller>>) -> Response {
    if let Err(r) = owner_only(&key) {
        return r;
    }
    Json(crate::blocking(move || parts_now(&st)).await).into_response()
}

#[derive(Deserialize)]
struct Which {
    name: String,
}

async fn h_holds(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    Query(q): Query<Which>,
) -> Response {
    if let Err(r) = owner_only(&key) {
        return r;
    }
    let got = crate::blocking(move || {
        // Only a file this very plan made or one in `state/backups`, whatever was asked for.
        let file = find(&st.db, &q.name).or_else(|| backup::find(st.db.state_dir(), &q.name))?;
        Some(holds(&file))
    })
    .await;
    match got {
        Some(Ok(v)) => Json(v).into_response(),
        Some(Err(e)) => {
            tracing::warn!("a backup could not be read: {e:#}");
            failed("the backup could not be read")
        }
        None => failed("no such backup"),
    }
}

async fn h_keep(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if let Err(r) = owner_acts(&key, &headers) {
        return r;
    }
    let name = b["name"].as_str().unwrap_or("").to_string();
    let on = b["on"] == true;
    let done = crate::blocking(move || {
        let files = existing(&load(&st.db)?);
        files.iter().find(|f| f.0 == name)?;
        change(&st.db, |p| {
            let mut p = p?;
            // Names of files that are gone are dropped on the way.
            p.pinned
                .retain(|n| *n != name && files.iter().any(|f| f.0 == *n));
            if on {
                p.pinned.push(name);
            }
            Some(p)
        })
        .ok()?;
        Some(view(&st))
    })
    .await;
    match done {
        Some(v) => Json(v).into_response(),
        None => failed("no such backup"),
    }
}

async fn h_delete(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if let Err(r) = owner_acts(&key, &headers) {
        return r;
    }
    let name = b["name"].as_str().unwrap_or("").to_string();
    let user = match confirm_owner(&st, &headers, &b, "backup_delete_fail", &name).await {
        Ok(u) => u,
        Err(r) => return r,
    };
    let (st2, gone) = (st.clone(), name.clone());
    let done = crate::blocking(move || -> anyhow::Result<Value> {
        let file = find(&st2.db, &gone).ok_or_else(|| anyhow::anyhow!("no such backup"))?;
        std::fs::remove_file(file)?;
        Ok(view(&st2))
    })
    .await;
    match done {
        Ok(v) => {
            act(&st, &headers, "backup_deleted", Some(&user), &name);
            Json(v).into_response()
        }
        Err(e) => failed(e),
    }
}

/// How the last backup made by hand went; gone with the server.
static BY_HAND: std::sync::Mutex<Option<Last>> = std::sync::Mutex::new(None);

/// `{running, made}` for the page that waits for a backup.
pub(crate) fn by_hand() -> Value {
    let made = BY_HAND.lock().unwrap_or_else(|e| e.into_inner()).clone();
    json!({"running": RUNNING.load(Ordering::SeqCst), "made": made})
}

async fn h_make(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if let Err(r) = owner_acts(&key, &headers) {
        return r;
    }
    let none = What {
        settings: false,
        mnemo: false,
        vault: false,
        history: false,
    };
    let read = What::read(&b, Some(none)).and_then(|w| Ok((w, new_lock(&b)?)));
    let (what, lock) = match read {
        Ok((w, l)) => (w, l.filter(|l| !l.is_empty())),
        Err(e) => return bad(&e),
    };
    let stays = match b.get("days").filter(|d| !d.is_null()) {
        None => None,
        Some(d) => match d.as_u64().and_then(|n| usize::try_from(n).ok()) {
            Some(n) if (1..=DAYS_MAX).contains(&n) => Some(n),
            _ => return bad(&format!("keep it 1 to {DAYS_MAX} days")),
        },
    };
    let Some(turn) = Turn::take() else {
        return bad("a backup is being made already");
    };
    let user = crate::cache::session_of(&st, &headers).map(|s| s.user);
    let st2 = st.clone();
    let headers2 = headers.clone();
    tokio::task::spawn_blocking(move || {
        let began = memora_state::now();
        let state = st2.db.state_dir();
        let vault = st2.vault_path().map(PathBuf::from);
        let made = backup::zip_name(state, began).and_then(|to| {
            let m = make(&st2, &to, what, lock.as_deref(), vault.as_deref())?;
            backup::stay(state, &m.file, stays.map(|n| began + days(n)))?;
            Ok(m)
        });
        let last = as_last(began, made);
        if last.ok {
            act(
                &st2,
                &headers2,
                "backup_created",
                user.as_deref(),
                &last.file,
            );
        } else {
            crate::happened::tell(
                crate::happened::Item::new("backup.failed")
                    .because(&last.error)
                    .page("/settings/backups"),
            );
        }
        *BY_HAND.lock().unwrap_or_else(|e| e.into_inner()) = Some(last);
        drop(turn);
    });
    Json(json!({"ok": true})).into_response()
}

async fn h_run(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
) -> Response {
    if let Err(r) = owner_acts(&key, &headers) {
        return r;
    }
    if load(&st.db).is_none() {
        return failed("set up automatic backups first");
    }
    let Some(turn) = Turn::take() else {
        return bad("a backup is being made already");
    };
    let st2 = st.clone();
    tokio::task::spawn_blocking(move || run(&st2, turn));
    Json(json!({"ok": true})).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dirs(PathBuf);

    impl Dirs {
        fn new(tag: &str) -> Self {
            let d = std::env::temp_dir().join(format!("memora-auto-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            for sub in ["vault/.git", "vault/Plan", "out"] {
                std::fs::create_dir_all(d.join(sub)).unwrap();
            }
            Self(d)
        }
    }

    impl Drop for Dirs {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn plan(folder: &Path, keep: usize) -> Plan {
        Plan {
            enabled: true,
            folder: folder.to_string_lossy().into(),
            mark: format!("b_{}", "ab12cd".repeat(11).get(..64).unwrap()),
            tag: "ab12cd".into(),
            cadence: Cadence {
                every: Every::Day,
                days: vec![],
                at: 0,
                tz: "UTC".into(),
            },
            keep,
            pinned: vec![],
            keep_by: KeepBy::Count,
            what: What {
                settings: true,
                mnemo: true,
                vault: true,
                history: true,
            },
            lock: None,
            next_run: None,
            failures: 0,
            last: None,
        }
    }

    #[test]
    fn everything_but_git_and_links_goes_in_and_reads_back() {
        let d = Dirs::new("zip");
        let v = d.0.join("vault");
        std::fs::write(v.join("Plan/A.md"), "alpha").unwrap();
        std::fs::write(v.join(".icons.json"), "{}").unwrap();
        std::fs::write(v.join(".git/config"), "x").unwrap();
        std::fs::write(d.0.join("outside.txt"), "not yours").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(d.0.join("outside.txt"), v.join("link.md")).unwrap();
        let mut files = Vec::new();
        gather(&v, "vault", &mut files).unwrap();
        let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["vault/.icons.json", "vault/Plan/A.md"]);
        // A note deleted after it was listed is simply not there.
        files.push(("vault/gone.md".into(), v.join("gone.md")));
        let to = d.0.join("out/x.zip");
        let n = write_zip(&to, &files, None, &mut Vec::new()).unwrap();
        assert_eq!(n, 4);
        verify(&to, n, None).unwrap();
        assert!(verify(&to, n + 1, None).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(to.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        }
        // Neither a link put in a note's place nor one above it is followed.
        #[cfg(unix)]
        {
            let one = |p: &Path| open_plain(p).unwrap().is_some();
            let v = v.canonicalize().unwrap();
            assert!(one(&v.join("Plan/A.md")));
            assert!(!one(&v.join("link.md")) && !one(&v.join("Plan")));
            std::fs::rename(v.join("Plan"), d.0.join("moved")).unwrap();
            std::os::unix::fs::symlink(d.0.join("moved"), v.join("Plan")).unwrap();
            assert!(!one(&v.join("Plan/A.md")));
        }
        // One flipped byte is noticed.
        let mut bytes = std::fs::read(&to).unwrap();
        let at = bytes.len() / 3;
        bytes[at] ^= 0xff;
        std::fs::write(&to, bytes).unwrap();
        assert!(verify(&to, n, None).is_err());
    }

    #[test]
    fn a_backup_says_what_it_holds() {
        let d = Dirs::new("holds");
        let f = d.0.join("f");
        std::fs::write(&f, "some words to pack").unwrap();
        let names = [
            "database/memora-1.db",
            "database/memora-1.mnemo.sqlite3",
            "database/assistant-uploads/a.png",
            "vault/Plan/A.md",
            "vault/history.bundle",
            "history.bundle",
        ];
        let files: Vec<_> = names.iter().map(|n| (n.to_string(), f.clone())).collect();
        let to = d.0.join("out/x.zip");
        write_zip(&to, &files, None, &mut Vec::new()).unwrap();
        let v = holds(&to).unwrap();
        let got: Vec<_> = v["parts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| (p["id"].as_str().unwrap(), p["files"].as_u64().unwrap()))
            .collect();
        assert_eq!(
            got,
            [("settings", 1), ("mnemo", 2), ("notes", 2), ("history", 1)]
        );
        assert!(v["parts"][2]["size"].as_u64().unwrap() > 0);
        // Locked, it says the same and not one name.
        let locked = d.0.join("out/y.zip");
        let n = write_zip(&locked, &files, Some("a long password"), &mut Vec::new()).unwrap();
        verify(&locked, n, Some("a long password")).unwrap();
        assert!(verify(&locked, n, Some("another password")).is_err());
        let l = holds(&locked).unwrap();
        let ids = |v: &Value| -> Vec<Value> {
            let parts = v["parts"].as_array().unwrap().iter();
            parts.map(|p| json!([p["id"], p["files"]])).collect()
        };
        assert_eq!((ids(&l), &l["locked"]), (ids(&v), &json!(true)));
        let raw = std::fs::read(&locked).unwrap();
        assert!(!raw.windows(4).any(|w| w == b"A.md" || w == b"Plan"));
    }

    #[test]
    fn only_the_plans_own_old_backups_are_deleted() {
        let d = Dirs::new("keep");
        let out = d.0.join("out");
        let p = plan(&out, 2);
        let mine = |day: u32| format!("{}202612{day}-030000.zip", prefix(&p));
        for day in 20..24 {
            std::fs::write(out.join(mine(day)), "z").unwrap();
        }
        let others = [
            "memora-backup-ffffff-20261201-030000.zip".to_string(),
            "holiday.zip".to_string(),
            format!("{}notes.zip", prefix(&p)),
        ];
        for o in &others {
            std::fs::write(out.join(o), "z").unwrap();
        }
        rotate(&out, &p, &mut Vec::new());
        let left: Vec<String> = existing(&p).into_iter().map(|x| x.0).collect();
        assert_eq!(left, [mine(23), mine(22)]);
        assert!(others.iter().all(|o| out.join(o).exists()));

        // One kept for good is not counted, and the others say when they go.
        let mut p = plan(&out, 2);
        p.pinned = vec![mine(22)];
        p.next_run = Some(86_400);
        for day in 24..27 {
            std::fs::write(out.join(mine(day)), "z").unwrap();
        }
        rotate(&out, &p, &mut Vec::new());
        let left: Vec<String> = existing(&p).into_iter().map(|x| x.0).collect();
        assert_eq!(left, [mine(26), mine(25), mine(22)]);
        let v = files_json(&p);
        assert_eq!(v[0]["until"], 2 * 86_400);
        assert_eq!(v[1]["until"], 86_400);
        assert!(v[2]["until"].is_null() && v[2]["pinned"] == true);
    }

    #[test]
    fn a_folder_without_its_mark_is_not_the_drive() {
        let d = Dirs::new("mark");
        let out = d.0.join("out");
        let p = plan(&out, 2);
        assert!(!marked(&out, &p.mark));
        std::fs::write(out.join(MARKER), &p.mark).unwrap();
        assert!(marked(&out, &p.mark));
        assert!(!marked(&out, "b_other"));
    }
}
