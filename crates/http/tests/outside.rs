//! Changes made outside Memora (`/api/outside`, MCP `list_outside` / `mark_seen`): what
//! Memora itself writes over HTTP or MCP is never listed, changes made in the vault folder
//! by hand are listed and grouped by folder, and nothing here ever changes a vault file.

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
    let vault =
        std::env::temp_dir().join(format!("memora-http-outside-{tag}-{}", std::process::id()));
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
async fn signed_in(e: &mut Env) -> String {
    arm(&cli(e), ArmMode::Bootstrap, "JKMN-PQRS");
    let r = bootstrap(e, "JKMN-PQRS").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    r.cookie()
}

/// Create an API key from the browser; returns (raw key, id).
async fn new_key(e: &mut Env, sid: &str, name: &str, scopes: &[&str]) -> (String, String) {
    let r = call(
        e,
        Method::POST,
        "/api/keys",
        Some(json!({"name": name, "scopes": scopes})),
        Opts {
            cookie: Some(sid),
            same_origin: true,
            ..Default::default()
        },
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    (
        r.body["key"].as_str().unwrap().to_string(),
        r.body["id"].as_str().unwrap().to_string(),
    )
}

fn rpc(method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
}

fn browser(sid: &str) -> Opts<'_> {
    Opts {
        cookie: Some(sid),
        same_origin: true,
        ..Default::default()
    }
}

/// Every file in the vault (path -> bytes), hidden folders included.
fn files(root: &std::path::Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut out = std::collections::BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else {
                let rel = p
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(rel, std::fs::read(&p).unwrap());
            }
        }
    }
    out
}

/// `kind what path [from]` of every listed change.
async fn changes(e: &mut Env, sid: &str) -> Vec<String> {
    let r = call(e, Method::GET, "/api/outside", None, browser(sid)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    r.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            let mut s = format!(
                "{} {} {}",
                i["kind"].as_str().unwrap(),
                i["what"].as_str().unwrap(),
                i["path"].as_str().unwrap()
            );
            if let Some(f) = i["from"].as_str() {
                s.push_str(&format!(" <- {f}"));
            }
            s
        })
        .collect()
}

async fn post(e: &mut Env, sid: &str, path: &str, body: Value) -> Value {
    let r = call(e, Method::POST, path, Some(body), browser(sid)).await;
    assert_eq!(r.status, StatusCode::OK, "{path}: {}", r.body);
    r.body
}

