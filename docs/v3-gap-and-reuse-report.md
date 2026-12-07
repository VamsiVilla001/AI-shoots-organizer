# SKWAD MAM V3: gap and reuse report

**Date:** 28 November 2026 · **Baseline:** `V2.0` at `88d30ec` · **Compared with:**
[SKWAD-MAM-V3-Architecture-Handoff-rev2.md](SKWAD-MAM-V3-Architecture-Handoff-rev2.md) ·
**Companion:** [architecture-as-built-v2.0.md](architecture-as-built-v2.0.md)

This is the first deliverable the handoff asks for (its sections 18 and 20): what is implemented,
what is only documented, what can be reused, and what is blocked on a decision. It comes from
reading code and git history. The branches were not built and no test of theirs was run. The only
code run for this report is the new `skwad-ingest` crate (section 7).

## 1. The short version

1. **Ingest, the first V3 release, exists nowhere.** No branch has a card copy, a manifest, a source
   marker or an importer. It is new code, and its first slice is in this change.
2. **The central half is not new work.** `version-1.1` (the same commit as `release/beta-v1.0.0`,
   tagged `beta-v1.0.0`) is 51 commits ahead of V2.0. It already has PostgreSQL storage, a headless
   server, per-user sessions, server-sent events, machines that enrol as workers, leased jobs with
   fencing tokens, projects with members, and a SQLite to PostgreSQL migration tool.
3. **All four branches named in the handoff exist, and all four descend from `88d30ec`.** V2.0 is an
   ancestor of every one of them. "Build V3 on V2.0" and "build V3 on `version-1.1`" are the same
   history; the choice is how much of that branch to adopt.
4. **Recommendation, for the owner to confirm:** base the central work (R2) on `version-1.1`, on two
   conditions: the first three security findings in section 10 are fixed before the server is
   reachable by anyone but its own machine, and the merge with the design-system work is settled
   (section 4). The audit in section 10 built it and ran its tests, and 267 passed. Writing a
   PostgreSQL replacement of the `database` crate from V2.0 would repeat work that is already done
   once.
5. **What `version-1.1` does not have is the heart of the handoff:** permanent asset identity
   (assets, versions, locations), `rev` concurrency, idempotency keys, an event outbox, OIDC login,
   audit logs, source markers and any ingest.
6. **Several handoff decisions are blocked on facts only the owner or IT can supply** (section 5).
   They are listed, not guessed.

## 2. Section by section

Status words: **Built** works on that branch as far as the code shows. **Partial** some of it is
there. **Absent** nothing found. "V1.1" below means `origin/version-1.1`.

