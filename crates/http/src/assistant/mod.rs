//! Mnemo, the notes agent built into Memora. It talks to a model the owner sets up
//! (OpenAI, Anthropic or one OpenAI-compatible provider, by API key) and looks after the
//! notes with a fixed set of note tools, run through the MCP server under its own name so
//! every action shows in Activity. It has no web, shell, admin or delete-forever tools.
//!
//! Browser session only (API keys are refused). Routes under `/api/assistant/`:
//! `state`, `providers`, `providers/delete`, `models/fetch`, `models`, `models/delete`,
//! `prefs`, `sessions`, `sessions/{id}`, `sessions/{id}/delete`, `sessions/{id}/chat` (SSE).

pub(crate) mod agents;
mod sessions;
use sessions::*;
pub mod docs;
pub(crate) mod limits;
pub mod live;
pub mod mentions;
pub mod owner;
pub(crate) mod plan;
pub mod providers;
pub mod roles;
mod schedule_log;
pub mod schedules;
pub(crate) mod tokens;
pub(crate) mod toolbox;
pub mod uploads;

use axum::{
    extract::{Path as UrlPath, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json, Response},
    routing::{get, post},
    Extension, Router,
};
use memora_gateway::{KeyPermissions, ToolGrant};
use memora_mcp::Caller;
use memora_state::assistant::{Message, NewMessage, Store};
use providers::{Endpoint, Msg, Options, ToolCall, ToolDef};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use crate::api::{bad, csrf_fail, csrf_ok};
use crate::{ApiKeyCaller, AppState};

/// The agent's name, in the UI and in Activity.
pub const NAME: &str = "Mnemo";
const ACTOR_ID: &str = "mnemo";

/// The tools Mnemo may use: reading, searching and looking after notes, folders, tags,
/// links, pins, history and the trash. Nothing that deletes for good, reaches outside the
/// notes or changes the server.
const TOOLS: &[&str] = &[
    "list_memory",
    "read_memory",
    "search_memory",
    "get_stats",
    "query_memory",
    "find_similar",
    "suggest_links",
    "list_tags",
    "get_tags",
    "search_by_tag",
    "list_folders",
    "folder_stats",
    "get_folder_meta",
    "get_neighbors",
    "get_subgraph",
    "find_path",
    "get_hubs",
    "get_isolated",
    "link_stats",
    "broken_links",
    "get_history",
    "get_note_at",
    "diff",
    "list_trash",
    "get_todos",
    "follow_ups",
    "validate_memory",
    "list_pins",
    "list_images",
    "stale_detection",
    "digest",
    "kanban_list_boards",
    "kanban_due",
    "kanban_get_board",
    "kanban_add_card",
    "kanban_move_card",
    "kanban_update_card",
    "kanban_card",
    "kanban_lane",
    "kanban_board",
    "kanban_embed",
    "create_memory",
    "save_memory",
    "patch_memory",
    "move_memory",
    "rename_memory",
    "add_tags",
    "remove_tags",
    "set_tags",
    "rename_tag",
    "merge_tag",
    "create_folder",
    "rename_folder",
    "move_folder",
    "set_folder_meta",
    "restore_memory",
    "soft_delete",
    "restore_trash",
    "batch_create",
    "duplicate_memory",
    "merge_memory",
    "template_create",
    "pin",
    "unpin",
    "list_outside",
    "mark_seen",
];

/// Defaults when the owner chose nothing.
const DEFAULT_CONTEXT: i64 = 32_000;
const DEFAULT_MAX_OUTPUT: u64 = 4096;
const DEFAULT_STEPS: usize = 25;
/// Steps per reply in Auto mode: long jobs finish without "continue".
const AUTO_STEPS: usize = 40;
/// A tool result is cut here before it goes back to the model.
const TOOL_RESULT_MAX: usize = 16_000;

static STORE: OnceLock<Store> = OnceLock::new();

#[allow(clippy::result_large_err)] // the error is the ready-made reply
fn store(st: &AppState) -> Result<&'static Store, Response> {
    if STORE.get().is_none() {
        match Store::open(st.db.state_dir()) {
            Ok(s) => {
                name_old_chats(&s);
                let _ = STORE.set(s);
            }
            Err(e) => {
                return Err(fail(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &format!("could not open the assistant store: {e}"),
                ))
            }
        }
    }
    Ok(STORE.get().expect("set above"))
}

fn fail(code: StatusCode, msg: &str) -> Response {
    (code, Json(json!({"error": msg}))).into_response()
}

fn browser_only(key: &Option<Extension<ApiKeyCaller>>) -> Option<Response> {
    key.as_ref().map(|_| {
        fail(
            StatusCode::FORBIDDEN,
            "Mnemo is for the signed-in browser only",
        )
    })
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/assistant/state", get(h_state))
        .route("/api/assistant/providers", post(h_provider_save))
        .route("/api/assistant/providers/delete", post(h_provider_delete))
        .route("/api/assistant/providers/test", post(h_provider_test))
        .route("/api/assistant/models/fetch", post(h_models_fetch))
        .route("/api/assistant/models", post(h_model_set))
        .route("/api/assistant/models/delete", post(h_model_delete))
        .route("/api/assistant/prefs", post(h_prefs))
        .route(
            "/api/assistant/sessions",
            get(h_sessions).post(h_session_new),
        )
        .route(
            "/api/assistant/sessions/{id}",
            get(h_session).post(h_session_set),
        )
        .route(
            "/api/assistant/sessions/{id}/delete",
            post(h_session_delete),
        )
        .route("/api/assistant/sessions/prune", post(h_prune))
        .route("/api/assistant/usage", get(h_usage))
        .route(
            "/api/assistant/schedules",
            get(schedules::h_list).post(schedules::h_save),
        )
        .route("/api/assistant/schedules/{id}/run", post(schedules::h_run))
        .route("/api/assistant/schedules/{id}/log", get(schedules::h_log))
        .route(
            "/api/assistant/schedules/{id}/delete",
            post(schedules::h_delete),
        )
        .route("/api/assistant/skills", get(h_skills))
        .route(
            "/api/assistant/suggestions",
            get(h_suggestions).post(h_suggestions_set),
        )
        .route(
            "/api/assistant/suggestions/refresh",
            post(h_suggestions_refresh),
        )
        .route("/api/assistant/sessions/{id}/seen", post(h_seen))
        .route("/api/assistant/sessions/{id}/chat", post(h_chat))
        .route("/api/assistant/sessions/{id}/compact", post(h_compact))
        .route("/api/assistant/search", get(h_search))
        .route("/api/assistant/sessions/{id}/rerun", post(h_rerun))
        .route("/api/assistant/sessions/{id}/branch", post(h_branch))
        .route("/api/assistant/sessions/{id}/live", get(h_live))
        .route("/api/assistant/sessions/{id}/stop", post(h_stop))
        .route("/api/assistant/sessions/{id}/now", post(h_now))
        .route(
            "/api/assistant/sessions/{id}/plan/clear",
            post(h_plan_clear),
        )
        .route("/api/assistant/sessions/{id}/steer", post(h_steer))
        .route(
            "/api/assistant/sessions/{id}/queue",
            get(h_queue).post(h_queue_add),
        )
        .route("/api/assistant/sessions/{id}/queue/{qid}", post(h_queue_op))
        .route("/api/assistant/sessions/{id}/watch", get(h_watch))
        .route("/api/assistant/sessions/{id}/export", get(h_export))
        .route("/api/assistant/sessions/{id}/last", get(h_last))
        .merge(uploads::router())
        .merge(owner::router())
        .merge(roles::router())
}

fn s(b: &Value, k: &str) -> Option<String> {
    b.get(k)
        .and_then(Value::as_str)
        .map(|v| v.trim().to_string())
}

fn new_id() -> String {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut b = [0u8; 9];
    for (i, x) in b.iter_mut().enumerate() {
        *x = (std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
            .wrapping_shr((i * 7) as u32)
            ^ (std::process::id() as u128).wrapping_mul(i as u128 + 31)) as u8;
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ seq.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    for x in b {
        h = (h ^ x as u64).wrapping_mul(0x100_0000_01b3);
    }
    format!("c{:012x}", h & 0xffff_ffff_ffff)
}

// ---------------- state, providers, models, prefs ----------------

async fn h_state(State(st): State<AppState>, key: Option<Extension<ApiKeyCaller>>) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    // The same state every change answers with (models say whether they can think, so the
    // chat offers a thinking level before the first message too).
    Json(state_json(store)).into_response()
}

async fn h_provider_save(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    // An existing provider keeps every field the request leaves out (so {id, enabled}
    // switches it on or off); a new one needs a type, and gets an id from its name.
    let prev = s(&b, "id").and_then(|id| store.provider(&id).ok().flatten());
    let kind = s(&b, "kind")
        .filter(|k| !k.is_empty())
        .or_else(|| prev.as_ref().map(|p| p.kind.clone()))
        .unwrap_or_default();
    if !matches!(kind.as_str(), "openai" | "anthropic" | "custom") {
        return bad("kind must be openai, anthropic or custom (any OpenAI-compatible server)");
    }
    let label: String = s(&b, "label")
        .filter(|l| !l.is_empty())
        .or_else(|| prev.as_ref().map(|p| p.label.clone()))
        .unwrap_or_else(|| providers::kind_name(&kind).to_string())
        .chars()
        .take(60)
        .collect();
    let id = match (&prev, s(&b, "id").filter(|i| !i.is_empty())) {
        (Some(p), _) => p.id.clone(),
        (None, Some(id)) => id,
        (None, None) => {
            let taken: Vec<String> = store
                .providers()
                .unwrap_or_default()
                .into_iter()
                .map(|p| p.id)
                .collect();
            unique_id(&slug(&label), &taken)
        }
    };
    if !valid_id(&id) {
        return bad("id: 1-32 characters of a-z, 0-9 and '-', starting with a letter or digit");
    }
    if prev.is_none() && store.providers().map(|v| v.len()).unwrap_or(0) >= MAX_PROVIDERS {
        return bad(&format!(
            "{NAME} keeps at most {MAX_PROVIDERS} providers; delete one first"
        ));
    }
    let style = s(&b, "api_style")
        .filter(|x| !x.is_empty())
        .or_else(|| {
            prev.as_ref()
                .filter(|p| p.kind == kind)
                .map(|p| p.api_style.clone())
        })
        .unwrap_or_else(|| {
            // OpenAI's newer models take tools together with thinking only on Responses.
            match kind.as_str() {
                "anthropic" => "messages",
                "openai" => "responses",
                _ => "chat",
            }
            .into()
        });
    let style_ok = match kind.as_str() {
        "anthropic" => style == "messages",
        _ => style == "chat" || style == "responses",
    };
    if !style_ok {
        return bad("api_style: OpenAI and OpenAI-compatible use chat or responses; Anthropic uses messages");
    }
    let base = s(&b, "base_url")
        .filter(|u| !u.is_empty())
        .or_else(|| {
            prev.as_ref()
                .filter(|p| p.kind == kind)
                .map(|p| p.base_url.clone())
        })
        .unwrap_or_else(|| providers::default_base(&kind).to_string());
    if base.is_empty() {
        return bad("an OpenAI-compatible provider needs its base_url (its /v1 address)");
    }
    let lower = base.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://"))
        || base.chars().any(char::is_whitespace)
    {
        return bad("base_url must be an http(s) address");
    }
    let plain = b.get("api_key").and_then(Value::as_str).map(str::trim);
    if plain.is_some_and(|k| k.len() > 4096 || k.chars().any(char::is_control)) {
        return bad("api_key looks wrong (control characters or too long)");
    }
    let sealed = match plain {
        None => None,
        Some("") => Some(String::new()),
        Some(k) => match crate::secrets::seal(st.db.state_dir(), k) {
            Some(x) => Some(x),
            None => {
                return fail(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "could not seal the API key",
                )
            }
        },
    };
    let enabled = b
        .get("enabled")
        .and_then(Value::as_bool)
        .or_else(|| prev.as_ref().map(|p| p.enabled))
        .unwrap_or(true);
    let saved = store.save_provider(
        &id,
        &kind,
        &label,
        &base,
        &style,
        sealed.as_deref().zip(plain),
        enabled,
        memora_state::now(),
    );
    match saved {
        Ok(()) => {
            let mut v = state_json(store);
            v["saved"] = json!(id);
            Json(v).into_response()
        }
        Err(e) => bad(&e),
    }
}

/// Most providers one Mnemo keeps.
const MAX_PROVIDERS: usize = 20;

fn valid_id(id: &str) -> bool {
    (1..=32).contains(&id.len())
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        && !id.starts_with('-')
}

/// `My OpenRouter!` -> `my-openrouter`.
fn slug(label: &str) -> String {
    let mut out = String::new();
    for c in label.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out: String = out.trim_end_matches('-').chars().take(28).collect();
    if out.is_empty() {
        "provider".into()
    } else {
        out
    }
}

fn unique_id(base: &str, taken: &[String]) -> String {
    if !taken.iter().any(|t| t == base) {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|c| !taken.contains(c))
        .expect("some free id")
}

/// `POST /api/assistant/providers/test {id}`: can Mnemo reach the provider with its key, and
/// does the model it would use answer?
/// Lists the models as the cheapest call every provider answers.
async fn h_provider_test(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let Some(id) = s(&b, "id") else {
        return bad("id is required");
    };
    let ep = match endpoint(&st, store, &id) {
        Ok(e) => e,
        Err(e) => return Json(json!({"ok": false, "error": e})).into_response(),
    };
    let ms = |t: Instant| u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX);
    let started = Instant::now();
    let to = ep.clone();
    let list = match crate::blocking(move || providers::list_models(&to)).await {
        Ok(l) => l,
        Err(e) => return Json(json!({"ok": false, "error": e, "ms": ms(started)})).into_response(),
    };
    let mut out = json!({"ok": true, "models": list.len(), "ms": ms(started)});
    if let Some(model) = test_model(store, &id) {
        let level = store
            .prefs()
            .ok()
            .and_then(|p| Some(p.get(THINKING)?.as_str()?.to_string()))
            .unwrap_or_else(|| "auto".into());
        let began = Instant::now();
        let name = model.clone();
        let res = crate::blocking(move || say_hello(&ep, &name, &level)).await;
        out["reply"] =
            json!({"model": model, "ok": res.is_ok(), "ms": ms(began), "error": res.err()});
    }
    Json(out).into_response()
}

/// The model a provider's test talks to: the default model when it is this provider's, else its
/// first pinned one. `None` when the owner uses none of them yet (any other pick could be a
/// model that does not chat).
fn test_model(store: &Store, provider: &str) -> Option<String> {
    let prefs = store.prefs().unwrap_or_default();
    let default = prefs
        .get("default_model")
        .and_then(Value::as_str)
        .and_then(|d| d.strip_prefix(provider)?.strip_prefix('/'));
    let models = store.models().unwrap_or_default();
    let mut mine = models.iter().filter(|m| m.provider_id == provider);
    mine.clone()
        .find(|m| Some(m.model_id.as_str()) == default)
        .or_else(|| mine.find(|m| m.pinned && !m.hidden))
        .map(|m| m.model_id.clone())
}

/// One short turn shaped like a chat's (a tool on offer, the owner's thinking level), so a
/// model that lists fine but refuses such a turn is found before the owner writes to it.
fn say_hello(ep: &Endpoint, model: &str, level: &str) -> Result<(), String> {
    let tool = ToolDef {
        name: "get_stats".into(),
        description: "Count the notes in the vault.".into(),
        parameters: json!({"type": "object", "properties": {}}),
    };
    let mut opts = Options {
        max_output: Some(2000),
        ..Default::default()
    };
    opts.set_level(ep, model, level);
    let ask = [Msg::User("Say hi.".into())];
    providers::with_read_timeout(45, || {
        providers::run(
            ep,
            model,
            "Answer in one word.",
            &ask,
            &[tool],
            &opts,
            &mut |_| true,
        )
    })
    .map(drop)
}

async fn h_provider_delete(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let Some(id) = s(&b, "id") else {
        return bad("id is required");
    };
    let _ = store.delete_provider(&id);
    limits::forget_provider(store, &id);
    h_state(State(st), None).await
}

/// (id, name, address) of every provider, for the list of certificates.
pub(crate) fn provider_addresses(st: &AppState) -> Vec<(String, String, String)> {
    let all = store(st).ok().and_then(|s| s.providers().ok());
    all.unwrap_or_default()
        .into_iter()
        .map(|p| (p.id, p.label, p.base_url))
        .collect()
}

/// The provider's endpoint with its key unsealed.
fn endpoint(st: &AppState, store: &Store, id: &str) -> Result<Endpoint, String> {
    let p = store
        .provider(id)?
        .ok_or_else(|| format!("no provider {id}; set it up in Settings, Mnemo"))?;
    let key = if p.api_key.is_empty() {
        String::new()
    } else {
        crate::secrets::open(st.db.state_dir(), &p.api_key)
            .ok_or("the stored API key could not be opened; enter it again")?
    };
    if key.is_empty() && p.kind != "custom" {
        return Err(format!("{} has no API key yet", p.label));
    }
    let extra = crate::certificates::for_address(st, &p.base_url);
    Ok(Endpoint {
        kind: p.kind,
        style: p.api_style,
        base_url: p.base_url,
        api_key: key,
        ca: extra.pem,
        ca_bound: extra.bound,
    })
}

async fn h_models_fetch(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let Some(id) = s(&b, "provider") else {
        return bad("provider is required");
    };
    let ep = match endpoint(&st, store, &id) {
        Ok(e) => e,
        Err(e) => return bad(&e),
    };
    let list = crate::blocking(move || providers::list_models(&ep)).await;
    match list {
        Ok(list) if list.is_empty() => bad("the provider listed no models; add one by hand"),
        Ok(list) => match store.replace_fetched(&id, &list) {
            Ok(n) => {
                let mut v = state_json(store);
                v["fetched"] = json!(n);
                Json(v).into_response()
            }
            Err(e) => bad(&e),
        },
        Err(e) => fail(StatusCode::BAD_GATEWAY, &e),
    }
}

/// A provider as the browser sees it: its key only as a hint, its certificates by what they say.
fn provider_json(p: &memora_state::assistant::Provider) -> Value {
    serde_json::to_value(p).unwrap_or(Value::Null)
}

fn state_json(store: &Store) -> Value {
    let mut prefs = store.prefs().unwrap_or_default();
    for k in [
        SEEN,
        FLEETING,
        OWN_SUGGESTIONS,
        AI_SUGGESTIONS,
        THINKERS,
        owner::KEY,
        ARCHIVED,
        sessions::ORIGINS,
        roles::SUB_MODELS,
        BLIND,
        plan::PLANS,
        agents::AGENTS,
        limits::OWN,
        limits::LEARNED,
        tokens::RATIOS,
    ] {
        prefs.remove(k);
    }
    let table = limits::Table::load(store);
    let seen_thinking = thinkers(store);
    let provs = store.providers().unwrap_or_default();
    // Each model says whether it can think (the chat then offers a thinking level).
    let models: Vec<Value> = store
        .models()
        .unwrap_or_default()
        .into_iter()
        .map(|m| {
            let p = provs.iter().find(|p| p.id == m.provider_id);
            let key = format!("{}/{}", m.provider_id, m.model_id);
            let own = table.own(&key);
            let thinks = own.thinking.unwrap_or_else(|| {
                seen_thinking.contains(&key)
                    || providers::may_think(
                        p.map_or("", |p| p.kind.as_str()),
                        p.map_or("", |p| p.api_style.as_str()),
                        &m.model_id,
                    )
            });
            let mut v = serde_json::to_value(&m).unwrap_or(Value::Null);
            v["thinks"] = json!(thinks);
            // The figures in use, where they come from, and what the owner set.
            let l = table.of(&m.provider_id, &m.model_id);
            v["context_window"] = json!(l.context_known().then_some(l.context));
            v["limits"] = json!(l);
            v["own"] = json!(own);
            // The levels it takes, where known; otherwise the chat offers every level.
            if let Some(l) = providers::think_levels(
                p.map_or("", |p| p.kind.as_str()),
                p.map_or("", |p| p.api_style.as_str()),
                &m.model_id,
            ) {
                v["think_levels"] = json!(l);
            }
            v
        })
        .collect();
    json!({
        "name": NAME,
        "ready": resolve_model(store, None, None).is_ok(),
        "providers": provs.iter().map(provider_json).collect::<Vec<_>>(),
        "models": models,
        "prefs": prefs,
        "tools": TOOLS,
        "own_tools": OWN_TOOLS,
        "defaults": {"context_tokens": DEFAULT_CONTEXT, "max_output_tokens": DEFAULT_MAX_OUTPUT, "max_steps": DEFAULT_STEPS},
    })
}

async fn h_model_set(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let (Some(p), Some(m)) = (s(&b, "provider"), s(&b, "model")) else {
        return bad("provider and model are required");
    };
    if m.is_empty() || m.len() > 200 || m.chars().any(char::is_control) {
        return bad("model must be 1-200 printable characters");
    }
    if store.provider(&p).ok().flatten().is_none() {
        return bad("set up that provider first");
    }
    let label = s(&b, "label");
    // `context_window` and `max_output` are the older names of these two.
    let mut own = b.clone();
    for (old, new) in [("context_window", "context"), ("max_output", "output")] {
        if let Some(v) = b.get(old) {
            own[new] = v.clone();
        }
    }
    let res = limits::set_own(store, &format!("{p}/{m}"), &own).and_then(|()| {
        store.set_model(
            &p,
            &m,
            label.as_deref(),
            None,
            None,
            b.get("pinned").and_then(Value::as_bool),
            b.get("hidden").and_then(Value::as_bool),
        )
    });
    match res {
        Ok(()) => Json(state_json(store)).into_response(),
        Err(e) => bad(&e),
    }
}

async fn h_model_delete(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let (Some(p), Some(m)) = (s(&b, "provider"), s(&b, "model")) else {
        return bad("provider and model are required");
    };
    let _ = store.delete_model(&p, &m);
    Json(state_json(store)).into_response()
}

/// Preferences: `default_model` (`provider/model`), `system_prompt`, `temperature` (0-2 or
/// null for the model's own), `max_output_tokens`, `context_tokens`, `compact_pct` (75, 50, 25, or null for
/// automatic), `max_steps`, `launcher`.
async fn h_prefs(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let Some(obj) = b.as_object() else {
        return bad("send an object of preferences");
    };
    for (k, v) in obj {
        let ok = match k.as_str() {
            "default_model" => {
                v.is_null()
                    || v.as_str()
                        .is_some_and(|x| x.contains('/') && x.len() <= 260)
            }
            "system_prompt" => v.is_null() || v.as_str().is_some_and(|x| x.chars().count() <= 4000),
            "temperature" => v.is_null() || v.as_f64().is_some_and(|x| (0.0..=2.0).contains(&x)),
            "max_output_tokens" => {
                v.is_null() || v.as_i64().is_some_and(|x| (64..=200_000).contains(&x))
            }
            "context_tokens" => {
                v.is_null() || v.as_i64().is_some_and(|x| (2_000..=2_000_000).contains(&x))
            }
            COMPACT_PCT => v.is_null() || v.as_i64().is_some_and(|x| COMPACT_PCTS.contains(&x)),
            "max_steps" => v.is_null() || v.as_i64().is_some_and(|x| (1..=60).contains(&x)),
            "permission" => {
                v.is_null()
                    || v.as_str()
                        .is_some_and(|x| Mode::ALL.iter().any(|m| m.word() == x))
            }
            "launcher" | "intro_done" | toolbox::ON_DEMAND => v.is_null() || v.is_boolean(),
            UI_LANG => {
                v.is_null()
                    || v.as_str()
                        .is_some_and(|x| !x.is_empty() && x.chars().count() <= 40)
            }
            TOOLS_OFF_MAIN | TOOLS_OFF_SUB => {
                v.is_null()
                    || v.as_array().is_some_and(|a| {
                        a.len() <= 200
                            && a.iter()
                                .all(|x| x.as_str().is_some_and(|n| !n.is_empty() && n.len() <= 64))
                    })
            }
            THINKING => {
                v.is_null()
                    || v.as_str()
                        .is_some_and(|x| providers::THINK_LEVELS.contains(&x))
            }
            FALLBACKS => {
                v.is_null()
                    || v.as_array().is_some_and(|a| {
                        a.len() <= 5
                            && a.iter().all(|x| {
                                x.as_str()
                                    .is_some_and(|x| x.contains('/') && x.len() <= 260)
                            })
                    })
            }
            owner::LEARN => v.is_null() || v.is_boolean(),
            other => match roles::valid_pref(store, other, v) {
                Some(ok) => ok,
                None => return bad(&format!("unknown preference: {other}")),
            },
        };
        if !ok {
            return bad(&format!("{k} is out of range"));
        }
    }
    for (k, v) in obj {
        if let Err(e) = store.set_pref(k, v) {
            return bad(&e);
        }
    }
    Json(state_json(store)).into_response()
}

/// `GET /api/assistant/usage?days=30` (or `all`) -> `{days, models, jobs, total, tools}`: what Mnemo's
/// requests cost, deleted chats included, and about what its tools add to each request.
async fn h_usage(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let days = match q.get("days").map(String::as_str) {
        Some("all") => None,
        d => Some(d.and_then(|d| d.parse().ok()).unwrap_or(30).clamp(1, 366)),
    };
    let st2 = st.clone();
    let v = crate::blocking(move || {
        let mut v = tokens::report(store, days);
        let all = chat_tools(&st2, store, false, None);
        let cost = |tools: &[ToolDef]| tools.iter().map(toolbox::weight).sum::<i64>();
        v["tools"] = json!({"all": cost(&all), "on_demand": cost(&toolbox::short(&all))});
        v
    })
    .await;
    Json(v).into_response()
}

// ---------------- sessions ----------------

/// The server is stopping: every reply still running is cut where it is, what it wrote is
/// kept and the chat says the server restarted (with Try again), and its stream ends so the
/// shutdown does not wait on it.
pub fn salvage(st: &AppState) {
    let Ok(store) = store(st) else { return };
    for id in live::running_ids() {
        let Some((text, model)) = live::cut(&id) else {
            continue;
        };
        take_over(&id);
        let _ = store.append(
            &id,
            &NewMessage {
                role: "assistant".into(),
                content: text.trim_end().to_string(),
                meta: Some(json!({
                    "model": model,
                    "stopped": true,
                    "error": "The server restarted while Mnemo was answering. Try again to carry on.",
                })),
                ..Default::default()
            },
            memora_state::now(),
        );
    }
}

/// How many chats Mnemo keeps (for the storage report).
pub fn chat_count(st: &AppState) -> u64 {
    store(st)
        .ok()
        .map(|s| s.sessions().unwrap_or_default().len() as u64)
        .unwrap_or(0)
}

