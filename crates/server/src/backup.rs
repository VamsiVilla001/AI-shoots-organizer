//! `skwad-server backup` and `skwad-server restore`.
//!
//! A backup is one folder:
//!
//! ```text
//! skwad-backup-20261216-142233/
//!   manifest.json    what is in it: size and BLAKE3 hash of every file
//!   database.dump    pg_dump of the library's schema (custom format)
//!   library/         accounts, account keypairs, the https certificate, models
//!   thumbnails/      the thumbnail cache, so the review screens open at once
//! ```
//!
//! It is written as `<name>.partial` and renamed when complete, so a folder
//! without that suffix is a whole backup. A restore checks every file against
//! the manifest before it writes anything, and only restores into a library
//! with no accounts and a database schema with no tables.
//!
//! Left out, because they rebuild or belong to one machine: sessions
//! (everyone signs in again), `database.json`, logs, proxies, review frames
//! and face crops, published catalogue packages, machine settings, and the
//! originals, which stay on the NAS.

use std::ffi::OsString;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf, MAIN_SEPARATOR};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context};
use serde::{Deserialize, Serialize};
use skwad_app_core::AppPaths;
use skwad_database::postgres::{Client, NoTls};
use skwad_database::PgConfig;

/// Raised when the layout changes in a way an older restore would misread.
const FORMAT: u32 = 1;
const MANIFEST: &str = "manifest.json";
const DUMP: &str = "database.dump";

/// What a backup takes from the library folder. The rest of it is caches,
/// logs, sessions, or settings that belong to this one machine.
const LIBRARY_PARTS: &[&str] = &["auth/credentials.json", "auth/identities", "tls", "models"];

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    format: u32,
    created_at: String,
    app_version: String,
    /// A dump restores onto this major version of PostgreSQL or a newer one.
    postgres_major: u32,
    schema: String,
    migration: i32,
    /// The folder the database's thumbnail paths point into, separator included.
    thumbnails_folder: String,
    files: Vec<Entry>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Entry {
    /// Relative to the backup folder, `/`-separated.
    path: String,
    bytes: u64,
    blake3: String,
}

#[derive(Debug)]
pub struct BackupReport {
    pub folder: PathBuf,
    pub files: usize,
    pub bytes: u64,
    pub migration: i32,
    pub elapsed: Duration,
}

#[derive(Debug)]
pub struct RestoreReport {
    pub files: usize,
    pub bytes: u64,
    pub migration: i32,
    /// Thumbnail paths that still point outside the new thumbnail folder,
    /// because they did not start with the folder the backup recorded.
    pub thumbnails_elsewhere: i64,
    pub elapsed: Duration,
}

/// Backs up the library's database and files into a new folder in `parent`.
///
/// The database is dumped first, as one consistent snapshot, and the files
/// are copied after it, so every thumbnail the dump points at is copied.
pub fn backup(paths: &AppPaths, db: &PgConfig, parent: &Path, pg_bin: Option<&Path>) -> anyhow::Result<BackupReport> {
    let started = Instant::now();
    let mut client = connect(db)?;
    let major = server_major(&mut client)?;
    let schema = schema_of(&mut client, db)?;
    let migration: i32 = client
        .query_one(
            &format!("SELECT COALESCE(MAX(version), 0) FROM \"{schema}\".schema_migrations"),
            &[],
        )
        .map_err(|_| anyhow!("schema `{schema}` in {} holds no SKWAD library", db.describe()))?
        .get(0);
    drop(client);
    let tools = PgTools::find(major, pg_bin)?;

    let name = format!("skwad-backup-{}", chrono::Local::now().format("%Y%m%d-%H%M%S"));
    let folder = parent.join(&name);
    let partial = parent.join(format!("{name}.partial"));
    if folder.exists() || partial.exists() {
        bail!(
            "{} already exists; wait a second and run the backup again",
            folder.display()
        );
    }
    std::fs::create_dir_all(&partial).with_context(|| format!("could not create {}", partial.display()))?;
    let filled = fill(paths, db, &tools, &schema, major, migration, &partial).and_then(|manifest| {
        std::fs::rename(&partial, &folder).with_context(|| format!("could not rename {}", partial.display()))?;
        Ok(manifest)
    });
    let manifest = match filled {
        Ok(manifest) => manifest,
        Err(error) => {
            let _ = std::fs::remove_dir_all(&partial);
            return Err(error);
        }
    };
    Ok(BackupReport {
        folder,
        files: manifest.files.len(),
        bytes: manifest.files.iter().map(|f| f.bytes).sum(),
        migration,
        elapsed: started.elapsed(),
    })
}

