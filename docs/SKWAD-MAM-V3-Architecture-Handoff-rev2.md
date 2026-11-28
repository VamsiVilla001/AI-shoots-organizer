# SKWAD Media Organiser V3 — Centralised MAM Architecture (Revision 2)

**Status:** Proposed architecture / engineering handoff, revision 2, 28 November 2026
**Baseline:** V2.0, commit `88d30ec`, version `2.0.0-alpha.3`
**Decision (owner, mandatory):** One centralised media catalogue with shared identity, projects and collaboration, distributed processing, and a parent/child NAS storage model that supports venue ingest.
**Audience:** Claude Code, software engineers, broadcast technology, IT and project stakeholders.

## 0. What changed from revision 1

| Topic | Revision 1 | Revision 2 |
|---|---|---|
| Storage | One central NAS plus a future S3 archive | **Parent NAS** at the office and portable **child NAS** units for venues. Originals flow child to parent only. |
| Ingest | A role in the permission table | A designed workflow (section 5): two verified copies, manifest per batch, hash check at the office. It is the **first release**. |
| Delivery | Nine phases, P0 to P8 | Three releases: V3.0, V3.1, later. Everything after V3.1 is gated. |
| Permissions | Scoped to asset and collection, with NAS ACLs for direct access | Originals are protected at **project-folder** level. Finer rules cover metadata, proxies and search. Ingest areas are create-only. |
| Day-one machinery | Redis, event replay, more than 50 tables | PostgreSQL only. Clients refetch on reconnect. A short first schema. The rest is a target. |
| Transition | Not described | Desktop installs become the first registered workers. Ingest manifests decouple ingest from the catalogue. |
| Naming | `asset_versions` and `asset_revisions` | `asset_versions` for content. Metadata concurrency is a `rev` column on each row. |
| Gaps added | — | Version-on-change policy, source canonical identity, GPU worker OS, XMP/IPTC handling, sizing baseline. |

## 1. Objective and sources

Evolve the SKWAD Media Organiser into one authoritative company media library. Photographers, editors, designers, reviewers, managers and administrators must work on the same projects concurrently without duplicate indexing, lost changes or uncontrolled NAS operations. Support ingest at venues, NAS originals and future cloud archival. Retain the desktop experience and the Rust media capabilities wherever practical.

Source documents supplied by the owner:
- `architecture-as-built-v2.0.md`: baseline implementation, not runtime-tested.
- `SKWAD-Media-Organiser-Architecture.pdf`: the NAS and local-folder architecture proposal.
- `SKWAD-MAM-V3-Architecture-Handoff.md` (revision 1) and its senior architecture review.

This is a proposal, not a claim that V3 features exist. Package versions, model licences, historical branches and performance must be verified before implementation. Reference applications are study targets, not audited dependencies.

## 2. Existing architecture and decisions

| Area | V2 as documented | V3 decision |
|---|---|---|
| Desktop | Tauri 2, React 18, TypeScript, Vite 6 | Retain. Upgrade independently of storage and database work. |
| UI state | Zustand, TanStack Query | Retain. |
| Core | Rust crates | Extract reusable services. See the `database` crate caveat below. |
| Database | Local SQLite | Central PostgreSQL + pgvector. SQLite is a client cache only. |
| Storage | Direct filesystem, read-only originals | `StorageProvider` abstraction, central source registry, parent/child NAS, controlled writes. |
| Projects | Webview localStorage | Central project and collection tables. |
| Collaboration | Encrypted `.skwad` catalogue exchange | Core requirement, from V3.1. |
| Processing | Local persistent queue, up to 10 AI slots | Central durable queue and registered workers. Desktops are the first workers. |
| AI | SCRFD, ArcFace, ONNX Runtime | Versioned analyzers, central results, licensing gate. |
| Video | Sampled frames, proxies suspended | First-class rendition pipeline with on-demand policies, from V3.1. |
| Auth | Local JSON, Argon2id | Central identity provider via OIDC, plus RBAC. **Not built today.** |
| Cloud | Not implemented | Storage adapters and archive lifecycle, later and gated. |

Existing crates: `database`, `media-core`, `face-detection`, `face-recognition`, `clustering`, `video-analysis`, `export-engine`, `catalogue`. Keep tested media logic and preserve manually confirmed faces, groups, ratings and notes.

**The `database` crate is SQLite-specific, including the job queue.** Moving to PostgreSQL is a replacement, not an extraction. Size it in P0 before anyone commits to dates.

Historical branches to inspect before writing replacements (existence reported by the baseline document, not independently audited):
- `final-version-development`: Premiere Pro panel.
- `final-local-server-deployment`: PostgreSQL library index. May already hold part of this work.
- `version-1.1`, `release/beta-v1.0.0`: headless server and `app-core`.

Do not assume the old sync tables, Supabase leftovers or the catalogue signing service are functional central sync. `skwad-backend` only signs and re-wraps catalogue packages. Audit its security and decide whether to retire it or keep it for offline exchange.