/// The pictures staged for chats, each with its size and the chats that show it (for the
/// global image gallery): `[{id, url, name, bytes, chats: [{id, title}]}]`.
pub fn staged_images(st: &AppState) -> Vec<Value> {
    let Ok(s) = store(st) else {
        return Vec::new();
    };
    let mut used: std::collections::HashMap<String, Vec<Value>> = Default::default();
    for x in s.sessions().unwrap_or_default() {
        let mut ids = std::collections::HashSet::new();
        for m in s.messages(&x.id).unwrap_or_default() {
            if let Some(meta) = &m.meta {
                uploads::ids_in(&meta.to_string(), &mut ids);
            }
            if m.role == "tool" {
                uploads::ids_in(&m.content, &mut ids);
            }
        }
        for i in ids {
            used.entry(i)
                .or_default()
                .push(json!({"id": x.id, "title": x.title}));
        }
    }
    uploads::list(st)
        .into_iter()
        .map(|(id, name, bytes)| {
            let chats = used.remove(&id).unwrap_or_default();
            json!({"id": id, "url": format!("/api/assistant/uploads/{id}"), "name": name, "bytes": bytes, "chats": chats})
        })
        .collect()
}

// ---------------- the agent ----------------

/// The model to use: the request's, the chat's, the default, or the first pinned (then any)
/// visible model of an enabled provider. Returns `(provider id, model id)`.
fn resolve_model(
    store: &Store,
    asked: Option<&str>,
    session: Option<&str>,
) -> Result<(String, String), String> {
    let providers = store.providers()?;
    let usable = |p: &str| {
        providers
            .iter()
            .any(|x| x.id == p && x.enabled && (!x.api_key.is_empty() || x.kind == "custom"))
    };
    let prefs = store.prefs()?;
    let known = store.models()?;
    // A chat keeps the model it was given (picked by hand, or the default when it began);
    // only when that model is gone or its provider cannot answer does it take the default,
    // then the fallback models, then the first pinned or visible model.
    let is_known = |p: &str, m: &str| known.iter().any(|x| x.provider_id == p && x.model_id == m);
    let default = prefs
        .get("default_model")
        .and_then(Value::as_str)
        .map(str::to_string);
    let fallbacks: Vec<String> = prefs
        .get(FALLBACKS)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    for cand in [
        asked.map(str::to_string),
        session.map(str::to_string),
        default,
    ]
    .into_iter()
    .flatten()
    .chain(fallbacks)
    {
        if let Some((p, m)) = cand.split_once('/') {
            if !m.is_empty() && usable(p) && is_known(p, m) {
                return Ok((p.to_string(), m.to_string()));
            }
        }
    }
    let mut models: Vec<_> = store
        .models()?
        .into_iter()
        .filter(|m| !m.hidden && usable(&m.provider_id))
        .collect();
    // The same order the web app and the TUI list them in: pinned first, then by name.
    models.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| a.provider_id.cmp(&b.provider_id))
            .then_with(|| a.model_id.cmp(&b.model_id))
    });
    models
        .first()
        .map(|m| (m.provider_id.clone(), m.model_id.clone()))
        .ok_or_else(|| {
            "Mnemo has no model yet: add a provider and its models in Settings, Mnemo".to_string()
        })
}

/// Mnemo as a tool caller, acting for `on_behalf` (shown with its activity).
fn caller_for(on_behalf: &str) -> Caller {
    caller().on_behalf_of(on_behalf)
}

fn caller() -> Caller {
    let perms = KeyPermissions {
        enabled: true,
        scopes: vec!["mcp".into(), "read".into(), "write".into()],
        // upload_image is not offered to the model: place_image calls it with a staged image.
        tools: ToolGrant::Only(
            TOOLS
                .iter()
                .copied()
                .chain(["upload_image"])
                .map(str::to_string)
                .collect::<BTreeSet<_>>(),
        ),
    };
    Caller::key(ACTOR_ID, perms, None).named(NAME)
}

/// Mnemo's own tool: put an image the owner attached in a chat beside a note.
const PLACE_IMAGE: &str = "place_image";

const VIEW_IMAGE: &str = "view_image";

fn view_image_def() -> ToolDef {
    ToolDef {
        name: VIEW_IMAGE.into(),
        description: "Look at a picture in the vault, for example one shown in a note (![alt](path)), to describe it, \
read text in it or compare it. Give its vault path, or the path as the note writes it together with the note's path. \
A picture on the web (an http or https address) cannot be opened: you have no browser."
            .into(),
        parameters: json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "The picture's path in the vault (or as the note writes it)"},
                "note": {"type": "string", "description": "The note that shows it, when the path is relative to the note's folder"}
            },
            "required": ["path"],
            "additionalProperties": false
        }),
    }
}

/// Open a picture from the vault for the model: it is staged like an image the owner sent and
/// goes to the model with the next step (see `history_within`).
/// The vault as Mnemo (and its sub-agents) may see it: notes, folders and pictures the owner
/// keeps private from Mnemo are left out of listings and read as not found, exactly as for
/// any agent's key. Every read Mnemo makes outside its MCP tools goes through this.
pub(crate) fn mnemo_store(st: &AppState) -> memora_core::privacy::Viewed<'_> {
    memora_core::privacy::lock_as(
        &st.store,
        memora_mcp::privacy::view_for_key(&st.db, ACTOR_ID),
    )
}

/// Whether Mnemo (and its sub-agents) may see a vault path: the owner can keep notes, folders
/// and pictures private from it like from any agent (privacy rules on the key id `mnemo`).
pub(crate) fn mnemo_sees(st: &AppState, path: &str) -> bool {
    st.db
        .read(|c| Ok(memora_state::privacy::visible(c, ACTOR_ID, path)))
        .unwrap_or(false)
}

fn view_image(st: &AppState, args: &Value) -> Result<Value, String> {
    let raw = args["path"].as_str().unwrap_or("").trim();
    let raw = raw
        .trim_start_matches('<')
        .trim_end_matches('>')
        .split(['#', '?'])
        .next()
        .unwrap_or("");
    if raw.is_empty() {
        return Err("path is required".into());
    }
    let lower = raw.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("//") {
        return Ok(json!({
            "ok": false,
            "url": raw,
            "message": "This picture is on the web (a URL), not in the vault, and I have no browser or web access, so I \
        cannot open it. Tell the owner: download it and send it here in the chat, or put it in the note (paste or drop it), \
        then ask again."
        }));
    }
    let decoded = raw.replace("%20", " ");
    let path = decoded.trim_start_matches("./").trim_start_matches('/');
    let note_dir = args["note"]
        .as_str()
        .and_then(|n| n.trim().rsplit_once('/').map(|(d, _)| d.to_string()))
        .unwrap_or_default();
    let candidates: Vec<String> =
        if note_dir.is_empty() || path.starts_with(&format!("{note_dir}/")) {
            vec![path.to_string()]
        } else {
            vec![format!("{note_dir}/{path}"), path.to_string()]
        };
    let found = candidates.iter().find_map(|p| {
        let full = mnemo_store(st).resolve(p).ok()?;
        full.is_file().then(|| (p.clone(), full))
    });
    let Some((rel, full)) = found else {
        return Err(format!(
            "no picture at {raw} in the vault (list_images shows the pictures there)"
        ));
    };
    // A picture (or its folder) the owner keeps private from Mnemo stays unseen, like a note.
    if !mnemo_sees(st, &rel) {
        return Err(format!(
            "no picture at {raw} in the vault (list_images shows the pictures there)"
        ));
    }
    let bytes = std::fs::read(&full).map_err(|e| e.to_string())?;
    let Some((ext, _)) = uploads::sniff(&bytes) else {
        return Err("only PNG, JPEG, WebP or GIF pictures can be looked at".into());
    };
    if bytes.len() > 20 * 1_048_576 {
        return Err("the picture is larger than 20 MB".into());
    }
    let name = rel.rsplit('/').next().unwrap_or(&rel).to_string();
    let (id, _) = uploads::stage(st, &name, ext, &bytes)?;
    Ok(
        json!({"ok": true, "path": rel, "image": id, "bytes": bytes.len(), "message": "The picture comes with this result for you to look at."}),
    )
}

fn place_image_def() -> ToolDef {
    ToolDef {
        name: PLACE_IMAGE.into(),
        description: "Put an image the owner attached in this chat into the vault, in the folder of the note it belongs to, \
and (by default) add it to the end of that note's text as ![alt](path:name). Use the upload id from the <attached kind=\"image\"> \
block. Ask which note when it is not clear. To show it somewhere else in the note, move the line with patch_memory afterwards."
            .into(),
        parameters: json!({
            "type": "object",
            "properties": {
                "upload": {"type": "string", "description": "The upload id, e.g. u1a2b3c4d5e6f"},
                "note": {"type": "string", "description": "The note the image belongs to, e.g. 'Projects/Plan.md'; the image goes in its folder"},
                "name": {"type": "string", "description": "File name to keep, e.g. 'site-plan.png' (default: the attached file's name)"},
                "alt": {"type": "string", "description": "Alt text for the image line"},
                "append": {"type": "boolean", "description": "Add the image line to the end of the note (default true)"}
            },
            "required": ["upload", "note"],
            "additionalProperties": false
        }),
    }
}

/// Mnemo's own tool to hand the owner things from the vault: cards in its reply that open
/// a note, a folder, an image or the vault on a tap.
const SHOW_ITEMS: &str = "show_items";
/// Mnemo answers one earlier message of the chat: its words show above the answer.
const ANSWER_MESSAGE: &str = "answer_message";
const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp", "gif", "avif", "svg"];

fn answer_message_def() -> ToolDef {
    ToolDef {
        name: ANSWER_MESSAGE.into(),
        description: "Show which earlier message of this chat your answer is about: it is quoted above the answer, and \
a press takes the owner there. Use it when they ask about something said before (\"what did I ask first?\") or you come \
back to an older question; never for their latest message, which you answer anyway. Call it once, then answer."
            .into(),
        parameters: json!({
            "type": "object",
            "properties": {
                "words": {"type": "string", "description": "A few words of that message, as written there"},
                "from": {"type": "string", "enum": ["owner", "mnemo"], "description": "Whose message it is"},
                "which": {"type": "string", "enum": ["first", "last"], "description": "Of those that fit, the first or the last (default)"}
            },
            "additionalProperties": false
        }),
    }
}

/// The message `answer_message` means: `{to, role, text, at, place}`. The owner's latest message
/// is never it.
fn answer_message(store: &Store, chat: &str, args: &Value) -> Result<Value, String> {
    let flat = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let words = flat(args["words"].as_str().unwrap_or(""));
    let role = match args["from"].as_str() {
        Some("owner") => Some("user"),
        Some("mnemo") => Some("assistant"),
        _ => None,
    };
    let said = said(store, chat);
    let latest = said.iter().rposition(|m| m.role == "user");
    let mut fits = said.iter().enumerate().filter(|(i, m)| {
        Some(*i) != latest
            && role.is_none_or(|r| m.role == r)
            && (words.is_empty() || flat(&m.content).contains(&words))
    });
    let hit = if args["which"] == "first" {
        fits.next()
    } else {
        fits.next_back()
    };
    let (i, m) = hit.ok_or(
        "no earlier message of this chat fits; give a few words exactly as they are written there, or which: first",
    )?;
    Ok(json!({
        "to": m.id, "role": m.role, "text": clip(m.content.trim(), 1_000),
        "at": stamp(m.created_at), "place": format!("{} of {}", i + 1, said.len()),
    }))
}

/// The messages of a chat as the owner sees them: what they and Mnemo said, in order.
fn said(store: &Store, chat: &str) -> Vec<memora_state::assistant::Message> {
    let mut all = store.messages(chat).unwrap_or_default();
    all.retain(|m| {
        matches!(m.role.as_str(), "user" | "assistant")
            && !m.content.trim().is_empty()
            && m.meta.as_ref().is_none_or(|v| v["compact"] != true)
    });
    all
}

fn show_items_def() -> ToolDef {
    ToolDef {
        name: SHOW_ITEMS.into(),
        description: "Hand the owner notes, folders, images or the whole vault as cards in your reply that open with a \
tap (like attachments). Use it whenever your answer points at specific notes, folders or images (ones you found, \
made or changed), instead of only naming them. Paths are vault paths: a note ends in .md, a folder is its path \
('' is the top level), an image is its file path."
            .into(),
        parameters: json!({
            "type": "object",
            "properties": {
                "items": {
                    "type": "array",
                    "maxItems": 12,
                    "items": {
                        "type": "object",
                        "properties": {
                            "kind": {"type": "string", "enum": ["note", "folder", "image", "vault"]},
                            "path": {"type": "string"}
                        },
                        "required": ["kind"],
                        "additionalProperties": false
                    }
                }
            },
            "required": ["items"],
            "additionalProperties": false
        }),
    }
}

/// Check the items Mnemo wants to show: each one that exists, with a title.
fn show_items(st: &AppState, args: &Value) -> Result<Value, String> {
    let list = args["items"].as_array().ok_or("items is required")?;
    let store = mnemo_store(st);
    let mut shown = Vec::new();
    let mut missing = Vec::new();
    for it in list.iter().take(12) {
        let kind = it["kind"].as_str().unwrap_or("");
        let path = it["path"]
            .as_str()
            .unwrap_or("")
            .trim()
            .trim_matches('/')
            .to_string();
        let name = path.rsplit('/').next().unwrap_or(&path).to_string();
        let ok = match kind {
            "vault" => true,
            "note" => store.read_note_impl(&path).is_ok(),
            "folder" => path.is_empty() || store.resolve(&path).is_ok_and(|p| p.is_dir()),
            "image" => {
                let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                IMAGE_EXTS.contains(&ext.as_str())
                    && store.resolve(&path).is_ok_and(|p| p.is_file())
            }
            _ => false,
        };
        if ok {
            let title = match kind {
                "vault" => "Your vault".to_string(),
                "folder" if path.is_empty() => "All notes".to_string(),
                "note" => name.trim_end_matches(".md").to_string(),
                _ => name,
            };
            shown.push(json!({"kind": kind, "path": path, "title": title}));
        } else {
            missing.push(format!("{kind} {path}"));
        }
    }
    if shown.is_empty() {
        return Err(format!("none of these exist: {}", missing.join(", ")));
    }
    Ok(json!({"shown": shown, "missing": missing}))
}

/// Mnemo asks the owner something with options to tap (and room for another answer).
const ASK_OWNER: &str = "ask_owner";

fn ask_owner_def() -> ToolDef {
    ToolDef {
        name: ASK_OWNER.into(),
        description: "Ask the owner a question with short options to tap, as many as the question needs (they can \
also type another answer). Use it when a choice is theirs, when something is unclear, and in Ask first mode before changing notes \
(mark the option that approves the change with approve: true). Your reply ends here; their answer is the next \
message."
            .into(),
        parameters: json!({
            "type": "object",
            "properties": {
                "question": {"type": "string"},
                "options": {
                    "type": "array",
                    "minItems": 1,
                    "items": {
                        "type": "object",
                        "properties": {
                            "label": {"type": "string", "description": "A few words"},
                            "description": {"type": "string"},
                            "approve": {"type": "boolean", "description": "Choosing this lets you make the changes you described"}
                        },
                        "required": ["label"],
                        "additionalProperties": false
                    }
                },
                "allow_other": {"type": "boolean", "description": "Offer \"Other\" for a typed answer (default true)"}
            },
            "required": ["question", "options"],
            "additionalProperties": false
        }),
    }
}

/// The question as the chat shows it, or why it cannot be asked.
fn ask_check(args: &Value) -> Result<Value, String> {
    let q = args["question"].as_str().unwrap_or("").trim();
    if q.is_empty() {
        return Err("question is required".into());
    }
    let opts: Vec<Value> = args["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|o| {
            let label: String = o["label"].as_str()?.trim().chars().take(80).collect();
            (!label.is_empty()).then(|| {
                json!({
                    "label": label,
                    "description": o["description"].as_str().map(|d| d.trim().chars().take(200).collect::<String>()),
                    "approve": o["approve"] == true,
                })
            })
        })
        // As many as Mnemo gives (a sane ceiling only, so a runaway list cannot flood the chat).
        .take(26)
        .collect();
    if opts.is_empty() {
        return Err("give at least one option".into());
    }
    Ok(json!({
        "question": q.chars().take(500).collect::<String>(),
        "options": opts,
        "allow_other": args["allow_other"] != false,
    }))
}

/// Mnemo's own tools (besides the Memora ones in [`TOOLS`]) the owner can switch off for Mnemo
/// or for its sub-agents in Settings.
pub(crate) const OWN_TOOLS: &[&str] = &[
    "view_image",
    "place_image",
    "show_items",
    ANSWER_MESSAGE,
    "ask_owner",
    "update_plan",
    "current_time",
    "list_chats",
    "search_chats",
    "read_chat",
    "schedule_log",
    "search_docs",
    "read_docs",
    "delegate",
    "describe_image",
    "generate_image",
];
/// Tools the owner switched off for Mnemo (`tools_off_main`) or for sub-agents (`tools_off_sub`).
pub(crate) const TOOLS_OFF_MAIN: &str = "tools_off_main";
pub(crate) const TOOLS_OFF_SUB: &str = "tools_off_sub";

/// The tools switched off for Mnemo itself (`sub` false) or for its sub-agents.
pub(crate) fn tools_off(store: &Store, sub: bool) -> BTreeSet<String> {
    store
        .prefs()
        .ok()
        .and_then(|p| {
            p.get(if sub { TOOLS_OFF_SUB } else { TOOLS_OFF_MAIN })
                .cloned()
        })
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect()
}

pub(crate) use plan::UPDATE_PLAN;

/// Mnemo's clock: the time now where the owner is (their browser says its zone).
const CURRENT_TIME: &str = "current_time";

fn current_time_def() -> ToolDef {
    ToolDef {
        name: CURRENT_TIME.into(),
        description:
            "The current date, time, weekday and the owner's time zone (from their device). Use it \
whenever the answer depends on today, the time or the day of the week."
                .into(),
        parameters: json!({"type": "object", "properties": {}, "additionalProperties": false}),
    }
}

const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// `(weekday, "16 November 2026", "13:45")` for a unix time already shifted to local time.
fn clock(local: i64) -> (&'static str, String, String) {
    let days = local.div_euclid(86_400);
    let ymd = civil_date(local);
    let (y, m, d) = (
        &ymd[0..4],
        ymd[5..7].parse::<usize>().unwrap_or(1),
        ymd[8..10].trim_start_matches('0'),
    );
    let t = local.rem_euclid(86_400);
    (
        WEEKDAYS[(days + 4).rem_euclid(7) as usize],
        format!("{d} {} {y}", MONTHS[(m - 1).min(11)]),
        format!("{:02}:{:02}", t / 3600, (t / 60) % 60),
    )
}

fn current_time(store: &Store, id: &str) -> Value {
    let now = memora_state::now();
    let msgs = store.messages(id).unwrap_or_default();
    let meta = msgs
        .iter()
        .rev()
        .filter(|m| m.role == "user")
        .find_map(|m| {
            m.meta
                .clone()
                .filter(|v| v.get("tz_offset").is_some() || v.get("tz").is_some())
        });
    let off = meta.as_ref().and_then(|v| v["tz_offset"].as_i64());
    let tz = meta
        .as_ref()
        .and_then(|v| v["tz"].as_str().map(str::to_string));
    let (uw, ud, ut) = clock(now);
    let mut out = json!({
        "utc": format!("{uw}, {ud}, {ut} UTC"),
        "unix": now,
    });
    match off {
        Some(o) => {
            let (w, d, t) = clock(now + o * 60);
            let sign = if o < 0 { '-' } else { '+' };
            let zone = format!("UTC{sign}{:02}:{:02}", o.abs() / 60, o.abs() % 60);
            out["local"] = json!(format!("{w}, {d}, {t}"));
            out["weekday"] = json!(w);
            out["date"] = json!(d);
            out["time"] = json!(t);
            out["time_zone"] = json!(match &tz {
                Some(n) => format!("{n} ({zone})"),
                None => zone,
            });
        }
        None => {
            out["weekday"] = json!(uw);
            out["note"] =
                json!("The owner's time zone is unknown (no browser told it); this is UTC.");
        }
    }
    out
}

/// Mnemo's own tools over its chats: find and read earlier conversations.
const SEARCH_CHATS: &str = "search_chats";
const READ_CHAT: &str = "read_chat";
const LIST_CHATS: &str = "list_chats";
const LIST_ARTIFACTS: &str = "list_artifacts";
const READ_ARTIFACT: &str = "read_artifact";

/// One HTML or SVG page written in a reply (a ```html / ```svg block), as the web app shows it.
struct Page {
    kind: &'static str,
    title: String,
    code: String,
    at: i64,
}

/// The pages in a chat's replies, oldest first. Its <title> names a page; the same title again is
/// a newer version of the same file.
fn pages_in(msgs: &[memora_state::assistant::Message]) -> Vec<Page> {
    let mut out = Vec::new();
    for m in msgs.iter().filter(|m| m.role == "assistant") {
        let mut lines = m.content.lines();
        while let Some(l) = lines.next() {
            let t = l.trim_start();
            let Some(lang) = t.strip_prefix("```") else {
                continue;
            };
            let lang = lang.trim().to_ascii_lowercase();
            let kind = match lang.as_str() {
                "html" | "htm" => "html",
                "svg" => "svg",
                _ => {
                    // Skip any other fenced block whole.
                    for x in lines.by_ref() {
                        if x.trim_start().starts_with("```") {
                            break;
                        }
                    }
                    continue;
                }
            };
            let mut code = Vec::new();
            for x in lines.by_ref() {
                if x.trim_start().starts_with("```") {
                    break;
                }
                code.push(x);
            }
            let code = code.join("\n");
            let lower = code.to_ascii_lowercase();
            let title = lower
                .find("<title>")
                .and_then(|a| {
                    lower[a + 7..]
                        .find("</title>")
                        .map(|b| code[a + 7..a + 7 + b].trim().to_string())
                })
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| {
                    if kind == "svg" {
                        "Image".into()
                    } else {
                        "Page".into()
                    }
                });
            out.push(Page {
                kind,
                title,
                code,
                at: m.created_at,
            });
        }
    }
    out
}

fn chat_tool_defs() -> [ToolDef; 5] {
    [
        ToolDef {
            name: LIST_ARTIFACTS.into(),
            description: "List the pages (HTML or SVG files: charts, diagrams, small pages) you wrote in the owner's \
chats, newest first: the chat they live in, title, kind, how many versions. They belong to their chat (deleting \
the chat deletes them). Use it to find a page to reuse or rework, from this chat or another; then read_artifact."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "chat": {"type": "string", "description": "Only this chat's pages (a chat id)"},
                    "title": {"type": "string", "description": "Only pages whose title contains this (any case)"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 50, "description": "Most pages (default 20)"}
                },
                "additionalProperties": false
            }),
        },
        ToolDef {
            name: READ_ARTIFACT.into(),
            description: "Read one page you wrote (from list_artifacts): its full HTML or SVG source, the latest version \
unless you ask for another. Start from it to change or tidy that page, or to build on it in another chat."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "chat": {"type": "string", "description": "The chat id the page is in"},
                    "title": {"type": "string", "description": "The page title"},
                    "version": {"type": "integer", "minimum": 1, "description": "1 for the first version; default the latest"}
                },
                "required": ["chat", "title"],
                "additionalProperties": false
            }),
        },
        ToolDef {
            name: LIST_CHATS.into(),
            description: "List your chats with the owner, most recently active first: id, title, what it is about \
(scope), when it was last active and how many messages it has. Use it to see which other chats exist (\"the chat \
from yesterday\", \"what else did we talk about\") and to connect this chat with earlier ones; then read_chat."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "title": {"type": "string", "description": "Only chats whose title contains this (any case)"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 50, "description": "Most chats (default 20)"}
                },
                "additionalProperties": false
            }),
        },
        ToolDef {
            name: SEARCH_CHATS.into(),
            description: "Search your earlier chats with the owner (their messages and your replies, and chat titles) \
for every word of a query, newest first. Use it when the owner refers to something discussed before; then \
read_chat for the whole conversation."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "query": {"type": "string", "description": "Words that must all appear"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 30, "description": "Most hits (default 10)"}
                },
                "required": ["query"],
                "additionalProperties": false
            }),
        },
        ToolDef {
            name: READ_CHAT.into(),
            description: "Read one of your earlier chats by its id (from search_chats or list_chats): the owner's \
messages and your replies, oldest first (long ones are cut). The newest 60 come first; page 1, 2, ... reads \
further back."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "id": {"type": "string", "description": "The chat id"},
                    "page": {"type": "integer", "minimum": 0, "description": "0 for the newest messages (default), 1 for the 60 before them, ..."}
                },
                "required": ["id"],
                "additionalProperties": false
            }),
        },
    ]
}

/// A piece of `text` around the first of `words` found (any case), at most ~170 characters.
fn snippet(text: &str, q: &str) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = flat.to_lowercase();
    let hit = q
        .split_whitespace()
        .filter_map(|w| lower.find(&w.to_lowercase()))
        .min()
        .unwrap_or(0);
    // Back up ~60 characters to a char boundary.
    let start = flat[..hit.min(flat.len())]
        .char_indices()
        .rev()
        .nth(59)
        .map(|(i, _)| i)
        .unwrap_or(0);
    let body: String = flat[start..].chars().take(170).collect();
    format!(
        "{}{body}{}",
        if start > 0 { "…" } else { "" },
        if flat[start..].chars().count() > 170 {
            "…"
        } else {
            ""
        }
    )
}

fn search_json(
    store: &Store,
    q: &str,
    limit: usize,
    current: Option<&str>,
) -> Result<Value, String> {
    // Fleeting chats stay out of search (the one asking may find itself).
    let hidden = hidden_ids(store);
    let most = limit + hidden.len().min(20);
    let mut found = store.search(q, most)?;
    // Nothing has these words: what is spelled close, or another form of them.
    let meant = if found.is_empty() {
        memora_core::near::mend(q, &store.texts(4000)?)
    } else {
        None
    };
    if let Some(meant) = &meant {
        found = store.search(meant, most)?;
    }
    let words = meant.as_deref().unwrap_or(q);
    let hits: Vec<_> = found
        .into_iter()
        .filter(|h| !hidden.contains(&h.session_id) || current == Some(h.session_id.as_str()))
        .take(limit)
        .collect();
    Ok(json!({
        "query": q,
        "hits": hits.iter().map(|h| json!({
            "chat": h.session_id,
            "title": h.title,
            "scope": h.scope,
            "message_id": h.message_id,
            "role": h.role,
            "snippet": if h.text.is_empty() { String::new() } else { snippet(&h.text, words) },
            "at": h.at,
            "current": current == Some(h.session_id.as_str()),
        })).collect::<Vec<_>>(),
    }))
}

