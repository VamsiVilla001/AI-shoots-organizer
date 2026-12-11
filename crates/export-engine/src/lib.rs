//! Export (§11).
//!
//! The end of the workflow: lay the sorted groups out as folders on the
//! destination — either as native shortcuts back to the originals, or as real
//! copies for handing a self-contained folder to someone else. Either way the
//! source media is only ever read: never modified, moved or renamed.

pub mod naming;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub use naming::{deduplicate, sanitise_component};

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("destination is not writable: {0}")]
    Destination(String),
    #[error("refusing to export into the shoot's own source folder")]
    DestinationInsideSource,
    #[error("io error on {path}: {message}")]
    Io { path: String, message: String },
    #[error("export was cancelled")]
    Cancelled,
    /// A path, as it resolves at the moment it is used, lies outside the
    /// folders this export may read or write.
    #[error("{0} is outside the folders this export may use")]
    Outside(String),
}

pub type Result<T> = std::result::Result<T, ExportError>;

/// What to do when the destination already holds a file of that name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExistingFilePolicy {
    /// Leave it alone and count it as done — makes re-running an export cheap.
    Skip,
    /// Write alongside it as `name (2).jpg`.
    Rename,
    Overwrite,
}

/// Where the output folders come from.
///
/// `Groups` is the normal path: the editor named the folders in the app and the
/// export writes exactly those. `AiAlbums` exports the recognition results
/// directly, for the case where nothing needs correcting by hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExportMode {
    Groups,
    AiAlbums,
}

/// What actually lands in the destination folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExportDelivery {
    /// Native shortcuts back to the originals: instant, near-zero disk use,
    /// but the folder is only usable while the originals stay put.
    #[default]
    Shortcut,
    /// Real copies, so the destination folder stands on its own — what you
    /// want when handing a drive to an editor who cannot reach the NAS.
    Copy,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportOptions {
    /// Whether the folders come from the editor's groups or the AI albums.
    pub mode: ExportMode,
    /// Restrict a `Groups` export to these groups. `None` exports all of them.
    pub group_ids: Option<Vec<i64>>,
    /// Shortcuts or real copies. Defaults to shortcuts so export records
    /// written before this option existed still deserialize.
    #[serde(default)]
    pub delivery: ExportDelivery,
    /// Split each folder into `Photos/` and `Videos/` (§11).
    pub split_photos_videos: bool,
    /// `AiAlbums` only: include the unidentified album as its own folder.
    pub include_unidentified: bool,
    /// `AiAlbums` only: restrict the export to these players. `None` exports
    /// everyone.
    pub person_ids: Option<Vec<i64>>,
    /// `Copy` delivery only: give each copy the original's timestamps. A
    /// shortcut has no content of its own, so this does nothing for them.
    pub preserve_metadata: bool,
    pub existing: ExistingFilePolicy,
    /// `AiAlbums` only: also write multi-player albums as their own folders.
    pub include_multi_player: bool,
    /// `AiAlbums` only: also write the group-size albums ("Single", "Two
    /// persons", …) as folders. Off by default: every file is in both a player
    /// album and a group-size album, so enabling this writes the shoot twice.
    pub include_group_size: bool,
    /// Write a `_sorting-report.txt` beside the folders listing what went
    /// where — an editor handing the NAS folder to someone else needs a
    /// manifest, and it is the only file the export creates itself.
    pub write_manifest: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            mode: ExportMode::Groups,
            group_ids: None,
            delivery: ExportDelivery::Shortcut,
            split_photos_videos: true,
            include_unidentified: true,
            person_ids: None,
            preserve_metadata: true,
            existing: ExistingFilePolicy::Skip,
            include_multi_player: false,
            include_group_size: false,
            write_manifest: true,
        }
    }
}

/// One file to be exported, and where it lands.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportItem {
    pub source: PathBuf,
    /// Path relative to the destination root.
    pub relative: PathBuf,
    pub size: u64,
}

#[derive(Debug, Clone, Default)]
pub struct ExportPlan {
    pub items: Vec<ExportItem>,
    /// Folders that will be created, in the order they appear.
    pub folders: Vec<String>,
}

