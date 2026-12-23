//! Keeps the paths a command is given inside the folders this server may use.
//!
//! The folder browser (`/api/fs/*`) only shows what is inside the media
//! roots, but a browser is a convenience, not a gate: a signed-in caller can
//! post any path straight to `/api/invoke/create_shoot`. So every command
//! that takes a path is checked here before it runs, against the same
//! [`Reach`] the browser uses:
//!
//! * a path to **read** (a shoot's source, reference photos, a roster file)
//!   must exist and sit inside [`ServerConfig::read_reach`], the media roots;
//! * a path to **write** (an export or a published catalogue) must sit
//!   inside [`ServerConfig::write_reach`], the explicitly configured output
//!   roots. It does not have to exist yet.
//!
//! `..`, symlinks and absolute paths elsewhere fail closed, and an accepted
//! path is replaced by its canonical form, so the command works on the
//! folder that was checked and not on another spelling of it. Loopback
//! servers without media roots allow local reads. Client-selected writes
//! always require distinct output roots.
//!
//! The check and the command are two steps, so a folder swapped for a link
//! between them is not caught here. Closing that needs the files opened
//! relative to the checked folder, which the commands do not do yet.
//!
//! Adding a command that takes a path means adding it to [`READS`] or to
//! [`WRITES`]; a test fails until it is in one of them.
//!
//! [`ServerConfig::read_reach`]: crate::config::ServerConfig::read_reach
//! [`ServerConfig::write_reach`]: crate::config::ServerConfig::write_reach

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::catalogues::INBOX;
use crate::config::{resolve_within_roots, JailError, Reach};

/// Commands that read from a path the caller names, and the JSON arguments
/// (camelCase, as they arrive) that hold those paths. An argument may be one
/// path or a list of them.
pub const READS: &[(&str, &[&str])] = &[
    ("create_shoot", &["sourcePath"]),
    ("enroll_person", &["photoPaths", "videoPath"]),
    ("enroll_people_from_directory", &["root"]),
    ("preview_roster_file", &["path"]),
    ("load_skwad", &["path"]),
    ("approve_catalogue_library", &["root"]),
];

/// Commands that write to a path the caller names. A blank destination is
/// left alone: `publish_skwad` reads it as "the server's own outbox".
pub const WRITES: &[(&str, &[&str])] = &[
    ("preview_export", &["destination"]),
    ("start_export", &["destination"]),
    ("preview_collection_export", &["destination"]),
    ("start_collection_export", &["destination"]),
    ("publish_skwad", &["destination"]),
];

/// Whether `command` has a path argument at all.
pub fn applies(command: &str) -> bool {
    READS.iter().chain(WRITES).any(|(name, _)| *name == command)
}

/// Checks and canonicalises the path arguments of `command` in place.
///
/// `library_root` is the server's own data folder: a catalogue a client
/// uploads lands in its inbox, which `load_skwad` must be able to read even
/// though it is not a media root.
pub fn confine_arguments(
    command: &str,
    args: &mut Value,
    read: &Reach,
    write: impl Fn() -> Result<Reach, JailError>,
    library_root: &Path,
) -> Result<(), JailError> {
    if let Some((_, names)) = READS.iter().find(|(name, _)| *name == command) {
        if let Some(mut roots) = roots_of(read) {
            if command == "load_skwad" {
                roots.push(library_root.join(INBOX));
            }
            each_path(args, names, |path| {
                Ok(resolve_within_roots(Path::new(path), &roots)?
                    .to_string_lossy()
                    .into_owned())
            })?;
        }
    }
    if let Some((_, names)) = WRITES.iter().find(|(name, _)| *name == command) {
        // A catalogue without a destination uses the server-owned outbox.
        each_path(args, names, |path| {
            if command == "publish_skwad" && path.trim().is_empty() {
                return Ok(path.to_owned());
            }
            let reach = write()?;
            Ok(reach.resolve_new(Path::new(path))?.to_string_lossy().into_owned())
        })?;
    }
    Ok(())
}