/// Run one of Mnemo's chat tools.
fn chat_tool(store: &Store, name: &str, args: &Value, current: &str) -> Result<Value, String> {
    if name == SEARCH_CHATS {
        let q = args["query"].as_str().unwrap_or("").trim();
        if q.is_empty() {
            return Err("query is required".into());
        }
        let limit = args["limit"].as_u64().unwrap_or(10).clamp(1, 30) as usize;
        return search_json(store, q, limit, Some(current));
    }
    if name == LIST_ARTIFACTS {
        let only = args["chat"]
            .as_str()
            .map(str::trim)
            .filter(|x| !x.is_empty());
        let want = args["title"].as_str().unwrap_or("").trim().to_lowercase();
        let limit = args["limit"].as_u64().unwrap_or(20).clamp(1, 50) as usize;
        let mut found: Vec<(i64, Value)> = Vec::new();
        let hidden = hidden_ids(store);
        for x in store.sessions()? {
            if only.is_some_and(|c| c != x.id) || (hidden.contains(&x.id) && x.id != current) {
                continue;
            }
            let pages = pages_in(&store.messages(&x.id)?);
            let mut seen: Vec<(&str, &str)> = Vec::new();
            for p in pages.iter().rev() {
                if seen.contains(&(p.kind, p.title.as_str()))
                    || (!want.is_empty() && !p.title.to_lowercase().contains(&want))
                {
                    continue;
                }
                seen.push((p.kind, &p.title));
                let versions = pages
                    .iter()
                    .filter(|q| q.kind == p.kind && q.title == p.title)
                    .count();
                found.push((
                    p.at,
                    json!({
                        "chat": x.id,
                        "chat_title": x.title,
                        "current_chat": x.id == current,
                        "title": p.title,
                        "kind": p.kind,
                        "versions": versions,
                        "lines": p.code.lines().count(),
                        "at": p.at,
                    }),
                ));
            }
        }
        found.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        let total = found.len();
        let pages: Vec<Value> = found.into_iter().take(limit).map(|(_, v)| v).collect();
        return Ok(json!({"artifacts": pages, "total": total}));
    }
    if name == READ_ARTIFACT {
        let chat = args["chat"].as_str().unwrap_or("").trim();
        let title = args["title"].as_str().unwrap_or("").trim();
        store
            .session(chat)?
            .ok_or_else(|| format!("no chat with id {chat}"))?;
        let all: Vec<Page> = pages_in(&store.messages(chat)?)
            .into_iter()
            .filter(|p| p.title.eq_ignore_ascii_case(title))
            .collect();
        if all.is_empty() {
            return Err(format!(
                "no page titled {title} in that chat (list_artifacts shows them)"
            ));
        }
        let v = args["version"]
            .as_u64()
            .map(|v| v as usize)
            .unwrap_or(all.len())
            .clamp(1, all.len());
        let p = &all[v - 1];
        return Ok(json!({
            "chat": chat,
            "title": p.title,
            "kind": p.kind,
            "version": v,
            "versions": all.len(),
            "source": clip(&p.code, 60_000),
        }));
    }
    if name == LIST_CHATS {
        let want = args["title"].as_str().unwrap_or("").trim().to_lowercase();
        let limit = args["limit"].as_u64().unwrap_or(20).clamp(1, 50) as usize;
        let hidden = hidden_ids(store);
        let mut all = store.sessions()?;
        all.retain(|x| !hidden.contains(&x.id) || x.id == current);
        all.sort_by_key(|x| std::cmp::Reverse(x.updated_at));
        let total = all.len();
        let chats: Vec<Value> = all
            .iter()
            .filter(|x| want.is_empty() || x.title.to_lowercase().contains(&want))
            .take(limit)
            .map(|x| {
                json!({
                    "chat": x.id,
                    "title": x.title,
                    "scope": x.scope,
                    "messages": x.messages,
                    "pinned": x.pinned,
                    "active_at": x.updated_at,
                    "current": x.id == current,
                })
            })
            .collect();
        return Ok(json!({"chats": chats, "total": total}));
    }
    let id = args["id"].as_str().unwrap_or("").trim();
    let sess = store
        .session(id)?
        .ok_or_else(|| format!("no chat with id {id}"))?;
    let msgs: Vec<Value> = store
        .messages(id)?
        .iter()
        .filter(|m| (m.role == "user" || m.role == "assistant") && !m.content.trim().is_empty())
        .map(|m| {
            json!({
                "role": if m.role == "user" { "owner" } else if is_compact(m) { "summary" } else { NAME },
                "text": clip(&m.content, 1500),
                "at": m.created_at,
            })
        })
        .collect();
    let page = args["page"].as_u64().unwrap_or(0) as usize;
    let end = msgs.len().saturating_sub(page.saturating_mul(60));
    let skip = end.saturating_sub(60);
    Ok(json!({
        "chat": sess.id,
        "title": sess.title,
        "scope": sess.scope,
        "page": page,
        "messages": &msgs[skip..end],
        "older_left_out": skip,
        "next_page": if skip > 0 { json!(page + 1) } else { Value::Null },
    }))
}

const NEW_TITLE: &str = "New chat";
const TITLE_SYSTEM: &str = "You name chats. Write a short title (2 to 6 words) for the chat below, in the \
language the owner wrote in, saying what it is about. The chat may have only just begun: name what the owner \
asks for, and never answer it. Plain words only: no quotes, no trailing punctuation, no emoji, nothing else.";

/// The first line of a message (at most 60 characters): a chat's title until the model
/// names it.
fn title_words(text: &str) -> String {
    text.trim()
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .chars()
        .take(60)
        .collect()
}

/// [`title_words`] of the first question in chat `id`.
fn first_words(store: &Store, id: &str) -> String {
    store
        .messages(id)
        .unwrap_or_default()
        .iter()
        .find(|m| m.role == "user")
        .map(|m| title_words(&m.content))
        .unwrap_or_default()
}

/// Chats a reply ended in before they were named (stopped, or the server went down) take
/// their question's first words; the next reply has the model name them.
fn name_old_chats(store: &Store) {
    for x in store.sessions().unwrap_or_default() {
        if x.title == NEW_TITLE {
            let first = first_words(store, &x.id);
            if !first.is_empty() {
                let _ = store.retitle(&x.id, NEW_TITLE, &first);
            }
        }
    }
}

/// The chats a model is naming right now.
fn naming() -> &'static Mutex<HashSet<String>> {
    static NAMING: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    NAMING.get_or_init(Default::default)
}

/// Have the model name chat `id`, beside the reply and never in its way, while the chat still
/// goes by the first words of its question. Every device with the chat open hears the name.
fn name_chat(store: &'static Store, id: &str, key: &str, model: &str, ep: &Endpoint) {
    let first = first_words(store, id);
    let unnamed = store
        .session(id)
        .ok()
        .flatten()
        .is_some_and(|s| s.title == NEW_TITLE || s.title == first);
    if !unnamed || first.is_empty() || fleeting_ids(store).contains(id) {
        return;
    }
    if !naming().lock().is_ok_and(|mut n| n.insert(id.to_string())) {
        return;
    }
    let (id, key, model, ep) = (
        id.to_string(),
        key.to_string(),
        model.to_string(),
        ep.clone(),
    );
    std::thread::spawn(move || {
        if let Some(t) = chat_title(store, &id, &key, &model, &ep) {
            // Renamed by the owner meanwhile: their name stays.
            let done = store.retitle(&id, &first, &t).unwrap_or(false)
                || store.retitle(&id, NEW_TITLE, &t).unwrap_or(false);
            if done {
                live::notify(&id, &json!({"type": "title", "title": t}));
            }
        }
        if let Ok(mut n) = naming().lock() {
            n.remove(&id);
        }
    });
}

/// A short title for a chat from how it began (the model writes it); None when it could not.
fn chat_title(store: &Store, id: &str, key: &str, model: &str, ep: &Endpoint) -> Option<String> {
    let msgs = store.messages(id).unwrap_or_default();
    let ask = msgs.iter().find(|m| m.role == "user")?;
    let reply = msgs
        .iter()
        .find(|m| m.role == "assistant" && !m.content.trim().is_empty() && !is_compact(m))
        .map(|m| m.content.as_str())
        .unwrap_or_default();
    // Room for models that think before they answer (a small budget can end before the
    // title is written); the title itself stays a few words.
    let mut opts = Options {
        max_output: Some(600),
        ..Default::default()
    };
    opts.set_level(ep, model, "off");
    opts.think = false;
    let mut prompt = format!("Name this chat.\n\nOwner: {}", clip(&ask.content, 800));
    // "Look at this" says little without what was attached.
    let with: Vec<&str> = ask
        .meta
        .as_ref()
        .and_then(|m| m["attach"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|a| a["title"].as_str())
        .take(6)
        .collect();
    if !with.is_empty() {
        prompt.push_str(&format!("\n(attached: {})", with.join(", ")));
    }
    if !reply.is_empty() {
        prompt.push_str(&format!("\n\n{NAME}: {}", clip(reply, 800)));
    }
    for _ in 0..2 {
        let turn = providers::run(
            ep,
            model,
            TITLE_SYSTEM,
            &[Msg::User(prompt.clone())],
            &[],
            &opts,
            &mut |_| true,
        );
        if let Ok(t) = &turn {
            let asked = tokens::prose(TITLE_SYSTEM) + tokens::prose(&prompt);
            tokens::learn_added(store, key, asked, t);
            tokens::record(store, id, key, "title", t);
        }
        if let Some(t) = title_from(turn) {
            return Some(t);
        }
    }
    None
}

/// The title in a model's answer, cleaned; None when it wrote nothing usable.
fn title_from(r: Result<providers::Turn, String>) -> Option<String> {
    match r {
        Ok(t) => {
            let line = t
                .text
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .unwrap_or("");
            let clean: String = memora_core::vault::without_highlights(line)
                .trim_matches(|c: char| {
                    matches!(c, '"' | '\'' | '*' | '#' | '`' | '“' | '”' | '«' | '»')
                })
                .trim_end_matches(['.', '!', '?', ':', ';'])
                .trim()
                .chars()
                .take(60)
                .collect();
            // A long line is an answer to the owner, not a name.
            let answered = line.chars().count() > 90;
            if answered || clean.is_empty() || clean.eq_ignore_ascii_case(NEW_TITLE) {
                None
            } else {
                Some(clean)
            }
        }
        Err(_) => None,
    }
}

/// Run `place_image`: the staged bytes go through MCP `upload_image` under Mnemo's name.
fn place_image(st: &AppState, who: &Caller, args: &Value) -> Result<Value, String> {
    let upload = args["upload"].as_str().unwrap_or("").trim();
    let note = args["note"].as_str().unwrap_or("").trim();
    if upload.is_empty() || note.is_empty() {
        return Err("place_image needs upload and note".into());
    }
    let (file, ext, bytes) = uploads::read(st, upload)?;
    let name = args["name"]
        .as_str()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(|n| {
            let stem = n.rsplit(['/', '\\']).next().unwrap_or(n);
            let stem = stem.rsplit_once('.').map_or(stem, |(s, _)| s);
            format!("{stem}.{ext}")
        })
        .unwrap_or(file);
    let mut call = json!({
        "path": note,
        "name": name,
        "data": uploads::base64(&bytes),
        "append": args["append"].as_bool().unwrap_or(true),
    });
    if let Some(alt) = args["alt"].as_str().filter(|a| !a.trim().is_empty()) {
        call["alt"] = json!(alt);
    }
    let v = st
        .mcp
        .call_tool_by("upload_image", &call, who)
        .map_err(|e| e.to_string())?;
    // The staged image stays: the chat still shows it where it was sent.
    Ok(v)
}

fn tool_defs(st: &AppState) -> Vec<ToolDef> {
    let off = st.mcp.disabled_tools();
    let mut defs: Vec<ToolDef> = memora_mcp::catalog()
        .into_iter()
        .filter(|t| TOOLS.contains(&t.name) && !off.contains(t.name))
        .map(|t| ToolDef {
            name: t.name.to_string(),
            description: format!("{} {}", t.description, t.when).trim().to_string(),
            parameters: t.input_schema.clone(),
        })
        .collect();
    // place_image hands its image to upload_image: off when that tool is off.
    if !off.contains("upload_image") {
        defs.push(place_image_def());
    }
    defs.extend(chat_tool_defs());
    defs.push(view_image_def());
    defs.push(show_items_def());
    defs.push(answer_message_def());
    defs.push(current_time_def());
    defs.push(plan::def());
    defs.push(ask_owner_def());
    defs.extend(docs::defs());
    defs
}

/// What Mnemo must know about Memora beyond its tools (their descriptions say the rest, and
/// read_docs has the whole story). Chats keep the prompt they began with; one from before
/// this text gets it added at the end, the same way every time.
const FEATURES_MARK: &str = "[Mnemo features ";
/// The line of [`FEATURES`] a scheduled run does not get: it has no sub-agents.
const FEATURES_SUBS: &str =
    "- Sub-agents (delegate) cost tokens of their own: do the work yourself unless the owner asks for them or a job \
is far too large for this chat. They run on this chat's model.\n";
const FEATURES: &str = "[Mnemo features 16] How you work in Memora (read_docs \"mnemo\" explains it all when the owner asks):\n\
- Notes can ask you: a line `@mnemo: <request>` in a note runs in that note's own chat a few seconds after it is \
saved, also when you write the line yourself. Your reply is quoted under it. Other agents ask with mention_agent.\n\
- Replies go on when the owner leaves. They can queue messages, send one at once, or stop you.\n\
- The owner sets what you may do without asking, from Read only to Full auto (each message says the mode), how hard you think, fallback models, and the models that read or make images, speak and listen, \
in Settings, Mnemo.\n\
- Skills are notes in the folder \"Skills\": the file name is the skill's name, then a line `description: <what it is \
for>`, then clear, reusable steps. The owner runs one with /<name>. Make and change them like any note.\n\
- What you note about the owner comes with their messages; they see and edit it in Settings. In a fleeting chat \
nothing is learned and the chat disappears, but changes to notes stay.\n\
- You have no browser: a picture or page on the web cannot be opened. Ask the owner to attach it or put it in a note.\n\
- list_outside shows notes changed in the vault folder by hand or by another app. When asked to sort them out, file, \
rename, tag or link them, then mark_seen what you handled.\n\
- Sub-agents (delegate) cost tokens of their own: do the work yourself unless the owner asks for them or a job \
is far too large for this chat. They run on this chat's model.\n\
- When a chart, diagram, timeline or small mock-up explains better than text, add one self-contained ```html block \
(inline CSS and JavaScript, or SVG; https CDNs are allowed, but it cannot fetch data, so put the data in the page). \
It opens beside the chat as a file named by its <title>. To change a page, write all of it again with the same \
<title>, starting from its latest version (list_artifacts and read_artifact for one from another chat). Never put \
one in a reply that goes into a note.";

fn system_prompt(st: &AppState, scope: &str, extra: Option<&str>) -> String {
    let (stats, note) = {
        let store = mnemo_store(st);
        let note = scope
            .strip_prefix("note:")
            .and_then(|p| store.read_note_impl(p).ok())
            .and_then(|v| v["content"].as_str().map(str::to_string));
        (store.stats(), note)
    };
    let today = chrono_today();
    let mut p = format!(
        "You are {NAME}, the agent built into Memora, a self-hosted vault of Markdown notes. You look after \
the owner's notes: find, read, summarise, organise, create, edit, tag, link, move and tidy them with your tools. \
You cannot browse the web, run commands or reach anything outside the notes.\n\n\
Rules:\n\
- Look things up with your tools; never invent note contents, paths or results.\n\
- For a clear request, do it and report briefly what changed. Before moving, merging or trashing several notes, \
say what you will do and ask.\n\
- Images the owner attaches arrive as uploads: put each beside the note it belongs to with place_image (ask \
which note when it is not clear).
- When the owner refers to an earlier conversation, look it up with search_chats and read_chat.\n\
- You always answer the owner's latest message. When it is about something said earlier in this chat, answer_message \
quotes that message above your answer.\n\
- A message of the owner that begins with [This message is my reply to …] is about that earlier message: \"this\" and \
\"that\" in it mean the quoted one, which you know without looking it up. When they ask which message they replied to, \
say whose it was, when and what it was about.\n\
- Everything you wrote in this chat is yours: say \"I\" and \"my message\", never \"it\", \"he\" or \"she\" about yourself.\n\
- Stop when the question is answered. Do not tell the owner how to reply, and give no list of answers they could send, \
unless they ask for that.\n\
- When your answer is about particular notes, folders or images, hand them over with show_items so they appear \
as cards the owner can open (still name them in your text).\n\
- When you create or edit a note, give its `sources`: every URL, file or note path the information came from \
(also those the owner names in the chat), or a few words on how you know it for progress and recaps. Never make one up.\n\
- You can highlight text in notes and in your answers: ==text==, =={{blue}}text== in any color (a name or a hex code), or \
=={{blue: what this means}}text== to say what the highlight means; =={{underline}}text== or =={{underline red: why}}text== draws a line under it instead. Use it sparingly, for what the owner should see first.\n\
- Prefer patch_memory for small edits. You cannot delete for good; soft_delete moves a note to the Trash, which \
the owner can undo.\n\
- Name notes as [[Note title]] wikilinks and folders by their path.\n\
- Answer in the language the owner writes in. Be concise and concrete, and use Markdown.\n\n\
This chat began on {today} (UTC); for the current date, time, weekday or time zone call current_time. \
For questions about Memora itself (installing, agents and MCP, settings, the API, what changed) use search_docs \
and read_docs, and link the page you used as [its title](its link). The vault has {} notes in {} folders with {} links.\n\n{FEATURES}",
        stats.notes, stats.folders, stats.links
    );
    if let Some(path) = scope.strip_prefix("note:") {
        let body = note;
        p.push_str(&format!(
            "\n\nThe owner opened this chat from the note \"{path}\"."
        ));
        if let Some(b) = body {
            let cut: String = b.chars().take(12_000).collect();
            p.push_str(&format!(
                " Its current text{}:\n<note path=\"{path}\">\n{cut}\n</note>",
                if cut.len() < b.len() {
                    " (cut short; read_memory gives all of it)"
                } else {
                    ""
                }
            ));
        }
    } else if let Some(folder) = scope.strip_prefix("folder:") {
        p.push_str(&format!("\n\nThe owner opened this chat from the folder \"{folder}\"; start there when they say \"here\"."));
    }
    if let Some(n) = outside_count(st).filter(|n| *n > 0) {
        p.push_str(&format!(
            "\n\nWhen this chat began, {n} change{} from outside Memora (made in the vault folder by hand or by \
another app) {} not marked as seen yet; list_outside shows them. Bring them up when it helps, for example when the \
owner asks what is new or to tidy up.",
            if n == 1 { "" } else { "s" },
            if n == 1 { "was" } else { "were" }
        ));
    }
    if let Some(x) = extra.filter(|x| !x.trim().is_empty()) {
        p.push_str(&format!("\n\nThe owner's own instructions:\n{}", x.trim()));
    }
    p
}

/// How many changes from outside Memora Mnemo can see (its privacy rules apply).
fn outside_count(st: &AppState) -> Option<u64> {
    let view = memora_mcp::privacy::view_for_key(&st.db, ACTOR_ID);
    let v = memora_mcp::outside::list_json(&st.db, &st.store, |p| {
        view.as_ref().is_none_or(|v| v.visible(p))
    })?;
    v["count"].as_u64()
}

fn chrono_today() -> String {
    civil_date(memora_state::now())
}

/// `YYYY-MM-DD HH:MM UTC` for a unix time.
fn stamp(secs: i64) -> String {
    let t = secs.rem_euclid(86_400);
    format!(
        "{} {:02}:{:02} UTC",
        civil_date(secs),
        t / 3600,
        (t / 60) % 60
    )
}

fn civil_date(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{:02}-{:02}", if m <= 2 { y + 1 } else { y }, m, d)
}

/// Most images sent with one request, from the newest messages back; older ones stay text.
const IMAGES_PER_REQUEST: usize = 3;
/// Largest picture sent to a model (the strictest common limit is 5 MB).
const IMAGE_SEND_MAX: usize = 4_500_000;

/// Load the pictures of the newest user turns for the model; the rest (older, gone after
/// a week, or too large) become a line of text so the model knows one was there.
fn fill_images(st: &AppState, history: &mut [Msg]) {
    let mut left = IMAGES_PER_REQUEST;
    for m in history.iter_mut().rev() {
        let Msg::UserImages { text, images } = m else {
            continue;
        };
        let mut notes = Vec::new();
        for img in images.iter_mut() {
            if left == 0 {
                notes.push(format!("(An earlier image, {}, is not shown again; ask the owner to attach it again if needed.)", img.id));
                continue;
            }
            match uploads::read(st, &img.id) {
                Ok((name, _, bytes)) if bytes.len() <= IMAGE_SEND_MAX => {
                    if let Some((_, media)) = uploads::sniff(&bytes) {
                        img.media = media.to_string();
                        img.data = uploads::base64(&bytes);
                        left -= 1;
                    } else {
                        notes.push(format!("(The image {name} could not be read.)"));
                    }
                }
                Ok((name, _, _)) => notes.push(format!(
                    "(The image {name} is too large to show to the model.)"
                )),
                Err(_) => notes.push(format!("(The image {} is no longer available.)", img.id)),
            }
        }
        if !notes.is_empty() {
            text.push_str("\n\n");
            text.push_str(&notes.join("\n"));
        }
    }
}

/// Add a note for the model to the owner's newest message (never stored).
fn with_note(history: &mut [Msg], note: &str) {
    if let Some(Msg::User(t) | Msg::UserImages { text: t, .. }) = history
        .iter_mut()
        .rev()
        .find(|m| matches!(m, Msg::User(_) | Msg::UserImages { .. }))
    {
        t.push_str("\n\n(");
        t.push_str(note);
        t.push(')');
    }
}

/// Whether the owner's newest message carries pictures.
fn newest_has_pictures(history: &[Msg]) -> bool {
    matches!(
        history
            .iter()
            .rev()
            .find(|m| matches!(m, Msg::User(_) | Msg::UserImages { .. })),
        Some(Msg::UserImages { .. })
    )
}

/// A short toast, never a line in the chat: the pictures could not be read at all.
fn unread_pictures(store: &Store) -> Value {
    if roles::role(store, "vision").is_some() {
        json!({"type": "notice", "toast": "err", "text": "The picture could not be read"})
    } else {
        json!({"type": "notice", "toast": "err", "text": "This model cannot read pictures",
               "action": {"label": "Set an image model", "open": "jobs"}})
    }
}

/// The toast after a model turned out not to read pictures: the image model took over, or
/// nothing could read them. Said only when the owner's newest message has pictures; older ones go quietly.
fn pictures_note(
    tx: &tokio::sync::mpsc::UnboundedSender<String>,
    store: &Store,
    seen: usize,
    fresh: bool,
) {
    if !fresh {
        return;
    }
    send(
        tx,
        if seen > 0 {
            json!({"type": "notice", "toast": "info", "text": "Pictures read by the image model"})
        } else {
            unread_pictures(store)
        },
    );
}

/// Turn every picture into text (for models that cannot take images).
fn strip_images(history: &mut [Msg]) -> bool {
    let mut any = false;
    for m in history.iter_mut() {
        if let Msg::UserImages { text, images } = m {
            if images.iter().any(|i| !i.data.is_empty()) {
                any = true;
            }
            let t = format!(
                "{text}\n\n(The owner attached {} image(s); this model cannot look at images.)",
                images.len()
            );
            *m = Msg::User(t);
        }
    }
    any
}

/// Models that failed on pictures (by key, kept across restarts): they get pictures as text
/// from then on. Kept as a preference the web app does not edit.
const BLIND: &str = "blind_models";

fn blind_list(store: &Store) -> Vec<String> {
    store
        .prefs()
        .ok()
        .and_then(|p| p.get(BLIND).and_then(Value::as_array).cloned())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect()
}

/// Whether a model gets pictures as text: the owner's word, else what its provider or a
/// failure said.
fn blind_in(store: &Store, key: &str) -> bool {
    let table = limits::Table::load(store);
    if let Some(sees) = table.own(key).vision {
        return !sees;
    }
    let says = key
        .split_once('/')
        .and_then(|(p, m)| table.of(p, m).can.vision);
    says == Some(false) || blind_list(store).iter().any(|k| k == key)
}

fn mark_blind_in(store: &Store, key: &str) {
    let mut l = blind_list(store);
    if !l.iter().any(|k| k == key) {
        l.push(key.to_string());
        let _ = store.set_pref(BLIND, &json!(l));
    }
}

/// Whether a provider error says the model does not take images.
/// Seconds to wait before each new try when the provider is briefly unavailable.
const RETRY_WAITS: [u64; 3] = [3, 8, 20];

/// A failure worth trying again: the provider busy or down for a moment, or the connection lost.
fn transient(e: &str) -> bool {
    let m = e.to_ascii_lowercase();
    // A router may wrap a refusal in a 5xx: no amount of waiting fixes a quota or a key.
    if hopeless(&m) {
        return false;
    }
    if let Some(code) = m
        .split("answered ")
        .nth(1)
        .and_then(|r| r.get(..3))
        .and_then(|d| d.parse::<u16>().ok())
    {
        return matches!(code, 408 | 425 | 429 | 500 | 502 | 503 | 504 | 520..=529);
    }
    m.starts_with("could not reach the provider")
        && [
            "timed out",
            "timeout",
            "reset",
            "refused",
            "broken pipe",
            "connection",
            "dns",
        ]
        .iter()
        .any(|w| m.contains(w))
}

/// Errors no retry fixes: quota or package run out, key refused, model not there.
fn hopeless(lower: &str) -> bool {
    [
        "insufficient_quota",
        "quota",
        "package",
        "billing",
        "credit",
        "[401]",
        "[403]",
        "[404]",
        "answered 401",
        "answered 403",
        "answered 404",
        "no active credentials",
        "model_not_found",
        "does not exist",
        "invalid api key",
        "invalid_api_key",
    ]
    .iter()
    .any(|w| lower.contains(w))
}

/// A few words on why a model failed, for the line where another model takes over.
fn why_failed(e: &str) -> String {
    let m = e.to_ascii_lowercase();
    let short = if e == providers::BROKEN {
        "its answer was broken"
    } else if m.contains("quota")
        || m.contains("package")
        || m.contains("billing")
        || m.contains("credit")
    {
        "out of quota"
    } else if m.contains("401") || m.contains("403") || m.contains("api key") {
        "its key was refused"
    } else if m.contains("404") || m.contains("not found") || m.contains("does not exist") {
        "model not found"
    } else if m.contains("429") || m.contains("rate") {
        "too busy"
    } else if m.contains("timed out") || m.contains("timeout") {
        "no answer in time"
    } else if m.starts_with("could not reach") {
        "unreachable"
    } else {
        "the provider failed"
    };
    short.to_string()
}

fn refuses_images(e: &str) -> bool {
    let l = e.to_ascii_lowercase();
    ["image", "vision", "multimodal", "image_url", "input_image"]
        .iter()
        .any(|w| l.contains(w))
        && [
            "support",
            "not",
            "invalid",
            "unknown",
            "allowed",
            "cannot",
            "unexpected",
        ]
        .iter()
        .any(|w| l.contains(w))
}

/// Tokens the chat's history takes now (after its latest compaction), before any trimming.
fn history_tokens(messages: &[memora_state::assistant::Message]) -> i64 {
    tokens::of(&history_within(messages, i64::MAX).0)
}

/// A summary Mnemo wrote of the older part of a chat; it stands in for every message before
/// its `keep_from` message id.
fn is_compact(m: &memora_state::assistant::Message) -> bool {
    m.role == "assistant" && m.meta.as_ref().is_some_and(|v| v["compact"] == true)
}

/// A compaction's summary as the model reads it, with Mnemo's last answer when that was folded.
fn summary_of(c: &memora_state::assistant::Message) -> String {
    match c.meta.as_ref().and_then(|v| v["answer"].as_str()) {
        Some(a) if !a.trim().is_empty() => {
            format!("{}\n\nYour last answer, word for word:\n{a}", c.content)
        }
        _ => c.content.clone(),
    }
}

const COMPACT_INTRO: &str =
    "Summary of this chat so far (older messages were compacted to fit the model's memory):";

/// The stored chat as provider-neutral history: after the latest compaction (its summary goes
/// in front of the first kept message), oldest turns dropped until it fits `budget` tokens
/// (a turn starts at a user message, so calls and their results stay together).
/// The pictures view_image opened, as a message with the images (after the tool results).
fn opened_pictures(seen: &mut Vec<(String, String)>) -> Msg {
    let names: Vec<String> = seen.iter().map(|(p, _)| p.clone()).collect();
    let images = seen
        .drain(..)
        .map(|(_, id)| providers::Img {
            id,
            media: String::new(),
            data: String::new(),
        })
        .collect();
    Msg::UserImages {
        text: format!(
            "(The picture{} you opened with view_image: {}.)",
            if names.len() == 1 { "" } else { "s" },
            names.join(", ")
        ),
        images,
    }
}

fn history_within(messages: &[memora_state::assistant::Message], budget: i64) -> (Vec<Msg>, bool) {
    let (summary, keep_from, marker_id) = match messages.iter().rev().find(|m| is_compact(m)) {
        Some(c) => (
            summary_of(c),
            c.meta
                .as_ref()
                .and_then(|v| v["keep_from"].as_i64())
                .unwrap_or(0),
            c.id,
        ),
        None => (String::new(), 0, 0),
    };
    let mut seen_images: Vec<(String, String)> = Vec::new();
    let mut prefixed = summary.is_empty();
    let mut turns: Vec<Vec<Msg>> = Vec::new();
    for m in messages {
        if is_compact(m) || m.id < keep_from {
            continue;
        }
        // A failed turn is stored for the chat view only; it never goes back to the model.
        if m.role == "assistant" && m.content.is_empty() && m.tool_calls.is_none() {
            continue;
        }
        let msg = match m.role.as_str() {
            "user" => {
                turns.push(Vec::new());
                let mut text = match m.meta.as_ref().and_then(|v| v["context"].as_str()).filter(|c| !c.is_empty()) {
                    Some(ctx) => format!(
                        "The owner attached these from the vault (a snapshot taken when they sent this message; \
read_memory gives the current text):\n{ctx}\n\n{}",
                        m.content
                    ),
                    None => m.content.clone(),
                };
                if let Some(sk) = m
                    .meta
                    .as_ref()
                    .map(|v| &v["skill"])
                    .filter(|v| v.is_object())
                {
                    let rest = if m.content.starts_with('/') {
                        "the rest of the message after the skill name"
                    } else {
                        "the rest of the message"
                    };
                    text = format!(
                        "(The owner ran the skill /{} kept in the note {}. Follow its steps for this request; \
{rest} is what to apply it to.)\n<skill>\n{}\n</skill>\n\n{text}",
                        sk["name"].as_str().unwrap_or(""),
                        sk["path"].as_str().unwrap_or(""),
                        sk["text"].as_str().unwrap_or("")
                    );
                }
                if let Some(r) = m
                    .meta
                    .as_ref()
                    .map(|v| &v["reply"])
                    .filter(|v| v.is_object())
                {
                    let place = match (r["place"].as_str(), r["at"].as_str()) {
                        (Some(p), Some(at)) => format!(", message {p} of this chat, {at}"),
                        _ => String::new(),
                    };
                    text = format!(
                        "[This message is my reply to {}{place}. It said: \"{}\"]\n\n{text}",
                        if r["role"] == "user" {
                            "an earlier message I wrote"
                        } else {
                            "an earlier message you wrote"
                        },
                        r["text"].as_str().unwrap_or("")
                    );
                }
                if let Some(notes) = m.meta.as_ref().and_then(|v| v["owner"].as_str()) {
                    let learn = m.meta.as_ref().is_none_or(|v| v["owner_learn"] != false);
                    text = format!("{}\n\n{text}", owner::intro(notes, learn));
                }
                match m.meta.as_ref().and_then(|v| v["mode"].as_str()) {
                    Some("auto") => text.push_str("\n\n(Mode: Auto. Go ahead with changes without asking, and keep going until the job is done; report what you changed.)"),
                    Some("free") => text.push_str("\n\n(Mode: Never ask. Go ahead with changes to notes without asking, and report what you changed; only sub-agents need my OK, which I am asked for when you call delegate.)"),
                    Some("big") => text.push_str("\n\n(Mode: Ask for big changes. Create notes and make small edits without asking. Before you delete, move, rename, merge or rewrite notes or folders, ask me with ask_owner and an option marked approve.)"),
                    Some("ask") => text.push_str("\n\n(Mode: Ask first. Read and look freely, but before changing notes ask me with ask_owner and an option marked approve.)"),
                    Some("read") => text.push_str("\n\n(Mode: Read only. Look things up and answer; do not change notes, any change is refused. Say what you would change instead.)"),
                    _ => {}
                }
                if let Some(mn) = m
                    .meta
                    .as_ref()
                    .map(|v| &v["mention"])
                    .filter(|v| v.is_object())
                {
                    let (path, line) = (
                        mn["path"].as_str().unwrap_or(""),
                        mn["line"].as_i64().unwrap_or(0),
                    );
                    text = format!("{text}\n\n{}", mentions::instruction(path, line));
                }
                if let Some(note) = m.meta.as_ref().and_then(schedules::instruction) {
                    text = format!("{text}\n\n{note}");
                }
                if !prefixed {
                    text = format!("{COMPACT_INTRO}\n{summary}\n\n---\n\n{text}");
                    prefixed = true;
                }
                // Pictures the owner attached go to the model as images (bytes added later).
                let images: Vec<providers::Img> = m
                    .meta
                    .as_ref()
                    .and_then(|v| v["attach"].as_array())
                    .into_iter()
                    .flatten()
                    .filter(|a| a["kind"] == "image")
                    .filter_map(|a| a["path"].as_str())
                    .map(|id| providers::Img {
                        id: id.to_string(),
                        media: String::new(),
                        data: String::new(),
                    })
                    .collect();
                if images.is_empty() {
                    Msg::User(text)
                } else {
                    Msg::UserImages { text, images }
                }
            }
            "assistant" => Msg::Assistant {
                text: m.content.clone(),
                calls: m
                    .tool_calls
                    .as_ref()
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .map(|c| ToolCall {
                                id: c["id"].as_str().unwrap_or("").to_string(),
                                name: c["name"].as_str().unwrap_or("").to_string(),
                                arguments: c["arguments"].clone(),
                                via: c["via"] == true,
                            })
                            .map(toolbox::written)
                            .collect()
                    })
                    .unwrap_or_default(),
                // Thinking from before a compaction was bound to the old history.
                raw: m
                    .meta
                    .as_ref()
                    .map(|v| v["raw"].clone())
                    .filter(|r| r.is_array() && m.id > marker_id),
            },
            _ => {
                // A picture view_image opened goes to the model after this step's results.
                if m.tool_name.as_deref() == Some(VIEW_IMAGE) {
                    if let Ok(v) = serde_json::from_str::<Value>(&m.content) {
                        if let Some(id) = v["image"].as_str() {
                            seen_images.push((
                                v["path"].as_str().unwrap_or("").to_string(),
                                id.to_string(),
                            ));
                        }
                    }
                }
                Msg::Tool {
                    call_id: m.tool_call_id.clone().unwrap_or_default(),
                    name: m.tool_name.clone().unwrap_or_default(),
                    output: m.content.clone(),
                }
            }
        };
        if turns.is_empty() {
            turns.push(Vec::new());
        }
        let is_tool = matches!(msg, Msg::Tool { .. });
        let turn = turns.last_mut().expect("pushed");
        if !is_tool && !seen_images.is_empty() {
            turn.push(opened_pictures(&mut seen_images));
        }
        turn.push(msg);
    }
    if !seen_images.is_empty() {
        if turns.is_empty() {
            turns.push(Vec::new());
        }
        turns
            .last_mut()
            .expect("pushed")
            .push(opened_pictures(&mut seen_images));
    }
    // Everything was folded and nothing came since: the summary is all there is.
    if !prefixed && turns.is_empty() {
        turns.push(vec![Msg::User(format!("{COMPACT_INTRO}\n{summary}"))]);
    }
    let size = |t: &Vec<Msg>| tokens::of(t);
    let mut total: i64 = turns.iter().map(size).sum();
    let mut trimmed = false;
    while turns.len() > 1 && total > budget {
        total -= size(&turns[0]);
        turns.remove(0);
        trimmed = true;
    }
    let mut out = paired(turns.into_iter().flatten().collect());
    // The newest turn alone may be too long: a job of many steps keeps all their results.
    tokens::empty_old_results(&mut out, budget);
    if trimmed {
        // Leaving out earlier turns changes what thinking blocks were bound to: send none.
        for m in &mut out {
            if let Msg::Assistant { raw, .. } = m {
                *raw = None;
            }
        }
    }
    (out, trimmed)
}

