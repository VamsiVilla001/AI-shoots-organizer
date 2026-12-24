//! A second opinion on each suggested name, from Jev (TypeSafe's hosted model).
//!
//! Recognition proposes a player by comparing its own face vectors. This puts the same
//! question another way: the suggested face and a confirmed face of that player go side by
//! side in one picture, and the model says how likely they are one person. The answer is
//! kept beside the suggestion for a reviewer to see. It never names, confirms or removes
//! anything, and processing carries on without it: whatever could not be asked stays
//! "not checked".
//!
//! What leaves this computer is that one picture of two face crops. No names, no file names.

use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use base64::Engine as _;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use image::{Rgb, RgbImage};
use serde_json::{json, Value};

use skwad_database::models::{BoundingBox, Face};
use skwad_database::repo::{faces, media as media_repo};
use skwad_database::Database;

use crate::stages::StageError;
use crate::state::AppState;

const ENDPOINT: &str = "https://api.typesafe.ai/v1/systemone";
/// Names the file holding the Jev key. Without it nothing is sent anywhere.
const KEY_FILE_VAR: &str = "JEV_KEY_FILE";
/// Each face is this many pixels square, with a strip of white between the two.
const TILE: u32 = 300;
const GAP: u32 = 8;
/// The room left around a face, as a fraction of its size: the same as the screens use.
const PADDING: f64 = 0.35;
/// Photos are decoded no larger than this; a face never needs more.
const SOURCE_MAX_DIM: u32 = 2048;
/// Questions in the air at one time.
const AT_ONCE: usize = 4;
/// Confirmed faces tried before giving up on a player whose originals cannot be read.
const REFERENCES_TRIED: i64 = 3;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CheckReport {
    pub suggestions: usize,
    pub checked: usize,
}

/// One question to the model: a JPEG of two faces in, the chance they are one person out.
type Ask<'a> = dyn Fn(&[u8]) -> Result<f64, String> + Sync + 'a;

/// Asks about every suggestion in the shoot that has no opinion yet.
pub fn run(state: &AppState, shoot_id: i64) -> Result<CheckReport, StageError> {
    let Some(key) = jev_key() else {
        tracing::warn!(shoot = shoot_id, "no second opinion: {KEY_FILE_VAR} names no readable key file");
        return Ok(CheckReport::default());
    };
    let client = match reqwest::blocking::Client::builder().timeout(Duration::from_secs(30)).build() {
        Ok(client) => client,
        Err(error) => {
            tracing::warn!(shoot = shoot_id, %error, "no second opinion: could not set up the connection");
            return Ok(CheckReport::default());
        }
    };
    check_shoot(&state.db, shoot_id, &|face| face_picture(state, face), &|pair| ask_jev(&client, &key, pair))
}

fn check_shoot(
    db: &Database,
    shoot_id: i64,
    picture: &dyn Fn(&Face) -> Option<RgbImage>,
    ask: &Ask<'_>,
) -> Result<CheckReport, StageError> {
    let due = faces::suggestions_without_opinion(&mut db.conn()?, shoot_id)?;
    let mut report = CheckReport { suggestions: due.len(), checked: 0 };
    let mut references: HashMap<i64, Option<RgbImage>> = HashMap::new();

    for batch in due.chunks(AT_ONCE) {
        // Pictures are cut one at a time; only the waiting for answers is shared out.
        let mut pairs = Vec::new();
        for face in batch {
            let Some(person_id) = face.person_id else { continue };
            let reference = match references.entry(person_id) {
                Entry::Occupied(known) => known.into_mut(),
                Entry::Vacant(slot) => {
                    let confirmed = faces::reference_faces(&mut db.conn()?, person_id, REFERENCES_TRIED)?;
                    slot.insert(confirmed.iter().find_map(picture))
                }
            };
            let Some(reference) = reference.as_ref() else { continue };
            let Some(pair) = picture(face).and_then(|suggested| side_by_side(reference, &suggested)) else {
                continue;
            };
            pairs.push((face.id, person_id, pair));
        }

        let answers: Vec<Result<f64, String>> = std::thread::scope(|scope| {
            let asking: Vec<_> = pairs.iter().map(|(_, _, pair)| scope.spawn(move || ask(pair))).collect();
            asking
                .into_iter()
                .map(|thread| thread.join().unwrap_or_else(|_| Err("the request stopped unexpectedly".into())))
                .collect()
        });

        let mut refused = None;
        for ((face_id, person_id, _), answer) in pairs.iter().zip(&answers) {
            match answer {
                Ok(same) => {
                    faces::set_opinion(&mut db.conn()?, *face_id, *person_id, *same)?;
                    report.checked += 1;
                }
                Err(error) => refused = Some(error.as_str()),
            }
        }
        // Nothing in a whole batch got through: stop, rather than wait out every other one.
        if let Some(error) = refused {
            tracing::warn!(shoot = shoot_id, error, "a second opinion could not be had");
            if answers.iter().all(Result::is_err) {
                break;
            }
        }
    }
    Ok(report)
}

