//! The `skwad-ingest` command line, written as a function so tests can run it in-process.
//!
//! ```text
//! skwad-ingest copy    --card <folder> --child-nas <folder> --laptop <folder> --event <slug> --shooter <id> ...
//! skwad-ingest status  --laptop <folder> --event <slug> --shooter <id>
//! skwad-ingest check   <batch folder>
//! skwad-ingest promote --landing <batch folder> --parent <folder>
//! skwad-ingest marker  <folder> [--create]
//! ```
//!
//! Results go to the output stream, progress and warnings to the error stream. The words
//! `SAFE TO FORMAT THE CARD` are printed in exactly one place: after the library has released the
//! card. Exit codes: 0 success, 1 a problem with the data or the copy, 2 a usage error.
//!
//! No command deletes, moves or edits anything on the card or an existing library file, and none
//! opens a network port.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::batch::{check_roots, default_tool, Batch, BatchSpec, Progress, ReleaseVerify, RunOptions};
use crate::error::IngestError;
use crate::importer::promote;
use crate::manifest::{check_directory, CardInfo, DirectoryReport, Manifest};
use crate::marker;
use crate::storage::{self, Probe};

pub const EXIT_OK: i32 = 0;
pub const EXIT_PROBLEM: i32 = 1;
pub const EXIT_USAGE: i32 = 2;

pub const USAGE: &str = "\
skwad-ingest: bring footage from a camera card to the office with two verified copies.

USAGE
  skwad-ingest copy    --card <folder> --child-nas <folder> --laptop <folder>
                       --event <slug> --shooter <id>
                       [--card-serial <text>] [--camera <text>]
                       [--resume <batch id>] [--verify full|quick] [--no-release]
                       [--storage-approved]
  skwad-ingest status  --laptop <folder> --event <slug> --shooter <id>
  skwad-ingest check   <batch folder>
  skwad-ingest promote --landing <batch folder> --parent <folder>
  skwad-ingest marker  <folder> [--create]
  skwad-ingest help

copy      Copies the card to the child NAS (copy 1) and to the laptop (copy 2), checks both,
          then releases the card. Only when it prints SAFE TO FORMAT THE CARD may the card be
          formatted. After an interruption run the same command with --resume <batch id>.
          --verify full (the default) reads both copies again before releasing the card.
          --verify quick only checks that every file is present at its recorded size.
          The card is released only when the two copies are on separate storage. Two folders
          on one disk or one share never count. Where the tool cannot tell, as with a network
          share, --storage-approved says the office operator has traced the two folders to
          separate storage.
status    Lists the batches whose card has not been released yet.
check     Re-hashes a batch folder against its manifest and lists every problem.
promote   Office step: verifies a batch folder and copies what is verified into the library
          without overwriting anything. Never changes the batch folder.
marker    Prints the .skwad-source-id of a folder. --create writes one if there is none.

EXIT CODES  0 done   1 a problem with the data or the copy   2 a usage error
";

enum CliError {
    Usage(String),
    Failed(String),
}

impl From<IngestError> for CliError {
    fn from(error: IngestError) -> Self {
        Self::Failed(error.to_string())
    }
}

impl From<std::io::Error> for CliError {
    fn from(error: std::io::Error) -> Self {
        Self::Failed(format!("could not write output: {error}"))
    }
}

type CliResult = Result<i32, CliError>;

/// Runs one command line (without the program name) and returns the exit code.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    run_with_storage(args, out, err, storage::probe)
}

/// [`run`], asking `storage` what a copy folder is stored on instead of the operating system.
/// For tests, whose folders all sit on one disk.
pub fn run_with_storage(args: &[String], out: &mut dyn Write, err: &mut dyn Write, storage: Probe) -> i32 {
    match dispatch(args, out, err, storage) {
        Ok(code) => code,
        Err(CliError::Usage(message)) => {
            let _ = writeln!(err, "{message}\n\n{USAGE}");
            EXIT_USAGE
        }
        Err(CliError::Failed(message)) => {
            let _ = writeln!(err, "error: {message}");
            EXIT_PROBLEM
        }
    }
}