## 3. Target architecture

```mermaid
flowchart TD
  subgraph OFFICE["Office (parent site)"]
    C[Desktop and web clients] --> API[Central API: Rust / Axum]
    IAM[Identity provider: OIDC] --> API
    API --> PG[(PostgreSQL + pgvector)]
    API --> Q[Job queue in PostgreSQL]
    Q --> W[Workers: GPU and CPU]
    W --> PNAS[Parent NAS: permanent originals]
    API --> GW[Media gateway]
    GW --> PNAS
    TN[Transfer node + landing zone] -->|verify, promote| PNAS
    TN --> API
    C -. authorised direct editing .-> PNAS
  end
  subgraph VENUE["Venue (child site)"]
    L[Ingest laptops] --> CNAS[Child NAS: portable]
    L --> SSD[Second copy: laptop SSD or drive]
  end
  CNAS -- "A: VPN + SFTP, dedicated line" --> TN
  CNAS -. "B: dock sync on the office LAN" .-> TN
```

The office is the single control plane: authoritative metadata, identity, permissions, orchestration and collaboration. Centralisation does not mean original footage passes through the API server. The NAS units, transfer node and media gateway form the data plane. Remote access goes through a VPN or the gateway. SMB is never exposed to the internet.

Start with a **modular monolith** and a few separate worker processes. No Kubernetes, Kafka or microservices until measurement asks for them. Logical modules: asset management, storage management, ingest, AI processing, collaboration, job orchestration, search, IAM and governance, approval and archive. Redis, event replay and Temporal are later additions.

## 4. Storage and permanent asset identity

### 4.1 Parent and child NAS

| Role | Where | Purpose |
|---|---|---|
| **Parent** | Office | The permanent library. Originals are edited only here. Access is controlled by project-folder ACLs. |
| **Child** | Portable, at a venue | Landing zone and cache for new footage. Never a library. Registered as its own source with a parent link. Several children can run at once. |

Rules:
1. **One direction for originals.** Originals flow child to parent as additions only. Existing files are never synced back down or edited on a child.
2. **The parent sends down only small things:** the event and project list, naming templates, the shooter list, and optional proxies if editors work at the venue.
3. **One asset, several locations.** A file location moves through `child_only`, `replicated`, `verified_at_parent`. After verification, the child's copy is reclaimable.
4. **The child is cleared by policy.** Reclaim space from verified files only, oldest first. Never remove unverified files. If footage is embargoed, wipe the child fully before it goes out again.
5. **The sync engine is the same on every path.** VPN, dock sync and any internet fallback use the same manifests and hash checks.
6. **No disk swapping.** Moving disks from a child into the parent is not a supported path. It skips verification, may not be readable (RAID and Linux filesystems), and bypasses landing-zone permissions. Allowed only as a read-only recovery step if a child fails, imported through the manifest and hash check.

### 4.2 Identity model

Separate the logical asset from its physical file, content version and rendition. Never use a path as permanent identity.

- `assets`: immutable UUID, organisation, lifecycle and editorial metadata.
- `asset_versions`: immutable content versions with checksum, size and technical metadata.
- `asset_locations`: version, source ID, relative path or object key, provider object ID where available, availability and last verification.
- `asset_renditions`: thumbnails, previews, proxies, waveforms. Keyed by version and profile.
- `asset_relationships`: derivatives, related clips and source relationships.
- `storage_sources`: kind, role (`parent`, `child`, `local`, later `cloud`), parent link, health, capabilities, scan policy, throughput limits, access policy.
- `source_mounts`: machine-specific path mapping. Credentials stay in secure secret storage.

A version can have a child location, a parent location and a later archive location. Replicas hold the same content. A proxy is a distinct rendition, never an interchangeable original. Identical bytes do not always mean the same editorial asset or rights. Deduplicate bytes and analysis only inside an authorised scope, and merge logical assets only by explicit policy.

Metadata concurrency is a `rev` column on each mutable row. There is no separate `asset_revisions` table.

### 4.3 Sources: identity, classes and change

- **Canonical source identity.** Put a `.skwad-source-id` marker file at the root of every source and register by that ID. A NAS reached by several names, IPs or drive letters, or a portable NAS with a different address at each venue, resolves to one source. The server rejects a second registration of the same marker, which also prevents overlapping scans.
- **Two source classes** *(proposal to confirm)*. **Original** sources are ingest-protected: a changed file is flagged for review and never silently replaced. **Working** sources hold edited files: a changed file becomes a new version linked to the previous one.
- **Metadata standards.** Read EXIF, XMP and IPTC at ingest. Write edits to sidecar `.xmp` files and never into originals. Confirm which photo tools the team uses before fixing the field mapping.

### 4.4 StorageProvider contract

