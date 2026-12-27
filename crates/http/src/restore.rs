//! `/api/restore`: put a backup back from the web UI (see [`memora_state::restore`]). For the
//! signed-in owner only; starting one takes their password, on top of the backup's own when it
//! is locked. Opening and preparing a large backup takes longer than a request may, so both run
//! by themselves and the page asks how they are getting on.
//!
//! * `GET /api/restore` -> `{last, account, vault, history}`: how the last one went and what
//!   there is now
//! * `POST /api/restore/seen` -> the message about the last one is put away
//! * `POST /api/restore/upload` -> `{id}`; then the file in pieces, in order:
//!   `POST /api/restore/upload/{id}?at=<bytes so far>` -> `{size}`
//! * `POST /api/restore/look` `{from, name, id?, password?}` -> `{id}`; `from` is `auto` (a
//!   backup of the plan), `server` (one in `state/backups`), `path` (a file on the server, its
//!   whole path in `name`) or `upload`
//! * `GET /api/restore/job/{id}` -> `{state}`: `working`; `locked` (with `about`); `password`
//!   (the wrong one); `open` (with `look`); `restarting`; `failed` (with `error`)
//! * `POST /api/restore/start` `{id, parts, notes, keep_account, current}` -> prepares it, then
//!   the server starts again and puts it in place
//! * `POST /api/restore/cancel` `{id}`

use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::HeaderMap,
    response::{IntoResponse, Json, Response},
    routing::{get, post},
    Extension, Router,
};
use memora_state::backup;
use memora_state::restore::{self, Notes, Part, Refused, Want};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use crate::api::{act, bad};
use crate::backups::confirm_owner;
use crate::review::{failed, owner_acts, owner_only};
use crate::{ApiKeyCaller, AppState};

const BODY_LIMIT: usize = 16 * 1024;
/// One piece of an upload. Small enough for the proxies people put in front.
const PIECE_LIMIT: usize = 9 * 1024 * 1024;
const UPLOADED: &str = "upload";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/restore", get(h_get))
        .route("/api/restore/seen", post(h_seen))
        .route("/api/restore/upload", post(h_begin))
        .route("/api/restore/look", post(h_look))
        .route("/api/restore/job/{id}", get(h_job))
        .route("/api/restore/start", post(h_start))
        .route("/api/restore/cancel", post(h_cancel))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .route(
            "/api/restore/upload/{id}",
            post(h_piece).layer(DefaultBodyLimit::max(PIECE_LIMIT)),
        )
}

/// How each restore is getting on, by id. Gone with the server, as are the restores.
fn jobs() -> MutexGuard<'static, HashMap<String, Value>> {
    static JOBS: OnceLock<Mutex<HashMap<String, Value>>> = OnceLock::new();
    JOBS.get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn working(id: &str) -> bool {
    jobs().get(id).is_some_and(|j| j["state"] == "working")
}

fn set_job(id: &str, v: Value) {
    let mut all = jobs();
    if all.len() > 50 {
        all.retain(|_, j| j["state"] == "working");
    }
    all.insert(id.into(), v);
}

async fn h_get(State(st): State<AppState>, key: Option<Extension<ApiKeyCaller>>) -> Response {
    if let Err(r) = owner_only(&key) {
        return r;
    }
    let v = crate::blocking(move || {
        let vault = st.vault_path().map(PathBuf::from);
        json!({
            "last": restore::last(st.db.state_dir()),
            "account": st.db.read(memora_state::owner::owner_name).ok().flatten(),
            "vault": vault,
            "history": vault.is_some_and(|v| v.join(".git").exists()),
        })
    })
    .await;
    Json(v).into_response()
}

async fn h_seen(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
) -> Response {
    if let Err(r) = owner_acts(&key, &headers) {
        return r;
    }
    let state = st.db.state_dir();
    if let Some(mut last) = restore::last(state) {
        last.seen = true;
        if let Err(e) = restore::put_last(state, &last) {
            return failed(e);
        }
    }
    Json(json!({"ok": true})).into_response()
}

