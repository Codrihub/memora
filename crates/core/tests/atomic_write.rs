//! `write_atomic`: a save replaces the note whole, keeps what the file is (links, mode,
//! read-only), falls back to writing in place where a temp file cannot be made, and
//! leaves no temp files behind.
use memora_core::vault::{sweep_temp_files, write_atomic, TEMP_PREFIX};
use std::path::{Path, PathBuf};

fn fresh_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "memora-atomic-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Temp files of a save left in `dir`.
fn leftovers(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with(TEMP_PREFIX))
        .collect()
}

#[test]
fn write_atomic_replaces_and_cleans_up() {
    let d = fresh_dir("replace");
    let f = d.join("note.md");
    std::fs::write(&f, "old").unwrap();
    write_atomic(&f, "new contents").unwrap();
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "new contents");
    let created = d.join("created.md");
    write_atomic(&created, "created").unwrap();
    assert_eq!(std::fs::read_to_string(&created).unwrap(), "created");
    assert!(leftovers(&d).is_empty(), "{:?}", leftovers(&d));
    std::fs::remove_dir_all(&d).ok();
}

/// A note whose name is at the file-name limit still saves (the temp name is short).
#[test]
fn write_atomic_handles_a_name_at_the_limit() {
    let d = fresh_dir("long");
    let f = d.join(format!("{}.md", "n".repeat(252)));
    std::fs::write(&f, "old").unwrap();
    write_atomic(&f, "new").unwrap();
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "new");
    std::fs::remove_dir_all(&d).ok();
}

#[cfg(unix)]
#[test]
fn write_atomic_keeps_links_and_modes() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let d = fresh_dir("links");
    // A symlinked note: the link stays a link and its target gets the text.
    let target = d.join("real.md");
    std::fs::write(&target, "old").unwrap();
    let link = d.join("link.md");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    write_atomic(&link, "through the link").unwrap();
    assert!(std::fs::symlink_metadata(&link)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "through the link"
    );

    // A hard-linked note: both names still show the same, new text.
    let other = d.join("other-name.md");
    std::fs::hard_link(&target, &other).unwrap();
    write_atomic(&target, "both names").unwrap();
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "both names");
    assert_eq!(std::fs::metadata(&target).unwrap().nlink(), 2);

    // The file's mode survives the replace.
    let m = d.join("mode.md");
    std::fs::write(&m, "x").unwrap();
    std::fs::set_permissions(&m, std::fs::Permissions::from_mode(0o640)).unwrap();
    write_atomic(&m, "y").unwrap();
    assert_eq!(std::fs::metadata(&m).unwrap().mode() & 0o777, 0o640);
    std::fs::remove_dir_all(&d).ok();
}

/// A read-only note is not swapped for a writable copy: the save is the plain write it
/// always was (refused, except for root), and the file stays read-only.
#[cfg(unix)]
#[test]
fn write_atomic_leaves_a_read_only_note_read_only() {
    use std::os::unix::fs::PermissionsExt;
    let d = fresh_dir("ronote");
    let f = d.join("note.md");
    std::fs::write(&f, "old").unwrap();
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o444)).unwrap();
    let res = write_atomic(&f, "new");
    let text = std::fs::read_to_string(&f).unwrap();
    assert_eq!(
        std::fs::metadata(&f).unwrap().permissions().mode() & 0o777,
        0o444
    );
    match res {
        Ok(()) => assert_eq!(text, "new"),
        Err(_) => assert_eq!(text, "old"),
    }
    assert!(leftovers(&d).is_empty());
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
    std::fs::remove_dir_all(&d).ok();
}

/// A folder the server may not create files in, but whose note it may write: the save
/// falls back to writing the note in place, as before.
#[cfg(unix)]
#[test]
fn write_atomic_falls_back_when_the_folder_is_read_only() {
    use std::os::unix::fs::PermissionsExt;
    let d = fresh_dir("rofolder");
    let f = d.join("note.md");
    std::fs::write(&f, "old").unwrap();
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o555)).unwrap();
    let res = write_atomic(&f, "new");
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o755)).unwrap();
    res.unwrap();
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "new");
    assert!(leftovers(&d).is_empty());
    std::fs::remove_dir_all(&d).ok();
}

/// Temp files left by a crash are swept; a fresh one (a save in progress) and `.git` are not.
#[test]
fn sweep_removes_only_old_temp_files() {
    let d = fresh_dir("sweep");
    std::fs::create_dir_all(d.join("sub")).unwrap();
    std::fs::create_dir_all(d.join(".git")).unwrap();
    let old = d.join("sub").join(format!("{TEMP_PREFIX}1-1"));
    let git = d.join(".git").join(format!("{TEMP_PREFIX}1-2"));
    let new = d.join(format!("{TEMP_PREFIX}1-3"));
    for p in [&old, &git, &new] {
        std::fs::write(p, "x").unwrap();
    }
    let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    for p in [&old, &git] {
        std::fs::File::options()
            .write(true)
            .open(p)
            .unwrap()
            .set_modified(hour_ago)
            .unwrap();
    }
    assert_eq!(sweep_temp_files(&d, std::time::Duration::from_secs(600)), 1);
    assert!(!old.exists() && git.exists() && new.exists());
    std::fs::remove_dir_all(&d).ok();
}
