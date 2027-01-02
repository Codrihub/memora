ALTER TABLE relay_request ADD COLUMN kind TEXT NOT NULL DEFAULT 'ask'
    CHECK (kind IN ('ask', 'task', 'event'));
ALTER TABLE relay_request ADD COLUMN risk_hint TEXT;
ALTER TABLE relay_request ADD COLUMN policy_risk TEXT;
ALTER TABLE relay_request ADD COLUMN needs_approval INTEGER NOT NULL DEFAULT 0;
ALTER TABLE relay_request ADD COLUMN approved_at INTEGER;
ALTER TABLE relay_request ADD COLUMN action TEXT;
