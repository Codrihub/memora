//! Webhooks: Memora tells an address the owner chose that something happened, so a phone rings
//! or another program starts. Browser session only; no agent can add, change or read one.
//!
//! Each webhook is a key of its own: which events it is told, whose doings, in which folders, and
//! what a message may say. How many is always said; a title, a folder, a link, who did it, the
//! text or a reason only where the owner allowed that field. A note with any privacy rule is
//! never named to anyone. The address is checked again right before each try
//! ([`crate::outbound`]), a redirect is not followed, and what the other side answers is not
//! kept.
//!
//! There is one format, JSON, signed as <https://www.standardwebhooks.com> describes
//! (`webhook-id`, `webhook-timestamp`, `webhook-signature`):
//!
//! ```json
//! {"type": "note.created", "timestamp": "2026-12-27T01:02:03Z",
//!  "title": "Memora", "message": "New note: …", "text": "…", "content": "…",
//!  "data": {"count": 1, "from": "…", "until": "…",
//!           "events": [{"type": "note.created", "category": "notes", "count": 1, "more": 0,
//!                       "items": [{"title": "…", "folder": "…", "link": "…", "by": "…"}]}]}}
//! ```
//!
//! `type` is `summary` when a message covers several kinds. `message` is the same in words, for
//! ntfy; `text` and `content` repeat it for Slack, Telegram and Discord, which read only those.
//!
//! * `GET /api/webhooks` -> `{webhooks, categories, fields, base, …}`
//! * `POST /api/webhooks` `{id?, name, about, url, events, sources, folders, fields, every,
//!   token?, headers?, expires_at?, confirm?}` -> `{webhook, secret?}`, the secret when it is
//!   new; `409` with `needs: "local"` for an address in the owner's network without the typed yes
//! * `POST /api/webhooks/preview` `{events, fields, every}` -> `{message}`, made up
//! * `POST /api/webhooks/{id}/test` -> sends one now: `{ok, delivery}`
//! * `POST /api/webhooks/{id}/secret` `{current}` -> `{secret, url}`
//! * `POST /api/webhooks/{id}` `{action: activate|pause|rotate|drop_old|revoke|delete,
//!   keep_hours?}`

use axum::{
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json, Response},
    routing::{get, post},
    Extension, Router,
};
use hmac::{Hmac, Mac};
use memora_mcp::links;
use memora_state::automation::{Agents, Automation, Delivery, Sources, Webhook, WEBHOOKS_MAX};
use serde_json::{json, Value};
use sha2::Sha256;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use crate::api::{act, bad, body_str};
use crate::backups::confirm_owner;
use crate::happened::{self, Boards, By, Item};
use crate::outbound::{self, Local, Refused, LOCAL_PHRASE};
use crate::review::{failed, owner_acts, owner_only};
use crate::{cache, certificates, secrets, webhook_apps, ApiKeyCaller, AppState};

const TEST: &str = "test";

/// What a message may say besides what happened and how often.
const FIELDS: [&str; 6] = ["title", "folder", "link", "by", "text", "reason"];

/// What happens within this time is one thing, also for a webhook that is told at once: a note
/// is made and written, a sync drops a hundred files.
const SETTLE: i64 = 2;
/// How often the vault folder is looked at for changes from outside.
const LOOK_EVERY: Duration = Duration::from_secs(15);
/// Longest time gathered into one message, in minutes.
const EVERY_MAX: i64 = 24 * 60;
/// Longest a replaced secret may sign along.
const KEEP_HOURS_MAX: i64 = 7 * 24;
/// Things named in one message, and in its words.
const NAMED_MAX: usize = 100;
const LINES_MAX: usize = 10;
/// Longest of each in a message.
const TITLE_MAX: usize = 200;
const TEXT_MAX: usize = 1000;
/// Discord takes 2000 characters, Telegram 4096.
const MESSAGE_MAX: usize = 1900;
const TIMEOUT: Duration = Duration::from_secs(10);
/// Waits before the second and third try.
const RETRIES: [u64; 2] = [10, 60];
/// Failures in a row that pause a webhook.
const FAILURES_MAX: i64 = 5;
const BODY_LIMIT: usize = 80 * 1024;
const NAME_MAX: usize = 60;
const ABOUT_MAX: usize = 200;
const TOKEN_MAX: usize = 512;
const FOLDERS_MAX: usize = 50;
const HEADERS_MAX: usize = 10;
const HEADER_NAME_MAX: usize = 64;
const HEADER_VALUE_MAX: usize = 1024;
/// Headers that are the request's own: changed, they would break it, lead it elsewhere or fake
/// its signature.
const HEADERS_TAKEN: [&str; 18] = [
    "host",
    "content-length",
    "content-type",
    "content-encoding",
    "transfer-encoding",
    "connection",
    "keep-alive",
    "upgrade",
    "te",
    "trailer",
    "expect",
    "proxy-authorization",
    "proxy-connection",
    "webhook-id",
    "webhook-timestamp",
    "webhook-signature",
    "user-agent",
    "cookie",
];
const IDS_MAX: usize = 200;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/webhooks", get(h_list).post(h_save))
        .route("/api/webhooks/preview", post(h_preview))
        .route("/api/webhooks/{id}", post(h_act))
        .route("/api/webhooks/{id}/test", post(h_test))
        .route("/api/webhooks/{id}/secret", post(h_secret))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
}

// ---------------- from what happened to who is told ----------------

/// Listen for what happens and send it on.
pub fn spawn(st: &AppState) {
    let Some(rx) = happened::listen() else {
        return;
    };
    happened::tell(Item::new("server.started").page("/overview"));
    let st = st.clone();
    let rt = tokio::runtime::Handle::current();
    std::thread::spawn(move || {
        let mut told = happened::Told::load(&st);
        let mut boards: Option<Boards> = None;
        let mut looked: Option<Instant> = None;
        // Something may be left from before a restart.
        let mut waiting = true;
        loop {
            let mut news = match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(n) => vec![n],
                Err(RecvTimeoutError::Timeout) => Vec::new(),
                Err(RecvTimeoutError::Disconnected) => return,
            };
            news.extend(rx.try_iter());
            let look = looked.is_none_or(|t| t.elapsed() >= LOOK_EVERY);
            if news.is_empty() && !look && !waiting {
                continue;
            }
            let hooks = active(&st);
            let wants = |category: &str| {
                let mut all = hooks.iter().flat_map(|w| &w.events);
                all.any(|e| happened::event(e).is_some_and(|e| e.category == category))
            };
            // Boards are only kept in mind while somebody asks about cards.
            if wants("boards") {
                boards.get_or_insert_with(|| {
                    let mut b = Boards::default();
                    b.learn(&st);
                    b
                });
            } else if let Some(mut b) = boards.take() {
                b.forget();
            }
            let mut items: Vec<Item> = news
                .into_iter()
                .filter_map(|n| happened::understood(&st, n))
                .collect();
            let vault = ["notes", "boards"].iter().any(|c| wants(c));
            let outside = vault && hooks.iter().any(|w| w.sources.outside);
            // A webhook that was just turned on starts from this moment, not from the next look.
            if look || (outside && !told.knows_outside()) {
                looked = Some(Instant::now());
                items.extend(told.outside(&st, outside));
                if wants("server") {
                    items.extend(told.server(&st));
                }
            }
            if let Some(b) = &mut boards {
                let more: Vec<Item> = items.iter().flat_map(|i| b.after(&st, i)).collect();
                items.extend(more);
            }
            waiting |= keep(&st, &hooks, &items);
            if waiting {
                waiting = send_due(&st, &rt);
            }
        }
    });
}

