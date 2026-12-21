//! `/api/backups`: backups of the state database from the web UI, the same backups as
//! `memora-cli db backup` (see [`memora_state::backup`]). The signed-in owner or an
//! `admin` key may list and make them; only the signed-in owner may download one, after
//! entering their password. The key seal is never part of a web backup or download, so
//! a downloaded copy cannot unseal stored keys.
//!
//! * `GET /api/backups` -> `{keep, backups:[{name, size, modified, kind, mnemo,
//!   mnemo_size, key_seal}]}`, newest first
//! * `POST /api/backups` -> makes one now: `{ok, name, size, mnemo, warnings, removed,
//!   keep, backups}`
//! * `POST /api/backups/download` `{name, current}` -> a zip of that backup and the
//!   Mnemo database beside it; `{new: true, current}` makes a backup first and sends
//!   that one (its name in `x-memora-backup`)
//! * `POST /api/backups/delete` `{name, current}` or `{all: true, current}` -> deletes
//!   one backup or every one, with the files beside them: `{ok, removed, keep, backups}`
//!
//! Downloading and deleting need the signed-in owner and their password on every call
//! (an `admin` key is refused): see [`confirm_owner`].

use axum::{
    extract::{DefaultBodyLimit, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Json, Response},
    routing::{get, post},
    Extension, Router,
};
use memora_state::backup::{self, DEFAULT_KEEP, MNEMO_SUFFIX};
use serde_json::{json, Value};
use std::io::Write;

// The wrong-password pause of showing keys, on a slot of its own.
use crate::api::reveal_limit as password_limit;
use crate::api::{
    act, bad, body_str, client_ip, csrf_fail, csrf_ok, find_user, forbidden, unauthorized,
    MAX_PASSWORD_BYTES,
};
use crate::{cache, ApiKeyCaller, AppState};

/// Body cap for these requests (a name and a password).
const BODY_LIMIT: usize = 8 * 1024;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/backups",
            get(h_list)
                .post(h_create)
                .layer(DefaultBodyLimit::max(BODY_LIMIT)),
        )
        .route(
            "/api/backups/download",
            post(h_download).layer(DefaultBodyLimit::max(BODY_LIMIT)),
        )
        .route(
            "/api/backups/delete",
            post(h_delete).layer(DefaultBodyLimit::max(BODY_LIMIT)),
        )
}

/// Who asked, for the activity log: the signed-in owner or the key's name.
fn who(st: &AppState, headers: &HeaderMap, key: Option<&ApiKeyCaller>) -> Option<String> {
    cache::session_of(st, headers)
        .map(|s| s.user)
        .or_else(|| key.map(|k| k.name.clone()))
}

async fn h_list(State(st): State<AppState>) -> Response {
    let state = st.db.state_dir().to_path_buf();
    let backups = crate::blocking(move || backup::list(&state)).await;
    Json(json!({"keep": DEFAULT_KEEP, "backups": backups})).into_response()
}

async fn h_create(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let state = st.db.state_dir().to_path_buf();
    let made = crate::blocking(move || {
        backup::create(&state, None, DEFAULT_KEEP, false).map(|v| (v, backup::list(&state)))
    })
    .await;
    let user = who(&st, &headers, key.as_deref());
    match made {
        Ok((v, backups)) => {
            let name = file_name(&v);
            act(&st, &headers, "backup_created", user.as_deref(), &name);
            let removed = v["removed"].as_array().map_or(0, Vec::len);
            Json(json!({
                "ok": true,
                "name": name,
                "size": v["size"],
                "mnemo": v["mnemo"].is_string(),
                "warnings": v["warnings"],
                "removed": removed,
                "keep": DEFAULT_KEEP,
                "backups": backups,
            }))
            .into_response()
        }
        Err(e) => backup_failed(&e),
    }
}

/// The file name of the backup [`backup::create`] reported.
fn file_name(made: &Value) -> String {
    std::path::Path::new(made["path"].as_str().unwrap_or_default())
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

fn backup_failed(e: &anyhow::Error) -> Response {
    tracing::warn!(target: "memora", "backup from the web failed: {e:#}");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"error": format!("the backup failed: {e:#}")})),
    )
        .into_response()
}

