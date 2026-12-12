//! Edit revisions: how an editor's save learns that someone else got there first.
//!
//! A face, a player, a group and a file each carry `edit_revision`. The
//! database raises it (see `007_edit_revisions.sql`) whenever a column an
//! editor can change really changes, so no command has to remember to. A
//! client that read revision 3 and later finds 5 knows its picture is stale.

use serde::{Deserialize, Serialize};

use crate::client::Db;
use crate::{params, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Face,
    Person,
    Group,
    Media,
}

impl Kind {
    fn table(self) -> &'static str {
        match self {
            Kind::Face => "faces",
            Kind::Person => "people",
            Kind::Group => "media_groups",
            Kind::Media => "media",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Face => "face",
            Kind::Person => "player",
            Kind::Group => "group",
            Kind::Media => "file",
        }
    }
}

/// What an editor saw: this thing, at this revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    pub kind: Kind,
    pub id: i64,
    pub revision: i64,
}

/// Something that is no longer as the editor saw it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Changed {
    pub kind: Kind,
    pub id: i64,
    pub seen: i64,
    /// `None` when the thing is gone, deleted or replaced by a re-analysis.
    pub now: Option<i64>,
}

/// The current revision of one thing, or `None` when it does not exist.
pub fn current(conn: &mut dyn Db, kind: Kind, id: i64) -> Result<Option<i64>> {
    // The table name comes from a closed enum, never from the caller.
    let sql = format!("SELECT edit_revision FROM {} WHERE id = $1", kind.table());
    Ok(conn.row_opt(&sql, params![id])?.map(|row| row.get::<_, i64>(0)))
}

