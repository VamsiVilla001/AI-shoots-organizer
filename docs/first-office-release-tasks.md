# First office release implementation tasks

Use this checklist with the [release scope](SKWAD-Media-Organiser-Handoff-rev3.md#9-first-office-release) and [runtime design](architecture/SKWAD-Consolidated-Architecture-Video-Intelligence-corrected.md#first-office-release-architecture). Tasks can run in parallel once their listed prerequisites pass.

For each applicable task, record the release commit or installer version, environment, test result and evidence beside its ID. Use a disposable PostgreSQL database, test accounts, staging NAS folders and a read-only source fixture. Reserve clean machines and a second physical storage device for the installation, recovery and card-release tests. A passing unit test alone cannot close a gate that names office hardware or an editor.

**Development setup, 11 December 2026.** Use this Windows PC, disposable accounts and local fixture folders while the office has no separate server or users. Use distinct folders for originals, incoming card copies and exports. Windows and macOS are the intended client platforms. Windows, macOS and Linux are candidate server hosts, with Windows built and tested first. Platform qualification, real share permissions, independent card storage and clean-client installation require separate evidence before rollout.

### Installed Windows pilot � 17 December 2026

**Task 04 concurrent logout passed on this PC.** Release commit `88c3a58`
keeps the account's device keys when a session ends. Each session has its
own open catalogues. The previous build deleted the shared identity and
prompted the other client to sign in again on relaunch.

The x64 package retained version 2.0.0-alpha.3. Its SHA-256 is
`5513399A4B7C28DFE7DE57E5764BCDBFDBC31DC09D66D1526825AE021CCE426F`.
All five installed files matched the package. The isolated PostgreSQL
workspace run passed 649 tests with seven ignored and zero failures.

1. Open two HTTPS sessions for the same editor. Sign out the newer session,
   then repeat with a fresh pair and sign out the older session. Run both
   orders for `sign_out_skwad` and `clear_authenticated_session`.
2. Before and after restarting the server, verify all four survivors retain
   the same device key ID, private five-shoot project and matching photo and
   video thumbnails. Verify each revoked token returns HTTP 401 for identity,
   projects, shoots and thumbnails. All four cases passed.
3. Sign out the survivors and restart the server again. All eight tokens
   still returned HTTP 401. A separate desktop session on the same account
   reopened the private project and rendered both previews without signing
   in again after desktop relaunch.

### Earlier Windows pilot � 16 December 2026

**Tasks 01, 03, 05 and 10.** Built x64 NSIS 2.0.0-alpha.3 from `bd28d27`,
then rebuilt with `78a10ac` to resolve media URLs using the current session.
Final installer SHA-256 is `D9CB06C68EC9FFDF95140F5B44B79B82F718C1D363F4834F3DA6554E48A95246`.
Deployed the five payload files in place and checked their hashes. The existing
shortcut started stopped PostgreSQL, the pinned HTTPS server and the desktop.
Admin and editor signed in. Switching editor → admin → editor hid the private
project from admin and restored working photo and video thumbnails to editor.

The installed HTTPS API indexed five local folders, applied the CSV review
corrections and checked membership. The desktop exported Alex Rao before
the thumbnail fix and Blair Chen after it. Each job copied five JPEGs and
five shared clips across five shoot folders. All copies decoded and matched
the expected SHA-256 values. All 20 originals stayed unchanged. Export to
footage and unauthorized collection access were rejected. Desktop card ingest
copied four simulated card files to C: and D: on different physical disks.
Both sets matched the source hashes.

This run excludes AI analysis (models absent), review performed entirely in
the GUI, clean installation, real camera cards, NAS, macOS and a second PC.

### Task 01 evidence — Windows development build

Release branch `codex/office-release`, source revision `f510f2c`, 11 December 2026. **Pending clean-client installation.**

- The Windows x64 server, desktop and NSIS installer built together. TypeScript and workspace Clippy with warnings denied passed. The two lint fixes removed redundant Windows-only attributes from the signing backend.
- The workspace run against disposable PostgreSQL 16 passed 579 tests with zero failures and seven ignored. Four additional tests passed separately using the local ONNX model and a generated video. The remaining three cover real camera RAW, GStreamer and an ignored database documentation example.
- The extracted server matched the release binary. It returned HTTP 200 for health, sign-in and listing shoots with disposable administrator and editor accounts on loopback. The extracted desktop differed from the build only in Tauri's expected three-byte NSIS marker.
- To close 01, install the x64 package on a clean Windows client, launch it and record the result. The development PC already has a SKWAD profile.

### Task 02 evidence — Windows development pilot

**12 December 2026. Development setup verified on this PC. Office rollout evidence remains open.**

| Item | Development setup and evidence |
|---|---|
| Host and identity | Windows PC `CONTENT-XPN-PC`, running as `CONTENT-XPN-PC\CG`. The SKWAD server listens at `https://127.0.0.1:60660` and the private PostgreSQL 16 instance on `127.0.0.1:60659`. The development operator controls both processes. A dedicated office service identity and certificate and backup owners are still to be assigned. |
| Accounts and inventory | `admin@example.test` and `editor@example.test` both signed in and received HTTP 200 when listing projects and shoots. Both lists were empty. The current profile had no legacy project key in the WebView storage files checked. Repeat the inventory on any additional editor devices before migration. |
| Footage, ingest and exports | Under `%LOCALAPPDATA%\SKWAD Office Dev`, use `footage`, `footage\ingest` and `exports`. The fixture in `footage\Task 02 - Five Shoot Pilot` was readable. Temporary create and readback probes passed in ingest and exports. These checks use the current Windows identity. |
| Second copy | `D:\SKWAD Office Dev Second Copy` passed a temporary write and readback probe. Windows maps `C:` to disk 1, a Samsung 970 EVO Plus NVMe, and `D:` to disk 0, a WDC SATA disk. This provides independent drive failure for the local pilot. Both drives share the PC. |
| Platforms | Use Windows for this pilot. Windows and macOS remain the intended editor platforms. Windows, macOS and Linux remain candidate server hosts. |
| Timing | Use a provisional two-minute development target from queueing the five folders to indexed media counts being visible. Record indexing time and editor review/export time separately. The synthetic fixture checks flow and grouping. Production inference throughput and an office processing window need representative real footage and agreement with an editor. |

#### Five-shoot fixture

Use the folders Arrival, Warmup, Match, Interview and Podium under the pilot footage folder. The 20 generated files include 15 JPEGs and five two-second H.264 clips. All 20 hashes and codecs were checked. The media show labelled colour cards for manual review and export tests.

The expected membership and source SHA-256 hashes are in `%LOCALAPPDATA%\SKWAD Office Dev\fixtures\task-02-expected.csv`. Each player should appear in 10 exports across five shoots, with five shared clips and five files left unassigned. The review fixture includes a wrong player on the Match photo, a missing second player on the shared clips and a false assignment on the Podium unassigned photo. Set up the declared initial assignments when running the review test.

The simulated card is in `fixtures\task-02-card\DCIM\100PILOT` and contains the four Match files. Its hashes match the footage fixture. Use `footage\ingest` and the second-copy folder for the ingest trial.

### Task 03 evidence — HTTPS on the Windows development PC

**12 December 2026. Loopback HTTPS and test accounts verified. The office service and second-client checks remain open.**

- Generated a SKWAD self-signed certificate for `127.0.0.1` and `localhost`. The desktop profile pins its SHA-256 fingerprint. The served certificate matched the generated certificate in a TLS 1.3 handshake. Default verification rejected the self-signed certificate, explicit certificate trust returned HTTP 200 from `/health`, and plain HTTP received a TLS alert.
- Both disposable accounts signed in over HTTPS and used their sessions to list projects. The existing Desktop shortcut opened the installed Windows desktop, and its logs showed the HTTPS server URL and local relay startup.
- The Desktop and Start menu shortcuts use the per-user launcher in `%LOCALAPPDATA%\SKWAD Office Dev` to bring up PostgreSQL and the HTTPS server before opening the app. The development endpoints both listen on IPv4 loopback.
- On a second PC, install the client cleanly, resolve and reach the office server name through the intended firewall, verify rejection before accepting an untrusted certificate, compare the fingerprint through a trusted channel, then sign in and list projects. Repeat after rebooting the server host. Check client-address throttling from distinct client addresses. If a proxy is part of the office topology, verify client attribution and media-root restrictions on that path.
- Separately, install and qualify the Windows service under the dedicated office identity, verify automatic startup after reboot and real NAS access, and record the fresh-install shared-password and account-throttling checks. The loopback pilot runs under the current Windows account.

### Task 04 evidence — durable session hashes on Windows

**12 December 2026. Local HTTPS acceptance passed.** The upgraded Windows development server replaced seven plaintext session records and rejected all seven old tokens with HTTP 401. The upgrade expires plaintext-era sessions once, so affected users sign in again.

- Both disposable accounts signed in over HTTPS. The new session file contained BLAKE3 digests and session metadata. Neither issued bearer value appeared on disk, and presenting the stored digests returned HTTP 401.
- Both fresh bearer tokens returned HTTP 200 after a server restart. Logging out the editor cleared its cookie and returned HTTP 401 on the next authenticated request. After another restart the editor still received HTTP 401 and the administrator still received HTTP 200. After logging out the administrator and restarting again, both bearer tokens returned HTTP 401.
- All 59 server tests passed against disposable PostgreSQL. The six session-store tests cover idle expiry, legacy retirement and simulated write failures during session creation and revocation.

### Task 05 evidence — separate Windows footage and export roots

**12 December 2026. Local Windows application checks passed.** The HTTPS development server reads from `%LOCALAPPDATA%\SKWAD Office Dev\footage` and exports only to configured destinations in the separate `exports` root. Missing or overlapping output roots are refused.

- The test editor opened the ingest landing folder as a source and the export folder as a destination. Export preview and execution rejected the footage root, ingest landing and a sibling outside both roots with HTTP 403. A real copy export wrote four byte-identical files and a sorting report under `exports\Task 05 - verified export`. All source hashes stayed unchanged.
- With no configured output root, the output picker and export command returned HTTP 400 and the export tree stayed unchanged. The normal configuration was restored and the HTTPS server was restarted.
- The ingest CLI copied the four simulated card files into the landing folder and onto the physically separate `D:` copy. The per-copy readback and a separate manifest check passed on both copies. The pilot server indexed all four landing files. The simulated card batch used `--no-release`.
- All 73 focused server and export-engine tests passed. Export holds Windows directory handles that disallow rename or deletion during writes, checks for redirected components, and publishes staged files by replacing directory entries where overwrite is requested.
- The local server and ingest both run as the development Windows user. Office rollout still needs the dedicated service identity, read-only NAS footage permissions for that identity, and the authorized ingest writer. Other server read paths still use their original path checks and require separate confinement verification.

### Combined Windows development checks for tasks 06–08, 11–12 and 14

**14 December 2026.** Release branch `codex/office-release`, integration through
`67b8ca1`. Claude's pending card-import files were preserved on
`codex/task12-snapshot` at `3ca593d`. The release keeps the tested task 04
and 05 implementations. Tests used isolated PostgreSQL 16, loopback HTTPS
and the development accounts on one PC. The installed app remains unchanged.

The Windows development build passed `cargo build --workspace --locked` and
`npm run web:build`. The final locked workspace suite passed 629 tests
with zero failures and seven ignored. Two ignored FFmpeg tests passed
separately for proxy generation and frame decoding. The remaining five
cover two model checks, GStreamer, camera RAW and a documentation example.
This run did not build an installer or qualify a production deployment.

| Task | Windows evidence | Remaining work |
|---|---|---|
| 06 | A transaction failed after replacing video detections. A fresh connection saw the original face ID, sample time, confirmed person, manual group and cached frame. Retry produced one new confirmed face and the replacement frame. | Exercise a real clip through the desktop. Cache files still publish after commit. Test and address failure during publication before claiming atomic visibility across disk and database. |
| 07 | Editor and admin read one rating revision over HTTPS. The first saved 3. The stale save of 5 returned 412. After reloading 3, the second session saved 5 and a fresh sign-in read 5. | Check the installed reload and retry experience on two devices. Older clients omitting revisions can bypass conflict detection. |
| 08 | Both accounts saw the same project membership and a new sign-in retained it. The migration ledger contained 7, 8 and 9. A regression test removed version 8 and its column while retaining 9, then verified repair and a second clean run. | This PC had no legacy projects in the task 02 inventory. Check other devices before rollout. Shared mode leaves legacy browser data untouched. Mapping and deduplicating any existing local projects still needs an importer. |
| 11 | Four simulated card files went to C: and D: in batch `01a2733e-cf10-7063-bb4b-b68127086679`. Full readback, both manifest checks, independent SHA-256 comparison and `b3sum 1.8.9 --check` against all three folders passed. Source hashes were unchanged. On batch `01a27342-e93f-7f82-9e64-0caa9a6075a7`, quick verification withheld release with exit 1. Full resume then passed, and independent BLAKE3 checks matched both copies and the source. | Repeat on actual office storage and macOS. Validate the authority and lifetime of storage approvals before relying on them for unknown backing. |
| 12 | Desktop tests simulated interruption in the second copy, resumed the original batch after recreating the import service and preserved a conflicting file without releasing the card. The first copy registered over HTTPS. Repeating the batch ID returned the same shoot and PostgreSQL held exactly one scan. | Interrupt a packaged desktop during copy two and drop the real registration reply. Reopen the app and confirm one shoot, two complete copies and no source changes. |
| 14 | The lease test reassigned a job, rejected the stale worker, accepted the current worker and ignored its duplicate result. | Qualify real worker reassignment and staged frame publication. The cache is written after the database commit. |

### Task 10 evidence - project workspace and cross-shoot copy export

**16 December 2026. Windows development checks passed.** The release
incorporates the unfinished Task 10 snapshot at `cc448dd`. Both the server
and desktop built with `cargo build --workspace --locked`. The web build
and workspace Clippy with warnings denied passed. The locked test suite
passed 633 tests with zero failures and seven ignored.

- In the sample browser workspace, open Projects, BGIS 2026, Finals highlights
  and Export collection. The destination starts empty with Export disabled.
  Entering a sample path displayed the file count and size and enabled Export.
- On isolated PostgreSQL 16 and HTTPS, the editor account indexed the five
  Task 02 folders and grouped the expected Alex Rao media using the fixture
  CSV. The collection preview counted 10 files. One start request returned
  one completed job with five shoot folders. All five JPEGs and five MP4s
  decoded with FFmpeg. Their names and SHA-256 hashes matched the fixture
  and all 20 source hashes were unchanged.
- Both preview and start refused a destination inside footage and a second
  account outside the private project. Tests also covered cancellation by
  a different account, duplicate shoot names and overlapping group membership.
- The UI check used sample data. The live copy used the API and local disks.
  Before rollout repeat the full editor workflow on a real NAS in the
  packaged Windows and macOS apps, including naming and reviewing a person,
  and open the outputs in the intended editing software. Only copy mode
  was exercised here. The installed pilot binaries were left unchanged.

### Task 11 earlier evidence — storage check before card release

Branch `claude/server-office`, on top of `d648948`, 12 December 2026. **Code built and run on the development PC. The office pair, a real NAS share, a macOS client and `b3sum --check` are open.**

- Before it releases a card, `skwad-ingest` asks the operating system what each copy is stored on. Two copies on one disk, one volume or one share are refused, and `--storage-approved` does not change that. Storage it cannot name is refused until the operator's approval is given with `--storage-approved`: a network share, a virtual, pooled or iSCSI disk, and every pair on macOS and Linux. Two local disks that Windows numbers differently release without it. The full re-read and the other release checks are unchanged.
- Before the change the real program printed **SAFE TO FORMAT THE CARD** for two sibling folders on one disk. The same test now expects, and gets, a refusal.
- The ingest crate passed 72 tests with zero failures. The workspace run against disposable PostgreSQL 16 passed 612 tests with zero failures and seven ignored. Workspace Clippy with warnings denied passed.
- The real program was run on `CONTENT-XPN-PC` without elevation, on a three-file card. C: is disk 1 (NVMe) and D: is disk 0 (SATA).

| Copy 1 and copy 2 | Result |
|---|---|
| Sibling folders on C: | Withheld, "both copies are on disk 1". The same with `--storage-approved`. |
| `\\localhost\C$\…` and `\\127.0.0.1\C$\…`, approved | Withheld, "both copies are on volume B4E67914". |
| `C:\…` and `\\localhost\C$\…`, approved | Withheld, same volume. |
| `\\localhost\C$\…` and `D:\…` | Withheld, "cannot tell". Released after `--resume` with `--storage-approved`. |
| `C:\…` and `D:\…` | Released after the full re-read. |
| `C:\…` and `D:\…`, one byte changed at the same length in copy 1 | Withheld, "no longer matches its hash". |
| `C:\…` and `D:\…`, one file removed from copy 2 | Withheld, "is missing from copy 2". |

- To close 11, repeat the table on the office pair from task 02 and on a real NAS share, including a drive letter mapped to it. Run it on a macOS client: the macOS and Linux check has not been compiled yet. The later combined check above covers `b3sum --check` on the Windows fixture.
- Limits. A RAID controller or a virtual machine can present one set of disks as two disk numbers, which the check accepts. One share under two server names is recognised by its volume serial, which a NAS may not report. The approval is a switch on the command line and is not recorded; task 12 should take it from the office configuration.

### Tasks 13 and 14 evidence - Windows integration

**16 December 2026.** On `codex/office-release`, commits `077502f` and
`4d0df60` integrate Claude's backup and review-frame changes. The locked
Windows workspace build, frontend build and Clippy with warnings denied
passed. The locked workspace suite passed 648 tests with zero failures and
seven ignored. Two of the seven passed separately using FFmpeg for proxy
creation and frame decoding. Model, GStreamer, camera RAW and documentation
checks remain outside this run.

**13 - Backup and restore.** The command-line drill used the five-shoot
fixture on isolated PostgreSQL 16. The test account file was supplied to
the fixture library before backup. Backup took 0.30 seconds and restore
into a new database and library took 0.53 seconds for 22 files (0.2 MB),
schema version 9. The restored library had no session file. Both accounts
signed in again using the pilot HTTPS certificate configured separately.
All 20 media rows and five shoot memberships were present. A fresh export
of Alex Rao produced ten files with matching SHA-256 hashes. FFmpeg decoded
all ten and the 20 original hashes remained unchanged. The API test also
checked editor data, thumbnail relocation, rejection of prior sessions and
a second restore into an occupied destination.

Repeat on a clean office host with a fresh client and representative data.
Record recovery time including reconnection of original footage, which is
stored separately from the library backup.

**14 - Review frames.** The API tests reassigned a video job from A to B.
A's late frame and result returned HTTP 409. Only B's committed frame became
visible and a repeated delivery preserved one result and completion time.
The locking test verified that reassignment waits for staging to finish.
Repeat with a separate worker machine. Cache publication still follows the
database commit, leaving a crash window during that final copy.

### Foundation and office service

| ID | Depends on | Implementation task | Test that closes the blocker |
|---|---|---|---|
| 01 | — | Integrate the team-server branch, hardening commits, desktop design and ingest crate. Resolve frontend conflicts and the service lint failure. | From one clean checkout, build the Windows installer and service, run the integrated Rust tests with a disposable database, workspace clippy and TypeScript checks. Install the resulting desktop on a clean client. All commands succeed and the packaged client opens. |
| 02 | — | Have the office operator identify the service identity, UNC footage, output and ingest folders, physically independent second destination, certificate owner and backup owner. Have an editor identify operating systems, existing local projects, a representative shoot and the processing window. | Record the actual identities, paths, supported clients, inventory and agreed processing window. Trace the two copy destinations to independent backing storage with the operator. Provide a five-shoot fixture with known names, corrections and expected group membership. |
| 03 | 01, 02 | Install the Windows service under its dedicated account and configure trusted HTTPS and application accounts. Confirm direct LAN HTTPS or document the chosen proxy configuration. | After reboot, a second PC signs in through the configured HTTPS address. An untrusted certificate is rejected. A fresh install has no usable shared default password. Account and client-address throttling tests pass on the deployed topology. If a proxy is used, verify client attribution and that media-root restrictions still apply behind it. |
| 04 | 03 | Store session-token digests, migrate or expire legacy sessions and preserve logout semantics. | Sign in with a disposable account, restart the server and check the session according to the documented persistence policy. Inspect the persisted session file for absence of the issued bearer value. Log out and confirm the old session is rejected after another restart. |
| 05 | 03 | Enforce separate media and output roots in the service, picker and export operation. Confine filesystem operations through actual use. Give the desktop ingest identity its designated landing folder. | Under the installed identities, read fixture footage, select the separate output folder, and create an export there. Clear the output roots and verify export refuses before writing. Confirm the service cannot write originals. Run a confinement regression with a changed path target and verify nothing outside the configured roots is read or written. Check the ingest identity can create its landing copy. |

### Shared library, editor workflow and card import

| ID | Depends on | Implementation task | Test that closes the blocker |
|---|---|---|---|
| 06 | 01 | Make analysis replacement atomic across derived rows and published frame references. Preserve human-confirmed data through retries. | Inject a failure after replacement starts and before commit. Reopen the media and compare previous detections, visible frames, confirmed names and manual groups with the fixture. They remain intact. Retry successfully and verify one complete result with the same human corrections. |
| 07 | 01 | Guard concurrent edits to confirmed work. | Two signed-in editors open the same revision and submit different corrections. The first persists. The second receives a conflict, reloads the saved correction and can deliberately apply a new edit. Verify the resulting value from a fresh client. |
| 08 | 01, 02 | Establish shared project and shoot membership. Import existing device-local projects where the inventory shows editor data. | Import a copy of an inventoried project twice. Compare shoot and collection membership with the editor's original and confirm the second run adds zero duplicates. Reopen it from another client. If the inventory is empty, record that finding and test cross-client membership with the fixture. |
| 09 | 01, 02 | Gate production face recognition on the exact model versions and the agreed face-data retention policy. Keep manual sorting usable. | Record the owner's rights and retention decision against the model identifiers. Without approval, recognition stays disabled and the fixture completes by manual assignment. For recognition-enabled rollout, verify the approved models load, produce reviewable suggestions, and the configured retention behavior matches the decision. |
| 10 | 05, 08 | Deliver the single project-first desktop flow and cross-shoot export. Qualify the export mode on each supported editor OS. | An editor adds a NAS folder, names a person, reviews assignments, groups files and exports one player across five shoots in one action. Compare the exported file list with the fixture, open the files in the editing application on each supported OS and verify original hashes. Use and qualify copy mode wherever native shortcuts fail. |
| 11 | 01, 02 | Enforce independent destinations and full verification in the card-release decision. | Test sibling folders on one disk, aliases to the same share and an unknown backing pair. Each withholds **Safe to format**. With the approved pair, remove a file or change bytes without changing length before release. Both faults withhold release. On a clean run the signal appears only after both copies pass full readback. Independently run `b3sum --check` against the fixture checkfile at both destinations. |
| 12 | 05, 08, 11 | Connect card ingest to Add Footage, durable resume and idempotent shoot registration. | Interrupt during the second copy, restart the desktop and resume. Drop the server reply after shoot creation and retry the same batch. Verify one shoot, two complete copies, matching manifests and unchanged card contents. Introduce a conflicting destination file and confirm its bytes survive and the batch cannot release the card. |
| 13 | 03, 06, 07, 08 | Back up and restore PostgreSQL, accounts and required library files as a recoverable unit. | Restore onto a clean instance using the operator's instructions. Sign in from a fresh client and reopen the fixture. Compare confirmed names, corrections, group and collection memberships, ratings and notes with the pre-backup record. Export a restored group and open its media. Record restore duration and any manual steps. |

### Conditional AI worker qualification

Apply tasks 14–16 to each worker configuration enabled for the office. Run the representative recognition workload on the server to determine whether server-only processing meets the window from task 02. If recognition depends on a worker, qualify it before enabling recognition. [Layer offloading and recovery requirements](architecture/SKWAD-Consolidated-Architecture-Video-Intelligence-corrected.md#worker-memory-pressure-and-layer-offloading)

| ID | Depends on | Implementation task | Test that closes the blocker |
|---|---|---|---|
| 14 | 06 | Fence the entire analysis write and job completion with the current lease. Stage cache output until commit. | Pause worker A after its initial lease check, reassign to B, then resume A. A cannot publish rows or frames or complete the job. B commits once. Redeliver B's result and verify exactly one result and one completion. |
| 15 | 01, 02 | Implement pressure detection and tested partial CPU/GPU placement profiles for each advertised model and backend. | Induce accelerator pressure mid-job and capture placement and memory before and after. Fewer layers or partitions run on GPU, pressure subsides and inference progresses. A slow NAS read alone does not trigger a reload. Unsupported backends report their actual fallback mode. |
| 16 | 09, 14, 15 | Qualify offload recovery and throughput on the intended worker hardware. | Force offloading after a checkpoint. Verify lease heartbeats, a single completion and output within the agreed model tolerance. Repeat with a lost lease and exhausted host memory. Retries stop at the configured limit or the job is safely reassigned, and confirmed work survives. Record elapsed time against the office window. |

### Office rollout decision

| ID | Depends on | Implementation task | Test that closes the blocker |
|---|---|---|---|
| 17 | 01–13 and applicable 14–16 | Run the packaged candidate through an editor pilot on the selected office topology. Keep a record of enabled recognition, workers, export modes and client platforms. | From a second desktop, complete both folder and card workflows. Restart the service during an active job, resume it, review and correct a person, then open the cross-shoot export. Record elapsed analysis and editor review time, corrections, and the evidence for every applicable row above. Roll out only the configuration that passed. |

RustyFiles-style parallel copying remains a [separate benchmark](architecture/SKWAD-Consolidated-Architecture-Video-Intelligence-corrected.md#file-transfer-and-verification). The existing copy path can close the card gates. A faster candidate must pass the same verification and recovery tests before replacing it.