fn dispatch(args: &[String], out: &mut dyn Write, err: &mut dyn Write, storage: Probe) -> CliResult {
    let Some((command, rest)) = args.split_first() else {
        return Err(CliError::Usage("no command given".into()));
    };
    match command.as_str() {
        "copy" => copy(rest, out, err, storage),
        "status" => status(rest, out),
        "check" => check(rest, out),
        "promote" => promote_command(rest, out),
        "marker" => marker_command(rest, out),
        "help" | "--help" | "-h" => {
            write!(out, "{USAGE}")?;
            Ok(EXIT_OK)
        }
        other => Err(CliError::Usage(format!("unknown command: {other}"))),
    }
}

struct Parsed {
    values: HashMap<String, String>,
    switches: HashSet<String>,
    positional: Vec<String>,
}

impl Parsed {
    fn optional(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    fn required(&self, name: &str) -> Result<&str, CliError> {
        self.optional(name)
            .ok_or_else(|| CliError::Usage(format!("--{name} is required")))
    }

    fn path(&self, name: &str) -> Result<PathBuf, CliError> {
        self.required(name).map(PathBuf::from)
    }

    fn has(&self, switch: &str) -> bool {
        self.switches.contains(switch)
    }
}

/// Splits `args` into `--name value` options, `--switch` flags and exactly `positional` bare words.
/// Anything unknown, repeated or missing its value is a usage error: a typo must never be ignored.
fn parse(args: &[String], valued: &[&str], switches: &[&str], positional: usize) -> Result<Parsed, CliError> {
    let mut parsed = Parsed {
        values: HashMap::new(),
        switches: HashSet::new(),
        positional: Vec::new(),
    };
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(name) = arg.strip_prefix("--") else {
            parsed.positional.push(arg.clone());
            continue;
        };
        if switches.contains(&name) {
            if !parsed.switches.insert(name.to_string()) {
                return Err(CliError::Usage(format!("--{name} was given twice")));
            }
        } else if valued.contains(&name) {
            let value = iter
                .next()
                .filter(|value| !value.starts_with("--"))
                .ok_or_else(|| CliError::Usage(format!("--{name} needs a value")))?;
            if parsed.values.insert(name.to_string(), value.clone()).is_some() {
                return Err(CliError::Usage(format!("--{name} was given twice")));
            }
        } else {
            return Err(CliError::Usage(format!("unknown option: --{name}")));
        }
    }
    if parsed.positional.len() != positional {
        return Err(CliError::Usage(match positional {
            0 => format!("unexpected argument: {}", parsed.positional[0]),
            n => format!("expected {n} folder argument(s), got {}", parsed.positional.len()),
        }));
    }
    Ok(parsed)
}

