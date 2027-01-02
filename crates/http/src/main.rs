//! `memora`: HTTP and MCP server entry point.
//!
//! Env: `MEMORA_STATE` (holds `memora.db`), `MEMORA_PORT` (8400), `MEMORA_BIND`
//! (127.0.0.1), `MEMORA_ARM_TTL` (300), `MEMORA_TRUSTED_PROXIES`, `MEMORA_VAULT`
//! (suggested vault only), plus those in `memora_gateway::EnvConfig`. Values stored
//! with `memora-cli config` win over the environment, except the two secrets.

use memora_core::MemoryStore;
use memora_http::guard::Guard;
use memora_http::{build_router, cache, init_tracing, AppState};
use memora_state::Db;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

fn env_or(k: &str, d: &str) -> String {
    std::env::var(k).unwrap_or_else(|_| d.to_string())
}

/// Resolve the UI asset directory: `MEMORA_ASSETS`, then `assets` next to the
/// executable, then `<crate>/assets`, then relative to the working directory.
fn find_assets(explicit: &str) -> String {
    if !explicit.is_empty() && Path::new(explicit).is_dir() {
        return explicit.to_string();
    }
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join("assets")))
        .filter(|d| d.join("index.html").is_file())
    {
        return dir.to_string_lossy().into_owned();
    }
    let candidates = [
        concat!(env!("CARGO_MANIFEST_DIR"), "/assets"),
        "memora/crates/http/assets",
    ];
    for c in candidates {
        if Path::new(c).is_dir() {
            return c.to_string();
        }
    }
    candidates[0].to_string()
}

/// Startup work before the runtime exists (it changes the process environment, which
/// must happen single-threaded). Returns the database and lines to log later.
fn open_state(state: &Path) -> anyhow::Result<(Db, Vec<String>)> {
    let mut log = Vec::new();
    let db = Db::open(state).map_err(|e| {
        anyhow::anyhow!(
            "cannot open the state database in {} (it must be writable by this user): {e}",
            state.display()
        )
    })?;
    // The catalog first: imported per-key tool lists reference it.
    let sync = memora_mcp::sync_catalog(&db)?;
    if !sync.is_empty() {
        log.push(format!(
            "tool catalog synced: {} added, retired {:?}, revived {:?}",
            sync.added.len(),
            sync.retired,
            sync.revived
        ));
    }
    let report = memora_state::legacy::import_legacy(&db, state)?;
    match report.status {
        memora_state::legacy::ImportStatus::Imported => log.push(format!(
            "legacy JSON state imported: rows {:?}, skipped {:?}, secrets dropped {:?}, archived to {}",
            report.rows,
            report.skipped,
            report.dropped_secrets,
            report
                .archived_to
                .as_deref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "-".into()),
        )),
        status => log.push(format!("legacy JSON import: {status:?}")),
    }
    let applied = db.read(memora_state::config::apply_to_env)?;
    log.push(format!(
        "settings applied from the state database: {applied:?}"
    ));
    for line in provision(&db)? {
        log.push(line);
    }
    Ok((db, log))
}

/// Environment defaults (owner, API key, vault) applied to the database. Never
/// overwrites an existing owner or a configured vault.
fn provision(db: &Db) -> anyhow::Result<Vec<String>> {
    let cfg = memora_gateway::env_config();
    let mut lines = Vec::new();
    let mut input = memora_state::config::Provision::default();
    if let Some(pw) = &cfg.admin_password {
        if let Some(owner) = db.read(memora_state::owner::owner_name)? {
            lines.push(format!(
                "MEMORA_ADMIN_PASSWORD ignored: owner {owner} already exists"
            ));
        } else if pw.chars().count() < 10 {
            lines.push(
                "MEMORA_ADMIN_PASSWORD is shorter than 10 characters; no owner created".into(),
            );
        } else {
            input.owner = Some((cfg.admin_user.clone(), memora_gateway::hash_password(pw)?));
        }
    }
    if let Some(key) = &cfg.api_key {
        if key.len() < 24 {
            lines.push("MEMORA_API_KEY is shorter than 24 characters; ignored".into());
        } else {
            input.api_key = Some(memora_state::config::ProvisionKey {
                hash: memora_gateway::hash_api_key(key),
                prefix: memora_gateway::key_prefix(key),
            });
        }
    }
    if cfg.vault_auto && db.read(memora_state::settings::configured_vault)?.is_none() {
        match db.read(memora_state::settings::suggested_vault)? {
            Some(v) => {
                let p = Path::new(&v);
                let _ = std::fs::create_dir_all(p);
                if memora_gateway::dir_writable(p) {
                    input.vault_auto = Some(v);
                } else {
                    lines.push(format!(
                        "MEMORA_VAULT_AUTO: {v} is not writable; vault left unset"
                    ));
                }
            }
            None => lines.push("MEMORA_VAULT_AUTO is set but MEMORA_VAULT is empty".into()),
        }
    }
    let now = memora_state::now();
    lines.extend(db.write(|tx| memora_state::config::provision(tx, &input, now))?);
    Ok(lines)
}