/// Everything in `seen` that has moved on, in the order it was given. Empty
/// means the editor's picture is still true.
pub fn changed_since(conn: &mut dyn Db, seen: &[Seen]) -> Result<Vec<Changed>> {
    let mut changed = Vec::new();
    for kind in [Kind::Face, Kind::Person, Kind::Group, Kind::Media] {
        let ids: Vec<i64> = seen.iter().filter(|s| s.kind == kind).map(|s| s.id).collect();
        if ids.is_empty() {
            continue;
        }
        let sql = format!("SELECT id, edit_revision FROM {} WHERE id = ANY($1)", kind.table());
        let rows = conn.rows(&sql, params![ids])?;
        let now: std::collections::HashMap<i64, i64> = rows.iter().map(|r| (r.get(0), r.get(1))).collect();
        for s in seen.iter().filter(|s| s.kind == kind) {
            let current = now.get(&s.id).copied();
            if current != Some(s.revision) {
                changed.push(Changed {
                    kind,
                    id: s.id,
                    seen: s.revision,
                    now: current,
                });
            }
        }
    }
    // Back into the caller's order, so the message follows what they sent.
    changed.sort_by_key(|c| seen.iter().position(|s| s.kind == c.kind && s.id == c.id));
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{BoundingBox, MediaType, NewFace, NewMedia};
    use crate::repo::{faces, groups, media, people, shoots};
    use crate::Database;

    struct Fixture {
        media_ids: Vec<i64>,
        face_id: i64,
        person_id: i64,
        group_id: i64,
    }

    fn seed(conn: &mut dyn Db) -> Fixture {
        let shoot = shoots::create(conn, "BGMS Finals", "C:\\raw").unwrap();
        let mut media_ids = Vec::new();
        for (i, name) in ["a.jpg", "b.jpg"].iter().enumerate() {
            media_ids.push(
                media::upsert(
                    conn,
                    &NewMedia {
                        shoot_id: shoot.id,
                        path: format!("C:\\raw\\{name}"),
                        filename: name.to_string(),
                        media_type: MediaType::Photo,
                        extension: "jpg".into(),
                        file_size: 10,
                        content_key: format!("k{i}"),
                        captured_at: None,
                        normalized_relative_path: None,
                    },
                )
                .unwrap(),
            );
        }
        let face_id = faces::insert(
            conn,
            &NewFace {
                media_id: media_ids[0],
                shoot_id: shoot.id,
                bbox: BoundingBox {
                    x: 0.1,
                    y: 0.1,
                    w: 0.2,
                    h: 0.2,
                },
                landmarks: None,
                detection_confidence: 0.9,
                embedding: None,
                quality: None,
                frame_time: None,
                crop_path: None,
                model_key: None,
            },
        )
        .unwrap();
        let person_id = people::get_or_create(conn, "Jonathan", None).unwrap().id;
        let group_id = groups::get_or_create(conn, shoot.id, "Selects", None).unwrap().id;
        Fixture {
            media_ids,
            face_id,
            person_id,
            group_id,
        }
    }

    fn rev(conn: &mut dyn Db, kind: Kind, id: i64) -> i64 {
        current(conn, kind, id).unwrap().expect("exists")
    }

    #[test]
    fn a_face_revision_rises_when_its_player_or_state_changes() {
        let db = Database::open_test().unwrap();
        let mut conn = db.conn().unwrap();
        let f = seed(&mut conn);

        let start = rev(&mut conn, Kind::Face, f.face_id);
        faces::assign(&mut conn, f.face_id, f.person_id, None).unwrap();
        let assigned = rev(&mut conn, Kind::Face, f.face_id);
        assert!(assigned > start, "assigning a player is an edit");

        faces::reject_many(&mut conn, &[f.face_id]).unwrap();
        assert!(rev(&mut conn, Kind::Face, f.face_id) > assigned, "rejecting is an edit");
    }

    #[test]
    fn writing_the_same_value_again_is_not_an_edit() {
        let db = Database::open_test().unwrap();
        let mut conn = db.conn().unwrap();
        let f = seed(&mut conn);

        faces::assign(&mut conn, f.face_id, f.person_id, None).unwrap();
        let before = rev(&mut conn, Kind::Face, f.face_id);
        faces::confirm_many(&mut conn, &[f.face_id]).unwrap();
        assert_eq!(
            rev(&mut conn, Kind::Face, f.face_id),
            before,
            "confirming what is already confirmed changes nothing, so it must not look like a change"
        );
    }

    #[test]
    fn a_players_name_team_and_notes_each_count() {
        let db = Database::open_test().unwrap();
        let mut conn = db.conn().unwrap();
        let f = seed(&mut conn);

        let start = rev(&mut conn, Kind::Person, f.person_id);
        people::rename(&mut conn, f.person_id, "Jonny").unwrap();
        let renamed = rev(&mut conn, Kind::Person, f.person_id);
        assert!(renamed > start);
        people::update(&mut conn, f.person_id, Some("Team A"), Some("captain")).unwrap();
        assert!(rev(&mut conn, Kind::Person, f.person_id) > renamed);
    }

    #[test]
    fn a_group_changes_when_it_is_renamed_or_its_files_change_but_not_when_counts_refresh() {
        let db = Database::open_test().unwrap();
        let mut conn = db.conn().unwrap();
        let f = seed(&mut conn);

        let start = rev(&mut conn, Kind::Group, f.group_id);
        groups::rename(&mut conn, f.group_id, "Best of").unwrap();
        let renamed = rev(&mut conn, Kind::Group, f.group_id);
        assert!(renamed > start, "a rename is an edit");

        groups::add_media(&mut conn, f.group_id, &f.media_ids[..1]).unwrap();
        let added = rev(&mut conn, Kind::Group, f.group_id);
        assert!(added > renamed, "putting a file in is an edit");

        groups::refresh_counts(&mut conn, f.group_id).unwrap();
        assert_eq!(
            rev(&mut conn, Kind::Group, f.group_id),
            added,
            "recounting is bookkeeping, not an editor's change"
        );

        groups::remove_media(&mut conn, f.group_id, &f.media_ids[..1]).unwrap();
        assert!(rev(&mut conn, Kind::Group, f.group_id) > added, "taking a file out is an edit");
    }

    #[test]
    fn a_rating_changes_the_file_but_indexing_does_not() {
        let db = Database::open_test().unwrap();
        let mut conn = db.conn().unwrap();
        let f = seed(&mut conn);
        let file = f.media_ids[0];

        let start = rev(&mut conn, Kind::Media, file);
        media::set_editorial_state(&mut conn, &[file], Some(4), None).unwrap();
        let rated = rev(&mut conn, Kind::Media, file);
        assert!(rated > start);

        media::set_thumbnail(&mut conn, file, "t.jpg").unwrap();
        assert_eq!(
            rev(&mut conn, Kind::Media, file),
            rated,
            "a thumbnail being made is not the editor's work"
        );
    }

    #[test]
    fn what_has_moved_on_is_named_and_what_has_not_is_left_out() {
        let db = Database::open_test().unwrap();
        let mut conn = db.conn().unwrap();
        let f = seed(&mut conn);

        let seen = vec![
            Seen {
                kind: Kind::Face,
                id: f.face_id,
                revision: rev(&mut conn, Kind::Face, f.face_id),
            },
            Seen {
                kind: Kind::Person,
                id: f.person_id,
                revision: rev(&mut conn, Kind::Person, f.person_id),
            },
            Seen {
                kind: Kind::Group,
                id: 999_999,
                revision: 0,
            },
        ];
        people::rename(&mut conn, f.person_id, "Jonny").unwrap();

        let changed = changed_since(&mut conn, &seen).unwrap();
        assert_eq!(changed.len(), 2, "the face is as it was; the player and the missing group are not");
        assert_eq!(changed[0].kind, Kind::Person);
        assert_eq!(changed[0].now, Some(changed[0].seen + 1));
        assert_eq!(changed[1].kind, Kind::Group);
        assert_eq!(changed[1].now, None, "a thing that is gone counts as changed");
    }

    #[test]
    fn what_an_editor_reads_carries_the_revision_to_send_back() {
        let db = Database::open_test().unwrap();
        let mut conn = db.conn().unwrap();
        let f = seed(&mut conn);
        faces::assign(&mut conn, f.face_id, f.person_id, None).unwrap();
        people::rename(&mut conn, f.person_id, "Jonny").unwrap();
        groups::rename(&mut conn, f.group_id, "Best of").unwrap();
        media::set_editorial_state(&mut conn, &f.media_ids[..1], Some(3), None).unwrap();

        let face = faces::get_by_id(&mut conn, f.face_id).unwrap().unwrap();
        let person = people::get_by_id(&mut conn, f.person_id).unwrap().unwrap();
        let group = groups::get_by_id(&mut conn, f.group_id).unwrap().unwrap();
        let file = media::get_by_id(&mut conn, f.media_ids[0]).unwrap().unwrap();
        assert_eq!(Some(face.edit_revision), current(&mut conn, Kind::Face, f.face_id).unwrap());
        assert_eq!(Some(person.edit_revision), current(&mut conn, Kind::Person, f.person_id).unwrap());
        assert_eq!(Some(group.edit_revision), current(&mut conn, Kind::Group, f.group_id).unwrap());
        assert_eq!(Some(file.edit_revision), current(&mut conn, Kind::Media, f.media_ids[0]).unwrap());
        assert!(face.edit_revision > 0 && person.edit_revision > 0 && group.edit_revision > 0 && file.edit_revision > 0);

        let json = serde_json::to_value(&face).unwrap();
        assert_eq!(json["editRevision"], face.edit_revision, "the desktop and other clients read it by this name");
    }
}
