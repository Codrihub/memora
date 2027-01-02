//! Everything webhooks can be told: the catalogue of events by category, and the ears that hear
//! them. Notes, folders and images come from the vault (also what changes there without Memora),
//! cards from comparing a board with how it was, the rest from the activity log or from whoever
//! calls [`tell`].

use memora_core::did;
use memora_mcp::{outside, signal};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{mpsc, OnceLock};

use crate::AppState;

#[derive(Debug, PartialEq)]
pub(crate) struct Event {
    /// `<kind>.<what>`, as in the messages.
    pub id: &'static str,
    pub category: &'static str,
    pub one: &'static str,
    pub many: &'static str,
}

const fn e(
    category: &'static str,
    id: &'static str,
    one: &'static str,
    many: &'static str,
) -> Event {
    Event {
        id,
        category,
        one,
        many,
    }
}

/// In the order the owner reads them.
pub(crate) const EVENTS: &[Event] = &[
    e("notes", "note.created", "new note", "new notes"),
    e("notes", "note.edited", "note changed", "notes changed"),
    e("notes", "note.moved", "note moved", "notes moved"),
    e("notes", "note.deleted", "note deleted", "notes deleted"),
    e("folders", "folder.created", "new folder", "new folders"),
    e("folders", "folder.moved", "folder moved", "folders moved"),
    e(
        "folders",
        "folder.deleted",
        "folder deleted",
        "folders deleted",
    ),
    e("boards", "card.added", "new card", "new cards"),
    e("boards", "card.moved", "card moved", "cards moved"),
    e("boards", "card.done", "card done", "cards done"),
    e("boards", "card.edited", "card changed", "cards changed"),
    e("boards", "card.removed", "card removed", "cards removed"),
    e("images", "image.added", "new image", "new images"),
    e("images", "image.deleted", "image deleted", "images deleted"),
    e(
        "approvals",
        "approval.waiting",
        "change waits for you",
        "changes wait for you",
    ),
    e(
        "approvals",
        "approval.approved",
        "change approved",
        "changes approved",
    ),
    e(
        "approvals",
        "approval.rejected",
        "change rejected",
        "changes rejected",
    ),
    e(
        "mnemo",
        "mnemo.replied",
        "reply from Mnemo",
        "replies from Mnemo",
    ),
    e(
        "mnemo",
        "mnemo.asked",
        "question from Mnemo",
        "questions from Mnemo",
    ),
    e(
        "mnemo",
        "mnemo.failed",
        "reply from Mnemo failed",
        "replies from Mnemo failed",
    ),
    e(
        "mnemo",
        "schedule.done",
        "scheduled run finished",
        "scheduled runs finished",
    ),
    e(
        "mnemo",
        "schedule.failed",
        "scheduled run failed",
        "scheduled runs failed",
    ),
    e("agents", "agent.added", "agent added", "agents added"),
    e(
        "agents",
        "agent.connected",
        "app connected",
        "apps connected",
    ),
    e("agents", "agent.changed", "agent changed", "agents changed"),
    e("agents", "agent.removed", "agent removed", "agents removed"),
    e(
        "agents",
        "agent.refused",
        "call with a wrong key",
        "calls with a wrong key",
    ),
    e(
        "agents",
        "tool.switched",
        "tool switched on or off",
        "tools switched on or off",
    ),
    e(
        "agents",
        "relay.asked",
        "relay request sent",
        "relay requests sent",
    ),
    e(
        "agents",
        "relay.answered",
        "relay request answered",
        "relay requests answered",
    ),
    e(
        "agents",
        "relay.failed",
        "relay request failed",
        "relay requests failed",
    ),
    e("access", "signin.ok", "sign-in", "sign-ins"),
    e(
        "access",
        "signin.failed",
        "failed sign-in",
        "failed sign-ins",
    ),
    e(
        "access",
        "signin.blocked",
        "sign-in blocked",
        "sign-ins blocked",
    ),
    e(
        "access",
        "account.changed",
        "account changed",
        "account changes",
    ),
    e(
        "access",
        "access.changed",
        "access rule changed",
        "access rules changed",
    ),
    e(
        "access",
        "privacy.changed",
        "privacy rule changed",
        "privacy rules changed",
    ),
    e(
        "access",
        "webhook.changed",
        "webhook changed",
        "webhooks changed",
    ),
    e("backups", "backup.done", "backup made", "backups made"),
    e(
        "backups",
        "backup.failed",
        "backup failed",
        "backups failed",
    ),
    e(
        "backups",
        "backup.downloaded",
        "backup downloaded",
        "backups downloaded",
    ),
    e(
        "backups",
        "backup.deleted",
        "backup deleted",
        "backups deleted",
    ),
    e(
        "backups",
        "backup.restored",
        "backup restored",
        "backups restored",
    ),
    e(
        "server",
        "server.started",
        "server started",
        "server starts",
    ),
    e(
        "server",
        "settings.changed",
        "server setting changed",
        "server settings changed",
    ),
    e(
        "server",
        "storage.low",
        "storage almost full",
        "storages almost full",
    ),
    e(
        "server",
        "update.available",
        "new version of Memora",
        "new versions of Memora",
    ),
];

