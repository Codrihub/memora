//! Note search: one ranking for every search box, the web API and agent tools.
//!
//! A query is plain words plus optional filters: `#tag` / `tag:tag` (a tag, or a tag
//! starting with it) and `in:folder` / `folder:folder` (the note's folder path contains
//! it; `in:"two words"` for spaces). Notes are ranked in tiers, best first:
//!
//! 1. name (file name or title): exact, starts with the query, contains it, contains
//!    every word;
//! 2. every word in the name or the folder it is in; a heading, or a card or lane of a
//!    board, that has every word;
//! 3. metadata: folder path, then tags, then frontmatter values;
//! 4. the query as a phrase in the text;
//! 5. the words wherever they stand, by how much of the question the note answers: a word
//!    most notes have hardly counts, one in the name more than one in the text, and one that
//!    a short note repeats more than one lost in a long log.
//!
//! A word that no note has is taken for the nearest one that is there ([`crate::near`]).
//!
//! Within a tier shorter names come first, then newer notes; in 4 and 5 what they answer.

use crate::near::{self, Word};
use crate::{cached, folder_of, html_escape, snippet_of, MemoryStore, Place, SearchHit};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex, OnceLock};

/// One page of search results and how many notes matched in all.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SearchPage {
    pub hits: Vec<SearchHit>,
    pub total: usize,
    /// Words nobody wrote, with what they were taken for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub corrected: Vec<(String, String)>,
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

/// Most parts of one note that are looked at, and the longest text of one.
const PLACES_MAX: usize = 3000;
const PLACE_MAX: usize = 400;

/// The headings of a note, or the lanes and cards of a board.
pub(crate) fn places(content: &str) -> Vec<(Place, String)> {
    let one = |kind: &str, text: &str, lane: Option<&str>| {
        let text: String = text.trim().chars().take(PLACE_MAX).collect();
        let lower = text.to_lowercase();
        let place = Place {
            kind: kind.into(),
            text,
            lane: lane.map(str::to_string),
        };
        (!lower.is_empty()).then_some((place, lower))
    };
    let mut out = Vec::new();
    if crate::vault::kanban::is_board(content) {
        let board = crate::vault::kanban::Board::parse(content).to_json(None);
        for l in board["lanes"].as_array().into_iter().flatten() {
            let lane = l["title"].as_str().unwrap_or("");
            out.extend(one("lane", lane, None));
            for c in l["cards"].as_array().into_iter().flatten() {
                out.extend(one("card", c["text"].as_str().unwrap_or(""), Some(lane)));
            }
        }
    } else {
        let mut fence = false;
        for line in content.lines() {
            if line.trim_start().starts_with("```") {
                fence = !fence;
            }
            let text = line.trim_start_matches('#');
            if !fence && (1..=6).contains(&(line.len() - text.len())) && text.starts_with(' ') {
                out.extend(one("heading", text, None));
            }
        }
    }
    out.truncate(PLACES_MAX);
    out
}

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

/// Longest title a hit carries (characters).
const TITLE_MAX: usize = 120;

