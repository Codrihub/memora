//! Certificates of the owner's own servers, in one place: what Memora trusts besides the public
//! authorities, and for which servers. Model providers and webhooks keep none themselves; whatever
//! Memora connects to asks here ([`for_address`]).
//!
//! * `GET  /api/certificates` -> `{certificates, file, phrase, max}`, each with what it says, the
//!   servers it counts for and who uses it; `file` is the one of `MEMORA_CA_FILE`, if set.
//! * `GET  /api/certificates/self` -> the certificate of Memora's own public address, which agents
//!   and browsers have to accept.
//! * `POST /api/certificates/look` `{url | webhook | ca}` -> what a server shows, or what a file
//!   holds, to be compared before it is trusted.
//! * `POST /api/certificates` `{id?, name, ca?, hosts, everywhere, confirm?}` -> as `GET`. A new
//!   certificate, or one that is to count everywhere, needs the typed phrase in `confirm`.
//! * `POST /api/certificates/{id}` `{action: "delete"}` -> as `GET`.
//!
//! Only the signed-in owner. The log of changes has the name, never the certificate.

use crate::api::{act, bad, body_str};
use crate::outbound::{self, TRUST_PHRASE};
use crate::review::{owner_acts, owner_only};
use crate::{cache, ApiKeyCaller, AppState};
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use memora_state::automation::{Trusted, TRUSTED_MAX};
use serde_json::{json, Value};

const NAME_MAX: usize = 60;
const HOSTS_MAX: usize = 20;
const BODY_LIMIT: usize = 128 * 1024;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/certificates", get(h_list).post(h_save))
        .route("/api/certificates/look", post(h_look))
        .route("/api/certificates/self", get(h_self))
        .route("/api/certificates/{id}", post(h_act))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
}

/// What to trust for one address besides the public authorities.
#[derive(Debug, Clone, Default)]
pub(crate) struct Extra {
    /// PEM; empty: nothing.
    pub pem: String,
    /// Some of it counts for this server only, so a redirect to another must not be followed.
    pub bound: bool,
}

/// The certificates of the file named by `MEMORA_CA_FILE`, trusted for every connection: for a
/// server that is set up by its environment. Read again each time, so a renewed file counts at
/// once; `None` when no file is named.
fn from_file() -> Option<(String, Result<String, String>)> {
    let path = std::env::var("MEMORA_CA_FILE").ok()?;
    let path = path.trim().to_string();
    if path.is_empty() {
        return None;
    }
    let read = std::fs::read_to_string(&path)
        .map_err(|e| format!("it cannot be read: {e}"))
        .and_then(|pem| outbound::certificates(&pem).map(|_| pem));
    Some((path, read))
}

pub(crate) fn for_address(st: &AppState, url: &str) -> Extra {
    let mut extra = from_list(st, url);
    match from_file() {
        Some((_, Ok(pem))) => {
            extra.pem.push_str(&pem);
            extra.pem.push('\n');
        }
        Some((path, Err(e))) => tracing::warn!("MEMORA_CA_FILE {path} is not used: {e}"),
        None => {}
    }
    extra
}

fn from_list(st: &AppState, url: &str) -> Extra {
    let list = match st.mcp.automation().and_then(|a| a.trusted()) {
        Ok(l) => l,
        Err(e) => {
            tracing::warn!("the trusted certificates could not be read: {e}");
            return Extra::default();
        }
    };
    let Some(host) = host_of(url) else {
        return Extra::default();
    };
    let mine: Vec<&Trusted> = list.iter().filter(|c| counts(c, &host)).collect();
    Extra {
        pem: mine.iter().map(|c| format!("{}\n", c.pem)).collect(),
        bound: mine.iter().any(|c| !c.everywhere),
    }
}

fn counts(c: &Trusted, host: &str) -> bool {
    c.everywhere || c.hosts.iter().any(|h| h == host)
}

/// The server in an address, or in what somebody types for one: no scheme, port or path.
fn host_of(s: &str) -> Option<String> {
    let s = s.trim();
    let full = if s.contains("://") {
        s.to_string()
    } else {
        format!("https://{s}")
    };
    let u = url::Url::parse(&full).ok()?;
    let host = u.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    (!host.is_empty() && !host.contains('*')).then_some(host)
}

