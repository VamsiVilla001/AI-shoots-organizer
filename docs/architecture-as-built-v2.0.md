# SKWAD Media Organiser: architecture as built (V2.0)

**Branch:** `V2.0` at commit `88d30ec` · **Version:** 2.0.0-alpha.3 · **Written:** 28 November 2026

This document describes what the code on the `V2.0` branch does today. It was
written from the source code, not from the plans. Where an older document in
this folder disagrees, trust the code; section 13 lists the documents that are
out of date.

## 1. Summary

SKWAD Media Organiser is a desktop application. One process holds a React user
interface and a Rust backend, joined by Tauri. It indexes a folder of photos
and videos in place, detects and recognises faces with AI models that run on
the same computer, and stores everything it learns in one SQLite database on
that computer.

A second, optional process called `skwad-backend` signs encrypted catalogue
files. By default it listens only on the same computer.

**There is no cloud module.** Nothing is uploaded, synced or hosted. Section 11
lists the cloud-related leftovers in the repository and why none of them is a
working feature.

## 2. The shape

```text
┌──────────────────── Desktop app: one process (Tauri 2) ────────────────────┐
│                                                                            │
│  React 18 + TypeScript user interface (webview)                            │
│    Project workspace (default)   |   Classic workspace                     │
│    TanStack Query: data from the backend     Zustand: screen state         │
│                                                                            │
│      │ invoke: 83 commands     ▲ events: skwad://…    ▲ skwadmedia://      │
│      ▼                         │                      │ thumbnails, media  │
│                                                                            │
│  Rust application layer (apps/desktop/src-tauri)                           │
│    commands · catalogue · export · protocol · settings · storage           │
│    AppState ── WorkerPool: 1 indexing worker + up to 10 AI workers         │
│                            + 1 monitor thread                              │
│                                                                            │
│  Library crates                                                            │
│    database · media-core · face-detection · face-recognition               │
│    clustering · video-analysis · export-engine · catalogue                 │
│                                                                            │
└──────┬─────────────────────────┬──────────────────────────┬────────────────┘
       │                         │                          │
       ▼                         ▼                          ▼
  App data folder          Source media folders      skwad-backend
  SQLite media.db,         local disk or NAS,        separate process,
  thumbnails, face         read-only                 127.0.0.1:8787,
  cache, models, logs                                signs .skwad packages
```

## 3. What is built and what is not

| Area | State on `V2.0` |
| --- | --- |
| Desktop app | Built. Windows is the platform the repository documents as validated; macOS code paths exist but were not checked for this document. |
| Local sign-in and profile | Built. |
| Processing pipeline for photos and sampled video frames | Built. |
| Classic workspace (shoot by shoot) | Built. |
| Project workspace (projects and nested collections) | Built as a first iteration. Projects are saved only in the webview's storage on one device. |
| Shortcut export | Built for Windows and macOS. |
| Encrypted `.skwad` catalogue exchange | Built as a prototype. Publishing needs `skwad-backend` running. The repository says an independent security review is required before production use. |
| Full-length video preview copies ("proxies") | Suspended. They are no longer generated. |
| Cloud storage, upload or sync | Not built. |
| Server edition, HTTP API, PostgreSQL index | Not on this branch. See section 12. |
| Premiere Pro panel | Not on this branch. See section 12. |
| Sign-in through SKWAD OS IAM | Not built. `CLAUDE.md` records it as the plan; no IAM or OIDC code exists. |
| Project sharing, roles, projects saved in the database | Not built. Planned in [project-workspace-v2-plan.md](project-workspace-v2-plan.md). |

## 4. Repository layout

```text
apps/desktop/src/              React user interface
apps/desktop/src-tauri/src/    Rust application layer: commands, workers, pipeline
crates/                        Eight library crates (section 7)
services/backend/              skwad-backend: signs and rewraps catalogue packages
packages/shared-types/         TypeScript copies of the Rust types sent to the UI
supabase/                      Unused prototype history (section 11)
models/                        ONNX model files, not committed
scripts/                       Model download and setup scripts
docs/                          Documentation
```