fn fill(
    paths: &AppPaths,
    db: &PgConfig,
    tools: &PgTools,
    schema: &str,
    major: u32,
    migration: i32,
    partial: &Path,
) -> anyhow::Result<Manifest> {
    let dump = partial.join(DUMP);
    let mut file_arg = OsString::from("--file=");
    file_arg.push(&dump);
    tools.run(
        "pg_dump",
        db,
        &[
            "--format=custom".into(),
            "--no-owner".into(),
            "--no-privileges".into(),
            format!("--schema={schema}").into(),
            file_arg,
        ],
    )?;
    // A dump pg_restore cannot read is not a backup.
    tools.list(&dump)?;
    let (bytes, blake3) = hash_file(&dump)?;
    let mut files = vec![Entry {
        path: DUMP.into(),
        bytes,
        blake3,
    }];

    for (path, source) in sources(paths)? {
        match copy_hashed(&source, &partial.join(&path)) {
            Ok((bytes, blake3)) => files.push(Entry { path, bytes, blake3 }),
            // Removed since it was listed: a thumbnail cache being cleared.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error).with_context(|| format!("could not copy {}", source.display())),
        }
    }

    let manifest = Manifest {
        format: FORMAT,
        created_at: chrono::Utc::now().to_rfc3339(),
        app_version: env!("CARGO_PKG_VERSION").into(),
        postgres_major: major,
        schema: schema.into(),
        migration,
        thumbnails_folder: folder_prefix(&paths.thumbnails),
        files,
    };
    let mut out = File::create(partial.join(MANIFEST))?;
    out.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
    out.sync_all()?;
    Ok(manifest)
}

