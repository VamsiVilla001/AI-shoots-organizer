# Navigation and UX work: progress

Spec: `D:\Downloads_Chrome\UI_UX_and_Module_Routing_Claude_Handoff.md`. Worktree `office-release-ui`, branch `V3`. Pilot app updated 24 Dec 2026 09:41 with the second opinion below (database version 10); previous files in `D:\SKWAD Media Organiser - Claude files\backups\2026-12-24-before-second-opinion`.

## Second opinion on suggested names, 24 Dec 2026

After recognition, each suggested name is put to Jev with the face and one confirmed face of that player (`crates/app-core/src/second_opinion.rs`, job `secondOpinion`, needs `JEV_KEY_FILE`; the pilot's `Start HTTPS server.ps1` sets it). Advice only: a doubted match reads "Check this one" and "Confirm All" leaves it out. Checks: 676 Rust tests (8 ignored), clippy, 41 end-to-end, 11 unit, type check, and one real request from the app code with a drawn face. Not yet seen: a real folder processed in the installed app. Jev was weak at telling different people apart in a small test, so compare its marks with what gets confirmed before giving it more say.

## Resume here

1. `git status`, `git diff --stat`.
2. `cd apps/desktop; npm run test; npm run test:e2e; npx tsc --noEmit`.
3. Rust: set `SKWAD_TEST_DATABASE_URL` to a throwaway PostgreSQL first (never the default).
4. Open items are at the end of `UX_AUDIT.md`.

## Phases

| Phase | Status | Evidence |
| --- | --- | --- |
| Discover, baseline | done; baseline screenshots only of the committed build, taken late | `MODULE_MAP.md`, flowcharts |
| Prioritise | done | `UX_AUDIT.md` |
| Preview journey | done | T01, T02, T04, T10, T12 |
| Shared UI | done | screenshots in `.data/e2e` |
| Navigation | done | T03 to T08, T14 |
| Every module | done, except the items marked U in the module map | routes test |
| Refine, measure | partly: layout and keyboard yes; timing and accessibility audit no | T11 |
| Regress | done | 11 unit, 22 end-to-end, real-server journey, 664 Rust tests (8 ignored), clippy clean |
| Reconcile | done | this folder |

## Interactive pass, 23 Dec 2026

Source before it: `D:\SKWAD Media Organiser - Claude files\backups\2026-12-23-source-before-interactive-ui`.
Styles are in `apps/desktop/src/interactive.css`, loaded last. Checks: 40 end-to-end, 11 unit, type check, and the journey plus the stage flow on a real server.

| Area | What it does now |
| --- | --- |
| Stages | One flow with live progress. A folder stays on Loaded and Processing as a finished row, and a notice says when it is ready |
| Name faces | Large face, picker with faces, next person by itself, one by one, "Not someone to name" |
| Groups | Cards that flip through photos under the pointer; drag one onto another, or select two, to merge. A merge keeps both teams and notes. People are listed folder by folder, the open folder first |
| Preview | People panel linked to the boxes, name field already open, filmstrip, stars, details |
| Files | Tile size, stars on the tile, facts on hover, selection bar always in reach |
| Everywhere | In-app confirmations, faces in search, `?` for shortcuts, controls that do not move as a page loads |

Screens for review: `node --experimental-strip-types tests/e2e/gallery.mjs <prefix> [screens|states|light|phone]`.