/// The face cut out of its own photo, or out of the video frame it was found in.
fn face_picture(state: &AppState, face: &Face) -> Option<RgbImage> {
    let media = media_repo::get_by_id(&mut state.db.conn().ok()?, face.media_id).ok()??;
    let frame = match face.frame_time {
        Some(at) => image::load_from_memory(&crate::media::frame(state, &media, at).ok()?.bytes).ok()?.to_rgb8(),
        None => {
            let ffmpeg = crate::pipeline::discover_ffmpeg(&state.settings());
            skwad_media_core::decode::load_image(
                Path::new(&media.path),
                media.orientation.clamp(1, 8) as u16,
                Some(SOURCE_MAX_DIM),
                ffmpeg.as_ref(),
            )
            .ok()?
        }
    };
    cut_face(&frame, face.bbox)
}

/// A square of pixels around the face, kept inside the frame.
fn cut_face(frame: &RgbImage, bbox: BoundingBox) -> Option<RgbImage> {
    let (width, height) = (f64::from(frame.width()), f64::from(frame.height()));
    let side = ((bbox.w * width).max(bbox.h * height) * (1.0 + 2.0 * PADDING)).min(width).min(height);
    if !side.is_finite() || side < 1.0 {
        return None;
    }
    let left = ((bbox.x + bbox.w / 2.0) * width - side / 2.0).clamp(0.0, width - side);
    let top = ((bbox.y + bbox.h / 2.0) * height - side / 2.0).clamp(0.0, height - side);
    let cut = imageops::crop_imm(frame, left as u32, top as u32, side as u32, side as u32).to_image();
    Some(imageops::resize(&cut, TILE, TILE, FilterType::CatmullRom))
}

fn side_by_side(left: &RgbImage, right: &RgbImage) -> Option<Vec<u8>> {
    let mut pair = RgbImage::from_pixel(TILE * 2 + GAP, TILE, Rgb([255, 255, 255]));
    imageops::replace(&mut pair, left, 0, 0);
    imageops::replace(&mut pair, right, i64::from(TILE + GAP), 0);
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 90).encode_image(&pair).ok()?;
    Some(jpeg)
}

fn request(pair: &[u8]) -> Value {
    json!({
        "model": "jev-latest",
        "state": { "picture": "SHOT1 shows two cut-out photographs of faces, one on the left and one on the right." },
        "assets": { "SHOT1": {
            "type": "image",
            "format": "jpeg",
            "data_base64": base64::engine::general_purpose::STANDARD.encode(pair),
        } },
        "questions": {
            "two": { "type": "noul", "instructions": "Does SHOT1 show two face photographs side by side?" },
            "same": { "type": "noul", "instructions": "Do the left and right photographs show the same person?" },
        },
    })
}

/// The answer is only believed when the question whose answer is known came back right.
fn read_answer(body: &Value) -> Result<f64, String> {
    let chance = |name: &str| body["answers"][name]["noul"].as_f64().filter(|p| (0.0..=1.0).contains(p));
    match (chance("two"), chance("same")) {
        (Some(two), Some(same)) if two >= 0.5 => Ok(same),
        (Some(_), Some(_)) => Err("the model did not see two faces side by side".into()),
        _ => Err("the answer held no probability".into()),
    }
}

fn ask_jev(client: &reqwest::blocking::Client, key: &str, pair: &[u8]) -> Result<f64, String> {
    let response = client
        .post(ENDPOINT)
        .bearer_auth(key)
        .header("TypeSafe-Danger-Zone-Images", "true")
        .json(&request(pair))
        .send()
        .map_err(|error| error.to_string())?;
    // The status alone: an error body is not something to copy into a log.
    if !response.status().is_success() {
        return Err(format!("the model answered HTTP {}", response.status().as_u16()));
    }
    read_answer(&response.json().map_err(|error| error.to_string())?)
}

/// `None` when no key file is named or it holds nothing. The key is never logged.
fn jev_key() -> Option<String> {
    let raw = std::fs::read_to_string(std::env::var_os(KEY_FILE_VAR)?).ok()?;
    let key = key_in(&raw);
    (!key.is_empty()).then(|| key.to_string())
}

