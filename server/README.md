# SKWAD team server: Docker for a Linux host

This folder packages the full `skwad-server` (the team server from the
`version-1.1` branch) and PostgreSQL as containers for a Linux machine.

## Status: built and smoke-tested once, on Docker Desktop

Tested on 7 Dec 2026 on a Windows PC with Docker Desktop (a Linux engine in a
virtual machine), against the `version-1.1` checkout at commit `688341b`.

- **Built:** the image builds (824 MB; about 4 minutes to compile with
  `CARGO_BUILD_JOBS=4`, plus the base images).
- **Ran:** with throwaway settings the server and PostgreSQL both came up
  healthy. The server connected, applied the database schema (version 6),
  answered `GET /health` from the host, passed `doctor` apart from the missing
  models, created a user, kept its machine id across a restart, and served
  https with a certificate made by `tls create` (plain http then refused).
- **Not tested:** analysis (no face models were present), a worker enrolling,
  a real client connecting, the NAS mounts, exports, backups and restores,
  and any real Linux host. It ran inside Docker Desktop, not on Linux itself.
- **CPU only.** The CUDA provider is an opt-in cargo feature that needs the
  NVIDIA toolkit. It is not in this image.

### What the first build and run found

| Finding | Effect | Handled by |
|---|---|---|
| The prebuilt LibRaw library in the `rawlib` crate needs glibc 2.38 or newer | On Debian 12 the link fails with undefined `__isoc23_*` symbols | Image is Debian 13 (trixie) |
| `skwad-server` ignores `SKWAD_DATABASE_PASSWORD` when `SKWAD_DATABASE_URL` is set (`PgConfig::from_url` has no env-password step) | Startup loops on "invalid configuration" | Password is put in the URL (so use letters and digits only). Worth fixing in the server |
| The machine id is stored under `/var/lib/SKWAD`, which the container user cannot write | The id changes on every restart, and a machine recovers only the jobs it left running itself | `SKWAD_SERVER_MACHINE_SETTINGS` points into the library volume |
| First start seeds a roster of 23 local accounts (1 administrator, 22 members) and writes a one-time administrator password to `/library/auth/first-admin-password.txt` (mode 600) | Those accounts exist on a new server before anyone is created | Not changed here. Read that file once, sign in, change the password and delete the file; decide what to do with the seeded accounts. `create-user` also works |
| `tls create` prints `https://<name>:<container port>` | That is the port inside the container | Clients must use the host port from `docker compose port` or `SKWAD_HOST_PORT` |
- **The Windows plan is unchanged.** The plan today is `skwad-server` as a
  Windows service on the office server PC. This folder is the option for a
  Linux host later. Do not run Docker on Windows for it.

## Why the server source is not here

