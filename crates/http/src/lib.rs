//! HTTP + MCP server for the Memora vault: `/mcp`, `/api/*`, the web UI and discovery.
//! Middleware order: guard -> access stack -> auth and lock gate -> vault gate.

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        ConnectInfo, Request, State,
    },
    http::{header, HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{Html, IntoResponse, Json, Response},
    routing::{any, get, post},
    Router,
};
use memora_core::MemoryStore;
use memora_gateway::AccessAction;
use memora_mcp::{detect_client, discovery_card, McpServer, RpcRequest, SERVER_VERSION};
use memora_state::arm::ArmStatus;
use memora_state::Db;
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use tokio::sync::broadcast;
use tower_http::compression::Predicate as _;

pub mod api;
mod assets;
pub mod assistant;
pub mod autobackup;
pub mod backups;
pub mod cache;
mod certificates;
pub mod guard;
pub(crate) mod happened;
pub mod images;
pub mod oauth;
pub mod outbound;
pub mod outside;
pub mod pins;
pub mod privacy;
mod profiles;
pub mod relay;
pub mod release;
pub mod restore;
pub mod review;
pub mod shutdown;
pub mod storage;
mod webhook_apps;
pub mod webhooks;

pub use memora_state::secrets;

use cache::rd;
pub use cache::{session_of, Caches, WebSession};
use guard::{Bucket, Guard};

#[derive(Clone)]
pub struct AppState {
    pub store: Arc<Mutex<MemoryStore>>,
    pub mcp: Arc<McpServer>,
    /// The state database (`<MEMORA_STATE>/memora.db`).
    pub db: Db,
    /// Owner, keys, settings, arm window and access stack (see [`cache`]).
    pub cache: Arc<Caches>,
    /// Key usage and key events, written in batches by a background task.
    pub usage: Arc<Mutex<memora_state::usage::UsageBuffer>>,
    /// Session `last_seen` updates, written in batches by a background task.
    pub last_seen: Arc<Mutex<memora_state::session::LastSeenBuffer>>,
    /// Directory holding the web UI assets.
    pub assets: String,
    /// Optional directory for generated agent connection profiles.
    pub profiles_dir: PathBuf,
    /// The configured vault folder; `None` until one is chosen.
    pub vault: Arc<RwLock<Option<String>>>,
    /// Rate limits, failure cooldowns and bounded argon2.
    pub guard: Arc<Guard>,
    /// Hostnames allowed to reach the server (`MEMORA_DOMAIN` / `MEMORA_BASE_URL`);
    /// empty means any host.
    pub domains: Arc<Vec<String>>,
}

impl AppState {
    /// State for `db`: loads the caches; the vault comes from `settings.vault_path`.
    /// `store` must point at that vault (or nowhere when none is configured).
    pub fn new(
        db: Db,
        store: Arc<Mutex<MemoryStore>>,
        assets: String,
        guard: Guard,
        domains: Vec<String>,
    ) -> memora_state::Result<AppState> {
        let cache = Caches::load(&db)?;
        let vault = rd(&cache.settings).vault_path.clone();
        let mcp = Arc::new(McpServer::new(store.clone(), db.clone()));
        Ok(AppState {
            store,
            mcp,
            db,
            cache: Arc::new(cache),
            usage: Arc::default(),
            last_seen: Arc::default(),
            assets,
            profiles_dir: PathBuf::new(),
            vault: Arc::new(RwLock::new(vault)),
            guard: Arc::new(guard),
            domains: Arc::new(domains),
        })
    }

    /// Enable generated agent connection profiles in `profiles_dir`.
    pub fn with_profiles_dir(mut self, profiles_dir: PathBuf) -> Self {
        self.profiles_dir = profiles_dir;
        self
    }

    /// The current vault folder, or `None` when no vault is configured yet.
    pub fn vault_path(&self) -> Option<String> {
        self.vault.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// The API key behind a request, attached by `mw_auth` as a request
/// extension. Absent for browser sessions (full access).
#[derive(Debug, Clone)]
pub struct ApiKeyCaller {
    pub id: String,
    pub name: String,
    pub perms: memora_gateway::KeyPermissions,
    pub ip: String,
}

/// The vault store locked for one request: an API key sees it through its privacy
/// view (fail closed), a browser session sees everything.
pub fn store_as<'a>(
    st: &'a AppState,
    key: Option<&ApiKeyCaller>,
) -> memora_core::privacy::Viewed<'a> {
    let view = key.and_then(|k| memora_mcp::privacy::view_for_key(&st.db, &k.id));
    memora_core::privacy::lock_as(&st.store, view)
}

/// Run vault work for one caller (privacy view from `key`) on the blocking pool, so
/// file and git work never stalls an async worker thread.
pub async fn with_store<T: Send + 'static>(
    st: &AppState,
    key: Option<&ApiKeyCaller>,
    f: impl FnOnce(&MemoryStore) -> T + Send + 'static,
) -> T {
    let (st, key) = (st.clone(), key.cloned());
    vault_work(move || f(&store_as(&st, key.as_ref()))).await
}

/// Run vault work (notes, search, history, MCP tools) on the blocking pool, at most one
/// per CPU at a time (four at least). More at once is no faster on the same CPUs, and
/// each holds its own working memory. Network calls (Mnemo's providers) use [`blocking`].
pub async fn vault_work<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    static SLOTS: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
    let slots = SLOTS.get_or_init(|| {
        let cpus = std::thread::available_parallelism().map_or(4, |n| n.get());
        tokio::sync::Semaphore::new(cpus.max(4))
    });
    let _slot = slots
        .acquire()
        .await
        .expect("the vault semaphore is never closed");
    blocking(f).await
}

/// A snapshot of the store under the caller's view; the lock is held only for the copy,
/// so long reads never queue behind writes.
pub fn snapshot_as(st: &AppState, key: Option<&ApiKeyCaller>) -> MemoryStore {
    store_as(st, key).snapshot()
}

/// Run blocking vault or database work on the blocking pool; a panic in `f` resumes here.
pub async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    match tokio::task::spawn_blocking(f).await {
        Ok(v) => v,
        Err(e) => match e.try_into_panic() {
            Ok(p) => std::panic::resume_unwind(p),
            Err(e) => panic!("blocking task did not finish: {e}"),
        },
    }
}

/// Scope an API key needs for `method path` (`mcp`, `admin`, `read` or `write`),
/// or `None` for routes that do not take keys.
pub fn required_scope(method: &axum::http::Method, path: &str) -> Option<&'static str> {
    if path == "/mcp" || path.starts_with("/mcp/") {
        return Some("mcp");
    }
    let rest = path.strip_prefix("/api/")?;
    let admin = [
        "tools",
        "keys",
        "relay",
        "backups",
        "access",
        "logs/settings",
        "settings/server",
        "settings/media",
        "oauth/clients",
        "privacy",
        "trash/delete",
        "trash/empty",
    ]
    .iter()
    .any(|p| rest == *p || rest.starts_with(&format!("{p}/")));
    if admin {
        return Some("admin");
    }
    if matches!(*method, axum::http::Method::GET | axum::http::Method::HEAD) {
        Some("read")
    } else {
        Some("write")
    }
}

/// The caller IP resolved by `mw_guard` (forwarding headers are honoured only
/// from a trusted proxy), falling back to the TCP peer.
fn client_ip(req: &Request, peer: Option<SocketAddr>) -> String {
    guard::header_ip(req.headers())
        .map(|ip| ip.to_string())
        .or_else(|| peer.map(|p| p.ip().to_string()))
        .unwrap_or_default()
}

/// Front-door guard: domain allow-list, caller IP, per-IP rate limits and failure
/// cooldowns. Direct local requests are not limited.
async fn mw_guard(
    State(st): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    mut req: Request,
    next: Next,
) -> Response {
    // Unknown domains get a bare 404, as if nothing were here.
    let host = request_host(&req);
    if !memora_gateway::host_allowed(&st.domains, &host) {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    }
    // Only a trusted proxy may set forwarding headers, so a direct client cannot
    // steer `is_https`, the CSRF host check or the OAuth base URL.
    if !st.guard.trusted_peer(peer) {
        let h = req.headers_mut();
        for name in [
            "x-forwarded-proto",
            "x-forwarded-host",
            "x-forwarded-ssl",
            "forwarded",
            "cf-visitor",
        ] {
            h.remove(name);
        }
    }
    let ip = st.guard.client_ip(peer, req.headers());
    guard::set_header_ip(req.headers_mut(), &ip);
    let path = req.uri().path().to_string();
    // Loopback with forwarding headers is a proxied request, not a local one.
    if path == "/healthz" || (ip.is_loopback() && !guard::forwarded(req.headers())) {
        return next.run(req).await;
    }
    if let Err(wait) = st.guard.take(Bucket::Global, &ip) {
        return guard::too_many(wait, false);
    }
    // Canonical path, so no variant (slashes, case, %-escapes) skips the auth buckets.
    let canon = canonical_path(&path);
    let auth_write = req.method() == axum::http::Method::POST
        && matches!(
            canon.as_str(),
            "/api/auth/login"
                | "/api/auth/bootstrap"
                | "/api/auth/reset"
                | "/api/auth/verify"
                | "/api/auth/profile"
                | "/api/settings/password"
                | "/api/settings/username"
        );
    if auth_write {
        if let Some(wait) = st.guard.blocked(&ip) {
            return guard::too_many(wait, true);
        }
        if let Err(wait) = st.guard.take(Bucket::AuthWrite, &ip) {
            return guard::too_many(wait, false);
        }
    } else if canon == "/api/auth/state" {
        if let Err(wait) = st.guard.take(Bucket::AuthRead, &ip) {
            return guard::too_many(wait, false);
        }
    } else if req.method() == axum::http::Method::POST && canon == "/oauth/register" {
        if let Err(wait) = st.guard.take(Bucket::Register, &ip) {
            return guard::too_many(wait, false);
        }
    } else if (path.starts_with("/api/") || path.starts_with("/mcp"))
        && extract_key(req.headers()).is_some()
    {
        // An IP that kept presenting bad API keys waits out its cooldown.
        if let Some(wait) = st.guard.cooldown(&guard::ip_key(&ip)) {
            return guard::too_many(wait, true);
        }
    }
    next.run(req).await
}

/// The host the request is for: the `Host` header, else the URI authority
/// (HTTP/2 `:authority`). Empty when neither is present.
fn request_host(req: &Request) -> String {
    req.headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .map(str::to_string)
        .or_else(|| req.uri().authority().map(|a| a.as_str().to_string()))
        .unwrap_or_default()
}