pub(crate) fn event(id: &str) -> Option<&'static Event> {
    EVENTS.iter().find(|e| e.id == id)
}

/// Whose changes are asked about for these: anyone's, the owner's included.
pub(crate) fn in_vault(category: &str) -> bool {
    matches!(category, "notes" | "folders" | "boards" | "images")
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", tag = "kind")]
pub(crate) enum By {
    You {
        name: String,
    },
    Agent {
        id: String,
        name: String,
    },
    /// In the vault folder, without Memora.
    Outside,
    /// Nobody in particular: Memora itself, or something about the server.
    #[default]
    Memora,
}

impl By {
    pub fn name(&self) -> Option<&str> {
        match self {
            By::You { name } | By::Agent { name, .. } => {
                Some(name.as_str()).filter(|n| !n.is_empty())
            }
            By::Outside => Some("outside Memora"),
            By::Memora => None,
        }
    }
}

impl From<signal::By> for By {
    fn from(b: signal::By) -> Self {
        match b {
            signal::By::You(name) => By::You { name },
            signal::By::Agent { id, name } => By::Agent { id, name },
            signal::By::Outside => By::Outside,
        }
    }
}

/// One thing that happened. It is kept until its message goes out, so it holds what cannot be
/// looked up again, and what may be said of it is decided only then.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Item {
    pub event: String,
    pub at: i64,
    #[serde(default)]
    pub by: By,
    /// The note, folder or image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Where it was before a move.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// What to call it when it is no note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Its page in Memora, when it is no note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
}

impl Item {
    pub fn new(event: &str) -> Self {
        Self {
            event: event.into(),
            at: memora_state::now(),
            ..Default::default()
        }
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = Some(name.into()).filter(|n: &String| !n.is_empty());
        self
    }

    pub fn page(mut self, page: impl Into<String>) -> Self {
        self.page = Some(page.into());
        self
    }

    pub fn because(mut self, why: &str) -> Self {
        self.reason = Some(why.into()).filter(|w: &String| !w.is_empty());
        self
    }

    pub fn by(mut self, by: By) -> Self {
        self.by = by;
        self
    }

    fn at_path(mut self, path: &str) -> Self {
        self.path = Some(path.into());
        self
    }
}

/// What the ears hear: something said outright, or raw news that is looked up first.
#[derive(Debug)]
pub(crate) enum News {
    Item(Item),
    /// (event, actor, detail) of the activity log.
    Logged(String, String, String),
    Did(did::Did),
}

fn queue() -> &'static OnceLock<mpsc::Sender<News>> {
    static Q: OnceLock<mpsc::Sender<News>> = OnceLock::new();
    &Q
}

fn put(n: News) {
    if let Some(q) = queue().get() {
        let _ = q.send(n);
    }
}

/// Something happened. Costs nothing while nobody listens.
pub(crate) fn tell(item: Item) {
    put(News::Item(item));
}

