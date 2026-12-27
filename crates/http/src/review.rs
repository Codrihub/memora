//! The owner's side of approvals (see `memora_mcp::review`). Browser session only: an
//! API key, whatever it may do, never approves anything.
//!
//! * `GET /api/approvals` -> `{waiting:[..], decided:[..]}`, without the text of the changes
//! * `GET /api/approvals/{id}` -> one with `changes:[{path, to, before, after}]`, `state`,
//!   `changed_since`, or `problem` when it cannot be done any more
//! * `POST /api/approvals/{id}/approve` `{state}` -> `{ok, waiting}`; `409` with `changed` when
//!   a note changed since it was shown, or `closed` when it was already decided
//! * `POST /api/approvals/{id}/reject` `{reason?}` -> `{ok, waiting}`

use axum::{
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json, Response},
    routing::{get, post},
    Extension, Router,
};
use memora_mcp::review::Decided;
use serde_json::{json, Value};

use crate::api::{act, bad, csrf_fail, csrf_ok, forbidden};
use crate::{cache, ApiKeyCaller, AppState};

const BODY_LIMIT: usize = 8 * 1024;
/// Decided approvals the page looks back on.
const DECIDED: usize = 300;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/approvals", get(h_list))
        .route("/api/approvals/{id}", get(h_one))
        .route("/api/approvals/{id}/approve", post(h_approve))
        .route("/api/approvals/{id}/reject", post(h_reject))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
}

/// Refuse API keys: these pages are for the signed-in owner.
#[allow(clippy::result_large_err)] // the error is the ready-made reply
pub(crate) fn owner_only(key: &Option<Extension<ApiKeyCaller>>) -> Result<(), Response> {
    match key {
        Some(_) => Err(forbidden("this is for the signed-in browser only")),
        None => Ok(()),
    }
}

/// [`owner_only`], for a request that changes something: also from Memora's own page.
#[allow(clippy::result_large_err)]
pub(crate) fn owner_acts(
    key: &Option<Extension<ApiKeyCaller>>,
    headers: &HeaderMap,
) -> Result<(), Response> {
    owner_only(key)?;
    if csrf_ok(headers) {
        Ok(())
    } else {
        Err(csrf_fail())
    }
}

pub(crate) fn failed(e: impl std::fmt::Display) -> Response {
    bad(&format!("{e:#}"))
}

fn not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(json!({"error": "no such approval"})),
    )
        .into_response()
}

fn conflict(why: &str, error: &str) -> Response {
    (
        StatusCode::CONFLICT,
        Json(json!({"error": error, why: true})),
    )
        .into_response()
}

async fn h_list(State(st): State<AppState>, key: Option<Extension<ApiKeyCaller>>) -> Response {
    if let Err(r) = owner_only(&key) {
        return r;
    }
    let got = crate::blocking(move || {
        let a = st.mcp.automation()?;
        Ok::<_, memora_state::Error>(json!({
            "waiting": a.approvals(true, None, 1000)?,
            "decided": a.approvals(false, None, DECIDED)?,
        }))
    })
    .await;
    match got {
        Ok(v) => Json(v).into_response(),
        Err(e) => failed(e),
    }
}

async fn h_one(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    Path(id): Path<i64>,
) -> Response {
    if let Err(r) = owner_only(&key) {
        return r;
    }
    match crate::vault_work(move || st.mcp.approval_view(id)).await {
        Ok(Some(v)) => Json(v).into_response(),
        Ok(None) => not_found(),
        Err(e) => failed(e),
    }
}

fn waiting(st: &AppState) -> i64 {
    st.mcp.automation().and_then(|a| a.waiting()).unwrap_or(0)
}

async fn h_approve(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(b): Json<Value>,
) -> Response {
    if let Err(r) = owner_acts(&key, &headers) {
        return r;
    }
    let Some(state) = b["state"].as_str().map(str::to_string) else {
        return bad("state is required: it says which version of the notes was shown");
    };
    let overwrite = b["overwrite"] == json!(true);
    let owner = cache::session_of(&st, &headers).map_or("owner".into(), |s| s.user);
    let (st2, who) = (st.clone(), owner.clone());
    match crate::vault_work(move || st2.mcp.approve(id, &state, overwrite, &who)).await {
        Ok(Decided::Done(_)) => {
            act(
                &st,
                &headers,
                "change_approved",
                Some(&owner),
                &id.to_string(),
            );
            Json(json!({"ok": true, "waiting": waiting(&st)})).into_response()
        }
        Ok(Decided::Changed) => conflict(
            "changed",
            "a note changed since you opened this; look at the new difference first",
        ),
        Ok(Decided::Overwrites) => conflict(
            "overwrites",
            "the note has newer text that this would replace; send overwrite: true if it may go",
        ),
        Ok(Decided::Closed) => conflict("closed", "this was already decided"),
        Err(e) => failed(e),
    }
}

async fn h_reject(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(b): Json<Value>,
) -> Response {
    if let Err(r) = owner_acts(&key, &headers) {
        return r;
    }
    let reason = b["reason"].as_str().unwrap_or("").to_string();
    let st2 = st.clone();
    match crate::blocking(move || st2.mcp.reject(id, &reason)).await {
        Ok(true) => {
            let owner = cache::session_of(&st, &headers).map(|s| s.user);
            act(
                &st,
                &headers,
                "change_rejected",
                owner.as_deref(),
                &id.to_string(),
            );
            Json(json!({"ok": true, "waiting": waiting(&st)})).into_response()
        }
        Ok(false) => conflict("closed", "this was already decided"),
        Err(e) => failed(e),
    }
}