/// Lowercase, percent-decoded path with repeated and trailing slashes removed;
/// used only to decide which rate-limit bucket a request falls in.
fn canonical_path(path: &str) -> String {
    let decoded = percent_decode(&path.replace('+', "%2B")).to_ascii_lowercase();
    let mut out = String::with_capacity(decoded.len());
    for seg in decoded.split('/').filter(|s| !s.is_empty()) {
        out.push('/');
        out.push_str(seg);
    }
    if out.is_empty() {
        out.push('/');
    }
    out
}

/// Access-control middleware: IP / range / CIDR / domain rules. Loopback always passes.
async fn mw_access(
    State(st): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    req: Request,
    next: Next,
) -> Response {
    let path = req.uri().path().to_string();
    if path == "/healthz" {
        return next.run(req).await;
    }
    // Picks up changes made by memora-cli (one PRAGMA when nothing changed).
    cache::refresh(&st);
    let ip = client_ip(&req, Some(peer));
    let domain = memora_gateway::url_host(&request_host(&req));
    let action = rd(&st.cache.access).evaluate(Some(&ip), domain.as_deref());
    if action == AccessAction::Block {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"error":"access denied by stack rule","ip":ip})),
        )
            .into_response();
    }
    next.run(req).await
}

/// Read the key from the `Authorization: Bearer` header, or from `X-API-Key`.
fn extract_key(h: &HeaderMap) -> Option<String> {
    if let Some(v) = h.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        if let Some(rest) = v.strip_prefix("Bearer ") {
            return Some(rest.trim().to_string());
        }
    }
    h.get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
}

/// Authentication and lock gate: API key (agents/MCP) or session cookie (browser).
async fn mw_auth(
    State(st): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    mut req: Request,
    next: Next,
) -> Response {
    let path = req.uri().path().to_string();

    // Static assets stay public so the locked login page can render.
    let is_asset = path.starts_with("/assets/")
        || matches!(
            path.as_str(),
            "/app.css"
                | "/app.js"
                | "/login.css"
                | "/favicon.ico"
                | "/favicon.svg"
                | "/manifest.webmanifest"
                | "/sw.js"
                | "/robots.txt"
                | "/icon-192.png"
                | "/icon-512.png"
                | "/icon-maskable-512.png"
                | "/apple-touch-icon.png"
                | "/offline.html"
        );

    // While locked, pages redirect to `/login` (never a loop) and API calls get 423.
    if cache::arm_window(&st).status == ArmStatus::Locked
        && !memora_gateway::lock_allows(&path)
        && !is_asset
    {
        let machine = path.starts_with("/api/")
            || path.starts_with("/mcp")
            || path.starts_with("/.well-known/")
            || (path.starts_with("/oauth/") && path != "/oauth/authorize");
        if machine {
            return (
                StatusCode::LOCKED,
                Json(json!({
                    "error": "instance LOCKED: open a setup/reset session via the CLI on the server",
                    "locked": true,
                    "hint": "run the CLI to open a setup/reset session, then finish it in the browser"
                })),
            )
                .into_response();
        }
        return redirect("/login");
    }

    // Public paths. Auth endpoints are matched exactly: an `/api/auth/` prefix
    // would let /api/auth/me and friends through unauthenticated.
    if oauth::is_public(&path)
        || path == "/healthz"
        || path == "/.well-known/mcp.json"
        || path == "/tools"
        || path == "/login"
        || path == "/logout"
        || path == "/_bus"
        || path == "/_stop"
        || path == "/"
        || path == "/index.html"
        || path.starts_with("/assets/")
        || matches!(
            path.as_str(),
            "/api/auth/state"
                | "/api/auth/login"
                | "/api/auth/logout"
                | "/api/auth/bootstrap"
                | "/api/auth/reset"
                | "/api/auth/verify"
                | "/app.css"
                | "/app.js"
                | "/login.css"
                | "/favicon.ico"
        )
    {
        return next.run(req).await;
    }

    // The realtime stream needs a session and a same-origin upgrade
    // (cross-site WebSocket hijacking sends the cookie along).
    if path == "/ws" {
        if session_of(&st, req.headers()).is_none() {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({"error": "not authenticated", "authenticated": false})),
            )
                .into_response();
        }
        if !origin_ok(req.headers()) {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({"error": "origin mismatch"})),
            )
                .into_response();
        }
        return next.run(req).await;
    }

    if let Some(sess) = session_of(&st, req.headers()) {
        tracing::debug!(user = %sess.user, path = %path, "browser session");
        // The server slides the session on every use; the browser's cookie must slide too,
        // or it drops the cookie `session_ttl` after login however active the owner is.
        let renew = cookie_renew_due(&sess.sid_hash).then(|| {
            (
                cookie_value(req.headers(), cache::SESSION_COOKIE),
                is_https(req.headers()),
            )
        });
        let mut resp = next.run(req).await;
        if let Some((Some(raw), https)) = renew {
            let replaced = resp.headers().get_all(header::SET_COOKIE).iter().any(|v| {
                v.to_str()
                    .is_ok_and(|c| c.starts_with(&format!("{}=", cache::SESSION_COOKIE)))
            });
            if !replaced && resp.status() != StatusCode::UNAUTHORIZED {
                let ttl = cache::remaining(&st, &sess);
                if let Ok(v) =
                    header::HeaderValue::from_str(&session_cookie_header(&raw, ttl, https))
                {
                    resp.headers_mut().append(header::SET_COOKIE, v);
                }
            }
        }
        return resp;
    }

    // Plain 401 for auth UI endpoints; the API-key message below is for agents.
    if path.starts_with("/api/auth/") {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "not authenticated", "authenticated": false})),
        )
            .into_response();
    }

    if path.starts_with("/api/") || path.starts_with("/mcp") {
        let Some(key) = extract_key(req.headers()) else {
            let mut resp = (
                StatusCode::UNAUTHORIZED,
                Json(json!({"error":"API key required: Authorization: Bearer <key> or X-API-Key: <key>"})),
            )
                .into_response();
            // MCP clients that speak OAuth (Claude, ChatGPT) start sign-in from here.
            if path.starts_with("/mcp") {
                resp.headers_mut().insert(
                    header::WWW_AUTHENTICATE,
                    oauth::mcp_challenge(req.headers()),
                );
            }
            return resp;
        };
        match cache::find_key(&st, &key) {
            Some(k) => {
                let id = k.id.clone();
                let caller = ApiKeyCaller {
                    id: id.clone(),
                    name: k.name.clone(),
                    perms: cache::perms_of(&k),
                    ip: String::new(),
                };
                let ip = client_ip(&req, Some(peer));
                {
                    let mut usage = cache::lock(&st.usage);
                    let new_ip = st
                        .db
                        .read(|c| memora_state::usage::is_new_ip_buffered(c, &usage, &id, &ip))
                        .unwrap_or(false);
                    if new_ip {
                        tracing::warn!(key_id = %id, ip = %ip, "API key used from a new IP address");
                    }
                    usage.record(&id, Some(ip.clone()), &path, None, memora_state::now());
                }
                if let Some(scope) = required_scope(req.method(), &path) {
                    if !caller.perms.has_scope(scope) {
                        return (
                            StatusCode::FORBIDDEN,
                            Json(json!({
                                "error": format!("API key lacks the '{scope}' scope"),
                                "required_scope": scope,
                            })),
                        )
                            .into_response();
                    }
                }
                req.extensions_mut().insert(ApiKeyCaller { ip, ..caller });
            }
            None => {
                let ip = client_ip(&req, Some(peer));
                memora_state::activity::log_activity(&st.db, "key_fail", Some(&ip), None, &path);
                if let Ok(ip) = ip.parse() {
                    if let Some(wait) = st.guard.fail(&guard::ip_key(&ip)) {
                        return guard::too_many(wait, true);
                    }
                }
                let mut resp = (
                    StatusCode::UNAUTHORIZED,
                    Json(json!({"error":"invalid API key"})),
                )
                    .into_response();
                // A revoked or rolled OAuth token: tell the client to sign in again.
                if path.starts_with("/mcp") {
                    resp.headers_mut().insert(
                        header::WWW_AUTHENTICATE,
                        oauth::mcp_challenge(req.headers()),
                    );
                }
                return resp;
            }
        }
    }

    next.run(req).await
}

/// Whether a path needs a configured vault (notes, graph, logs, MCP).
pub(crate) fn needs_vault(path: &str) -> bool {
    if path == "/mcp" || path.starts_with("/mcp/") {
        return true;
    }
    let Some(rest) = path.strip_prefix("/api/") else {
        return false;
    };
    let free = rest.starts_with("auth/")
        || rest == "settings"
        || rest.starts_with("settings/")
        || rest == "config"
        || rest == "keys"
        || rest.starts_with("keys/")
        || rest == "tools"
        || rest.starts_with("tools/")
        || rest == "relay"
        || rest.starts_with("relay/")
        || rest == "access"
        || rest.starts_with("access/")
        || rest.starts_with("ui/")
        || rest.starts_with("oauth/")
        || rest == "server/shutdown"
        || rest.starts_with("restore")
        || rest == "logs/settings";
    !free
}

/// Vault gate: `409 {"needs_vault":true}` on vault routes until a vault is chosen.
async fn mw_vault(State(st): State<AppState>, req: Request, next: Next) -> Response {
    if needs_vault(req.uri().path()) && st.vault_path().is_none() {
        return (
            StatusCode::CONFLICT,
            Json(json!({"error": "vault not configured", "needs_vault": true})),
        )
            .into_response();
    }
    next.run(req).await
}

/// `/healthz`: `{ok, server}` for anyone; details only for a session or a local caller.
async fn h_health(State(st): State<AppState>, headers: HeaderMap) -> Json<Value> {
    let local = guard::header_ip(&headers).is_some_and(|ip| ip.is_loopback());
    if !local && session_of(&st, &headers).is_none() {
        return Json(json!({"ok": true, "server": "memora"}));
    }
    let public = oauth::base_url(&headers);
    let s = cache::arm_window(&st);
    let vault = st.vault_path();
    Json(json!({
        "ok": true,
        "server": "memora",
        "version": SERVER_VERSION,
        "vault_configured": vault.is_some(),
        "vault": vault,
        "armed": s.status == ArmStatus::Armed,
        "locked": s.status == ArmStatus::Locked,
        "base_url": public,
        "base_url_configured": oauth::configured_base().is_some(),
    }))
}

async fn h_discovery(State(st): State<AppState>) -> Json<Value> {
    Json(discovery_card("/mcp", &st.mcp.disabled_tools()))
}

