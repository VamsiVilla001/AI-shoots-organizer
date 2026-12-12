# SKWAD Media Organiser: simplified handoff (revision 3)

**Status:** Engineering handoff, revision 3, 29 November 2026
**Replaces:** `SKWAD-MAM-V3-Architecture-Handoff-rev2.md` (the centralised MAM plan). That file is kept as a record and is no longer the plan.
**Audience:** Claude Code, software engineers, and the people who run and use the app.

**Decisions by the owner (mandatory):**

1. The app is a **media organiser**. Media asset management (MAM) is out of the app.
2. A team shares one library through the **team server that is already built** on the `version-1.1` branch. No new central catalogue is designed.
3. Copying a camera card with two verified copies stays, as an **"Import from card" step inside the app**.
4. The app has **one interface**: Classic's layout, with the steps in working order and projects as the level above shoots. The switch between Classic and Project workspace goes away.
5. **Deployment:** the server runs on its own server PC, the footage is on a NAS on the same office network, and **every person uses the desktop app**, pointed once at the server's https address. There is no browser client, because a browser cannot do the work that happens on the person's own computer (section 4.3).

## 1. What the app is

SKWAD Media Organiser sorts esports photo and video shoots by the people in them. You point it at a folder of footage, face recognition proposes who is in each file, you name and correct the groups, and the app writes one folder per person for the editors. Recognition runs on the team's own machines. Original files are never moved, renamed or changed.

It is not a media library for the whole company. It does not own the NAS, decide who may open which original, track versions of a file, serve previews to remote clients, or archive anything.

## 2. What changed from revision 2

| Topic | Revision 2 (MAM) | Revision 3 (organiser) |
|---|---|---|
| Goal | One authoritative company media library | Sort shoots by person and hand folders to editors |
| Shared library | New central API and catalogue, built in stages R2 to R4 | The team server that exists on `version-1.1`, finished and hardened |
| Storage | Parent NAS, portable child NAS, storage provider layer, permanent asset identity | Folders the server is allowed to read (media roots) and write (output roots). Nothing else |
| Venue ingest | Child NAS, transfer node, VPN or dock sync, office importer | "Import from card" in the app: two verified copies, then the shoot is created |
| Access | Nine roles, per-project NAS permissions, scoped API rules, a central identity provider | Administrator and member, plus project membership as it exists. Sign-in stays on the app's own accounts |
| Collaboration | Revisions, conflict handling, live events, personal and shared workspaces, approvals | Not in the app. People share one library and its results |
| Previews | Rendition pipeline and media gateway | The thumbnails and previews the app already makes |
| Later stages | Transfer engine, cloud archive, semantic search, OCR | Not planned |
| Interface | Not covered | One interface, section 6 |

## 3. What exists today

Two lines of work exist and have to become one (section 9, step 0).

| Branch | What it holds | Checked |
|---|---|---|
| `V2.1` | Desktop app on SQLite, the SKWAD design system v0.73, both interfaces with the switch, and the `skwad-ingest` crate (card copy engine and command-line tool). Projects are kept in the browser's local storage on one device. | 367 tests passed, 0 failed, on 28 Nov 2026 |
| `version-1.1` | The same app moved onto PostgreSQL, the shared core (`app-core`), the team server (`skwad-server`) with accounts, sessions and a web interface, worker machines that share analysis, projects stored in the database with owners and members, and the Premiere Pro panel. | 306 tests passed, 0 failed, on 29 Nov 2026, with two local security commits |

Facts that shape the plan:

- **`version-1.1` needs PostgreSQL 15 or later, even on one computer.** Its README says the app will not open without it. A computer that only connects to a server needs no database of its own.
- **The two security commits on `version-1.1` are local and not pushed:** `580db50` and `607704a`. They close the shared seed password, add sign-in limits per account and per network address, and confine every command that reads or writes a path to the media and output roots. A server that listens on the network refuses folder access until `SKWAD_SERVER_MEDIA_ROOTS` is set.
- **A trial merge of `version-1.1` into `V2.1` conflicts in 7 frontend files**, all touched by the design-system commit: `ProjectWorkspace.tsx`, `mediaBrowser.tsx`, `nestedCollections.tsx`, `processing.tsx`, `taggedMedia.tsx`, `workspace.css`, `styles.css`. Nothing else conflicts.
- **The ingest crate exists only on `V2.1`** (commit `58762ca`, 68 tests of its own). It has no dependency on the app, so it can be brought across as it is.