fn copy(args: &[String], out: &mut dyn Write, err: &mut dyn Write, storage: Probe) -> CliResult {
    let p = parse(
        args,
        &[
            "card",
            "child-nas",
            "laptop",
            "event",
            "shooter",
            "card-serial",
            "camera",
            "resume",
            "verify",
        ],
        &["no-release", "storage-approved"],
        0,
    )?;
    let card = p.path("card")?;
    let child_nas = p.path("child-nas")?;
    let laptop = p.path("laptop")?;
    let event = p.required("event")?.to_string();
    let shooter = p.required("shooter")?.to_string();
    let verify = match p.optional("verify") {
        None | Some("full") => ReleaseVerify::Full,
        Some("quick") => ReleaseVerify::Quick,
        Some(other) => return Err(CliError::Usage(format!("--verify must be full or quick, not {other}"))),
    };

    // Check every folder before writing to any, so a wrong folder never gets a marker file.
    check_roots(&card, &child_nas, &laptop)?;

    let resume = p.optional("resume").map(str::to_string);
    if let Some(id) = &resume {
        if !Batch::unfinished(&laptop, &event, &shooter)?.contains(id) {
            return Err(CliError::Failed(format!(
                "there is no unfinished batch {id} for event {event} and shooter {shooter} under {}; \
                 `skwad-ingest status` lists them",
                laptop.display()
            )));
        }
    }

    let child_source_id = marker::read_or_create(&child_nas)?.to_string();
    let mut batch = Batch::open(BatchSpec {
        event,
        shooter,
        child_source_id,
        card: CardInfo {
            serial: p.optional("card-serial").map(str::to_string),
            camera: p.optional("camera").map(str::to_string),
        },
        source: card,
        copy1_root: child_nas,
        copy2_root: laptop,
        batch_id: resume,
        tool: default_tool(),
        storage,
        storage_approved: p.has("storage-approved"),
    })?;

    let total = batch.planned().len();
    let batch_id = batch.batch_id().to_string();
    writeln!(out, "Batch {batch_id}")?;
    writeln!(out, "  card:       {total} files")?;
    writeln!(out, "  copy 1:     {}", shown(batch.copy1_dir()))?;
    writeln!(out, "  copy 2:     {}", shown(batch.copy2_dir()))?;
    writeln!(
        out,
        "  If this is interrupted, run the same command again with: --resume {batch_id}"
    )?;
    if !batch.skipped().is_empty() {
        writeln!(
            err,
            "Not ingested (links and special files): {}",
            batch.skipped().join(", ")
        )?;
    }
    if !p.has("no-release") {
        if let Err(refusal) = batch.check_storage() {
            writeln!(err, "Warning: {refusal}. The copies will still be made.")?;
        }
    }

    let mut done = [0usize; 2];
    let result = batch.run(&RunOptions::default(), &mut |progress| {
        let _ = match progress {
            Progress::FileCopied { copy, name, size } => {
                let slot = usize::from(*copy - 1);
                done[slot] += 1;
                writeln!(
                    err,
                    "copy {copy} [{}/{total}] {name} ({})",
                    done[slot],
                    human_size(*size)
                )
            }
            Progress::FileSkipped { copy, name } => {
                let slot = usize::from(*copy - 1);
                done[slot] += 1;
                writeln!(err, "copy {copy} [{}/{total}] {name} (already verified)", done[slot])
            }
            Progress::StateChanged(state) => writeln!(err, "-> {state}"),
        };
    });
    if let Err(error) = result {
        writeln!(out, "DO NOT FORMAT THE CARD. {error}")?;
        writeln!(out, "Run the same command again with --resume {batch_id} to carry on.")?;
        return Ok(EXIT_PROBLEM);
    }

    if p.has("no-release") {
        writeln!(
            out,
            "Both copies are verified. The card has NOT been released (--no-release), so do not format it yet."
        )?;
        return Ok(EXIT_OK);
    }

    match batch.release_card(verify) {
        Ok(()) => {
            let how = match verify {
                ReleaseVerify::Full => "every file in both copies was read again and matched",
                ReleaseVerify::Quick => "every file is present in both copies at its recorded size",
            };
            writeln!(out, "SAFE TO FORMAT THE CARD. Both copies are verified ({how}).")?;
            writeln!(
                out,
                "Keep the child NAS and the laptop copy apart until the office has verified them."
            )?;
            Ok(EXIT_OK)
        }
        Err(error) => {
            writeln!(out, "DO NOT FORMAT THE CARD. {error}")?;
            // Running it again does not move a copy to other storage.
            if batch.check_storage().is_ok() {
                writeln!(out, "Run the same command again with --resume {batch_id} to carry on.")?;
            }
            Ok(EXIT_PROBLEM)
        }
    }
}

fn status(args: &[String], out: &mut dyn Write) -> CliResult {
    let p = parse(args, &["laptop", "event", "shooter"], &[], 0)?;
    let laptop = p.path("laptop")?;
    let unfinished = Batch::unfinished(&laptop, p.required("event")?, p.required("shooter")?)?;
    if unfinished.is_empty() {
        writeln!(out, "No unfinished batches.")?;
    } else {
        for id in unfinished {
            writeln!(out, "{id}")?;
        }
    }
    Ok(EXIT_OK)
}

fn check(args: &[String], out: &mut dyn Write) -> CliResult {
    let p = parse(args, &[], &[], 1)?;
    let folder = PathBuf::from(&p.positional[0]);
    let manifest = Manifest::read(&folder)?;
    let report = check_directory(&manifest, &folder, None)?;
    writeln!(
        out,
        "Batch {} ({} files listed)",
        manifest.batch_id,
        manifest.files.len()
    )?;
    print_report(out, &report)?;
    if report.is_clean() {
        writeln!(
            out,
            "CLEAN: every listed file matches and nothing else is in the folder."
        )?;
        Ok(EXIT_OK)
    } else {
        writeln!(out, "PROBLEMS FOUND.")?;
        Ok(EXIT_PROBLEM)
    }
}