/// Restores a backup onto an empty library and an empty database schema.
///
/// Every file is checked against the manifest before anything is written.
/// The database is restored in one transaction; if it fails, the files this
/// copied are removed again.
pub fn restore(paths: &AppPaths, db: &PgConfig, from: &Path, pg_bin: Option<&Path>) -> anyhow::Result<RestoreReport> {
    let started = Instant::now();
    let manifest = verify(from)?;
    let understood = skwad_database::migrations::target_version();
    if manifest.migration > understood {
        bail!(
            "this backup was made by a newer server (database version {}); this one understands up to {understood}",
            manifest.migration
        );
    }

    if paths.root.join("auth").join("credentials.json").exists() {
        bail!(
            "{} already has accounts (auth/credentials.json). Restore into an empty library folder",
            paths.root.display()
        );
    }
    let mut copies = Vec::new();
    for entry in manifest.files.iter().filter(|f| f.path != DUMP) {
        let to = destination(paths, &entry.path)
            .ok_or_else(|| anyhow!("the manifest names `{}`, which a backup never holds", entry.path))?;
        if to.exists() {
            bail!("{} already exists. Restore into an empty library folder", to.display());
        }
        copies.push((from.join(&entry.path), to));
    }

    let mut client = connect(db)?;
    let major = server_major(&mut client)?;
    if major < manifest.postgres_major {
        bail!(
            "the backup is from PostgreSQL {} and this server runs {major}; restore onto {} or newer",
            manifest.postgres_major,
            manifest.postgres_major
        );
    }
    let schema = schema_of(&mut client, db)?;
    if schema != manifest.schema {
        bail!(
            "the backup holds schema `{}` and the database settings point at `{schema}`; add ?schema={} to the database URL",
            manifest.schema,
            manifest.schema
        );
    }
    let tables: i64 = client
        .query_one("SELECT count(*) FROM pg_tables WHERE schemaname = $1", &[&schema])?
        .get(0);
    if tables > 0 {
        bail!(
            "schema `{schema}` in {} already has {tables} tables. Restore into an empty database",
            db.describe()
        );
    }
    let tools = PgTools::find(major, pg_bin)?;
    // The schema is made here, so a dump of `public` restores into a new
    // database that already has one.
    let list = without_schema_entries(&tools.list(&from.join(DUMP))?, &schema);
    let mut list_file = tempfile::NamedTempFile::new()?;
    list_file.write_all(list.as_bytes())?;
    list_file.flush()?;

    let new = folder_prefix(&paths.thumbnails);
    let mut written = Vec::new();
    let result = (|| -> anyhow::Result<i64> {
        for (source, to) in &copies {
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent)?;
            }
            // `create_new`: a file that appeared since the check is left alone.
            let mut output = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(to)
                .with_context(|| format!("could not write {}", to.display()))?;
            written.push(to.clone());
            std::io::copy(&mut File::open(source)?, &mut output)?;
            output.sync_all()?;
        }
        client.batch_execute(&format!("CREATE SCHEMA IF NOT EXISTS \"{schema}\""))?;
        let mut use_list = OsString::from("--use-list=");
        use_list.push(list_file.path());
        tools.run(
            "pg_restore",
            db,
            &[
                "--no-owner".into(),
                "--no-privileges".into(),
                "--single-transaction".into(),
                "--exit-on-error".into(),
                use_list,
                from.join(DUMP).into(),
            ],
        )?;
        let old = manifest.thumbnails_folder.as_str();
        if old != new {
            client
                .execute(
                    &format!(
                        "UPDATE \"{schema}\".media SET thumbnail_path = $2 || substr(thumbnail_path, length($1) + 1)
                         WHERE left(thumbnail_path, length($1)) = $1"
                    ),
                    &[&old, &new],
                )
                .context("the database was restored but its thumbnail paths were not moved; empty the database and run the restore again")?;
        }
        let elsewhere: i64 = client
            .query_one(
                &format!("SELECT count(*) FROM \"{schema}\".media WHERE left(thumbnail_path, length($1)) <> $1"),
                &[&new],
            )?
            .get(0);
        Ok(elsewhere)
    })();
    let thumbnails_elsewhere = match result {
        Ok(elsewhere) => elsewhere,
        Err(error) => {
            for file in written {
                let _ = std::fs::remove_file(file);
            }
            return Err(error);
        }
    };

    Ok(RestoreReport {
        files: manifest.files.len(),
        bytes: manifest.files.iter().map(|f| f.bytes).sum(),
        migration: manifest.migration,
        thumbnails_elsewhere,
        elapsed: started.elapsed(),
    })
}

/// Reads the manifest and checks every file it names, writing nothing.
fn verify(from: &Path) -> anyhow::Result<Manifest> {
    let text = std::fs::read(from.join(MANIFEST))
        .with_context(|| format!("{} is not a SKWAD backup: it has no {MANIFEST}", from.display()))?;
    let manifest: Manifest = serde_json::from_slice(&text).with_context(|| format!("{MANIFEST} cannot be read"))?;
    if manifest.format != FORMAT {
        bail!(
            "this backup is in format {}; this server reads format {FORMAT}",
            manifest.format
        );
    }
    if !manifest.files.iter().any(|f| f.path == DUMP) {
        bail!("the backup has no database dump");
    }
    for entry in &manifest.files {
        if entry.path != DUMP && !allowed(&entry.path) {
            bail!("the manifest names `{}`, which a backup never holds", entry.path);
        }
        let (bytes, blake3) = hash_file(&from.join(&entry.path))
            .with_context(|| format!("`{}` is missing from the backup", entry.path))?;
        if bytes != entry.bytes || blake3 != entry.blake3 {
            bail!("`{}` has changed since the backup was made", entry.path);
        }
    }
    Ok(manifest)
}