## 4. In scope

### 4.1 The five steps

This is the whole job, and the order the interface must show it in:

1. **Add footage.** Choose a folder (or a card, section 7), name it, pick its project. Scanning and analysis start in the background.
2. **Name people.** Recognition matches known players; unknown faces are grouped so each new person is named once.
3. **Review matches.** Accept or reject suggestions. Nothing is final without a person confirming it.
4. **Sort into groups.** One button builds a group per recognised player. Groups can also be made and filled by hand.
5. **Export.** One folder per group at the destination, as shortcuts or copies. The source folder is never written to.

### 4.2 Projects

A project is an event, such as a tournament. It sits above shoots: a shoot belongs to one project, and a project's collections are the groups of its shoots. Projects live in the database, as they already do on `version-1.1`.

### 4.3 Deployment: server PC, NAS and desktop clients

```mermaid
flowchart LR
  D[Desktop app on each person's PC] -- "https, the server's address" --> S
  S[Server PC: skwad-server + PostgreSQL + library folder] -- "reads footage, writes exports (UNC paths)" --> N[(NAS: shoots and sorted folders)]
  D -- "card copy 1" --> N
```

| Piece | Where | What it holds or does |
|---|---|---|
| **Server PC** | Office network, always on | `skwad-server` as a Windows service, PostgreSQL, and the library folder: accounts, thumbnails, previews, face data, models, logs. Does the scanning and recognition unless worker machines take it on. |
| **NAS** | Same office network | The original footage and the exported folders. The server reads footage in place and never copies a shoot. |
| **Desktop app** | Each person's PC or laptop | Installed once and pointed at `https://<server-pc>:<port>` ("Or use a SKWAD server"). It keeps only that address: no database, no library folder, no local queue. Signs in with an app account. |

Why desktop only: a browser cannot do the work that happens on the person's own computer. It cannot copy a camera card, open a file or folder on that computer, show an original in Explorer or open it in an editor, run worker mode, or pick reference photos or a roster file from that computer. The desktop client does all of these.

Office service configuration (section 9 gives the required changes and acceptance tests):