/// Listen everywhere from now on. `None` when somebody does already.
pub(crate) fn listen() -> Option<mpsc::Receiver<News>> {
    let (tx, rx) = mpsc::channel();
    queue().set(tx).ok()?;
    signal::listen(Box::new(|s| match s {
        signal::Signal::Waiting { paths, by, why } => {
            let mut i = Item::new("approval.waiting")
                .by(by.into())
                .because(&why)
                .page("/agents/approvals");
            i.path = paths.into_iter().next();
            tell(i);
        }
        signal::Signal::Notes(n) => {
            let by = By::from(n.by);
            for (event, list) in [
                ("note.created", n.created),
                ("note.edited", n.updated),
                ("note.deleted", n.deleted),
            ] {
                for p in list {
                    tell(Item::new(event).by(by.clone()).at_path(&p));
                }
            }
            for (from, to) in n.moved {
                let mut i = Item::new("note.moved").by(by.clone()).at_path(&to);
                i.from = Some(from);
                tell(i);
            }
        }
        signal::Signal::Relay(r) => {
            tell(relay_item(r));
        }
    }));
    did::listen(Box::new(|d| put(News::Did(d))));
    memora_state::activity::listen(Box::new(|event, actor, detail| {
        // The log is written all the time; only what has an event of its own goes on.
        if logged(event).is_some() {
            put(News::Logged(
                event.into(),
                actor.unwrap_or("").into(),
                detail.into(),
            ));
        }
    }));
    Some(rx)
}

fn relay_item(r: signal::RelaySignal) -> Item {
    let (by, summary) = if r.event == "relay.asked" {
        (
            By::Agent {
                id: r.from_id,
                name: r.from_name.clone(),
            },
            format!(
                "{} -> {} ({}, depth {})",
                r.from_name, r.to_name, r.request_id, r.depth
            ) + if r.held { " (held for approval)" } else { "" },
        )
    } else {
        (
            By::Agent {
                id: r.to_id,
                name: r.to_name.clone(),
            },
            format!(
                "{} -> {} ({}, {})",
                r.to_name, r.from_name, r.request_id, r.status
            ),
        )
    };
    Item::new(r.event)
        .by(by)
        .named(&summary)
        .page("/agents/relay")
}

/// The event an entry of the activity log is, and the page it is about.
fn logged(entry: &str) -> Option<(&'static str, &'static str)> {
    Some(match entry {
        "change_approved" => ("approval.approved", "/agents/approvals"),
        "change_rejected" => ("approval.rejected", "/agents/approvals"),
        "key_created" => ("agent.added", "/agents"),
        "oauth_connected" => ("agent.connected", "/agents"),
        "key_updated" | "key_permissions" | "key_rolled" | "key_enabled" | "key_disabled"
        | "key_restored" => ("agent.changed", "/agents"),
        "key_deleted" | "key_purged" => ("agent.removed", "/agents"),
        "key_fail" => ("agent.refused", "/agents"),
        "tool_enabled" | "tool_disabled" => ("tool.switched", "/tools?app"),
        "login_ok" | "signin" => ("signin.ok", "/settings/account"),
        "login_fail" | "auth_fail" => ("signin.failed", "/settings/account"),
        "cooldown" | "code_burned" => ("signin.blocked", "/settings/account"),
        "password_changed" | "password_reset" | "username_changed" => {
            ("account.changed", "/settings/account")
        }
        "access_rules" => ("access.changed", "/access"),
        "privacy_set" | "privacy_clear" => ("privacy.changed", "/overview"),
        "webhook_saved" | "webhook_changed" => ("webhook.changed", "/webhooks"),
        "certificate_saved" | "certificate_deleted" => {
            ("settings.changed", "/settings/certificates")
        }
        "backup_created" => ("backup.done", "/settings/backups"),
        "backup_downloaded" => ("backup.downloaded", "/settings/backups"),
        "backup_deleted" => ("backup.deleted", "/settings/backups"),
        "state_restored" => ("backup.restored", "/settings/backups"),
        "config_changed" | "server_settings" | "vault_changed" | "log_limits" => {
            ("settings.changed", "/settings")
        }
        _ => return None,
    })
}

