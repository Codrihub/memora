//! `memora-cli db ...`, `/backup` and `/db`: operations on the state database.
//!
//! As root, database work runs in a forked child dropped to the state dir owner
//! ([`as_owner`]), so SQLite never creates root-owned files; the CLI is single-threaded.

use crate::sys::{self, MetadataExt};
use crate::{fmt_secs, mark, store, Ctx};
use anyhow::{anyhow, bail, Context, Result};
use memora_state::backup::{
    copy_db, create_private, fk_errors, fsync_dir, integrity, raw_conn, unique, verify_state,
    with_suffix, write_new_private, BACKUP_DIR,
};
pub(crate) use memora_state::backup::{sidecar, utc_stamp, DEFAULT_KEEP, MNEMO_SUFFIX, SEAL_FILE};
use memora_state::restore::{self, Notes, Part, Refused, Want};
use memora_state::{Db, APPLICATION_ID, DB_FILE, SCHEMA_VERSION};
use serde_json::{json, Value};
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};

pub(crate) const DB_HELP: &str = "\
Usage: memora-cli db <COMMAND> [OPTIONS]

  backup [--to PATH] [--keep N] [--with-key-seal]
                 consistent copy of the database and of Mnemo's database
                 (<backup>.mnemo.sqlite3 beside it), safe while the server
                 runs; default state/backups/memora-<UTC time>.db, mode 0600;
                 keeps the newest N there (default 10). The key seal
                 (key-seal.bin) is left out unless --with-key-seal: keep one
                 copy of it apart from the backups
  restore FILE.zip [--parts LIST] [--notes add|replace|exact]
                 [--keep-account] [--yes]
                 put a backup back, from automatic backups or downloaded in
                 the web UI: all of it, or only the parts in LIST
                 (settings,mnemo,notes,history). --notes says what happens to
                 the notes that are there: add what is missing (default),
                 replace what changed too, or make them exactly as in the
                 backup. --keep-account: go on signing in as now. A locked
                 backup asks for its password (or takes it from
                 MEMORA_BACKUP_PASSWORD). The server must be stopped. What it
                 replaces is kept in state/backups/ and state/before-restore/
  restore FILE.db [--force]
                 verify a copy of the database and replace the database with
                 it (and Mnemo's database and the key seal when their files
                 sit beside it); the server must be stopped (--force skips
                 that check); the files it replaces (databases and key seal)
                 are kept in state/backups/ first
  delete-backup NAME | --all
                 delete one backup in state/backups/ (by its file name, as
                 `db check` or the web UI lists it) or every one there, with
                 the Mnemo copy and key seal beside it; asks for the owner's
                 password first, every time (also as root)
  check          integrity, foreign keys, schema version, permissions, sizes,
                 last backup age; exit status 1 on any problem
  vacuum         drop old rows, optimize, compact, truncate the WAL
  shell [--write]
                 open the database in the sqlite3 shell, read-only unless
                 --write (writes bypass Memora's checks and activity log)
  export-json [DIR]
                 write the database back as the old JSON files (rollback to
                 the previous release); default DIR is the state dir
  help           show this help

Run as root, every command works as the owner of the state dir, so no
root-owned memora.db* files appear.
";

// ---------------------------------------------------------------------------
// Privilege drop
// ---------------------------------------------------------------------------

/// uid / gid the DB work must run as, or `None` to run in-process.
#[cfg(windows)]
fn drop_target(_state: &Path) -> Result<Option<(u32, u32)>> {
    Ok(None)
}

#[cfg(windows)]
fn drop_to(_uid: u32, _gid: u32) -> Result<()> {
    bail!("dropping privileges is not supported on Windows")
}

#[cfg(windows)]
pub(crate) fn as_owner(_state: &Path, f: impl FnOnce() -> Result<Value>) -> Result<Value> {
    f()
}

#[cfg(unix)]
fn drop_target(state: &Path) -> Result<Option<(u32, u32)>> {
    if !sys::is_root() {
        return Ok(None);
    }
    let meta =
        std::fs::metadata(state).with_context(|| format!("state dir {}", state.display()))?;
    if meta.uid() == 0 {
        return Ok(None);
    }
    Ok(Some((
        meta.uid(),
        primary_gid(meta.uid()).unwrap_or(meta.gid()),
    )))
}

/// The primary group of `uid` from the passwd database.
#[cfg(unix)]
fn primary_gid(uid: u32) -> Option<u32> {
    let mut pw: libc::passwd = unsafe { std::mem::zeroed() };
    let mut out: *mut libc::passwd = std::ptr::null_mut();
    let mut buf = vec![0 as libc::c_char; 16 * 1024];
    let rc = unsafe { libc::getpwuid_r(uid, &mut pw, buf.as_mut_ptr(), buf.len(), &mut out) };
    (rc == 0 && !out.is_null()).then_some(pw.pw_gid)
}

/// Irreversibly become `uid:gid` (no supplementary groups), umask 077.
#[cfg(unix)]
fn drop_to(uid: u32, gid: u32) -> Result<()> {
    unsafe {
        if libc::setgroups(0, std::ptr::null()) != 0 {
            bail!("setgroups: {}", std::io::Error::last_os_error());
        }
        if libc::setgid(gid) != 0 {
            bail!("setgid({gid}): {}", std::io::Error::last_os_error());
        }
        if libc::setuid(uid) != 0 {
            bail!("setuid({uid}): {}", std::io::Error::last_os_error());
        }
        if libc::geteuid() != uid || libc::getegid() != gid || libc::setuid(0) == 0 {
            bail!("could not drop privileges to {uid}:{gid}");
        }
        libc::umask(0o077);
    }
    Ok(())
}

#[cfg(unix)]
fn flush_stdio() {
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
}

/// Run `f` as the owner of `state` (see the module docs). `f` may print; its
/// result or error comes back to the caller.
#[cfg(unix)]
pub(crate) fn as_owner(state: &Path, f: impl FnOnce() -> Result<Value>) -> Result<Value> {
    let Some((uid, gid)) = drop_target(state)? else {
        return f();
    };
    let mut fds = [0 as libc::c_int; 2];
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        bail!("pipe: {}", std::io::Error::last_os_error());
    }
    flush_stdio();
    let pid = unsafe { libc::fork() };
    if pid < 0 {
        bail!("fork: {}", std::io::Error::last_os_error());
    }
    if pid == 0 {
        // child: drop privileges, run, report, _exit (never return)
        unsafe { libc::close(fds[0]) };
        let out = drop_to(uid, gid).and_then(|_| {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
                .unwrap_or_else(|p| Err(anyhow!("internal error: {}", panic_text(&p))))
        });
        let msg = match out {
            Ok(v) => json!({ "ok": v }),
            Err(e) => json!({ "err": format!("{e:#}") }),
        };
        flush_stdio();
        let mut pipe = unsafe { <std::fs::File as std::os::fd::FromRawFd>::from_raw_fd(fds[1]) };
        let _ = pipe.write_all(msg.to_string().as_bytes());
        drop(pipe);
        unsafe { libc::_exit(0) };
    }
    unsafe { libc::close(fds[1]) };
    let mut pipe = unsafe { <std::fs::File as std::os::fd::FromRawFd>::from_raw_fd(fds[0]) };
    let mut raw = String::new();
    let read = pipe.read_to_string(&mut raw);
    let mut status = 0;
    unsafe { libc::waitpid(pid, &mut status, 0) };
    read.context("reading the result of the database worker")?;
    let v: Value = serde_json::from_str(&raw).map_err(|_| {
        anyhow!("database worker (running as uid {uid}) died unexpectedly (wait status {status})")
    })?;
    match (v.get("ok"), v.get("err")) {
        (Some(ok), _) => Ok(ok.clone()),
        (_, Some(e)) => {
            let e = e.as_str().unwrap_or("unknown error");
            if e.contains("Permission denied") {
                bail!(
                    "{e}\n  (database work runs as uid {uid}, the owner of the state dir {};\n  \
                     that user needs access to the paths involved)",
                    state.display()
                );
            }
            bail!("{e}")
        }
        _ => bail!("database worker sent an invalid reply"),
    }
}