impl ExportPlan {
    pub fn total_bytes(&self) -> u64 {
        self.items.iter().map(|i| i.size).sum()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// A source file destined for one album folder.
#[derive(Debug, Clone)]
pub struct SourceFile {
    pub path: PathBuf,
    pub filename: String,
    pub is_video: bool,
    pub size: u64,
}

/// One output folder — a player, a pairing, or "Unidentified".
#[derive(Debug, Clone)]
pub struct ExportGroup {
    pub name: String,
    pub files: Vec<SourceFile>,
}

/// Works out the full set of writes before touching the disk, so the UI can
/// show a file count and byte total up front and the run is all-or-nothing in
/// terms of surprises.
pub fn plan(groups: &[ExportGroup], options: &ExportOptions) -> ExportPlan {
    let mut plan = ExportPlan::default();

    for group in groups {
        if group.files.is_empty() {
            continue;
        }
        let folder = sanitise_component(&group.name);

        // Names are deduplicated per destination folder, not globally: two
        // players may each have their own IMG_0231.JPG and both should keep it.
        let mut taken_photos: HashSet<String> = HashSet::new();
        let mut taken_videos: HashSet<String> = HashSet::new();

        for file in &group.files {
            let subfolder = if options.split_photos_videos {
                Some(if file.is_video { "Videos" } else { "Photos" })
            } else {
                None
            };

            let taken = if options.split_photos_videos && file.is_video {
                &mut taken_videos
            } else {
                &mut taken_photos
            };
            let filename = deduplicate(&file.filename, taken);

            let relative = match subfolder {
                Some(sub) => PathBuf::from(&folder).join(sub).join(&filename),
                None => PathBuf::from(&folder).join(&filename),
            };

            let folder_key = relative
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            if !plan.folders.contains(&folder_key) {
                plan.folders.push(folder_key);
            }

            plan.items.push(ExportItem {
                source: file.path.clone(),
                relative,
                size: file.size,
            });
        }
    }

    plan
}

/// Rejects destinations that would write into the shoot's own folder, which
/// would both pollute the source and make a re-scan pick up the copies.
pub fn validate_destination(destination: &Path, source_roots: &[PathBuf]) -> Result<()> {
    let destination = normalise(destination);
    for root in source_roots {
        let root = normalise(root);
        if destination == root || destination.starts_with(&root) {
            return Err(ExportError::DestinationInsideSource);
        }
    }
    Ok(())
}

fn normalise(path: &Path) -> PathBuf {
    // canonicalize only works on paths that exist; fall back to the raw path so
    // validation still runs for a folder the user is about to create.
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ExportProgress {
    pub files_done: usize,
    pub files_skipped: usize,
    pub bytes_done: u64,
}

/// The folders an export may read originals from and write into. `None`
/// allows anywhere; an empty list allows nowhere.
///
/// The server checks the destination when an export is asked for. These are
/// checked again as each path is used, so a folder swapped for a link
/// between that check and the write cannot carry the export outside.
#[derive(Debug, Clone, Default)]
pub struct Confinement {
    pub read: Option<Vec<PathBuf>>,
    pub write: Option<Vec<PathBuf>>,
}

/// Roots in their resolved form, ready to compare with resolved paths.
struct Roots(Option<Vec<PathBuf>>);

impl Roots {
    fn resolve(roots: &Option<Vec<PathBuf>>) -> Self {
        Self(
            roots
                .as_ref()
                .map(|list| list.iter().filter_map(|r| std::fs::canonicalize(r).ok()).collect()),
        )
    }

    /// `path` must exist. It is resolved through every link it passes.
    fn check(&self, path: &Path) -> Result<()> {
        let Some(roots) = &self.0 else {
            return Ok(());
        };
        let resolved = std::fs::canonicalize(path).map_err(|e| ExportError::Io {
            path: path.display().to_string(),
            message: e.to_string(),
        })?;
        if roots.iter().any(|root| resolved.starts_with(root)) {
            Ok(())
        } else {
            Err(ExportError::Outside(path.display().to_string()))
        }
    }

    /// Creates `folder` below `base` one level at a time, checking each level
    /// before anything is created inside it, so a link part-way down is
    /// refused before a folder is made wherever it points.
    fn create_folders(&self, base: &Path, folder: &Path) -> Result<()> {
        let io = |path: &Path, e: std::io::Error| ExportError::Io {
            path: path.display().to_string(),
            message: e.to_string(),
        };
        if self.0.is_none() {
            return std::fs::create_dir_all(folder).map_err(|e| io(folder, e));
        }
        let mut current = base.to_path_buf();
        for part in folder.strip_prefix(base).unwrap_or(folder).components() {
            current.push(part);
            if !current.is_dir() {
                match std::fs::create_dir(&current) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(io(&current, e)),
                }
            }
            self.check(&current)?;
        }
        Ok(())
    }

    fn allows_nothing(&self) -> bool {
        matches!(&self.0, Some(roots) if roots.is_empty())
    }
}

/// Executes a plan, writing either native shortcuts or real copies depending
/// on `options.delivery`.
///
/// `should_continue` is polled between files so the UI can cancel a long
/// export; `on_progress` reports after each one.
pub fn execute(
    plan: &ExportPlan,
    destination: &Path,
    options: &ExportOptions,
    should_continue: impl FnMut() -> bool,
    on_progress: impl FnMut(ExportProgress),
) -> Result<ExportProgress> {
    execute_within(plan, destination, options, &Confinement::default(), should_continue, on_progress)
}

/// [`execute`], checking every original against `confinement.read` before it
/// is read and every folder against `confinement.write` before anything is
/// written into it.
pub fn execute_within(
    plan: &ExportPlan,
    destination: &Path,
    options: &ExportOptions,
    confinement: &Confinement,
    mut should_continue: impl FnMut() -> bool,
    mut on_progress: impl FnMut(ExportProgress),
) -> Result<ExportProgress> {
    let read = Roots::resolve(&confinement.read);
    let write = Roots::resolve(&confinement.write);
    if write.allows_nothing() {
        return Err(ExportError::Outside(destination.display().to_string()));
    }

    std::fs::create_dir_all(destination)
        .map_err(|e| ExportError::Destination(format!("{}: {e}", destination.display())))?;
    write.check(destination)?;

    let mut progress = ExportProgress::default();

    for item in &plan.items {
        if !should_continue() {
            return Err(ExportError::Cancelled);
        }

        let logical = destination.join(&item.relative);
        let target = match options.delivery {
            ExportDelivery::Shortcut => native_shortcut_path(&logical),
            ExportDelivery::Copy => logical,
        };
        if let Some(parent) = target.parent() {
            write.create_folders(destination, parent)?;
        }
        read.check(&item.source)?;

        let final_target = match (target.exists(), options.existing) {
            (true, ExistingFilePolicy::Skip) => {
                progress.files_skipped += 1;
                on_progress(progress);
                continue;
            }
            (true, ExistingFilePolicy::Rename) => next_free_name(&target),
            _ => target,
        };
        // An existing file is overwritten in place; a link there would carry
        // the write to wherever it points.
        if confinement.write.is_some() && final_target.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(ExportError::Outside(final_target.display().to_string()));
        }

        match options.delivery {
            ExportDelivery::Shortcut => create_native_shortcut(&item.source, &final_target)?,
            ExportDelivery::Copy => copy_original(&item.source, &final_target, options.preserve_metadata)?,
        }

        progress.files_done += 1;
        progress.bytes_done += std::fs::metadata(&final_target)
            .map(|metadata| metadata.len())
            .unwrap_or(0);
        on_progress(progress);
    }

    if options.write_manifest {
        // Best effort: a manifest that could not be written is worth a log
        // line, not a failed export of files already written successfully.
        if let Err(e) = write_manifest(plan, destination, options.delivery) {
            tracing::warn!(error = %e, "could not write the sorting report");
        }
    }

    Ok(progress)
}

/// The name of the one file an export creates that is not an exported media
/// file. Prefixed with `_` so it sorts above the group folders.
pub const MANIFEST_FILENAME: &str = "_sorting-report.txt";

/// Writes a plain-text list of every folder and the files in it, with the
/// source path each one came from. This is what makes an exported NAS folder
/// self-describing once it leaves the app.
pub fn write_manifest(plan: &ExportPlan, destination: &Path, delivery: ExportDelivery) -> std::io::Result<()> {
    use std::fmt::Write as _;

    let mut report = String::new();
    let _ = writeln!(report, "SKWAD Media Organiser — sorting report");
    let _ = writeln!(report, "Destination : {}", destination.display());
    let _ = writeln!(report, "Folders     : {}", plan.folders.len());
    let _ = writeln!(report, "Files       : {}", plan.items.len());
    let _ = writeln!(
        report,
        "{}",
        match delivery {
            ExportDelivery::Shortcut => "\nNative shortcuts were created. No original media was copied or modified.\n",
            ExportDelivery::Copy => "\nOriginals were copied here. The source media was only read, never modified.\n",
        }
    );

    let mut current = String::new();
    for item in &plan.items {
        let folder = item
            .relative
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        if folder != current {
            let _ = writeln!(report, "\n[{folder}]");
            current = folder;
        }
        let name = item.relative.file_name().unwrap_or_default().to_string_lossy();
        let _ = writeln!(report, "  {name}\t<- {}", item.source.display());
    }

    std::fs::write(destination.join(MANIFEST_FILENAME), report)
}

fn next_free_name(target: &Path) -> PathBuf {
    let parent = target.parent().unwrap_or(Path::new("."));
    let stem = target
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let extension = target.extension().map(|e| e.to_string_lossy().to_string());

    for n in 2..10_000 {
        let candidate = match &extension {
            Some(ext) => parent.join(format!("{stem} ({n}).{ext}")),
            None => parent.join(format!("{stem} ({n})")),
        };
        if !candidate.exists() {
            return candidate;
        }
    }
    target.to_path_buf()
}

/// Copies one original into the destination folder.
///
/// A partial copy is deleted rather than left behind: a truncated file that
/// looks like a real export is worse than an obvious failure, and `Skip`
/// re-runs would treat the stub as already done.
fn copy_original(source: &Path, target: &Path, preserve_timestamps: bool) -> Result<()> {
    if let Err(e) = std::fs::copy(source, target) {
        let _ = std::fs::remove_file(target);
        return Err(ExportError::Io {
            path: target.display().to_string(),
            message: format!("could not copy {}: {e}", source.display()),
        });
    }

    if preserve_timestamps {
        // Best effort: the copy itself succeeded, and a file with today's
        // timestamp is not worth failing an export over.
        if let Err(e) = apply_source_timestamps(source, target) {
            tracing::warn!(file = %target.display(), error = %e, "could not preserve the original timestamps");
        }
    }
    Ok(())
}

fn apply_source_timestamps(source: &Path, target: &Path) -> std::io::Result<()> {
    let metadata = std::fs::metadata(source)?;
    let mut times = std::fs::FileTimes::new().set_modified(metadata.modified()?);
    if let Ok(accessed) = metadata.accessed() {
        times = times.set_accessed(accessed);
    }
    std::fs::File::options().write(true).open(target)?.set_times(times)
}

fn native_shortcut_path(logical: &Path) -> PathBuf {
    let name = logical.file_name().unwrap_or_default().to_string_lossy();
    #[cfg(target_os = "windows")]
    let shortcut_name = format!("{name}.lnk");
    #[cfg(target_os = "macos")]
    let shortcut_name = format!("{name}.alias");
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let shortcut_name = format!("{name}.desktop");
    logical.with_file_name(shortcut_name)
}

#[cfg(target_os = "windows")]
fn create_native_shortcut(source: &Path, target: &Path) -> Result<()> {
    use windows::{
        core::{Interface, HSTRING, PCWSTR},
        Win32::{
            System::Com::{
                CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
                COINIT_APARTMENTTHREADED,
            },
            UI::Shell::{IShellLinkW, ShellLink},
        },
    };

    let source_text = HSTRING::from(source.as_os_str());
    let target_text = HSTRING::from(target.as_os_str());
    let result = unsafe {
        let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok();
        if let Err(error) = initialized {
            return Err(ExportError::Io {
                path: target.display().to_string(),
                message: error.to_string(),
            });
        }
        let operation = (|| -> windows::core::Result<()> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(PCWSTR(source_text.as_ptr()))?;
            let persist: IPersistFile = link.cast()?;
            persist.Save(PCWSTR(target_text.as_ptr()), true)?;
            Ok(())
        })();
        CoUninitialize();
        operation
    };
    result.map_err(|error| ExportError::Io {
        path: target.display().to_string(),
        message: error.to_string(),
    })
}

