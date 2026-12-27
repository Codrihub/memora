//! Agents that ask first: every change such an agent makes waits until the owner approves or
//! rejects it. Its key holds no `write` scope, so everything that does not know about
//! approvals (the web API, an older Memora) treats it as read-only.
//!
//! An approval is the tool call itself. It is tried out on a copy of the notes it touches
//! ([`trial`]), with the same code that later runs it on the vault, so a call that cannot
//! work is refused at once and the owner sees exactly what would change. An approval names
//! the state of the notes the owner looked at ([`Trial::state`]); when anything changed since,
//! nothing is written and the owner sees the new difference first.
//!
//! Notes go on changing while an approval waits. A small edit runs on the text of today. One
//! that writes everything anew ([`WHOLE`]) is merged with what changed since; where both
//! changed the same lines, the owner has to say that the newer text may go ([`Fit::Over`]).

use crate::merge::merge;
use crate::{activity, lock_conflict, now_secs, obj, outside, signal, Caller, McpServer, ToolSpec};
use memora_core::vault::norm_note_path;
use memora_core::MemoryStore;
use memora_state::automation::{Approval, NewApproval};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// How an approval shows in Activity.
pub const ASK: &str = "ask_approval";
pub const LIST: &str = "list_approvals";
pub const WITHDRAW: &str = "withdraw_approval";

/// The changes that can wait: each names the notes it touches and does nothing else.
const ASKABLE: &[&str] = &[
    "create_memory",
    "save_memory",
    "patch_memory",
    "delete_memory",
    "move_memory",
    "rename_memory",
    "add_tags",
    "remove_tags",
    "set_tags",
    "create_folder",
    "soft_delete",
    "batch_create",
    "kanban_add_card",
    "kanban_move_card",
    "kanban_update_card",
    "kanban_card",
    "kanban_lane",
];

/// Changes that carry a whole text or list, as it was when the agent read the note.
const WHOLE: &[&str] = &["save_memory", "set_tags"];
/// Changes that take the note away.
const TRASH: &[&str] = &["delete_memory", "soft_delete"];

/// Largest approval (its arguments, in bytes).
const ARGS_MAX: usize = 1024 * 1024;
/// Longest reason from an agent or the owner (characters).
const WHY_MAX: usize = 300;
/// Most notes one approval may touch.
const NOTES_MAX: usize = 50;
/// Decided approvals `list_approvals` tells an agent about.
const TOLD: usize = 20;

/// Added to the instructions of an agent that asks first.
pub(crate) const INSTRUCTIONS: &str =
    " You ask before you change: a tool that writes answers with a request, and the note \
changes only after the owner approves it. Until then you read the old text, so do not send the same change again. \
Say in `why`, in a few words, what the change is for. list_approvals shows what became of yours, and \
withdraw_approval takes one back.";

pub fn can_ask(tool: &str) -> bool {
    ASKABLE.contains(&tool)
}

pub(crate) fn is_own_tool(tool: &str) -> bool {
    matches!(tool, LIST | WITHDRAW)
}

pub(crate) fn cannot(tool: &str) -> String {
    format!(
        "{tool} is not available: this key asks before it changes anything. It can ask for: {}",
        ASKABLE.join(", ")
    )
}

/// The tools only an agent that asks first has.
pub(crate) fn catalog() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: LIST,
            category: "review",
            description: "Your changes that wait for the owner, and the last ones they approved or rejected, with the reason.",
            when: "To see whether a change went through before you build on it.",
            input_schema: obj(json!({}), &[]),
        },
        ToolSpec {
            name: WITHDRAW,
            category: "review",
            description: "Take back one of your changes that still waits.",
            when: "When a change is wrong or no longer needed.",
            input_schema: obj(json!({"id": {"type": "integer"}}), &["id"]),
        },
    ]
}

/// `t` with the `why` argument an approval takes.
pub(crate) fn with_why(mut t: ToolSpec) -> ToolSpec {
    if can_ask(t.name) {
        if let Some(props) = t.input_schema["properties"].as_object_mut() {
            props.insert(
                "why".into(),
                json!({"type": "string", "description": "For the owner: what this change is for, in a few words"}),
            );
        }
    }
    t
}