/// `/tools`: the app shell for a signed-in browser, the public HTML catalog otherwise. A link
/// that means the page in the app (`/tools?app`) goes by the sign-in page first.
async fn h_tools(State(st): State<AppState>, uri: axum::http::Uri, headers: HeaderMap) -> Response {
    if session_of(&st, &headers).is_some() {
        return h_index(State(st), headers).await;
    }
    if uri.query() == Some("app") {
        return redirect(&login_return(&uri));
    }
    h_tools_catalog(&st).into_response()
}

fn h_tools_catalog(st: &AppState) -> Html<String> {
    Html(format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Tool catalog</title>\
         <style>body{{font:14px/1.6 system-ui;max-width:900px;margin:40px auto;padding:0 16px;\
         background:#0f1115;color:#e6e9ef}}h1{{font-size:22px}}h2{{font-size:15px;color:#8ea1c0;\
         margin-top:28px;text-transform:uppercase;letter-spacing:.06em}}code{{background:#1b1f28;\
         padding:2px 6px;border-radius:4px;color:#7dd3fc}}em{{color:#93a4bd}}</style></head>\
         <body><h1>Memora MCP Tool Catalog</h1><p>{} tools. Endpoint: <code>/mcp</code></p>{}</body></html>",
        memora_mcp::catalog().len(),
        markdown_to_simple_html(&memora_mcp::catalog_markdown(&st.mcp.disabled_tools()))
    ))
}

/// Render catalog markdown as simple HTML (h1/h2/h3/p/em/code).
fn markdown_to_simple_html(md: &str) -> String {
    let mut out = String::new();
    for line in md.lines() {
        if let Some(r) = line.strip_prefix("### ") {
            out.push_str(&format!("<h3>{}</h3>", esc(r)));
        } else if let Some(r) = line.strip_prefix("## ") {
            out.push_str(&format!("<h2>{}</h2>", esc(r)));
        } else if let Some(r) = line.strip_prefix("# ") {
            out.push_str(&format!("<h1>{}</h1>", esc(r)));
        } else if line.starts_with('_') && line.ends_with('_') && line.len() > 2 {
            out.push_str(&format!("<em>{}</em>", esc(&line[1..line.len() - 1])));
        } else if !line.trim().is_empty() {
            out.push_str(&format!("<p>{}</p>", inline_code(&esc(line))));
        }
    }
    out
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn inline_code(s: &str) -> String {
    let mut out = String::new();
    let mut parts = s.split('`');
    if let Some(first) = parts.next() {
        out.push_str(first);
    }
    let mut on = true;
    for p in parts {
        if on {
            out.push_str(&format!("<code>{p}</code>"));
        } else {
            out.push_str(p);
        }
        on = !on;
    }
    out
}

/// The Streamable HTTP session header (`<catalog epoch>.<random>`). Ids are never
/// refused; malformed ones count as no session.
const MCP_SESSION: &str = "mcp-session-id";

/// `/mcp` - MCP streamable HTTP: accepts JSON-RPC and replies with JSON-RPC.
async fn h_mcp(
    State(st): State<AppState>,
    key: Option<axum::Extension<ApiKeyCaller>>,
    method: axum::http::Method,
    headers: HeaderMap,
    body: String,
) -> Response {
    // No standalone server stream (GET); sessions hold no state, so DELETE always succeeds.
    let session = headers
        .get(MCP_SESSION)
        .map(|v| v.to_str().unwrap_or("").to_string());
    if method == axum::http::Method::DELETE && session.is_some() {
        return StatusCode::NO_CONTENT.into_response();
    }
    if method != axum::http::Method::POST {
        return (
            StatusCode::METHOD_NOT_ALLOWED,
            [(header::ALLOW, "POST")],
            Json(json!({"error": "use POST for MCP requests"})),
        )
            .into_response();
    }
    // A browser session may reach /mcp, so it gets the same CSRF check as the API.
    if !origin_ok(&headers) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"error": "origin mismatch"})),
        )
            .into_response();
    }
    let parsed: Result<Value, _> = serde_json::from_str(&body);
    let Ok(json_body) = parsed else {
        return (
            StatusCode::BAD_REQUEST,
            Json(
                json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"parse error"}}),
            ),
        )
            .into_response();
    };

    let hdrs: Vec<(String, String)> = headers
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    let kind = detect_client("/mcp", &hdrs, Some(&json_body));
    tracing::debug!(client = ?kind, "MCP request");

    let req: RpcRequest = match serde_json::from_value(json_body) {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":format!("invalid request: {e}")}})),
            )
                .into_response();
        }
    };

    let caller = match key {
        Some(axum::Extension(k)) => {
            memora_mcp::Caller::key(k.id, k.perms, Some(k.ip)).named(k.name)
        }
        None => {
            let user = session_of(&st, &headers)
                .map(|s| s.user)
                .unwrap_or_else(|| "owner".to_string());
            let mut c = memora_mcp::Caller::full(user);
            c.ip = guard::header_ip(&headers).map(|ip| ip.to_string());
            c
        }
    }
    // Links in tool answers use the address this client reached (MEMORA_BASE_URL first).
    .in_session(session.as_deref())
    .at_base(Some(&oauth::base_url(&headers)));
    let initialize = req.method == "initialize";
    if req.id.is_none() && req.method.starts_with("notifications/") {
        return StatusCode::ACCEPTED.into_response();
    }
    let mcp = st.mcp.clone();
    let non_vault_wait = req.method == "tools/call"
        && memora_mcp::called(&req.params).is_ok_and(|(name, args)| {
            name == "check_inbox"
                || (name == "ask"
                    && args["wait_seconds"]
                        .as_u64()
                        .is_some_and(|seconds| seconds > 0))
        });
    let run = move || {
        let resp = mcp.handle_as(&req, &caller);
        (req, caller, resp)
    };
    let (req, caller, resp) = if non_vault_wait {
        blocking(run).await
    } else {
        vault_work(run).await
    };
    if initialize && resp.error.is_none() {
        let sid = st.mcp.new_session_id(&caller);
        let mut out = Json(serde_json::to_value(resp).unwrap()).into_response();
        if let Ok(v) = header::HeaderValue::from_str(&sid) {
            out.headers_mut().insert(MCP_SESSION, v);
        }
        return out;
    }
    // The key cache feeds /api/keys.
    if req.method == "tools/call"
        && memora_mcp::called(&req.params).is_ok_and(|(name, _)| name == "set_my_color")
    {
        cache::reload(&st, memora_state::Domain::Keys);
    }
    let body = serde_json::to_value(resp).unwrap();
    // When the catalog changed since this session last heard, an SSE-capable client
    // gets `notifications/tools/list_changed` before the answer, once per change.
    let sse_ok = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|a| a.contains("text/event-stream"));
    if let (Some(sid), true) = (&session, sse_ok) {
        if let Some(epoch) = st.mcp.list_changed_due(&caller, sid) {
            st.mcp.mark_seen(sid, &epoch);
            let note = json!({"jsonrpc":"2.0","method":"notifications/tools/list_changed"});
            let stream =
                format!("event: message\ndata: {note}\n\nevent: message\ndata: {body}\n\n");
            return (
                [
                    (header::CONTENT_TYPE, "text/event-stream"),
                    (header::CACHE_CONTROL, "no-cache"),
                ],
                stream,
            )
                .into_response();
        }
    }
    Json(body).into_response()
}

/// `/api/stats` - note, link and folder counts for the web UI.
async fn h_stats(
    State(st): State<AppState>,
    key: Option<axum::Extension<ApiKeyCaller>>,
) -> Json<Value> {
    let key = key.map(|k| k.0);
    let s = vault_work(move || snapshot_as(&st, key.as_ref()).stats()).await;
    Json(json!({"notes": s.notes, "links": s.links, "folders": s.folders}))
}

async fn h_graph(
    State(st): State<AppState>,
    key: Option<axum::Extension<ApiKeyCaller>>,
) -> Json<Value> {
    let key = key.map(|k| k.0);
    let g = vault_work(move || snapshot_as(&st, key.as_ref()).graph()).await;
    Json(json!({"nodes": g.nodes, "links": g.links}))
}

async fn h_tree(
    State(st): State<AppState>,
    key: Option<axum::Extension<ApiKeyCaller>>,
) -> Json<Value> {
    let key = key.map(|k| k.0);
    let t = vault_work(move || snapshot_as(&st, key.as_ref()).titled_tree()).await;
    Json(serde_json::to_value(t).unwrap())
}

/// `GET /api/folders` -> `{folders:[path...]}`: every visible folder, empty ones
/// included; dot folders are left out.
async fn h_folders(
    State(st): State<AppState>,
    key: Option<axum::Extension<ApiKeyCaller>>,
) -> Json<Value> {
    let key = key.map(|k| k.0);
    let folders = vault_work(move || snapshot_as(&st, key.as_ref()).folders()).await;
    Json(json!({ "folders": folders }))
}

/// `GET /api/search?q=&limit=&folder=`: notes ranked by `MemoryStore::search_page`
/// (`limit` 1-100, default 20; `folder` keeps notes inside that folder), under the
/// caller's privacy view. `docs=1`: also sections of the documentation.
async fn h_search(State(st): State<AppState>, req: Request) -> Json<Value> {
    let key = req.extensions().get::<ApiKeyCaller>().cloned();
    // Owned, so the request (not `Sync`) is not held across the await below.
    let qs = req.uri().query().unwrap_or("").to_string();
    let arg = |name: &str| {
        qs.split('&').find_map(|kv| {
            kv.strip_prefix(name)
                .and_then(|v| v.strip_prefix('='))
                .map(percent_decode)
        })
    };
    let q = arg("q").unwrap_or_default();
    let limit = arg("limit")
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or(20)
        .clamp(1, 100);
    let folder = arg("folder").filter(|f| !f.trim().is_empty());
    let (q2, f2) = (q.clone(), folder.clone());
    let docs = arg("docs").as_deref() == Some("1");
    let (page, docs) = vault_work(move || {
        let page = snapshot_as(&st, key.as_ref()).search_page(&q2, limit, f2.as_deref());
        (page, docs.then(|| assistant::docs::found(&st, &q2, 5)))
    })
    .await;
    Json(json!({
        "q": q,
        "count": page.hits.len(),
        "total": page.total,
        "limit": limit,
        "folder": folder,
        "hits": page.hits,
        "corrected": page.corrected,
        "docs": docs,
    }))
}

/// `/api/access` - inspect the access stack.
async fn h_access_get(State(st): State<AppState>) -> Json<Value> {
    let stack = rd(&st.cache.access);
    Json(json!({
        "default_allow": stack.default_allow,
        "rules": stack.rules,
        "count": stack.rules.len()
    }))
}

