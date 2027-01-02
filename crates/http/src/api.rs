//! JSON API handlers behind `/api/*`, exposed through [`api_router()`] (stateless; the
//! parent router attaches state). Routes registered in `lib.rs` are not repeated here.

use axum::{
    extract::{DefaultBodyLimit, Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Json, Response},
    routing::{get, post},
    Extension, Router,
};
use memora_gateway::{AccessAction, AccessRule, RuleKind};
use memora_state::arm::{ArmStatus, CodeCheck};
use memora_state::owner::Owner;
use memora_state::{Domain, Transaction};
use serde_json::{json, Value};
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::cache::{self, rd, WebSession};
use crate::{ApiKeyCaller, AppState};

/// Longest password accepted anywhere, in bytes: argon2 cost grows with the
/// input, so an unbounded password is a cheap way to burn CPU.
pub(crate) const MAX_PASSWORD_BYTES: usize = 1024;
/// Request body cap for the auth and settings endpoints.
const AUTH_BODY_LIMIT: usize = 16 * 1024;

/// Serialises setup and reset, so two concurrent submits cannot both pass the
/// window checks across the argon2 await.
static ACCOUNT_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn too_long_password() -> Response {
    bad(&format!(
        "password must be at most {MAX_PASSWORD_BYTES} bytes"
    ))
}

/// The interface language new devices start in (`auto`: the browser's).
pub(crate) fn server_language(st: &AppState) -> String {
    st.db
        .read(|c| Ok(memora_state::settings::ui_language(c)))
        .unwrap_or_else(|_| "en".into())
}

fn realm(st: &AppState) -> String {
    rd(&st.cache.settings).realm.clone()
}

fn min_password_len(st: &AppState) -> usize {
    usize::try_from(rd(&st.cache.settings).min_password_len).unwrap_or(10)
}

fn session_ttl(st: &AppState) -> i64 {
    cache::session_limits(st).0
}

/// A failed state database call, as an HTTP answer: invalid input 400, a missing row
/// 404 (with `not_found` as the message), a conflict 409, anything else 500.
pub(crate) fn db_err(e: memora_state::Error, not_found: &str) -> Response {
    use memora_state::Error as E;
    match e {
        E::Invalid { .. } => bad(&e.to_string()),
        E::NotFound(_) => {
            (StatusCode::NOT_FOUND, Json(json!({"error": not_found}))).into_response()
        }
        E::Conflict(msg) => (StatusCode::CONFLICT, Json(json!({"error": msg}))).into_response(),
        other => {
            tracing::error!("state database: {other}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "state database error"})),
            )
                .into_response()
        }
    }
}

/// Append an activity row inside `tx` (so it commits with the change it describes).
pub(crate) fn act_tx(
    tx: &Transaction<'_>,
    headers: &HeaderMap,
    event: &str,
    user: Option<&str>,
    detail: &str,
) -> memora_state::Result<()> {
    let ip = client_ip(headers);
    let ev = memora_state::activity::NewActivity {
        event,
        ip: ip.as_deref(),
        actor: user,
        detail,
    };
    memora_state::activity::log(tx, &ev, memora_state::now()).map(|_| ())
}

/// Start a browser session inside `tx` and return the raw session id for the cookie.
/// A session id the browser arrived with is ended first (session fixation).
fn create_session(
    tx: &Transaction<'_>,
    st: &AppState,
    headers: &HeaderMap,
) -> memora_state::Result<String> {
    if let Some(old) = super::cookie_value(headers, cache::SESSION_COOKIE) {
        memora_state::session::revoke(tx, &cache::sid_hash(&old))?;
    }
    let raw = cache::new_sid();
    let (ttl, max_age) = cache::session_limits(st);
    let new = memora_state::session::NewSession {
        sid_hash: cache::sid_hash(&raw),
        source: "web".into(),
        ip: client_ip(headers),
        user_agent: user_agent(headers),
    };
    memora_state::session::create(tx, &new, ttl, max_age, memora_state::now())?;
    Ok(raw)
}

fn now_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// The owner, when `name` is its username (case-insensitive).
pub(crate) fn find_user(st: &AppState, name: &str) -> Option<Owner> {
    rd(&st.cache.owner)
        .as_ref()
        .filter(|o| o.username == name || o.username.eq_ignore_ascii_case(name))
        .cloned()
}

pub(crate) fn client_ip(headers: &HeaderMap) -> Option<String> {
    crate::guard::header_ip(headers).map(|ip| ip.to_string())
}

pub(crate) fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({"error": "not authenticated"})),
    )
        .into_response()
}

pub(crate) fn bad(msg: &str) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({"error": msg}))).into_response()
}

pub(crate) fn forbidden(msg: &str) -> Response {
    (StatusCode::FORBIDDEN, Json(json!({"error": msg}))).into_response()
}

/// JSON response with an optional `Set-Cookie` header.
fn with_cookie(code: StatusCode, body: Value, set_cookie: Option<String>) -> Response {
    let mut resp = (code, Json(body)).into_response();
    if let Some(c) = set_cookie {
        if let Ok(v) = HeaderValue::from_str(&c) {
            resp.headers_mut().insert(header::SET_COOKIE, v);
        }
    }
    resp
}

/// CSRF check for cookie-authenticated writes; delegates to `super::origin_ok`.
pub(crate) fn csrf_ok(headers: &HeaderMap) -> bool {
    super::origin_ok(headers)
}

/// CSRF check for the public auth forms (login CSRF); see `super::origin_ok_public`.
fn csrf_public_ok(headers: &HeaderMap) -> bool {
    super::origin_ok_public(headers)
}

pub(crate) fn csrf_fail() -> Response {
    forbidden("origin mismatch")
}

/// Map a `MemoryStore` error to an appropriate HTTP status.
fn mem_err(e: memora_core::vault::MemoryErr) -> Response {
    let msg = e.to_string();
    let low = msg.to_lowercase();
    let code = if low.contains("not found") || low.contains("permission") {
        StatusCode::NOT_FOUND
    } else {
        StatusCode::BAD_REQUEST
    };
    // Strip em dashes from text shown to users.
    (code, Json(json!({"error": msg.replace('\u{2014}', "-")}))).into_response()
}

pub(crate) fn body_str(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(|x| x.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// The `password` field exactly as sent (never trimmed), or `None` when blank.
fn body_password(b: &Value) -> Option<String> {
    b.get("password")
        .and_then(|x| x.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
}

/// `GET /api/note?path=X` -> `{path,name,content,html,tags,frontmatter,backlinks,size,mtime}`
async fn h_api_note(State(st): State<AppState>, req: Request) -> Response {
    let path = super::query_value(req.uri(), "path").unwrap_or_default();
    if path.trim().is_empty() {
        return bad("no path");
    }
    let key = req.extensions().get::<ApiKeyCaller>().cloned();
    let read =
        crate::vault_work(move || crate::snapshot_as(&st, key.as_ref()).read_note_impl(&path));
    match read.await {
        Ok(v) => Json(v).into_response(),
        Err(e) => mem_err(e),
    }
}

/// Largest vault image `/api/vault/file` serves.
const VAULT_FILE_MAX: u64 = 10 * 1024 * 1024;

/// CSP for served vault images: nothing loads and nothing runs, even when an
/// SVG is opened directly in a tab.
const VAULT_FILE_CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; sandbox";

/// Whether `b` starts like a file of type `mime` (magic numbers).
fn looks_like(mime: &str, b: &[u8]) -> bool {
    match mime {
        "image/png" => b.starts_with(b"\x89PNG\r\n\x1a\n"),
        "image/jpeg" => b.starts_with(&[0xFF, 0xD8, 0xFF]),
        "image/gif" => b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a"),
        "image/webp" => b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP",
        "image/avif" => {
            b.len() >= 12 && &b[4..8] == b"ftyp" && (&b[8..12] == b"avif" || &b[8..12] == b"avis")
        }
        "image/bmp" => b.starts_with(b"BM"),
        "image/x-icon" => b.starts_with(&[0, 0, 1, 0]),
        _ => false,
    }
}

/// `GET /api/vault/file?path=<vault-relative>` -> one raster image from the vault
/// (never svg); the path must resolve inside the vault.
async fn h_api_vault_file(State(st): State<AppState>, req: Request) -> Response {
    use memora_core::vault::{image_mime, VaultFileErr};
    let path = super::query_value(req.uri(), "path").unwrap_or_default();
    let key = req.extensions().get::<ApiKeyCaller>().cloned();
    let found = {
        let (st, key, path) = (st.clone(), key.clone(), path.clone());
        crate::with_store(&st, key.as_ref(), move |s| s.vault_image_file(&path)).await
    };
    let full = match found {
        Ok(p) => p,
        Err(e) => {
            let (code, msg) = match e {
                VaultFileErr::Invalid => (StatusCode::BAD_REQUEST, "invalid path"),
                VaultFileErr::Forbidden => (StatusCode::FORBIDDEN, "path not allowed"),
                VaultFileErr::NotImage => (StatusCode::UNSUPPORTED_MEDIA_TYPE, "not an image"),
                VaultFileErr::NotFound => (StatusCode::NOT_FOUND, "not found"),
            };
            return (code, Json(json!({"error": msg}))).into_response();
        }
    };
    let Some(mime) = image_mime(&path) else {
        return (
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Json(json!({"error": "not an image"})),
        )
            .into_response();
    };
    let Ok(meta) = tokio::fs::metadata(&full).await else {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "not found"}))).into_response();
    };
    if meta.len() > VAULT_FILE_MAX {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({"error": "file too large"})),
        )
            .into_response();
    }
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let etag = format!("\"{:x}-{:x}\"", meta.len(), mtime);
    let base = [
        (header::CACHE_CONTROL, "private, max-age=300"),
        (header::CONTENT_SECURITY_POLICY, VAULT_FILE_CSP),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ];
    let fresh = req
        .headers()
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|t| t.trim() == etag || t.trim() == "*"));
    if fresh {
        return (StatusCode::NOT_MODIFIED, base, [(header::ETAG, etag)]).into_response();
    }
    match tokio::fs::read(&full).await {
        // The bytes must match the claimed format (a page renamed to .png is refused).
        Ok(body) if !looks_like(mime, &body) => (
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Json(json!({"error": "not an image"})),
        )
            .into_response(),
        Ok(body) if body.len() as u64 <= VAULT_FILE_MAX => (
            base,
            [
                (header::CONTENT_TYPE, mime.to_string()),
                (header::ETAG, etag),
            ],
            body,
        )
            .into_response(),
        Ok(_) => (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({"error": "file too large"})),
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, Json(json!({"error": "not found"}))).into_response(),
    }
}

/// `GET /api/folder-meta` -> `{"<Folder>":{"color?","icon?","desc?"}}`
async fn h_api_folder_meta(State(st): State<AppState>, req: Request) -> Response {
    let folder = super::query_value(req.uri(), "folder").filter(|f| !f.trim().is_empty());
    let key = req.extensions().get::<ApiKeyCaller>().cloned();
    match crate::with_store(&st, key.as_ref(), move |s| {
        s.get_folder_meta_impl(folder.as_deref())
    })
    .await
    {
        Ok(meta) => Json(meta).into_response(),
        Err(e) => mem_err(e),
    }
}