| Handoff section | V2.0 | V1.1 | Gap to V3 |
| --- | --- | --- | --- |
| 3 Central API, modular monolith | Absent. Only `services/backend`, which signs `.skwad` packages. | **Partial.** `skwad-server`: sessions, `/api/events` (SSE), `/api/work/*`, `/api/models*`, `/api/fs/*`, `/api/catalogues/*`, `/media/{kind}/{id}`, `/health`, and `/api/invoke/{command}` (one route that dispatches commands by name). | The handoff wants a resource API (`/v1/projects`, `/v1/assets`, ...), versioned, with generated TypeScript types. V1.1 exposes commands, not resources. |
| 4.1 Parent and child NAS | Absent | Absent | All of it. |
| 4.2 Identity: assets, versions, locations, renditions | A `media` row is a file in a shoot: `UNIQUE (shoot_id, path)`. Its `content_key` is `blake3(path, size, mtime)` ([scanner.rs](../crates/media-core/src/scanner.rs), `content_key`), so it identifies a path, not content. Migration 8 adds `stable_id` and `normalized_relative_path` for catalogue exchange. | Same `media` table. Stable ids become `gen_random_uuid()` defaults. | The handoff says never use a path as identity. Needs `assets`, `asset_versions`, `asset_locations`, `asset_renditions`, `storage_sources`, `source_mounts`, and a migration of `media` into them. |
| 4.3 Source marker, source classes, XMP/IPTC | Absent. EXIF is read; no XMP or IPTC code was found, and the scanner skips sidecar files. | Absent | Marker: done in `skwad-ingest` (client side). Server-side rejection of a second registration, source classes and XMP mapping: open. |
| 4.4 `StorageProvider` | Absent. Media is read with `std::fs` and `walkdir`. | Absent. A server-side folder browser (`fsbrowse.rs`) only. | The trait, a LocalFs implementation, capability flags. `skwad-ingest` uses `std::fs` directly for now. |
| 4.5 Indexing and NAS failure | A scan lists files and stores rows ([scanner.rs](../crates/media-core/src/scanner.rs)). No scan generation, missing-file rule or availability state was found in the schema. | Same schema | All of it. This is the "NAS outage causes no false deletions" exit test of R2. |
| 5 Venue ingest | Absent | Absent | R1. First slice done (section 7). |
| 6 Roles, permissions, identity provider | Local JSON accounts with Argon2id; device keys for catalogues. No roles. | **Partial.** Per-user sessions over the same Argon2id accounts, kept in memory and mirrored to `auth/sessions.json`. `projects` and `project_members` tables. Machine tokens for workers. | OIDC, default-deny on every request, role mapping, NAS ACL mapping, `audit_logs`. See the identity-provider note in section 5. |
| 7.1 Concurrency: `rev`, `If-Match`, idempotency, leases, presence | Absent | **Partial.** Job leases with an owner, a fencing token, an expiry and heartbeats ([jobs.rs](../crates/database/src/repo/jobs.rs) on that branch). No `rev` or `If-Match`. No idempotency keys. | Revision columns, `idempotency_keys`, `operation_locks`, physical-operation leases. |
| 7.2 Events | Tauri events inside one process | **Partial.** Server-sent events (`sse.rs`). No event outbox: the word "outbox" on that branch is the folder catalogue downloads are served from, and the `sync_outbox` table is the unused one from V2.0. | The handoff specifies an outbox relay and WebSocket, with a refetch on reconnect. SSE can stay if the owner accepts it. |
| 8 Personal and shared workspaces | Projects live in the webview's `localStorage` on one device. Ratings are one set per library. | **Partial.** `projects`, `project_members`, `project_collections`, `project_collection_sources`, tags, tag values. | Per-user ratings with a team aggregate, comments, private collection promotion, approvals (later). |
| 9 Jobs and workers | SQLite queue ([jobs.rs](../crates/database/src/repo/jobs.rs)): claim by `UPDATE`, no lease, no fencing, no dedup key. Jobs left `running` are re-queued at start. | **Built, mostly.** PostgreSQL claims end in `FOR UPDATE SKIP LOCKED`. A claim is a lease with a fencing token. A laptop enrols as a machine (`machines`: app version, GPU, model hashes, AI workers, on-battery) and claims work over `/api/work/*`; results are applied by the same code the server uses. Models are distributed by content hash. | Dedup key per version, model and configuration; retry states and backoff with jitter; scheduling by VRAM, OS and codec; per-source bandwidth budgets (none found in the files read). There is no worker-only binary: the branch's binaries are the desktop, the server, the migrator, the credentials tool and the backend. The design matches the handoff's transition plan (desktops as the first workers). |
| 10 Analyzers | SCRFD and ArcFace faces, clustering, quality scores. No duplicate detection, no `model_registry`, no stored provenance. | Model identity migration (`004_model_identity.sql`) | `model_registry`, `analysis_results` with provenance, duplicates (V3.1). Model licence review is open (section 5). |
| 11 Previews and gateway | The `skwadmedia` scheme serves thumbnails and media from the local disk. Proxies are suspended. | `/media/{kind}/{id}` serves media by id and honours HTTP range requests. | Rendition profiles keyed by version, signed short-lived links, per-user rate limits, cache quotas. |
| 12 Organise and transfer engine | Shortcut export only (`export-engine`) | Same | Later, gated by the handoff. |
| 13 Cloud archive | Absent | Absent | Later, gated. |
| 14 PostgreSQL domains | None | 32 tables: the 23 of V2.0 plus `projects`, `project_members`, `project_collections`, `project_collection_sources`, `roster_entries`, `machines`, `tags`, `tag_values`, `asset_tags`. | Missing from the V3.0 list: `organisations`, `users`, `assets`, `asset_versions`, `asset_locations`, `file_fingerprints`, `storage_sources`, `source_mounts`, `scan_runs`, `ingest_batches`, `ingest_files`, `ingest_destinations`, `analysis_results`, `model_registry`, `audit_logs`. |
| 15 Stack | Tauri 2, React 18, Vite 6, Rust | PostgreSQL through the blocking `postgres` and `r2d2_postgres` crates, axum 0.8 | The handoff says to evaluate SQLx. Version bumps are to be kept separate from storage work. |
| 16 Reliability and sizing | Nothing | Nothing | The nine sizing numbers, backups, monitoring. Owner input. |
| 17 Migration from V2 | Not started | `skwad-db-migrate` copies a SQLite library into PostgreSQL (462 lines) and `verify_migration` checks it. It copies one library. | The handoff needs stable per-device id mapping, canonical sources, a resumable and idempotent import across several client indexes, and no automatic merging of people. Not verified whether the tool does any of that. |
| 18 P0 gate | Not done | Not done | Reproducible build and tests of the branches, the written reuse plan (this report, part 1), the baseline numbers, and NAS ACL and encryption tests on both NAS models. |