/// Turn what was heard into an item.
pub(crate) fn understood(st: &AppState, n: News) -> Option<Item> {
    match n {
        News::Item(i) => Some(i),
        News::Logged(entry, actor, detail) => {
            let (event, page) = logged(&entry)?;
            let mut i = Item::new(event).page(page);
            if entry.starts_with("key_") && entry != "key_fail" {
                // The id comes first; what a removed agent was called is still known.
                let id = detail.split([' ', ':']).next().unwrap_or("").to_string();
                let name = key_name(st, &id).unwrap_or_default();
                i = i.named(&name);
                if event != "agent.removed" {
                    i.page = Some(format!("/agents/{id}"));
                }
                // About this agent, whoever did it: that is what a webhook is narrowed to.
                i.by = By::Agent { id, name };
            } else {
                if matches!(event, "backup.done" | "backup.deleted" | "tool.switched")
                    || entry == "oauth_connected"
                {
                    i = i.named(detail.split(" (").next().unwrap_or(""));
                }
                if entry == "webhook_changed" || entry == "webhook_saved" {
                    i = i.named(detail.rsplit(": ").next().unwrap_or(""));
                }
                if entry != "key_fail" && !entry.contains("fail") && !actor.is_empty() {
                    i.by = By::You { name: actor };
                }
            }
            Some(i)
        }
        News::Did(d) => {
            let event = match d.what {
                did::What::FolderCreated => "folder.created",
                did::What::FolderMoved => "folder.moved",
                did::What::FolderDeleted => "folder.deleted",
                did::What::ImageAdded => "image.added",
                did::What::ImageDeleted => "image.deleted",
            };
            let mut i = Item::new(event).at_path(&d.path);
            i.from = d.from;
            // A call over REST names its key only, so a key that is called like the owner is
            // taken for the key: better one message too many.
            let agent = d.agent.or_else(|| key_called(st, &d.by));
            i.by = match agent {
                Some(id) => By::Agent { id, name: d.by },
                None => By::You { name: d.by },
            };
            Some(i)
        }
    }
}

/// Also of a key in the trash.
fn key_name(st: &AppState, id: &str) -> Option<String> {
    let mut keys = st.db.read(memora_state::keys::list).ok()?;
    keys.extend(st.db.read(memora_state::keys::list_trash).ok()?);
    keys.into_iter().find(|k| k.id == id).map(|k| k.name)
}

fn key_called(st: &AppState, name: &str) -> Option<String> {
    let keys = st.db.read(memora_state::keys::list).ok()?;
    keys.into_iter()
        .find(|k| k.name == name && !name.is_empty())
        .map(|k| k.id)
}

// ---------------- boards ----------------

/// A board as it was: each card's text with its lane, and whether it was done.
type Cards = Vec<(String, String, bool)>;

/// The boards as they were, to tell what became of their cards.
#[derive(Default)]
pub(crate) struct Boards(HashMap<String, Cards>);

fn cards(text: &str) -> Option<Cards> {
    if !memora_core::vault::kanban::is_board(text) {
        return None;
    }
    let v = memora_core::vault::kanban::Board::parse(text).to_json(None);
    let mut out = Vec::new();
    for l in v["lanes"].as_array()? {
        let lane = l["title"].as_str().unwrap_or("");
        for c in l["cards"].as_array().into_iter().flatten() {
            out.push((
                c["text"].as_str().unwrap_or("").to_string(),
                lane.to_string(),
                c["checked"] == true || l["complete"] == true,
            ));
        }
    }
    Some(out)
}

/// What happened between two states of a board: (event, card, from lane, to lane).
fn compare(old: &Cards, new: &Cards) -> Vec<(&'static str, String)> {
    let mut left: Vec<&(String, String, bool)> = old.iter().collect();
    let mut out = Vec::new();
    let mut fresh = Vec::new();
    // The same text in the same lane first, so that twins are not taken for moves.
    let mut rest = Vec::new();
    for c in new {
        match left.iter().position(|o| *o == c) {
            Some(i) => {
                left.remove(i);
            }
            None => rest.push(c),
        }
    }
    for c in rest {
        match left.iter().position(|o| o.0 == c.0) {
            Some(i) => {
                let o = left.remove(i);
                if c.2 && !o.2 {
                    out.push(("card.done", c.0.clone()));
                } else if o.1 != c.1 {
                    out.push(("card.moved", c.0.clone()));
                } else {
                    out.push(("card.edited", c.0.clone()));
                }
            }
            None => fresh.push(c),
        }
    }
    for c in fresh {
        // One text gone and one new in the same lane is a card that was reworded.
        match left.iter().position(|o| o.1 == c.1) {
            Some(i) => {
                left.remove(i);
                out.push(("card.edited", c.0.clone()));
            }
            None => out.push(("card.added", c.0.clone())),
        }
    }
    out.extend(left.into_iter().map(|o| ("card.removed", o.0.clone())));
    out
}

