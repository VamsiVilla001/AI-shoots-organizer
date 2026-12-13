-- A shoot belongs to at most one project (task 08).
--
-- Until now a shoot was only "in" a project when one of its groups sat in one
-- of the project's collections, so a shoot with no groups yet belonged to
-- nothing, and a second editor could not tell which project footage was added
-- for. This table records the membership directly. The primary key on
-- `shoot_id` is what allows one project per shoot.
--
-- Deleting a project frees its shoots; deleting a shoot index drops the row.
-- Neither removes anything on disk.
--
-- Numbered 9, not 8: version 8 is held by the card-import batches migration.
-- The runner applies only versions above the highest installed, so a database
-- that had run this one before 8 existed would skip 8 for good. Land 8 first.

CREATE TABLE project_shoots (
    shoot_id   BIGINT PRIMARY KEY REFERENCES shoots (id) ON DELETE CASCADE,
    project_id TEXT   NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    added_at   TEXT   NOT NULL
);

CREATE INDEX idx_project_shoots_project ON project_shoots (project_id, added_at);

-- Keep the memberships that already exist: a shoot whose groups are in a
-- project's collections joins that project. When collections of two projects
-- cite the same shoot the earliest citation wins, ties by project id; the
-- owner can move it afterwards.
INSERT INTO project_shoots (shoot_id, project_id, added_at)
SELECT DISTINCT ON (pcs.shoot_id) pcs.shoot_id, pc.project_id, pcs.added_at
  FROM project_collection_sources pcs
  JOIN project_collections pc ON pc.id = pcs.collection_id
 ORDER BY pcs.shoot_id, pcs.added_at, pc.project_id
ON CONFLICT (shoot_id) DO NOTHING;