/// Open the existing database as the state dir owner and run `f` on it.
pub(crate) fn with_db_as_owner(
    state: &Path,
    f: impl FnOnce(&Db) -> Result<Value>,
) -> Result<Value> {
    let state = state.to_path_buf();
    as_owner(&state.clone(), move || f(&open_existing(&state)?))
}

/// Open (creating and migrating if needed) the state database as the state dir owner,
/// then run `f` on it. As root, the state dir must already exist.
pub(crate) fn with_state_db(state: &Path, f: impl FnOnce(&Db) -> Result<Value>) -> Result<Value> {
    if sys::is_root() && !state.is_dir() {
        bail!(
            "state dir {} does not exist; start the memora server once (it creates it) \
             or pass --state",
            state.display()
        );
    }
    let dir = state.to_path_buf();
    as_owner(state, move || {
        let db =
            Db::open(&dir).with_context(|| format!("opening {}", dir.join(DB_FILE).display()))?;
        let report = memora_state::legacy::import_legacy(&db, &dir)
            .context("importing the legacy JSON state files")?;
        if report.status == memora_state::legacy::ImportStatus::Imported {
            let rows: Vec<String> = report
                .rows
                .iter()
                .map(|(t, n)| format!("{t} {n}"))
                .collect();
            eprintln!(
                "{} imported the old JSON state into {} ({}){}",
                mark(true),
                DB_FILE,
                if rows.is_empty() {
                    "nothing to copy".to_string()
                } else {
                    rows.join(", ")
                },
                report
                    .archived_to
                    .as_ref()
                    .map(|p| format!("; old files moved to {}", p.display()))
                    .unwrap_or_default()
            );
            if !report.dropped_secrets.is_empty() {
                eprintln!(
                    "  note: {} from the old env file {} not stored (secrets never are);\n  \
                     use /setup, /reset or /config -> create a default API key",
                    report.dropped_secrets.join(", "),
                    if report.dropped_secrets.len() == 1 {
                        "was"
                    } else {
                        "were"
                    }
                );
            }
        }
        f(&db)
    })
}

/// [`Db::open`] for an existing database only (`db ...` never creates one).
fn open_existing(state: &Path) -> Result<Db> {
    require_db(state)?;
    Db::open(state).with_context(|| format!("opening {}", state.join(DB_FILE).display()))
}

/// Path of the database file; an error when it does not exist.
fn require_db(state: &Path) -> Result<PathBuf> {
    let path = state.join(DB_FILE);
    std::fs::metadata(state).with_context(|| format!("state dir {}", state.display()))?;
    if !path.is_file() {
        bail!(
            "no state database at {} (the memora server creates it on its first start)",
            path.display()
        );
    }
    Ok(path)
}

/// The message of a caught panic.
#[cfg(unix)]
fn panic_text(p: &Box<dyn std::any::Any + Send>) -> String {
    p.downcast_ref::<String>()
        .cloned()
        .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_else(|| "panic".into())
}

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

/// `512 B`, `1.5 KiB`, ...
fn human_bytes(n: u64) -> String {
    const U: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", U[i])
    }
}

/// `4m 05s`, `5h 03m` or `3 days`.
fn human_age(secs: i64) -> String {
    match secs {
        s if s < 3600 => fmt_secs(s.max(0)),
        s if s < 2 * 86_400 => format!("{}h {:02}m", s / 3600, s % 3600 / 60),
        s => format!("{} days", s / 86_400),
    }
}

/// Windows has no /proc: the pid of the server `memora-cli start` launched.
#[cfg(windows)]
fn db_holders(db: &Path) -> Vec<u32> {
    db.parent()
        .and_then(crate::lifecycle::started_pid)
        .into_iter()
        .collect()
}

/// Pids of other processes holding `memora.db*` open (only our own processes
/// unless run as root).
#[cfg(unix)]
fn db_holders(db: &Path) -> Vec<u32> {
    let names: Vec<PathBuf> = ["", "-wal", "-shm"]
        .iter()
        .map(|s| {
            let p = with_suffix(db, s);
            p.canonicalize().unwrap_or(p)
        })
        .collect();
    let me = std::process::id();
    let mut pids = Vec::new();
    let Ok(procs) = std::fs::read_dir("/proc") else {
        return pids;
    };
    for e in procs.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        if pid == me {
            continue;
        }
        let Ok(fds) = std::fs::read_dir(e.path().join("fd")) else {
            continue;
        };
        if fds
            .flatten()
            .filter_map(|fd| std::fs::read_link(fd.path()).ok())
            .any(|t| names.contains(&t))
        {
            pids.push(pid);
        }
    }
    pids
}

// ---------------------------------------------------------------------------
// backup
// ---------------------------------------------------------------------------

/// Consistent online copy via `VACUUM INTO`, integrity-checked, mode 0600, with Mnemo's
/// database beside it and, with `with_seal`, the key seal (see [`sidecar`]). Runs as the
/// owner; returns `{path, size, mnemo, key_seal, key_seal_exists, warnings, keep, removed}`.
pub(crate) fn backup(ctx: &Ctx, to: Option<&Path>, keep: usize, with_seal: bool) -> Result<Value> {
    let state = ctx.state.clone();
    let to = to.map(|p| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()));
    as_owner(&ctx.state, move || {
        memora_state::backup::create(&state, to.as_deref(), keep, with_seal)
    })
}

/// Report of a finished backup.
fn print_backup(v: &Value) {
    println!(
        "{} Backup written: {} ({})",
        mark(true),
        v["path"].as_str().unwrap_or("?"),
        human_bytes(v["size"].as_u64().unwrap_or(0))
    );
    println!("  Consistent snapshot, checked with integrity_check, mode 0600.");
    if let Some(p) = v["mnemo"].as_str() {
        println!("  Mnemo's database: {p}");
    }
    match v["key_seal"].as_str() {
        Some(p) => println!(
            "  Key seal: {p}. Anyone with this folder can unseal the stored API keys:\n  \
             keep it somewhere safe."
        ),
        None if v["key_seal_exists"].as_bool() == Some(true) => println!(
            "  The key seal (state/key-seal.bin) is not in the backup. Keep one copy of it\n  \
             apart from the backups (it never changes); --with-key-seal adds it."
        ),
        None => {}
    }
    for w in v["warnings"].as_array().into_iter().flatten() {
        println!("  {} {}", mark(false), w.as_str().unwrap_or("?"));
    }
    if let Some(k) = v["keep"].as_u64() {
        let removed = v["removed"].as_array().map(Vec::len).unwrap_or(0);
        print!("  The newest {k} backups in this folder are kept");
        if removed > 0 {
            println!("; removed {removed} older one(s).");
        } else {
            println!(".");
        }
    }
    println!("  Restore with `memora-cli db restore <file>` (stop the server first).");
}

