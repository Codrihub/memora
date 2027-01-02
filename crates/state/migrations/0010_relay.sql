CREATE TABLE relay_request (
  id               TEXT PRIMARY KEY,
  from_key         TEXT NOT NULL REFERENCES api_key(id) ON DELETE CASCADE,
  to_key           TEXT NOT NULL REFERENCES api_key(id) ON DELETE CASCADE,
  from_session     TEXT,
  body             TEXT NOT NULL,
  status           TEXT NOT NULL DEFAULT 'queued'
                   CHECK (status IN ('queued','claimed','answered','failed','expired','cancelled')),
  depth            INTEGER NOT NULL DEFAULT 0,
  root_id          TEXT,
  claim_token      TEXT,
  claimed_at       INTEGER,
  lease_expires_at INTEGER,
  attempts         INTEGER NOT NULL DEFAULT 0,
  expires_at       INTEGER NOT NULL,
  reply            TEXT,
  answered_at      INTEGER,
  created_at       INTEGER NOT NULL,
  updated_at       INTEGER NOT NULL
);
CREATE INDEX relay_inbox ON relay_request(to_key, status, created_at);
CREATE INDEX relay_outbox ON relay_request(from_key, created_at);