/// `GET /api/actors` -> `{actors:[{actor,alias,display,events,tools,last_ip,last_ts,seen_minutes_ago}]}`
async fn h_api_actors(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
) -> Response {
    let (base, events) = {
        let key = key.clone().map(|k| k.0);
        crate::with_store(&st, key.as_ref(), |s| {
            (s.list_actors_impl(), s.read_events())
        })
        .await
    };
    let base_actors = base
        .get("actors")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let now = now_secs();
    let actors: Vec<Value> = base_actors
        .iter()
        .map(|a| {
            let id = a.get("actor").and_then(|v| v.as_str()).unwrap_or("");
            let mut count = 0usize;
            let mut tools: Vec<String> = Vec::new();
            let mut last_ip: Option<String> = None;
            let mut last_ts = 0.0f64;
            for e in &events {
                if e.get("actor").and_then(|v| v.as_str()).unwrap_or("") != id {
                    continue;
                }
                count += 1;
                let tool = e
                    .get("tool")
                    .or_else(|| e.get("action"))
                    .or_else(|| e.get("type"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if !tool.is_empty() && !tools.iter().any(|t| t == tool) {
                    tools.push(tool.to_string());
                }
                if let Some(ip) = e.get("ip").and_then(|v| v.as_str()) {
                    if !ip.is_empty() {
                        last_ip = Some(ip.to_string());
                    }
                }
                let ts = e.get("_ts").and_then(|v| v.as_f64()).unwrap_or(0.0);
                if ts > last_ts {
                    last_ts = ts;
                }
            }
            json!({
                "actor": id,
                "alias": a.get("alias").cloned().unwrap_or(Value::Null),
                "display": a.get("display").cloned().unwrap_or(json!(id)),
                "events": count,
                "tools": tools,
                "last_ip": last_ip,
                "last_ts": if last_ts > 0.0 { json!(last_ts) } else { Value::Null },
                "seen_minutes_ago": if last_ts > 0.0 {
                    json!(((now - last_ts) / 60.0).round().max(0.0) as i64)
                } else {
                    json!(-1)
                },
            })
        })
        .collect();
    Json(json!({"actors": actors, "count": actors.len()})).into_response()
}

/// `GET /api/logs?range=1d|7d&limit=N` -> `{range,count,events:[...]}`
async fn h_api_logs(State(st): State<AppState>, req: Request) -> Response {
    let mut range = super::query_value(req.uri(), "range").unwrap_or_default();
    if range.trim().is_empty() {
        range = super::query_value(req.uri(), "days")
            .and_then(|d| d.trim().parse::<f64>().ok())
            .map(|n| format!("{}d", n.min(7.0)))
            .unwrap_or_else(|| "1d".to_string());
    }
    let limit = super::query_value(req.uri(), "limit")
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or(400);
    let actor = super::query_value(req.uri(), "actor").unwrap_or_default();
    let q = super::query_value(req.uri(), "q").unwrap_or_default();
    // `since` / `until` (unix seconds) pick an exact window.
    let (since, until) = (
        super::query_value(req.uri(), "since").and_then(|v| v.trim().parse::<f64>().ok()),
        super::query_value(req.uri(), "until").and_then(|v| v.trim().parse::<f64>().ok()),
    );
    let window = (since.is_some() || until.is_some()).then_some((since, until));
    let key = req.extensions().get::<ApiKeyCaller>().cloned();
    let out = crate::with_store(&st, key.as_ref(), move |s| {
        s.get_logs_between(&range, window, &q, &actor, limit)
    })
    .await;
    Json(out).into_response()
}

/// `GET /api/logs/settings` -> `{max_mb, max_days, stats:{bytes,lines,oldest,newest}}`.
async fn h_api_log_settings(State(st): State<AppState>) -> Response {
    match st.db.read(memora_state::settings::log_limits) {
        Ok((mb, days)) => Json(json!({
            "max_mb": mb, "max_days": days,
            "stats": memora_core::events::hub().log_stats(),
        }))
        .into_response(),
        Err(e) => db_err(e, "settings not found"),
    }
}

/// `POST /api/logs/settings` `{max_mb, max_days}` -> same as GET; applied at once.
async fn h_api_log_settings_set(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let cur = st
        .db
        .read(memora_state::settings::log_limits)
        .unwrap_or((8, 0));
    let mb = b.get("max_mb").and_then(|v| v.as_i64()).unwrap_or(cur.0);
    let days = b.get("max_days").and_then(|v| v.as_i64()).unwrap_or(cur.1);
    let user = actor_name(&st, &headers, &key);
    let res = st.db.write(|tx| {
        let r = memora_state::settings::set_log_limits(tx, mb, days, memora_state::now())?;
        act_tx(
            tx,
            &headers,
            "log_limits",
            user.as_deref(),
            &format!("{mb} MB, {days} days"),
        )?;
        Ok(r)
    });
    if let Err(e) = res {
        return db_err(e, "settings not found");
    }
    cache::apply_log_limits(&st);
    h_api_log_settings(State(st)).await
}

/// `POST /api/settings/server` `{realm?, session_ttl?, session_max_age?}` (admin) ->
/// the same fields; open sessions follow the new limits at once.
async fn h_api_server_settings_set(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let patch = memora_state::settings::SettingsPatch {
        realm: b.get("realm").and_then(|v| v.as_str()).map(str::to_string),
        session_ttl: b.get("session_ttl").and_then(|v| v.as_i64()),
        session_max_age: b.get("session_max_age").and_then(|v| v.as_i64()),
        min_password_len: None,
    };
    // The language new devices start in (a device's own pick wins).
    let language = b
        .get("language")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    if let Some(l) = &language {
        if !memora_state::settings::language_ok(l) {
            return bad("language must be a language code such as en, id or zh-TW, or auto");
        }
    }
    if patch.realm.is_none()
        && patch.session_ttl.is_none()
        && patch.session_max_age.is_none()
        && language.is_none()
    {
        return bad("send realm, session_ttl, session_max_age or language");
    }
    let user = actor_name(&st, &headers, &key);
    let res = st.db.write(|tx| {
        if let Some(l) = &language {
            memora_state::settings::set_ui_language(tx, l)?;
        }
        let s = memora_state::settings::update(tx, &patch, memora_state::now())?;
        act_tx(
            tx,
            &headers,
            "server_settings",
            user.as_deref(),
            &format!(
                "name {:?}, idle {} s, longest {} s",
                s.realm, s.session_ttl, s.session_max_age
            ),
        )?;
        Ok(s)
    });
    match res {
        Ok(s) => {
            cache::reload(&st, Domain::Settings);
            Json(json!({"realm": s.realm, "session_ttl": s.session_ttl, "session_max_age": s.session_max_age, "language": server_language(&st)})).into_response()
        }
        Err(e) => db_err(e, "settings not found"),
    }
}

/// `GET /api/config` -> `{realm,min_password_len,session_ttl,vault,version,gateway,update}`.
async fn h_api_config(
    State(st): State<AppState>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Response {
    // `?update=fresh`: look for a new release first when the last look was a while ago.
    if q.get("update").is_some_and(|v| v == "fresh") {
        crate::blocking(crate::release::refresh_if_old).await;
    }
    Json(json!({
        "realm": realm(&st),
        "language": server_language(&st),
        "min_password_len": min_password_len(&st),
        "session_ttl": session_ttl(&st),
        "vault": st.vault_path(),
        "version": crate::release::CURRENT,
        "gateway": true,
        "update": crate::release::status(),
    }))
    .into_response()
}

/// `GET /api/update/notice?lang=id` -> `{title, text}`: what the newer release says about itself,
/// or nulls when it says nothing.
async fn h_update_notice(
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Response {
    let lang = q.get("lang").map_or("en", String::as_str);
    let said = crate::release::notice(lang);
    Json(said.unwrap_or_else(|| json!({ "title": null, "text": null }))).into_response()
}

/// `GET /api/auth/state` -> public; returns no sensitive data.
async fn h_auth_state(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let s = cache::arm_window(&st);
    let armed = s.status == ArmStatus::Armed;
    let bootstrap = rd(&st.cache.owner).is_none();
    let hint = std::env::var("MEMORA_SETUP_HINT")
        .ok()
        .filter(|h| !h.trim().is_empty())
        .unwrap_or_else(|| "memora-cli setup (run on the server)".to_string());
    let checks = readiness(&st);
    let ready = checks.values().all(|v| v.as_bool() == Some(true));
    let cooldown = crate::guard::header_ip(&headers).and_then(|ip| st.guard.blocked(&ip));
    let mut out = json!({
        "bootstrap": bootstrap,
        "realm": realm(&st),
        "language": server_language(&st),
        "min_password_len": min_password_len(&st),
        "gateway": true,
        "armed": armed,
        "locked": s.status == ArmStatus::Locked,
        "setup_hint": hint,
        "ready": ready,
        "checks": checks,
        "code_required": true,
        "cooldown": cooldown.unwrap_or(0),
    });
    // Only whether a vault is configured; the path is for the signed-in owner.
    if let Some(o) = out.as_object_mut() {
        o.insert("vault_configured".into(), json!(st.vault_path().is_some()));
    }
    // Why a deliberately ended session was ended (password change, remote sign-out).
    if let Some(reason) = signed_out_reason(&st, &headers) {
        if let Some(o) = out.as_object_mut() {
            o.insert("signed_out".into(), json!(reason));
        }
    }
    if let Some(mode) = s.expired() {
        if let Some(o) = out.as_object_mut() {
            o.insert("expired".into(), json!(mode.as_str()));
        }
    }
    if armed {
        if let Some(o) = out.as_object_mut() {
            o.insert(
                "mode".into(),
                json!(s.mode.map(|m| m.as_str()).unwrap_or("")),
            );
            o.insert("expires_in".into(), json!(s.remaining(memora_state::now())));
            o.insert("ttl".into(), json!(s.ttl));
        }
    }
    Json(out).into_response()
}

/// Read-only instance checks that must all pass before the setup form may open.
/// `vault` passes while none is configured (it is chosen after the account exists).
fn readiness(st: &AppState) -> serde_json::Map<String, Value> {
    let mut m = serde_json::Map::new();
    let vault_ok = st.vault_path().is_none_or(|v| dir_writable(Path::new(&v)));
    m.insert("vault".into(), json!(vault_ok));
    let db_ok = st
        .db
        .read(|c| Ok(c.is_readonly("main")?))
        .is_ok_and(|ro| !ro);
    m.insert(
        "state".into(),
        json!(db_ok && dir_writable(st.db.state_dir())),
    );
    m
}

/// Whether this process may create files in `dir`, asked with `access(2)`
/// (`W_OK | X_OK`; honours read-only mounts and ACLs) instead of writing a probe.
#[cfg(windows)]
fn dir_writable(dir: &Path) -> bool {
    // No access(2) on Windows: honour the read-only attribute of the folder.
    std::fs::metadata(dir).is_ok_and(|m| m.is_dir() && !m.permissions().readonly())
}

#[cfg(unix)]
fn dir_writable(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    if !dir.is_dir() {
        return false;
    }
    let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `c` is a valid NUL-terminated path that outlives the call.
    unsafe { libc::access(c.as_ptr(), libc::W_OK | libc::X_OK) == 0 }
}

/// A failed password or setup code: count it, and say so with a cooldown once
/// the limit is reached.
fn failed_attempt(st: &AppState, headers: &HeaderMap, status: StatusCode, msg: &str) -> Response {
    act(st, headers, "auth_fail", None, msg);
    if let Some(ip) = crate::guard::header_ip(headers) {
        if let Some(wait) = st.guard.fail_login(&ip) {
            act(
                st,
                headers,
                "cooldown",
                None,
                &format!("{} minutes", wait / 60),
            );
            return crate::guard::too_many(wait, true);
        }
    }
    (status, Json(json!({"error": msg}))).into_response()
}

/// Record a security event in the `activity` table (read by `memora-cli /activity`).
pub(crate) fn act(
    st: &AppState,
    headers: &HeaderMap,
    event: &str,
    user: Option<&str>,
    detail: &str,
) {
    let ip = client_ip(headers);
    memora_state::activity::log_activity(&st.db, event, ip.as_deref(), user, detail);
}

/// The browser / device that sent the request.
fn user_agent(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

fn succeeded(st: &AppState, headers: &HeaderMap) {
    if let Some(ip) = crate::guard::header_ip(headers) {
        st.guard.succeed(&ip);
    }
}

/// A wrong setup code: spends the caller's per-IP budget, then a cooldown; the window
/// is closed only after [`crate::guard::CODE_WINDOW_LIMIT`] misses in all, so an
/// outsider cannot block setup by guessing.
fn wrong_code(st: &AppState, headers: &HeaderMap) -> Response {
    let w = cache::arm_window(st);
    let armed_at = w.armed_at.unwrap_or(0);
    let what = code_word(w.mode);
    let ip = crate::guard::header_ip(headers)
        .unwrap_or(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED));
    let (wait, close) = st.guard.code_miss(&ip, armed_at);
    if close {
        return burn_window(st, headers, w.mode);
    }
    act(
        st,
        headers,
        "code_wrong",
        None,
        &format!("wrong {what} code"),
    );
    tracing::warn!(%ip, "wrong {what} code");
    if let Some(wait) = wait {
        act(
            st,
            headers,
            "cooldown",
            None,
            &format!("{} minutes", wait / 60),
        );
        return crate::guard::too_many(wait, true);
    }
    (
        StatusCode::FORBIDDEN,
        Json(json!({
            "error": format!("That {what} code is not right. Check the code shown on the server and type it again."),
            "burned": false,
        })),
    )
        .into_response()
}

/// "setup" or "reset", for messages about the window's code.
fn code_word(mode: Option<memora_state::arm::ArmMode>) -> &'static str {
    match mode {
        Some(memora_state::arm::ArmMode::Reset) => "reset",
        _ => "setup",
    }
}

/// Too many wrong codes for this window: void the code and close the window;
/// the operator has to open a new one (`memora-cli setup` / `reset-password`).
fn burn_window(
    st: &AppState,
    headers: &HeaderMap,
    mode: Option<memora_state::arm::ArmMode>,
) -> Response {
    let ip = crate::guard::header_ip(headers)
        .map(|i| i.to_string())
        .unwrap_or_else(|| "?".into());
    let burned = st.db.write(|tx| {
        memora_state::arm::burn(tx, &ip, memora_state::now())?;
        act_tx(
            tx,
            headers,
            "code_burned",
            None,
            "too many wrong codes; window closed",
        )
    });
    if let Err(e) = burned {
        tracing::error!("could not close the window after a wrong code: {e}");
    }
    cache::reload(st, Domain::Arm);
    tracing::warn!(%ip, "too many wrong setup codes: window closed, code voided");
    (
        StatusCode::FORBIDDEN,
        Json(json!({
            "error": if mode == Some(memora_state::arm::ArmMode::Reset) {
                "Too many wrong codes, so this reset code no longer works. Run memora-cli reset-password on the server for a new one."
            } else {
                "Too many wrong codes, so this setup code no longer works. Run memora-cli setup on the server for a new one."
            },
            "burned": true,
        })),
    )
        .into_response()
}

/// sha256 of the setup code in the body (`code`); empty when missing (never matches).
fn body_code_hash(b: &Value) -> String {
    body_str(b, "code")
        .map(|c| cache::code_hash(&c))
        .unwrap_or_default()
}

/// Check the setup code of the open window (`code` in the body) without using it up.
fn code_ok(st: &AppState, b: &Value) -> bool {
    let hash = body_code_hash(b);
    let now = memora_state::now();
    let res = st
        .db
        .write(|tx| memora_state::arm::verify_code(tx, &hash, now));
    cache::reload(st, Domain::Arm);
    match res {
        Ok(c) => c == CodeCheck::Valid,
        Err(e) => {
            tracing::error!("setup code check failed: {e}");
            false
        }
    }
}

/// `POST /api/auth/verify` `{code}` -> `{ok, mode, expires_in, user?}`: checks the code
/// before the setup or reset form is shown (it is checked again on submit).
async fn h_auth_verify(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_public_ok(&headers) {
        return csrf_fail();
    }
    let s = cache::arm_window(&st);
    if s.status != ArmStatus::Armed {
        return forbidden("no setup or reset window is open; run memora-cli on the server");
    }
    if !readiness(&st).values().all(|v| v.as_bool() == Some(true)) {
        return forbidden("instance is not ready: the vault or state folder is not writable");
    }
    if !code_ok(&st, &b) {
        return wrong_code(&st, &headers);
    }
    let mode = s.mode.map(|m| m.as_str()).unwrap_or("");
    act(&st, &headers, "code_ok", None, mode);
    let user = owner_name(&st);
    Json(json!({
        "ok": true, "mode": mode, "expires_in": s.remaining(memora_state::now()), "user": user,
    }))
    .into_response()
}

/// `GET /api/auth/me` -> `{user,role,expires_in,...}` / `401`.
async fn h_auth_me(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let Some(sess) = super::session_of(&st, &headers) else {
        return unauthorized();
    };
    let expires_in = cache::remaining(&st, &sess);
    let rec = find_user(&st, &sess.user);
    let enabled = match &rec {
        Some(u) => u.enabled,
        None => true,
    };
    Json(json!({
        "authenticated": true,
        "user": sess.user,
        "enabled": enabled,
        "expires_in": expires_in,
    }))
    .into_response()
}

/// `GET /api/auth/events?limit=N` -> `{events:[...],count}` (audit trail, read-only).
async fn h_auth_events(State(st): State<AppState>, req: Request) -> Response {
    if super::session_of(&st, req.headers()).is_none() {
        return unauthorized();
    }
    let limit = super::query_value(req.uri(), "limit")
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or(200)
        .clamp(1, 2000);
    let q = super::query_value(req.uri(), "q").unwrap_or_default();
    let q = q.trim();
    let q = (!q.is_empty()).then_some(q);
    match st.db.read(|c| memora_state::activity::recent(c, limit, q)) {
        Ok(rows) => {
            let keys = rd(&st.cache.keys).clone();
            let events: Vec<Value> = rows
                .iter()
                .map(|e| {
                    let mut v = e.to_json();
                    let (actor, kind, id) = resolve_actor(&keys, e.actor.as_deref());
                    v["actor"] = json!(actor);
                    v["actor_kind"] = json!(kind);
                    v["actor_id"] = json!(id);
                    v
                })
                .collect();
            Json(json!({"events": events, "count": events.len()})).into_response()
        }
        Err(e) => db_err(e, "not found"),
    }
}

/// `POST /api/save` `{path,content}` -> `{ok:true,path}`
async fn h_api_save(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let (Some(path), Some(content)) = (
        body_str(&b, "path"),
        b.get("content").and_then(|x| x.as_str()),
    ) else {
        return bad("path and content are required");
    };
    let author = web_author_name(&st, key.as_deref());
    let text = content.to_string();
    let res = crate::with_store(&st, key.as_deref(), {
        let path = path.clone();
        move |s| {
            let _author = memora_core::vault::CommitAuthor::set(&author);
            s.save_impl(&path, &text)
        }
    })
    .await;
    match res {
        Ok(()) => {
            // `@mnemo:` lines in the saved text ask Mnemo (see assistant::mentions).
            if content
                .to_ascii_lowercase()
                .contains(crate::assistant::mentions::TAG)
            {
                let by = key
                    .as_deref()
                    .map(|k| k.name.clone())
                    .or_else(|| owner_name(&st))
                    .unwrap_or_else(|| "owner".into());
                crate::assistant::mentions::poke(&st, &path, &by);
            }
            Json(json!({"ok": true, "path": path})).into_response()
        }
        Err(e) => mem_err(e),
    }
}

/// `GET /api/kanban?path=X` -> the board note as `{path, version, lanes, archive, counts,
/// settings}`, each card with its rendered `html` (see `memora_core::vault::kanban`).
async fn h_api_kanban(State(st): State<AppState>, req: Request) -> Response {
    let path = super::query_value(req.uri(), "path").unwrap_or_default();
    if path.trim().is_empty() {
        return bad("no path");
    }
    let key = req.extensions().get::<ApiKeyCaller>().cloned();
    let read = crate::vault_work(move || {
        crate::snapshot_as(&st, key.as_ref()).kanban_get_impl(&path, true)
    });
    match read.await {
        Ok(v) => Json(v).into_response(),
        Err(e) => mem_err(e),
    }
}

/// `GET /api/kanban/boards?folder=` -> `{count, boards}` as MCP `kanban_list_boards`.
async fn h_api_kanban_boards(State(st): State<AppState>, req: Request) -> Response {
    let folder = super::query_value(req.uri(), "folder");
    let key = req.extensions().get::<ApiKeyCaller>().cloned();
    let read = crate::vault_work(move || {
        crate::snapshot_as(&st, key.as_ref()).kanban_list_impl(folder.as_deref())
    });
    match read.await {
        Ok(boards) => Json(json!({"count": boards.len(), "boards": boards})).into_response(),
        Err(e) => mem_err(e),
    }
}

/// `GET /api/kanban/due?today=&days=&range=&folder=` -> open cards with a due date across
/// boards, as MCP `kanban_due`. The web app sends its own `today`, so "overdue" follows the
/// reader's time zone.
async fn h_api_kanban_due(State(st): State<AppState>, req: Request) -> Response {
    let uri = req.uri().clone();
    let q = |k: &str| super::query_value(&uri, k);
    let (today, range, folder) = (q("today"), q("range"), q("folder"));
    let days = q("days").and_then(|d| d.parse::<u32>().ok());
    let key = req.extensions().get::<ApiKeyCaller>().cloned();
    let read = crate::vault_work(move || {
        crate::snapshot_as(&st, key.as_ref()).kanban_due_impl(
            today.as_deref(),
            days,
            range.as_deref(),
            folder.as_deref(),
        )
    });
    match read.await {
        Ok(v) => Json(v).into_response(),
        Err(e) => mem_err(e),
    }
}

/// `POST /api/kanban` `{path, version, op:{type, ...}}` -> the board after the edit, with
/// `card` and `changed`. The edit is a normal note save (history, `node_updated` for
/// other browsers). A stale `version` answers 409 `{error, board}` with the current board.
async fn h_api_kanban_edit(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let Some(path) = body_str(&b, "path") else {
        return bad("path is required");
    };
    let op = match memora_core::vault::kanban::Op::from_json(b.get("op").unwrap_or(&Value::Null)) {
        Ok(op) => op,
        Err(e) => return mem_err(e),
    };
    let version = body_str(&b, "version");
    let author = web_author_name(&st, key.as_deref());
    let applied = crate::with_store(&st, key.as_deref(), move |s| {
        let _author = memora_core::vault::CommitAuthor::set(&author);
        match s.kanban_apply_impl(&path, version.as_deref(), &op, true) {
            Ok(v) => {
                let payload = if v["changed"] == json!(true) {
                    let rel = v["path"].as_str().unwrap_or(&path).to_string();
                    Some(s.node_payload(&rel))
                } else {
                    None
                };
                Ok((v, payload))
            }
            Err(e) if e.0.starts_with("board changed") => {
                Err((e, s.kanban_get_impl(&path, true).ok()))
            }
            Err(e) => Err((e, None)),
        }
    })
    .await;
    match applied {
        Ok((v, payload)) => {
            if let Some(node) = payload {
                let actor = actor_name(&st, &headers, &key).unwrap_or_default();
                memora_core::events::hub().publish(json!({
                    "type": "node_updated", "actor": actor, "node": node,
                }));
            }
            Json(v).into_response()
        }
        Err((e, board)) if e.0.starts_with("board changed") => (
            StatusCode::CONFLICT,
            Json(json!({"error": e.0, "board": board})),
        )
            .into_response(),
        Err((e, _)) => mem_err(e),
    }
}

/// `POST /api/create` `{title,folder}` -> `{ok:true,path}`
async fn h_api_create(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let Some(title) = body_str(&b, "title") else {
        return bad("title is required");
    };
    let folder = body_str(&b, "folder").unwrap_or_default();
    let content = b
        .get("content")
        .and_then(|x| x.as_str())
        .map(str::to_string);
    // `@mnemo:` lines in the new note ask Mnemo (see assistant::mentions).
    let asks_mnemo = content.as_deref().is_some_and(|c| {
        c.to_ascii_lowercase()
            .contains(crate::assistant::mentions::TAG)
    });
    let author = web_author_name(&st, key.as_deref());
    let res = crate::with_store(&st, key.as_deref(), move |s| {
        let _author = memora_core::vault::CommitAuthor::set(&author);
        s.create_impl(&title, &folder, content.as_deref())
    })
    .await;
    match res {
        Ok(path) => {
            if asks_mnemo {
                let by = key
                    .as_deref()
                    .map(|k| k.name.clone())
                    .or_else(|| owner_name(&st))
                    .unwrap_or_else(|| "owner".into());
                crate::assistant::mentions::poke(&st, &path, &by);
            }
            Json(json!({"ok": true, "path": path})).into_response()
        }
        Err(e) => mem_err(e),
    }
}

/// `POST /api/rename` `{path,name}` -> `{ok:true,path,links_updated}` (wikilinks to
/// the note are rewritten)
async fn h_api_rename(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let (Some(path), Some(name)) = (body_str(&b, "path"), body_str(&b, "name")) else {
        return bad("path and name are required");
    };
    let author = web_author_name(&st, key.as_deref());
    let res = crate::with_store(&st, key.as_deref(), move |s| {
        let _author = memora_core::vault::CommitAuthor::set(&author);
        s.rename_note(&path, &name)
    })
    .await;
    match res {
        Ok((new_path, links)) => {
            Json(json!({"ok": true, "path": new_path, "links_updated": links})).into_response()
        }
        Err(e) => mem_err(e),
    }
}

/// `POST /api/move` `{path,folder}` -> `{ok:true,path,links_updated}` (wikilinks to
/// the note are rewritten)
async fn h_api_move(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let Some(path) = body_str(&b, "path") else {
        return bad("path is required");
    };
    let folder = body_str(&b, "folder").unwrap_or_default();
    let author = web_author_name(&st, key.as_deref());
    let res = crate::with_store(&st, key.as_deref(), move |s| {
        let _author = memora_core::vault::CommitAuthor::set(&author);
        s.move_note(&path, &folder)
    })
    .await;
    match res {
        Ok((new_path, links)) => {
            Json(json!({"ok": true, "path": new_path, "links_updated": links})).into_response()
        }
        Err(e) => mem_err(e),
    }
}

/// The owner's username, if an account exists.
fn owner_name(st: &AppState) -> Option<String> {
    rd(&st.cache.owner).as_ref().map(|o| o.username.clone())
}

/// Who the trash records as deleting a note, `(id, name, kind)`: the key, or the
/// signed-in owner. Owned, for use on a blocking thread.
fn trash_actor_args(st: &AppState, key: Option<&ApiKeyCaller>) -> (String, String, String) {
    match key {
        Some(k) => (k.id.clone(), k.name.clone(), "agent".into()),
        None => {
            let name = owner_name(st).unwrap_or_else(|| "owner".into());
            (name.clone(), name, "user".into())
        }
    }
}

/// `POST /api/delete` `{path, mode?}` -> `{ok:true}`: deletes for good, history included
/// (keys need `admin`); `mode: "trash"` moves it to `.Trash` -> `{ok, trashed, to}`.
async fn h_api_delete(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let Some(path) = body_str(&b, "path") else {
        return bad("path is required");
    };
    let to_trash = match body_str(&b, "mode").as_deref() {
        None | Some("delete") => false,
        Some("trash") => true,
        Some(_) => return bad("mode is \"trash\" or \"delete\""),
    };
    // Irreversible, so a key needs `admin` (as MCP `delete_memory` permanent).
    if !to_trash && key.as_ref().is_some_and(|k| !k.perms.has_scope("admin")) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({
                "error": "deleting for good erases the note and its history and needs an admin key; send mode \"trash\" to move it to the Trash instead",
                "required_scope": "admin",
            })),
        )
            .into_response();
    }
    let author = web_author_name(&st, key.as_deref());
    let (by_id, by_name, by_kind) = trash_actor_args(&st, key.as_deref());
    let res = crate::with_store(&st, key.as_deref(), move |s| {
        let _author = memora_core::vault::CommitAuthor::set(&author);
        if to_trash {
            let _by = memora_core::vault::DeletedBy::set(&by_id, &by_name, &by_kind);
            s.soft_delete_impl(&path)
        } else {
            s.delete_impl(&path).map(|()| json!({"ok": true}))
        }
    })
    .await;
    match res {
        Ok(v) => Json(v).into_response(),
        Err(e) => mem_err(e),
    }
}