async fn h_begin(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
) -> Response {
    if let Err(r) = owner_acts(&key, &headers) {
        return r;
    }
    let made = restore::begin(st.db.state_dir()).and_then(|(id, dir)| {
        backup::create_private(&dir.join(UPLOADED))?;
        Ok(id)
    });
    match made {
        Ok(id) => Json(json!({ "id": id })).into_response(),
        Err(e) => failed(e),
    }
}

#[derive(Deserialize)]
struct At {
    at: u64,
}

/// The next piece of an upload. One that arrives twice, or out of order, is refused with the
/// size so far, so the page can go on from there.
async fn h_piece(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<At>,
    body: Bytes,
) -> Response {
    if let Err(r) = owner_acts(&key, &headers) {
        return r;
    }
    let done = crate::blocking(move || -> anyhow::Result<(bool, u64)> {
        let gone = || anyhow::anyhow!("this restore is gone; start again");
        let dir = restore::work(st.db.state_dir(), &id).ok_or_else(gone)?;
        let to = dir.join(UPLOADED);
        let mut f = std::fs::OpenOptions::new().append(true).open(&to)?;
        let size = f.metadata()?.len();
        if size != q.at {
            return Ok((false, size));
        }
        if let Some((free, _)) = restore::disk(&dir) {
            if free < body.len() as u64 + (64 << 20) {
                anyhow::bail!("the disk of the server is full");
            }
        }
        f.write_all(&body)?;
        Ok((true, size + body.len() as u64))
    })
    .await;
    match done {
        Ok((ok, size)) => Json(json!({"ok": ok, "size": size})).into_response(),
        Err(e) => failed(e),
    }
}

async fn h_look(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if let Err(r) = owner_acts(&key, &headers) {
        return r;
    }
    let text = |k: &str| b[k].as_str().unwrap_or("").trim().to_string();
    let (from, name, old) = (text("from"), text("name"), text("id"));
    let password = b["password"].as_str().map(str::to_string);
    if working(&old) {
        return bad("this backup is being opened already");
    }
    let state = st.db.state_dir().to_path_buf();
    let found = crate::blocking(move || -> anyhow::Result<(String, PathBuf, String)> {
        let short = |p: &std::path::Path| {
            let n = p.file_name().unwrap_or_default();
            n.to_string_lossy().to_string()
        };
        let missing = || anyhow::anyhow!("no such backup");
        let file = match from.as_str() {
            "auto" => crate::autobackup::find(&st.db, &name).ok_or_else(missing)?,
            "server" => backup::find(st.db.state_dir(), &name).ok_or_else(missing)?,
            "path" => {
                let p = PathBuf::from(&name);
                if !memora_state::is_absolute_path(&name) {
                    anyhow::bail!("enter the whole path of the file, such as /mnt/usb/backup.zip");
                }
                if !p.is_file() {
                    anyhow::bail!("there is no such file on the server, or Memora may not read it");
                }
                p
            }
            "upload" => {
                let dir = restore::work(st.db.state_dir(), &old).ok_or_else(missing)?;
                return Ok((old.clone(), dir.join(UPLOADED), name));
            }
            _ => anyhow::bail!("from: auto, server, path or upload"),
        };
        // A second try with a password goes on where the first one stopped.
        let id = match restore::work(st.db.state_dir(), &old) {
            Some(_) => old.clone(),
            None => restore::begin(st.db.state_dir())?.0,
        };
        Ok((id, file.clone(), short(&file)))
    })
    .await;
    let (id, file, name) = match found {
        Ok(f) => f,
        Err(e) => return failed(e),
    };
    set_job(&id, json!({"state": "working"}));
    let job = id.clone();
    tokio::task::spawn_blocking(move || {
        let v = match restore::look(&state, &job, &file, &name, password.as_deref()) {
            Ok(l) => json!({"state": "open", "look": l}),
            Err(Refused::Locked(about)) => json!({"state": "locked", "about": about}),
            Err(Refused::Password) => json!({"state": "password"}),
            Err(Refused::Other(e)) => {
                tracing::warn!("a backup could not be opened: {e:#}");
                json!({"state": "failed", "error": format!("{e:#}")})
            }
        };
        set_job(&job, v);
    });
    Json(json!({ "id": id })).into_response()
}

