//! What per-file analysis produces, separated from where it is written.
//!
//! The GPU half of the pipeline — decode, detect, embed — can run on any
//! machine that has the models. The database half cannot: clients hold no
//! credentials, and the server is the only writer. So [`Engine`](crate::pipeline::Engine)
//! *computes* an [`AnalysisOutput`], and [`apply_analysis`] writes it. On one
//! box the two run back to back; across the network the output travels as
//! JSON (the review frames as separate byte uploads) and the server applies
//! it exactly as it would its own.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use skwad_database::models::{BoundingBox, Face, Media, MediaType, NewFace, ProcessingStatus};
use skwad_database::client::Db;
use skwad_database::repo::{faces, jobs, media as media_repo, video as video_repo};
use skwad_database::{Database, DbError};
use skwad_media_core::VideoFrameCache;

use crate::pipeline::{AnalysisOutcome, PipelineError, Result};

/// One detected face, in the portable form that goes into a `faces` row.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FaceRecord {
    /// Normalised against the oriented frame, like every stored box.
    pub bbox: BoundingBox,
    /// Five landmarks in pixel space, `[x0, y0, …, x4, y4]`.
    pub landmarks: Option<Vec<f32>>,
    pub detection_confidence: f64,
    pub embedding: Option<Vec<f32>>,
    pub quality: f64,
    /// Seconds into the video the frame came from; `None` for a photo.
    pub frame_time: Option<f64>,
}

