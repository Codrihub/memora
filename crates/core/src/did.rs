//! What was just done to folders and images, for whoever is told outside Memora (webhooks).
//! Notes are compared before and after a write instead (see `memora_mcp::signal`).

use std::sync::OnceLock;

/// One thing done in the vault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Did {
    pub what: What,
    pub path: String,
    /// Where it was before a move.
    pub from: Option<String>,
    /// Who the call acts for, by name.
    pub by: String,
    /// The API key or `mnemo`, when it is an agent's call and that is known.
    pub agent: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    FolderCreated,
    FolderMoved,
    FolderDeleted,
    ImageAdded,
    ImageDeleted,
}

type Listener = dyn Fn(Did) + Send + Sync;
static LISTENER: OnceLock<Box<Listener>> = OnceLock::new();

/// Hear every one. `f` runs on the thread of the write, so it only takes note.
pub fn listen(f: Box<Listener>) {
    let _ = LISTENER.set(f);
}

pub(crate) fn did(what: What, path: &str, from: Option<&str>) {
    if let Some(f) = LISTENER.get() {
        let who = crate::vault::DeletedBy::current();
        let text = |k: &str| Some(who.as_ref()?.get(k)?.as_str()?.to_string());
        f(Did {
            what,
            path: path.to_string(),
            from: from.map(str::to_string),
            by: text("name")
                .or_else(crate::vault::author)
                .unwrap_or_default(),
            agent: (text("kind").as_deref() == Some("agent"))
                .then(|| text("id"))
                .flatten(),
        });
    }
}