/// The state shown and acted on: an active webhook past its date is `expired`.
fn state_of(w: &Webhook, now: i64) -> &str {
    match w.expires_at {
        Some(t) if t <= now && w.status != "revoked" => "expired",
        _ => &w.status,
    }
}

fn active(st: &AppState) -> Vec<Webhook> {
    match st.mcp.automation().and_then(|a| a.webhooks()) {
        Ok(h) => {
            let now = memora_state::now();
            h.into_iter()
                .filter(|w| state_of(w, now) == "active")
                .collect()
        }
        Err(e) => {
            tracing::warn!("webhooks could not be read: {e}");
            Vec::new()
        }
    }
}

/// Whether the owner lets this webhook know that `i` happened.
fn wants(w: &Webhook, i: &Item) -> bool {
    let Some(e) = happened::event(&i.event) else {
        return false;
    };
    if !w.events.iter().any(|x| x == e.id) {
        return false;
    }
    let vault = happened::in_vault(e.category);
    let who = match &i.by {
        By::You { .. } => !vault || w.sources.you,
        By::Outside => !vault || w.sources.outside,
        // About one agent: a webhook narrowed to some hears of those only. One that is told of
        // no agent's changes still hears that an agent asks or was added.
        By::Agent { id, .. } => w.sources.agent(id) || !vault && w.sources.agents == Agents::None,
        By::Memora => true,
    };
    let inside = |p: &String| {
        w.folders
            .iter()
            .any(|f| p == f || p.starts_with(&format!("{f}/")))
    };
    let place = w.folders.is_empty()
        || i.path.is_none()
        || [&i.path, &i.from].into_iter().flatten().any(inside);
    who && place
}

/// Put `items` by for the webhooks that want them. Whether there were any.
fn keep(st: &AppState, hooks: &[Webhook], items: &[Item]) -> bool {
    let now = memora_state::now();
    let mut any = false;
    for w in hooks {
        let mine: Vec<String> = items
            .iter()
            .filter(|i| wants(w, i))
            .filter_map(|i| serde_json::to_string(i).ok())
            .collect();
        if mine.is_empty() {
            continue;
        }
        any = true;
        let done = st
            .mcp
            .automation()
            .and_then(|a| a.await_webhook(&w.id, &mine, now));
        if let Err(e) = done {
            tracing::warn!("a webhook misses something: {e}");
        }
    }
    any
}

/// Send what is due. Whether something still waits for its time.
fn send_due(st: &AppState, rt: &tokio::runtime::Handle) -> bool {
    let read = || -> memora_state::Result<bool> {
        let a = st.mcp.automation()?;
        let now = memora_state::now();
        let mut left = false;
        for (id, since) in a.awaited()? {
            let w = a.webhook(&id)?.filter(|w| state_of(w, now) == "active");
            let Some(w) = w else {
                // Switched off meanwhile: it is not told later what happened while it was off.
                a.take_awaited(&id)?;
                continue;
            };
            if now < since + (w.every * 60).max(SETTLE) {
                left = true;
                continue;
            }
            let items: Vec<Item> = a
                .take_awaited(&id)?
                .iter()
                .filter_map(|t| serde_json::from_str(t).ok())
                .collect();
            for m in Message::split(items, w.every > 0) {
                rt.spawn(deliver(st.clone(), id.clone(), m));
            }
        }
        Ok(left)
    };
    read().unwrap_or_else(|e| {
        tracing::warn!("webhooks could not be sent: {e}");
        true
    })
}

// ---------------- what is said ----------------

/// What one message is about; empty for a test.
#[derive(Debug, Clone, Default, PartialEq)]
struct Message {
    items: Vec<Item>,
}

impl Message {
    /// One thing each time: a note made and then edited is a new note, one that was edited five
    /// times is one edited note, and an agent that was just added did not change as well.
    fn tidy(items: Vec<Item>) -> Vec<Item> {
        let mut out: Vec<Item> = Vec::new();
        for i in items {
            let same = |o: &Item| match (&i.path, &o.path) {
                (Some(a), Some(b)) => a == b && i.name == o.name,
                (None, None) => i.by != By::Memora && i.by == o.by && i.name == o.name,
                _ => false,
            };
            let covered = out.iter().any(|o| {
                same(o)
                    && match i.event.as_str() {
                        "note.edited" => matches!(o.event.as_str(), "note.created" | "note.edited"),
                        "card.edited" => matches!(o.event.as_str(), "card.added" | "card.edited"),
                        "agent.changed" => {
                            matches!(o.event.as_str(), "agent.added" | "agent.changed")
                        }
                        _ => false,
                    }
            });
            if !covered {
                out.push(i);
            }
        }
        out
    }

    /// The messages for what gathered: all in one as a summary, or one for each kind.
    fn split(items: Vec<Item>, summary: bool) -> Vec<Self> {
        let items = Self::tidy(items);
        if items.is_empty() {
            return Vec::new();
        }
        if summary {
            return vec![Self { items }];
        }
        happened::EVENTS
            .iter()
            .map(|e| Self {
                items: items.iter().filter(|i| i.event == e.id).cloned().collect(),
            })
            .filter(|m| !m.items.is_empty())
            .collect()
    }

    /// `note.created`, or `summary` for several kinds.
    fn kind(&self) -> String {
        match self.items.split_first() {
            None => TEST.into(),
            Some((a, rest)) if rest.iter().all(|i| i.event == a.event) => a.event.clone(),
            _ => "summary".into(),
        }
    }

    /// Things that never happened, one for each of the first few `events`.
    fn example(events: &[String]) -> Self {
        let items = happened::EVENTS
            .iter()
            .filter(|e| events.iter().any(|x| x == e.id))
            .take(3)
            .map(|e| {
                let mut i = Item::new(e.id).by(By::Agent {
                    id: "k_example".into(),
                    name: "Claude".into(),
                });
                match e.category {
                    "notes" | "approvals" => {
                        i.path = Some(
                            match e.id {
                                "note.edited" => "Work/Meeting notes.md",
                                "note.moved" => "Travel/Trip ideas.md",
                                _ => "Inbox/Shopping list.md",
                            }
                            .into(),
                        );
                    }
                    "folders" => i.path = Some("Travel/Japan".into()),
                    "images" => i.path = Some("Travel/kyoto.jpg".into()),
                    "boards" => {
                        i.path = Some("Home/Chores.md".into());
                        i.name = Some("Water the plants".into());
                    }
                    "mnemo" => i.name = Some("Weekly tidy-up".into()),
                    "agents" => i.name = Some("Claude".into()),
                    _ => {
                        i.by = By::Memora;
                        i.name = Some("Example".into());
                    }
                }
                if e.id.ends_with("failed") || e.id == "approval.waiting" {
                    i.reason = Some("Why it happened, in a few words".into());
                }
                i
            })
            .collect();
        Self { items }
    }

    fn told(&self, st: &AppState, w: &Webhook) -> Told {
        // The rules as they are now: a note made private since is not named either. Unreadable
        // rules hide everything.
        let rules = st.db.read(memora_state::privacy::list).ok();
        let hidden = |p: &str| rules.as_ref().is_none_or(|r| r.iter().any(|r| r.covers(p)));
        Told::of(&self.items, &w.fields, |i| {
            let path = i.path.as_deref()?;
            Some(Known {
                hidden: hidden(path) || i.from.as_deref().is_some_and(hidden),
                ..known(st, i, path)
            })
        })
    }
}

