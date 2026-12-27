//! Git time machine: commits, history, diffs and restore for a vault that is a git
//! repository of its own (see [`MemoryStore::history_enabled`]).

use super::*;

// ---------------------------------------------------------------------------
// Git time machine
// ---------------------------------------------------------------------------

/// What the versioning tools answer while the vault is not a git repository.
pub const HISTORY_OFF: &str = "version history is off: the vault is not a git repository; \
     run `git init` in the vault folder to turn it on (see docs/CONFIGURATION.md, \"Version history\")";

thread_local! {
    static COMMIT_AUTHOR: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// While alive, vault commits made on this thread name `name` (the calling agent)
/// as their author. The previous author comes back when it drops.
pub struct CommitAuthor(Option<String>);

/// Who the write on this thread is for.
pub(crate) fn author() -> Option<String> {
    COMMIT_AUTHOR.with(|a| a.borrow().clone())
}

impl CommitAuthor {
    pub fn set(name: &str) -> Self {
        let clean: String = name
            .chars()
            .filter(|c| !c.is_control() && !matches!(c, '<' | '>'))
            .collect();
        let clean = clean.trim();
        let next = (!clean.is_empty()).then(|| clean.to_string());
        CommitAuthor(COMMIT_AUTHOR.with(|a| a.replace(next)))
    }
}

impl Drop for CommitAuthor {
    fn drop(&mut self) {
        let prev = self.0.take();
        COMMIT_AUTHOR.with(|a| *a.borrow_mut() = prev);
    }
}

/// Sort events newest first (by `_ts`) and keep the first `cap`. Stable, so events with
/// the same stamp keep their file order.
pub(super) fn newest_first(events: &mut Vec<Value>, cap: usize) {
    let ts = |e: &Value| e.get("_ts").and_then(|v| v.as_f64()).unwrap_or(0.0);
    events.sort_by(|a, b| {
        ts(b)
            .partial_cmp(&ts(a))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    events.truncate(cap);
}

/// The store's own scratch files at the vault root, kept out of the git history: the
/// realtime event log (rewritten on every call, up to megabytes) and the note locks.
/// Patterns for `info/exclude` (anchored to the vault root).
/// A leading `/` keeps a pattern to the vault root; temp files of a save can be in any folder.
const UNVERSIONED: [&str; 3] = ["/.events.jsonl", "/.locks.json", ".memora-tmp-*"];

/// Header line above [`UNVERSIONED`] in `info/exclude`.
pub(super) const UNVERSIONED_MARK: &str = "# memora: store files, not notes";

/// `exclude` (the text of a repository's `info/exclude`) with every [`UNVERSIONED`]
/// pattern listed, or `None` when it already lists them all.
pub(super) fn with_unversioned_excluded(exclude: &str) -> Option<String> {
    let have: BTreeSet<&str> = exclude.lines().map(str::trim).collect();
    let missing: Vec<&str> = UNVERSIONED
        .iter()
        .copied()
        .filter(|p| !have.contains(p))
        .collect();
    if missing.is_empty() {
        return None;
    }
    let mut out = exclude.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    if !have.contains(UNVERSIONED_MARK) {
        out.push_str(UNVERSIONED_MARK);
        out.push('\n');
    }
    for p in missing {
        out.push_str(p);
        out.push('\n');
    }
    Some(out)
}

/// One commit of a note's history (see [`MemoryStore::note_log`]).
struct LogEntry {
    id: String,
    short: String,
    date: String,
    author: String,
    subject: String,
    /// The note's path in this commit (differs from today's after a rename).
    path: String,
}

impl MemoryStore {
    /// A git command in the vault that never climbs into an enclosing repository.
    pub(crate) fn git_cmd(&self) -> Command {
        let mut cmd = Command::new("git");
        if let Some(parent) = self.root().parent() {
            cmd.env("GIT_CEILING_DIRECTORIES", parent);
        }
        cmd.args(["-c", "core.quotePath=false"])
            .current_dir(self.root());
        cmd
    }

    /// Run git in the vault, returning `(success, stdout, stderr)`; only a vault that is
    /// its own repository (has `.git`) is versioned.
    pub(crate) fn git_run(&self, args: &[&str], envs: &[(&str, String)]) -> (bool, String, String) {
        if !self.history_enabled() {
            return (false, String::new(), String::new());
        }
        let mut cmd = self.git_cmd();
        for (k, v) in envs {
            cmd.env(k, v);
        }
        match cmd.args(args).output() {
            Ok(o) => (
                o.status.success(),
                String::from_utf8_lossy(&o.stdout).to_string(),
                String::from_utf8_lossy(&o.stderr).to_string(),
            ),
            Err(_) => (false, String::new(), String::new()),
        }
    }

    /// Run git in the vault, returning `(success, stdout)` (see [`MemoryStore::git_run`]).
    pub fn git(&self, args: &[&str]) -> (bool, String) {
        let (ok, out, _) = self.git_run(args, &[]);
        (ok, out)
    }

    /// Whether the vault keeps a history (it is a git repository of its own).
    pub fn history_enabled(&self) -> bool {
        self.root().join(".git").exists()
    }

    pub(crate) fn history_on(&self) -> MResult<()> {
        if self.history_enabled() {
            Ok(())
        } else {
            err(HISTORY_OFF)
        }
    }

    /// Keep the store's own scratch files ([`UNVERSIONED`]) out of the vault history: list
    /// them in `info/exclude` and untrack them if an earlier commit picked them up.
    fn exclude_unversioned(&self) {
        let root = self.root();
        let dot_git = root.join(".git");
        let exclude = if dot_git.is_dir() {
            dot_git.join("info").join("exclude")
        } else {
            // A worktree or submodule: `.git` is a file pointing elsewhere.
            let (ok, out) = self.git(&["rev-parse", "--git-path", "info/exclude"]);
            if !ok || out.trim().is_empty() {
                return;
            }
            root.join(out.trim())
        };
        let current = fs::read_to_string(&exclude).unwrap_or_default();
        let Some(updated) = with_unversioned_excluded(&current) else {
            return;
        };
        if let Some(dir) = exclude.parent() {
            let _ = fs::create_dir_all(dir);
        }
        if fs::write(&exclude, updated).is_err() {
            return;
        }
        let paths: Vec<String> = UNVERSIONED
            .iter()
            .map(|f| match f.strip_prefix('/') {
                Some(at_root) => at_root.to_string(),
                None => format!(":(glob)**/{f}"),
            })
            .collect();
        let mut args = vec!["rm", "--cached", "-q", "--ignore-unmatch", "--"];
        args.extend(paths.iter().map(String::as_str));
        self.git(&args);
    }

    /// Commit everything, authored by the [`CommitAuthor`] of this call when set.
    pub fn git_commit(&self, message: &str) {
        if !self.history_enabled() {
            return;
        }
        self.exclude_unversioned();
        self.git(&["add", "-A"]);
        let mut args: Vec<&str> = Vec::new();
        // git refuses to commit without an identity; a fresh `git init` has none.
        if !self.git(&["config", "user.email"]).0 {
            args.extend([
                "-c",
                "user.name=Memora",
                "-c",
                "user.email=memora@localhost",
            ]);
        }
        args.extend(["commit", "-q", "-m", message]);
        let envs: Vec<(&str, String)> = COMMIT_AUTHOR
            .with(|a| a.borrow().clone())
            .map(|n| vec![("GIT_AUTHOR_NAME", n)])
            .unwrap_or_default();
        let (ok, out, err) = self.git_run(&args, &envs);
        // "nothing to commit" is normal (a change that left every file as it was); git
        // prints it on stdout. Anything else means the note is on disk but missing from
        // history, so say so.
        if !ok {
            let said = format!("{out}\n{err}");
            let benign = said.contains("nothing to commit") || said.contains("no changes added");
            if !benign {
                tracing::warn!(target: "memora", "git commit failed: {}", err.trim());
            }
        }
    }

    /// For a restricted caller, git history is only available for one visible note
    /// path (never a folder, the whole vault or a pathspec pattern).
    fn history_path_ok(&self, path: &str) -> bool {
        if !self.restricted() {
            return true;
        }
        let p = path.trim();
        !p.is_empty()
            && p.to_lowercase().ends_with(".md")
            && !p.starts_with(':')
            && !p.contains(['*', '?', '[', ']'])
            && !p.split(['/', '\\']).any(|seg| seg == "..")
            && self.visible(p)
            // A former path of a hidden note (renamed or moved into a hidden
            // folder) is not hidden itself, but its history holds what was
            // written there, so it stays out of reach like the note.
            && !self.mentions_hidden(p)
            && self.resolve(p).is_ok_and(|ap| !ap.is_dir())
    }

    /// A revision argument: never an option, never a `rev:path` lookup.
    fn rev_ok(rev: &str) -> bool {
        !rev.starts_with('-')
            && !rev.contains(':')
            && !rev.chars().any(|c| c.is_control() || c.is_whitespace())
    }

    /// Resolve one revision to its full commit id, with a clear refusal otherwise.
    fn resolve_rev(&self, rev: &str) -> MResult<String> {
        let rev = rev.trim();
        if rev.is_empty() {
            return err("rev is required: a revision from get_history, a snapshot tag (snap-<label>), HEAD~1, or HEAD@{<date>}");
        }
        if rev.contains("..") {
            return err(format!("give one revision, not a range: {rev}"));
        }
        let unknown = || {
            err(format!(
                "unknown revision {rev}; use get_history to list revisions"
            ))
        };
        if !Self::rev_ok(rev) {
            return unknown();
        }
        let (ok, out, stderr) = self.git_run(
            &["rev-parse", "--verify", &format!("{rev}^{{commit}}")],
            &[],
        );
        if !ok || out.trim().is_empty() {
            return unknown();
        }
        // `@{<date>}` before the first entry quietly answers the oldest one.
        if rev.contains("@{") && stderr.contains("only goes back to") {
            return err(format!("no revision at or before that date: {rev}"));
        }
        Ok(out.trim().to_string())
    }

    /// Validate the `path` of a versioning call: required, `.md` optional, and
    /// either in the vault now or in its history (a hidden path is "not found").
    fn history_target(&self, path: &str) -> MResult<String> {
        if path.trim().is_empty() {
            return err("path is required");
        }
        self.history_on()?;
        let p = self.md_path_or_folder(path);
        let exists = self.resolve(&p).is_ok_and(|ap| ap.exists());
        if !self.history_path_ok(&p) || (!exists && self.note_log(&p, Some(1)).is_empty()) {
            return err(format!("not found: {}", path.trim()));
        }
        Ok(p)
    }

    /// Commits touching `path`, newest first. A single note's history follows
    /// renames (`git log --follow`).
    fn note_log(&self, path: &str, limit: Option<usize>) -> Vec<LogEntry> {
        let n = limit.map(|l| format!("-{l}"));
        let mut args = vec!["--literal-pathspecs", "log"];
        let follow = path.to_lowercase().ends_with(".md");
        if follow {
            args.extend(["--follow", "--name-only"]);
        }
        if let Some(n) = &n {
            args.push(n);
        }
        args.extend(["--format=%x1e%H|%h|%ai|%an|%s", "--", path]);
        let (ok, out) = self.git(&args);
        if !ok {
            return Vec::new();
        }
        out.split('\x1e')
            .filter_map(|rec| {
                let mut lines = rec.lines();
                let p: Vec<&str> = lines.next()?.splitn(5, '|').collect();
                if p.len() != 5 {
                    return None;
                }
                let name = if follow {
                    lines.map(str::trim).find(|l| !l.is_empty()).unwrap_or(path)
                } else {
                    path
                };
                Some(LogEntry {
                    id: p[0].into(),
                    short: p[1].into(),
                    date: p[2].into(),
                    author: p[3].into(),
                    subject: p[4].into(),
                    path: name.into(),
                })
            })
            .collect()
    }

    /// A note's revisions, newest first: `{rev, date, author, message, version,
    /// total}` (+ `path` under an earlier name). `version` counts from the oldest
    /// revision (1) to the newest (`total`), so the same revision keeps its number
    /// however many are listed.
    pub fn get_history_impl(&self, path: &str, limit: usize) -> MResult<Vec<Value>> {
        if limit < 1 {
            return err("limit must be at least 1");
        }
        let p = self.history_target(path)?;
        let log = self.note_log(&p, None);
        let total = log.len();
        Ok(log
            .into_iter()
            .take(limit)
            .enumerate()
            .map(|(i, e)| {
                // Commit messages name paths; hide those naming hidden ones.
                let msg = if self.mentions_hidden(&e.subject) {
                    "(hidden)"
                } else {
                    e.subject.as_str()
                };
                let mut v = json!({"rev": e.short, "date": e.date, "author": e.author,
                                   "message": msg, "version": total - i, "total": total});
                if e.path != p && self.visible(&e.path) {
                    v["path"] = json!(e.path);
                }
                v
            })
            .collect())
    }

    /// The path `path` had at commit `id`, following renames (None: not there).
    fn path_at(&self, path: &str, id: &str) -> Option<String> {
        let log = self.note_log(path, None);
        if log.is_empty() {
            return None;
        }
        let (ok, out) = self.git(&["rev-list", id]);
        if !ok {
            return None;
        }
        let ancestors: HashSet<&str> = out.lines().collect();
        log.into_iter()
            .find(|e| ancestors.contains(e.id.as_str()))
            .map(|e| e.path)
    }

    /// A note's content at commit `id`, under the name it had then.
    fn content_at(&self, path: &str, id: &str, rev: &str) -> MResult<String> {
        let (ok, out) = self.git(&["show", &format!("{id}:{path}")]);
        if ok {
            return Ok(out);
        }
        if let Some(old) = self.path_at(path, id) {
            if old != path && self.visible(&old) {
                let (ok, out) = self.git(&["show", &format!("{id}:{old}")]);
                if ok {
                    return Ok(out);
                }
            }
        }
        err(format!(
            "{path} did not exist at {rev}; use get_history to list its revisions"
        ))
    }

    pub fn get_note_at_impl(&self, path: &str, rev: &str) -> MResult<String> {
        let p = self.history_target(path)?;
        let id = self.resolve_rev(rev)?;
        self.content_at(&p, &id, rev.trim())
    }

    /// Where a note that is gone from `path` lives now, if it was renamed or moved
    /// (following a chain of renames): `(today's path, commit of the first rename)`.
    fn renamed_away(&self, path: &str) -> Option<(String, String)> {
        let (ok, out) = self.git(&[
            "log",
            "-M",
            "--diff-filter=R",
            "--name-status",
            "--format=%x1e%h",
        ]);
        if !ok {
            return None;
        }
        let renames: Vec<(String, String, String)> = out
            .split('\x1e')
            .flat_map(|rec| {
                let mut lines = rec.lines();
                let short = lines.next().unwrap_or("").trim().to_string();
                lines
                    .filter_map(|l| {
                        let f: Vec<&str> = l.split('\t').collect();
                        (f.len() == 3 && f[0].starts_with('R'))
                            .then(|| (short.clone(), f[1].to_string(), f[2].to_string()))
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        let mut cur = path.to_string();
        let mut first = None;
        for _ in 0..16 {
            let Some((at, _, to)) = renames.iter().find(|(_, from, _)| *from == cur) else {
                break;
            };
            first.get_or_insert_with(|| at.clone());
            cur = to.clone();
            if self.root().join(&cur).is_file() {
                break;
            }
        }
        (cur != path && self.root().join(&cur).is_file() && self.visible(&cur))
            .then(|| (cur, first.unwrap_or_default()))
    }

    pub fn restore_impl(&self, path: &str, rev: &str) -> MResult<Value> {
        let p = self.history_target(path)?;
        let id = self.resolve_rev(rev)?;
        let ap = self.resolve(&p)?;
        if ap.is_dir() {
            return err(format!("{p} is a folder; restore one note at a time"));
        }
        if !ap.exists() {
            // Restoring the old name of a renamed note would make a silent duplicate.
            if let Some((now, at)) = self.renamed_away(&p) {
                if let Some(name) = now.strip_prefix(".Trash/") {
                    return err(format!(
                        "{p} was moved to the trash at {at}; use restore_trash with name {name}"
                    ));
                }
                return err(format!(
                    "{p} was renamed to {now} at {at}; restore {now} instead (its history follows the rename)"
                ));
            }
        }
        let content = self.content_at(&p, &id, rev.trim())?;
        if let Some(parent) = ap.parent() {
            fs::create_dir_all(parent).ok();
        }
        write_atomic(&ap, content).map_err(|e| MemoryErr(e.to_string()))?;
        self.refresh_notes(&[&ap]);
        let _ = self.reindex();
        self.git_commit(&format!("restore: {p}@{}", rev.trim()));
        Ok(json!({"ok": true, "path": p, "rev": rev.trim()}))
    }

    pub fn diff_impl(&self, path: &str, rev_a: &str, rev_b: &str) -> MResult<Value> {
        let p = self.history_target(path)?;
        if rev_a.trim().is_empty() {
            return err("rev_a is required");
        }
        let a = self.resolve_rev(rev_a)?;
        let b = if rev_b.trim().is_empty() {
            None
        } else {
            Some(self.resolve_rev(rev_b)?)
        };
        let mut args = vec!["--literal-pathspecs", "diff", a.as_str()];
        if let Some(b) = &b {
            args.push(b);
        }
        args.extend(["--", p.as_str()]);
        let (ok, out, stderr) = self.git_run(&args, &[]);
        if !ok {
            return err(format!("diff failed: {}", stderr.trim()));
        }
        Ok(json!({"path": p, "from": rev_a.trim(),
                  "to": if b.is_none() { "working" } else { rev_b.trim() },
                  "changed": !out.is_empty(), "diff": out}))
    }
}