/// The file may hold the bare key, or a line such as `name = key`.
fn key_in(raw: &str) -> &str {
    let raw = raw.trim();
    raw.char_indices()
        .filter(|(_, c)| matches!(c, ':' | '='))
        .map(|(at, _)| raw[at + 1..].trim_start())
        .find(|rest| !rest.is_empty() && !rest.contains(char::is_whitespace))
        .unwrap_or(raw)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use skwad_database::models::{Face, MediaType, NewFace, NewMedia};
    use skwad_database::repo::{people, shoots};

    use super::*;

    /// A shoot with one confirmed face of a player and `suggested` faces put down to them.
    fn seed(suggested: usize) -> (Database, i64, i64, Vec<i64>) {
        let db = Database::open_test().unwrap();
        let mut conn = db.conn().unwrap();
        let shoot_id = shoots::create(&mut conn, "Test Shoot", "C:\\shoot").unwrap().id;
        let person_id = people::get_or_create(&mut conn, "Aarav", None).unwrap().id;
        let mut add = |name: String| {
            let media_id = media_repo::upsert(
                &mut conn,
                &NewMedia {
                    shoot_id,
                    path: format!("C:\\shoot\\{name}"),
                    filename: name.clone(),
                    media_type: MediaType::Photo,
                    extension: "jpg".into(),
                    file_size: 1,
                    content_key: name,
                    captured_at: None,
                    normalized_relative_path: None,
                },
            )
            .unwrap();
            faces::insert(
                &mut conn,
                &NewFace {
                    media_id,
                    shoot_id,
                    bbox: BoundingBox { x: 0.2, y: 0.2, w: 0.3, h: 0.3 },
                    landmarks: None,
                    detection_confidence: 0.9,
                    embedding: Some(vec![1.0, 0.0]),
                    quality: Some(0.7),
                    frame_time: None,
                    crop_path: None,
                    model_key: None,
                },
            )
            .unwrap()
        };
        let confirmed = add("confirmed.jpg".into());
        let ids: Vec<i64> = (0..suggested).map(|i| add(format!("{i}.jpg"))).collect();
        faces::assign(&mut conn, confirmed, person_id, None).unwrap();
        for id in &ids {
            faces::set_suggestion(&mut conn, *id, person_id, 0.6).unwrap();
        }
        drop(conn);
        (db, shoot_id, person_id, ids)
    }

    fn plain(_: &Face) -> Option<RgbImage> {
        Some(RgbImage::from_pixel(TILE, TILE, Rgb([90, 90, 90])))
    }

    fn face(db: &Database, id: i64) -> Face {
        faces::get_by_id(&mut db.conn().unwrap(), id).unwrap().unwrap()
    }

    #[test]
    fn a_suggestion_gets_an_opinion_without_changing_who_it_is() {
        let (db, shoot_id, person_id, ids) = seed(1);
        let before = face(&db, ids[0]);
        assert_eq!(before.second_opinion, None);

        let report = check_shoot(&db, shoot_id, &plain, &|pair| {
            let sent = image::load_from_memory(pair).unwrap();
            assert_eq!((sent.width(), sent.height()), (TILE * 2 + GAP, TILE));
            Ok(0.2)
        })
        .unwrap();

        assert_eq!(report, CheckReport { suggestions: 1, checked: 1 });
        let after = face(&db, ids[0]);
        assert_eq!(after.second_opinion, Some(0.2));
        assert_eq!((after.person_id, after.assignment.as_str()), (Some(person_id), "suggested"));
        assert_eq!(after.edit_revision, before.edit_revision, "an opinion is not an edit");
    }

    #[test]
    fn an_answer_already_had_is_not_asked_for_again_until_the_player_changes() {
        let (db, shoot_id, person_id, ids) = seed(2);
        let asked = AtomicUsize::new(0);
        let ask = |_: &[u8]| {
            asked.fetch_add(1, Ordering::SeqCst);
            Ok(0.9)
        };
        check_shoot(&db, shoot_id, &plain, &ask).unwrap();

        // Recognition clears its suggestions and makes them again: the answers still stand.
        let mut conn = db.conn().unwrap();
        faces::clear_suggestions_for_shoot(&mut conn, shoot_id).unwrap();
        for id in &ids {
            faces::set_suggestion(&mut conn, *id, person_id, 0.6).unwrap();
        }
        check_shoot(&db, shoot_id, &plain, &ask).unwrap();
        assert_eq!(asked.load(Ordering::SeqCst), 2);
        assert_eq!(face(&db, ids[0]).second_opinion, Some(0.9));

        // Put down to somebody else, the old answer no longer applies.
        let other = people::get_or_create(&mut conn, "Meera", None).unwrap().id;
        faces::set_suggestion(&mut conn, ids[0], other, 0.6).unwrap();
        assert_eq!(face(&db, ids[0]).second_opinion, None);
    }

    #[test]
    fn a_model_that_cannot_be_reached_is_not_asked_over_and_over() {
        let (db, shoot_id, _, ids) = seed(AT_ONCE * 2 + 1);
        let asked = AtomicUsize::new(0);

        let report = check_shoot(&db, shoot_id, &plain, &|_| {
            asked.fetch_add(1, Ordering::SeqCst);
            Err("no network".into())
        })
        .unwrap();

        assert_eq!(asked.load(Ordering::SeqCst), AT_ONCE);
        assert_eq!(report.checked, 0);
        assert!(ids.iter().all(|id| face(&db, *id).second_opinion.is_none()));
    }

    #[test]
    fn a_face_whose_picture_cannot_be_read_stays_unchecked() {
        let (db, shoot_id, _, ids) = seed(2);
        let missing = ids[0];

        let report = check_shoot(
            &db,
            shoot_id,
            &|face| (face.id != missing).then(|| plain(face)).flatten(),
            &|_| Ok(0.8),
        )
        .unwrap();

        assert_eq!(report, CheckReport { suggestions: 2, checked: 1 });
        assert_eq!(face(&db, missing).second_opinion, None);
    }

    #[test]
    fn a_face_is_cut_square_and_stays_inside_the_frame() {
        let frame = RgbImage::from_pixel(1000, 500, Rgb([10, 20, 30]));
        for bbox in [
            BoundingBox { x: 0.0, y: 0.0, w: 0.1, h: 0.2 },
            BoundingBox { x: 0.95, y: 0.9, w: 0.05, h: 0.1 },
            BoundingBox { x: 0.0, y: 0.0, w: 1.0, h: 1.0 },
        ] {
            let cut = cut_face(&frame, bbox).unwrap();
            assert_eq!((cut.width(), cut.height()), (TILE, TILE));
        }
        assert!(cut_face(&frame, BoundingBox { x: 0.5, y: 0.5, w: 0.0, h: 0.0 }).is_none());
    }

    #[test]
    fn an_answer_is_believed_only_when_the_known_question_came_back_right() {
        let body = |two: f64, same: f64| json!({ "answers": { "two": { "noul": two }, "same": { "noul": same } } });
        assert_eq!(read_answer(&body(0.9, 0.3)), Ok(0.3));
        assert!(read_answer(&body(0.2, 0.3)).is_err());
        assert!(read_answer(&json!({ "error": "no" })).is_err());
    }

    /// A face drawn here, so that nothing of anybody's is sent.
    fn drawn_face() -> RgbImage {
        let inside = |x: f32, y: f32, cx: f32, cy: f32, rx: f32, ry: f32| ((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2) <= 1.0;
        RgbImage::from_fn(TILE, TILE, |x, y| {
            let (x, y) = (x as f32, y as f32);
            Rgb(if inside(x, y, 115.0, 140.0, 14.0, 9.0) || inside(x, y, 185.0, 140.0, 14.0, 9.0) {
                [30, 20, 15]
            } else if inside(x, y, 150.0, 210.0, 34.0, 9.0) {
                [130, 50, 45]
            } else if inside(x, y, 150.0, 175.0, 10.0, 22.0) {
                [175, 120, 85]
            } else if inside(x, y, 150.0, 160.0, 75.0, 100.0) {
                if y < 100.0 { [40, 28, 20] } else { [200, 145, 105] }
            } else if inside(x, y, 150.0, 320.0, 130.0, 70.0) {
                [40, 90, 140]
            } else {
                [60, 110, 80]
            })
        })
    }

    /// `JEV_KEY_FILE=<file> cargo test -p skwad-app-core --lib second_opinion -- --ignored --nocapture`
    #[test]
    #[ignore = "asks the real model, which needs a key and costs tokens"]
    fn the_real_model_reads_the_request() {
        let key = jev_key().expect("JEV_KEY_FILE names a key file");
        let client = reqwest::blocking::Client::builder().timeout(Duration::from_secs(30)).build().unwrap();
        let face = drawn_face();
        let same = ask_jev(&client, &key, &side_by_side(&face, &face).unwrap()).unwrap();
        println!("the same drawn face twice: {same}");
        assert!((0.0..=1.0).contains(&same));
    }

    #[test]
    fn the_key_file_may_hold_the_bare_key_or_a_named_one() {
        assert_eq!(key_in("abc123\r\n"), "abc123");
        assert_eq!(key_in("JEV_API_KEY = abc123"), "abc123");
        assert_eq!(key_in("key: abc123\n"), "abc123");
    }
}
