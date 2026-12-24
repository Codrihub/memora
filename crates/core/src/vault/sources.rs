//! Where a note's information comes from: the `sources` list of its frontmatter.
//!
//! Each source is one line of text: a URL, a file or note path, or a few words (how it is
//! known, what happened when). A note whose writer was asked for sources and gave none holds
//! `sources: "-"`, which reads as "not verified yet".

use super::*;

/// The frontmatter field.
pub const FIELD: &str = "sources";
/// The value of a note whose source is not known.
const UNKNOWN: &str = "-";
const MAX_SOURCES: usize = 50;
const MAX_LEN: usize = 1000;

/// What a write says about sources.
#[derive(Debug, Clone, Default)]
pub struct Sources {
    given: Vec<String>,
    /// The writer must give them: a note left without any says so.
    required: bool,
}

impl Sources {
    /// A `sources` argument as a list. An app that has not read the tool's new shape yet sends
    /// the list as text (`["https://…"]`), or one source on its own.
    pub fn as_list(arg: &Value) -> Value {
        match arg {
            Value::String(s) => serde_json::from_str::<Value>(s)
                .ok()
                .filter(Value::is_array)
                .unwrap_or_else(|| json!([s])),
            other => other.clone(),
        }
    }

    /// From a tool's `sources` argument (a list of strings; absent = none given).
    pub fn from_arg(arg: Option<&Value>, required: bool) -> MResult<Self> {
        let mut given: Vec<String> = Vec::new();
        let list = arg.map(Self::as_list);
        for v in list
            .as_ref()
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(s) = v.as_str() else {
                return err("sources must be a list of strings (URLs, paths or a few words)");
            };
            let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
            if s.is_empty() || s == UNKNOWN || given.contains(&s) {
                continue;
            }
            if s.chars().count() > MAX_LEN {
                return err(format!("a source is at most {MAX_LEN} characters"));
            }
            given.push(s);
        }
        Ok(Self { given, required })
    }

    /// `text` as it is saved: its own sources, or those of the version it replaces (`old`),
    /// plus the ones given. Text without any stays as it is unless they are required.
    pub(crate) fn stamp(&self, old: Option<&str>, text: String) -> String {
        if frontmatter_problem(&text).is_some() {
            return text;
        }
        let own = sources_in(&text);
        let mut all = own
            .clone()
            .or_else(|| old.and_then(sources_in))
            .unwrap_or_default();
        for s in &self.given {
            if !all.contains(s) {
                all.push(s.clone());
            }
        }
        all.truncate(MAX_SOURCES);
        if own.as_ref() == Some(&all) {
            return text;
        }
        if all.is_empty() && (!self.required || is_board(&text)) {
            return text;
        }
        with_sources(&text, &all)
    }
}

/// A Kanban board lists tasks, not knowledge: it is never marked as unverified.
fn is_board(text: &str) -> bool {
    let (fm, _) = split_frontmatter(text);
    parse_frontmatter(&fm)
        .iter()
        .any(|(k, _)| k == "kanban-plugin")
}

/// The sources of a note: `None` without the field, an empty list when it says they are
/// not known.
pub fn sources_in(text: &str) -> Option<Vec<String>> {
    let (fm, _) = split_frontmatter(text);
    let (_, v) = parse_frontmatter(&fm)
        .into_iter()
        .find(|(k, _)| k == FIELD)?;
    let items = match v {
        Value::Array(a) => a
            .iter()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect(),
        Value::String(s) => vec![s],
        _ => Vec::new(),
    };
    Some(
        items
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && s != UNKNOWN)
            .collect(),
    )
}

impl MemoryStore {
    /// The sources of the note at `path` (see [`sources_in`]).
    pub fn sources_of(&self, path: &str) -> Option<Vec<String>> {
        let ap = self.resolve(&norm_note_path(path)).ok()?;
        sources_in(&self.read(&ap)?)
    }
}