```rust
trait StorageProvider {
    // Illustrative. Concrete signatures, errors, streaming and cancellation to be designed.
    async fn capabilities(&self) -> Capabilities;
    async fn list(&self, path: &RelativePath, cursor: Option<Cursor>) -> Page<Entry>;
    async fn stat(&self, path: &RelativePath) -> Entry;
    async fn read_range(&self, path: &RelativePath, range: ByteRange) -> ByteStream;
    async fn health(&self) -> Health;
    async fn changes(&self, cursor: Cursor) -> ChangePage;
    // Controlled write interface only: stage, verify, commit, move, mkdir.
}
```

Start with OS-mounted paths (Windows UNC, mapped drives, macOS and Linux mounts). Distinguish local disk from network transport even when both use LocalFs. Later benchmark direct SMB (pure-Rust clients exist) and use OpenDAL for supported cloud backends. OpenDAL does not list SMB. Capability flags must distinguish atomic rename, conditional writes, range reads, listing pagination, change feeds and versioning. Preserve original filename spelling and Unicode form. Reject path traversal and symlink escapes. Native FFmpeg and RAW decoding may need a seekable adapter or controlled staging.

### 4.5 Indexing and NAS failure handling

- Watchers are hints. Poll and reconcile periodically, especially on SMB. Size, modified time and provider version are hints, not proof of equal content.
- Track scan generation and completion. Mark a location **missing** only after a complete, successful scan of its accessible scope. Never after a partial listing, permission failure or network outage.
- Fingerprint in tiers: stat, then a quick hash of sampled bytes, then a full BLAKE3 or SHA-256 hash. Use perceptual hashes and embedding distance only for near-duplicate suggestions, never for destructive decisions.
- Detect files still being written with completion markers or stability checks. Re-stat before and after reading. Handle moves conservatively and keep identity when verified.
- Cap global and per-source concurrency and bytes per second, interactive reads first. Cache thumbnails and previews.
- Track source health, location availability, integrity, transfer and archive state as **separate axes**, not one overloaded status.

## 5. Venue ingest

Ingest works with no server and no internet. A card is released only when two verified copies exist.

### 5.1 Flow

1. **Read.** The ingest tool reads the card read-only and never writes to it.
2. **Copy 1.** Copy each file to the child NAS under a temporary name. Hash while copying (BLAKE3 or xxHash), flush and re-read to verify.
3. **Copy 2.** A second verified copy goes to the laptop SSD or a second drive. When the link is healthy, a verified copy at the office can count as the second copy instead.
4. **Release.** The card is marked safe to format only after both copies match the hash.
5. **Manifest.** The batch writes a manifest next to its files. Several laptops write separate batch folders, so nothing conflicts.
6. **Tag.** The shooter picks the event from a cached list of events, projects and naming templates, so this works offline.
7. **Replicate.** A background job uploads to the office over link A, or the child NAS is docked at the office over link B.
8. **Import.** The importer re-hashes against the manifest, promotes files to the parent NAS, and creates assets idempotently. Key: batch ID plus file hash.

States: `copying → copy_1_verified → copy_2_verified → card_released → queued → at_office → verified_at_parent → catalogued`.

Carry the child NAS and the laptop SSD copy **separately**, so one lost bag does not take both copies. Do not wipe the laptop SSD until the office has verified every file.

### 5.2 Manifest (illustrative)

```json
{
  "batch_id": "<UUIDv7>",
  "child_source_id": "<source id from the marker file>",
  "event": "<event slug>",
  "shooter": "<user id>",
  "card": { "serial": "<card serial>", "camera": "<camera serial>" },
  "files": [
    { "name": "<original name>", "size": 0, "blake3": "<hash>", "captured_at": "<timestamp>" }
  ],
  "tool": "<ingest tool and version>",
  "completed_at": "<timestamp>"
}
```

### 5.3 Safety rules

| Rule | Reason |
|---|---|
| Two verified copies before a card is released | RAID on the child protects against one disk failing, not against losing the unit. |
| Create-only landing zones: `_ingest/<event>/<shooter>/<batch>` | Shooters can add files but cannot overwrite or delete. Verify the NAS model can express create-only permissions. |
| Child cleared only after the office verifies | Every manifest entry must match its hash. Any file on the NAS that is not in a manifest is flagged. |
| Encrypt the child NAS volume | It travels, and match footage is often embargoed. Decide where the key is kept. Verify support per model. |
| Per-shooter accounts on the child, or attribution by manifest | A shared account makes the manifest the only record of who shot what. |
| Lost or stolen child | Revoke its source, flag unreplicated batches, rely on encryption and the second copy. |

### 5.4 Getting footage to the office

