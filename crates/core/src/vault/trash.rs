//! The Trash: deleted notes keep their place, their images and who deleted them,
//! and can be restored until the Trash is emptied.

use super::*;

thread_local! {
    static DELETED_BY: std::cell::RefCell<Option<Value>> = const { std::cell::RefCell::new(None) };
}

/// Guard: while alive, notes trashed on this thread record `{id, name, kind}` (kind
/// `agent` or `user`) as `by` in the trash index; the previous value returns on drop.
pub struct DeletedBy(Option<Value>);

impl DeletedBy {
    pub fn set(id: &str, name: &str, kind: &str) -> Self {
        let clip = |v: &str| {
            v.chars()
                .filter(|c| !c.is_control())
                .take(80)
                .collect::<String>()
        };
        let by = json!({"id": clip(id), "name": clip(name), "kind": clip(kind)});
        DeletedBy(DELETED_BY.with(|a| a.replace(Some(by))))
    }

    pub(crate) fn current() -> Option<Value> {
        DELETED_BY.with(|a| a.borrow().clone())
    }
}

impl Drop for DeletedBy {
    fn drop(&mut self) {
        let prev = self.0.take();
        DELETED_BY.with(|a| *a.borrow_mut() = prev);
    }
}

impl MemoryStore {
    // ---- trash ----
    /// `.Trash/.index.json`: trash file name -> `{path, deleted, by?}`, so a restore puts
    /// the note back where it was.
    fn trash_index_path(&self) -> PathBuf {
        self.root().join(".Trash").join(".index.json")
    }
    pub(crate) fn trash_index(&self) -> Map<String, Value> {
        fs::read_to_string(self.trash_index_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }
    fn save_trash_index(&self, index: &Map<String, Value>) {
        let p = self.trash_index_path();
        if let Some(dir) = p.parent() {
            fs::create_dir_all(dir).ok();
        }
        if let Ok(s) = serde_json::to_string_pretty(index) {
            write_private(&p, s).ok();
        }
    }
    /// Move one checked note into `.Trash` under a free name and remember where it
    /// came from. No reindex, no commit (the caller does both once).
    pub(crate) fn move_to_trash(&self, rel: &str) -> MResult<String> {
        let ap = self.resolve(rel)?;
        let base = Path::new(rel)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let mut dap = self.resolve(&format!(".Trash/{base}"))?;
        if let Some(p) = dap.parent() {
            fs::create_dir_all(p).ok();
        }
        let mut i = 1;
        while dap.exists() {
            let stem = Path::new(&base)
                .file_stem()
                .unwrap()
                .to_string_lossy()
                .to_string();
            let ext = Path::new(&base)
                .extension()
                .map(|e| e.to_string_lossy().to_string())
                .unwrap_or_default();
            dap = self.resolve(&format!(".Trash/{stem}-{i}.{ext}"))?;
            i += 1;
        }
        let content = self.read(&ap).unwrap_or_default();
        let entry_name = self.rel_of(&dap).trim_start_matches(".Trash/").to_string();
        let images = self.trash_images(rel, &content, &entry_name);
        fs::rename(&ap, &dap).map_err(|e| MemoryErr(e.to_string()))?;
        let to = self.rel_of(&dap);
        // In the trash the note keeps the protection of the folder it left.
        self.path_event(PathEvent::Moved {
            from: rel.to_string(),
            to: to.clone(),
            carry: true,
        });
        let mut index = self.trash_index();
        let name = to.trim_start_matches(".Trash/").to_string();
        let mut entry = json!({"path": rel, "deleted": now_iso()});
        if let Some(by) = DeletedBy::current() {
            entry["by"] = by;
        }
        if !images.is_empty() {
            entry["images"] = json!(images);
        }
        index.insert(name, entry);
        self.save_trash_index(&index);
        Ok(to)
    }
    pub fn soft_delete_impl(&self, path: &str) -> MResult<Value> {
        let ap = self.resolve(path)?;
        if !ap.is_file() {
            return err(format!("not found: {path}"));
        }
        let rel = self.rel_of(&ap);
        if rel.starts_with(".Trash/") {
            return err(format!("already in the trash: {path}"));
        }
        let to = self.move_to_trash(&rel)?;
        let _ = self.reindex();
        self.git_commit(&format!("trash: {rel} -> {to}"));
        Ok(json!({"ok": true, "trashed": path, "to": to}))
    }
    /// Notes in `.Trash` the caller may see, newest first: `{name, path, original,
    /// deleted, by, title}`; `original`, `deleted` and `by` (`{id, name, kind}`) may be null.
    pub fn list_trash_impl(&self) -> Vec<Value> {
        let index = self.trash_index();
        let mut out: Vec<Value> = Vec::new();
        let Ok(dir) = fs::read_dir(self.root().join(".Trash")) else {
            return out;
        };
        for entry in dir.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || !entry.path().is_file() {
                continue;
            }
            let path = format!(".Trash/{name}");
            let meta = index.get(&name);
            let original = meta.and_then(|m| m.get("path")).and_then(|v| v.as_str());
            if !self.view_visible(&path) || original.is_some_and(|o| !self.visible(o)) {
                continue;
            }
            let deleted = meta.and_then(|m| m.get("deleted")).cloned();
            let by = meta.and_then(|m| m.get("by")).cloned();
            let stem = original
                .and_then(|o| o.rsplit('/').next())
                .unwrap_or(&name)
                .trim_end_matches(".md");
            let title = display_title(&self.read(&entry.path()).unwrap_or_default(), stem);
            out.push(json!({"name": name, "path": path, "original": original,
                            "deleted": deleted.unwrap_or(Value::Null),
                            "by": by.unwrap_or(Value::Null), "title": title}));
        }
        out.sort_by(|a, b| {
            let d = |v: &Value| v["deleted"].as_str().unwrap_or("").to_string();
            d(b).cmp(&d(a))
                .then_with(|| a["name"].as_str().cmp(&b["name"].as_str()))
        });
        out
    }
    /// The file of the trash entry `name` (as list_trash shows it, `.Trash/` and
    /// `.md` optional) and its name in the trash. A hidden entry answers exactly
    /// like a missing one.
    fn trash_entry(&self, name: &str) -> MResult<(PathBuf, String)> {
        let raw = name.trim().replace('\\', "/");
        let raw = raw.trim_start_matches('/');
        let base = raw.strip_prefix(".Trash/").unwrap_or(raw);
        if base.is_empty() || base.contains('/') || base.starts_with('.') {
            return err(format!(
                "give the name of a note in the trash as list_trash shows it (e.g. Plan.md), not {name}"
            ));
        }
        for cand in [base.to_string(), format!("{base}.md")] {
            match self.resolve(&format!(".Trash/{cand}")) {
                Ok(p) if p.is_file() => return Ok((p, cand)),
                Ok(_) => {}
                Err(e) if e.0.starts_with("not found") => {}
                Err(e) => return Err(e),
            }
            if base.to_lowercase().ends_with(".md") {
                break;
            }
        }
        err(format!(
            "not in trash: {base} (list_trash shows what is there)"
        ))
    }
    /// Delete one trash entry for good, erasing it from the version history when that is
    /// on. Returns `{ok, deleted, name, history?}` (`history` = `{erased, ms, commits}`).
    pub fn delete_trash_impl(&self, name: &str) -> MResult<Value> {
        let (_, base) = self.trash_entry(name)?;
        let (_, hist) = self.remove_trash_entries(std::slice::from_ref(&base), "delete forever")?;
        let mut v = json!({"ok": true, "deleted": format!(".Trash/{base}"), "name": base});
        if let Some(h) = hist {
            v["history"] = h;
        }
        Ok(v)
    }
    /// Delete every trash entry the caller may see, for good. Returns
    /// `{ok, count, names}`.
    pub fn empty_trash_impl(&self) -> MResult<Value> {
        let names: Vec<String> = self
            .list_trash_impl()
            .iter()
            .filter_map(|v| v["name"].as_str().map(String::from))
            .collect();
        let (gone, hist) = self.remove_trash_entries(&names, "empty trash")?;
        let mut v = json!({"ok": true, "count": gone.len(), "names": gone});
        if let Some(h) = hist {
            v["history"] = h;
        }
        Ok(v)
    }
    /// Remove trash entries (checked names) and their index records in one commit,
    /// then (history on) erase them from the history in one rewrite.
    fn remove_trash_entries(
        &self,
        names: &[String],
        why: &str,
    ) -> MResult<(Vec<String>, Option<Value>)> {
        let mut index = self.trash_index();
        let mut gone = Vec::new();
        let mut image_paths: Vec<String> = Vec::new();
        for n in names {
            let ap = self.resolve(&format!(".Trash/{n}"))?;
            if !ap.is_file() {
                continue;
            }
            fs::remove_file(&ap).map_err(|e| MemoryErr(e.to_string()))?;
            image_paths.extend(self.drop_trash_images(n));
            self.path_event(PathEvent::Deleted {
                path: format!(".Trash/{n}"),
            });
            index.remove(n);
            gone.push(n.clone());
        }
        let mut hist = None;
        if !gone.is_empty() {
            self.save_trash_index(&index);
            // The message names no note: it stays in the history.
            self.git_commit(&match gone.len() {
                1 => format!("{why} (1 note)"),
                n => format!("{why} ({n} notes)"),
            });
            if self.history_enabled() {
                let mut paths: Vec<String> = gone.iter().map(|n| format!(".Trash/{n}")).collect();
                paths.extend(image_paths);
                hist = Some(
                    self.purge_history(&paths, &gone)
                        .map_err(|e| erase_failed(&gone.join(", "), e))?,
                );
            }
        }
        Ok((gone, hist))
    }
    /// Bring a note back from `.Trash`: to the path it was trashed from (under its
    /// original name), or into the folder `into` (`Root` = the top level).
    pub fn restore_trash_impl(&self, name: &str, into: &str) -> MResult<Value> {
        self.restore_trash_with(name, into, false)
    }
    /// [`Self::restore_trash_impl`]; with `free_name` a taken target path is not
    /// refused: the note gets the first free name (`Plan-1.md` ...) and the reply
    /// says `renamed: true`.
    pub fn restore_trash_with(&self, name: &str, into: &str, free_name: bool) -> MResult<Value> {
        let (tap, base) = self.trash_entry(name)?;
        let rel = format!(".Trash/{base}");
        let mut index = self.trash_index();
        let original = index
            .get(&base)
            .and_then(|m| m.get("path"))
            .and_then(|v| v.as_str())
            .map(String::from);
        let file = original
            .as_deref()
            .and_then(|o| o.rsplit('/').next())
            .unwrap_or(&base)
            .to_string();
        // `into` is a folder like any move destination: checked and cleaned the
        // same way (no `.`/`..`, no reserved or hidden names).
        let into = into.trim();
        let folder = if into.trim_matches('/').is_empty() {
            None
        } else {
            Some(self.move_target(into)?.map(|(f, _)| f).unwrap_or_default())
        };
        let mut dest = match (folder, &original) {
            (None, Some(o)) => o.clone(),
            (None, None) => file,
            (Some(f), _) if f.is_empty() => file,
            (Some(f), _) => format!("{f}/{file}"),
        };
        let mut dap = self.resolve(&dest)?;
        let mut renamed = false;
        if free_name && dap.exists() {
            let (dir, file) = match dest.rsplit_once('/') {
                Some((d, f)) => (format!("{d}/"), f.to_string()),
                None => (String::new(), dest.clone()),
            };
            let (stem, ext) = match file.rsplit_once('.') {
                Some((s, e)) => (s.to_string(), format!(".{e}")),
                None => (file.clone(), String::new()),
            };
            for i in 1..1000 {
                let cand = format!("{dir}{stem}-{i}{ext}");
                // A hidden name counts as taken.
                if let Ok(p) = self.resolve(&cand) {
                    if !p.exists() {
                        (dest, dap, renamed) = (cand, p, true);
                        break;
                    }
                }
            }
        }
        if dap.exists() {
            return err(if into.is_empty() {
                format!("already exists: {dest}; pass `into` to restore it into another folder")
            } else {
                format!("already exists: {dest}; pass another `into` folder")
            });
        }
        if let Some(p) = dap.parent() {
            fs::create_dir_all(p).ok();
        }
        fs::rename(&tap, &dap).map_err(|e| MemoryErr(e.to_string()))?;
        self.restore_images(&base, &dest);
        self.path_event(PathEvent::Moved {
            from: rel.clone(),
            to: dest.clone(),
            carry: false,
        });
        if index.remove(&base).is_some() {
            self.save_trash_index(&index);
        }
        let _ = self.reindex();
        self.git_commit(&format!("restore from trash: {rel} -> {dest}"));
        let mut out = json!({"ok": true, "restored": dest, "path": dest, "from": rel});
        if renamed {
            out["renamed"] = json!(true);
        }
        Ok(out)
    }
}
