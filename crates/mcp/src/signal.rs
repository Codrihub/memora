//! What just happened in the vault, for whoever is told outside Memora (webhooks). One
//! listener, set once at start; without one nothing is worked out.

use crate::outside::Stats;
use std::sync::OnceLock;

/// Who did something in the vault.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum By {
    /// The owner, by their user name.
    You(String),
    /// An API key or Mnemo.
    Agent { id: String, name: String },
    /// Someone in the vault folder, without Memora.
    #[default]
    Outside,
}

/// The notes one write changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Notes {
    pub created: Vec<String>,
    pub updated: Vec<String>,
    pub deleted: Vec<String>,
    /// (from, to)
    pub moved: Vec<(String, String)>,
    pub by: By,
    /// How many more changes were to notes a privacy rule covers: they are named to no one.
    pub private: usize,
}

impl Notes {
    fn len(&self) -> usize {
        self.created.len() + self.updated.len() + self.deleted.len() + self.moved.len()
    }

    fn hide(&mut self, private: impl Fn(&str) -> bool) {
        let all = self.len();
        for l in [&mut self.created, &mut self.updated, &mut self.deleted] {
            l.retain(|p| !private(p));
        }
        self.moved.retain(|(a, b)| !private(a) && !private(b));
        self.private += all - self.len();
    }
}

/// Safe metadata for a relay lifecycle event (never contains message body or reply text).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelaySignal {
    pub event: &'static str,
    pub request_id: String,
    pub from_id: String,
    pub from_name: String,
    pub to_id: String,
    pub to_name: String,
    pub status: String,
    pub depth: i64,
    pub held: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signal {
    Notes(Notes),
    /// A change to these paths waits for the owner.
    Waiting {
        paths: Vec<String>,
        by: By,
        why: String,
    },
    /// A relay request was queued or finished (`relay.asked`, `relay.answered`, `relay.failed`).
    Relay(RelaySignal),
}

type Listener = dyn Fn(Signal) + Send + Sync;
static LISTENER: OnceLock<Box<Listener>> = OnceLock::new();

/// Hear every signal. `f` runs on the thread of the write, so it only takes note.
pub fn listen(f: Box<Listener>) {
    let _ = LISTENER.set(f);
}

pub(crate) fn send(s: Signal) {
    if let Some(f) = LISTENER.get() {
        f(s);
    }
}

pub(crate) fn relay(r: RelaySignal) {
    send(Signal::Relay(r));
}

/// One write's changes, without the notes `private` says yes to. A note that went and one that came with the same size and time are
/// one move: a rename leaves both alone.
pub(crate) fn notes(
    before: &Stats,
    now: &Stats,
    put: &[&str],
    gone: &[&str],
    by: By,
    private: impl Fn(&str) -> bool,
) {
    if LISTENER.get().is_some() {
        let mut n = sort(before, now, put, gone, by);
        n.hide(private);
        send(Signal::Notes(n));
    }
}

fn sort(before: &Stats, now: &Stats, put: &[&str], gone: &[&str], by: By) -> Notes {
    let mut out = Notes {
        by,
        ..Default::default()
    };
    let mut gone: Vec<&str> = gone.to_vec();
    for p in put {
        if before.contains_key(*p) {
            out.updated.push(p.to_string());
            continue;
        }
        let from = gone
            .iter()
            .position(|g| before.get(*g).is_some() && before.get(*g) == now.get(*p));
        match from {
            Some(i) => out.moved.push((gone.remove(i).to_string(), p.to_string())),
            None => out.created.push(p.to_string()),
        }
    }
    out.deleted = gone.into_iter().map(str::to_string).collect();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_write_is_sorted_into_what_it_did() {
        let of = |l: &[(&str, i64)]| -> Stats {
            l.iter().map(|(p, t)| (p.to_string(), (*t, 5))).collect()
        };
        let before = of(&[("a.md", 1), ("b.md", 2), ("c.md", 3)]);
        let now = of(&[("a.md", 9), ("Work/b.md", 2), ("new.md", 9)]);
        let put = ["a.md", "Work/b.md", "new.md"];
        let mut n = sort(
            &before,
            &now,
            &put,
            &["b.md", "c.md"],
            By::You("ann".into()),
        );
        assert_eq!(
            n,
            Notes {
                created: vec!["new.md".into()],
                updated: vec!["a.md".into()],
                deleted: vec!["c.md".into()],
                moved: vec![("b.md".into(), "Work/b.md".into())],
                by: By::You("ann".into()),
                private: 0,
            }
        );
        // A private note is counted, never named: neither where it was nor where it went.
        n.hide(|p| p == "Work/b.md" || p == "c.md");
        assert_eq!((n.private, n.moved.len(), n.deleted.len()), (2, 0, 0));
    }
}