/// The title to show beside the file name: `None` when it only repeats the name.
fn own_title(title: Option<&str>, name: &str) -> Option<String> {
    let plain = |s: &str| {
        s.replace(['_', '-'], " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let title = title?.trim();
    (!title.is_empty() && plain(title) != plain(name))
        .then(|| title.chars().take(TITLE_MAX).collect())
}

impl MemoryStore {
    /// Add `title` to every note in `v` (an object with its `path` and `name`) whose own title says
    /// more than its file name, so ten notes called `Index` can be told apart in any list.
    pub fn name_titles(&self, v: &mut serde_json::Value) {
        fn is_note(v: &serde_json::Value) -> bool {
            v["path"].is_string() && v["name"].is_string() && v.get("title").is_none()
        }
        fn any(v: &serde_json::Value) -> bool {
            match v {
                serde_json::Value::Array(a) => a.iter().any(any),
                serde_json::Value::Object(o) => is_note(v) || o.values().any(any),
                _ => false,
            }
        }
        fn put(v: &mut serde_json::Value, titles: &std::collections::HashMap<&str, String>) {
            if is_note(v) {
                let title = v["path"].as_str().and_then(|p| titles.get(p)).cloned();
                if let Some(t) = title {
                    v["title"] = t.into();
                }
            }
            match v {
                serde_json::Value::Array(a) => a.iter_mut().for_each(|x| put(x, titles)),
                serde_json::Value::Object(o) => o.values_mut().for_each(|x| put(x, titles)),
                _ => {}
            }
        }
        if !any(v) {
            return;
        }
        let files = self.walk();
        let titles: std::collections::HashMap<&str, String> = files
            .iter()
            .zip(self.scan_stamped(&files))
            .filter_map(|((rel, name, _), (d, _))| {
                Some((rel.as_str(), own_title(d.title.as_deref(), name)?))
            })
            .collect();
        put(v, &titles);
    }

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
            corrected: Vec::new(),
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
        // The notes the filters keep.
        let kept: Vec<Seen> = files
            .iter()
            .zip(&metas)
            .filter_map(|((rel, name, _), (d, mtime))| {
                let rel_l = rel.to_lowercase();
                if scope.as_deref().is_some_and(|s| !rel_l.starts_with(s)) {
                    return None;
                }
                let dir_l = crate::vault::parent_folder(&rel_l).to_string();
                let tagged = |t: &String| d.search_tags.iter().any(|x| x.starts_with(t.as_str()));
                let inside = |f: &String| {
                    dir_l.contains(f.as_str()) || (dir_l.is_empty() && (f == "root" || f == "/"))
                };
                (q.tags.iter().all(tagged) && q.folders.iter().all(inside)).then(|| Seen {
                    rel,
                    name,
                    mtime: *mtime,
                    name_l: name.to_lowercase(),
                    title_l: d.title.as_deref().unwrap_or_default().to_lowercase(),
                    dir_l,
                    d,
                })
            })
            .collect();
        // (tier, within-tier rank, name length, newer first, path) -> hit
        type Rank<'a> = (u8, i64, usize, std::cmp::Reverse<i64>, &'a str);
        let mut scored: Vec<(Rank, SearchHit)> = Vec::new();
        let rank = |n: &Seen<'_>, tier: u8, sub: i64| -> (u8, i64, usize, std::cmp::Reverse<i64>) {
            let long = n.name.chars().count();
            (tier, sub, long, std::cmp::Reverse(n.mtime))
        };

        if q.words.is_empty() {
            // Filters only: every note they keep, newest first.
            for n in &kept {
                let (snippet, matched) = if q.tags.is_empty() {
                    (String::new(), PATH)
                } else {
                    (html_escape(&format!("#{}", q.tags.join(" #"))), TAG)
                };
                let r = (0, 0, 0, std::cmp::Reverse(n.mtime), n.rel.as_str());
                scored.push((r, n.hit(1, snippet, matched, None)));
            }
            scored.sort_by(|a, b| a.0.cmp(&b.0));
            return SearchPage {
                total: scored.len(),
                hits: scored.into_iter().take(limit).map(|(_, h)| h).collect(),
                corrected: Vec::new(),
            };
        }

        let mut asked: Vec<Word> = q.words.iter().map(|w| Word::new(w)).collect();
        let count = |w: &Word| kept.iter().filter(|n| n.field(w).is_some()).count();
        let found = near::understand(&mut asked, || vocabulary(&kept), count);
        let corrected: Vec<(String, String)> = asked
            .iter()
            .filter(|w| !kept.iter().any(|n| n.field(&Word::new(&w.text)).is_some()))
            .filter_map(|w| Some((w.text.clone(), w.near.first()?.clone())))
            .collect();
        // The phrase as it was meant.
        let mut q = q;
        for (a, b) in &corrected {
            q.phrase = q.phrase.replace(a.as_str(), b);
        }
        q.words = asked
            .iter()
            .map(|w| {
                let meant = corrected.iter().find(|c| c.0 == w.text);
                meant.map_or(&w.text, |c| &c.1).clone()
            })
            .collect();
        let says: Vec<f64> = found.iter().map(|n| near::weight(*n, kept.len())).collect();

        // How much of the question a note answers: what each word says (a rare one more), times
        // where it stands and how often for the length of the note, and all of that less the
        // more of the question is missing.
        let bytes = kept.iter().map(|n| n.d.body_l.len()).sum::<usize>();
        let usual = (bytes as f64 / kept.len().max(1) as f64).max(1.0);
        let asks: f64 = says.iter().sum();
        let says_in_all = |n: &Seen<'_>| -> f64 {
            let d = n.d;
            let long = (d.body_l.len() as f64 / usual).min(8.0);
            let (mut sum, mut has) = (0.0, 0.0);
            // One card of two hundred says less about a board than one of ten.
            let part = (10.0 / d.places.len().max(10) as f64).sqrt();
            for (w, says) in asked.iter().zip(&says) {
                // `the` inside of `Other` is no word of that name.
                let begins = |t: &str| w.spellings().any(|x| near::begins_a_word(t, x));
                let formed = |t: &str| w.form_in(t).is_some();
                let placed = |f: &dyn Fn(&str) -> bool| d.places.iter().any(|p| f(&p.1));
                let mut much = if begins(&n.name_l) || begins(&n.title_l) {
                    4.0
                } else if formed(&n.name_l) || formed(&n.title_l) {
                    2.5
                } else if placed(&begins) {
                    2.5 * part
                } else if begins(&n.dir_l) || d.search_tags.iter().any(|t| begins(t)) {
                    2.0
                } else if placed(&formed) {
                    1.5 * part
                } else if begins(&d.fm_l) {
                    1.0
                } else {
                    0.0
                };
                let small = w.text.chars().count();
                let mut times: f64 = 0.0;
                for x in w.spellings() {
                    for (at, _) in d.body_l.match_indices(x).take(60) {
                        let whole = d.body_l[..at]
                            .chars()
                            .next_back()
                            .is_none_or(|c| !c.is_alphanumeric());
                        // `bayar` inside of `membayar` is that word, `the` inside of `other` is not.
                        times += if whole {
                            1.0
                        } else if small > 4 {
                            0.5
                        } else {
                            0.1
                        };
                    }
                }
                if times == 0.0 && formed(&d.body_l) {
                    times = 0.4;
                }
                much += 2.2 * times / (times + 1.2 * (0.5 + 0.5 * long));
                // A word of two letters says little, however rare it is here.
                let says = if small < 3 { says * 0.2 } else { *says };
                sum += much * says;
                if much > 0.0 {
                    has += says;
                }
            }
            sum * (has / asks.max(0.01)).min(1.0).powi(2)
        };

        // The words that say the most first: a snippet shows one of these.
        let mut telling: Vec<&Word> = asked.iter().collect();
        telling.sort_by_key(|w| {
            let said = asked.iter().position(|x| x == *w).map_or(0.0, |i| says[i]);
            (w.text.chars().count() < 3, -((said * 1000.0) as i64))
        });

        for n in &kept {
            let d = n.d;
            // Which field each word is in first, and what that says in all.
            let fields: Vec<Option<&str>> = asked.iter().map(|w| n.field(w)).collect();
            let form = |w: &Word| {
                let at = |t: &str| w.form_in(t).is_some();
                at(&n.name_l) || at(&n.title_l) || at(&d.body_l)
            };
            let Some(first_field) = fields.iter().flatten().next().or_else(|| {
                // None of the words, but another form of one.
                asked.iter().any(form).then_some(&CONTENT)
            }) else {
                continue;
            };
            let all = |text: &str| {
                !text.is_empty()
                    && (text.contains(&q.phrase) || asked.iter().all(|w| w.in_text(text).is_some()))
            };
            // The part of the note that has them all; the phrase as asked beats loose words.
            let place = || {
                let phrase = d.places.iter().find(|p| p.1.contains(&q.phrase));
                phrase.or_else(|| d.places.iter().find(|p| all(&p.1)))
            };
            let tags_l: Vec<&str> = d.search_tags.iter().map(String::as_str).collect();
            let in_tags = |w: &Word| tags_l.iter().any(|t| w.in_text(t).is_some());
            // `memora bugs` is the note Bugs in the folder Memora.
            let in_name =
                |w: &Word| w.in_text(&n.name_l).is_some() || w.in_text(&n.title_l).is_some();
            let in_address = |w: &Word| in_name(w) || w.in_text(&n.dir_l).is_some();
            let mut part = None;
            let (tier, sub, matched): (u8, i64, &str) = if let Some(t) =
                [name_tier(&n.name_l, &q), name_tier(&n.title_l, &q)]
                    .into_iter()
                    .flatten()
                    .min()
            {
                (t, 0, NAME)
            } else if asked.len() > 1 && asked.iter().all(in_address) && asked.iter().any(in_name) {
                // The nearest folder with the least besides.
                let near = n.dir_l.rsplit('/').next().unwrap_or_default();
                let other = !asked.iter().any(|w| w.in_text(near).is_some());
                (
                    4,
                    (near.len() + n.name_l.len()) as i64 + i64::from(other) * 100,
                    NAME,
                )
            } else if let Some(p) = place() {
                part = Some(&p.0);
                (5, i64::from(!p.1.contains(&q.phrase)), "")
            } else if all(&n.dir_l) {
                (6, 0, PATH)
            } else if tags_l.iter().any(|t| t.contains(&q.phrase)) || asked.iter().all(in_tags) {
                (7, 0, TAG)
            } else if all(&d.fm_l) {
                (8, 0, CONTENT)
            } else if d.body_l.contains(&q.phrase) {
                (9, -((says_in_all(n) * 1000.0) as i64), CONTENT)
            } else {
                (10, -((says_in_all(n) * 1000.0) as i64), first_field)
            };

            // The snippet shows the text around the phrase, else the first word in it.
            let around = |text: &str, lower: &str| {
                telling.iter().find_map(|w| {
                    let x = w.in_text(lower).or_else(|| w.form_in(lower))?;
                    snippet_of(text, lower, x)
                })
            };
            let snippet = part
                .map(|p| {
                    let lower = p.text.to_lowercase();
                    let whole = lower.contains(&q.phrase);
                    let s = whole.then(|| snippet_of(&p.text, &lower, &q.phrase));
                    s.flatten()
                        .or_else(|| around(&p.text, &lower))
                        .unwrap_or_default()
                })
                .or_else(|| {
                    let whole = d.body_l.contains(&q.phrase);
                    whole.then(|| snippet_of(&d.body, &d.body_l, &q.phrase))?
                })
                .or_else(|| around(&d.body, &d.body_l))
                .or_else(|| around(&d.fm_l, &d.fm_l))
                .or_else(|| {
                    let tags = format!("#{}", tags_l.join(" #"));
                    (matched == TAG).then(|| around(&tags, &tags)).flatten()
                })
                .unwrap_or_default();
            let matched = part.map_or(matched, |p| p.kind.as_str());
            let (a, b, c, e) = rank(n, tier, sub);
            scored.push((
                (a, b, c, e, n.rel.as_str()),
                n.hit(
                    fields.iter().flatten().count(),
                    snippet,
                    matched,
                    part.cloned(),
                ),
            ));
        }

        scored.sort_by(|a, b| a.0.cmp(&b.0));
        // Of the notes that only share some words with the question, those that have nothing but one
        // that stands everywhere are no answer.
        let some = |r: &Rank| (r.0 == 10).then_some(r.1);
        if let Some(best) = scored.iter().find_map(|(r, _)| some(r)) {
            let whole = |h: &SearchHit| h.score >= asked.len();
            scored.retain(|(r, h)| whole(h) || some(r).is_none_or(|x| x * 4 <= best));
        }
        SearchPage {
            total: scored.len(),
            hits: scored.into_iter().take(limit).map(|(_, h)| h).collect(),
            corrected,
        }
    }
}