/// A setting: stored row, else process environment, else the built-in default.
fn setting(db: &Db, key: &str, default: &str) -> String {
    db.read(|c| memora_state::config::effective(c, key))
        .ok()
        .flatten()
        .unwrap_or_else(|| default.to_string())
}

const USAGE: &str = "\
memora - HTTP + MCP server for a Memora markdown vault (web UI, /mcp, /ws on one port)

Usage: memora [--help | --version]

Configured through the environment (most settings can also be stored in the
state database with `memora-cli config`; a stored value wins):
  MEMORA_STATE      state folder holding memora.db (default: ./state)
  MEMORA_VAULT      suggested vault folder (MEMORA_VAULT_AUTO=true to use it)
  MEMORA_PORT       listen port (default 8400)
  MEMORA_BIND       listen address (default 127.0.0.1)
  MEMORA_ASSETS     web UI asset folder
  MEMORA_AGENT_PROFILES_DIR  optional directory for generated agent profiles
  MEMORA_ADMIN_USER, MEMORA_ADMIN_PASSWORD[_FILE]  owner created at first start
  MEMORA_API_KEY[_FILE]                            API key installed at start
  MEMORA_BASE_URL, MEMORA_DOMAIN, MEMORA_TRUSTED_PROXIES, MEMORA_ARM_TTL, RUST_LOG
  MEMORA_CA_FILE    more certificates (PEM) to trust for what Memora connects to

Options:
  -h, --help        print this help and exit
  -V, --version     print the version and exit

Operator console (setup codes, keys, sessions, backups): memora-cli
";

/// What the command line asks for. Checked before any state is opened.
#[derive(Debug, PartialEq, Eq)]
enum ArgAction {
    Run,
    Help,
    Version,
    Unknown(String),
}

fn parse_args(args: impl IntoIterator<Item = String>) -> ArgAction {
    let mut action = ArgAction::Run;
    for a in args {
        match a.as_str() {
            "-h" | "--help" | "help" => return ArgAction::Help,
            "-V" | "--version" => action = ArgAction::Version,
            _ => return ArgAction::Unknown(a),
        }
    }
    action
}

fn main() -> anyhow::Result<()> {
    limit_malloc_arenas();
    match parse_args(std::env::args().skip(1)) {
        ArgAction::Run => {}
        ArgAction::Help => {
            print!("{USAGE}");
            return Ok(());
        }
        ArgAction::Version => {
            println!("memora {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        ArgAction::Unknown(a) => {
            eprintln!("memora: unknown option: {a}\n");
            eprint!("{USAGE}");
            std::process::exit(2);
        }
    }
    // As it was given to this process: the settings below are added to it, and a restart after
    // a restore must not carry the old ones over.
    let env: Vec<_> = std::env::vars_os().collect();
    let state = env_or("MEMORA_STATE", "state");
    let restored = memora_state::restore::apply(Path::new(&state));
    let (db, mut startup_log) = open_state(Path::new(&state))?;
    if let Some(r) = restored {
        let how = if r.ok {
            format!("restored from {}", r.name)
        } else {
            format!("the restore of {} failed: {}", r.name, r.error)
        };
        memora_state::activity::log_activity(&db, "state_restored", None, None, &how);
        startup_log.push(how);
    }
    // RUST_LOG may come from the database, so tracing starts after apply_to_env.
    init_tracing();
    for line in &startup_log {
        tracing::info!("{line}");
    }
    raise_open_file_limit();
    tokio::runtime::Runtime::new()?.block_on(serve(state, db, env))
}

/// Open files the server asks for: 1024 concurrent requests plus sockets, database,
/// logs and git exceed the usual soft limit, and past it accept fails.
#[cfg_attr(not(unix), allow(dead_code))]
const WANT_OPEN_FILES: u64 = 16_384;

/// The soft open-file limit to set given the current `soft` and `hard` limits, or `None`
/// to leave it: never lowered, never above the hard limit.
#[cfg_attr(not(unix), allow(dead_code))]
fn open_file_target(soft: u64, hard: u64) -> Option<u64> {
    let want = WANT_OPEN_FILES.min(hard);
    (want > soft).then_some(want)
}

/// Cap glibc's malloc arenas, before any thread starts. By default each worker thread
/// may get an arena of its own (up to eight per CPU), and memory freed there is rarely
/// handed back, so many agents at once leave the server several times larger than its
/// working set. Two arenas keep that down at no measurable cost. `MALLOC_ARENA_MAX` in
/// the environment still wins. Other C libraries (musl) have no arenas.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn limit_malloc_arenas() {
    if std::env::var_os("MALLOC_ARENA_MAX").is_none() {
        // SAFETY: called first thing in main, while this is the only thread.
        unsafe {
            libc::mallopt(libc::M_ARENA_MAX, 2);
        }
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn limit_malloc_arenas() {}

/// Raise the soft open-file limit towards [`WANT_OPEN_FILES`] (within the hard limit).
#[cfg(unix)]
fn raise_open_file_limit() {
    let mut lim = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `lim` is a valid, writable rlimit for the duration of the calls.
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) != 0 {
            return;
        }
        let Some(to) = open_file_target(lim.rlim_cur, lim.rlim_max) else {
            return;
        };
        let from = lim.rlim_cur;
        lim.rlim_cur = to;
        if libc::setrlimit(libc::RLIMIT_NOFILE, &lim) == 0 {
            tracing::debug!(from, to, "open file limit raised");
        } else {
            tracing::warn!(from, to, "could not raise the open file limit");
        }
    }
}