## 3. How big the `database` replacement is

The handoff asks for it to be sized in P0.

**V2.0 `crates/database`:** 6,719 lines in 30 files; 257 direct calls that run SQL (`prepare`,
`execute`, `query_row`; the largest are `jobs.rs` with 31, `groups.rs` 28, `faces.rs` 26,
`media.rs` 24, `albums.rs` 23); 10 migrations. SQLite-specific constructs: `INTEGER PRIMARY KEY` 16, `last_insert_rowid` 15,
`INSERT OR IGNORE` 11, `RETURNING` 5, `PRAGMA` 5, `datetime('now')` 4, `ON CONFLICT` 2.

**Raw SQL outside the crate** (lines mentioning `conn()`, `rusqlite::` or `params!`):
`apps/desktop/src-tauri` 162 lines in 10 files (`commands.rs` 56, `stages.rs` 38, `worker.rs` 19,
`pipeline.rs` 18, `export.rs` 12, `catalogue.rs` 11, the rest under 5), `crates/catalogue` 10,
`services/backend` 1. So the replacement is not confined to the `database` crate. In production
only the desktop depends on `skwad-database` (the `catalogue` crate uses it in its tests, and uses
`rusqlite` directly to build packages); the six other library crates do not touch it.

**Already done once on `final-local-server-deployment` and `version-1.1`:** the crate moved to the
`postgres` driver (956-line `jobs.rs`, a new `Db` trait so about 200 repository functions did not
have to become generic, a 523-line baseline schema). Its commit message lists the dialect choices:
case-insensitive names through a non-deterministic ICU collation, booleans kept as 0/1, timestamps
kept as RFC 3339 text, every job claim ending `FOR UPDATE SKIP LOCKED`, and one behaviour change:
files now sort linguistically, not by raw bytes. On `version-1.1` the app also became a client of
the server (`app-core`, 13.5k lines of Rust, and `skwad-server`, 4.1k).

## 4. The historical branches

All figures are against `88d30ec`.