/// Every word of these notes with how many of them have it. Kept while nothing changes: somebody
/// types on, and each letter is a search. Only of the notes that this search may see.
fn vocabulary(kept: &[Seen]) -> Arc<near::Known> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    static LAST: Mutex<Vec<(u64, Arc<near::Known>)>> = Mutex::new(Vec::new());
    let mut h = DefaultHasher::new();
    kept.iter().for_each(|n| (n.rel, n.mtime).hash(&mut h));
    let key = h.finish();
    let last = || LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, v)) = last().iter().find(|x| x.0 == key) {
        return v.clone();
    }
    let mut known = near::Known::new();
    for n in kept {
        let named = format!("{} {} {}", n.name_l, n.title_l, n.dir_l);
        let mut all = near::words(&named);
        all.extend(n.d.words.iter().cloned());
        all.extend(n.d.search_tags.iter().cloned());
        all.into_iter()
            .for_each(|w| *known.entry(w).or_default() += 1);
    }
    let known = Arc::new(known);
    let mut last = last();
    last.insert(0, (key, known.clone()));
    last.truncate(4);
    known
}

/// A note as one search sees it.
struct Seen<'a> {
    rel: &'a String,
    name: &'a String,
    mtime: i64,
    d: &'a crate::NoteMeta,
    name_l: String,
    title_l: String,
    dir_l: String,
}