async fn h_access_test(State(st): State<AppState>, body: String) -> Json<Value> {
    let v: Value = serde_json::from_str(&body).unwrap_or(json!({}));
    let ip = v.get("ip").and_then(|x| x.as_str());
    let domain = v.get("domain").and_then(|x| x.as_str());
    let stack = rd(&st.cache.access);
    let action = stack.evaluate(ip, domain);
    let lockout = ip.map(|i| stack.would_lock_out(i)).unwrap_or(false);
    Json(json!({"action": action, "would_lock_out_caller": lockout}))
}

/// `/api/keys` - list API keys with their tracked activity.
async fn h_keys(State(st): State<AppState>) -> Json<Value> {
    /// Recent events per key shown as `used_tools`.
    const RECENT: usize = 200;
    let keys = rd(&st.cache.keys).clone();
    let stored = st.db.read(|c| {
        let usage = memora_state::usage::all_usage(c)?;
        let mut events = std::collections::BTreeMap::new();
        for k in &keys {
            events.insert(
                k.id.clone(),
                memora_state::usage::events_for_key(c, &k.id, RECENT)?,
            );
        }
        Ok((usage, events))
    });
    let (usage, mut events) = stored.unwrap_or_else(|e| {
        tracing::error!("could not read key usage: {e}");
        Default::default()
    });
    let sealed = st
        .db
        .read(memora_state::keys::sealed_ids)
        .unwrap_or_default();
    let ask_first = st
        .db
        .read(|c| Ok(memora_state::settings::ask_first(c)))
        .unwrap_or_default();
    let pending = cache::lock(&st.usage);
    let out: Vec<Value> = keys
        .iter()
        .map(|k| {
            let db_use = usage.get(&k.id);
            let buf_use = pending.pending_usage.get(&k.id);
            let uses = db_use.map_or(0, |u| u.use_count) + buf_use.map_or(0, |u| u.use_count);
            let last_ip = buf_use
                .and_then(|u| u.last_ip.clone())
                .or_else(|| db_use.and_then(|u| u.last_ip.clone()));
            // Unix seconds, 0 = never.
            let last_used = db_use
                .map_or(0, |u| u.last_used)
                .max(buf_use.map_or(0, |u| u.last_used));
            // Oldest first.
            let mut used: Vec<String> = events
                .remove(&k.id)
                .unwrap_or_default()
                .into_iter()
                .rev()
                .map(|e| e.tool)
                .collect();
            used.extend(
                pending
                    .pending_events
                    .iter()
                    .filter(|e| e.key_id == k.id)
                    .map(|e| e.tool.clone()),
            );
            json!({
                "id": k.id, "name": k.name, "enabled": k.enabled,
                "scopes": cache::scope_names(&k.scopes),
                "ask_first": ask_first.contains(&k.id),
                "tools": cache::grant_from_db(&k.tools).to_value(),
                "prefix": k.prefix, "created": k.created_at, "color": k.color,
                "revealable": sealed.contains(&k.id),
                "uses": uses, "last_ip": last_ip,
                "last_used": (last_used > 0).then_some(last_used),
                "used_tools": used,
            })
        })
        .collect();
    Json(json!({"count": out.len(), "keys": out}))
}

/// `GET /api/aliases`: one record per API key that opened an MCP connection, named
/// by the key's current name (else its name at connect time, then its id).
async fn h_aliases(State(st): State<AppState>) -> Json<Value> {
    let keys = cache::rd(&st.cache.keys).clone();
    let list: Vec<Value> = st
        .mcp
        .aliases()
        .into_iter()
        .map(|r| {
            let name = api::key_name(&keys, &r.key_id).or_else(|| r.key_name.clone());
            let actor = name.clone().unwrap_or_else(|| r.key_id.clone());
            let mut v = serde_json::to_value(&r).unwrap_or_else(|_| json!({}));
            v["key_name"] = json!(name);
            v["actor"] = json!(actor);
            v["actor_kind"] = json!("agent");
            v
        })
        .collect();
    Json(json!({"aliases": list}))
}

/// `/login`: the login page, or a minimal status page when assets are missing.
/// While locked it never redirects to `/` (that would loop).
async fn h_login_page(
    State(st): State<AppState>,
    uri: axum::http::Uri,
    headers: HeaderMap,
) -> Response {
    let s = cache::arm_window(&st);
    let locked = s.status == ArmStatus::Locked;
    let signed_in = session_of(&st, &headers).is_some();
    // An OAuth consent card shows even when signed in.
    let oauth = query_value(&uri, "oauth").is_some();
    if signed_in && !locked && !oauth {
        return redirect("/");
    }
    if let Some(body) = read_asset(&st, "login.html") {
        return html_page(body);
    }
    let status = if locked {
        "sign-in paused - run `memora-cli unlock` on the server"
    } else if s.status == ArmStatus::Armed {
        "setup session open - please complete the form"
    } else {
        "closed - run `memora-cli setup` on the server"
    };
    Html(format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Memora</title>\
         <style>body{{font:14px/1.6 system-ui;display:grid;place-items:center;height:100vh;margin:0;\
         background:#0c0d0f;color:#e6e9ef}}div{{text-align:center}}</style></head>\
         <body><div><h1 style=\"font-size:20px;font-weight:600\">Memora</h1>\
         <p style=\"color:#93a4bd\">Status: {status}</p></div></body></html>"
    ))
    .into_response()
}

/// MIME type for a UI asset filename, or `None` when the extension is unknown.
fn asset_type(name: &str) -> Option<&'static str> {
    match name.rsplit('.').next()? {
        "html" => Some("text/html; charset=utf-8"),
        "css" => Some("text/css; charset=utf-8"),
        "js" => Some("application/javascript; charset=utf-8"),
        "json" => Some("application/json; charset=utf-8"),
        "webmanifest" => Some("application/manifest+json; charset=utf-8"),
        "txt" => Some("text/plain; charset=utf-8"),
        "svg" => Some("image/svg+xml"),
        "ico" => Some("image/x-icon"),
        "png" => Some("image/png"),
        "woff2" => Some("font/woff2"),
        _ => None,
    }
}

/// Whether an asset name may be served; no other file in the asset directory is reachable.
fn asset_allowed(name: &str) -> bool {
    matches!(
        name,
        "index.html"
            | "app.css"
            | "app.js"
            | "login.html"
            | "login.css"
            | "offline.html"
            | "favicon.ico"
            | "favicon.svg"
            | "manifest.webmanifest"
            | "sw.js"
            | "robots.txt"
            | "icon-192.png"
            | "icon-512.png"
            | "icon-maskable-512.png"
            | "apple-touch-icon.png"
            | "shortcut-brain.png"
            | "shortcut-nodes.png"
            | "shortcut-activity.png"
            | "font-instrument-serif.woff2"
            | "font-instrument-serif-ext.woff2"
            | "font-literata.woff2"
            | "font-atkinson-400.woff2"
            | "font-atkinson-700.woff2"
            | "font-nunito.woff2"
            | "font-plex-400.woff2"
            | "font-plex-600.woff2"
            | "font-opendyslexic-400.woff2"
            | "font-opendyslexic-700.woff2"
    )
}

/// Read a whitelisted asset as raw bytes.
fn read_asset(st: &AppState, name: &str) -> Option<Vec<u8>> {
    if !asset_allowed(name) {
        return None;
    }
    let body = std::fs::read(std::path::Path::new(&st.assets).join(name)).ok()?;
    if !name.ends_with(".html") {
        return Some(body);
    }
    // Pages carry the server's default interface language for devices that picked none.
    let lang = api::server_language(st);
    Some(
        String::from_utf8_lossy(&body)
            .replacen(
                r#"<meta name="memora-lang" content="">"#,
                &format!(r#"<meta name="memora-lang" content="{lang}">"#),
                1,
            )
            .into_bytes(),
    )
}

/// `POST /logout`: revoke the session and return to the login page. POST plus the
/// origin check, so no link or cross-site form can sign the owner out.
async fn h_logout(State(st): State<AppState>, headers: HeaderMap) -> Response {
    if !origin_ok(&headers) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"error": "origin mismatch"})),
        )
            .into_response();
    }
    if let Some(sid) = cookie_value(&headers, cache::SESSION_COOKIE) {
        let hash = cache::sid_hash(&sid);
        if let Err(e) = st.db.write(|tx| memora_state::session::revoke(tx, &hash)) {
            tracing::error!("could not end the session: {e}");
        }
    }
    logout_response()
}

/// 302 redirect helper.
fn redirect(to: &str) -> Response {
    (
        StatusCode::FOUND,
        [(header::LOCATION, to.to_string())],
        String::new(),
    )
        .into_response()
}

/// `/`: the vault UI for a signed-in browser, otherwise a redirect to `/login`.
async fn h_index(State(st): State<AppState>, headers: HeaderMap) -> Response {
    if session_of(&st, &headers).is_none() {
        return redirect("/login");
    }
    match read_asset(&st, "index.html") {
        // The shell must never be cached (html_page sets no-store).
        Some(body) => html_page(body),
        None => (
            StatusCode::SERVICE_UNAVAILABLE,
            Html(
                "<!doctype html><meta charset=utf-8><body style=\"font:15px system-ui;padding:32px;\
                 background:#0b0e14;color:#e6e9ef\"><h1>UI assets not installed</h1>\
                 <p>Place <code>index.html</code>, <code>app.css</code>, <code>app.js</code> in the \
                 asset directory (env <code>MEMORA_ASSETS</code>).</p></body>",
            ),
        )
            .into_response(),
    }
}

/// Whether a request path (raw or percent-decoded) holds NUL or another control
/// character; such deep links are refused with 400.
fn has_control_chars(path: &str) -> bool {
    path.chars().any(char::is_control)
        || percent_decode(&path.replace('+', "%2B"))
            .chars()
            .any(char::is_control)
}

/// Client-side routes of the web app: the app shell behind the session gate. The path
/// is never used to read a file.
async fn h_app_route(
    State(st): State<AppState>,
    uri: axum::http::Uri,
    headers: HeaderMap,
) -> Response {
    if has_control_chars(uri.path()) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "invalid path"})),
        )
            .into_response();
    }
    if session_of(&st, &headers).is_none() {
        return redirect(&login_return(&uri));
    }
    h_index(State(st), headers).await
}