/// A trash error: 404 for a name that is not (or no longer) in the trash.
fn trash_err(e: memora_core::vault::MemoryErr) -> Response {
    if e.0.starts_with("not in trash") {
        return (StatusCode::NOT_FOUND, Json(json!({"error": e.0}))).into_response();
    }
    mem_err(e)
}

/// `GET /api/trash` -> `{items: [{name, path, original, deleted, by, title}]}`, newest first.
async fn h_api_trash(State(st): State<AppState>, key: Option<Extension<ApiKeyCaller>>) -> Response {
    let key = key.map(|k| k.0);
    let items =
        crate::vault_work(move || crate::snapshot_as(&st, key.as_ref()).list_trash_impl()).await;
    Json(json!({ "items": items })).into_response()
}

/// `POST /api/trash/restore` `{name, into?}` -> `{ok, path, from, renamed?}`.
async fn h_api_trash_restore(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let Some(name) = body_str(&b, "name") else {
        return bad("name is required (as GET /api/trash lists it)");
    };
    let into = body_str(&b, "into").unwrap_or_default();
    let author = web_author_name(&st, key.as_deref());
    let res = crate::with_store(&st, key.as_deref(), move |s| {
        let _author = memora_core::vault::CommitAuthor::set(&author);
        s.restore_trash_with(&name, &into, true)
    })
    .await;
    match res {
        Ok(v) => Json(v).into_response(),
        Err(e) => trash_err(e),
    }
}

/// `POST /api/trash/delete` `{name}` -> `{ok, deleted, name}`: one entry, for good.
async fn h_api_trash_delete(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let Some(name) = body_str(&b, "name") else {
        return bad("name is required (as GET /api/trash lists it)");
    };
    let author = web_author_name(&st, key.as_deref());
    let res = crate::with_store(&st, key.as_deref(), move |s| {
        let _author = memora_core::vault::CommitAuthor::set(&author);
        s.delete_trash_impl(&name)
    })
    .await;
    match res {
        Ok(v) => Json(v).into_response(),
        Err(e) => trash_err(e),
    }
}

/// `POST /api/trash/empty` -> `{ok, count, names}`: every visible entry, for good.
async fn h_api_trash_empty(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let author = web_author_name(&st, key.as_deref());
    let res = crate::with_store(&st, key.as_deref(), move |s| {
        let _author = memora_core::vault::CommitAuthor::set(&author);
        s.empty_trash_impl()
    })
    .await;
    match res {
        Ok(v) => Json(v).into_response(),
        Err(e) => trash_err(e),
    }
}

/// The commit author name for this request, usable on a blocking thread.
fn web_author_name(st: &AppState, key: Option<&ApiKeyCaller>) -> String {
    match key {
        Some(k) => k.name.clone(),
        None => owner_name(st).unwrap_or_default(),
    }
}

/// A versioning error: 409 `{error, history: false}` while history is off, else [`mem_err`].
fn history_err(e: memora_core::vault::MemoryErr) -> Response {
    if e.0 == memora_core::vault::HISTORY_OFF {
        return (
            StatusCode::CONFLICT,
            Json(json!({"error": e.0, "history": false})),
        )
            .into_response();
    }
    mem_err(e)
}

/// Most revisions `/api/history` lists at once.
const HISTORY_MAX: usize = 500;

/// `GET /api/history?path=X&limit=N` -> `{path, total, versions}`, newest first; each
/// version also says whether the owner made it (`owner`).
async fn h_api_history(State(st): State<AppState>, req: Request) -> Response {
    let path = super::query_value(req.uri(), "path").unwrap_or_default();
    if path.trim().is_empty() {
        return bad("path is required");
    }
    let limit = match super::query_value(req.uri(), "limit") {
        None => 100,
        Some(v) => match v.trim().parse::<usize>() {
            Ok(n) if n >= 1 => n.min(HISTORY_MAX),
            _ => return bad("limit must be a whole number of at least 1"),
        },
    };
    let owner = owner_name(&st).map(|o| o.to_lowercase());
    let key = req.extensions().get::<ApiKeyCaller>().cloned();
    let p = path.trim().to_string();
    let read = crate::vault_work(move || {
        crate::snapshot_as(&st, key.as_ref()).get_history_impl(&path, limit)
    });
    match read.await {
        Ok(mut versions) => {
            let total = versions
                .first()
                .and_then(|v| v["total"].as_u64())
                .unwrap_or(0);
            for v in &mut versions {
                let by_owner = owner
                    .as_deref()
                    .is_some_and(|o| v["author"].as_str().is_some_and(|a| a.to_lowercase() == o));
                v["owner"] = json!(by_owner);
            }
            Json(json!({"path": p, "total": total, "versions": versions})).into_response()
        }
        Err(e) => history_err(e),
    }
}

/// `GET /api/note-at?path=X&rev=R` -> `{path, rev, content, html}`: the note at one revision.
async fn h_api_note_at(State(st): State<AppState>, req: Request) -> Response {
    let path = super::query_value(req.uri(), "path").unwrap_or_default();
    let rev = super::query_value(req.uri(), "rev").unwrap_or_default();
    if path.trim().is_empty() || rev.trim().is_empty() {
        return bad("path and rev are required");
    }
    let key = req.extensions().get::<ApiKeyCaller>().cloned();
    let read = crate::vault_work(move || {
        let store = crate::snapshot_as(&st, key.as_ref());
        let content = store.get_note_at_impl(&path, &rev)?;
        let html = store.render_note_html(&path, &content);
        Ok::<_, memora_core::vault::MemoryErr>(json!({
            "path": path.trim(), "rev": rev.trim(), "content": content, "html": html,
        }))
    });
    match read.await {
        Ok(v) => Json(v).into_response(),
        Err(e) => history_err(e),
    }
}

/// `GET /api/diff?path=X&a=R[&b=R2]` -> `{path, from, to, changed, diff}` (`b` defaults
/// to the current note).
async fn h_api_diff(State(st): State<AppState>, req: Request) -> Response {
    let path = super::query_value(req.uri(), "path").unwrap_or_default();
    let a = super::query_value(req.uri(), "a").unwrap_or_default();
    let b = super::query_value(req.uri(), "b").unwrap_or_default();
    if path.trim().is_empty() || a.trim().is_empty() {
        return bad("path and a are required");
    }
    let key = req.extensions().get::<ApiKeyCaller>().cloned();
    let read =
        crate::vault_work(move || crate::snapshot_as(&st, key.as_ref()).diff_impl(&path, &a, &b));
    match read.await {
        Ok(v) => Json(v).into_response(),
        Err(e) => history_err(e),
    }
}