| Path | How | Needs |
|---|---|---|
| **A: VPN + SFTP** | WireGuard, or Tailscale if the office has no public IP or the venue is behind CGNAT. Upload with several parallel streams (ingest tool or `rclone`) to the transfer node. The office re-hashes against the manifest. No SMB over the WAN. | A dedicated venue line, not shared with the broadcast stream. Upload speed measured on site. |
| **B: Dock sync** | Carry the child NAS to the office LAN, or connect it to the transfer node with a direct cable. A verified sync runs at wired speed into the landing zone. | Nothing from the venue network. The designed fallback. |

Hours to move one day's footage at a sustained rate (arithmetic, ignoring protocol overhead and retries):

| Day's footage | 800 Mbps | 400 Mbps | 100 Mbps |
|---|---|---|---|
| 250 GB | 0.7 h | 1.4 h | 5.6 h |
| 500 GB | 1.4 h | 2.8 h | 11.1 h |
| 1 TB | 2.8 h | 5.6 h | 22.2 h |

Dock sync on gigabit Ethernet is roughly 110 MB/s, about 2.5 hours per TB. Faster ports help until the disks become the limit. Measure the real figure.

**Decide from measurements, not the plan name.** A "1 Gbps" plan may be asymmetric and rarely delivers its headline speed. At the first site visit run `iperf3` between the venue and the office. If a night's footage fits overnight at the measured rate, link A is viable. If not, link B is the main path and link A carries only thumbnails and small proxies.

Some NAS vendors include built-in replication or SFTP. It may suit the landing zone, but it has not been checked against the models in use. If either NAS runs ZFS, snapshot replication is purpose-built for this. An S3-compatible endpoint is an option if chunked uploads and checksums matter more than simplicity. Not benchmarked here.

## 6. Stakeholder model and access control

| Role | Typical responsibilities |
|---|---|
| Super admin | Organisation configuration and governance |
| Project manager | Members, assignments, approvals, project policies |
| Photographer | Ingest, organisation, photo tagging |
| Video editor | Browse, shortlist, authorised original access, export |
| Creative designer | Collections, tags, ratings, downloads |
| Content reviewer | Review, comments, shortlist and approval if granted |
| Client | Restricted project review and feedback |
| IT administrator | NAS, transfer node, workers, backups, health |
| AI worker | Least-privilege service identity |

Roles are examples, not job titles. Membership can differ per project. Default deny, checked on every API, search, media, event and export request.

| Layer | What protects it |
|---|---|
| Original files | **Project-folder** NAS ACLs, with groups mapped from the identity provider. NAS ACLs work per folder or share, and a virtual collection does not map to a folder. |
| Metadata, search, events | API scopes: organisation, project, collection, asset, action. Re-checked on every request and on event delivery. |
| Proxies and previews | Gateway, authorised users only. External clients get expiring, scoped links to proxies. Raw NAS credentials are never distributed. |
| Ingest areas | Create-only for photographers. |
| Face vectors, audit data | Hidden from ordinary clients, stored separately, with their own retention rules. |

- **Identity provider.** No identity provider or OIDC code exists in V2.0. If the company already runs Google Workspace or Microsoft 365, use it as the OIDC provider before building one. NAS accounts also need mapping to those identities through AD, LDAP or IT-managed groups. Verify what the company has.
- **Biometric data.** Face-derived data needs a retention and access policy before production. Have counsel confirm requirements under India's data-protection law and any partner or player jurisdictions. This document gives no legal view.
- TLS, short-lived tokens, secrets in secure storage, and an audit log for downloads, copies, moves, permission changes and restores.

## 7. Simultaneous stakeholder workflows

Example: one project with 5,000 assets. A photographer ingests 500 photos, an editor builds a video shortlist, a designer selects portraits, a reviewer rates assets, a manager approves a collection, and workers analyse new media, all against one library.

| Concurrent action | Required behaviour |
|---|---|
| Viewing the same asset | Concurrent reads allowed |
| Downloads | Allowed with authorisation and bandwidth controls |
| Different tags | Independent set operations merge |
| Same metadata field | Revision check, then conflict resolution |
| Collection membership | Idempotent add and remove, explicit remove semantics |
| Ratings | One per user and asset. Team aggregate computed separately |
| Comments | Append independently. Edits use revisions |
| Move or rename at one location | Exclusive controlled operation |
| AI vs human edits | AI suggestions stored separately from confirmed metadata |
| Same analysis requested twice | One job and one result per version, model and configuration |
| Archive during active edit | Block or defer when a known editing lease exists |

### 7.1 Concurrency controls

- **Metadata revisions.** Every mutable row has a `rev` column. A write carries `If-Match` or the expected revision, and succeeds only if it matches. Otherwise return 409 or 412 with the current state. Auto-merge only non-overlapping fields when the server can establish the base version. Never silently last-write-wins editorial decisions. Short transactions, no project-wide locks.
- **Idempotency.** Retried mutations carry an idempotency key.
- **Physical operations.** Take a durable lease with owner, expiry, renewal and fencing token. Enforce one active operation per conflicting resource, including destination paths. Revalidate before commit. A stale worker must not publish after losing its lease. Where the filesystem cannot fence, route mutations through one controlled agent per source and reconcile uncertain operations before reassignment. External NAS access can bypass app locks, so NAS permissions and editing coordination matter. Prefer new versions to in-place change.
- **Presence.** Advisory only. Hold it in the API process first. Add Redis later if needed. Losing presence must never corrupt committed data.