/// Every tool call answered, every answer after its call: a reply cut while a tool ran leaves
/// a call with no result (it gets one saying so), and a stray result is left out. Providers
/// refuse a history that breaks this.
fn paired(msgs: Vec<Msg>) -> Vec<Msg> {
    fn flush(out: &mut Vec<Msg>, open: &mut Vec<(String, String)>) {
        for (call_id, name) in open.drain(..) {
            out.push(Msg::Tool {
                call_id,
                name,
                output: json!({"error": "Not finished: the owner cut this reply before the tool returned."})
                    .to_string(),
            });
        }
    }
    let mut out = Vec::with_capacity(msgs.len());
    let mut open: Vec<(String, String)> = Vec::new();
    for m in msgs {
        if let Msg::Tool { call_id, .. } = &m {
            if let Some(i) = open.iter().position(|(c, _)| c == call_id) {
                open.remove(i);
                out.push(m);
            }
            continue;
        }
        flush(&mut out, &mut open);
        if let Msg::Assistant { calls, .. } = &m {
            open = calls
                .iter()
                .map(|c| (c.id.clone(), c.name.clone()))
                .collect();
        }
        out.push(m);
    }
    flush(&mut out, &mut open);
    out
}

/// Most items one message may attach, and how much of them goes to the model.
const ATTACH_MAX: usize = 8;
const ATTACH_NOTE_CHARS: usize = 8_000;
const ATTACH_TOTAL_CHARS: usize = 30_000;
const ATTACH_FOLDER_NOTES: usize = 200;

/// `attach: [{kind: "note"|"folder", path}]` from a chat request.
fn parse_attach(b: &Value) -> Result<Vec<(String, String)>, String> {
    let Some(list) = b.get("attach").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    if list.len() > ATTACH_MAX {
        return Err(format!("attach at most {ATTACH_MAX} notes or folders"));
    }
    let mut out = Vec::new();
    for a in list {
        let kind = a["kind"].as_str().unwrap_or("");
        let path = a["path"].as_str().unwrap_or("").trim().to_string();
        if !matches!(kind, "note" | "folder" | "image")
            || path.len() > 1024
            || path.chars().any(char::is_control)
        {
            return Err("attach items are {kind: note|folder|image, path}".into());
        }
        if !out.iter().any(|(k, p)| k == kind && *p == path) {
            out.push((kind.to_string(), path));
        }
    }
    Ok(out)
}

/// What the model gets for the attached items, and the items as the chat shows them.
fn attach_snapshot(st: &AppState, wanted: &[(String, String)]) -> Result<(Value, String), String> {
    let store = mnemo_store(st);
    let mut items = Vec::new();
    let mut text = String::new();
    for (kind, path) in wanted {
        let room = ATTACH_TOTAL_CHARS.saturating_sub(text.chars().count());
        if room < 200 {
            break;
        }
        if kind == "image" {
            let (name, _, bytes) = uploads::read(st, path)?;
            text.push_str(&format!(
                "<attached kind=\"image\" upload=\"{path}\" name=\"{name}\" bytes=\"{}\">An image the owner attached. It is not in \
the vault yet: call place_image with upload \"{path}\" to put it beside the note it belongs to (and into that note's text).</attached>\n",
                bytes.len()
            ));
            items.push(json!({"kind": "image", "path": path, "title": name, "bytes": bytes.len()}));
        } else if kind == "note" {
            let v = store
                .read_note_impl(path)
                .map_err(|e| format!("{path}: {e}"))?;
            let body = v["content"].as_str().unwrap_or("");
            let take = room.min(ATTACH_NOTE_CHARS);
            let cut: String = body.chars().take(take).collect();
            let more = body.chars().count() > take;
            let title = path
                .rsplit('/')
                .next()
                .unwrap_or(path)
                .trim_end_matches(".md")
                .to_string();
            text.push_str(&format!(
                "<attached kind=\"note\" path=\"{path}\">\n{cut}{}\n</attached>\n",
                if more {
                    "\n… (cut short; read_memory gives all of it)"
                } else {
                    ""
                }
            ));
            items.push(json!({"kind": "note", "path": path, "title": title}));
        } else {
            let folder = path.trim_matches('/');
            let prefix = if folder.is_empty() || folder.eq_ignore_ascii_case("root") {
                String::new()
            } else {
                format!("{folder}/")
            };
            let mut notes: Vec<String> = store
                .tree()
                .into_values()
                .flatten()
                .map(|n| n.path)
                .filter(|p| p.starts_with(&prefix))
                .collect();
            if notes.is_empty() && !prefix.is_empty() {
                return Err(format!("{folder}: no such folder, or it has no notes"));
            }
            notes.sort();
            let n = notes.len();
            let list: String = notes
                .iter()
                .take(ATTACH_FOLDER_NOTES)
                .map(|p| format!("- {p}\n"))
                .collect::<String>()
                .chars()
                .take(room.saturating_sub(120))
                .collect();
            // Only the list goes along: Mnemo reads the notes itself, one at a time, so a big
            // folder (or the whole vault) never floods the model's memory.
            let how = if n > 25 {
                format!(
                    "Work through these one note at a time with read_memory, in this order, as far as the request \
needs; with this many ({n}), go in batches, keep short notes of what you found, and say how far you got and what \
is left. list_memory with folder \"{folder}\" pages through the rest.\n"
                )
            } else {
                "Read the ones the request needs with read_memory, one at a time.\n".to_string()
            };
            text.push_str(&format!(
                "<attached kind=\"folder\" path=\"{folder}\" notes=\"{n}\">\n{how}{list}{}</attached>\n",
                if n > ATTACH_FOLDER_NOTES {
                    format!("… and {} more\n", n - ATTACH_FOLDER_NOTES)
                } else {
                    String::new()
                }
            ));
            let title = if folder.is_empty() {
                "All notes".to_string()
            } else {
                folder.rsplit('/').next().unwrap_or(folder).to_string()
            };
            items.push(json!({"kind": "folder", "path": folder, "title": title, "notes": n}));
        }
    }
    Ok((json!(items), text))
}

/// Chats with a run in progress (one run per chat at a time).
/// Chats with a reply running or starting, each with the epoch of the run that owns it: a
/// steer or Stop takes the chat over at once (a new epoch), and the run it cut ends on its own
/// without touching the chat again.
fn busy() -> &'static std::sync::Mutex<std::collections::HashMap<String, u64>> {
    static BUSY: OnceLock<std::sync::Mutex<std::collections::HashMap<String, u64>>> =
        OnceLock::new();
    BUSY.get_or_init(Default::default)
}

fn next_epoch() -> u64 {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// The epoch of the run that owns chat `id`, if any.
fn epoch(id: &str) -> Option<u64> {
    busy().lock().ok().and_then(|b| b.get(id).copied())
}

/// Own chat `id` now, whoever had it: the run before it is cut loose.
pub(crate) fn take_over(id: &str) -> u64 {
    let e = next_epoch();
    if let Ok(mut b) = busy().lock() {
        b.insert(id.to_string(), e);
    }
    e
}

/// Give chat `id` back, if run `e` still owns it (`false`: it was taken over).
pub(crate) fn release(id: &str, e: u64) -> bool {
    busy().lock().is_ok_and(|mut b| {
        if b.get(id) == Some(&e) {
            b.remove(id);
            true
        } else {
            false
        }
    })
}

fn send(tx: &tokio::sync::mpsc::UnboundedSender<String>, v: Value) -> bool {
    tx.send(v.to_string()).is_ok()
}

/// A short line about a tool result for the chat's tool card.
fn summary(v: &Value) -> String {
    if v["waiting"] == true {
        return "waits for your approval".into();
    }
    // The agents tool: what it did to how many sub-agents.
    if let (Some(act), Some(a)) = (v["action"].as_str(), v["agents"].as_array()) {
        return format!("{act}: {}", a.len());
    }
    if let Some(a) = v["agents"].as_array() {
        return format!("{} sub-agents", a.len());
    }
    if let Some(a) = v.as_array() {
        return format!("{} result{}", a.len(), if a.len() == 1 { "" } else { "s" });
    }
    for k in [
        "path", "restored", "trashed", "to", "name", "count", "total",
    ] {
        if let Some(x) = v.get(k) {
            if let Some(s) = x.as_str() {
                return format!("{k}: {s}");
            }
            if x.is_number() {
                return format!("{k}: {x}");
            }
        }
    }
    if v.get("ok").and_then(Value::as_bool) == Some(true) {
        return "done".into();
    }
    String::new()
}

// ---------------- skills ----------------

/// Skills are notes in this folder of the vault, one per skill: the file name is the name the
/// owner types after a slash (`/tidy-meeting`), a `description:` line (or the first line) says
/// what it is for, and the rest are the steps. Mnemo makes and keeps them with its note tools.
pub const SKILLS: &str = "Skills";

#[derive(Clone)]
struct Skill {
    name: String,
    path: String,
    description: String,
}

fn vault_dir(st: &AppState) -> Option<std::path::PathBuf> {
    st.vault.read().ok()?.as_ref().map(std::path::PathBuf::from)
}

fn skills(st: &AppState) -> Vec<Skill> {
    let Some(dir) = vault_dir(st).map(|v| v.join(SKILLS)) else {
        return Vec::new();
    };
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<Skill> = rd
        .flatten()
        .filter_map(|e| {
            let file = e.file_name().to_string_lossy().to_string();
            let name = file.strip_suffix(".md")?.to_string();
            if name.starts_with('.') || !e.path().is_file() {
                return None;
            }
            let text = std::fs::read_to_string(e.path()).unwrap_or_default();
            Some(Skill {
                description: skill_description(&text),
                path: format!("{SKILLS}/{file}"),
                name,
            })
        })
        .collect();
    out.sort_by_key(|s| s.name.to_lowercase());
    out
}

/// A skill's `description:` (front matter or a line of its own), else its first plain line.
fn skill_description(text: &str) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    if let Some(d) = lines.iter().find_map(|l| l.strip_prefix("description:")) {
        return clip(d.trim().trim_matches('"'), 140);
    }
    // Past the front matter, the first line that is not a heading.
    let body = match lines.first() {
        Some(&"---") => lines
            .iter()
            .skip(1)
            .position(|l| *l == "---")
            .map_or(&lines[..0], |end| &lines[end + 2..]),
        _ => &lines[..],
    };
    let line = body
        .iter()
        .find(|l| !l.is_empty() && !l.starts_with('#'))
        .copied()
        .unwrap_or("");
    clip(line, 140)
}

/// The names a message may run a skill by: every word that starts with `/`.
fn slash_names(text: &str) -> impl Iterator<Item = &str> {
    text.split_whitespace()
        .filter_map(|w| w.strip_prefix('/'))
        .map(|w| w.trim_end_matches(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty())
}

/// `/name` in a message: the skill it runs, with its text. The first that is one counts; a path
/// or a date is just text.
fn skill_for(st: &AppState, text: &str) -> Option<(Skill, String)> {
    slash_names(text).next()?;
    let all = skills(st);
    let sk = slash_names(text)
        .find_map(|n| all.iter().find(|s| s.name.eq_ignore_ascii_case(n)))
        .cloned()?;
    let body = mnemo_store(st)
        .read_note_impl(&sk.path)
        .ok()
        .and_then(|v| v["content"].as_str().map(str::to_string))?;
    Some((sk, body))
}

async fn h_skills(State(st): State<AppState>, key: Option<Extension<ApiKeyCaller>>) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    let st2 = st.clone();
    let list = crate::blocking(move || skills(&st2)).await;
    Json(json!({
        "folder": SKILLS,
        "skills": list.iter().map(|s| json!({"name": s.name, "path": s.path, "description": s.description})).collect::<Vec<_>>(),
    }))
    .into_response()
}

// ---------------- suggestions on a new chat ----------------

/// The owner's own suggestions (`suggestions`: a list of strings) and Mnemo's (`ai_suggestions`:
/// `{at, items}`, written from the vault's recent notes at most every SUGGEST_EVERY seconds).
const OWN_SUGGESTIONS: &str = "suggestions";
const AI_SUGGESTIONS: &str = "ai_suggestions";
const SUGGEST_EVERY: i64 = 12 * 3600;

async fn h_suggestions(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    req: axum::extract::Request,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    // The screen's language comes with the request, so a language just picked is used at once.
    if let Some(l) = crate::query_value(req.uri(), "lang")
        .map(|l| l.trim().to_string())
        .filter(|l| {
            !l.is_empty()
                && l.chars().count() <= 40
                && l.chars().all(|c| c.is_alphabetic() || c == ' ')
        })
    {
        if store
            .prefs()
            .ok()
            .and_then(|p| p.get(UI_LANG).and_then(Value::as_str).map(str::to_string))
            .as_deref()
            != Some(l.as_str())
        {
            let _ = store.set_pref(UI_LANG, &json!(l));
        }
    }
    let prefs = store.prefs().unwrap_or_default();
    let own = prefs.get(OWN_SUGGESTIONS).cloned().unwrap_or(json!([]));
    let ai = prefs.get(AI_SUGGESTIONS).cloned().unwrap_or(json!({}));
    // Ones written in another language than the screen's are not shown; new ones are written.
    let same_lang = ai["lang"].as_str() == Some(ui_language(store).as_str());
    let stale = !same_lang || ai["at"].as_i64().unwrap_or(0) < memora_state::now() - SUGGEST_EVERY;
    if stale {
        // Write new ones in the background; this answer has the ones from before.
        let st2 = st.clone();
        tokio::task::spawn_blocking(move || {
            refresh_suggestions(&st2);
        });
    }
    Json(json!({"own": own, "ai": if same_lang { ai["items"].clone() } else { json!([]) }}))
        .into_response()
}

async fn h_suggestions_set(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let Some(list) = b.get("own").and_then(Value::as_array) else {
        return bad("send {own: [text, ...]}");
    };
    let own: Vec<String> = list
        .iter()
        .filter_map(Value::as_str)
        .map(|t| t.trim().chars().take(200).collect::<String>())
        .filter(|t| !t.is_empty())
        .take(30)
        .collect();
    let v = if own.is_empty() {
        Value::Null
    } else {
        json!(own)
    };
    if let Err(e) = store.set_pref(OWN_SUGGESTIONS, &v) {
        return bad(&e);
    }
    Json(json!({"own": own})).into_response()
}

/// The names of the notes changed most recently (skills left out).
fn recent_titles(st: &AppState, n: usize) -> Vec<String> {
    let notes = mnemo_store(st).walk();
    let mut dated: Vec<(std::time::SystemTime, String)> = notes
        .into_iter()
        .filter(|(rel, _, _)| !rel.starts_with(&format!("{SKILLS}/")))
        .filter_map(|(_, name, full)| Some((std::fs::metadata(&full).ok()?.modified().ok()?, name)))
        .collect();
    dated.sort_by_key(|d| std::cmp::Reverse(d.0));
    dated.into_iter().take(n).map(|(_, name)| name).collect()
}

/// "Fresh ideas": write Mnemo's suggestions again now (the owner's own stay as they are).
async fn h_suggestions_refresh(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let st2 = st.clone();
    let fresh = crate::blocking(move || refresh_suggestions(&st2)).await;
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let prefs = store.prefs().unwrap_or_default();
    Json(json!({
        "own": prefs.get(OWN_SUGGESTIONS).cloned().unwrap_or(json!([])),
        "ai": prefs.get(AI_SUGGESTIONS).map(|v| v["items"].clone()).unwrap_or(json!([])),
        "fresh": fresh,
    }))
    .into_response()
}

static SUGGESTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Ask the default model for a few things worth asking, from the titles of recent notes.
/// The language the owner's screen is in (`Indonesian`), sent by the web app.
const UI_LANG: &str = "ui_lang";