/// One analysed video frame that had faces in it, as the JPEG the reviewer
/// will be shown. Carried separately from the JSON on the wire.
#[derive(Debug, Clone)]
pub struct ReviewFrame {
    pub timestamp: f64,
    pub jpeg: Vec<u8>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisOutput {
    /// The orientation read from the source when it differed from the
    /// indexed value, so the row is corrected before boxes are stored.
    pub orientation: Option<i64>,
    pub faces: Vec<FaceRecord>,
    /// Every video frame that was decoded, faces or not.
    pub sample_times: Vec<f64>,
    /// Set when the file was deliberately not analysed (video analysis off);
    /// the row is marked skipped with this reason.
    pub skipped: Option<String>,
    /// Content hash of the embedder, recorded on every face row.
    pub embedder_key: String,
    /// Distinct frames looked at. 1 for a photo.
    pub frames_analysed: usize,
    #[serde(skip)]
    pub review_frames: Vec<ReviewFrame>,
}

impl AnalysisOutput {
    pub fn outcome(&self) -> AnalysisOutcome {
        AnalysisOutcome {
            faces_detected: self.faces.len(),
            faces_embedded: self.faces.iter().filter(|f| f.embedding.is_some()).count(),
            frames_analysed: self.frames_analysed,
        }
    }
}

/// Writes an analysis into the library. Re-analysis replaces, never appends:
/// the file's previous detections, timeline entries, sample frames and cached
/// review frames all go. The database half is one transaction, so a failure
/// part way through leaves the previous analysis as it was.
pub fn apply_analysis(
    db: &Database,
    video_frames: &VideoFrameCache,
    item: &Media,
    output: AnalysisOutput,
) -> Result<AnalysisOutcome> {
    db.transaction(|tx| write_analysis(tx, item, &output))?;
    Ok(publish_review_frames(video_frames, item, &output))
}

/// [`apply_analysis`] for a leased job: the lease is checked, the analysis
/// written and the job completed in one transaction, with the job row locked
/// throughout. `None` when `token` no longer holds the lease; nothing was
/// written then.
pub fn apply_analysis_for_job(
    db: &Database,
    video_frames: &VideoFrameCache,
    item: &Media,
    output: AnalysisOutput,
    job_id: i64,
    token: &str,
) -> Result<Option<AnalysisOutcome>> {
    let settled = db.transaction(|tx| {
        if jobs::lock_held(tx, job_id, token)?.is_none() {
            return Ok(false);
        }
        write_analysis(tx, item, &output)?;
        if !jobs::complete(tx, job_id, token)? {
            return Err(DbError::other("the job changed while its row was locked"));
        }
        Ok(true)
    })?;
    Ok(settled.then(|| publish_review_frames(video_frames, item, &output)))
}

/// Every database write of an analysis, on the caller's connection, so it
/// lands inside whatever transaction the caller holds.
pub fn write_analysis(conn: &mut dyn Db, item: &Media, output: &AnalysisOutput) -> skwad_database::Result<()> {
    if let Some(reason) = &output.skipped {
        return media_repo::set_status(conn, item.id, ProcessingStatus::Skipped, Some(reason));
    }

    let is_video = item.media_type == MediaType::Video.as_str();
    if let Some(orientation) = output.orientation {
        if orientation != item.orientation {
            tracing::warn!(
                media = item.id,
                indexed = item.orientation,
                source = orientation,
                "correcting stale orientation before storing face analysis"
            );
            media_repo::set_orientation(conn, item.id, orientation)?;
        }
    }

    let confirmed = faces::confirmed_detected_for_media(conn, item.id)?;
    faces::delete_for_media(conn, item.id)?;
    if is_video {
        video_repo::delete_for_media(conn, item.id)?;
        video_repo::delete_sample_frames(conn, item.id)?;
    }
    for at in &output.sample_times {
        video_repo::insert_sample_frame(conn, item.id, *at)?;
    }
    let mut inserted = Vec::with_capacity(output.faces.len());
    for face in &output.faces {
        let face_id = faces::insert(
            conn,
            &NewFace {
                media_id: item.id,
                shoot_id: item.shoot_id,
                bbox: face.bbox,
                landmarks: face.landmarks.clone(),
                detection_confidence: face.detection_confidence,
                embedding: face.embedding.clone(),
                quality: Some(face.quality),
                frame_time: face.frame_time,
                crop_path: None,
                model_key: Some(output.embedder_key.clone()),
            },
        )?;
        // Videos additionally get a timeline entry, filled in with a
        // person once recognition runs.
        if let Some(at) = face.frame_time {
            video_repo::insert(conn, item.id, None, Some(face_id), at, face.detection_confidence)?;
        }
        inserted.push((face_id, face));
    }
    let mut carried = Vec::new();
    for (face_id, old) in carry_over(&confirmed, &inserted) {
        if let Some(person_id) = old.person_id {
            faces::assign(conn, face_id, person_id, old.recognition_confidence)?;
            carried.push(face_id);
        }
    }
    if is_video && !carried.is_empty() {
        video_repo::sync_face_people(conn, &carried)?;
    }

    media_repo::set_status(conn, item.id, ProcessingStatus::Analysed, None)?;
    media_repo::refresh_face_count(conn, item.id)?;
    Ok(())
}

/// How much a new box must overlap a confirmed old one (intersection over
/// union) to be taken as the same face.
const CARRY_OVER_IOU: f32 = 0.5;

/// Pairs each confirmed old face with the new face that overlaps it most, in
/// the same frame, one new face per old face, best overlaps first.
fn carry_over<'a>(confirmed: &'a [Face], inserted: &[(i64, &FaceRecord)]) -> Vec<(i64, &'a Face)> {
    let rect = |b: &BoundingBox| skwad_face_detection::Rect {
        x1: b.x as f32,
        y1: b.y as f32,
        x2: (b.x + b.w) as f32,
        y2: (b.y + b.h) as f32,
    };
    let same_frame = |a: Option<f64>, b: Option<f64>| match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => (a - b).abs() < 1e-3,
        _ => false,
    };
    let mut pairs = Vec::new();
    for old in confirmed {
        for (face_id, new) in inserted {
            let overlap = rect(&old.bbox).iou(&rect(&new.bbox));
            if overlap >= CARRY_OVER_IOU && same_frame(old.frame_time, new.frame_time) {
                pairs.push((overlap, old, *face_id));
            }
        }
    }
    pairs.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (mut used_old, mut used_new) = (HashSet::new(), HashSet::new());
    pairs
        .into_iter()
        .filter(|(_, old, face_id)| {
            let free = !used_old.contains(&old.id) && !used_new.contains(face_id);
            if free {
                used_old.insert(old.id);
                used_new.insert(*face_id);
            }
            free
        })
        .map(|(_, old, face_id)| (face_id, old))
        .collect()
}