### 7.2 Real-time events

```mermaid
sequenceDiagram
  participant A as Editor A
  participant API as Central API
  participant DB as PostgreSQL
  participant E as Outbox relay
  participant B as Editor B
  A->>API: PATCH asset (expected revision + idempotency key)
  API->>DB: Authorise, compare revision, update, append outbox in one transaction
  DB-->>API: Committed revision
  API-->>A: Success + revision
  E->>DB: Read committed events
  E-->>B: Authorised WebSocket event
  B->>API: Fetch updated record if needed
```

Event fields: event ID, scope, entity ID, entity revision, type, actor, timestamp, schema version. Delivery is at least once, so consumers de-duplicate and ignore stale revisions. Do not assume auto-increment order equals commit order. WebSocket messages are notifications, not the write path. Re-check permissions on subscription and delivery.

**V3.1 reconnect behaviour: refetch.** A reconnecting client fetches a fresh authorised snapshot. Add replay cursors only when refetching proves too heavy.

Offline clients may read cached metadata and previews within expiry and security policy. Offline edits stay disabled at first. Never present an uncommitted edit as saved.

## 8. Personal vs shared workspaces and approvals

| Feature | Personal | Shared |
|---|---|---|
| Collections | Private shortlist | Project collection. A private one can be promoted. |
| Ratings | Individual | Team aggregate |
| Tags | Personal | Approved project tags |
| Notes | Private | Team discussion |
| Search history | Private | Not shared |
| AI results | Authorised shared catalogue | Authorised shared catalogue |
| Files | References, not copies | References, not copies |

A designer's shortlist must not change the team's collection.

**Approvals (later).** Workflow example: Ingested → Processing → Ready for review → Shortlisted → Approved → Delivered → Archived. These are independent axes (processing, approval, delivery, archive), not one global enum. Record approvals against immutable asset versions, request reapproval on relevant changes, support rejection and feedback, and record actor and reason.

## 9. Job orchestration and workers

One durable queue, in PostgreSQL. Claim jobs with `FOR UPDATE SKIP LOCKED` or equivalent. Redis is optional later for notifications. Temporal is a later evaluation for complex durable workflows.

- **Job fields:** ID, scope, asset and version, type, model and configuration version, dedup key, priority, dependencies, status, attempts, next retry, owner, lease expiry, fencing token, progress, checkpoint.
- **States:** queued → leased → running → succeeded / retry_wait / failed / cancelled. Heartbeats renew leases. Expired jobs are recovered only with fencing and idempotent output commits. Backoff with jitter, attempt limits, a review queue, cancellation and explicit dependencies.
- **Dedup key:** verified content or version, analyzer, model, configuration and scope. Stage outputs, then commit metadata only while the version and lease are still valid. Delivery is **at least once**, not exactly once.
- **Worker types:** scanner and transfer, CPU metadata and hash, GPU inference, FFmpeg, archive and restore. A worker registers hardware, OS, supported models and codecs, source access, memory and VRAM, concurrency and health. The scheduler routes only to eligible nodes.
- **Transition.** V2.0 processes on desktops, and two writable catalogues are forbidden. Existing desktop installs register as opt-in workers with user-set limits and post results to the central API. A headless build of the same pipeline becomes the dedicated worker. V2 results are kept as legacy provenance.
- **GPU worker OS.** Windows with DirectML or Linux with CUDA changes NAS path handling and drivers. Open decision. DirectML is in sustained engineering, so benchmark the real hardware.
- **Scheduling:** project priority, fairness, bounded queues and backpressure, per-source bandwidth budgets, CPU, RAM and VRAM limits, interactive work first, maintenance windows. CPU count does not set GPU parallelism.

## 10. AI analyzers

| Capability | Release |
|---|---|
| SCRFD/ArcFace faces, clustering | Existing. Licence review first |
| Quality scores, best-of-burst | Existing, extend |
| Exact and perceptual duplicates | V3.1 |
| Semantic image and text embeddings (SigLIP 2 candidate) | Later, high priority |
| OCR: jerseys, names, signs; pose and eyes | Later, benchmark |
| Speech to text, object and scene tags, local captions, highlights | Later |

