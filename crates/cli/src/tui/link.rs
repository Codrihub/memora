//! The console's way to the running server: the same routes the browser uses, over a short
//! owner session on this machine (shown in /sessions as "console") that ends with the command.

use crate::{store, Ctx};
use anyhow::{anyhow, bail, Result};
use memora_state::session;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::sync::Mutex;
use std::time::Duration;

/// How to end the link that is open, for Ctrl+C.
static OPEN: Mutex<Option<(ureq::Agent, String, String)>> = Mutex::new(None);

/// Ctrl+C: sign the open link out, so no session outlives the console.
pub(super) fn interrupted() {
    let open = OPEN.try_lock().ok().and_then(|mut o| o.take());
    if let Some((agent, base, cookie)) = open {
        let _ = agent
            .post(&format!("{base}/api/auth/logout"))
            .timeout(Duration::from_secs(2))
            .set("Cookie", &cookie)
            .set("Origin", &base)
            .call();
    }
}

/// The reply on screen, as the address of its chat.
static REPLY: Mutex<Option<String>> = Mutex::new(None);

/// While it lives, the first Ctrl+C stops the reply at `path` (`…/sessions/ID/chat`) instead of
/// ending the console; the second one still ends it.
pub(super) struct Replying;

impl Replying {
    pub(super) fn to(path: &str) -> Replying {
        if let (Ok(mut r), Some((chat, _))) = (REPLY.lock(), path.rsplit_once('/')) {
            *r = Some(chat.to_string());
            super::watch_reply(true);
        }
        Replying
    }
}

impl Drop for Replying {
    fn drop(&mut self) {
        super::watch_reply(false);
        if let Ok(mut r) = REPLY.lock() {
            *r = None;
        }
    }
}

/// Ask the server to end the reply on screen; its stream then ends by itself.
pub(super) fn stop_reply() {
    tell_reply("stop");
}

/// Have the reply on screen leave its thinking and answer from what it has.
pub(super) fn answer_now() {
    tell_reply("now");
}

fn tell_reply(what: &str) {
    let path = REPLY.try_lock().ok().and_then(|r| r.clone());
    let open = OPEN.try_lock().ok().and_then(|o| o.clone());
    if let (Some(path), Some((agent, base, cookie))) = (path, open) {
        let _ = agent
            .post(&format!("{base}{path}/{what}"))
            .timeout(Duration::from_secs(5))
            .set("Cookie", &cookie)
            .set("Origin", &base)
            .call();
    }
}

/// A signed-in link to the local server, for the length of one command.
pub(super) struct Link {
    base: String,
    cookie: String,
    sid_hash: String,
    agent: ureq::Agent,
}

impl Link {
    /// `what` names the command in /sessions and the activity log.
    pub(super) fn open(ctx: &Ctx, what: &str) -> Result<Link> {
        Self::connect(ctx, what, Duration::from_secs(300), true)
    }

    /// For the start screen: a look that gives up after `wait`, and leaves no line in the
    /// activity log each time the console opens.
    pub(super) fn glance(ctx: &Ctx, what: &str, wait: Duration) -> Result<Link> {
        Self::connect(ctx, what, wait, false)
    }

    fn connect(ctx: &Ctx, what: &str, wait: Duration, log: bool) -> Result<Link> {
        if ctx.server.is_none() {
            bail!("this needs the server, and no server is running. Start it with /start.");
        }
        if ctx.owner()?.is_none() {
            bail!("there is no owner account yet. Run /setup first.");
        }
        let addr = crate::lifecycle::listen_addr(ctx);
        let base = format!("http://{addr}");
        let raw = new_sid();
        let sid_hash = memora_gateway::hash_api_key(&raw);
        let (h, name) = (sid_hash.clone(), what.to_string());
        store::write(ctx, move |tx| {
            let s = memora_state::settings::get(tx)?;
            let new = session::NewSession {
                sid_hash: h,
                source: "console".into(),
                ip: Some("127.0.0.1".into()),
                user_agent: Some(format!("Memora console ({name})")),
            };
            session::create(
                tx,
                &new,
                s.session_ttl,
                s.session_max_age,
                memora_state::now(),
            )?;
            if log {
                store::log(tx, "console_opened", &name)?;
            }
            Ok(())
        })?;
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(wait.min(Duration::from_secs(5)))
            .timeout_read(wait)
            .build();
        let link = Link {
            base,
            cookie: format!("memora_sess={raw}"),
            sid_hash,
            agent,
        };
        if let Ok(mut open) = OPEN.lock() {
            *open = Some((link.agent.clone(), link.base.clone(), link.cookie.clone()));
        }
        // Fail early, with a clear message, when the server cannot be reached.
        if let Err(e) = link.get("/api/auth/me") {
            link.close(ctx);
            return Err(e.context(format!("could not reach the server at {}", link.base)));
        }
        Ok(link)
    }

    pub(super) fn close(&self, ctx: &Ctx) {
        let h = self.sid_hash.clone();
        let _ = store::write(ctx, move |tx| {
            session::revoke(tx, &h)?;
            Ok(())
        });
        // Last: with nothing open, a closed terminal ends the console at once, and the session
        // would outlive it.
        if let Ok(mut open) = OPEN.lock() {
            *open = None;
        }
    }

