# User journeys and acceptance tests

`npm run test:e2e` (in `apps/desktop`) drives the installed Chrome or Edge with real mouse, keyboard and touch input against the sample workspace. 40 tests, about 30 seconds, no fixed port, nothing to install.

| Journey | Way back and exceptions | Tests |
| --- | --- | --- |
| Look through a filtered list, open a photo, move to the next | Close keeps filters, selection, scroll and focus; a failed photo can be retried or skipped | T01, T02 |
| Folder → groups → person → photo → its folder | Back and Forward step through each | T03 |
| Follow a pasted link | Sign-in continues to it; a missing target offers a way on | T04, T06, T07 |
| Search and filter | No history entry per keystroke | T05 |
| Edit profile or name a face, then navigate away | Asked before losing edits; drafts wait | T08 |
| Work through a long folder | Page, selection and position return | T09 |
| Keyboard only | Focus stays in the preview, returns after | T10 |
| Phone, small window, wide screen | Nothing spills sideways | T11 |
| Open and close many times | No extra history, no errors | T12 |
| Arrow keys in the preview | ← → change file; ↑ ↓ go through a video's frames, then on to the next file; a name being typed keeps the keys | `preview.e2e.mjs` |
| Who is in a video | Recognised people are green and named, in the frames and in the list; unknown ones are grey and dashed | `preview.e2e.mjs`, last |
| Rate and flag files | Keys as before | T13 |
| Find a destination | Recent first | T14 |
| Name, merge, rate and sweep by hand | Asked before anything is lost; Enter never confirms a deletion | `interactive.e2e.mjs` |
| Load, start, wait, name | A folder stays on each stage as finished | `interactive.e2e.mjs`, real server |

T13 covers rating keys only; other compatibility is covered by type checking, unit tests and the real-server run.

## The same journey on a real server

`tests/e2e/real-server.mjs` signs in, adds a folder of 141 photos (one deliberately corrupt), starts it and browses it. It needs a folder holding `run.json` (`{"web": port}`), `library/` (with `models/`) and `photos/Day 1/`, with `skwad-server` running on that port, `SKWAD_SERVER_WEB_DIR` pointing at a copy of `apps/desktop/dist`, and a throwaway database. Run with `ingest`, wait for processing, then `browse`. Result on 22 Dec 2026: all steps passed, no page errors.