// ---------------------------------------------------------------------------
// restore
// ---------------------------------------------------------------------------

/// Whether nothing has the database open, or `--force` was given; says what to do otherwise.
fn stopped(ctx: &Ctx, force: bool) -> bool {
    let db = ctx.state.join(DB_FILE);
    let holders = db_holders(&db);
    if ctx.server.is_some() || !holders.is_empty() {
        let mut who: Vec<String> = holders.iter().map(|p| p.to_string()).collect();
        if let Some(s) = &ctx.server {
            if !holders.contains(&s.pid) {
                who.push(s.pid.to_string());
            }
        }
        let stop = ctx
            .server_unit()
            .map(|u| format!("systemctl stop {u}"))
            .unwrap_or_else(|| {
                "stop the memora server (memora-cli stop, systemctl stop <unit> or docker stop)"
                    .into()
            });
        if !force {
            eprintln!(
                "{} The database is in use (pid {}). A restore must not replace it under\n  \
                 a running server: the server would keep using the old file and could\n  \
                 write into the new one inconsistently.\n  \
                 Stop it first: {stop}\n  \
                 then run this again and start the server afterwards.\n  \
                 (--force skips this check; use it only if nothing is running.)",
                mark(false),
                who.join(", ")
            );
            return false;
        }
        eprintln!(
            "WARNING: --force: pid {} still has the database open; restart it right after.",
            who.join(", ")
        );
    }
    true
}

/// Verify `file` and put it in place of `memora.db`. Returns the exit code.
fn restore(ctx: &Ctx, file: &Path, force: bool) -> Result<i32> {
    // read as the caller: root may read backups the server user cannot
    let bytes = std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
    if !stopped(ctx, force) {
        return Ok(1);
    }
    // Mnemo's database and the key seal, when a backup left them beside the file.
    let mnemo = std::fs::read(sidecar(file, MNEMO_SUFFIX)).ok();
    let seal = std::fs::read(sidecar(file, SEAL_FILE)).ok();
    let state = ctx.state.clone();
    let src = file.display().to_string();
    let v = as_owner(&ctx.state, move || {
        let mut v = restore_inner(&state, &src, &bytes)?;
        let previous = v["previous"].as_str().map(PathBuf::from);
        let extra = restore_sidecars(
            &state,
            previous.as_deref(),
            mnemo.as_deref(),
            seal.as_deref(),
        );
        if let (Some(o), Value::Object(e)) = (v.as_object_mut(), extra) {
            o.extend(e);
        }
        Ok(v)
    })?;
    println!(
        "{} Restored {} into {}",
        mark(true),
        file.display(),
        v["db"].as_str().unwrap_or("?")
    );
    println!(
        "  Checked first: Memora application_id, schema version {} (this binary\n  \
         supports {SCHEMA_VERSION}), integrity_check ok, no foreign key errors.",
        v["version"]
    );
    match v["previous"].as_str() {
        Some(p) => println!("  The database it replaced is kept at {p}"),
        None => println!("  There was no previous database to keep."),
    }
    match (&v["mnemo"], v["mnemo_previous"].as_str()) {
        (Value::String(m), prev) => {
            println!("  Mnemo's database restored too ({m}).");
            if let Some(p) = prev {
                println!("  The Mnemo database it replaced is kept at {p}");
            }
        }
        (Value::Null, _) => {}
        (other, _) => println!(
            "  {} Mnemo's database beside the backup was NOT restored: {}",
            mark(false),
            other["error"].as_str().unwrap_or("unknown error")
        ),
    }
    match v["key_seal"].as_str() {
        Some("restored") => println!("  The key seal beside the backup was put in place."),
        Some("same") => println!("  The key seal beside the backup matches the current one."),
        Some("replaced") => println!(
            "  The key seal beside the backup was put in place; the one it replaced is\n  \
             kept at {}",
            v["key_seal_previous"].as_str().unwrap_or("?")
        ),
        Some(e) => println!("  {} The key seal was NOT restored: {e}", mark(false)),
        None => {}
    }
    if ctx.server.is_some() {
        println!("  Restart the server now so it uses the restored database.");
    } else {
        println!("  Start the server when ready.");
    }
    Ok(0)
}

/// What `db restore FILE.zip` was asked to do.
#[derive(Default)]
struct ZipWant {
    /// Every part the backup has when empty.
    parts: Vec<Part>,
    how: Notes,
    keep_account: bool,
    yes: bool,
}

pub(crate) fn part_name(id: &str) -> &str {
    match id {
        "settings" => "Settings and agents",
        "mnemo" => "Mnemo",
        "notes" => "Notes and files",
        "history" => "Earlier versions",
        other => other,
    }
}

/// What an opened backup is and holds, in lines.
pub(crate) fn describe(look: &Value) {
    let n = |k: &str| look[k].as_u64().unwrap_or(0);
    let mut from = Vec::new();
    if let Some(t) = look["made"].as_i64() {
        from.push(format!("made {}", crate::manage::ago(t)));
    }
    if let Some(v) = look["version"].as_str() {
        from.push(format!("by Memora {v}"));
    }
    if look["locked"] == true {
        from.push("locked".into());
    }
    println!(
        "  {} ({})",
        look["name"].as_str().unwrap_or("?"),
        from.join(", ")
    );
    for p in look["parts"].as_array().into_iter().flatten() {
        let id = p["id"].as_str().unwrap_or("");
        let what = match id {
            "settings" => match look["account"].as_str() {
                Some(a) => format!("account {a}, {} agents", n("agents")),
                None => format!("{} agents", n("agents")),
            },
            "mnemo" => format!("{} chats, {} schedules", n("chats"), n("schedules")),
            "notes" => format!("{} notes", n("notes")),
            _ => String::new(),
        };
        println!("    {:<20} {what}", part_name(id));
    }
    let lost = n("keys").saturating_sub(n("keys_open"));
    if lost > 0 {
        println!(
            "  {} {lost} stored keys (model providers, webhooks, agent keys to show again) cannot\n    \
             be opened here: they were sealed on another server and this backup is not locked.\n    \
             Everything else comes back; enter those keys again afterwards.",
            mark(false)
        );
    }
}

/// How a restore went, in lines.
pub(crate) fn tell(last: &Value) {
    if last["ok"] != true {
        println!(
            "{} The restore did not finish: {}",
            mark(false),
            last["error"].as_str().unwrap_or("unknown error")
        );
    } else {
        println!(
            "{} Restored {}",
            mark(true),
            last["name"].as_str().unwrap_or("?")
        );
        let n = |k: &str| last["notes"][k].as_u64().unwrap_or(0);
        if last["parts"]
            .as_array()
            .is_some_and(|p| p.contains(&json!("notes")))
        {
            println!(
                "  Notes and files: {} added, {} replaced, {} moved away, {} as they were",
                n("added"),
                n("replaced"),
                n("moved"),
                n("same") + n("left")
            );
            if n("skipped") > 0 {
                println!(
                    "  {} not written: a link or a folder is in the way",
                    n("skipped")
                );
            }
        }
    }
    if let Some(a) = last["account"].as_str() {
        println!("  Sign in as {a}, with the password from the time of the backup.");
    }
    let lost = last["keys_lost"].as_u64().unwrap_or(0);
    if lost > 0 {
        println!("  {lost} stored keys could not be opened; enter them again.");
    }
    if let Some(c) = last["copy"].as_str() {
        println!("  The databases as they were: state/backups/{c}");
    }
    if let Some(k) = last["kept"].as_str() {
        println!("  The files it replaced: {k}");
    }
}