/// The signed-in owner, after `current` (their password) checks out: a key has no
/// password, so it never passes. Five wrong passwords pause these requests for five
/// minutes (per user and address). `Err` is the answer to send instead.
#[allow(clippy::result_large_err)] // the error is the ready-made reply
async fn confirm_owner(
    st: &AppState,
    headers: &HeaderMap,
    b: &Value,
    fail_event: &str,
    detail: &str,
) -> Result<String, Response> {
    let Some(sess) = cache::session_of(st, headers) else {
        return Err(unauthorized());
    };
    let Some(rec) = find_user(st, &sess.user) else {
        return Err(unauthorized());
    };
    let current = b.get("current").and_then(|x| x.as_str()).unwrap_or("");
    if current.is_empty() || current.len() > MAX_PASSWORD_BYTES {
        return Err(bad("enter your password"));
    }
    let slot = format!(
        "backup|{}|{}",
        sess.user,
        client_ip(headers).unwrap_or_default()
    );
    if let Some(wait) = password_limit::blocked(&slot) {
        return Err((
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({"error": format!("Too many failed attempts. Try again in {} minutes.", (wait + 59) / 60)})),
        )
            .into_response());
    }
    match st
        .guard
        .verify_password(current.to_string(), rec.password_hash.clone())
        .await
    {
        None => Err(crate::guard::busy()),
        Some(false) => {
            password_limit::fail(&slot);
            act(st, headers, fail_event, Some(&sess.user), detail);
            Err(forbidden("password is incorrect"))
        }
        Some(true) => {
            password_limit::clear(&slot);
            Ok(sess.user)
        }
    }
}

async fn h_delete(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let all = b.get("all").and_then(Value::as_bool).unwrap_or(false);
    let name = body_str(&b, "name").filter(|n| !n.is_empty());
    if all == name.is_some() {
        return bad("send either name or all: true");
    }
    let detail = name.clone().unwrap_or_else(|| "all".into());
    let user = match confirm_owner(&st, &headers, &b, "backup_delete_fail", &detail).await {
        Ok(u) => u,
        Err(r) => return r,
    };
    let state = st.db.state_dir().to_path_buf();
    let gone = crate::blocking(move || {
        if name
            .as_deref()
            .is_some_and(|n| backup::find(&state, n).is_none())
        {
            return Ok(None);
        }
        backup::remove(&state, name.as_deref()).map(|r| Some((r, backup::list(&state))))
    })
    .await;
    match gone {
        Ok(Some((removed, backups))) => {
            act(&st, &headers, "backup_deleted", Some(&user), &detail);
            Json(json!({"ok": true, "removed": removed, "keep": DEFAULT_KEEP, "backups": backups}))
                .into_response()
        }
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "no such backup"})),
        )
            .into_response(),
        Err(e) => {
            tracing::warn!(target: "memora", "deleting a backup failed: {e:#}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": format!("could not delete the backup: {e:#}")})),
            )
                .into_response()
        }
    }
}

async fn h_download(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    // `new: true` makes a backup first (after the password) and downloads that one.
    let fresh = b.get("new").and_then(Value::as_bool).unwrap_or(false);
    let mut name = body_str(&b, "name").unwrap_or_default();
    if name.is_empty() && !fresh {
        return bad("name is required");
    }
    let user = match confirm_owner(&st, &headers, &b, "backup_download_fail", &name).await {
        Ok(u) => u,
        Err(r) => return r,
    };
    let state = st.db.state_dir().to_path_buf();
    if fresh {
        let dir = state.clone();
        match crate::blocking(move || backup::create(&dir, None, DEFAULT_KEEP, false)).await {
            Ok(v) => {
                name = file_name(&v);
                act(&st, &headers, "backup_created", Some(&user), &name);
            }
            Err(e) => return backup_failed(&e),
        }
    }
    let wanted = name.clone();
    let zipped = crate::blocking(move || -> Result<Option<Vec<u8>>, String> {
        let Some(db) = backup::find(&state, &wanted) else {
            return Ok(None);
        };
        let mut files = vec![(wanted.clone(), db.clone())];
        let mnemo = backup::sidecar(&db, MNEMO_SUFFIX);
        if mnemo.is_file() {
            let n = mnemo
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            files.push((n, mnemo));
        }
        zip_files(&files).map(Some).map_err(|e| e.to_string())
    })
    .await;
    let bytes = match zipped {
        Ok(Some(b)) => b,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"error": "no such backup"})),
            )
                .into_response()
        }
        Err(e) => {
            tracing::warn!(target: "memora", "backup download failed: {e}");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "the backup could not be read"})),
            )
                .into_response();
        }
    };
    act(&st, &headers, "backup_downloaded", Some(&user), &name);
    let file = format!("{}.zip", name.trim_end_matches(".db"));
    // The page marks the new row with it.
    let made = HeaderValue::from_str(&name).ok();
    let mut r = bytes.into_response();
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/zip"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{file}\"")) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    if let Some(v) = made {
        h.insert("x-memora-backup", v);
    }
    r
}

/// A zip of `files` (`(name in the zip, path on disk)`), compressed.
fn zip_files(files: &[(String, std::path::PathBuf)]) -> std::io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    let mut zw = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .large_file(true);
    for (name, path) in files {
        zw.start_file(name.as_str(), opts)?;
        zw.write_all(&std::fs::read(path)?)?;
    }
    zw.finish()?;
    Ok(buf)
}
