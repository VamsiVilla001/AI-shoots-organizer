-- A shoot made from a card import carries the import's batch id.
--
-- The desktop copies a card, calls it safe to format, and then asks the server
-- to make the shoot. If the answer is lost the desktop asks again, and a
-- second shoot for the same card must not appear. The batch id is the same on
-- every attempt, so one shoot per batch id is the whole rule. Shoots made from
-- a folder have no batch id and are not affected.

ALTER TABLE shoots ADD COLUMN ingest_batch_id TEXT;

CREATE UNIQUE INDEX idx_shoots_ingest_batch ON shoots (ingest_batch_id) WHERE ingest_batch_id IS NOT NULL;