/// Take `why` out of the arguments; the tool itself does not know it.
pub(crate) fn take_why(args: &mut Value) -> String {
    args.as_object_mut()
        .and_then(|o| o.remove("why"))
        .and_then(|v| v.as_str().map(one_line))
        .unwrap_or_default()
}

fn one_line(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(WHY_MAX)
        .collect()
}

/// One note before and after an approval. `None` where there is no note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    /// Where a moved or renamed note ends up.
    pub to: Option<String>,
    pub before: Option<String>,
    pub after: Option<String>,
}

/// Every path whose state an approval depends on; a moved note's old place comes first.
fn touched(changes: &[Change]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in changes
        .iter()
        .flat_map(|c| std::iter::once(&c.path).chain(&c.to))
    {
        if !out.contains(p) {
            out.push(p.clone());
        }
    }
    out
}

/// What the owner decided on an approval they were shown.
#[derive(Debug)]
pub enum Decided {
    Done(Value),
    /// The notes changed after the owner looked: nothing was written.
    Changed,
    /// Newer text would go, and the owner has not said that it may: nothing was written.
    Overwrites,
    /// Someone else decided first, or it is gone.
    Closed,
}

/// How a waiting change goes with the notes as they are now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fit {
    /// It runs as it was asked for.
    AsIs,
    /// The note changed since, somewhere else in the text: both changes are kept.
    Merged,
    /// It would undo what changed since.
    Over,
}

/// The call an approval runs.
struct Fitted {
    tool: String,
    args: Value,
    fit: Fit,
}

