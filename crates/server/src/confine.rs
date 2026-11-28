//! Keeps the paths a command is given inside the folders this server may read.
//!
//! The folder browser (`/api/fs/*`) only shows what is inside the media
//! roots, but a browser is a convenience, not a gate: a signed-in caller can
//! post any path straight to `/api/invoke/create_shoot`. So the commands that
//! read a file or folder named by the caller are checked here, with the same
//! rule the browser uses, before they run:
//!
//! * no media roots configured: anything this machine can read, exactly as
//!   the browser allows (and as the start-up warning says);
//! * media roots configured: the path is canonicalised and must sit inside
//!   one of them, so `..`, symlinks and absolute paths elsewhere fail closed.
//!
//! An accepted path is replaced by its canonical form, so the command works
//! on the folder that was checked and not on another spelling of it.
//!
//! Adding a command that takes a path means adding it to [`CONFINED`] or to
//! [`NOT_CONFINED`]; a test fails until it is in one of them.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::catalogues::INBOX;
use crate::config::{resolve_within_roots, JailError};

/// Commands that read from a path the caller names, and the JSON arguments
/// (camelCase, as they arrive) that hold those paths. An argument may be one
/// path or a list of them.
pub const CONFINED: &[(&str, &[&str])] = &[
    ("create_shoot", &["sourcePath"]),
    ("enroll_person", &["photoPaths", "videoPath"]),
    ("enroll_people_from_directory", &["root"]),
    ("preview_roster_file", &["path"]),
    ("load_skwad", &["path"]),
    ("approve_catalogue_library", &["root"]),
];

/// Path arguments that are deliberately left alone, and why. These name
/// where something is *written*; they are not covered by the media roots,
/// which say where shoots may be read from.
pub const NOT_CONFINED: &[(&str, &str, &str)] = &[
    (
        "preview_export",
        "destination",
        "an export goes wherever the editor wants it",
    ),
    (
        "start_export",
        "destination",
        "an export goes wherever the editor wants it",
    ),
    (
        "publish_skwad",
        "destination",
        "defaults to the outbox; a chosen destination is the publisher's",
    ),
];

