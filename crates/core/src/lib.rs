//! Memora core: markdown vault model, in-memory search index and vault store.

pub mod events;
pub mod privacy;
pub mod vault;

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use walkdir::WalkDir;

pub const DEFAULT_COLOR: &str = "#8a9098";

// ---------------------------------------------------------------------------
// Regexes, compiled once via `OnceLock`
// ---------------------------------------------------------------------------

fn cached<F: FnOnce() -> Regex>(cell: &'static OnceLock<Regex>, f: F) -> &'static Regex {
    cell.get_or_init(f)
}

/// `[[target]]`, `[[target|alias]]`, and the table-safe `[[target\|alias]]`
/// (Obsidian's escape): the backslash is never part of the target.
pub fn re_wikilink() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    cached(&RE, || {
        Regex::new(r"\[\[([^\]|]+?)\\?(?:\|([^\]]+))?\]\]").unwrap()
    })
}
pub fn re_placeholder() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    cached(&RE, || Regex::new(r"\{\{[^}]*\}\}").unwrap())
}
pub fn re_code_span() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    cached(&RE, || Regex::new(r"`[^`]*`").unwrap())
}
pub fn re_tag() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    cached(&RE, || Regex::new(r"#(\w[\w/-]*)").unwrap())
}
/// Words for similarity: 4+ lowercase letters or digits.
fn re_word() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    cached(&RE, || Regex::new(r"[a-z0-9]{4,}").unwrap())
}
/// A checklist item: `- [ ] text` / `* [x] text`.
fn re_todo() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    cached(&RE, || {
        Regex::new(r"^\s*[-*]\s+\[( |x|X)\]\s+(.+)").unwrap()
    })
}
/// `tags: [a, b]` in frontmatter.
pub fn re_fm_tags() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    cached(&RE, || Regex::new(r"(?m)^tags:\s*\[(.*?)\]").unwrap())
}