/// Open the zip `file`, show what it is and put the wanted parts back. Returns the exit code.
fn restore_zip(ctx: &Ctx, file: &Path, want: ZipWant, force: bool) -> Result<i32> {
    if !stopped(ctx, force) {
        eprintln!(
            "  Or let the running server do it: /restore in the console, or Settings, Backups."
        );
        return Ok(1);
    }
    let file = std::path::absolute(file)?;
    let tty = std::io::stdin().is_terminal();
    let mut password = std::env::var("MEMORA_BACKUP_PASSWORD").ok();
    if restore::is_locked(&file) && password.is_none() {
        if !tty {
            bail!("this backup is locked: give its password in MEMORA_BACKUP_PASSWORD");
        }
        password = Some(
            dialoguer::Password::new()
                .with_prompt("Password of this backup")
                .interact()?,
        );
    }
    let (state, from) = (ctx.state.clone(), file.clone());
    let look = as_owner(&ctx.state, move || {
        std::fs::File::open(&from).with_context(|| {
            format!(
                "the user Memora runs as cannot read {}; copy it to where it can",
                from.display()
            )
        })?;
        let (id, _) = restore::begin(&state)?;
        let name = from.file_name().unwrap_or_default().to_string_lossy();
        match restore::look(&state, &id, &from, &name, password.as_deref()) {
            Ok(l) => Ok(json!(l)),
            Err(e) => {
                restore::forget(&state, &id);
                Err(match e {
                    Refused::Other(e) => e,
                    e => anyhow!("{e}"),
                })
            }
        }
    })?;
    describe(&look);
    let id = look["id"].as_str().unwrap_or("").to_string();
    let parts: Vec<Part> = if want.parts.is_empty() {
        let all = look["parts"].as_array().into_iter().flatten();
        all.filter_map(|p| Part::parse(p["id"].as_str()?)).collect()
    } else {
        want.parts
    };
    let names: Vec<&str> = parts.iter().map(|p| part_name(p.id())).collect();
    if tty && !want.yes {
        let go = dialoguer::Confirm::new()
            .with_prompt(format!("Restore: {}?", names.join(", ")))
            .default(false)
            .interact()?;
        if !go {
            let state = ctx.state.clone();
            as_owner(&ctx.state, move || {
                restore::forget(&state, &id);
                Ok(Value::Null)
            })?;
            println!("Nothing changed.");
            return Ok(1);
        }
    }
    let state = ctx.state.clone();
    let last = as_owner(&ctx.state, move || {
        let vault = if state.join(DB_FILE).is_file() {
            Db::open(&state)?.read(memora_state::settings::configured_vault)?
        } else {
            None
        };
        let want = Want {
            parts,
            how: want.how,
            keep_account: want.keep_account,
        };
        if let Err(e) = restore::stage(&state, &id, &want, vault.as_deref().map(Path::new)) {
            restore::forget(&state, &id);
            return Err(e.context("nothing was changed"));
        }
        Ok(json!(restore::apply(&state)))
    })?;
    tell(&last);
    println!("  Start the server when ready.");
    Ok(i32::from(last["ok"] != true))
}

/// Put Mnemo's database and the key seal from a backup in place (runs as the owner,
/// after the state database). Each file it replaces is kept beside `previous`, the copy
/// of the state database that was replaced (in the backup folder), so the three stay a
/// set. Mnemo's database is verified before it goes in. Returns
/// `{mnemo, mnemo_previous, key_seal, key_seal_previous}`; `key_seal` is `"restored"`,
/// `"same"`, `"replaced"` or an error.
fn restore_sidecars(
    state: &Path,
    previous: Option<&Path>,
    mnemo: Option<&[u8]>,
    seal: Option<&[u8]>,
) -> Value {
    let mut out = serde_json::Map::new();
    // Where a replaced file is kept: beside the kept state database, or on its own.
    let keep_as = |suffix: &str| -> Result<PathBuf> {
        let dir = state.join(BACKUP_DIR);
        std::fs::create_dir_all(&dir)?;
        sys::make_private_dir(&dir)?;
        let base = match previous {
            Some(p) => p.to_path_buf(),
            None => dir.join(format!(
                "memora-{}-pre-restore.db",
                utc_stamp(memora_state::now())
            )),
        };
        Ok(unique(&sidecar(&base, suffix)))
    };
    if let Some(bytes) = mnemo {
        let db = state.join(memora_state::assistant::FILE);
        let r = (|| -> Result<Option<String>> {
            let tmp = with_suffix(&db, ".restore");
            let clear = |p: &Path| {
                for s in ["", "-wal", "-shm", "-journal"] {
                    let _ = std::fs::remove_file(with_suffix(p, s));
                }
            };
            clear(&tmp);
            create_private(&tmp)?;
            let check = (|| -> Result<()> {
                let mut f = std::fs::OpenOptions::new().write(true).open(&tmp)?;
                f.write_all(bytes)?;
                f.sync_all()?;
                drop(f);
                let ic = integrity(&raw_conn(&tmp)?)?;
                if ic != ["ok"] {
                    bail!("integrity_check failed: {}", ic.join("; "));
                }
                Ok(())
            })();
            if let Err(e) = check {
                clear(&tmp);
                return Err(e);
            }
            let mut kept = None;
            if db.exists() {
                let keep = keep_as(MNEMO_SUFFIX)?;
                copy_db(&db, &keep)?;
                kept = Some(keep.display().to_string());
            }
            for s in ["-wal", "-shm"] {
                let _ = std::fs::remove_file(with_suffix(&db, s));
            }
            std::fs::rename(&tmp, &db).context("putting Mnemo's database in place")?;
            let _ = std::fs::remove_file(with_suffix(&tmp, "-journal"));
            fsync_dir(state);
            Ok(kept)
        })();
        match r {
            Ok(kept) => {
                out.insert("mnemo".into(), json!(db.display().to_string()));
                out.insert("mnemo_previous".into(), json!(kept));
            }
            Err(e) => {
                out.insert("mnemo".into(), json!({"error": format!("{e:#}")}));
            }
        }
    }
    if let Some(bytes) = seal {
        // The restored database's stored keys were sealed with this seal, so it goes in;
        // a different current seal is kept beside the database it belonged to.
        let path = state.join(SEAL_FILE);
        let r = (|| -> Result<(&str, Option<String>)> {
            let current = match std::fs::read(&path) {
                Ok(cur) if cur == bytes => return Ok(("same", None)),
                Ok(cur) => Some(cur),
                Err(_) => None,
            };
            let kept = match &current {
                Some(cur) => {
                    let keep = keep_as(SEAL_FILE)?;
                    write_new_private(&keep, cur)?;
                    Some(keep.display().to_string())
                }
                None => None,
            };
            let tmp = with_suffix(&path, ".restore");
            let _ = std::fs::remove_file(&tmp);
            write_new_private(&tmp, bytes)?;
            std::fs::rename(&tmp, &path).context("putting the key seal in place")?;
            fsync_dir(state);
            Ok((
                if kept.is_some() {
                    "replaced"
                } else {
                    "restored"
                },
                kept,
            ))
        })();
        match r {
            Ok((status, kept)) => {
                out.insert("key_seal".into(), json!(status));
                out.insert("key_seal_previous".into(), json!(kept));
            }
            Err(e) => {
                out.insert("key_seal".into(), json!(format!("{e:#}")));
            }
        }
    }
    Value::Object(out)
}