/// What is known of a place in the vault when a message goes out.
#[derive(Debug, Clone, Default)]
struct Known {
    title: String,
    text: String,
    link: Option<String>,
    /// A privacy rule covers it: it is counted and never named.
    hidden: bool,
}

fn known(st: &AppState, i: &Item, path: &str) -> Known {
    let last = path.rsplit('/').next().unwrap_or(path);
    let base = links::configured_base();
    if !path.to_ascii_lowercase().ends_with(".md") {
        let folder = i.event.starts_with("folder.");
        let place = if folder {
            path
        } else {
            path.rsplit_once('/').map_or("", |x| x.0)
        };
        return Known {
            title: last.into(),
            link: base
                .filter(|_| !i.event.ends_with(".deleted"))
                .map(|b| links::folder_url(Some(b), place)),
            ..Default::default()
        };
    }
    let text = {
        let store = crate::store_as(st, None);
        store.resolve(path).ok().and_then(|f| store.read_raw(&f))
    };
    let stem = last.strip_suffix(".md").unwrap_or(last);
    Known {
        title: memora_core::vault::display_title(text.as_deref().unwrap_or(""), stem),
        link: base
            .filter(|_| text.is_some())
            .map(|b| links::note_url(Some(b), path)),
        text: text.as_deref().map(body_of).unwrap_or_default(),
        hidden: false,
    }
}

/// A note's own words: without its frontmatter and its heading.
fn body_of(text: &str) -> String {
    let rest = text
        .strip_prefix("---\n")
        .and_then(|t| t.split_once("\n---"))
        .map_or(text, |x| x.1);
    let rest = rest.trim_start();
    let rest = if rest.starts_with("# ") {
        rest.split_once('\n').map_or("", |x| x.1)
    } else {
        rest
    };
    clip(rest.trim(), TEXT_MAX)
}

/// One line without anything a terminal or a header could trip over.
fn plain(s: &str) -> String {
    let s: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.into();
    }
    let mut out: String = s.chars().take(max - 1).collect();
    out.push('…');
    out
}

/// Agents write titles, and chat apps read some of them as commands: `@everyone` or
/// `<!channel>` in a note's name must not ring a whole team.
fn harmless(s: &str) -> String {
    s.replace('@', "@\u{200b}").replace("<!", "<\u{200b}!")
}

/// `2026-12-27T01:02:03Z`.
fn iso(at: i64) -> String {
    let s = memora_state::backup::utc_stamp(at);
    let p = |a: usize, b: usize| s.get(a..b).unwrap_or("");
    format!(
        "{}-{}-{}T{}:{}:{}Z",
        p(0, 4),
        p(4, 6),
        p(6, 8),
        p(9, 11),
        p(11, 13),
        p(13, 15)
    )
}

/// What one webhook is told: only here is it decided, field by field.
#[derive(Debug, Clone, PartialEq)]
struct Told {
    kind: String,
    from: i64,
    until: i64,
    count: usize,
    /// (event, how many, those that may be named)
    events: Vec<(&'static happened::Event, usize, Vec<Value>)>,
}

impl Told {
    fn of(items: &[Item], fields: &[String], look: impl Fn(&Item) -> Option<Known>) -> Self {
        let may = |f: &str| fields.iter().any(|x| x == f);
        let base = links::configured_base();
        let mut named = 0;
        let events = happened::EVENTS
            .iter()
            .filter_map(|e| {
                let mine: Vec<&Item> = items.iter().filter(|i| i.event == e.id).collect();
                let mut list = Vec::new();
                for i in &mine {
                    if named >= NAMED_MAX || fields.is_empty() {
                        break;
                    }
                    let k = look(i);
                    if k.as_ref().is_some_and(|k| k.hidden) {
                        continue;
                    }
                    let k = k.unwrap_or_default();
                    let mut v = json!({});
                    let mut put = |f: &str, key: &str, value: Option<String>| {
                        if let Some(x) = value.filter(|x| may(f) && !x.is_empty()) {
                            v[key] = json!(x);
                        }
                    };
                    let title = i.name.clone().unwrap_or(k.title.clone());
                    put("title", "title", Some(clip(&plain(&title), TITLE_MAX)));
                    if e.category == "boards" {
                        put("title", "board", Some(clip(&plain(&k.title), TITLE_MAX)));
                    }
                    let place = |p: &String| {
                        let dir = if e.category == "folders" {
                            p.as_str()
                        } else {
                            p.rsplit_once('/').map_or("", |x| x.0)
                        };
                        if dir.is_empty() { "/" } else { dir }.to_string()
                    };
                    put("folder", "folder", i.path.as_ref().map(place));
                    put("folder", "from", i.from.as_ref().map(place));
                    let page = || Some(format!("{}{}", base?, i.page.as_ref()?));
                    put("link", "link", k.link.clone().or_else(page));
                    put("by", "by", i.by.name().map(|n| clip(&plain(n), TITLE_MAX)));
                    put("text", "text", Some(k.text));
                    put(
                        "reason",
                        "reason",
                        i.reason.as_ref().map(|r| clip(&plain(r), TEXT_MAX)),
                    );
                    if v.as_object().is_some_and(|o| !o.is_empty()) {
                        v["at"] = json!(iso(i.at));
                        list.push(v);
                        named += 1;
                    }
                }
                (!mine.is_empty()).then_some((e, mine.len(), list))
            })
            .collect();
        let at = |f: fn(i64, i64) -> i64| items.iter().map(|i| i.at).reduce(f);
        let now = memora_state::now();
        Self {
            kind: Message {
                items: items.to_vec(),
            }
            .kind(),
            from: at(i64::min).unwrap_or(now),
            until: at(i64::max).unwrap_or(now),
            count: items.len(),
            events,
        }
    }

    /// `2 new notes, 1 note changed`.
    fn line(&self) -> String {
        if self.events.is_empty() {
            return "This is a test. The webhook works.".into();
        }
        let words: Vec<String> = self
            .events
            .iter()
            .map(|(e, n, _)| format!("{n} {}", if *n == 1 { e.one } else { e.many }))
            .collect();
        words.join(", ")
    }

    /// The same for people: a line, and what may be said of the first few.
    fn message(&self) -> String {
        let mut out = String::new();
        let get = |v: &Value, k: &str| v[k].as_str().map(harmless);
        let around = |v: &Value| {
            let parts = [get(v, "board"), get(v, "folder"), get(v, "by")];
            parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
        };
        if let ([(e, 1, list)], 1) = (self.events.as_slice(), self.count) {
            let mut c = e.one.chars();
            let first: String = c.next().into_iter().flat_map(char::to_uppercase).collect();
            out.push_str(&first);
            out.push_str(c.as_str());
            if let Some(v) = list.first() {
                if let Some(t) = get(v, "title") {
                    out.push_str(&format!(": {t}"));
                }
                let more = [
                    Some(around(v)),
                    get(v, "reason"),
                    get(v, "text").map(|t| clip(&t, 300)),
                    // Not `harmless`: a link has to stay one.
                    v["link"].as_str().map(str::to_string),
                ];
                for m in more.into_iter().flatten().filter(|m| !m.is_empty()) {
                    out.push_str(&format!("\n{m}"));
                }
            }
            return clip(&out, MESSAGE_MAX);
        }
        out.push_str(&self.line());
        let mut left = 0;
        for (n, v) in self.events.iter().flat_map(|(_, _, l)| l).enumerate() {
            let title = get(v, "title");
            let about = around(v);
            let line = match (&title, about.is_empty()) {
                (Some(t), true) => format!("\n- {t}"),
                (Some(t), false) => format!("\n- {t} ({about})"),
                (None, false) => format!("\n- {about}"),
                (None, true) => continue,
            };
            let link = v["link"]
                .as_str()
                .map_or(String::new(), |l| format!("\n  {l}"));
            if n >= LINES_MAX || out.chars().count() + line.len() + link.len() > MESSAGE_MAX - 40 {
                left += 1;
                continue;
            }
            out.push_str(&line);
            out.push_str(&link);
        }
        if left > 0 {
            out.push_str(&format!("\n+ {left}"));
        }
        out
    }