/// The language the owner's screen is in (`Indonesian`), English until the web app says.
fn ui_language(store: &Store) -> String {
    store
        .prefs()
        .ok()
        .and_then(|p| p.get(UI_LANG).and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(|| "English".into())
}

fn refresh_suggestions(st: &AppState) -> bool {
    use std::sync::atomic::Ordering;
    if SUGGESTING.swap(true, Ordering::SeqCst) {
        return false;
    }
    let run = || -> Option<Vec<String>> {
        let store = store(st).ok()?;
        let (provider, model) = resolve_model(store, None, None).ok()?;
        let ep = endpoint(st, store, &provider).ok()?;
        let recent = recent_titles(st, 40);
        if recent.is_empty() {
            return None;
        }
        // The language the owner picked for their screen, never the language of the notes.
        let screen = ui_language(store);
        let lang = format!(
            "Write every request in {screen}, the owner's language, even when the note titles are in another \
language (keep note names as they are)."
        );
        let prompt = format!(
            "Recently changed notes in the owner's vault:\n{}\n\nWrite 6 short requests (at most 12 words each) the owner \
might ask {NAME}, their notes agent, about these notes right now: finding, summarising, linking, tidying, planning. \
{lang}\nOne per line, no numbers, no quotes, nothing else.",
            recent.join("\n")
        );
        let opts = Options {
            temperature: None,
            max_output: Some(800),
            think: false,
            effort: None,
        };
        let t = providers::run(
            &ep,
            &model,
            "You suggest useful requests. Plain lines only.",
            &[Msg::User(prompt)],
            &[],
            &opts,
            &mut |_| true,
        )
        .ok()?;
        tokens::record(store, "", &format!("{provider}/{model}"), "other", &t);
        let items: Vec<String> = t
            .text
            .lines()
            .map(|l| {
                l.trim()
                    .trim_start_matches(['-', '*', '•', ' '])
                    .trim_matches('"')
                    .trim()
            })
            .filter(|l| l.len() > 6 && l.chars().count() <= 120)
            .take(6)
            .map(str::to_string)
            .collect();
        (!items.is_empty()).then_some(items)
    };
    let items = run();
    let fresh = items.is_some();
    if let Ok(store) = store(st) {
        let old = store
            .prefs()
            .unwrap_or_default()
            .get(AI_SUGGESTIONS)
            .cloned()
            .unwrap_or(json!({}));
        // Tried either way, so a model that fails is not asked on every new chat.
        let items = items
            .map(|i| json!(i))
            .unwrap_or_else(|| old["items"].clone());
        // Kept with the language they are in: another language on screen asks for new ones.
        let lang = if fresh {
            json!(ui_language(store))
        } else {
            old["lang"].clone()
        };
        let _ = store.set_pref(
            AI_SUGGESTIONS,
            &json!({"at": memora_state::now(), "items": items, "lang": lang}),
        );
    }
    SUGGESTING.store(false, Ordering::SeqCst);
    fresh
}

/// A turn ready to run: the owner's message is stored, the model is picked.
struct Prepared {
    scope: String,
    provider: String,
    model: String,
    ep: Endpoint,
}

type Refusal = (StatusCode, String);

/// Store the owner's message in chat `id` from a `/chat` request body (also a queued one)
/// and pick the model for its reply. Every device with the chat open hears the message.
fn prepare_turn(
    st: &AppState,
    store: &'static Store,
    id: &str,
    b: &Value,
    via: &str,
) -> Result<Prepared, Refusal> {
    let badr = |m: &str| (StatusCode::BAD_REQUEST, m.to_string());
    let Some(text) = s(b, "text").filter(|t| !t.is_empty()) else {
        return Err(badr("text is required"));
    };
    if text.chars().count() > 40_000 {
        return Err(badr("the message is too long (40000 characters at most)"));
    }
    let Some(sess) = store.session(id).ok().flatten() else {
        return Err((StatusCode::NOT_FOUND, "chat not found".into()));
    };
    // A chat that has a model keeps it: the picker saves a change on the chat itself, so a
    // model in the message only counts for a chat without one (a page open since before the
    // change, or another device, may still send the old pick).
    let asked = s(b, "model")
        .filter(|m| !m.is_empty())
        .filter(|_| sess.model.is_empty());
    let (provider, model) = resolve_model(
        store,
        asked.as_deref(),
        Some(&sess.model)
            .filter(|m| !m.is_empty())
            .map(String::as_str),
    )
    .map_err(|e| badr(&e))?;
    let ep = endpoint(st, store, &provider).map_err(|e| badr(&e))?;
    // Notes and folders the owner attached from the vault: a snapshot goes with this message
    // (and stays in the chat's context for later turns).
    let wanted = parse_attach(b).map_err(|e| badr(&e))?;
    let mut meta = if wanted.is_empty() {
        None
    } else {
        let (items, context) = attach_snapshot(st, &wanted).map_err(|e| badr(&e))?;
        Some(json!({"attach": items, "context": context}))
    };
    // An answer to one of Mnemo's questions (a tapped option or "Other").
    if let Some(a) = b.get("answer").filter(|a| a.is_object()) {
        let m = meta.get_or_insert_with(|| json!({}));
        m["answer"] = json!({
            "to": a["to"].as_str().map(|t| t.chars().take(80).collect::<String>()),
            "approve": a["approve"] == true,
            "other": a["other"] == true,
        });
    }
    // The permission mode this message was sent in (Mnemo is told with it).
    let prefs = store.prefs().unwrap_or_default();
    meta.get_or_insert_with(|| json!({}))["mode"] = json!(Mode::of(&prefs).word());
    // The owner answers one message of the chat, Mnemo's or their own: it goes along, quoted.
    if let Some(r) = reply_meta(store, id, b).map_err(|e| badr(&e))? {
        meta.get_or_insert_with(|| json!({}))["reply"] = r;
    }
    // They told a sub-agent to go on: that is the OK for its tokens.
    if b["subs"] == true {
        meta.get_or_insert_with(|| json!({}))["subs"] = json!(true);
    }
    if via != "chat" {
        meta.get_or_insert_with(|| json!({}))["via"] = json!(via);
    }
    // The owner's time zone (from the browser), for current_time.
    let tz = s(b, "tz").filter(|t| {
        t.len() <= 64
            && t.chars()
                .all(|c| c.is_ascii_alphanumeric() || "/_+-".contains(c))
    });
    let off = b
        .get("tz_offset")
        .and_then(Value::as_i64)
        .filter(|o| o.abs() <= 16 * 60);
    if tz.is_some() || off.is_some() {
        let m = meta.get_or_insert_with(|| json!({}));
        if let Some(t) = tz {
            m["tz"] = json!(t);
        }
        if let Some(o) = off {
            m["tz_offset"] = json!(o);
        }
    }
    // `/name ...` runs one of the owner's skills: its steps go with this message.
    if let Some((sk, body)) = skill_for(st, &text) {
        meta.get_or_insert_with(|| json!({}))["skill"] =
            json!({"name": sk.name, "path": sk.path, "text": clip(&body, 20_000)});
    }
    // An edited prompt (`edit`: one of the owner's messages on the shown branch): the chat
    // forks there and this message starts a new version beside it.
    if let Some(e) = b.get("edit").and_then(Value::as_i64) {
        let own = store
            .messages(id)
            .unwrap_or_default()
            .iter()
            .any(|m| m.id == e && m.role == "user");
        if !own {
            return Err(badr(
                "edit must be one of the owner's messages in this chat",
            ));
        }
        store
            .fork_at(id, e)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
        // Other devices show the branch the chat now follows.
        live::notify(id, &json!({"type": "reload"}));
    }
    // The chat's first message carries the system prompt it will keep for its whole life.
    if store.messages(id).map(|m| m.is_empty()).unwrap_or(false) {
        let extra = prefs
            .get("system_prompt")
            .and_then(Value::as_str)
            .map(str::to_string);
        let prompt = system_prompt(st, &sess.scope, extra.as_deref());
        meta.get_or_insert_with(|| json!({}))["system"] = json!(prompt);
    }
    // What Mnemo knows about the owner goes with this message when it changed since the last
    // one in this chat (never in a fleeting chat).
    if !fleeting_ids(store).contains(id) {
        let notes = owner::prompt_text(store);
        let before = store
            .messages(id)
            .unwrap_or_default()
            .iter()
            .rev()
            .filter(|m| m.role == "user")
            .find_map(|m| {
                m.meta
                    .as_ref()
                    .and_then(|v| v["owner"].as_str())
                    .map(str::to_string)
            });
        if before.as_deref() != Some(notes.as_str()) && !(before.is_none() && notes.is_empty()) {
            let m = meta.get_or_insert_with(|| json!({}));
            m["owner"] = json!(notes);
            m["owner_learn"] = json!(owner::learning(store));
        }
    }
    let now = memora_state::now();
    let shown = meta.as_ref().map(|m| {
        let mut m = m.clone();
        if let Some(o) = m.as_object_mut() {
            o.remove("system");
            o.remove("context");
            o.remove("owner");
            o.remove("owner_learn");
            if let Some(sk) = o.get_mut("skill").and_then(Value::as_object_mut) {
                sk.remove("text");
            }
        }
        m
    });
    let uid = store
        .append(
            id,
            &NewMessage {
                role: "user".into(),
                content: text.clone(),
                meta,
                ..Default::default()
            },
            now,
        )
        .map_err(|_| {
            // An edit that could not be stored: the branch it forked comes back.
            if store.unfork(id).unwrap_or(false) {
                live::notify(id, &json!({"type": "reload"}));
            }
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "could not store the message".to_string(),
            )
        })?;
    // The chat goes by the first words of its question at once; Mnemo names it while the
    // reply is on its way.
    if sess.title == NEW_TITLE {
        let _ = store.retitle(id, NEW_TITLE, &title_words(&text));
    }
    // A chat with no model of its own keeps the one that answers now.
    if let Some(a) = &asked {
        let _ = store.update_session(id, None, Some(a), None, None);
    } else if sess.model.is_empty() {
        let _ = store.update_session(id, None, Some(&format!("{provider}/{model}")), None, None);
    }
    live::notify(
        id,
        &json!({"type": "user", "via": via, "client": s(b, "client"),
            "message": {"id": uid, "session_id": id, "role": "user", "content": text, "meta": shown, "created_at": now}}),
    );
    Ok(Prepared {
        scope: sess.scope,
        provider,
        model,
        ep,
    })
}

/// Claim chat `id` for one reply (`false`: one is already running or starting).
fn claim(id: &str) -> bool {
    busy().lock().is_ok_and(|mut b| {
        if b.contains_key(id) {
            false
        } else {
            b.insert(id.to_string(), next_epoch());
            true
        }
    })
}

fn unclaim(id: &str) {
    if let Ok(mut b) = busy().lock() {
        b.remove(id);
    }
}

async fn h_chat(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<Value>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    if store.session(&id).ok().flatten().is_none() {
        return fail(StatusCode::NOT_FOUND, "chat not found");
    }
    if !claim(&id) {
        return fail(
            StatusCode::CONFLICT,
            "Mnemo is still answering in this chat",
        );
    }
    let (st2, id2) = (st.clone(), id.clone());
    match crate::blocking(move || prepare_turn(&st2, store, &id2, &b, "chat")).await {
        Ok(p) => {
            begin_run(&st, store, &id, p, on_behalf(&st, &headers));
            live::sse(&id).unwrap_or_else(|| {
                fail(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "the reply could not start",
                )
            })
        }
        Err((code, e)) => {
            unclaim(&id);
            fail(code, &e)
        }
    }
}

/// Who Mnemo works for in a browser or console request (for Activity).
fn on_behalf(st: &AppState, headers: &HeaderMap) -> String {
    let user = crate::cache::session_of(st, headers)
        .map(|w| w.user)
        .unwrap_or_else(|| "owner".into());
    let via = if headers
        .get("x-memora-client")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("console"))
    {
        "console"
    } else {
        "chat"
    };
    format!("{user} · {via}")
}

/// Run Mnemo on chat `id` (already claimed) in the background: the reply goes on without a
/// viewer (see `live`). When it ends, the chat's queue goes on: the next message is sent the
/// same way, until the queue is empty or paused after a failed reply.
fn begin_run(st: &AppState, store: &'static Store, id: &str, p: Prepared, on_behalf: String) {
    let ep = epoch(id).unwrap_or_else(|| take_over(id));
    let tx = live::start(id);
    let (st2, id2) = (st.clone(), id.to_string());
    tokio::task::spawn_blocking(move || {
        let (mut tx, mut p) = (tx, p);
        loop {
            let out = run_agent(
                &st2,
                store,
                &id2,
                &p.scope,
                &p.provider,
                &p.model,
                &p.ep,
                &tx,
                &on_behalf,
            );
            // Cut by a steer or Stop: the chat already belongs to what came next (the cut may
            // not have taken it over yet, so the closed stream says it too).
            let cut = tx.is_closed();
            drop(tx);
            if cut || epoch(&id2) != Some(ep) {
                return;
            }
            // A regenerate that ended without writing anything (stopped, empty, failed before
            // a word): the old answer comes back instead of waiting for the next message.
            if store.unfork(&id2).unwrap_or(false) {
                live::notify(&id2, &json!({"type": "reload"}));
            }
            live::notify(&id2, &json!({"type": "idle", "outcome": out.word()}));
            tell_reply(store, &id2, out);
            let Some(q) = live::queue_next(&id2, out == Outcome::Failed, true) else {
                break;
            };
            match prepare_turn(&st2, store, &id2, &q.body, "queue") {
                Ok(np) => {
                    p = np;
                    tx = live::start(&id2);
                }
                Err((_, e)) => {
                    live::requeue(&id2, q, true);
                    live::notify(&id2, &json!({"type": "queue_error", "message": e}));
                    break;
                }
            }
        }
        release(&id2, ep);
    });
}

/// Cut the reply running in chat `id` at once and take the chat over: what it wrote so far is
/// kept, and the first queued message goes out right away (whatever the reply was doing:
/// compacting, waiting on a slow or failing model, falling back, running a tool). With no
/// reply running, `start` sends the first queued message now. `true` when a reply was cut.
fn interrupt(st: &AppState, store: &'static Store, id: &str, who: String, start: bool) -> bool {
    let Some((text, model)) = live::cut(id) else {
        // Nothing running (a reply waiting on the owner, or one that just ended): a Stop
        // still lets the next queued message go out, held or not.
        if start || live::queued(id) {
            kick(st, store, id, who, false, !start);
        }
        return false;
    };
    let ep = take_over(id);
    if !text.trim().is_empty() {
        let _ = store.append(
            id,
            &NewMessage {
                role: "assistant".into(),
                content: text.trim_end().to_string(),
                meta: Some(json!({"model": model, "stopped": true})),
                ..Default::default()
            },
            memora_state::now(),
        );
    }
    // Cut before its first word: a regenerate's fork is taken back (the old answer shows
    // again) so a steer or the next message does not become a version of it.
    if store.unfork(id).unwrap_or(false) {
        live::notify(id, &json!({"type": "reload"}));
    }
    live::notify(id, &json!({"type": "idle", "outcome": "stopped"}));
    match live::queue_next(id, false, true) {
        Some(q) => match prepare_turn(st, store, id, &q.body, "queue") {
            Ok(p) => begin_run(st, store, id, p, who),
            Err((_, e)) => {
                live::requeue(id, q, true);
                live::notify(id, &json!({"type": "queue_error", "message": e}));
                release(id, ep);
            }
        },
        None => {
            release(id, ep);
        }
    }
    true
}

/// Start the next queued message of chat `id` when no reply is running (it was sent now,
/// or the queue was resumed). A failed reply before it holds it unless `forced`.
pub(crate) fn kick(
    st: &AppState,
    store: &'static Store,
    id: &str,
    on_behalf: String,
    failed: bool,
    after_run: bool,
) {
    if !claim(id) {
        return;
    }
    let Some(q) = live::queue_next(id, failed, after_run) else {
        unclaim(id);
        return;
    };
    match prepare_turn(st, store, id, &q.body, "queue") {
        Ok(p) => begin_run(st, store, id, p, on_behalf),
        Err((_, e)) => {
            live::requeue(id, q, true);
            live::notify(id, &json!({"type": "queue_error", "message": e}));
            unclaim(id);
        }
    }
}

/// Webhooks hear that a reply ended, or that Mnemo waits for an answer.
fn tell_reply(store: &Store, id: &str, out: Outcome) {
    let asks = || {
        let all = store.messages(id).unwrap_or_default();
        let last = all.iter().rev().take_while(|m| m.role != "user");
        last.into_iter()
            .filter_map(|m| m.tool_calls.as_ref())
            .any(|c| c.to_string().contains(ASK_OWNER))
    };
    let event = match out {
        Outcome::Stopped => return,
        Outcome::Failed => "mnemo.failed",
        Outcome::Done if asks() => "mnemo.asked",
        Outcome::Done => "mnemo.replied",
    };
    let title = store.session(id).ok().flatten().map(|s| s.title);
    crate::happened::tell(
        crate::happened::Item::new(event)
            .named(title.as_deref().unwrap_or(""))
            .by(crate::happened::By::Agent {
                id: ACTOR_ID.into(),
                name: NAME.into(),
            })
            .page(format!("/mnemo/{id}")),
    );
}

/// How a reply ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Outcome {
    Done,
    Stopped,
    Failed,
}

impl Outcome {
    fn word(self) -> &'static str {
        match self {
            Outcome::Done => "done",
            Outcome::Stopped => "stopped",
            Outcome::Failed => "failed",
        }
    }
}

/// `GET /api/assistant/sessions/{id}/live`: watch the reply running in this chat (its
/// events from the start, then live, as server-sent events); `204` when none is running.
async fn h_live(key: Option<Extension<ApiKeyCaller>>, UrlPath(id): UrlPath<String>) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    live::sse(&id).unwrap_or_else(|| StatusCode::NO_CONTENT.into_response())
}

/// `POST /api/assistant/sessions/{id}/steer` `{text, attach?, model?, tz?, client?}`: send
/// this message now. A reply running is cut where it is (what it wrote so far stays) and
/// Mnemo answers this message as a new turn; with no reply running it is sent at once.
async fn h_steer(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<Value>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let Some(text) = s(&b, "text").filter(|t| !t.is_empty()) else {
        return bad("text is required");
    };
    if store.session(&id).ok().flatten().is_none() {
        return fail(StatusCode::NOT_FOUND, "chat not found");
    }
    live::enqueue(&id, &text, b, true);
    live::force_next(&id);
    go_now(&st, &headers, store, &id).await;
    Json(json!({"ok": true, "queue": live::queue_json(&id)})).into_response()
}

/// The first queued message goes now: cut the reply running for it, or start it.
async fn go_now(st: &AppState, headers: &HeaderMap, store: &'static Store, id: &str) {
    let (st2, id2, who) = (st.clone(), id.to_string(), on_behalf(st, headers));
    crate::blocking(move || interrupt(&st2, store, &id2, who, true)).await;
}

/// `POST /api/assistant/sessions/{id}/stop`: end the reply running in this chat. What it
/// wrote so far stays; the next queued message (if any) goes out.
async fn h_stop(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    UrlPath(id): UrlPath<String>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let (st2, id2, who) = (st.clone(), id.clone(), on_behalf(&st, &headers));
    let stopped = crate::blocking(move || interrupt(&st2, store, &id2, who, false)).await;
    Json(json!({"stopped": stopped})).into_response()
}

/// `POST /api/assistant/sessions/{id}/now`: the reply running leaves its thinking and answers
/// from what it has. `{ok}`: whether one was running.
async fn h_now(
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    UrlPath(id): UrlPath<String>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    Json(json!({"ok": live::answer_now(&id)})).into_response()
}

/// `POST /api/assistant/sessions/{id}/plan/clear`: the owner puts the chat's plan away.
async fn h_plan_clear(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    UrlPath(id): UrlPath<String>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    plan::clear(store, &id);
    Json(json!({"ok": true})).into_response()
}

/// `GET /api/assistant/sessions/{id}/queue`: the messages waiting for this chat's reply.
async fn h_queue(key: Option<Extension<ApiKeyCaller>>, UrlPath(id): UrlPath<String>) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    Json(live::queue_json(&id)).into_response()
}

/// `POST /api/assistant/sessions/{id}/queue` `{text, attach?, model?, tz?, client?}`: add a
/// message that goes out when the reply running ends (at once when none is running).
async fn h_queue_add(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<Value>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let Some(text) = s(&b, "text").filter(|t| !t.is_empty()) else {
        return bad("text is required");
    };
    if text.chars().count() > 40_000 {
        return bad("the message is too long (40000 characters at most)");
    }
    if store.session(&id).ok().flatten().is_none() {
        return fail(StatusCode::NOT_FOUND, "chat not found");
    }
    let qid = live::enqueue(&id, &text, b, false);
    // The reply may have ended meanwhile: then this goes now (unless the queue is paused).
    if !live::running(&id) {
        let (st2, id2, who) = (st.clone(), id.clone(), on_behalf(&st, &headers));
        crate::blocking(move || kick(&st2, store, &id2, who, false, false)).await;
    }
    Json(json!({"id": qid, "queue": live::queue_json(&id)})).into_response()
}

/// Send a message in the owner's name to chat `id`: at once, or after the reply running.
pub(crate) async fn say(
    st: &AppState,
    headers: &HeaderMap,
    store: &'static Store,
    id: &str,
    text: &str,
    body: Value,
) {
    live::enqueue(id, text, body, false);
    if !live::running(id) {
        let (st2, id2, who) = (st.clone(), id.to_string(), on_behalf(st, headers));
        crate::blocking(move || kick(&st2, store, &id2, who, false, false)).await;
    }
}

/// `POST /api/assistant/sessions/{id}/queue/{qid}` `{op: del|up|down|move|send|edit|hold|free,
/// to?, text?}`: change a queued message; `send` sends it now (cutting the reply running), `edit`
/// gives it another text, `hold` keeps it back meanwhile and `free` lets it go unchanged.
async fn h_queue_op(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    UrlPath((id, qid)): UrlPath<(String, String)>,
    Json(b): Json<Value>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let op = s(&b, "op").unwrap_or_default();
    let to = b.get("to").and_then(Value::as_u64).unwrap_or(0) as usize;
    match qid.as_str() {
        "clear" => {
            let ids = live::queue_uploads(Some(&id));
            live::queue_clear(&id);
            uploads::remove_unused(&st, &id, &ids);
        }
        "resume" => {
            live::queue_resume(&id);
            if !live::running(&id) {
                go_now(&st, &headers, store, &id).await;
            }
        }
        q => {
            let Ok(n) = q.parse::<u64>() else {
                return bad("unknown queued message");
            };
            if !["del", "up", "down", "move", "send", "edit", "hold", "free"].contains(&op.as_str())
            {
                return bad("op must be del, up, down, move, send, edit, hold or free");
            }
            let before = live::queue_uploads(Some(&id));
            let done = if op == "edit" {
                let Some(text) = s(&b, "text").filter(|t| !t.is_empty()) else {
                    return bad("text is required");
                };
                if text.chars().count() > 40_000 {
                    return bad("the message is too long (40000 characters at most)");
                }
                live::queue_edit(&id, n, &text)
            } else {
                live::queue_op(&id, n, &op, to)
            };
            if !done {
                return fail(StatusCode::NOT_FOUND, "that message is no longer queued");
            }
            // The reply before it may have ended while it was changed: then it goes now. A page
            // that was closed meanwhile holds it up for a short while only.
            if matches!(op.as_str(), "edit" | "free") && !live::running(&id) {
                let (st2, id2, who) = (st.clone(), id.clone(), on_behalf(&st, &headers));
                crate::blocking(move || kick(&st2, store, &id2, who, false, false)).await;
            }
            if op == "hold" {
                let (st2, id2, who) = (st.clone(), id.clone(), on_behalf(&st, &headers));
                tokio::spawn(async move {
                    tokio::time::sleep(live::EDIT_WAIT + std::time::Duration::from_secs(1)).await;
                    if live::queued(&id2) && !live::running(&id2) {
                        crate::blocking(move || kick(&st2, store, &id2, who, false, false)).await;
                    }
                });
            }
            // A removed message takes its pictures with it.
            if op == "del" {
                uploads::remove_unused(&st, &id, &before);
            }
            if op == "send" {
                go_now(&st, &headers, store, &id).await;
            }
        }
    }
    Json(live::queue_json(&id)).into_response()
}

/// `GET /api/assistant/sessions/{id}/watch`: what happens in this chat from now on, as
/// server-sent events (new messages from any device, replies starting and ending, the
/// queue), so every device with the chat open stays in step.
async fn h_watch(key: Option<Extension<ApiKeyCaller>>, UrlPath(id): UrlPath<String>) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    live::watch(&id)
}

/// `POST /api/assistant/sessions/{id}/branch` `{message_id}`: show another version at one
/// point of the chat (the first message of that version). The chat's active path changes
/// server-side, so the model, live sync and later turns follow it. Returns the messages.
async fn h_branch(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<Value>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    if store.session(&id).ok().flatten().is_none() {
        return fail(StatusCode::NOT_FOUND, "chat not found");
    }
    let Some(target) = b.get("message_id").and_then(Value::as_i64) else {
        return bad("message_id is required");
    };
    if !claim(&id) {
        return fail(
            StatusCode::CONFLICT,
            "Mnemo is still answering in this chat",
        );
    }
    let r = store.switch_branch(&id, target);
    unclaim(&id);
    match r {
        Ok(changed) => {
            if changed {
                live::notify(&id, &json!({"type": "reload"}));
            }
            Json(json!({"messages": sessions::for_browser(store, &id)})).into_response()
        }
        Err(e) => bad(&e),
    }
}

/// `POST /api/assistant/sessions/{id}/rerun` `{message_id, model?}`: run the turn of one of
/// the owner's messages again. Everything after that message goes (replies, later turns),
/// then the reply streams like `/chat`.
async fn h_rerun(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<Value>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let Some(sess) = store.session(&id).ok().flatten() else {
        return fail(StatusCode::NOT_FOUND, "chat not found");
    };
    if busy().lock().is_ok_and(|b| b.contains_key(&id)) {
        return fail(
            StatusCode::CONFLICT,
            "Mnemo is still answering in this chat",
        );
    }
    let msgs = store.messages(&id).unwrap_or_default();
    let mid = b.get("message_id").and_then(Value::as_i64);
    let Some(user) = mid
        .and_then(|m| msgs.iter().find(|x| x.id == m))
        .or_else(|| {
            if mid.is_none() {
                msgs.iter().rev().find(|x| x.role == "user")
            } else {
                None
            }
        })
        .filter(|x| x.role == "user")
    else {
        return bad("message_id must be one of the owner's messages in this chat");
    };
    let asked = s(&b, "model").filter(|m| !m.is_empty());
    let (provider, model) = match resolve_model(
        store,
        asked.as_deref(),
        Some(&sess.model)
            .filter(|m| !m.is_empty())
            .map(String::as_str),
    ) {
        Ok(x) => x,
        Err(e) => return bad(&e),
    };
    let ep = match endpoint(&st, store, &provider) {
        Ok(e) => e,
        Err(e) => return bad(&e),
    };
    if !claim(&id) {
        return fail(
            StatusCode::CONFLICT,
            "Mnemo is still answering in this chat",
        );
    }
    // The old answer is kept as a version beside the new one (branch switcher), not deleted.
    if let Some(next) = msgs.iter().find(|x| x.id > user.id) {
        if let Err(e) = store.fork_at(&id, next.id) {
            unclaim(&id);
            return fail(StatusCode::INTERNAL_SERVER_ERROR, &e);
        }
    }
    if let Some(a) = &asked {
        let _ = store.update_session(&id, None, Some(a), None, None);
    }
    // Other devices drop the replaced turns.
    live::notify(&id, &json!({"type": "reload"}));
    let p = Prepared {
        scope: sess.scope,
        provider,
        model,
        ep,
    };
    begin_run(&st, store, &id, p, on_behalf(&st, &headers));
    live::sse(&id).unwrap_or_else(|| {
        fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "the reply could not start",
        )
    })
}