/// Write `bytes` next to the database, verify them, keep the old database in
/// the backup folder and swap the new one in. Runs as the owner.
fn restore_inner(state: &Path, src: &str, bytes: &[u8]) -> Result<Value> {
    std::fs::metadata(state).with_context(|| format!("state dir {}", state.display()))?;
    let db = state.join(DB_FILE);
    let tmp = with_suffix(&db, ".restore");
    for s in ["", "-wal", "-shm", "-journal"] {
        let _ = std::fs::remove_file(with_suffix(&tmp, s));
    }
    create_private(&tmp)?;
    let check = (|| -> Result<i64> {
        let mut f = std::fs::OpenOptions::new().write(true).open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        verify_state(&tmp)
    })();
    let version = match check {
        Ok(v) => v,
        Err(e) => {
            for s in ["", "-wal", "-shm", "-journal"] {
                let _ = std::fs::remove_file(with_suffix(&tmp, s));
            }
            bail!("{src} was NOT restored, nothing was changed: {e:#}");
        }
    };
    // keep the database being replaced
    let mut previous = None;
    if db.exists() {
        let dir = state.join(BACKUP_DIR);
        std::fs::create_dir_all(&dir)?;
        sys::make_private_dir(&dir)?;
        let keep = unique(&dir.join(format!(
            "memora-{}-pre-restore.db",
            utc_stamp(memora_state::now())
        )));
        if let Err(e) = copy_db(&db, &keep) {
            // damaged database: keep the raw files instead
            eprintln!(
                "note: could not snapshot the current database ({e:#}); keeping its raw files"
            );
            for s in ["", "-wal"] {
                let from = with_suffix(&db, s);
                if from.exists() {
                    std::fs::copy(&from, with_suffix(&keep, s))
                        .with_context(|| format!("keeping {}", from.display()))?;
                }
            }
        }
        previous = Some(keep.display().to_string());
    }
    // the old database's WAL / SHM must not be applied to the new one
    for s in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(with_suffix(&db, s));
    }
    if let Err(e) = std::fs::rename(&tmp, &db) {
        let _ = std::fs::remove_file(&tmp);
        // Windows: a database another process has open cannot be replaced.
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            bail!(
                "{} is in use, so it was not replaced (is the memora server still running? \
                 stop it first); the current database is unchanged",
                db.display()
            );
        }
        return Err(anyhow!(e).context("putting the restored database in place"));
    }
    let _ = std::fs::remove_file(with_suffix(&tmp, "-journal"));
    fsync_dir(state);
    // Db::open migrates an older backup.
    let opened = Db::open(state).context("opening the restored database")?;
    let detail: String = format!("restored from {src}").chars().take(2000).collect();
    opened.write(|tx| store::log(tx, "state_restored", &detail))?;
    Ok(json!({ "db": db.display().to_string(), "version": version, "previous": previous }))
}

// ---------------------------------------------------------------------------
// check
// ---------------------------------------------------------------------------

/// Print the health report. Runs as the owner; returns `{problems, warnings}`.
pub(crate) fn check(ctx: &Ctx) -> Result<Value> {
    let state = ctx.state.clone();
    as_owner(&ctx.state, move || check_inner(&state))
}

fn check_inner(state: &Path) -> Result<Value> {
    let mut problems = 0;
    let mut warnings = 0;
    let mut line = |ok: Option<bool>, what: &str, detail: String| {
        let m = match ok {
            Some(true) => "✓",
            Some(false) => {
                problems += 1;
                "✗"
            }
            None => {
                warnings += 1;
                "!"
            }
        };
        println!("{m} {what:<18} {detail}");
    };
    let db = state.join(DB_FILE);
    println!("Database: {}", db.display());
    let dir_meta =
        std::fs::metadata(state).with_context(|| format!("state dir {}", state.display()))?;
    let dir_mode = dir_meta.mode() & 0o777;
    line(
        if dir_mode & 0o077 == 0 {
            Some(true)
        } else {
            None
        },
        "state dir",
        format!(
            "mode {dir_mode:o}, owner uid {}{}",
            dir_meta.uid(),
            if dir_mode & 0o077 == 0 {
                ""
            } else {
                " (recommended 700: chmod 700)"
            }
        ),
    );
    if !db.is_file() {
        line(
            Some(false),
            "database",
            "missing (the server creates it on its first start)".into(),
        );
        return Ok(json!({ "problems": problems, "warnings": warnings }));
    }
    let mut total = 0u64;
    for s in ["", "-wal", "-shm"] {
        let p = with_suffix(&db, s);
        let Ok(m) = std::fs::metadata(&p) else {
            continue;
        };
        total += m.len();
        let mode = m.mode() & 0o777;
        let name = format!("{DB_FILE}{s}");
        let mut issues = Vec::new();
        if mode & 0o077 != 0 {
            issues.push(format!("readable by others (chmod 600 {})", p.display()));
        }
        if m.uid() != dir_meta.uid() {
            issues.push(format!(
                "owned by uid {} but the state dir by uid {}; the server may not open it (chown {} {})",
                m.uid(), dir_meta.uid(), dir_meta.uid(), p.display()
            ));
        }
        let size = human_bytes(m.len());
        if issues.is_empty() {
            line(
                Some(true),
                &name,
                format!("{size}, mode {mode:o}, uid {}", m.uid()),
            );
        } else {
            line(
                Some(false),
                &name,
                format!("{size}, mode {mode:o}: {}", issues.join("; ")),
            );
        }
        if s == "-wal" && m.len() > 64 * 1024 * 1024 {
            line(
                None,
                "WAL size",
                format!("{size} is large; `memora-cli db vacuum` truncates it"),
            );
        }
    }
    line(Some(true), "total size", human_bytes(total));

    let c = match raw_conn(&db).and_then(|c| {
        c.pragma_update(None, "query_only", true)?;
        Ok(c)
    }) {
        Ok(c) => c,
        Err(e) => {
            line(Some(false), "open", format!("{e:#}"));
            return Ok(json!({ "problems": problems, "warnings": warnings }));
        }
    };
    match c.query_row("PRAGMA application_id", [], |r| r.get::<_, i64>(0)) {
        Ok(a) if a == APPLICATION_ID => {
            line(Some(true), "application_id", format!("{a:#x} (Memora)"))
        }
        Ok(a) => line(
            Some(false),
            "application_id",
            format!("{a:#x}: not a Memora database"),
        ),
        Err(e) => line(Some(false), "application_id", format!("unreadable: {e}")),
    }
    match c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)) {
        Ok(v) if v == SCHEMA_VERSION => {
            line(Some(true), "schema version", format!("{v} (current)"))
        }
        Ok(v) if v < SCHEMA_VERSION => line(
            None,
            "schema version",
            format!("{v}; upgraded to {SCHEMA_VERSION} on the next open"),
        ),
        Ok(v) => line(
            Some(false),
            "schema version",
            format!("{v}, newer than this binary ({SCHEMA_VERSION}); update memora-cli"),
        ),
        Err(e) => line(Some(false), "schema version", format!("unreadable: {e}")),
    }
    match integrity(&c) {
        Ok(r) if r == ["ok"] => line(Some(true), "integrity_check", "ok".into()),
        Ok(r) => line(
            Some(false),
            "integrity_check",
            format!("DAMAGED: {}", r.join("; ")),
        ),
        Err(e) => line(Some(false), "integrity_check", format!("DAMAGED: {e}")),
    }
    match fk_errors(&c) {
        Ok(0) => line(Some(true), "foreign_key_check", "ok".into()),
        Ok(n) => line(
            Some(false),
            "foreign_key_check",
            format!("{n} broken reference(s)"),
        ),
        Err(e) => line(Some(false), "foreign_key_check", format!("failed: {e}")),
    }
    let counts = (|| -> Result<Vec<(String, i64)>> {
        let mut st = c.prepare("SELECT name FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name")?;
        let names: Vec<String> = st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        names
            .into_iter()
            .map(|n| {
                let q = format!("SELECT count(*) FROM \"{}\"", n.replace('"', "\"\""));
                Ok((n, c.query_row(&q, [], |r| r.get(0))?))
            })
            .collect()
    })();
    match counts {
        Ok(v) => {
            let s: Vec<String> = v
                .iter()
                .filter(|(_, n)| *n > 0)
                .map(|(t, n)| format!("{t} {n}"))
                .collect();
            line(
                Some(true),
                "rows",
                if s.is_empty() {
                    "all tables empty".into()
                } else {
                    s.join(", ")
                },
            );
        }
        Err(e) => line(Some(false), "rows", format!("could not count: {e:#}")),
    }
    match memora_state::backup::last(state) {
        Some((p, age)) if age <= 7 * 86_400 => line(
            Some(true),
            "last backup",
            format!("{} ago ({})", human_age(age), p.display()),
        ),
        Some((p, age)) => line(
            None,
            "last backup",
            format!(
                "{} ago ({}); run `memora-cli db backup`",
                human_age(age),
                p.display()
            ),
        ),
        None => line(
            None,
            "last backup",
            "none in state/backups; run `memora-cli db backup`".into(),
        ),
    }
    Ok(json!({ "problems": problems, "warnings": warnings }))
}