    /// Where a tap on the notification leads: the one thing it is about.
    fn link(&self) -> Option<String> {
        match self.events.as_slice() {
            [(_, 1, list)] => list.first()?["link"].as_str().map(str::to_string),
            _ => None,
        }
    }

    fn body(&self, now: i64) -> Value {
        let events: Vec<Value> = self
            .events
            .iter()
            .map(|(e, n, list)| {
                json!({
                    "type": e.id, "category": e.category, "count": n,
                    "items": list, "more": n - list.len(),
                })
            })
            .collect();
        let message = self.message();
        json!({
            "type": self.kind,
            "timestamp": iso(now),
            "title": "Memora",
            "message": message,
            "text": message,
            "content": message,
            // Discord: no name in it calls anybody.
            "allowed_mentions": {"parse": []},
            "data": {
                "count": self.count.max(1),
                "from": iso(self.from),
                "until": iso(self.until),
                "events": events,
            },
        })
    }
}

// ---------------- sending ----------------

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let at = |i: usize| u32::from(*c.get(i).unwrap_or(&0));
        let n = at(0) << 16 | at(1) << 8 | at(2);
        for i in 0..4 {
            if i <= c.len() {
                out.push(B64[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn from_base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut n, mut bits) = (0u32, 0);
    for b in s.trim_end_matches('=').bytes() {
        let v = B64.iter().position(|x| *x == b)?;
        n = n << 6 | u32::try_from(v).ok()?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits) as u8);
        }
    }
    Some(out)
}

const SECRET_PREFIX: &str = "whsec_";

fn fresh_secret() -> String {
    format!("{SECRET_PREFIX}{}", base64(&secrets::random_bytes()))
}

/// `v1,<base64 HMAC-SHA256 of "<id>.<time>.<body>">`, keyed with what the secret encodes: the
/// receiver can tell that the message is from this Memora, whole, and not an old one sent again.
fn signature(secret: &str, id: &str, now: i64, body: &str) -> Option<String> {
    let key = from_base64(secret.strip_prefix(SECRET_PREFIX)?)?;
    let mut mac = Hmac::<Sha256>::new_from_slice(&key).ok()?;
    mac.update(format!("{id}.{now}.{body}").as_bytes());
    Some(format!("v1,{}", base64(&mac.finalize().into_bytes())))
}

/// The owner's own headers; `None` when they cannot be opened.
fn own_headers(st: &AppState, w: &Webhook) -> Option<Vec<(String, String)>> {
    if w.headers.is_empty() {
        return Some(Vec::new());
    }
    serde_json::from_str(&secrets::open(st.db.state_dir(), &w.headers)?).ok()
}

/// Headers as the owner asks for them, `[{name, value}]`; one without a value keeps the one
/// it has.
fn read_headers(
    asked: &Value,
    before: &[(String, String)],
) -> Result<Vec<(String, String)>, String> {
    let list = asked.as_array().ok_or("headers: [{name, value}]")?;
    if list.len() > HEADERS_MAX {
        return Err(format!("at most {HEADERS_MAX} headers"));
    }
    let mut out: Vec<(String, String)> = Vec::new();
    for h in list {
        let name = h["name"].as_str().unwrap_or("").trim();
        // What HTTP allows in a name (RFC 9110, token).
        let fits = |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c);
        if name.is_empty() || name.len() > HEADER_NAME_MAX || !name.chars().all(fits) {
            return Err(
                "a header's name takes letters, digits and dashes, such as X-Api-Key".into(),
            );
        }
        if HEADERS_TAKEN.contains(&name.to_ascii_lowercase().as_str()) {
            return Err(format!("{name} is set by Memora; choose another name"));
        }
        if out.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
            return Err(format!("{name} is there twice"));
        }
        let known = || before.iter().find(|(n, _)| n.eq_ignore_ascii_case(name));
        let value = match h["value"].as_str().map(str::trim).filter(|v| !v.is_empty()) {
            Some(v) => v.to_string(),
            None => known().ok_or(format!("{name} needs a value"))?.1.clone(),
        };
        // No line break gets into a header, nor anything a receiver may read differently.
        if value.len() > HEADER_VALUE_MAX || !value.chars().all(|c| matches!(c, ' '..='~')) {
            return Err(format!(
                "the value of {name} takes plain letters, digits and signs, {HEADER_VALUE_MAX} at most"
            ));
        }
        out.push((name.to_string(), value));
    }
    Ok(out)
}

/// One try: the status the server answered, or why there was none.
fn send(st: &AppState, w: &Webhook, id: &str, m: &Message) -> Result<i64, (Option<i64>, String)> {
    let no = |s: String| (None, s);
    let open = |sealed: &str| {
        secrets::open(st.db.state_dir(), sealed).ok_or_else(|| {
            no("its address or key cannot be opened; enter the address again".into())
        })
    };
    // The new secret first; the one before it signs along until its time is up.
    let mut secrets = vec![open(&w.secret)?];
    let now = memora_state::now();
    if !w.old_secret.is_empty() && w.old_until.is_some_and(|t| t > now) {
        secrets.push(open(&w.old_secret)?);
    }
    let token = if w.token.is_empty() {
        None
    } else {
        Some(open(&w.token)?)
    };
    let told = m.told(st, w);
    let link = told.link();
    let (address, body) =
        webhook_apps::dress(&w.app, &open(&w.url)?, told.body(now), link.as_deref());
    let to = outbound::target(&address, Local::Near(&w.local)).map_err(|e| match e {
        // It was fine when saved, so the name leads somewhere else now.
        Refused::Local => no(
            "its name now leads to another place in your own network; edit the webhook to confirm it"
                .into(),
        ),
        Refused::No(s) => no(s),
    })?;
    let addrs = to.addrs.clone();
    let mut agent = ureq::AgentBuilder::new()
        // Only the addresses checked just now; a redirect could lead anywhere else.
        .resolver(move |_: &str| Ok(addrs.clone()))
        .redirects(0)
        .timeout(TIMEOUT)
        .user_agent(concat!("Memora/", env!("CARGO_PKG_VERSION")));
    let extra = certificates::for_address(st, to.url.as_str());
    if !extra.pem.is_empty() {
        agent = agent.tls_config(outbound::trusting(&extra.pem).map_err(no)?);
    }
    let body = body.to_string();
    let signed: Vec<String> = secrets
        .iter()
        .filter_map(|s| signature(s, id, now, &body))
        .collect();
    if signed.is_empty() {
        return Err(no("its key cannot sign; make a new one".into()));
    }
    let mut req = agent
        .build()
        .post(to.url.as_str())
        .set("Content-Type", "application/json")
        .set("webhook-id", id)
        .set("webhook-timestamp", &now.to_string())
        .set("webhook-signature", &signed.join(" "))
        // ntfy makes the notification out of the JSON with these; others pass them by.
        .set("Template", "yes")
        .set("Title", "{{.title}}")
        .set("Message", "{{.message}}");
    if let Some(link) = link {
        req = req.set("Click", &link);
    }
    if let Some(t) = token {
        req = req.set("Authorization", &format!("Bearer {t}"));
    }
    for (name, value) in own_headers(st, w)
        .ok_or_else(|| no("its own headers cannot be opened; enter them again".into()))?
    {
        req = req.set(&name, &value);
    }
    match req.send_string(&body) {
        Ok(r) if (200..300).contains(&r.status()) => Ok(i64::from(r.status())),
        Ok(r) => Err((
            Some(i64::from(r.status())),
            "the server sends requests on to another address; use that one".into(),
        )),
        Err(ureq::Error::Status(code, _)) => Err((
            Some(i64::from(code)),
            match code {
                _ if webhook_apps::refused(&w.app, code).is_some() => {
                    webhook_apps::refused(&w.app, code)
                        .unwrap_or_default()
                        .into()
                }
                401 | 403 => "the server refused: check the token and the headers".into(),
                404 => "the server knows no such address".into(),
                _ => format!("the server answered {code}"),
            },
        )),
        // The kind only: the full text repeats the address, which for ntfy is the password.
        Err(ureq::Error::Transport(t)) => Err(no(match outbound::untrusted(&t.to_string()) {
            Some(why) => format!("no connection: {why}"),
            None => format!("no connection: {}", t.kind()),
        })),
    }
}

