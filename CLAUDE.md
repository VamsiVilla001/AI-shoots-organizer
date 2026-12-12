# SKWAD Media Organiser: notes for Claude

A Tauri desktop app that sorts esports photo and video shoots by player, using face
recognition that runs on the user's own computer. Rust workspace plus a React frontend.
Orientation: [README.md](README.md), [docs/development.md](docs/development.md) and
[docs/current-application.md](docs/current-application.md).

```
apps/desktop/        Tauri app: React frontend (src/) + Rust backend (src-tauri/)
crates/              database, media-core, face-detection, face-recognition, clustering,
                     video-analysis, export-engine, catalogue (encrypted .skwad packages)
services/backend/    axum service that signs and rewraps catalogue packages
packages/shared-types/  TypeScript mirrors of the IPC types
```

## Commands

- `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` must
  both pass before anything is called done.
- `npm run web:build` typechecks and builds the frontend (`@skwad/desktop`).
- `npm run dev` runs the app in development (a debug build; use `npm run build` for real speed).
- App data lives in `%APPDATA%\com.skwad.mediaorganiser`. Never test against it: use a copy
  or a temp directory.

## How to work on this code (Karpathy guidelines)

Four rules, from Andrej Karpathy's notes on how language models go wrong when they
write code. They sit on top of the Jev and Laya rules below and the commands above.

1. **Think before coding.** State what you are assuming. If a request has two readings,
   or the code contradicts what was asked, say so and ask before building. Do not pick
   quietly. Say what you would trade away, and push back when a simpler way exists.
2. **Simplicity first.** Write the least code that does what was asked. No feature,
   option, abstraction or error path nobody asked for. If 50 lines would do, do not write
   200. Do not build anything in the plan's "Out of scope" section.
3. **Surgical changes.** Touch only what the request needs. Match the style around it.
   Do not tidy, reformat or rename neighbouring code, and do not "improve" things that
   are not broken. Clean up only the mess your own change made. If you notice something
   else, mention it and leave it.
4. **Goal-driven execution.** Turn each request into a check that can pass or fail
   (a test that fails first, a command that returns a number, a screenshot that matches),
   then loop until it passes. Report what you ran and what it returned. "Done" means
   `cargo test --workspace` and clippy pass, not that the code looks right.

How they apply here:

- **Unclear or contradictory request:** ask once, with the two readings, before writing.
  Docs and the server folder are not the app: when the user says "do not change the app",
  edit only what was named.
- **Before changing code**, find who depends on it with CodeGraph (below) and read the
  blast radius it prints. Fix what is asked, not the callers' style.
- **Findings from a review** (a bug in `version-1.1`, a missing test) go in the report or
  the docs. Do not fix them in the same change unless asked.

## CodeGraph

The repository is indexed (`.codegraph/`, 133 files, kept out of git by its own
`.gitignore`). Use it before `grep` or reading files to find code:

- MCP tool `codegraph_explore`, or `codegraph explore "<symbols or question>"` in a shell.
  It prints the symbols' source, the call paths between them and the callers to check.
- `codegraph sync` brings the index up to date after edits; `codegraph status` shows it.
  Rebuild with `codegraph index` if results look stale.
- The index covers this checkout only. `version-1.1` (`D:\audit-v11\src`) is a separate
  worktree with its own index (200 files, kept out of git the same way). To query it,
  pass `projectPath` to `codegraph_explore`, or run `codegraph explore` from that folder.

## No port clashes

Several applications run on this computer at the same time, so nothing this project starts
may depend on a fixed port number.

- Tools and tests ask the operating system for a free port (bind port 0, or pick one and
  retry), then record where they ended up. Laya does this: `scripts/laya-start.ps1`
  writes the port to `.data/jev/laya/laya.json` and `tools/jev/ask.js` reads it.
- Never hard-code a port in a script, a test or a tool.
- Known exceptions, both inherent to the framework and not new code:
  - The dev server is pinned to **1420** (`strictPort` in `apps/desktop/vite.config.ts`
    and `devUrl` in `tauri.conf.json`), so two `npm run dev` copies, or another app on
    1420, will clash. Release builds serve embedded assets and use no port.
  - The backend binds `127.0.0.1:8787` unless `SKWAD_BACKEND_BIND` says otherwise.

## The plan: a media organiser, not a MAM

The current plan is [docs/SKWAD-Media-Organiser-Handoff-rev3.md](docs/SKWAD-Media-Organiser-Handoff-rev3.md).
It replaces the centralised MAM plan (`SKWAD-MAM-V3-Architecture-Handoff-rev2.md`, kept as a
record). Build nothing from its "Out of scope" section without asking first.

- **Deployment:** `skwad-server` on its own server PC, footage on a NAS on the same office
  network, and every person uses the **desktop app** pointed at the server's https address.
  There is no browser client.
- **Sign-in** uses the app's own accounts file (`auth/credentials.json`, Argon2id). Sign-in
  through SKWAD OS IAM is **not planned now**; do not build it. The earlier IAM plan
  (`C:\Users\CG\.claude\plans\bright-bubbling-quail.md`) is on hold.
