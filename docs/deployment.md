# Deployment

How to get this app onto other people's machines — a Mac Studio, an edit-bay
PC, a colleague's laptop.

Two installers come out of a release:

| Platform | Artefact | Built where |
| --- | --- | --- |
| macOS 11+, Apple Silicon (Mac Studio, M-series) | `SKWAD Media Organiser_<version>_aarch64.dmg` | a Mac, or a `macos-14` CI runner |
| Windows 10/11 x64 | `SKWAD Media Organiser_<version>_x64-setup.exe` | Windows, or a `windows-latest` CI runner |

**A macOS app cannot be built on Windows.** It needs Apple's toolchain and
`codesign`. Use CI (path A) or the Mac itself (path B) — there is no
cross-compile shortcut.

## What ships inside, and what does not

- **PostgreSQL** — never. This is the one genuinely new prerequisite: the index
  moved out of an embedded `media.db` and into a real server, so a machine needs
  one reachable before the app can open a library at all. It is not bundled:
  the installers are per-user and unsigned-driver-free, while a database server
  wants a service account, a data directory and an upgrade path of its own —
  shipping one inside an app bundle is how you end up with an un-upgradable
  database nobody can back up.
  - **A single edit bay:** install PostgreSQL 17 on that machine and run
    `npm run db:setup`. The app talks to `localhost` and nothing changes for
    the editor.
  - **A studio:** one server everyone connects to, which is what makes a shared
    library work properly for the first time — see [one library, shared across
    the network](shared-library.md).
  - The server must have **ICU collation support** (every mainstream build
    does). The schema's `nocase` collation is built on it, and without it the
    first migration fails rather than silently sorting differently.
- **The frontend, the desktop binary, and `skwad-server`** — always. The desktop
  app opens the library itself; the server is shipped beside it (under `server/`
  in the install folder) for the one machine in a studio that will run it as a
  service. `npm run build` and `npm run build:models` build and stage it
  (`npm run stage:server` on its own).
- **The face models** (~191 MB) — only from `npm run build:models`, which adds
  the `src-tauri/tauri.models.conf.json` overlay. That puts them in
  `bundle.resources`, and `models::seed_from_bundle` installs them into
  `<library folder>/models/` on the first launch that finds them missing.

  | build | installer | first launch |
  | --- | --- | --- |
  | `npm run build` | ~11 MB | needs models fetched per machine |
  | `npm run build:models` | ~177 MB | self-contained |

  It stays an overlay rather than the default for two reasons: the models are
  gitignored, so a glob matching nothing would make an ordinary `npm run build`
  fail on any machine that has not fetched them; and most builds do not want to
  move 191 MB. The release workflow exposes it as the `with_models` input.

  Seeding is conservative. A model already present at the right size is left
  alone — someone may have put their own there deliberately. One present at the
  *wrong* size is replaced, because that is what a copy interrupted by a crash
  or a full disk looks like, and ONNX Runtime's failure on a truncated model
  does not read as a storage problem. The copy goes to a `.partial` beside the
  target and is renamed into place, so an interrupted run never leaves a
  half-written model where `ModelRegistry` would find it. It runs on its own
  thread: nothing needs a model that early, and blocking would hold the window
  back on exactly the launch where someone is deciding whether the app works.

  Without models the app still runs — indexing, sorting into groups and
  exporting need none at all — and Settings explains what to fetch.
- **FFmpeg** — never bundled (size, and its licence terms). Needed for videos,
  HEIC and camera raw; JPEG/PNG shoots work without it. `brew install ffmpeg`
  on macOS, `winget install Gyan.FFmpeg` on Windows, or point
  **Settings → FFmpeg directory** at a copy.
- **GPU acceleration** — the providers are compiled in by target (CoreML on
  macOS, DirectML on Windows), and ONNX Runtime falls back to CPU whenever one
  cannot start, so nothing here can break an install. On macOS CoreML is part
  of the OS and needs nothing. On **Windows** it does need one file: Windows
  ships `DirectML.dll` 1.0 in System32, while ONNX Runtime wants the 1.15
  redistributable it downloads at build time. Stage that DLL beside the
  executable when packaging (it is in the ONNX Runtime download cache); a build
  without it runs on CPU — the README's measurements put that at roughly 2.6x
  slower detection and 7.9x slower embedding. **Settings → Acceleration** shows
  what actually started, which is the quickest way to check a fresh install.