impl Seen<'_> {
    /// The first field that has the word.
    fn field(&self, w: &Word) -> Option<&'static str> {
        if w.in_text(&self.name_l).is_some() || w.in_text(&self.title_l).is_some() {
            Some(NAME)
        } else if w.in_text(&self.dir_l).is_some() {
            Some(PATH)
        } else if self.d.search_tags.iter().any(|t| w.in_text(t).is_some()) {
            Some(TAG)
        } else if w.in_text(&self.d.body_l).is_some()
            || w.in_text(&self.d.fm_l).is_some()
            || self.d.places.iter().any(|p| w.in_text(&p.1).is_some())
        {
            Some(CONTENT)
        } else {
            None
        }
    }

    fn hit(&self, score: usize, snippet: String, why: &str, place: Option<Place>) -> SearchHit {
        SearchHit {
            path: self.rel.clone(),
            name: self.name.clone(),
            title: own_title(self.d.title.as_deref(), self.name),
            folder: folder_of(self.rel),
            score,
            snippet,
            matched: why.to_string(),
            place,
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
    fn boards_headings_and_slips_are_found() {
        let board = "---\nkanban-plugin: board\n---\n\n## To buy\n\n- [ ] Oat milk for Ann\n\n## Done\n\n- [x] Bread\n";
        let (d, s) = vault(
            "places",
            &[
                ("Shop.md", board),
                (
                    "Guide.md",
                    "# Guide\n\n## Winter tyres\n\nchange them in the autumn\n",
                ),
                (
                    "Long.md",
                    "the milk and the oat and the rest, for the family\n",
                ),
                ("Other.md", "the family and the rest\n"),
            ],
        );
        let h = &s.search("oat milk", 10)[0];
        let place = h.place.as_ref().unwrap();
        assert_eq!((h.path.as_str(), h.matched.as_str()), ("Shop.md", "card"));
        assert_eq!(place.lane.as_deref(), Some("To buy"));
        assert!(h.snippet.contains("<b>"), "{}", h.snippet);
        assert_eq!(s.search("to buy", 10)[0].matched, "lane");
        let h = &s.search("winter tyres", 10)[0];
        assert_eq!(
            (h.path.as_str(), h.matched.as_str()),
            ("Guide.md", "heading")
        );
        // A slip of the finger, and what it was taken for.
        let p = s.search_page("wintre tyres", 10, None);
        assert_eq!(p.hits[0].path, "Guide.md");
        assert_eq!(p.corrected, [("wintre".to_string(), "winter".to_string())]);
        // Small words do not bring in notes that share nothing else.
        assert_eq!(paths(&s, "where are the tyres")[0], "Guide.md");
        assert!(!paths(&s, "where are the tyres").contains(&"Other.md".to_string()));
        fs::remove_dir_all(d).ok();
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
    fn a_hit_carries_the_title_when_it_says_more_than_the_name() {
        let (d, s) = vault(
            "titles",
            &[
                ("House/Index.md", "---\ntitle: House project\n---\nwalls\n"),
                ("Food/Index.md", "# Recipes\n\nwalls of cake\n"),
                ("My_plan.md", "# My plan\n\nwalls\n"),
                ("bare.md", "walls\n"),
            ],
        );
        let title = |p: &str| {
            let hits = s.search("walls", 10);
            hits.into_iter().find(|h| h.path == p).unwrap().title
        };
        assert_eq!(title("House/Index.md").as_deref(), Some("House project"));
        assert_eq!(title("Food/Index.md").as_deref(), Some("Recipes"));
        assert_eq!(title("My_plan.md"), None);
        assert_eq!(title("bare.md"), None);
        fs::remove_dir_all(d).ok();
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
                "long body.md",
                "planning.md"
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