/// `POST /api/history/restore` `{path, rev}` -> `{ok, path, rev, changed, version, total}`:
/// restores `rev` as a new revision; `changed` is false when nothing differed.
async fn h_api_history_restore(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let (Some(path), Some(rev)) = (body_str(&b, "path"), body_str(&b, "rev")) else {
        return bad("path and rev are required");
    };
    let author = web_author_name(&st, key.as_deref());
    let res = crate::with_store(&st, key.as_deref(), move |s| {
        let _author = memora_core::vault::CommitAuthor::set(&author);
        let count = |p: &str| {
            s.get_history_impl(p, 1)
                .ok()
                .and_then(|v| v.first().and_then(|e| e["total"].as_u64()))
                .unwrap_or(0)
        };
        let before = count(&path);
        let v = s.restore_impl(&path, &rev)?;
        let p = v["path"].as_str().unwrap_or(&path).to_string();
        let total = count(&p);
        Ok::<Value, memora_core::vault::MemoryErr>(json!({"ok": true, "path": p, "rev": v["rev"],
            "changed": total > before, "version": total, "total": total}))
    })
    .await;
    match res {
        Ok(v) => Json(v).into_response(),
        Err(e) => history_err(e),
    }
}

/// `POST /api/folder` `{name}` -> `{ok:true,path}`
async fn h_api_folder_create(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let Some(name) = body_str(&b, "name") else {
        return bad("name is required");
    };
    let author = web_author_name(&st, key.as_deref());
    let res = crate::with_store(&st, key.as_deref(), move |s| {
        let _author = memora_core::vault::CommitAuthor::set(&author);
        s.create_folder_impl(&name)
    })
    .await;
    match res {
        Ok(path) => Json(json!({"ok": true, "path": path})).into_response(),
        Err(e) => mem_err(e),
    }
}

/// `POST /api/folder/rename` `{folder,name}`, `/api/folder/move` `{folder,into}`
/// (`into` "" = top level) and `/api/folder/move-contents` `{folder,into}` ->
/// `{ok,from,to,...}`. Browsers are told to reload their tree.
async fn h_api_folder_op(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    uri: axum::http::Uri,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let Some(folder) = body_str(&b, "folder") else {
        return bad("folder is required");
    };
    let into = b
        .get("into")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let author = web_author_name(&st, key.as_deref());
    let op = uri.path().rsplit('/').next().unwrap_or("").to_string();
    let new_name = body_str(&b, "name");
    if op == "rename" && new_name.is_none() {
        return bad("name is required");
    }
    let res = crate::with_store(&st, key.as_deref(), move |s| {
        let _author = memora_core::vault::CommitAuthor::set(&author);
        match op.as_str() {
            "rename" => match new_name.as_deref() {
                Some(name) => s.rename_folder_impl(&folder, name),
                None => Err(memora_core::vault::MemoryErr("name is required".into())),
            },
            "move" => s.move_folder_impl(&folder, &into),
            _ => s.move_folder_contents_impl(&folder, &into),
        }
    })
    .await;
    match res {
        Ok(v) => {
            let actor = actor_name(&st, &headers, &key).unwrap_or_default();
            memora_core::events::hub()
                .publish(json!({"type": "folder_changed", "actor": actor, "detail": v}));
            Json(v).into_response()
        }
        Err(e) => mem_err(e),
    }
}

/// `POST /api/delete-folder` `{folder, into?, mode?}` -> `{ok:true,moved_to,moved,links_updated,moved_to_root?}`;
/// `into` = destination folder for the notes (default: the parent; `Root` = top level),
/// `mode: "trash"` = move every note to `.Trash` instead (`{ok,mode,count,trashed}`).
async fn h_api_delete_folder(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let Some(folder) = body_str(&b, "folder") else {
        return bad("folder is required");
    };
    let into = body_str(&b, "into");
    let mode = body_str(&b, "mode");
    let author = web_author_name(&st, key.as_deref());
    let (by_id, by_name, by_kind) = trash_actor_args(&st, key.as_deref());
    let res = crate::with_store(&st, key.as_deref(), move |s| {
        let _author = memora_core::vault::CommitAuthor::set(&author);
        let _by = memora_core::vault::DeletedBy::set(&by_id, &by_name, &by_kind);
        s.delete_folder_with(&folder, into.as_deref(), mode.as_deref())
    })
    .await;
    match res {
        Ok(v) => {
            let mut out = json!({"ok": true});
            if let (Some(o), Some(src)) = (out.as_object_mut(), v.as_object()) {
                for (k, val) in src {
                    o.insert(k.clone(), val.clone());
                }
            }
            Json(out).into_response()
        }
        Err(e) => mem_err(e),
    }
}

/// `POST /api/folder-meta` `{folder,color?,icon?,desc?,sort?,order?}` -> `{ok:true}`. A change of
/// the order goes into the activity log with who made it.
async fn h_api_folder_meta_set(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let Some(folder) = body_str(&b, "folder") else {
        return bad("folder is required");
    };
    let color = b.get("color").and_then(|x| x.as_str());
    let icon = b.get("icon").and_then(|x| x.as_str());
    let desc = b.get("desc").and_then(|x| x.as_str());
    let (color, icon, desc) = (
        color.map(str::to_string),
        icon.map(str::to_string),
        desc.map(str::to_string),
    );
    let text = |k: &str| b.get(k).and_then(|x| x.as_str()).map(str::to_string);
    let (sort, order) = (text("sort"), text("order"));
    let sorts = sort.is_some() || order.is_some();
    let looks = color.is_some() || icon.is_some() || desc.is_some();
    let res = crate::with_store(&st, key.as_deref(), {
        let folder = folder.clone();
        let author = web_author_name(&st, key.as_deref());
        move |s| {
            let _author = memora_core::vault::CommitAuthor::set(&author);
            let mut now = None;
            if sorts {
                now = Some(s.set_folder_order_impl(&folder, sort.as_deref(), order.as_deref())?);
            }
            if looks || !sorts {
                s.set_folder_meta_impl(
                    &folder,
                    color.as_deref(),
                    icon.as_deref(),
                    desc.as_deref(),
                )?;
            }
            Ok(now)
        }
    })
    .await;
    match res {
        Ok(now) => {
            if let Some(now) = now {
                let mut v = json!({
                    "type": "folder_meta",
                    "actor": actor_name(&st, &headers, &key).unwrap_or_default(),
                    "actor_kind": if key.is_some() { "agent" } else { "user" },
                    "folder": folder,
                    "sort": now.get("sort").cloned().unwrap_or(json!("")),
                });
                if let Some(o) = now.get("order") {
                    v["order"] = o.clone();
                }
                memora_core::events::hub().publish(v);
            }
            Json(json!({"ok": true, "folder": folder})).into_response()
        }
        Err(e) => mem_err(e),
    }
}

/// Who made a management request, for the activity log: `key:<id>` for an
/// API key, the session user for a browser.
pub(crate) fn actor_name(
    st: &AppState,
    headers: &HeaderMap,
    key: &Option<Extension<ApiKeyCaller>>,
) -> Option<String> {
    match key {
        Some(Extension(k)) => Some(format!("key:{}", k.id)),
        None => cache::session_of(st, headers).map(|s| s.user),
    }
}

/// Validate the optional `tools` / `scopes` fields of a key request.
/// Unknown tool or scope names are an error (400).
#[allow(clippy::type_complexity)]
fn key_permission_fields(
    b: &Value,
) -> Result<(Option<memora_gateway::ToolGrant>, Option<Vec<String>>), Box<Response>> {
    let invalid = |msg: &str| Box::new(bad(msg));
    let tools = match b.get("tools") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let g = memora_gateway::ToolGrant::parse_strict(v).map_err(|e| invalid(&e))?;
            if let memora_gateway::ToolGrant::Only(names) = &g {
                if let Some(n) = names.iter().find(|n| !memora_mcp::is_catalog_tool(n)) {
                    return Err(invalid(&format!("unknown tool: {n}")));
                }
            }
            Some(g)
        }
    };
    let scopes = match b.get("scopes") {
        None | Some(Value::Null) => None,
        Some(v) => Some(memora_gateway::parse_scopes_strict(v).map_err(|e| invalid(&e))?),
    };
    Ok((tools, scopes))
}

fn permissions_detail(id: &str, tools: &memora_gateway::ToolGrant, scopes: &[String]) -> String {
    let t = match tools {
        memora_gateway::ToolGrant::All => "*".to_string(),
        memora_gateway::ToolGrant::Only(s) => s.iter().cloned().collect::<Vec<_>>().join(","),
    };
    format!("{id} tools=[{t}] scopes=[{}]", scopes.join(","))
}

/// `GET /api/keys/presets` -> `{presets:[{name,description,tools,scopes}]}`: ready-made
/// per-key tool lists (`tools: null` means every tool).
async fn h_api_key_presets() -> Response {
    let presets: Vec<Value> = memora_mcp::key_presets()
        .into_iter()
        .map(|p| {
            json!({"name": p.name, "description": p.description, "tools": p.tools, "scopes": p.scopes})
        })
        .collect();
    Json(json!({"presets": presets})).into_response()
}

/// `GET /api/keys/sources` -> `{chosen, others, agents: {id: bool}}`: which agents must say
/// where the notes they write come from (`mnemo` is Mnemo, `others` covers agents added later).
async fn h_source_rules(State(st): State<AppState>) -> Response {
    match st.db.read(|c| Ok(memora_state::settings::source_rules(c))) {
        Ok(rules) => Json(rules).into_response(),
        Err(e) => db_err(e, "not found"),
    }
}

/// `POST /api/keys/sources` `{agents?: {id: bool}, others?: bool}` -> the rules after the
/// change; agents left out keep theirs.
async fn h_source_rules_set(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let (agents, others) = match agent_choices(&b) {
        Ok(x) => x,
        Err(e) => return bad(&e),
    };
    let keys = cache::rd(&st.cache.keys).clone();
    if let Some(id) = agents
        .keys()
        .find(|id| *id != "mnemo" && !keys.iter().any(|k| k.id == **id))
    {
        return bad(&format!("no agent {id}"));
    }
    let user = actor_name(&st, &headers, &key);
    let res = st.db.write(|tx| {
        let mut rules = memora_state::settings::source_rules(tx);
        rules.chosen = true;
        rules.others = others.unwrap_or(rules.others);
        // Keys deleted since then drop out.
        rules
            .agents
            .retain(|id, _| id == "mnemo" || keys.iter().any(|k| k.id == *id));
        for (id, on) in &agents {
            rules.agents.insert(id.clone(), *on);
            act_tx(tx, &headers, "key_updated", user.as_deref(), id)?;
        }
        memora_state::settings::set_source_rules(tx, &rules)?;
        Ok(rules)
    });
    match res {
        Ok(rules) => Json(rules).into_response(),
        Err(e) => db_err(e, "not found"),
    }
}

/// `GET /api/keys/tool-list` -> `{others, agents: {id: bool}, tokens: {id: {all, on_demand}}}`:
/// which agents get their tools on demand, and about what each list costs per request.
async fn h_tool_lists(State(st): State<AppState>) -> Response {
    match st.db.read(|c| Ok(memora_state::settings::tool_lists(c))) {
        Ok(lists) => Json(tool_lists_json(&st, &lists)).into_response(),
        Err(e) => db_err(e, "not found"),
    }
}

fn tool_lists_json(st: &AppState, lists: &memora_state::settings::ToolLists) -> Value {
    let tokens: serde_json::Map<String, Value> = cache::rd(&st.cache.keys)
        .iter()
        .map(|k| {
            let caller = memora_mcp::Caller::key(k.id.clone(), cache::perms_of(k), None);
            let (all, on_demand) = st.mcp.tool_tokens(&caller);
            (k.id.clone(), json!({"all": all, "on_demand": on_demand}))
        })
        .collect();
    json!({"others": lists.others, "agents": lists.agents, "tokens": tokens})
}

/// `POST /api/keys/tool-list` `{agents?: {id: bool}, others?: bool}` -> as GET, after the change.
async fn h_tool_lists_set(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let (agents, others) = match agent_choices(&b) {
        Ok(x) => x,
        Err(e) => return bad(&e),
    };
    let keys = cache::rd(&st.cache.keys).clone();
    if let Some(id) = agents.keys().find(|id| !keys.iter().any(|k| k.id == **id)) {
        return bad(&format!("no agent {id}"));
    }
    let user = actor_name(&st, &headers, &key);
    let res = st.db.write(|tx| {
        let mut lists = memora_state::settings::tool_lists(tx);
        lists.others = others.unwrap_or(lists.others);
        // Keys deleted since then drop out.
        lists
            .agents
            .retain(|id, _| keys.iter().any(|k| k.id == *id));
        for (id, on) in &agents {
            lists.agents.insert(id.clone(), *on);
            act_tx(tx, &headers, "key_updated", user.as_deref(), id)?;
        }
        memora_state::settings::set_tool_lists(tx, &lists)?;
        Ok(lists)
    });
    match res {
        Ok(lists) => Json(tool_lists_json(&st, &lists)).into_response(),
        Err(e) => db_err(e, "not found"),
    }
}

type AgentChoices = (std::collections::BTreeMap<String, bool>, Option<bool>);

/// `{agents?: {id: bool}, others?: bool}`: a yes or no for some agents and for the rest.
fn agent_choices(b: &Value) -> Result<AgentChoices, String> {
    let agents = match b.get("agents").map(|a| serde_json::from_value(a.clone())) {
        None => Default::default(),
        Some(Ok(a)) => a,
        Some(Err(_)) => return Err("agents must be an object of key id to true or false".into()),
    };
    let others = match b.get("others") {
        None => None,
        Some(Value::Bool(v)) => Some(*v),
        Some(_) => return Err("others must be true or false".into()),
    };
    Ok((agents, others))
}

fn profile_warning(key_id: &str, operation: &str, result: std::io::Result<()>) {
    if let Err(error) = result {
        tracing::warn!(key_id, operation, %error, "could not update agent profile");
    }
}

fn request_mcp_url(headers: &HeaderMap) -> String {
    crate::profiles::mcp_url(
        headers
            .get(header::HOST)
            .and_then(|value| value.to_str().ok()),
    )
}