// ---------------------------------------------------------------------------
// Model
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NoteRef {
    pub path: String,
    pub name: String,
    pub folder: String,
    pub mtime: i64,
    /// Frontmatter `title` > first heading > file name with `_` as spaces; only
    /// filled by [`MemoryStore::titled_tree`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// A Kanban board (`kanban-plugin` in its frontmatter); only filled by
    /// [`MemoryStore::titled_tree`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub board: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GraphNode {
    pub id: String,
    pub path: String,
    pub folder: String,
    pub color: String,
    pub degree: usize,
    /// Inline `#tags` + frontmatter `tags` (as the note view reports them).
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
/// A resolved link, by vault-relative note path (node `path`, not `id`: names repeat).
pub struct GraphLink {
    pub source: String,
    pub target: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Graph {
    pub nodes: Vec<GraphNode>,
    pub links: Vec<GraphLink>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SearchHit {
    pub path: String,
    pub name: String,
    pub folder: String,
    pub score: usize,
    pub snippet: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Stats {
    pub notes: usize,
    pub links: usize,
    pub folders: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BrokenLink {
    pub source: String,
    pub source_path: String,
    pub target: String,
}

/// First path segment of a relative path, or "Root" when there is none.
pub fn folder_of(rel_path: &str) -> String {
    match rel_path.split('/').next() {
        Some(first) if rel_path.contains('/') => first.to_string(),
        _ => "Root".to_string(),
    }
}

/// Folder palette used by the web UI.
pub const FOLDER_COLORS: &[(&str, &str)] = &[
    ("Memory", "#b57e7e"),
    ("Sessions", "#c2a15a"),
    ("Projects", "#6d92b3"),
    ("Daily", "#7fa07f"),
    ("Skills", "#7d9ba0"),
    ("Knowledge", "#6f9ea3"),
    ("References", "#7a8aa8"),
    ("Templates", "#9b9b93"),
    ("Tech", "#b3826c"),
    ("Guide", "#6f9e86"),
    ("Requests", "#b39a5c"),
    ("Root", "#a8adb4"),
];

/// Color for a note's folder, falling back to `DEFAULT_COLOR`.
pub fn color_of(rel_path: &str) -> String {
    let f = folder_of(rel_path);
    FOLDER_COLORS
        .iter()
        .find(|(k, _)| *k == f)
        .map(|(_, v)| v.to_string())
        .unwrap_or_else(|| DEFAULT_COLOR.to_string())
}

// ---------------------------------------------------------------------------
// Store
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct MemoryStore {
    root: PathBuf,
    /// Parsed facts per note ([`NoteMeta`]), validated by (mtime, size) and pruned to the
    /// current walk; also the search index. Shared by [`MemoryStore::snapshot`] copies.
    link_cache: Arc<std::sync::Mutex<HashMap<PathBuf, LinkCacheEntry>>>,
    /// Directory listing cache: folder -> (mtime, len, entries). Valid only when the
    /// folder's mtime is older than `RACY_WINDOW` seconds, because a change that lands
    /// in the same timestamp tick as the listing would otherwise look unchanged.
    dir_cache: Arc<std::sync::Mutex<HashMap<PathBuf, DirListing>>>,
    /// Paths the current caller may see (`None` = the owner, everything). Set only for
    /// the length of one locked call by [`privacy::lock_as`].
    pub(crate) view: Option<std::sync::Arc<dyn privacy::PathView>>,
    /// Told about every rename / move / delete (keeps privacy rules on their paths).
    pub(crate) hook: Option<privacy::PathHook>,
}

struct LinkCacheEntry {
    mtime: Option<std::time::SystemTime>,
    len: u64,
    meta: Arc<NoteMeta>,
}

/// Cached listing of one folder: `(mtime, len, entries)`, entries as `(name, is_dir)` in
/// `read_dir` order (which is the walk order `WalkDir` produces).
type DirListing = (Option<std::time::SystemTime>, u64, Vec<(String, bool)>);

/// A folder whose mtime is this fresh is listed again on every walk (racy-clean rule).
const RACY_WINDOW: std::time::Duration = std::time::Duration::from_secs(2);

impl MemoryStore {
    pub fn new<P: AsRef<Path>>(root: P) -> Self {
        let root = root.as_ref().to_path_buf();
        Self {
            root,
            link_cache: Arc::new(std::sync::Mutex::new(HashMap::new())),
            dir_cache: Arc::new(std::sync::Mutex::new(HashMap::new())),
            view: None,
            hook: None,
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// A copy of this store for read-only work after the store lock is released:
    /// same vault, same caller view, same note cache. Long reads (the tree, a note
    /// view) then never wait for, or hold up, writes and agent calls.
    pub fn snapshot(&self) -> MemoryStore {
        self.clone()
    }

    /// Walk every note the current caller may see (see [`privacy`]), returning
    /// `(relative path, name without .md, full path)`.
    pub fn walk(&self) -> Vec<(String, String, PathBuf)> {
        let mut all = self.walk_all();
        if self.view.is_some() {
            all.retain(|(rel, _, _)| self.visible(rel));
        }
        all
    }

    /// Walk every note, hidden or not (index maintenance only; never shown to a caller),
    /// in filesystem walk order, which first-found tie-breaks (`get_hubs`) rely on.
    /// Folders unchanged for longer than the racy window come from `dir_cache`, so an
    /// idle folder is not listed again; recent changes are always re-read.
    fn walk_all(&self) -> Vec<(String, String, PathBuf)> {
        let mut out = Vec::new();
        let mut visited = HashSet::new();
        let mut cache = self.dir_cache.lock().unwrap_or_else(|e| e.into_inner());
        self.walk_dir(&self.root, &mut out, &mut cache, &mut visited);
        if cache.len() > visited.len() * 2 + 64 {
            cache.retain(|p, _| visited.contains(p));
        }
        out
    }

    fn walk_dir(
        &self,
        dir: &Path,
        out: &mut Vec<(String, String, PathBuf)>,
        cache: &mut HashMap<PathBuf, DirListing>,
        visited: &mut HashSet<PathBuf>,
    ) {
        visited.insert(dir.to_path_buf());
        let (mtime, len) = match fs::metadata(dir) {
            Ok(m) => (m.modified().ok(), m.len()),
            Err(_) => return,
        };
        let now = std::time::SystemTime::now();
        let fresh = mtime.is_some_and(|t| now.duration_since(t).is_ok_and(|age| age > RACY_WINDOW));
        let cached = fresh && matches!(cache.get(dir), Some((t, l, _)) if *t == mtime && *l == len);
        if !cached {
            let mut entries = Vec::new();
            if let Ok(rd) = fs::read_dir(dir) {
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().to_string();
                    if name.starts_with('.') {
                        continue;
                    }
                    let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
                    entries.push((name, is_dir));
                }
            }
            cache.insert(dir.to_path_buf(), (mtime, len, entries));
        }
        let entries = cache
            .get(dir)
            .map(|(_, _, e)| e.clone())
            .unwrap_or_default();
        for (name, is_dir) in entries {
            let full = dir.join(&name);
            if is_dir {
                self.walk_dir(&full, out, cache, visited);
            } else if name.ends_with(".md") {
                let rel = full
                    .strip_prefix(&self.root)
                    .unwrap_or(&full)
                    .to_string_lossy()
                    .replace('\\', "/");
                let stem = name.trim_end_matches(".md").to_string();
                out.push((rel, stem, full));
            }
        }
    }

    /// Every folder the current caller may see, empty ones included, as sorted
    /// vault-relative paths (the root itself is not listed). Dot folders (`.Trash`,
    /// `.git`, ...) and everything below them are skipped, and symlinks are not
    /// followed, the same as [`MemoryStore::walk`]. A hidden folder hides its whole
    /// subtree, even a visible-looking child.
    pub fn folders(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut it = WalkDir::new(&self.root)
            .follow_links(false)
            .min_depth(1)
            .into_iter();
        while let Some(entry) = it.next() {
            let Ok(entry) = entry else { continue };
            if !entry.file_type().is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy();
            let rel = entry
                .path()
                .strip_prefix(&self.root)
                .unwrap_or(entry.path())
                .to_string_lossy()
                .replace('\\', "/");
            if name.starts_with('.') || !self.visible(&rel) {
                it.skip_current_dir();
                continue;
            }
            out.push(rel);
        }
        out.sort();
        out
    }

    /// (relative path -> (modified time, size)) for every note, hidden or not: what tells
    /// notes Memora wrote from notes added outside it (see `memora_mcp::outside`).
    pub fn note_stats(&self) -> HashMap<String, (Option<std::time::SystemTime>, u64)> {
        let mut m = HashMap::new();
        for (rel, _n, fp) in self.walk_all() {
            if let Ok(md) = fs::metadata(&fp) {
                m.insert(rel, (md.modified().ok(), md.len()));
            }
        }
        m
    }

    /// (relative path -> mtime in epoch seconds) for every note.
    pub fn mtimes(&self) -> BTreeMap<String, f64> {
        let mut m = BTreeMap::new();
        for (rel, _n, fp) in self.walk() {
            if let Ok(md) = fs::metadata(&fp) {
                if let Ok(t) = md.modified() {
                    if let Ok(d) = t.duration_since(std::time::UNIX_EPOCH) {
                        m.insert(rel, d.as_secs_f64());
                    }
                }
            }
        }
        m
    }

    fn read(&self, p: &Path) -> Option<String> {
        fs::read_to_string(p).ok()
    }

    /// Parsed facts for every walked note (same order as `files`). Only notes whose
    /// mtime or size changed are parsed again, so outside edits show up on the next call.
    pub(crate) fn scan(&self, files: &[(String, String, PathBuf)]) -> Vec<Arc<NoteMeta>> {
        // `stat` every file before taking the cache lock, so concurrent readers
        // (snapshots, agent calls) only queue for the short bookkeeping below.
        let stats: Vec<(bool, Option<std::time::SystemTime>, u64)> = files
            .iter()
            .map(|(_, _, fp)| match fs::metadata(fp) {
                Ok(m) => (true, m.modified().ok(), m.len()),
                Err(_) => (false, None, 0),
            })
            .collect();
        let mut cache = self.link_cache.lock().unwrap_or_else(|e| e.into_inner());
        let mut fresh: HashMap<PathBuf, LinkCacheEntry> = HashMap::with_capacity(files.len());
        let mut out = Vec::with_capacity(files.len());
        for ((_, _, fp), &(exists, mtime, len)) in files.iter().zip(&stats) {
            let entry = match cache.remove(fp) {
                Some(e) if exists && e.mtime == mtime && e.len == len => e,
                _ => LinkCacheEntry {
                    mtime,
                    len,
                    meta: Arc::new(self.note_meta(&self.read(fp).unwrap_or_default())),
                },
            };
            out.push(entry.meta.clone());
            fresh.insert(fp.clone(), entry);
        }
        if self.restricted() {
            // A restricted walk skips hidden notes: keep their entries.
            cache.extend(fresh);
        } else {
            // The full walk: notes deleted on disk drop out.
            *cache = fresh;
        }
        out
    }

    /// Re-read and re-parse notes this server just wrote, created or removed (full
    /// paths), leaving every other cache entry alone, instead of re-checking the
    /// whole vault. Always parsed again: a write can keep a note's size and land
    /// within the same mtime tick as the entry it replaces.
    pub(crate) fn refresh_notes(&self, files: &[&Path]) {
        let mut cache = self.link_cache.lock().unwrap_or_else(|e| e.into_inner());
        for fp in files {
            match fs::metadata(fp) {
                Ok(md) if md.is_file() => {
                    let meta = Arc::new(self.note_meta(&self.read(fp).unwrap_or_default()));
                    let entry = LinkCacheEntry {
                        mtime: md.modified().ok(),
                        len: md.len(),
                        meta,
                    };
                    cache.insert(fp.to_path_buf(), entry);
                }
                _ => {
                    cache.remove(*fp);
                }
            }
        }
    }

    /// Parse one note's content into a [`NoteMeta`].
    fn note_meta(&self, content: &str) -> NoteMeta {
        let (fm_text, _) = crate::vault::split_frontmatter(content);
        let mut fm = serde_json::Map::new();
        for (k, v) in crate::vault::parse_frontmatter(&fm_text) {
            fm.insert(k, v);
        }
        let mut body = content.to_string();
        if body.starts_with("---") {
            let parts: Vec<&str> = body.splitn(3, "---").collect();
            if parts.len() >= 3 {
                body = parts[2].to_string();
            }
        }
        if body.len() > 50000 {
            let mut cut = 50000;
            while !body.is_char_boundary(cut) {
                cut -= 1;
            }
            body.truncate(cut);
        }
        let lower = content.to_lowercase();
        let words = re_word()
            .find_iter(&lower)
            .map(|m| m.as_str().to_string())
            .collect();
        let todos = content
            .split('\n')
            .enumerate()
            .filter_map(|(i, line)| {
                let c = re_todo().captures(line)?;
                let text = c[2].trim();
                // `- [ ]` with nothing after it is not a task.
                (!text.is_empty())
                    .then(|| (i + 1, c[1].eq_ignore_ascii_case("x"), text.to_string()))
            })
            .collect();
        let tags = crate::vault::note_tags(content);
        NoteMeta {
            targets: self.link_targets(content),
            search_tags: tags.iter().map(|t| t.to_lowercase()).collect(),
            tags,
            fm: serde_json::Value::Object(fm),
            body_l: body.to_lowercase(),
            body,
            words,
            todos,
            title: crate::vault::content_title(content),
        }
    }

    /// Wikilink targets outside code and `{{...}}` placeholders (see
    /// [`crate::vault::link_scan_mask`]), the ones link rewriting updates.
    pub fn link_targets(&self, content: &str) -> Vec<String> {
        let masked = crate::vault::link_scan_mask(content);
        re_wikilink()
            .captures_iter(&masked)
            .filter_map(|cap| cap.get(1))
            // Part of the link was masked: it is no link.
            .filter(|m| content[m.range()] == masked[m.range()])
            .map(|m| m.as_str().to_string())
            // `![[photo.png]]` embeds an image; it is not a link to a note.
            .filter(|t| crate::vault::image_mime(t.trim()).is_none())
            .collect()
    }

    /// Normalize a link target: drop `.md` and keep only the basename.
    fn norm_target(raw: &str) -> String {
        let t = raw.rsplit('/').next().unwrap_or(raw).replace(".md", "");
        t.trim().to_string()
    }

    /// Resolved wikilinks between the notes the caller can see. See [`LinkIndex`]
    /// for what counts as a link.
    pub fn link_index(&self) -> LinkIndex {
        let files = self.walk();
        let metas = self.scan(&files);
        self.link_index_of(&files, &metas)
    }

    pub(crate) fn link_index_of(
        &self,
        files: &[(String, String, PathBuf)],
        metas: &[Arc<NoteMeta>],
    ) -> LinkIndex {
        let mut idx = LinkIndex::default();
        for (rel, name, _) in files {
            idx.paths.insert(rel.clone(), name.clone());
        }
        // The resolver the renderer opens links with: a path-qualified target must
        // match that path, a bare name prefers the linking note's own folder.
        let resolver = crate::vault::LinkIndex::new(files.iter().map(|(rel, _, _)| rel.clone()));
        for ((rel, _, _), meta) in files.iter().zip(metas) {
            idx.out.entry(rel.clone()).or_default();
            let dir = rel.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
            for raw in &meta.targets {
                let target = raw.split('#').next().unwrap_or("").trim();
                if Self::norm_target(target).is_empty() {
                    continue;
                }
                match resolver.resolve(target, dir) {
                    Some(t) if t == *rel => {}
                    Some(t) => {
                        for k in [rel, &t] {
                            if !idx.first_seen.contains_key(k) {
                                idx.first_seen.insert(k.clone(), idx.first_seen.len());
                            }
                        }
                        idx.incoming
                            .entry(t.clone())
                            .or_default()
                            .insert(rel.clone());
                        idx.out.entry(rel.clone()).or_default().insert(t);
                    }
                    None => {
                        idx.broken
                            .entry(rel.clone())
                            .or_default()
                            .insert(Self::norm_target(target));
                    }
                }
            }
        }
        idx
    }

    /// `links` counts unique resolved links between two different notes (A->B once,
    /// see [`LinkIndex`]).
    pub fn stats(&self) -> Stats {
        let files = self.walk();
        let idx = self.link_index();
        let folders: BTreeSet<String> = files.iter().map(|(rel, _, _)| folder_of(rel)).collect();
        Stats {
            notes: files.len(),
            links: idx.link_count(),
            folders: folders.len(),
        }
    }

    /// Notes grouped by folder; each folder is sorted by mtime descending.
    pub fn tree(&self) -> BTreeMap<String, Vec<NoteRef>> {
        self.tree_of(&self.walk(), None)
    }

    /// [`Self::tree`] with each note's display `title` (from the parse cache).
    pub fn titled_tree(&self) -> BTreeMap<String, Vec<NoteRef>> {
        let files = self.walk();
        let metas = self.scan(&files);
        self.tree_of(&files, Some(&metas))
    }

    fn tree_of(
        &self,
        files: &[(String, String, PathBuf)],
        metas: Option<&[Arc<NoteMeta>]>,
    ) -> BTreeMap<String, Vec<NoteRef>> {
        let mut t: BTreeMap<String, Vec<NoteRef>> = BTreeMap::new();
        for (i, (rel, name, fp)) in files.iter().enumerate() {
            let mtime = fs::metadata(fp)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let title = match metas.and_then(|m| m.get(i)) {
                Some(m) => m
                    .title
                    .clone()
                    .unwrap_or_else(|| crate::vault::stem_title(name)),
                None => String::new(),
            };
            let board = metas
                .and_then(|m| m.get(i))
                .is_some_and(|m| m.fm.get(crate::vault::kanban::BOARD_KEY).is_some());
            let fld = folder_of(rel);
            t.entry(fld.clone()).or_default().push(NoteRef {
                path: rel.clone(),
                name: name.clone(),
                folder: fld,
                mtime,
                title,
                board,
            });
        }
        for v in t.values_mut() {
            v.sort_by_key(|b| std::cmp::Reverse(b.mtime));
        }
        t
    }

    /// One node per note; one edge per resolved link (see [`LinkIndex`]). A node's
    /// `degree` is its number of distinct linked notes, in either direction.
    pub fn graph(&self) -> Graph {
        let files = self.walk();
        let metas = self.scan(&files);
        let idx = self.link_index_of(&files, &metas);
        let nodes = files
            .iter()
            .zip(&metas)
            .map(|((rel, name, _), meta)| GraphNode {
                id: name.clone(),
                path: rel.clone(),
                folder: folder_of(rel),
                color: DEFAULT_COLOR.to_string(),
                degree: idx.degree(rel),
                tags: meta.tags.clone(),
            })
            .collect();
        let links = idx
            .out
            .iter()
            .flat_map(|(s, ts)| {
                ts.iter().map(move |t| GraphLink {
                    source: s.clone(),
                    target: t.clone(),
                })
            })
            .collect();
        Graph { nodes, links }
    }

    /// Wikilinks that point at a note that does not exist.
    pub fn broken_links(&self, only: Option<&str>) -> Vec<BrokenLink> {
        let files = self.walk();
        // Resolved like the renderer and the link index resolve them.
        let resolver = crate::vault::LinkIndex::new(files.iter().map(|(rel, _, _)| rel.clone()));
        let mut out = Vec::new();
        for (rel, name, fp) in &files {
            if let Some(o) = only {
                if rel != o {
                    continue;
                }
            }
            let c = self.read(fp).unwrap_or_default();
            let mut seen: BTreeSet<String> = BTreeSet::new();
            for raw in self.link_targets(&c) {
                let tgt = Self::norm_target(&raw);
                let key = tgt.to_lowercase();
                if tgt.is_empty() || seen.contains(&key) {
                    continue;
                }
                seen.insert(key.clone());
                let dir = rel.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
                let target = raw.split('#').next().unwrap_or("").trim();
                if target.is_empty() || resolver.resolve(target, dir).is_some() {
                    continue;
                }
                out.push(BrokenLink {
                    source: name.clone(),
                    source_path: rel.clone(),
                    target: tgt,
                });
            }
        }
        out
    }

    // -----------------------------------------------------------------------
    // Search - word-based matching (phrase, -hits, -name_hits, len(name))
    // -----------------------------------------------------------------------

    /// Case-insensitive infix matching, ranked by (phrase, -hits, -name_hits, len(name)).
    ///
    /// Each distinct query word counts once. A query with no word characters at all
    /// (`.*[(`, an emoji) is matched literally. Snippets are HTML-escaped text with the
    /// first match wrapped in `<b>...</b>`, the only markup they contain.
    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchHit> {
        let q = query.trim().to_lowercase();
        if q.is_empty() || limit == 0 {
            return Vec::new();
        }
        // tag:foo / #foo -> tag filter
        static TAG_RE: OnceLock<Regex> = OnceLock::new();
        let tag_re = cached(&TAG_RE, || Regex::new(r"(?:tag:|#)([\w/-]+)").unwrap());
        let tag_filters: Vec<String> = tag_re
            .captures_iter(&q)
            .map(|c| c.get(1).unwrap().as_str().to_string())
            .collect();
        let q_stripped = tag_re.replace_all(&q, " ").trim().to_string();

        static WORD_RE: OnceLock<Regex> = OnceLock::new();
        let word_re = cached(&WORD_RE, || Regex::new(r"[^\w/-]+").unwrap());
        let mut words: Vec<String> = Vec::new();
        for w in word_re.split(&q_stripped).filter(|w| !w.is_empty()) {
            if !words.iter().any(|x| x == w) {
                words.push(w.to_string());
            }
        }
        if words.is_empty() && !q_stripped.is_empty() {
            // Only symbols: look for the text itself.
            words.push(q_stripped.clone());
        }

        if words.is_empty() && tag_filters.is_empty() {
            return Vec::new();
        }

        let files = self.walk();
        let metas = self.scan(&files);
        let mut scored: Vec<((u8, i64, i64, usize), SearchHit)> = Vec::new();

        for ((rel, name, _), d) in files.iter().zip(&metas) {
            if !tag_filters.is_empty() {
                if !tag_filters.iter().all(|t| d.search_tags.contains(t)) {
                    continue;
                }
                if words.is_empty() {
                    scored.push((
                        (1, 0, 0, name.len()),
                        SearchHit {
                            path: rel.clone(),
                            name: name.clone(),
                            folder: folder_of(rel),
                            score: 1,
                            snippet: html_escape(&format!("#{}", tag_filters.join(" #"))),
                        },
                    ));
                    continue;
                }
            }

            let name_l = name.to_lowercase();
            let body_l = &d.body_l;
            let mut hits = 0usize;
            let mut name_hits = 0usize;
            let mut first: Option<&str> = None;
            for w in &words {
                let in_n = name_l.contains(w.as_str());
                let in_b = body_l.contains(w.as_str());
                if in_n || in_b {
                    hits += 1;
                    if in_n {
                        name_hits += 1;
                    }
                    if first.is_none() && in_b {
                        first = Some(w);
                    }
                }
            }
            if hits == 0 {
                continue;
            }
            let phrase = name_l.contains(&q_stripped) || body_l.contains(&q_stripped);
            let snippet = first
                .and_then(|f| snippet_of(&d.body, body_l, f))
                .unwrap_or_default();
            let rank = (
                if phrase { 0u8 } else { 1u8 },
                -(hits as i64),
                -(name_hits as i64),
                name.len(),
            );
            scored.push((
                rank,
                SearchHit {
                    path: rel.clone(),
                    name: name.clone(),
                    folder: folder_of(rel),
                    score: hits,
                    snippet,
                },
            ));
        }

        scored.sort_by_key(|x| x.0);
        scored.into_iter().take(limit).map(|(_, h)| h).collect()
    }

    /// Refresh the in-memory index of every note (hidden ones too) and return its size.
    /// Only a warm-up: every read refreshes the index itself.
    pub fn reindex(&self) -> anyhow::Result<usize> {
        let files = self.walk_all();
        let metas = self.scan(&files);
        // Remove the obsolete on-disk search index.
        for f in [".fts.db", ".fts.db-wal", ".fts.db-shm"] {
            let p = self.root.join(f);
            if p.is_file() {
                let _ = fs::remove_file(p);
            }
        }
        Ok(metas.len())
    }
}

/// Everything the read-only tools need from one note, parsed once per (mtime, size).
pub(crate) struct NoteMeta {
    /// Raw wikilink targets, in order (see [`MemoryStore::link_targets`]).
    pub targets: Vec<String>,
    /// Inline `#tags` + frontmatter `tags`, as the note view reports them.
    pub tags: Vec<String>,
    /// `tags`, lowercased (search and query filters ignore case).
    pub search_tags: BTreeSet<String>,
    /// Frontmatter as a JSON object.
    pub fm: serde_json::Value,
    /// Body without frontmatter (first 50000 bytes), and its lowercase form.
    pub body: String,
    pub body_l: String,
    /// Lowercase words of 4+ letters or digits (similarity).
    pub words: BTreeSet<String>,
    /// Checklist items: `(line, done, text)`.
    pub todos: Vec<(usize, bool, String)>,
    /// Frontmatter `title`, else the first heading ([`crate::vault::content_title`]).
    pub title: Option<String>,
}

/// Wikilinks between notes, as every graph tool counts them: a `[[target]]` resolving
/// (like the renderer opens it: a path-qualified target by path, a bare name from the
/// linking note's folder first) to another note, once per pair and direction. Notes are
/// keyed by vault-relative path, so same-named notes in different folders stay apart.
/// Unresolved targets are `broken`; degree = distinct notes linked to or from.
#[derive(Debug, Default)]
pub struct LinkIndex {
    /// Relative path -> note name.
    pub paths: BTreeMap<String, String>,
    /// Relative path -> paths of the notes it links to.
    pub out: BTreeMap<String, BTreeSet<String>>,
    /// Relative path -> paths of the notes linking to it.
    pub incoming: BTreeMap<String, BTreeSet<String>>,
    /// Relative path -> link targets (names) that resolve to no note.
    pub broken: BTreeMap<String, BTreeSet<String>>,
    /// Order in which notes first took part in a link while walking (tie-breaks).
    pub first_seen: BTreeMap<String, usize>,
}

impl LinkIndex {
    /// Distinct notes (paths) linked to or from the note at `rel`.
    pub fn neighbors(&self, rel: &str) -> BTreeSet<String> {
        let mut s = self.out.get(rel).cloned().unwrap_or_default();
        if let Some(i) = self.incoming.get(rel) {
            s.extend(i.iter().cloned());
        }
        s
    }

    pub fn degree(&self, rel: &str) -> usize {
        self.neighbors(rel).len()
    }

    /// The note name of `rel` (its file stem when unknown).
    pub fn name_of(&self, rel: &str) -> String {
        self.paths.get(rel).cloned().unwrap_or_else(|| {
            let base = rel.rsplit('/').next().unwrap_or(rel);
            base.strip_suffix(".md").unwrap_or(base).to_string()
        })
    }

    /// Total number of links.
    pub fn link_count(&self) -> usize {
        self.out.values().map(|s| s.len()).sum()
    }
}

/// `body` around the first occurrence of `word` (lowercase) in `body_l`, escaped,
/// with the match in `<b>`.
fn snippet_of(body: &str, body_l: &str, word: &str) -> Option<String> {
    let pos = body_l.find(word)?;
    // Lowercasing can change byte lengths, so a position in `body_l` is only
    // approximately one in `body`: clamp and move to character boundaries.
    let mut start = pos.saturating_sub(40).min(body.len());
    while start > 0 && !body.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = (pos + word.len() + 40).min(body.len());
    while end < body.len() && !body.is_char_boundary(end) {
        end += 1;
    }
    let frag = &body[start..end];
    let i = frag.to_lowercase().find(word).unwrap_or(0);
    let mut hi = i.min(frag.len());
    while hi < frag.len() && !frag.is_char_boundary(hi) {
        hi += 1;
    }
    let mut he = (i + word.len()).min(frag.len());
    while he < frag.len() && !frag.is_char_boundary(he) {
        he += 1;
    }
    Some(format!(
        "{}{}<b>{}</b>{}{}",
        if start > 0 { "…" } else { "" },
        html_escape(&frag[..hi]),
        html_escape(&frag[hi..he]),
        html_escape(&frag[he..]),
        if end < body.len() { "…" } else { "" }
    ))
}

/// Escape text for HTML (`& < > " '`).
pub fn html_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            c => o.push(c),
        }
    }
    o
}

/// Minimal MD5 (RFC 1321), a content fingerprint.
pub fn md5_hex(data: &[u8]) -> u128 {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5,
        9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10,
        15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    let mut msg = data.to_vec();
    let bitlen = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bitlen.to_le_bytes());

    let (mut a0, mut b0, mut c0, mut d0) =
        (0x67452301u32, 0xefcdab89u32, 0x98badcfeu32, 0x10325476u32);

    for chunk in msg.chunks(64) {
        let mut m = [0u32; 16];
        for (i, w) in chunk.chunks(4).enumerate() {
            m[i] = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f2 = f
                .wrapping_add(a)
                .wrapping_add(
                    [
                        0xd76aa478u32,
                        0xe8c7b756,
                        0x242070db,
                        0xc1bdceee,
                        0xf57c0faf,
                        0x4787c62a,
                        0xa8304613,
                        0xfd469501,
                        0x698098d8,
                        0x8b44f7af,
                        0xffff5bb1,
                        0x895cd7be,
                        0x6b901122,
                        0xfd987193,
                        0xa679438e,
                        0x49b40821,
                        0xf61e2562,
                        0xc040b340,
                        0x265e5a51,
                        0xe9b6c7aa,
                        0xd62f105d,
                        0x02441453,
                        0xd8a1e681,
                        0xe7d3fbc8,
                        0x21e1cde6,
                        0xc33707d6,
                        0xf4d50d87,
                        0x455a14ed,
                        0xa9e3e905,
                        0xfcefa3f8,
                        0x676f02d9,
                        0x8d2a4c8a,
                        0xfffa3942,
                        0x8771f681,
                        0x6d9d6122,
                        0xfde5380c,
                        0xa4beea44,
                        0x4bdecfa9,
                        0xf6bb4b60,
                        0xbebfbc70,
                        0x289b7ec6,
                        0xeaa127fa,
                        0xd4ef3085,
                        0x04881d05,
                        0xd9d4d039,
                        0xe6db99e5,
                        0x1fa27cf8,
                        0xc4ac5665,
                        0xf4292244,
                        0x432aff97,
                        0xab9423a7,
                        0xfc93a039,
                        0x655b59c3,
                        0x8f0ccc92,
                        0xffeff47d,
                        0x85845dd1,
                        0x6fa87e4f,
                        0xfe2ce6e0,
                        0xa3014314,
                        0x4e0811a1,
                        0xf7537e82,
                        0xbd3af235,
                        0x2ad7d2bb,
                        0xeb86d391,
                    ][i],
                )
                .wrapping_add(m[g]);
            let tmp = d;
            d = c;
            c = b;
            b = b.wrapping_add(f2.rotate_left(S[i]));
            a = tmp;
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    out[..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..].copy_from_slice(&d0.to_le_bytes());
    u128::from_le_bytes(out)
}

#[cfg(test)]
mod resource_tests {
    use super::*;

    fn tmp_vault(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "memora-core-{tag}-{}-{}",
            std::process::id(),
            std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos()
        ));
        fs::create_dir_all(d.join("Projects")).unwrap();
        d
    }

    #[test]
    fn same_names_resolve_deterministically() {
        let d = tmp_vault("dupes");
        fs::create_dir_all(d.join("Ideas")).unwrap();
        fs::write(d.join("Projects/Plan.md"), "p").unwrap();
        fs::write(d.join("Ideas/Plan.md"), "i").unwrap();
        let s = MemoryStore::new(&d);
        assert_eq!(
            s.resolve_wikilink_from("Plan", "Ideas").as_deref(),
            Some("Ideas/Plan.md")
        );
        assert_eq!(
            s.resolve_wikilink_from("Plan", "Projects").as_deref(),
            Some("Projects/Plan.md")
        );
        assert_eq!(
            s.resolve_wikilink_from("Ideas/Plan", "Projects").as_deref(),
            Some("Ideas/Plan.md")
        );
        assert_eq!(s.resolve_wikilink_from("Nowhere/Plan", "").as_deref(), None);
        // From elsewhere: the same answer every time (alphabetical at equal depth).
        assert_eq!(s.resolve_wikilink("Plan").as_deref(), Some("Ideas/Plan.md"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn folders_lists_empty_and_deep_folders_but_not_dot_or_hidden_ones() {
        struct View;
        impl crate::privacy::PathView for View {
            fn visible(&self, rel: &str) -> bool {
                let l = rel.to_lowercase();
                !(l == "private" || l.starts_with("private/"))
            }
            fn mentions_hidden(&self, _text: &str) -> bool {
                false
            }
        }
        let d = tmp_vault("folders");
        for dir in [
            "Projects/2027/Q1/Empty",
            "Projects/Web",
            "Private/Inner",
            ".Trash/Old",
            ".git/objects",
            "Projects/.cache/x",
        ] {
            fs::create_dir_all(d.join(dir)).unwrap();
        }
        fs::write(d.join("Projects/Web/a.md"), "a").unwrap();
        fs::write(d.join("Private/Inner/s.md"), "s").unwrap();
        let mut s = MemoryStore::new(&d);
        let owner = [
            "Private",
            "Private/Inner",
            "Projects",
            "Projects/2027",
            "Projects/2027/Q1",
            "Projects/2027/Q1/Empty",
            "Projects/Web",
        ];
        assert_eq!(s.folders(), owner);
        s.view = Some(Arc::new(View));
        assert_eq!(s.folders(), owner[2..], "hidden subtree skipped for agents");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn note_paths_stay_in_the_vault() {
        let d = tmp_vault("paths");
        let s = MemoryStore::new(&d);
        assert!(s.resolve("Projects/a.md").is_ok());
        assert!(
            s.resolve(".Trash/a.md").is_ok(),
            "the trash stays addressable"
        );
        for bad in [
            "../x.md",
            "Projects/../../x.md",
            ".locks.json",
            "Projects/.git/config",
            ".events.jsonl",
            "a\u{0}b.md",
        ] {
            assert!(s.resolve(bad).is_err(), "{bad} must be refused");
        }
        #[cfg(unix)]
        {
            let out = std::env::temp_dir().join(format!("memora-core-out-{}", std::process::id()));
            fs::create_dir_all(&out).unwrap();
            std::os::unix::fs::symlink(&out, d.join("Projects/link")).unwrap();
            assert!(
                s.resolve("Projects/link/x.md").is_err(),
                "a symlink out of the vault is refused"
            );
            let _ = fs::remove_dir_all(&out);
            // A symlink that stays inside the vault but reaches the store's own
            // dot files (git config: a write there can run commands on the next
            // commit) is refused like the typed dot path.
            fs::create_dir_all(d.join(".git")).unwrap();
            fs::write(d.join(".git/config"), "[core]\n").unwrap();
            std::os::unix::fs::symlink(d.join(".git/config"), d.join("Projects/cfg.md")).unwrap();
            std::os::unix::fs::symlink(d.join(".git"), d.join("Projects/g")).unwrap();
            std::os::unix::fs::symlink(d.join(".git/h.png"), d.join("Projects/h.png")).unwrap();
            fs::write(d.join(".git/h.png"), b"\x89PNG\r\n\x1a\n").unwrap();
            for bad in ["Projects/cfg.md", "Projects/g/config", "Projects/g/new.md"] {
                assert!(
                    s.resolve(bad).is_err(),
                    "{bad} reaches .git and must be refused"
                );
            }
            assert!(s.read_note_impl("Projects/cfg.md").is_err());
            assert!(s.vault_image_file("Projects/h.png").is_err());
            assert_eq!(
                fs::read_to_string(d.join(".git/config")).unwrap(),
                "[core]\n"
            );
        }
        let _ = fs::remove_dir_all(&d);
    }

    /// Another spelling of a locked note (`./`, `//`, a leading `/`, a symlink)
    /// opens the same file, so it must meet the same lock.
    #[test]
    fn locks_cannot_be_dodged_by_respelling_the_path() {
        let d = tmp_vault("lockspell");
        fs::write(d.join("Projects/a.md"), "x").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(d.join("Projects/a.md"), d.join("Projects/alias.md")).unwrap();
        let s = MemoryStore::new(&d);
        s.lock_node_impl("Projects/a.md", "k_a", "A", 300).unwrap();
        let mut spellings = vec![
            "Projects/a.md",
            "Projects/./a.md",
            "Projects//a.md",
            "/Projects/a.md",
            "./Projects/a.md",
            "Projects/a",
        ];
        if cfg!(unix) {
            spellings.push("Projects/alias.md");
        }
        for p in spellings {
            assert!(
                s.lock_conflict(&[p.to_string()], &[], "k_b", "B").is_some(),
                "{p} slipped past the lock"
            );
        }
        assert!(s
            .lock_conflict(&["Projects/a.md".into()], &[], "k_a", "A")
            .is_none());
        let _ = fs::remove_dir_all(&d);
    }

    /// A short find with a long replacement multiplies across matches; past the
    /// size bound it is refused before anything is built, dry run included.
    #[test]
    fn replacements_cannot_blow_up_memory() {
        let d = tmp_vault("blowup");
        let body = "a".repeat(200);
        fs::write(d.join("Projects/n.md"), &body).unwrap();
        let s = MemoryStore::new(&d);
        let big = "x".repeat(200 * 1024);
        for dry in [true, false] {
            let e = s
                .bulk_replace_impl("a", &big, None, false, dry)
                .unwrap_err();
            assert!(e.0.contains("larger than"), "{e:?}");
            let e = s.bulk_replace_impl("a", "$0$0$0$0", None, true, dry);
            assert!(e.is_ok(), "{e:?}");
            let e = s
                .bulk_replace_impl("(a)", &format!("{big}$1"), None, true, dry)
                .unwrap_err();
            assert!(e.0.contains("larger than"), "{e:?}");
        }
        assert_eq!(
            fs::read_to_string(d.join("Projects/n.md")).unwrap(),
            "aaaa".repeat(200)
        );
        // Repeated patch replaces would double the note each time.
        fs::write(d.join("Projects/p.md"), "ab").unwrap();
        let ops: Vec<serde_json::Value> = (0..40)
            .map(|_| serde_json::json!({"op": "replace", "find": "a", "with": "aa"}))
            .collect();
        let e = s.patch_memory_impl("Projects/p.md", &ops).unwrap_err();
        assert!(e.0.contains("larger than"), "{e:?}");
        assert_eq!(fs::read_to_string(d.join("Projects/p.md")).unwrap(), "ab");
        let _ = fs::remove_dir_all(&d);
    }

    /// The store's own files (locks, folder looks, actor names, trash index)
    /// are written owner-only, and a wider existing mode is tightened.
    #[cfg(unix)]
    #[test]
    fn store_dot_files_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmp_vault("dotmode");
        fs::write(d.join("Projects/a.md"), "x").unwrap();
        fs::write(d.join("Projects/b.md"), "x").unwrap();
        fs::write(d.join(".locks.json"), "{}").unwrap();
        fs::set_permissions(d.join(".locks.json"), fs::Permissions::from_mode(0o644)).unwrap();
        let s = MemoryStore::new(&d);
        s.lock_node_impl("Projects/a.md", "k_a", "A", 300).unwrap();
        s.set_folder_meta_impl("Projects", Some("#12ab9f"), None, None)
            .unwrap();
        s.set_actor_alias("k_a", "Alpha").unwrap();
        s.soft_delete_impl("Projects/b.md").unwrap();
        for f in [
            ".locks.json",
            ".folders.json",
            ".actors.json",
            ".Trash/.index.json",
        ] {
            let mode = fs::metadata(d.join(f)).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "{f}");
        }
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn deleted_notes_leave_the_search_index() {
        let d = tmp_vault("ghost");
        fs::write(d.join("Projects/keep.md"), "zebra keep").unwrap();
        fs::write(d.join("Projects/gone.md"), "zebra gone").unwrap();
        let s = MemoryStore::new(&d);
        s.reindex().unwrap();
        assert_eq!(s.search("zebra", 10).len(), 2);
        s.delete_impl("Projects/gone.md").unwrap();
        let hits = s.search("zebra", 10);
        assert_eq!(hits.len(), 1, "deleted note still found");
        // A whole folder going away clears its rows too.
        s.delete_folder_impl("Projects").unwrap();
        fs::remove_file(d.join("keep.md")).unwrap();
        s.reindex().unwrap();
        assert!(s.search("zebra", 10).is_empty());
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn folder_rename_move_and_meta() {
        let d = tmp_vault("fold");
        fs::create_dir_all(d.join("A/B/C")).unwrap();
        fs::write(d.join("A/B/C/n.md"), "deep").unwrap();
        fs::write(d.join("A/x.md"), "x").unwrap();
        let s = MemoryStore::new(&d);
        // Metadata needs an existing folder.
        assert!(s
            .set_folder_meta_impl("Nope", Some("#ff0000"), None, None)
            .is_err());
        s.set_folder_meta_impl("A/B", Some("#12AB34"), Some("flask"), None)
            .unwrap();
        assert!(s
            .set_folder_meta_impl("A/B", Some("red"), None, None)
            .is_err());
        // Sub folders inherit the nearest parent's color.
        assert_eq!(
            s.get_folder_meta_impl(Some("A/B/C")).unwrap()["inherited"]["color"],
            "#12ab34"
        );
        let r = s.rename_folder_impl("A/B", "Bee").unwrap();
        assert_eq!(r["to"], "A/Bee");
        assert_eq!(
            s.get_folder_meta_impl(Some("A/Bee")).unwrap()["icon"],
            "flask"
        );
        assert!(d.join("A/Bee/C/n.md").is_file());
        s.move_folder_impl("A/Bee", "").unwrap();
        assert!(d.join("Bee/C/n.md").is_file());
        assert_eq!(
            s.get_folder_meta_impl(Some("Bee")).unwrap()["color"],
            "#12ab34"
        );
        assert!(s.move_folder_impl("Bee", "Bee/C").is_err(), "into itself");
        s.move_folder_contents_impl("Bee", "A").unwrap();
        assert!(d.join("A/C/n.md").is_file() && !d.join("Bee").exists());
        // Clearing every field drops the entry.
        s.set_folder_meta_impl("A", Some("#000000"), None, None)
            .unwrap();
        s.set_folder_meta_impl("A", Some(""), None, None).unwrap();
        assert!(s.get_folder_meta_impl(None).unwrap().get("A").is_none());
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn graph_nodes_carry_tags_and_follow_edits() {
        let d = tmp_vault("tags");
        fs::write(
            d.join("a.md"),
            "---\ntags: [alpha, \"#beta\"]\n---\nbody #gamma #alpha\n",
        )
        .unwrap();
        fs::write(d.join("Projects/b.md"), "no tags [[a]]").unwrap();
        let s = MemoryStore::new(&d);
        let tags_of = |s: &MemoryStore, id: &str| {
            s.graph()
                .nodes
                .into_iter()
                .find(|n| n.id == id)
                .unwrap()
                .tags
        };
        let a = tags_of(&s, "a");
        // Same tags as the note view (render_markdown).
        let (_, view_tags, _) =
            crate::vault::render_markdown(&fs::read_to_string(d.join("a.md")).unwrap(), &|_| None);
        assert_eq!(a, view_tags);
        assert!(a.contains(&"gamma".to_string()) && a.contains(&"beta".to_string()));
        assert!(tags_of(&s, "b").is_empty());
        fs::write(d.join("Projects/b.md"), "now #tagged, still [[a]]").unwrap();
        assert_eq!(tags_of(&s, "b"), ["tagged"]);
        assert_eq!(
            s.node_payload("Projects/b.md")["tags"],
            serde_json::json!(["tagged"])
        );
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn link_cache_tracks_edits_and_deletions() {
        let d = tmp_vault("cache");
        fs::write(d.join("a.md"), "see [[b]] and [[c]]").unwrap();
        fs::write(d.join("Projects/b.md"), "back to [[a]]").unwrap();
        let s = MemoryStore::new(&d);
        let g = s.graph();
        assert_eq!(g.nodes.len(), 2);
        // a->b and b->a; the broken link to c does not count.
        assert_eq!(g.links.len(), 2);
        assert_eq!(s.stats().links, 2);
        assert_eq!(s.link_cache.lock().unwrap().len(), 2);

        // Edit (size changes) is picked up.
        fs::write(d.join("a.md"), "no links here any more, nothing else").unwrap();
        assert_eq!(s.stats().links, 1);
        // Deleted notes leave the cache.
        fs::remove_file(d.join("Projects/b.md")).unwrap();
        let g = s.graph();
        assert_eq!(g.nodes.len(), 1);
        assert!(g.links.is_empty());
        assert_eq!(s.link_cache.lock().unwrap().len(), 1);
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn dangling_symlinks_cannot_be_written_through() {
        let d = tmp_vault("dangle");
        #[cfg(unix)]
        {
            let target = d.with_extension("outside.md");
            std::os::unix::fs::symlink(&target, d.join("Projects/evil.md")).unwrap();
            let s = MemoryStore::new(&d);
            assert!(s.resolve("Projects/evil.md").is_err());
            assert!(s.create_impl("evil", "Projects", Some("x")).is_err());
            assert!(!target.exists());
        }
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn deleting_a_nested_folder_keeps_its_notes() {
        let d = tmp_vault("nested");
        fs::create_dir_all(d.join("A/B/C")).unwrap();
        fs::write(d.join("A/B/one.md"), "1").unwrap();
        fs::write(d.join("A/B/C/two.md"), "2").unwrap();
        fs::write(d.join("A/keep.md"), "k").unwrap();
        let s = MemoryStore::new(&d);
        s.set_folder_meta_impl("A/B/C", Some("#123456"), None, None)
            .unwrap();
        let r = s.delete_folder_impl("A/B/").unwrap();
        assert_eq!(r["moved"].as_array().unwrap().len(), 2, "{r}");
        // Up to the parent, keeping the sub folder below.
        assert!(d.join("A/one.md").is_file() && d.join("A/C/two.md").is_file());
        assert!(d.join("A/keep.md").is_file() && !d.join("A/B").exists());
        assert!(s.get_folder_meta_impl(None).unwrap().get("A/B/C").is_none());
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn restoring_from_trash_never_overwrites() {
        let d = tmp_vault("restore");
        fs::write(d.join("Projects/n.md"), "old").unwrap();
        let s = MemoryStore::new(&d);
        s.soft_delete_impl("Projects/n.md").unwrap();
        fs::write(d.join("Projects/n.md"), "new").unwrap();
        assert!(s.restore_trash_impl("n.md", "Projects").is_err());
        assert_eq!(fs::read_to_string(d.join("Projects/n.md")).unwrap(), "new");
        assert!(d.join(".Trash/n.md").is_file());
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn backlinks_match_whole_names() {
        let d = tmp_vault("back");
        fs::write(d.join("Projects/Plan.md"), "plan").unwrap();
        fs::write(d.join("a.md"), "see [[Planning]]").unwrap();
        fs::write(d.join("b.md"), "see [[Projects/plan#Goals|the plan]]").unwrap();
        fs::write(d.join("c.md"), "code `[[Plan]]` only").unwrap();
        let s = MemoryStore::new(&d);
        let v = s.read_note_impl("Projects/Plan.md").unwrap();
        let back: Vec<&str> = v["backlinks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["path"].as_str().unwrap())
            .collect();
        assert_eq!(back, ["b.md"]);
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn rename_tag_is_exact_and_refuses_empty_names() {
        let d = tmp_vault("retag");
        let src = "---\ntags: [old, other]\n---\n#old #old-thing #old/sub #older $x\n";
        fs::write(d.join("a.md"), src).unwrap();
        let s = MemoryStore::new(&d);
        assert!(s.rename_tag_impl("", "x").is_err());
        assert!(s.rename_tag_impl("old", " ").is_err());
        assert_eq!(fs::read_to_string(d.join("a.md")).unwrap(), src);
        // `$1` is not a valid tag.
        assert!(s.rename_tag_impl("old", "n$1").is_err());
        s.rename_tag_impl("#old", "n1").unwrap();
        assert_eq!(
            fs::read_to_string(d.join("a.md")).unwrap(),
            "---\ntags: [n1, other]\n---\n#n1 #old-thing #n1/sub #older $x\n"
        );
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn tag_writes_refuse_yaml_unsafe_tags() {
        let d = tmp_vault("tag-unsafe");
        let src = "---\ntitle: T\ntags: [a]\n---\nbody\n";
        fs::write(d.join("n.md"), src).unwrap();
        let s = MemoryStore::new(&d);
        for bad in [
            "ok\nstatus: hacked",
            "ok\n---\nbody",
            "[brack]",
            "b]",
            "tag:colon",
            "quo\"te",
            "x#hash",
            "has space",
            "a---b",
            "tab\tx",
        ] {
            assert!(s.add_tags_impl("n.md", bad).is_err(), "add {bad:?}");
            assert!(s.set_tags_impl("n.md", bad).is_err(), "set {bad:?}");
            let op = serde_json::json!({"op": "add_tag", "tag": bad});
            assert!(s.patch_memory_impl("n.md", &[op]).is_err(), "patch {bad:?}");
            s.rename_tag_impl("a", "z").ok();
            assert!(s.rename_tag_impl("z", bad).is_err(), "rename {bad:?}");
            s.rename_tag_impl("z", "a").unwrap();
        }
        for empty in ["", "  ", "#"] {
            let op = serde_json::json!({"op": "add_tag", "tag": empty});
            assert!(s.patch_memory_impl("n.md", &[op]).is_err(), "{empty:?}");
            let op = serde_json::json!({"op": "remove_tag", "tag": empty});
            assert!(s.patch_memory_impl("n.md", &[op]).is_err(), "{empty:?}");
        }
        assert_eq!(fs::read_to_string(d.join("n.md")).unwrap(), src);
        // A leading # is dropped; unicode letters, digits and - _ / . are fine.
        s.add_tags_impl("n.md", "#hash, kafé, v1.2, a_b/c-d")
            .unwrap();
        assert_eq!(
            fs::read_to_string(d.join("n.md")).unwrap(),
            "---\ntitle: T\ntags: [a, hash, kafé, v1.2, a_b/c-d]\n---\nbody\n"
        );
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn set_field_refuses_frontmatter_injection() {
        let d = tmp_vault("set-field");
        let src = "---\ntitle: T\n---\nbody\n";
        fs::write(d.join("n.md"), src).unwrap();
        let s = MemoryStore::new(&d);
        let bad = [
            serde_json::json!({"op": "set_field", "field": "status", "value": "x\nhacked: yes"}),
            serde_json::json!({"op": "set_field", "field": "status", "value": "x\r\n---\nbody"}),
            serde_json::json!({"op": "set_field", "field": "status", "value": "a --- b"}),
            serde_json::json!({"op": "set_field", "field": "a\nhacked", "value": "v"}),
            serde_json::json!({"op": "set_field", "field": "a: b", "value": "v"}),
            serde_json::json!({"op": "set_field", "field": "two words", "value": "v"}),
        ];
        for op in bad {
            assert!(
                s.patch_memory_impl("n.md", std::slice::from_ref(&op))
                    .is_err(),
                "{op}"
            );
        }
        assert_eq!(fs::read_to_string(d.join("n.md")).unwrap(), src);
        let ok = [
            serde_json::json!({"op": "set_field", "field": "due-date_2.x", "value": "2026-01-01: noon"}),
            serde_json::json!({"op": "set_field", "field": "n", "value": 3}),
        ];
        s.patch_memory_impl("n.md", &ok).unwrap();
        assert_eq!(
            fs::read_to_string(d.join("n.md")).unwrap(),
            "---\ntitle: T\ndue-date_2.x: 2026-01-01: noon\nn: 3\n---\nbody\n"
        );
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn patch_refuses_unknown_and_missing_op_keys() {
        let d = tmp_vault("patch-keys");
        fs::write(d.join("n.md"), "body\n").unwrap();
        let s = MemoryStore::new(&d);
        let e = s
            .patch_memory_impl(
                "n.md",
                &[serde_json::json!({"op": "append", "text": "x", "extra": 1})],
            )
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("op 1") && e.contains("`extra`") && e.contains("op, text"),
            "{e}"
        );
        for bad in [
            serde_json::json!({}),
            serde_json::json!("str"),
            serde_json::json!({"op": 3}),
        ] {
            let e = s.patch_memory_impl("n.md", &[bad]).unwrap_err().to_string();
            assert!(
                e.contains("op 1 has no `op`")
                    && e.contains("append, prepend, replace, set_field, add_tag, remove_tag"),
                "{e}"
            );
        }
        let ops = [
            serde_json::json!({"op": "append", "text": "x"}),
            serde_json::json!({"op": "bogus"}),
        ];
        let e = s.patch_memory_impl("n.md", &ops).unwrap_err().to_string();
        assert!(e.contains("op 2") && e.contains("`bogus`"), "{e}");
        assert_eq!(fs::read_to_string(d.join("n.md")).unwrap(), "body\n");
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn set_tags_replaces_exactly() {
        let d = tmp_vault("set-tags");
        fs::write(
            d.join("n.md"),
            "---\ntags: [[brack], old]\n---\nbody #inline\n",
        )
        .unwrap();
        let s = MemoryStore::new(&d);
        let v = s.set_tags_impl("n.md", "new, NEW, other").unwrap();
        assert_eq!(v["frontmatter_tags"], serde_json::json!(["new", "other"]));
        let v = s.set_tags_impl("n.md", "new").unwrap();
        assert_eq!(v["frontmatter_tags"], serde_json::json!(["new"]));
        assert_eq!(v["tags"], serde_json::json!(["inline", "new"]));
        let v = s.set_tags_impl("n.md", "").unwrap();
        assert_eq!(v["frontmatter_tags"], serde_json::json!([]));
        // No tags before and none asked: the note is not touched.
        fs::write(d.join("m.md"), "plain\n").unwrap();
        s.set_tags_impl("m.md", "").unwrap();
        assert_eq!(fs::read_to_string(d.join("m.md")).unwrap(), "plain\n");
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn tag_writes_ignore_case() {
        let d = tmp_vault("tag-case");
        fs::write(d.join("n.md"), "---\ntags: [alpha, Gamma]\n---\nbody\n").unwrap();
        fs::write(d.join("m.md"), "---\ntags: [Atlas, b]\n---\n#ATLAS here\n").unwrap();
        let s = MemoryStore::new(&d);
        let v = s.add_tags_impl("n.md", "ALPHA").unwrap();
        assert_eq!(v["frontmatter_tags"], serde_json::json!(["alpha", "Gamma"]));
        let v = s.remove_tags_impl("n.md", "gamma").unwrap();
        assert_eq!(v["frontmatter_tags"], serde_json::json!(["alpha"]));
        assert!(v.get("note").is_none(), "{v}");
        let r = s.rename_tag_impl("atlas", "b").unwrap();
        assert_eq!(r["notes"], serde_json::json!(["m.md"]));
        assert_eq!(
            fs::read_to_string(d.join("m.md")).unwrap(),
            "---\ntags: [b]\n---\n#b here\n"
        );
        // Changing only the case is a rename too.
        s.rename_tag_impl("ALPHA", "Alpha").unwrap();
        assert_eq!(
            fs::read_to_string(d.join("n.md")).unwrap(),
            "---\ntags: [Alpha]\n---\nbody\n"
        );
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn missing_tags_are_reported() {
        let d = tmp_vault("tag-missing");
        let src = "---\ntags: [a]\n---\nbody #inl\n";
        fs::write(d.join("n.md"), src).unwrap();
        let s = MemoryStore::new(&d);
        let v = s.remove_tags_impl("n.md", "nope, inl").unwrap();
        let note = v["note"].as_str().unwrap();
        assert!(note.contains("'nope' is not on this note"), "{note}");
        assert!(note.contains("'inl' is only an inline #tag"), "{note}");
        assert_eq!(fs::read_to_string(d.join("n.md")).unwrap(), src);
        let e = s.rename_tag_impl("nope", "x").unwrap_err().to_string();
        assert!(e.contains("tag 'nope' is not on any note"), "{e}");
        assert!(s.rename_tag_impl("a", "#a").is_err());
        // A note whose tags line lacks the tag is not rewritten.
        fs::write(d.join("m.md"), "---\ntags: [x,y]\n---\n").unwrap();
        s.rename_tag_impl("a", "b").unwrap();
        assert_eq!(
            fs::read_to_string(d.join("m.md")).unwrap(),
            "---\ntags: [x,y]\n---\n"
        );
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn string_form_tags_are_separate_tags() {
        let d = tmp_vault("tag-string");
        fs::write(d.join("n.md"), "---\ntags: \"solo, c#, Solo\"\n---\nbody\n").unwrap();
        fs::write(d.join("m.md"), "---\ntags: one\n---\nbody\n").unwrap();
        let s = MemoryStore::new(&d);
        let v = s.get_note_tags_impl("n.md").unwrap();
        assert_eq!(
            v["frontmatter_tags"],
            serde_json::json!(["solo", "c#", "Solo"])
        );
        assert_eq!(
            s.get_note_tags_impl("m.md").unwrap()["tags"],
            serde_json::json!(["one"])
        );
        s.add_tags_impl("n.md", "solo, new").unwrap();
        assert_eq!(
            fs::read_to_string(d.join("n.md")).unwrap(),
            "---\ntags: [solo, c#, new]\n---\nbody\n"
        );
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn ordinary_tags_round_trip_unchanged() {
        let d = tmp_vault("tag-roundtrip");
        let src = "---\ncreated: 2026-01-01\ntags: [tech, project/memora, v1.2]\nstatus: open\n---\n\n# T\n\nbody #inline\n";
        fs::write(d.join("n.md"), src).unwrap();
        let s = MemoryStore::new(&d);
        let v = s.get_note_tags_impl("n.md").unwrap();
        assert_eq!(
            v["frontmatter_tags"],
            serde_json::json!(["tech", "project/memora", "v1.2"])
        );
        s.add_tags_impl("n.md", "extra").unwrap();
        s.remove_tags_impl("n.md", "extra").unwrap();
        assert_eq!(fs::read_to_string(d.join("n.md")).unwrap(), src);
        s.set_tags_impl("n.md", "tech, project/memora, v1.2")
            .unwrap();
        assert_eq!(fs::read_to_string(d.join("n.md")).unwrap(), src);
        s.rename_tag_impl("tech", "tek").unwrap();
        s.rename_tag_impl("tek", "tech").unwrap();
        assert_eq!(fs::read_to_string(d.join("n.md")).unwrap(), src);
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn export_skips_hidden_folders() {
        let d = tmp_vault("export");
        fs::write(d.join("Projects/n.md"), "n").unwrap();
        fs::write(d.join("gone.md"), "g").unwrap();
        let s = MemoryStore::new(&d);
        s.soft_delete_impl("gone.md").unwrap();
        let zip = s.export_zip_impl(&[serde_json::json!("")]).unwrap();
        let names: Vec<String> = zip::ZipArchive::new(std::io::Cursor::new(zip))
            .unwrap()
            .file_names()
            .map(|n| n.unwrap().into_owned())
            .collect();
        assert_eq!(names, ["Projects/n.md"]);
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn wikilink_paths_are_not_reformatted() {
        let (h, _, _) = crate::vault::render_markdown("[[x]] and **b**", &|_| {
            Some("a**b**~~c~~.md".to_string())
        });
        assert!(h.contains(r#"data-path="a**b**~~c~~.md""#), "{h}");
        assert!(h.contains("<strong>b</strong>"), "{h}");
    }

    #[test]
    fn deleting_a_folder_spares_similarly_named_siblings() {
        let d = tmp_vault("sibling");
        fs::create_dir_all(d.join("Work/Plan/Sub")).unwrap();
        fs::create_dir_all(d.join("Work/Planning")).unwrap();
        fs::write(d.join("Work/Plan/a.md"), "a").unwrap();
        fs::write(d.join("Work/Plan/Sub/b.md"), "b").unwrap();
        fs::write(d.join("Work/Planning/c.md"), "c").unwrap();
        fs::write(d.join("Work/top.md"), "t").unwrap();
        let s = MemoryStore::new(&d);
        s.delete_folder_impl("Work/Plan").unwrap();
        assert!(d.join("Work/a.md").is_file() && d.join("Work/Sub/b.md").is_file());
        assert!(d.join("Work/Planning/c.md").is_file() && d.join("Work/top.md").is_file());
        // A top-level folder: every note at any depth survives under Root.
        s.delete_folder_impl("Work").unwrap();
        for n in ["a.md", "Sub/b.md", "Planning/c.md", "top.md"] {
            assert!(d.join(n).is_file(), "{n} lost");
        }
        assert!(!d.join("Work").exists());
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn patch_rejects_ops_missing_their_fields() {
        let d = tmp_vault("patch-guard");
        fs::write(d.join("n.md"), "keep this line\nand this\n").unwrap();
        let s = MemoryStore::new(&d);
        let bad = [
            serde_json::json!({"op": "replace", "find": "keep this line"}),
            serde_json::json!({"op": "replace", "find": "", "with": "x"}),
            serde_json::json!({"op": "replace", "find": "absent", "with": "x"}),
            serde_json::json!({"op": "append"}),
            serde_json::json!({"op": "add_tag"}),
            serde_json::json!({"op": "set_field", "value": "v"}),
        ];
        for op in bad {
            assert!(
                s.patch_memory_impl("n.md", std::slice::from_ref(&op))
                    .is_err(),
                "{op}"
            );
        }
        // A later bad op leaves the note untouched: ops apply all or none.
        let mixed = [
            serde_json::json!({"op": "append", "text": "added"}),
            serde_json::json!({"op": "replace", "find": "keep this line"}),
        ];
        assert!(s.patch_memory_impl("n.md", &mixed).is_err());
        assert_eq!(
            fs::read_to_string(d.join("n.md")).unwrap(),
            "keep this line\nand this\n"
        );
        // `with` and its alias `replace` both work; "" deletes on purpose.
        s.patch_memory_impl(
            "n.md",
            &[serde_json::json!({"op": "replace", "find": "keep", "with": "kept"})],
        )
        .unwrap();
        s.patch_memory_impl(
            "n.md",
            &[serde_json::json!({"op": "replace", "find": "and this", "replace": ""})],
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(d.join("n.md")).unwrap(),
            "kept this line\n\n"
        );
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn escaped_alias_pipe_is_not_part_of_the_link_target() {
        let d = tmp_vault("escaped-pipe");
        let s = MemoryStore::new(&d);
        assert_eq!(
            s.link_targets("| [[A/B\\|name]] | x |\n[[C|d]] [[E]]"),
            vec!["A/B".to_string(), "C".to_string(), "E".to_string()]
        );
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn patch_keeps_multiline_frontmatter() {
        let d = tmp_vault("patch");
        let src = "---\ntitle: T\ndescription: |\n  line one: still one\n  line two\naliases:\n  - x\n  - y\ntags:\n  - a\n  - b\n# note\n---\nbody\n";
        fs::write(d.join("n.md"), src).unwrap();
        let s = MemoryStore::new(&d);
        let ops = [
            serde_json::json!({"op": "set_field", "field": "status", "value": "open"}),
            serde_json::json!({"op": "add_tag", "tag": "c"}),
        ];
        s.patch_memory_impl("n.md", &ops).unwrap();
        assert_eq!(
            fs::read_to_string(d.join("n.md")).unwrap(),
            "---\ntitle: T\ndescription: |\n  line one: still one\n  line two\naliases:\n  - x\n  - y\ntags: [a, b, c]\n# note\nstatus: open\n---\nbody\n"
        );
        // Patching again does not grow blank lines.
        s.patch_memory_impl("n.md", &ops).unwrap();
        let after = fs::read_to_string(d.join("n.md")).unwrap();
        assert!(after.ends_with("status: open\n---\nbody\n"), "{after}");
        assert_eq!(
            s.get_note_tags_impl("n.md").unwrap()["frontmatter_tags"],
            serde_json::json!(["a", "b", "c"])
        );
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn folder_colors_are_six_digit_hex() {
        let d = tmp_vault("color");
        let s = MemoryStore::new(&d);
        for bad in ["#abc", "red", "#12345g", "123456", "#1234567", "url(x)"] {
            assert!(
                s.set_folder_meta_impl("Projects", Some(bad), None, None)
                    .is_err(),
                "{bad}"
            );
        }
        assert!(s
            .set_folder_meta_impl("Projects", Some("#A1b2C3"), None, None)
            .is_ok());
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn search_and_index_survive_multibyte_text() {
        let d = tmp_vault("utf8");
        // Lowercasing U+0130 grows it from 2 to 3 bytes.
        fs::write(d.join("a.md"), format!("{}zebra", "\u{130}".repeat(20))).unwrap();
        // A long note whose 50000th byte falls inside a character.
        fs::write(d.join("b.md"), format!("x{}", "\u{e9}".repeat(30000))).unwrap();
        let s = MemoryStore::new(&d);
        assert_eq!(s.reindex().unwrap(), 2);
        let hits = s.search("zebra", 10);
        assert_eq!(hits.len(), 1);
        assert!(hits[0].snippet.contains("zebra"), "{:?}", hits[0].snippet);
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn search_counts_terms_once_matches_symbols_and_escapes() {
        let d = tmp_vault("srch");
        fs::write(d.join("a.md"), "zebra and a regex .*[( here").unwrap();
        fs::write(d.join("b.md"), "launch 🚀 <script>alert(1)</script> zebra").unwrap();
        let s = MemoryStore::new(&d);
        let q = vec!["zebra"; 200].join(" ");
        let hits = s.search(&q, 10);
        assert_eq!(hits.len(), 2);
        assert!(hits.iter().all(|h| h.score == 1), "{hits:?}");
        assert_eq!(s.search(".*[(", 10)[0].path, "a.md");
        assert_eq!(s.search("🚀", 10)[0].path, "b.md");
        assert!(s.search("zebra", 0).is_empty());
        let snip = &s.search("alert", 10)[0].snippet;
        assert!(
            snip.contains("&lt;script&gt;<b>alert</b>(1)&lt;/script&gt;"),
            "{snip}"
        );
        assert!(!snip.contains("<script"), "{snip}");
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn subgraph_keeps_direction_both_ways_and_max_nodes() {
        let d = tmp_vault("sub");
        fs::write(d.join("A.md"), "[[B]]").unwrap();
        fs::write(d.join("B.md"), "[[A]]").unwrap();
        fs::write(d.join("F.md"), "[[A]]").unwrap();
        let s = MemoryStore::new(&d);
        let g = s.get_subgraph_impl("A", 1, 60).unwrap();
        let mut links: Vec<String> = g["links"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| {
                format!(
                    "{}->{}",
                    l["source"].as_str().unwrap(),
                    l["target"].as_str().unwrap()
                )
            })
            .collect();
        links.sort();
        assert_eq!(links, ["A.md->B.md", "B.md->A.md", "F.md->A.md"]);
        let g = s.get_subgraph_impl("A.md", 1, 2).unwrap();
        assert_eq!(g["nodes"].as_array().unwrap().len(), 2);
        assert_eq!(g["truncated"], true);
        let g = s.get_subgraph_impl("A", 1, 0).unwrap();
        assert!(g["nodes"].as_array().unwrap().is_empty());
        fs::remove_dir_all(&d).ok();
    }

    /// Issue #54: same-named notes in different folders are separate graph nodes;
    /// bare links resolve like the renderer opens them, qualified links exactly.
    #[test]
    fn same_named_notes_stay_apart_in_the_graph() {
        let d = tmp_vault("dupnames");
        for f in ["A", "B", "C"] {
            fs::create_dir_all(d.join(f)).unwrap();
        }
        fs::write(d.join("A/Index.md"), "[[Alpha]]").unwrap();
        fs::write(d.join("B/Index.md"), "[[Beta]]").unwrap();
        fs::write(d.join("C/Note.md"), "[[A/Index]]").unwrap();
        fs::write(d.join("Alpha.md"), "a").unwrap();
        fs::write(d.join("Beta.md"), "b").unwrap();
        let s = MemoryStore::new(&d);
        let b = s.link_stats_impl("B/Index.md").unwrap();
        assert_eq!(b["links_to_paths"], serde_json::json!(["Beta.md"]), "{b}");
        assert_eq!(b["incoming"], 0, "{b}");
        let a = s.link_stats_impl("A/Index.md").unwrap();
        assert_eq!(a["links_to_paths"], serde_json::json!(["Alpha.md"]), "{a}");
        assert_eq!(
            a["linked_from_paths"],
            serde_json::json!(["C/Note.md"]),
            "{a}"
        );
        assert_eq!(a["linked_from"], serde_json::json!(["Note"]), "{a}");
        assert_eq!(a["degree"], 2);
        // Backlinks in the note view agree.
        let back = |p: &str| s.read_note_impl(p).unwrap()["backlinks"].clone();
        assert_eq!(back("B/Index.md"), serde_json::json!([]));
        assert_eq!(
            back("A/Index.md"),
            serde_json::json!([{"path": "C/Note.md", "name": "Note"}])
        );
        // Both notes are nodes; edges are by path.
        let g = s.graph();
        let idx: Vec<&str> = g
            .nodes
            .iter()
            .filter(|n| n.id == "Index")
            .map(|n| n.path.as_str())
            .collect();
        assert_eq!(idx.len(), 2, "{idx:?}");
        let deg = |p: &str| g.nodes.iter().find(|n| n.path == p).unwrap().degree;
        assert_eq!((deg("A/Index.md"), deg("B/Index.md")), (2, 1));
        assert!(g.links.contains(&GraphLink {
            source: "C/Note.md".into(),
            target: "A/Index.md".into()
        }));
        assert!(!g.links.iter().any(|l| l.target == "B/Index.md"));
        // Navigation tools.
        let n = s.get_neighbors_impl("B/Index.md", 2).unwrap();
        assert_eq!(n.len(), 1, "{n:?}");
        assert_eq!(n[0]["path"], "Beta.md");
        let p = s.find_path_impl("C/Note.md", "Alpha").unwrap();
        assert_eq!(p["hops"], 2, "{p}");
        assert_eq!(p["path"][1]["path"], "A/Index.md");
        assert_eq!(
            s.find_path_impl("C/Note.md", "Beta").unwrap()["found"],
            false
        );
        let hubs = s.get_hubs_impl(1);
        assert_eq!(hubs[0]["path"], "A/Index.md");
        let sub = s.get_subgraph_impl("B/Index.md", 2, 60).unwrap();
        assert_eq!(sub["nodes"].as_array().unwrap().len(), 2, "{sub}");
        assert!(s.get_isolated_impl().is_empty());
        // A bare `[[Index]]` prefers the linking note's own folder.
        fs::write(d.join("B/Other.md"), "[[Index]]").unwrap();
        let b = s.link_stats_impl("B/Index.md").unwrap();
        assert_eq!(
            b["linked_from_paths"],
            serde_json::json!(["B/Other.md"]),
            "{b}"
        );
        let a = s.link_stats_impl("A/Index.md").unwrap();
        assert_eq!(
            a["linked_from_paths"],
            serde_json::json!(["C/Note.md"]),
            "{a}"
        );
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn link_stats_resolves_like_the_other_graph_tools() {
        let d = tmp_vault("ls");
        fs::write(d.join("Projects/A.md"), "[[B]] [[b]] [[A]] [[Gone]]").unwrap();
        fs::write(d.join("Projects/B.md"), "[[A]]").unwrap();
        let s = MemoryStore::new(&d);
        for p in ["Projects/A.md", "Projects/A", "A"] {
            let v = s.link_stats_impl(p).unwrap();
            assert_eq!(v["outgoing"], 1, "{p}: {v}");
            assert_eq!(v["incoming"], 1, "{p}: {v}");
            assert_eq!(v["unresolved"], serde_json::json!(["Gone"]));
        }
        assert!(s
            .link_stats_impl("Nope.md")
            .unwrap_err()
            .0
            .starts_with("not found"));
        assert!(s.link_stats_impl("").unwrap_err().0.contains("empty"));
        assert!(s.link_stats_impl("/etc/passwd").is_err());
        assert!(s
            .link_stats_impl("Projects")
            .unwrap_err()
            .0
            .contains("folder"));
        assert!(s
            .link_stats_impl("Projects/")
            .unwrap_err()
            .0
            .contains("folder"));
        assert!(s.link_stats_impl("../x").unwrap_err().0.contains("escapes"));
        let e = s.find_path_impl("Nope", "A").unwrap_err().0;
        assert_eq!(e, "source not found: Nope");
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn folder_filters_match_nested_folders() {
        let d = tmp_vault("qf");
        fs::create_dir_all(d.join("Projects/Atlas/Deep")).unwrap();
        fs::write(
            d.join("Projects/Atlas/Deep/x.md"),
            "---\ntags: [Big]\n---\n",
        )
        .unwrap();
        fs::write(d.join("Projects/y.md"), "y").unwrap();
        fs::write(d.join("top.md"), "t").unwrap();
        let s = MemoryStore::new(&d);
        let q = |f: &str| {
            s.query_memory_impl(Some(f), None, None, None, None, 50)
                .len()
        };
        assert_eq!(q("Projects/Atlas"), 1);
        assert_eq!(q("Projects/"), 2);
        assert_eq!(q("Projects/At"), 0, "prefix of a name is not a folder");
        assert_eq!(q("Root"), 1);
        assert_eq!(
            s.query_memory_impl(None, Some("#big"), None, None, None, 50)
                .len(),
            1
        );
        fs::write(
            d.join(".events.jsonl"),
            "{\"type\":\"node_updated\",\"actor\":\"a\",\"_ts\":1,\"node\":{\"id\":\"x\",\"path\":\"Projects/Atlas/Deep/x.md\"}}\n\
             {\"type\":\"node_updated\",\"actor\":\"a\",\"_ts\":2,\"node\":{\"id\":\"y\",\"path\":\"Projects/y.md\"}}\n",
        )
        .unwrap();
        let dg = s.digest_impl(Some("Projects/Atlas"), None, 50);
        assert_eq!(dg["events"], 1, "{dg}");
        let dg = s.digest_impl(Some("Projects"), None, 1);
        assert_eq!(dg["events"], 2, "{dg}");
        assert_eq!(dg["truncated"], true);
        fs::remove_dir_all(&d).ok();
    }
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    fn tmp_vault(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "memora-core-{tag}-{}-{}",
            std::process::id(),
            std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos()
        ));
        fs::create_dir_all(d.join("Projects")).unwrap();
        d
    }

    fn cached(s: &MemoryStore, d: &Path, rel: &str) -> Option<Arc<NoteMeta>> {
        s.link_cache
            .lock()
            .unwrap()
            .get(&d.join(rel))
            .map(|e| e.meta.clone())
    }

    fn tree_paths(s: &MemoryStore) -> Vec<String> {
        let mut v: Vec<String> = s.tree().into_values().flatten().map(|n| n.path).collect();
        v.sort();
        v
    }

    #[test]
    fn a_write_reparses_only_that_note() {
        let d = tmp_vault("write-one");
        fs::write(d.join("a.md"), "about [[b]] #one").unwrap();
        fs::write(d.join("Projects/b.md"), "back to [[a]]").unwrap();
        let s = MemoryStore::new(&d);
        assert_eq!(s.reindex().unwrap(), 2);
        let a0 = cached(&s, &d, "a.md").unwrap();
        let b0 = cached(&s, &d, "Projects/b.md").unwrap();

        s.save_impl("a.md", "about [[b]] #two and more").unwrap();
        let a1 = cached(&s, &d, "a.md").unwrap();
        assert!(!Arc::ptr_eq(&a0, &a1), "the written note is parsed again");
        assert_eq!(a1.tags, ["two"]);
        let b1 = cached(&s, &d, "Projects/b.md").unwrap();
        assert!(Arc::ptr_eq(&b0, &b1), "other notes keep their entry");

        // A new note enters the cache on its own; nothing else is touched.
        let rel = s.create_impl("C", "Projects", Some("new [[a]]")).unwrap();
        assert_eq!(rel, "Projects/C.md");
        assert!(cached(&s, &d, "Projects/C.md").is_some());
        assert!(Arc::ptr_eq(&a1, &cached(&s, &d, "a.md").unwrap()));
        assert_eq!(s.link_cache.lock().unwrap().len(), 3);

        // Reads see the write at once.
        assert_eq!(s.search("more", 5).len(), 1);
        assert_eq!(s.search_by_tag_impl("two", 10).unwrap().len(), 1);
        assert!(s.search_by_tag_impl("one", 10).unwrap().is_empty());

        // Same size, same mtime tick: a write still replaces the entry.
        s.save_impl("a.md", "same size #t1").unwrap();
        s.save_impl("a.md", "same size #t2").unwrap();
        assert_eq!(cached(&s, &d, "a.md").unwrap().tags, ["t2"]);
        assert_eq!(s.search_by_tag_impl("t2", 10).unwrap().len(), 1);
        // A single note's tags and frontmatter are always read from the file.
        fs::write(d.join("a.md"), "same size #t3").unwrap();
        assert_eq!(s.note_tags_fm(&d.join("a.md")).0, ["t3"]);
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn tree_follows_writes_and_outside_changes() {
        let d = tmp_vault("tree");
        fs::write(d.join("a.md"), "a").unwrap();
        let s = MemoryStore::new(&d);
        assert_eq!(tree_paths(&s), ["a.md"]);
        s.create_impl("B", "Projects", None).unwrap();
        assert_eq!(tree_paths(&s), ["Projects/B.md", "a.md"]);
        // Changes made outside Memora (an editor, git pull) show up on the next call.
        fs::create_dir_all(d.join("Ideas")).unwrap();
        fs::write(d.join("Ideas/x.md"), "outside").unwrap();
        fs::remove_file(d.join("a.md")).unwrap();
        assert_eq!(tree_paths(&s), ["Ideas/x.md", "Projects/B.md"]);
        s.rename_impl("Ideas/x.md", "y").unwrap();
        assert_eq!(tree_paths(&s), ["Ideas/y.md", "Projects/B.md"]);
        // A snapshot reads the same vault and shares the note cache.
        let snap = s.snapshot();
        assert_eq!(tree_paths(&snap), tree_paths(&s));
        assert_eq!(snap.search("outside", 5).len(), 1);
        assert!(Arc::ptr_eq(&snap.link_cache, &s.link_cache));
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn tags_and_backlinks_come_from_the_cache_and_follow_outside_edits() {
        let d = tmp_vault("tags");
        let a = "---\ntags: [alpha, beta]\n---\nlinks [[b]] #gamma\n";
        fs::write(d.join("a.md"), a).unwrap();
        fs::write(d.join("Projects/b.md"), "plain").unwrap();
        let s = MemoryStore::new(&d);
        // Same tags and frontmatter as the renderer reports.
        let (_, tags, fm) = crate::vault::render_markdown(a, &|_| None);
        assert_eq!(s.note_tags_fm(&d.join("a.md")), (tags, fm));
        assert_eq!(
            s.note_tags_fm(&d.join("missing.md")),
            (Vec::new(), serde_json::json!({}))
        );
        let counts = |s: &MemoryStore| -> Vec<(String, u64)> {
            s.list_tags_impl()
                .into_iter()
                .map(|v| {
                    (
                        v["tag"].as_str().unwrap().to_string(),
                        v["count"].as_u64().unwrap(),
                    )
                })
                .collect()
        };
        assert_eq!(counts(&s).len(), 3);
        let backlinks =
            |s: &MemoryStore| s.read_note_impl("Projects/b.md").unwrap()["backlinks"].clone();
        assert_eq!(
            backlinks(&s),
            serde_json::json!([{"path": "a.md", "name": "a"}])
        );
        // Edited outside Memora: tags and backlinks follow on the next call.
        fs::write(d.join("Projects/b.md"), "now #alpha too, see [[a]]").unwrap();
        fs::write(d.join("a.md"), "no links any more").unwrap();
        assert_eq!(counts(&s), [("alpha".to_string(), 1)]);
        assert_eq!(backlinks(&s), serde_json::json!([]));
        let hits = s.search_by_tag_impl("ALPHA", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0]["path"], "Projects/b.md");
        // The note view still resolves links from the note's own folder first.
        fs::write(d.join("Projects/a.md"), "near").unwrap();
        let html = s.read_note_impl("Projects/b.md").unwrap()["html"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(html.contains("Projects/a.md"), "{html}");
        fs::remove_dir_all(&d).ok();
    }
}
