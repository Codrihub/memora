//! Export notes as a zip and import markdown entries from one, bounded so a hostile
//! archive cannot escape the vault or fill the disk.

use super::*;

// ---------------------------------------------------------------------------
// Export / import (zip markdown)
// ---------------------------------------------------------------------------

impl MemoryStore {
    /// A zip of the notes and folders `paths` (`""` is the whole vault). Every
    /// path must exist: nothing is exported when one is missing.
    pub fn export_zip_impl(&self, paths: &[Value]) -> MResult<Vec<u8>> {
        use std::io::Write;
        let mut files: Vec<(String, PathBuf)> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut missing = Vec::new();
        for p in paths {
            let Some(ps) = p.as_str() else {
                return err(format!(
                    "paths must be note or folder paths (strings); got {p}"
                ));
            };
            let ps = norm_note_path(ps);
            let ap = match self.resolve(&ps) {
                Ok(ap) => ap,
                Err(e) if e.0.starts_with("not found") => {
                    missing.push(ps);
                    continue;
                }
                Err(e) => return Err(e),
            };
            if ap.is_dir() {
                // Hidden entries below the exported folder (`.git`, `.Trash`) are skipped.
                let walk = WalkDir::new(&ap).into_iter().filter_entry(|e| {
                    e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.')
                });
                for entry in walk.filter_map(Result::ok) {
                    let name = entry.file_name().to_string_lossy();
                    if entry.file_type().is_file() && name.ends_with(".md") {
                        let rel = self.rel_of(entry.path());
                        if self.visible(&rel) && seen.insert(rel.clone()) {
                            files.push((rel, entry.path().to_path_buf()));
                        }
                    }
                }
            } else if ap.is_file() {
                let rel = self.rel_of(&ap);
                if seen.insert(rel.clone()) {
                    files.push((rel, ap));
                }
            } else {
                missing.push(ps);
            }
        }
        if !missing.is_empty() {
            return err(format!(
                "not found: {} (nothing was exported)",
                missing.join(", ")
            ));
        }
        let mut buf = Vec::new();
        {
            let mut zw = ::zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let opts: ::zip::write::SimpleFileOptions = ::zip::write::SimpleFileOptions::default()
                .compression_method(::zip::CompressionMethod::Deflated);
            for (rel, fp) in files {
                let data = fs::read(&fp).unwrap_or_default();
                zw.start_file(rel, opts)
                    .map_err(|e| MemoryErr(e.to_string()))?;
                zw.write_all(&data).map_err(|e| MemoryErr(e.to_string()))?;
            }
            zw.finish().map_err(|e| MemoryErr(e.to_string()))?;
        }
        Ok(buf)
    }

    /// Import the `.md` entries of a zip. The reply lists `added` (new notes),
    /// `overwritten` (existing notes replaced, only with `overwrite`), `skipped`
    /// (existing notes kept), `unsafe` (entries whose path is absolute, leaves the
    /// vault or is not allowed, with a reason) and `failed` (too large or
    /// unreadable, with a reason).
    pub fn import_zip_impl(&self, data: &[u8], overwrite: bool) -> MResult<Value> {
        use std::io::Read;
        let mut added = Vec::new();
        let mut overwritten = Vec::new();
        let mut skipped = Vec::new();
        let mut unsafe_ = Vec::new();
        let mut failed = Vec::new();
        // Bounds against zip bombs: entries are decompressed with a hard cap
        // each and in total, and absurd entry counts are refused up front.
        const MAX_ENTRIES: usize = 20_000;
        const MAX_ENTRY_BYTES: u64 = 16 * 1024 * 1024;
        const MAX_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
        let cursor = std::io::Cursor::new(data);
        let mut zr = ::zip::ZipArchive::new(cursor)
            .map_err(|e| MemoryErr(format!("not a valid zip file ({e})")))?;
        if zr.len() > MAX_ENTRIES {
            return err(format!("zip has {} entries (max {MAX_ENTRIES})", zr.len()));
        }
        let mut total: u64 = 0;
        for i in 0..zr.len() {
            let mut f = zr.by_index(i).map_err(|e| MemoryErr(e.to_string()))?;
            let name = match f.name() {
                Ok(n) => n.into_owned(),
                Err(_) => {
                    failed
                        .push(json!({"entry": format!("#{i}"), "reason": "unreadable entry name"}));
                    continue;
                }
            };
            if !name.ends_with(".md") || name.ends_with('/') {
                continue;
            }
            if is_absolute_input(&name) {
                unsafe_.push(json!({"entry": name, "reason": "absolute path"}));
                continue;
            }
            let rel = name.replace('\\', "/");
            let ap = match self.resolve(&rel) {
                Ok(ap) => ap,
                Err(e) => {
                    // A path hidden from the caller reads as "not allowed", like
                    // the store's own hidden files.
                    let reason = if e.0.starts_with("path escapes") {
                        "path leaves the vault"
                    } else {
                        "path not allowed"
                    };
                    // Nor is the hidden path echoed back: the zip may come from
                    // someone who can see more (the exchange folder is shared).
                    let entry = if self.restricted()
                        && (!self.visible(&rel) || self.mentions_hidden(&rel))
                    {
                        "(hidden entry)".to_string()
                    } else {
                        name
                    };
                    unsafe_.push(json!({"entry": entry, "reason": reason}));
                    continue;
                }
            };
            let existed = ap.exists();
            if existed && !overwrite {
                skipped.push(json!(rel));
                continue;
            }
            if ap.is_dir() {
                failed.push(json!({"entry": name, "reason": "a folder has this name"}));
                continue;
            }
            let mut buf = Vec::new();
            if (&mut f)
                .take(MAX_ENTRY_BYTES + 1)
                .read_to_end(&mut buf)
                .is_err()
            {
                failed.push(json!({"entry": name, "reason": "unreadable entry"}));
                continue;
            }
            if buf.len() as u64 > MAX_ENTRY_BYTES {
                failed.push(json!({"entry": name, "reason": "larger than 16 MiB"}));
                continue;
            }
            total += buf.len() as u64;
            if total > MAX_TOTAL_BYTES {
                // Stop here, but still reindex/commit what was already written.
                failed.push(json!({"entry": name, "reason": "the zip holds more than 512 MiB; the rest was not imported"}));
                break;
            }
            if let Some(parent) = ap.parent() {
                fs::create_dir_all(parent).ok();
            }
            if let Err(e) = write_atomic(&ap, buf) {
                failed.push(json!({"entry": name, "reason": e.to_string()}));
                continue;
            }
            if existed {
                overwritten.push(json!(rel));
            } else {
                added.push(json!(rel));
            }
        }
        let written = added.len() + overwritten.len();
        if written > 0 {
            let _ = self.reindex();
            self.git_commit(&format!("import: {written} notes"));
        }
        Ok(json!({
            "ok": true, "added": added, "overwritten": overwritten, "skipped": skipped,
            "unsafe": unsafe_, "failed": failed,
        }))
    }
}