/// Every provider and webhook with an https address: (kind, name, id, host).
fn users(st: &AppState) -> Vec<(&'static str, String, String, String)> {
    let mut out: Vec<(&'static str, String, String, String)> =
        crate::assistant::provider_addresses(st)
            .into_iter()
            .filter(|(_, _, url)| url.starts_with("https://"))
            .filter_map(|(id, name, url)| Some(("provider", name, id, host_of(&url)?)))
            .collect();
    let hooks = st.mcp.automation().and_then(|a| a.webhooks());
    out.extend(
        hooks
            .unwrap_or_default()
            .into_iter()
            .filter(|w| w.status != "revoked")
            .map(|w| ("webhook", w.name, w.id, w.host)),
    );
    out
}

fn list(st: &AppState) -> Result<Value, String> {
    let all = st
        .mcp
        .automation()
        .and_then(|a| a.trusted())
        .map_err(|e| e.to_string())?;
    let users = users(st);
    let rows: Vec<Value> = all
        .iter()
        .map(|c| {
            // One for everywhere is used by whom it could matter to: servers named by it.
            let used: Vec<Value> = users
                .iter()
                .filter(|u| c.hosts.contains(&u.3))
                .map(|(kind, name, id, _)| json!({"kind": kind, "name": name, "id": id}))
                .collect();
            json!({
                "id": c.id, "name": c.name, "hosts": c.hosts, "everywhere": c.everywhere,
                "created_at": c.created_at, "used_by": used,
                "certificates": outbound::certificates(&c.pem).unwrap_or_default(),
            })
        })
        .collect();
    let file = from_file().map(|(path, read)| match read {
        Ok(pem) => json!({
            "path": path, "certificates": outbound::certificates(&pem).unwrap_or_default(),
        }),
        Err(e) => json!({"path": path, "certificates": [], "error": e}),
    });
    Ok(json!({
        "certificates": rows, "file": file, "phrase": TRUST_PHRASE, "max": TRUSTED_MAX,
    }))
}

fn save(st: &AppState, b: &Value) -> Result<String, String> {
    let a = st.mcp.automation().map_err(|e| e.to_string())?;
    let all = a.trusted().map_err(|e| e.to_string())?;
    let before = match body_str(b, "id") {
        Some(id) => Some(
            all.iter()
                .find(|c| c.id == id)
                .cloned()
                .ok_or("no such certificate")?,
        ),
        None if all.len() >= TRUSTED_MAX => {
            return Err(format!("at most {TRUSTED_MAX} certificates"))
        }
        None => None,
    };
    let sure = b["confirm"] == TRUST_PHRASE;
    let pem = b["ca"].as_str().map(str::trim).filter(|p| !p.is_empty());
    let mut c = before.clone().unwrap_or_default();
    if let Some(pem) = pem {
        outbound::certificates(pem)?;
        c.pem = pem.into();
    }
    if c.pem.is_empty() {
        return Err("choose a certificate".into());
    }
    if let Some(name) = b["name"].as_str() {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        c.name = name.chars().take(NAME_MAX).collect();
    }
    if c.name.is_empty() {
        let first = outbound::certificates(&c.pem)?.into_iter().next();
        c.name = first
            .map(|x| x.name)
            .filter(|n| !n.is_empty())
            .unwrap_or("Certificate".into());
    }
    if let Some(hosts) = b["hosts"].as_array() {
        c.hosts = hosts
            .iter()
            .filter_map(Value::as_str)
            .filter(|h| !h.trim().is_empty())
            .map(|h| host_of(h).ok_or_else(|| format!("not a server: {}", h.trim())))
            .collect::<Result<_, _>>()?;
        c.hosts.sort();
        c.hosts.dedup();
        if c.hosts.len() > HOSTS_MAX {
            return Err(format!("at most {HOSTS_MAX} servers"));
        }
    }
    if let Some(e) = b["everywhere"].as_bool() {
        c.everywhere = e;
    }
    if c.hosts.is_empty() && !c.everywhere {
        return Err("name the server it is for".into());
    }
    // Trusting something new, or something for all there is, takes the words.
    let wider = c.everywhere && !before.as_ref().is_some_and(|b| b.everywhere);
    if (pem.is_some() || wider) && !sure {
        return Err(format!("type \"{TRUST_PHRASE}\" to trust it"));
    }
    let now = memora_state::now();
    if before.is_none() {
        c.id = memora_gateway::random_token("ct");
        c.created_at = now;
    }
    c.updated_at = now;
    a.save_trusted(&c).map_err(|e| e.to_string())?;
    let what = if c.everywhere {
        "everywhere".to_string()
    } else {
        c.hosts.join(", ")
    };
    Ok(format!("{} ({what})", c.name))
}

fn owner_name(st: &AppState, headers: &HeaderMap) -> Option<String> {
    cache::session_of(st, headers).map(|s| s.user)
}

/// The list, or why there is none.
async fn answer(st: AppState) -> Response {
    match crate::blocking(move || list(&st)).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => bad(&e),
    }
}