`skwad-server` lives on `version-1.1`, which is a separate checkout
(`D:\audit-v11\src` on the author's machine). This branch has no `crates/server`.
The build takes that checkout as a named context, `SKWAD_SOURCE`, and copies in
only `Cargo.toml`, `Cargo.lock`, `crates/`, `services/` and
`apps/desktop/src-tauri`. If `crates/server` is missing it stops with a message.

## No fixed ports

No port is written in any file here. You choose them in `.env`:

| Variable | What it is |
|---|---|
| `SKWAD_PORT` | where the server listens inside its container |
| `SKWAD_DB_PORT` | where PostgreSQL listens inside its container; never published to the host |
| `SKWAD_HOST_PORT` | the host port clients use. Empty means Docker picks a free one: `docker compose port skwad-server <SKWAD_PORT>` shows it |
| `SKWAD_LISTEN_ADDRESS` | `127.0.0.1` (this machine only) or `0.0.0.0` (the office network) |

## Setup

Run these on the Linux host.

1. **Install Docker Engine and the Compose plugin.** Check out `version-1.1`
   somewhere and note the path.
2. **Mount the NAS on the host** (SMB or NFS) at fixed paths, one for footage
   and one for exports. The container sees them as `/media` (read only) and
   `/output`. The user ID in the container is **10001**, so for an SMB mount use
   `uid=10001,gid=10001` in the mount options, or the exports folder will not be writable.
3. **Place the two face models** in `server/models/`: `det_10g.onnx` and
   `w600k_r50.onnx`. The server does not download them. `scripts/fetch-models.sh`
   in the `version-1.1` checkout downloads `buffalo_l.zip` from
   InsightFace (no checksum is checked; compare the files by hand).
4. **Configure.** `cp .env.example .env` and fill in every blank except the
   https pair. Leave `SKWAD_SERVER_LOCAL_ANALYSIS=false` unless this host will
   do the analysis itself.
5. **Build and start.**
   ```bash
   docker compose build
   docker compose up -d
   ```
6. **Make an https certificate.** Clients reach the server by name, so pass the
   names they will use (the container's own address is no use):
   ```bash
   docker compose run --rm skwad-server tls create --name server.office.lan
   ```
   It prints the fingerprint. Set `SKWAD_SERVER_TLS_CERT=/library/tls/server-cert.pem`
   and `SKWAD_SERVER_TLS_KEY=/library/tls/server-key.pem` in `.env`, then
   `docker compose up -d`. Each client shows the fingerprint on first connect;
   compare it with `docker compose exec skwad-server skwad-server tls show`.
7. **Sign in as the administrator and check.** The first start writes a
   one-time administrator password to `/library/auth/first-admin-password.txt`
   (read it with `docker compose exec skwad-server cat /library/auth/first-admin-password.txt`),
   and also seeds 22 member accounts (see the findings above). Or make your own administrator:
   ```bash
   docker compose exec skwad-server skwad-server create-user --email you@example.com --name "Your Name" --admin
   docker compose exec skwad-server skwad-server doctor
   ```
   `doctor` prints each check (database, library, models, workers). `GET /health`
   answers the same without signing in. The container's health check only says
   the server answers; read `doctor` for what is wrong.

The database schema is applied by the server when it connects, so there is no
separate setup step (`npm run db:setup` on the Windows route creates the role
and database; here the PostgreSQL image does that).

## What is stored where

| Volume or mount | Holds | Back it up? |
|---|---|---|
| `pgdata` | the PostgreSQL database | **Yes.** `docker compose exec postgres pg_dump -p $SKWAD_DB_PORT -U skwad skwad > backup.sql`. Practise a restore. |
| `library` | accounts and sessions (`auth/credentials.json`), TLS files, `database.json` | **Yes** |
| `cache` | thumbnails, proxies, face cache. Can be rebuilt | No |
| `./models` | the two model files | Keep the originals |
| `/media`, `/output` | the NAS | the NAS's own backup |

## Mac Studio users

Short answer: **yes, as clients and, after a trial, as workers. Not as the
server host.** Jev agreed on the role (client and worker, 0.95); the client
and worker questions were 0.87 and 0.76, and "fully proven today" was 0.02.

- **As a client.** The design is that every person runs the desktop app and
  points it at the server's https address, and the macOS build (Apple Silicon)
  is a documented target. Still open: it must be built on a Mac, signed and
  notarised, and no one has run it on real Mac hardware against this server.
- **As a worker (the useful part).** This container is CPU only. A Mac Studio can
  enrol (`skwad-server enrol`, then `skwad-server worker --server <url> --token …`),
  use CoreML for the models, and take analysis jobs from the server. A worker
  fetches each original through the server, not from the NAS. A macOS build of
  `skwad-server` is needed; keeping it running is done with launchd, not by the server.
- **Not as the server host in Docker.** A container on a Mac runs in a Linux
  virtual machine and cannot use CoreML. A Mac Studio could run `skwad-server`
  natively, without Docker, but that is outside this folder.
- **Known gaps for Mac clients** (from the server docs; none tested):
  - Folders are chosen on the server, so paths look like `/media/…`, not
    Mac paths. "Show in folder" and "open file" open a file manager on the
    machine running the code and have no server equivalent.
  - The Premiere Pro panel needs the library on the same machine, so it works
    only on the server PC today.

## Still to do before relying on it

1. **Models and analysis.** Place the two model files, then run a real analysis
   (on a worker, or here with local analysis on) and measure faces per second
   on this host's CPU. Then decide about a GPU and the CUDA build.
2. **A real Linux host.** Repeat the build and the smoke test there, with the
   NAS mounted over SMB or NFS and the user ID 10001 able to write the exports folder.
3. **A real client.** From a Windows client, connect to the https address with
   the fingerprint check, sign in, create a shoot from a folder under `/media`
   and export to `/output`.
4. **A worker.** Enrol one (a Windows GPU PC first, then a Mac Studio) and
   confirm it takes jobs and that a late result is rejected.
5. **Backups.** Take a `pg_dump`, restore it into a fresh stack and check.
6. **Server fixes** worth making in `version-1.1` so the workarounds above can
   go: read `SKWAD_DATABASE_PASSWORD` together with `SKWAD_DATABASE_URL`, and
   default the machine state under the library folder.
7. Record what fails here, in this file.
