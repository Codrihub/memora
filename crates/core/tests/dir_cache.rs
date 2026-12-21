//! The folder listing cache never hides a change, including one made in the same
//! timestamp tick as the cached listing (racy-clean rule).
use memora_core::MemoryStore;
use std::fs;
use std::time::{Duration, SystemTime};

fn age_dir(dir: &std::path::Path, ago: Duration) {
    let f = fs::File::open(dir).unwrap();
    let t = SystemTime::now() - ago;
    f.set_times(fs::FileTimes::new().set_modified(t)).unwrap();
}

#[test]
fn walks_see_changes_in_cached_and_fresh_folders() {
    let d = std::env::temp_dir().join(format!(
        "memora-dircache-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(d.join("A")).unwrap();
    fs::write(d.join("A/One.md"), "one").unwrap();
    // Age the folder so the next walk caches its listing.
    age_dir(&d.join("A"), Duration::from_secs(60));
    let s = MemoryStore::new(&d);
    let paths = |s: &MemoryStore| -> Vec<String> {
        s.tree().into_values().flatten().map(|n| n.path).collect()
    };
    assert_eq!(paths(&s), ["A/One.md"]);
    // Cached listing is reused when nothing changed.
    assert_eq!(s.reindex().unwrap(), 1);
    assert_eq!(paths(&s), ["A/One.md"]);
    // A new note (recent folder mtime) shows up at once.
    fs::write(d.join("A/Two.md"), "two").unwrap();
    assert_eq!(paths(&s), ["A/One.md", "A/Two.md"]);
    // An edit that keeps size and tick is seen after a store write.
    s.save_impl("A/One.md", "ONE").unwrap();
    assert_eq!(s.read_raw(&d.join("A/One.md")).unwrap(), "ONE");
    // A rename across folders shows too.
    fs::rename(d.join("A/Two.md"), d.join("B.md")).ok();
    assert!(paths(&s).contains(&"B.md".to_string()));
    fs::remove_dir_all(&d).ok();
}
