use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, HeaderMap, Method, Request, StatusCode};
use axum::Router;
use memora_core::MemoryStore;
use memora_http::{build_router, guard::Guard, AppState};
use memora_state::arm::ArmMode;
use memora_state::Db;
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tower::Service;

const HOST: &str = "localhost:8476";
const PASSWORD: &str = "correct horse battery";
static TEMP_ID: AtomicU64 = AtomicU64::new(0);

struct Env {
    app: Router,
    db: Db,
    profiles_dir: PathBuf,
    root: PathBuf,
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn env(with_profiles: bool) -> Env {
    let id = TEMP_ID.fetch_add(1, Ordering::Relaxed);
    let root =
        std::env::temp_dir().join(format!("memora-agent-profiles-{}-{id}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let profiles_dir = if with_profiles {
        root.join("profiles")
    } else {
        PathBuf::new()
    };
    let db = Db::open_temp().unwrap();
    memora_mcp::sync_catalog(&db).unwrap();
    let test_db = db.clone();
    let store = Arc::new(Mutex::new(MemoryStore::new("")));
    let state = AppState::new(db, store, String::new(), Guard::new(""), vec![])
        .unwrap()
        .with_profiles_dir(profiles_dir.clone());
    Env {
        app: build_router(state),
        db: test_db,
        profiles_dir,
        root,
    }
}

struct ResponseData {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}

async fn call(
    env: &mut Env,
    method: Method,
    path: &str,
    body: Value,
    cookie: Option<&str>,
) -> ResponseData {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, HOST)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(cookie) = cookie {
        builder = builder
            .header(header::COOKIE, format!("memora_sess={cookie}"))
            .header(header::ORIGIN, format!("http://{HOST}"));
    }
    let mut request = builder.body(Body::from(body.to_string())).unwrap();
    let peer: SocketAddr = "127.0.0.1:40000".parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    let response = env.app.call(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    ResponseData {
        status,
        headers,
        body,
    }
}

async fn owner_cookie(env: &mut Env) -> String {
    let code = "ABCD-EFGH";
    let hash = memora_http::cache::code_hash(code);
    env.db
        .write(|tx| memora_state::arm::arm(tx, ArmMode::Bootstrap, 300, &hash, memora_state::now()))
        .unwrap();
    let response = call(
        env,
        Method::POST,
        "/api/auth/bootstrap",
        json!({"code": code, "username": "Owner", "password": PASSWORD}),
        None,
    )
    .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    response.headers[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .strip_prefix("memora_sess=")
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn profiles_follow_key_create_roll_rename_delete_and_purge() {
    let mut env = env(true);
    let cookie = owner_cookie(&mut env).await;

    let created = call(
        &mut env,
        Method::POST,
        "/api/keys",
        json!({"name": "Agent One"}),
        Some(&cookie),
    )
    .await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.body);
    let id = created.body["id"].as_str().unwrap();
    let original_key = created.body["key"].as_str().unwrap();
    let profile_path = env.profiles_dir.join("agent-one.json");
    let profile: Value = serde_json::from_slice(&std::fs::read(&profile_path).unwrap()).unwrap();
    assert_eq!(profile["agent"], "agent-one");
    assert_eq!(profile["name"], "Agent One");
    assert_eq!(profile["description"], "");
    assert_eq!(profile["role"], "agent");
    assert_eq!(profile["key_id"], id);
    assert_eq!(profile["server"], "MemoraPlus");
    assert_eq!(profile["url"], "http://localhost:8476/mcp");
    assert_eq!(profile["api_key"], original_key);

    let rolled = call(
        &mut env,
        Method::POST,
        "/api/keys/roll",
        json!({"id": id}),
        Some(&cookie),
    )
    .await;
    assert_eq!(rolled.status, StatusCode::OK, "{}", rolled.body);
    let profile: Value = serde_json::from_slice(&std::fs::read(&profile_path).unwrap()).unwrap();
    assert_eq!(profile["api_key"], rolled.body["key"]);
    assert_ne!(profile["api_key"], original_key);

    let renamed = call(
        &mut env,
        Method::POST,
        "/api/keys/update",
        json!({"id": id, "name": "Agent Two"}),
        Some(&cookie),
    )
    .await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.body);
    assert!(!profile_path.exists());
    let renamed_path = env.profiles_dir.join("agent-two.json");
    let profile: Value = serde_json::from_slice(&std::fs::read(&renamed_path).unwrap()).unwrap();
    assert_eq!(profile["name"], "Agent Two");
    assert_eq!(profile["agent"], "agent-two");
    assert_eq!(profile["api_key"], rolled.body["key"]);

    let deleted = call(
        &mut env,
        Method::POST,
        "/api/keys/delete",
        json!({"id": id}),
        Some(&cookie),
    )
    .await;
    assert_eq!(deleted.status, StatusCode::OK, "{}", deleted.body);
    assert!(!renamed_path.exists());

    let purged = call(
        &mut env,
        Method::POST,
        "/api/keys/purge",
        json!({"id": id}),
        Some(&cookie),
    )
    .await;
    assert_eq!(purged.status, StatusCode::OK, "{}", purged.body);
    assert!(!renamed_path.exists());
}

#[tokio::test]
async fn profiles_disabled_keeps_key_creation_working() {
    let mut env = env(false);
    let cookie = owner_cookie(&mut env).await;
    let created = call(
        &mut env,
        Method::POST,
        "/api/keys",
        json!({"name": "Agent One"}),
        Some(&cookie),
    )
    .await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.body);
    assert!(std::fs::read_dir(&env.root)
        .unwrap()
        .all(|entry| entry.unwrap().file_name() != "profiles"));
}