async fn h_job(key: Option<Extension<ApiKeyCaller>>, Path(id): Path<String>) -> Response {
    if let Err(r) = owner_only(&key) {
        return r;
    }
    match jobs().get(&id) {
        Some(v) => Json(v.clone()).into_response(),
        None => failed("this restore is gone; start again"),
    }
}

async fn h_cancel(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if let Err(r) = owner_acts(&key, &headers) {
        return r;
    }
    let id = b["id"].as_str().unwrap_or("").to_string();
    // One at work cleans up nothing under its own feet; it is swept away a day later.
    if !working(&id) {
        jobs().remove(&id);
        crate::blocking(move || restore::forget(st.db.state_dir(), &id)).await;
    }
    Json(json!({"ok": true})).into_response()
}

async fn h_start(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if let Err(r) = owner_acts(&key, &headers) {
        return r;
    }
    let id = b["id"].as_str().unwrap_or("").to_string();
    let parts: Vec<Part> = b["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| Part::parse(p.as_str()?))
        .collect();
    let Some(how) = Notes::parse(b["notes"].as_str().unwrap_or("add")) else {
        return bad("notes: add, replace or exact");
    };
    if parts.is_empty() {
        return bad("choose what to restore");
    }
    let look = jobs().get(&id).cloned().unwrap_or(Value::Null);
    if look["state"] != "open" {
        return bad("open the backup first");
    }
    let name = look["look"]["name"].as_str().unwrap_or("").to_string();
    let user = match confirm_owner(&st, &headers, &b, "backup_restore_fail", &name).await {
        Ok(u) => u,
        Err(r) => return r,
    };
    // No backup is made of files that are being replaced, and none is cut off by the restart.
    let Some(turn) = crate::autobackup::Turn::take() else {
        return bad("a backup is being made; try again when it is done");
    };
    act(&st, &headers, "backup_restore", Some(&user), &name);
    set_job(&id, json!({"state": "working"}));
    let want = Want {
        parts,
        how,
        keep_account: b["keep_account"] != false,
    };
    tokio::task::spawn_blocking(move || {
        let vault = st.vault_path().map(PathBuf::from);
        match restore::stage(st.db.state_dir(), &id, &want, vault.as_deref()) {
            Ok(()) => {
                set_job(&id, json!({"state": "restarting"}));
                tracing::warn!("restarting to restore the backup {name}");
                // The page asks once more before the server goes.
                std::thread::sleep(Duration::from_millis(1500));
                crate::shutdown::request_restart();
                // Kept until the end: nothing else starts a backup now.
                std::mem::forget(turn);
            }
            Err(e) => {
                tracing::warn!("a restore was not started: {e:#}");
                // What was picked can be changed and tried again.
                let mut v = look;
                v["error"] = json!(format!("{e:#}"));
                set_job(&id, v);
            }
        }
    });
    Json(json!({"ok": true, "at": memora_state::now()})).into_response()
}

/// After a start that carried out a restore: the history takes note of what came back.
pub fn settle(st: &AppState) {
    let state = st.db.state_dir().to_path_buf();
    let Some(mut last) = restore::last(&state).filter(|l| l.commit) else {
        return;
    };
    let store = st.store.clone();
    std::thread::spawn(move || {
        let store = store.lock().unwrap_or_else(|e| e.into_inner());
        store.git_commit(&format!("restore: {}", last.name));
        last.commit = false;
        let _ = restore::put_last(&state, &last);
    });
}