/// A folder for one trial, readable by the server's user only and gone when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(state: &Path) -> std::io::Result<Self> {
        let dir = state
            .join("review-tmp")
            .join(memora_gateway::random_token("t"));
        std::fs::create_dir_all(&dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for d in [dir.parent().unwrap_or(&dir), &dir] {
                std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700))?;
            }
        }
        Ok(Self(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Trials a stopped server left behind.
pub fn sweep(state: &Path) {
    let _ = std::fs::remove_dir_all(state.join("review-tmp"));
}

/// The notes named by a call that exist and that `store` may show.
fn named(store: &MemoryStore, args: &Value) -> Vec<String> {
    let mut out = BTreeSet::new();
    for p in activity::arg_paths("", args).as_slice() {
        for p in [p.clone(), norm_note_path(p)] {
            if let Ok(full) = store.resolve(&p) {
                if full.is_file() {
                    out.insert(store.rel_of(&full));
                }
            }
        }
    }
    out.into_iter().collect()
}

/// The folders named by a call that exist and that `store` may show, so a trial finds what the
/// call would find.
fn named_folders(store: &MemoryStore, args: &Value) -> Vec<String> {
    let mut asked = activity::arg_folders(args);
    asked.extend(args["name"].as_str().map(str::to_string));
    asked
        .iter()
        .filter_map(|f| store.resolve(f).ok())
        .filter(|full| full.is_dir())
        .map(|full| store.rel_of(&full))
        .filter(|rel| !rel.is_empty())
        .collect()
}

/// Every note of a trial vault with its text.
fn texts(store: &MemoryStore) -> BTreeMap<String, String> {
    store
        .walk()
        .into_iter()
        .filter_map(|(rel, _, full)| Some((rel, std::fs::read_to_string(full).ok()?)))
        .collect()
}

/// Whether the vault has something at `rel`, a name that differs only in case included.
fn taken(store: &MemoryStore, rel: &str, except: Option<&str>) -> bool {
    let want = rel.to_lowercase();
    let dir = store.root().join(memora_core::vault::parent_folder(rel));
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| store.rel_of(&e.path()))
        .any(|p| p.to_lowercase() == want && Some(p.as_str()) != except)
}

/// What a trial read and what came of it.
struct Trial {
    /// Every note the call named, changed or not.
    read: Vec<String>,
    changes: Vec<Change>,
}

impl Trial {
    fn paths(&self) -> Vec<String> {
        touched(&self.changes)
    }

    /// A digest of everything an approval stands for: the notes as they are now, and the
    /// change exactly as shown. It differs when any of them does.
    fn state(&self, store: &MemoryStore) -> String {
        let mut h = Sha256::new();
        let mut put = |b: Option<&[u8]>| {
            h.update([u8::from(b.is_some())]);
            h.update((b.map_or(0, <[u8]>::len) as u64).to_le_bytes());
            h.update(b.unwrap_or_default());
        };
        for p in self.read.iter().chain(&self.paths()) {
            put(Some(p.as_bytes()));
            put(std::fs::read(store.root().join(p)).ok().as_deref());
        }
        for c in &self.changes {
            put(Some(c.path.as_bytes()));
            for part in [&c.to, &c.before, &c.after] {
                put(part.as_ref().map(String::as_bytes));
            }
        }
        h.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// The tag that makes Mnemo act on a line of a note.
const ASKS_MNEMO: &str = "@mnemo:";

/// Why this change cannot wait for a yes that covers all of it: it would set off something the
/// owner is not shown.
fn not_plain(store: &MemoryStore, c: &Change) -> Option<String> {
    let asks = |t: &Option<String>| {
        t.as_deref()
            .map_or(0, |t| t.to_lowercase().matches(ASKS_MNEMO).count())
    };
    if asks(&c.after) > asks(&c.before) {
        return Some(format!(
            "a change that waits cannot ask Mnemo for something ({ASKS_MNEMO} in {}); ask for the change itself",
            c.path
        ));
    }
    let place = c.to.as_ref().unwrap_or(&c.path);
    let after = c.after.as_deref().unwrap_or("");
    if store.copies_images(place, after) {
        return Some(format!(
            "a change that waits cannot copy pictures from another folder into {place}; leave them out"
        ));
    }
    None
}

/// Decisions one at a time: two browser tabs cannot run one approval twice.
fn deciding() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

impl McpServer {
    /// Whether what `caller` writes waits for the owner. Any doubt leaves it read-only.
    pub fn asks_first(&self, caller: &Caller) -> bool {
        caller
            .perms
            .as_ref()
            .is_some_and(|p| !p.has_scope("write") && !p.has_scope("admin"))
            && self
                .db
                .read(|c| Ok(memora_state::settings::ask_first(c)))
                .is_ok_and(|all| all.contains(&caller.id))
    }

    /// Run `name` on a copy of the notes it touches and say what it changed there.
    fn trial(
        &self,
        store: &MemoryStore,
        name: &str,
        args: &Value,
        caller: &Caller,
    ) -> anyhow::Result<Trial> {
        if !can_ask(name) {
            anyhow::bail!("{}", cannot(name));
        }
        if args["permanent"] == json!(true) {
            anyhow::bail!(
                "a change that waits only moves a note to the Trash; leave out `permanent`"
            );
        }
        if name == "create_memory" && args["content"].as_str().is_none_or(str::is_empty)
            || args["notes"].as_array().is_some_and(|n| {
                n.iter()
                    .any(|n| n["content"].as_str().is_none_or(str::is_empty))
            })
        {
            anyhow::bail!("content is required: the owner approves what the note will say");
        }
        let read = named(store, args);
        if read.len() > NOTES_MAX {
            anyhow::bail!("a change that waits touches at most {NOTES_MAX} notes");
        }
        if let Some(p) = read
            .iter()
            .find(|p| p.split('/').any(|s| s.starts_with('.')))
        {
            anyhow::bail!("not found: {p}");
        }
        let scratch = Scratch::new(self.db.state_dir())?;
        for f in named_folders(store, args) {
            std::fs::create_dir_all(scratch.0.join(f))?;
        }
        for p in &read {
            let to = scratch.0.join(p);
            if let Some(dir) = to.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::copy(store.root().join(p), to)?;
        }
        let copy = Mutex::new(MemoryStore::new(&scratch.0));
        let copy = memora_core::privacy::lock_as(&copy, self.view_for(caller));
        let before = texts(&copy);
        let result = {
            let _quiet = memora_core::events::Muted::new();
            self.exec_on(&copy, name, args, caller)?
        };
        if let Some(bad) = result
            .as_array()
            .into_iter()
            .flatten()
            .find_map(|v| v["error"].as_str())
        {
            anyhow::bail!("{bad}");
        }
        let changes = compare(before, texts(&copy));
        if changes.len() > NOTES_MAX {
            anyhow::bail!("a change that waits touches at most {NOTES_MAX} notes");
        }
        if changes.is_empty() {
            anyhow::bail!("this would change nothing");
        }
        for c in &changes {
            let new = match (&c.to, &c.before) {
                (Some(to), _) => Some((to, Some(c.path.as_str()))),
                (None, None) => Some((&c.path, None)),
                _ => None,
            };
            if let Some((place, except)) = new {
                if taken(store, place, except) {
                    anyhow::bail!("already exists: {place}");
                }
            }
            if let Some(why) = not_plain(store, c) {
                anyhow::bail!("{why}");
            }
        }
        Ok(Trial { read, changes })
    }

    /// `p` as it has to run today: a whole text is merged with what changed since.
    fn fitted(&self, store: &MemoryStore, p: &Approval, caller: &Caller) -> anyhow::Result<Fitted> {
        let as_is = |fit| Fitted {
            tool: p.tool.clone(),
            args: p.args.clone(),
            fit,
        };
        let (Some(base), Some(path)) = (&p.base, named(store, &p.args).into_iter().next()) else {
            return Ok(as_is(Fit::AsIs));
        };
        let now = std::fs::read_to_string(store.root().join(&path))?;
        if now == *base {
            return Ok(as_is(Fit::AsIs));
        }
        // What the agent made of the note it had read.
        let scratch = Scratch::new(self.db.state_dir())?;
        let file = scratch.0.join(&path);
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&file, base)?;
        let copy = Mutex::new(MemoryStore::new(&scratch.0));
        let copy = memora_core::privacy::lock_as(&copy, self.view_for(caller));
        {
            let _quiet = memora_core::events::Muted::new();
            self.exec_on(&copy, &p.tool, &p.args, caller)?;
        }
        Ok(match merge(base, &now, &std::fs::read_to_string(&file)?) {
            Some(text) => Fitted {
                tool: "save_memory".into(),
                args: json!({"path": path, "content": text}),
                fit: Fit::Merged,
            },
            None => as_is(Fit::Over),
        })
    }

    /// Try `p` on the notes of today: what would run, and what it would change.
    fn review(
        &self,
        store: &MemoryStore,
        p: &Approval,
        caller: &Caller,
    ) -> anyhow::Result<(Fitted, Trial, String)> {
        let mut run = self.fitted(store, p, caller)?;
        let trial = self.trial(store, &run.tool, &run.args, caller)?;
        let state = trial.state(store);
        let blind = WHOLE.contains(&p.tool.as_str()) && p.base.is_none();
        if (blind || TRASH.contains(&p.tool.as_str())) && state != p.state {
            run.fit = Fit::Over;
        }
        Ok((run, trial, state))
    }

    /// Put a change in the owner's queue instead of making it.
    pub fn ask_owner(
        &self,
        caller: &Caller,
        name: &str,
        args: &Value,
        why: &str,
    ) -> anyhow::Result<Value> {
        let label = crate::activity_label(name, args).to_string();
        let mut shown = args.clone();
        // The note's text has no place in Activity.
        if let Some(o) = shown.as_object_mut() {
            o.retain(|k, _| matches!(k.as_str(), "path" | "folder" | "title" | "name"));
        }
        let out = activity::traced(caller, ASK, &shown, &label, || {
            if args.to_string().len() > ARGS_MAX {
                anyhow::bail!("too long for one change (1 MB at most); ask for smaller changes");
            }
            let store = memora_core::privacy::lock_as(&self.store, self.view_for(caller));
            let trial = self.trial(&store, name, args, caller)?;
            let (paths, state) = (trial.paths(), trial.state(&store));
            let base = match trial.read.first() {
                Some(p) if WHOLE.contains(&name) => {
                    Some(std::fs::read_to_string(store.root().join(p))?)
                }
                _ => None,
            };
            drop(store);
            let id = self.automation()?.ask(
                &NewApproval {
                    agent_id: &caller.id,
                    agent_name: caller.actor(),
                    tool: name,
                    args,
                    base: base.as_deref(),
                    paths: &paths,
                    state: &state,
                    why: &one_line(why),
                },
                now_secs(),
            )?;
            Ok(json!({
                "waiting": true, "id": id, "paths": paths,
                "note": "Nothing has changed yet: the owner approves or rejects this first. Do not send it again.",
            }))
        })?;
        self.tell_waiting();
        if let Some(paths) = out["paths"].as_array() {
            signal::send(signal::Signal::Waiting {
                paths: paths
                    .iter()
                    .filter_map(|p| p.as_str().map(str::to_string))
                    .collect(),
                by: caller.by(),
                why: one_line(why),
            });
        }
        Ok(out)
    }

    /// Open pages show the new number.
    fn tell_waiting(&self) {
        if let Ok(n) = self.automation().and_then(|a| a.waiting()) {
            memora_core::events::hub().publish(json!({"type": "approvals", "waiting": n}));
        }
    }

    /// `list_approvals` and `withdraw_approval`, for the agent's own approvals only.
    pub(crate) fn review_tool(
        &self,
        caller: &Caller,
        name: &str,
        args: &Value,
    ) -> anyhow::Result<Value> {
        activity::traced(caller, name, args, "", || {
            let a = self.automation()?;
            if name == LIST {
                let view = self.view_for(caller);
                // A note hidden from the agent since then is not named to it again.
                let row = |p: &Approval| {
                    p.paths
                        .iter()
                        .all(|x| view.as_ref().is_none_or(|v| v.visible(x)))
                        .then(|| {
                            let mut v = json!({"id": p.id, "tool": p.tool, "paths": p.paths, "status": p.status});
                            if !p.reason.is_empty() {
                                v["reason"] = json!(p.reason);
                            }
                            v
                        })
                };
                let of = |waiting, n| -> anyhow::Result<Vec<Value>> {
                    Ok(a.approvals(waiting, Some(&caller.id), n)?
                        .iter()
                        .filter_map(row)
                        .collect())
                };
                return Ok(json!({"waiting": of(true, 100)?, "decided": of(false, TOLD)?}));
            }
            let id = args["id"]
                .as_i64()
                .ok_or_else(|| anyhow::anyhow!("id is the number of the change"))?;
            let _one = deciding();
            let mine = a
                .approval(id)?
                .is_some_and(|p| p.agent_id == caller.id && p.status == "waiting");
            if !mine || !a.decide(id, "withdrawn", "", now_secs())? {
                anyhow::bail!("you have no waiting change {id}");
            }
            self.tell_waiting();
            Ok(json!({"ok": true, "id": id, "status": "withdrawn"}))
        })
    }

    /// The agent behind an approval as a caller: it sees and may do what it could itself.
    fn asker(&self, p: &Approval, on_behalf: &str) -> Caller {
        Caller::key(
            p.agent_id.clone(),
            memora_gateway::KeyPermissions::default(),
            None,
        )
        .named(p.agent_name.clone())
        .on_behalf_of(on_behalf)
    }

    /// A waiting approval as the owner reviews it: every note before and after, `state` to
    /// approve exactly this, `merged` or `overwrites` when the note changed since, and
    /// `problem` when it cannot be done any more.
    pub fn approval_view(&self, id: i64) -> anyhow::Result<Option<Value>> {
        let Some(p) = self.automation()?.approval(id)? else {
            return Ok(None);
        };
        let mut v = serde_json::to_value(&p)?;
        if p.status != "waiting" {
            return Ok(Some(v));
        }
        let caller = self.asker(&p, "");
        let store = memora_core::privacy::lock_as(&self.store, self.view_for(&caller));
        match self.review(&store, &p, &caller) {
            Ok((run, out, state)) => {
                v["paths"] = json!(out.paths());
                v["changed_since"] = json!(state != p.state);
                v["merged"] = json!(run.fit == Fit::Merged);
                v["overwrites"] = json!(run.fit == Fit::Over);
                v["state"] = json!(state);
                v["changes"] = out
                    .changes
                    .iter()
                    .map(|c| json!({"path": c.path, "to": c.to, "before": c.before, "after": c.after}))
                    .collect();
            }
            Err(e) => v["problem"] = json!(format!("{e:#}")),
        }
        Ok(Some(v))
    }

    /// Make the change the owner saw (`state` from [`Self::approval_view`]). With `overwrite`
    /// they know that newer text goes.
    pub fn approve(
        &self,
        id: i64,
        state: &str,
        overwrite: bool,
        owner: &str,
    ) -> anyhow::Result<Decided> {
        let _one = deciding();
        let a = self.automation()?;
        let Some(p) = a.approval(id)?.filter(|p| p.status == "waiting") else {
            return Ok(Decided::Closed);
        };
        if self.disabled_tools().contains(&p.tool) {
            anyhow::bail!("{} is switched off on this server", p.tool);
        }
        let caller = self.asker(&p, &format!("{owner} · approved"));
        let label = crate::activity_label(&p.tool, &p.args);
        let mut stop = None;
        let mut over = false;
        let mut paths = Vec::new();
        let by = signal::By::You(owner.to_string());
        let done = outside::tracked(&self.db, &self.store, by, || {
            // Checked and written under one lock, so nothing slips in between.
            let store = memora_core::privacy::lock_as(&self.store, self.view_for(&caller));
            let (run, trial, now) = self.review(&store, &p, &caller)?;
            over = run.fit == Fit::Over;
            paths = trial.paths();
            if now != state {
                stop = Some(Decided::Changed);
                return Ok(Value::Null);
            }
            if over && !overwrite {
                stop = Some(Decided::Overwrites);
                return Ok(Value::Null);
            }
            if let Some(why) = lock_conflict(&store, &p.tool, &p.args, &caller) {
                anyhow::bail!("{why}");
            }
            let _by =
                memora_core::vault::DeletedBy::set(&caller.id, caller.actor(), caller.actor_kind());
            let _author = memora_core::vault::CommitAuthor::set(caller.actor());
            activity::traced(&caller, &p.tool, &p.args, label, || {
                self.exec_on(&store, &run.tool, &run.args, &caller)
            })
        });
        if let Some(why) = stop {
            return Ok(why);
        }
        let result = done?;
        a.approved(id, &paths, over, now_secs())?;
        self.tell_waiting();
        Ok(Decided::Done(result))
    }

    pub fn reject(&self, id: i64, reason: &str) -> anyhow::Result<bool> {
        let _one = deciding();
        let ok = self
            .automation()?
            .decide(id, "rejected", &one_line(reason), now_secs())?;
        self.tell_waiting();
        Ok(ok)
    }
}

/// What changed between two states of a trial vault. One note gone and one new is a move.
fn compare(before: BTreeMap<String, String>, after: BTreeMap<String, String>) -> Vec<Change> {
    let mut gone: Vec<(String, String)> = Vec::new();
    let mut changes: Vec<Change> = Vec::new();
    for (p, text) in &before {
        match after.get(p) {
            None => gone.push((p.clone(), text.clone())),
            Some(t) if t != text => changes.push(Change {
                path: p.clone(),
                to: None,
                before: Some(text.clone()),
                after: Some(t.clone()),
            }),
            _ => {}
        }
    }
    let new: Vec<(String, String)> = after
        .into_iter()
        .filter(|(p, _)| !before.contains_key(p))
        .collect();
    if let ([(from, old)], [(to, text)]) = (gone.as_slice(), new.as_slice()) {
        changes.push(Change {
            path: from.clone(),
            to: Some(to.clone()),
            before: Some(old.clone()),
            after: Some(text.clone()),
        });
    } else {
        changes.extend(gone.into_iter().map(|(path, old)| Change {
            path,
            to: None,
            before: Some(old),
            after: None,
        }));
        changes.extend(new.into_iter().map(|(path, text)| Change {
            path,
            to: None,
            before: None,
            after: Some(text),
        }));
    }
    changes
}
