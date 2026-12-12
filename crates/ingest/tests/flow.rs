//! A whole night's journey through the public API: card -> child NAS and laptop -> office -> parent.

use std::fs;
use std::path::Path;

use skwad_ingest::batch::{default_tool, Batch, BatchSpec, BatchState, Progress, ReleaseVerify, RunOptions};
use skwad_ingest::importer::promote;
use skwad_ingest::manifest::{CardInfo, Manifest};
use skwad_ingest::marker;
use skwad_ingest::storage::Backing;

struct Venue {
    _root: tempfile::TempDir,
    card: std::path::PathBuf,
    child_nas: std::path::PathBuf,
    laptop: std::path::PathBuf,
    office: std::path::PathBuf,
    parent: std::path::PathBuf,
}

fn venue() -> Venue {
    let root = tempfile::tempdir().unwrap();
    let make = |name: &str| {
        let dir = root.path().join(name);
        fs::create_dir(&dir).unwrap();
        dir
    };
    let card = make("card");
    let child_nas = make("child-nas");
    let laptop = make("laptop");
    let office = make("office-landing");
    let parent = make("parent-nas");
    for (name, size, fill) in [
        ("DCIM/100CANON/IMG_0001.CR3", 4096usize, 1u8),
        ("DCIM/100CANON/IMG_0002.CR3", 5000, 2),
        ("PRIVATE/M4ROOT/CLIP/C0001.MP4", 40_000, 3),
    ] {
        let path = card.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![fill; size]).unwrap();
    }
    Venue {
        _root: root,
        card,
        child_nas,
        laptop,
        office,
        parent,
    }
}

fn spec(venue: &Venue, child_id: &str, batch_id: Option<&str>) -> BatchSpec {
    BatchSpec {
        event: "final-2026".into(),
        shooter: "asha".into(),
        child_source_id: child_id.into(),
        card: CardInfo {
            serial: Some("CARD123".into()),
            camera: Some("CAM456".into()),
        },
        source: venue.card.clone(),
        copy1_root: venue.child_nas.clone(),
        copy2_root: venue.laptop.clone(),
        batch_id: batch_id.map(str::to_string),
        tool: default_tool(),
        storage: two_drives,
        storage_approved: false,
    }
}

/// The venue's folders are siblings on one disk. This answers as a NAS and a laptop would.
fn two_drives(folder: &Path) -> Backing {
    let on_the_nas = folder.components().any(|part| part.as_os_str() == "child-nas");
    Backing {
        disks: vec![if on_the_nas { 1 } else { 2 }],
        volumes: Vec::new(),
    }
}

/// What replication over link A or a docked child NAS amounts to: the same bytes in a new place.
fn replicate(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            replicate(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn files_under(dir: &Path) -> Vec<String> {
    fn walk(dir: &Path, prefix: &str, out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if entry.file_type().unwrap().is_dir() {
                walk(&entry.path(), &format!("{name}/"), out);
            } else {
                out.push(name);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, "", &mut out);
    out.sort();
    out
}

fn ingest(venue: &Venue, child_id: &str) -> Batch {
    let mut batch = Batch::open(spec(venue, child_id, None)).unwrap();
    batch
        .run(
            &RunOptions {
                chunk_size: 1024,
                cancel: None,
            },
            &mut |_: &Progress| {},
        )
        .unwrap();
    batch.release_card(ReleaseVerify::Full).unwrap();
    batch
}

#[test]
fn a_card_travels_from_the_venue_to_the_parent_without_loss_or_duplicates() {
    let venue = venue();
    let child_id = marker::read_or_create(&venue.child_nas).unwrap().to_string();

    // At the venue: two verified copies, then the card may be formatted.
    let mut batch = ingest(&venue, &child_id);
    assert_eq!(batch.state(), BatchState::CardReleased);
    let card_files = files_under(&venue.card);
    assert_eq!(card_files.len(), 3);

    // The child NAS travels to the office (or uploads); the laptop copy stays apart.
    let landing = venue.office.join(batch.batch_id());
    replicate(batch.copy1_dir(), &landing);
    batch.advance(BatchState::Queued).unwrap();
    batch.advance(BatchState::AtOffice).unwrap();

    // At the office: verify against the manifest and promote.
    let report = promote(&landing, &venue.parent, None).unwrap();
    assert!(report.fully_verified(), "{report:?}");
    assert_eq!(report.promoted.len(), 3);
    for name in &card_files {
        assert_eq!(
            fs::read(venue.card.join(name)).unwrap(),
            fs::read(report.destination.join(name)).unwrap(),
            "{name} must arrive byte for byte"
        );
    }
    batch.advance(BatchState::VerifiedAtParent).unwrap();

    // The same card, ingested again under a new batch, creates nothing new at the parent.
    let again = ingest(&venue, &child_id);
    assert_ne!(again.batch_id(), batch.batch_id());
    let second_landing = venue.office.join(again.batch_id());
    replicate(again.copy1_dir(), &second_landing);
    let second = promote(&second_landing, &venue.parent, None).unwrap();
    assert!(second.promoted.is_empty(), "{second:?}");
    assert_eq!(second.already_present.len(), 3);
    assert!(second.fully_verified());
    let at_parent = files_under(&venue.parent);
    assert_eq!(
        at_parent
            .iter()
            .filter(|name| name.ends_with(".CR3") || name.ends_with(".MP4"))
            .count(),
        3,
        "still three media files at the parent: {at_parent:?}"
    );
}

#[test]
fn a_file_the_manifest_does_not_list_is_flagged_at_the_office() {
    let venue = venue();
    let child_id = marker::read_or_create(&venue.child_nas).unwrap().to_string();
    let batch = ingest(&venue, &child_id);

    let landing = venue.office.join(batch.batch_id());
    replicate(batch.copy1_dir(), &landing);
    fs::write(
        landing.join("DCIM/100CANON/IMG_9999.CR3"),
        b"on the NAS, in no manifest",
    )
    .unwrap();

    let report = promote(&landing, &venue.parent, None).unwrap();
    assert_eq!(report.problems.unlisted, vec!["DCIM/100CANON/IMG_9999.CR3"]);
    assert!(!report.fully_verified());
    assert!(!report.destination.join("DCIM/100CANON/IMG_9999.CR3").exists());
}

#[test]
fn damage_in_transit_is_caught_before_anything_reaches_the_parent() {
    let venue = venue();
    let child_id = marker::read_or_create(&venue.child_nas).unwrap().to_string();
    let batch = ingest(&venue, &child_id);

    let landing = venue.office.join(batch.batch_id());
    replicate(batch.copy1_dir(), &landing);
    let manifest = Manifest::read(&landing).unwrap();
    let victim = landing.join(&manifest.files[1].name);
    let mut bytes = fs::read(&victim).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0x01;
    fs::write(&victim, bytes).unwrap();

    let report = promote(&landing, &venue.parent, None).unwrap();
    assert_eq!(report.problems.mismatched.len(), 1);
    assert_eq!(report.promoted.len(), 2, "the two undamaged files still go through");
    assert!(!report.destination.join(&manifest.files[1].name).exists());
    assert!(!report.fully_verified());
}