#[cfg(not(unix))]
fn raise_open_file_limit() {}

/// Resolves on Ctrl-C, SIGTERM (systemd stop) or a shutdown asked for in the browser.
async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = term => {},
        _ = memora_http::shutdown::requested() => {},
    }
    tracing::info!("shutting down");
    // Open live streams (chat watchers) would hold the graceful shutdown: end them.
    memora_http::assistant::live::shutdown();
}

type Env = Vec<(std::ffi::OsString, std::ffi::OsString)>;

/// Start this program again in place of this process, so whatever watches it (systemd, Docker,
/// a terminal) sees it going on.
fn start_again(env: Env) -> ! {
    let exe = std::env::current_exe().map(|p| {
        // An update replaced the file: the new one is at the same path.
        let s = p.to_string_lossy().into_owned();
        s.strip_suffix(" (deleted)").map(Into::into).unwrap_or(p)
    });
    if let Ok(exe) = exe {
        let mut again = std::process::Command::new(exe);
        again
            .args(std::env::args_os().skip(1))
            .env_clear()
            .envs(env);
        #[cfg(unix)]
        {
            let e = std::os::unix::process::CommandExt::exec(&mut again);
            tracing::error!("could not start again: {e}");
        }
        #[cfg(not(unix))]
        match again.spawn() {
            Ok(_) => std::process::exit(0),
            Err(e) => tracing::error!("could not start again: {e}"),
        }
    }
    std::process::exit(1)
}