- Decode once and share frames. Use one model host that manages loading, memory budget, idle eviction and provider fallback. Avoid ten duplicate model sessions.
- Store provenance for every result: model, weights checksum, version, configuration, input version, time, confidence, schema. Changing a model reprocesses only affected analysis. Human confirmations stay separate.
- **Vector search under permissions.** Filtered approximate search can return fewer results than requested when the filter is selective. Benchmark exact search per project first, and check how the pgvector version handles filters before adding HNSW or IVFFlat. Prevent leakage through counts, autocomplete and thumbnails.
- **Model licence.** InsightFace's own terms say a licence contact is needed for commercial use of its models. Read the terms and decide before V3 ships. Confirm rights for every model and weights set.
- Keep a labelled SKWAD evaluation set for recognition precision and recall, retrieval, duplicates, quality and error review. Do not regress face accuracy.
- Benchmark CUDA, TensorRT, DirectML, CoreML and CPU on actual hardware rather than trusting unverified claims.

## 11. Previews, media gateway and editing integration

Proxies are an architectural capability. Generation is policy and on demand. Originals stay read-only by default.

| Operation | Route |
|---|---|
| Search and metadata | Central API |
| Thumbnails and proxy playback | Authorised gateway and cache |
| Original editing | Direct authorised NAS mount |
| AI and FFmpeg | Registered workers with source access |
| Move, rename, archive | Controlled storage agent |
| Remote browsing | Authenticated gateway, range requests |
| Restore | Archive worker |

Define rendition profiles for codec, size, bitrate, colour, audio mapping and timecode. Key renditions by version so a changed file never serves a stale preview. Cache quotas with LRU and TTL. Use HTTP range requests, signed short-lived access and per-user and per-source rate limits. Preserve original-to-proxy relinking for Premiere Pro and test the real NLE workflow and NAS ACLs. Remote clients receive proxies by default. Whether they ever need originals remotely is an open decision.

## 12. Organisation and transfer engine (later)

Virtual collections are the default and ship early. Physical moves wait. Pattern: Rules → Plan → Preview → Apply → Journal. A plan is immutable once approved, records inputs, source versions, destination, policy and expected operations, and is revalidated at execution. Operations: virtual, shortcut, copy, controlled move. Hardlinks only where explicitly supported, since they are not backups. No overwrite and no delete by default. Quarantine only with authorisation and retention.

Transfer sequence: reserve destination and space → durable intent journal → stage temporary file → stream or resume → verify size and checksum → publish atomically where supported → update location metadata transactionally → verify again → release reservation. A cross-volume move is a verified copy plus a separately authorised source removal. Keep recovery records for crashes between filesystem and database actions. Undo is a compensating operation that checks current versions, permissions and conflicts. Overwrite is undoable only if the previous bytes were preserved. Report partial failures and non-reversible actions.

Disk scheduling: configurable per-device transfer slots, space reservation and safety margin. The existing preference of three simultaneous copies with a 10 GB margin is a starting configuration, not a guarantee.

## 13. Cloud archive and storage lifecycle (later, gated)

Hot: local staging and previews. Warm: parent NAS. Cold: a future S3-class archive. One searchable catalogue across tiers. OpenDAL is an access adapter, not an archive policy engine.

Required before it goes live: resumable multipart upload, verified checksum (an S3 ETag is not a content hash), versioning where needed, retention and legal hold, restore into staging with verification, cloud-only state, audit, cost estimates, reconciliation. Never remove a NAS original before archive durability, the recovery path and explicit authorisation are confirmed. Backups are independent of archive replicas, and recovery is tested.

## 14. PostgreSQL domains and API

Start with what V3.0 needs. The full list is a target.

| Stage | Tables |
|---|---|
| **V3.0** | organisations, users, projects, project_members, assets, asset_versions, asset_locations, file_fingerprints, storage_sources, source_mounts, scan_runs, ingest_batches, ingest_files, ingest_destinations, jobs, workers, people, faces, analysis_results, model_registry, audit_logs |
| **V3.1** | collections, collection_assets, tags, asset_tags, comments, ratings, activity_events, event_outbox, idempotency_keys, operation_locks, asset_renditions, human_confirmations |
| **Later** | workflows, approval_requests, approval_history, operation_plans, operations, operation_journal, archive_jobs, restore_jobs, retention_policies, access_policies, departments |

UUID keys, foreign keys, UTC timestamps, explicit `rev` columns, unique constraints for memberships, ratings and job identities, keyset pagination, connection pooling. Row-level security is defence in depth, and server-side authorisation stays mandatory. **Never put a shared SQLite database on a NAS.** Client SQLite holds temporary caches only. The ingest journal on a laptop is an append-only outbox that only creates new assets, not a second catalogue. Separate sensitive face data and audit retention from normal metadata. Name an owner for backups and schema migrations.

API sketch (contracts come from use cases): `GET /v1/projects`, `GET /v1/assets`, `PATCH /v1/assets/{id}`, `POST /v1/collections/{id}/members`, `POST /v1/ingest/batches`, `POST /v1/analysis-jobs`, `GET /v1/events?after=...`, `WS /v1/events`, worker claim, heartbeat and complete endpoints, media authorisation endpoints. Version the API and events. Generate TypeScript bindings from Rust or OpenAPI (evaluate specta or ts-rs). Validate input and require idempotency keys on retried mutations.