/// `/login?r=<percent-encoded path and query>`, or plain `/login` when the path is
/// not a clean local one.
fn login_return(uri: &axum::http::Uri) -> String {
    let path = uri.path();
    let ok = path.starts_with('/')
        && !path.starts_with("//")
        && !path.contains('\\')
        && path.len() <= 1024
        && path != "/"
        && path != "/login"
        && path != "/logout";
    if !ok {
        return "/login".to_string();
    }
    let full = match uri.query() {
        Some(q) if q.len() <= 1024 => format!("{path}?{q}"),
        _ => path.to_string(),
    };
    let mut enc = String::with_capacity(full.len() * 3);
    for b in full.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/') {
            enc.push(b as char);
        } else {
            enc.push_str(&format!("%{b:02X}"));
        }
    }
    format!("/login?r={enc}")
}

/// Serve an HTML page with a per-response CSP nonce on every `<script>` it ships.
fn html_page(body: Vec<u8>) -> Response {
    let nonce = csp_nonce();
    let html = String::from_utf8_lossy(&body)
        .replace("<script>", &format!("<script nonce=\"{nonce}\">"))
        .replace("<script src=", &format!("<script nonce=\"{nonce}\" src="));
    let mut res = (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache, no-store, must-revalidate"),
        ],
        html,
    )
        .into_response();
    if let Ok(v) = header::HeaderValue::from_str(&page_csp(&nonce)) {
        res.headers_mut().insert(header::CONTENT_SECURITY_POLICY, v);
    }
    res
}

/// 128-bit random nonce (hex) for one HTML response.
fn csp_nonce() -> String {
    let k = memora_gateway::generate_key();
    k.rsplit('_').next().unwrap_or(&k).to_string()
}

/// sha256 of the offline page's inline `onclick="location.reload()"`.
const OFFLINE_RELOAD_HASH: &str = "sha256-9gOBGqEQINNDuds+tkXbNzih6klbz+KeCyxEj4KRLeM=";

/// CSP for HTML pages; styles stay `'unsafe-inline'` because the UI sets `style=`.
fn page_csp(nonce: &str) -> String {
    format!(
        "default-src 'self'; script-src 'self' 'nonce-{nonce}' 'unsafe-hashes' '{OFFLINE_RELOAD_HASH}'; style-src 'self' 'unsafe-inline'; \
         img-src 'self' data: blob: https:; font-src 'self' data:; connect-src 'self'; \
         manifest-src 'self'; worker-src 'self'; object-src 'none'; base-uri 'none'; \
         form-action 'self'; frame-ancestors 'none'"
    )
}

/// Where Mnemo's HTML answers are shown: a blank page that writes the HTML the chat
/// posts to it. The chat loads it in a sandboxed iframe (scripts, no same origin), so
/// the page runs with an opaque origin: no cookies, no API, nothing of the app.
const PREVIEW_FRAME: &str = "/preview-frame";

/// The preview page's own policy: inline and https scripts and styles, pictures and
/// fonts, nothing that calls a server, framed only by the app itself.
const PREVIEW_CSP: &str = "default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval' https:; \
     style-src 'unsafe-inline' https:; img-src data: blob: https:; font-src data: https:; \
     media-src data: blob: https:; connect-src 'none'; form-action 'none'; base-uri 'none'; \
     frame-ancestors 'self'";

/// The preview page: waits for the HTML from the chat that framed it, then writes it.
const PREVIEW_HTML: &str = r#"<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Preview</title><style>html,body{margin:0;background:#fff;color:#111;font:14px/1.5 system-ui,sans-serif}</style></head><body><script>(function(){var done=false;addEventListener("message",function(e){if(done||e.source!==parent||!e.data||typeof e.data.mnHtml!=="string")return;done=true;document.open();document.write(e.data.mnHtml);document.close();});if(parent!==window)parent.postMessage({mnFrameReady:1},"*");})();</script></body></html>"#;

async fn h_preview_frame() -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=3600"),
            (header::CONTENT_SECURITY_POLICY, PREVIEW_CSP),
        ],
        PREVIEW_HTML,
    )
        .into_response()
}

/// CSP for the service worker script (it fetches pages and assets).
const SW_CSP: &str =
    "default-src 'none'; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'";

/// CSP for every other response.
const DEFAULT_CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; img-src 'self' data:; \
     base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

async fn h_asset(
    State(st): State<AppState>,
    axum::extract::Path(name): axum::extract::Path<String>,
) -> Response {
    let Some(ct) = asset_type(&name) else {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    };
    match read_asset(&st, &name) {
        Some(body) if name.ends_with(".html") => html_page(body),
        // Reading fonts never change under a name, so browsers keep them.
        Some(body) if name.ends_with(".woff2") => (
            [
                (header::CONTENT_TYPE, ct),
                (header::CACHE_CONTROL, "public, max-age=2592000"),
            ],
            body,
        )
            .into_response(),
        Some(body) => ([(header::CONTENT_TYPE, ct)], body).into_response(),
        None => (StatusCode::NOT_FOUND, "not found").into_response(),
    }
}

/// Read a single cookie from the `Cookie` header.
pub fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        let p = part.trim();
        if let Some(v) = p.strip_prefix(&format!("{name}=")) {
            let v = v.trim_matches('"');
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

/// Redirect to the login page and clear the session cookie. Callers revoke the
/// server-side session themselves.
pub(crate) fn logout_response() -> Response {
    (
        StatusCode::FOUND,
        [
            (header::LOCATION, "/login".to_string()),
            (header::SET_COOKIE, clear_cookie_header()),
        ],
        String::new(),
    )
        .into_response()
}

/// How often an active browser's session cookie gets a fresh `Max-Age`.
const COOKIE_RENEW_SECS: i64 = 300;

/// Whether the cookie of this session (by id hash) is due a fresh `Max-Age`: at most once
/// every [`COOKIE_RENEW_SECS`] per session, remembered in memory (a restart renews once).
fn cookie_renew_due(sid_hash: &str) -> bool {
    static RENEWED: std::sync::OnceLock<Mutex<std::collections::HashMap<String, i64>>> =
        std::sync::OnceLock::new();
    let now = memora_state::now();
    let mut m = RENEWED
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if m.get(sid_hash).is_some_and(|t| now - t < COOKIE_RENEW_SECS) {
        return false;
    }
    if m.len() > 4096 {
        m.retain(|_, t| now - *t < 86_400);
    }
    m.insert(sid_hash.to_string(), now);
    true
}

/// `Set-Cookie` header for a new session (HttpOnly, SameSite=Lax, `Secure` over HTTPS).
pub(crate) fn session_cookie_header(sid: &str, ttl: i64, https: bool) -> String {
    let secure = if https { "; Secure" } else { "" };
    format!(
        "{}={sid}; Path=/; HttpOnly; SameSite=Lax; Max-Age={ttl}{secure}",
        cache::SESSION_COOKIE
    )
}

/// `Set-Cookie` header that clears the session (logout).
pub(crate) fn clear_cookie_header() -> String {
    format!(
        "{}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0",
        cache::SESSION_COOKIE
    )
}

/// Whether a proxy says the request arrived over HTTPS; the first of
/// `X-Forwarded-Proto`, `Forwarded`, `CF-Visitor`, `X-Forwarded-Ssl` present decides.
pub(crate) fn is_https(headers: &HeaderMap) -> bool {
    let h = |k: &str| {
        headers
            .get(k)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase()
    };
    let xfp = h("x-forwarded-proto");
    if let Some(first) = xfp
        .split(',')
        .next()
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        return first == "https";
    }
    let fwd = h("forwarded");
    if let Some(p) = fwd.split(',').next().and_then(|hop| {
        hop.split(';')
            .find_map(|kv| kv.trim().strip_prefix("proto="))
    }) {
        return p.trim_matches('"') == "https";
    }
    let visitor = h("cf-visitor");
    if !visitor.is_empty() {
        return visitor.replace(' ', "").contains("\"scheme\":\"https\"");
    }
    h("x-forwarded-ssl") == "on"
}

/// Whether `url` (an `Origin` or `Referer` value) names the same host:port as
/// the request's `Host`. `null`, opaque and malformed origins never match.
fn same_host(url: &str, host: &str) -> bool {
    let s = url.trim();
    let Some((scheme, rest)) = s.split_once("://") else {
        return false;
    };
    if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    // Userinfo (`https://host@evil`) is never part of a real Origin.
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    authority.eq_ignore_ascii_case(host.trim())
}

/// `Sec-Fetch-Site: cross-site` is sent by every current browser and cannot be
/// set by page script.
fn cross_site_fetch(headers: &HeaderMap) -> bool {
    headers
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("cross-site"))
}

/// Same-origin test on `Origin` (or, without it, `Referer`) against `Host`.
/// `None` when the request carries neither header.
fn origin_matches(headers: &HeaderMap) -> Option<bool> {
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let pick = |name| {
        headers
            .get(name)
            .and_then(|v: &header::HeaderValue| v.to_str().ok())
    };
    let given = pick(header::ORIGIN).or_else(|| pick(header::REFERER))?;
    // `X-Forwarded-Host` only survives mw_guard when a trusted proxy sent it
    // (a proxy that rewrites `Host` to the upstream address).
    let fwd = headers
        .get("x-forwarded-host")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .unwrap_or("");
    Some(
        (!host.is_empty() && same_host(given, host))
            || (!fwd.trim().is_empty() && same_host(given, fwd)),
    )
}

/// CSRF guard for cookie-authenticated writes: when a session cookie is present,
/// `Origin`/`Referer` must be same-origin with `Host` (a missing pair fails).
/// Without a cookie the check passes, because a browser cannot forge an
/// API-key request on its own.
pub(crate) fn origin_ok(headers: &HeaderMap) -> bool {
    if cookie_value(headers, cache::SESSION_COOKIE).is_none() {
        return true;
    }
    if cross_site_fetch(headers) {
        return false;
    }
    origin_matches(headers) == Some(true)
}

/// CSRF guard for the public auth forms (login, code check, setup, reset),
/// which run before any cookie exists (login CSRF). A browser always sends
/// `Origin` on these POSTs, so a foreign or `null` Origin is refused; a
/// request with neither header (curl, the CLI) passes, since it cannot carry
/// a victim's browser state.
pub(crate) fn origin_ok_public(headers: &HeaderMap) -> bool {
    if cross_site_fetch(headers) {
        return false;
    }
    origin_matches(headers) != Some(false) && origin_ok(headers)
}

/// Read `key` from the query string (`?key=X`), URL-decoded.
pub(crate) fn query_value(uri: &axum::http::Uri, key: &str) -> Option<String> {
    let q = uri.query()?;
    for pair in q.split('&') {
        let (k, v) = match pair.split_once('=') {
            Some((k, v)) => (k, v),
            None => (pair, ""),
        };
        if k == key {
            return Some(percent_decode(v));
        }
    }
    None
}