fn promote_command(args: &[String], out: &mut dyn Write) -> CliResult {
    let p = parse(args, &["landing", "parent"], &[], 0)?;
    let report = promote(&p.path("landing")?, &p.path("parent")?, None)?;
    writeln!(out, "Batch {} -> {}", report.batch_id, shown(&report.destination))?;
    writeln!(out, "Promoted: {}", report.promoted.len())?;
    writeln!(out, "Already present: {}", report.already_present.len())?;
    for present in &report.already_present {
        writeln!(out, "  {} (same content at {})", present.name, present.existing)?;
    }
    if !report.conflicts.is_empty() {
        writeln!(out, "Not promoted, a different file already has the name:")?;
        for name in &report.conflicts {
            writeln!(out, "  {name}")?;
        }
    }
    print_report(out, &report.problems)?;
    if report.fully_verified() {
        writeln!(
            out,
            "FULLY VERIFIED: the whole manifest is accounted for at the parent."
        )?;
        Ok(EXIT_OK)
    } else {
        writeln!(out, "NOT FULLY VERIFIED: do not clear the child NAS.")?;
        Ok(EXIT_PROBLEM)
    }
}

fn marker_command(args: &[String], out: &mut dyn Write) -> CliResult {
    let p = parse(args, &[], &["create"], 1)?;
    let folder = PathBuf::from(&p.positional[0]);
    let id = if p.has("create") {
        Some(marker::read_or_create(&folder)?)
    } else {
        marker::read(&folder)?
    };
    match id {
        Some(id) => {
            writeln!(out, "{id}")?;
            Ok(EXIT_OK)
        }
        None => {
            writeln!(out, "No {} in {}.", marker::MARKER_FILE, folder.display())?;
            Ok(EXIT_PROBLEM)
        }
    }
}

fn print_report(out: &mut dyn Write, report: &DirectoryReport) -> Result<(), CliError> {
    writeln!(out, "Verified: {}", report.verified.len())?;
    let sections: [(&str, &[String]); 3] = [
        ("Missing (listed, not in the folder)", &report.missing),
        ("Half-copied (.skwad-part)", &report.partial),
        ("Not in the manifest", &report.unlisted),
    ];
    for (title, names) in sections {
        if !names.is_empty() {
            writeln!(out, "{title}:")?;
            for name in names {
                writeln!(out, "  {name}")?;
            }
        }
    }
    if !report.mismatched.is_empty() {
        writeln!(out, "Changed (size or hash differs):")?;
        for item in &report.mismatched {
            writeln!(out, "  {}", item.name)?;
        }
    }
    Ok(())
}

/// A folder as people expect to read it. The library names folders in Windows' extended form
/// (`\\?\C:\...`, `\\?\UNC\server\share\...`); that prefix means nothing to a photographer.
fn shown(path: &Path) -> String {
    let text = path.display().to_string();
    match text.strip_prefix(r"\\?\") {
        Some(rest) => match rest.strip_prefix(r"UNC\") {
            Some(share) => format!(r"\\{share}"),
            None => rest.to_string(),
        },
        None => text,
    }
}

fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_shown_without_the_extended_path_prefix() {
        assert_eq!(shown(Path::new(r"\\?\C:\Users\me\nas")), r"C:\Users\me\nas");
        assert_eq!(shown(Path::new(r"\\?\UNC\office\share\nas")), r"\\office\share\nas");
        assert_eq!(shown(Path::new(r"C:\plain")), r"C:\plain");
        assert_eq!(shown(Path::new("/mnt/nas")), "/mnt/nas");
    }

    #[test]
    fn sizes_are_readable() {
        assert_eq!(human_size(0), "0 B");
        assert_eq!(human_size(999), "999 B");
        assert_eq!(human_size(24_100_000), "24.1 MB");
        assert_eq!(human_size(3_500_000_000), "3.5 GB");
    }
}
