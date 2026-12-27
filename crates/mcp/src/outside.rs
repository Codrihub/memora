//! Changes made in the vault folder outside Memora: notes or folders that appeared, were
//! deleted, moved or renamed by hand or by another app.
//!
//! The state database keeps every note Memora knows (`memora_state::known`: path, size,
//! modified time, content hash). Every write call into Memora (an MCP write tool, Mnemo, a
//! web UI write) runs between [`before`] and [`after`], which record what that call changed;
//! anything else that differs from the vault folder was done outside. [`scan`] compares, a
//! moved or renamed note is recognised by its content hash, and changes are grouped by
//! folder. [`mark_seen`] takes listed changes as known. The first time a vault is used every
//! note in it is taken as known, so nothing is listed for an existing vault.
//!
//! Only a marker: nothing here moves, changes or hides a note.

use crate::signal::{self, By};
use memora_core::MemoryStore;
use memora_state::known::{self, Known};
use memora_state::Db;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// path -> (modified ms, size) of every note in the vault.
pub(crate) type Stats = HashMap<String, (i64, i64)>;
/// path -> (modified ms, size, hash) of notes not yet known.
type HashCache = Mutex<HashMap<String, (i64, i64, String)>>;
/// (kind, folder, moved from) -> its notes (path, moved from).
type FolderItems = BTreeMap<(&'static str, String, Option<String>), Vec<(String, Option<String>)>>;

/// Most notes named per folder item in a listing (`notes` still counts them all).
const PATHS_PER_ITEM: usize = 200;
/// Most hashes of not yet known notes kept between scans.
const HASH_CACHE_MAX: usize = 20_000;

fn ms(t: Option<SystemTime>) -> i64 {
    t.and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn stats(store: &MemoryStore) -> Stats {
    store
        .note_stats()
        .into_iter()
        .map(|(p, (t, len))| (p, (ms(t), i64::try_from(len).unwrap_or(i64::MAX))))
        .collect()
}

fn hash_file(store: &MemoryStore, rel: &str) -> Option<String> {
    let bytes = std::fs::read(store.root().join(rel)).ok()?;
    let d = Sha256::digest(&bytes);
    Some(d[..16].iter().map(|b| format!("{b:02x}")).collect())
}

fn known_of(store: &MemoryStore, rel: &str, st: (i64, i64)) -> Option<Known> {
    Some(Known {
        size: st.1,
        mtime: st.0,
        hash: hash_file(store, rel)?,
    })
}

/// The vault folder as the store opened it, when it exists.
fn vault_key(store: &MemoryStore) -> Option<String> {
    let root = store.root();
    root.is_dir().then(|| root.to_string_lossy().into_owned())
}

/// A copy of the owner's store (no privacy view); the lock is held only for the copy.
fn owner_copy(store: &Mutex<MemoryStore>) -> MemoryStore {
    store.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Vaults already known to have a base in this process.
fn based() -> &'static Mutex<HashSet<String>> {
    static B: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    B.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Hashes of notes not yet known: path -> (modified ms, size, hash).
fn hash_cache() -> &'static HashCache {
    static C: OnceLock<HashCache> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Take every note now in the vault as known.
fn take_all(db: &Db, store: &MemoryStore, vault: &str) -> Option<usize> {
    let st = stats(store);
    let rows: Vec<(String, Known)> = st
        .iter()
        .filter_map(|(p, s)| known_of(store, p, *s).map(|k| (p.clone(), k)))
        .collect();
    db.write(|tx| {
        known::set_base(
            tx,
            vault,
            rows.iter().map(|(p, k)| (p.as_str(), k)),
            memora_state::now(),
        )
    })
    .ok()?;
    Some(rows.len())
}

/// The vault key, after taking every note as known the first time a vault is used. `None`
/// (no vault, or the database could not be read) turns the feature off for the call.
fn ensure_base(db: &Db, store: &MemoryStore) -> Option<String> {
    let vault = vault_key(store)?;
    if based()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(&vault)
    {
        return Some(vault);
    }
    if !db.read(|c| known::has_base(c, &vault)).ok()? {
        take_all(db, store, &vault)?;
    }
    based()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(vault.clone());
    Some(vault)
}

/// What the vault looked like before a write call into Memora.
pub struct Before {
    vault: String,
    stats: Stats,
    /// The privacy rules then: a rule follows its note into the Trash or goes with it, so
    /// afterwards nothing says the note was private. `None` when they could not be read.
    rules: Option<Vec<memora_state::privacy::Rule>>,
}

/// Call before a write into Memora (see [`after`]).
pub fn before(db: &Db, store: &Mutex<MemoryStore>) -> Option<Before> {
    let s = owner_copy(store);
    let vault = ensure_base(db, &s)?;
    Some(Before {
        stats: stats(&s),
        vault,
        rules: db.read(memora_state::privacy::list).ok(),
    })
}

/// Call after the write: notes the call created, changed or moved in are known now, notes
/// it moved away or deleted are dropped. `by` is who did it.
pub fn after(db: &Db, store: &Mutex<MemoryStore>, b: Before, by: By) {
    let s = owner_copy(store);
    if vault_key(&s).as_deref() != Some(b.vault.as_str()) {
        return;
    }
    let now = stats(&s);
    let put: Vec<(String, Known)> = now
        .iter()
        .filter(|(p, st)| b.stats.get(*p) != Some(*st))
        .filter_map(|(p, st)| known_of(&s, p, *st).map(|k| (p.clone(), k)))
        .collect();
    let gone: Vec<&str> = b
        .stats
        .keys()
        .filter(|p| !now.contains_key(*p))
        .map(String::as_str)
        .collect();
    if put.is_empty() && gone.is_empty() {
        return;
    }
    let new: Vec<&str> = put.iter().map(|(p, _)| p.as_str()).collect();
    let rules = db.read(memora_state::privacy::list).ok();
    let private = |p: &str| match (&b.rules, &rules) {
        (Some(then), Some(now)) => then.iter().chain(now).any(|r| r.covers(p)),
        _ => true,
    };
    signal::notes(&b.stats, &now, &new, &gone, by, private);
    let _ = db.write(|tx| {
        known::put(tx, &b.vault, put.iter().map(|(p, k)| (p.as_str(), k)))?;
        known::remove(tx, &b.vault, gone.iter().copied())?;
        Ok(())
    });
}

/// Run `f` as one write into Memora: what it changes in the vault is known afterwards.
pub fn tracked<T>(db: &Db, store: &Mutex<MemoryStore>, by: By, f: impl FnOnce() -> T) -> T {
    let b = before(db, store);
    let out = f();
    if let Some(b) = b {
        after(db, store, b, by);
    }
    out
}

/// The raw differences: new notes, notes gone, and (from, to) pairs recognised as moves.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Diff {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub moved: Vec<(String, String)>,
    /// The added notes as they are now (modified ms, size), to tell when one changes again.
    pub stamps: HashMap<String, (i64, i64)>,
    /// Notes known before (their paths), for telling new folders.
    known: BTreeSet<String>,
    /// Notes in the vault now.
    now: BTreeSet<String>,
}

fn file_name(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

/// Compare the vault with the known notes. Notes edited outside keep their place in the
/// known set (their size, time and hash are refreshed quietly; edits are not listed).
pub fn diff(db: &Db, store: &Mutex<MemoryStore>) -> Option<Diff> {
    let s = owner_copy(store);
    let vault = ensure_base(db, &s)?;
    let known = db.read(|c| known::list(c, &vault)).ok()?;
    let now = stats(&s);

    let refresh: Vec<(String, Known)> = known
        .iter()
        .filter_map(|(p, k)| {
            let st = now.get(p)?;
            ((k.mtime, k.size) != *st)
                .then(|| known_of(&s, p, *st).map(|nk| (p.clone(), nk)))
                .flatten()
        })
        .collect();
    let edited: Vec<String> = refresh
        .iter()
        .filter(|(p, k)| known[p].hash != k.hash)
        .map(|(p, _)| p.clone())
        .collect();
    if !edited.is_empty() {
        // Heard once: from here on they are known as they are now.
        signal::send(signal::Signal::Notes(signal::Notes {
            updated: edited,
            ..Default::default()
        }));
    }
    if !refresh.is_empty() {
        let _ = db.write(|tx| known::put(tx, &vault, refresh.iter().map(|(p, k)| (p.as_str(), k))));
    }

    let mut new: Vec<&String> = now.keys().filter(|p| !known.contains_key(*p)).collect();
    new.sort();
    let mut gone: Vec<&String> = known.keys().filter(|p| !now.contains_key(*p)).collect();
    gone.sort();

    // Hash the new notes (cached by time and size), to pair them with notes that went.
    let mut by_hash: HashMap<String, Vec<String>> = HashMap::new();
    if !gone.is_empty() {
        let mut cache = hash_cache().lock().unwrap_or_else(|e| e.into_inner());
        for p in &new {
            let st = now[*p];
            if st.1 == 0 {
                continue; // empty notes all look alike
            }
            let h = match cache.get(*p) {
                Some((t, l, h)) if (*t, *l) == st => Some(h.clone()),
                _ => hash_file(&s, p),
            };
            if let Some(h) = h {
                if cache.len() < HASH_CACHE_MAX {
                    cache.insert((*p).clone(), (st.0, st.1, h.clone()));
                }
                by_hash.entry(h).or_default().push((*p).clone());
            }
        }
        cache.retain(|p, _| now.contains_key(p) && !known.contains_key(p));
    }

    let mut out = Diff::default();
    let mut paired: HashSet<String> = HashSet::new();
    for g in gone {
        let k = &known[g];
        let to = by_hash
            .get_mut(&k.hash)
            .filter(|_| k.size > 0)
            .and_then(|c| {
                let i = c
                    .iter()
                    .position(|p| file_name(p) == file_name(g))
                    .unwrap_or(0);
                (!c.is_empty()).then(|| c.remove(i))
            });
        match to {
            Some(t) => {
                paired.insert(t.clone());
                out.moved.push((g.clone(), t));
            }
            None => out.removed.push(g.clone()),
        }
    }
    out.added = new
        .into_iter()
        .filter(|p| !paired.contains(*p))
        .cloned()
        .collect();
    out.stamps = out
        .added
        .iter()
        .filter_map(|p| Some((p.clone(), *now.get(p)?)))
        .collect();
    out.known = known.keys().cloned().collect();
    out.now = now.keys().cloned().collect();
    Some(out)
}

/// Folders above `p` (not the vault root), top first: `a/b/c.md` -> `a`, `a/b`.
fn ancestors(p: &str) -> Vec<String> {
    let segs: Vec<&str> = p.split('/').collect();
    (1..segs.len()).map(|i| segs[..i].join("/")).collect()
}

fn dirs_of<'a>(paths: impl IntoIterator<Item = &'a String>) -> HashSet<String> {
    paths.into_iter().flat_map(|p| ancestors(p)).collect()
}

/// One change as listed: a note or a folder that was added, removed or moved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// `added`, `removed` or `moved`.
    pub kind: &'static str,
    /// `note` or `folder`.
    pub what: &'static str,
    /// The note or folder (for a move: where it is now).
    pub path: String,
    /// For a move: where it was.
    pub from: Option<String>,
    /// The notes behind the change: (path, earlier path for a move).
    pub notes: Vec<(String, Option<String>)>,
}

impl Item {
    /// Every path that [`mark_seen`] needs to take this change as known.
    pub fn paths(&self) -> Vec<String> {
        let mut v = Vec::new();
        for (p, from) in &self.notes {
            v.push(p.clone());
            if let Some(f) = from {
                v.push(f.clone());
            }
        }
        v
    }
}

/// Group a [`Diff`] by folder: a folder that is new (no known note was ever in it), gone
/// (no note is left in it) or moved as a whole is one item; other notes are listed alone.
pub fn group(d: &Diff) -> Vec<Item> {
    let live_dirs = dirs_of(&d.now);
    let known_dirs = dirs_of(&d.known);
    let mut folders: FolderItems = BTreeMap::new();
    let mut notes: Vec<Item> = Vec::new();

    for p in &d.added {
        match ancestors(p).into_iter().find(|a| !known_dirs.contains(a)) {
            Some(dir) => folders
                .entry(("added", dir, None))
                .or_default()
                .push((p.clone(), None)),
            None => notes.push(Item {
                kind: "added",
                what: "note",
                path: p.clone(),
                from: None,
                notes: vec![(p.clone(), None)],
            }),
        }
    }
    for p in &d.removed {
        match ancestors(p).into_iter().find(|a| !live_dirs.contains(a)) {
            Some(dir) => folders
                .entry(("removed", dir, None))
                .or_default()
                .push((p.clone(), None)),
            None => notes.push(Item {
                kind: "removed",
                what: "note",
                path: p.clone(),
                from: None,
                notes: vec![(p.clone(), None)],
            }),
        }
    }
    for (f, t) in &d.moved {
        let fs: Vec<&str> = f.split('/').collect();
        let ts: Vec<&str> = t.split('/').collect();
        let common = fs
            .iter()
            .rev()
            .zip(ts.iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        // The deepest pair of folders that moved as a whole: the old one has no note left,
        // the new one held no known note before.
        let whole = (1..=common).rev().find_map(|k| {
            let fp = fs[..fs.len() - k].join("/");
            let tp = ts[..ts.len() - k].join("/");
            (!fp.is_empty()
                && !tp.is_empty()
                && !live_dirs.contains(&fp)
                && !known_dirs.contains(&tp))
            .then_some((fp, tp))
        });
        match whole {
            Some((fp, tp)) => folders
                .entry(("moved", tp, Some(fp)))
                .or_default()
                .push((t.clone(), Some(f.clone()))),
            None => notes.push(Item {
                kind: "moved",
                what: "note",
                path: t.clone(),
                from: Some(f.clone()),
                notes: vec![(t.clone(), Some(f.clone()))],
            }),
        }
    }

    let mut out: Vec<Item> = folders
        .into_iter()
        .map(|((kind, path, from), mut n)| {
            n.sort();
            Item {
                kind,
                what: "folder",
                path,
                from,
                notes: n,
            }
        })
        .collect();
    notes.sort_by(|a, b| a.path.cmp(&b.path).then(a.kind.cmp(b.kind)));
    out.extend(notes);
    out
}

/// The changes as JSON for a listing, keeping only those `visible` allows (every path of
/// an item must be visible): `{count, items:[{kind, what, path, from?, notes, paths}]}`.
pub fn to_json(items: &[Item], visible: impl Fn(&str) -> bool) -> Value {
    let shown: Vec<Value> = items
        .iter()
        .filter(|it| it.paths().iter().all(|p| visible(p)))
        .map(|it| {
            let paths = it.paths();
            let mut v = json!({
                "kind": it.kind,
                "what": it.what,
                "path": it.path,
                "notes": it.notes.len(),
                // A moved item names each note twice (old and new path).
                "paths": paths
                    .iter()
                    .take(PATHS_PER_ITEM * if it.from.is_some() { 2 } else { 1 })
                    .collect::<Vec<_>>(),
            });
            if let Some(f) = &it.from {
                v["from"] = json!(f);
            }
            v
        })
        .collect();
    json!({"count": shown.len(), "items": shown})
}

/// Take changes as known (as Memora sees them now): a path that is in the vault is known
/// with its current content, one that is not is dropped. Returns how many paths changed.
pub fn mark_seen(db: &Db, store: &Mutex<MemoryStore>, paths: &[String]) -> Option<usize> {
    let s = owner_copy(store);
    let vault = ensure_base(db, &s)?;
    let now = stats(&s);
    let mut put: Vec<(String, Known)> = Vec::new();
    let mut gone: Vec<&str> = Vec::new();
    for p in paths {
        match now.get(p) {
            Some(st) => {
                if let Some(k) = known_of(&s, p, *st) {
                    put.push((p.clone(), k));
                }
            }
            None => gone.push(p),
        }
    }
    db.write(|tx| {
        let a = known::put(tx, &vault, put.iter().map(|(p, k)| (p.as_str(), k)))?;
        let b = known::remove(tx, &vault, gone.iter().copied())?;
        Ok(a + b)
    })
    .ok()
}

/// Take every change as known: the vault as it is now becomes the known set.
pub fn mark_all_seen(db: &Db, store: &Mutex<MemoryStore>) -> Option<usize> {
    let s = owner_copy(store);
    let vault = ensure_base(db, &s)?;
    take_all(db, &s, &vault)
}

/// Error text when the changes cannot be read (no vault, or the database is busy).
pub const BUSY: &str =
    "changes made outside Memora cannot be read now (no vault, or the state database is busy)";

/// `{count, items}` of the changes `visible` allows (see [`to_json`]).
pub fn list_json(
    db: &Db,
    store: &Mutex<MemoryStore>,
    visible: impl Fn(&str) -> bool,
) -> Option<Value> {
    let d = diff(db, store)?;
    Some(to_json(&group(&d), visible))
}

/// Mark listed changes as seen: those `wanted` names (an item's path, its earlier path for a
/// move, or any of its note paths; a folder path takes the whole folder item), or every
/// visible one with `all`. A change naming a path `visible` refuses is never marked. With
/// `owner` and `all`, the whole vault as it is now becomes known. Answers
/// `{ok, marked, left}`.
pub fn mark_json(
    db: &Db,
    store: &Mutex<MemoryStore>,
    wanted: &[String],
    all: bool,
    owner: bool,
    visible: impl Fn(&str) -> bool,
) -> Result<Value, String> {
    if !all && wanted.is_empty() {
        return Err("give paths (from list_outside) or all: true".into());
    }
    let d = diff(db, store).ok_or(BUSY)?;
    let items = group(&d);
    let mut paths: Vec<String> = Vec::new();
    let mut picked = 0usize;
    for it in &items {
        let its = it.paths();
        if !its.iter().all(|p| visible(p)) {
            continue;
        }
        let hit = all
            || wanted.iter().any(|w| {
                let w = w.trim().trim_end_matches('/');
                w == it.path || it.from.as_deref() == Some(w) || its.iter().any(|p| p == w)
            });
        if hit {
            picked += 1;
            paths.extend(its);
        }
    }
    if owner && all {
        mark_all_seen(db, store).ok_or("could not save: the state database is busy")?;
        return Ok(json!({"ok": true, "marked": picked, "left": 0}));
    }
    mark_seen(db, store, &paths).ok_or("could not save: the state database is busy")?;
    let left = list_json(db, store, &visible)
        .and_then(|v| v["count"].as_u64())
        .unwrap_or(0);
    Ok(json!({"ok": true, "marked": picked, "left": left}))
}
