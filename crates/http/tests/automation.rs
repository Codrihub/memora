//! What Memora does by itself, through the router: agents that ask first, webhooks and automatic
//! backups. Mostly what must not work: a key, another page, a wrong password, a stale view.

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

const HOST: &str = "localhost:8476";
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
    let vault = std::env::temp_dir().join(format!("memora-http-auto-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&vault);
    std::fs::create_dir_all(vault.join("Plan")).unwrap();
    std::fs::write(vault.join("Plan/Index.md"), "# Index\n").unwrap();
    db.write(|tx| {
        memora_state::settings::set_vault(tx, Some(vault.to_str().unwrap()), memora_state::now())
    })
    .unwrap();
    // The app shell, outside the vault (deep-link tests prove no other file is read).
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
    std::fs::write(vault.join("secret.txt"), "TOP-SECRET").unwrap();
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

/// Another connection to the same database, as `memora-cli` would open it.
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
    peer: Option<&'a str>,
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
    let peer: SocketAddr = format!("{}:40000", o.peer.unwrap_or("127.0.0.1"))
        .parse()
        .unwrap();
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

async fn see(e: &mut Env, sid: &str, path: &str) -> Value {
    let o = Opts {
        cookie: Some(sid),
        ..Default::default()
    };
    call(e, Method::GET, path, None, o).await.body
}

async fn tool(e: &mut Env, key: &str, name: &str, args: Value) -> Value {
    let o = Opts {
        key: Some(key),
        ..Default::default()
    };
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": name, "arguments": args}});
    call(e, Method::POST, "/mcp", Some(body), o).await.body
}

fn text(v: &Value) -> Value {
    serde_json::from_str(v["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_that_asks_first_has_no_other_way_to_write_or_approve() {
    let mut e = env("approvals");
    let sid = owner(&mut e).await;
    let made = own(
        &mut e,
        &sid,
        "/api/keys",
        json!({"name": "Bot", "ask_first": true}),
    )
    .await;
    assert_eq!(made.body["scopes"], json!(["mcp", "read"]));
    let (key, id) = (
        made.body["key"].as_str().unwrap().to_string(),
        made.body["id"].as_str().unwrap().to_string(),
    );
    let as_key = || Opts {
        key: Some(&key),
        same_origin: true,
        ..Default::default()
    };
    for (path, body) in [
        (
            "/api/save",
            json!({"path": "Plan/Index.md", "content": "x"}),
        ),
        ("/api/create", json!({"title": "x", "folder": "Plan"})),
        ("/api/delete", json!({"path": "Plan/Index.md"})),
        (
            "/api/keys/update",
            json!({"id": id, "scopes": ["mcp", "write"]}),
        ),
        ("/api/approvals/1/approve", json!({"state": ""})),
    ] {
        let r = call(&mut e, Method::POST, path, Some(body), as_key()).await;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{path}");
    }
    let args = json!({"path": "Plan/Index.md", "content": "# Index\n\nnew\n"});
    let out = text(&tool(&mut e, &key, "save_memory", args).await);
    assert_eq!(out["waiting"], true);
    let note = e.vault.join("Plan/Index.md");
    assert_eq!(std::fs::read_to_string(&note).unwrap(), "# Index\n");
    // The queue is the owner's alone, and only from Memora's own page.
    let r = call(&mut e, Method::GET, "/api/approvals", None, as_key()).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let list = see(&mut e, &sid, "/api/approvals").await;
    assert_eq!(list["waiting"].as_array().unwrap().len(), 1);
    assert!(!list.to_string().contains("# Index"));
    let one = format!("/api/approvals/{}", out["id"]);
    let state = see(&mut e, &sid, &one).await["state"].clone();
    let approve = format!("{one}/approve");
    let elsewhere = Opts {
        cookie: Some(&sid),
        ..Default::default()
    };
    let r = call(
        &mut e,
        Method::POST,
        &approve,
        Some(json!({"state": state})),
        elsewhere,
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = own(&mut e, &sid, &approve, json!({"state": "0000"})).await;
    assert_eq!(
        (r.status, r.body["changed"].clone()),
        (StatusCode::CONFLICT, json!(true))
    );
    let r = own(&mut e, &sid, &approve, json!({"state": state})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert!(std::fs::read_to_string(&note).unwrap().contains("new"));
    // Giving it the write scope ends asking for good.
    let up = json!({"id": id, "scopes": ["mcp", "read", "write"]});
    own(&mut e, &sid, "/api/keys/update", up).await;
    own(
        &mut e,
        &sid,
        "/api/keys/update",
        json!({"id": id, "scopes": ["mcp", "read"]}),
    )
    .await;
    let r = tool(
        &mut e,
        &key,
        "save_memory",
        json!({"path": "Plan/Index.md", "content": "x"}),
    )
    .await;
    assert!(r["error"].is_object(), "{r}");
}

/// Every automation route refuses a key, the most powerful one included.
#[tokio::test(flavor = "multi_thread")]
async fn no_key_reaches_webhooks_backups_or_schedules() {
    let mut e = env("keys");
    let sid = owner(&mut e).await;
    let scopes = json!({"name": "Root", "scopes": ["mcp", "read", "write", "admin"]});
    let key = own(&mut e, &sid, "/api/keys", scopes).await.body["key"]
        .as_str()
        .unwrap()
        .to_string();
    for (method, path) in [
        (Method::GET, "/api/webhooks"),
        (Method::POST, "/api/webhooks"),
        (Method::POST, "/api/webhooks/x"),
        (Method::POST, "/api/webhooks/x/test"),
        (Method::GET, "/api/backups/auto"),
        (Method::POST, "/api/backups/auto"),
        (Method::POST, "/api/backups/auto/run"),
        (Method::GET, "/api/assistant/schedules"),
        (Method::POST, "/api/assistant/schedules"),
        (Method::POST, "/api/assistant/schedules/x/run"),
        (Method::POST, "/api/assistant/schedules/x/delete"),
        (Method::POST, "/api/approvals/1/reject"),
        (Method::GET, "/api/certificates"),
        (Method::POST, "/api/certificates"),
        (Method::POST, "/api/certificates/look"),
        (Method::GET, "/api/certificates/self"),
        (Method::POST, "/api/certificates/x"),
        (Method::POST, "/api/webhooks/x/secret"),
        (Method::POST, "/api/webhooks/preview"),
    ] {
        let o = Opts {
            key: Some(&key),
            same_origin: true,
            ..Default::default()
        };
        let body = (method == Method::POST).then(|| json!({}));
        let r = call(&mut e, method.clone(), path, body, o).await;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{method} {path}");
    }
}

/// A server that keeps what it is sent and answers with `status`.
fn receiver(status: u16) -> (String, std::sync::mpsc::Receiver<String>) {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/secret-topic", l.local_addr().unwrap());
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut got = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = s.read(&mut buf).unwrap_or(0);
                got.extend_from_slice(&buf[..n]);
                let t = String::from_utf8_lossy(&got).to_string();
                let want = t
                    .to_lowercase()
                    .split("content-length: ")
                    .nth(1)
                    .and_then(|x| x.split("\r\n").next()?.parse::<usize>().ok());
                let have = t.split_once("\r\n\r\n").map(|x| x.1.len());
                if n == 0 || matches!((want, have), (Some(w), Some(h)) if h >= w) {
                    break;
                }
            }
            let _ = write!(s, "HTTP/1.1 {status} X\r\nLocation: http://169.254.169.254/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            if tx.send(String::from_utf8_lossy(&got).to_string()).is_err() {
                return;
            }
        }
    });
    (url, rx)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_webhook_goes_from_a_trial_to_quiet_signed_messages() {
    let mut e = env("hook");
    let sid = owner(&mut e).await;
    memora_http::webhooks::spawn(&e.st);
    let (url, got) = receiver(200);
    let new = json!({
        "name": "Phone", "about": "New notes", "url": url, "events": ["note.created"],
        "sources": {"agents": "all"}, "token": "tk_123",
        "headers": [{"name": "Kiku", "value": "hv_456"}],
    });
    let r = own(&mut e, &sid, "/api/webhooks", new.clone()).await;
    assert_eq!(
        (r.status, r.body["needs"].clone()),
        (StatusCode::CONFLICT, json!("local"))
    );
    let mut yes = new.clone();
    yes["confirm"] = json!("This is in my own network");
    let r = own(&mut e, &sid, "/api/webhooks", yes).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let secret = r.body["secret"].as_str().unwrap().to_string();
    let path = format!(
        "/api/webhooks/{}",
        r.body["webhook"]["id"].as_str().unwrap()
    );
    // Neither the secret nor the token is ever shown again or stored in the open.
    let shown = see(&mut e, &sid, "/api/webhooks").await.to_string();
    assert!(
        !shown.contains(&secret)
            && !shown.contains("tk_123")
            && !shown.contains("hv_456")
            && !shown.contains("secret-topic")
    );
    let w = &e.st.mcp.automation().unwrap().webhooks().unwrap()[0];
    assert!(!w.secret.contains(&secret) && !w.token.contains("tk_123"));
    assert!(!w.url.contains("secret-topic") && w.host == "127.0.0.1");

    let r = own(&mut e, &sid, &path, json!({"action": "activate"})).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = own(&mut e, &sid, &format!("{path}/test"), json!({})).await;
    assert_eq!(r.body["ok"], true, "{}", r.body);
    let msg = got.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    assert!(msg.contains("Authorization: Bearer tk_123") && msg.contains("Kiku: hv_456"));
    assert!(msg.contains("webhook-signature: v1,") && !msg.contains(&secret));
    // Seen again only with the password.
    let show = format!("{path}/secret");
    let r = own(&mut e, &sid, &show, json!({"current": "wrong password"})).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = own(&mut e, &sid, &show, json!({"current": PASSWORD})).await;
    assert_eq!(r.body["secret"], json!(secret));
    let r = own(&mut e, &sid, &path, json!({"action": "activate"})).await;
    assert_eq!(r.body["webhook"]["state"], "active", "{}", r.body);

    let key = own(&mut e, &sid, "/api/keys", json!({"name": "Bot"}))
        .await
        .body["key"]
        .as_str()
        .unwrap()
        .to_string();
    e.st.db
        .write(|tx| {
            use memora_state::privacy::{set, Kind, Mode};
            set(
                tx,
                Kind::Folder,
                "Private",
                Mode::Deny,
                &["mnemo".into()].into(),
                1,
            )
        })
        .unwrap();
    for (title, folder) in [
        ("Launch", "Plan"),
        ("Salary", "Private"),
        ("Budget", "Plan"),
    ] {
        let args = json!({"title": title, "folder": folder, "content": "body text"});
        let r = tool(&mut e, &key, "create_memory", args).await;
        assert!(r["result"]["isError"] != json!(true), "{r}");
    }
    let msg = got
        .recv_timeout(std::time::Duration::from_secs(15))
        .unwrap();
    assert!(msg.contains("\"message\":\"2 new notes\""), "{msg}");
    for word in ["Launch", "Salary", "Plan", "body text"] {
        assert!(!msg.contains(word), "{word}");
    }
    // Nor does a private note that goes away, though its rule goes with it.
    let more = json!({"id": w_id(&path), "events": ["note.deleted"], "fields": ["title", "folder", "text"]});
    own(&mut e, &sid, "/api/webhooks", more).await;
    e.st.db
        .write(|tx| {
            use memora_state::privacy::{set, Kind, Mode};
            set(
                tx,
                Kind::Node,
                "Plan/Budget.md",
                Mode::Deny,
                &["mnemo".into()].into(),
                1,
            )
        })
        .unwrap();
    for note in ["Plan/Budget.md", "Plan/Launch.md"] {
        tool(&mut e, &key, "soft_delete", json!({"path": note})).await;
    }
    let msg = got
        .recv_timeout(std::time::Duration::from_secs(15))
        .unwrap();
    assert!(
        msg.contains("Note deleted: Launch") && !msg.contains("Budget"),
        "{msg}"
    );
    // A new secret, with the old one signing along for a while: two signatures, then one.
    let signatures = |msg: &str| msg.matches("v1,").count();
    let turn = json!({"action": "rotate", "keep_hours": 1});
    let r = own(&mut e, &sid, &path, turn).await;
    let newer = r.body["secret"].as_str().unwrap().to_string();
    assert_ne!(newer, secret);
    own(&mut e, &sid, &format!("{path}/test"), json!({})).await;
    let msg = got.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    assert_eq!(signatures(&msg), 2, "{msg}");
    let r = own(&mut e, &sid, &path, json!({"action": "drop_old"})).await;
    assert_eq!(r.body["webhook"]["old_until"], Value::Null);
    own(&mut e, &sid, &format!("{path}/test"), json!({})).await;
    let msg = got.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    assert_eq!(signatures(&msg), 1, "{msg}");
    // Another address needs its own yes and trial, and never gets the old token.
    let (other, _keep) = receiver(302);
    let r = own(
        &mut e,
        &sid,
        "/api/webhooks",
        json!({"id": w_id(&path), "url": other}),
    )
    .await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    let moved = json!({"id": w_id(&path), "url": other, "confirm": "This is in my own network"});
    let r = own(&mut e, &sid, "/api/webhooks", moved).await;
    assert_eq!(r.body["webhook"]["state"], "test");
    assert_eq!(r.body["webhook"]["has_token"], false);
    // A redirect is not followed.
    let r = own(&mut e, &sid, &format!("{path}/test"), json!({})).await;
    assert_eq!(
        (r.body["ok"].clone(), r.body["delivery"]["code"].clone()),
        (json!(false), json!(302))
    );
    let r = own(&mut e, &sid, &path, json!({"action": "revoke"})).await;
    assert_eq!(r.body["webhook"]["state"], "revoked");
    let w = &e.st.mcp.automation().unwrap().webhooks().unwrap()[0];
    assert!(w.secret.is_empty() && w.token.is_empty());
    for action in ["activate", "rotate"] {
        let r = own(&mut e, &sid, &path, json!({"action": action})).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{action}");
    }
}

fn w_id(path: &str) -> &str {
    path.rsplit('/').next().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_automatic_backup_needs_the_password_and_a_folder_of_its_own() {
    let mut e = env("backup");
    let sid = owner(&mut e).await;
    let out = e.vault.with_extension("out");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    let cadence = json!({"every": "day", "at": 180, "tz": "Asia/Jakarta"});
    let plan = |folder: &str, pw: &str| json!({"folder": folder, "current": pw, "cadence": cadence, "keep": 1});
    let to = "/api/backups/auto";
    let here = out.to_string_lossy().to_string();
    let r = own(&mut e, &sid, to, plan(&here, "wrong password")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let vault = e.vault.to_string_lossy().to_string();
    let state = e.st.db.state_dir().to_string_lossy().to_string();
    // The top of the drive that holds the notes: around them.
    let top = e.vault.ancestors().last().unwrap();
    let top = top.to_string_lossy().to_string();
    for bad in [
        "relative",
        "/no/such/folder",
        &format!("{vault}/Plan"),
        &state,
        &top,
    ] {
        let r = own(&mut e, &sid, to, plan(bad, PASSWORD)).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{bad}");
    }
    let r = own(&mut e, &sid, to, plan(&here, PASSWORD)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert!(r.body["plan"]["next_run"].as_i64().unwrap() > memora_state::now());
    let mut names = Vec::new();
    for _ in 0..2 {
        let r = own(&mut e, &sid, &format!("{to}/run"), json!({})).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        let v = loop {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            let v = see(&mut e, &sid, to).await;
            if v["running"] == false {
                break v;
            }
        };
        assert_eq!(v["plan"]["last"]["ok"], true, "{v}");
        assert_eq!(v["files"].as_array().unwrap().len(), 1);
        names.push(v["files"][0]["name"].as_str().unwrap().to_string());
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    }
    assert_ne!(names[0], names[1]);
    let zip = std::fs::File::open(out.join(&names[1])).unwrap();
    let zip = zip::ZipArchive::new(zip).unwrap();
    let inside: Vec<String> = zip.file_names().map(|n| n.unwrap().into_owned()).collect();
    assert!(
        inside.contains(&"vault/Plan/Index.md".into()) && inside.contains(&"RESTORE.txt".into())
    );
    assert!(inside
        .iter()
        .any(|n| n.starts_with("database/memora-") && n.ends_with(".db")));
    assert!(!inside.iter().any(|n| n.contains("key-seal")));
    // The drive is not there: its empty mount point gets nothing.
    std::fs::remove_file(out.join(".memora-backups")).unwrap();
    own(&mut e, &sid, &format!("{to}/run"), json!({})).await;
    tokio::time::sleep(std::time::Duration::from_millis(800)).await;
    let v = see(&mut e, &sid, to).await;
    assert_eq!(
        (v["plan"]["last"]["ok"].clone(), v["connected"].clone()),
        (json!(false), json!(false))
    );
    assert!(out.join(&names[1]).exists());
    std::fs::remove_dir_all(&out).unwrap();
}
