//! Task 07: a second editor must not silently overwrite the first.
//!
//! Faces, players, groups and files carry an `editRevision` (see
//! `skwad_database::repo::revisions`). A client that wants its save checked
//! sends the revisions it saw as `expectedRevisions`; if any of those things
//! has moved on, nothing is written and the answer is 412 with what changed.
//! A request that names no revisions is accepted as before, so an older build
//! of the app keeps working.
//!
//! The check and the command run under one lock, so two saves made from the
//! same revision cannot both pass the check. The lock is also taken by guarded
//! commands that name nothing, otherwise one of those could slip in between a
//! checked save's check and its write. It is a lock inside this process, which
//! is enough only because the server is the one writer of editors' work: the
//! desktop apps reach the database through it, and analysis workers do not
//! write corrections (a re-analysis keeps confirmed players itself).

use serde_json::Value;
use skwad_app_core::AppState;
use skwad_database::repo::revisions::{self, Changed, Seen};

use crate::error::{ApiError, ApiResult};

/// The commands that write an editor's corrections. Creating things is not
/// here: a new player or group has nothing to be stale against.
const GUARDED: &[&str] = &[
    // faces
    "confirm_faces",
    "reject_faces",
    "assign_faces",
    "ignore_faces",
    "name_face",
    // clusters, which write the faces inside them
    "name_cluster",
    "merge_clusters",
    "split_cluster",
    "ignore_cluster",
    // players
    "rename_person",
    "update_person",
    "merge_people",
    "delete_person",
    "clear_person_recognition",
    // groups and what is in them
    "rename_group",
    "update_group",
    "delete_group",
    "add_media_to_group",
    "remove_media_from_group",
    "clear_group",
    // ratings and picks
    "set_media_editorial",
];

pub fn applies(command: &str) -> bool {
    GUARDED.contains(&command)
}

/// Takes `expectedRevisions` out of the arguments so the command never sees
/// it. Sent to a command that does not check revisions it is refused: an
/// editor must not believe they are protected when they are not.
pub fn take_expected(command: &str, args: &mut Value) -> ApiResult<Vec<Seen>> {
    let Some(raw) = args.as_object_mut().and_then(|a| a.remove("expectedRevisions")) else {
        return Ok(Vec::new());
    };
    if !applies(command) {
        return Err(ApiError::bad_request(format!(
            "`{command}` does not check expectedRevisions, so it cannot protect that change; send it without"
        )));
    }
    serde_json::from_value(raw).map_err(|e| {
        ApiError::bad_request(format!(
            "expectedRevisions must be a list of {{kind, id, revision}} with kind one of face, person, group, media: {e}"
        ))
    })
}

/// Fails with 412 when anything the editor saw has since changed.
pub fn check(core: &AppState, expected: &[Seen]) -> ApiResult<()> {
    if expected.is_empty() {
        return Ok(());
    }
    let mut conn = core.db.conn()?;
    let changed = revisions::changed_since(&mut conn, expected)?;
    if changed.is_empty() {
        Ok(())
    } else {
        Err(ApiError::new(
            axum::http::StatusCode::PRECONDITION_FAILED,
            conflict_message(&changed),
        ))
    }
}

fn conflict_message(changed: &[Changed]) -> String {
    let parts: Vec<String> = changed
        .iter()
        .map(|c| match c.now {
            Some(now) => format!(
                "{} {} (you saw revision {}, it is now {now})",
                c.kind.label(),
                c.id,
                c.seen
            ),
            None => format!("{} {} (it has been removed or replaced)", c.kind.label(), c.id),
        })
        .collect();
    format!(
        "someone else changed this since you opened it: {}. Reload it, look at what was saved, and apply your change again if you still want it.",
        parts.join("; ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use skwad_database::repo::revisions::Kind;

    #[test]
    fn expected_revisions_are_taken_out_of_the_arguments() {
        let mut args = json!({ "faceIds": [1], "expectedRevisions": [{ "kind": "face", "id": 1, "revision": 2 }] });
        let seen = take_expected("assign_faces", &mut args).unwrap();
        assert_eq!(seen, vec![Seen { kind: Kind::Face, id: 1, revision: 2 }]);
        assert!(args.get("expectedRevisions").is_none(), "the command must not see it");
        assert_eq!(args["faceIds"], json!([1]));
    }

    #[test]
    fn no_revisions_means_nothing_is_checked() {
        assert!(take_expected("assign_faces", &mut json!({ "faceIds": [1] })).unwrap().is_empty());
        assert!(take_expected("assign_faces", &mut Value::Null).unwrap().is_empty());
    }

    #[test]
    fn a_command_that_does_not_check_refuses_the_promise() {
        let mut args = json!({ "expectedRevisions": [] });
        let error = take_expected("list_faces", &mut args).unwrap_err();
        assert_eq!(error.status, axum::http::StatusCode::BAD_REQUEST);
        assert!(error.message.contains("list_faces"));
    }

    #[test]
    fn an_unknown_kind_is_a_bad_request_not_a_silent_pass() {
        let mut args = json!({ "expectedRevisions": [{ "kind": "shoot", "id": 1, "revision": 0 }] });
        let error = take_expected("assign_faces", &mut args).unwrap_err();
        assert_eq!(error.status, axum::http::StatusCode::BAD_REQUEST);
    }

    #[test]
    fn the_message_says_what_changed_and_what_to_do() {
        let message = conflict_message(&[
            Changed { kind: Kind::Face, id: 12, seen: 3, now: Some(5) },
            Changed { kind: Kind::Person, id: 4, seen: 1, now: None },
        ]);
        assert!(message.contains("face 12 (you saw revision 3, it is now 5)"), "{message}");
        assert!(message.contains("player 4 (it has been removed or replaced)"), "{message}");
        assert!(message.contains("Reload"), "{message}");
    }

    #[test]
    fn every_command_named_here_exists() {
        for command in GUARDED {
            assert!(
                skwad_app_core::api::COMMANDS.contains(command),
                "`{command}` is not a command, so the guard would never apply to it"
            );
        }
    }
}