## 15. Technology stack and dependency policy

| Layer | Recommendation |
|---|---|
| Desktop | Tauri 2, React, TypeScript, Vite, Zustand, TanStack Query |
| Core and API | Rust, Tokio, Axum. PostgreSQL with pgvector. Evaluate SQLx |
| Durable jobs | PostgreSQL first. Evaluate Temporal later |
| Storage | Rust provider trait. LocalFs now, direct SMB next, OpenDAL for cloud later |
| Transfer | WireGuard or Tailscale, SFTP via `rclone`, BLAKE3 |
| Filesystem observation | `notify` plus reconciliation |
| AI | ONNX Runtime. Benchmark execution providers |
| Media | FFmpeg, hardware codecs where validated |
| Identity | Existing company identity provider via OIDC |
| Observability | tracing, OpenTelemetry, Prometheus, Grafana |

Versions found in research on 28 November 2026, to be re-verified before pinning: Tauri 2.12.x, Vite 8, React 19.2 and TanStack Query 5 (secondary source), FFmpeg 8.1. Keep UI and runtime upgrades separate from storage and database refactoring. Check official releases, security notes, build flags and licences, including FFmpeg and model licences. Avoid new infrastructure for trend adoption alone.

## 16. Reliability, security and performance requirements

- Automated PostgreSQL backups with point-in-time recovery and restore drills. Back up originals and metadata independently. Tags, approvals and notes cannot be rebuilt from media files.
- Monitor API latency and errors, queue age, retry rate, NAS latency and bytes, GPU memory, cache hit rate, capacity, backup age and **replication lag per child NAS**. Structured logs with correlation IDs and no credentials.
- Outages: server down means cached read-only clients where policy allows and no split-brain writes. NAS down means keep metadata and show offline, not missing. Worker down means fenced recovery and idempotent results. Venue link down means ingest continues and replication resumes.
- TLS, least-privilege worker accounts, secure secrets, audit trail. Review catalogue encryption before production.

### Sizing baseline (gate before the central catalogue)

Nothing supplied so far gives numbers. Collect these before building the central catalogue, because Redis, vector indexes, GPU workers and availability depend on them.

| Number | Why |
|---|---|
| Users by role, peak concurrent editors | API and database sizing, lease contention |
| Assets per year, video share | Index size, vector design, job volume |
| TB per year, a typical shoot day | NAS capacity, replication window, child NAS size |
| Events per year, shooters and laptops per event | Number of child NAS units, landing-zone design |
| Office line: speed, symmetry, static IP | Whether link A can run, transfer node placement |
| Venue line options, and whether they can be tested | The A or B decision per venue |
| Both NAS models and capacity | Create-only ACLs, encryption, built-in replication |
| GPU hardware and worker OS | Runtime choice, AI cost |
| RPO and RTO | Backup design, need for high availability |

## 17. Migration from V2

1. **Audit and back up.** Audit source, tests, migrations, local paths, catalogue security and historical branches. Back up SQLite and export project `localStorage` before touching anything. Map reusable crates and Tauri or application-state dependencies.
2. **Stable IDs.** Create the central schema with explicit per-device ID mapping. Register canonical sources, with owner confirmation. Map portable relative paths.
3. **Import.** Shoots, media, people and faces, groups, collections, ratings, notes, analysis provenance. Verify assets, fingerprints and duplicates across client indexes. Never merge people or conflicting human labels automatically. Treat unverified model results as legacy provenance.
4. **Validate.** Counts, referential integrity, sample checksums, human metadata and preview access, in staging first. Make the import resumable and idempotent. Keep backups and a rollback plan.
5. **Cut over.** Switch to the central API and stop the old authoritative write paths. **Never run two writable catalogues.** Keep a read-only legacy export until acceptance. Retire the unused sync tables only after an audit.

## 18. Delivery plan and acceptance gates

| Stage | Work | Exit criteria |
|---|---|---|
| **P0 Gate** | Audit repository and branches. Write the reuse plan. Collect the sizing baseline. Test both NAS models for ACLs and encryption. | Reproducible build and tests. Written reuse plan. Baseline numbers agreed. |
| **V3.0 R1 Ingest** | Ingest tool, manifests, child NAS flow, transfer node, importer into the V2 catalogue first. | A card yields two verified copies. An interrupted copy resumes. Re-ingesting a card creates no duplicates. A file missing from a manifest is flagged. |
| **V3.0 R2 Central** | Central API, PostgreSQL, identity provider login, projects, assets, versions, locations, sources, desktops as registered workers. | Two clients share a project. Unauthorised requests are denied. A mount remap keeps IDs. A NAS outage causes no false deletions. The importer feeds the central catalogue. |
| **V3.1 R3 Collaborate** | Revisions, personal and shared collections, tags, ratings, events with refetch on reconnect. | Concurrent edits lose nothing silently. A reconnecting client catches up. |
| **V3.1 R4 Workers and previews** | Dedicated worker, model host, durable jobs, renditions, media gateway, exact duplicates. | A worker crash recovers. Duplicate submissions give one result. Playback and seek work. Only authorised access succeeds. |
| **Later, gated** | Semantic search and OCR, approvals, organise and transfer engine, internet-optimised replication, cloud archive, NLE integration, Redis, event replay. | Each starts only after measured need, owner approval and tests. |

