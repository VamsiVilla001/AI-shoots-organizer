-- Edit revisions, so a second editor cannot silently overwrite the first.
--
-- Each thing an editor can correct (a face, a player, a group, a file) gets a
-- counter that rises by one whenever a column the editor works with really
-- changes. A client remembers the number it read; if the number has moved when
-- it saves, someone else got there first and the server refuses with a
-- conflict instead of writing over them.
--
-- The counters are kept by triggers rather than by each command, so a write
-- path nobody remembered (a cluster merge, a player merge, a cascade) is
-- covered too. Only the columns an editor owns count: a thumbnail being made,
-- a recount or a vector change is bookkeeping and leaves the number alone.
-- Writing back the value a column already holds is not a change either.

ALTER TABLE faces        ADD COLUMN edit_revision BIGINT NOT NULL DEFAULT 0;
ALTER TABLE people       ADD COLUMN edit_revision BIGINT NOT NULL DEFAULT 0;
ALTER TABLE media_groups ADD COLUMN edit_revision BIGINT NOT NULL DEFAULT 0;
ALTER TABLE media        ADD COLUMN edit_revision BIGINT NOT NULL DEFAULT 0;

CREATE FUNCTION skwad_bump_edit_revision() RETURNS trigger AS $$
BEGIN
    NEW.edit_revision := OLD.edit_revision + 1;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER faces_edit_revision BEFORE UPDATE ON faces
    FOR EACH ROW
    WHEN (OLD.person_id IS DISTINCT FROM NEW.person_id
          OR OLD.assignment IS DISTINCT FROM NEW.assignment)
    EXECUTE FUNCTION skwad_bump_edit_revision();

CREATE TRIGGER people_edit_revision BEFORE UPDATE ON people
    FOR EACH ROW
    WHEN (OLD.name IS DISTINCT FROM NEW.name
          OR OLD.team IS DISTINCT FROM NEW.team
          OR OLD.notes IS DISTINCT FROM NEW.notes)
    EXECUTE FUNCTION skwad_bump_edit_revision();

CREATE TRIGGER media_groups_edit_revision BEFORE UPDATE ON media_groups
    FOR EACH ROW
    WHEN (OLD.name IS DISTINCT FROM NEW.name
          OR OLD.folder_name IS DISTINCT FROM NEW.folder_name
          OR OLD.notes IS DISTINCT FROM NEW.notes)
    EXECUTE FUNCTION skwad_bump_edit_revision();

CREATE TRIGGER media_edit_revision BEFORE UPDATE ON media
    FOR EACH ROW
    WHEN (OLD.rating IS DISTINCT FROM NEW.rating
          OR OLD.pick_state IS DISTINCT FROM NEW.pick_state)
    EXECUTE FUNCTION skwad_bump_edit_revision();

-- What is in a group is part of the group. One bump per group per statement,
-- however many files the statement moved.
CREATE FUNCTION skwad_bump_groups_of_items() RETURNS trigger AS $$
BEGIN
    UPDATE media_groups SET edit_revision = edit_revision + 1
     WHERE id IN (SELECT group_id FROM changed_items);
    RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER media_group_items_added AFTER INSERT ON media_group_items
    REFERENCING NEW TABLE AS changed_items
    FOR EACH STATEMENT EXECUTE FUNCTION skwad_bump_groups_of_items();

CREATE TRIGGER media_group_items_removed AFTER DELETE ON media_group_items
    REFERENCING OLD TABLE AS changed_items
    FOR EACH STATEMENT EXECUTE FUNCTION skwad_bump_groups_of_items();