/// Send with a few tries. The webhook is read again before each, so a pause, an edit or a
/// revoke counts at once.
async fn deliver(st: AppState, id: String, m: Message) {
    let delivery = memora_gateway::random_token("d");
    let began = memora_state::now();
    let mut last = None;
    for n in 0..=RETRIES.len() {
        if n > 0 {
            tokio::time::sleep(Duration::from_secs(RETRIES[n - 1])).await;
        }
        let (st2, id2, m2, d2) = (st.clone(), id.clone(), m.clone(), delivery.clone());
        let tried = crate::blocking(move || {
            let w = st2.mcp.automation().ok()?.webhook(&id2).ok()??;
            if state_of(&w, memora_state::now()) != "active" {
                return None;
            }
            let t0 = Instant::now();
            let res = send(&st2, &w, &d2, &m2);
            Some((res, t0.elapsed().as_millis() as i64))
        })
        .await;
        let Some((res, ms)) = tried else { break };
        let ok = res.is_ok();
        // An address that says no will say no again.
        let hopeless = matches!(&res, Err((Some(400..=407 | 410..=428), _)));
        last = Some(report(&m, began, res, ms, n as i64 + 1));
        if ok || hopeless {
            break;
        }
    }
    if let Some(d) = last {
        crate::blocking(move || record(&st, &id, &d)).await;
    }
}

fn report(
    m: &Message,
    at: i64,
    res: Result<i64, (Option<i64>, String)>,
    ms: i64,
    tries: i64,
) -> Delivery {
    let (ok, code, error) = match res {
        Ok(c) => (true, Some(c), String::new()),
        Err((c, e)) => (false, c, e),
    };
    Delivery {
        at,
        event: m.kind(),
        count: m.items.len().max(1) as i64,
        ok,
        code,
        error,
        ms,
        tries,
    }
}

fn record(st: &AppState, id: &str, d: &Delivery) {
    let note = format!(
        "{FAILURES_MAX} messages in a row did not arrive: {}",
        d.error
    );
    let done = st
        .mcp
        .automation()
        .and_then(|a| a.delivered(id, d, FAILURES_MAX, &note));
    if let Err(e) = done {
        tracing::warn!("a webhook delivery was not recorded: {e}");
    }
    memora_core::events::hub().publish(json!({"type": "webhooks"}));
}

// ---------------- the owner's page ----------------

fn row(st: &AppState, a: &Automation, w: &Webhook) -> memora_state::Result<Value> {
    let now = memora_state::now();
    let mut v = serde_json::to_value(w).unwrap_or(Value::Null);
    let sent = a.deliveries(&w.id)?;
    v["state"] = json!(state_of(w, now));
    v["tested"] = json!(tested(w, &sent));
    v["has_token"] = json!(!w.token.is_empty());
    v["old_until"] = json!(w.old_until.filter(|t| *t > now && !w.old_secret.is_empty()));
    v["deliveries"] = json!(sent);
    // Their names; the values are never shown.
    let names: Vec<String> = own_headers(st, w)
        .unwrap_or_default()
        .into_iter()
        .map(|h| h.0)
        .collect();
    v["headers"] = json!(names);
    Ok(v)
}

/// A trial message arrived since the webhook was last changed.
fn tested(w: &Webhook, sent: &[Delivery]) -> bool {
    sent.iter()
        .any(|d| d.ok && d.event == TEST && d.at >= w.updated_at)
}

async fn h_list(State(st): State<AppState>, key: Option<Extension<ApiKeyCaller>>) -> Response {
    if let Err(r) = owner_only(&key) {
        return r;
    }
    let got = crate::blocking(move || {
        let a = st.mcp.automation()?;
        a.webhooks()?
            .iter()
            .map(|w| row(&st, a, w))
            .collect::<memora_state::Result<Vec<_>>>()
    })
    .await;
    match got {
        Ok(list) => {
            Json(json!({
                "webhooks": list, "categories": happened::catalogue(), "fields": FIELDS,
                "max": WEBHOOKS_MAX, "every_max": EVERY_MAX, "keep_max": KEEP_HOURS_MAX,
                "local_phrase": LOCAL_PHRASE,
                // Where the links in a message lead.
                "base": links::configured_base(),
            }))
            .into_response()
        }
        Err(e) => failed(e),
    }
}

/// Why a webhook was not saved.
enum Unsaved {
    /// The address is in the owner's own network and they have not said yes.
    Local,
    No(String),
}

impl From<&str> for Unsaved {
    fn from(s: &str) -> Self {
        Unsaved::No(s.into())
    }
}

impl From<String> for Unsaved {
    fn from(s: String) -> Self {
        Unsaved::No(s)
    }
}

impl From<memora_state::Error> for Unsaved {
    fn from(e: memora_state::Error) -> Self {
        Unsaved::No(e.to_string())
    }
}

/// Where a stored webhook goes, for its certificate to be looked at.
pub(crate) fn address(st: &AppState, id: &str) -> Result<String, String> {
    let found = st.mcp.automation().and_then(|a| a.webhook(id));
    let w = found.map_err(|e| e.to_string())?.ok_or("no such webhook")?;
    secrets::open(st.db.state_dir(), &w.url)
        .ok_or_else(|| "its address cannot be opened; enter it again".into())
}

fn list_of(b: &Value, key: &str) -> Result<Option<Vec<String>>, String> {
    let Some(v) = b.get(key).filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let mut out: Vec<String> =
        serde_json::from_value(v.clone()).map_err(|_| format!("{key} is a list of names"))?;
    out.retain(|s| !s.is_empty());
    out.sort();
    out.dedup();
    Ok(Some(out))
}

/// Seal `raw` for the database. Without a seal nothing is stored.
fn sealed(st: &AppState, raw: &str) -> Result<String, String> {
    secrets::seal(st.db.state_dir(), raw).ok_or_else(|| "could not seal the secret".into())
}