/// Decode percent escapes (`%20`) and `+` into spaces.
pub(crate) fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            // Two hex digits exactly (`from_str_radix` alone would also take `%+5`).
            b'%' if i + 2 < b.len()
                && b[i + 1].is_ascii_hexdigit()
                && b[i + 2].is_ascii_hexdigit() =>
            {
                let hex = std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("0");
                out.push(u8::from_str_radix(hex, 16).unwrap_or(b'%'));
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

/// A response the compression layer may compress.
#[derive(Clone, Copy)]
struct Compressible;

/// Mark GET answers under `/api/` (not `/api/auth/`) as compressible; nothing else is
/// compressed, so no secret sits next to request-controlled text (BREACH).
async fn mw_compressible(req: Request, next: Next) -> Response {
    let p = req.uri().path();
    let ok = req.method() == axum::http::Method::GET
        && p.starts_with("/api/")
        && !p.starts_with("/api/auth/");
    let mut res = next.run(req).await;
    if ok {
        res.extensions_mut().insert(Compressible);
    }
    res
}

/// Middleware: forbid search-engine indexing on every response.
async fn mw_noindex(req: Request, next: Next) -> Response {
    let mut res = next.run(req).await;
    res.headers_mut().insert(
        header::HeaderName::from_static("x-robots-tag"),
        header::HeaderValue::from_static("noindex, nofollow, noarchive, nosnippet, noimageindex"),
    );
    res
}

/// Middleware: security headers on every response (outermost layer, so errors from
/// the other layers carry them too).
async fn mw_security_headers(
    State(st): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    req: Request,
    next: Next,
) -> Response {
    // This server speaks plain HTTP: only a trusted proxy can vouch for HTTPS.
    let https = st.guard.trusted_peer(peer) && is_https(req.headers());
    let path = req.uri().path().to_string();
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    if !h.contains_key(header::CONTENT_SECURITY_POLICY) {
        h.insert(
            header::CONTENT_SECURITY_POLICY,
            header::HeaderValue::from_static(DEFAULT_CSP),
        );
    }
    h.insert(
        header::HeaderName::from_static("permissions-policy"),
        header::HeaderValue::from_static(
            "camera=(), microphone=(), geolocation=(), payment=(), usb=(), interest-cohort=()",
        ),
    );
    h.insert(
        header::HeaderName::from_static("cross-origin-opener-policy"),
        header::HeaderValue::from_static("same-origin"),
    );
    h.insert(
        header::HeaderName::from_static("cross-origin-resource-policy"),
        header::HeaderValue::from_static("same-origin"),
    );
    if https {
        h.insert(
            header::STRICT_TRANSPORT_SECURITY,
            header::HeaderValue::from_static("max-age=31536000"),
        );
    }
    // Auth, settings and every other JSON answer are private and per-user.
    if (path.starts_with("/api/")
        || path == "/healthz"
        || path == "/login"
        || path == "/logout"
        || path == "/mcp")
        && !h.contains_key(header::CACHE_CONTROL)
    {
        h.insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("no-store"),
        );
    }
    h.insert(
        header::HeaderName::from_static("x-content-type-options"),
        header::HeaderValue::from_static("nosniff"),
    );
    // The preview page is framed by the app (its CSP allows only that); nothing else is.
    if path != PREVIEW_FRAME {
        h.insert(
            header::HeaderName::from_static("x-frame-options"),
            header::HeaderValue::from_static("DENY"),
        );
    }
    h.insert(
        header::HeaderName::from_static("referrer-policy"),
        header::HeaderValue::from_static("no-referrer"),
    );
    res
}

/// Fallback: browser page navigations get the app (its "not found" view), anything
/// else a JSON 404.
async fn h_notfound(
    State(st): State<AppState>,
    method: axum::http::Method,
    uri: axum::http::Uri,
    headers: HeaderMap,
) -> Response {
    let path = uri.path();
    let page = method == axum::http::Method::GET
        && headers
            .get(header::ACCEPT)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|a| a.contains("text/html"))
        && !path.starts_with("/api/")
        && !path.starts_with("/mcp")
        && !path.starts_with("/oauth")
        && !path.starts_with("/.well-known")
        && !path.rsplit('/').next().unwrap_or("").contains('.');
    if page {
        return h_app_route(State(st), uri, headers).await;
    }
    (StatusCode::NOT_FOUND, Json(json!({"error":"not found"}))).into_response()
}

pub fn build_router(st: AppState) -> Router {
    Router::new()
        .route("/healthz", get(h_health))
        .route("/.well-known/mcp.json", get(h_discovery))
        .route("/tools", get(h_tools))
        .route("/mcp", any(h_mcp))
        // Web UI: static login page plus the vault UI
        .route("/login", get(h_login_page))
        .route("/logout", post(h_logout))
        .route("/", get(h_index))
        .route("/index.html", get(h_index))
        // Client-side routes (History API): the app shell, nothing else.
        .route("/brain", get(h_app_route))
        .route("/nodes", get(h_app_route))
        // A folder of the Notes page: /nodes/<Folder>/<Sub> (the web app checks the path).
        .route("/nodes/{*folder_path}", get(h_app_route))
        .route("/pinned", get(h_app_route))
        .route("/graph", get(h_app_route))
        .route("/canvas", get(h_app_route))
        .route("/boards", get(h_app_route))
        .route("/tags", get(h_app_route))
        .route("/activity", get(h_app_route))
        .route("/agents", get(h_app_route))
        .route("/agents/{*rest}", get(h_app_route))
        .route("/webhooks", get(h_app_route))
        .route("/webhooks/{*rest}", get(h_app_route))
        .route("/access", get(h_app_route))
        .route("/settings", get(h_app_route))
        .route("/settings/{section}", get(h_app_route))
        .route("/overview", get(h_app_route))
        .route("/welcome", get(h_app_route))
        .route("/docs", get(h_app_route))
        .route("/docs/{*section}", get(h_app_route))
        .route("/trash", get(h_app_route))
        .route("/mnemo", get(h_app_route))
        .route("/mnemo/{chat}", get(h_app_route))
        .route("/mnemo/schedules/{id}", get(h_app_route))
        // Older page names the web app still understands.
        .route("/home", get(h_app_route))
        .route("/vault", get(h_app_route))
        .route("/logs", get(h_app_route))
        .route("/keys", get(h_app_route))
        .route("/node/", get(h_app_route))
        .route("/node/{*vault_path}", get(h_app_route))
        .route("/assets/{name}", get(h_asset))
        .route("/i18n/{name}", get(h_i18n))
        .route("/app.css", get(h_asset_root))
        .route("/app.js", get(h_asset_root))
        .route("/login.css", get(h_asset_root))
        .route("/favicon.ico", get(h_favicon))
        .route("/favicon.svg", get(h_asset_root))
        // PWA files: manifest, service worker, icons, offline page, robots.txt
        .route("/manifest.webmanifest", get(h_asset_root))
        .route("/sw.js", get(h_asset_root))
        .route("/robots.txt", get(h_asset_root))
        .route("/icon-192.png", get(h_asset_root))
        .route("/icon-512.png", get(h_asset_root))
        .route("/icon-maskable-512.png", get(h_asset_root))
        .route("/apple-touch-icon.png", get(h_asset_root))
        .route("/offline.html", get(h_asset_root))
        .route(PREVIEW_FRAME, get(h_preview_frame))
        // Realtime: one WebSocket channel plus the event intake bus, both on this port
        .route("/ws", get(h_ws))
        .route("/_bus", post(h_bus))
        .route("/api/stats", get(h_stats))
        .route("/api/graph", get(h_graph))
        .route("/api/tree", get(h_tree))
        .route("/api/folders", get(h_folders))
        .route("/api/search", get(h_search))
        .route("/api/access", get(h_access_get))
        .route("/api/access/test", post(h_access_test))
        .route("/api/keys", get(h_keys))
        .route("/api/aliases", get(h_aliases))
        .merge(api::api_router())
        .merge(privacy::router())
        .merge(pins::router())
        .merge(backups::router())
        .merge(restore::router())
        .merge(autobackup::router())
        .merge(outside::router())
        .merge(relay::router())
        .merge(review::router())
        .merge(certificates::router())
        .merge(webhooks::router())
        .merge(images::router())
        .merge(storage::router())
        .merge(assistant::router())
        .merge(shutdown::router())
        .merge(oauth::router())
        .fallback(h_notfound)
        .layer(middleware::from_fn_with_state(
            st.clone(),
            outside::mw_track,
        ))
        .layer(middleware::from_fn_with_state(st.clone(), mw_vault))
        .layer(middleware::from_fn_with_state(st.clone(), mw_auth))
        .layer(middleware::from_fn_with_state(st.clone(), mw_access))
        .layer(middleware::from_fn_with_state(st.clone(), mw_guard))
        .layer(tower_http::timeout::TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            std::time::Duration::from_secs(30),
        ))
        .layer(middleware::from_fn(mw_compressible))
        .layer(
            tower_http::compression::CompressionLayer::new().compress_when(
                tower_http::compression::predicate::DefaultPredicate::new().and(
                    |_: StatusCode,
                     _: axum::http::Version,
                     _: &HeaderMap,
                     ext: &axum::http::Extensions| {
                        ext.get::<Compressible>().is_some()
                    },
                ),
            ),
        )
        .layer(tower::limit::GlobalConcurrencyLimitLayer::new(1024))
        // Outermost, so every response gets these headers.
        .layer(middleware::from_fn(mw_noindex))
        .layer(middleware::from_fn_with_state(
            st.clone(),
            mw_security_headers,
        ))
        .with_state(st)
}

/// Whether `name` is an interface language file the web build writes (`id.js`, `zh-TW.js`).
fn i18n_name_ok(name: &str) -> bool {
    name.strip_suffix(".js").is_some_and(|code| {
        (2..=8).contains(&code.len())
            && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            && !code.starts_with('-')
    })
}

/// `/i18n/{code}.js`: one interface language (loaded by index.html before app.js).
async fn h_i18n(
    State(st): State<AppState>,
    axum::extract::Path(name): axum::extract::Path<String>,
    headers: HeaderMap,
) -> Response {
    if !i18n_name_ok(&name) {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    }
    assets::serve(
        &std::path::Path::new(&st.assets).join("i18n").join(&name),
        "application/javascript; charset=utf-8",
        "no-cache",
        &headers,
    )
}