- **The Premiere Pro panel** — always, as a `.ccx` inside the bundle.
  `npm run package:premiere-panel` builds it and `npm run build` runs that
  first, so a release cannot accidentally ship without it. See below.

## The catalogue backend as a Windows service

`skwad-backend` signs and rewraps `.skwad` packages and holds the organisation
signing key. It is not on the app's critical path — the desktop app only calls
it when someone publishes or loads a catalogue — but it has to be up at that
moment, and it is the one component that genuinely wants to outlive a login
session. It registers itself:

```powershell
# In an elevated terminal. Copy the release binary somewhere stable first —
# a service running out of target\ breaks on the next `cargo clean`.
mkdir "C:\Program Files\SKWAD"
copy target\release\skwad-backend.exe "C:\Program Files\SKWAD\"
& "C:\Program Files\SKWAD\skwad-backend.exe" install
& "C:\Program Files\SKWAD\skwad-backend.exe" start
```

`install` does four things, together, because doing them separately is how the
signing key ends up world-readable:

1. Generates a signing keypair, a wrapping keypair and an auth token — **unless
   `C:\ProgramData\SKWAD\backend.env` already exists**, which it never
   overwrites. Replacing that file invalidates every catalogue already
   published under the old key, so rotating is a deliberate act: delete the
   file yourself first.
2. Writes them to that file and strips its inherited permissions, leaving read
   access to SYSTEM, Administrators and the service account only. `%PROGRAMDATA%`
   grants Users write by default, so without this step any account on the
   machine could read — or replace — the signing key.
3. Creates `C:\ProgramData\SKWAD\logs` and grants the service account write. A
   service has no console, so this file is the only place its output goes;
   it rolls daily.
4. Registers `SkwadBackend`, automatic start, running as
   `NT AUTHORITY\LocalService` — it reads one config, writes a log and listens
   on loopback, so it needs none of the authority `LocalSystem` would give it.

`skwad-backend status` reports whether it is installed, whether it is running,
and **which secrets actually resolve** — a half-filled config starts the service
and then fails, which otherwise shows up only as a service that will not stay
running. `uninstall` stops and deregisters it, and deliberately leaves the
signing key in place.

The binary is a real service, not a console app registered with `sc create`: it
connects to the Service Control Manager, registers a control handler and reports
`Running` only once the socket is accepting. That is what makes `Stop` return in
milliseconds instead of hanging for thirty seconds and being force-killed, and
what lets a dependent service order itself after it. The same binary still runs
in the foreground when a person starts it — it asks the SCM to dispatch and
falls back when told there is no service controller, so nothing about developing
against it changes.

On macOS and Linux there is no `install`: the binary is an ordinary foreground
process and launchd or systemd owns its lifecycle. It reads the same
`/etc/skwad/backend.env`.

## The Premiere Pro panel installs itself

Editors do not install a plugin. The app carries the panel and installs it on
first launch through Adobe's own installer agent, which ships with the Creative
Cloud desktop app — so a machine that can run Premiere can already install the
panel. Install SKWAD, open Premiere, and it is under **Window → Extensions →
SKWAD Collections**. No UXP Developer Tool, no developer mode, no Creative
Cloud Marketplace listing.

This is a per-user install, which is why it runs from the app rather than from
the installer: the Windows bundle is `perMachine` and runs elevated, so an NSIS
hook would install the panel into the administrator's profile instead of the
editor's. Running at launch puts it in the right profile by construction, and
covers macOS with the same code path. The details are in
[`apps/desktop/src-tauri/src/premiere_plugin.rs`](../apps/desktop/src-tauri/src/premiere_plugin.rs).