/// `POST /api/keys` `{name}` -> `{ok:true,id,key}` (the key is shown ONCE).
async fn h_api_key_create(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let (mut tools, mut scopes) = match key_permission_fields(&b) {
        Ok(x) => x,
        Err(r) => return *r,
    };
    // `preset` picks a ready-made tool list and scopes (never with explicit tools/scopes).
    let preset = b.get("preset").filter(|v| !v.is_null());
    if let Some(v) = preset {
        if tools.is_some() || scopes.is_some() {
            return bad("send either a preset or explicit tools/scopes, not both");
        }
        let presets = memora_mcp::key_presets();
        let Some(p) = v
            .as_str()
            .and_then(|n| presets.iter().find(|p| p.name == n))
        else {
            let names: Vec<&str> = presets.iter().map(|p| p.name).collect();
            return bad(&format!("unknown preset: use one of {}", names.join(", ")));
        };
        tools = p
            .tools
            .as_ref()
            .map(|l| memora_gateway::ToolGrant::Only(l.iter().map(|t| t.to_string()).collect()));
        scopes = Some(p.scopes.iter().map(|s| s.to_string()).collect());
    }
    let name = body_str(&b, "name").unwrap_or_else(|| "key".to_string());
    let raw = memora_gateway::generate_key();
    let hash = memora_gateway::hash_api_key(&raw);
    let id = format!("k_{}", &hash[..8]);
    // An empty scope list from the UI means "use the defaults".
    let scope_list = scopes.filter(|s| !s.is_empty()).unwrap_or_else(|| {
        memora_gateway::DEFAULT_KEY_SCOPES
            .iter()
            .map(|s| s.to_string())
            .collect()
    });
    let grant = tools.unwrap_or_default();
    let custom = b.get("tools").is_some_and(|v| !v.is_null())
        || b.get("scopes").is_some_and(|v| !v.is_null())
        || preset.is_some();
    let new = memora_state::keys::NewApiKey {
        id: id.clone(),
        name: name.clone(),
        hash,
        prefix: memora_gateway::key_prefix(&raw),
        scopes: cache::scopes_from_names(&scope_list),
        tools: cache::grant_to_db(&grant),
    };
    let color = body_str(&b, "color");
    let ask_first = b["ask_first"] == true;
    let user = actor_name(&st, &headers, &key);
    let res = st.db.write(|tx| {
        let mut k = memora_state::keys::create(tx, &new, memora_state::now())?;
        if ask_first {
            k = only_ask_first(tx, &id)?;
        }
        if let Some(sealed) = crate::secrets::seal(st.db.state_dir(), &raw) {
            memora_state::keys::put_secret(tx, &id, &sealed)?;
        }
        if color.is_some() {
            k = memora_state::keys::set_color(tx, &id, color.as_deref())?;
        }
        act_tx(tx, &headers, "key_created", user.as_deref(), &id)?;
        if custom {
            let scopes = cache::scope_names(&k.scopes);
            let detail = permissions_detail(&id, &cache::grant_from_db(&k.tools), &scopes);
            act_tx(tx, &headers, "key_permissions", user.as_deref(), &detail)?;
        }
        Ok(k)
    });
    let k = match res {
        Ok(k) => k,
        Err(e) => return db_err(e, "key not found"),
    };
    cache::reload(&st, Domain::Keys);
    if !st.profiles_dir.as_os_str().is_empty() {
        profile_warning(
            &id,
            "create",
            crate::profiles::write_profile(
                &st.profiles_dir,
                &id,
                &name,
                &raw,
                &request_mcp_url(&headers),
            ),
        );
    }
    Json(json!({
        "ok": true, "id": id, "key": raw, "name": name,
        "prefix": k.prefix, "persisted": true, "color": k.color,
        "tools": cache::grant_from_db(&k.tools).to_value(),
        "scopes": cache::scope_names(&k.scopes), "ask_first": ask_first,
    }))
    .into_response()
}

/// Let a key ask for changes and nothing more: it loses the `write` and `admin` scopes (see
/// `memora_mcp::review`).
fn only_ask_first(
    tx: &Transaction<'_>,
    id: &str,
) -> memora_state::Result<memora_state::keys::ApiKey> {
    use memora_state::keys::{KeyPatch, Scope};
    let patch = KeyPatch {
        scopes: Some([Scope::Mcp, Scope::Read].into()),
        ..Default::default()
    };
    let k = memora_state::keys::update(tx, id, &patch)?;
    memora_state::settings::set_ask_first(tx, id, true)?;
    Ok(k)
}

/// Wrong-password limit for showing key secrets: 5 misses per user and IP, then a
/// 5 minute pause. In memory only; separate from the login cooldown.
pub(crate) mod reveal_limit {
    use std::collections::HashMap;
    use std::sync::Mutex;

    const MAX: u32 = 5;
    const PAUSE: i64 = 300;
    static SLOTS: Mutex<Option<HashMap<String, (u32, i64)>>> = Mutex::new(None);

    /// Seconds left in the pause, if any.
    pub fn blocked(slot: &str) -> Option<i64> {
        let g = SLOTS.lock().unwrap();
        let (n, until) = *g.as_ref()?.get(slot)?;
        let now = memora_state::now();
        (n >= MAX && until > now).then(|| until - now)
    }

    pub fn fail(slot: &str) {
        let mut g = SLOTS.lock().unwrap();
        let map = g.get_or_insert_with(HashMap::new);
        let now = memora_state::now();
        map.retain(|_, (_, until)| *until > now);
        let e = map.entry(slot.to_string()).or_insert((0, now + PAUSE));
        e.0 += 1;
        e.1 = now + PAUSE;
    }

    pub fn clear(slot: &str) {
        if let Some(m) = SLOTS.lock().unwrap().as_mut() {
            m.remove(slot);
        }
    }
}

/// `POST /api/keys/reveal` `{id, current}` (owner, password again) -> `{key}`; 404 for
/// keys whose secret is not stored.
async fn h_api_key_reveal(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let Some(sess) = cache::session_of(&st, &headers) else {
        return unauthorized();
    };
    let Some(id) = body_str(&b, "id") else {
        return bad("id is required");
    };
    // Own limit, never the login cooldown (that would lock the owner out).
    let Some(rec) = find_user(&st, &sess.user) else {
        return unauthorized();
    };
    let current = b.get("current").and_then(|x| x.as_str()).unwrap_or("");
    if current.is_empty() || current.len() > MAX_PASSWORD_BYTES {
        return bad("enter your password");
    }
    let slot = format!("{}|{}", sess.user, client_ip(&headers).unwrap_or_default());
    if let Some(wait) = reveal_limit::blocked(&slot) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({"error": format!("too many wrong passwords for showing keys; try again in {} min", (wait + 59) / 60)})),
        )
            .into_response();
    }
    match st
        .guard
        .verify_password(current.to_string(), rec.password_hash.clone())
        .await
    {
        None => return crate::guard::busy(),
        Some(false) => {
            reveal_limit::fail(&slot);
            act(&st, &headers, "key_reveal_fail", Some(&sess.user), &id);
            return forbidden("password is incorrect");
        }
        Some(true) => reveal_limit::clear(&slot),
    }
    let sealed = st
        .db
        .read(|c| memora_state::keys::get_secret(c, &id))
        .ok()
        .flatten();
    let Some(raw) = sealed.and_then(|s| crate::secrets::open(st.db.state_dir(), &s)) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "not_stored", "message": "this key's secret is not stored; roll it to get a new one"})),
        )
            .into_response();
    };
    let _ = st
        .db
        .write(|tx| act_tx(tx, &headers, "key_revealed", Some(&sess.user), &id));
    let mut r = Json(json!({"ok": true, "id": id, "key": raw})).into_response();
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

/// `POST /api/keys/roll` `{id}` -> `{ok:true,id,key}` (new key material, same id).
async fn h_api_key_roll(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let Some(id) = body_str(&b, "id") else {
        return bad("id is required");
    };
    let raw = memora_gateway::generate_key();
    let hash = memora_gateway::hash_api_key(&raw);
    let prefix = memora_gateway::key_prefix(&raw);
    let user = actor_name(&st, &headers, &key);
    let res = st.db.write(|tx| {
        memora_state::keys::roll(tx, &id, &hash, &prefix)?;
        if let Some(sealed) = crate::secrets::seal(st.db.state_dir(), &raw) {
            memora_state::keys::put_secret(tx, &id, &sealed)?;
        }
        act_tx(tx, &headers, "key_rolled", user.as_deref(), &id)
    });
    if let Err(e) = res {
        return db_err(e, "key not found");
    }
    cache::reload(&st, Domain::Keys);
    if !st.profiles_dir.as_os_str().is_empty() {
        match st.db.read(|c| memora_state::keys::get(c, &id)) {
            Ok(Some(key_row)) => profile_warning(
                &id,
                "roll",
                crate::profiles::rotate_profile(
                    &st.profiles_dir,
                    &id,
                    &key_row.name,
                    &raw,
                    &request_mcp_url(&headers),
                ),
            ),
            Ok(None) => {
                tracing::warn!(key_id = %id, "rolled API key was not found for its agent profile")
            }
            Err(error) => {
                tracing::warn!(key_id = %id, %error, "could not load rolled API key for its agent profile")
            }
        }
    }
    Json(json!({
        "ok": true, "id": id, "key": raw, "prefix": prefix, "persisted": true,
    }))
    .into_response()
}

/// `POST /api/keys/update` `{id, name?, enabled?, tools?: "*"|[names], scopes?: [..], ask_first?}`
/// -> `{ok, id, name, enabled, tools, scopes, persisted}`. Unknown tool or
/// scope names -> 400.
async fn h_api_key_update(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let Some(id) = body_str(&b, "id") else {
        return bad("id is required");
    };
    let (tools, scopes) = match key_permission_fields(&b) {
        Ok(x) => x,
        Err(r) => return *r,
    };
    // An update never silently turns a key into one that can do nothing.
    if scopes.as_ref().is_some_and(|s| s.is_empty()) {
        return bad("scopes must not be empty");
    }
    // `ask_first: true` makes it an agent whose changes wait; new scopes end that.
    let ask_first = b.get("ask_first").and_then(Value::as_bool);
    if ask_first == Some(true) && scopes.is_some() {
        return bad("send either ask_first or scopes, not both");
    }
    let perms_changed = tools.is_some() || scopes.is_some() || ask_first.is_some();
    let requested_name = body_str(&b, "name");
    let patch = memora_state::keys::KeyPatch {
        name: requested_name.clone(),
        enabled: b.get("enabled").and_then(|x| x.as_bool()),
        scopes: scopes.as_deref().map(cache::scopes_from_names),
        tools: tools.as_ref().map(cache::grant_to_db),
    };
    // `color`: a hex string sets it, "" or null clears it, absent leaves it.
    let color = b.get("color").map(|v| v.as_str().unwrap_or("").to_string());
    let user = actor_name(&st, &headers, &key);
    let res = st.db.write(|tx| {
        let mut k = memora_state::keys::update(tx, &id, &patch)?;
        match ask_first {
            Some(true) => k = only_ask_first(tx, &id)?,
            Some(false) => memora_state::settings::set_ask_first(tx, &id, false)?,
            None if scopes.is_some() => memora_state::settings::set_ask_first(tx, &id, false)?,
            None => {}
        }
        if let Some(c) = &color {
            k = memora_state::keys::set_color(tx, &id, Some(c))?;
        }
        act_tx(tx, &headers, "key_updated", user.as_deref(), &id)?;
        if perms_changed {
            let scopes = cache::scope_names(&k.scopes);
            let detail = permissions_detail(&id, &cache::grant_from_db(&k.tools), &scopes);
            act_tx(tx, &headers, "key_permissions", user.as_deref(), &detail)?;
        }
        Ok(k)
    });
    let out = match res {
        Ok(k) => k,
        Err(e) => return db_err(e, "key not found"),
    };
    cache::reload(&st, Domain::Keys);
    if !st.profiles_dir.as_os_str().is_empty() {
        if let Some(name) = requested_name {
            profile_warning(
                &id,
                "rename",
                crate::profiles::rename_profile(&st.profiles_dir, &id, &name),
            );
        }
    }
    Json(json!({
        "ok": true, "id": id, "name": out.name, "enabled": out.enabled, "color": out.color,
        "tools": cache::grant_from_db(&out.tools).to_value(),
        "scopes": cache::scope_names(&out.scopes), "persisted": true,
    }))
    .into_response()
}

/// `GET /api/tools` -> `{tools: [{name, category, description, enabled}]}`
async fn h_api_tools(State(st): State<AppState>) -> Response {
    Json(memora_mcp::tools_status(&st.mcp.disabled_tools())).into_response()
}

/// `POST /api/tools` `{name, enabled}` -> `{ok, name, enabled}`.
/// Unknown tool -> 400.
async fn h_api_tools_set(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let Some(name) = body_str(&b, "name") else {
        return bad("name is required");
    };
    let Some(enabled) = b.get("enabled").and_then(|x| x.as_bool()) else {
        return bad("enabled (boolean) is required");
    };
    if !memora_mcp::is_catalog_tool(&name) {
        return bad(&format!("unknown tool: {name}"));
    }
    let user = actor_name(&st, &headers, &key);
    let ip = client_ip(&headers);
    match st
        .mcp
        .set_tool_enabled(&name, enabled, ip.as_deref(), user.as_deref())
    {
        Ok(()) => Json(json!({"ok": true, "name": name, "enabled": enabled})).into_response(),
        Err(e) => {
            tracing::error!(tool = %name, "could not switch the tool: {e:#}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "could not save the tool switch"})),
            )
                .into_response()
        }
    }
}

/// `POST /api/keys/delete` `{id}` -> `{ok:true}` (moves the key to the trash).
async fn h_api_key_delete(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let Some(id) = body_str(&b, "id") else {
        return bad("id is required");
    };
    let user = actor_name(&st, &headers, &key);
    let res = st.db.write(|tx| {
        memora_state::keys::trash(tx, &id, memora_state::now())?;
        act_tx(tx, &headers, "key_deleted", user.as_deref(), &id)
    });
    if let Err(e) = res {
        return db_err(e, "key not found");
    }
    cache::reload(&st, Domain::Keys);
    if !st.profiles_dir.as_os_str().is_empty() {
        profile_warning(
            &id,
            "delete",
            crate::profiles::remove_profile(&st.profiles_dir, &id),
        );
    }
    Json(json!({"ok": true, "id": id, "persisted": true})).into_response()
}

/// `POST /api/keys/restore` `{id}` -> `{ok:true}` (back out of the trash).
async fn h_api_key_restore(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let Some(id) = body_str(&b, "id") else {
        return bad("id is required");
    };
    let user = actor_name(&st, &headers, &key);
    let res = st.db.write(|tx| {
        memora_state::keys::restore(tx, &id)?;
        act_tx(tx, &headers, "key_restored", user.as_deref(), &id)
    });
    if let Err(e) = res {
        return db_err(e, "no deleted key with that id");
    }
    cache::reload(&st, Domain::Keys);
    if !st.profiles_dir.as_os_str().is_empty() {
        match st.db.read(|c| memora_state::keys::get(c, &id)) {
            Ok(Some(key_row)) => match st.db.read(|c| memora_state::keys::get_secret(c, &id)) {
                Ok(Some(sealed)) => match crate::secrets::open(st.db.state_dir(), &sealed) {
                    Some(raw) => profile_warning(
                        &id,
                        "restore",
                        crate::profiles::write_profile(
                            &st.profiles_dir,
                            &id,
                            &key_row.name,
                            &raw,
                            &request_mcp_url(&headers),
                        ),
                    ),
                    None => {
                        tracing::warn!(key_id = %id, "could not open restored API key secret for its agent profile")
                    }
                },
                Ok(None) => {
                    tracing::warn!(key_id = %id, "restored API key has no stored secret for its agent profile")
                }
                Err(error) => {
                    tracing::warn!(key_id = %id, %error, "could not load restored API key secret for its agent profile")
                }
            },
            Ok(None) => {
                tracing::warn!(key_id = %id, "restored API key was not found for its agent profile")
            }
            Err(error) => {
                tracing::warn!(key_id = %id, %error, "could not load restored API key for its agent profile")
            }
        }
    }
    Json(json!({"ok": true, "id": id, "persisted": true})).into_response()
}