/// Checks and canonicalises the path arguments of `command` in place.
///
/// `library_root` is the server's own data folder: a catalogue a client
/// uploads lands in its inbox, which `load_skwad` must be able to read even
/// though it is not a media root.
pub fn confine_arguments(
    command: &str,
    args: &mut Value,
    media_roots: &[PathBuf],
    library_root: &Path,
) -> Result<(), JailError> {
    if media_roots.is_empty() {
        return Ok(());
    }
    let Some((_, names)) = CONFINED.iter().find(|(name, _)| *name == command) else {
        return Ok(());
    };
    let mut roots = media_roots.to_vec();
    if command == "load_skwad" {
        roots.push(library_root.join(INBOX));
    }
    let Some(object) = args.as_object_mut() else {
        return Ok(());
    };
    for name in *names {
        // Anything that is not a string or a list of strings is left for the
        // command's own argument check, which refuses it.
        match object.get_mut(*name) {
            Some(Value::String(path)) => *path = inside(path, &roots)?,
            Some(Value::Array(items)) => {
                for item in items {
                    if let Value::String(path) = item {
                        *path = inside(path, &roots)?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn inside(path: &str, roots: &[PathBuf]) -> Result<String, JailError> {
    Ok(resolve_within_roots(Path::new(path), roots)?
        .to_string_lossy()
        .into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Folders {
        _dir: tempfile::TempDir,
        root: PathBuf,
        outside: PathBuf,
        library: PathBuf,
    }

    fn folders() -> Folders {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("shoots");
        let outside = dir.path().join("private");
        let library = dir.path().join("library");
        std::fs::create_dir_all(root.join("day-1")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(library.join(INBOX)).unwrap();
        std::fs::write(root.join("day-1").join("a.jpg"), b"x").unwrap();
        std::fs::write(outside.join("secret.csv"), b"x").unwrap();
        std::fs::write(library.join(INBOX).join("one.skwad"), b"x").unwrap();
        Folders {
            _dir: dir,
            root,
            outside,
            library,
        }
    }

    fn text(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn a_shoot_source_inside_a_root_is_accepted_in_its_canonical_form() {
        let f = folders();
        // Spelled the long way round, but still inside the root.
        let roundabout = f.root.join("day-1").join("..").join("day-1");
        let mut args = json!({ "name": "Day 1", "sourcePath": text(&roundabout) });
        confine_arguments("create_shoot", &mut args, std::slice::from_ref(&f.root), &f.library).unwrap();
        let accepted = args["sourcePath"].as_str().unwrap();
        assert!(!accepted.contains(".."), "{accepted}");
        assert!(accepted.ends_with("day-1"), "{accepted}");
        assert!(!accepted.starts_with(r"\\?\"), "{accepted}");
    }

    #[test]
    fn a_shoot_source_outside_every_root_is_refused() {
        let f = folders();
        let mut args = json!({ "name": "x", "sourcePath": text(&f.outside) });
        let refused = confine_arguments("create_shoot", &mut args, std::slice::from_ref(&f.root), &f.library);
        assert!(matches!(refused, Err(JailError::Outside(_))), "{refused:?}");
    }

    #[test]
    fn climbing_out_of_a_root_with_dot_dot_is_refused() {
        let f = folders();
        let escape = f.root.join("day-1").join("..").join("..").join("private");
        let mut args = json!({ "name": "x", "sourcePath": text(&escape) });
        let refused = confine_arguments("create_shoot", &mut args, std::slice::from_ref(&f.root), &f.library);
        assert!(matches!(refused, Err(JailError::Outside(_))), "{refused:?}");
    }

    #[test]
    fn a_folder_that_is_not_there_is_refused() {
        let f = folders();
        let mut args = json!({ "name": "x", "sourcePath": text(&f.root.join("no-such-day")) });
        let refused = confine_arguments("create_shoot", &mut args, std::slice::from_ref(&f.root), &f.library);
        assert!(matches!(refused, Err(JailError::Unreadable(_))), "{refused:?}");
    }

    #[test]
    fn every_path_in_a_list_is_checked() {
        let f = folders();
        let good = text(&f.root.join("day-1").join("a.jpg"));
        let bad = text(&f.outside.join("secret.csv"));
        let mut fine = json!({ "name": "p", "team": null, "photoPaths": [good.clone()], "videoPath": null });
        confine_arguments("enroll_person", &mut fine, std::slice::from_ref(&f.root), &f.library).unwrap();

        let mut mixed =
            json!({ "name": "p", "team": null, "photoPaths": [good.clone(), bad.clone()], "videoPath": null });
        assert!(confine_arguments("enroll_person", &mut mixed, std::slice::from_ref(&f.root), &f.library).is_err());

        let mut video = json!({ "name": "p", "team": null, "photoPaths": [good], "videoPath": bad });
        assert!(confine_arguments("enroll_person", &mut video, std::slice::from_ref(&f.root), &f.library).is_err());
    }

    #[test]
    fn every_confined_command_refuses_a_path_outside_the_roots() {
        let f = folders();
        let secret = text(&f.outside.join("secret.csv"));
        let outside = text(&f.outside);
        for (command, names) in CONFINED {
            for name in *names {
                for value in [json!(secret), json!(outside), json!([secret])] {
                    let mut args = json!({ *name: value });
                    let refused = confine_arguments(command, &mut args, std::slice::from_ref(&f.root), &f.library);
                    assert!(refused.is_err(), "{command}.{name} accepted {args}");
                }
            }
        }
    }

    #[test]
    fn an_uploaded_catalogue_is_loadable_and_other_library_files_are_not() {
        let f = folders();
        let uploaded = text(&f.library.join(INBOX).join("one.skwad"));
        let mut args = json!({ "path": uploaded, "passphrase": null });
        confine_arguments("load_skwad", &mut args, std::slice::from_ref(&f.root), &f.library).unwrap();

        // The inbox is opened for `load_skwad` only, and only the inbox.
        std::fs::create_dir_all(f.library.join("auth")).unwrap();
        std::fs::write(f.library.join("auth").join("credentials.json"), b"{}").unwrap();
        let credentials = text(&f.library.join("auth").join("credentials.json"));
        let mut args = json!({ "path": credentials, "passphrase": null });
        assert!(confine_arguments("load_skwad", &mut args, std::slice::from_ref(&f.root), &f.library).is_err());
        let mut args = json!({ "path": uploaded });
        assert!(confine_arguments(
            "preview_roster_file",
            &mut args,
            std::slice::from_ref(&f.root),
            &f.library
        )
        .is_err());
    }

    #[test]
    fn without_media_roots_nothing_is_confined_like_the_browser() {
        let f = folders();
        let before = json!({ "name": "x", "sourcePath": text(&f.outside) });
        let mut args = before.clone();
        confine_arguments("create_shoot", &mut args, &[], &f.library).unwrap();
        assert_eq!(args, before);
    }

    #[test]
    fn other_commands_and_other_arguments_are_untouched() {
        let f = folders();
        let before = json!({ "shootId": 1, "name": text(&f.outside) });
        let mut args = before.clone();
        confine_arguments("rename_shoot", &mut args, std::slice::from_ref(&f.root), &f.library).unwrap();
        assert_eq!(args, before);
        // The shoot's *name* may be anything; only its source is a path.
        let mut args = json!({ "name": text(&f.outside), "sourcePath": text(&f.root) });
        confine_arguments("create_shoot", &mut args, std::slice::from_ref(&f.root), &f.library).unwrap();
        assert_eq!(args["name"], json!(text(&f.outside)));
    }

    /// Reads the command table itself, so a new command that takes a path
    /// cannot be added without deciding whether it is confined.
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
                let confined = CONFINED
                    .iter()
                    .any(|(c, names)| *c == command && names.contains(&name.as_str()));
                let excused = NOT_CONFINED.iter().any(|(c, a, _)| *c == command && *a == name);
                assert!(
                    confined || excused,
                    "`{command}` takes the path argument `{name}`: add it to CONFINED or to NOT_CONFINED"
                );
            }
        }
        let listed: usize = CONFINED.iter().map(|(_, names)| names.len()).sum::<usize>() + NOT_CONFINED.len();
        assert_eq!(seen, listed, "the tables name an argument the registry does not have");
    }
}
