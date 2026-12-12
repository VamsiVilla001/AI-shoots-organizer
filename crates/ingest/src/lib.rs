//! Venue ingest engine: release R1 of the SKWAD V3 plan.
//!
//! Brings footage from a camera card to the office with two verified copies on the way, and checks
//! it again when it arrives. It works with no server, no internet and no database: its only inputs
//! are the card and the destination folders, and its record of what happened is a journal and a
//! manifest, both plain files.
//!
//! | Module | What it does |
//! | --- | --- |
//! | [`copy`] | Copies one file, hashing as it reads, flushing, reading back, and never overwriting |
//! | [`manifest`] | The manifest of a batch, and the check of a folder against it |
//! | [`batch`] | One card's two copies, the journal, the state machine and the release gate |
//! | [`storage`] | What a copy is stored on, so two copies on one disk or share do not count as two |
//! | [`importer`] | The office step: verify against the manifest and promote without duplicates |
//! | [`marker`] | The `.skwad-source-id` file that gives a NAS one identity whatever its address |
//! | [`cli`] | The `skwad-ingest` command line (`copy`, `status`, `check`, `promote`, `marker`) |
//!
//! Not in this crate yet: a graphical user interface, hand-over to the V2 catalogue, the VPN and
//! SFTP transfer, and anything about NAS permissions or encryption. Those depend on decisions and
//! measurements listed in `docs/v3-gap-and-reuse-report.md`.

pub mod batch;
pub mod cli;
pub mod copy;
mod error;
mod fsutil;
pub mod importer;
mod jsonl;
pub mod manifest;
pub mod marker;
pub mod storage;

pub use error::{IngestError, Result};
