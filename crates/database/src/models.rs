//! Row types and the enums that back the `TEXT` status columns.
//!
//! Everything here serialises to camelCase so it can cross the Tauri IPC
//! boundary and land in the TypeScript layer unchanged. The mirrored TS
//! definitions live in `packages/shared-types`.

use serde::{Deserialize, Serialize};

macro_rules! string_enum {
    ($name:ident { $($(#[$meta:meta])* $variant:ident => $text:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub enum $name {
            $($(#[$meta])* $variant),+
        }

        impl $name {
            pub fn as_str(&self) -> &'static str {
                match self { $(Self::$variant => $text),+ }
            }

            pub fn parse(s: &str) -> Option<Self> {
                match s { $($text => Some(Self::$variant),)+ _ => None }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        // These enums are stored as the `TEXT` their `as_str()` produces.
        // Under rusqlite a `ToSql` impl let them be passed to `params!`
        // directly; rust-postgres resolves a parameter's type from the
        // statement, and a custom impl would have to accept the `TEXT` OID
        // explicitly for no gain — so call sites pass `.as_str()` instead,
        // which is what the impl did anyway.
        impl $name {
            /// Every variant, in declaration order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
        }
    };
}

string_enum!(ShootStatus {
    Created => "created",
    Scanning => "scanning",
    Scanned => "scanned",
    Processing => "processing",
    Paused => "paused",
    Completed => "completed",
    Failed => "failed",
});

string_enum!(MediaType {
    Photo => "photo",
    Video => "video",
});

string_enum!(ProcessingStatus {
    Pending => "pending",
    Indexed => "indexed",
    Thumbnailed => "thumbnailed",
    Analysing => "analysing",
    Analysed => "analysed",
    Failed => "failed",
    Skipped => "skipped",
});

string_enum!(FaceAssignment {
    /// Detected, but not matched to anyone yet.
    Unassigned => "unassigned",
    /// The matcher proposed a person; a human has not agreed yet.
    Suggested => "suggested",
    /// A human confirmed this face belongs to `person_id`.
    Confirmed => "confirmed",
    /// A human said the suggestion was wrong.
    Rejected => "rejected",
    /// Not a usable face (false positive, crowd background, motion blur).
    Ignored => "ignored",
});

string_enum!(ClusterStatus {
    Unnamed => "unnamed",
    Named => "named",
    Ignored => "ignored",
});

string_enum!(AlbumType {
    Player => "player",
    MultiPlayer => "multiPlayer",
    Unidentified => "unidentified",
    Team => "team",
    /// Grouped by how many people are in the file, independently of who they
    /// are: "Single", "Two persons", and so on.
    GroupSize => "groupSize",
});

string_enum!(JobKind {
    Scan => "scan",
    Thumbnail => "thumbnail",
    Proxy => "proxy",
    AnalysePhoto => "analysePhoto",
    AnalyseVideo => "analyseVideo",
    Recognise => "recognise",
    SecondOpinion => "secondOpinion",
    Cluster => "cluster",
    Albums => "albums",
});

string_enum!(JobState {
    Queued => "queued",
    Running => "running",
    Done => "done",
    Failed => "failed",
    Cancelled => "cancelled",
});

string_enum!(ExportStatus {
    Queued => "queued",
    Running => "running",
    Completed => "completed",
    Failed => "failed",
    Cancelled => "cancelled",
});

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shoot {
    pub id: i64,
    pub name: String,
    /// Where the *scanner* reads the shoot from. Baked into every media row's
    /// `content_key`, so it never changes once files have been indexed.
    pub source_path: String,
    /// Where *other machines* reach the same folder — typically a UNC path.
    /// `None` means the shoot is only reachable from the machine that scanned
    /// it. See [`crate::paths`].
    pub share_path: Option<String>,
    pub status: String,
    pub notes: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// A shoot plus the counts the Shoots screen renders (§21).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShootSummary {
    #[serde(flatten)]
    pub shoot: Shoot,
    pub photo_count: i64,
    pub video_count: i64,
    pub face_count: i64,
    pub person_count: i64,
    pub unknown_cluster_count: i64,
    pub pending_jobs: i64,
    pub failed_jobs: i64,
    pub processing_started_at: Option<String>,
    pub scan_completed_at: Option<String>,
    pub processing_completed_at: Option<String>,
    pub processing_duration_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Media {
    pub id: i64,
    pub shoot_id: i64,
    pub path: String,
    pub filename: String,
    pub media_type: String,
    pub extension: String,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub duration: Option<f64>,
    pub file_size: i64,
    pub content_key: String,
    /// The file's path below the shoot's source root, `/`-separated. What a
    /// client joins onto `shoots.share_path` to open the original. `None` only
    /// for rows indexed before this was written, whose path does not sit under
    /// the shoot root.
    pub normalized_relative_path: Option<String>,
    pub captured_at: Option<String>,
    pub indexed_at: String,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens: Option<String>,
    pub iso: Option<i64>,
    pub focal_length: Option<f64>,
    pub aperture: Option<f64>,
    pub shutter: Option<String>,
    pub orientation: i64,
    pub thumbnail_path: Option<String>,
    pub processing_status: String,
    /// Number of detected face *rows*. For a video this counts every sampled
    /// frame, so it is not the number of people — see `person_count`.
    pub face_count: i64,
    /// Number of distinct people in the file, which is what group-size albums
    /// are built from.
    pub person_count: i64,
    /// Editorial quality hints derived locally from the cached thumbnail.
    pub quality_score: Option<f64>,
    pub sharpness_score: Option<f64>,
    pub exposure_score: Option<f64>,
    /// Hex-encoded 64-bit difference hash used for near-duplicate grouping.
    pub perceptual_hash: Option<String>,
    pub duplicate_group_id: Option<i64>,
    pub duplicate_count: i64,
    pub is_best_shot: bool,
    /// Human editor rating (0 means unrated; 1..=5 are stars).
    pub rating: i64,
    /// Human editor flag: none | pick | reject.
    pub pick_state: String,
    pub error: Option<String>,
    /// Rises by one each time an editor's change to this really lands; send it
    /// back as `expectedRevisions` to find out whether someone else changed it
    /// first. Older servers do not send it, hence the default.
    #[serde(default)]
    pub edit_revision: i64,
}

/// A newly scanned file, before it has an id.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewMedia {
    pub shoot_id: i64,
    pub path: String,
    pub filename: String,
    pub media_type: MediaType,
    pub extension: String,
    pub file_size: i64,
    pub content_key: String,
    pub captured_at: Option<String>,
    /// See [`Media::normalized_relative_path`]. The scanner derives it with
    /// [`crate::paths::relative_to_root`].
    pub normalized_relative_path: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaMetadata {
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub duration: Option<f64>,
    pub captured_at: Option<String>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens: Option<String>,
    pub iso: Option<i64>,
    pub focal_length: Option<f64>,
    pub aperture: Option<f64>,
    pub shutter: Option<String>,
    pub orientation: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub id: i64,
    pub name: String,
    pub team: Option<String>,
    pub notes: Option<String>,
    pub cover_face_id: Option<i64>,
    pub created_at: String,
    pub updated_at: String,
    /// Rises by one each time an editor's change to this really lands; send it
    /// back as `expectedRevisions` to find out whether someone else changed it
    /// first. Older servers do not send it, hence the default.
    #[serde(default)]
    pub edit_revision: i64,
}

/// A player plus the library statistics the Players screen shows (§22).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonSummary {
    #[serde(flatten)]
    pub person: Person,
    pub face_sample_count: i64,
    pub media_count: i64,
    pub shoot_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Face {
    pub id: i64,
    pub media_id: i64,
    pub shoot_id: i64,
    pub person_id: Option<i64>,
    pub cluster_id: Option<i64>,
    pub embedding_dim: Option<i64>,
    pub bbox: BoundingBox,
    pub detection_confidence: f64,
    pub recognition_confidence: Option<f64>,
    pub assignment: String,
    pub quality: Option<f64>,
    pub frame_time: Option<f64>,
    pub crop_path: Option<String>,
    pub created_at: String,
    /// Content hash of the embedder that produced `embedding`. `None` is the
    /// cohort from before models had an identity; vectors are only ever
    /// compared within a cohort.
    pub model_key: Option<String>,
    /// Rises by one each time an editor's change to this really lands; send it
    /// back as `expectedRevisions` to find out whether someone else changed it
    /// first. Older servers do not send it, hence the default.
    #[serde(default)]
    pub edit_revision: i64,
    /// A second model's chance, 0 to 1, that this face and the player now
    /// suggested for it are one person. `None` means nobody has asked about
    /// this pairing. Advice only; older servers do not send it.
    #[serde(default)]
    pub second_opinion: Option<f64>,
}

/// Normalised against the full frame, so it survives thumbnail resizing.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoundingBox {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// A face row joined with what the review screen needs to draw it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FaceWithContext {
    #[serde(flatten)]
    pub face: Face,
    pub media_path: String,
    pub media_filename: String,
    pub media_type: String,
    pub thumbnail_path: Option<String>,
    pub person_name: Option<String>,
    pub cluster_label: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NewFace {
    pub media_id: i64,
    pub shoot_id: i64,
    pub bbox: BoundingBox,
    pub landmarks: Option<Vec<f32>>,
    pub detection_confidence: f64,
    pub embedding: Option<Vec<f32>>,
    pub quality: Option<f64>,
    pub frame_time: Option<f64>,
    pub crop_path: Option<String>,
    /// See [`Face::model_key`].
    pub model_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cluster {
    pub id: i64,
    pub shoot_id: i64,
    pub label: String,
    pub person_id: Option<i64>,
    pub status: String,
    pub face_count: i64,
    pub cover_face_id: Option<i64>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterSummary {
    #[serde(flatten)]
    pub cluster: Cluster,
    pub media_count: i64,
    pub person_name: Option<String>,
    pub cover_media_id: Option<i64>,
    pub cover_thumbnail_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Album {
    pub id: i64,
    pub shoot_id: i64,
    pub name: String,
    pub album_type: String,
    pub person_ids: Vec<i64>,
    pub cluster_id: Option<i64>,
    pub cover_media_id: Option<i64>,
    pub media_count: i64,
    pub photo_count: i64,
    pub video_count: i64,
    pub sort_order: i64,
    pub generated_at: String,
}

/// A folder an editor named in the app and filled themselves (§34).
///
/// The counterpart to [`Album`]: an album is derived from face assignments and
/// rebuilt on demand, a group is whatever a person decided it is and survives
/// re-analysis untouched.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub id: i64,
    pub shoot_id: i64,
    pub name: String,
    /// Overrides `name` as the folder name on export when set.
    pub folder_name: Option<String>,
    pub notes: Option<String>,
    /// The player this group was seeded from, when it came from an AI album.
    pub person_id: Option<i64>,
    pub sort_order: i64,
    pub media_count: i64,
    pub photo_count: i64,
    pub video_count: i64,
    pub cover_media_id: Option<i64>,
    pub created_at: String,
    pub updated_at: String,
    /// Rises by one each time an editor's change to this really lands; send it
    /// back as `expectedRevisions` to find out whether someone else changed it
    /// first. Older servers do not send it, hence the default.
    #[serde(default)]
    pub edit_revision: i64,
}

impl Group {
    /// The name the export folder is built from, before sanitising.
    pub fn export_name(&self) -> &str {
        self.folder_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.name)
    }
}

/// One membership row, flattened for the grid: which groups hold which file.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaGroupLink {
    pub media_id: i64,
    pub group_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoDetection {
    pub id: i64,
    pub media_id: i64,
    pub person_id: Option<i64>,
    pub face_id: Option<i64>,
    pub timestamp: f64,
    pub end_timestamp: Option<f64>,
    pub confidence: f64,
}

/// A person's appearances in one video, collapsed into ranges for the timeline.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoTimeline {
    pub media_id: i64,
    pub person_id: Option<i64>,
    pub person_name: Option<String>,
    pub appearances: Vec<VideoDetection>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: i64,
    pub shoot_id: i64,
    pub media_id: Option<i64>,
    pub kind: String,
    pub state: String,
    pub priority: i64,
    pub attempts: i64,
    pub payload: Option<String>,
    pub error: Option<String>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    /// The machine holding the lease while the job is `running`.
    pub owner: Option<String>,
    /// Fencing token issued at claim time. Every write the holder makes is
    /// gated on it, so a worker whose lease was reaped cannot write stale
    /// results over a newer claim's.
    pub lease_token: Option<String>,
    pub lease_expires_at: Option<String>,
    /// How many times a lease on this job expired under a worker. Separate
    /// from `attempts`, which only a genuine failure consumes.
    pub lease_losses: i64,
}

impl Job {
    /// The fencing token, for the holder of a freshly claimed job. Absent only
    /// on rows read back from the table rather than returned by a claim.
    pub fn token(&self) -> Option<&str> {
        self.lease_token.as_deref()
    }
}

/// One step of the pipeline, counted from the job queue. The panel renders
/// these in queue order so a reader can see what has finished, what is moving
/// and what has not started yet.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageProgress {
    /// The [`JobKind`] string this step is built from.
    pub kind: String,
    pub queued: i64,
    pub running: i64,
    pub done: i64,
    pub failed: i64,
}

impl StageProgress {
    pub fn total(&self) -> i64 {
        self.queued + self.running + self.done + self.failed
    }
}

/// A job the pool is executing right now, for the "working on" readout.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveJob {
    pub job_id: i64,
    pub kind: String,
    pub filename: Option<String>,
    pub started_at: Option<String>,
}

/// The counters behind the progress panel in §18.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessingProgress {
    pub shoot_id: i64,
    pub media_total: i64,
    pub media_scanned: i64,
    pub media_analysed: i64,
    pub media_failed: i64,
    pub faces_detected: i64,
    pub faces_recognised: i64,
    pub faces_unknown: i64,
    pub photos_total: i64,
    pub videos_total: i64,
    pub jobs_queued: i64,
    pub jobs_running: i64,
    pub jobs_failed: i64,
    pub jobs_done: i64,
    pub percent: f64,
    pub stage: String,
    /// Per-step counts, in the order the queue works through them.
    pub stages: Vec<StageProgress>,
    /// What the workers are executing at this instant.
    pub active: Vec<ActiveJob>,
    /// Set when the queue is stalled on something missing (FFmpeg, models)
    /// rather than making progress. Attached by the caller, which owns the
    /// worker state; the database itself cannot know it.
    pub blocked_reason: Option<String>,
    /// The [`JobKind`] that could not run, so the panel can mark the step it
    /// belongs to rather than the whole shoot.
    pub blocked_kind: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectCollectionSource {
    pub shoot_id: i64,
    pub group_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectCollection {
    pub id: String,
    pub project_id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub notes: Option<String>,
    pub sort_order: i64,
    pub sources: Vec<ProjectCollectionSource>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectMember {
    pub email: String,
    pub display_name: Option<String>,
    pub role: String,
    pub invitation_state: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub owner_account_id: String,
    pub owner_email: String,
    pub organisation: Option<String>,
    pub visibility: String,
    pub status: String,
    pub cover_media_id: Option<i64>,
    pub access_role: String,
    pub collections: Vec<ProjectCollection>,
    pub members: Vec<ProjectMember>,
    /// The shoots that belong to this project. Read-only here: saving a
    /// project ignores it, as it does `members`; `set_shoot_project` changes it.
    #[serde(default)]
    pub shoot_ids: Vec<i64>,
    pub media_count: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessingRun {
    pub id: i64,
    pub shoot_id: i64,
    pub status: String,
    pub started_at: String,
    pub scan_completed_at: Option<String>,
    pub completed_at: Option<String>,
    pub duration_ms: i64,
    pub cpu_metric_scope: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessingStageTiming {
    pub stage: String,
    pub started_at: String,
    pub completed_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessingResourceSample {
    pub recorded_at: String,
    pub elapsed_ms: i64,
    pub cpu_percent: Option<f64>,
    pub gpu_percent: Option<f64>,
    pub active_workers: i64,
    pub concurrent_shoots: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShootTelemetry {
    pub run: Option<ProcessingRun>,
    pub stages: Vec<ProcessingStageTiming>,
    pub samples: Vec<ProcessingResourceSample>,
    pub sample_interval_seconds: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportRecord {
    pub id: i64,
    pub shoot_id: i64,
    pub destination: String,
    pub options: String,
    pub status: String,
    pub files_total: i64,
    pub files_done: i64,
    pub bytes_done: i64,
    pub error: Option<String>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub id: i64,
    pub timestamp: String,
    pub event: String,
    pub shoot_id: Option<i64>,
    pub media_id: Option<i64>,
    pub person_id: Option<i64>,
    pub detail: Option<String>,
}

/// Filters for the media grid.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MediaQuery {
    pub shoot_id: Option<i64>,
    /// Leaves out one shoot's media — used to separate a pre-registered
    /// person's reference samples (parked in the hidden Reference Library
    /// shoot) from the matches actually found across real shoots.
    pub exclude_shoot_id: Option<i64>,
    pub person_id: Option<i64>,
    pub cluster_id: Option<i64>,
    pub album_id: Option<i64>,
    /// Only files the editor put in this manual group.
    pub group_id: Option<i64>,
    pub media_type: Option<String>,
    pub search: Option<String>,
    /// Only media with at least one face nobody has identified yet.
    pub only_unidentified: bool,
    /// Only files that are not in any manual group yet — the sorting backlog.
    pub ungrouped: bool,
    /// Only media holding exactly this many people. Values at or above the
    /// group-size cap mean "this many or more", matching how the albums bucket.
    pub group_size: Option<i64>,
    /// Keep one highest-quality photo from every duplicate group, plus unique
    /// photos. Videos are excluded when this filter is active.
    pub only_best_shots: bool,
    /// Show only photos that belong to a near-duplicate group.
    pub only_duplicates: bool,
    /// Human rating floor. Zero or `None` does not filter.
    pub min_rating: Option<i64>,
    /// none | pick | reject. `None` does not filter.
    pub pick_state: Option<String>,
    /// Only media carrying this tag value (`tag_name` narrows it to one tag;
    /// otherwise the value is matched under any tag).
    pub tag_value: Option<String>,
    pub tag_name: Option<String>,
    /// Several tag values a file must all carry — a smart collection's path.
    pub tag_filters: Vec<crate::repo::taxonomy::TagFilter>,
    /// capturedAt (default) | quality | rating | filename.
    pub sort: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

/// Filters for the review workspace.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FaceQuery {
    pub shoot_id: Option<i64>,
    pub person_id: Option<i64>,
    pub cluster_id: Option<i64>,
    pub assignment: Option<String>,
    pub min_confidence: Option<f64>,
    pub max_confidence: Option<f64>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}
