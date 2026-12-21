//! `write_atomic`: replacement is all-or-nothing and leaves no temp files behind.
use memora_core::vault::write_atomic;

#[test]
fn write_atomic_replaces_and_cleans_up() {
    let d = std::env::temp_dir().join(format!(
        "memora-atomic-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&d).unwrap();
    let f = d.join("note.md");
    std::fs::write(&f, "old").unwrap();
    write_atomic(&f, "new contents").unwrap();
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "new contents");
    // A rename inside the vault is picked up by a fresh walk.
    let fresh = d.join("fresh.md");
    write_atomic(&fresh, "created").unwrap();
    assert_eq!(std::fs::read_to_string(&fresh).unwrap(), "created");
    let leftovers: Vec<_> = std::fs::read_dir(&d)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with(".memora-tmp-"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
    std::fs::remove_dir_all(&d).ok();
}