impl Boards {
    /// Learn how every board is now.
    pub fn learn(&mut self, st: &AppState) {
        let store = crate::store_as(st, None);
        self.0.clear();
        for b in store.kanban_list_impl(None).unwrap_or_default() {
            let Some(path) = b["path"].as_str() else {
                continue;
            };
            let text = store.resolve(path).ok().and_then(|f| store.read_raw(&f));
            if let Some(c) = text.as_deref().and_then(cards) {
                self.0.insert(path.to_string(), c);
            }
        }
    }

    pub fn forget(&mut self) {
        self.0.clear();
    }

    /// What a changed note means for its cards, when it is a board.
    pub fn after(&mut self, st: &AppState, i: &Item) -> Vec<Item> {
        let Some(path) = &i.path else {
            return Vec::new();
        };
        match i.event.as_str() {
            "note.moved" => {
                if let Some(c) = i.from.as_ref().and_then(|f| self.0.remove(f)) {
                    self.0.insert(path.clone(), c);
                }
                Vec::new()
            }
            "note.deleted" => {
                self.0.remove(path);
                Vec::new()
            }
            "note.created" | "note.edited" => {
                let text = {
                    let store = crate::store_as(st, None);
                    store.resolve(path).ok().and_then(|f| store.read_raw(&f))
                };
                let Some(now) = text.as_deref().and_then(cards) else {
                    self.0.remove(path);
                    return Vec::new();
                };
                let old = self.0.insert(path.clone(), now.clone());
                // A new board is a new note, not a card for each line on it.
                old.map_or_else(Vec::new, |old| {
                    compare(&old, &now)
                        .into_iter()
                        .map(|(event, card)| {
                            let mut c = Item::new(event).by(i.by.clone()).at_path(path);
                            c.name = Some(card);
                            c
                        })
                        .collect()
                })
            }
            _ => Vec::new(),
        }
    }
}

// ---------------- outside Memora ----------------

/// What was told already, kept in the database so a restart tells nothing twice and misses
/// nothing that came in between.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Told {
    /// Changes outside Memora, a new note with how it was then; `None` while no webhook wants
    /// them.
    #[serde(default)]
    outside: Option<BTreeMap<String, String>>,
    /// The version of Memora that is known to be out.
    #[serde(default)]
    update: String,
    /// What is almost full.
    #[serde(default)]
    storage: BTreeSet<String>,
    /// Seen once and not told yet: a file may still be arriving.
    #[serde(skip)]
    fresh: BTreeMap<String, String>,
}

/// What is news in `now`: (key, whether an earlier state of it was told), and what is seen for
/// the first time and may still be arriving.
fn settled(
    told: &BTreeMap<String, String>,
    fresh: &BTreeMap<String, String>,
    now: &BTreeMap<String, String>,
) -> (Vec<(String, bool)>, BTreeMap<String, String>) {
    let (sure, wait): (Vec<_>, Vec<_>) = now
        .iter()
        .filter(|(k, v)| told.get(*k) != Some(*v))
        .partition(|(k, v)| fresh.get(*k) == Some(*v));
    (
        sure.into_iter()
            .map(|(k, _)| (k.clone(), told.contains_key(k)))
            .collect(),
        wait.into_iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
    )
}