#[cfg(target_os = "macos")]
fn create_native_shortcut(source: &Path, target: &Path) -> Result<()> {
    let status = std::process::Command::new("osascript")
        .args(["-e", "on run argv", "-e", "tell application \"Finder\" to make alias file to POSIX file (item 1 of argv) at POSIX file (item 2 of argv)", "-e", "end run", "--"])
        .arg(source)
        .arg(target.parent().unwrap_or_else(|| Path::new(".")))
        .status()
        .map_err(|error| ExportError::Io { path: target.display().to_string(), message: error.to_string() })?;
    if !status.success() {
        return Err(ExportError::Io {
            path: target.display().to_string(),
            message: "Finder could not create the alias".into(),
        });
    }
    let created = target
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(source.file_name().unwrap_or_default());
    std::fs::rename(&created, target).map_err(|error| ExportError::Io {
        path: target.display().to_string(),
        message: error.to_string(),
    })
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn create_native_shortcut(_source: &Path, target: &Path) -> Result<()> {
    Err(ExportError::Io {
        path: target.display().to_string(),
        message: "native shortcut export is currently supported on Windows and macOS".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, is_video: bool) -> SourceFile {
        SourceFile {
            path: PathBuf::from(format!("C:\\shoot\\{name}")),
            filename: name.to_string(),
            is_video,
            size: 1024,
        }
    }

    fn groups() -> Vec<ExportGroup> {
        vec![
            ExportGroup {
                name: "Jonathan".into(),
                files: vec![file("IMG_0231.JPG", false), file("Final.mp4", true)],
            },
            ExportGroup {
                name: "Mavi".into(),
                files: vec![file("IMG_0231.JPG", false)],
            },
        ]
    }

    #[test]
    fn plans_the_folder_structure_from_the_spec() {
        let plan = plan(&groups(), &ExportOptions::default());
        let relatives: Vec<String> = plan
            .items
            .iter()
            .map(|i| i.relative.to_string_lossy().replace('\\', "/"))
            .collect();

        assert!(relatives.contains(&"Jonathan/Photos/IMG_0231.JPG".to_string()));
        assert!(relatives.contains(&"Jonathan/Videos/Final.mp4".to_string()));
        assert!(relatives.contains(&"Mavi/Photos/IMG_0231.JPG".to_string()));
        assert_eq!(plan.total_bytes(), 3 * 1024);
    }

    #[test]
    fn photos_and_videos_can_share_one_folder() {
        let options = ExportOptions {
            split_photos_videos: false,
            ..Default::default()
        };
        let plan = plan(&groups(), &options);
        let relatives: Vec<String> = plan
            .items
            .iter()
            .map(|i| i.relative.to_string_lossy().replace('\\', "/"))
            .collect();
        assert!(relatives.contains(&"Jonathan/IMG_0231.JPG".to_string()));
        assert!(relatives.contains(&"Jonathan/Final.mp4".to_string()));
    }

    #[test]
    fn the_same_filename_in_two_players_folders_is_not_renamed() {
        // Deduplication is per folder, so both players keep the original name.
        let plan = plan(&groups(), &ExportOptions::default());
        let count = plan
            .items
            .iter()
            .filter(|i| i.relative.file_name().unwrap() == "IMG_0231.JPG")
            .count();
        assert_eq!(count, 2);
    }

    #[test]
    fn duplicates_within_one_folder_are_renamed() {
        let groups = vec![ExportGroup {
            name: "Jonathan".into(),
            files: vec![file("IMG_0231.JPG", false), file("IMG_0231.JPG", false)],
        }];
        let plan = plan(&groups, &ExportOptions::default());
        let names: Vec<String> = plan
            .items
            .iter()
            .map(|i| i.relative.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, vec!["IMG_0231.JPG", "IMG_0231 (2).JPG"]);
    }

    #[test]
    fn unsafe_player_names_become_safe_folders() {
        let groups = vec![ExportGroup {
            name: "Team/Player: A?".into(),
            files: vec![file("a.jpg", false)],
        }];
        let plan = plan(&groups, &ExportOptions::default());
        let path = plan.items[0].relative.to_string_lossy().replace('\\', "/");
        assert!(path.starts_with("Team_Player_ A_/"), "got {path}");
    }

    #[test]
    fn empty_groups_are_dropped() {
        let groups = vec![ExportGroup {
            name: "Nobody".into(),
            files: vec![],
        }];
        assert!(plan(&groups, &ExportOptions::default()).is_empty());
    }

    #[test]
    fn the_default_export_is_driven_by_the_editors_groups() {
        // The product's normal path: whatever the editor named in the app is
        // what lands on disk. Nothing about `plan` is album-specific.
        assert_eq!(ExportOptions::default().mode, ExportMode::Groups);
        let plan = plan(
            &[ExportGroup {
                name: "Day 2 — Jonathan".into(),
                files: vec![file("IMG_0231.JPG", false)],
            }],
            &ExportOptions::default(),
        );
        let path = plan.items[0].relative.to_string_lossy().replace('\\', "/");
        assert_eq!(path, "Day 2 — Jonathan/Photos/IMG_0231.JPG");
    }

    #[test]
    fn the_manifest_lists_every_folder_and_its_source_paths() {
        let source_dir = tempfile::tempdir().unwrap();
        let dest_dir = tempfile::tempdir().unwrap();
        let source_file = source_dir.path().join("IMG_0231.JPG");
        std::fs::write(&source_file, b"bytes").unwrap();

        let plan = ExportPlan {
            items: vec![ExportItem {
                source: source_file,
                relative: PathBuf::from("Jonathan").join("Photos").join("IMG_0231.JPG"),
                size: 5,
            }],
            folders: vec!["Jonathan/Photos".into()],
        };

        execute(&plan, dest_dir.path(), &ExportOptions::default(), || true, |_| {}).unwrap();

        let report = std::fs::read_to_string(dest_dir.path().join(MANIFEST_FILENAME)).unwrap();
        assert!(report.contains("Jonathan"));
        assert!(report.contains("IMG_0231.JPG"));
        assert!(report.contains("No original media was copied or modified"));
    }

    #[test]
    fn the_manifest_can_be_turned_off() {
        let source_dir = tempfile::tempdir().unwrap();
        let dest_dir = tempfile::tempdir().unwrap();
        let source_file = source_dir.path().join("a.jpg");
        std::fs::write(&source_file, b"x").unwrap();

        let plan = ExportPlan {
            items: vec![ExportItem {
                source: source_file,
                relative: PathBuf::from("Jonathan").join("a.jpg"),
                size: 1,
            }],
            folders: vec!["Jonathan".into()],
        };
        let options = ExportOptions {
            write_manifest: false,
            ..Default::default()
        };
        execute(&plan, dest_dir.path(), &options, || true, |_| {}).unwrap();
        assert!(!dest_dir.path().join(MANIFEST_FILENAME).exists());
    }

    #[test]
    fn exporting_into_the_source_folder_is_refused() {
        let source = PathBuf::from("C:\\BGMS_Final_Shoot");
        assert!(validate_destination(Path::new("C:\\BGMS_Final_Shoot"), std::slice::from_ref(&source)).is_err());
        assert!(
            validate_destination(Path::new("C:\\BGMS_Final_Shoot\\Export"), std::slice::from_ref(&source)).is_err()
        );
        assert!(validate_destination(Path::new("D:\\Export"), &[source]).is_ok());
    }

    #[test]
    fn execute_creates_shortcuts_and_leaves_the_source_alone() {
        let source_dir = tempfile::tempdir().unwrap();
        let dest_dir = tempfile::tempdir().unwrap();

        let source_file = source_dir.path().join("IMG_0231.JPG");
        std::fs::write(&source_file, b"original bytes").unwrap();

        let plan = ExportPlan {
            items: vec![ExportItem {
                source: source_file.clone(),
                relative: PathBuf::from("Jonathan").join("Photos").join("IMG_0231.JPG"),
                size: 14,
            }],
            folders: vec!["Jonathan/Photos".into()],
        };

        let progress = execute(&plan, dest_dir.path(), &ExportOptions::default(), || true, |_| {}).unwrap();
        assert_eq!(progress.files_done, 1);

        let exported = native_shortcut_path(&dest_dir.path().join("Jonathan").join("Photos").join("IMG_0231.JPG"));
        assert!(exported.is_file());
        // The source must be untouched and still present.
        assert_eq!(std::fs::read(&source_file).unwrap(), b"original bytes");
    }

    /// Builds a one-file plan whose source holds `contents`.
    fn single_file_plan(source_dir: &Path, contents: &[u8]) -> (PathBuf, ExportPlan) {
        let source_file = source_dir.join("IMG_0231.JPG");
        std::fs::write(&source_file, contents).unwrap();
        let plan = ExportPlan {
            items: vec![ExportItem {
                source: source_file.clone(),
                relative: PathBuf::from("Jonathan").join("Photos").join("IMG_0231.JPG"),
                size: contents.len() as u64,
            }],
            folders: vec!["Jonathan/Photos".into()],
        };
        (source_file, plan)
    }

    fn copy_options() -> ExportOptions {
        ExportOptions {
            delivery: ExportDelivery::Copy,
            ..Default::default()
        }
    }

    /// Points `link` at the folder `target`: a junction on Windows, which
    /// needs no privilege, and a symbolic link elsewhere.
    fn link_folder(link: &Path, target: &Path) {
        #[cfg(windows)]
        {
            let status = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .stdout(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(status.success(), "mklink /J failed");
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
    }

    /// Task 05: the destination was checked when the export was asked for,
    /// but a folder inside it is swapped for a link to somewhere else before
    /// the files are written. The check at the moment of writing refuses it.
    #[test]
    fn a_folder_swapped_for_a_link_outside_the_output_roots_is_not_written_through() {
        let source_dir = tempfile::tempdir().unwrap();
        let output = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let (source_file, plan) = single_file_plan(source_dir.path(), b"original bytes");
        link_folder(&output.path().join("Jonathan"), outside.path());

        let confinement = Confinement {
            read: Some(vec![source_dir.path().to_path_buf()]),
            write: Some(vec![output.path().to_path_buf()]),
        };
        let result = execute_within(&plan, output.path(), &copy_options(), &confinement, || true, |_| {});

        assert!(matches!(result, Err(ExportError::Outside(_))), "{result:?}");
        assert_eq!(
            std::fs::read_dir(outside.path()).unwrap().count(),
            0,
            "nothing was written outside the output roots"
        );
        assert_eq!(std::fs::read(&source_file).unwrap(), b"original bytes");
    }

    /// Task 05: a source folder swapped for a link to a private folder. The
    /// file the export would read is checked against the media roots first.
    #[test]
    fn a_source_reached_through_a_link_outside_the_media_roots_is_not_read() {
        let media = tempfile::tempdir().unwrap();
        let private = tempfile::tempdir().unwrap();
        let output = tempfile::tempdir().unwrap();
        std::fs::write(private.path().join("IMG_0231.JPG"), b"private bytes").unwrap();
        link_folder(&media.path().join("day-1"), private.path());
        let plan = ExportPlan {
            items: vec![ExportItem {
                source: media.path().join("day-1").join("IMG_0231.JPG"),
                relative: PathBuf::from("Jonathan").join("IMG_0231.JPG"),
                size: 13,
            }],
            folders: vec!["Jonathan".into()],
        };

        let confinement = Confinement {
            read: Some(vec![media.path().to_path_buf()]),
            write: Some(vec![output.path().to_path_buf()]),
        };
        let result = execute_within(&plan, output.path(), &copy_options(), &confinement, || true, |_| {});

        assert!(matches!(result, Err(ExportError::Outside(_))), "{result:?}");
        assert!(!output.path().join("Jonathan").join("IMG_0231.JPG").exists());
    }

    /// With no output root at all, nothing is written, not even the folder.
    #[test]
    fn an_export_with_no_output_root_writes_nothing() {
        let source_dir = tempfile::tempdir().unwrap();
        let output = tempfile::tempdir().unwrap();
        let (_source_file, plan) = single_file_plan(source_dir.path(), b"original bytes");
        let destination = output.path().join("sorted");

        let confinement = Confinement {
            read: None,
            write: Some(Vec::new()),
        };
        let result = execute_within(&plan, &destination, &copy_options(), &confinement, || true, |_| {});

        assert!(matches!(result, Err(ExportError::Outside(_))), "{result:?}");
        assert!(!destination.exists());
    }

    /// Inside the roots, a confined export behaves exactly as before.
    #[test]
    fn a_confined_export_inside_the_roots_is_written() {
        let source_dir = tempfile::tempdir().unwrap();
        let output = tempfile::tempdir().unwrap();
        let (_source_file, plan) = single_file_plan(source_dir.path(), b"original bytes");
        let confinement = Confinement {
            read: Some(vec![source_dir.path().to_path_buf()]),
            write: Some(vec![output.path().to_path_buf()]),
        };
        let destination = output.path().join("day-1");

        let progress = execute_within(&plan, &destination, &copy_options(), &confinement, || true, |_| {}).unwrap();

        assert_eq!(progress.files_done, 1);
        let exported = destination.join("Jonathan").join("Photos").join("IMG_0231.JPG");
        assert_eq!(std::fs::read(exported).unwrap(), b"original bytes");
    }

    #[test]
    fn copy_delivery_writes_the_real_file_not_a_shortcut() {
        let source_dir = tempfile::tempdir().unwrap();
        let dest_dir = tempfile::tempdir().unwrap();
        let (source_file, plan) = single_file_plan(source_dir.path(), b"original bytes");

        let progress = execute(&plan, dest_dir.path(), &copy_options(), || true, |_| {}).unwrap();

        // The exported file keeps its own name — no .lnk/.alias wrapper — and
        // holds the actual bytes, so the folder works without the original.
        let exported = dest_dir.path().join("Jonathan").join("Photos").join("IMG_0231.JPG");
        assert_eq!(std::fs::read(&exported).unwrap(), b"original bytes");
        assert!(
            !native_shortcut_path(&exported).exists(),
            "copy mode must not also leave a shortcut"
        );
        assert_eq!(progress.files_done, 1);
        assert_eq!(progress.bytes_done, 14, "progress should count real copied bytes");
        // The source is still untouched.
        assert_eq!(std::fs::read(&source_file).unwrap(), b"original bytes");
    }

    #[test]
    fn copy_delivery_can_preserve_the_originals_timestamps() {
        let source_dir = tempfile::tempdir().unwrap();
        let dest_dir = tempfile::tempdir().unwrap();
        let (source_file, plan) = single_file_plan(source_dir.path(), b"original bytes");

        // Backdate the source so "same as the original" is distinguishable
        // from "written just now".
        let backdated = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        std::fs::File::options()
            .write(true)
            .open(&source_file)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(backdated))
            .unwrap();

        execute(&plan, dest_dir.path(), &copy_options(), || true, |_| {}).unwrap();

        let exported = dest_dir.path().join("Jonathan").join("Photos").join("IMG_0231.JPG");
        let copied = std::fs::metadata(&exported).unwrap().modified().unwrap();
        let original = std::fs::metadata(&source_file).unwrap().modified().unwrap();
        assert_eq!(copied, original);
    }

    #[test]
    fn rerunning_a_copy_export_skips_what_is_already_there() {
        let source_dir = tempfile::tempdir().unwrap();
        let dest_dir = tempfile::tempdir().unwrap();
        let (_source_file, plan) = single_file_plan(source_dir.path(), b"original bytes");

        execute(&plan, dest_dir.path(), &copy_options(), || true, |_| {}).unwrap();
        let again = execute(&plan, dest_dir.path(), &copy_options(), || true, |_| {}).unwrap();

        assert_eq!(again.files_done, 0);
        assert_eq!(again.files_skipped, 1, "a second run must not re-copy gigabytes");
    }

    #[test]
    fn the_manifest_says_which_kind_of_export_this_was() {
        let dest_dir = tempfile::tempdir().unwrap();
        let plan = ExportPlan {
            items: vec![],
            folders: vec!["Jonathan".into()],
        };

        write_manifest(&plan, dest_dir.path(), ExportDelivery::Copy).unwrap();
        let report = std::fs::read_to_string(dest_dir.path().join(MANIFEST_FILENAME)).unwrap();
        assert!(report.contains("copied here"), "got: {report}");

        write_manifest(&plan, dest_dir.path(), ExportDelivery::Shortcut).unwrap();
        let report = std::fs::read_to_string(dest_dir.path().join(MANIFEST_FILENAME)).unwrap();
        assert!(report.contains("Native shortcuts"), "got: {report}");
    }

    #[test]
    fn rerunning_an_export_skips_what_is_already_there() {
        let source_dir = tempfile::tempdir().unwrap();
        let dest_dir = tempfile::tempdir().unwrap();
        let source_file = source_dir.path().join("a.jpg");
        std::fs::write(&source_file, b"x").unwrap();

        let plan = ExportPlan {
            items: vec![ExportItem {
                source: source_file,
                relative: PathBuf::from("Jonathan").join("a.jpg"),
                size: 1,
            }],
            folders: vec!["Jonathan".into()],
        };
        let options = ExportOptions {
            existing: ExistingFilePolicy::Skip,
            ..Default::default()
        };

        assert_eq!(
            execute(&plan, dest_dir.path(), &options, || true, |_| {})
                .unwrap()
                .files_done,
            1
        );
        let second = execute(&plan, dest_dir.path(), &options, || true, |_| {}).unwrap();
        assert_eq!(second.files_done, 0);
        assert_eq!(second.files_skipped, 1);
    }

    #[test]
    fn cancellation_stops_the_run() {
        let source_dir = tempfile::tempdir().unwrap();
        let dest_dir = tempfile::tempdir().unwrap();
        let source_file = source_dir.path().join("a.jpg");
        std::fs::write(&source_file, b"x").unwrap();

        let plan = ExportPlan {
            items: vec![ExportItem {
                source: source_file,
                relative: PathBuf::from("Jonathan").join("a.jpg"),
                size: 1,
            }],
            folders: vec![],
        };

        let result = execute(&plan, dest_dir.path(), &ExportOptions::default(), || false, |_| {});
        assert!(matches!(result, Err(ExportError::Cancelled)));
    }
}