Nothing about it can fail an install or a launch — a machine with no Creative
Cloud or no Premiere logs a line and carries on. **Settings → Premiere Pro
panel** reports the state and offers a retry, which is where to look first if
an editor says the panel is missing.

Two things worth knowing before a wide rollout:

- **The package is unsigned.** Adobe's agent is the sanctioned route for
  internally distributed plugins, so this is the expected case rather than a
  workaround — but whether a given Creative Cloud version accepts an unsigned
  package silently has moved across releases. Check one machine before
  rolling out: install, open Premiere, look for the panel. If it is refused,
  sign the package once with the UXP Developer Tool's **Package** command and
  stage it with `node scripts/package-premiere-panel.mjs --from <signed.ccx>`;
  nothing else changes.
- **Updates ride along with the app.** The panel's own manifest version decides
  whether an installed copy is stale, so bumping it in
  `apps/premiere-panel/manifest.json` is what makes existing installs upgrade
  on next launch. Change the panel without bumping it and editors keep the old
  one.

## Path A — CI builds every installer (recommended)

`.github/workflows/release.yml` builds two installers on GitHub's machines —
macOS Apple Silicon `.dmg` and Windows `.exe` — with the server and the face
models inside, and attaches them to a release. No Mac is needed: the `.dmg`
is built on GitHub's `macos-14` runner.

Intel Macs are not built. ONNX Runtime's Rust bindings ship no prebuilt
library for `x86_64-apple-darwin` (Apple Silicon, Windows and Linux only), so
an Intel `.dmg` would mean compiling ONNX Runtime from source on every run and
bundling the result. Apple stopped selling Intel Macs in 2020; one that
turns up can still use a SKWAD server through its web browser.

```bash
# a beta goes out at once as a pre-release named after the tag:
git tag beta-v1.0.1
git push origin beta-v1.0.1

# a numbered release lands as a DRAFT for a last look before publishing:
git tag v1.0.0
git push origin v1.0.0
```

Watch it under the repository's **Actions** tab (two jobs, 15–25 minutes on
a cold cache). Running the workflow by hand from that tab builds the same
two as run artefacts; give it a tag name in the **release_tag** box to attach
them to that tag's release instead — how to add the `.dmg` to a release that
was made by hand.

To re-release the same tag after a fix, move the tag and push it again:

```bash
git tag -f beta-v1.0.0 && git push -f origin beta-v1.0.0
```