- Never read, copy or reuse SKWAD Wall's secrets, `iam_key.txt`, `iam-app.json` or its
  configuration.
- The security fixes for the team server are local commits on `version-1.1` in the worktree
  at `D:\audit-v11\src`. Its tests need `SKWAD_TEST_DATABASE_URL` set every time: the
  default points at the local PostgreSQL superuser.

## Jev and Laya are required

The user wants Jev and Laya used at every step of this app's work: reviewing flows, writing
code, optimising the UI and optimising workflows. That means the whole Jev model, not only
`jg` code search. This project runs **its own Laya**, separate from SKWAD Wall's.

- **Jev** is TypeSafe's System One model (`jev-latest`), in the cloud.
- **Laya** is a local, CPU-only model (`english`), started by `scripts/laya-start.ps1` on a
  free port.

Both are evaluators, not chat models. You give them facts (`state`) and named questions,
and they answer with probabilities:

| Type | Asks | Answer |
|---|---|---|
| `noul` | a yes/no question or statement, optional `criteria` `{"true": ..., "false": ...}` | P(yes) |
| `choice` | which of your named options applies | the option, plus a probability for each |
| `score` | a rating on an ordered rubric, worst level first | the expected level, plus a probability for each |
| `box` | where something is in a screenshot | its edges, from 0 to 1 (Jev only) |

### Tools

- `jg "<how/where/why question>" .` finds code with Jev's help. Start code discovery with it
  before broad text searches.
- `node tools/jev/ask.js .data/jev/<name>.json [--jev | --laya]` asks both, prints a verdict
  per question and saves `<name>.answers.json`. Jev decides and Laya gives a second opinion;
  Laya stands in only if Jev is down. The flags mean:
  - `UNSURE`: a weak answer.
  - `SPLIT`: Laya confidently disagrees.
  - `FALLBACK`: Jev was down, so Laya answered.
  - `ASK USER`: no reviewer answer could be trusted.
- `node tools/jev/ask.js tools/jev/controls.json` re-measures both reviewers on 15
  known-answer questions about this app. Run it after changing Laya, or when a reviewer
  seems off. Add a control whenever you verify a new fact that is easy to get wrong.

Keep requests, screenshots and answers in `.data/jev/`. It is git-ignored.

### When to use them

Each of these is part of the task, not an extra.

1. **Flow review.** Before changing a flow, write it as steps taken from the code (routes,
   checks, UI states, what each step needs from the step before). Ask one question per rule.
   For a design that is not built yet, say so in `state` and list the rules it must satisfy.
2. **Writing code.** Before writing, find where the behaviour lives with `jg`. Before
   calling it done, give Jev the facts: what changed, which checks apply, which tests ran and
   what they returned. Ask, one rule per question, whether it does what was asked. Ask about
   new risk with a `choice` question and about readiness with a `score` question.
   `cargo test` and clippy must still pass. Jev's answers never replace tests.
3. **UI.** Screenshot each state you change, before and after, at desktop and phone width,
   and ask the same questions of both (clarity `score`, main action `choice`, confusion
   `noul`, where things are `box`). Keep the change only if the after version scores better.
   `node tools/jev/shot.js <url|file://path> <out.png>` takes the screenshots (see its header;
   `--eval` scrolls or clicks first). Static pages such as `docs/architecture/index.html` work
   as they are. The app itself only renders with its Tauri backend, so a browser needs a
   stand-in for `invoke` first.
4. **Workflow.** Measure the task as steps, clicks, fields and waits. Give Jev those numbers
   for each option and have it pick one (`choice`) and score each (`score`).

### Asking well

- **Give facts, not plans.** Use what the code says and what you measured. A plan can read
  right while the build is wrong.
- **Ask one rule per question.** "Does it satisfy every rule?" scores far lower than the
  same rules asked one at a time.
- **Add at least one control per request.** A control is a question whose answer is known,
  with `"expect": "yes"`, `"no"`, a choice label or a score level. `ask.js` stops trusting a
  reviewer for the rest of a request once it misses a control.
- **Answers never override tests, measurements or the user.** Tell the user what Jev and
  Laya said, with the numbers, especially when they are UNSURE, SPLIT or disagree with the
  evidence. Treat a verdict as input to check, not a conclusion.
- **Measured on 17 Nov 2026** with the 14 controls in `tools/jev/controls.json`: Jev 14/14,
  Laya 10/14. Laya was confidently wrong on two, so it is a second opinion only. In the IAM
  review it got 1 of 4 controls and was not trusted.
- **Cost:** Jev bills input tokens. A small text request is about 400 tokens.

### Setup

- **Jev key:** `D:\Project KK\secrets\jev.txt`. `JEV_KEY_FILE` points at another file. Never
  print or copy the key, and never commit it. `jg doctor` checks the connection.
- **Laya:** `powershell -ExecutionPolicy Bypass -File scripts/laya-start.ps1` starts it on a
  free port (a second call just reports it is running); add `-Stop` to stop it. The runtime
  and weights live outside this repository (`LAYA_HOME` overrides the default location). If
  Laya cannot run, say so and carry on with Jev.