/// `POST /api/keys/purge` `{id}` -> `{ok:true}`: deletes a trashed key for good, now, instead of
/// waiting for retention. `404` for a live or unknown id.
async fn h_api_key_purge(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let Some(id) = body_str(&b, "id") else {
        return bad("id is required");
    };
    let user = actor_name(&st, &headers, &key);
    let res = st.db.write(|tx| {
        memora_state::keys::purge_trashed(tx, &id)?;
        act_tx(tx, &headers, "key_purged", user.as_deref(), &id)
    });
    if let Err(e) = res {
        return db_err(e, "no deleted key with that id");
    }
    cache::reload(&st, Domain::Keys);
    if !st.profiles_dir.as_os_str().is_empty() {
        profile_warning(
            &id,
            "purge",
            crate::profiles::remove_profile(&st.profiles_dir, &id),
        );
    }
    Json(json!({"ok": true, "id": id, "persisted": true})).into_response()
}

fn parse_kind(s: &str) -> Option<RuleKind> {
    match s.trim().to_lowercase().as_str() {
        "ip" => Some(RuleKind::Ip),
        "range" => Some(RuleKind::Range),
        "cidr" => Some(RuleKind::Cidr),
        "domain" => Some(RuleKind::Domain),
        "all" | "*" => Some(RuleKind::All),
        _ => None,
    }
}

fn parse_action(s: &str) -> Option<AccessAction> {
    match s.trim().to_lowercase().as_str() {
        "allow" | "permit" => Some(AccessAction::Allow),
        "block" | "deny" => Some(AccessAction::Block),
        _ => None,
    }
}

/// `POST /api/access/rules` `{op:"add"|"remove",kind,value,action}` -> `{ok:true}`
async fn h_api_access_rules(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let op = body_str(&b, "op").unwrap_or_else(|| "add".to_string());
    let kind_raw = body_str(&b, "kind").unwrap_or_default();
    let value = body_str(&b, "value").unwrap_or_default();
    // Edit a copy; the stored stack (validated by the repository) is the truth.
    let mut stack = rd(&st.cache.access).clone();

    match op.as_str() {
        "add" => {
            let Some(kind) = parse_kind(&kind_raw) else {
                return bad("kind must be one of: ip, range, cidr, domain, all");
            };
            let Some(action) =
                parse_action(&body_str(&b, "action").unwrap_or_else(|| "block".into()))
            else {
                return bad("action must be allow or block");
            };
            if !matches!(kind, RuleKind::All) && value.is_empty() {
                return bad("value is required");
            }
            let id = format!("r_{}", (now_secs() * 1000.0) as u64);
            stack.rules.push(AccessRule {
                id,
                kind,
                value,
                action,
                enabled: true,
                note: String::new(),
            });
        }
        "remove" => {
            // Without kind and value the filter below would match every rule.
            if kind_raw.is_empty() && value.is_empty() {
                return bad("kind or value is required to remove a rule");
            }
            let kind = parse_kind(&kind_raw);
            if kind.is_none() && !kind_raw.is_empty() {
                return bad("kind must be one of: ip, range, cidr, domain, all");
            }
            let before = stack.rules.len();
            stack.rules.retain(|r| {
                let kind_ok = kind.as_ref().map(|k| k == &r.kind).unwrap_or(true);
                let value_ok = value.is_empty() || r.value == value;
                !(kind_ok && value_ok)
            });
            if stack.rules.len() == before {
                return (
                    StatusCode::NOT_FOUND,
                    Json(json!({"error": "rule not found"})),
                )
                    .into_response();
            }
        }
        other => return bad(&format!("unknown op: {other}")),
    }

    let count = stack.rules.len();
    let stored = cache::access_to_db(&stack);
    let user = actor_name(&st, &headers, &key);
    let res = st.db.write(|tx| {
        memora_state::access::save(tx, &stored)?;
        act_tx(
            tx,
            &headers,
            "access_rules",
            user.as_deref(),
            &format!("{op}: {count} rule(s)"),
        )
    });
    if let Err(e) = res {
        return db_err(e, "rule not found");
    }
    cache::reload(&st, Domain::Access);
    Json(json!({"ok": true, "count": count, "persisted": true})).into_response()
}

/// `POST /api/auth/login` `{username,password}` -> `200` / `401` / `423` locked.
async fn h_auth_login(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_public_ok(&headers) {
        return csrf_fail();
    }
    if cache::arm_window(&st).status == ArmStatus::Locked {
        return (
            StatusCode::LOCKED,
            Json(json!({
                "error": "sign-in is paused on the server; run memora-cli unlock there",
                "locked": true,
            })),
        )
            .into_response();
    }
    let (Some(username), Some(password)) = (body_str(&b, "username"), body_password(&b)) else {
        return bad("username and password are required");
    };
    if password.len() > MAX_PASSWORD_BYTES || username.len() > 64 {
        return failed_attempt(
            &st,
            &headers,
            StatusCode::UNAUTHORIZED,
            "invalid credentials",
        );
    }
    // Slow mode after distributed failures: costs a guesser far more than the owner.
    if st.guard.account_hot() {
        tokio::time::sleep(crate::guard::HOT_LOGIN_DELAY).await;
    }
    let rec = find_user(&st, &username);
    // An unknown username still pays for one argon2 verify (no timing oracle).
    let hash = rec
        .as_ref()
        .filter(|r| !r.password_hash.is_empty())
        .map(|r| r.password_hash.clone())
        .unwrap_or_else(crate::guard::dummy_hash);
    let Some(matches) = st.guard.verify_password(password, hash).await else {
        return crate::guard::busy();
    };
    let rec = match rec {
        Some(r) if matches => r,
        _ => {
            return failed_attempt(
                &st,
                &headers,
                StatusCode::UNAUTHORIZED,
                "invalid credentials",
            );
        }
    };
    if !rec.enabled {
        return forbidden("account disabled");
    }
    succeeded(&st, &headers);
    let ttl = session_ttl(&st);
    let sid = st.db.write(|tx| {
        act_tx(tx, &headers, "login_ok", Some(&rec.username), "")?;
        create_session(tx, &st, &headers)
    });
    let sid = match sid {
        Ok(s) => s,
        Err(e) => return db_err(e, "user not found"),
    };
    let cookie = super::session_cookie_header(&sid, ttl, super::is_https(&headers));
    with_cookie(
        StatusCode::OK,
        json!({
            "ok": true, "user": rec.username,
            "expires_in": ttl, "redirect": "/",
        }),
        Some(cookie),
    )
}

/// `POST /api/auth/logout` `{}` -> `{ok:true}` and clears the session cookie.
async fn h_auth_logout(State(st): State<AppState>, headers: HeaderMap) -> Response {
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    if let Some(sid) = super::cookie_value(&headers, cache::SESSION_COOKIE) {
        let user = owner_name(&st);
        let hash = cache::sid_hash(&sid);
        let res = st.db.write(|tx| {
            if memora_state::session::revoke(tx, &hash)? {
                act_tx(tx, &headers, "logout", user.as_deref(), "")?;
            }
            Ok(())
        });
        if let Err(e) = res {
            tracing::error!("could not end the session: {e}");
        }
    }
    with_cookie(
        StatusCode::OK,
        json!({"ok": true}),
        Some(super::clear_cookie_header()),
    )
}

/// `POST /api/auth/bootstrap` `{username,password}` -> `{ok:true}` (403 when the setup window is not armed).
async fn h_auth_bootstrap(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_public_ok(&headers) {
        return csrf_fail();
    }
    // Held to the end: a second submit waits, then finds the window closed.
    let _account = ACCOUNT_LOCK.lock().await;
    if cache::arm_window(&st).status != ArmStatus::Armed {
        return forbidden("setup window is not open; run memora-cli setup on the server");
    }
    if !code_ok(&st, &b) {
        return wrong_code(&st, &headers);
    }
    if !readiness(&st).values().all(|v| v.as_bool() == Some(true)) {
        return forbidden("instance is not ready: the vault or state folder is not writable");
    }
    if rd(&st.cache.owner).is_some() {
        return forbidden("an account already exists; use reset-password");
    }
    let (Some(username), Some(password)) = (body_str(&b, "username"), body_password(&b)) else {
        return bad("username and password are required");
    };
    if !memora_gateway::valid_username(&username) {
        return bad("invalid username: use letters, digits, '-', '_' or '.', at most 32");
    }
    let minlen = min_password_len(&st);
    if password.chars().count() < minlen {
        return bad(&format!("password must be at least {minlen} characters"));
    }
    if password.len() > MAX_PASSWORD_BYTES {
        return too_long_password();
    }
    let Some(hash) = st.guard.hash_password(password).await else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "password hashing failed"})),
        )
            .into_response();
    };
    let user = username.to_lowercase();
    let code = body_code_hash(&b);
    // One transaction: the code is re-checked and consumed with the owner it creates
    // (the CLI may have created one while argon2 ran).
    let res = st.db.write(|tx| {
        let now = memora_state::now();
        if memora_state::arm::verify_code(tx, &code, now)? != CodeCheck::Valid {
            return Ok(Err(false));
        }
        if memora_state::owner::get(tx)?.is_some() {
            return Ok(Err(true));
        }
        memora_state::owner::set_owner(tx, &user, &hash, now)?;
        memora_state::arm::disarm(tx)?;
        act_tx(
            tx,
            &headers,
            "setup_done",
            Some(&user),
            "owner created in the browser",
        )?;
        create_session(tx, &st, &headers).map(Ok)
    });
    cache::reload(&st, Domain::Arm);
    cache::reload(&st, Domain::Auth);
    let sid = match res {
        Ok(Ok(sid)) => sid,
        Ok(Err(true)) => return forbidden("an account already exists; use reset-password"),
        Ok(Err(false)) => {
            return forbidden("setup window is not open; run memora-cli setup on the server")
        }
        Err(e) => return db_err(e, "not found"),
    };
    succeeded(&st, &headers);
    let ttl = session_ttl(&st);
    let cookie = super::session_cookie_header(&sid, ttl, super::is_https(&headers));
    with_cookie(
        StatusCode::OK,
        json!({"ok": true, "user": user, "redirect": "/", "persisted": true}),
        Some(cookie),
    )
}

/// `POST /api/auth/reset` `{username,password}` -> `{ok:true}` (403 when the reset window is not armed).
async fn h_auth_reset(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if !csrf_public_ok(&headers) {
        return csrf_fail();
    }
    let _account = ACCOUNT_LOCK.lock().await;
    if cache::arm_window(&st).status != ArmStatus::Armed {
        return forbidden("reset window is not open; run memora-cli reset-password on the server");
    }
    if !code_ok(&st, &b) {
        return wrong_code(&st, &headers);
    }
    let (Some(username), Some(password)) = (body_str(&b, "username"), body_password(&b)) else {
        return bad("username and password are required");
    };
    if !memora_gateway::valid_username(&username) {
        return bad("invalid username: use letters, digits, '-', '_' or '.', at most 32");
    }
    let minlen = min_password_len(&st);
    if password.chars().count() < minlen {
        return bad(&format!("password must be at least {minlen} characters"));
    }
    if password.len() > MAX_PASSWORD_BYTES {
        return too_long_password();
    }
    if rd(&st.cache.owner).is_none() {
        return forbidden("no account exists yet; run memora-cli setup instead");
    }
    let Some(hash) = st.guard.hash_password(password).await else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "password hashing failed"})),
        )
            .into_response();
    };
    // Code check, owner update (may rename), sign-out everywhere and closing the
    // window commit together.
    let user = username.to_lowercase();
    let code = body_code_hash(&b);
    let res = st.db.write(|tx| {
        let now = memora_state::now();
        if memora_state::arm::verify_code(tx, &code, now)? != CodeCheck::Valid {
            return Ok(Err(false));
        }
        if memora_state::owner::get(tx)?.is_none() {
            return Ok(Err(true));
        }
        memora_state::owner::set_owner(tx, &user, &hash, now)?;
        memora_state::session::revoke_all(tx)?;
        memora_state::arm::disarm(tx)?;
        act_tx(
            tx,
            &headers,
            "password_reset",
            Some(&user),
            "reset in the browser; every device signed out",
        )?;
        Ok(Ok(()))
    });
    cache::reload(&st, Domain::Arm);
    cache::reload(&st, Domain::Auth);
    match res {
        Ok(Ok(())) => {}
        Ok(Err(true)) => return forbidden("no account exists yet; run memora-cli setup instead"),
        Ok(Err(false)) => {
            return forbidden(
                "reset window is not open; run memora-cli reset-password on the server",
            )
        }
        Err(e) => return db_err(e, "not found"),
    }
    succeeded(&st, &headers);
    Json(json!({"ok": true, "user": user, "persisted": true})).into_response()
}

/// `POST /api/auth/profile` `{display_name?, current?, password?, confirm?}` -> `{ok:true}`;
/// a password change goes through [`change_password`].
async fn h_auth_profile(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    let Some(sess) = super::session_of(&st, &headers) else {
        return unauthorized();
    };
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    if b.get("password")
        .and_then(|x| x.as_str())
        .is_some_and(|p| !p.is_empty())
    {
        return change_password(&st, &headers, &sess, &b).await;
    }
    let Some(rec) = find_user(&st, &sess.user) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "user not found"})),
        )
            .into_response();
    };
    let Some(dn) = b
        .get("display_name")
        .and_then(|x| x.as_str())
        .map(|s| s.trim().chars().take(48).collect::<String>())
    else {
        return Json(json!({"ok": true, "changed": false})).into_response();
    };
    if let Err(e) = st
        .db
        .write(|tx| memora_state::owner::set_display_name(tx, &dn))
    {
        return db_err(e, "user not found");
    }
    cache::reload(&st, Domain::Auth);
    Json(json!({
        "ok": true, "changed": true, "persisted": true,
        "user": rec.username, "password_changed": false,
    }))
    .into_response()
}

/// Vault fields for `/api/settings`.
fn vault_info(st: &AppState) -> serde_json::Map<String, Value> {
    let vault = st.vault_path();
    let mut m = serde_json::Map::new();
    m.insert("vault_configured".into(), json!(vault.is_some()));
    m.insert("vault".into(), json!(vault));
    let suggested = st
        .db
        .read(memora_state::settings::suggested_vault)
        .unwrap_or(None);
    m.insert("vault_suggested".into(), json!(suggested));
    m
}

/// Check a folder offered as the vault (absolute, no `..`, writable; created when
/// `create`). Returns the canonical path and whether it was created.
pub(crate) fn validate_vault_path(
    raw: &str,
    create: bool,
    state_dir: &Path,
) -> Result<(PathBuf, bool), String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("enter a folder path".into());
    }
    if raw.chars().any(|c| c.is_control()) {
        return Err("the path contains control characters".into());
    }
    let p = Path::new(raw);
    if !p.is_absolute() {
        return Err(if cfg!(windows) {
            "use an absolute path, such as C:\\Users\\you\\memora".into()
        } else {
            "use an absolute path, starting with /".into()
        });
    }
    if p.components().any(|c| c == Component::ParentDir) {
        return Err("the path must not contain '..'".into());
    }
    let Some(parent) = p.parent() else {
        return Err("the filesystem root cannot be the vault".into());
    };
    let mut created = false;
    if !p.exists() {
        if !create {
            return Err(format!(
                "{raw} does not exist; tick \"create folder if missing\" to create it"
            ));
        }
        if !parent.is_dir() {
            return Err(format!(
                "the parent folder {} does not exist",
                parent.display()
            ));
        }
        // Checked before anything is created, so a refused path leaves nothing behind.
        if let (Ok(real_parent), Some(name)) = (canonical(parent), p.file_name()) {
            reserved_vault_path(&real_parent.join(name), state_dir)?;
        }
        fs::create_dir(p).map_err(|e| format!("cannot create {raw}: {e}"))?;
        memora_gateway::match_dir_owner(p, parent);
        created = true;
    }
    if !p.is_dir() {
        return Err(format!("{raw} is not a folder"));
    }
    if !memora_gateway::dir_writable(p) {
        return Err(format!("{raw} is not writable by the server"));
    }
    let abs = canonical(p).unwrap_or_else(|_| p.to_path_buf());
    reserved_vault_path(&abs, state_dir)?;
    Ok((abs, created))
}