async fn serve(state: String, db: Db, env: Env) -> anyhow::Result<()> {
    let port: u16 = setting(&db, "MEMORA_PORT", "8400").parse().unwrap_or(8400);
    let bind = setting(&db, "MEMORA_BIND", "127.0.0.1");
    let trusted = setting(&db, "MEMORA_TRUSTED_PROXIES", "");
    let domains = memora_gateway::env_config().domains;
    let vault = db.read(memora_state::settings::configured_vault)?;

    // Without a vault the store points nowhere; the vault gate keeps its routes closed.
    let store = Arc::new(Mutex::new(MemoryStore::new(vault.as_deref().unwrap_or(""))));
    if vault.is_some() {
        // Warm the note index so the first search is quick.
        let warm = store.clone();
        let root = std::path::PathBuf::from(vault.clone().unwrap_or_default());
        std::thread::spawn(move || {
            // Temp files of a save cut short by a crash or power loss (see write_atomic);
            // a live save renames its temp file within milliseconds.
            let n =
                memora_core::vault::sweep_temp_files(&root, std::time::Duration::from_secs(600));
            if n > 0 {
                tracing::info!("removed {n} leftover temp file(s) from an interrupted save");
            }
            let _ = warm.lock().unwrap_or_else(|e| e.into_inner()).reindex();
        });
    }

    // Realtime hub: the `.events.jsonl` write point plus the WebSocket fan-out.
    if let Some(v) = &vault {
        memora_core::events::hub().set_events_path(std::path::PathBuf::from(format!(
            "{}/.events.jsonl",
            v.trim_end_matches('/')
        )));
    } else {
        let suggested = db
            .read(memora_state::settings::suggested_vault)
            .ok()
            .flatten();
        tracing::warn!(
            suggested = %suggested.unwrap_or_default(),
            "no vault configured: choose one in the web UI (Settings) or with memora-cli vault"
        );
    }

    let assets = find_assets(&env_or("MEMORA_ASSETS", ""));
    let profiles_dir = PathBuf::from(env_or("MEMORA_AGENT_PROFILES_DIR", ""));
    let app_state = AppState::new(db, store, assets.clone(), Guard::new(&trusted), domains)?
        .with_profiles_dir(profiles_dir);
    tracing::info!(
        vault = %vault.as_deref().unwrap_or("(not configured)"), state = %state, port, bind, assets = %assets,
        keys = cache::rd(&app_state.cache.keys).len(),
        owner = cache::rd(&app_state.cache.owner).is_some(),
        rules = cache::rd(&app_state.cache.access).rules.len(),
        "Memora HTTP server starting"
    );
    cache::spawn_background(&app_state);
    memora_http::assistant::mentions::watch(&app_state);
    memora_http::assistant::mentions::follow_moves(&app_state);
    memora_http::images::load_media_settings(&app_state);
    memora_http::storage::spawn(&app_state);
    memora_http::webhooks::spawn(&app_state);
    memora_http::assistant::schedules::spawn(&app_state);
    memora_http::autobackup::spawn(&app_state);
    memora_http::assistant::docs::serve(&app_state);
    memora_http::restore::settle(&app_state);
    memora_mcp::review::sweep(std::path::Path::new(&state));
    memora_http::release::spawn();

    let router = build_router(app_state.clone());
    let addr = format!("{bind}:{port}");
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!("listening on http://{addr}");
    let state_dir = std::path::PathBuf::from(&state);
    if let Err(e) = memora_http::shutdown::publish_stop_token(&state_dir) {
        tracing::warn!("cannot write the stop token for memora-cli stop: {e}");
    }
    let served = axum::serve(
        listener,
        router.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown({
        let st = app_state.clone();
        async move {
            shutdown_signal().await;
            // Replies still running are kept as far as they got and their streams end.
            let _ = tokio::task::spawn_blocking(move || memora_http::assistant::salvage(&st)).await;
        }
    })
    .await;
    memora_http::shutdown::withdraw_stop_token(&state_dir);
    served?;
    // Buffered key usage and session activity are written before exit.
    let st = app_state.clone();
    let _ = tokio::task::spawn_blocking(move || cache::flush_all(&st)).await;
    // A reply cut or still waiting on a slow provider runs on a blocking thread the runtime
    // would wait for on its way out (up to the provider's read timeout): everything that
    // matters is written, so leave now.
    tracing::info!("stopped");
    if memora_http::shutdown::restarts() {
        start_again(env);
    }
    std::process::exit(0)
}

#[cfg(test)]
mod limit_tests {
    use super::{open_file_target, WANT_OPEN_FILES};

    #[test]
    fn open_file_limit_is_raised_within_the_hard_limit() {
        assert_eq!(open_file_target(1024, 1_048_576), Some(WANT_OPEN_FILES));
        assert_eq!(open_file_target(1024, 4096), Some(4096));
        assert_eq!(open_file_target(1024, u64::MAX), Some(WANT_OPEN_FILES));
        // Never lowered, nothing to do at or above the target.
        assert_eq!(open_file_target(65_536, 1_048_576), None);
        assert_eq!(open_file_target(WANT_OPEN_FILES, WANT_OPEN_FILES), None);
        assert_eq!(open_file_target(1024, 1024), None);
    }
}

#[cfg(test)]
mod args_tests {
    use super::{parse_args, ArgAction};

    fn p(a: &[&str]) -> ArgAction {
        parse_args(a.iter().map(|s| s.to_string()))
    }

    #[test]
    fn help_version_and_unknown_are_handled_before_start() {
        assert_eq!(p(&[]), ArgAction::Run);
        assert_eq!(p(&["--help"]), ArgAction::Help);
        assert_eq!(p(&["-h"]), ArgAction::Help);
        assert_eq!(p(&["--version"]), ArgAction::Version);
        assert_eq!(p(&["-V"]), ArgAction::Version);
        assert_eq!(p(&["--port"]), ArgAction::Unknown("--port".into()));
        assert_eq!(p(&["serve"]), ArgAction::Unknown("serve".into()));
        assert_eq!(p(&["-V", "--bogus"]), ArgAction::Unknown("--bogus".into()));
        assert_eq!(
            p(&["--bogus", "--help"]),
            ArgAction::Unknown("--bogus".into())
        );
    }
}
