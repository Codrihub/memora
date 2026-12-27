//! Changes made in the vault folder outside Memora (see `memora_mcp::outside`). Browser
//! session only; agents use the MCP tools `list_outside` and `mark_seen`.
//!
//! * `GET /api/outside` -> `{count, items:[{kind, what, path, from?, notes, paths}]}`
//! * `POST /api/outside/seen` `{paths?:[..], all?:bool}` -> `{ok, marked, left}`
//!
//! [`mw_track`] runs every web UI write between `before` and `after`, so what the UI
//! changes is never listed as a change made outside.

use axum::{
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderMap, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Json, Response},
    routing::{get, post},
    Extension, Router,
};
use memora_mcp::outside;
use memora_mcp::signal::By;
use serde_json::{json, Value};

use crate::api::{bad, csrf_fail, csrf_ok};
use crate::{ApiKeyCaller, AppState};

/// Body cap for `POST /api/outside/seen` (a long list of note paths).
const SEEN_BODY_LIMIT: usize = 2 * 1024 * 1024;

pub fn router() -> Router<AppState> {
    Router::new().route("/api/outside", get(h_list)).route(
        "/api/outside/seen",
        post(h_seen).layer(DefaultBodyLimit::max(SEEN_BODY_LIMIT)),
    )
}

fn browser_only() -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(json!({"error": "this list is for the signed-in browser; agents use the MCP tools list_outside and mark_seen"})),
    )
        .into_response()
}

fn busy() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({"error": outside::BUSY})),
    )
        .into_response()
}

async fn h_list(State(st): State<AppState>, key: Option<Extension<ApiKeyCaller>>) -> Response {
    if key.is_some() {
        return browser_only();
    }
    let (db, store) = (st.db.clone(), st.store.clone());
    match crate::vault_work(move || outside::list_json(&db, &store, |_| true)).await {
        Some(v) => Json(v).into_response(),
        None => busy(),
    }
}

async fn h_seen(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    if key.is_some() {
        return browser_only();
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let Ok(Value::Object(b)) = serde_json::from_slice::<Value>(&body) else {
        return bad("body must be a JSON object");
    };
    let all = b.get("all").and_then(Value::as_bool).unwrap_or(false);
    let wanted: Vec<String> = match b.get("paths") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(a)) => {
            let mut v = Vec::with_capacity(a.len());
            for x in a {
                match x.as_str() {
                    Some(s) => v.push(s.to_string()),
                    None => return bad("paths must be a list of strings"),
                }
            }
            v
        }
        Some(_) => return bad("paths must be a list of strings"),
    };
    let (db, store) = (st.db.clone(), st.store.clone());
    match crate::vault_work(move || outside::mark_json(&db, &store, &wanted, all, true, |_| true))
        .await
    {
        Ok(v) => {
            memora_core::events::hub().publish(json!({"type": "outside_changed"}));
            Json(v).into_response()
        }
        Err(e) => bad(&e),
    }
}

/// Whether a request may write to the vault: any non-read method on a vault route. MCP
/// tool calls are tracked per call in `McpServer`, and the outside list's own route only
/// writes the state database.
fn writes_vault(method: &Method, path: &str) -> bool {
    !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
        && crate::needs_vault(path)
        && path != "/mcp"
        && !path.starts_with("/mcp/")
        && !path.starts_with("/api/outside")
        // Approving an approval tracks its own write, like the tool call it is.
        && !path.starts_with("/api/approvals")
}

/// Track a web UI write: what it changes in the vault is Memora's own change. The handler
/// runs as usual; only the state database's list of known notes is updated afterwards.
pub(crate) async fn mw_track(State(st): State<AppState>, req: Request, next: Next) -> Response {
    if !writes_vault(req.method(), req.uri().path()) || st.vault_path().is_none() {
        return next.run(req).await;
    }
    let by = match req.extensions().get::<ApiKeyCaller>() {
        Some(k) => By::Agent {
            id: k.id.clone(),
            name: k.name.clone(),
        },
        None => {
            By::You(crate::cache::session_of(&st, req.headers()).map_or(String::new(), |s| s.user))
        }
    };
    let (db, store) = (st.db.clone(), st.store.clone());
    let before = crate::vault_work(move || outside::before(&db, &store)).await;
    let resp = next.run(req).await;
    if let Some(b) = before {
        let (db, store) = (st.db.clone(), st.store.clone());
        crate::vault_work(move || outside::after(&db, &store, b, by)).await;
    }
    resp
}