async fn tool(e: &mut Env, key: &str, name: &str, args: Value) -> Value {
    let r = call(
        e,
        Method::POST,
        "/mcp",
        Some(rpc("tools/call", json!({"name": name, "arguments": args}))),
        Opts {
            key: Some(key),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(r.body["result"]["isError"], false, "{name}: {}", r.body);
    let text = r.body["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or("null");
    serde_json::from_str(text).unwrap_or(Value::Null)
}

#[tokio::test]
async fn memora_own_writes_are_never_listed() {
    let mut e = env("own");
    std::fs::create_dir_all(e.vault.join("Notes/Deep")).unwrap();
    std::fs::write(e.vault.join("Notes/Deep/a.md"), "# A\n").unwrap();
    std::fs::write(e.vault.join("loose.md"), "# Loose\n").unwrap();
    let sid = signed_in(&mut e).await;
    // An existing vault starts with nothing listed.
    assert_eq!(changes(&mut e, &sid).await, Vec::<String>::new());

    // The web UI.
    post(
        &mut e,
        &sid,
        "/api/create",
        json!({"title": "Fresh", "folder": "Notes"}),
    )
    .await;
    post(
        &mut e,
        &sid,
        "/api/save",
        json!({"path": "Notes/Fresh.md", "content": "# Fresh\n\nmore\n"}),
    )
    .await;
    post(
        &mut e,
        &sid,
        "/api/rename",
        json!({"path": "Notes/Fresh.md", "name": "Renamed"}),
    )
    .await;
    post(
        &mut e,
        &sid,
        "/api/move",
        json!({"path": "Notes/Renamed.md", "folder": "Plan"}),
    )
    .await;
    post(
        &mut e,
        &sid,
        "/api/folder/rename",
        json!({"folder": "Notes/Deep", "name": "Deeper"}),
    )
    .await;
    std::fs::create_dir_all(e.vault.join("Archive")).unwrap();
    post(
        &mut e,
        &sid,
        "/api/folder/move",
        json!({"folder": "Notes", "into": "Archive"}),
    )
    .await;
    post(
        &mut e,
        &sid,
        "/api/delete",
        json!({"path": "loose.md", "mode": "trash"}),
    )
    .await;
    let t = call(&mut e, Method::GET, "/api/trash", None, browser(&sid)).await;
    let name = t.body["items"][0]["name"]
        .as_str()
        .expect("a trash entry")
        .to_string();
    post(&mut e, &sid, "/api/trash/restore", json!({"name": name})).await;
    post(
        &mut e,
        &sid,
        "/api/delete-folder",
        json!({"folder": "Archive/Notes/Deeper"}),
    )
    .await;
    assert_eq!(changes(&mut e, &sid).await, Vec::<String>::new());

    // An agent over MCP.
    let (k, _) = new_key(&mut e, &sid, "agent", &["read", "write", "mcp"]).await;
    tool(
        &mut e,
        &k,
        "create_memory",
        json!({"title": "Agent note", "folder": "Inbox", "content": "# Agent note\n"}),
    )
    .await;
    tool(
        &mut e,
        &k,
        "save_memory",
        json!({"path": "Inbox/Agent note.md", "content": "# Agent note\n\nmore\n"}),
    )
    .await;
    tool(
        &mut e,
        &k,
        "move_memory",
        json!({"path": "Inbox/Agent note.md", "folder": "Plan"}),
    )
    .await;
    tool(
        &mut e,
        &k,
        "rename_folder",
        json!({"folder": "Plan", "name": "Plans"}),
    )
    .await;
    tool(
        &mut e,
        &k,
        "move_folder",
        json!({"folder": "Inbox", "into": "Archive"}),
    )
    .await;
    tool(
        &mut e,
        &k,
        "soft_delete",
        json!({"path": "Plans/Renamed.md"}),
    )
    .await;
    assert_eq!(changes(&mut e, &sid).await, Vec::<String>::new());
}

#[tokio::test]
async fn changes_made_outside_are_listed_by_folder_and_files_stay_as_they_are() {
    let mut e = env("outside");
    let v = e.vault.clone();
    std::fs::create_dir_all(v.join("Keep/Old")).unwrap();
    std::fs::create_dir_all(v.join("Gone")).unwrap();
    std::fs::create_dir_all(v.join("Trip")).unwrap();
    std::fs::write(v.join("Keep/stay.md"), "# Stay\n").unwrap();
    std::fs::write(v.join("Keep/rename-me.md"), "# Rename me\n").unwrap();
    std::fs::write(v.join("Keep/Old/x.md"), "# X\n").unwrap();
    std::fs::write(v.join("Keep/Old/y.md"), "# Y\n").unwrap();
    std::fs::write(v.join("Gone/a.md"), "# Gone A\n").unwrap();
    std::fs::write(v.join("Gone/b.md"), "# Gone B\n").unwrap();
    std::fs::write(v.join("Trip/drop.md"), "# Drop\n").unwrap();
    let sid = signed_in(&mut e).await;
    assert_eq!(changes(&mut e, &sid).await, Vec::<String>::new());

    // By hand, outside Memora.
    std::fs::write(v.join("Keep/new.md"), "# New\n").unwrap();
    std::fs::create_dir_all(v.join("Inbox/Vox")).unwrap();
    std::fs::write(v.join("Inbox/Vox/one.md"), "# One\n").unwrap();
    std::fs::write(v.join("Inbox/Vox/two.md"), "# Two\n").unwrap();
    std::fs::remove_dir_all(v.join("Gone")).unwrap();
    std::fs::remove_file(v.join("Trip/drop.md")).unwrap();
    std::fs::write(v.join("Trip/other.md"), "# Other\n").unwrap();
    std::fs::rename(v.join("Keep/rename-me.md"), v.join("Keep/renamed.md")).unwrap();
    std::fs::create_dir_all(v.join("Archive")).unwrap();
    std::fs::rename(v.join("Keep/Old"), v.join("Archive/Old")).unwrap();
    std::fs::write(v.join("Keep/stay.md"), "# Stay\n\nedited outside\n").unwrap();

    let before = files(&v);
    let listed = changes(&mut e, &sid).await;
    let mut sorted = listed.clone();
    sorted.sort();
    assert_eq!(
        sorted,
        [
            "added folder Inbox",
            "added note Keep/new.md",
            "added note Trip/other.md",
            "moved folder Archive/Old <- Keep/Old",
            "moved note Keep/renamed.md <- Keep/rename-me.md",
            "removed folder Gone",
            "removed note Trip/drop.md",
        ]
    );

    // Marking some as seen.
    let r = post(
        &mut e,
        &sid,
        "/api/outside/seen",
        json!({"paths": ["Inbox", "Gone", "Keep/renamed.md"]}),
    )
    .await;
    assert_eq!(r["marked"], 3, "{r}");
    let mut left = changes(&mut e, &sid).await;
    left.sort();
    assert_eq!(
        left,
        [
            "added note Keep/new.md",
            "added note Trip/other.md",
            "moved folder Archive/Old <- Keep/Old",
            "removed note Trip/drop.md",
        ]
    );

    // A note moved through Memora leaves the list too.
    post(
        &mut e,
        &sid,
        "/api/move",
        json!({"path": "Keep/new.md", "folder": "Archive"}),
    )
    .await;
    let mut left = changes(&mut e, &sid).await;
    left.sort();
    assert_eq!(
        left,
        [
            "added note Trip/other.md",
            "moved folder Archive/Old <- Keep/Old",
            "removed note Trip/drop.md",
        ]
    );

    // An agent sees and clears the rest.
    let (k, _) = new_key(&mut e, &sid, "agent", &["read", "write", "mcp"]).await;
    let l = tool(&mut e, &k, "list_outside", json!({})).await;
    assert_eq!(l["count"], 3, "{l}");
    let before_mark = files(&v);
    let m = tool(&mut e, &k, "mark_seen", json!({"all": true})).await;
    assert_eq!(m["left"], 0, "{m}");
    assert_eq!(changes(&mut e, &sid).await, Vec::<String>::new());

    // Listing and marking never touched a file in the vault.
    assert_eq!(files(&v), before_mark);
    let mut expect = before.clone();
    // ...apart from the one move asked for above.
    let moved = expect.remove("Keep/new.md").unwrap();
    expect.insert("Archive/new.md".into(), moved);
    let now = files(&v);
    for (p, b) in &expect {
        if p.ends_with(".md") {
            assert_eq!(now.get(p), Some(b), "{p} changed");
        }
    }
}

#[tokio::test]
async fn outside_list_is_for_the_browser_and_keeps_hidden_paths_hidden() {
    let mut e = env("auth");
    let sid = signed_in(&mut e).await;
    assert_eq!(changes(&mut e, &sid).await, Vec::<String>::new());
    let (k, kid) = new_key(&mut e, &sid, "agent", &["read", "write", "mcp", "admin"]).await;
    let agent = || Opts {
        key: Some(&k),
        ..Default::default()
    };
    for (m, p) in [
        (Method::GET, "/api/outside"),
        (Method::POST, "/api/outside/seen"),
    ] {
        let r = call(
            &mut e,
            m.clone(),
            p,
            Some(json!({"all": true})),
            Opts::default(),
        )
        .await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{m} {p}");
        let r = call(&mut e, m.clone(), p, Some(json!({"all": true})), agent()).await;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{m} {p}: {}", r.body);
    }
    // Cross-site writes are refused.
    let r = call(
        &mut e,
        Method::POST,
        "/api/outside/seen",
        Some(json!({"all": true})),
        Opts {
            cookie: Some(&sid),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    // Nothing named: refused.
    let r = call(
        &mut e,
        Method::POST,
        "/api/outside/seen",
        Some(json!({})),
        browser(&sid),
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);

    // A key that may not see a folder never sees (or marks) a change in it.
    std::fs::create_dir_all(e.vault.join("Private")).unwrap();
    std::fs::write(e.vault.join("Private/diary.md"), "# Diary\n").unwrap();
    std::fs::write(e.vault.join("open.md"), "# Open\n").unwrap();
    let r = call(
        &mut e,
        Method::PUT,
        "/api/privacy/path",
        Some(json!({"path": "Private", "kind": "folder", "mode": "deny", "keys": [kid]})),
        browser(&sid),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let l = tool(&mut e, &k, "list_outside", json!({})).await;
    let txt = l.to_string();
    assert!(txt.contains("open.md") && !txt.contains("Private"), "{l}");
    tool(&mut e, &k, "mark_seen", json!({"all": true})).await;
    assert_eq!(changes(&mut e, &sid).await, ["added folder Private"]);
}

async fn sorted_changes(e: &mut Env, sid: &str) -> Vec<String> {
    let mut l = changes(e, sid).await;
    l.sort();
    l
}

/// What sync apps (iCloud Drive, Dropbox, Syncthing, git) and people do to a vault folder:
/// odd names, hidden and temporary files, conflict copies, case-only renames, moves with
/// edits, duplicate and empty notes, deep trees and files that come back unchanged.
#[tokio::test]
async fn sync_app_patterns_are_listed_as_they_happened() {
    let mut e = env("sync");
    let v = e.vault.clone();
    for d in ["Notes", "Dup", "Empty"] {
        std::fs::create_dir_all(v.join(d)).unwrap();
    }
    std::fs::write(v.join("Notes/a.md"), "# A\n\nalpha\n").unwrap();
    std::fs::write(v.join("Notes/b.md"), "# B\n\nbeta\n").unwrap();
    std::fs::write(v.join("Notes/move-edit.md"), "# Move edit\n").unwrap();
    std::fs::write(v.join("Notes/back.md"), "# Back\n").unwrap();
    std::fs::write(v.join("Notes/edited.md"), "# Edited\n").unwrap();
    std::fs::write(v.join("Dup/one.md"), "# Same\n").unwrap();
    std::fs::write(v.join("Dup/two.md"), "# Same\n").unwrap();
    std::fs::write(v.join("Empty/e.md"), "").unwrap();
    let sid = signed_in(&mut e).await;
    assert_eq!(changes(&mut e, &sid).await, Vec::<String>::new());

    // Names with spaces, punctuation and other scripts.
    std::fs::create_dir_all(v.join("Daily Notes")).unwrap();
    std::fs::write(v.join("Daily Notes/Meeting — Monday ☕.md"), "# Meeting\n").unwrap();
    std::fs::create_dir_all(v.join("日本語")).unwrap();
    std::fs::write(v.join("日本語/メモ.md"), "# メモ\n").unwrap();
    // Not notes: iCloud placeholders, hidden sync folders, temporary and other files.
    std::fs::write(v.join("Notes/.c.md.icloud"), "placeholder").unwrap();
    std::fs::write(v.join("Notes/.hidden.md"), "# Hidden\n").unwrap();
    std::fs::create_dir_all(v.join(".stfolder")).unwrap();
    std::fs::write(v.join(".stfolder/x.md"), "# Sync internal\n").unwrap();
    std::fs::write(v.join("Notes/c.md.tmp"), "partial").unwrap();
    std::fs::write(v.join("Notes/photo.png"), [0u8, 1, 2]).unwrap();
    // A conflict copy beside its original.
    std::fs::write(v.join("Notes/a 2.md"), "# A\n\nalpha\n").unwrap();
    // A rename that only changes case.
    std::fs::rename(v.join("Notes/b.md"), v.join("Notes/B.md")).unwrap();
    // Moved and edited at once: no longer the same note.
    std::fs::create_dir_all(v.join("Other")).unwrap();
    std::fs::rename(v.join("Notes/move-edit.md"), v.join("Other/move-edit.md")).unwrap();
    std::fs::write(v.join("Other/move-edit.md"), "# Move edit\n\nchanged\n").unwrap();
    // Two notes with the same text move together: each keeps its own name.
    std::fs::create_dir_all(v.join("Dup2")).unwrap();
    std::fs::rename(v.join("Dup/one.md"), v.join("Dup2/one.md")).unwrap();
    std::fs::rename(v.join("Dup/two.md"), v.join("Dup2/two.md")).unwrap();
    std::fs::remove_dir(v.join("Dup")).unwrap();
    // Empty notes cannot be matched by content.
    std::fs::create_dir_all(v.join("Empty2")).unwrap();
    std::fs::rename(v.join("Empty/e.md"), v.join("Empty2/e.md")).unwrap();
    std::fs::remove_dir(v.join("Empty")).unwrap();
    // Deleted and downloaded again unchanged; a known note edited elsewhere.
    std::fs::remove_file(v.join("Notes/back.md")).unwrap();
    std::fs::write(v.join("Notes/back.md"), "# Back\n").unwrap();
    std::fs::write(v.join("Notes/edited.md"), "# Edited\n\nfrom the phone\n").unwrap();
    // A deep tree synced in at once.
    for m in 1..=12 {
        std::fs::create_dir_all(v.join(format!("Big/2026/{m:02}"))).unwrap();
        for d in 1..=25 {
            std::fs::write(
                v.join(format!("Big/2026/{m:02}/{d:02}.md")),
                format!("# {m}-{d}\n"),
            )
            .unwrap();
        }
    }

    let before = files(&v);
    assert_eq!(
        sorted_changes(&mut e, &sid).await,
        [
            "added folder Big",
            "added folder Daily Notes",
            "added folder Empty2",
            "added folder Other",
            "added folder 日本語",
            "added note Notes/a 2.md",
            "moved folder Dup2 <- Dup",
            "moved note Notes/B.md <- Notes/b.md",
            "removed folder Empty",
            "removed note Notes/move-edit.md",
        ]
    );
    // A folder item counts every note and names at most 200 of them.
    let r = call(&mut e, Method::GET, "/api/outside", None, browser(&sid)).await;
    let big = r.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["path"] == "Big")
        .unwrap()
        .clone();
    assert_eq!(big["notes"], 300, "{big}");
    assert_eq!(big["paths"].as_array().unwrap().len(), 200);
    // Marking the folder by its path clears all 300 notes, even the ones not named.
    let m = post(&mut e, &sid, "/api/outside/seen", json!({"paths": ["Big"]})).await;
    assert_eq!(m["left"], 9, "{m}");
    // Marking by a moved item's old path works too.
    let m = post(
        &mut e,
        &sid,
        "/api/outside/seen",
        json!({"paths": ["Notes/b.md", "Dup"]}),
    )
    .await;
    assert_eq!(m["left"], 7, "{m}");
    // Asking again changes nothing.
    assert_eq!(sorted_changes(&mut e, &sid).await.len(), 7);
    assert_eq!(files(&v), before, "listing or marking changed a file");
}

/// Memora's own writes while changes from outside wait never hide them, and what Memora
/// does to a listed note (save, move) takes just that note off the list.
#[tokio::test]
async fn memora_writes_keep_waiting_outside_changes_listed() {
    let mut e = env("mixed");
    let v = e.vault.clone();
    let sid = signed_in(&mut e).await;
    assert_eq!(changes(&mut e, &sid).await, Vec::<String>::new());
    std::fs::create_dir_all(v.join("Inbox")).unwrap();
    std::fs::write(v.join("Inbox/one.md"), "# One\n").unwrap();
    std::fs::write(v.join("Inbox/two.md"), "# Two\n").unwrap();
    std::fs::write(v.join("loose.md"), "# Loose\n").unwrap();
    let (k, _) = new_key(&mut e, &sid, "agent", &["read", "write", "mcp"]).await;

    // Unrelated writes over HTTP and MCP.
    post(
        &mut e,
        &sid,
        "/api/create",
        json!({"title": "Mine", "folder": "Plan"}),
    )
    .await;
    tool(
        &mut e,
        &k,
        "create_memory",
        json!({"title": "Agent note", "folder": "Plan", "content": "# Agent\n"}),
    )
    .await;
    assert_eq!(
        sorted_changes(&mut e, &sid).await,
        ["added folder Inbox", "added note loose.md"]
    );

    // The owner saves a listed note in Memora: only that note leaves the list.
    post(
        &mut e,
        &sid,
        "/api/save",
        json!({"path": "Inbox/one.md", "content": "# One\n\ntidied\n"}),
    )
    .await;
    assert_eq!(
        sorted_changes(&mut e, &sid).await,
        ["added note Inbox/two.md", "added note loose.md"]
    );
    // An agent files the rest: moved notes are not listed at their new place.
    tool(
        &mut e,
        &k,
        "move_memory",
        json!({"path": "loose.md", "folder": "Plan"}),
    )
    .await;
    tool(
        &mut e,
        &k,
        "move_memory",
        json!({"path": "Inbox/two.md", "folder": "Plan"}),
    )
    .await;
    assert_eq!(changes(&mut e, &sid).await, Vec::<String>::new());
}

/// A folder linked into the vault (for example an iCloud Drive folder) is not followed:
/// its notes are neither shown nor listed. Copy or sync the files into the vault instead.
#[cfg(unix)]
#[tokio::test]
async fn linked_folders_are_not_followed() {
    let mut e = env("link");
    let v = e.vault.clone();
    let sid = signed_in(&mut e).await;
    let outside = v.with_extension("cloud");
    let _ = std::fs::remove_dir_all(&outside);
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("synced.md"), "# Synced\n").unwrap();
    std::os::unix::fs::symlink(&outside, v.join("Cloud")).unwrap();
    std::os::unix::fs::symlink(outside.join("synced.md"), v.join("linked.md")).unwrap();
    assert_eq!(changes(&mut e, &sid).await, Vec::<String>::new());
    let _ = std::fs::remove_dir_all(&outside);
}

/// Agents are told about the list when they connect, see both tools, and a read-only key
/// can list but not mark.
#[tokio::test]
async fn agents_hear_about_the_list() {
    let mut e = env("agents");
    let sid = signed_in(&mut e).await;
    let (k, _) = new_key(&mut e, &sid, "agent", &["read", "write", "mcp"]).await;
    let r = call(
        &mut e,
        Method::POST,
        "/mcp",
        Some(rpc(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}),
        )),
        Opts {
            key: Some(&k),
            ..Default::default()
        },
    )
    .await;
    let ins = r.body["result"]["instructions"]
        .as_str()
        .unwrap_or_default();
    assert!(
        ins.contains("list_outside") && ins.contains("mark_seen"),
        "{}",
        r.body
    );
    let r = call(
        &mut e,
        Method::POST,
        "/mcp",
        Some(rpc("tools/list", json!({}))),
        Opts {
            key: Some(&k),
            ..Default::default()
        },
    )
    .await;
    let names: Vec<&str> = r.body["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(names.contains(&"list_outside") && names.contains(&"mark_seen"));

    // The list starts when Memora first looks at the vault.
    assert_eq!(changes(&mut e, &sid).await, Vec::<String>::new());
    std::fs::write(e.vault.join("dropped.md"), "# Dropped\n").unwrap();
    let (ro, _) = new_key(&mut e, &sid, "reader", &["read", "mcp"]).await;
    let l = tool(&mut e, &ro, "list_outside", json!({})).await;
    assert_eq!(l["count"], 1, "{l}");
    let r = call(
        &mut e,
        Method::POST,
        "/mcp",
        Some(rpc(
            "tools/call",
            json!({"name": "mark_seen", "arguments": {"all": true}}),
        )),
        Opts {
            key: Some(&ro),
            ..Default::default()
        },
    )
    .await;
    assert!(
        r.body["error"].is_object() || r.body["result"]["isError"] == true,
        "a read-only key marked changes: {}",
        r.body
    );
    assert_eq!(changes(&mut e, &sid).await, ["added note dropped.md"]);
}