The TypeScript types in `packages/shared-types` are written by hand. When a
Rust type sent to the UI changes, its TypeScript copy must change with it.

## 5. User interface

**Stack:** React 18, TypeScript, Vite 6, TanStack Query 5, Zustand 5,
`@tauri-apps/api` 2.

**Start-up gate** ([App.tsx](../apps/desktop/src/App.tsx)): the app asks the
backend for the session status. With no valid session it shows the sign-in
screen. With one, it shows either the Project workspace (default) or the
Classic workspace. The choice is remembered in the webview under the key
`skwad.experience`.

| Part | Files | What it does |
| --- | --- | --- |
| Backend calls | `api.ts` | One typed function per backend command. |
| Live updates | `eventBridge.ts` | Listens for backend events and refreshes the affected queries, so screens do not poll. |
| Screen state | `store.ts` | The open shoot, the current screen, live progress, notices. |
| Media addresses | `media.ts` | Builds thumbnail and media addresses for the `skwadmedia` scheme. |
| Classic screens | `screens/` | Shoots, Sort into Groups, Players, AI Albums, Review, Shortcut Export, Shared Catalogues, Profile, Settings, plus sign-in. |
| Shared components | `components/` | Media grid, media viewer, face tagger, progress panel, sidebar. |
| Project workspace | `projectWorkspace/` | Collections, Media Processing and Settings shell. It reuses the Classic screens for face review, grouping, export and settings. |

**Project workspace storage.** A project is a name, a type and a tree of
collections. Each collection points at one backend group per imported folder.
This is saved in the webview's `localStorage` under
`skwad.project-workspace.v1.<account>`. It is not in SQLite, not in catalogue
packages and not shared between devices. The media memberships themselves are
in SQLite (`media_groups`), so they also appear in Classic.

**Preview page.** In development only, `workspace-preview.html` runs the
Project workspace against made-up data, for reviewing layout in a browser. It
is not part of the production build.

## 6. Rust application layer

Location: `apps/desktop/src-tauri/src/`.

| Module | Responsibility |
| --- | --- |
| `lib.rs` | Start-up: opens the database, loads settings, registers the media scheme and the commands, starts the workers. On window close it tells the workers to stop and waits for the jobs in hand. |
| `commands.rs` | Most of the commands the UI can call. |
| `catalogue.rs` | Sign-in, password change, profile, and the encrypted catalogue commands. |
| `state.rs` | Shared application state: database, paths, settings, thumbnail and proxy caches. |
| `worker.rs` | The worker pool and the monitor thread. |
| `pipeline.rs` | Per-file work: decode, detect faces, compute face vectors, save. |
| `stages.rs` | Per-shoot work: scan, recognise, cluster, build albums. |
| `export.rs` | Turns groups or AI albums into folders on disk. |
| `protocol.rs` | The `skwadmedia` scheme that serves media to the webview. |
| `events.rs` | Events pushed to the UI. |
| `settings.rs` | User settings, saved in the `settings` table. |
| `models.rs` | Finds the ONNX model files. |
| `paths.rs` | Layout of the app data folder. |
| `resource_monitor.rs` | Samples CPU on Windows and NVIDIA GPU use for the processing graph. |
| `storage.rs` | Estimates the space one shoot uses. |
| `bin/skwad-credentials.rs` | Command-line tool that adds or resets a user. |

### Commands (83)

