//! The `skwad-ingest` command line: outputs and exit codes, in-process, plus the real binary.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use skwad_ingest::batch::{default_tool, Batch, BatchSpec, Progress, RunOptions};
use skwad_ingest::cli;
use skwad_ingest::manifest::CardInfo;
use skwad_ingest::storage::{Backing, Probe};
use skwad_ingest::{marker, IngestError};

struct Dirs {
    _root: tempfile::TempDir,
    card: PathBuf,
    nas: PathBuf,
    laptop: PathBuf,
    parent: PathBuf,
}

fn dirs() -> Dirs {
    let root = tempfile::tempdir().unwrap();
    let make = |name: &str| {
        let dir = root.path().join(name);
        fs::create_dir(&dir).unwrap();
        dir
    };
    let card = make("card");
    let nas = make("child-nas");
    let laptop = make("laptop");
    let parent = make("parent");
    for (name, size, fill) in [
        ("DCIM/100CANON/IMG_0001.CR3", 3000usize, 1u8),
        ("DCIM/100CANON/IMG_0002.CR3", 4500, 2),
        ("PRIVATE/clip.mp4", 20_000, 3),
    ] {
        let path = card.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![fill; size]).unwrap();
    }
    Dirs {
        _root: root,
        card,
        nas,
        laptop,
        parent,
    }
}

fn s(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

struct Ran {
    code: i32,
    out: String,
    err: String,
}

/// These folders are siblings on one disk. This answers as a NAS and a laptop would.
fn two_drives(folder: &Path) -> Backing {
    let on_the_nas = folder.components().any(|part| part.as_os_str() == "child-nas");
    Backing {
        disks: vec![if on_the_nas { 1 } else { 2 }],
        volumes: Vec::new(),
    }
}

fn run(args: &[String]) -> Ran {
    run_on(args, two_drives)
}

fn run_on(args: &[String], storage: Probe) -> Ran {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = cli::run_with_storage(args, &mut out, &mut err, storage);
    Ran {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
    }
}

fn args(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|p| (*p).to_string()).collect()
}

fn copy_args(d: &Dirs, extra: &[&str]) -> Vec<String> {
    let mut all = args(&[
        "copy",
        "--card",
        &s(&d.card),
        "--child-nas",
        &s(&d.nas),
        "--laptop",
        &s(&d.laptop),
        "--event",
        "final-2026",
        "--shooter",
        "asha",
    ]);
    all.extend(args(extra));
    all
}

fn batch_id(ran: &Ran) -> String {
    ran.out
        .lines()
        .find_map(|line| line.strip_prefix("Batch "))
        .expect("the output names the batch")
        .trim()
        .to_string()
}

fn batch_dir(root: &Path, id: &str) -> PathBuf {
    root.join("_ingest/final-2026/asha").join(id)
}

fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(dir: &Path, prefix: &str, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if entry.file_type().unwrap().is_dir() {
                walk(&entry.path(), &format!("{name}/"), out);
            } else {
                out.insert(name, fs::read(entry.path()).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, "", &mut out);
    out
}

/// Starts a batch through the library and cancels it after `files` files, as a pulled card would.
fn interrupted_batch(d: &Dirs, files: usize) -> String {
    let child = marker::read_or_create(&d.nas).unwrap().to_string();
    let mut batch = Batch::open(BatchSpec {
        event: "final-2026".into(),
        shooter: "asha".into(),
        child_source_id: child,
        card: CardInfo::default(),
        source: d.card.clone(),
        copy1_root: d.nas.clone(),
        copy2_root: d.laptop.clone(),
        batch_id: None,
        tool: default_tool(),
        storage: two_drives,
        storage_approved: false,
    })
    .unwrap();
    let cancel = AtomicBool::new(false);
    let mut copied = 0;
    let result = batch.run(
        &RunOptions {
            chunk_size: 1024,
            cancel: Some(&cancel),
        },
        &mut |progress| {
            if matches!(progress, Progress::FileCopied { .. }) {
                copied += 1;
                if copied == files {
                    cancel.store(true, Ordering::Relaxed);
                }
            }
        },
    );
    assert!(matches!(result, Err(IngestError::Cancelled)));
    batch.batch_id().to_string()
}

#[test]
fn copy_releases_the_card_and_says_so() {
    let d = dirs();
    let ran = run(&copy_args(&d, &["--card-serial", "CARD1", "--camera", "CAM1"]));
    assert_eq!(ran.code, 0, "{}\n{}", ran.out, ran.err);
    assert!(ran.out.contains("SAFE TO FORMAT THE CARD"), "{}", ran.out);
    assert!(
        ran.out.contains("read again and matched"),
        "the default release check is the full one"
    );
    assert!(
        ran.out.contains("--resume"),
        "the resume instruction is printed up front"
    );
    assert!(
        ran.err.contains("copy 1 [1/3]") && ran.err.contains("copy 2 [3/3]"),
        "{}",
        ran.err
    );

    let id = batch_id(&ran);
    for root in [&d.nas, &d.laptop] {
        let dir = batch_dir(root, &id);
        assert!(dir.join("manifest.json").is_file());
        assert_eq!(fs::read(dir.join("PRIVATE/clip.mp4")).unwrap(), vec![3u8; 20_000]);
    }
    assert!(d.nas.join(".skwad-source-id").is_file(), "the child NAS got its marker");
    assert!(!d.card.join(".skwad-source-id").exists());
    assert!(!d.laptop.join(".skwad-source-id").exists());
}

#[test]
fn the_card_is_not_touched_by_a_copy() {
    let d = dirs();
    let before = snapshot(&d.card);
    assert_eq!(run(&copy_args(&d, &[])).code, 0);
    assert_eq!(snapshot(&d.card), before);
}

#[test]
fn no_release_leaves_the_card_unreleased_and_the_batch_unfinished() {
    let d = dirs();
    let ran = run(&copy_args(&d, &["--no-release"]));
    assert_eq!(ran.code, 0);
    assert!(ran.out.contains("NOT been released"), "{}", ran.out);
    assert!(!ran.out.contains("SAFE TO FORMAT"));

    let status = run(&args(&[
        "status",
        "--laptop",
        &s(&d.laptop),
        "--event",
        "final-2026",
        "--shooter",
        "asha",
    ]));
    assert_eq!(status.code, 0);
    assert_eq!(status.out.trim(), batch_id(&ran));
}

#[test]
fn quick_verification_never_releases_a_card() {
    let d = dirs();
    let ran = run(&copy_args(&d, &["--verify", "quick"]));
    assert_eq!(ran.code, 1);
    assert!(ran.out.contains("DO NOT FORMAT") && ran.out.contains("--verify full"), "{}", ran.out);
    assert!(!ran.out.contains("SAFE TO FORMAT"));
}

#[test]
fn storage_that_cannot_be_named_needs_the_operators_approval() {
    fn nothing_known(_: &Path) -> Backing {
        Backing::default()
    }

    let d = dirs();
    let ran = run_on(&copy_args(&d, &[]), nothing_known);
    assert_eq!(ran.code, 1, "{}", ran.out);
    assert!(
        ran.out.contains("DO NOT FORMAT THE CARD") && ran.out.contains("cannot tell"),
        "{}",
        ran.out
    );
    assert!(!ran.out.contains("SAFE TO FORMAT"));
    assert!(
        ran.err.contains("Warning:"),
        "said before the copies were made: {}",
        ran.err
    );

    // The batch is whole, so the operator's word is all the same command still needs.
    let id = batch_id(&ran);
    let approved = run_on(&copy_args(&d, &["--resume", &id, "--storage-approved"]), nothing_known);
    assert_eq!(approved.code, 0, "{}\n{}", approved.out, approved.err);
    assert!(approved.out.contains("SAFE TO FORMAT THE CARD"), "{}", approved.out);
    assert!(!approved.err.contains("Warning:"), "{}", approved.err);
}

#[test]
fn a_failed_release_says_do_not_format_and_exits_1() {
    let d = dirs();
    fs::remove_dir_all(&d.card).unwrap();
    fs::create_dir(&d.card).unwrap(); // an empty card: nothing to release
    let ran = run(&copy_args(&d, &[]));
    assert_eq!(ran.code, 1);
    assert!(ran.out.contains("DO NOT FORMAT THE CARD"), "{}", ran.out);
    assert!(!ran.out.contains("SAFE TO FORMAT"));
}

#[test]
fn wrong_folders_are_refused_before_anything_is_written() {
    let d = dirs();
    let nested = d.card.join("DCIM");
    for (label, child_nas) in [("card as the child NAS", d.card.clone()), ("inside the card", nested)] {
        let mut a = copy_args(&d, &[]);
        let position = a.iter().position(|x| x == "--child-nas").unwrap();
        a[position + 1] = s(&child_nas);
        let ran = run(&a);
        assert_eq!(ran.code, 1, "{label}");
        assert!(ran.err.contains("separate folders"), "{label}: {}", ran.err);
        assert!(!ran.out.contains("SAFE TO FORMAT"), "{label}");
        assert!(
            !d.card.join(".skwad-source-id").exists(),
            "{label}: no marker in a wrong folder"
        );
        assert!(!d.card.join("_ingest").exists(), "{label}");
    }
    assert!(snapshot(&d.laptop).is_empty());
}

#[test]
fn an_interrupted_copy_is_listed_and_resumed() {
    let d = dirs();
    let id = interrupted_batch(&d, 2);

    let list = || {
        run(&args(&[
            "status",
            "--laptop",
            &s(&d.laptop),
            "--event",
            "final-2026",
            "--shooter",
            "asha",
        ]))
    };
    assert_eq!(list().out.trim(), id);

    let ran = run(&copy_args(&d, &["--resume", &id]));
    assert_eq!(ran.code, 0, "{}\n{}", ran.out, ran.err);
    assert!(ran.out.contains("SAFE TO FORMAT THE CARD"));
    assert!(
        ran.err.contains("(already verified)"),
        "files done before the interruption are not copied again"
    );
    assert_eq!(batch_id(&ran), id, "the same batch carried on");
    assert_eq!(list().out.trim(), "No unfinished batches.");
}

#[test]
fn resuming_an_unknown_batch_is_refused_and_creates_nothing() {
    let d = dirs();
    let ran = run(&copy_args(&d, &["--resume", "0198a1b2-0000-7000-8000-000000000001"]));
    assert_eq!(ran.code, 1);
    assert!(ran.err.contains("no unfinished batch"), "{}", ran.err);
    assert!(
        snapshot(&d.laptop).is_empty() && snapshot(&d.nas).is_empty(),
        "a typo must not start a batch"
    );
}

#[test]
fn check_is_clean_then_reports_damage_and_changes_nothing() {
    let d = dirs();
    let id = batch_id(&run(&copy_args(&d, &[])));
    let folder = batch_dir(&d.nas, &id);

    let before = snapshot(&folder);
    let clean = run(&args(&["check", &s(&folder)]));
    assert_eq!(clean.code, 0, "{}", clean.out);
    assert!(
        clean.out.contains("CLEAN") && clean.out.contains("Verified: 3"),
        "{}",
        clean.out
    );

    let mut bytes = fs::read(folder.join("DCIM/100CANON/IMG_0002.CR3")).unwrap();
    bytes[10] ^= 0xFF;
    fs::write(folder.join("DCIM/100CANON/IMG_0002.CR3"), bytes).unwrap();
    fs::write(folder.join("stray.jpg"), b"in no manifest").unwrap();
    fs::remove_file(folder.join("PRIVATE/clip.mp4")).unwrap();

    let damaged_state = snapshot(&folder);
    let bad = run(&args(&["check", &s(&folder)]));
    assert_eq!(bad.code, 1);
    for expected in [
        "PROBLEMS FOUND",
        "IMG_0002.CR3",
        "stray.jpg",
        "PRIVATE/clip.mp4",
        "Missing",
        "Changed",
    ] {
        assert!(bad.out.contains(expected), "missing {expected:?} in:\n{}", bad.out);
    }
    assert_eq!(snapshot(&folder), damaged_state, "check is read-only");
    assert_ne!(before, damaged_state);
}

#[test]
fn promote_verifies_then_is_idempotent_then_flags_damage() {
    let d = dirs();
    let id = batch_id(&run(&copy_args(&d, &[])));
    let landing = batch_dir(&d.nas, &id);
    let promote = || {
        run(&args(&[
            "promote",
            "--landing",
            &s(&landing),
            "--parent",
            &s(&d.parent),
        ]))
    };

    let first = promote();
    assert_eq!(first.code, 0, "{}", first.out);
    assert!(
        first.out.contains("Promoted: 3") && first.out.contains("FULLY VERIFIED"),
        "{}",
        first.out
    );
    assert_eq!(
        fs::read(d.parent.join("final-2026/asha").join(&id).join("PRIVATE/clip.mp4")).unwrap(),
        vec![3u8; 20_000]
    );

    let again = promote();
    assert_eq!(again.code, 0);
    assert!(
        again.out.contains("Promoted: 0") && again.out.contains("Already present: 3"),
        "{}",
        again.out
    );

    let landing_before = snapshot(&landing);
    fs::write(landing.join("DCIM/100CANON/IMG_0001.CR3"), b"damaged in transit").unwrap();
    let damaged = promote();
    assert_eq!(damaged.code, 1);
    assert!(
        damaged.out.contains("NOT FULLY VERIFIED") && damaged.out.contains("do not clear the child NAS"),
        "{}",
        damaged.out
    );
    assert_ne!(snapshot(&landing), landing_before);
}

#[test]
fn marker_reads_and_creates_only_when_asked() {
    let d = dirs();
    let folder = s(&d.parent);

    let none = run(&args(&["marker", &folder]));
    assert_eq!(none.code, 1);
    assert!(!d.parent.join(".skwad-source-id").exists(), "reading must not create");

    let created = run(&args(&["marker", &folder, "--create"]));
    assert_eq!(created.code, 0);
    let id = created.out.trim().to_string();
    assert_eq!(id.len(), 36);

    let again = run(&args(&["marker", &folder]));
    assert_eq!((again.code, again.out.trim()), (0, id.as_str()));
}

#[test]
fn usage_mistakes_exit_2_and_write_nothing() {
    let d = dirs();
    let cases: Vec<(&str, Vec<String>)> = vec![
        ("no command", vec![]),
        ("unknown command", args(&["frobnicate"])),
        (
            "missing --event",
            args(&[
                "copy",
                "--card",
                &s(&d.card),
                "--child-nas",
                &s(&d.nas),
                "--laptop",
                &s(&d.laptop),
                "--shooter",
                "asha",
            ]),
        ),
        ("unknown option", copy_args(&d, &["--frobnicate", "x"])),
        ("bad --verify", copy_args(&d, &["--verify", "sloppy"])),
        ("repeated option", copy_args(&d, &["--event", "other"])),
        ("option without a value", copy_args(&d, &["--camera"])),
        ("check without a folder", args(&["check"])),
        (
            "extra argument",
            args(&[
                "status",
                "--laptop",
                &s(&d.laptop),
                "--event",
                "e",
                "--shooter",
                "s",
                "stray",
            ]),
        ),
    ];
    for (label, a) in cases {
        let ran = run(&a);
        assert_eq!(ran.code, 2, "{label}: {}", ran.err);
        assert!(ran.err.contains("USAGE"), "{label}: usage is shown");
    }
    assert!(
        snapshot(&d.nas).is_empty() && snapshot(&d.laptop).is_empty(),
        "no usage mistake wrote anything"
    );
}

#[test]
fn help_is_a_success() {
    let ran = run(&args(&["help"]));
    assert_eq!(ran.code, 0);
    assert!(ran.out.contains("USAGE") && ran.out.contains("SAFE TO FORMAT THE CARD"));
}

#[test]
fn the_real_program_reports_through_its_exit_code() {
    let program = env!("CARGO_BIN_EXE_skwad-ingest");
    let status = |a: &[&str]| std::process::Command::new(program).args(a).output().unwrap();

    assert_eq!(status(&["--help"]).status.code(), Some(0));
    assert_eq!(status(&["frobnicate"]).status.code(), Some(2));

    // The real program asks the real operating system. Its two copies here are sibling folders on
    // one disk, which is one copy as far as a failed drive goes: it makes both and keeps the card,
    // whatever the operator is said to have approved.
    let d = dirs();
    for extra in [&[][..], &["--storage-approved"]] {
        let real = std::process::Command::new(program)
            .args(copy_args(&d, extra))
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&real.stdout);
        assert_eq!(real.status.code(), Some(1), "{stdout}");
        assert!(
            stdout.contains("DO NOT FORMAT THE CARD") && !stdout.contains("SAFE TO FORMAT"),
            "{stdout}"
        );
    }

    fs::remove_dir_all(&d.card).unwrap();
    fs::create_dir(&d.card).unwrap();
    let refused = std::process::Command::new(program)
        .args(copy_args(&d, &[]))
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&refused.stdout).contains("DO NOT FORMAT THE CARD"));
}