    pub(super) fn req(&self, method: &str, path: &str) -> ureq::Request {
        self.agent
            .request(method, &format!("{}{path}", self.base))
            .set("Cookie", &self.cookie)
            .set("Origin", &self.base)
            .set("X-Memora-Client", "console")
            .set("Accept", "application/json")
    }

    pub(super) fn get_text(&self, path: &str) -> Result<String> {
        match self.req("GET", path).call() {
            Ok(r) => Ok(r.into_string()?),
            Err(e) => Err(http_error(e)),
        }
    }

    pub(super) fn get(&self, path: &str) -> Result<Value> {
        read_json(self.req("GET", path).call())
    }

    /// GET, keeping what a refusal says besides its message (`{"history": false}`).
    pub(super) fn try_get(&self, path: &str) -> Result<Value> {
        match self.req("GET", path).call() {
            Err(ureq::Error::Status(_, r)) => read_json(Ok(r)),
            r => read_json(r),
        }
    }

    pub(super) fn post(&self, path: &str, body: Value) -> Result<Value> {
        read_json(
            self.req("POST", path)
                .set("Content-Type", "application/json")
                .send_string(&body.to_string()),
        )
    }

    /// PUT or DELETE (privacy rules, the order of pins).
    pub(super) fn send(&self, method: &str, path: &str, body: Value) -> Result<Value> {
        read_json(
            self.req(method, path)
                .set("Content-Type", "application/json")
                .send_string(&body.to_string()),
        )
    }

    /// Run one of Memora's tools as the owner, as the browser does where no route of its own
    /// exists. The answer is the tool's JSON, or its text.
    pub(super) fn tool(&self, name: &str, args: Value) -> Result<Value> {
        let r = self.post(
            "/mcp",
            json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": { "name": name, "arguments": args },
            }),
        )?;
        if let Some(e) = r["error"]["message"].as_str() {
            bail!("{e}");
        }
        let text = r["result"]["content"][0]["text"].as_str().unwrap_or("");
        if r["result"]["isError"] == true {
            bail!("{text}");
        }
        Ok(serde_json::from_str(text).unwrap_or_else(|_| json!(text)))
    }

    /// POST, keeping what a refusal says besides its message (`{"needs": …}`).
    pub(super) fn ask(&self, path: &str, body: Value) -> Result<(u16, Value)> {
        let sent = self
            .req("POST", path)
            .set("Content-Type", "application/json")
            .send_string(&body.to_string());
        match sent {
            Ok(r) => Ok((r.status(), read_json(Ok(r))?)),
            Err(ureq::Error::Status(code, r)) => Ok((code, read_json(Ok(r))?)),
            Err(e) => Err(http_error(e)),
        }
    }

    /// POST raw bytes (an image) and read the JSON reply.
    pub(super) fn upload(&self, path: &str, bytes: &[u8]) -> Result<Value> {
        read_json(
            self.req("POST", path)
                .set("Content-Type", "application/octet-stream")
                .send_bytes(bytes),
        )
    }

    /// POST and read the reply as server-sent events, one JSON value per event.
    pub(super) fn stream(&self, path: &str, body: Value, mut on: impl FnMut(&Value)) -> Result<()> {
        // No body: watch a running reply (`/live`, GET); else start one (POST).
        let resp = if body.is_null() {
            self.req("GET", path)
                .set("Accept", "text/event-stream")
                .call()
        } else {
            self.req("POST", path)
                .set("Accept", "text/event-stream")
                .set("Content-Type", "application/json")
                .send_string(&body.to_string())
        };
        let resp = match resp {
            Ok(r) => r,
            Err(e) => return Err(http_error(e)),
        };
        let reader = BufReader::new(resp.into_reader());
        for line in reader.lines() {
            let line = line?;
            if let Some(data) = line.strip_prefix("data:") {
                if let Ok(v) = serde_json::from_str::<Value>(data.trim_start()) {
                    on(&v);
                }
            }
        }
        Ok(())
    }
}

fn new_sid() -> String {
    let hex = |k: String| k.rsplit('_').next().unwrap_or("").to_string();
    format!(
        "{}{}",
        hex(memora_gateway::generate_key()),
        hex(memora_gateway::generate_key())
    )
}

fn http_error(e: ureq::Error) -> anyhow::Error {
    match e {
        ureq::Error::Status(code, r) => {
            let msg = r
                .into_string()
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .and_then(|v| match v["needs_vault"] == true {
                    true => Some("no notes folder is set yet. Choose one with /vault.".into()),
                    false => v["error"].as_str().map(str::to_string),
                })
                .unwrap_or_else(|| format!("HTTP {code}"));
            anyhow!(msg)
        }
        other => anyhow!("{other}"),
    }
}

fn read_json(r: std::result::Result<ureq::Response, ureq::Error>) -> Result<Value> {
    let resp = r.map_err(http_error)?;
    let text = resp.into_string()?;
    Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
}
