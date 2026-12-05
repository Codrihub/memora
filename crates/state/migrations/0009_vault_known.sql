-- Migration 9: the notes Memora made or has already seen, per vault, so changes made in the
-- vault folder without going through Memora (notes copied in, deleted, moved or renamed by
-- hand or by another app; folders that appear, go or move) can be listed as changes made
-- outside Memora.
--
--   vault_known      : one row per note Memora knows: vault-relative path (with .md), size,
--                      modified time (ms) and a hash of the content (to recognise a note
--                      that was moved or renamed). Notes Memora writes, moves or deletes
--                      are updated after the call that did it; a change made outside stays
--                      listed until it is marked as seen.
--   vault_known_base : the vaults whose notes were all taken as known once (the first start
--                      after this migration, or the first time a vault is used), so an
--                      existing vault starts with nothing listed.
--
-- `vault` is the vault folder as the server opened it. Only a marker: no note is moved,
-- changed or hidden because of these rows. No revision trigger: read when needed.
CREATE TABLE IF NOT EXISTS vault_known (
  vault TEXT NOT NULL CHECK (length(vault) BETWEEN 1 AND 4096),
  path  TEXT NOT NULL CHECK (length(path) BETWEEN 1 AND 4096),
  size  INTEGER NOT NULL CHECK (size >= 0),
  mtime INTEGER NOT NULL,
  hash  TEXT NOT NULL CHECK (length(hash) BETWEEN 1 AND 128),
  PRIMARY KEY (vault, path)
) STRICT, WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS vault_known_base (
  vault TEXT PRIMARY KEY CHECK (length(vault) BETWEEN 1 AND 4096),
  at    INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
