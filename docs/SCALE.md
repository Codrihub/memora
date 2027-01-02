# Scale

What Memora's numbers look like as the vault grows, measured rather than estimated.
Everything below comes from `crates/core/tests/bench_search.rs` on a release build
(3.5.3):

```sh
BENCH_NOTES=10000 cargo test -p memora-core --release --test bench_search -- --ignored --nocapture
BENCH_NOTES=50000 cargo test -p memora-core --release --test bench_search -- --ignored --nocapture
```

The benchmark builds a vault of notes of about 2 KiB each in 20 folders, indexes
it (`reindex`: walk + parse every note), then times repeated `search()` calls (warm
cache) for a common word, a rare word (matches one note), a semi-rare word, 2-
and 3-word queries, a tag-filtered query and a query that matches nothing.

## Measured search times

| Vault | Notes | Bytes | Cold index (`reindex`) | Common word | Rare word (1 note) | Semi-rare | Two words | Three words | Tag + word | No match |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 10k | 10,000 | 19.9 MiB | ~0.7 s | ~75 ms | ~30 ms | ~41 ms | ~105 ms | ~126 ms | ~105 ms | ~47 ms |
| 50k | 50,000 | ~102 MiB | ~3.4 s | ~396 ms | ~161 ms | ~224 ms | ~575 ms | ~669 ms | ~554 ms | ~271 ms |

Search runs in memory over the note cache, and the fuzzy matcher compares each
query term generously (slips, accents, word forms; see `search.rs`, `near.rs`), so
the cost grows roughly with the number of query terms times the vault size. A
search is well under 0.15 s up to about 10k notes, and 0.16–0.67 s per call at
50k notes depending on the query.

## What this means in practice

- **Up to ~10k notes** (tens of MiB): search feels instant for one word; a 3-word
  query is ~0.13 s.
- **10k–50k notes** (20–100 MiB): one query is 0.2–0.7 s. A tool call that runs
  several searches (Mnemo, digest, agents) adds up to a few seconds. Narrow the
  vault by project, use `in:folder`, `tag:` or a rarer word (a rare word is
  cheaper than a common one because fewer notes are scored deeply).
- **Past ~100k notes** (hundreds of MiB): extrapolating the ~linear growth puts a
  3-word query at 1.5 s and up; split the vault instead. Not measured.

Memory: the note cache keeps every note's parsed body (up to 50 KB per note) in
memory, so a 100 MiB vault holds roughly its own size in RAM per process, plus
the lowercased copy.

## Why not an FTS5 index

An optional on-disk FTS5 (trigram) sidecar index was implemented and benchmarked
against the search engine of 3.4 (a plain substring scan) and rejected there: for
a 50k-note, 102 MiB vault the trigram index was 444 MiB, took 16 s to build, and
every query had to re-stat every note to stay honest about notes changed outside
Memora (which the in-memory cache gives for free); it was also slower on every
query (50k notes, common word: 359 ms with the index against 142 ms for the
scan; at 10k notes: 69 ms against 30 ms). With the current fuzzy matcher the
scan is slower (see the table above), so a candidate prefilter might pay off
again — but only if it can keep that external-change guarantee cheaply; the
2-second folder listing cache described in `docs/ARCHITECTURE.md` already removes
the per-call `read_dir` cost on an idle vault.

## Other operations at scale

- **Writes**: one atomic file write + cache refresh + a git commit; a commit runs
  `git add -A`, so a vault with many notes makes each commit slower (seconds at
  100k tracked files is git's cost, not Memora's).
- **Startup**: first `reindex` of a cold vault is ~0.7 s at 10k and ~3.4 s at 50k
  notes; it runs in the background at boot.