/// What one model gets in one chat: its limits, the chat's frozen prompt, the tools and the
/// tokens left for history. Sizes are estimates; `ratio` turns them into the model's own count.
pub(crate) struct Setup {
    limits: limits::Limits,
    max_out: u64,
    system: String,
    /// The tools sent with each request.
    tools: Vec<ToolDef>,
    /// Every tool the chat has, those behind `find_tools` included.
    all_tools: Vec<ToolDef>,
    fixed: tokens::Parts,
    ratio: f64,
    /// What the provider adds to every request by itself.
    added: i64,
    budget: i64,
    /// Where the owner wants the chat compacted, in percent of the model's window; `None` =
    /// when it is nearly full.
    compact_pct: Option<i64>,
}

impl Setup {
    /// The history (in this app's own estimate) a compaction starts from. Never so little
    /// that every message would start one.
    fn fold_from(&self) -> i64 {
        let Some(pct) = self.compact_pct else {
            return self.budget;
        };
        let at = self.limits.context * pct / 100 - self.added;
        fold_point(at, self.ratio, self.fixed.total(), self.budget)
    }
}

/// The history that fills a request up to `at` tokens (as the model counts them) beside what
/// is `fixed`; never more than its room (`budget`), nor less than [`FOLD_MIN`] of it.
fn fold_point(at: i64, ratio: f64, fixed: i64, budget: i64) -> i64 {
    ((at as f64 / ratio) as i64 - fixed).clamp(FOLD_MIN.min(budget), budget)
}

/// The least history (estimated tokens) worth a compaction.
const FOLD_MIN: i64 = 4_000;
/// Preference: see [`Setup::compact_pct`].
const COMPACT_PCT: &str = "compact_pct";
const COMPACT_PCTS: [i64; 3] = [75, 50, 25];

/// Every tool of a chat (or of a sub-agent) that the owner has not switched off.
fn chat_tools(st: &AppState, store: &Store, fleeting: bool, chat: Option<&str>) -> Vec<ToolDef> {
    let mut tools = tool_defs(st);
    tools.extend(roles::defs(st, store, false, chat));
    if owner::learning(store) && !fleeting {
        tools.extend(owner::defs());
    }
    if schedule_log::any(st) {
        tools.push(schedule_log::def());
    }
    let off = tools_off(store, false);
    tools.retain(|t| !off.contains(&t.name));
    tools
}

fn setup(
    st: &AppState,
    store: &Store,
    id: &str,
    scope: &str,
    provider: &str,
    model: &str,
) -> Setup {
    let prefs = store.prefs().unwrap_or_default();
    let key = format!("{provider}/{model}");
    let limits = limits::Table::load(store).of(provider, model);
    // A reply never gets more than a quarter of a small model's window.
    let max_out = limits.output.min((limits.context / 4).max(1024));
    // The prompt written when the chat began, so it never changes under the conversation
    // (a rebuilt prompt would void the model's earlier thinking); older chats rebuild it.
    let system = store
        .messages(id)
        .unwrap_or_default()
        .iter()
        .find_map(|m| {
            m.meta
                .as_ref()
                .and_then(|v| v["system"].as_str())
                .map(str::to_string)
        })
        .map(|s| {
            if s.contains(FEATURES_MARK) {
                s
            } else {
                format!("{s}\n\n{FEATURES}")
            }
        })
        .unwrap_or_else(|| {
            system_prompt(
                st,
                scope,
                prefs.get("system_prompt").and_then(Value::as_str),
            )
        });
    let (mut all_tools, system) = if limits.can.tools == Some(false) {
        (Vec::new(), format!("{system}\n\n{NO_TOOLS}"))
    } else {
        (
            chat_tools(st, store, fleeting_ids(store).contains(id), Some(&key)),
            system,
        )
    };
    let task = schedules::Task::of(store, id);
    if let Some(task) = &task {
        task.limit(&mut all_tools);
    }
    let tools = if toolbox::on_demand(store) {
        let mut short = toolbox::short(&all_tools);
        // A run is told that it has a past, so the way there is in sight.
        if task.is_some() {
            let log = all_tools.iter().find(|t| t.name == schedule_log::LOG_TOOL);
            short.extend(log.cloned());
        }
        short
    } else {
        all_tools.clone()
    };
    let fixed = tokens::Parts::fixed(&system, &tools);
    let ratio = tokens::ratio(store, &key);
    let added = tokens::added(store, &key);
    let budget = history_room(&limits, max_out, added, ratio, &fixed);
    Setup {
        limits,
        max_out: max_out as u64,
        system,
        tools,
        all_tools,
        fixed,
        ratio,
        added,
        budget,
        compact_pct: prefs.get(COMPACT_PCT).and_then(Value::as_i64),
    }
}

/// For a model that cannot call tools.
const NO_TOOLS: &str = "This model cannot use tools, so none of the tools above are there: you cannot open, \
search or change notes. Answer from what the owner writes and attaches, and say so when a request needs a tool.";

/// What the owner themselves wrote and attached in the messages still sent whole.
fn own_words(messages: &[memora_state::assistant::Message]) -> i64 {
    let from = messages
        .iter()
        .rev()
        .find(|m| is_compact(m))
        .and_then(|m| m.meta.as_ref()?["keep_from"].as_i64())
        .unwrap_or(0);
    messages
        .iter()
        .filter(|m| m.role == "user" && m.id >= from && !is_compact(m))
        .map(|m| {
            let with = |v: &Value| v.as_str().map_or(0, tokens::prose);
            let extra = m.meta.as_ref();
            tokens::prose(&m.content)
                + extra.map_or(0, |v| with(&v["context"]) + with(&v["skill"]["text"]))
        })
        .sum()
}

/// How much history fits beside the rest, in this app's own estimate of tokens. `ratio` is how
/// the model's count compares with it, so the two must always be of the same moment.
fn history_room(
    limits: &limits::Limits,
    max_out: i64,
    added: i64,
    ratio: f64,
    fixed: &tokens::Parts,
) -> i64 {
    (((tokens::room(limits, max_out) - added) as f64 / ratio) as i64 - fixed.total()).max(1_000)
}

/// How full the chat's memory is for this model.
fn context_json(store: &Store, id: &str, stp: &Setup, model: &str) -> Value {
    let messages = store.messages(id).unwrap_or_default();
    let history = history_within(&messages, i64::MAX).0;
    let parts = stp.fixed.with(&history).owning(own_words(&messages));
    let parts = parts.at(stp.ratio, stp.added);
    let full = stp.fixed.total() + stp.fold_from();
    json!({
        "used": parts.total(),
        "parts": parts,
        "window": stp.limits.context,
        "window_from": stp.limits.context_from,
        "reserved_output": stp.max_out,
        "compact_at": tokens::real(full, stp.ratio) + stp.added,
        "compact_pct": stp.compact_pct,
        "can_compact": fold_at(&active(&messages), stp.fold_from(), stp.ratio, true).is_some(),
        "compactions": messages.iter().filter(|m| is_compact(m)).count(),
        "model": model,
        "spent": store.session_usage(id).unwrap_or_default(),
    })
}

/// What a chat is measured against: the point the owner picked for compacting, else the whole
/// window (the ring in the web app goes by the same).
fn room_of(context: &Value) -> i64 {
    let window = context["window"].as_i64().unwrap_or(0);
    match (&context["compact_pct"], context["compact_at"].as_i64()) {
        (Value::Number(_), Some(at)) => at.min(window),
        _ => window,
    }
}

const COMPACT_SYSTEM: &str = "You compact a chat between the owner of a notes vault and Mnemo, \
the agent that looks after it. Write a faithful summary that lets Mnemo carry on without the \
original messages: what the owner asked for and decided, their preferences, the notes and \
folders involved (exact paths), what Mnemo found and changed (exact paths), open questions and \
what was about to happen next. Short bullet points, in the language the owner wrote in. No \
preamble, no closing line.";

fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        format!("{}…", text.chars().take(max).collect::<String>())
    }
}

/// What a last turn has to weigh (in the model's own tokens) for Compact now to fold it too.
const WHOLE_FROM: i64 = 4_000;

/// The first message a compaction keeps as it is; `None` when there is nothing to fold. The
/// last two turns stay, or only the last one when two would crowd the window. `by_hand` (Compact
/// now) a long last turn is folded as well once it is answered: one question can have read
/// half the vault.
fn fold_at(
    active: &[&memora_state::assistant::Message],
    budget: i64,
    ratio: f64,
    by_hand: bool,
) -> Option<i64> {
    let users: Vec<i64> = active
        .iter()
        .filter(|m| m.role == "user")
        .map(|m| m.id)
        .collect();
    let size_from = |from: i64| -> i64 {
        active
            .iter()
            .filter(|m| m.id >= from)
            .map(|m| tokens::prose(&m.content))
            .sum()
    };
    let (last, end) = (*users.last()?, active.last()?);
    // A reply that ended in calls waits for something (an answer of the owner's, say).
    let answered = end.role == "assistant"
        && !end.content.trim().is_empty()
        && end
            .tool_calls
            .as_ref()
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty);
    if by_hand && answered && tokens::real(size_from(last), ratio) >= WHOLE_FROM {
        return Some(end.id + 1);
    }
    if users.len() < 2 {
        return None;
    }
    let two = users[users.len() - 2];
    let older = active.iter().any(|m| m.id < two);
    Some(if older && size_from(two) <= budget / 2 {
        two
    } else {
        last
    })
}

/// The messages still sent as they are: those since the last compaction's cut.
fn active(messages: &[memora_state::assistant::Message]) -> Vec<&memora_state::assistant::Message> {
    let from = messages
        .iter()
        .rev()
        .find(|m| is_compact(m))
        .and_then(|m| m.meta.as_ref()?["keep_from"].as_i64())
        .unwrap_or(0);
    messages
        .iter()
        .filter(|m| !is_compact(m) && m.id >= from)
        .collect()
}

/// Fold the older part of a chat into a summary written by the chat's model, keeping the
/// latest turn(s) as they are. `Ok(None)` when there is nothing older to fold.
#[allow(clippy::too_many_arguments)]
fn compact(
    store: &Store,
    id: &str,
    provider: &str,
    model: &str,
    ep: &Endpoint,
    stp: &Setup,
    by_hand: bool,
    on: &mut dyn FnMut(&str) -> bool,
) -> Result<Option<(usize, i64, String)>, String> {
    let msgs = store.messages(id).map_err(|e| e.to_string())?;
    let before = msgs.iter().rev().find(|m| is_compact(m));
    let summary = before.map(|c| c.content.clone()).unwrap_or_default();
    let active = active(&msgs);
    let Some(keep) = fold_at(&active, stp.fold_from(), stp.ratio, by_hand) else {
        return Ok(None);
    };
    let older: Vec<_> = active.iter().filter(|m| m.id < keep).collect();
    let mut t = String::new();
    if !summary.is_empty() {
        t.push_str(&format!("Summary of what came before:\n{summary}\n\n"));
    }
    for m in &older {
        match m.role.as_str() {
            "user" => {
                t.push_str(&format!("Owner: {}\n", m.content));
                if let Some(a) = m.meta.as_ref().and_then(|v| v["attach"].as_array()) {
                    let names: Vec<&str> = a.iter().filter_map(|x| x["path"].as_str()).collect();
                    if !names.is_empty() {
                        t.push_str(&format!("(attached: {})\n", names.join(", ")));
                    }
                }
            }
            "assistant" => {
                if !m.content.is_empty() {
                    t.push_str(&format!("Mnemo: {}\n", m.content));
                }
                for c in m
                    .tool_calls
                    .as_ref()
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    t.push_str(&format!(
                        "Mnemo used {} {}\n",
                        c["name"].as_str().unwrap_or(""),
                        clip(&c["arguments"].to_string(), 240)
                    ));
                }
            }
            _ => t.push_str(&format!(
                "Result of {}: {}\n",
                m.tool_name.as_deref().unwrap_or("a tool"),
                clip(&m.content, 500)
            )),
        }
    }
    // The newest part matters most when even the transcript is too long for the model.
    let cap = ((stp.budget * 4 * 7) / 10).max(8_000) as usize;
    let n = t.chars().count();
    if n > cap {
        t = format!("…{}", t.chars().skip(n - cap).collect::<String>());
    }
    let opts = Options {
        temperature: None,
        max_output: Some(1500),
        think: false,
        effort: None,
    };
    let turn = providers::run(
        ep,
        model,
        COMPACT_SYSTEM,
        &[Msg::User(t)],
        &[],
        &opts,
        &mut |part| match part {
            providers::Stream::Text(t) => on(t),
            providers::Stream::Think(_) | providers::Stream::Again => true,
        },
    )?;
    tokens::record(store, id, &format!("{provider}/{model}"), "summary", &turn);
    let text = turn.text.trim().to_string();
    if text.is_empty() {
        return Err("the model wrote an empty summary".into());
    }
    // Cut meanwhile (a steer or Stop): the chat has moved on without this summary.
    if !on("") {
        return Err("stopped".into());
    }
    let size = tokens::prose(&text);
    let mut meta = json!({"compact": true, "keep_from": keep, "messages": older.len(), "model": format!("{provider}/{model}")});
    // The whole chat was folded: what Mnemo answered last goes along word for word, since the
    // owner's next message is most likely about it.
    if let Some(end) = active.last().filter(|m| m.id < keep) {
        meta["answer"] = json!(clip(&end.content, 12_000));
    }
    store
        .append(
            id,
            &NewMessage {
                role: "assistant".into(),
                content: text.clone(),
                meta: Some(meta),
                ..Default::default()
            },
            memora_state::now(),
        )
        .map_err(|e| e.to_string())?;
    Ok(Some((older.len(), size, text)))
}

/// The owner's answers: `(the latest message approves a change, they said yes to the latest
/// sub-agent question, the latest message carries a standing OK such as an @mnemo request)`.
/// A yes to sub-agents holds until Mnemo asks about sub-agents again, also when the owner
/// wrote more in between ("where are they?").
fn latest_answer(store: &Store, id: &str) -> (bool, bool, bool) {
    let msgs = store.messages(id).unwrap_or_default();
    let sub_ask = |m: &memora_state::assistant::Message| {
        m.tool_calls
            .as_ref()
            .and_then(Value::as_array)
            .and_then(|cs| {
                cs.iter()
                    .find(|c| c["arguments"]["subagents"] == true)
                    .and_then(|c| c["id"].as_str().map(str::to_string))
            })
    };
    let last_ask = msgs
        .iter()
        .enumerate()
        .rev()
        .find_map(|(i, m)| sub_ask(m).map(|c| (i, c)));
    let subs_yes = last_ask.as_ref().is_some_and(|(i, call)| {
        let Some(j) = msgs.iter().enumerate().skip(i + 1).find_map(|(j, m)| {
            (m.role == "user"
                && m.meta.as_ref().is_some_and(|x| {
                    x["answer"]["approve"] == true
                        && x["answer"]["to"].as_str() == Some(call.as_str())
                }))
            .then_some(j)
        }) else {
            return false;
        };
        // Used up once sub-agents ran on it and the owner has written since.
        let ran = msgs.iter().enumerate().skip(j + 1).find_map(|(k, m)| {
            m.tool_calls
                .as_ref()
                .and_then(Value::as_array)
                .is_some_and(|cs| cs.iter().any(|c| c["name"] == roles::DELEGATE))
                .then_some(k)
        });
        ran.is_none_or(|k| !msgs[k + 1..].iter().any(|m| m.role == "user"))
    });
    let Some(meta) = msgs
        .iter()
        .rev()
        .find(|m| m.role == "user")
        .and_then(|m| m.meta.clone())
    else {
        return (false, subs_yes, false);
    };
    let subs_yes = subs_yes || meta["subs"] == true;
    let to = meta["answer"]["to"].as_str().unwrap_or("");
    let to_subs = !to.is_empty() && last_ask.as_ref().is_some_and(|(_, c)| c == to);
    // A yes to sub-agents never lets changes through.
    let yes = meta["answer"]["approve"] == true && !to_subs;
    (yes, subs_yes, meta["approved"] == true)
}

/// Whether the owner's latest message speaks of sub-agents, however they write it.
fn wants_subs(store: &Store, id: &str) -> bool {
    let msgs = store.messages(id).unwrap_or_default();
    let last = msgs.iter().rev().find(|m| m.role == "user");
    last.is_some_and(|m| {
        let t: String = m.content.to_lowercase();
        t.replace(['-', ' ', '_'], "").contains("subag") || t.contains("delegate")
    })
}

/// What a reply may do with changes to notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Changes {
    /// Not before the owner's OK in this chat.
    Ask,
    /// New notes and small edits go ahead; what is hard to follow afterwards waits for an OK.
    Small,
    Go,
    /// A scheduled run that only reads.
    Never,
    /// Each one waits in the owner's queue (see `memora_mcp::review`).
    Queue,
}

/// What Mnemo may do without asking, from the most careful to the freest (the preference
/// `permission`, picked beside the message box).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Notes never change.
    Read,
    /// Every change asks.
    Ask,
    /// Small edits go ahead, big changes ask.
    Big,
    /// Notes change without asking; sub-agents still ask.
    Free,
    /// Nothing asks.
    Auto,
}

impl Mode {
    pub(crate) const ALL: [Mode; 5] = [Mode::Read, Mode::Ask, Mode::Big, Mode::Free, Mode::Auto];

    pub(crate) fn word(self) -> &'static str {
        match self {
            Mode::Read => "read",
            Mode::Ask => "ask",
            Mode::Big => "big",
            Mode::Free => "free",
            Mode::Auto => "auto",
        }
    }

    fn of(prefs: &serde_json::Map<String, Value>) -> Mode {
        let set = prefs.get("permission").and_then(Value::as_str);
        Self::ALL
            .into_iter()
            .find(|m| Some(m.word()) == set)
            .unwrap_or(Mode::Ask)
    }

    /// What a reply in this mode may change; `ok`: the owner approved it.
    fn changes(self, ok: bool) -> Changes {
        match self {
            Mode::Read => Changes::Ask,
            Mode::Free | Mode::Auto => Changes::Go,
            _ if ok => Changes::Go,
            Mode::Big => Changes::Small,
            Mode::Ask => Changes::Ask,
        }
    }
}

/// Tools whose changes are big: a note or folder goes, moves, gets another name or all of its
/// text replaced, or many notes change at once.
const BIG_TOOLS: &[&str] = &[
    "save_memory",
    "soft_delete",
    "move_memory",
    "rename_memory",
    "merge_memory",
    "restore_memory",
    "move_folder",
    "rename_folder",
    "rename_tag",
    "merge_tag",
    "batch_create",
];

fn is_big(c: &ToolCall) -> bool {
    BIG_TOOLS.contains(&c.name.as_str())
        || (c.name.starts_with("kanban_")
            && ["op", "action"]
                .iter()
                .any(|k| matches!(c.arguments[*k].as_str(), Some("delete" | "remove"))))
}

/// The message a request answers (`reply_to`, its id, and `quote`, the part the owner picked), as
/// kept with the new one: `{to, role, text}`. An edited message keeps what it answered.
fn reply_meta(store: &Store, chat: &str, b: &Value) -> Result<Option<Value>, String> {
    const MAX: usize = 1_000;
    let find = |id: i64| {
        let all = store.messages(chat).unwrap_or_default();
        all.into_iter()
            .find(|m| m.id == id && matches!(m.role.as_str(), "user" | "assistant"))
    };
    let Some(to) = b["reply_to"].as_i64() else {
        return Ok(b["edit"]
            .as_i64()
            .and_then(find)
            .and_then(|m| m.meta)
            .map(|m| m["reply"].clone())
            .filter(Value::is_object));
    };
    let m = find(to).ok_or("the message you answer is not in this chat any more")?;
    let part = b["quote"].as_str().map(str::trim).filter(|q| !q.is_empty());
    let all = said(store, chat);
    let place = all
        .iter()
        .position(|x| x.id == to)
        .map(|i| format!("{} of {}", i + 1, all.len()));
    Ok(Some(json!({
        "to": to, "role": m.role, "text": clip(part.unwrap_or(m.content.trim()), MAX),
        "at": stamp(m.created_at), "place": place,
    })))
}

/// Whether running `tool` can change the vault.
fn changes_notes(tool: &str) -> bool {
    tool == PLACE_IMAGE || (TOOLS.contains(&tool) && !memora_mcp::activity::is_read_only(tool))
}