The assets are named `SKWAD-Media-Organiser-<tag>-<platform>`, so a re-run
replaces them rather than adding duplicates. Signing is optional: set the
`APPLE_*` repository secrets described under [Signing](#signing) and the Mac
builds are signed and notarised; without them, first launch on a Mac is
right-click → Open.

## Path B — build on the Mac Studio itself

Prerequisites: Xcode Command Line Tools (`xcode-select --install`), Rust
(`rustup`), Node 20+, and FFmpeg if videos are in scope.

```bash
git clone https://github.com/VamsiVilla001/AI-shoots-organizer.git
cd AI-shoots-organizer
bash scripts/build-macos.sh
```

The script checks the prerequisites, fetches the models, bundles them if they
are present, builds for `aarch64-apple-darwin`, and prints where the `.dmg`
landed (`target/aarch64-apple-darwin/release/bundle/dmg/`). Expect 10–20
minutes on a cold build — ONNX Runtime and the webview crates dominate.

## Path C — Windows installer by hand

```bash
powershell -ExecutionPolicy Bypass -File scripts/fetch-models.ps1
npm run build:models
```

`build:models` packages the Premiere panel, builds and stages `skwad-server`,
then builds the desktop with the models overlay. **Close the app first** — a
running copy holds the binary, and the build cannot overwrite a file that is in
use. The installer lands in `target/release/bundle/nsis/`; the bulk of it is
the two models. It installs:

```
skwad-desktop.exe                the application
server/skwad-server.exe          the server, for the machine that runs one
models/det_10g.onnx
models/w600k_r50.onnx
resources/premiere-panel/…
```

`npm run tauri:build -w @skwad/desktop` on its own produces a ~32 MB installer
with none of those extras — fine for someone who will fetch models themselves.

The DLL is staged into `dist-resources/` rather than referenced inside
`target/`: the bundler cannot read a file cargo is still writing, which fails
the build with "used by another process".

The overlay is deliberately *not* called `tauri.windows.conf.json`. Tauri
auto-merges `tauri.<platform>.conf.json` on that platform, so that name would
pull the resource into every development build as well — including `npm run
dev`, where copying over the symlinked DLL that a running app has loaded fails
the build outright.

The NSIS installer is configured `perMachine`, so it asks for administrator
rights and installs for everyone on the machine. Switch
`bundle.windows.nsis.installMode` to `currentUser` if handing it to people who
cannot elevate.

> `cargo build --release` is **not** a production build. Tauri decides
> dev-versus-production from the `custom-protocol` cargo feature, which only
> the Tauri CLI sets — a plain cargo release build opens a window pointing at
> `localhost:1420` and shows "can't reach this page". Always build through
> `npm run tauri:build`.

## Signing

Unsigned builds work, but the first launch is hostile to the person receiving
them. This is the difference between "double-click it" and "no, really, it's
fine, right-click instead".

### macOS

Without a Developer ID, Gatekeeper does not trust the app. The CI build is
**ad-hoc signed** (`APPLE_SIGNING_IDENTITY=-`, set by the workflow when no
certificate secret exists), which is a valid but untrusted signature. That
distinction matters: an app with *no* signature is reported by macOS 14 and
15 as "damaged and can't be opened", a dead end, while an ad-hoc signed one
gets the ordinary prompt. The recipient then needs one of:

- macOS 15: on the *Apple could not verify…* dialog click **Done**, then
  *System Settings → Privacy & Security*, scroll to *Security*, **Open Anyway**;
- macOS 13/14: right-click the app in Applications → **Open** → **Open**;
- any version, if it still says *damaged* (for example a build made by hand
  without the identity): `xattr -cr "/Applications/SKWAD Media Organiser.app"`
  in Terminal, then open it again. The app must be in Applications first; the
  mounted `.dmg` is read-only.

To sign and notarise properly you need the Apple Developer Program ($99/yr), a
**Developer ID Application** certificate, and an app-specific password. Tauri
reads these from the environment, locally or as CI secrets:

| Variable | What it is |
| --- | --- |
| `APPLE_CERTIFICATE` | the `.p12` certificate, base64-encoded |
| `APPLE_CERTIFICATE_PASSWORD` | its export password |
| `APPLE_SIGNING_IDENTITY` | e.g. `Developer ID Application: Your Name (TEAMID)` |
| `APPLE_ID` | the Apple ID email used for notarisation |
| `APPLE_PASSWORD` | an app-specific password for that Apple ID |
| `APPLE_TEAM_ID` | the 10-character team id |

The workflow already passes all six through, so adding them as repository
secrets is enough — no workflow edit needed.

### Windows

Unsigned installers trigger SmartScreen ("unrecognised app"), which the user
can click past via **More info → Run anyway**. Removing that warning needs a
code-signing certificate (an OV certificate warms up reputation slowly; Azure
Trusted Signing is the cheaper modern route). Configure it under
`bundle.windows.signCommand` in `tauri.conf.json` when you have one.

## Handing the installer out from your own Apache server

The team installs from an Apache server on the office network instead of a
shared drive or a chat attachment. Apache only ever serves the **installer
file**: SKWAD is a desktop application whose UI talks to its Rust backend over
Tauri IPC, not HTTP, so there is nothing here to host as a website — a browser
build would render and then fail on every action.

**Apache must not host the shared library.** The index is a PostgreSQL database
— machines share it by connecting to the server, not by reaching a file over
WebDAV or HTTP. Point each machine at the server in **Settings → Library
database**, or write `database.json` into the library folder; see [one library,
shared across the network](shared-library.md).

### Publish a build

```powershell
npm run build   # produces target\release\bundle\nsis\*.exe

powershell -ExecutionPolicy Bypass -File scripts\publish-installer.ps1 `
  -Destination "C:\Apache24\htdocs\skwad" `
  -LibraryPath "\\STUDIO-PC\skwad-library"
```

The script copies the newest installer into the document root, writes a
`.sha256` beside it, keeps the last three builds (`-Keep`) and regenerates
`index.html`: a download page listing each build with its size and checksum,
the post-install steps, and the shared library path to enter. Send the team the
URL once — the same URL serves every future build.

### The virtual host

```apache
# httpd.conf: mod_headers and mod_authz_host must be loaded.
<VirtualHost *:80>
    ServerName skwad.local
    DocumentRoot "C:/Apache24/htdocs/skwad"

    <Directory "C:/Apache24/htdocs/skwad">
        Options -Indexes +FollowSymLinks
        AllowOverride None
        # Office network only — never expose the installer to the internet.
        Require ip 192.168.0.0/16
    </Directory>

    # Browsers must download the installer, not try to display it.
    AddType application/octet-stream .exe .dmg
    <FilesMatch "\.(exe|dmg)$">
        Header set Content-Disposition "attachment"
        Header set Cache-Control "public, max-age=0, must-revalidate"
    </FilesMatch>

    ErrorLog "logs/skwad-error.log"
    CustomLog "logs/skwad-access.log" common
</VirtualHost>
```

Adjust `Require ip` to your subnet. `must-revalidate` matters: without it a
workstation that downloaded the previous build can be served it again from
cache.

Add `skwad.local` to your DNS, or tell people the server's IP
(`http://192.168.1.10/`). On the Apache machine, allow port 80 through the
Windows firewall for the private network profile only.

### There is no auto-update

A new version is a new installer: publish it, tell the team, they download and
run it over the top. The library, settings and accounts live outside the
install folder, so nothing is lost. If that gets tedious, see [updating an
installed copy](#updating-an-installed-copy) for what an updater would need.

## What the recipient should know

- **Nothing is uploaded.** Everything runs locally; the source folder is only
  ever read from.
- **Their data lives in** `~/Library/Application Support/com.skwad.mediaorganiser`
  (macOS) or `%APPDATA%\com.skwad.mediaorganiser` (Windows): the index, the
  thumbnails, the models. Deleting it loses the sorting, never the footage.
- **NAS shoots need the share mounted** before the folder picker can see it —
  Finder → Go → Connect to Server on macOS, a mapped drive or UNC path on
  Windows. The app needs read on the source and write on the destination.
- **First launch of a large shoot indexes in the background.** Sorting into
  groups works while it does.

## Updating an installed copy

There is no auto-updater configured: a new version means a new installer.
Reinstalling keeps the database, since it lives in the app data folder rather
than beside the app.

If updates get frequent enough to be annoying, Tauri's updater plugin can be
added — it needs a signing key pair, `createUpdaterArtifacts` turned on, and a
static JSON endpoint (GitHub Releases is fine). Worth it once other people
depend on the app; unnecessary while it is one or two editors.

## One server, many clients

A studio no longer has to point every machine at the same PostgreSQL. One
machine — the one with the library folder, the GPU and the database — runs
`skwad-server`; every other machine is a *client* that holds nothing but the
server's address. Clients sign in with their usual account, see the same
library, and can lend their own GPU back to the server. The design is in
[server-client-architecture.md](server-client-architecture.md); this section is
the operator's view.

### The server

1. Install PostgreSQL and run `npm run db:setup` on the server machine, as for
   a single edit bay.
2. Put the settings in `%PROGRAMDATA%\SKWAD\server.env` (or pass flags):

   | Key | Meaning |
   | --- | --- |
   | `SKWAD_SERVER_BIND` | `0.0.0.0:8420` to listen on the LAN |
   | `SKWAD_SERVER_LIBRARY` | the library folder (models, auth, caches) |
   | `SKWAD_DATABASE_URL` | `postgres://user:pass@host:5432/skwad` |
   | `SKWAD_SERVER_MEDIA_ROOTS` | **required when `SKWAD_SERVER_BIND` is not loopback.** The folders clients may read from: the folder browser and every command that reads a folder or file a client names (a shoot's source, reference photos, a roster file, a catalogue's library) are confined to them. A share a client offers as `\\this-machine\share` has to be inside one of them too. Unset on a server that listens on the network, all of those are refused with a message saying so; unset on a loopback server (the one behind the desktop app) they are not confined |
   | `SKWAD_SERVER_OUTPUT_ROOTS` | separate folders for exports and client-selected catalogue destinations. The server refuses those writes when this setting is empty or an output root overlaps a media root. New destinations may be created inside an existing output root |
   | `SKWAD_SERVER_TLS_CERT` / `_KEY` | PEM pair; use TLS beyond a trusted LAN. `skwad-server tls create` makes one (see below) |
   | `SKWAD_SERVER_LOCAL_ANALYSIS` | `false` on a server with no GPU: it scans, indexes and finishes, and leaves every analysis to enrolled workers |
   | `JEV_KEY_FILE` | a file holding a TypeSafe Jev key, for the second opinion on suggested names (below). Without it nothing is sent anywhere and suggestions read "Not checked" |

#### Second opinion on suggested names

After recognition, each suggested name is put to Jev, TypeSafe's hosted model:
**the suggested face and one confirmed face of that player are sent, as one
picture, to `api.typesafe.ai`**. No names or file names go with it. A match Jev
doubts is marked "Check this one" and "Confirm All" leaves it out; Jev never
names, confirms or removes anything. If it cannot be reached, processing
finishes as usual. Treat the mark as a prompt to look, not a verdict: in a small
first test it was wrong about half the time on pairs of different people. Each
question is about 1,300 input tokens.

3. `skwad-server create-user --email … --admin` for the first administrator,
   `skwad-server doctor` to check the box, `skwad-server install` to register the
   `SkwadServer` Windows service, `skwad-server start`.
4. `GET /health` says what is wrong, without a session.

#### https with the server's own certificate

`skwad-server tls create` makes a certificate and key under
`<library>\tls\` for the names clients use to reach this PC: by default its
computer name, `localhost` and its network address; add others with
`--name studio-pc.office.lan` (repeatable). It prints the two
`SKWAD_SERVER_TLS_CERT` / `_KEY` lines to add and the certificate's
**fingerprint**. `skwad-server tls show` prints the fingerprint of the
certificate in use at any time; the server also logs it at start.

Clients do not add this certificate to Windows' or macOS's trust. The first
time a client connects it shows the fingerprint and asks the person to compare
it with the one `tls show` printed; when they match and the person confirms,
that client trusts exactly that certificate from that server, and nothing else
on the PC is affected. A certificate the company's PCs already trust needs no
confirmation at all.

`tls create` refuses to replace an existing certificate unless given
`--force`: a new certificate has a new fingerprint, and every client is asked
to confirm it again. A headless worker takes the fingerprint as
`--certificate <fingerprint>` on `enrol` and `worker`.

The key file inherits the library folder's permissions on Windows: keep that
folder to the service account and administrators.

Shoots live under the media roots. For clients to open originals (double-click,
"show in folder", worker mode reading from the share instead of downloading),
give each shoot a **share path** — the UNC path clients reach the same folder
by — in the shoot's settings.

#### Back up and restore

`skwad-server backup` saves everything editors made, plus what the server needs
to start again, into one new folder:

```powershell
skwad-server backup --to D:\SKWAD-backups
```

It uses the same settings as the service (`server.env`, environment, flags), so
it backs up the library and database the server actually opens. It can run
while the service is running: the database is dumped as one consistent
snapshot, then the files are copied. It prints the new folder, for example
`D:\SKWAD-backups\skwad-backup-20261216-141617`. A folder whose name still ends
in `.partial` is an unfinished backup; delete it.

| In the backup | Not in the backup |
| --- | --- |
| The database: shoots, faces, confirmed names and corrections, groups, collections, projects and members, ratings, notes, jobs | Sessions: everyone signs in again after a restore |
| `auth\credentials.json`: the accounts and their password hashes | `database.json` and `server.env`: give the new server its settings yourself |
| `auth\identities\`: each account's catalogue keypair | Logs, proxies, review frames and face crops: rebuilt when needed |
| `tls\`: the https certificate **and its private key** | Published catalogue packages (`catalogues\outbox`) |
| `models\` | Machine settings and the machine id under `%PROGRAMDATA%\SKWAD\library\machine` |
| The thumbnail cache | The originals: they stay on the NAS, which needs its own backup |

The backup holds password hashes, every account's private key and the
server's https private key. It takes the permissions of the folder it is
written into, so write it only where the service account and administrators
can read, and keep a copy off this PC.

`backup` and `restore` run PostgreSQL's own `pg_dump` and `pg_restore`, from
the **same major version as the database server**: an older `pg_restore`
cannot read a newer dump, and a newer one sends settings an older server
rejects. They are found in `C:\Program Files\PostgreSQL\<version>\bin` (or
`/usr/lib/postgresql/<version>/bin` on Linux), then on `PATH`; otherwise pass
`--pg-bin <folder>`. If the versions do not match, the command says which it
found and stops. The Docker image in `server\` does not include them yet: run
the backup from a machine that has them, pointed at the same database and a
copy of the library folder.

Schedule it with Task Scheduler (daily, as an administrator, "run whether the
user is logged on or not"). Each run makes a new folder; delete old ones
yourself.

**Restoring** needs an empty library folder and an empty database (no tables
in its schema). Restore refuses anything else rather than overwrite it.

1. Install the server as in steps 1–2 above, pointing `SKWAD_SERVER_LIBRARY` at
   a new, empty folder and `SKWAD_DATABASE_URL` at a new, empty database. Do not
   start the service or run `create-user` first: both create what restore needs
   to be absent. Give `SKWAD_SERVER_MEDIA_ROOTS` the same folders as before, so
   the shoots' paths still lead to the originals.
2. Restore:

   ```powershell
   skwad-server restore --from D:\SKWAD-backups\skwad-backup-20261216-141617
   ```

   It checks every file against the backup's manifest first; a changed or
   missing file stops it before anything is written. The database is restored
   in one transaction, and if that fails the files it copied are removed again.
   Thumbnail paths are moved to the new library folder. If some could not be
   moved (they pointed somewhere else already), it prints how many; those
   thumbnails will not show.
3. If the backup's `tls\` was restored, set `SKWAD_SERVER_TLS_CERT` / `_KEY` to
   the files under the new library's `tls\`: same certificate, same
   fingerprint. It lists the old server's names and address (`tls show`); if
   the new server is reached by others, make a new one with `tls create
   --force`, and each client confirms its fingerprint.
4. `skwad-server doctor`, then `skwad-server install` and `start` as before.
   Everyone signs in again with their usual password.

The restore must use the same schema name as the backup (`public` unless
`SKWAD_DATABASE_URL` has `?schema=`) and a PostgreSQL of the same major
version or newer. Restore onto the same operating system: thumbnail paths are
Windows paths on a Windows server. Measured on one PC with PostgreSQL 16,
20,000 photos, 40,000 faces and 20,000 thumbnails (395 MB): backup 30 s,
restore 26 s.

### A client

Install the desktop app as usual. On the database screen choose **Or use a
SKWAD server**, enter `https://server:8420`. If the server uses its own
certificate, its fingerprint is shown to compare (above); confirm it, then
restart. From then on the machine keeps only `client.json` in its app data
(`SKWAD_SERVER_URL` overrides the address) with the address and the confirmed
fingerprint; there is no database, no library folder and no local queue. A
client that cannot reach its server at launch shows a retry screen with the
address, and can go back to a local library from there. If the server's
certificate is replaced, that screen shows the new fingerprint to confirm.

Every connection a client makes to its server goes through one place in the
app that checks the certificate: the window's (through a relay on loopback,
on a port the system picks), worker mode's and the Premiere panel's. The
window cannot check a pinned certificate itself on either Windows or macOS,
which is why the relay exists.

**The Premiere Pro panel works on a client.** It is installed with the app,
and it shows the projects and "Send to Premiere" jobs of the person signed in
on that PC, fetched from the server. Each person's sends reach their own panel
only. The files it imports are the shoots' paths on the server, so they open
when the client reaches the NAS by the same paths, which is the case when the
media roots are UNC paths.

**Export folders.** A folder picked for an export is checked against the
server's output roots, the same rule the export itself follows; a folder
picked as a shoot's source is checked against the media roots.

What a client cannot do: pick files with a native dialog for things that live
on the server — a `.skwad` catalogue is uploaded, a published one is
downloaded. Shoot folders are picked with the client's own dialog and then
translated into something the server can open, as described next.

### Media on a client's own computer

The server reads media in place: it never copies a shoot, and it can only
process a folder it can open. A NAS folder is open to everyone. A folder on a
laptop's own disk — a OneDrive folder on a Mac, a card copied to a desktop —
is not, until that computer **shares** it. Once it does, the client's **Browse**
button just works: the desktop notices that the folder sits inside a share and
offers it to the server as `\\that-computer\share\…`, first by the computer's
name and then by its address; the server tries each and the first it can list
goes into the shoot. Nothing moves. The trade-off is that the sharing computer
must be on, awake and on the LAN whenever the server needs the originals —
during processing, and later for exports, full-size views and catalogues.
Thumbnails, proxies and face data live on the server, so browsing the library
keeps working when it is not.

**On a Mac:** System Settings → General → Sharing → turn on **File Sharing**,
click its (i), add the folder under *Shared Folders*, then **Options…** and tick
*Share files and folders using SMB* for the account (macOS asks for its
password; it needs it to serve SMB). If macOS refuses to add a folder that lives
under OneDrive or iCloud (`~/Library/CloudStorage/…`), share a parent folder
that it accepts, or keep the shoot in an ordinary folder. Cloud-only files (the
ones with a cloud icon) are not readable over the share until they are
downloaded on the Mac.

**On Windows:** right-click the folder → Properties → Sharing → **Share…**, add
the account the server will use, *Read* is enough. Administrative shares
(`C$`) are not used: they need an administrator's login on the server.

**On the server:** it needs a login for that computer's share. When the server
runs as a user (the `run-server.ps1` way), store one for that user with

```
cmdkey /add:<computer-name> /user:<account on that computer> /pass:<its password>
```

and, if the name does not resolve on your network, once more with the address.
A Mac is reachable as `<name>.local` (its *Local hostname* in Sharing); if the
server cannot resolve `.local` names, the address is what ends up in the shoot.
When the server runs as the `SkwadServer` service under a system account, give
the share *guest* (read-only) access instead, or run the service as a user.

If the folder is neither shared nor on a mounted network volume, the dialog
says so and repeats the steps above. If it is shared but the server still
cannot open it, the message names the spellings it tried and the reason each
failed, which is usually a missing login or the computer being asleep.

### Worker mode

A client with a GPU can analyse for the server:

1. Signed in as an administrator on the client, open **Settings → Worker
   mode** and **Enrol this machine**. The server records the machine and hands
   the client a token it keeps in `client.json`; the roster under **Worker
   machines** shows it to everyone.
2. **Start contributing.** The client fetches the server's model pair by
   content hash (downloading what it lacks), then claims analysis jobs over
   `/api/work/*`, runs them with its own accelerator and worker count (set in
   the same card — they are this machine's, not the server's), and posts the
   results back. The server applies them exactly as its own. Files are read
   from the shoot's share path when it resolves on the client, and downloaded
   from the server otherwise.
3. A job the client holds is leased and heartbeated; close the laptop lid and
   the server's reaper hands the job to someone else within a lease. Cancel or
   pause on the server and the client stops the file it is on.
4. **Revoke** from the roster stops a machine at its next claim. The client
   can also **Forget enrolment** on its side.

Worker traffic uses the machine token, never a person's session, so a laptop
keeps contributing after its owner signs out.