/// Serve root-level assets (`/app.css`, `/app.js`, `/login.css`, ...).
async fn h_asset_root(State(st): State<AppState>, req: Request) -> Response {
    let name = req.uri().path().trim_start_matches('/').to_string();
    let Some(ct) = asset_type(&name) else {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    };
    if name.ends_with(".html") {
        return match read_asset(&st, &name) {
            Some(body) => html_page(body),
            None => (StatusCode::NOT_FOUND, "not found").into_response(),
        };
    }
    if !asset_allowed(&name) {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    }
    // Code is revalidated on every load so a redeploy is never masked by a cached bundle.
    let cacheable = name.ends_with(".png")
        || name.ends_with(".svg")
        || name.ends_with(".ico")
        || name == "manifest.webmanifest";
    let cc = if cacheable {
        "public, max-age=300"
    } else {
        "no-cache"
    };
    let mut res = assets::serve(
        &std::path::Path::new(&st.assets).join(&name),
        ct,
        cc,
        req.headers(),
    );
    if name == "sw.js" {
        res.headers_mut().insert(
            header::CONTENT_SECURITY_POLICY,
            header::HeaderValue::from_static(SW_CSP),
        );
    }
    res
}

async fn h_favicon() -> Response {
    (StatusCode::NO_CONTENT, "").into_response()
}

/// Most concurrent WebSocket clients (upgraded sockets escape the global concurrency limit).
const WS_MAX_CLIENTS: usize = 512;
/// Largest inbound WebSocket message; clients never need to send anything substantial.
const WS_MAX_MESSAGE: usize = 16 * 1024;
/// A send that cannot complete in this time means the client stopped reading.
const WS_SEND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
/// Ping interval; also the cadence of the idle check.
const WS_PING_EVERY: std::time::Duration = std::time::Duration::from_secs(30);
/// Close a client silent this long (not even a pong), so half-open sockets do not linger.
const WS_IDLE: std::time::Duration = std::time::Duration::from_secs(75);
/// Largest `/_bus` body.
const BUS_MAX_BODY: usize = 64 * 1024;

/// `GET /ws`: one realtime channel per browser.
async fn h_ws(ws: WebSocketUpgrade) -> Response {
    if memora_core::events::hub().clients() >= WS_MAX_CLIENTS {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": "too many realtime clients"})),
        )
            .into_response();
    }
    ws.max_message_size(WS_MAX_MESSAGE)
        .max_frame_size(WS_MAX_MESSAGE)
        .on_upgrade(ws_session)
}

/// Send one message, giving up after `WS_SEND_TIMEOUT` (slow / stuck reader).
async fn ws_send(socket: &mut WebSocket, msg: Message) -> bool {
    matches!(
        tokio::time::timeout(WS_SEND_TIMEOUT, socket.send(msg)).await,
        Ok(Ok(()))
    )
}

/// Mark a serialized event (always a JSON object) as a replay.
fn ws_mark_replay(ev: &str) -> String {
    match ev.strip_suffix('}') {
        Some(head) if head.len() > 1 => format!("{head},\"replay\":true}}"),
        _ => ev.to_string(),
    }
}

async fn ws_session(mut socket: WebSocket) {
    let hub = memora_core::events::hub();
    let mut rx = hub.subscribe();
    ws_pump(&mut socket, &mut rx).await;
    // Unsubscribe before announcing the new count, so it excludes this client.
    drop(rx);
    let _ = ws_send(&mut socket, Message::Close(None)).await;
    drop(socket);
    hub.publish(json!({"type": "presence", "clients": hub.clients()}));
}

async fn ws_pump(socket: &mut WebSocket, rx: &mut broadcast::Receiver<Arc<str>>) {
    let hub = memora_core::events::hub();
    let hello = json!({"type": "hello", "clients": hub.clients()});
    if !ws_send(socket, Message::Text(hello.to_string().into())).await {
        return;
    }
    for ev in hub.replay() {
        if !ws_send(socket, Message::Text(ws_mark_replay(&ev).into())).await {
            return;
        }
    }

    let mut ping =
        tokio::time::interval_at(tokio::time::Instant::now() + WS_PING_EVERY, WS_PING_EVERY);
    ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut last_heard = tokio::time::Instant::now();
    loop {
        tokio::select! {
            ev = rx.recv() => match ev {
                Ok(v) => {
                    if !ws_send(socket, Message::Text(v.as_ref().into())).await {
                        return;
                    }
                }
                // Client fell behind: skip the missed events instead of disconnecting.
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return,
            },
            msg = socket.recv() => match msg {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                Some(Ok(_)) => last_heard = tokio::time::Instant::now(),
            },
            _ = ping.tick() => {
                if last_heard.elapsed() > WS_IDLE {
                    return;
                }
                if !ws_send(socket, Message::Ping(Default::default())).await {
                    return;
                }
            }
        }
    }
}

/// Loopback check that also accepts IPv4-mapped IPv6 loopback (`::ffff:127.0.0.1`).
pub(crate) fn ip_is_loopback(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .map(|v4| v4.is_loopback())
            .unwrap_or(v6.is_loopback()),
        v4 => v4.is_loopback(),
    }
}

/// `POST /_bus`: event intake for local processes only. A loopback peer is not
/// enough (a local tunnel or a browser page can reach loopback), see [`bus_caller_ok`].
async fn h_bus(ConnectInfo(peer): ConnectInfo<SocketAddr>, req: Request) -> Response {
    if !bus_caller_ok(peer, req.headers()) {
        return (StatusCode::FORBIDDEN, Json(json!({"error":"forbidden"}))).into_response();
    }
    let body = match axum::body::to_bytes(req.into_body(), BUS_MAX_BODY).await {
        Ok(b) => b,
        Err(_) => {
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                Json(json!({"error": format!("body larger than {BUS_MAX_BODY} bytes")})),
            )
                .into_response()
        }
    };
    match serde_json::from_slice::<Value>(&body) {
        Ok(v) if v.is_object() => match memora_core::events::hub().try_publish(v) {
            Ok(()) => Json(json!({"ok": true})).into_response(),
            Err(e) => (
                StatusCode::PAYLOAD_TOO_LARGE,
                Json(json!({"error": format!("event rejected: {e:?}")})),
            )
                .into_response(),
        },
        _ => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":"body is not a JSON object"})),
        )
            .into_response(),
    }
}

/// Whether a `/_bus` caller is a local process: loopback peer and resolved IP,
/// no forwarding header, and nothing a browser adds to its own requests.
fn bus_caller_ok(peer: SocketAddr, headers: &axum::http::HeaderMap) -> bool {
    let resolved = guard::header_ip(headers).unwrap_or(peer.ip());
    let browser = headers.contains_key(header::ORIGIN)
        || headers.keys().any(|k| k.as_str().starts_with("sec-fetch-"));
    ip_is_loopback(peer.ip()) && ip_is_loopback(resolved) && !guard::forwarded(headers) && !browser
}

#[cfg(test)]
mod ws_bus_tests {
    use super::{bus_caller_ok, ip_is_loopback, ws_mark_replay};
    use axum::http::HeaderMap;

    /// A local browser page is refused; a plain local process is accepted.
    #[test]
    fn bus_refuses_browsers_and_proxies() {
        let local: std::net::SocketAddr = "127.0.0.1:5000".parse().unwrap();
        let outside: std::net::SocketAddr = "192.168.1.2:5000".parse().unwrap();
        assert!(bus_caller_ok(local, &HeaderMap::new()));
        assert!(!bus_caller_ok(outside, &HeaderMap::new()));
        for (k, v) in [
            ("origin", "https://evil.example"),
            ("origin", "null"),
            ("sec-fetch-site", "cross-site"),
            ("sec-fetch-mode", "no-cors"),
            ("x-forwarded-for", "127.0.0.1"),
            ("cf-connecting-ip", "127.0.0.1"),
        ] {
            let mut h = HeaderMap::new();
            h.insert(k, v.parse().unwrap());
            assert!(!bus_caller_ok(local, &h), "{k}: {v}");
        }
    }

    #[test]
    fn replay_marker_keeps_valid_json() {
        let v: serde_json::Value =
            serde_json::from_str(&ws_mark_replay(r#"{"type":"x","_ts":1}"#)).unwrap();
        assert_eq!(v["replay"], true);
        assert_eq!(v["type"], "x");
    }

    #[test]
    fn loopback_includes_mapped_v4() {
        assert!(ip_is_loopback("127.0.0.1".parse().unwrap()));
        assert!(ip_is_loopback("::1".parse().unwrap()));
        assert!(ip_is_loopback("::ffff:127.0.0.1".parse().unwrap()));
        assert!(!ip_is_loopback("::ffff:10.0.0.1".parse().unwrap()));
        assert!(!ip_is_loopback("192.168.1.2".parse().unwrap()));
    }
}

pub fn init_tracing() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .try_init();
}

#[cfg(test)]
mod front_door_tests {
    use super::*;
    use axum::http::HeaderValue;

    fn hdrs(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(*k, HeaderValue::from_str(v).unwrap());
        }
        h
    }

    #[test]
    fn rate_limit_paths_are_canonicalised() {
        for p in [
            "/api/auth/login",
            "/api/auth/login/",
            "//api//auth/login",
            "/API/Auth/Login",
            "/api/auth/%6Cogin",
            "/api/auth%2Flogin",
        ] {
            assert_eq!(canonical_path(p), "/api/auth/login", "{p}");
        }
        assert_eq!(canonical_path("/"), "/");
        assert_eq!(canonical_path("/a+b"), "/a+b");
    }

    #[test]
    fn percent_decode_needs_two_hex_digits() {
        assert_eq!(percent_decode("a%20b+c"), "a b c");
        assert_eq!(percent_decode("%41%4a"), "AJ");
        assert_eq!(percent_decode("%+5x"), "% 5x");
        assert_eq!(percent_decode("%-1"), "%-1");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%4"), "%4");
    }