async fn h_list(State(st): State<AppState>, key: Option<Extension<ApiKeyCaller>>) -> Response {
    if let Err(r) = owner_only(&key) {
        return r;
    }
    answer(st).await
}

/// How Memora's own address looks to who connects to it: agents check it as Memora checks others.
async fn h_self(key: Option<Extension<ApiKeyCaller>>) -> Response {
    if let Err(r) = owner_only(&key) {
        return r;
    }
    let base = memora_mcp::links::configured_base();
    let https = base.is_some_and(|b| b.starts_with("https://"));
    let mut v = json!({"base": base, "https": https});
    if let Some(base) = base.filter(|_| https) {
        match crate::blocking(move || outbound::shown(base)).await {
            Ok(c) => {
                v["public"] = json!(c.public);
                v["own"] = json!(c.own);
                v["ca"] = json!(c.pem);
                v["certificates"] = json!(outbound::certificates(&c.pem).unwrap_or_default());
            }
            Err(e) => v["error"] = json!(e),
        }
    }
    Json(v).into_response()
}

async fn h_look(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if let Err(r) = owner_acts(&key, &headers) {
        return r;
    }
    let read = crate::blocking(move || -> Result<Value, String> {
        let url = match (body_str(&b, "url"), body_str(&b, "webhook")) {
            (Some(u), _) if u.contains("://") => u,
            (Some(u), _) => format!("https://{u}"),
            (None, Some(id)) => crate::webhooks::address(&st, &id)?,
            (None, None) => {
                let list = outbound::certificates(b["ca"].as_str().unwrap_or(""))?;
                return Ok(json!({ "certificates": list }));
            }
        };
        let c = outbound::shown(&url)?;
        Ok(json!({
            "certificates": outbound::certificates(&c.pem)?, "ca": c.pem, "own": c.own,
            "public": c.public, "host": host_of(&url),
        }))
    })
    .await;
    match read {
        Ok(mut v) => {
            v["phrase"] = json!(TRUST_PHRASE);
            Json(v).into_response()
        }
        Err(e) => bad(&e),
    }
}

async fn h_save(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if let Err(r) = owner_acts(&key, &headers) {
        return r;
    }
    let st2 = st.clone();
    match crate::blocking(move || save(&st2, &b)).await {
        Ok(what) => {
            let who = owner_name(&st, &headers);
            act(&st, &headers, "certificate_saved", who.as_deref(), &what);
            answer(st).await
        }
        Err(e) => bad(&e),
    }
}

async fn h_act(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if let Err(r) = owner_acts(&key, &headers) {
        return r;
    }
    if b["action"] != "delete" {
        return bad("action: delete");
    }
    let st2 = st.clone();
    let gone = crate::blocking(move || {
        let a = st2.mcp.automation()?;
        let name = a.trusted()?.into_iter().find(|c| c.id == id);
        a.delete_trusted(&id).map(|()| name.map(|c| c.name))
    })
    .await;
    match gone {
        Ok(Some(name)) => {
            let who = owner_name(&st, &headers);
            act(&st, &headers, "certificate_deleted", who.as_deref(), &name);
            answer(st).await
        }
        Ok(None) => bad("no such certificate"),
        Err(e) => bad(&e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_is_read_out_of_whatever_is_typed() {
        for s in [
            "ai.example.com",
            " https://AI.example.com:8443/v1 ",
            "ai.example.com:8443",
            "ai.example.com.",
        ] {
            assert_eq!(host_of(s).as_deref(), Some("ai.example.com"), "{s}");
        }
        assert_eq!(
            host_of("https://192.0.2.7:1/x").as_deref(),
            Some("192.0.2.7")
        );
        assert_eq!(host_of("[fd00::1]:9").as_deref(), Some("[fd00::1]"));
        for s in ["", "https://", "*.example.com", "a b"] {
            assert_eq!(host_of(s), None, "{s}");
        }
    }

    #[test]
    fn a_certificate_counts_for_its_servers_and_no_other() {
        let mut c = Trusted {
            hosts: vec!["ai.example.com".into()],
            ..Default::default()
        };
        assert!(counts(&c, "ai.example.com"));
        assert!(!counts(&c, "example.com") && !counts(&c, "x.ai.example.com"));
        c.everywhere = true;
        assert!(counts(&c, "example.com"));
    }
}