fn save(st: &AppState, b: &Value) -> Result<Value, Unsaved> {
    let a = st.mcp.automation()?;
    let now = memora_state::now();
    let before = match body_str(b, "id") {
        Some(id) => Some(a.webhook(&id)?.ok_or("no such webhook")?),
        None if a.webhooks()?.len() >= WEBHOOKS_MAX => {
            return Err(format!("at most {WEBHOOKS_MAX} webhooks").into())
        }
        None => None,
    };
    if before.as_ref().is_some_and(|w| w.status == "revoked") {
        return Err("a revoked webhook stays off; make a new one".into());
    }
    let mut new_secret = None;
    let mut w = match &before {
        Some(w) => w.clone(),
        None => {
            let secret = fresh_secret();
            let w = Webhook {
                id: memora_gateway::random_token("wh"),
                name: String::new(),
                about: String::new(),
                app: String::new(),
                host: String::new(),
                url: String::new(),
                events: Vec::new(),
                folders: Vec::new(),
                sources: Sources::default(),
                fields: Vec::new(),
                every: 0,
                secret: sealed(st, &secret)?,
                secret_at: now,
                old_secret: String::new(),
                old_until: None,
                token: String::new(),
                headers: String::new(),
                local: Vec::new(),
                status: "test".into(),
                note: String::new(),
                failures: 0,
                expires_at: None,
                created_at: now,
                updated_at: now,
            };
            new_secret = Some(secret);
            w
        }
    };
    if let Some(name) = b.get("name").and_then(Value::as_str) {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        w.name = name.chars().take(NAME_MAX).collect();
    }
    if w.name.is_empty() {
        return Err("give it a name".into());
    }
    if let Some(about) = b.get("about").and_then(Value::as_str) {
        w.about = clip(&plain(about), ABOUT_MAX);
    }
    if let Some(app) = b.get("app").and_then(Value::as_str) {
        if app.len() > 24
            || !app
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        {
            return Err("app: a short name in small letters".into());
        }
        w.app = app.into();
    }
    if let Some(events) = list_of(b, "events")? {
        if let Some(e) = events.iter().find(|e| happened::event(e).is_none()) {
            return Err(format!("unknown event: {e}").into());
        }
        w.events = events;
    }
    if let Some(fields) = list_of(b, "fields")? {
        if let Some(f) = fields.iter().find(|f| !FIELDS.contains(&f.as_str())) {
            return Err(format!("unknown field: {f}").into());
        }
        w.fields = fields;
    }
    if let Some(s) = b.get("sources").filter(|s| !s.is_null()) {
        w.sources = serde_json::from_value(s.clone())
            .map_err(|_| "sources: {you, outside, agents, ids}".to_string())?;
        w.sources.ids.sort();
        w.sources.ids.dedup();
        w.sources.ids.truncate(IDS_MAX);
        if matches!(w.sources.agents, Agents::None | Agents::All) {
            w.sources.ids.clear();
        }
    }
    if let Some(n) = b.get("every").filter(|n| !n.is_null()) {
        w.every = n
            .as_i64()
            .filter(|n| (0..=EVERY_MAX).contains(n))
            .ok_or(format!("every: 0 to {EVERY_MAX} minutes"))?;
    }
    if w.events.is_empty() {
        return Err("choose at least one event".into());
    }
    let from_vault = w
        .events
        .iter()
        .filter_map(|e| happened::event(e))
        .any(|e| happened::in_vault(e.category));
    if from_vault && w.sources.nobody() {
        return Err("choose whose changes it is told".into());
    }
    if w.sources.agents == Agents::Only && w.sources.ids.is_empty() {
        return Err("choose at least one agent".into());
    }
    if let Some(folders) = list_of(b, "folders")? {
        w.folders = folders
            .iter()
            .map(|f| f.trim().trim_matches('/').to_string())
            .filter(|f| !f.is_empty())
            .collect();
        if w.folders.len() > FOLDERS_MAX {
            return Err(format!("at most {FOLDERS_MAX} folders").into());
        }
    }
    if let Some(v) = b.get("expires_at") {
        w.expires_at = match v.as_i64() {
            Some(t) if t > now => Some(t),
            None if v.is_null() => None,
            _ => return Err("the end date must be in the future".into()),
        };
    }
    // The address, and what holds for that address only.
    let was = secrets::open(st.db.state_dir(), &w.url).unwrap_or_default();
    let url = body_str(b, "url").unwrap_or_else(|| was.clone());
    let moved = url != was;
    let yes = if b["confirm"] == LOCAL_PHRASE {
        Local::Yes
    } else if moved {
        Local::Near(&[])
    } else {
        Local::Near(&w.local)
    };
    let to = outbound::target(&url, yes).map_err(|e| match e {
        Refused::Local => Unsaved::Local,
        Refused::No(s) => Unsaved::No(s),
    })?;
    if moved {
        // A yes, a token or a header given for one server never goes to another.
        let origin = |u: &str| url::Url::parse(u).ok().map(|u| u.origin());
        if origin(&was) != origin(&url) {
            w.token = String::new();
            w.headers = String::new();
        }
        w.status = "test".into();
        w.note = String::new();
        w.failures = 0;
    }
    if moved {
        // As it was understood, so where messages go is what was checked. Sealed: the address
        // of a chat bot is its password.
        w.host = to.url.host_str().unwrap_or("").to_string();
        w.url = sealed(st, to.url.as_str())?;
    }
    w.local = to.local;
    if let Some(t) = b.get("token").and_then(Value::as_str).map(str::trim) {
        if t.len() > TOKEN_MAX || !t.chars().all(|c| c.is_ascii_graphic()) {
            return Err("the token looks wrong (spaces, or too long)".into());
        }
        w.token = if t.is_empty() {
            String::new()
        } else {
            sealed(st, t)?
        };
    }
    if let Some(asked) = b.get("headers").filter(|h| !h.is_null()) {
        let list = read_headers(asked, &own_headers(st, &w).unwrap_or_default())?;
        if !w.token.is_empty()
            && list
                .iter()
                .any(|h| h.0.eq_ignore_ascii_case("authorization"))
        {
            return Err(
                "Authorization is what the access token goes in; use one of the two".into(),
            );
        }
        w.headers = if list.is_empty() {
            String::new()
        } else {
            sealed(st, &serde_json::to_string(&list).unwrap_or_default())?
        };
    }
    w.updated_at = now;
    a.save_webhook(&w)?;
    Ok(json!({"webhook": row(st, a, &w)?, "secret": new_secret}))
}

fn owner_name(st: &AppState, headers: &HeaderMap) -> Option<String> {
    cache::session_of(st, headers).map(|s| s.user)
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
        Ok(v) => {
            // The name only: the address may be as good as a password.
            let name = v["webhook"]["name"].as_str().unwrap_or("");
            act(
                &st,
                &headers,
                "webhook_saved",
                owner_name(&st, &headers).as_deref(),
                name,
            );
            Json(v).into_response()
        }
        Err(Unsaved::Local) => (
            StatusCode::CONFLICT,
            Json(json!({
                "error": Refused::Local.text(), "needs": "local", "phrase": LOCAL_PHRASE,
            })),
        )
            .into_response(),
        Err(Unsaved::No(e)) => bad(&e),
    }
}

async fn h_test(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(r) = owner_acts(&key, &headers) {
        return r;
    }
    let sent = crate::blocking(move || {
        let a = st.mcp.automation()?;
        let Some(w) = a.webhook(&id)?.filter(|w| w.status != "revoked") else {
            return Ok(None);
        };
        let m = Message::default();
        let (at, t0) = (memora_state::now(), Instant::now());
        let res = send(&st, &w, &memora_gateway::random_token("d"), &m);
        let d = report(&m, at, res, t0.elapsed().as_millis() as i64, 1);
        // A trial never pauses a webhook that works.
        a.delivered(&id, &d, i64::MAX, "")?;
        Ok::<_, memora_state::Error>(Some(
            json!({"ok": d.ok, "delivery": d, "webhook": row(&st, a, &w)?}),
        ))
    })
    .await;
    match sent {
        Ok(Some(v)) => Json(v).into_response(),
        Ok(None) => bad("no such webhook"),
        Err(e) => failed(e),
    }
}