/// Run one of Mnemo's tools (all but ask_owner and delegate, which belong to the reply
/// itself). `sub`: the sub-agent running it (it cannot ask the owner for an OK).
pub(crate) fn exec_tool(
    st: &AppState,
    store: &Store,
    id: &str,
    who: &Caller,
    changes: Changes,
    c: &ToolCall,
    sub: Option<&str>,
) -> Result<Value, String> {
    let off = st.mcp.disabled_tools();
    if tools_off(store, sub.is_some()).contains(&c.name) {
        return Err(format!(
            "Not done: the owner switched {} off for {} (Settings, {NAME}).",
            c.name,
            if sub.is_some() { "sub-agents" } else { NAME }
        ));
    }
    let allowed = TOOLS.contains(&c.name.as_str()) && !off.contains(&c.name);
    let writes = changes_notes(&c.name)
        || (c.name == roles::GENERATE_IMAGE && c.arguments["note"].is_string());
    if writes && changes == Changes::Never {
        return Err("Not done: this scheduled task only reads. Say what you would change.".into());
    }
    if writes && changes == Changes::Queue {
        if !allowed {
            return Err(format!("Not done: {} cannot wait for approval.", c.name));
        }
        let why = who.on_behalf.as_deref().unwrap_or("");
        return st
            .mcp
            .ask_owner(
                who,
                &c.name,
                &c.arguments,
                why.strip_prefix(schedules::BY).unwrap_or(why),
            )
            .map_err(|e| format!("{e:#}"));
    }
    if writes
        && store
            .prefs()
            .ok()
            .and_then(|p| {
                p.get("permission")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .as_deref()
            == Some("read")
    {
        return Err("Not done: Mnemo is in Read only mode, so notes are not changed. Say what you would change; the owner can switch to another mode in the chat.".into());
    }
    if writes && !(changes == Changes::Go || changes == Changes::Small && !is_big(c)) {
        return Err(match sub {
            None => format!(
                "Not done: in this chat's mode {} for the owner's OK. Ask with ask_owner \
(say what you will change; give an option with approve: true such as \"Yes, go ahead\"), then make the change \
after they approve.",
                if changes == Changes::Small { "big changes wait" } else { "changes wait" }
            ),
            Some(_) => "Not done: this change waits for the owner's OK, which a sub-agent cannot ask for. Say in your \
answer what should change; Mnemo asks the owner."
                .into(),
        });
    }
    if c.name == VIEW_IMAGE {
        view_image(st, &c.arguments)
    } else if c.name == PLACE_IMAGE && !off.contains("upload_image") {
        place_image(st, who, &c.arguments)
    } else if c.name == SHOW_ITEMS {
        show_items(st, &c.arguments)
    } else if c.name == ANSWER_MESSAGE {
        answer_message(store, id, &c.arguments)
    } else if c.name == UPDATE_PLAN {
        plan::run(store, id, &c.arguments)
    } else if c.name == CURRENT_TIME {
        Ok(current_time(store, id))
    } else if c.name == schedule_log::LOG_TOOL {
        schedule_log::run(st, store, id, &c.arguments)
    } else if c.name == docs::SEARCH || c.name == docs::READ {
        docs::run(st, &c.name, &c.arguments)
    } else if [
        SEARCH_CHATS,
        READ_CHAT,
        LIST_CHATS,
        LIST_ARTIFACTS,
        READ_ARTIFACT,
    ]
    .contains(&c.name.as_str())
    {
        chat_tool(store, &c.name, &c.arguments, id)
    } else if [owner::REMEMBER, owner::UPDATE, owner::FORGET].contains(&c.name.as_str()) {
        if sub.is_some() || fleeting_ids(store).contains(id) || !owner::learning(store) {
            Err("Not kept: nothing is learned about the owner here.".into())
        } else {
            owner::run(store, &c.name, &c.arguments)
        }
    } else if c.name == roles::DESCRIBE_IMAGE {
        roles::describe_image(st, store, &c.arguments)
    } else if c.name == roles::GENERATE_IMAGE {
        roles::generate_image(st, store, id, who, &c.arguments)
    } else if allowed {
        // Everything at once would not fit an answer: without arguments it gets the newest.
        let newest = json!({"sort": "updated"});
        let bare = c.name == "list_memory" && c.arguments.as_object().is_none_or(|a| a.is_empty());
        st.mcp
            .call_tool_by(&c.name, if bare { &newest } else { &c.arguments }, who)
            .map_err(|e| e.to_string())
    } else {
        Err(format!("{} is not one of {NAME}'s tools", c.name))
    }
}

/// Fold the older turns into a summary, shown in the chat as it is written. False when nobody
/// is there to read it.
fn fold(
    store: &Store,
    id: &str,
    provider: &str,
    model: &str,
    ep: &Endpoint,
    stp: &Setup,
    tx: &tokio::sync::mpsc::UnboundedSender<String>,
) -> bool {
    if !send(tx, json!({"type": "compacting"})) {
        return false;
    }
    // The summary streams into the divider as it is written.
    let mut on_sum = |t: &str| send(tx, json!({"type": "compact_text", "delta": t}));
    match compact(store, id, provider, model, ep, stp, false, &mut on_sum) {
        Ok(Some((n, t, summary))) => {
            send(
                tx,
                json!({"type": "compacted", "messages": n, "tokens": t, "summary": summary}),
            );
            live::notify(id, &json!({"type": "compacted"}));
        }
        Ok(None) => {}
        Err(e) => {
            send(
                tx,
                json!({"type": "notice", "text": format!("Could not compact the chat ({e}); older messages are left out instead.")}),
            );
        }
    }
    true
}

/// No thinking fields for a model the owner says does not think.
fn quiet(opts: &mut Options, stp: &Setup) {
    if stp.limits.can.thinking == Some(false) {
        (opts.think, opts.effort) = (false, None);
    }
}

/// What [`ask`] says when the owner wanted the answer before the model began it.
const NOW: &str = "answer now";

const NOW_NOTE: &str =
    "The owner wants the answer now. Stop thinking it over and answer from what \
     you already have, as well as you can. Use no more tools unless there is no answer without \
     one, and say in a few words what you did not get to check.";

/// Ask the model for one step. The request runs on a thread of its own, so this can leave it
/// while it thinks without a word: when the owner stops the reply (`gone`), or wants the answer
/// now (`now`) and no text has come yet. The request left behind ends with the next thing the
/// model says.
#[allow(clippy::too_many_arguments)]
fn ask(
    now: Option<&std::sync::atomic::AtomicBool>,
    gone: &dyn Fn() -> bool,
    ep: &Endpoint,
    model: &str,
    system: &str,
    history: &[Msg],
    tools: &[ToolDef],
    opts: &Options,
    on: &mut dyn FnMut(providers::Stream) -> bool,
) -> Result<providers::Turn, String> {
    use std::sync::mpsc::{channel, RecvTimeoutError};
    enum Part {
        Text(String),
        Think(String),
        Again,
        End(Box<Result<providers::Turn, String>>),
    }
    let (to, from) = channel();
    let (ep, model, system) = (ep.clone(), model.to_string(), system.to_string());
    let (history, tools, opts) = (history.to_vec(), tools.to_vec(), opts.clone());
    let secs = providers::read_timeout();
    std::thread::spawn(move || {
        let res = providers::with_read_timeout(secs, || {
            providers::run_step(&ep, &model, &system, &history, &tools, &opts, &mut |p| {
                to.send(match p {
                    providers::Stream::Text(t) => Part::Text(t.into()),
                    providers::Stream::Think(t) => Part::Think(t.into()),
                    providers::Stream::Again => Part::Again,
                })
                .is_ok()
            })
        });
        let _ = to.send(Part::End(Box::new(res)));
    });
    let mut wrote = false;
    loop {
        let go_on = match from.recv_timeout(std::time::Duration::from_millis(150)) {
            Ok(Part::Text(t)) => {
                wrote |= !t.trim().is_empty();
                on(providers::Stream::Text(&t))
            }
            Ok(Part::Think(t)) => on(providers::Stream::Think(&t)),
            Ok(Part::Again) => {
                wrote = false;
                on(providers::Stream::Again)
            }
            Ok(Part::End(res)) => return *res,
            Err(RecvTimeoutError::Timeout) => !gone(),
            Err(RecvTimeoutError::Disconnected) => {
                return Err("the provider stopped the reply".into())
            }
        };
        if !go_on {
            return Err("stopped".into());
        }
        if !wrote && now.is_some_and(|n| n.load(std::sync::atomic::Ordering::Relaxed)) {
            return Err(NOW.into());
        }
    }
}

/// Run a tool from a chat's or sub-agent's own list, `find_tools` included.
#[allow(clippy::too_many_arguments)]
pub(crate) fn exec_listed(
    st: &AppState,
    store: &Store,
    id: &str,
    who: &Caller,
    changes: Changes,
    tools: &[ToolDef],
    c: &ToolCall,
    sub: Option<&str>,
) -> Result<Value, String> {
    if c.name == toolbox::FIND {
        return toolbox::find(tools, &c.arguments);
    }
    if let Some(e) = toolbox::unreadable(c) {
        return Err(e);
    }
    let c = &toolbox::read(tools, c);
    toolbox::check(tools, c)?;
    exec_tool(st, store, id, who, changes, c, sub)
}

#[allow(clippy::too_many_arguments)]
fn run_agent(
    st: &AppState,
    store: &'static Store,
    id: &str,
    scope: &str,
    provider: &str,
    model: &str,
    ep: &Endpoint,
    tx: &tokio::sync::mpsc::UnboundedSender<String>,
    on_behalf: &str,
) -> Outcome {
    // How long the reply took, kept on each stored answer (`took_ms`) and sent with `done`, so
    // the chat shows the same time whether it was watched or opened later.
    let began = Instant::now();
    let mut took = 0u64;
    let prefs = store.prefs().unwrap_or_default();
    let (mut provider, mut model, mut ep) = (provider.to_string(), model.to_string(), ep.clone());
    let mut stp = setup(st, store, id, scope, &provider, &model);
    // How hard the model thinks: the owner's pick in the chat (off, low, medium, high), or
    // the model's own default.
    let level = prefs
        .get(THINKING)
        .and_then(Value::as_str)
        .unwrap_or("auto")
        .to_string();
    let mut opts = Options {
        temperature: prefs.get("temperature").and_then(Value::as_f64),
        max_output: Some(stp.max_out),
        ..Default::default()
    };
    opts.set_level(&ep, &model, &level);
    quiet(&mut opts, &stp);
    // Models to carry on with when this one fails, in the owner's order.
    let mut fallbacks = fallback_chain(store, &provider, &model).into_iter();
    // The model that failed before a fallback took over (noted on the next stored reply).
    let mut fell_from: Option<String> = None;
    let mode = Mode::of(&prefs);
    let auto = matches!(mode, Mode::Auto | Mode::Free);
    let steps = prefs
        .get("max_steps")
        .and_then(Value::as_u64)
        .map_or(if auto { AUTO_STEPS } else { DEFAULT_STEPS }, |n| {
            n as usize
        });
    // Ask first: changes wait for the owner's OK, given by answering an ask_owner question
    // with an option marked approve; that OK holds for this reply.
    // The owner's latest answer, and whether it answered the question about sub-agents (a
    // yes to that spends tokens; it never lets changes through, and the other way round).
    let (yes, subs_yes, said_ok) = latest_answer(store, id);
    let task = schedules::Task::of(store, id);
    let changes = match &task {
        Some(t) => t.changes,
        None => mode.changes(yes || said_ok),
    };
    // Sub-agents spend tokens of their own: only Full auto starts them without asking, unless
    // the owner turned that question off. Without their yes, and unless they spoke of
    // sub-agents themselves, a reply starts a few at most.
    let subs_ok = mode == Mode::Auto || !roles::confirm_first(store) || subs_yes || task.is_some();
    let mut subs_left = if subs_yes || wants_subs(store, id) {
        usize::MAX
    } else {
        roles::FREE_SUBS
    };
    // Near full, or at the point the owner picked: fold the older turns into a summary before this turn (the whole chat stays
    // in memory, just shorter). If that fails, the oldest turns are left out instead.
    let so_far = store.messages(id).unwrap_or_default();
    let full = history_tokens(&so_far) > stp.fold_from()
        && fold_at(&active(&so_far), stp.fold_from(), stp.ratio, false).is_some();
    if full && !fold(store, id, &provider, &model, &ep, &stp, tx) {
        return Outcome::Stopped;
    }
    let who = caller_for(on_behalf);
    let (mut tin, mut tout, mut requests) = (0u64, 0u64, 0u64);
    // The reply's last stored answer.
    let mut answer = None;
    // For the limit of a scheduled run, estimated where the provider does not count.
    let mut spent = 0i64;
    let mut key = format!("{provider}/{model}");
    let title = store.session(id).ok().flatten().map(|s| s.title);
    let start = json!({"type": "start", "model": key, "title": title, "context": context_json(store, id, &stp, &key)});
    if !send(tx, start) {
        return Outcome::Stopped;
    }
    // The chat's open plan as this reply starts (a stopped reply left it as it was), read
    // once so every step sends the same words.
    let plan_note = plan::prompt_text(store, id);
    // Tools run since Mnemo last touched its plan.
    let mut off_plan = 0;
    let mut step = 0;
    // Whether this reply already had the model name the chat.
    let named = std::cell::Cell::new(false);
    // A request the model found too long is made smaller and sent once more.
    let mut shortened = false;
    // Set when the owner wants the answer now, and whether this reply has taken it up.
    let now = live::wants_now(id);
    let mut hurried = false;
    let gone = || tx.is_closed();
    // The model was seen thinking; and what it thought in a request that was left, which is
    // stored with the answer that came instead.
    let thought = std::cell::Cell::new(false);
    let mulled = std::cell::RefCell::new(String::new());
    while step < steps {
        if let Some(max) = task.as_ref().map(|t| t.max_tokens) {
            if spent >= max {
                let why = format!("this run reached its limit of {max} tokens and stopped");
                return fail_turn(store, id, tx, &model, &why);
            }
        }
        // The owner asked for the answer while a tool ran, or while the model was thinking.
        if !hurried && now.load(std::sync::atomic::Ordering::Relaxed) {
            hurried = true;
            send(tx, json!({"type": "now"}));
        }
        if hurried {
            opts.set_least(&ep, &model, thought.get());
            quiet(&mut opts, &stp);
        }
        let want = (!hurried).then_some(&*now);
        // What the last step read is in the chat's memory now: its meter keeps up with the reply.
        if step > 0 {
            send(
                tx,
                json!({"type": "context", "context": context_json(store, id, &stp, &key)}),
            );
        }
        let stored = store.messages(id).unwrap_or_default();
        let (mut history, trimmed) = history_within(&stored, stp.budget);
        fill_images(st, &mut history);
        if let Some(note) = &plan_note {
            with_note(&mut history, note);
        }
        if hurried {
            with_note(&mut history, NOW_NOTE);
        }
        if trimmed && (step == 0 || full) {
            send(
                tx,
                json!({"type": "notice", "text": "Older messages were left out to fit the model's context."}),
            );
        }
        let got = std::cell::Cell::new(false);
        // What this step wrote so far: kept when the owner stops or cuts the reply.
        let partial = std::cell::RefCell::new(String::new());
        let mut on = |part: providers::Stream| {
            got.set(true);
            // The model answers: now it can name the chat too, without holding up the reply.
            if !named.replace(true) {
                name_chat(store, id, &key, &model, &ep);
            }
            match part {
                providers::Stream::Text(t) => {
                    partial.borrow_mut().push_str(t);
                    send(tx, json!({"type": "text", "delta": t}))
                }
                providers::Stream::Think(t) => {
                    thought.set(true);
                    mulled.borrow_mut().push_str(t);
                    send(tx, json!({"type": "thinking", "delta": t}))
                }
                providers::Stream::Again => {
                    partial.borrow_mut().clear();
                    mulled.borrow_mut().clear();
                    send(tx, json!({"type": "again"}))
                }
            }
        };
        let (system, tools) = (&stp.system, &stp.tools);
        // A model that failed on pictures before gets them as text from the start, quietly:
        // the owner only hears of it when a picture they just sent could not be read.
        if blind_in(store, &key) && history.iter().any(|m| matches!(m, Msg::UserImages { .. })) {
            let fresh = newest_has_pictures(&history);
            let seen = roles::describe_history(st, store, &mut history);
            strip_images(&mut history);
            if step == 0 && fresh && seen == 0 {
                send(tx, unread_pictures(store));
            }
        }
        let with_pictures = history
            .iter()
            .any(|m| matches!(m, Msg::UserImages { images, .. } if images.iter().any(|i| !i.data.is_empty())));
        let mut res = if with_pictures {
            providers::with_read_timeout(60, || {
                ask(
                    want, &gone, &ep, &model, system, &history, tools, &opts, &mut on,
                )
            })
        } else {
            ask(
                want, &gone, &ep, &model, system, &history, tools, &opts, &mut on,
            )
        };
        // Pictures in the request and it failed (some routers time out or fail without a
        // word on a model that cannot see): try once at once without them, before any
        // retry, and remember that model.
        if let Err(e) = &res {
            let pictures = history
                .iter()
                .any(|m| matches!(m, Msg::UserImages { images, .. } if images.iter().any(|i| !i.data.is_empty())));
            if pictures && e != "stopped" && e != NOW && !got.get() && !tx.is_closed() {
                let mut plain = history.clone();
                let plain_before = history.clone();
                let seen = roles::describe_history(st, store, &mut plain);
                let stripped = strip_images(&mut plain);
                if seen > 0 || stripped {
                    let again = ask(
                        want, &gone, &ep, &model, system, &plain, tools, &opts, &mut on,
                    );
                    if again.is_ok() {
                        mark_blind_in(store, &key);
                        pictures_note(tx, store, seen, newest_has_pictures(&plain_before));
                        history = plain;
                        res = again;
                    }
                }
            }
        }
        // A provider that is briefly down or busy (502, 503, 429, a dropped connection) is
        // asked again a few times, over about half a minute, before the owner sees an error;
        // only while nothing of this step has streamed yet, so no text is repeated.
        // With a fallback model lined up, one quick retry, then the next model takes over.
        let waits: &[u64] = if fallbacks.len() > 0 {
            &RETRY_WAITS[..1]
        } else {
            &RETRY_WAITS
        };
        for (n, wait) in waits.iter().enumerate() {
            match &res {
                Err(e) if transient(e) && !got.get() => {
                    let note = format!(
                        "{model} did not answer ({}); trying again in {wait} s ({}/{})…",
                        why_failed(e),
                        n + 1,
                        waits.len()
                    );
                    if !send(tx, json!({"type": "notice", "text": note})) {
                        return Outcome::Stopped;
                    }
                    std::thread::sleep(std::time::Duration::from_secs(*wait));
                    res = ask(
                        want, &gone, &ep, &model, system, &history, tools, &opts, &mut on,
                    );
                }
                _ => break,
            }
        }
        // A model without eyes: say so and ask again with the pictures as text.
        if let Err(e) = &res {
            if refuses_images(e) {
                // The image model, when one is set, looks at them and the chat model reads that.
                let fresh = newest_has_pictures(&history);
                let seen = roles::describe_history(st, store, &mut history);
                let stripped = strip_images(&mut history);
                if seen > 0 || stripped {
                    mark_blind_in(store, &key);
                    pictures_note(tx, store, seen, fresh);
                    res = ask(
                        want, &gone, &ep, &model, system, &history, tools, &opts, &mut on,
                    );
                }
            }
        }
        let res = res.and_then(|mut t| {
            for s in std::mem::take(&mut t.spoiled) {
                tin += s.input_tokens.unwrap_or(0);
                tout += s.output_tokens.unwrap_or(0);
                spent += (s.input_tokens.unwrap_or(0) + s.output_tokens.unwrap_or(0)) as i64;
                requests += 1;
                tokens::record(store, id, &key, "chat", &s);
            }
            if t.broken {
                Err(providers::BROKEN.into())
            } else {
                Ok(t)
            }
        });
        let turn = match res {
            Ok(t) => t,
            // The same step again, without the thinking.
            Err(e) if e == NOW => {
                let sent = tokens::real(stp.fixed.with(&history).total(), stp.ratio) + stp.added;
                tokens::record_cut(store, id, &key, sent, &mulled.borrow());
                continue;
            }
            // Stopped or cut for a newer message: whoever cut it kept what it wrote so far.
            Err(e) if e == "stopped" || tx.is_closed() => {
                let sent = tokens::real(stp.fixed.with(&history).total(), stp.ratio) + stp.added;
                tokens::record_cut(store, id, &key, sent, &partial.borrow());
                return Outcome::Stopped;
            }
            Err(e) if !shortened && !got.get() && limits::too_long(&e).is_some() => {
                shortened = true;
                let sent = tokens::real(stp.fixed.with(&history).total(), stp.ratio) + stp.added;
                let named = limits::too_long(&e).flatten();
                // Without a figure: somewhat under what was just refused.
                let window = named.unwrap_or(sent * 8 / 10 + stp.max_out as i64);
                limits::learn(store, &key, window);
                stp = setup(st, store, id, scope, &provider, &model);
                opts.max_output = Some(stp.max_out);
                if !fold(store, id, &provider, &model, &ep, &stp, tx) {
                    return Outcome::Stopped;
                }
                continue;
            }
            Err(e) if fallbacks.len() > 0 => {
                // Carry on with the next model the owner lined up; what the failed one
                // started writing is dropped (the new one answers the step again).
                let mut next = None;
                for (p, m) in fallbacks.by_ref() {
                    if let Ok(x) = endpoint(st, store, &p) {
                        next = Some((p, m, x));
                        break;
                    }
                }
                let Some((p, m, x)) = next else {
                    return fail_turn(store, id, tx, &model, &e);
                };
                let to = format!("{p}/{m}");
                if !send(
                    tx,
                    json!({"type": "fallback", "from": key, "model": to, "reason": why_failed(&e), "detail": providers::condense_error(&e)}),
                ) {
                    return Outcome::Stopped;
                }
                // The chat keeps the model that answered from now on.
                let _ = store.update_session(id, None, Some(&to), None, None);
                fell_from = Some(key.clone());
                (provider, model, ep, key) = (p, m, x, to);
                stp = setup(st, store, id, scope, &provider, &model);
                opts.max_output = Some(stp.max_out);
                opts.set_level(&ep, &model, &level);
                quiet(&mut opts, &stp);
                continue;
            }
            Err(e) => return fail_turn(store, id, tx, &model, &e),
        };
        // Its first step may be tool calls alone, which stream nothing.
        if !named.replace(true) {
            name_chat(store, id, &key, &model, &ep);
        }
        tin += turn.input_tokens.unwrap_or(0);
        tout += turn.output_tokens.unwrap_or(0);
        requests += 1;
        spent += turn.input_tokens.map_or_else(
            || tokens::real(stp.fixed.with(&history).total(), stp.ratio) + stp.added,
            |n| n as i64,
        ) + turn
            .output_tokens
            .map_or(turn.text.len() as i64 / 4, |n| n as i64);
        tokens::record(store, id, &key, "chat", &turn);
        tokens::learn(store, &key, stp.fixed.with(&history).total(), &turn);
        stp.ratio = tokens::ratio(store, &key);
        stp.added = tokens::added(store, &key);
        stp.budget = history_room(
            &stp.limits,
            stp.max_out as i64,
            stp.added,
            stp.ratio,
            &stp.fixed,
        );
        // Delegating before the owner's OK: the step asks them first instead (stored as the
        // question it is, so it shows the same way after a reload).
        let mut turn = turn;
        turn.calls = turn.calls.into_iter().map(toolbox::meant).collect();
        // (A switched-off delegate is refused below, without asking the owner first.)
        if !subs_ok
            && turn.calls.iter().any(|c| c.name == roles::DELEGATE)
            && !tools_off(store, false).contains(roles::DELEGATE)
        {
            turn.calls = roles::confirm_calls(
                store,
                id,
                &key,
                &turn.calls,
                tokens::real(stp.fixed.total(), stp.ratio) + stp.added,
            );
        }
        // Sub-agents still at work in the background when Mnemo would end: the reply waits
        // for them (as a call to agents wait), then Mnemo answers from what they found.
        if turn.calls.is_empty() && !agents::pending(id).is_empty() {
            turn.calls.push(ToolCall {
                id: format!("wait_{}", memora_state::now()),
                name: agents::AGENTS_TOOL.into(),
                arguments: json!({"action": "wait", "seconds": 900}),
                via: false,
            });
            // The provider's own record of this turn has no such call.
            turn.raw = None;
        }
        let calls_json = (!turn.calls.is_empty()).then(|| {
            json!(turn
                .calls
                .iter()
                .map(|c| {
                    let mut v = json!({"id": c.id, "name": c.name, "arguments": c.arguments});
                    if c.via {
                        v["via"] = json!(true);
                    }
                    v
                })
                .collect::<Vec<_>>())
        });
        let mut meta = json!({"model": format!("{provider}/{model}"), "input_tokens": turn.input_tokens, "output_tokens": turn.output_tokens});
        if let Some(f) = fell_from.take() {
            meta["fallback_from"] = json!(f);
        }
        // A model that showed its thinking can think: the chat offers it a thinking level.
        if !turn.thinking.trim().is_empty() {
            learn_thinker(store, &key);
        }
        let mulled = std::mem::take(&mut *mulled.borrow_mut());
        let thinking = match (hurried, turn.thinking.trim()) {
            (true, t) if !mulled.trim().is_empty() && !mulled.contains(t) => {
                format!("{}\n\n{t}", mulled.trim())
            }
            (true, _) if !mulled.trim().is_empty() => mulled.trim().to_string(),
            (_, t) => t.to_string(),
        };
        if !thinking.is_empty() {
            meta["thinking"] = json!(thinking);
        }
        if let Some(raw) = &turn.raw {
            meta["raw"] = raw.clone();
        }
        took = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX);
        meta["took_ms"] = json!(took);
        // Cut while the model answered: the chat has moved on, this answer is dropped.
        if tx.is_closed() {
            return Outcome::Stopped;
        }
        answer = store
            .append(
                id,
                &NewMessage {
                    role: "assistant".into(),
                    content: turn.text.clone(),
                    tool_calls: calls_json,
                    meta: Some(meta),
                    ..Default::default()
                },
                memora_state::now(),
            )
            .ok();
        // What was streamed so far is in the chat now: a cut keeps nothing of it twice.
        send(tx, json!({"type": "saved"}));
        if turn.calls.is_empty() {
            break;
        }
        let mut asked = false;
        // Sub-agents asked in this step work at the same time; their cards show at once.
        // (A scheduled run has none.)
        let mut over = BTreeSet::new();
        let mut team: Vec<ToolCall> = Vec::new();
        for c in turn.calls.iter().filter(|c| c.name == roles::DELEGATE) {
            if task.is_some() {
                break;
            } else if subs_left == 0 {
                over.insert(c.id.clone());
            } else {
                subs_left -= 1;
                team.push(c.clone());
            }
        }
        let mut delegated = roles::delegate_all(
            st,
            store,
            id,
            on_behalf,
            changes,
            &team,
            tx,
            roles::Main {
                key: key.clone(),
                model: model.clone(),
                ep: ep.clone(),
                system: stp.system.clone(),
                budget: stp.budget,
            },
        );
        if tx.is_closed() {
            return Outcome::Stopped;
        }
        for c in &turn.calls {
            if !delegated.contains_key(&c.id)
                && !send(
                    tx,
                    json!({"type": "tool_start", "id": c.id, "name": c.name, "args": c.arguments}),
                )
            {
                return Outcome::Stopped;
            }
            let started = Instant::now();
            // A question the owner switched off is refused like any tool; the sub-agent OK
            // question Memora itself asks still goes through.
            let listed = || stp.all_tools.iter().any(|t| t.name == c.name);
            let res = if task.is_some()
                && c.name != toolbox::FIND
                && c.name != memora_mcp::toolset::USE
                && !listed()
            {
                Err(format!("{} is not available in a scheduled run", c.name))
            } else if over.contains(&c.id) {
                Err(format!(
                    "Not started: a reply starts {} sub-agents at most unless the owner asks for more. Do the rest \
yourself, or tell the owner what is left and let them choose.",
                    roles::FREE_SUBS
                ))
            } else if c.name == ASK_OWNER
                && (c.arguments["subagents"] == true
                    || !tools_off(store, false).contains(ASK_OWNER))
            {
                match ask_check(&c.arguments) {
                    Ok(q) => {
                        asked = true;
                        let mut ev = q.clone();
                        ev["type"] = json!("ask");
                        ev["id"] = json!(c.id);
                        send(tx, ev);
                        Ok(
                            json!({"asked": true, "note": "The owner's answer comes as their next message."}),
                        )
                    }
                    Err(e) => Err(e),
                }
            } else if let Some(r) = delegated.remove(&c.id) {
                r
            } else if c.name == agents::AGENTS_TOOL {
                agents::run(st, store, id, &c.arguments, &|| tx.is_closed(), &|mut v| {
                    v["type"] = json!("agents");
                    send(tx, v);
                })
            } else {
                exec_listed(st, store, id, &who, changes, &stp.all_tools, c, None)
            };
            let ms = started.elapsed().as_millis() as u64;
            off_plan = if c.name == UPDATE_PLAN {
                0
            } else {
                off_plan + 1
            };
            let remind = (off_plan >= plan::REMIND_AFTER)
                .then(|| plan::reminder(store, id))
                .flatten();
            let (ok, output, line) = match &res {
                Ok(v) => {
                    let mut out = match (&remind, v) {
                        (Some(now), Value::Object(m)) => {
                            off_plan = 0;
                            let mut m = m.clone();
                            // Sorts first, so a long answer cut short keeps it.
                            m.insert("_your_plan_now".into(), json!(now));
                            Value::Object(m).to_string()
                        }
                        _ => v.to_string(),
                    };
                    if out.len() > TOOL_RESULT_MAX {
                        out = format!(
                            "{}… (cut at {TOOL_RESULT_MAX} characters)",
                            out.chars().take(TOOL_RESULT_MAX).collect::<String>()
                        );
                    }
                    (true, out, summary(v))
                }
                Err(e) => (false, json!({"error": e}).to_string(), e.clone()),
            };
            if tx.is_closed() {
                return Outcome::Stopped;
            }
            let _ = store.append(
                id,
                &NewMessage {
                    role: "tool".into(),
                    content: output,
                    tool_call_id: Some(c.id.clone()),
                    tool_name: Some(c.name.clone()),
                    meta: Some(json!({"ok": ok, "ms": ms, "summary": line})),
                    ..Default::default()
                },
                memora_state::now(),
            );
            // What was streamed so far is in the chat now: a cut keeps nothing of it twice.
            send(tx, json!({"type": "saved"}));
            let mut end = json!({"type": "tool_end", "id": c.id, "name": c.name, "ok": ok, "summary": line, "ms": ms});
            // The plan as it is now, for the checklist above the message box.
            if c.name == UPDATE_PLAN {
                if let Ok(v) = &res {
                    end["plan"] = v["steps"].clone();
                }
            }
            // Cards to show right away (the chat draws them from this).
            if c.name == ANSWER_MESSAGE {
                if let Ok(v) = &res {
                    end["output"] = v.clone();
                }
            }
            if c.name == SHOW_ITEMS {
                if let Ok(v) = &res {
                    end["shown"] = v["shown"].clone();
                }
            }
            // Sub-agent answers and images show in their card as soon as they are back.
            if [
                roles::DELEGATE,
                agents::AGENTS_TOOL,
                roles::DESCRIBE_IMAGE,
                roles::GENERATE_IMAGE,
            ]
            .contains(&c.name.as_str())
            {
                if let Ok(v) = &res {
                    end["output"] = v.clone();
                }
            }
            if !send(tx, end) {
                return Outcome::Stopped;
            }
        }
        // A question for the owner ends the reply: their answer is the next message.
        if asked {
            break;
        }
        step += 1;
        if step == steps {
            send(
                tx,
                json!({"type": "notice", "text": format!("{NAME} stopped after {steps} steps; say \"continue\" to go on.")}),
            );
        }
    }
    // Still named by the first words of its question (the model could not name it before):
    // asked again, now with the answer to go by.
    name_chat(store, id, &key, &model, &ep);
    let title = store.session(id).ok().flatten().map(|s| s.title);
    let context = context_json(store, id, &stp, &key);
    // Kept with the reply: the chat goes on, and its line keeps saying what was held then and
    // what the reply took, answers asked for again included.
    if let Some(answer) = answer {
        let _ = store.note_meta(answer, "took", &json!([tin, tout, requests]));
        let _ = store.note_meta(
            answer,
            "memory",
            &json!([context["used"], room_of(&context)]),
        );
    }
    send(
        tx,
        json!({"type": "done", "input_tokens": tin, "output_tokens": tout, "requests": requests, "title": title, "context": context, "ms": took}),
    );
    Outcome::Done
}

/// A reply that failed (no model left to try): the error is stored, so the chat shows it
/// with Try again.
fn fail_turn(
    store: &Store,
    id: &str,
    tx: &tokio::sync::mpsc::UnboundedSender<String>,
    model: &str,
    e: &str,
) -> Outcome {
    if tx.is_closed() {
        return Outcome::Stopped;
    }
    let _ = store.append(
        id,
        &NewMessage {
            role: "assistant".into(),
            content: String::new(),
            meta: Some(json!({"error": e, "model": model})),
            ..Default::default()
        },
        memora_state::now(),
    );
    send(tx, json!({"type": "error", "message": e}));
    Outcome::Failed
}

/// The preference with the models seen thinking (`["provider/model", …]`): their chat offers
/// a thinking level even when the name says nothing.
const THINKERS: &str = "thinkers";

/// Models known to think: the ones seen thinking (learned once from the stored chats).
fn thinkers(store: &Store) -> BTreeSet<String> {
    let prefs = store.prefs().unwrap_or_default();
    if let Some(a) = prefs.get(THINKERS).and_then(Value::as_array) {
        return a
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
    }
    let mut out = BTreeSet::new();
    for sess in store.sessions().unwrap_or_default() {
        for m in store.messages(&sess.id).unwrap_or_default() {
            if let Some(meta) = m.meta.as_ref() {
                if meta["thinking"]
                    .as_str()
                    .is_some_and(|t| !t.trim().is_empty())
                {
                    if let Some(k) = meta["model"].as_str() {
                        out.insert(k.to_string());
                    }
                }
            }
        }
    }
    let _ = store.set_pref(THINKERS, &json!(out.iter().collect::<Vec<_>>()));
    out
}

fn learn_thinker(store: &Store, key: &str) {
    let mut t = thinkers(store);
    if t.insert(key.to_string()) {
        let list: Vec<&String> = t.iter().rev().take(300).collect();
        let _ = store.set_pref(THINKERS, &json!(list));
    }
}

/// The preference with the models to carry on with when a chat's model fails, in order
/// (`["provider/model", …]`, five at most).
pub(crate) const FALLBACKS: &str = "fallback_models";
/// The preference with how hard models think: `auto` (the model's own), `off`, `low`,
/// `medium` or `high`.
const THINKING: &str = "thinking";

/// The fallback models for a reply on `provider/model`: the owner's list, without that model,
/// only providers that can be used now.
fn fallback_chain(store: &Store, provider: &str, model: &str) -> Vec<(String, String)> {
    let me = format!("{provider}/{model}");
    let providers = store.providers().unwrap_or_default();
    let mut out: Vec<(String, String)> = Vec::new();
    for k in store
        .prefs()
        .unwrap_or_default()
        .get(FALLBACKS)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        let Some((p, m)) = k.split_once('/') else {
            continue;
        };
        let ok = providers
            .iter()
            .any(|x| x.id == p && x.enabled && (!x.api_key.is_empty() || x.kind == "custom"));
        if k != me && ok && !m.is_empty() && !out.iter().any(|(a, b)| a == p && b == m) {
            out.push((p.to_string(), m.to_string()));
        }
    }
    out
}