| Branch | Ahead by | Changed | What it adds | Reuse view |
| --- | ---: | --- | --- | --- |
| `final-version-development` | 7 commits | 64 files, +4.3k / −0.4k | Premiere Pro panel (`apps/premiere-panel`, UXP, loopback bridge); project-first workspace features, media context menu, person enrolment, theme toggle | The panel is the starting point for the NLE work in section 11 of the handoff (later). The UI features overlap V2.0's workspace. |
| `final-local-server-deployment` | 9 commits | 141 files, +16.7k / −3.8k | The 7 above, plus the PostgreSQL move, roster import, shared library locations, an admin screen | An intermediate point on the same line as `version-1.1`. |
| `version-1.1`, `release/beta-v1.0.0` | 51 commits | 221 files, +38.3k / −8.5k | The above, plus `app-core`, `skwad-server`, machine enrolment and leased work, a taxonomy, `services/backend` changes including an installer, CI for Windows and macOS installers | The candidate base for R2. |

**Merge friction to expect.** `version-1.1` changes about 53 files under `apps/desktop/src` and
`final-local-server-deployment` about 39. The SKWAD design-system work done on 28 November is
uncommitted on `V2.0` and touches 18 files in the same folder plus a new stylesheet. Commit it, or
decide which side wins, before choosing a base.

**Settled by the audit (section 10):** it builds, its tests pass against a PostgreSQL, and
`/api/invoke` has a two-tier check (administrator or any signed-in user) that is too coarse for the
handoff. Still unverified: the macOS paths and the desktop crate's build.

**Trial merge (read-only):** `version-1.1` merges into `V2.0` with no conflicts. Into `V2.1` it
conflicts in 7 files, all of them frontend files the design-system commit also changed:
`ProjectWorkspace.tsx`, `mediaBrowser.tsx`, `nestedCollections.tsx`, `processing.tsx`,
`taggedMedia.tsx`, `workspace.css` and `styles.css`.

## 5. Where the handoff needs a decision or a correction