/// Switch, renew or end a webhook. The answer has `webhook` (gone after a delete) and, for a
/// new secret, `secret`.
fn change(st: &AppState, id: &str, b: &Value) -> Result<(String, Value), Unsaved> {
    let action = b["action"].as_str().unwrap_or("");
    let a = st.mcp.automation()?;
    let mut w = a.webhook(id)?.ok_or("no such webhook")?;
    if action == "delete" {
        a.delete_webhook(id)?;
        return Ok((w.name, json!({"ok": true})));
    }
    if w.status == "revoked" {
        return Err("a revoked webhook stays off; make a new one".into());
    }
    let mut secret = None;
    match action {
        "activate" => {
            if state_of(&w, memora_state::now()) == "expired" {
                return Err("its end date has passed; set a new one first".into());
            }
            if w.status == "test" && !tested(&w, &a.deliveries(id)?) {
                return Err("send a test that arrives first".into());
            }
            w.status = "active".into();
            w.note = String::new();
            w.failures = 0;
        }
        "pause" if w.status == "active" => w.status = "paused".into(),
        "pause" => return Err("it is not running".into()),
        // A new secret. The old one signs along for `keep_hours`, so the receiver can change
        // over without missing a message; 0 ends it at once, for one that leaked.
        "rotate" => {
            let hours = b["keep_hours"].as_i64().unwrap_or(0);
            if !(0..=KEEP_HOURS_MAX).contains(&hours) {
                return Err(format!("keep_hours: 0 to {KEEP_HOURS_MAX}").into());
            }
            let new = fresh_secret();
            let now = memora_state::now();
            (w.old_secret, w.old_until) = match hours {
                0 => (String::new(), None),
                n => (w.secret, Some(now + n * 3600)),
            };
            w.secret = sealed(st, &new)?;
            w.secret_at = now;
            secret = Some(new);
        }
        "drop_old" => {
            w.old_secret = String::new();
            w.old_until = None;
        }
        "revoke" => {
            w.status = "revoked".into();
            w.secret = String::new();
            w.old_secret = String::new();
            w.old_until = None;
            w.token = String::new();
            w.headers = String::new();
            w.url = String::new();
        }
        _ => return Err("unknown action".into()),
    }
    a.save_webhook(&w)?;
    if w.status != "active" {
        // What it was still to be told goes with its being off.
        a.take_awaited(id)?;
    }
    let v = json!({"ok": true, "webhook": row(st, a, &w)?, "secret": secret});
    Ok((w.name, v))
}

async fn h_act(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<Value>,
) -> Response {
    if let Err(r) = owner_acts(&key, &headers) {
        return r;
    }
    let action = b["action"].as_str().unwrap_or("").to_string();
    let st2 = st.clone();
    match crate::blocking(move || change(&st2, &id, &b)).await {
        Ok((name, v)) => {
            let detail = format!("{action}: {name}");
            act(
                &st,
                &headers,
                "webhook_changed",
                owner_name(&st, &headers).as_deref(),
                &detail,
            );
            Json(v).into_response()
        }
        Err(Unsaved::No(e)) => bad(&e),
        Err(Unsaved::Local) => bad(&Refused::Local.text()),
    }
}

/// The secret and the address again, for the signed-in owner and their password.
async fn h_secret(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<Value>,
) -> Response {
    if let Err(r) = owner_acts(&key, &headers) {
        return r;
    }
    let user = match confirm_owner(&st, &headers, &b, "webhook_secret_fail", &id).await {
        Ok(u) => u,
        Err(r) => return r,
    };
    let st2 = st.clone();
    let found = crate::blocking(move || {
        let w = st2.mcp.automation().ok()?.webhook(&id).ok()??;
        let raw = secrets::open(st2.db.state_dir(), &w.secret)?;
        let url = secrets::open(st2.db.state_dir(), &w.url)?;
        Some((w.name, raw, url))
    })
    .await;
    match found {
        Some((name, secret, url)) => {
            act(&st, &headers, "webhook_secret_shown", Some(&user), &name);
            Json(json!({"secret": secret, "url": url})).into_response()
        }
        None => bad("this webhook has no secret to show"),
    }
}

