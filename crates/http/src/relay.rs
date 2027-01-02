//! The owner's view of the relay queue (`relay_request`, stored in `memora.db`).
//! Browser session only: API keys, whatever they may do, are refused; agents talk to
//! the relay over MCP, the browser can withdraw queued requests and approve held ones.
//!
//! * `GET /api/relay/requests?status=&limit=` -> `{requests:[..], counts:{all, queued,
//!   claimed, answered, failed, expired, cancelled}}`
//! * `POST /api/relay/requests/{id}/cancel` -> `{ok:true, request:{..}}`; `404` when
//!   missing, `409` when the request is no longer queued
//! * `POST /api/relay/requests/{id}/approve` -> `{ok:true, request:{..}}`; `404` when
//!   missing, `409` when it does not need approval or is no longer awaiting it

use std::collections::HashMap;

use axum::{
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json, Response},
    routing::{get, post},
    Extension, Router,
};
use memora_relay::{OwnerApprove, OwnerCancel};
use serde_json::json;

use crate::api::{act, bad};
use crate::review::{failed, owner_acts, owner_only};
use crate::{cache, ApiKeyCaller, AppState};

const BODY_LIMIT: usize = 8 * 1024;
const DEFAULT_LIMIT: i64 = 100;
const MAX_LIMIT: i64 = 500;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/relay/requests", get(h_list))
        .route("/api/relay/requests/{id}/cancel", post(h_cancel))
        .route("/api/relay/requests/{id}/approve", post(h_approve))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
}

fn not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(json!({"error": "no such relay request"})),
    )
        .into_response()
}

async fn h_list(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Err(r) = owner_only(&key) {
        return r;
    }
    let status = q
        .get("status")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let limit = match q.get("limit").map(|s| s.trim()).filter(|s| !s.is_empty()) {
        Some(raw) => match raw.parse::<i64>() {
            Ok(n) if (1..=MAX_LIMIT).contains(&n) => n,
            _ => return bad("limit must be 1-500"),
        },
        None => DEFAULT_LIMIT,
    };
    match crate::blocking(move || st.mcp.relay_owner_requests(status.as_deref(), limit)).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => failed(e),
    }
}

async fn h_cancel(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(r) = owner_acts(&key, &headers) {
        return r;
    }
    let st2 = st.clone();
    let rid = id.clone();
    match crate::blocking(move || st2.mcp.relay_owner_cancel(&rid)).await {
        Ok(OwnerCancel::Cancelled(request)) => {
            let owner = cache::session_of(&st, &headers).map(|s| s.user);
            act(
                &st,
                &headers,
                "relay_request_cancelled",
                owner.as_deref(),
                &id,
            );
            Json(json!({"ok": true, "request": request})).into_response()
        }
        Ok(OwnerCancel::NotFound) => not_found(),
        Ok(OwnerCancel::Conflict(why)) => {
            (StatusCode::CONFLICT, Json(json!({"error": why}))).into_response()
        }
        Err(e) => failed(e),
    }
}

async fn h_approve(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(r) = owner_acts(&key, &headers) {
        return r;
    }
    let st2 = st.clone();
    let rid = id.clone();
    match crate::blocking(move || st2.mcp.relay_owner_approve(&rid)).await {
        Ok(OwnerApprove::Approved(request)) => {
            let owner = cache::session_of(&st, &headers).map(|s| s.user);
            act(
                &st,
                &headers,
                "relay_request_approved",
                owner.as_deref(),
                &id,
            );
            Json(json!({"ok": true, "request": request})).into_response()
        }
        Ok(OwnerApprove::NotFound) => not_found(),
        Ok(OwnerApprove::Conflict(why)) => {
            (StatusCode::CONFLICT, Json(json!({"error": why}))).into_response()
        }
        Err(e) => failed(e),
    }
}