/// `text` with exactly these sources; none writes the field as not known.
fn with_sources(text: &str, sources: &[String]) -> String {
    let (fm_text, body) = split_frontmatter(text);
    let mut fm = FmLines::parse(&fm_text);
    if sources.is_empty() {
        fm.set(FIELD, quoted(UNKNOWN));
    } else {
        fm.set_block(FIELD, sources.iter().map(|s| yaml_item(s)));
    }
    let body = if fm_text.is_empty() {
        format!("\n{body}")
    } else {
        body
    };
    format!("---\n{}---{body}", fm.render())
}

/// A list item as YAML takes it: plain when that is safe, else in double quotes.
fn yaml_item(s: &str) -> String {
    let plain_start = s.starts_with(|c: char| c.is_alphanumeric() || c == '/');
    let special = s.contains(": ") || s.contains(" #") || s.ends_with(':') || s.contains('"');
    // Words YAML reads as something other than text.
    let typed = matches!(
        s.to_ascii_lowercase().as_str(),
        "true" | "false" | "yes" | "no" | "on" | "off" | "null"
    ) || s.parse::<f64>().is_ok();
    if plain_start && !special && !typed {
        s.to_string()
    } else {
        quoted(s)
    }
}

fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sources(given: &[&str], required: bool) -> Sources {
        Sources::from_arg(Some(&json!(given)), required).unwrap()
    }

    #[test]
    fn every_kind_of_source_reads_back_as_written() {
        let given = [
            "https://example.com/a?b=1,2#c",
            "Tech/Notes.md",
            "[[Meeting]]",
            "Recap: called the shop, \"next week\" they said",
            "C:\\docs\\plan.pdf",
            "- a dash first",
            "2026",
        ];
        let text = sources(&given, false).stamp(None, "# Title\n\nBody\n".into());
        assert_eq!(sources_in(&text).unwrap(), given);
        assert!(text.ends_with("---\n# Title\n\nBody\n"), "{text}");
        let again = sources(&["https://example.com/new"], false).stamp(None, text.clone());
        assert_eq!(sources_in(&again).unwrap().len(), given.len() + 1);
        assert_eq!(sources(&given, true).stamp(None, text.clone()), text);
    }

    #[test]
    fn a_list_sent_as_text_is_still_a_list() {
        let of = |v: Value| Sources::from_arg(Some(&v), false).unwrap().given;
        assert_eq!(of(json!("[\"a.md\", \"b, c\"]")), ["a.md", "b, c"]);
        assert_eq!(of(json!("https://e.com/a, b")), ["https://e.com/a, b"]);
        assert_eq!(of(json!("[[Plan]]")), ["[[Plan]]"]);
        assert!(of(json!("")).is_empty() && of(Value::Null).is_empty());
        assert!(Sources::from_arg(Some(&json!([5])), false).is_err());
    }

    #[test]
    fn other_fields_and_the_body_stay_as_they_are() {
        let old = "---\ntitle: A\ntags:\n  - one\n  - two\n---\n\nBody --- here\n";
        let new = sources(&["x.md"], false).stamp(None, old.into());
        assert_eq!(
            new,
            "---\ntitle: A\ntags:\n  - one\n  - two\nsources:\n  - x.md\n---\n\nBody --- here\n"
        );
    }

    #[test]
    fn a_note_without_sources_is_marked_only_when_they_are_required() {
        let plain = "Body\n".to_string();
        assert_eq!(sources(&[], false).stamp(None, plain.clone()), plain);
        let marked = sources(&[], true).stamp(None, plain);
        assert_eq!(marked, "---\nsources: \"-\"\n---\nBody\n");
        assert_eq!(sources_in(&marked), Some(Vec::new()));
        let found = sources(&["https://e.com"], true).stamp(None, marked);
        assert_eq!(sources_in(&found).unwrap(), ["https://e.com"]);
        let board = "---\nkanban-plugin: basic\n---\n\n## To do\n".to_string();
        assert_eq!(sources(&[], true).stamp(None, board.clone()), board);
    }

    #[test]
    fn a_rewrite_that_forgets_the_sources_keeps_them() {
        let old = "---\nsources:\n  - a.md\n---\nOld\n";
        let new = sources(&["b.md"], true).stamp(Some(old), "New\n".into());
        assert_eq!(sources_in(&new).unwrap(), ["a.md", "b.md"]);
    }
}