    #[test]
    fn cookie_csrf_needs_a_same_origin_header() {
        let c = ("cookie", "memora_sess=abc");
        let host = ("host", "memora.example.com");
        assert!(origin_ok(&hdrs(&[
            c,
            host,
            ("origin", "https://memora.example.com")
        ])));
        assert!(origin_ok(&hdrs(&[
            c,
            host,
            ("referer", "https://memora.example.com/x?y")
        ])));
        // Missing, null, foreign, look-alike, userinfo and non-http origins fail.
        assert!(!origin_ok(&hdrs(&[c, host])));
        assert!(!origin_ok(&hdrs(&[c, host, ("origin", "null")])));
        assert!(!origin_ok(&hdrs(&[
            c,
            host,
            ("origin", "https://evil.example")
        ])));
        assert!(!origin_ok(&hdrs(&[
            c,
            host,
            ("origin", "https://memora.example.com.evil.example")
        ])));
        assert!(!origin_ok(&hdrs(&[
            c,
            host,
            ("origin", "https://memora.example.com@evil.example")
        ])));
        assert!(!origin_ok(&hdrs(&[
            c,
            host,
            ("origin", "file://memora.example.com")
        ])));
        assert!(!origin_ok(&hdrs(&[
            c,
            host,
            ("referer", "memora.example.com")
        ])));
        // A matching Origin cannot save a cross-site fetch.
        assert!(!origin_ok(&hdrs(&[
            c,
            host,
            ("origin", "https://memora.example.com"),
            ("sec-fetch-site", "cross-site"),
        ])));
        // A bad Origin is not rescued by a good Referer.
        assert!(!origin_ok(&hdrs(&[
            c,
            host,
            ("origin", "https://evil.example"),
            ("referer", "https://memora.example.com/"),
        ])));
        // No cookie: API-key and CLI callers are not browser-forgeable.
        assert!(origin_ok(&hdrs(&[host])));
    }

    #[test]
    fn public_auth_forms_refuse_foreign_origins() {
        let host = ("host", "memora.example.com:8471");
        assert!(origin_ok_public(&hdrs(&[host])));
        assert!(origin_ok_public(&hdrs(&[
            host,
            ("origin", "http://memora.example.com:8471")
        ])));
        assert!(!origin_ok_public(&hdrs(&[
            host,
            ("origin", "http://memora.example.com")
        ])));
        assert!(!origin_ok_public(&hdrs(&[
            host,
            ("origin", "https://evil.example")
        ])));
        assert!(!origin_ok_public(&hdrs(&[host, ("origin", "null")])));
        assert!(!origin_ok_public(&hdrs(&[
            host,
            ("sec-fetch-site", "cross-site")
        ])));
    }

    #[test]
    fn the_preview_frame_runs_scripts_but_reaches_nothing() {
        for d in [
            "script-src 'unsafe-inline'",
            "connect-src 'none'",
            "form-action 'none'",
            "frame-ancestors 'self'",
        ] {
            assert!(PREVIEW_CSP.contains(d), "{d}");
        }
        assert!(!PREVIEW_CSP.contains("'self' 'nonce"));
        assert!(PREVIEW_HTML.contains("e.source!==parent"));
        assert!(!PREVIEW_FRAME.starts_with("/mnemo/"));
    }

    #[test]
    fn pages_get_a_nonce_csp() {
        let body = b"<html><script>boot()</script><script src=\"app.js\"></script></html>".to_vec();
        let res = html_page(body);
        let csp = res.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .to_string();
        let nonce = csp
            .split("'nonce-")
            .nth(1)
            .unwrap()
            .split('\'')
            .next()
            .unwrap()
            .to_string();
        assert_eq!(nonce.len(), 32);
        for d in [
            "object-src 'none'",
            "base-uri 'none'",
            "frame-ancestors 'none'",
        ] {
            assert!(csp.contains(d), "{d}");
        }
        assert!(!csp.contains("script-src 'self' 'unsafe-inline'"));
        assert_eq!(
            res.headers()[header::CACHE_CONTROL],
            "no-cache, no-store, must-revalidate"
        );
        assert_ne!(csp_nonce(), csp_nonce());
    }

    #[test]
    fn session_cookies_are_renewed_at_most_every_few_minutes() {
        assert!(cookie_renew_due("renew-test-a"));
        assert!(!cookie_renew_due("renew-test-a"), "not again right away");
        assert!(cookie_renew_due("renew-test-b"), "each session on its own");
    }

    #[test]
    fn session_cookie_flags() {
        let c = session_cookie_header("sid", 60, true);
        for f in ["HttpOnly", "SameSite=Lax", "Path=/", "Secure", "Max-Age=60"] {
            assert!(c.contains(f), "{f}");
        }
        assert!(!session_cookie_header("sid", 60, false).contains("Secure"));
        assert!(clear_cookie_header().contains("Max-Age=0"));
    }

    #[test]
    fn host_for_access_rules_handles_ipv6_and_ports() {
        assert_eq!(
            memora_gateway::url_host("[::1]:8471").as_deref(),
            Some("::1")
        );
        assert_eq!(
            memora_gateway::url_host("Memora.Example.com:443").as_deref(),
            Some("memora.example.com")
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_language_files_are_served_from_i18n() {
        assert!(super::i18n_name_ok("id.js"));
        assert!(super::i18n_name_ok("zh-TW.js"));
        assert!(!super::i18n_name_ok("../app.js"));
        assert!(!super::i18n_name_ok("id.json"));
        assert!(!super::i18n_name_ok("-x.js"));
        assert!(!super::i18n_name_ok("a.js"));
    }

    #[test]
    fn is_https_reads_every_proxy_header() {
        use super::is_https;
        let hm = |pairs: &[(&'static str, &'static str)]| {
            let mut h = axum::http::HeaderMap::new();
            for (k, v) in pairs {
                h.insert(*k, axum::http::HeaderValue::from_static(v));
            }
            h
        };
        assert!(!is_https(&hm(&[])));
        assert!(is_https(&hm(&[("x-forwarded-proto", "https")])));
        assert!(is_https(&hm(&[("x-forwarded-proto", "HTTPS")])));
        assert!(is_https(&hm(&[("x-forwarded-proto", "https, http")])));
        assert!(!is_https(&hm(&[("x-forwarded-proto", "http, https")])));
        assert!(is_https(&hm(&[(
            "forwarded",
            "for=1.2.3.4;proto=https;host=a.example"
        )])));
        assert!(is_https(&hm(&[(
            "forwarded",
            "proto=\"https\", proto=http"
        )])));
        assert!(!is_https(&hm(&[("forwarded", "for=1.2.3.4;proto=http")])));
        assert!(is_https(&hm(&[("cf-visitor", "{\"scheme\":\"https\"}")])));
        assert!(is_https(&hm(&[("cf-visitor", "{\"scheme\": \"https\"}")])));
        assert!(!is_https(&hm(&[("cf-visitor", "{\"scheme\":\"http\"}")])));
        assert!(is_https(&hm(&[("x-forwarded-ssl", "on")])));
        // The first proxy header present decides.
        assert!(!is_https(&hm(&[
            ("x-forwarded-proto", "http"),
            ("cf-visitor", "{\"scheme\":\"https\"}")
        ])));
        assert!(is_https(&hm(&[
            ("cf-visitor", "{\"scheme\":\"https\"}"),
            ("x-forwarded-ssl", "off")
        ])));
    }

    #[test]
    fn login_return_keeps_only_clean_local_paths() {
        use super::login_return;
        let u = |p: &str| p.parse::<axum::http::Uri>().unwrap();
        assert_eq!(
            login_return(&u("/node/Projects/Launch%20plan")),
            "/login?r=/node/Projects/Launch%2520plan"
        );
        assert_eq!(
            login_return(&u("/brain?mode=graph")),
            "/login?r=/brain%3Fmode%3Dgraph"
        );
        assert_eq!(
            login_return(&u("/docs/agent-instructions")),
            "/login?r=/docs/agent-instructions"
        );
        assert_eq!(login_return(&u("/")), "/login");
        assert_eq!(login_return(&u("//evil.example/x")), "/login");
        assert_eq!(login_return(&u("/login")), "/login");
        assert_eq!(login_return(&u("/a%5C..%5Cb")), "/login?r=/a%255C..%255Cb");
    }
    use super::needs_vault;

    #[test]
    fn vault_gate_covers_vault_routes_only() {
        for p in [
            "/mcp",
            "/api/stats",
            "/api/graph",
            "/api/note",
            "/api/vault/file",
            "/api/save",
            "/api/logs",
            "/api/aliases",
        ] {
            assert!(needs_vault(p), "{p} should need the vault");
        }
        for p in [
            "/",
            "/login",
            "/healthz",
            "/ws",
            "/app.js",
            "/api/server/shutdown",
            "/api/auth/state",
            "/api/auth/me",
            "/api/settings",
            "/api/settings/vault",
            "/api/config",
            "/api/keys",
            "/api/keys/roll",
            "/api/relay/requests",
            "/api/access",
            "/api/access/test",
            "/api/oauth/request",
            "/api/oauth/clients",
            "/api/logs/settings",
        ] {
            assert!(!needs_vault(p), "{p} should work without a vault");
        }
        assert!(needs_vault("/api/settingsx"));
    }

    #[test]
    fn key_scope_per_route() {
        use super::required_scope;
        use axum::http::Method;
        assert_eq!(required_scope(&Method::POST, "/mcp"), Some("mcp"));
        assert_eq!(required_scope(&Method::GET, "/api/graph"), Some("read"));
        assert_eq!(
            required_scope(&Method::GET, "/api/vault/file"),
            Some("read")
        );
        assert_eq!(
            required_scope(&Method::HEAD, "/api/vault/file"),
            Some("read")
        );
        assert_eq!(
            required_scope(&Method::POST, "/api/vault/file"),
            Some("write")
        );
        assert_eq!(required_scope(&Method::POST, "/api/save"), Some("write"));
        assert_eq!(required_scope(&Method::GET, "/api/tools"), Some("admin"));
        assert_eq!(required_scope(&Method::POST, "/api/tools"), Some("admin"));
        assert_eq!(required_scope(&Method::GET, "/api/keys"), Some("admin"));
        assert_eq!(
            required_scope(&Method::GET, "/api/relay/requests"),
            Some("admin")
        );
        assert_eq!(
            required_scope(&Method::POST, "/api/relay/requests/r_1/cancel"),
            Some("admin")
        );
        assert_eq!(
            required_scope(&Method::POST, "/api/keys/update"),
            Some("admin")
        );
        assert_eq!(
            required_scope(&Method::POST, "/api/access/rules"),
            Some("admin")
        );
        assert_eq!(required_scope(&Method::GET, "/api/toolsx"), Some("read"));
        assert_eq!(required_scope(&Method::GET, "/api/trash"), Some("read"));
        assert_eq!(
            required_scope(&Method::POST, "/api/trash/restore"),
            Some("write")
        );
        for p in ["/api/trash/delete", "/api/trash/empty"] {
            assert_eq!(required_scope(&Method::POST, p), Some("admin"), "{p}");
        }
        assert_eq!(required_scope(&Method::GET, "/healthz"), None);
        assert!(!needs_vault("/api/tools"));
    }
}
