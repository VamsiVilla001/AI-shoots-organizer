# SKWAD Media Organiser: Consolidated Architecture (corrected)

**Status:** correction of `SKWAD-Consolidated-Architecture-Video-Intelligence.md` as supplied by the product owner. Written 7 Dec 2026. **Nothing here is implemented or approved beyond what Part A marks Decided.** Not committed.

**Labels:** Decided = owner or project plan. Recommended = advice, not signed off. Proposed = needs approval. Open = unresolved. Verified = read from code or a primary page on the date shown, with the source named. Existing R2.1 identifiers (A01 to A15) are kept. Video proposals use VI identifiers.

**What this document does not do:** it does not choose a model, it does not give any development or processing-time estimate, and it does not authorise buying hardware, training a model or changing production code.

## First office release architecture

Updated 11 December 2026. This section governs office rollout. Sections A and B retain the design history and future proposals. The [delivery plan](../SKWAD-Media-Organiser-Handoff-rev3.md#9-first-office-release) owns sequencing and acceptance.

| Boundary | First-release responsibility |
|---|---|
| Desktop and card reader | Run the five-step UI, local file actions and verified card ingest. Keep originals read-only. Resolve each destination to a device or a configured independent storage pair before card release. Record the manifest and resume journal. Register the verified office copy as a shoot idempotently so a lost server reply can be retried. |
| Windows service and PostgreSQL | Own project membership, confirmed names, groups, analysis state and the durable job queue. Preserve human edits during retries. Lock and validate the lease, replace derived rows and complete the job in one transaction. Stage frame-cache files separately and expose them only for committed results. |
| NAS and export | Keep the service read-only on footage and grant write access to a separate output root. Use the same destination policy for picking and exporting. Validate shortcuts on the consuming editor OS. Use copy export for mixed-platform delivery until shortcuts pass that test. |
| Recovery and migration | Back up PostgreSQL together with required library state and account configuration. Rebuild disposable caches as needed. Test restore on clean infrastructure. Reconcile existing desktop-local projects before switching off the old UI. |

### Worker memory pressure and layer offloading

**Required for AI worker enablement.** The current face runtime selects an execution provider when creating a session. CPU fallback at startup alone cannot recover an already running model under memory pressure. Each worker must advertise tested placement profiles for its model and backend. [Current session construction](../../crates/face-detection/src/runtime.rs)

1. Sample available accelerator memory (or the unified-memory budget), host memory and inference progress. Treat an allocation failure or sustained pressure with stalled inference as a trigger. Record queue time and decode or NAS waits separately to avoid offloading a healthy model during an I/O stall.
2. At a safe batch boundary, stop admitting work, release the affected session and reload a tested placement profile with fewer GPU-resident layers or graph partitions and more CPU-resident work. On unified-memory devices, confirm that the new placement actually relieves the measured pressure. Bound host memory, retries and batch size. Keep the last committed checkpoint and heartbeat the lease during recovery.
3. If a backend lacks explicit placement, mark that capability unavailable. Route the job to a capable worker or a tested whole-model CPU profile and report the actual mode. Only advertise layer offloading after demonstrating partial placement. Resume normal placement after sustained headroom to avoid repeated reloads.
4. To qualify a worker, force a pressure transition mid-job on representative footage. Record placement before and after, memory high-water marks, progress and recovery time. Check results against the normal profile within the model's agreed tolerance. Exercise lost leases and exhausted CPU memory. The job must finish once or return to the queue with a bounded, visible failure and preserve confirmed work.

### File transfer and verification

Keep the existing Rust ingest engine for the first office release. It hashes source bytes during copy, reads each destination back and records per-file outcomes. The full release check rereads both destinations. Only the batch controller may release a card after both copies verify and the destinations pass the independence check. A digest proves byte equality. Storage identity requires separate evidence. [Copy implementation](../../crates/ingest/src/copy.rs) · [Release gate](../../crates/ingest/src/batch.rs)

| GitHub candidate | Fit and decision |
|---|---|
| RustyFiles Windows fastcopy | Its Windows engine uses concurrent CopyFile2 calls, schedules small files across folders and journals progress. Verification defaults to off. Full byte comparison is available. Keep its scheduling approach as an experiment inside SKWAD's copy path. Leave move, replace, shell fallback and card-release decisions outside that experiment. [Pinned implementation](https://github.com/gelenmedya/rustyfiles/blob/a9620d58119a00e20c48e3b291771d28bb80fb4b/crates/rf-win/src/fastcopy.rs) |
| BLAKE3 Rust crate and b3sum | Keep the existing hashing dependency. For acceptance tests, generate a b3sum-format checkfile from the source fixture and run `b3sum --check` in each destination. This independently exercises file reading and manifest handling using the same digest algorithm. SKWAD retains its own JSON manifest and recovery journal. [Library](https://github.com/BLAKE3-team/BLAKE3) · [Checkfile support](https://github.com/BLAKE3-team/BLAKE3/tree/master/b3sum) |
| ASC Media Hash List | Its verification tool checks media against an MHL history and reports missing files. Consider MHL interchange when a production partner requires it. Keep the initial ingest manifest format. [ASC MHL](https://github.com/ascmitc/mhl) |
| Bao | Verifies streamed BLAKE3 slices against a known root using tree data. Revisit if large-file transfers need authenticated chunk-level resume. The current file-level retry and destination readback already cover the office workflow. [Rust implementation](https://github.com/oconnor663/bao) |
| rclone check | Optional external comparison for a NAS trial. Use content reads via `--download` when testing both sides. It can report differences without changing either side. Keep it outside the application's release decision. [Check command](https://github.com/rclone/rclone/blob/master/docs/content/commands/rclone_check.md) |

**Benchmark before adoption.** Upstream reports 1.0 s versus Explorer's 17.0 s for 10,000 small files on NVMe, and 0.70 s versus 1.32 s for 150 photos and clips. SKWAD's relevant measure is elapsed time from card insertion to two fully verified, independent copies. No office speedup has been measured. [Upstream workload and timings](https://github.com/gelenmedya/rustyfiles/blob/a9620d58119a00e20c48e3b291771d28bb80fb4b/README.md#how-fast)

Use a disposable representative card set with small sidecars, RAW photos and multi-GB clips. Compare the current sequential path with bounded file concurrency (1, 2 and 4) on the office reader, SMB share and second drive. Repeat runs with the same verification policy, record cache conditions, and time copy, readback and final release separately. Record files/s, MiB/s, retries and editor preview responsiveness. Test copy exports separately from ingest. Adopt a variant only after repeatable end-to-end gains with identical manifests, successful independent checks, safe cancellation and resume, and rejection of collisions, same-size corruption and disconnected destinations.

## What changed from the supplied version

| # | Change | Why |
|---|---|---|
| 1 | A06 resolved: desktop-only clients and the application's own accounts. No browser client, no IAM. | Contradicted the owner plan (handoff rev3, CLAUDE.md). |
| 2 | Unverified VideoJev variants (4B, 35B-A3B), quantisation and "start on the 3070 Ti" removed. | The model card names neither variant nor any small-GPU path. |
| 3 | Published requirement recorded: one GPU with 80 GB or more. | Model card, read 7 Dec 2026. |
| 4 | Non-commercial weights licence recorded as **blocking for production**. | CC BY-NC-SA 4.0. |
| 5 | Relationship between Retina, VideoJev, JEV Image and Jev established from their own pages (B2). | Was asserted, not checked. |
| 6 | PySceneDetect removed. The existing FFmpeg scene detection and interval sampling are reused. | Already built (`crates/video-analysis`). |
| 7 | All development and processing-time estimates withdrawn (old B8 table, B9, B13). | They rested on the 3070 Ti assumption and on placeholders. |
| 8 | Classification separated from video intelligence. No component depends on one model (B3). | Owner requirement. |
| 9 | Alternative models researched, with licences read separately for code and weights (B5). | Owner requirement. |
| 10 | Existing code audited for eleven capabilities (B4). | Owner requirement. |
| 11 | Seven feasibility gates with measurable criteria (B6). | Owner requirement. |

---

# Part A: Current architecture baseline (unchanged except A06 and A8)

## A1. Product (Decided)

- A media organiser for esports photo and video shoots. It sorts by player using face recognition on trusted local machines. It is not a MAM. No out-of-scope feature is authorised by this document.
- Originals are never moved or changed. Exports are copies or shortcuts today.
- Inference runs on the user's own machines and no media leaves them. This rule applies to everything in Part B.

## A2. Topology (Decided, handoff rev3)

- The server PC runs `skwad-server`, PostgreSQL and the library folder (accounts, thumbnails, face data, models, logs).
- The NAS holds footage and sorted output folders on the office network. The server reads and writes it.
- Desktop clients are configured once with the server's https address. **No browser client.**
- Optional enrolled GPU workers take analysis jobs.
- Sign-in uses the application's own accounts file (Argon2id) through `skwad-server` sessions. **SKWAD OS IAM is not planned and is on hold.**
- No fixed-port dependencies. Recorded exceptions: the dev server on 1420 and the signing backend on 8787. The team server's default of 8420 is not an approved fixed-port dependency.

## A3. Server placement

- **Recommended now:** native Windows service. It is the tested build, with DirectML and direct NAS access. Jev (jev-1.14.0) picked it at 0.98 on 7 Dec 2026, all controls passed, Laya not run (`.data/jev/server-host-three-way.answers.json`).
- **Recommended later:** a full Linux OS with Docker, if an NVIDIA GPU is bought and a Linux administrator exists (Jev 0.89). `server/` was built and smoke-tested once on Docker Desktop on 7 Dec 2026.
- **Not recommended:** Docker on Windows (extra layers, no DirectML, NAS needs mounting).
- **Recommended:** Mac Studios as desktop clients and, after a trial, CoreML analysis workers. Not as Docker server hosts, because a container on a Mac cannot use CoreML.

## A4. Data and processing

- **Decided:** PostgreSQL is required this release. SQLite is for importing old libraries only.
- **Proposed A08:** face recognition stays on the trusted server or workers.
- **Proposed A03, A05:** REST plus server-sent events, an authorised NAS source adapter, separate control, media and transfer planes.
- **Open:** pgvector only after a benchmark and an owner decision.

## A5. Several users (Proposed, section 16.5, not built)

- One server owns the database. Short parallel edits carry a revision number; a stale write returns HTTP 412.
- Heavy work uses a durable queue claimed with `FOR UPDATE SKIP LOCKED`. Workers are sized by hardware. Leases and idempotent result writes handle recovery.
- Exclusive leases only for player merge, shoot deletion and album regeneration.

## A6. R2.1 proposals awaiting approval, and A06

| ID | Proposal | Status |
|---|---|---|
| A06 | **Corrected.** Authentication is the application's own accounts (Argon2id file) through `skwad-server` sessions. Clients are desktop only. There is no browser BFF, no PKCE flow and no IAM. This replaces the R2.1 text, which still names IAM and a browser BFF. | **Decided** (owner plan, handoff rev3) |
| A11 | No new fixed-port listener | Proposed |
| A12 | Event above shoot; one player library per organisation | Proposed |
| A13 | Fair scheduling across libraries; failed-jobs screen | Proposed |
| A14 | Shortcut and verified-copy export modes | Proposed |
| A15 | Signed releases, update channel, central settings, model manifest | Proposed |

The R2.1 HTML (`SKWAD_Architecture_PostgreSQL_R2.1.html`) was not changed. Its A06 row is superseded by this table.

## A7. Implementation status

- **Built:** the single-machine scan-to-export desktop pipeline with local SQLite, version `2.0.0-alpha.3`.
- **`version-1.1` only:** the team server, PostgreSQL storage, accounts and sessions, worker enrolment, the Premiere panel and the security fixes (latest commit `688341b`).
- **Not in place:** CI, signing, an updater, central settings, the section 16 proposals.
- **Docker server:** built and smoke-tested once (database connected, schema applied, `/health`, `doctor`, https). Face analysis, workers, real clients, the NAS, backups and a real Linux host are untested.

## A8. Open issues and conflicts

- **A10:** a conflict spike before merging `version-1.1` with the current line. **Trial merge run 8 Dec 2026** (throwaway worktree, nothing kept): `V2.1` at `a999e05` with `version-1.1` at `688341b`, merge base `88d30ec`, 54 and 7 commits each side, 228 files changed. **8 files conflict, all frontend or ignore rules:** `.gitignore`, `apps/desktop/src/styles.css` (6 hunks), and in `apps/desktop/src/projectWorkspace/`: `workspace.css` (6), `processing.tsx` (4), `nestedCollections.tsx` (3), `taggedMedia.tsx` (2), `ProjectWorkspace.tsx` (1), `mediaBrowser.tsx` (1). No Rust, SQL or Cargo file conflicts in text. **Not checked:** that the merged result compiles, passes tests or runs; the spike did not build it.
- **D5, D6, D9, D10:** unresolved. D9 is the Drive API, D10 the face-model licence.
- **Section 16** needs a ranked order, a test per proposal, rows for create-shoot, catalogue publish/load and settings, and three findings it omits: the global in-memory pause flag, the per-shoot random `library_id`, and the unused sync tables.
- **Server defects (`version-1.1`):** `SKWAD_DATABASE_PASSWORD` is ignored when `SKWAD_DATABASE_URL` is set (`crates/server/src/lib.rs:90-93`); machine state defaults to an unwritable folder in a container; 23 local accounts are seeded on first start; a late worker result can be stored if the lease is reissued during the write (see B4, row 10; narrower than first written).
- **Untested:** container face analysis, workers, real clients, the NAS, backups, a real Linux host.

---

# Part B: Video Intelligence extension (Proposed, gated, nothing approved)

## B0. Scope and rules

- It extends player-centric organisation. It adds no MAM, cloud archive, browser client, IAM or replacement backend.
- Existing sorting and export behaviour is preserved. Smart collections, search, timestamped previews and adaptive learning are proposals. Rendered segment export (VI10) is separately gated because export today is whole-file copy or shortcut.
- Event-level grouping depends on A12. Until it is approved, scope everything to the existing shoot and library.
- `skwad-server` stays the only control plane and database owner. Workers never connect to PostgreSQL and never write originals.
- **No footage goes to a cloud service.** The Jev this project calls (TypeSafe, `api.typesafe.ai`) is a cloud evaluator used for reviews with facts and app screenshots. It is not a footage classifier.
- No new listener on a fixed port. Prefer the existing worker protocol, or a child-process adapter.
- Estimates are withdrawn (B7).

## B1. Objective

Optionally understand footage by content, not only by filename and folder: find useful moments, assign them to several categories, group related assets, and let editors find and export relevant files without duplicating or altering originals. SKWAD-specific preferences are learned from verified editor feedback, not by continuously retraining a large model.

Observable emotional cues are inferences from visible expression, not proof of feeling. Victory or defeat is confirmed from event metadata or dialogue where possible.

## B2. Who makes what: Retina, VideoJev, JEV Image and Jev (Verified, 7 Dec 2026)

| Name | Maker (as its own pages state) | What it is | Local or hosted |
|---|---|---|---|
| Jev | TypeSafe AI | "TypeSafe's flagship model and the first System One model" (docs.typesafe.ai) | API |
| System One | TypeSafe AI | Class of models for software decisions | not established |
| Video Jev, "Coeus" | Retina (`retina.dev/coeus`; Hugging Face page says "made by Retina") | A LoRA adapter and typed answer head on Qwen3-Omni-30B-A3B | Local weights |
| Hugging Face `sp1d5r/video-jev`, GitHub `sp1d5r/vjev`, `sp1d5r/ComfyUI-VideoJev` | account `sp1d5r`; the ComfyUI repo says "By Retina" | Weights, code, ComfyUI nodes | Local |
| Clef joint schema head | Cloudflare | The answer head Video Jev uses | not established |
| JEV Image (`jevimage.org`) | **unknown** | **unknown**: the page timed out twice | unknown |

- **Not established by any page read:** any link between Retina or Video Jev and TypeSafe or its Jev. Retina's page says "Jev is a format for decisions". TypeSafe's says Jev is its model. Neither names the other.
- **The only link in writing:** the `vjev` README says the model "answers Jev / SystemOne questions (choice, score, noul)". That describes the question format, not common ownership.
- **Consequence:** do not treat the Jev API this project already uses as a footage classifier, and do not treat VideoJev as a TypeSafe product.
- **Open:** what JEV Image is. Retry `jevimage.org` before any decision depends on it.

### VideoJev facts that matter here (Verified)

- Base: Qwen3-Omni-30B-A3B (30B total, 3B active). Takes video with audio and typed questions; returns probabilities. Question types `noul`, `choice`, `score` and `moment` (per-second).
- **Published requirement: one GPU with 80 GB or more (bf16)** plus ffmpeg. The 3070 Ti has 8 GB.
- **Not on the card:** the 4B and 35B-A3B variants, any quantised path, any small-GPU path. The only other artifact is a `videofeedback-only` adapter.
- **Licence: CC BY-NC-SA 4.0, non-commercial use only.** The vjev code and the Qwen3-Omni base are Apache-2.0. The ComfyUI repo is CC BY-NC-SA 4.0.
- **Blocking issue for production.** The non-commercial weights cannot be used in the business's work. Resolving it needs written terms from the authors (Gate 1). Until then VideoJev is research-only.

## B3. Architecture: model-independent components

Each component is a replaceable port. Replacing a model must not change the catalogue or the editor UI. No component names a model as a requirement.

| Component | Contract (in to out) | Provider | Existing code to reuse |
|---|---|---|---|
| Video segmentation | video file to segments `{start, end, shot id}` | **FFmpeg scene detection** (threshold 0.3, capped decode) and interval sampling; windows for long shots | `crates/video-analysis` (`scene_threshold`, `MAX_SCENE_SCAN_PIXELS`); `video_sample_frames` |
| Visual and temporal features | frames or windows to feature vectors | open (B5) | frame sampling in `video-analysis` |
| Audio and speech | audio to timestamped transcript and sound-event scores | open (B5) | none |
| Action recognition | window to label scores | open (B5) | none |
| Observable emotional cues | face crop to expression scores | open (B5) | face detection already crops faces |
| Semantic embeddings | frame or segment to vector (one space per model) | open (B5) | `vector.rs` blobs; no pgvector |
| Intelligent grouping | scores, vectors, filters to memberships | rules plus clustering | `crates/clustering` (face embeddings) |
| Editor feedback and learning | corrections to stored labels and references | retrieval first, training later | `asset_tags` for human labels |

Rules for every adapter:
- Results return `{label, score, evidence, interval, confidence status, model id and version}`. Scores are not probabilities unless calibration supports that.
- Multi-label with per-category thresholds and an unknown or needs-review state. Do not force a category.
- Model output and human decisions are stored separately. A confirmed human label is never overwritten by re-indexing.
- Do not compare embeddings from different model spaces. Variable-frame-rate video uses presentation timestamps.
- Keep person identity in the existing, authorised face pipeline.

**Segment example.** One file can hold several intervals (entry, gameplay, celebration, reaction, interview). Store them as asset id plus start and end time. The source file stays untouched. Whole-file copy or shortcut stays the export unless VI10 is approved.

## B4. Existing code audit (Verified 7 Dec 2026)

Checkouts: `version-1.1` at `688341b` (server and workers) and `V2.1` at `af5ebb9` (desktop).

| # | Capability | Verdict | Evidence | What it means |
|---|---|---|---|---|
| 1 | New video job types | **Partly** | `jobs.kind` is free text (`001_baseline.sql:282`), but `JobKind` is a closed list of 8 (`models.rs:100-109`). Lanes: IO = scan, thumbnail, proxy; everything else is Compute (`jobs.rs:241-242`). Worker dispatch matches the analyse kinds (`worker.rs:326,373`). | A new kind needs an enum value and a dispatch arm, then lands in the Compute lane. |
| 2 | Remote results of a new type | **Not supported** | The remote result endpoint stores a face-shaped `AnalysisOutput` (faces, sample times) through `apply_analysis` (`work.rs`, `result`; `analysis.rs:44`). API version is 1. | A remote worker cannot return segment labels without a new result type and an API version bump. |
| 3 | Worker capability discovery | **Partly** | `Capabilities { app_version, gpu: Option<String>, detector_hash, embedder_hash, ai_workers, on_battery }` stored in `machines.capabilities` (`machines.rs:13-20`, `005_machines.sql:19`). | No VRAM, backend list, codecs or model list beyond two hashes. |
| 4 | Hardware-aware scheduling | **Not supported** | A claim only checks that the worker's detector and embedder hashes match the library's (`work.rs:211-212`). `gpu` is informational. | Nothing routes a job by VRAM or backend. |
| 5 | Segment-level metadata | **Partly** | `video_sample_frames (media_id, timestamp)` and `video_detections (person_id, face_id, timestamp, end_timestamp, confidence)` (`001_baseline.sql:188-208`). | No table for start/end segments of non-person labels, with label, score and evidence. |
| 6 | Model versioning | **Partly** | `faces.model_key` (`004_model_identity.sql:10`), machine model hashes, `/api/models/{hash}`. | Face embedder only. No model or taxonomy registry. |
| 7 | Multi-label classification | **Partly, manual only** | `tags`, `tag_values`, `asset_tags` allow several values per asset on media, album, cluster and collection (`006_taxonomy.sql`). | No score, threshold, evidence, review state or model-versus-human provenance. |
| 8 | Semantic similarity grouping | **Face only** | Face clustering on embeddings; blob vectors, no pgvector (`vector.rs`); perceptual-hash duplicate groups (`media.rs:199`, V2.1). | No image or video semantic embeddings. |
| 9 | Incremental indexing | **Partly** | The scanner skips known files (`existing_content_keys`, `media.rs:397`, V2.1); an analysis can be marked skipped with a reason. | Re-indexing for a new category set or model version is not built. |
| 10 | Failed-job recovery | **Supported, with one defect** | Attempt limit (`jobs.rs:44,383-392`); leases, fencing token, heartbeat, reaper and `lease_losses` (`003_job_leases.sql`). **Defect (narrower than first written):** `result` checks the lease on entry (`held_by`, `work.rs:329`) and the final `jobs::complete` is fenced by the token, but the analysis is written between the two (`work.rs:333-337`). A later delivery is already refused (`tests/api.rs:619-626`). Only a lease reaped and reissued during the write lets the old holder's analysis land, and no test can show that without a hook (handoff rev3 line 186 lists it as Open). | Reuse the queue as is. Fix the late-result store before adding result types. |
| 11 | Concurrent editor corrections | **Not supported** | No revision check or 412 on edits. Revisions exist only for catalogue sync (`001_baseline.sql:51,70,123,350,373`). | Proposed in A5; needed before shared review of video labels. |

**Reuse decisions:** keep the existing queue, leases, fencing and `machines`. Keep FFmpeg segmentation and `video_sample_frames`. Keep `asset_tags` for human labels and add separate tables for model output rather than overloading it. Extend `Capabilities` (VRAM, backends, models) instead of adding a second discovery mechanism. A new embeddings table needs a decision on pgvector first.

## B5. Alternative models (researched 7 Dec 2026, not benchmarked)

**Read this first.** Every fact below is what a model's own page states, with the licence read separately for code and weights where the page allowed. **No page states Windows support, and none states DirectML or CoreML support.** ONNX support is stated only for the SigLIP 2 export below. VRAM is stated for only a few models. **Speed and accuracy on this PC are unmeasured. No model is recommended.** The list is a shortlist for Gates 1 to 4.

Target: RTX 3070 Ti (8 GB), i7-10700K, about 64 GB RAM, Windows. The runtime today is ONNX Runtime with DirectML. A PyTorch model needs either an ONNX export or a separate Python worker, which is a new dependency.

### Image and text embeddings

| Model | Code licence | Weights licence | Size | Stated VRAM | Notes |
|---|---|---|---|---|---|
| SigLIP 2 base 16/224 (Google) | not stated separately | Apache-2.0 (repo tag) | 0.4B | not stated | Zero-shot from text prompts, which gives custom categories without training. An ONNX export exists (`onnx-community/siglip2-base-patch16-224-ONNX`, Apache-2.0, made for Transformers.js). Training data WebLI, terms not stated. |
| SigLIP 2 so400m 14/384 | not stated separately | Apache-2.0 (repo tag) | 1B | not stated | Same. Larger. |
| OpenAI CLIP B/32 | not stated | **not stated** | not stated | not stated | The card says any deployed use, commercial or not, is out of scope. Not usable until the licence is confirmed. |
| OpenCLIP | permissive text, no name in the file | **not stated per checkpoint** (LAION-2B, DataComp-1B, OpenAI, others) | per model | not stated | Weights licence must be read per checkpoint. |

### Video classification

| Model | Code | Weights | Size | Input | Notes |
|---|---|---|---|---|---|
| X-CLIP base/32 (Microsoft) | not read (VideoX repo) | MIT (HF field) | 0.2B | 8 frames, 224 | Supports zero-shot or text-defined classes (card). Trained on Kinetics-400; 80.4% top-1 on K400, self-reported. |
| V-JEPA 2 ViT-L/16 (Meta) | MIT (three files Apache-2.0) | MIT (HF field) | 0.3B | 64 frames, 256 | Video encoder with no text branch. Needs a trained probe for labels. Self-reported probe results on SSv2 73.7%, Diving48 89.0%. |
| ViViT B 16x2 (Google) | not read | MIT (HF field) | not stated | not stated | Fixed Kinetics-400 labels; meant to be fine-tuned. |
| VideoMAE (K400 and base) | not read | **CC BY-NC 4.0** | 86.5M, 94.2M | 16 frames | **Excluded: non-commercial.** |
| TimeSformer K400 | not read | **CC BY-NC 4.0** | not stated | 8 frames | **Excluded: non-commercial.** |
| InternVideo2 | Apache-2.0 | **not stated** | not stated | not stated | Blocked until the weights licence is read. Claims 92.1% top-1 on K400 (self-reported). |

### Small video-capable language-vision models

| Model | Licence as shown | Size | Stated memory | Notes |
|---|---|---|---|---|
| SmolVLM2 2.2B | Apache-2.0 (also in the licence section) | 2B | **5.2 GB GPU RAM for video inference** (precision not stated) | Video-MME 52.1. Video input via decord. |
| SmolVLM2 500M video | Apache-2.0 | 0.5B | **1.8 GB** (precision not stated) | Video-MME 42.2. |
| Qwen3-VL 4B and 2B | Apache-2.0 (header only) | 4B, 2B | not stated | Long video claimed; quantisation only via community links. |
| Qwen2.5-VL 3B | **no licence shown in the fetch** | page says both 3B and 4B | not stated | Do not use until the licence is read. |
| InternVL3 2B | **header Apache-2.0, text MIT: they conflict** | 2B | sample needs several 80 GB GPUs for a multi-GPU split (not a requirement figure) | Resolve the conflict first. |
| MiniCPM-V 4 | Apache-2.0 for code and weights; optional registration | 4.1B | not stated | Video-MME 61.2 without subtitles. |

None of these pages states Windows support, ONNX or DirectML support, audio input, or custom-classification prompts. Structured JSON output is stated only for Qwen2.5-VL.

### Audio and speech

| Model | Code | Weights | Stated figures | Notes |
|---|---|---|---|---|
| faster-whisper | MIT | the Systran conversion shows MIT (HF tag) | **README benchmark on an RTX 3070 Ti 8 GB** (CUDA 12.4): large-v2 fp16 4,525 MB and 1m03s for 13 minutes of audio; int8 2,926 MB and 59 s | Needs CUDA 12 and cuDNN 9; Windows libraries come from a third-party pack. Outputs timestamped text. Large-v2 benchmark, not large-v3. |
| Whisper large-v3-turbo | n/a | MIT (HF tag) | 809M | Speed and VRAM not stated. |
| YAMNet | **not stated** | **not stated** | 3.7M weights, 521 classes | TensorFlow with Keras 2. Licence unverified. |
| AST (AudioSet) | n/a | BSD-3-Clause (HF tag) | 86.6M | No speed figures. |

### Facial expression cues

| Model | Code | Weights | Notes |
|---|---|---|---|
| FER+ (ONNX model zoo) | MIT (one licence for both) | MIT | 8 expression classes, 64x64 grey input, 34 MB. Dataset terms not stated. It recognises **facial expressions**, not emotions. |
| EmotiEffLib / HSEmotion | Apache-2.0, "no limitation for commercial usage" | not stated separately | PyTorch and ONNX. Training and evaluation datasets (VGGFace2, AffectNet, others) are named without terms: check before use. |

### What the research does and does not establish

- **Excluded on licence:** VideoMAE, TimeSformer and VideoJev (non-commercial).
- **Blocked on an unread licence:** CLIP, OpenCLIP checkpoints, InternVideo2 weights, Qwen2.5-VL, InternVL3 (conflict), YAMNet.
- **Candidates for Gates 2 to 4:** SigLIP 2 base (embeddings, zero-shot labels), X-CLIP base/32 (text-defined video classes), SmolVLM2 500M and 2.2B (stated memory fits 8 GB), Qwen3-VL 2B and 4B, MiniCPM-V 4, V-JEPA 2 ViT-L (needs training of a probe), faster-whisper (the one model with a measured figure on this GPU).
- **Unknown for all:** speed, accuracy on esports footage, true VRAM at the precision used, Windows, DirectML, CUDA and ONNX behaviour. Gates 2 and 4 measure these.
- **Training:** X-CLIP, SigLIP 2 and the language-vision models may need none for a first pass, because they take text-defined categories. V-JEPA 2, ViViT and any fixed-label model need training. This is only a hypothesis until Gate 5.
- **Emotion:** expression models report facial expressions. Do not label the output as emotion. Confirm the legal position on inferring emotion from faces before any production use.

## B6. Feasibility gates

A gate passes only on its written criteria. Thresholds marked "set first" must be written into this table and agreed with the editors **before** the test runs, so a test cannot set its own pass mark.

| Gate | Question | Evidence required | Pass criteria | Status |
|---|---|---|---|---|
| 1. Commercial licensing | May every model in the pipeline be used commercially? | For each model: code licence, weights licence, training-data terms, with URL and date; written confirmation where the page is silent or conflicts | Every model in the production path has a recorded licence that permits the business's use. Any non-commercial licence in the path is a fail. | **VideoJev: fail** (CC BY-NC-SA 4.0). Others pending (B5 lists the unread licences). |
| 2. Model and hardware | Does it run on the 3070 Ti under Windows? | One clip run per candidate; peak VRAM and RAM; backend (DirectML, CUDA, ONNX); precision; whether anything fell back to CPU | Runs without out-of-memory on three representative clips; VRAM and RAM recorded; any CPU fallback declared. | VideoJev: **fail** on the published 80 GB figure. Others not run. |
| 3. Worker protocol | Can the queue carry video jobs end to end? | A new job kind enqueued, claimed by a local and a remote worker, result stored by a new result type, capability record extended with VRAM and backends | Automated tests for: claim by capability, result stored once, **late result after lease expiry refused**, restart without duplicates. | Not started. B4 rows 1 to 4 and 10 are the gaps. |
| 4. Benchmark on 100 clips | How fast and how stable on real footage? | At least 100 representative esports clips, stratified by resolution, codec, duration, shot type, lighting, speech and event; a held-out subset not used for tuning | Wall-clock throughput, p50 and p95 per clip, peak VRAM and RAM, GPU use, NAS throughput and failure count are all recorded. Pass thresholds: **set first**. | Not started. |
| 5. Accuracy | Are the labels and groups good enough? | Per-category precision, recall and F1; retrieval precision@K; segment overlap; separate events for training and test; agreement between two editors on a label subset | Thresholds **set first** with the editors. Results reported per category, not averaged away. | Not started. |
| 6. Hardware and estimates | What does it take to run at the needed volume? | Gate 4 and 5 results only | Required workers = peak incoming source hours / (processing window hours x measured per-worker throughput), rounded up with headroom. No number is used that Gate 4 did not measure. | Blocked on Gates 4 and 5. |
| 7. Architectural approval | Does the owner approve building it? | Gate results, the decision register (B8), A10 and the server defects resolved | Written owner approval of the register. | Blocked. |

## B7. Withdrawn from the supplied version

- **Hardware tiers (old B8):** withdrawn. They rested on starting with the 3070 Ti and on VideoJev. The 3070 Ti, i7-10700K and 64 GB RAM remain the verified current machine.
- **Processing-time table (old B9):** withdrawn. The document itself called the ranges placeholders. Do not use them for purchasing or SLAs.
- **Development roadmap and milestone estimates (old B13, and the 3 to 8 week ranges):** withdrawn until Gate 6. They also excluded the team-server integration.
- **Data-size and effort guides for training (old B11):** withdrawn. Gate 5 sets the labelled-set size.
- **Technology stack (old B12):** the list of PyTorch, PySceneDetect, HDBSCAN, Label Studio, MLflow, Prometheus and others is not adopted. The stack is whatever Gates 2 and 3 select, and nothing is added "because it is listed".
- **PySceneDetect:** removed. FFmpeg scene detection and interval sampling already exist.

## B8. Decision register (Proposed; replaces the VI table)

| ID | Decision / work | Status | Dependency / acceptance |
|---|---|---|---|
| VI01 | Classifier choice | **Open. No primary classifier.** VideoJev is not approved (blocked at Gates 1 and 2). | Gates 1, 2, 4, 5 on the B5 shortlist. |
| VI02 | Optional inference worker for video | Proposed | Gate 3; A08. Disconnect and restart without lost or duplicated results. |
| VI03 | Segmentation and timestamps | Proposed | Reuse FFmpeg scene detection. Variable-frame-rate and long-shot tests; original checksum unchanged. |
| VI04 | Multi-label grouping and observable cues | Proposed | Per-category validation and an unknown state. Player albums unaffected. |
| VI05 | Embeddings and semantic search | Proposed | The pgvector decision; compare exact filtered retrieval with an index. |
| VI06 | Smart collections and timestamp preview | Proposed | Permission isolation; concurrent edits return 412 (needs A5). |
| VI07 | Editor feedback and reference-based learning | Proposed | Confirmed labels survive re-indexing; held-out event evaluation. |
| VI08 | Audio and context enrichment | Proposed | Transcript timestamps align; missing audio does not block base grouping. |
| VI09 | Training or fine-tuning | Proposed, later | Only if the measured baseline fails; model approval and rollback. |
| VI10 | Rendered segment export | Open, separate approval | Whole-file copy or shortcut stays default; no implicit transcoding. |
| VI11 | Hardware purchase | **Open. Not authorised.** | Blocked on Gate 6. |

### Recommended order (advice, not an approval)

Follow the office delivery plan first. After editors identify a recurring video task and agree on an acceptance measure, run feasibility gates 1 through 6 and seek the separate gate 7 decision before building the extension.

## B9. Catalogue and editor workflow (Proposed, subject to Gate 7)

New tables are added beside existing ones; `asset_tags` stays the human-label store.

| Entity | Purpose |
|---|---|
| segments | asset id, start, end, proxy reference |
| classifications | segment, category, raw score, calibrated score if any, evidence, model and taxonomy version |
| embeddings | segment or asset, modality, model version, vector (storage per the pgvector decision) |
| collections / memberships | smart and manual groups; provenance; confirmed or rejected state |
| feedback | correction, previous prediction, author, time |
| taxonomy / model_registry | versioned categories and model configuration |

Stable ids, transactional writes, permission checks and idempotent job keys (asset fingerprint, segment, task, model, taxonomy version). Multiple editors share results without duplicate inference. Search combines text, vector retrieval and structured filters, and checks library and asset permissions before returning any result or media URL. Re-indexing preserves human decisions.

## B10. Performance policy (Proposed)

Run cheap stages on everything and expensive ones only where needed: metadata and hashing on every new or changed file; shot detection on every video; keyframe classification per shot; dense temporal analysis on relevant or ambiguous clips; transcription on clips with audio. Bounded queues, backpressure, checkpoints and retry limits. A bounded local cache for staged originals. Cache results by model and preprocessing version. Do not load several large models on 8 GB at once. Fall back to CPU decoding under control. Store references, not copies of originals.

## B11. Adaptive learning (Proposed)

1. Pretrained models with category definitions (name, description, positive and negative examples, threshold, media type, taxonomy version).
2. Reference-based learning: store verified embeddings and labels and retrieve similar ones. No training.
3. An optional light multi-label classifier on frozen features, only if retrieval is not enough.
4. Fine-tuning only if the runtime supports it and the baseline measurably fails.

Corrections store the original prediction and version. Evaluate on events held out from training. Promote a version only if it meets thresholds agreed at Gate 5, and keep rollback. Do not train on unverified pseudo-labels. Watching more video never changes model weights by itself.

## B12. Integration tests and release gates

| Area | Required outcome |
|---|---|
| Create shoot | Concurrent creation validates library permissions; no duplicate ids; analysis off until enabled. |
| Catalogue publish/load | Atomic publication; a desktop reload sees one consistent revision; retry does not duplicate labels. |
| Settings | Authorised changes are versioned; a worker reads compatible settings; no fixed port; rollback works. |
| Migration | An old SQLite import keeps player and asset ids and manual labels; PostgreSQL upgrade and rollback tested on a copy. |
| NAS | Share unavailable, permission denied, source changed mid-job, reconnect; bounded retries; original untouched. |
| Queue | Lease expiry, worker death, duplicate result, cancellation, fair scheduling, **late result refused**; player work not starved. |
| Security | No worker database credentials; no arbitrary NAS paths; cross-library queries denied; application accounts only. |
| Backup | Restore PostgreSQL and library state; rebuild derived embeddings if needed; clients reconnect. |
| Runtime | The Windows DirectML baseline and any other backend tested separately; no Mac or Linux worker assumed compatible. |
| Model update | Manifest, checksum, licence, compatibility, rollback; earlier manual decisions kept. |

## B13. Acceptance

- Originals are never modified by classification or grouping.
- A timestamp-based virtual clip previews correctly. Rendered export is tested only if VI10 is approved.
- Editors see shared results under permissions, with corrections preserved.
- Jobs recover after a restart without duplicate catalogue entries.
- Model and taxonomy versions are traceable and can be rolled back.
- Per-category precision, recall and F1, retrieval precision@K and segment overlap are measured on separate events.
- Licences, data retention and authorised identity processing are confirmed before deployment.

## B14. Sources read for this document

Pages read on 7 Dec 2026 (one fetch each unless noted): `retina.dev`, `retina.dev/coeus`, `typesafe.ai`, `docs.typesafe.ai/introduction`, the Hugging Face cards for `sp1d5r/video-jev`, `google/siglip2-base-patch16-224`, `google/siglip2-so400m-patch14-384`, `onnx-community/siglip2-base-patch16-224-ONNX`, `openai/clip-vit-base-patch32`, `microsoft/xclip-base-patch32`, `MCG-NJU/videomae-base-finetuned-kinetics`, `MCG-NJU/videomae-base`, `facebook/timesformer-base-finetuned-k400`, `google/vivit-b-16x2-kinetics400`, `facebook/vjepa2-vitl-fpc64-256`, `Qwen/Qwen3-VL-4B-Instruct`, `Qwen/Qwen3-VL-2B-Instruct`, `Qwen/Qwen2.5-VL-3B-Instruct`, `HuggingFaceTB/SmolVLM2-2.2B-Instruct`, `HuggingFaceTB/SmolVLM2-500M-Video-Instruct`, `OpenGVLab/InternVL3-2B`, `openbmb/MiniCPM-V-4`, `openai/whisper-large-v3-turbo`, `Systran/faster-whisper-large-v3`, `MIT/ast-finetuned-audioset-10-10-0.4593`; and the GitHub pages for `sp1d5r/vjev`, `sp1d5r/ComfyUI-VideoJev`, `mlfoundations/open_clip`, `facebookresearch/vjepa2`, `OpenGVLab/InternVideo`, `SYSTRAN/faster-whisper`, the YAMNet folder of `tensorflow/models`, `onnx/models` (FER+) and `sb-ai-lab/EmotiEffLib`. **Failed to load:** `jevimage.org` (timed out twice), `api.typesafe.ai/v1/systemone` (405). Not read: the VideoX, VideoMAE and TimeSformer code repositories, TF Hub YAMNet, Coeus API, TypeSafe legal pages. Page statements are the sources' own claims, not measurements.

---

# Part C: Review record (Jev and Laya, 7 Dec 2026)

Both reviewers were given the same facts and the same questions in `.data/jev/consolidated-corrected-review.json`. Answers are in `.data/jev/consolidated-corrected-review.answers.json`. Neither review replaces the gates in B6, and neither is evidence about model speed, accuracy or licences.

## Reviewer reliability

| Reviewer | Controls | Standing |
|---|---|---|
| Jev (`jev-1.14.0`) | **4 of 4** | Trusted for this request. |
| Laya (`laya-rl-agent`) | **1 of 4**. Missed `c_updater` (yes 0.88, expected no), `c_mac_docker` (yes 0.54, expected no) and `c_measured` (yes 0.83, expected no). | **Not trusted for this request.** Its answers are recorded below as a second opinion only. |

## Answers

| Question | Jev | Laya | Flag |
|---|---|---|---|
| A06 resolved to desktop-only and the app's own accounts | yes 0.98 | yes 0.62 | |
| VideoJev 80 GB requirement recorded | yes 0.98 | yes 0.80 | |
| Non-commercial licence marked blocking | yes 0.98 | yes 0.72 | |
| Estimates withdrawn | yes 0.97 | yes 0.89 | |
| PySceneDetect removed, FFmpeg reused | yes 0.98 | yes 0.86 | |
| Every gate has evidence and pass criteria | yes 0.78 | yes 0.66 | |
| Components are model-independent | yes 0.68 | yes 0.88 | Jev UNSURE |
| Audit gives a verdict and a source for each item | yes 0.64 | yes 0.81 | Jev UNSURE |
| Document overclaims a Retina to TypeSafe link | no (yes 0.33) | yes 0.54 | Jev UNSURE; **disagreement** (Laya untrusted) |
| Weakest part | no model measured 0.82 | no model measured 0.46 | agree |
| What next | Gates 1 and 2 first, 0.80 | start building 0.36 | **disagreement** (Laya untrusted) |
| Readiness | 3.03 of 4, "ready with caveats" 0.46 | 1.92 of 4, "needs targeted fixes" 0.33 | Jev UNSURE; **disagreement** (Laya untrusted) |

## Disagreements and what the evidence says

1. **Retina to TypeSafe link.** Laya said the document overclaims (0.54); Jev said it does not (0.33, UNSURE). The document text is B2 lines on "Not established by any page read" and "The only link in writing". It claims no ownership link and says to treat VideoJev as not a TypeSafe product. The evidence supports Jev. Laya had missed three controls, so its answer is not weighed.
2. **Next action.** Laya preferred starting to build (0.36); Jev chose Gates 1 and 2 first (0.80). The document's own gates make building premature: Gate 1 fails for VideoJev and Gate 2 has not run for any other model. The evidence supports Jev.
3. **Readiness.** Jev 3.03 and Laya 1.92 differ by about one level. Jev's most likely level ("ready with caveats") has only 0.46 and was marked UNSURE, so read it as "between targeted fixes and ready with caveats". No tie-break was run.

## Jev's UNSURE answers, checked against the document

- **Model-independent components (0.68).** B3 names no required model, but the Provider column for five components says "open (B5)", so the components are contracts without a chosen implementation. That is intended, not a gap.
- **Audit cites code (0.64).** All 11 rows of B4 have a verdict, and each cites a file, a migration or a handoff line. Rows 8 and 9 cite V2.1 files, not `version-1.1`, which is stated. The review found one inconsistency: the change table said "ten capabilities" while B4 has eleven. **Fixed in this document.**
- **Readiness (3.03).** See disagreement 3.

## Supporting evidence

Every Jev "yes" above rests on text in this document that can be checked: A06 in A6, the VideoJev facts in B2, the withdrawn items in B7, the gates in B6 and the audit in B4. The sources are in B14.

## Unresolved issues (these remain open; the review did not close them)

1. **VideoJev is blocked** by its non-commercial licence (Gate 1) and its published 80 GB requirement (Gate 2). Written terms from the authors are the only route to production use.
2. **JEV Image is unknown.** `jevimage.org` timed out twice. Retry before any decision depends on it.
3. **No candidate model has been run** on the RTX 3070 Ti, so VRAM, speed, Windows backend support and accuracy are unknown. No page read states DirectML or CoreML support. The weakest-part answer from both reviewers agrees.
4. **Licences not read or in conflict** for several candidates (B5): CLIP, InternVideo2, Qwen2.5-VL, YAMNet, InternVL3 (header and text disagree), the EmotiEffLib datasets. Treat each as blocked until Gate 1 confirms it.
5. **Gate 4 and 5 pass marks are not numbers yet.** They must be written down with the editors before testing.
6. **Worker protocol** cannot carry non-face results, and a late result is stored before the lease check (B4 rows 2 and 10).
7. **No protection against concurrent editor corrections** (B4 row 11, A5).
8. **Baseline items still open** from A8: the A10 conflict spike, D5, D6, D9, D10, the section 16 findings and the server defects.
9. **`SKWAD_Architecture_PostgreSQL_R2.1.html`** still carries the old A06 wording (IAM, browser BFF). This document supersedes it, but the file was not changed.
10. **Nothing has been committed, purchased, trained or built.** Approval is needed at Gate 7.