- **Listen on the network:** `SKWAD_SERVER_BIND=0.0.0.0:<port>`. The port is a setting; 8420 is only the default.
- **Media roots are required** on a network-facing server, as UNC paths on the NAS, for example `SKWAD_SERVER_MEDIA_ROOTS=\\nas\shoots`. Without them the server refuses all folder access. A Windows service cannot see mapped drive letters, so never use `Z:\`-style paths.
- **Output roots** for exports, for example `SKWAD_SERVER_OUTPUT_ROOTS=\\nas\sorted`. Configure an existing output root separate from every media root. The export picker and server refuse exports without explicit output roots.
- **The service needs a NAS account.** `skwad-server install` registers the service under the system account, which most NAS units will not let in. Run the service as a dedicated Windows user that has read access to the shoots and write access to the output folder.
- **https:** `SKWAD_SERVER_TLS_CERT` and `SKWAD_SERVER_TLS_KEY` point at a certificate and key. The desktop app connects through the system's certificate store, so a self-made certificate has to be trusted once on each client PC; a certificate the company already trusts avoids that.
- **No web app:** leave `SKWAD_SERVER_WEB_DIR` unset, so the address serves the API and not a web page. Desktop-only is a product decision, not a security boundary: the API still answers anything on the network that signs in.
- **Worker machines** with a GPU can enrol and take analysis jobs. Optional.

What a desktop client still cannot do today: install the Premiere Pro panel. Its bridge needs the library on the same machine (`docs/deployment.md`, "A client"), so the panel works only on the server PC until that changes.

### 4.4 What else stays, with no new work planned

- Players across shoots, ratings, picks, tags and rosters.
- The Premiere Pro panel.
- Encrypted `.skwad` catalogue exchange and the small backend that signs those packages.
- GPU acceleration and the existing recognition models.

## 5. Out of scope

Do not build these. If a task seems to need one, stop and ask the owner.

| Removed | Was in revision 2 |
|---|---|
| Parent and child NAS model, sync rules, child clearing, NAS encryption policy | Section 4.1, 5.3 |
| Permanent asset identity: assets, versions, locations, renditions, relationships | Section 4.2 |
| Storage provider layer, source registry, source classes, sidecar metadata writing | Sections 4.3, 4.4 |
| Reconciling scans, tiered fingerprints, missing-file tracking across sources | Section 4.5 |
| Transfer node, VPN and SFTP replication, dock sync, office importer as a service | Section 5.4 |
| The role table, per-project NAS permissions, scoped API rules, client links | Section 6 |
| Sign-in through an outside identity service (OIDC, SKWAD OS IAM) | Sections 2, 6 |
| Simultaneous editing: revisions, conflict handling, leases on files, live events, presence | Section 7 |
| Personal and shared workspaces, approvals | Section 8 |
| A new central job system and worker classes beyond what the server has | Section 9 |
| New analyzers: semantic search, OCR, speech, captions, duplicate finding | Section 10 |
| Rendition pipeline, media gateway, remote browsing | Section 11 |
| Organise and transfer engine with physical moves | Section 12 |
| Cloud archive and storage tiers | Section 13 |
| The staged table plan and the `/v1` API | Section 14 |
| The V2 to central migration, the sizing gate, the scale tiers | Sections 16 to 18 |

Two things from revision 2 still apply to an organiser and are **not** removed:

- **Model licence.** InsightFace's terms say commercial use of its models needs a licence. Decide before the app is used commercially.
- **Face data.** Face-derived data needs a retention and access rule. Get legal advice; this document gives none.

## 6. The single interface

**Not built. The click counts for it are estimates.** The counts for today's interfaces were read from the code and a sample-data preview on 29 Nov 2026; nobody was timed.

| Job | Classic today | Project workspace today | Single interface (estimate) |
|---|---|---|---|
| New folder, 10 players, one folder per player | about 12 clicks | about 40 clicks, 2 more per player | about 12 to 13 |
| One player collected across 5 shoots | about 35 clicks, 5 separate exports | about 23 clicks | about 6 |

What to build:

1. **One sidebar, in working order, numbered.** Projects at the top as the home screen. Then 1 Add footage, 2 Name people, 3 Review matches, 4 Sort into groups, 5 Export. Then Players and Shared Catalogues. Profile and Settings at the bottom.
2. **Add footage is the main button on the first screen.** Its dialog has a Project field, filled in with the last project used.
3. **Groups are the project's collections.** "Build groups from AI players" stays one button. There is no separate step to link or tick groups into a project.
4. **A player's collection spans the project.** Inside a project, one player's groups from every shoot show as one collection. Join on the player record, not on the typed name, so two people with the same name are not merged.
5. **Export a whole project or chosen collections in one go.** Export works one shoot at a time today, so this is new work.
6. **Buttons that delete data leave the first screen.** They go into a menu on each card and into Settings.
7. **No switch.** Remove "Switch to Classic" and "Try Project workspace".

Reviewer result on this proposal: Jev chose it over either existing interface (1.00) and Laya agreed (0.75); both rated the case "good, with the risks named". Both also said it adds more than one new idea on top of Classic (project and collection), so keep a collection as nothing more than a group seen inside its project. Jev was unsure (0.62) that Add footage is plainly on the first screen when Projects is the home, so that button has to be the obvious one.

Open in this section: nested collections and collections made from hand-picked files exist in the Project workspace and have no place in the five steps yet. Preserve existing memberships during migration. Defer a new editing interface for nested collections until an editor demonstrates a blocked handoff.

## 7. Import from card

The card copy engine exists as the `skwad-ingest` crate and command-line tool. The app gets a second way to add footage that uses it.

What the person sees: in Add footage, choose "From a camera card", pick the card, pick the project. The app copies, verifies, tells them when the card is safe to format, and then creates the shoot from the first copy.

Rules that carry over from the engine and must not be weakened:

| Rule | Why |
|---|---|
| The card is read only. Nothing is written to it | The card is the only original until two copies exist |
| Two verified copies before the card is called safe | One copy can be lost with one drive |
| Each file is hashed while copying, then read back and compared | A copy that was not checked is not a copy |
| "Safe to format" is shown in exactly one place, after every check passes. Otherwise the app says do not format | The message is the whole point of the step |
| Never overwrite an existing file | A name clash is reported, not resolved by replacing |
| An interrupted copy resumes, and copying the same card twice makes no duplicates | Venues lose power and people repeat steps |
| A manifest is written with each batch | It is the record of what was copied and by whom |
| Full verification is the default | The CLI quick check is opt-in. Office card release requires full readback |

Where it runs: in the **desktop app** on the laptop the card is in, connected to the office server. A browser cannot read a card.

What changes from the MAM version: there is no child NAS, no transfer node and no replication. On the office network, the first copy goes to a NAS folder inside a media root, so the server can create the shoot from it; the laptop's user needs write access to that folder. The second copy goes to a different drive that the person chooses. Away from the office, both copies go to drives the person chooses, and the shoot is created once the files are on the NAS. Moving them there is the person's job; the app does not transfer files between sites. The command-line tool stays for scripted use.

Open in this section: where the two copies go by default, whether the folder layout `<event>/<shooter>/<batch>` is kept with the project as the event and the signed-in person as the shooter, and whether cards are ever copied away from the office.

## 8. The team server: what remains

The server works and its tests pass. This is what is left, most important first.

| Item | State |
|---|---|
| Push the two security commits (`580db50`, `607704a`) | Local only. Needs the owner's go-ahead |
| A late worker result is stored after its lease has lapsed | Open. Validate the lease, replace the analysis and settle the job in the same transaction |
| Session tokens are kept in clear text in `auth/sessions.json` | Fixed and verified on the Windows development server. Store digests, expire legacy plaintext sessions and persist logout across restart. |
| A path is checked, then used in a second step | Open. A folder swapped for a link in between is not caught |
| Behind a reverse proxy on the same machine, the per-address sign-in limit does nothing, and a loopback server with no media roots stays open | Open. Document or add a trusted-proxy setting |
| One clippy error in `crates/server/src/service.rs` (a duplicated attribute) | Open. It predates the security work |
| `skwad-server install` registers the service under the system account, which a NAS usually refuses | Open. Let `install` take a Windows user and password for the service, and say so in `doctor` when a media root cannot be read |
| A client checks a chosen folder by asking the server to list it, and listing is held to the media roots, so an export folder in output roots outside them is refused at the picker even though the export itself would be allowed | Open. When picking an export destination, check against the output roots |
| A self-made https certificate is not trusted by client PCs | Open. Document how to trust it on a client PC, or use a company certificate |
| The Premiere Pro panel works only on the machine that holds the library | Open. Decide whether clients need it (section 11) |
| Administrator and member are the only two levels | Accepted for an organiser. Project membership exists in the database |

**Sign-in.** The server keeps its own accounts file (`auth/credentials.json`, Argon2id hashes) with the hardening from the two security commits: no shared or default password, a one-time administrator password written beside the file on first start, and limits on wrong passwords per account and per network address. Sign-in through an outside identity service (SKWAD OS IAM) is **not part of this plan** and is not to be built now.

**Operations.** Somebody has to own the PostgreSQL server, its backups and a restore test. Tags, names and confirmations cannot be rebuilt from the media files.

## 9. First office release

Use the [implementation checklist](first-office-release-tasks.md) for task dependencies, blocker tests and the office rollout decision.

**Release scope, updated 11 December 2026.** Ship one packaged desktop workflow backed by the existing Windows team server and PostgreSQL. An editor can add a folder or card, name people, review matches, group files and export a project across shoots. The office pilot supplies the measurements for later capacity decisions. The gates below are open until exercised on the integrated build.

| Order | Deliverable | Evidence required before office rollout |
|---|---|---|
| 0. Integrate | Base the release on the team-server line. Bring over the desktop design and ingest crate. Include and verify the local hardening commits. | Build the installer and server from one revision on Windows. Run the integrated tests and clippy against disposable data, with all tests passing and clippy clean. The December merge trial found eight conflicts and did not build the result. |
| 1. Establish the office service | Assign an operator for the service account, certificate and backups. Configure HTTPS, explicit UNC media and output roots, and separate write access for the desktop ingest destination. Finish the session-token and path-confinement fixes in section 8. | A second desktop trusts the certificate and signs in. The service reads footage, the picker accepts the separate output share, export refuses missing output configuration, and the service cannot write into originals. Test under the installed service identity. |
| 2. Protect editor work | Make analysis replacement atomic and preserve confirmed corrections. Apply stale-write protection to conflicting edits of confirmed work. Inventory device-local projects before retiring the old interface. If any are in use, import them and reconcile project, shoot and group memberships with the editor. | Interrupt reanalysis and attempt two conflicting edits. Prior confirmations survive and the second editor sees the conflict. Restore PostgreSQL and required library files on a clean instance and reopen a project with its names and groups. |
| 3. Prove the five-step workflow | Deliver one project-first interface and one export across shoots. Confirm production rights and retention decisions before enabling face recognition. Manual sorting remains available. | An editor adds real NAS footage, reviews a match and exports one player across five shoots in one action. Open actual exported files in the editor on each supported platform. Use copy export on clients where shortcuts fail. Record elapsed review time and corrections. |
| 4. Prove card release | The desktop copies to two independent storage destinations and uses full verification for the office release signal. Identify known same-device paths and configure an operator-verified pair when NAS backing storage is opaque. | Sibling folders on one disk, two aliases of one destination, a missing copy and same-size corruption all withhold **Safe to format**. Interrupt and resume a valid copy, verify both destinations and retry shoot creation without duplicating it. |
| Conditional. Enable AI workers | Start with server analysis where it meets the office processing window. Before enabling a worker configuration, implement lease-fenced result commits and pressure-triggered layer offloading for its advertised models. | Reassign a lease during a write and prove the stale worker cannot change results. Force memory pressure on each supported worker profile and pass the offload and recovery tests in the architecture. |

Steps 3 and 4 can proceed in parallel after the shared project and NAS contracts are defined. Rollout requires both editor workflows. Worker acceptance applies whenever workers are needed, including a first installation whose server depends on a worker for recognition.

**Deferred.** Revisit a larger worker fleet or Linux hosting when measured office throughput warrants it. Revisit nested collections, remote Premiere integration and additional catalogue signing or exchange when an editor identifies a blocked handoff. Video intelligence, vector search, training and hardware purchases require a separate measured use case. Section 5 retains the superseded MAM scope. The [office architecture and transfer evaluation](architecture/SKWAD-Consolidated-Architecture-Video-Intelligence-corrected.md#first-office-release-architecture) defines the runtime boundaries and benchmark.

## 10. Rules for whoever builds this

- Treat the owner decisions at the top as fixed.
- Build nothing from section 5. Ask first.
- Original media is read only. Do not add anything that moves, renames or deletes source files.
- Keep people's work: confirmed faces, names, groups, ratings and notes survive every change.
- Never run tests against a real library or a real PostgreSQL. Use a temporary folder and a throwaway database, and set `SKWAD_TEST_DATABASE_URL` every time: the branch's test default points at the local superuser.
- Nothing may depend on a fixed port.
- Check interface changes with screenshots before and after, at desktop and phone width.
- Flag a missing requirement. Do not invent one.

## 11. Open decisions

1. Who looks after the server PC: its PostgreSQL backups and restore test, the https certificate, and the Windows user the service runs as.
2. The server PC's hardware, and whether it has a GPU or relies on worker machines for recognition.
3. Which existing hand-picked or nested collections need migration, and how will their owners validate them?
4. Default places for the two card copies, the folder layout, and whether cards are ever copied away from the office (section 7).
5. Whether the desktop app should also stop accepting the old shared password on credential files written by older builds. Today only the server locks those accounts.
6. Model licence and face-data retention (section 5).
7. Whether the `.skwad` catalogue exchange is still needed once a team shares one server.
8. Whether editors need the Premiere Pro panel on their own PCs, which would need the panel's bridge to work through the server (section 4.3).

## 12. What this document is based on

- The code on `V2.1` and `version-1.1`, read and tested on 28 and 29 November 2026.
- A security audit of `version-1.1` with one finding reproduced on a running server, and the fixes re-tested against servers built from the fixed code.
- A comparison of the two interfaces from the code and a sample-data preview, reviewed by Jev and Laya.

Not done: no real users were observed or timed, the single interface is a proposal, the desktop app was not built from `version-1.1`, and nothing was tried on macOS or Linux.