| Item | Finding | Needs |
| --- | --- | --- |
| Identity provider | The handoff lists it as open. This repository's `CLAUDE.md` already records a decision: sign in through SKWAD OS's IAM as its own service, with its own OIDC registration and agent key. No OIDC code exists on any branch. | Owner to confirm that SKWAD OS IAM is the provider the handoff means, and whether it maps to NAS groups (the handoff's section 6). |
| Event transport | The handoff specifies an outbox relay and WebSocket. V1.1 has SSE. | Owner or lead to accept SSE or require WebSocket. |
| Database access | The handoff says to evaluate SQLx. V1.1 uses the blocking `postgres` crate with a pool. | A short evaluation, not a rewrite by default. |
| Hash for ingest | The handoff allows BLAKE3 or xxHash. | Chosen: BLAKE3, because `media-core`, `catalogue` and the desktop already depend on it. Say if xxHash is wanted for speed. |
| Create-only landing zones | The handoff says to verify the NAS can express them. `skwad-ingest` never overwrites, but a create-only ACL is what closes the small gap between its final check and the rename. | Test on both NAS models. |
| Two copies on one disk | `skwad-ingest` refuses destinations that are the same folder or nested. It cannot tell two folders on one physical disk apart. | Operating rule at the venue, or a volume check per platform. |
| Model licence | The handoff says InsightFace's terms need a licence contact for commercial use. Not addressed on any branch. | Owner decision before V3 ships. |
| Open decisions in handoff section 20 | Sizing numbers, who runs PostgreSQL, NAS models, office and venue lines, shooters per event, editors at the venue, remote originals, GPU worker OS, offline edit scope, proxy retention, biometric retention and legal review, archive timing, availability targets. | Owner and IT. Nothing here was invented to fill them. |

## 6. Proposed ADRs

The handoff asks for these before the pull requests. None is written yet. Each is a decision plus
what it waits for.

| # | Decision | Waits for |
| --- | --- | --- |
| 1 | Authority boundaries: what the central API owns, what a desktop owns | The base-branch decision |
| 2 | Identity model and the migration of `media` into assets, versions and locations | ADR 1 |
| 3 | Concurrency: `rev`, `If-Match`, idempotency keys, leases | ADR 2 |
| 4 | Queue semantics: adopt V1.1's leases and fencing, add dedup keys and retry states | The P0 audit of V1.1 |
| 5 | Storage safety: the `StorageProvider` trait, controlled writes, never overwrite | None. `skwad-ingest` already follows it. |
| 6 | Permissions and NAS ACL mapping | Identity provider, both NAS models |
| 7 | Parent and child NAS and ingest | NAS models, venue line measurements (`iperf3`) |
| 8 | Source identity: the marker file, original and working source classes | Owner to confirm the two classes |
| 9 | Deployment and migration: base branch, who runs PostgreSQL, cut-over | Owner and IT |

## 7. What this change adds: `skwad-ingest` (R1, first slices)

A new crate, [crates/ingest](../crates/ingest): a library and the `skwad-ingest` command-line
program. No graphical interface, no catalogue hand-over, no network, no database, no Tauri. It
works with no server and no internet, as section 20 of the handoff requires.

| Handoff rule | Where it lives |
| --- | --- |
| Hash while copying, flush, read back, verify (5.1 steps 2 and 3) | `copy::copy_verified` |
| A file in progress never has a final name; a final file is never overwritten | `copy` (`.skwad-part`, `Conflict`) |
| A source that changed during the copy is rejected | `copy::ensure_unchanged` |
| Two verified copies before a card is released; states move forward only | `batch::Batch` (`run`, `release_card`, `advance`) |
| Manifest next to the files, one batch folder per card | `manifest::Manifest`; `_ingest/<event>/<shooter>/<batch>` |
| An interrupted copy resumes; a half-copied file is replaced | The journal (`.skwad-ingest-journal.jsonl`) and `Batch::open` |
| The importer re-hashes against the manifest and flags a file not in it | `manifest::check_directory`, `importer::promote` |
| Re-ingesting a card creates no duplicates | The per-event, per-shooter ledger in `importer` |
| `.skwad-source-id` | `marker` |
| Something a shooter can run at the venue, and the office can run on arrival | `cli`, the `skwad-ingest` program |

**The program.** `skwad-ingest copy | status | check | promote | marker`; run `skwad-ingest help`.
`copy` prints `SAFE TO FORMAT THE CARD` in exactly one place, after the library has released the
card, and `DO NOT FORMAT THE CARD` with the reason on any failure. Exit codes: 0 done, 1 a problem
with the data, 2 a usage error. It checks that the card, the child NAS and the laptop folder are
separate before it writes anything anywhere, including the marker. `--resume <batch id>` is
accepted only for a batch that exists and is unfinished, so a typo cannot start a new one. No
command deletes, moves or edits anything on the card or an existing library file.

**Results.** 68 tests (51 unit, 14 for the command line, 3 end to end). They cover each row above
and the ingest test matrix cases that code can reach: card pulled mid-copy, power loss on the
child, the same card twice, a file changed while read, a corrupted write, a file on the NAS not in
a manifest, and damage in transit. To check the tests are not decorative, each key rule was broken
on purpose and a test failed every time: overwrite protection, the source-changed check, the
read-back, the importer's verification, each of the four release guards separately, and eight
rules of the command line (the safe-to-format words, the exit codes, the folder check before the
marker, resume only for a real batch, the default verification, and read-only commands).
`cargo clippy -p skwad-ingest --all-targets -- -D warnings` is clean.

**Run on real data.** 1 GB (four 256 MB files of random data) through the built program on one
SSD, every folder on the same disk: `copy` with full verification 7.4 s, `check` 1.0 s, `promote`
4.1 s, a second `promote` 0.7 s with nothing copied again. The copy was byte-identical. The data
sat in the operating-system cache, so these are not venue figures: a card reader, a NAS and a
link need their own measurements.

**Choices the handoff did not make, and which are mine to be confirmed:**
the journal lives in the copy 2 folder; a promoted file lands at
`<parent>/<event>/<shooter>/<batch id>/<name>`, because camera counters repeat across cards;
duplicates are detected by content hash within one event and one shooter only, because the handoff
says identical bytes do not always mean the same editorial asset; a card with no files is not
released; operating-system folders on a card (`System Volume Information` and similar) are skipped,
and so are links. The command line releases a card after reading both copies again (`--verify
full`) by default, and checks only presence and size with `--verify quick`: formatting the card is
the one step that cannot be undone, and the read-back at copy time can be served from the cache.
Full costs one more read of each copy. Say if quick should be the default.

**Known limits.**
- The read-back after a write goes through the operating system's cache. It proves the write path,
  not the platter. The second copy and the office re-hash cover the disk.
- The importer reads each landing file three times (check, copy, read-back). It is correct and
  slower than it needs to be; a later change can reuse the check's hash.
- A journal that lost lines can block a release. That is the safe direction, but there is no repair
  command yet.
- The program asks nothing and has no picker: the event and the shooter are typed as options, so
  a mistyped event or shooter lands the batch in the wrong folder. The handoff's cached event list
  and naming templates (5.1 step 6) are not built.
- Not covered: NAS permissions and encryption, a transfer over link A or B, a graphical interface,
  and handing a batch to the catalogue.

## 8. Next steps

1. **PR 0.** This report.
2. **PR 1.** `skwad-ingest`, the library.
3. **PR 2.** The `skwad-ingest` command-line program. Done in this change.
4. **PR 3.** The hand-over: a verified batch indexed as a shoot in the V2 catalogue, as the
   handoff's R1 asks. Needs a short design first.
5. **PR 4.** Transfer: a manifest-driven resume around `rclone` or SFTP. Needs the venue line
   measurements.
6. **P0 audit of `version-1.1`** (done, section 10): build it in a separate worktree with a PostgreSQL, run its tests,
   review its sign-in, machine tokens and `/api/invoke`, then decide the base for R2.

## 9. How this was checked

- **Read from git:** branch existence, merge bases and commit counts for all four branches;
  `git diff --stat` against `88d30ec`; the file lists, Cargo manifests, route tables, migration
  list, job-lease documentation and media-route headers on `version-1.1`; the PostgreSQL commit
  message.
- **Read from V2.0 code:** `schema.sql`, `scanner.rs`, `jobs.rs`, the `database` crate's size and
  SQL call counts, and where raw SQL appears outside it.
- **Searched on `version-1.1` and found nothing:** `If-Match`, `expected_rev`, idempotency,
  OIDC, `asset_versions`, `asset_locations`, `.skwad-source-id`, WebSocket.
- **Run:** the `skwad-ingest` tests and clippy, and the deliberate-break checks. `cargo test
  --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` are recorded in the
  hand-over message of this change.
- **Audit of `version-1.1` (section 10):** built and tested in a separate worktree against a
  throwaway PostgreSQL 18 on a free port with its own data folder; the server was started and one
  finding was reproduced against it. The machine's own PostgreSQL services were not used.
- **Not done:** the desktop crate and macOS on `version-1.1`, a deeper security review (this was a
  focused read of sign-in, sessions, machine tokens, the command route and file access, not a
  penetration test), and any NAS or network measurement.

## 10. Audit of `version-1.1` (P0)

Commit `fb76045` (`beta-v1.0.0`), in a separate git worktree. PostgreSQL 18.4 as a throwaway
instance on a free port, with its own data folder and password authentication; the machine's own
PostgreSQL services were not touched.

### Does it build and pass?

| Crate | Result |
| --- | --- |
| `skwad-database` | 118 passed, 0 failed |
| `skwad-app-core` | 122 passed, 0 failed |
| `skwad-server` | 22 unit and 5 end-to-end passed, 0 failed |

Total 267 passed, 1 ignored. All three crates built from a clean checkout. One test failed on the
first run (`connection_failures_are_classified_by_cause`) because the throwaway server trusted every
local connection and the test needs one that demands a password. It passed once the server did, so
that was the setup and not the code. The desktop crate was not built or tested.

**A hazard in its test setup:** the database tests default to
`postgres://postgres:postgres@localhost:5432/skwad_test`: the superuser, a fixed port, and a
shared server. Run with defaults on a machine like this one, they would write schemas into a real
server. Always set `SKWAD_TEST_DATABASE_URL`. The repository's no-fixed-ports rule applies here.

### Security findings

Ordered by what I would fix first. Reading the code found all five; the first was also reproduced.

| # | Finding | Evidence | Fix |
| --- | --- | --- | --- |
| 1 | **Shared seed password, account takeover.** With no credential file, the server writes 23 named staff accounts (1 administrator, 22 members) that all share one password hard-coded in the source, and so in git history. The server forces a password change, which does not help: whoever knows the shared password can set the first password and own the account. | Reproduced on a running server. With the shared password: sign-in answered "password change required"; setting a new password returned an administrator session; an admin-only command ran with it; and the real owner could no longer sign in. A member account behaved the same way. Source: `SEED_PASSWORD`, `SEED_USERS` and `seed_local_auth` in `app-core/src/api/catalogue.rs`. | Remove the seeding. Create accounts through the provisioning tool with a per-person temporary password, or move to the identity provider. Rotate the password that is in history. Do not keep real staff names in source. |
| 2 | **No limit on sign-in attempts.** `sign_in_skwad` is a public command and no throttle or lockout was found. | A search for rate limit, lockout, throttle and attempts found nothing. | Throttle per account and per address. |
| 3 | **`create_shoot` accepts any folder.** It checks only that the path is a directory, so `SKWAD_SERVER_MEDIA_ROOTS` confines the folder picker and the catalogue download, not the command. Any signed-in user can index any folder the server can read through `/api/invoke`, then fetch its media files. | `create_shoot` in `app-core/src/api/commands.rs`; `resolve_within_roots` is used only in the picker and `catalogues.rs`. With no roots set the picker lists every drive. The startup warning says the picker is "disabled"; the code lists drives. | Enforce the roots inside the command, and refuse to start a network-reachable server with none. |
| 4 | **Authorization is two tiers.** Ten commands need the administrator role (audited); everything else is open to any signed-in user, including deleting indexes and merging people. Nothing is scoped to a project or an asset. | `ADMIN_COMMANDS` and `invoke` in `server/src/lib.rs`. | The per-project roles of handoff section 6. This is the main gap to the handoff, not a bug. |
| 5 | **A late result is stored.** `work::result` checks the lease, then stores the analysis, then completes the job under the lease token. If the lease lapsed and another worker took the job in between, the late analysis is already in the database; the log says it arrived late, and the job is left alone. The handoff requires that a stale worker cannot publish. | `result` in `server/src/work.rs`. The job-state writes themselves (`complete`, `fail`, heartbeat) are correctly gated on the token in one statement. | Apply the analysis in the same transaction as the token-checked completion. |

Smaller: session tokens are kept in clear text in `auth/sessions.json`; the event stream and media
accept the token in the query string (it can reach browser history, and the request logger records
the address at debug level); the default bind port (8420) is fixed, though it can be overridden.

### What is good

- **Machine tokens:** stored only as a BLAKE3 hash, shown once at enrolment, revocable, and checked
  by their own middleware, separate from a person's session.
- **Leases:** every worker write is gated on a fencing token in a single `UPDATE`; claims use
  `FOR UPDATE SKIP LOCKED`; an expired lease is reaped rather than all running jobs being
  requeued at start.
- **Defaults:** the server binds to the loopback address unless told otherwise, and has TLS
  support. Sessions have a configurable lifetime. Session tokens carry 256 bits of randomness.
- **Cross-origin:** an explicit list of origins, not a wildcard.
- **Tests:** a real PostgreSQL per test through a private schema each, with stale ones swept.

### Verdict

Adopt it as the base for R2, with findings 1 to 3 fixed before the server is reachable beyond its
own machine, and 4 and 5 designed into R2 (they are the handoff's permissions and concurrency
sections). Merge cost is small against `V2.0` and limited to seven frontend files against `V2.1`.
What it still lacks is the handoff's identity model, `rev` concurrency, idempotency, an outbox,
OIDC and audit logs: those are R2 work either way.