/// Every file a backup takes, as `(name in the backup, where it is now)`.
fn sources(paths: &AppPaths) -> std::io::Result<Vec<(String, PathBuf)>> {
    let mut found = Vec::new();
    for part in LIBRARY_PARTS {
        let source = part.split('/').fold(paths.root.clone(), |path, piece| path.join(piece));
        walk(&source, &format!("library/{part}"), &mut found)?;
    }
    walk(&paths.thumbnails, "thumbnails", &mut found)?;
    Ok(found)
}

fn walk(path: &Path, name: &str, found: &mut Vec<(String, PathBuf)>) -> std::io::Result<()> {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if metadata.is_dir() {
        for entry in std::fs::read_dir(path)? {
            let entry = entry?;
            let file_name = entry.file_name();
            let file_name = file_name.to_str().ok_or_else(|| {
                std::io::Error::other(format!("{} has a name that is not UTF-8", entry.path().display()))
            })?;
            walk(&entry.path(), &format!("{name}/{file_name}"), found)?;
        }
    } else if metadata.is_file() {
        found.push((name.to_string(), path.to_path_buf()));
    }
    Ok(())
}

/// Whether a backup may hold this name: one of the library parts or a
/// thumbnail, with no part that could climb out or name a drive.
fn allowed(path: &str) -> bool {
    let plain = path
        .split('/')
        .all(|part| !part.is_empty() && part != "." && part != ".." && !part.contains([':', '\\', '\0']));
    let known = path.starts_with("thumbnails/")
        || path.strip_prefix("library/").is_some_and(|rest| {
            LIBRARY_PARTS
                .iter()
                .any(|part| rest == *part || rest.strip_prefix(part).is_some_and(|tail| tail.starts_with('/')))
        });
    plain && known
}

/// Where a file named in a backup is restored to, if the name is allowed.
fn destination(paths: &AppPaths, path: &str) -> Option<PathBuf> {
    if !allowed(path) {
        return None;
    }
    let (base, rest) = match path.strip_prefix("library/") {
        Some(rest) => (&paths.root, rest),
        None => (&paths.thumbnails, path.strip_prefix("thumbnails/")?),
    };
    Some(rest.split('/').fold(base.clone(), |path, piece| path.join(piece)))
}

/// The `pg_restore --list` table of contents without the entries that create
/// and comment on `schema`, which the restore makes itself.
fn without_schema_entries(list: &str, schema: &str) -> String {
    let creates = format!(" SCHEMA - {schema} ");
    let comments = format!(" COMMENT - SCHEMA {schema} ");
    list.lines()
        .filter(|line| {
            let padded = format!("{line} ");
            !padded.contains(&creates) && !padded.contains(&comments)
        })
        .fold(String::new(), |mut kept, line| {
            kept.push_str(line);
            kept.push('\n');
            kept
        })
}

fn folder_prefix(folder: &Path) -> String {
    let mut prefix = folder.display().to_string();
    if !prefix.ends_with(MAIN_SEPARATOR) {
        prefix.push(MAIN_SEPARATOR);
    }
    prefix
}

fn hash_file(path: &Path) -> std::io::Result<(u64, String)> {
    let mut input = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let bytes = std::io::copy(&mut input, &mut hasher)?;
    Ok((bytes, hasher.finalize().to_hex().to_string()))
}

/// Copies `source` to `target`, hashing it on the way.
fn copy_hashed(source: &Path, target: &Path) -> std::io::Result<(u64, String)> {
    let mut input = File::open(source)?;
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut output = File::create(target)?;
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0u8; 1 << 20];
    let mut bytes = 0u64;
    loop {
        let read = input.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        output.write_all(&buffer[..read])?;
        bytes += read as u64;
    }
    output.sync_all()?;
    Ok((bytes, hasher.finalize().to_hex().to_string()))
}

