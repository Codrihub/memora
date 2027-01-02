//! The owner's Relay page API through the router: listing with names and counts,
//! owner cancel of queued requests only, and the browser-only / CSRF guards.

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, HeaderMap, Method, Request, StatusCode};
use axum::Router;
use memora_core::MemoryStore;
use memora_http::{build_router, cache, guard::Guard, AppState};
use memora_state::arm::ArmMode;
use memora_state::Db;
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tower::Service;

const HOST: &str = "localhost:8477";
const PASSWORD: &str = "correct horse battery";

struct Env {
    st: AppState,
    app: Router,
    vault: PathBuf,
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.vault);
        let _ = std::fs::remove_dir_all(self.vault.with_extension("assets"));
    }
}

fn env(tag: &str) -> Env {
    let db = Db::open_temp().unwrap();
    memora_mcp::sync_catalog(&db).unwrap();
    let vault =
        std::env::temp_dir().join(format!("memora-http-relay-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&vault);
    std::fs::create_dir_all(vault.join("Plan")).unwrap();
    std::fs::write(vault.join("Plan/Index.md"), "# Index\n").unwrap();
    db.write(|tx| {
        memora_state::settings::set_vault(tx, Some(vault.to_str().unwrap()), memora_state::now())
    })
    .unwrap();
    let assets = vault.with_extension("assets");
    let _ = std::fs::remove_dir_all(&assets);
    std::fs::create_dir_all(&assets).unwrap();
    std::fs::write(
        assets.join("index.html"),
        "<!doctype html><title>SHELL</title><script>boot()</script>",
    )
    .unwrap();
    std::fs::write(
        assets.join("sw.js"),
        "self.addEventListener('fetch', () => {});\n",
    )
    .unwrap();
    let store = Arc::new(Mutex::new(MemoryStore::new(&vault)));
    let st = AppState::new(
        db,
        store,
        assets.to_string_lossy().to_string(),
        Guard::new(""),
        vec![],
    )
    .unwrap();
    let app = build_router(st.clone());
    Env { st, app, vault }
}

fn cli(e: &Env) -> Db {
    Db::open(e.st.db.state_dir()).unwrap()
}

fn arm(db: &Db, mode: ArmMode, code: &str) {
    let hash = cache::code_hash(code);
    db.write(|tx| memora_state::arm::arm(tx, mode, 300, &hash, memora_state::now()))
        .unwrap();
}

struct Resp {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}

impl Resp {
    fn cookie(&self) -> String {
        let c = self.headers[header::SET_COOKIE].to_str().unwrap();
        c.strip_prefix("memora_sess=")
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string()
    }
}

#[derive(Default)]
struct Opts<'a> {
    cookie: Option<&'a str>,
    key: Option<&'a str>,
    same_origin: bool,
}

async fn call(e: &mut Env, method: Method, path: &str, body: Option<Value>, o: Opts<'_>) -> Resp {
    let mut b = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, HOST)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(c) = o.cookie {
        b = b.header(header::COOKIE, format!("memora_sess={c}"));
    }
    if let Some(k) = o.key {
        b = b.header(header::AUTHORIZATION, format!("Bearer {k}"));
    }
    if o.same_origin {
        b = b.header(header::ORIGIN, format!("http://{HOST}"));
    }
    let mut req = b
        .body(match body {
            Some(v) => Body::from(v.to_string()),
            None => Body::empty(),
        })
        .unwrap();
    let peer: SocketAddr = "127.0.0.1:40000".parse().unwrap();
    req.extensions_mut().insert(ConnectInfo(peer));
    let res = e.app.call(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Resp {
        status,
        headers,
        body,
    }
}

async fn bootstrap(e: &mut Env, code: &str) -> Resp {
    let body = json!({"code": code, "username": "Owner", "password": PASSWORD});
    call(
        e,
        Method::POST,
        "/api/auth/bootstrap",
        Some(body),
        Opts::default(),
    )
    .await
}

/// Signed-in owner session cookie.
async fn owner(e: &mut Env) -> String {
    arm(&cli(e), ArmMode::Bootstrap, "JKMN-PQRS");
    let r = bootstrap(e, "JKMN-PQRS").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    r.cookie()
}

/// The owner's request from Memora's own page.
async fn own(e: &mut Env, sid: &str, path: &str, body: Value) -> Resp {
    let o = Opts {
        cookie: Some(sid),
        same_origin: true,
        ..Default::default()
    };
    call(e, Method::POST, path, Some(body), o).await
}

async fn see(e: &mut Env, sid: &str, path: &str) -> Resp {
    let o = Opts {
        cookie: Some(sid),
        ..Default::default()
    };
    call(e, Method::GET, path, None, o).await
}

fn insert_request(
    e: &Env,
    id: &str,
    from: &str,
    to: &str,
    body: &str,
    created_at: i64,
    expires_at: i64,
) {
    e.st.db
        .write(|tx| {
            memora_state::relay::insert(
                tx,
                &memora_state::relay::NewRequest {
                    id,
                    from_key: from,
                    to_key: to,
                    from_session: None,
                    body,
                    depth: 0,
                    root_id: Some(id),
                    expires_at,
                    idempotency_key: None,
                    kind: "ask",
                    risk_hint: None,
                    policy_risk: None,
                    needs_approval: false,
                    action: None,
                },
                created_at,
            )?;
            Ok(())
        })
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn owner_lists_and_cancels_relay_requests_but_never_keys() {
    let mut e = env("relay");
    let sid = owner(&mut e).await;
    let alpha = own(
        &mut e,
        &sid,
        "/api/keys",
        json!({"name": "Alpha", "scopes": ["mcp", "read", "write"]}),
    )
    .await;
    assert_eq!(alpha.status, StatusCode::OK, "{}", alpha.body);
    let alpha_id = alpha.body["id"].as_str().unwrap().to_string();
    let beta = own(
        &mut e,
        &sid,
        "/api/keys",
        json!({"name": "Beta", "scopes": ["mcp", "read", "write"]}),
    )
    .await;
    assert_eq!(beta.status, StatusCode::OK, "{}", beta.body);
    let beta_id = beta.body["id"].as_str().unwrap().to_string();

    let now = memora_state::now();
    // Oldest queued first: r_open is claimed, r_claim stays queued, r_stale is expired.
    insert_request(
        &e,
        "r_open",
        &alpha_id,
        &beta_id,
        "first question",
        now - 30,
        now + 3600,
    );
    insert_request(
        &e,
        "r_claim",
        &alpha_id,
        &beta_id,
        "second question",
        now - 20,
        now + 3600,
    );
    insert_request(
        &e,
        "r_stale",
        &alpha_id,
        &beta_id,
        "too late",
        now - 10,
        now - 1,
    );
    e.st.db
        .write(|tx| {
            memora_state::relay::sweep(tx, now, 3)?;
            memora_state::relay::claim_next(tx, &beta_id, "tok-1", 120, now)?;
            Ok(())
        })
        .unwrap();

    // Listing: newest first, names resolved, counts per status, no claim token anywhere.
    let listed = see(&mut e, &sid, "/api/relay/requests").await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    let raw = listed.body.to_string();
    assert!(!raw.contains("tok-1"), "claim token leaked: {raw}");
    assert_eq!(listed.body["counts"]["all"], 3);
    assert_eq!(listed.body["counts"]["queued"], 1);
    assert_eq!(listed.body["counts"]["claimed"], 1);
    assert_eq!(listed.body["counts"]["expired"], 1);
    assert_eq!(listed.body["counts"]["answered"], 0);
    assert_eq!(listed.body["counts"]["failed"], 0);
    assert_eq!(listed.body["counts"]["cancelled"], 0);
    let rows = listed.body["requests"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["id"], "r_stale");
    assert_eq!(rows[1]["id"], "r_claim");
    assert_eq!(rows[2]["id"], "r_open");
    for r in rows {
        assert!(r.get("claim_token").is_none(), "{r}");
    }
    assert_eq!(rows[1]["status"], "queued");
    assert_eq!(rows[1]["from"]["name"], "Alpha");
    assert_eq!(rows[1]["to"]["name"], "Beta");
    assert_eq!(rows[1]["body"], "second question");
    assert_eq!(rows[2]["status"], "claimed");
    assert_eq!(rows[2]["attempts"], 1);
    assert_eq!(rows[0]["status"], "expired");

    // Status filter keeps counts over the whole queue.
    let expired = see(&mut e, &sid, "/api/relay/requests?status=expired").await;
    assert_eq!(expired.status, StatusCode::OK, "{}", expired.body);
    assert_eq!(expired.body["requests"].as_array().unwrap().len(), 1);
    assert_eq!(expired.body["requests"][0]["id"], "r_stale");
    assert_eq!(expired.body["counts"]["all"], 3);
    let limited = see(&mut e, &sid, "/api/relay/requests?limit=1").await;
    assert_eq!(limited.status, StatusCode::OK, "{}", limited.body);
    assert_eq!(limited.body["requests"].as_array().unwrap().len(), 1);

    for bad in [
        "/api/relay/requests?status=bogus",
        "/api/relay/requests?limit=0",
        "/api/relay/requests?limit=abc",
        "/api/relay/requests?limit=9999",
    ] {
        let r = see(&mut e, &sid, bad).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{bad}: {}", r.body);
    }

    // Owner cancel: queued only, once; claimed and missing are refused.
    let r = own(
        &mut e,
        &sid,
        "/api/relay/requests/r_claim/cancel",
        json!({}),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["ok"], true);
    assert_eq!(r.body["request"]["id"], "r_claim");
    assert_eq!(r.body["request"]["status"], "cancelled");
    assert_eq!(r.body["request"]["from"]["name"], "Alpha");
    assert!(r.body["request"].get("claim_token").is_none());
    let again = own(
        &mut e,
        &sid,
        "/api/relay/requests/r_claim/cancel",
        json!({}),
    )
    .await;
    assert_eq!(again.status, StatusCode::CONFLICT, "{}", again.body);
    let claimed = own(&mut e, &sid, "/api/relay/requests/r_open/cancel", json!({})).await;
    assert_eq!(claimed.status, StatusCode::CONFLICT, "{}", claimed.body);
    let missing = own(&mut e, &sid, "/api/relay/requests/r_nope/cancel", json!({})).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND, "{}", missing.body);

    // After cancelling, the queued count drops and the cancelled count rises.
    let after = see(&mut e, &sid, "/api/relay/requests").await;
    assert_eq!(after.status, StatusCode::OK);
    assert_eq!(after.body["counts"]["queued"], 0);
    assert_eq!(after.body["counts"]["cancelled"], 1);
    assert_eq!(after.body["requests"].as_array().unwrap().len(), 3);

    // CSRF: an owner POST without same-origin is refused.
    let o = Opts {
        cookie: Some(&sid),
        ..Default::default()
    };
    let no_csrf = call(
        &mut e,
        Method::POST,
        "/api/relay/requests/r_claim/cancel",
        Some(json!({})),
        o,
    )
    .await;
    assert_eq!(no_csrf.status, StatusCode::FORBIDDEN, "{}", no_csrf.body);
    let no_csrf_get = call(
        &mut e,
        Method::GET,
        "/api/relay/requests",
        None,
        Opts::default(),
    )
    .await;
    assert_eq!(
        no_csrf_get.status,
        StatusCode::UNAUTHORIZED,
        "{}",
        no_csrf_get.body
    );

    // API keys, even the most powerful one, are refused on both routes.
    let root = own(
        &mut e,
        &sid,
        "/api/keys",
        json!({"name": "Root", "scopes": ["mcp", "read", "write", "admin"]}),
    )
    .await;
    assert_eq!(root.status, StatusCode::OK, "{}", root.body);
    let key = root.body["key"].as_str().unwrap().to_string();
    let key_get = call(
        &mut e,
        Method::GET,
        "/api/relay/requests",
        None,
        Opts {
            key: Some(&key),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(key_get.status, StatusCode::FORBIDDEN, "{}", key_get.body);
    let key_post = call(
        &mut e,
        Method::POST,
        "/api/relay/requests/r_claim/cancel",
        Some(json!({})),
        Opts {
            key: Some(&key),
            same_origin: true,
            ..Default::default()
        },
    )
    .await;
    assert_eq!(key_post.status, StatusCode::FORBIDDEN, "{}", key_post.body);
}

#[tokio::test(flavor = "multi_thread")]
async fn owner_approves_held_relay_request_and_api_keys_are_refused() {
    let mut e = env("relay_approve");
    let sid = owner(&mut e).await;
    let alpha = own(
        &mut e,
        &sid,
        "/api/keys",
        json!({"name": "Alpha", "scopes": ["mcp", "read", "write"]}),
    )
    .await;
    let alpha_id = alpha.body["id"].as_str().unwrap().to_string();
    let beta = own(
        &mut e,
        &sid,
        "/api/keys",
        json!({"name": "Beta", "scopes": ["mcp", "read", "write"]}),
    )
    .await;
    let beta_id = beta.body["id"].as_str().unwrap().to_string();
    let now = memora_state::now();
    e.st.db
        .write(|tx| {
            memora_state::relay::insert(
                tx,
                &memora_state::relay::NewRequest {
                    id: "r_held",
                    from_key: &alpha_id,
                    to_key: &beta_id,
                    from_session: None,
                    body: "deploy",
                    depth: 0,
                    root_id: None,
                    expires_at: now + 3600,
                    idempotency_key: None,
                    kind: "task",
                    risk_hint: Some("high"),
                    policy_risk: Some("high"),
                    needs_approval: true,
                    action: Some("deploy"),
                },
                now,
            )?;
            Ok(())
        })
        .unwrap();

    let approve = own(
        &mut e,
        &sid,
        "/api/relay/requests/r_held/approve",
        json!({}),
    )
    .await;
    assert_eq!(approve.status, StatusCode::OK, "{}", approve.body);
    assert_eq!(approve.body["ok"], true);
    assert_eq!(approve.body["request"]["approved_at"].is_number(), true);
    assert_eq!(approve.body["request"]["kind"], "task");
    assert_eq!(approve.body["request"]["needs_approval"], true);
    let second = own(
        &mut e,
        &sid,
        "/api/relay/requests/r_held/approve",
        json!({}),
    )
    .await;
    assert_eq!(second.status, StatusCode::CONFLICT, "{}", second.body);
    let missing = own(
        &mut e,
        &sid,
        "/api/relay/requests/r_missing/approve",
        json!({}),
    )
    .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND, "{}", missing.body);

    let claimed =
        e.st.db
            .write(|tx| memora_state::relay::claim_next(tx, &beta_id, "tok", 120, now + 1))
            .unwrap()
            .unwrap();
    assert_eq!(claimed.id, "r_held");

    let root = own(
        &mut e,
        &sid,
        "/api/keys",
        json!({"name": "Root", "scopes": ["mcp", "read", "write", "admin"]}),
    )
    .await;
    let key = root.body["key"].as_str().unwrap().to_string();
    let denied = call(
        &mut e,
        Method::POST,
        "/api/relay/requests/r_held/approve",
        Some(json!({})),
        Opts {
            key: Some(&key),
            same_origin: true,
            ..Default::default()
        },
    )
    .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN, "{}", denied.body);
}

#[tokio::test(flavor = "multi_thread")]
async fn webhook_catalogue_exposes_relay_events() {
    let mut e = env("relay_webhooks");
    let sid = owner(&mut e).await;
    let listed = see(&mut e, &sid, "/api/webhooks").await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    let cats = listed.body["categories"].as_array().unwrap();
    let agents = cats.iter().find(|c| c["id"] == "agents").unwrap();
    let ids: Vec<&str> = agents["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|ev| ev["id"].as_str().unwrap())
        .collect();
    for expected in ["relay.asked", "relay.answered", "relay.failed"] {
        assert!(ids.contains(&expected), "missing {expected} in {ids:?}");
    }
}