/// Summary line of `check`; true when healthy.
fn print_check_summary(v: &Value) -> bool {
    let p = v["problems"].as_u64().unwrap_or(1);
    let w = v["warnings"].as_u64().unwrap_or(0);
    if p == 0 {
        println!(
            "\n{} Database healthy{}.",
            mark(true),
            if w > 0 {
                format!(" ({w} warning(s) marked !)")
            } else {
                String::new()
            }
        );
    } else {
        println!(
            "\n{} {p} problem(s) found (marked ✗). Fix them, or restore a backup with\n  \
             `memora-cli db restore <file>` (stop the server first).",
            mark(false)
        );
    }
    p == 0
}

// ---------------------------------------------------------------------------
// vacuum
// ---------------------------------------------------------------------------

/// Drop old rows, `optimize`, `VACUUM`, `wal_checkpoint(TRUNCATE)`. Runs as the
/// owner.
pub(crate) fn vacuum(ctx: &Ctx) -> Result<Value> {
    with_db_as_owner(&ctx.state, |db| {
        let path = db.path().to_path_buf();
        let size = |p: &Path| -> u64 {
            ["", "-wal"]
                .iter()
                .filter_map(|s| std::fs::metadata(with_suffix(p, s)).ok())
                .map(|m| m.len())
                .sum()
        };
        let before = size(&path);
        let policy = memora_state::retention::RetentionPolicy::default();
        let r = memora_state::retention::prune(db, &policy, memora_state::now())?;
        println!(
            "{} Dropped old rows: activity {}, key events {}, sessions {},\n  \
             trashed keys {}, control requests {}",
            mark(true),
            r.activity,
            r.key_events,
            r.sessions,
            r.keys_purged,
            r.control_deleted + r.control_expired
        );
        let c = raw_conn(&path)?;
        c.execute_batch("PRAGMA optimize; VACUUM;")
            .context("VACUUM")?;
        let _: (i64, i64, i64) = c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        drop(c);
        let after = size(&path);
        println!(
            "{} Compacted: {} -> {} (optimize, VACUUM, WAL checkpoint+truncate)",
            mark(true),
            human_bytes(before),
            human_bytes(after)
        );
        Ok(json!({ "before": before, "after": after }))
    })
}

// ---------------------------------------------------------------------------
// shell
// ---------------------------------------------------------------------------

/// An executable named `bin` on $PATH.
fn find_in_path(bin: &str) -> Option<PathBuf> {
    std::env::var_os("PATH")?
        .to_string_lossy()
        .split(sys::PATH_LIST_SEP)
        .map(|d| Path::new(d).join(format!("{bin}{}", std::env::consts::EXE_SUFFIX)))
        .find(|p| sys::is_executable(p))
}

/// `db shell`: exec `sqlite3` on the database as the state dir owner.
fn shell(ctx: &Ctx, write: bool) -> Result<i32> {
    let db = require_db(&ctx.state)?;
    let Some(bin) = find_in_path("sqlite3") else {
        eprintln!(
            "{} The sqlite3 command-line shell is not installed.\n  Debian/Ubuntu: apt install sqlite3\n  Fedora/RHEL:   dnf install sqlite\n  Alpine:        apk add sqlite\n  Then run `memora-cli db shell` again.",
            mark(false)
        );
        return Ok(1);
    };
    if write {
        eprintln!(
            "\n  !!! WRITE MODE !!!\n  \
             Changes made here bypass Memora's checks and are NOT recorded in the\n  \
             activity log. Take a backup first (`memora-cli db backup`) and prefer\n  \
             the memora-cli commands for changes.\n"
        );
    } else {
        eprintln!(
            "Read-only shell on {} (--write allows changes).\n\
             Try .tables, .schema <table>, .quit",
            db.display()
        );
    }
    if let Some((uid, gid)) = drop_target(&ctx.state)? {
        drop_to(uid, gid)?;
    }
    let mut cmd = std::process::Command::new(bin);
    if !write {
        cmd.arg("-readonly");
    }
    cmd.arg(&db);
    Err(anyhow!("running sqlite3: {}", sys::exec(&mut cmd)))
}

// ---------------------------------------------------------------------------
// export-json
// ---------------------------------------------------------------------------

/// `db export-json [DIR]`: write the database back as the old JSON files.
fn export_json(ctx: &Ctx, dir: Option<&Path>) -> Result<i32> {
    let target = dir
        .map(|p| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()))
        .unwrap_or_else(|| ctx.state.clone());
    let v = with_db_as_owner(&ctx.state, move |db| {
        if !target.is_dir() {
            bail!("{} is not a directory", target.display());
        }
        let files = memora_state::legacy::export_json(db, &target)?;
        let files: Vec<String> = files.iter().map(|p| p.display().to_string()).collect();
        Ok(json!({ "files": files }))
    })?;
    println!("{} Wrote the old JSON files:", mark(true));
    for f in v["files"].as_array().into_iter().flatten() {
        println!("  {}", f.as_str().unwrap_or("?"));
    }
    Ok(0)
}