/// `canonicalize` without the Windows `\\?\` prefix ([`memora_state::canonical_path`]).
fn canonical(p: &Path) -> std::io::Result<PathBuf> {
    memora_state::canonical_path(p)
}

/// Refuse a vault (symlinks already resolved in `abs`) that is, contains or sits
/// inside the state folder, or lies in a system folder.
fn reserved_vault_path(abs: &Path, state_dir: &Path) -> Result<(), String> {
    if let Ok(state) = canonical(state_dir) {
        if state.starts_with(abs) || abs.starts_with(&state) {
            return Err("the vault cannot be, contain or sit inside the state folder".into());
        }
    }
    #[cfg(unix)]
    const SYSTEM: &[&str] = &[
        "/proc", "/sys", "/dev", "/boot", "/etc", "/bin", "/sbin", "/usr", "/lib", "/lib64",
    ];
    #[cfg(windows)]
    let system: Vec<PathBuf> = [
        "SystemRoot",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramData",
    ]
    .iter()
    .filter_map(std::env::var_os)
    .map(PathBuf::from)
    .collect();
    #[cfg(unix)]
    let system: Vec<PathBuf> = SYSTEM.iter().map(PathBuf::from).collect();
    if abs.parent().is_none() || system.iter().any(|d| inside(abs, d, cfg!(windows))) {
        return Err("a system folder cannot be the vault".into());
    }
    Ok(())
}

/// Whether `p` is `dir` or below it, optionally ignoring case (Windows).
fn inside(p: &Path, dir: &Path, ignore_case: bool) -> bool {
    if !ignore_case {
        return p.starts_with(dir);
    }
    let low = |c: std::path::Component| c.as_os_str().to_string_lossy().to_lowercase();
    let mut pc = p.components();
    dir.components()
        .all(|d| pc.next().is_some_and(|c| low(c) == low(d)))
}

/// Note, link and folder counts of the current vault (walks every note, off the runtime).
async fn vault_stats(st: &AppState) -> Option<Value> {
    st.vault_path()?;
    let store = st.store.clone();
    tokio::task::spawn_blocking(move || {
        let s = cache::lock(&store).stats();
        json!({"notes": s.notes, "links": s.links, "folders": s.folders})
    })
    .await
    .ok()
}

/// `GET /api/settings` -> `{user, vault_configured, vault, vault_suggested,
/// vault_writable, stats, min_password_len, expires_in, session_ttl,
/// session_max_age, state_dir}`.
async fn h_settings_get(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let Some(sess) = super::session_of(&st, &headers) else {
        return unauthorized();
    };
    let expires_in = cache::remaining(&st, &sess);
    let mut out = vault_info(&st);
    let writable = st.vault_path().map(|v| dir_writable(Path::new(&v)));
    out.insert("user".into(), json!(sess.user));
    out.insert("vault_writable".into(), json!(writable));
    out.insert("stats".into(), json!(vault_stats(&st).await));
    out.insert("min_password_len".into(), json!(min_password_len(&st)));
    out.insert("expires_in".into(), json!(expires_in));
    let (ttl, max_age) = cache::session_limits(&st);
    out.insert("session_ttl".into(), json!(ttl));
    out.insert("session_max_age".into(), json!(max_age));
    out.insert(
        "state_dir".into(),
        json!(st.db.state_dir().to_string_lossy()),
    );
    Json(Value::Object(out)).into_response()
}

/// Verify the owner's current password (`current`); `Err` is the response to return.
async fn check_current(
    st: &AppState,
    headers: &HeaderMap,
    sess: &WebSession,
    b: &Value,
) -> Result<Owner, Box<Response>> {
    let Some(rec) = find_user(st, &sess.user) else {
        return Err(Box::new(unauthorized()));
    };
    let current = b.get("current").and_then(|x| x.as_str()).unwrap_or("");
    if current.is_empty() {
        return Err(Box::new(bad("enter your current password")));
    }
    if current.len() > MAX_PASSWORD_BYTES {
        return Err(Box::new(failed_attempt(
            st,
            headers,
            StatusCode::FORBIDDEN,
            "current password is incorrect",
        )));
    }
    match st
        .guard
        .verify_password(current.to_string(), rec.password_hash.clone())
        .await
    {
        None => Err(Box::new(crate::guard::busy())),
        Some(false) => Err(Box::new(failed_attempt(
            st,
            headers,
            StatusCode::FORBIDDEN,
            "current password is incorrect",
        ))),
        Some(true) => Ok(rec),
    }
}

/// Change the owner password; every other session is signed out.
async fn change_password(
    st: &AppState,
    headers: &HeaderMap,
    sess: &WebSession,
    b: &Value,
) -> Response {
    let pw = b.get("password").and_then(|x| x.as_str()).unwrap_or("");
    let confirm = b.get("confirm").and_then(|x| x.as_str()).unwrap_or("");
    let minlen = min_password_len(st);
    if pw.chars().count() < minlen {
        return bad(&format!(
            "the new password must be at least {minlen} characters"
        ));
    }
    if pw.len() > MAX_PASSWORD_BYTES {
        return too_long_password();
    }
    if pw != confirm {
        return bad("the new password and its confirmation do not match");
    }
    let rec = match check_current(st, headers, sess, b).await {
        Ok(r) => r,
        Err(resp) => return *resp,
    };
    if b.get("current").and_then(|x| x.as_str()) == Some(pw) {
        return bad("the new password is the same as the current one");
    }
    succeeded(st, headers);
    let Some(hash) = st.guard.hash_password(pw.to_string()).await else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "password hashing failed"})),
        )
            .into_response();
    };
    let ip = client_ip(headers);
    let now = memora_state::now();
    let res = st.db.write(|tx| {
        // The sessions about to end, so their browsers can be told why.
        let others: Vec<String> = memora_state::session::list(tx)?
            .into_iter()
            .map(|s| s.sid_hash)
            .filter(|h| *h != sess.sid_hash)
            .collect();
        let n = memora_state::owner::change_password(
            tx,
            &hash,
            Some(&sess.sid_hash),
            ip.as_deref(),
            now,
        )?;
        Ok((n, others))
    });
    let revoked = match res {
        Ok((n, others)) => {
            memora_state::session::remember_revoked(others, REASON_PASSWORD_CHANGED, now);
            n
        }
        Err(e) => return db_err(e, "user not found"),
    };
    cache::reload(st, Domain::Auth);
    tracing::info!(user = %rec.username, revoked, "password changed");
    Json(json!({
        "ok": true, "user": rec.username, "password_changed": true,
        "revoked_sessions": revoked, "persisted": true,
    }))
    .into_response()
}

/// `POST /api/settings/password` `{current, password, confirm}` ->
/// `{ok, revoked_sessions}`; `400` invalid, `403` wrong current password.
async fn h_settings_password(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    let Some(sess) = super::session_of(&st, &headers) else {
        return unauthorized();
    };
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    change_password(&st, &headers, &sess, &b).await
}

/// `POST /api/settings/username` `{username, current}` -> `{ok, user}`; every device
/// stays signed in.
async fn h_settings_username(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    let Some(sess) = super::session_of(&st, &headers) else {
        return unauthorized();
    };
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let Some(username) = body_str(&b, "username") else {
        return bad("enter a username");
    };
    if !memora_gateway::valid_username(&username) {
        return bad("invalid username: use letters, digits, '-', '_' or '.', at most 32");
    }
    let new = username.to_lowercase();
    let rec = match check_current(&st, &headers, &sess, &b).await {
        Ok(r) => r,
        Err(resp) => return *resp,
    };
    succeeded(&st, &headers);
    if new == rec.username {
        return Json(json!({"ok": true, "user": new, "changed": false})).into_response();
    }
    let res = st.db.write(|tx| {
        memora_state::owner::rename(tx, &new)?;
        act_tx(
            tx,
            &headers,
            "username_changed",
            Some(&new),
            &format!("was {}", rec.username),
        )
    });
    if let Err(e) = res {
        return db_err(e, "user not found");
    }
    cache::reload(&st, Domain::Auth);
    tracing::info!(from = %rec.username, to = %new, "owner renamed");
    Json(json!({"ok": true, "user": new, "changed": true, "persisted": true})).into_response()
}

/// Reason code for sessions ended by a password change.
const REASON_PASSWORD_CHANGED: &str = "password_changed";
/// Reason code for a session signed out from another device's settings page.
const REASON_SIGNED_OUT_REMOTELY: &str = "signed_out_remotely";
/// Characters of `sid_hash` used as a session id in the settings page.
const SESSION_ID_LEN: usize = 16;

/// Why the session cookie in `headers` no longer works, when it was ended on purpose.
/// `None` without a cookie or while the session is still live.
fn signed_out_reason(st: &AppState, headers: &HeaderMap) -> Option<String> {
    let raw = super::cookie_value(headers, cache::SESSION_COOKIE)?;
    if super::session_of(st, headers).is_some() {
        return None;
    }
    memora_state::session::revoked_reason(&cache::sid_hash(&raw), memora_state::now())
}

/// The session whose `sid_hash` starts with `id`; `Err` is the response to return.
fn find_session(
    st: &AppState,
    id: Option<&str>,
) -> Result<memora_state::session::Session, Box<Response>> {
    let id = id
        .map(|x| x.trim().to_ascii_lowercase())
        .unwrap_or_default();
    if id.len() < memora_state::session::MIN_PREFIX_LEN
        || id.len() > 64
        || !id.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(Box::new(bad("session id is required")));
    }
    let rows = match st.db.read(memora_state::session::list) {
        Ok(r) => r,
        Err(e) => return Err(Box::new(db_err(e, "session not found"))),
    };
    let mut hits = rows.into_iter().filter(|s| s.sid_hash.starts_with(&id));
    match (hits.next(), hits.next()) {
        (Some(one), None) => Ok(one),
        (None, _) => Err(Box::new(
            (
                StatusCode::NOT_FOUND,
                Json(json!({"error": "that session has already ended"})),
            )
                .into_response(),
        )),
        _ => Err(Box::new(bad("session id matches more than one session"))),
    }
}

/// `GET /api/settings/sessions` -> `{sessions:[...]}`: live browser sessions, newest first.
async fn h_settings_sessions(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let Some(sess) = super::session_of(&st, &headers) else {
        return unauthorized();
    };
    let (ttl, max_age) = cache::session_limits(&st);
    let now = memora_state::now();
    let rows = match st.db.read(memora_state::session::list) {
        Ok(r) => r,
        Err(e) => return db_err(e, "not found"),
    };
    let list: Vec<Value> = rows
        .iter()
        .filter(|s| s.is_live(ttl, max_age, now))
        .map(|s| {
            let current = s.sid_hash == sess.sid_hash;
            // This request is newer than the buffered last_seen.
            let last_seen = if current { now } else { s.last_seen };
            json!({
                "id": &s.sid_hash[..SESSION_ID_LEN.min(s.sid_hash.len())],
                "current": current,
                "source": s.source,
                "alias": s.alias,
                "ip": s.ip,
                "user_agent": s.user_agent,
                "created_at": s.created_at,
                "last_seen": last_seen,
                "expires_in": if current { cache::remaining(&st, &sess) } else { s.remaining(ttl, now) },
            })
        })
        .collect();
    Json(json!({"sessions": list, "count": list.len()})).into_response()
}

/// `POST /api/settings/sessions/revoke` `{id}` or `{others: true}` -> `{ok, revoked}`:
/// signs other browsers out (never the current one).
async fn h_settings_session_revoke(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    let Some(sess) = super::session_of(&st, &headers) else {
        return unauthorized();
    };
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let now = memora_state::now();
    let targets: Vec<String> = if b.get("others").and_then(|x| x.as_bool()) == Some(true) {
        match st.db.read(memora_state::session::list) {
            Ok(rows) => rows
                .into_iter()
                .map(|s| s.sid_hash)
                .filter(|h| *h != sess.sid_hash)
                .collect(),
            Err(e) => return db_err(e, "not found"),
        }
    } else {
        match find_session(&st, b.get("id").and_then(|x| x.as_str())) {
            Ok(s) if s.sid_hash == sess.sid_hash => {
                return bad("this is your current session; use sign out instead")
            }
            Ok(s) => vec![s.sid_hash],
            Err(resp) => return *resp,
        }
    };
    let res = st.db.write(|tx| {
        let mut gone = Vec::new();
        for h in &targets {
            if memora_state::session::revoke(tx, h)? {
                gone.push(h.clone());
            }
        }
        if !gone.is_empty() {
            act_tx(
                tx,
                &headers,
                "sessions_revoked",
                Some(&sess.user),
                &format!("{} session(s) signed out from settings", gone.len()),
            )?;
        }
        Ok(gone)
    });
    match res {
        Ok(gone) => {
            let n = gone.len();
            memora_state::session::remember_revoked(gone, REASON_SIGNED_OUT_REMOTELY, now);
            tracing::info!(revoked = n, "sessions signed out from settings");
            Json(json!({"ok": true, "revoked": n})).into_response()
        }
        Err(e) => db_err(e, "session not found"),
    }
}