| Group | Count | Examples |
| --- | ---: | --- |
| Application and settings | 4 | `app_info`, `get_settings`, `update_settings`, `model_status` |
| Sign-in, profile, catalogues | 14 | `sign_in_skwad`, `change_initial_password`, `publish_skwad`, `load_skwad` |
| Shoots and processing | 15 | `create_shoot`, `pause_processing`, `reanalyse_shoot`, `get_shoot_telemetry`, `get_shoot_storage` |
| Media | 6 | `list_media`, `media_faces`, `set_media_editorial` |
| Players | 7 | `list_people`, `merge_people`, `clear_person_recognition` |
| Unknown-face clusters | 5 | `name_cluster`, `merge_clusters`, `split_cluster` |
| AI albums | 2 | `list_albums`, `regenerate_albums` |
| Groups (the editor's own sorting) | 12 | `create_group`, `add_media_to_group`, `groups_from_ai_albums` |
| Face review | 7 | `confirm_faces`, `reject_faces`, `assign_faces`, `add_manual_face` |
| Video | 2 | `video_timelines`, `video_sample_frames` |
| Export | 4 | `preview_export`, `start_export`, `cancel_export`, `list_exports` |
| Logs and data clearing | 5 | `clear_all_embeddings`, `clear_thumbnail_cache`, `clear_log` |

### Events sent to the UI

`skwad://progress`, `skwad://shoot-changed`, `skwad://library-changed`,
`skwad://job-failed`, `skwad://export-progress`, `skwad://notice`.

### Media scheme

The webview has no general access to the file system. It asks for thumbnails
and media through the `skwadmedia` scheme, by database media ID, and the Rust
side resolves the ID to a file.

## 7. Library crates

| Crate | Responsibility |
| --- | --- |
| `database` | SQLite schema, migrations, queries and the job queue. |
| `media-core` | Folder scanning, metadata, decoding, thumbnails, FFmpeg, camera RAW, image quality. |
| `face-detection` | Face detection through ONNX Runtime, behind an interface so the model can be swapped. |
| `face-recognition` | Face alignment and face vectors (embeddings). |
| `clustering` | Matching faces to known players, and grouping unknown faces. |
| `video-analysis` | Choosing which video frames to analyse, decoding them, tracking appearances. Optional OpenCV tracking behind the `opencv-tracking` build feature, off by default. |
| `export-engine` | Plans and writes shortcut exports with safe folder and file names. |
| `catalogue` | Builds and opens encrypted `.skwad` packages. |

## 8. Processing pipeline

A **shoot** is one imported folder. Adding one creates jobs in a queue stored
in SQLite, so a quit or a crash loses nothing: jobs left running are put back
in the queue at the next start.

| Order | Stage | Priority | Scope |
| ---: | --- | ---: | --- |
| 1 | Scan the folder | 10 | Per shoot |
| 2 | Index: metadata and thumbnail | 50 | Per file |
| 3 | Analyse photo: detect faces, compute face vectors | 100 | Per file |
| 4 | Analyse video: the same, on sampled frames | 120 | Per file |
| 5 | Recognise known players | 300 | Per shoot |
| 6 | Cluster unknown faces | 400 | Per shoot |
| 7 | Build albums | 500 | Per shoot |

Lower priority numbers run first. Stages 5 to 7 wait until every file in their
own shoot has been analysed, then run one at a time in order. They do not wait
for other shoots.

**Workers.** The app starts one indexing worker, ten AI worker slots and one
monitor thread. Only as many AI slots as the setting allows do any work; the
rest stay idle and load no models. The default is two AI workers (one on a
single-core computer) and the setting accepts 1 to 10, limited by the number of
CPU cores. Each active AI worker holds its own pair of models and releases them
after 30 seconds without AI work.

**Several shoots at once.** The scheduler gives the next job to the shoot with
the fewest analyses running, then takes turns. Pause, resume and cancel apply
to one shoot. A paused shoot finishes the files in hand and starts no new ones.
Details: [shoot-scheduling.md](shoot-scheduling.md).

**Progress and telemetry.** The monitor thread sends progress about every
500 ms and samples CPU and GPU use every 2 seconds. Run, stage and resource
figures are saved in three telemetry tables (section 9). The "Space used"
figure per shoot is an estimate refreshed every 30 seconds.

**Video.** Videos are not analysed frame by frame. FFmpeg finds scene changes
and these are combined with regular samples. Defaults: one sample every
5 seconds, scene threshold 0.30, at most 60 frames per video. Frame decoding
overlaps with AI work: one frame ahead for videos up to a minute, and two to
four parallel segments for longer ones, with at most ten FFmpeg tasks across
the whole app. Details: [video-frame-prefetch.md](video-frame-prefetch.md).

**Video proxies are suspended.** The app no longer queues proxy jobs. Proxy
jobs left in an older database complete without doing anything.

**AI models.** Face detection uses SCRFD (`det_10g.onnx`) and face vectors use
ArcFace (`w600k_r50.onnx`), both through ONNX Runtime. The repository documents
DirectML on Windows and CoreML on macOS with a CPU fallback. Models are
downloaded by a script and are not in the repository.

**Recognition defaults in the code:** match threshold 0.55, runner-up margin
0.10, one player per frame on, automatic confirmation off (set to 1.0). A match
is therefore a suggestion until a person confirms it.

## 9. Data

Everything the app manages lives in its app data folder, on Windows
`%APPDATA%\com.skwad.mediaorganiser`:

```text
database/media.db        the single SQLite database
thumbnails/              generated previews
proxies/                 video proxies (no longer generated)
face_cache/              face crops
models/                  ONNX models
logs/                    application log
auth/credentials.json    local sign-in file (default location)
```

Source media stays where it is. The app never moves, renames, edits or deletes
it, and writes nothing into a shoot folder.

### Tables (23, schema at migration 10)

| Domain | Tables |
| --- | --- |
| Media | `shoots`, `media`, `video_sample_frames` |
| People | `people`, `faces`, `clusters`, `video_detections` |
| Albums and groups | `albums`, `album_media`, `media_groups`, `media_group_items` |
| Work and settings | `jobs`, `exports`, `settings`, `app_log` |
| Processing telemetry | `processing_runs`, `processing_stage_runs`, `processing_resource_samples` |
| Catalogue exchange | `library_mappings`, `catalogue_revisions`, `imported_catalogues` |
| Created but unused | `sync_outbox`, `sync_conflicts` |

AI albums are rebuilt from face assignments at any time. Groups are the
editor's own sorting and are kept through album rebuilds.

## 10. Sign-in, catalogue exchange and export

### Sign-in

Sign-in is local. The app reads a JSON file of users and checks an Argon2id
password hash. The default file is `auth/credentials.json` in the app data
folder; the `SKWAD_AUTH_FILE` environment variable points at another path,
which may be on a network share.

- Users are added or reset with the `skwad-credentials` tool. There is no
  sign-up screen.
- A new or reset user must choose a new password of at least 6 characters at
  first sign-in.
- After sign-in, the device identity and its private key are kept in the
  operating system's credential store.
- At each start the app checks that the stored identity still matches an
  enabled user who has no pending password change. Disabling a user in the
  JSON file therefore locks that user out.
- The editable profile (name, organisation and so on) is saved in the SQLite
  `settings` table, not in the credentials file.
- Sign-in does not contact `skwad-backend` or any other service.

Details: [local-auth.md](local-auth.md).

### Encrypted catalogues (`.skwad` files)

A catalogue is a file one editor exports and another opens. It carries
metadata only: relative file references, people, face boxes, groups, albums,
ratings and notes. It does not carry original media, thumbnails, face vectors,
absolute paths, credentials or settings.

- The payload is encrypted with a fresh key per revision, and that key is
  wrapped for devices, for the backend and for an optional passphrase.
- `skwad-backend` signs the package. The desktop calls it when publishing.
- An opened catalogue is decrypted in memory only.
- To open a media file from a catalogue, the user first approves a local folder
  as the root for that library. The app then resolves the relative reference
  under that root and checks it cannot escape it.

This is file exchange between people. It is not sync and not project sharing.
Cryptography details: [skwad-v2-security.md](skwad-v2-security.md).

### skwad-backend

A small web service in `services/backend`, built with axum.

| Route | Purpose |
| --- | --- |
| `GET /health` | Liveness check |
| `GET /v1/crypto/public-keys` | The backend's public signing and wrapping keys |
| `POST /v1/packages/sign` | Validate and sign a package |
| `POST /v1/packages/rewrap` | Add an authorised device to a package without re-encrypting it |

It binds `127.0.0.1:8787` unless `SKWAD_BACKEND_BIND` says otherwise. The
desktop finds it through `SKWAD_BACKEND_URL` and authenticates with
`SKWAD_BACKEND_AUTH_TOKEN`. Its private keys are given only to the backend
process. It stores no media and no library data.

### Export

Export writes **shortcuts, not copies**. For each group it creates a folder and
fills it with Windows `.lnk` files or macOS Finder aliases that point at the
originals. It also writes one text file, `_sorting-report.txt`, listing every
folder, file and source path.

- The folders can come from the editor's groups (the default) or directly from
  the AI albums.
- The app refuses a destination inside the shoot's own source folder.
- A file that already exists at the destination is skipped, renamed or
  overwritten, as the user chooses.
- Export is not supported on Linux.

## 11. Cloud: what exists and what does not

No code on this branch uploads, downloads or syncs library data. The Rust side
makes network calls in two places only, both to `skwad-backend` and both for
catalogue packages. The webview's content security policy allows it to connect
only to the app itself, so the user interface cannot call an outside service
or load an image from the internet.

These leftovers look cloud-related but are not working features:

| Leftover | Where | Status |
| --- | --- | --- |
| `cloud_revision` columns on `shoots`, `people` and `media` | Migration 8 | Created with a default of 0. No Rust or TypeScript code reads or writes them. |
| `sync_outbox` and `sync_conflicts` tables | Migration 8 | Created. Referenced only by one migration test. |
| `supabase/` folder | Repository root | Migrations and tests from the earlier Supabase prototype. No code in `apps`, `crates`, `services` or `packages` refers to Supabase. |
| "Cloud archive" and "SKWAD Drive" | Local target-architecture pages in `docs/architecture/` | Design only. |

## 12. Work on other branches

These exist in the repository but are not part of `V2.0`. They were not
reviewed for this document.

| Branch | Last commit | Adds |
| --- | --- | --- |
| `final-version-development` | 16 Sep 2026 | A Premiere Pro panel (`apps/premiere-panel`) |
| `final-local-server-deployment` | 18 Sep 2026 | Library index moved from SQLite to PostgreSQL |
| `version-1.1`, `release/beta-v1.0.0` | 19 Sep 2026 | `crates/server` (a headless server) and `crates/app-core`; tagged `beta-v1.0.0` |

## 13. Documents that are out of date for V2.0

| Document | Problem |
| --- | --- |
| [current-application.md](current-application.md) | A version 1.2.0 snapshot from 23 August. It describes copy export, a maximum of two workers and recognition defaults of 0.42 and 0.05, and says there is no shared catalogue. |
| [server-architecture.md](server-architecture.md), [deployment.md](deployment.md), [work-log-2026-08.md](work-log-2026-08.md) | Describe the server line of work, which is not on this branch. |
| [skwad-v2-security.md](skwad-v2-security.md) | The "Local development" and "Moving authentication" sections still describe Supabase, which was removed. The cryptography sections were not re-verified for this document. |
| [project-workspace-v2-plan.md](project-workspace-v2-plan.md) | A plan. It calls export "Copy & Organise", but export creates shortcuts. |
| `memory.md` | Sections 3, 4 and 21 are superseded. Section 22 says the minimum new password is 10 characters; the code enforces 6. |
| [architecture-plan.md](architecture-plan.md) | The original plan, kept for history. |

## 14. How this was checked

- Read directly from the code: the start-up wiring and command list, the worker
  pool, job priorities, default settings, the session and sign-in functions,
  the backend routes, the export engine's shortcut code, the database schema
  and migrations, and the UI entry points.
- Confirmed by searching the code: no use of `cloud_revision`, `sync_outbox` or
  `sync_conflicts` outside one test; no Supabase, IAM or OIDC references; two
  outgoing HTTP call sites, both to `skwad-backend`.
- Taken from repository documents and not re-verified in code: the catalogue
  cryptography, the scheduler's fairness rules, the video prefetch behaviour,
  and the model and hardware-acceleration details.
- Not done: the app was not run, and no tests were run for this document.