impl Told {
    pub fn load(st: &AppState) -> Self {
        let text = st.db.read(|c| Ok(memora_state::settings::hooks_told(c)));
        text.ok()
            .flatten()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn save(&self, st: &AppState) {
        let text = serde_json::to_string(self).unwrap_or_default();
        let done = st
            .db
            .write(|tx| memora_state::settings::set_hooks_told(tx, &text));
        if let Err(e) = done {
            tracing::warn!("what webhooks were told was not recorded: {e}");
        }
    }

    pub fn knows_outside(&self) -> bool {
        self.outside.is_some()
    }

    /// Look at the vault folder. The first look only learns what is there; after that a change
    /// is told once it is the same in two looks.
    pub fn outside(&mut self, st: &AppState, wanted: bool) -> Vec<Item> {
        if !wanted {
            self.fresh.clear();
            if self.outside.take().is_some() {
                self.save(st);
            }
            return Vec::new();
        }
        let Some(d) = outside::diff(&st.db, &st.store) else {
            return Vec::new();
        };
        let mut now: BTreeMap<String, String> = BTreeMap::new();
        for p in &d.added {
            let stamp = d.stamps.get(p).map(|(t, len)| format!("{t}:{len}"));
            now.insert(format!("+{p}"), stamp.unwrap_or_default());
        }
        now.extend(d.removed.iter().map(|p| (format!("-{p}"), String::new())));
        let moved = |(a, b): &(String, String)| (format!(">{a}\0{b}"), String::new());
        now.extend(d.moved.iter().map(moved));
        let Some(told) = &mut self.outside else {
            self.outside = Some(now);
            self.save(st);
            return Vec::new();
        };
        let (news, fresh) = settled(told, &self.fresh, &now);
        self.fresh = fresh;
        let before = told.len();
        told.retain(|k, _| now.contains_key(k));
        let changed = before != told.len() || !news.is_empty();
        for (k, _) in &news {
            told.insert(k.clone(), now[k].clone());
        }
        if changed {
            self.save(st);
        }
        news.iter()
            .map(|(k, again)| {
                let (kind, rest) = k.split_at(1);
                match (kind, rest.split_once('\0')) {
                    (">", Some((from, to))) => {
                        let mut i = Item::new("note.moved").at_path(to);
                        i.from = Some(from.into());
                        i
                    }
                    // Told as new already, and nobody marked it as seen yet: it changed.
                    ("+", _) if *again => Item::new("note.edited").at_path(rest),
                    ("+", _) => Item::new("note.created").at_path(rest),
                    _ => Item::new("note.deleted").at_path(rest),
                }
                .by(By::Outside)
            })
            .collect()
    }

    /// A new version of Memora, or a storage that is filling up, the first time it is seen.
    pub fn server(&mut self, st: &AppState) -> Vec<Item> {
        let mut out = Vec::new();
        let r = crate::release::status();
        let latest = r["latest"].as_str().unwrap_or("");
        if r["available"] == true && latest != self.update {
            self.update = latest.into();
            out.push(
                Item::new("update.available")
                    .named(latest)
                    .page("/settings/version"),
            );
        }
        if let Some(v) = crate::storage::latest() {
            let low: BTreeSet<String> = v["warnings"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|w| Some(w["kind"].as_str()?.to_string()))
                .collect();
            for kind in low.difference(&self.storage) {
                out.push(
                    Item::new("storage.low")
                        .named(kind)
                        .page("/settings/storage"),
                );
            }
            if low != self.storage {
                self.storage = low;
                self.save(st);
            }
        }
        if !out.is_empty() {
            self.save(st);
        }
        out
    }
}

/// The catalogue for the page and the console: `[{id, events: [{id, one, many}]}]`.
pub(crate) fn catalogue() -> Value {
    let mut out: Vec<Value> = Vec::new();
    for e in EVENTS {
        if out.last().is_none_or(|c| c["id"] != e.category) {
            out.push(json!({"id": e.category, "vault": in_vault(e.category), "events": []}));
        }
        if let Some(list) = out.last_mut().and_then(|c| c["events"].as_array_mut()) {
            list.push(json!({"id": e.id, "one": e.one, "many": e.many}));
        }
    }
    json!(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_event_has_one_name_and_its_category_in_one_piece() {
        let ids: BTreeSet<&str> = EVENTS.iter().map(|e| e.id).collect();
        assert_eq!(ids.len(), EVENTS.len());
        let c = catalogue();
        let names: BTreeSet<&str> = c
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_str().unwrap())
            .collect();
        assert_eq!(names.len(), c.as_array().unwrap().len());
        // Whatever the log is translated to exists.
        for entry in ["key_created", "login_ok", "cooldown", "state_restored"] {
            assert!(event(logged(entry).unwrap().0).is_some());
        }
        assert!(logged("console_opened").is_none());
    }

    #[test]
    fn a_file_is_news_once_it_stopped_arriving_and_again_when_it_changes() {
        let of = |l: &[(&str, &str)]| -> BTreeMap<String, String> {
            l.iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        };
        let mut told = of(&[("+old.md", "1")]);
        let half = of(&[("+old.md", "1"), ("+a.md", "1")]);
        let (news, fresh) = settled(&told, &BTreeMap::new(), &half);
        assert!(news.is_empty());
        // Still being written: another look.
        let whole = of(&[("+old.md", "1"), ("+a.md", "2")]);
        let (news, fresh) = settled(&told, &fresh, &whole);
        assert!(news.is_empty());
        let (news, fresh) = settled(&told, &fresh, &whole);
        assert_eq!(news, [("+a.md".to_string(), false)]);
        assert!(fresh.is_empty());
        told = whole.clone();
        assert!(settled(&told, &fresh, &whole).0.is_empty());
        let later = of(&[("+old.md", "1"), ("+a.md", "3")]);
        let (_, fresh) = settled(&told, &fresh, &later);
        let (news, _) = settled(&told, &fresh, &later);
        assert_eq!(news, [("+a.md".to_string(), true)]);
    }

    #[test]
    fn a_board_says_what_became_of_its_cards() {
        let board = |lanes: &str| format!("---\nkanban-plugin: board\n---\n\n{lanes}");
        let of = |lanes: &str| cards(&board(lanes)).unwrap();
        let old = of("## To do\n\n- [ ] Milk\n- [ ] Bread\n- [ ] Eggs\n- [ ] Tea\n\n## Doing\n\n## Done\n\n**Complete**\n");
        let new = of("## To do\n\n- [ ] Bread and butter\n- [ ] Tea\n\n## Doing\n\n- [ ] Milk\n- [ ] Rice\n\n## Done\n\n**Complete**\n- [x] Eggs\n");
        let mut got = compare(&old, &new);
        got.sort();
        assert_eq!(
            got,
            [
                ("card.added", "Rice".to_string()),
                ("card.done", "Eggs".to_string()),
                ("card.edited", "Bread and butter".to_string()),
                ("card.moved", "Milk".to_string()),
            ]
        );
        assert_eq!(compare(&new, &new), []);
        assert_eq!(compare(&of("## A\n\n- [ ] x\n"), &of("## A\n")).len(), 1);
        assert!(cards("# Just a note\n\n- [ ] x\n").is_none());
    }

    #[test]
    fn relay_events_are_in_catalogue_and_never_carry_message_body() {
        for id in ["relay.asked", "relay.answered", "relay.failed"] {
            let ev = event(id).expect(id);
            assert_eq!(ev.category, "agents");
        }
        let asked = relay_item(signal::RelaySignal {
            event: "relay.asked",
            request_id: "r_test1".into(),
            from_id: "k_a".into(),
            from_name: "Alpha".into(),
            to_id: "k_b".into(),
            to_name: "Beta".into(),
            status: "queued".into(),
            depth: 0,
            held: true,
        });
        assert_eq!(asked.event, "relay.asked");
        assert_eq!(asked.page.as_deref(), Some("/agents/relay"));
        assert!(asked.name.as_deref().unwrap().contains("held for approval"));
        assert_eq!(asked.reason, None);
        assert_eq!(
            asked.by,
            By::Agent {
                id: "k_a".into(),
                name: "Alpha".into(),
            }
        );

        let answered = relay_item(signal::RelaySignal {
            event: "relay.answered",
            request_id: "r_test1".into(),
            from_id: "k_a".into(),
            from_name: "Alpha".into(),
            to_id: "k_b".into(),
            to_name: "Beta".into(),
            status: "answered".into(),
            depth: 0,
            held: false,
        });
        assert_eq!(answered.event, "relay.answered");
        assert_eq!(answered.page.as_deref(), Some("/agents/relay"));
        assert_eq!(answered.reason, None);
        assert_eq!(
            answered.by,
            By::Agent {
                id: "k_b".into(),
                name: "Beta".into(),
            }
        );
    }
}
