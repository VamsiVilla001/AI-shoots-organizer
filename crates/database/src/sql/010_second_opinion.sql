-- A second opinion on a suggested name: does an outside model think the face and
-- the suggested player look like one person? Advice kept beside the suggestion.
--
-- `opinion_person_id` is who the face was compared with, so an answer about one
-- player never shows against another: a new suggestion simply has no opinion.
-- Neither column is one an editor owns, so writing them moves no edit revision.

ALTER TABLE faces ADD COLUMN opinion_person_id BIGINT;
ALTER TABLE faces ADD COLUMN opinion_same DOUBLE PRECISION;