fn connect(db: &PgConfig) -> anyhow::Result<Client> {
    db.to_postgres_config()
        .connect(NoTls)
        .with_context(|| format!("could not connect to {}", db.describe()))
}

fn server_major(client: &mut Client) -> anyhow::Result<u32> {
    let number: i32 = client
        .query_one("SELECT current_setting('server_version_num')::int", &[])?
        .get(0);
    Ok((number / 10_000) as u32)
}

/// The schema the library lives in: the one the settings name, or the
/// connection's own (`public` unless the server says otherwise).
fn schema_of(client: &mut Client, db: &PgConfig) -> anyhow::Result<String> {
    let schema = match &db.schema {
        Some(schema) => schema.clone(),
        None => client
            .query_one("SELECT current_schema()::text", &[])?
            .get::<_, Option<String>>(0)
            .ok_or_else(|| anyhow!("the database connection has no schema"))?,
    };
    let plain = !schema.is_empty()
        && !schema.starts_with(|c: char| c.is_ascii_digit())
        && schema
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if !plain {
        bail!("schema `{schema}` is not a name backup handles (lowercase letters, digits and _)");
    }
    Ok(schema)
}

/// `pg_dump` and `pg_restore` of one PostgreSQL version. They must match the
/// server: a newer `pg_restore` sends settings an older server rejects, and
/// an older one cannot read a newer dump.
struct PgTools {
    /// `None`: found on `PATH`.
    bin: Option<PathBuf>,
}

impl PgTools {
    fn find(major: u32, explicit: Option<&Path>) -> anyhow::Result<Self> {
        let candidates: Vec<Option<PathBuf>> = match explicit {
            Some(dir) => vec![Some(dir.to_path_buf())],
            None => default_folders(major)
                .into_iter()
                .filter(|dir| dir.is_dir())
                .map(Some)
                .chain([None])
                .collect(),
        };
        let mut seen = Vec::new();
        for bin in candidates {
            let tools = PgTools { bin };
            let versions = (tools.major("pg_dump"), tools.major("pg_restore"));
            if versions == (Some(major), Some(major)) {
                return Ok(tools);
            }
            if let (Some(found), _) | (_, Some(found)) = versions {
                seen.push(format!("{} has version {found}", tools.where_from()));
            }
        }
        let seen = if seen.is_empty() {
            "none were found".to_string()
        } else {
            seen.join("; ")
        };
        bail!(
            "this needs pg_dump and pg_restore from PostgreSQL {major}, the database server's version ({seen}). \
             Install PostgreSQL {major}'s client tools, or pass --pg-bin with the folder that has them"
        )
    }

    fn where_from(&self) -> String {
        match &self.bin {
            Some(dir) => dir.display().to_string(),
            None => "PATH".into(),
        }
    }