No effort estimates exist because team size and capacity were not supplied. Estimate each release after P0.

**Test matrix.**
- **Ingest:** card pulled mid-copy, power loss on the child, same card ingested twice, file changed during hash, link drops mid-upload, docked child holds a file not in a manifest.
- **Collaboration:** same and different field edits, add and remove races, role revoked mid-session, lost WebSocket and refetch, search permission leakage, stale worker completing late.
- **Storage:** source offline, permission denied, partial scan, case and Unicode collisions, external NAS rename, destination collision, crash at each transfer step, database restore.
- **Scale:** 5k, 10k and 100k asset tiers and rising concurrent users as illustrative tiers, not guaranteed capacities. Measure p95 API and search latency, preview startup, job throughput, database load, NAS bandwidth and GPU memory. Set numeric targets with stakeholders after a baseline run.

## 19. Reference applications

Study these for patterns. Do not replicate their stacks, and do not assume licences or features match SKWAD's needs. Links are starting points, not audited.

| Application | Link | Study |
|---|---|---|
| Immich | https://github.com/immich-app/immich | Central photo library, ML service, workers, thumbnails |
| ResourceSpace | https://www.resourcespace.com/ | DAM metadata, permissions, collections, workflows |
| PhotoPrism | https://github.com/photoprism/photoprism | Indexing, classification, search, previews |
| Nextcloud | https://github.com/nextcloud/server | Multi-user access, sharing, locking patterns |
| Frame.io | https://frame.io/ | Video review, timecoded annotation, approvals |
| iconik | https://www.iconik.io/ | Hybrid NAS and cloud MAM, proxy-driven browsing |
| Temporal | https://github.com/temporalio/temporal | Durable workflows for later archive jobs |
| Apache OpenDAL | https://github.com/apache/opendal | Capability-driven storage adapters |

Technical entry points: PostgreSQL https://www.postgresql.org/docs/ ; pgvector https://github.com/pgvector/pgvector ; Axum https://github.com/tokio-rs/axum ; FFmpeg https://ffmpeg.org/documentation.html ; ONNX Runtime https://onnxruntime.ai/docs/ ; Tauri https://v2.tauri.app/ ; notify https://github.com/notify-rs/notify ; OpenTelemetry https://opentelemetry.io/docs/ ; SigLIP 2 https://huggingface.co/docs/transformers/model_doc/siglip2 ; InsightFace https://github.com/deepinsight/insightface ; WireGuard https://www.wireguard.com/ ; rclone https://rclone.org/ . Verify availability, licences and fit during P0.

## 20. Instructions to Claude Code

Treat the owner's centralisation decision as mandatory. Do not start by implementing separate standalone catalogues or by upgrading every package. First inspect the repository, compare the historical server branches, and produce an evidence-based gap and reuse report with file paths, symbols and migration dependencies. State what is implemented and what is documented only. Size the `database` crate replacement explicitly.

Then propose ADRs for: authority boundaries, identity model, concurrency, queue semantics, storage safety, permissions and NAS ACL mapping, parent/child NAS and ingest, source identity, deployment and migration. Then propose small, testable PRs and an integration test plan.

Build order: **ingest first** (R1), then the central catalogue (R2), then collaboration and workers (V3.1). Ingest must work with no server and no internet and must not depend on PostgreSQL. Preserve existing workflows and user data. Flag unresolved requirements instead of inventing them. Do not implement destructive migration or filesystem operations before backups, staging tests and owner approval.

### Open decisions

Sizing baseline numbers (section 16). Who operates PostgreSQL, backups, TLS and monitoring, and the transfer node. The two NAS models and capacity, including create-only ACLs and encryption support. Office line details and venue line options. Shooters and laptops per event. Whether editors work at the venue. Whether remote clients ever need originals. Which identity provider to use. The GPU worker's OS. Offline edit scope. Proxy retention. Biometric retention policy and legal review. Model licences. Archive timing, cost and retention. Availability, RPO and RTO. Historical branch reuse. The on-premises server, optional web UI, PostgreSQL-based queue, future S3 archive and the role examples are recommendations, not confirmed infrastructure commitments.

**Final principle:** One authoritative media catalogue, multiple stakeholders, multiple processing nodes, parent and child storage with verified one-way ingest, permanent asset identity, and controlled collaboration without silent data loss.