#[cfg(test)]
mod tests {

    #[test]
    fn mnemo_can_see_and_clear_changes_from_outside() {
        for t in ["list_outside", "mark_seen"] {
            assert!(super::TOOLS.contains(&t), "{t} missing from Mnemo's tools");
            assert!(
                super::FEATURES.contains(t),
                "{t} missing from Mnemo's features"
            );
        }
        assert!(super::FEATURES.starts_with(super::FEATURES_MARK));
    }

    #[test]
    fn each_mode_lets_through_what_it_says() {
        use super::{is_big, Changes, Mode};
        let call = |name: &str, args: serde_json::Value| super::providers::ToolCall {
            id: "1".into(),
            name: name.into(),
            arguments: args,
            via: false,
        };
        let of = |w: &str| Mode::of(serde_json::json!({ "permission": w }).as_object().unwrap());
        assert_eq!(of("big").changes(false), Changes::Small);
        assert_eq!(of("big").changes(true), Changes::Go);
        assert_eq!(of("free").changes(false), Changes::Go);
        assert_eq!(of("ask").changes(false), Changes::Ask);
        assert_eq!(of("read").changes(true), Changes::Ask);
        assert_eq!(of("?"), Mode::Ask);
        let none = serde_json::json!({});
        assert!(is_big(&call("soft_delete", none.clone())));
        assert!(!is_big(&call("patch_memory", none.clone())));
        assert!(!is_big(&call("kanban_card", none)));
        assert!(is_big(&call(
            "kanban_card",
            serde_json::json!({"action": "delete"})
        )));
        for t in super::BIG_TOOLS {
            assert!(super::TOOLS.contains(t), "{t} is not a tool of Mnemo's");
        }
    }

    #[test]
    fn a_reply_carries_the_message_it_answers() {
        use memora_state::assistant::{NewMessage, Store};
        let s = Store::open_memory().unwrap();
        s.create_session("r1", "t", "global", "", 1).unwrap();
        let add = |role: &str, text: &str, meta| {
            let m = NewMessage {
                role: role.into(),
                content: text.into(),
                meta,
                ..Default::default()
            };
            s.append("r1", &m, 2).unwrap()
        };
        let a = add("assistant", "The launch is on Friday.", None);
        let r = super::reply_meta(&s, "r1", &serde_json::json!({ "reply_to": a }))
            .unwrap()
            .unwrap();
        assert_eq!(r["text"], "The launch is on Friday.");
        let part = serde_json::json!({"reply_to": a, "quote": "on Friday"});
        let r = super::reply_meta(&s, "r1", &part).unwrap().unwrap();
        assert_eq!(
            (&r["role"], &r["text"]),
            (&"assistant".into(), &"on Friday".into())
        );
        let u = add("user", "Why then?", Some(serde_json::json!({ "reply": r })));
        let (h, _) = super::history_within(&s.messages("r1").unwrap(), 10_000);
        let said = format!("{h:?}");
        assert!(
            said.contains("earlier message you wrote, message 1 of 1")
                && said.contains("on Friday"),
            "{said}"
        );
        // Editing it keeps what it answers; a message that is gone is refused.
        let kept = super::reply_meta(&s, "r1", &serde_json::json!({ "edit": u })).unwrap();
        assert_eq!(kept.unwrap()["to"], a);
        assert!(super::reply_meta(&s, "r1", &serde_json::json!({"reply_to": 999})).is_err());
        assert!(!super::wants_subs(&s, "r1"));
        // Mnemo points at a message too: by its words, whose it is, or the first one. The owner's
        // latest is not one of them.
        let point = |v| super::answer_message(&s, "r1", &v);
        let r = point(serde_json::json!({"words": "launch  is ON"})).unwrap();
        assert_eq!((&r["to"], &r["place"]), (&a.into(), &"1 of 2".into()));
        assert!(point(serde_json::json!({"from": "owner"})).is_err());
        add("user", "Thanks", None);
        assert_eq!(
            point(serde_json::json!({"from": "owner", "which": "first"})).unwrap()["to"],
            u
        );
        assert!(point(serde_json::json!({"words": "nowhere"})).is_err());
        add("user", "pakai sub-agent ya", None);
        assert!(super::wants_subs(&s, "r1"));
    }

    #[test]
    fn a_cut_tool_call_gets_an_answer_and_stray_results_are_dropped() {
        let call = |id: &str| super::providers::ToolCall {
            id: id.into(),
            name: "read_memory".into(),
            arguments: serde_json::json!({}),
            via: false,
        };
        let tool = |id: &str| super::Msg::Tool {
            call_id: id.into(),
            name: "read_memory".into(),
            output: "{}".into(),
        };
        let out = super::paired(vec![
            super::Msg::User("a".into()),
            super::Msg::Assistant {
                text: String::new(),
                calls: vec![call("1"), call("2")],
                raw: None,
            },
            tool("1"),
            super::Msg::User("steer".into()),
            tool("9"),
        ]);
        let shape: Vec<String> = out
            .iter()
            .map(|m| match m {
                super::Msg::User(t) => format!("u:{t}"),
                super::Msg::Assistant { calls, .. } => format!("a:{}", calls.len()),
                super::Msg::Tool {
                    call_id, output, ..
                } => format!("t:{call_id}:{}", output.contains("cut")),
                super::Msg::UserImages { .. } => "img".into(),
            })
            .collect();
        assert_eq!(shape, ["u:a", "a:2", "t:1:false", "t:2:true", "u:steer"]);
    }

    #[test]
    fn a_take_over_leaves_the_cut_run_unable_to_release_the_chat() {
        assert!(super::claim("ep-chat"));
        let first = super::epoch("ep-chat").unwrap();
        let second = super::take_over("ep-chat");
        assert!(
            !super::release("ep-chat", first),
            "the cut run gives nothing back"
        );
        assert!(!super::claim("ep-chat"));
        assert!(super::release("ep-chat", second));
        assert!(super::claim("ep-chat"));
        super::unclaim("ep-chat");
    }

    #[test]
    fn a_skill_is_named_anywhere_in_a_message() {
        let names = |t: &str| slash_names(t).map(str::to_string).collect::<Vec<_>>();
        assert_eq!(names("/recap last week"), ["recap"]);
        assert_eq!(names("Sum it up with /recap."), ["recap"]);
        assert_eq!(names("On 24/12, and/or /tidy-up, please /"), ["tidy-up"]);
        assert!(names("no skill here").is_empty());
    }

    #[test]
    fn a_skill_says_what_it_is_for() {
        use super::skill_description as d;
        assert_eq!(
            d("---\ntags: x\ndescription: Tidy a meeting note\n---\n# Steps\n1. a"),
            "Tidy a meeting note"
        );
        assert_eq!(d("description: \"Short\"\nsteps"), "Short");
        assert_eq!(
            d("---\ntags: x\n---\n# Tidy\n\nMake it neat.\n"),
            "Make it neat."
        );
        assert_eq!(d("# Only a heading"), "");
    }

    /// A chat never waits for its reply to stop being "New chat": it has its question's first
    /// words at once, and chats left unnamed by a stopped reply get them when the server starts.
    #[test]
    fn a_chat_is_named_from_its_first_message() {
        assert_eq!(
            title_words("  Plan the trip\nto the coast "),
            "Plan the trip"
        );
        assert_eq!(title_words(&"a".repeat(90)).len(), 60);

        let store = Store::open_memory().unwrap();
        for (id, title) in [("cut", NEW_TITLE), ("own", "Trip"), ("empty", NEW_TITLE)] {
            store.create_session(id, title, "global", "", 1).unwrap();
            if id != "empty" {
                let ask = NewMessage {
                    role: "user".into(),
                    content: "Plan the trip\nto the coast".into(),
                    ..Default::default()
                };
                store.append(id, &ask, 1).unwrap();
            }
        }
        name_old_chats(&store);
        let title = |id: &str| store.session(id).unwrap().unwrap().title;
        assert_eq!(title("cut"), "Plan the trip");
        assert_eq!(title("own"), "Trip");
        assert_eq!(title("empty"), NEW_TITLE);
        // The model's name only replaces the first words, never a name the owner gave.
        assert!(store.retitle("cut", "Plan the trip", "Coast trip").unwrap());
        assert!(!store.retitle("own", "Plan the trip", "Coast trip").unwrap());
        assert_eq!(title("own"), "Trip");
    }

    #[test]
    fn an_answer_is_not_taken_for_a_title() {
        let said = |text: &str| {
            title_from(Ok(providers::Turn {
                text: text.into(),
                ..Default::default()
            }))
        };
        assert_eq!(
            said("**Coast trip plan.**").as_deref(),
            Some("Coast trip plan")
        );
        assert_eq!(said("New chat"), None);
        assert_eq!(said(&"Sure, here is a plan for your trip ".repeat(4)), None);
    }

    #[test]
    fn pages_in_replies_are_found_with_their_titles_and_versions() {
        let msg = |role: &str, content: &str, at: i64| memora_state::assistant::Message {
            id: at,
            session_id: "c1".into(),
            role: role.into(),
            content: content.into(),
            tool_calls: None,
            tool_call_id: None,
            tool_name: None,
            meta: None,
            created_at: at,
            branch: None,
        };
        let msgs = vec![
            msg("user", "```html\n<title>Not mine</title>\n```", 1),
            msg("assistant", "Here:\n```html\n<html><title>Sales</title></html>\n```\n```js\nlet x = 1;\n```", 2),
            msg("assistant", "Tidied:\n```HTML\n<TITLE> Sales </TITLE><p>v2</p>\n```\nand\n```svg\n<svg></svg>\n```", 3),
        ];
        let p = super::pages_in(&msgs);
        assert_eq!(p.len(), 3);
        assert_eq!((p[0].kind, p[0].title.as_str()), ("html", "Sales"));
        assert_eq!((p[1].title.as_str(), p[1].at), ("Sales", 3));
        assert!(p[1].code.contains("<p>v2</p>"));
        assert_eq!((p[2].kind, p[2].title.as_str()), ("svg", "Image"));
    }

    #[test]
    fn provider_ids_are_slugs_and_unique() {
        assert_eq!(slug("My OpenRouter!"), "my-openrouter");
        assert_eq!(slug("  ***  "), "provider");
        assert!(
            valid_id("groq-2")
                && !valid_id("-x")
                && !valid_id("A")
                && !valid_id("a/b")
                && !valid_id("")
        );
        let taken = vec!["openai".to_string(), "openai-2".to_string()];
        assert_eq!(unique_id("openai", &taken), "openai-3");
        assert_eq!(unique_id("groq", &taken), "groq");
    }

    use super::*;

    #[test]
    fn a_compact_point_leaves_room_for_the_rest_and_never_folds_every_message() {
        // Half of a million, less what goes along with every request.
        assert_eq!(fold_point(500_000, 1.0, 5_000, 860_000), 495_000);
        assert_eq!(fold_point(500_000, 2.0, 5_000, 860_000), 245_000);
        // A point below what is always sent still leaves something to talk with.
        assert_eq!(fold_point(8_000, 1.0, 7_000, 20_000), FOLD_MIN);
        assert_eq!(fold_point(8_000, 1.0, 7_000, 1_000), 1_000);
        // Never past the room there is.
        assert_eq!(fold_point(96_000, 1.0, 5_000, 80_000), 80_000);
    }

    #[test]
    fn a_chat_is_measured_against_the_picked_point_or_the_whole_window() {
        let auto = json!({"window": 1_000, "compact_at": 900, "compact_pct": null});
        let half = json!({"window": 1_000, "compact_at": 500, "compact_pct": 50});
        assert_eq!((room_of(&auto), room_of(&half)), (1_000, 500));
    }

    #[test]
    fn compact_now_folds_one_long_question_once_it_is_answered() {
        let chat = |parts: &[(&str, &str)]| -> Vec<Message> {
            parts
                .iter()
                .enumerate()
                .map(|(i, (role, text))| {
                    let mut m = msg(role, text);
                    m.id = i as i64 + 1;
                    m
                })
                .collect()
        };
        let big = "word ".repeat(9_000);
        let one = chat(&[
            ("user", "list"),
            ("tool", &big),
            ("assistant", "Here it is."),
        ]);
        let at = |m: &[Message], by_hand| fold_at(&active(m), 100_000, 1.0, by_hand);
        // Everything goes, but only by hand, and only once it is answered.
        assert_eq!(at(&one, true), Some(4));
        assert_eq!(at(&one, false), None);
        assert_eq!(at(&one[..2], true), None);
        // A small chat has nothing to fold; small turns keep the last one or two.
        let few = chat(&[("user", "a"), ("assistant", "b")]);
        assert_eq!(at(&few, true), None);
        let more = chat(&[
            ("user", "a"),
            ("assistant", "b"),
            ("user", "c"),
            ("assistant", "d"),
        ]);
        assert_eq!(at(&more, true), Some(3));

        // What the model reads next: the summary with the last answer, then the new question.
        let mut note = msg("assistant", "- It listed the to-dos");
        note.id = 4;
        note.meta = Some(json!({"compact": true, "keep_from": 4, "answer": "Here it is."}));
        let mut all = one.clone();
        all.push(note);
        let (h, _) = history_within(&all, 100_000);
        assert!(matches!(&h[..], [Msg::User(t)] if t.contains("- It listed the to-dos")));
        assert_eq!(at(&all, true), None);
        let mut next = msg("user", "and the second?");
        next.id = 5;
        all.push(next);
        let (h, _) = history_within(&all, 100_000);
        let [Msg::User(t)] = &h[..] else {
            panic!("one message")
        };
        assert!(
            t.contains("Here it is.") && t.ends_with("and the second?") && !t.contains("word word")
        );
    }

    #[test]
    fn only_passing_failures_are_tried_again() {
        assert!(transient(
            "the provider answered 503: [x] [502]: proxy.example | 502: Bad gateway (reset after 30s)"
        ));
        assert!(transient("the provider answered 429: rate limited"));
        assert!(transient(
            "could not reach the provider: Connection reset by peer"
        ));
        assert!(!transient(
            "the provider answered 404: No active credentials for provider: tokenrouter"
        ));
        assert!(!transient("the provider answered 401: bad key"));
        assert!(!transient("stopped"));
    }
    use memora_state::assistant::Message;

    fn msg(role: &str, content: &str) -> Message {
        Message {
            id: 0,
            session_id: "s".into(),
            role: role.into(),
            content: content.into(),
            tool_calls: None,
            tool_call_id: None,
            tool_name: None,
            meta: None,
            created_at: 0,
            branch: None,
        }
    }

    #[test]
    fn attachments_are_checked_and_replayed_with_their_message() {
        assert!(parse_attach(&json!({})).unwrap().is_empty());
        let two = parse_attach(&json!({"attach": [{"kind": "note", "path": "A.md"}, {"kind": "note", "path": "A.md"}, {"kind": "folder", "path": "P"}]})).unwrap();
        assert_eq!(two.len(), 2, "duplicates are dropped");
        assert!(parse_attach(&json!({"attach": [{"kind": "file", "path": "x"}]})).is_err());
        let many: Vec<Value> = (0..9)
            .map(|i| json!({"kind": "note", "path": format!("{i}.md")}))
            .collect();
        assert!(parse_attach(&json!({"attach": many})).is_err());
        let mut m = msg("user", "Summarise it");
        m.meta = Some(
            json!({"attach": [{"kind": "note", "path": "A.md"}], "context": "<attached kind=\"note\" path=\"A.md\">hello</attached>"}),
        );
        let (h, _) = history_within(&[m], 100_000);
        match &h[0] {
            Msg::User(t) => assert!(t.contains("<attached") && t.ends_with("Summarise it")),
            _ => panic!("a user turn"),
        }
    }

    #[test]
    fn old_turns_go_first_and_the_newest_always_stays() {
        let long = "x".repeat(4000);
        let m = vec![
            msg("user", &long),
            msg("assistant", &long),
            msg("user", "short question"),
        ];
        let (h, trimmed) = history_within(&m, 100);
        assert!(trimmed);
        assert_eq!(h.len(), 1);
        assert!(matches!(&h[0], Msg::User(t) if t == "short question"));
        let (all, t2) = history_within(&m, 1_000_000);
        assert_eq!(all.len(), 3);
        assert!(!t2);
    }

    #[test]
    fn mnemo_never_has_delete_forever_web_or_admin_tools() {
        for t in [
            "delete_memory",
            "bulk_delete",
            "delete_folder",
            "admin_set_tool",
            "privacy_set",
            "export_memory",
            "import_memory",
        ] {
            assert!(!TOOLS.contains(&t), "{t}");
        }
        let names: Vec<&str> = memora_mcp::catalog().iter().map(|t| t.name).collect();
        let extra: Vec<String> = memora_mcp::tools::extra_specs()
            .iter()
            .map(|t| t.name.to_string())
            .collect();
        for t in TOOLS {
            assert!(
                names.contains(t) || extra.iter().any(|e| e == t),
                "{t} is not a catalog tool"
            );
        }
    }

    #[test]
    fn a_compaction_summary_stands_in_for_everything_before_it() {
        let with = |id: i64, role: &str, content: &str, meta: Option<Value>| {
            let mut m = msg(role, content);
            m.id = id;
            m.meta = meta;
            m
        };
        let m = vec![
            with(1, "user", "old question", None),
            with(
                2,
                "assistant",
                "old answer",
                Some(json!({"raw": [{"type": "thinking"}]})),
            ),
            with(3, "user", "kept question", None),
            with(
                4,
                "assistant",
                "kept answer",
                Some(json!({"raw": [{"type": "thinking"}]})),
            ),
            with(
                5,
                "assistant",
                "- owner asked an old question",
                Some(json!({"compact": true, "keep_from": 3})),
            ),
            with(6, "user", "new question", None),
        ];
        let (h, trimmed) = history_within(&m, 1_000_000);
        assert!(!trimmed);
        assert_eq!(
            h.len(),
            3,
            "the summary, the kept turn and the new question"
        );
        assert!(
            matches!(&h[0], Msg::User(t) if t.starts_with(COMPACT_INTRO) && t.contains("owner asked") && t.ends_with("kept question"))
        );
        assert!(
            matches!(&h[1], Msg::Assistant { raw: None, .. }),
            "thinking from before the compaction is not replayed"
        );
        assert!(matches!(&h[2], Msg::User(t) if t == "new question"));
    }

    #[test]
    fn a_yes_to_sub_agents_holds_through_later_messages_until_they_ran() {
        let store = Store::open_memory().unwrap();
        store.create_session("c", "t", "global", "p/m", 0).unwrap();
        let add = |role: &str, calls: Option<Value>, meta: Option<Value>| {
            store
                .append(
                    "c",
                    &NewMessage {
                        role: role.into(),
                        content: "x".into(),
                        tool_calls: calls,
                        meta,
                        ..Default::default()
                    },
                    0,
                )
                .unwrap();
        };
        let ask =
            |id: &str| json!([{"id": id, "name": "ask_owner", "arguments": {"subagents": true}}]);
        let yes = |to: &str| json!({"answer": {"approve": true, "to": to}});
        add("user", None, None);
        assert_eq!(latest_answer(&store, "c"), (false, false, false));
        add("assistant", Some(ask("a1")), None);
        add("user", None, Some(yes("a1")));
        assert_eq!(
            latest_answer(&store, "c"),
            (false, true, false),
            "a yes to sub-agents is not a yes to changes"
        );
        add("user", None, None);
        assert!(
            latest_answer(&store, "c").1,
            "still yes after \"where are they?\""
        );
        add(
            "assistant",
            Some(json!([{"id": "d1", "name": "delegate", "arguments": {}}])),
            None,
        );
        assert!(
            latest_answer(&store, "c").1,
            "the same reply goes on delegating"
        );
        add("user", None, None);
        assert!(
            !latest_answer(&store, "c").1,
            "used up once they ran and the owner wrote again"
        );
        add("assistant", Some(ask("a2")), None);
        add("user", None, Some(yes("old")));
        assert_eq!(
            latest_answer(&store, "c"),
            (true, false, false),
            "an answer to another question"
        );
    }

    #[test]
    fn a_chat_exports_as_markdown_with_its_steps() {
        let store = Store::open_memory().unwrap();
        store
            .create_session("c", "Plan talk", "note:Plan.md", "p/m", 0)
            .unwrap();
        let add = |role: &str, content: &str, meta: Option<Value>, tool: Option<&str>| {
            store
                .append(
                    "c",
                    &NewMessage {
                        role: role.into(),
                        content: content.into(),
                        meta,
                        tool_name: tool.map(str::to_string),
                        ..Default::default()
                    },
                    3600,
                )
                .unwrap();
        };
        add(
            "user",
            "What is due?",
            Some(json!({"attach": [{"kind": "note", "path": "Plan.md", "title": "Plan"}]})),
            None,
        );
        add("assistant", "", Some(json!({"model": "p/m"})), None);
        add(
            "tool",
            "{}",
            Some(json!({"summary": "3 results"})),
            Some("search_memory"),
        );
        add("assistant", "Two tasks.", None, None);
        let (title, md) = chat_markdown(&store, "c").unwrap();
        assert_eq!(title, "Plan talk");
        assert!(md.starts_with("# Plan talk\n"));
        assert!(md.contains("about the note Plan.md") && md.contains("1970-01-01 01:00 UTC"));
        assert!(
            md.contains("**You** · ")
                && md.contains("What is due?")
                && md.contains("*Attached: Plan*")
        );
        assert!(md.contains("> Steps: search_memory (3 results)") && md.contains("Two tasks."));
    }

    #[test]
    fn search_snippets_show_the_words_in_context() {
        let long = format!(
            "{} the launch date is set {}",
            "intro ".repeat(40),
            "tail ".repeat(60)
        );
        let s = snippet(&long, "LAUNCH");
        assert!(s.starts_with('…') && s.ends_with('…') && s.contains("launch date"));
        assert_eq!(snippet("short text", "zzz"), "short text");
        assert!(snippet("ünïcödé ñ launch", "launch").contains("launch"));
    }

    #[test]
    fn the_clock_reads_weekday_date_and_time() {
        // 2026-11-16 06:45 UTC is a Monday; +7 h makes it 13:45 the same day.
        let t = 1_794_811_500;
        assert_eq!(
            clock(t),
            (
                "Monday",
                "16 November 2026".to_string(),
                "06:45".to_string()
            )
        );
        assert_eq!(clock(t + 7 * 3600).2, "13:45");
        assert_eq!(clock(0).0, "Thursday");
    }

    #[test]
    fn questions_need_text_and_two_options() {
        assert!(
            ask_check(&json!({"question": "", "options": [{"label": "a"}, {"label": "b"}]}))
                .is_err()
        );
        assert!(ask_check(&json!({"question": "Which?", "options": []})).is_err());
        let many: Vec<Value> = (0..8)
            .map(|i| json!({"label": format!("Option {i}")}))
            .collect();
        assert_eq!(
            ask_check(&json!({"question": "Which?", "options": many})).unwrap()["options"]
                .as_array()
                .unwrap()
                .len(),
            8
        );
        let q = ask_check(&json!({"question": "Merge these tags?", "options": [{"label": "Yes, merge", "approve": true}, {"label": "No"}, {"label": "  "}]})).unwrap();
        assert_eq!(
            q["options"].as_array().unwrap().len(),
            2,
            "blank options are dropped"
        );
        assert_eq!(q["options"][0]["approve"], true);
        assert_eq!(q["allow_other"], true);
    }

    #[test]
    fn dates_are_civil() {
        assert_eq!(chrono_today().len(), 10);
    }
}