    fn program(&self, name: &str) -> PathBuf {
        match &self.bin {
            Some(dir) => dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)),
            None => PathBuf::from(name),
        }
    }

    fn major(&self, name: &str) -> Option<u32> {
        let output = Command::new(self.program(name)).arg("--version").output().ok()?;
        if !output.status.success() {
            return None;
        }
        parse_major(&String::from_utf8_lossy(&output.stdout))
    }

    /// The archive's table of contents; also proves the archive reads.
    fn list(&self, dump: &Path) -> anyhow::Result<String> {
        let output = Command::new(self.program("pg_restore"))
            .arg("--list")
            .arg(dump)
            .output()?;
        if !output.status.success() {
            bail!(
                "pg_restore could not read {}: {}",
                dump.display(),
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    /// Runs `name` against the database. The password reaches the child
    /// through its environment only, never its command line.
    fn run(&self, name: &str, db: &PgConfig, args: &[OsString]) -> anyhow::Result<()> {
        let mut command = Command::new(self.program(name));
        command
            .arg(format!("--host={}", db.host))
            .arg(format!("--port={}", db.port))
            .arg(format!("--username={}", db.user))
            .arg(format!("--dbname={}", db.database))
            .arg("--no-password")
            .args(args);
        if let Some(password) = &db.password {
            command.env("PGPASSWORD", password);
        }
        let output = command
            .output()
            .with_context(|| format!("could not start {}", self.program(name).display()))?;
        if !output.status.success() {
            bail!("{name} failed: {}", String::from_utf8_lossy(&output.stderr).trim());
        }
        Ok(())
    }
}

/// Where PostgreSQL's installers put the client tools for one version.
fn default_folders(major: u32) -> Vec<PathBuf> {
    if cfg!(windows) {
        ["ProgramFiles", "ProgramW6432"]
            .iter()
            .filter_map(std::env::var_os)
            .map(|root| {
                PathBuf::from(root)
                    .join("PostgreSQL")
                    .join(major.to_string())
                    .join("bin")
            })
            .collect()
    } else {
        vec![
            format!("/usr/lib/postgresql/{major}/bin").into(),
            format!("/usr/pgsql-{major}/bin").into(),
            format!("/opt/homebrew/opt/postgresql@{major}/bin").into(),
            format!("/usr/local/opt/postgresql@{major}/bin").into(),
        ]
    }
}

/// `pg_dump (PostgreSQL) 16.4` → 16.
fn parse_major(version: &str) -> Option<u32> {
    let rest = version.split("(PostgreSQL) ").nth(1)?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> (tempfile::TempDir, AppPaths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::create(dir.path().join("library")).unwrap();
        (dir, paths)
    }

    fn put(path: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    /// A backup folder made by hand: these files, a stand-in dump, and a
    /// manifest that describes them truthfully.
    fn backup_folder(files: &[(&str, &[u8])]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let mut entries = Vec::new();
        for (path, bytes) in [(DUMP, b"stand-in dump".as_slice())].iter().chain(files) {
            put(&dir.path().join(path), bytes);
            entries.push(Entry {
                path: path.to_string(),
                bytes: bytes.len() as u64,
                blake3: blake3::hash(bytes).to_hex().to_string(),
            });
        }
        let manifest = Manifest {
            format: FORMAT,
            created_at: "2026-12-16T10:00:00Z".into(),
            app_version: "test".into(),
            postgres_major: 16,
            schema: "public".into(),
            migration: 1,
            thumbnails_folder: "C:\\old\\thumbnails\\".into(),
            files: entries,
        };
        std::fs::write(dir.path().join(MANIFEST), serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();
        dir
    }

    /// Nothing listens here, so a restore that got as far as the database
    /// would fail with a connection error instead of the one under test.
    fn no_database() -> PgConfig {
        PgConfig::from_url("postgres://nobody:nothing@127.0.0.1:1/none").unwrap()
    }

    fn files_under(dir: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        let mut pending = vec![dir.to_path_buf()];
        while let Some(dir) = pending.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    pending.push(path);
                } else {
                    found.push(path);
                }
            }
        }
        found
    }

    #[test]
    fn a_backup_takes_accounts_keys_the_certificate_models_and_thumbnails_and_nothing_else() {
        let (_dir, paths) = library();
        for path in [
            "auth/credentials.json",
            "auth/identities/0123.json",
            "tls/server-cert.pem",
            "tls/server-key.pem",
            "models/detector.onnx",
            "thumbnails/ab/1.webp",
            "auth/sessions.json",
            "database.json",
            "logs/skwad.log",
            "proxies/1.mp4",
            "face_cache/1.jpg",
            "face_cache/video_frames/k/1.jpg",
            "catalogues/outbox/a.skwad",
            "database/media.db",
        ] {
            put(&paths.root.join(path), path.as_bytes());
        }
        let mut taken: Vec<String> = sources(&paths).unwrap().into_iter().map(|(name, _)| name).collect();
        taken.sort();
        assert_eq!(
            taken,
            [
                "library/auth/credentials.json",
                "library/auth/identities/0123.json",
                "library/models/detector.onnx",
                "library/tls/server-cert.pem",
                "library/tls/server-key.pem",
                "thumbnails/ab/1.webp",
            ]
        );
    }

    #[test]
    fn a_changed_or_missing_file_stops_the_restore_before_anything_is_written() {
        let files: &[(&str, &[u8])] = &[
            ("library/auth/credentials.json", b"accounts"),
            ("library/models/detector.onnx", b"weights"),
            ("thumbnails/ab/1.webp", b"thumb"),
        ];
        let changed = backup_folder(files);
        std::fs::write(changed.path().join("library/models/detector.onnx"), b"weightz").unwrap();
        let missing = backup_folder(files);
        std::fs::remove_file(missing.path().join("thumbnails/ab/1.webp")).unwrap();

        for (backup, expected) in [(&changed, "has changed"), (&missing, "is missing")] {
            let (_dir, paths) = library();
            let error = restore(&paths, &no_database(), backup.path(), None)
                .unwrap_err()
                .to_string();
            assert!(error.contains(expected), "{error}");
            assert!(
                files_under(&paths.root).is_empty(),
                "the restore wrote before it had checked"
            );
        }
    }

    #[test]
    fn a_library_that_already_has_accounts_is_not_restored_over() {
        let backup = backup_folder(&[("library/auth/credentials.json", b"backed-up accounts")]);
        let (_dir, paths) = library();
        put(&paths.root.join("auth/credentials.json"), b"live accounts");

        let error = restore(&paths, &no_database(), backup.path(), None)
            .unwrap_err()
            .to_string();
        assert!(error.contains("already has accounts"), "{error}");
        assert_eq!(
            std::fs::read(paths.root.join("auth/credentials.json")).unwrap(),
            b"live accounts"
        );
    }

    #[test]
    fn a_manifest_cannot_send_a_file_outside_the_library() {
        let (_dir, paths) = library();
        for path in [
            "library/../outside.txt",
            "thumbnails/../../outside.txt",
            "library/auth/sessions.json",
            "library/database.json",
            "/etc/passwd",
            "C:/Windows/win.ini",
            "thumbnails\\..\\x",
            "thumbnails/ab//1.webp",
        ] {
            assert_eq!(destination(&paths, path), None, "{path}");
        }
        assert_eq!(
            destination(&paths, "thumbnails/ab/1.webp"),
            Some(paths.thumbnails.join("ab").join("1.webp"))
        );
        assert_eq!(
            destination(&paths, "library/tls/server-key.pem"),
            Some(paths.root.join("tls").join("server-key.pem"))
        );
    }

    #[test]
    fn the_restore_list_leaves_out_only_the_schema_it_creates_itself() {
        let list = "\
;\n\
; Archive created at 2026-12-16 10:00:00\n\
4; 2615 2200 SCHEMA - public pg_database_owner\n\
4892; 0 0 COMMENT - SCHEMA public pg_database_owner\n\
5; 2615 16390 SCHEMA - public_two postgres\n\
225; 1259 16400 TABLE public media postgres\n\
4880; 0 16400 TABLE DATA public media postgres\n";
        let kept = without_schema_entries(list, "public");
        assert!(!kept.contains("SCHEMA - public pg_database_owner"), "{kept}");
        assert!(!kept.contains("COMMENT - SCHEMA public "), "{kept}");
        assert!(kept.contains("SCHEMA - public_two"), "{kept}");
        assert!(kept.contains("TABLE public media"), "{kept}");
        assert!(kept.contains("TABLE DATA public media"), "{kept}");
    }

    #[test]
    fn tool_versions_are_read_from_what_they_print() {
        assert_eq!(parse_major("pg_dump (PostgreSQL) 16.4\n"), Some(16));
        assert_eq!(
            parse_major("pg_restore (PostgreSQL) 18.0 (Debian 18.0-1.pgdg120+1)\n"),
            Some(18)
        );
        assert_eq!(parse_major("something else"), None);
    }
}
