ALTER TABLE relay_request ADD COLUMN idempotency_key TEXT;
CREATE UNIQUE INDEX relay_idempotency
  ON relay_request(from_key, idempotency_key)
  WHERE idempotency_key IS NOT NULL;