/// The very message a webhook with these settings would send, about made-up things.
async fn h_preview(key: Option<Extension<ApiKeyCaller>>, Json(b): Json<Value>) -> Response {
    if let Err(r) = owner_only(&key) {
        return r;
    }
    let read = |k| list_of(&b, k).ok().flatten().unwrap_or_default();
    let every = b["every"].as_i64().unwrap_or(0);
    let mut m = Message::example(&read("events"));
    if every == 0 {
        m.items.truncate(1);
    }
    let told = Told::of(&m.items, &read("fields"), |i| {
        let path = i.path.clone().unwrap_or_default();
        let title = path
            .rsplit('/')
            .next()
            .unwrap_or("")
            .trim_end_matches(".md");
        (!path.is_empty()).then(|| Known {
            title: title.to_string(),
            text: "Milk, bread and a birthday card for Ann.".into(),
            link: links::configured_base().map(|b| links::note_url(Some(b), &path)),
            hidden: false,
        })
    });
    // The words, and the JSON as that app gets it. An address is not needed for either.
    let all = told.body(memora_state::now());
    let app = b["app"].as_str().unwrap_or("");
    let (title, text) = (all["title"].clone(), all["message"].clone());
    let (_, body) = webhook_apps::dress(app, "https://example.com/", all, told.link().as_deref());
    Json(json!({"title": title, "text": text, "message": body})).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hook(events: &[&str], fields: &[&str]) -> Webhook {
        let all = |l: &[&str]| l.iter().map(|s| s.to_string()).collect();
        Webhook {
            id: "wh_1".into(),
            name: "Phone".into(),
            about: String::new(),
            app: String::new(),
            host: "push.example.com".into(),
            url: String::new(),
            events: all(events),
            folders: Vec::new(),
            sources: Sources {
                agents: Agents::All,
                ..Default::default()
            },
            fields: all(fields),
            every: 0,
            secret: String::new(),
            secret_at: 1,
            old_secret: String::new(),
            old_until: None,
            token: String::new(),
            headers: String::new(),
            local: Vec::new(),
            status: "active".into(),
            note: String::new(),
            failures: 0,
            expires_at: None,
            created_at: 1,
            updated_at: 1,
        }
    }

    fn agent(id: &str) -> By {
        By::Agent {
            id: id.into(),
            name: format!("Agent {id}"),
        }
    }

    fn item(event: &str, path: &str, by: By) -> Item {
        let mut i = Item::new(event).by(by);
        i.path = Some(path.to_string()).filter(|p| !p.is_empty());
        i.at = 1_700_000_000;
        i
    }

    fn told(w: &Webhook, items: Vec<Item>) -> Told {
        let mine: Vec<Item> = items.into_iter().filter(|i| wants(w, i)).collect();
        Told::of(&Message::tidy(mine), &w.fields, |i| {
            let p = i.path.clone()?;
            Some(Known {
                title: format!("T {p}"),
                text: "secret words".into(),
                link: Some(format!("https://memora.example.com/node/{p}")),
                hidden: p.starts_with("Private/"),
            })
        })
    }

    #[test]
    fn a_message_counts_and_says_nothing_else_unless_it_may() {
        let items = || {
            vec![
                item("note.created", "A/plan.md", agent("1")),
                item("note.edited", "A/plan.md", agent("1")),
                item("note.created", "Private/pay.md", agent("1")),
                item("note.edited", "c.md", agent("1")),
                item("note.edited", "c.md", agent("1")),
                item("note.deleted", "d.md", agent("1")),
            ]
        };
        let events = ["note.created", "note.edited"];
        let body = told(&hook(&events, &[]), items()).body(5).to_string();
        assert!(body.contains("2 new notes, 1 note changed"), "{body}");
        for word in ["plan", "pay", ".md", "secret", "Agent", "https"] {
            assert!(!body.contains(word), "{word} in {body}");
        }
        // Each field adds itself alone, and a private note is only ever counted.
        for (field, word) in [
            ("title", "T A/plan.md"),
            ("folder", "\"folder\":\"A\""),
            ("link", "https://"),
            ("by", "Agent 1"),
            ("text", "secret words"),
        ] {
            let body = told(&hook(&events, &[field]), items()).body(5).to_string();
            assert!(body.contains(word), "{field}: {body}");
            assert!(!body.contains("Private") && !body.contains("pay"), "{body}");
            assert!(body.contains("\"count\":2") && body.contains("\"more\":1"));
            let others = ["T A/plan.md", "https://", "Agent 1", "secret words"];
            for other in others.iter().filter(|o| **o != word) {
                assert!(!body.contains(other), "{other} with only {field}: {body}");
            }
        }
    }

    #[test]
    fn it_is_told_only_of_whom_and_where_it_was_set_up_for() {
        let by_you = || By::You { name: "ann".into() };
        let all = ["note.created", "agent.added", "server.started"];
        let count = |w: &Webhook, i: Item| wants(w, &i);
        let mut w = hook(&all, &[]);
        assert!(count(&w, item("note.created", "a.md", agent("1"))));
        assert!(!count(&w, item("note.created", "a.md", by_you())));
        assert!(!count(&w, item("note.created", "a.md", By::Outside)));
        assert!(!count(&w, item("note.moved", "a.md", agent("1"))));
        w.sources = Sources {
            agents: Agents::Except,
            ids: vec!["1".into()],
            you: true,
            outside: true,
        };
        assert!(!count(&w, item("note.created", "a.md", agent("1"))));
        assert!(count(&w, item("note.created", "a.md", agent("2"))));
        assert!(count(&w, item("note.created", "a.md", By::Outside)));
        assert!(!count(&w, item("agent.added", "", agent("1"))));
        assert!(count(&w, item("server.started", "", By::Memora)));
        w.sources = Sources {
            agents: Agents::Only,
            ids: vec!["1".into()],
            ..Default::default()
        };
        assert!(count(&w, item("note.created", "a.md", agent("1"))));
        assert!(!count(&w, item("note.created", "a.md", agent("2"))));
        w.folders = vec!["Work".into()];
        assert!(!count(
            &w,
            item("note.created", "Workshop/a.md", agent("1"))
        ));
        assert!(count(&w, item("note.created", "Work/x/a.md", agent("1"))));
        // Out of the folder is news for the folder, too.
        w.events.push("note.moved".into());
        let mut i = item("note.moved", "Home/a.md", agent("1"));
        assert!(!count(&w, i.clone()));
        i.from = Some("Work/a.md".into());
        assert!(count(&w, i));
    }

    #[test]
    fn at_once_is_a_message_for_each_kind_and_a_summary_is_one() {
        let items = || {
            vec![
                item("note.created", "a.md", agent("1")),
                item("note.deleted", "b.md", agent("1")),
                item("note.created", "c.md", agent("1")),
            ]
        };
        let kinds: Vec<String> = Message::split(items(), false)
            .iter()
            .map(Message::kind)
            .collect();
        assert_eq!(kinds, ["note.created", "note.deleted"]);
        let one = Message::split(items(), true);
        assert_eq!((one.len(), one[0].kind().as_str()), (1, "summary"));
        assert!(Message::split(Vec::new(), true).is_empty());
    }

    #[test]
    fn a_title_cannot_ring_a_whole_team() {
        let w = hook(&["note.created"], &["title"]);
        let mut i = item("note.created", "a.md", agent("1"));
        i.name = Some("@everyone <!channel>\nlook".into());
        let v = told(&w, vec![i]).body(5);
        for k in ["message", "text", "content"] {
            let t = v[k].as_str().unwrap();
            assert!(!t.contains("@everyone") && !t.contains("<!channel>"), "{t}");
        }
        assert_eq!(v["allowed_mentions"]["parse"], json!([]));
        assert_eq!(v["timestamp"], "1970-01-01T00:00:05Z");
    }

    #[test]
    fn a_long_list_fits_the_apps_that_take_little() {
        let w = hook(&["note.created"], &["title", "link", "text"]);
        let items = (0..500)
            .map(|n| {
                item(
                    "note.created",
                    &format!("{n}{}.md", "x".repeat(150)),
                    agent("1"),
                )
            })
            .collect();
        let v = told(&w, items).body(5);
        assert!(v["content"].as_str().unwrap().chars().count() <= MESSAGE_MAX);
        let e = &v["data"]["events"][0];
        assert_eq!(
            (e["count"].clone(), e["more"].clone()),
            (json!(500), json!(400))
        );
    }

    #[test]
    fn the_signature_is_the_one_of_standard_webhooks() {
        // The example of the specification's own libraries.
        let s = signature(
            "whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw",
            "msg_p5jXN8AQM9LWM0D4loKWxJek",
            1_614_265_330,
            "{\"test\": 2432232314}",
        );
        assert_eq!(
            s.as_deref(),
            Some("v1,g0hM9SsE+OTPJTGt/tmIKtSyZlE3uFJELVlNIOLJ1OE=")
        );
        assert!(signature("no prefix", "a", 1, "b").is_none());
        let secret = fresh_secret();
        assert_ne!(secret, fresh_secret());
        assert_eq!(from_base64(&secret[6..]).unwrap().len(), 32);
    }

    #[test]
    fn own_headers_cannot_break_or_fake_a_request() {
        let had = [("Kiku".to_string(), "old".to_string())];
        let read = |v: Value| read_headers(&v, &had);
        assert_eq!(
            read(json!([{"name": "kiku"}, {"name": "X-Api-Key", "value": " s3cret "}])).unwrap(),
            [
                ("kiku".to_string(), "old".to_string()),
                ("X-Api-Key".to_string(), "s3cret".to_string())
            ]
        );
        for bad in [
            json!([{"name": "New"}]),
            json!([{"name": "", "value": "x"}]),
            json!([{"name": "A b", "value": "x"}]),
            json!([{"name": "A:b", "value": "x"}]),
            json!([{"name": "Host", "value": "evil.example.com"}]),
            json!([{"name": "Webhook-Signature", "value": "v1,x"}]),
            json!([{"name": "content-length", "value": "0"}]),
            json!([{"name": "A", "value": "x\r\nHost: evil"}]),
            json!([{"name": "A", "value": "é"}]),
            json!([{"name": "A", "value": "1"}, {"name": "a", "value": "2"}]),
            json!((0..11)
                .map(|n| json!({"name": format!("A{n}"), "value": "x"}))
                .collect::<Vec<_>>()),
        ] {
            assert!(read(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_end_date_ends_it() {
        let mut w = hook(&["note.created"], &[]);
        w.expires_at = Some(10);
        assert_eq!(state_of(&w, 9), "active");
        assert_eq!(state_of(&w, 10), "expired");
        w.status = "revoked".into();
        assert_eq!(state_of(&w, 11), "revoked");
    }
}