/// The file-system half, run only after the database committed: the video's
/// old review frames go and the new ones are cached. A failure here is logged;
/// the frames are a cache.
fn publish_review_frames(video_frames: &VideoFrameCache, item: &Media, output: &AnalysisOutput) -> AnalysisOutcome {
    if output.skipped.is_some() {
        return AnalysisOutcome::default();
    }
    if item.media_type == MediaType::Video.as_str() {
        if let Err(error) = video_frames.remove(&item.content_key) {
            tracing::warn!(video = %item.filename, %error, "could not clear stale review frames");
        }
    }
    for frame in &output.review_frames {
        if let Err(error) = video_frames.store_encoded(&frame.jpeg, &item.content_key, frame.timestamp) {
            tracing::warn!(video = %item.filename, at = frame.timestamp, %error, "could not cache tagged review frame");
        }
    }
    output.outcome()
}

/// A JSON round trip must not lose anything the database needs.
pub fn check_portable(output: &AnalysisOutput) -> Result<()> {
    let json = serde_json::to_string(output).map_err(|e| PipelineError::Other(e.to_string()))?;
    let _: AnalysisOutput = serde_json::from_str(&json).map_err(|e| PipelineError::Other(e.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use skwad_database::models::NewMedia;
    use skwad_database::repo::shoots;

    fn video_row(db: &Database) -> Media {
        let mut conn = db.conn().unwrap();
        let shoot = shoots::create(&mut conn, "S", "C:\\s").unwrap();
        let id = media_repo::upsert(
            &mut conn,
            &NewMedia {
                shoot_id: shoot.id,
                path: "C:\\s\\clip.mp4".into(),
                filename: "clip.mp4".into(),
                media_type: MediaType::Video,
                extension: "mp4".into(),
                file_size: 1,
                content_key: "clipkey".into(),
                captured_at: None,
                normalized_relative_path: Some("clip.mp4".into()),
            },
        )
        .unwrap();
        media_repo::get_by_id(&mut conn, id).unwrap().unwrap()
    }

    #[test]
    fn an_output_applies_the_way_the_inline_pipeline_wrote() {
        let db = Database::open_test().unwrap();
        let cache_dir = tempfile::tempdir().unwrap();
        let cache = VideoFrameCache::new(cache_dir.path());
        let item = video_row(&db);

        let output = AnalysisOutput {
            orientation: Some(6),
            faces: vec![
                FaceRecord {
                    bbox: BoundingBox { x: 0.1, y: 0.1, w: 0.2, h: 0.2 },
                    landmarks: Some(vec![1.0; 10]),
                    detection_confidence: 0.9,
                    embedding: Some(vec![0.5, 0.5]),
                    quality: 0.7,
                    frame_time: Some(2.0),
                },
                FaceRecord {
                    bbox: BoundingBox { x: 0.5, y: 0.1, w: 0.2, h: 0.2 },
                    landmarks: None,
                    detection_confidence: 0.8,
                    embedding: None,
                    quality: 0.4,
                    frame_time: Some(7.0),
                },
            ],
            sample_times: vec![2.0, 7.0, 12.0],
            skipped: None,
            embedder_key: "model-a".into(),
            frames_analysed: 3,
            review_frames: vec![ReviewFrame { timestamp: 2.0, jpeg: vec![0xff, 0xd8, 0xff] }],
        };
        check_portable(&output).unwrap();

        let outcome = apply_analysis(&db, &cache, &item, output).unwrap();
        assert_eq!(outcome.faces_detected, 2);
        assert_eq!(outcome.faces_embedded, 1);

        let mut conn = db.conn().unwrap();
        let stored = media_repo::get_by_id(&mut conn, item.id).unwrap().unwrap();
        assert_eq!(stored.processing_status, "analysed");
        assert_eq!(stored.orientation, 6, "the source orientation corrected the row");
        assert_eq!(stored.face_count, 2);
        let faces = faces::for_media(&mut conn, item.id).unwrap();
        assert!(faces.iter().all(|f| f.model_key.as_deref() == Some("model-a")));
        assert_eq!(video_repo::sample_times(&mut conn, item.id).unwrap(), vec![2.0, 7.0, 12.0]);
        assert_eq!(video_repo::timelines(&mut conn, item.id).unwrap().len(), 1, "one unassigned timeline");
        assert_eq!(cache.read("clipkey", 2.0).unwrap(), Some(vec![0xff, 0xd8, 0xff]));

        // Applying again replaces rather than appends.
        let again = AnalysisOutput {
            embedder_key: "model-a".into(),
            frames_analysed: 1,
            ..Default::default()
        };
        apply_analysis(&db, &cache, &item, again).unwrap();
        assert!(faces::for_media(&mut conn, item.id).unwrap().is_empty());
        assert_eq!(cache.read("clipkey", 2.0).unwrap(), None, "stale review frames are cleared");
    }

    #[test]
    fn a_skipped_output_marks_the_row_and_writes_nothing_else() {
        let db = Database::open_test().unwrap();
        let cache_dir = tempfile::tempdir().unwrap();
        let cache = VideoFrameCache::new(cache_dir.path());
        let item = video_row(&db);
        let output = AnalysisOutput {
            skipped: Some("video analysis is off".into()),
            ..Default::default()
        };
        apply_analysis(&db, &cache, &item, output).unwrap();
        let mut conn = db.conn().unwrap();
        let stored = media_repo::get_by_id(&mut conn, item.id).unwrap().unwrap();
        assert_eq!(stored.processing_status, "skipped");
        assert_eq!(stored.error.as_deref(), Some("video analysis is off"));
    }

    fn photo_row(db: &Database) -> Media {
        let mut conn = db.conn().unwrap();
        let shoot = shoots::create(&mut conn, "S", "C:\\s").unwrap();
        let id = media_repo::upsert(
            &mut conn,
            &NewMedia {
                shoot_id: shoot.id,
                path: "C:\\s\\a.jpg".into(),
                filename: "a.jpg".into(),
                media_type: MediaType::Photo,
                extension: "jpg".into(),
                file_size: 1,
                content_key: "photokey".into(),
                captured_at: None,
                normalized_relative_path: Some("a.jpg".into()),
            },
        )
        .unwrap();
        media_repo::get_by_id(&mut conn, id).unwrap().unwrap()
    }

    fn one_face(x: f64) -> AnalysisOutput {
        AnalysisOutput {
            faces: vec![FaceRecord {
                bbox: BoundingBox { x, y: 0.1, w: 0.2, h: 0.2 },
                landmarks: None,
                detection_confidence: 0.9,
                embedding: Some(vec![0.5, 0.5]),
                quality: 0.7,
                frame_time: None,
            }],
            embedder_key: "model-a".into(),
            frames_analysed: 1,
            ..Default::default()
        }
    }

    fn face_at(x: f64, y: f64, frame_time: Option<f64>) -> FaceRecord {
        FaceRecord {
            bbox: BoundingBox { x, y, w: 0.2, h: 0.2 },
            landmarks: None,
            detection_confidence: 0.9,
            embedding: Some(vec![0.5, 0.5]),
            quality: 0.7,
            frame_time,
        }
    }

    fn faces_out(faces: Vec<FaceRecord>) -> AnalysisOutput {
        AnalysisOutput {
            faces,
            embedder_key: "model-a".into(),
            frames_analysed: 1,
            ..Default::default()
        }
    }

    /// Task 06: a re-analysis replaces the detected faces, and a player a
    /// person confirmed stays on the new face that overlaps the old one.
    /// Suggestions are not carried: recognition makes those again.
    #[test]
    fn a_reanalysis_keeps_confirmed_players_on_overlapping_faces() {
        let db = Database::open_test().unwrap();
        let item = photo_row(&db);
        let mut conn = db.conn().unwrap();
        let alice = skwad_database::repo::people::get_or_create(&mut conn, "Alice", None).unwrap();
        let bob = skwad_database::repo::people::get_or_create(&mut conn, "Bob", None).unwrap();

        write_analysis(&mut conn, &item, &faces_out(vec![face_at(0.1, 0.1, None), face_at(0.6, 0.1, None)])).unwrap();
        let before = faces::for_media(&mut conn, item.id).unwrap();
        let left = before.iter().find(|f| f.bbox.x < 0.5).unwrap().id;
        let right = before.iter().find(|f| f.bbox.x > 0.5).unwrap().id;
        faces::assign(&mut conn, left, alice.id, Some(0.8)).unwrap();
        faces::set_suggestion(&mut conn, right, bob.id, 0.7).unwrap();

        // Slightly shifted boxes, as a new detector run gives, plus a new face.
        let again = vec![face_at(0.12, 0.11, None), face_at(0.61, 0.1, None), face_at(0.1, 0.6, None)];
        write_analysis(&mut conn, &item, &faces_out(again)).unwrap();

        let after = faces::for_media(&mut conn, item.id).unwrap();
        assert_eq!(after.len(), 3);
        assert!(after.iter().all(|f| f.id != left), "the faces were replaced");
        let carried = after.iter().find(|f| (f.bbox.x - 0.12).abs() < 1e-9).unwrap();
        assert_eq!((carried.person_id, carried.assignment.as_str()), (Some(alice.id), "confirmed"));
        for other in after.iter().filter(|f| f.id != carried.id) {
            assert_eq!((other.person_id, other.assignment.as_str()), (None, "unassigned"), "{other:?}");
        }
    }

    /// Two confirmed faces both overlap the same new face. The closer one takes
    /// it, and the other still gets its own next-best new face.
    #[test]
    fn each_confirmation_lands_on_its_own_face_when_boxes_compete() {
        let db = Database::open_test().unwrap();
        let item = photo_row(&db);
        let mut conn = db.conn().unwrap();
        let alice = skwad_database::repo::people::get_or_create(&mut conn, "Alice", None).unwrap();
        let bob = skwad_database::repo::people::get_or_create(&mut conn, "Bob", None).unwrap();

        write_analysis(&mut conn, &item, &faces_out(vec![face_at(0.10, 0.1, None), face_at(0.14, 0.1, None)])).unwrap();
        for face in faces::for_media(&mut conn, item.id).unwrap() {
            let person = if face.bbox.x < 0.12 { alice.id } else { bob.id };
            faces::assign(&mut conn, face.id, person, None).unwrap();
        }

        // Alice's old box overlaps the first new box most (0.90); Bob's overlaps
        // it too (0.74) but must fall back to the second (0.54).
        write_analysis(&mut conn, &item, &faces_out(vec![face_at(0.11, 0.1, None), face_at(0.20, 0.1, None)])).unwrap();

        let after = faces::for_media(&mut conn, item.id).unwrap();
        let person_at = |x: f64| after.iter().find(|f| (f.bbox.x - x).abs() < 1e-9).unwrap().person_id;
        assert_eq!(person_at(0.11), Some(alice.id));
        assert_eq!(person_at(0.20), Some(bob.id));
    }

    /// A box that moved too far, or a face from another moment of a video, is
    /// a different face: the confirmation is not guessed onto it.
    #[test]
    fn a_confirmation_is_not_carried_to_a_face_that_barely_overlaps_or_is_from_another_frame() {
        let db = Database::open_test().unwrap();
        let item = video_row(&db);
        let mut conn = db.conn().unwrap();
        let alice = skwad_database::repo::people::get_or_create(&mut conn, "Alice", None).unwrap();

        write_analysis(&mut conn, &item, &faces_out(vec![face_at(0.1, 0.1, Some(2.0))])).unwrap();
        let old = faces::for_media(&mut conn, item.id).unwrap()[0].id;
        faces::assign(&mut conn, old, alice.id, None).unwrap();

        // Same box at 7 s, and a box shifted by half its width at 2 s.
        let again = vec![face_at(0.1, 0.1, Some(7.0)), face_at(0.2, 0.1, Some(2.0))];
        write_analysis(&mut conn, &item, &faces_out(again)).unwrap();

        let after = faces::for_media(&mut conn, item.id).unwrap();
        assert_eq!(after.len(), 2);
        assert!(after.iter().all(|f| f.person_id.is_none() && f.assignment == "unassigned"), "{after:?}");

        // A third pass finds the face again at 2 s: carried, and the video's
        // timeline shows the player without waiting for recognition.
        let old = after.iter().find(|f| f.frame_time == Some(2.0)).unwrap().id;
        faces::assign(&mut conn, old, alice.id, None).unwrap();
        write_analysis(&mut conn, &item, &faces_out(vec![face_at(0.21, 0.1, Some(2.0))])).unwrap();
        let timeline = video_repo::for_media(&mut conn, item.id).unwrap();
        assert_eq!(timeline.len(), 1);
        assert_eq!(timeline[0].person_id, Some(alice.id));
    }

    #[test]
    fn video_rollback_and_retry_preserve_review_work() {
        use skwad_database::repo::{groups, people};
        let db = Database::open_test().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let cache = VideoFrameCache::new(dir.path());
        let item = video_row(&db);
        let output = |x, byte| AnalysisOutput {
            faces: vec![face_at(x, 0.1, Some(2.0))],
            sample_times: vec![2.0],
            review_frames: vec![ReviewFrame { timestamp: 2.0, jpeg: vec![0xff, 0xd8, byte] }],
            frames_analysed: 1,
            ..Default::default()
        };
        apply_analysis(&db, &cache, &item, output(0.1, 1)).unwrap();
        let mut conn = db.conn().unwrap();
        let alice = people::get_or_create(&mut conn, "Alice", None).unwrap();
        let old = faces::for_media(&mut conn, item.id).unwrap()[0].id;
        faces::assign(&mut conn, old, alice.id, None).unwrap();
        let group = groups::get_or_create(&mut conn, item.shoot_id, "Manual", None).unwrap();
        groups::add_media(&mut conn, group.id, &[item.id]).unwrap();
        drop(conn);

        let verify = |byte| {
            let mut conn = db.conn().unwrap();
            let found = faces::for_media(&mut conn, item.id).unwrap();
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].person_id, Some(alice.id));
            assert_eq!(found[0].assignment, "confirmed");
            assert_eq!(groups::media_ids(&mut conn, group.id, None).unwrap(), vec![item.id]);
            assert_eq!(video_repo::sample_times(&mut conn, item.id).unwrap(), vec![2.0]);
            assert_eq!(cache.read("clipkey", 2.0).unwrap(), Some(vec![0xff, 0xd8, byte]));
            found[0].id
        };
        let failed = db.transaction(|tx| {
            write_analysis(tx, &item, &output(0.12, 2))?;
            Err::<(), _>(DbError::other("injected before commit"))
        });
        assert!(failed.unwrap_err().to_string().contains("injected before commit"));
        assert_eq!(verify(1), old);
        apply_analysis(&db, &cache, &item, output(0.12, 2)).unwrap();
        assert_ne!(verify(2), old);
    }

    /// Task 06: every database write of a re-analysis happens in the caller's
    /// transaction, so a failure part way through leaves the earlier analysis
    /// exactly as it was.
    #[test]
    fn a_failure_before_commit_leaves_the_previous_analysis_intact() {
        let db = Database::open_test().unwrap();
        let item = photo_row(&db);
        db.transaction(|tx| write_analysis(tx, &item, &one_face(0.1))).unwrap();
        let mut conn = db.conn().unwrap();
        let before = faces::for_media(&mut conn, item.id).unwrap();
        assert_eq!(before.len(), 1);

        let failed = db.transaction(|tx| {
            write_analysis(tx, &item, &one_face(0.6))?;
            Err::<(), _>(skwad_database::DbError::other("injected after the replacement started"))
        });
        assert!(failed.is_err());

        let after = faces::for_media(&mut conn, item.id).unwrap();
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].id, before[0].id, "the earlier detection survives, with whatever was confirmed on it");
        let stored = media_repo::get_by_id(&mut conn, item.id).unwrap().unwrap();
        assert_eq!(stored.processing_status, "analysed");
        assert_eq!(stored.face_count, 1);
    }

    /// Task 14: the analysis write and the job's completion happen under the
    /// current lease, in one transaction. A worker whose lease was reissued
    /// publishes nothing, and a repeated delivery changes nothing.
    #[test]
    fn only_the_current_lease_holder_can_write_and_complete() {
        use skwad_database::models::JobKind;

        let db = Database::open_test().unwrap();
        let cache_dir = tempfile::tempdir().unwrap();
        let cache = VideoFrameCache::new(cache_dir.path());
        let item = photo_row(&db);
        let mut conn = db.conn().unwrap();
        let job_id = jobs::enqueue(&mut conn, item.shoot_id, JobKind::AnalysePhoto, Some(item.id), 100, None).unwrap();
        let a = jobs::claim_next(&mut conn, None, "worker-a").unwrap().unwrap();
        let stale = a.token().unwrap().to_string();
        conn.exec(
            "UPDATE jobs SET lease_expires_at = '2000-01-01T00:00:00Z' WHERE id = $1",
            skwad_database::params![job_id],
        )
        .unwrap();
        jobs::reap_expired(&mut conn).unwrap();
        let b = jobs::claim_next(&mut conn, None, "worker-b").unwrap().unwrap();
        let current = b.token().unwrap().to_string();

        let late = apply_analysis_for_job(&db, &cache, &item, one_face(0.1), job_id, &stale).unwrap();
        assert!(late.is_none(), "the stale holder is refused");
        assert!(faces::for_media(&mut conn, item.id).unwrap().is_empty(), "and wrote nothing");
        assert_eq!(jobs::get_by_id(&mut conn, job_id).unwrap().unwrap().state, "running");

        let settled = apply_analysis_for_job(&db, &cache, &item, one_face(0.6), job_id, &current).unwrap();
        assert_eq!(settled.map(|o| o.faces_detected), Some(1));
        let done = jobs::get_by_id(&mut conn, job_id).unwrap().unwrap();
        assert_eq!(done.state, "done");
        assert_eq!(faces::for_media(&mut conn, item.id).unwrap().len(), 1);

        let again = apply_analysis_for_job(&db, &cache, &item, one_face(0.6), job_id, &current).unwrap();
        assert!(again.is_none(), "a second delivery is refused");
        assert_eq!(faces::for_media(&mut conn, item.id).unwrap().len(), 1, "still one result");
        assert_eq!(jobs::get_by_id(&mut conn, job_id).unwrap().unwrap().finished_at, done.finished_at);
    }

    /// Task 14, the frames half. The cache the review screens read changes only
    /// when the current lease holder's analysis commits: a stale holder's frames
    /// are not cached and the video's earlier frames are not cleared for it, and
    /// a repeated delivery caches nothing again.
    #[test]
    fn only_the_current_lease_holder_publishes_review_frames() {
        use skwad_database::models::JobKind;

        let db = Database::open_test().unwrap();
        let cache_dir = tempfile::tempdir().unwrap();
        let cache = VideoFrameCache::new(cache_dir.path());
        let item = video_row(&db);
        cache.store_encoded(&[9], &item.content_key, 9.0).unwrap();
        let with_frame = |at: f64| AnalysisOutput {
            review_frames: vec![ReviewFrame { timestamp: at, jpeg: vec![1] }],
            ..one_face(0.1)
        };

        let mut conn = db.conn().unwrap();
        let job_id = jobs::enqueue(&mut conn, item.shoot_id, JobKind::AnalyseVideo, Some(item.id), 120, None).unwrap();
        let a = jobs::claim_next(&mut conn, None, "worker-a").unwrap().unwrap();
        let stale = a.token().unwrap().to_string();
        conn.exec(
            "UPDATE jobs SET lease_expires_at = '2000-01-01T00:00:00Z' WHERE id = $1",
            skwad_database::params![job_id],
        )
        .unwrap();
        jobs::reap_expired(&mut conn).unwrap();
        let b = jobs::claim_next(&mut conn, None, "worker-b").unwrap().unwrap();
        let current = b.token().unwrap().to_string();

        let late = apply_analysis_for_job(&db, &cache, &item, with_frame(1.0), job_id, &stale).unwrap();
        assert!(late.is_none());
        assert_eq!(cache.read(&item.content_key, 1.0).unwrap(), None, "the stale holder's frame is not cached");
        assert!(cache.read(&item.content_key, 9.0).unwrap().is_some(), "and the earlier frames were not cleared for it");

        let settled = apply_analysis_for_job(&db, &cache, &item, with_frame(2.0), job_id, &current).unwrap();
        assert!(settled.is_some());
        assert!(cache.read(&item.content_key, 2.0).unwrap().is_some(), "the current holder's frame is cached");
        assert_eq!(cache.read(&item.content_key, 9.0).unwrap(), None, "in place of the earlier ones");

        std::fs::remove_file(cache.path_for(&item.content_key, 2.0)).unwrap();
        let again = apply_analysis_for_job(&db, &cache, &item, with_frame(2.0), job_id, &current).unwrap();
        assert!(again.is_none());
        assert_eq!(cache.read(&item.content_key, 2.0).unwrap(), None, "a repeated delivery caches nothing");
    }
}