/// `connect_share` hands a NAS password to Windows, so it is only for a share
/// that holds one of this server's media folders: nobody can use the server
/// to send a login to some other machine. The share is not opened here (it
/// is the share that cannot be opened yet), only compared with the roots.
pub fn confine_share(args: &Value, read: &Reach) -> Result<(), JailError> {
    let text = |name: &str| args.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
    let (host, share) = (text("host"), text("share"));
    let shown = format!(r"\\{host}\{share}");
    match read {
        Reach::Anywhere => Ok(()),
        Reach::Nowhere => Err(JailError::NoRoots),
        Reach::Within(roots) => {
            let held = roots
                .iter()
                .any(|root| skwad_app_core::netshare::share_holds_folder(&host, &share, &root.to_string_lossy()));
            if held { Ok(()) } else { Err(JailError::Outside(shown)) }
        }
    }
}

/// The folders a reach allows, or `None` when it allows everything. A reach
/// of nowhere is an empty list, which refuses every path.
fn roots_of(reach: &Reach) -> Option<Vec<PathBuf>> {
    match reach {
        Reach::Anywhere => None,
        Reach::Within(roots) => Some(roots.clone()),
        Reach::Nowhere => Some(Vec::new()),
    }
}

/// Runs `check` over every path held by the named arguments and stores what
/// it answers. Anything that is not a string or a list of strings is left
/// for the command's own argument check, which refuses it.
fn each_path(
    args: &mut Value,
    names: &[&str],
    mut check: impl FnMut(&str) -> Result<String, JailError>,
) -> Result<(), JailError> {
    let Some(object) = args.as_object_mut() else {
        return Ok(());
    };
    for name in names {
        match object.get_mut(*name) {
            Some(Value::String(path)) => *path = check(path)?,
            Some(Value::Array(items)) => {
                for item in items {
                    if let Value::String(path) = item {
                        *path = check(path)?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Folders {
        _dir: tempfile::TempDir,
        root: PathBuf,
        output: PathBuf,
        outside: PathBuf,
        library: PathBuf,
    }

    impl Folders {
        /// Media roots only: reads are held to `root`.
        fn media_only(&self) -> (Reach, Reach) {
            (Reach::Within(vec![self.root.clone()]), Reach::Nowhere)
        }

        /// Reads from `root`, writes to `output`.
        fn media_and_output(&self) -> (Reach, Reach) {
            (
                Reach::Within(vec![self.root.clone()]),
                Reach::Within(vec![self.output.clone()]),
            )
        }
    }

    fn folders() -> Folders {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("shoots");
        let output = dir.path().join("sorted");
        let outside = dir.path().join("private");
        let library = dir.path().join("library");
        std::fs::create_dir_all(root.join("day-1")).unwrap();
        std::fs::create_dir_all(&output).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(library.join(INBOX)).unwrap();
        std::fs::write(root.join("day-1").join("a.jpg"), b"x").unwrap();
        std::fs::write(outside.join("secret.csv"), b"x").unwrap();
        std::fs::write(library.join(INBOX).join("one.skwad"), b"x").unwrap();
        Folders {
            _dir: dir,
            root,
            output,
            outside,
            library,
        }
    }

    fn text(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    fn confine(f: &Folders, command: &str, args: &mut Value, reach: (Reach, Reach)) -> Result<(), JailError> {
        confine_arguments(command, args, &reach.0, || Ok(reach.1.clone()), &f.library)
    }

    #[test]
    fn a_shoot_source_inside_a_root_is_accepted_in_its_canonical_form() {
        let f = folders();
        // Spelled the long way round, but still inside the root.
        let roundabout = f.root.join("day-1").join("..").join("day-1");
        let mut args = json!({ "name": "Day 1", "sourcePath": text(&roundabout) });
        confine(&f, "create_shoot", &mut args, f.media_only()).unwrap();
        let accepted = args["sourcePath"].as_str().unwrap();
        assert!(!accepted.contains(".."), "{accepted}");
        assert!(accepted.ends_with("day-1"), "{accepted}");
        assert!(!accepted.starts_with(r"\\?\"), "{accepted}");
    }

    #[test]
    fn a_shoot_source_outside_every_root_is_refused() {
        let f = folders();
        let mut args = json!({ "name": "x", "sourcePath": text(&f.outside) });
        let refused = confine(&f, "create_shoot", &mut args, f.media_only());
        assert!(matches!(refused, Err(JailError::Outside(_))), "{refused:?}");
    }

    #[test]
    fn climbing_out_of_a_root_with_dot_dot_is_refused() {
        let f = folders();
        let escape = f.root.join("day-1").join("..").join("..").join("private");
        let mut args = json!({ "name": "x", "sourcePath": text(&escape) });
        let refused = confine(&f, "create_shoot", &mut args, f.media_only());
        assert!(matches!(refused, Err(JailError::Outside(_))), "{refused:?}");
    }

    #[test]
    fn a_folder_that_is_not_there_is_refused() {
        let f = folders();
        let mut args = json!({ "name": "x", "sourcePath": text(&f.root.join("no-such-day")) });
        let refused = confine(&f, "create_shoot", &mut args, f.media_only());
        assert!(matches!(refused, Err(JailError::Unreadable(_))), "{refused:?}");
    }

    #[test]
    fn every_path_in_a_list_is_checked() {
        let f = folders();
        let good = text(&f.root.join("day-1").join("a.jpg"));
        let bad = text(&f.outside.join("secret.csv"));
        let mut fine = json!({ "name": "p", "team": null, "photoPaths": [good.clone()], "videoPath": null });
        confine(&f, "enroll_person", &mut fine, f.media_only()).unwrap();

        let mut mixed =
            json!({ "name": "p", "team": null, "photoPaths": [good.clone(), bad.clone()], "videoPath": null });
        assert!(confine(&f, "enroll_person", &mut mixed, f.media_only()).is_err());

        let mut video = json!({ "name": "p", "team": null, "photoPaths": [good], "videoPath": bad });
        assert!(confine(&f, "enroll_person", &mut video, f.media_only()).is_err());
    }

    #[test]
    fn every_reading_command_refuses_a_path_outside_the_roots() {
        let f = folders();
        let secret = text(&f.outside.join("secret.csv"));
        let outside = text(&f.outside);
        for (command, names) in READS {
            for name in *names {
                for value in [json!(secret), json!(outside), json!([secret])] {
                    let mut args = json!({ *name: value });
                    let refused = confine(&f, command, &mut args, f.media_only());
                    assert!(refused.is_err(), "{command}.{name} accepted {args}");
                }
            }
        }
    }

    #[test]
    fn a_nas_login_is_only_sent_to_a_share_that_holds_a_media_root() {
        let roots = Reach::Within(vec![
            PathBuf::from(r"D:\footage"),
            PathBuf::from(r"\\192.168.50.20\Media\Public\SKWAD QA 20261217"),
        ]);
        let ask = |host: &str, share: &str| json!({ "host": host, "share": share, "username": "u", "password": "p" });
        assert!(confine_share(&ask("192.168.50.20", "Media"), &roots).is_ok());
        assert!(confine_share(&ask("192.168.50.20", "media"), &roots).is_ok());
        for (host, share) in [("192.168.50.20", "Other"), ("10.0.0.5", "Media"), ("", ""), ("D:", "footage")] {
            let refused = confine_share(&ask(host, share), &roots);
            assert!(matches!(refused, Err(JailError::Outside(_))), "{host} {share}: {refused:?}");
        }
        assert!(matches!(confine_share(&ask("192.168.50.20", "Media"), &Reach::Nowhere), Err(JailError::NoRoots)));
        assert!(confine_share(&json!({}), &Reach::Within(vec![])).is_err());
    }

    #[test]
    fn an_uploaded_catalogue_is_loadable_and_other_library_files_are_not() {
        let f = folders();
        let uploaded = text(&f.library.join(INBOX).join("one.skwad"));
        let mut args = json!({ "path": uploaded, "passphrase": null });
        confine(&f, "load_skwad", &mut args, f.media_only()).unwrap();

        // The inbox is opened for `load_skwad` only, and only the inbox.
        std::fs::create_dir_all(f.library.join("auth")).unwrap();
        std::fs::write(f.library.join("auth").join("credentials.json"), b"{}").unwrap();
        let credentials = text(&f.library.join("auth").join("credentials.json"));
        let mut args = json!({ "path": credentials, "passphrase": null });
        assert!(confine(&f, "load_skwad", &mut args, f.media_only()).is_err());
        let mut args = json!({ "path": uploaded });
        assert!(confine(&f, "preview_roster_file", &mut args, f.media_only()).is_err());
    }

    #[test]
    fn an_export_may_be_written_inside_the_output_roots_and_nowhere_else() {
        let f = folders();
        for command in ["preview_export", "start_export"] {
            // A folder that does not exist yet, which is the usual case.
            let new = f.output.join("day-1").join("by-player");
            let mut args = json!({ "shootId": 1, "destination": text(&new), "options": {} });
            confine(&f, command, &mut args, f.media_and_output()).unwrap();
            let accepted = args["destination"].as_str().unwrap();
            assert!(
                accepted.ends_with("by-player") && !accepted.starts_with(r"\\?\"),
                "{accepted}"
            );

            for refused in [
                f.outside.join("exported"),
                f.outside.clone(),
                // With output roots set, the media roots are not a place to write.
                f.root.join("exported"),
                f.output.join("..").join("private").join("exported"),
                f.output.join("not-yet").join("..").join("..").join("private"),
            ] {
                let mut args = json!({ "shootId": 1, "destination": text(&refused), "options": {} });
                let outcome = confine(&f, command, &mut args, f.media_and_output());
                assert!(outcome.is_err(), "{command} accepted {refused:?}");
            }
        }
    }

    #[test]
    fn without_output_roots_an_export_is_refused() {
        let f = folders();
        for root in [&f.root, &f.output] {
            let mut args = json!({ "shootId": 1, "destination": text(&root.join("exported")), "options": {} });
            let result = confine_arguments("start_export", &mut args, &f.media_only().0,
                || Err(JailError::NoOutputRoots), &f.library);
            assert!(matches!(result, Err(JailError::NoOutputRoots)));
        }
    }

    #[test]
    fn publishing_to_the_outbox_needs_no_path_and_a_chosen_path_is_confined() {
        let f = folders();
        // Blank means the server's own outbox, and stays blank.
        for blank in ["", "   "] {
            let mut args = json!({ "shootId": 1, "destination": blank, "passphrase": "p" });
            confine(&f, "publish_skwad", &mut args, f.media_and_output()).unwrap();
            assert_eq!(args["destination"], json!(blank));
            // Even on a server that will open no folder for a client.
            confine(&f, "publish_skwad", &mut args, (Reach::Nowhere, Reach::Nowhere)).unwrap();
        }
        let mut args = json!({ "shootId": 1, "destination": text(&f.output.join("day-1.skwad")), "passphrase": "p" });
        confine(&f, "publish_skwad", &mut args, f.media_and_output()).unwrap();
        let mut args = json!({ "shootId": 1, "destination": text(&f.outside.join("day-1.skwad")), "passphrase": "p" });
        assert!(confine(&f, "publish_skwad", &mut args, f.media_and_output()).is_err());
    }

    #[test]
    fn a_network_server_without_roots_refuses_every_path() {
        let f = folders();
        let nowhere = || (Reach::Nowhere, Reach::Nowhere);
        // Folders that exist and would be fine anywhere else.
        let inside = text(&f.root.join("day-1"));
        for (command, names) in READS.iter().chain(WRITES) {
            for name in *names {
                let mut args = json!({ *name: inside });
                let refused = confine(&f, command, &mut args, nowhere());
                assert!(
                    matches!(refused, Err(JailError::NoRoots)) || *command == "load_skwad",
                    "{command}.{name}: {refused:?}"
                );
                assert!(refused.is_err(), "{command}.{name} accepted a path");
            }
        }
        // The one thing it still reads is a catalogue a client uploaded to it.
        let uploaded = text(&f.library.join(INBOX).join("one.skwad"));
        let mut args = json!({ "path": uploaded, "passphrase": null });
        confine(&f, "load_skwad", &mut args, nowhere()).unwrap();
    }

    #[test]
    fn a_loopback_server_without_media_roots_keeps_local_reads() {
        let f = folders();
        let before = json!({ "name": "x", "sourcePath": text(&f.outside.join("..").join("private")) });
        let mut args = before.clone();
        confine(&f, "create_shoot", &mut args, (Reach::Anywhere, Reach::Nowhere)).unwrap();
        assert_eq!(args, before, "the argument is not even respelled");
    }

    #[test]
    fn other_commands_and_other_arguments_are_untouched() {
        let f = folders();
        let before = json!({ "shootId": 1, "name": text(&f.outside) });
        let mut args = before.clone();
        confine(&f, "rename_shoot", &mut args, f.media_only()).unwrap();
        assert_eq!(args, before);
        assert!(!applies("rename_shoot"));
        assert!(applies("create_shoot") && applies("start_export"));
        // The shoot's *name* may be anything; only its source is a path.
        let mut args = json!({ "name": text(&f.outside), "sourcePath": text(&f.root) });
        confine(&f, "create_shoot", &mut args, f.media_only()).unwrap();
        assert_eq!(args["name"], json!(text(&f.outside)));
    }

    /// Reads the command table itself, so a new command that takes a path
    /// cannot be added without deciding how it is confined.
    #[test]
    fn every_path_argument_in_the_registry_is_accounted_for() {
        let registry = include_str!("../../app-core/src/api/mod.rs");
        let looks_like_a_path = |argument: &str| {
            argument == "path"
                || argument == "root"
                || argument == "destination"
                || argument.ends_with("_path")
                || argument.ends_with("_paths")
                || argument.ends_with("_dir")
                || argument.ends_with("_folder")
        };
        let camel = |snake: &str| {
            let mut out = String::new();
            let mut upper = false;
            for c in snake.chars() {
                if c == '_' {
                    upper = true;
                } else if upper {
                    out.extend(c.to_uppercase());
                    upper = false;
                } else {
                    out.push(c);
                }
            }
            out
        };
        let mut seen = 0;
        for line in registry.lines().map(str::trim) {
            // `name(arg: Type, …) -> Return = path;`
            let Some((head, _)) = line.split_once(") -> ") else {
                continue;
            };
            let Some((command, arguments)) = head.split_once('(') else {
                continue;
            };
            if !line.ends_with(';') || command.contains(' ') || !line.contains(" = $crate::") {
                continue;
            }
            for argument in arguments.split(',').filter_map(|a| a.split(':').next()).map(str::trim) {
                if !looks_like_a_path(argument) {
                    continue;
                }
                seen += 1;
                let name = camel(argument);
                let listed = READS
                    .iter()
                    .chain(WRITES)
                    .any(|(c, names)| *c == command && names.contains(&name.as_str()));
                assert!(
                    listed,
                    "`{command}` takes the path argument `{name}`: add it to READS or to WRITES"
                );
            }
        }
        let listed: usize = READS.iter().chain(WRITES).map(|(_, names)| names.len()).sum();
        assert_eq!(seen, listed, "the tables name an argument the registry does not have");
    }
}
