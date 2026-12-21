//! Note search: one ranking for every search box, the web API and agent tools.
//!
//! A query is plain words plus optional filters: `#tag` / `tag:tag` (a tag, or a tag
//! starting with it) and `in:folder` / `folder:folder` (the note's folder path contains
//! it; `in:"two words"` for spaces). Notes are ranked in tiers, best first:
//!
//! 1. name (file name or title): exact, starts with the query, contains it, contains
//!    every word;
//! 2. metadata: folder path, then tags, then frontmatter values;
//! 3. content: the query as a phrase in the text, then every word in the text (more
//!    occurrences first), then every word somewhere in the note, then some words (more
//!    distinct words first).
//!
//! Within a tier shorter names come first, then newer notes.

use crate::{cached, folder_of, html_escape, snippet_of, MemoryStore, SearchHit};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// One page of search results and how many notes matched in all.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SearchPage {
    pub hits: Vec<SearchHit>,
    pub total: usize,
}

/// A parsed query: lowercase text, distinct words and filters.
#[derive(Debug, Default, PartialEq, Eq)]
struct Query {
    /// The text without filters, spaces collapsed.
    phrase: String,
    words: Vec<String>,
    tags: Vec<String>,
    folders: Vec<String>,
}

fn parse(query: &str) -> Query {
    let q = query.trim().to_lowercase();
    static FILTER_RE: OnceLock<Regex> = OnceLock::new();
    let filter_re = cached(&FILTER_RE, || {
        Regex::new(r#"(?:^|\s)(?:(?:tag:|#)([\w/-]+)|(?:in|folder):(?:"([^"]*)"?|(\S*)))"#).unwrap()
    });
    let mut out = Query::default();
    for c in filter_re.captures_iter(&q) {
        if let Some(t) = c.get(1) {
            let t = t.as_str().trim_matches('/');
            if !t.is_empty() && !out.tags.iter().any(|x| x == t) {
                out.tags.push(t.to_string());
            }
        } else if let Some(f) = c.get(2).or_else(|| c.get(3)) {
            let f = f.as_str().trim().trim_matches('/');
            if !f.is_empty() && !out.folders.iter().any(|x| x == f) {
                out.folders.push(f.to_string());
            }
        }
    }
    let rest = filter_re.replace_all(&q, " ");
    out.phrase = rest.split_whitespace().collect::<Vec<_>>().join(" ");
    static WORD_RE: OnceLock<Regex> = OnceLock::new();
    let word_re = cached(&WORD_RE, || Regex::new(r"[^\w/-]+").unwrap());
    for w in word_re.split(&out.phrase).filter(|w| !w.is_empty()) {
        if !out.words.iter().any(|x| x == w) {
            out.words.push(w.to_string());
        }
    }
    if out.words.is_empty() && !out.phrase.is_empty() {
        // Only symbols: look for the text itself.
        out.words.push(out.phrase.clone());
    }
    out
}

/// Frontmatter values other than `tags` and `title`, as lowercase `key: value` lines.
pub(crate) fn frontmatter_text(fm: &serde_json::Map<String, serde_json::Value>) -> String {
    fn flat(v: &serde_json::Value, out: &mut Vec<String>) {
        match v {
            serde_json::Value::String(s) => out.push(s.clone()),
            serde_json::Value::Number(n) => out.push(n.to_string()),
            serde_json::Value::Bool(b) => out.push(b.to_string()),
            serde_json::Value::Array(a) => a.iter().for_each(|x| flat(x, out)),
            _ => {}
        }
    }
    let mut lines = Vec::new();
    for (k, v) in fm {
        if matches!(k.as_str(), "tags" | "tag" | "title") {
            continue;
        }
        let mut vals = Vec::new();
        flat(v, &mut vals);
        let vals: Vec<String> = vals.into_iter().filter(|s| !s.trim().is_empty()).collect();
        if !vals.is_empty() {
            lines.push(format!("{k}: {}", vals.join(", ")));
        }
    }
    let mut s = lines.join("\n").to_lowercase();
    if s.len() > 4000 {
        let mut cut = 4000;
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s.truncate(cut);
    }
    s
}

const NAME: &str = "name";
const PATH: &str = "path";
const TAG: &str = "tag";
const CONTENT: &str = "content";

/// Tier of a name (file name or title) for the query, best 0; `None` when it misses.
fn name_tier(name: &str, q: &Query) -> Option<u8> {
    if name.is_empty() {
        return None;
    }
    let spaced = name.replace(['_', '-'], " ");
    if name == q.phrase || spaced == q.phrase {
        Some(0)
    } else if name.starts_with(&q.phrase) {
        Some(1)
    } else if name.contains(&q.phrase) {
        Some(2)
    } else if q.words.iter().all(|w| name.contains(w.as_str())) {
        Some(3)
    } else {
        None
    }
}

fn has_all(text: &str, q: &Query) -> bool {
    !text.is_empty()
        && (text.contains(&q.phrase) || q.words.iter().all(|w| text.contains(w.as_str())))
}

impl MemoryStore {
    /// The best `limit` notes for `query` (see the module docs for the ranking). Kept for
    /// callers that only want the hits; [`MemoryStore::search_page`] also counts them.
    ///
    /// Snippets are HTML-escaped text with the first match wrapped in `<b>...</b>`, the
    /// only markup they contain.
    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchHit> {
        self.search_page(query, limit, None).hits
    }

    /// Search notes, optionally only inside folder `scope` (and its sub folders).
    pub fn search_page(&self, query: &str, limit: usize, scope: Option<&str>) -> SearchPage {
        let empty = SearchPage {
            hits: Vec::new(),
            total: 0,
        };
        let q = parse(query);
        if limit == 0 || (q.words.is_empty() && q.tags.is_empty() && q.folders.is_empty()) {
            return empty;
        }
        let scope = scope
            .map(|s| s.trim().trim_matches('/').to_lowercase())
            .filter(|s| !s.is_empty() && s != "root")
            .map(|s| s + "/");

        let files = self.walk();
        let metas = self.scan_stamped(&files);
        // (tier, within-tier rank, name length, newer first, path) -> hit
        type Rank = (u8, i64, usize, std::cmp::Reverse<i64>, String);
        let mut scored: Vec<(Rank, SearchHit)> = Vec::new();

        for ((rel, name, _), (d, mtime)) in files.iter().zip(&metas) {
            let rel_l = rel.to_lowercase();
            if scope.as_deref().is_some_and(|s| !rel_l.starts_with(s)) {
                continue;
            }
            let dir_l = crate::vault::parent_folder(&rel_l);
            if !q
                .tags
                .iter()
                .all(|t| d.search_tags.iter().any(|x| x.starts_with(t.as_str())))
            {
                continue;
            }
            if !q.folders.iter().all(|f| {
                dir_l.contains(f.as_str()) || (dir_l.is_empty() && (f == "root" || f == "/"))
            }) {
                continue;
            }
            let hit = |score: usize, snippet: String, matched: &str| SearchHit {
                path: rel.clone(),
                name: name.clone(),
                folder: folder_of(rel),
                score,
                snippet,
                matched: matched.to_string(),
            };
            let rank = |tier: u8, sub: i64| -> Rank {
                (
                    tier,
                    sub,
                    name.chars().count(),
                    std::cmp::Reverse(*mtime),
                    rel.clone(),
                )
            };

            if q.words.is_empty() {
                // Filters only: every note they keep, newest first.
                let (snippet, matched) = if q.tags.is_empty() {
                    (String::new(), PATH)
                } else {
                    (html_escape(&format!("#{}", q.tags.join(" #"))), TAG)
                };
                scored.push((
                    (0, 0, 0, std::cmp::Reverse(*mtime), rel.clone()),
                    hit(1, snippet, matched),
                ));
                continue;
            }

            let name_l = name.to_lowercase();
            let title_l = d
                .title
                .as_deref()
                .map(str::to_lowercase)
                .unwrap_or_default();
            let body_l = &d.body_l;
            let tags_l: Vec<&str> = d.search_tags.iter().map(String::as_str).collect();
            let in_tags = |w: &str| tags_l.iter().any(|t| t.contains(w));
            let in_name = |w: &str| name_l.contains(w) || title_l.contains(w);

            // Distinct words found anywhere, and which field the first one is in.
            let mut hits = 0usize;
            let mut first_field: Option<&str> = None;
            for w in &q.words {
                let w = w.as_str();
                let field = if in_name(w) {
                    Some(NAME)
                } else if dir_l.contains(w) {
                    Some(PATH)
                } else if in_tags(w) {
                    Some(TAG)
                } else if body_l.contains(w) || d.fm_l.contains(w) {
                    Some(CONTENT)
                } else {
                    None
                };
                if let Some(f) = field {
                    hits += 1;
                    first_field = first_field.or(Some(f));
                }
            }
            let Some(first_field) = first_field else {
                continue;
            };

            let tags_text = tags_l.join(" ");
            let (tier, sub, matched): (u8, i64, &str) = if let Some(t) =
                [name_tier(&name_l, &q), name_tier(&title_l, &q)]
                    .into_iter()
                    .flatten()
                    .min()
            {
                (t, 0, NAME)
            } else if has_all(dir_l, &q) {
                (4, 0, PATH)
            } else if tags_l.iter().any(|t| t.contains(&q.phrase))
                || q.words.iter().all(|w| in_tags(w))
            {
                (5, 0, TAG)
            } else if has_all(&d.fm_l, &q) {
                (6, 0, CONTENT)
            } else if body_l.contains(&q.phrase) {
                (7, 0, CONTENT)
            } else if q.words.iter().all(|w| body_l.contains(w.as_str())) {
                let n: usize = q
                    .words
                    .iter()
                    .map(|w| body_l.matches(w.as_str()).take(50).count())
                    .sum();
                (8, -(n as i64), CONTENT)
            } else if hits == q.words.len() {
                (9, 0, CONTENT)
            } else {
                (10, -(hits as i64), first_field)
            };

            // The snippet shows the text around the phrase, else the first word in it.
            let snippet = if body_l.contains(&q.phrase) {
                snippet_of(&d.body, body_l, &q.phrase)
            } else {
                q.words
                    .iter()
                    .find(|w| body_l.contains(w.as_str()))
                    .and_then(|w| snippet_of(&d.body, body_l, w))
            }
            .or_else(|| {
                q.words
                    .iter()
                    .find(|w| d.fm_l.contains(w.as_str()))
                    .and_then(|w| snippet_of(&d.fm_l, &d.fm_l, w))
            })
            .or_else(|| {
                (matched == TAG)
                    .then(|| q.words.iter().find(|w| tags_text.contains(w.as_str())))
                    .flatten()
                    .and_then(|w| {
                        let tags = format!("#{}", tags_l.join(" #"));
                        snippet_of(&tags, &tags, w)
                    })
            })
            .unwrap_or_default();
            scored.push((rank(tier, sub), hit(hits, snippet, matched)));
        }

        scored.sort_by(|a, b| a.0.cmp(&b.0));
        let total = scored.len();
        SearchPage {
            hits: scored.into_iter().take(limit).map(|(_, h)| h).collect(),
            total,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn vault(tag: &str, files: &[(&str, &str)]) -> (PathBuf, MemoryStore) {
        let d = std::env::temp_dir().join(format!(
            "memora-search-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&d);
        for (p, body) in files {
            let f = d.join(p);
            fs::create_dir_all(f.parent().unwrap()).unwrap();
            fs::write(f, body).unwrap();
        }
        let s = MemoryStore::new(&d);
        (d, s)
    }

    fn paths(s: &MemoryStore, q: &str) -> Vec<String> {
        s.search(q, 50).into_iter().map(|h| h.path).collect()
    }

    #[test]
    fn parse_splits_words_and_filters() {
        let q = parse("  Rust  Notes #Lang in:Projects/Web tag:x/y in:\"My Folder\" ");
        assert_eq!(q.phrase, "rust notes");
        assert_eq!(q.words, ["rust", "notes"]);
        assert_eq!(q.tags, ["lang", "x/y"]);
        assert_eq!(q.folders, ["projects/web", "my folder"]);
        // `c#` is a word, not an empty tag filter; a lone `in:` is ignored.
        let q = parse("c# in:");
        assert_eq!(q.words, ["c"]);
        assert!(q.tags.is_empty() && q.folders.is_empty());
    }

    #[test]
    fn name_beats_body_and_prefix_beats_contains() {
        let (d, s) = vault(
            "tiers",
            &[
                ("long body.md", "all about the garden and more garden"),
                ("My garden plan.md", "x"),
                ("Garden tools.md", "x"),
                ("Garden.md", "x"),
                ("planning.md", "the garden plan lives elsewhere"),
            ],
        );
        let p = paths(&s, "garden");
        assert_eq!(
            p,
            [
                "Garden.md",
                "Garden tools.md",
                "My garden plan.md",
                "planning.md",
                "long body.md"
            ]
        );
        let hits = s.search("garden", 50);
        assert_eq!(hits[0].matched, "name");
        assert_eq!(hits[4].matched, "content");
        // Every word in the name beats the phrase in a body.
        assert_eq!(paths(&s, "plan garden")[0], "My garden plan.md");
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn title_counts_as_a_name() {
        let (d, s) = vault(
            "title",
            &[
                ("a.md", "---\ntitle: Quarterly Review\n---\nbody"),
                ("b.md", "the quarterly review is due"),
            ],
        );
        let hits = s.search("quarterly review", 10);
        assert_eq!(hits[0].path, "a.md");
        assert_eq!(hits[0].matched, "name");
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn path_and_tags_beat_content() {
        let (d, s) = vault(
            "meta",
            &[
                ("body.md", "a recipe for soup"),
                ("Recipes/soup.md", "x"),
                ("tagged.md", "#recipe\nhello"),
                ("fm.md", "---\nkind: recipe card\n---\nhello"),
            ],
        );
        let hits = s.search("recipe", 10);
        let got: Vec<(&str, &str)> = hits
            .iter()
            .map(|h| (h.path.as_str(), h.matched.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("Recipes/soup.md", "path"),
                ("tagged.md", "tag"),
                ("fm.md", "content"),
                ("body.md", "content"),
            ]
        );
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn in_and_tag_filters_scope_results() {
        let (d, s) = vault(
            "scope",
            &[
                ("Work/Web/plan.md", "#ops/deploy plan"),
                ("Work/plan.md", "#ops plan"),
                ("Home/plan.md", "#home plan"),
                ("plan.md", "plan"),
            ],
        );
        assert_eq!(paths(&s, "plan in:web"), ["Work/Web/plan.md"]);
        let mut p = paths(&s, "plan in:work");
        p.sort();
        assert_eq!(p, ["Work/Web/plan.md", "Work/plan.md"]);
        assert_eq!(paths(&s, "plan in:root"), ["plan.md"]);
        // A tag filter takes the tag or tags starting with it.
        let mut p = paths(&s, "#ops");
        p.sort();
        assert_eq!(p, ["Work/Web/plan.md", "Work/plan.md"]);
        assert_eq!(paths(&s, "tag:ops/deploy plan"), ["Work/Web/plan.md"]);
        // The API's folder scope.
        let page = s.search_page("plan", 10, Some("Home"));
        assert_eq!(page.total, 1);
        assert_eq!(page.hits[0].path, "Home/plan.md");
        assert_eq!(s.search_page("plan", 1, None).total, 4);
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn ties_go_to_shorter_then_newer() {
        let (d, s) = vault("ties", &[("alpha one.md", "x"), ("alpha two.md", "x")]);
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        fs::File::options()
            .write(true)
            .open(d.join("alpha one.md"))
            .unwrap()
            .set_modified(old)
            .unwrap();
        assert_eq!(paths(&s, "alpha"), ["alpha two.md", "alpha one.md"]);
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn some_words_still_match_after_all_words() {
        let (d, s) = vault(
            "some",
            &[
                ("one.md", "apple"),
                ("both.md", "apple banana"),
                ("none.md", "x"),
            ],
        );
        assert_eq!(paths(&s, "apple banana"), ["both.md", "one.md"]);
        fs::remove_dir_all(&d).ok();
    }
}
