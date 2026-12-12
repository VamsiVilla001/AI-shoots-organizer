# First office release implementation tasks

Use this checklist with the [release scope](SKWAD-Media-Organiser-Handoff-rev3.md#9-first-office-release) and [runtime design](architecture/SKWAD-Consolidated-Architecture-Video-Intelligence-corrected.md#first-office-release-architecture). Tasks can run in parallel once their listed prerequisites pass.

For each applicable task, record the release commit or installer version, environment, test result and evidence beside its ID. Use a disposable PostgreSQL database, test accounts, staging NAS folders and a read-only source fixture. Reserve clean machines and a second physical storage device for the installation, recovery and card-release tests. A passing unit test alone cannot close a gate that names office hardware or an editor.

**Development setup, 11 December 2026.** Use this Windows PC, disposable accounts and local fixture folders while the office has no separate server or users. Use distinct folders for originals, incoming card copies and exports. Windows and macOS are the intended client platforms. Windows, macOS and Linux are candidate server hosts, with Windows built and tested first. Platform qualification, real share permissions, independent card storage and clean-client installation require separate evidence before rollout.

### Task 01 evidence — Windows development build

Release branch `codex/office-release`, source revision `f510f2c`, 11 December 2026. **Pending clean-client installation.**

- The Windows x64 server, desktop and NSIS installer built together. TypeScript and workspace Clippy with warnings denied passed. The two lint fixes removed redundant Windows-only attributes from the signing backend.
- The workspace run against disposable PostgreSQL 16 passed 579 tests with zero failures and seven ignored. Four additional tests passed separately using the local ONNX model and a generated video. The remaining three cover real camera RAW, GStreamer and an ignored database documentation example.
- The extracted server matched the release binary. It returned HTTP 200 for health, sign-in and listing shoots with disposable administrator and editor accounts on loopback. The extracted desktop differed from the build only in Tauri's expected three-byte NSIS marker.
- To close 01, install the x64 package on a clean Windows client, launch it and record the result. The development PC already has a SKWAD profile.

### Task 11 evidence — storage check before card release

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

- To close 11, repeat the table on the office pair from task 02 and on a real NAS share, including a drive letter mapped to it. Run it on a macOS client: the macOS and Linux check has not been compiled yet. Run `b3sum --check` against the fixture checkfile at both destinations; `b3sum` is not installed on the development PC.
- Limits. A RAID controller or a virtual machine can present one set of disks as two disk numbers, which the check accepts. One share under two server names is recognised by its volume serial, which a NAS may not report. The approval is a switch on the command line and is not recorded; task 12 should take it from the office configuration.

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