// ---------------------------------------------------------------------------
// Entry points
// ---------------------------------------------------------------------------

/// Print a `db` usage error and exit with status 2.
fn sub_usage(msg: &str) -> ! {
    eprintln!("memora-cli db: {msg}");
    eprintln!("Try `memora-cli db help`.");
    std::process::exit(2);
}

/// `memora-cli db <sub> ...`; `args` are everything after `db` except `--state`.
/// Returns the process exit code.
pub(crate) fn cli(ctx: &Ctx, args: &[String]) -> Result<i32> {
    let Some(sub) = args.first() else {
        eprint!("{DB_HELP}");
        return Ok(2);
    };
    let mut pos: Vec<&str> = Vec::new();
    let (mut to, mut keep, mut force, mut write) = (None, DEFAULT_KEEP, false, false);
    let mut with_seal = false;
    let mut all = false;
    let mut zip = ZipWant::default();
    let mut it = args[1..].iter();
    while let Some(a) = it.next() {
        let (flag, inline) = match a.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v.to_string())),
            _ => (a.as_str(), None),
        };
        let mut value = || {
            inline
                .clone()
                .or_else(|| it.next().cloned())
                .unwrap_or_else(|| sub_usage(&format!("{flag} needs a value")))
        };
        match (sub.as_str(), flag) {
            ("backup", "--to") => to = Some(PathBuf::from(value())),
            ("backup", "--keep") => {
                keep = value()
                    .parse()
                    .ok()
                    .filter(|n| *n > 0)
                    .unwrap_or_else(|| sub_usage("--keep expects a positive number"))
            }
            ("backup", "--with-key-seal") if inline.is_none() => with_seal = true,
            ("delete-backup", "--all") if inline.is_none() => all = true,
            ("restore", "--force") if inline.is_none() => force = true,
            ("restore", "--keep-account") if inline.is_none() => zip.keep_account = true,
            ("restore", "--yes") if inline.is_none() => zip.yes = true,
            ("restore", "--parts") => {
                zip.parts = value()
                    .split(',')
                    .map(|p| {
                        Part::parse(p.trim()).unwrap_or_else(|| {
                            sub_usage("--parts takes settings, mnemo, notes and history")
                        })
                    })
                    .collect()
            }
            ("restore", "--notes") => {
                zip.how = Notes::parse(&value())
                    .unwrap_or_else(|| sub_usage("--notes takes add, replace or exact"))
            }
            ("shell", "--write") if inline.is_none() => write = true,
            (_, f) if f.starts_with('-') && f != "-" => {
                sub_usage(&format!("`{sub}` does not take `{a}`"))
            }
            _ => pos.push(a),
        }
    }
    let max_pos = match sub.as_str() {
        "restore" | "export-json" | "backup" | "delete-backup" => 1,
        _ => 0,
    };
    if pos.len() > max_pos {
        sub_usage(&format!("`{sub}` does not take `{}`", pos[max_pos]));
    }
    match sub.as_str() {
        "help" => {
            print!("{DB_HELP}");
            Ok(0)
        }
        "backup" => {
            // `db backup PATH` is the same as `--to PATH`
            let to = to.or_else(|| pos.first().map(PathBuf::from));
            print_backup(&backup(ctx, to.as_deref(), keep, with_seal)?);
            Ok(0)
        }
        "restore" => {
            let Some(file) = pos.first() else {
                sub_usage("restore needs the backup FILE")
            };
            let file = Path::new(file);
            // A zip starts with "PK", a database with "SQLite".
            let mut head = [0; 2];
            let zipped = std::fs::File::open(file)
                .and_then(|mut f| f.read_exact(&mut head))
                .is_ok_and(|()| &head == b"PK");
            if zipped {
                restore_zip(ctx, file, zip, force)
            } else {
                restore(ctx, file, force)
            }
        }
        "delete-backup" => {
            if all == !pos.is_empty() {
                sub_usage("delete-backup needs a backup NAME or --all")
            }
            delete_backups(ctx, pos.first().copied())
        }
        "check" => Ok(if print_check_summary(&check(ctx)?) {
            0
        } else {
            1
        }),
        "vacuum" => {
            vacuum(ctx)?;
            Ok(0)
        }
        "shell" => shell(ctx, write),
        "export-json" => export_json(ctx, pos.first().map(Path::new)),
        other => sub_usage(&format!("unknown db command `{other}`")),
    }
}

/// `db delete-backup NAME|--all` and console `/db delete-backup`: the owner's password
/// first, every time (as root too: a shell on the server is not the owner's consent),
/// then the backup (or all of them) with the files beside it.
pub(crate) fn delete_backups(ctx: &Ctx, name: Option<&str>) -> Result<i32> {
    let what = name.unwrap_or("every backup in state/backups/");
    let owner = store::read(ctx, |c| {
        Ok(memora_state::owner::get(c)?.map(|o| (o.username, o.password_hash)))
    })?;
    let Some((user, hash)) = owner else {
        bail!("there is no owner account yet, so there is no password to confirm with");
    };
    if let Some(n) = name {
        if memora_state::backup::find(&ctx.state, n).is_none() {
            bail!(
                "no backup named {n} in {}",
                ctx.state.join(BACKUP_DIR).display()
            );
        }
    }
    let pw = read_password(&format!("Password of {user} to delete {what}"))?;
    if !memora_gateway::verify_password(&pw, &hash) {
        let detail = format!("{} (wrong password)", name.unwrap_or("all"));
        let _ = store::write(ctx, |tx| store::log(tx, "backup_delete_fail", &detail));
        bail!("password is incorrect; nothing was deleted");
    }
    let state = ctx.state.clone();
    let wanted = name.map(str::to_string);
    let v = as_owner(&ctx.state, move || {
        Ok(json!(memora_state::backup::remove(
            &state,
            wanted.as_deref()
        )?))
    })?;
    let removed: Vec<String> = serde_json::from_value(v)?;
    let _ = store::write(ctx, |tx| {
        store::log(tx, "backup_deleted", name.unwrap_or("all"))
    });
    if removed.is_empty() {
        println!("No backups to delete.");
    }
    for r in &removed {
        crate::ok(&format!("Deleted {r}"));
    }
    Ok(0)
}

/// A password typed without echo, or one line of stdin when it is not a terminal.
fn read_password(prompt: &str) -> Result<String> {
    use std::io::IsTerminal;
    let pw = if std::io::stdin().is_terminal() {
        dialoguer::Password::new().with_prompt(prompt).interact()?
    } else {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line)?;
        line.trim_end_matches(['\r', '\n']).to_string()
    };
    if pw.is_empty() {
        bail!("no password given; nothing was deleted");
    }
    Ok(pw)
}

/// Console `/backup`.
pub(crate) fn console_backup(ctx: &Ctx) -> Result<()> {
    print_backup(&backup(ctx, None, DEFAULT_KEEP, false)?);
    Ok(())
}

