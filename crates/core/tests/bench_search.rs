//! Vault-size benchmark for search (one pass over the in-memory note cache). Ignored
//! by default; run with:
//!
//!   cargo test -p memora-core --release --test bench_search -- --ignored --nocapture
//!
//! BENCH_NOTES=10000 (default) sets the number of notes; the measured numbers live in
//! docs/SCALE.md. The vault is built in a temp directory and removed afterwards.
//!
//! An FTS5 sidecar index was tried and rejected: at 50k notes a trigram index was
//! 444 MiB (the vault is 102 MiB), took 16 s to build, and every query was slower
//! than the scan (104-175 ms scan vs 138-377 ms with the index). See docs/SCALE.md.
use memora_core::MemoryStore;
use std::fs;
use std::time::Instant;

const WORDS: &[&str] = &[
    "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india", "juliet",
    "kilo", "lima", "mike", "november", "oscar", "papa", "quebec", "romeo", "sierra", "tango",
    "uniform", "victor", "whiskey", "xray", "yankee", "zulu", "project", "meeting", "design",
    "release", "budget", "roadmap", "customer", "invoice", "server", "deploy", "review",
];

const QUERIES: [(&str, &str); 7] = [
    ("one_word_common", "alpha"),
    ("one_word_rare", "serial4242"),
    ("one_word_semirare", "exclusive"),
    ("two_words", "project exclusive"),
    ("three_words", "customer invoice server"),
    ("tag_filter", "tag7 alpha"),
    ("no_match", "zzzznotaword"),
];

fn note(i: usize, rng: &mut u64) -> String {
    let mut s = format!("# Note {i}\n\n");
    // ~2 KiB of prose: the typical size of a long markdown note.
    for line in 0..20 {
        let mut l = format!("- point {line}:");
        for _ in 0..14 {
            *rng = rng
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            // Skewed draw: the first words are common, the tail words rare.
            let r = ((*rng >> 33) % 1000) as f64 / 1000.0;
            let idx = ((r * r) * WORDS.len() as f64) as usize;
            let w = WORDS[idx.min(WORDS.len() - 1)];
            l.push(' ');
            l.push_str(w);
        }
        l.push('\n');
        s.push_str(&l);
    }
    if i.is_multiple_of(20) {
        s.push_str("exclusive note\n");
    }
    s.push_str(&format!(
        "serial{i}[[Note {}]] #tag{}\n",
        (i + 1) % 1000,
        i % 20
    ));
    s
}

fn measure(s: &MemoryStore, q: &str, limit: usize) -> (f64, Vec<(String, usize)>) {
    let _ = s.search(q, limit);
    let rounds = 20;
    let t = Instant::now();
    let mut last = Vec::new();
    for _ in 0..rounds {
        last = s
            .search(q, limit)
            .into_iter()
            .map(|h| (h.path, h.score))
            .collect();
    }
    (t.elapsed().as_secs_f64() * 1000.0 / rounds as f64, last)
}

#[test]
#[ignore]
fn bench_search() {
    let n: usize = std::env::var("BENCH_NOTES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10_000);
    let d = std::env::temp_dir().join(format!(
        "memora-bench-{n}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&d).unwrap();
    let mut rng = 42u64;
    let mut bytes = 0usize;
    for i in 0..n {
        let dir = d.join(format!("F{:02}", i % 20));
        fs::create_dir_all(&dir).unwrap();
        let text = note(i, &mut rng);
        bytes += text.len();
        fs::write(dir.join(format!("note-{i}.md")), text).unwrap();
    }
    println!(
        "notes={n} bytes={bytes} ({:.1} MiB)",
        bytes as f64 / 1048576.0
    );

    let t = Instant::now();
    let s = MemoryStore::new(&d);
    let indexed = s.reindex().unwrap();
    println!("cold_index_ms={} notes={indexed}", t.elapsed().as_millis());

    for (label, q) in QUERIES {
        let (ms, res) = measure(&s, q, 20);
        println!("{label:<22} q={q:<22} avg_ms={ms:.2} hits={}", res.len());
    }
    println!("vault_dir_removed={}", fs::remove_dir_all(&d).is_ok());
}