/// `POST /api/settings/sessions/rename` `{id, alias}` -> `{ok, alias}`: name a device
/// (an empty alias clears it; at most 64 characters).
async fn h_settings_session_rename(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if super::session_of(&st, &headers).is_none() {
        return unauthorized();
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let target = match find_session(&st, b.get("id").and_then(|x| x.as_str())) {
        Ok(s) => s,
        Err(resp) => return *resp,
    };
    let alias = b.get("alias").and_then(|x| x.as_str()).unwrap_or("");
    if alias.chars().any(char::is_control) {
        return bad("the device name cannot contain control characters");
    }
    let alias = alias.trim();
    let res = st
        .db
        .write(|tx| memora_state::session::set_alias(tx, &target.sid_hash, Some(alias)));
    match res {
        Ok(()) => {
            Json(json!({"ok": true, "alias": (!alias.is_empty()).then_some(alias)})).into_response()
        }
        Err(e) => db_err(e, "that session has already ended"),
    }
}

/// `GET /api/settings/sessions/activity?id=` -> `{events:[...], ip, since}`: non-agent
/// activity from the session's IP since it signed in, newest first.
async fn h_settings_session_activity(State(st): State<AppState>, req: Request) -> Response {
    if super::session_of(&st, req.headers()).is_none() {
        return unauthorized();
    }
    let id = super::query_value(req.uri(), "id");
    let target = match find_session(&st, id.as_deref()) {
        Ok(s) => s,
        Err(resp) => return *resp,
    };
    let since = target.created_at - 60;
    let rows = match st
        .db
        .read(|c| memora_state::activity::recent(c, 2000, None))
    {
        Ok(r) => r,
        Err(e) => return db_err(e, "not found"),
    };
    let events: Vec<Value> = rows
        .iter()
        .filter(|e| e.at >= since)
        .filter(|e| target.ip.is_some() && e.ip == target.ip)
        .filter(|e| !e.actor.as_deref().is_some_and(|a| a.starts_with("key:")))
        .take(200)
        .map(|e| e.to_json())
        .collect();
    Json(json!({
        "events": events, "count": events.len(),
        "ip": target.ip, "since": target.created_at,
    }))
    .into_response()
}

/// `POST /api/settings/vault` `{path, create?}` -> `{ok, vault, created, stats}`:
/// validates, stores and switches the running server to the folder.
async fn h_settings_vault(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    let Some(sess) = super::session_of(&st, &headers) else {
        return unauthorized();
    };
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let raw = b
        .get("path")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let create = b.get("create").and_then(|x| x.as_bool()).unwrap_or(false);
    let state = st.db.state_dir().to_path_buf();
    let checked =
        tokio::task::spawn_blocking(move || validate_vault_path(&raw, create, &state)).await;
    let (path, created) = match checked {
        Ok(Ok(v)) => v,
        Ok(Err(msg)) => return bad(&msg),
        Err(_) => return bad("could not check the folder"),
    };
    let vault = path.to_string_lossy().to_string();

    let res = st.db.write(|tx| {
        memora_state::settings::set_vault(tx, Some(&vault), memora_state::now())?;
        act_tx(tx, &headers, "vault_changed", Some(&sess.user), &vault)
    });
    if let Err(e) = res {
        return db_err(e, "not found");
    }
    // Switch first, so the reload sees the same vault and does nothing.
    cache::apply_vault(&st, &path);
    cache::reload(&st, Domain::Settings);
    tracing::info!(user = %sess.user, vault = %vault, created, "vault switched");
    Json(json!({
        "ok": true, "vault": vault, "created": created,
        "stats": vault_stats(&st).await,
    }))
    .into_response()
}

/// The live API key's name for `id`, if the key still exists.
pub(crate) fn key_name(keys: &[memora_state::keys::ApiKey], id: &str) -> Option<String> {
    keys.iter()
        .find(|k| k.id == id)
        .map(|k| k.name.clone())
        .filter(|n| !n.trim().is_empty())
}

/// `(name, kind, id)` of a stored activity actor: `key:<id>` is an agent, anything
/// else a user.
pub(crate) fn resolve_actor(
    keys: &[memora_state::keys::ApiKey],
    actor: Option<&str>,
) -> (Option<String>, Option<&'static str>, Option<String>) {
    match actor {
        None => (None, None, None),
        Some(a) => match a.strip_prefix("key:") {
            Some(id) => (
                Some(key_name(keys, id).unwrap_or_else(|| id.to_string())),
                Some("agent"),
                Some(id.to_string()),
            ),
            None => (Some(a.to_string()), Some("user"), Some(a.to_string())),
        },
    }
}

/// `GET /api/events?since=<unix>&folder=&actor=&limit=N` -> `{events:[...],count}`: the
/// newest `limit` vault events (default 100, max 2000), oldest first.
async fn h_api_events(State(st): State<AppState>, req: Request) -> Response {
    let since = super::query_value(req.uri(), "since").and_then(|v| v.trim().parse::<f64>().ok());
    let limit = super::query_value(req.uri(), "limit")
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or(100)
        .clamp(1, 2000);
    let folder = super::query_value(req.uri(), "folder").filter(|v| !v.trim().is_empty());
    let actor = super::query_value(req.uri(), "actor").filter(|v| !v.trim().is_empty());
    let key = req.extensions().get::<ApiKeyCaller>().cloned();
    let events = crate::with_store(&st, key.as_ref(), move |s| {
        s.get_events_impl(since, folder.as_deref(), actor.as_deref(), limit)
    })
    .await;
    Json(json!({"events": events, "count": events.len()})).into_response()
}

/// Request body cap for `PUT /api/ui/layout/{name}` (512 KiB document plus envelope).
pub(crate) const LAYOUT_BODY_LIMIT: usize = 600 * 1024;

/// Layouts belong to the signed-in browser: API keys are refused (403).
fn layout_gate(key: &Option<Extension<ApiKeyCaller>>, name: &str) -> Option<Response> {
    if key.is_some() {
        return Some(forbidden("UI layouts are for the signed-in browser only"));
    }
    if !memora_state::ui_layout::valid_name(name) {
        return Some(bad(
            "invalid layout name: use 1-40 characters of a-z, 0-9, '_' or '-'",
        ));
    }
    // `srv-*` documents hold server settings and have their own admin routes.
    if name.starts_with("srv-") {
        return Some(forbidden("this name is reserved for server settings"));
    }
    None
}

/// `GET /api/ui/layout/{name}` -> `{name, data: <json>|null, updated_at: <unix>|null}`.
async fn h_ui_layout_get(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    axum::extract::Path(name): axum::extract::Path<String>,
) -> Response {
    if let Some(r) = layout_gate(&key, &name) {
        return r;
    }
    match st.db.read(|c| memora_state::ui_layout::get(c, &name)) {
        Ok(Some(l)) => {
            let data: Value = serde_json::from_str(&l.data).unwrap_or(Value::Null);
            Json(json!({"name": name, "data": data, "updated_at": l.updated_at})).into_response()
        }
        Ok(None) => Json(json!({"name": name, "data": null, "updated_at": null})).into_response(),
        Err(e) => db_err(e, "layout not found"),
    }
}

/// `PUT /api/ui/layout/{name}` `{data: <json>}` -> `{ok:true, updated_at}` (browser only).
async fn h_ui_layout_put(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    axum::extract::Path(name): axum::extract::Path<String>,
    body: axum::body::Bytes,
) -> Response {
    if key.is_some() {
        return forbidden("UI layouts are for the signed-in browser only");
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    if let Some(r) = layout_gate(&key, &name) {
        return r;
    }
    let Ok(Value::Object(mut b)) = serde_json::from_slice::<Value>(&body) else {
        return bad("body must be a JSON object {\"data\": ...}");
    };
    let Some(data) = b.remove("data") else {
        return bad("missing field: data");
    };
    let raw = data.to_string();
    if raw.len() > memora_state::ui_layout::DATA_MAX {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({"error": format!(
                "layout larger than {} bytes",
                memora_state::ui_layout::DATA_MAX
            )})),
        )
            .into_response();
    }
    let now = memora_state::now();
    match st
        .db
        .write(|tx| memora_state::ui_layout::put(tx, &name, &raw, now))
    {
        Ok(at) => Json(json!({"ok": true, "updated_at": at})).into_response(),
        Err(e) => db_err(e, "layout not found"),
    }
}

/// Router for the web UI JSON API; state is attached by the parent router.
pub fn api_router() -> Router<AppState> {
    Router::new()
        .route("/api/note", get(h_api_note))
        .route("/api/history", get(h_api_history))
        .route("/api/note-at", get(h_api_note_at))
        .route("/api/diff", get(h_api_diff))
        .route("/api/vault/file", get(h_api_vault_file))
        .route("/api/folder-meta", get(h_api_folder_meta))
        .route("/api/actors", get(h_api_actors))
        .route("/api/logs", get(h_api_logs))
        .route(
            "/api/logs/settings",
            get(h_api_log_settings).post(h_api_log_settings_set),
        )
        .route("/api/settings/server", post(h_api_server_settings_set))
        .route("/api/config", get(h_api_config))
        .route("/api/update/notice", get(h_update_notice))
        .route("/api/auth/state", get(h_auth_state))
        .route("/api/auth/me", get(h_auth_me))
        .route("/api/auth/events", get(h_auth_events))
        .route("/api/events", get(h_api_events))
        .route(
            "/api/ui/layout/{name}",
            get(h_ui_layout_get)
                .put(h_ui_layout_put)
                .layer(DefaultBodyLimit::max(LAYOUT_BODY_LIMIT)),
        )
        // Vault
        .route("/api/save", post(h_api_save))
        .route("/api/kanban", get(h_api_kanban).post(h_api_kanban_edit))
        .route("/api/kanban/boards", get(h_api_kanban_boards))
        .route("/api/kanban/due", get(h_api_kanban_due))
        .route("/api/create", post(h_api_create))
        .route("/api/rename", post(h_api_rename))
        .route("/api/move", post(h_api_move))
        .route("/api/delete", post(h_api_delete))
        .route("/api/trash", get(h_api_trash))
        .route("/api/trash/restore", post(h_api_trash_restore))
        .route("/api/trash/delete", post(h_api_trash_delete))
        .route("/api/trash/empty", post(h_api_trash_empty))
        .route("/api/history/restore", post(h_api_history_restore))
        .route("/api/folder", post(h_api_folder_create))
        .route("/api/folder/rename", post(h_api_folder_op))
        .route("/api/folder/move", post(h_api_folder_op))
        .route("/api/folder/move-contents", post(h_api_folder_op))
        .route("/api/delete-folder", post(h_api_delete_folder))
        .route("/api/folder-meta", post(h_api_folder_meta_set))
        // Keys
        .route("/api/keys", post(h_api_key_create))
        .route("/api/keys/presets", get(h_api_key_presets))
        .route(
            "/api/keys/sources",
            get(h_source_rules).post(h_source_rules_set),
        )
        .route(
            "/api/keys/tool-list",
            get(h_tool_lists).post(h_tool_lists_set),
        )
        .route("/api/keys/roll", post(h_api_key_roll))
        .route("/api/keys/reveal", post(h_api_key_reveal))
        .route("/api/keys/update", post(h_api_key_update))
        .route("/api/keys/delete", post(h_api_key_delete))
        .route("/api/keys/restore", post(h_api_key_restore))
        .route("/api/keys/purge", post(h_api_key_purge))
        // MCP tool switches
        .route("/api/tools", get(h_api_tools).post(h_api_tools_set))
        // Access rules
        .route("/api/access/rules", post(h_api_access_rules))
        // Auth
        .route(
            "/api/auth/login",
            post(h_auth_login).layer(DefaultBodyLimit::max(AUTH_BODY_LIMIT)),
        )
        .route(
            "/api/auth/verify",
            post(h_auth_verify).layer(DefaultBodyLimit::max(AUTH_BODY_LIMIT)),
        )
        .route(
            "/api/auth/logout",
            post(h_auth_logout).layer(DefaultBodyLimit::max(AUTH_BODY_LIMIT)),
        )
        .route(
            "/api/auth/bootstrap",
            post(h_auth_bootstrap).layer(DefaultBodyLimit::max(AUTH_BODY_LIMIT)),
        )
        .route(
            "/api/auth/reset",
            post(h_auth_reset).layer(DefaultBodyLimit::max(AUTH_BODY_LIMIT)),
        )
        .route(
            "/api/auth/profile",
            post(h_auth_profile).layer(DefaultBodyLimit::max(AUTH_BODY_LIMIT)),
        )
        // Settings
        .route("/api/settings", get(h_settings_get))
        .route(
            "/api/settings/password",
            post(h_settings_password).layer(DefaultBodyLimit::max(AUTH_BODY_LIMIT)),
        )
        .route(
            "/api/settings/username",
            post(h_settings_username).layer(DefaultBodyLimit::max(AUTH_BODY_LIMIT)),
        )
        .route(
            "/api/settings/vault",
            post(h_settings_vault).layer(DefaultBodyLimit::max(AUTH_BODY_LIMIT)),
        )
        .route("/api/settings/sessions", get(h_settings_sessions))
        .route(
            "/api/settings/sessions/revoke",
            post(h_settings_session_revoke).layer(DefaultBodyLimit::max(AUTH_BODY_LIMIT)),
        )
        .route(
            "/api/settings/sessions/rename",
            post(h_settings_session_rename).layer(DefaultBodyLimit::max(AUTH_BODY_LIMIT)),
        )
        .route(
            "/api/settings/sessions/activity",
            get(h_settings_session_activity),
        )
}

#[cfg(test)]
mod tests {
    #[test]
    fn system_folder_check_ignores_case_when_asked() {
        use std::path::Path;
        let win = Path::new("/C/WINDOWS");
        assert!(super::inside(Path::new("/C/Windows/System32"), win, true));
        assert!(!super::inside(Path::new("/C/Windows/System32"), win, false));
        assert!(!super::inside(Path::new("/C/Win/x"), win, true));
        assert!(!super::inside(Path::new("/C"), win, true));
        assert!(super::inside(Path::new("/etc/x"), Path::new("/etc"), false));
    }

    use std::path::{Path, PathBuf};

    /// Every call checks against a state folder that does not exist.
    fn validate_vault_path(raw: &str, create: bool) -> Result<(PathBuf, bool), String> {
        super::validate_vault_path(raw, create, Path::new("/nonexistent-memora-state"))
    }

    /// A fresh scratch folder under the system temp dir.
    fn scratch(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("memora-vault-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn rejects_relative_empty_and_parent_paths() {
        assert!(validate_vault_path("", false).is_err());
        assert!(validate_vault_path("   ", false).is_err());
        assert!(validate_vault_path("data", false).is_err());
        assert!(validate_vault_path("./data", false).is_err());
        assert!(validate_vault_path("/tmp/../etc", false).is_err());
        assert!(validate_vault_path("/", false).is_err());
    }

    #[test]
    fn existing_writable_folder_is_accepted() {
        let d = scratch("ok");
        let (p, created) = validate_vault_path(d.to_str().unwrap(), false).unwrap();
        assert_eq!(p, super::canonical(&d).unwrap());
        assert!(!created);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn missing_folder_needs_create_and_an_existing_parent() {
        let d = scratch("create");
        let target = d.join("vault");
        let t = target.to_str().unwrap();
        assert!(validate_vault_path(t, false).is_err());
        assert!(!target.exists());
        let (p, created) = validate_vault_path(t, true).unwrap();
        assert!(created && p.is_dir());
        // Only one level is created: a missing parent is refused.
        let deep = d.join("a/b");
        assert!(validate_vault_path(deep.to_str().unwrap(), true).is_err());
        assert!(!d.join("a").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    #[cfg(unix)]
    fn system_state_and_control_paths_are_refused() {
        assert!(validate_vault_path("/proc/self", false).is_err());
        assert!(validate_vault_path("/etc", false).is_err());
        assert!(validate_vault_path("/tmp/a\0b", true).is_err());
        assert!(validate_vault_path("/tmp/a\nb", true).is_err());
        // A symlink to a system folder resolves to it and is refused.
        let d = scratch("link");
        let link = d.join("sys");
        std::os::unix::fs::symlink("/proc", &link).unwrap();
        assert!(validate_vault_path(link.to_str().unwrap(), false).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn refused_folder_is_not_created() {
        let state = scratch("state");
        let target = state.join("vault");
        let res = super::validate_vault_path(target.to_str().unwrap(), true, &state);
        assert!(res.is_err());
        assert!(!target.exists());
        let _ = std::fs::remove_dir_all(&state);
    }

    #[test]
    fn a_file_is_not_a_vault() {
        let d = scratch("file");
        let f = d.join("note.md");
        std::fs::write(&f, "x").unwrap();
        assert!(validate_vault_path(f.to_str().unwrap(), false).is_err());
        assert!(validate_vault_path(f.to_str().unwrap(), true).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