/// Console `/db [check|vacuum|backup]`.
pub(crate) fn console(ctx: &Ctx, arg: Option<&str>) -> Result<()> {
    match arg {
        Some("check") => {
            print_check_summary(&check(ctx)?);
        }
        Some("vacuum") => {
            vacuum(ctx)?;
        }
        Some("backup") => console_backup(ctx)?,
        Some(a) if a.starts_with("delete-backup") => match a["delete-backup".len()..].trim() {
            "" => println!("Usage: /db delete-backup NAME   or   /db delete-backup --all"),
            "--all" => {
                delete_backups(ctx, None)?;
            }
            n => {
                delete_backups(ctx, Some(n))?;
            }
        },
        other => {
            if let Some(o) = other {
                println!("Unknown /db command `{o}`.");
            }
            println!("State database {}:", ctx.state.join(DB_FILE).display());
            println!("  /db check   health check: damage, permissions, sizes, last backup");
            println!("  /db backup  safe copy now (same as /backup)");
            println!("  /db vacuum  tidy up: drop old log rows, compact the file");
            println!(
                "  /db delete-backup NAME|--all  delete backups (asks for the owner's password)"
            );
            println!("Restore, shell and export-json: see `memora-cli db help`.");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use memora_state::backup::rotation_set;

    fn fresh(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "memora-cli-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        drop(Db::open(&d).unwrap());
        d
    }

    fn mnemo_db(state: &Path, x: i64) {
        let c = memora_state::Connection::open(state.join(memora_state::assistant::FILE)).unwrap();
        c.execute_batch(&format!("CREATE TABLE t (x); INSERT INTO t VALUES ({x});"))
            .unwrap();
    }

    fn mnemo_x(state: &Path) -> i64 {
        let c = memora_state::Connection::open(state.join(memora_state::assistant::FILE)).unwrap();
        c.query_row("SELECT x FROM t", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn backup_takes_mnemo_and_leaves_the_key_seal_out_unless_asked() {
        let state = fresh("backup");
        std::fs::write(state.join(SEAL_FILE), [7u8; 32]).unwrap();
        mnemo_db(&state, 1);

        let v = memora_state::backup::create(&state, None, 2, false).unwrap();
        let p1 = PathBuf::from(v["path"].as_str().unwrap());
        assert!(sidecar(&p1, MNEMO_SUFFIX).is_file());
        assert!(
            !sidecar(&p1, SEAL_FILE).exists(),
            "key seal copied without asking"
        );
        assert_eq!(v["key_seal_exists"], json!(true));

        let v = memora_state::backup::create(&state, None, 2, true).unwrap();
        let p2 = PathBuf::from(v["path"].as_str().unwrap());
        assert_eq!(std::fs::read(sidecar(&p2, SEAL_FILE)).unwrap(), [7u8; 32]);
        #[cfg(unix)]
        assert_eq!(
            std::fs::metadata(sidecar(&p2, SEAL_FILE)).unwrap().mode() & 0o777,
            0o600
        );

        // Rotation (keep 1) takes the files beside a removed backup with it, and the
        // sidecars are never counted as backups themselves.
        let v = memora_state::backup::create(&state, None, 1, false).unwrap();
        let p3 = PathBuf::from(v["path"].as_str().unwrap());
        for p in [&p1, &p2] {
            assert!(!p.exists());
            assert!(!sidecar(p, MNEMO_SUFFIX).exists() && !sidecar(p, SEAL_FILE).exists());
        }
        assert!(p3.is_file() && sidecar(&p3, MNEMO_SUFFIX).is_file());
        assert_eq!(rotation_set(&state.join(BACKUP_DIR)).len(), 1);
        std::fs::remove_dir_all(&state).ok();
    }

    #[test]
    fn a_failed_side_copy_leaves_the_backup_standing() {
        let state = fresh("side-fail");
        std::fs::write(state.join(memora_state::assistant::FILE), b"not a database").unwrap();
        let v = memora_state::backup::create(&state, None, 5, false).unwrap();
        let p = PathBuf::from(v["path"].as_str().unwrap());
        assert!(p.is_file(), "the main backup is kept");
        assert!(
            v["mnemo"].is_null() && !sidecar(&p, MNEMO_SUFFIX).exists(),
            "{v}"
        );
        assert!(v["warnings"][0].as_str().unwrap().contains("Mnemo"), "{v}");
        std::fs::remove_dir_all(&state).ok();
    }

    #[test]
    fn unique_numbers_before_every_extension() {
        let d = fresh("unique");
        let a = d.join("memora-1.mnemo.sqlite3");
        assert_eq!(unique(&a), a);
        std::fs::write(&a, b"").unwrap();
        assert_eq!(unique(&a), d.join("memora-1-2.mnemo.sqlite3"));
        std::fs::remove_dir_all(&d).ok();
    }

    /// A whole restore: the state database, Mnemo's and the key seal come back as a set,
    /// and every file they replace is kept beside the replaced state database.
    #[test]
    fn restore_brings_back_the_set_and_keeps_what_it_replaced() {
        let state = fresh("restore");
        mnemo_db(&state, 1);
        std::fs::write(state.join(SEAL_FILE), [1u8; 32]).unwrap();
        let v = memora_state::backup::create(&state, None, 5, true).unwrap();
        let p = PathBuf::from(v["path"].as_str().unwrap());
        let mnemo = std::fs::read(sidecar(&p, MNEMO_SUFFIX)).unwrap();
        let seal = std::fs::read(sidecar(&p, SEAL_FILE)).unwrap();

        // Another state with its own Mnemo database and key seal.
        let other = fresh("restore-into");
        mnemo_db(&other, 2);
        std::fs::write(other.join(SEAL_FILE), [9u8; 32]).unwrap();
        let main = restore_inner(&other, "test", &std::fs::read(&p).unwrap()).unwrap();
        let previous = PathBuf::from(main["previous"].as_str().unwrap());
        let r = restore_sidecars(&other, Some(&previous), Some(&mnemo), Some(&seal));
        assert_eq!(mnemo_x(&other), 1);
        assert_eq!(r["key_seal"], json!("replaced"), "{r}");
        assert_eq!(std::fs::read(other.join(SEAL_FILE)).unwrap(), [1u8; 32]);
        let kept_mnemo = PathBuf::from(r["mnemo_previous"].as_str().unwrap());
        let kept_seal = PathBuf::from(r["key_seal_previous"].as_str().unwrap());
        assert_eq!(kept_mnemo, sidecar(&previous, MNEMO_SUFFIX));
        assert_eq!(kept_seal, sidecar(&previous, SEAL_FILE));
        assert_eq!(std::fs::read(&kept_seal).unwrap(), [9u8; 32]);
        #[cfg(unix)]
        assert_eq!(
            std::fs::metadata(other.join(SEAL_FILE)).unwrap().mode() & 0o777,
            0o600
        );

        // The same seal again changes nothing; into a state without one it is restored.
        let r = restore_sidecars(&other, None, None, Some(&seal));
        assert_eq!(r["key_seal"], json!("same"));
        std::fs::remove_file(other.join(SEAL_FILE)).unwrap();
        let r = restore_sidecars(&other, None, None, Some(&seal));
        assert_eq!(r["key_seal"], json!("restored"));

        // A damaged Mnemo file is refused and the current database stays.
        let r = restore_sidecars(&other, None, Some(b"not a database"), None);
        assert!(r["mnemo"]["error"].is_string(), "{r}");
        assert_eq!(mnemo_x(&other), 1);
        std::fs::remove_dir_all(&state).ok();
        std::fs::remove_dir_all(&other).ok();
    }
}
