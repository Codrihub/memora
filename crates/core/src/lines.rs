//! Lines of notes that match a pattern: what a search by words cannot find, such as notes written
//! as numbered lists or lines that begin with a date. One pass over the files, so an agent asks
//! once where it would read note after note.

use crate::MemoryStore;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Matching lines shown of each note.
const SHOWN: usize = 3;
/// Folders listed, those with the most matching notes first.
const FOLDERS: usize = 40;

impl MemoryStore {
    /// The notes of `folder` (all without one) with lines that match the regular expression
    /// `pattern`, letter case ignored, those with the most such lines first: `{total, folders:
    /// [{folder, notes, of}], notes: [{path, lines, first: [{line, text}]}]}`, where `of` is how
    /// many notes the folder has. Properties at the top of a note are not searched.
    pub fn lines_like(&self, pattern: &str, folder: &str, limit: usize) -> Result<Value, String> {
        let re = regex::RegexBuilder::new(pattern)
            .case_insensitive(true)
            .size_limit(1 << 20)
            .build()
            .map_err(|e| format!("pattern is not a regular expression: {e}"))?;
        let within = folder.trim().trim_matches('/').to_lowercase();
        let within = (!within.is_empty() && within != "root").then(|| within + "/");
        let mut folders: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        let mut hits: Vec<(usize, String, Vec<Value>)> = Vec::new();
        for (rel, _, path) in self.walk() {
            if within
                .as_deref()
                .is_some_and(|w| !rel.to_lowercase().starts_with(w))
            {
                continue;
            }
            let home = match crate::vault::parent_folder(&rel) {
                "" => "Root",
                f => f,
            };
            let seen = folders.entry(home.to_string()).or_default();
            seen.1 += 1;
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let mut top = text.starts_with("---");
            let (mut n, mut first) = (0, Vec::new());
            for (i, line) in text.lines().enumerate() {
                if top {
                    top = i == 0 || line.trim_end() != "---";
                    continue;
                }
                if !re.is_match(line) {
                    continue;
                }
                n += 1;
                if first.len() < SHOWN {
                    let said: String = line.trim().chars().take(160).collect();
                    first.push(json!({"line": i + 1, "text": said}));
                }
            }
            if n > 0 {
                seen.0 += 1;
                hits.push((n, rel, first));
            }
        }
        hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let mut by: Vec<_> = folders.into_iter().filter(|(_, (n, _))| *n > 0).collect();
        by.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then_with(|| a.0.cmp(&b.0)));
        Ok(json!({
            "pattern": pattern,
            "total": hits.len(),
            "folders": by.iter().take(FOLDERS).map(|(f, (n, of))| json!({"folder": f, "notes": n, "of": of})).collect::<Vec<_>>(),
            "notes": hits.iter().take(limit).map(|(n, p, first)| json!({"path": p, "lines": n, "first": first})).collect::<Vec<_>>(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use crate::MemoryStore;

    #[test]
    fn notes_written_as_numbered_lists_are_found_at_once() {
        let d = std::env::temp_dir().join(format!("memora-lines-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for (p, t) in [
            (
                "Steps/One.md",
                "---\ntitle: 1. not this\n---\n# One\n1. first\n2. second\n",
            ),
            ("Steps/Two.md", "1. only\n"),
            ("Steps/Three.md", "- a point\n"),
            ("Other/Four.md", "In 2026 nothing. 1. inside a line\n"),
        ] {
            let f = d.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, t).unwrap();
        }
        let s = MemoryStore::new(&d);
        let v = s.lines_like(r"^\s*\d+\. ", "", 12).unwrap();
        assert_eq!(v["total"], 2);
        assert_eq!(v["folders"][0]["folder"], "Steps");
        assert_eq!(
            (&v["folders"][0]["notes"], &v["folders"][0]["of"]),
            (&2.into(), &3.into())
        );
        assert_eq!(v["notes"][0]["path"], "Steps/One.md");
        assert_eq!(v["notes"][0]["first"][0]["line"], 5);
        assert_eq!(s.lines_like("inside", "Steps", 5).unwrap()["total"], 0);
        assert!(s
            .lines_like("(", "", 5)
            .unwrap_err()
            .contains("regular expression"));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
