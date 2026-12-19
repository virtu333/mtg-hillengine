//! Turn recorded decision logs into training rows.
//!
//! ```text
//! phase-decisions --cards card-data.json [--no-view] [--no-legal] LOG... > rows.jsonl
//! ```
//!
//! Each LOG is a `.jsonl` or `.jsonl.gz` file written by the server under
//! `PHASE_DECISIONS_DIR` (or downloaded from the workspace). Every recorded
//! decision becomes one JSON line holding what the acting player could see,
//! the legal actions, the action taken, think time and the game's result.
//! See `server_core::decision_log` for the format. Replay needs the same card
//! data and engine version the games were played with.

use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use engine::database::CardDatabase;
use flate2::read::GzDecoder;
use server_core::decision_log::{export_decisions, ExportOptions};

fn usage() -> ExitCode {
    eprintln!("usage: phase-decisions --cards card-data.json [--no-view] [--no-legal] LOG...");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let mut cards: Option<PathBuf> = None;
    let mut options = ExportOptions::default();
    let mut logs: Vec<PathBuf> = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--cards" => cards = args.next().map(PathBuf::from),
            "--no-view" => options.no_view = true,
            "--no-legal" => options.no_legal = true,
            "-h" | "--help" => return usage(),
            _ => logs.push(PathBuf::from(arg)),
        }
    }
    let (Some(cards), false) = (cards, logs.is_empty()) else {
        return usage();
    };
    let db = match CardDatabase::from_export(&cards) {
        Ok(db) => Arc::new(db),
        Err(error) => {
            eprintln!("could not load {}: {error}", cards.display());
            return ExitCode::FAILURE;
        }
    };

    let stdout = std::io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    let mut failed = false;
    for path in logs {
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(error) => {
                eprintln!("{}: {error}", path.display());
                failed = true;
                continue;
            }
        };
        let reader: Box<dyn BufRead> = if path.extension().is_some_and(|e| e == "gz") {
            Box::new(BufReader::new(GzDecoder::new(file)))
        } else {
            Box::new(BufReader::new(file))
        };
        match export_decisions(reader, &db, options, &mut out) {
            Ok(summary) => eprintln!(
                "{}: {} decisions, {} snapshots, {} not replayable, {} unreadable lines",
                path.display(),
                summary.decisions,
                summary.snapshots,
                summary.desynced,
                summary.unreadable
            ),
            Err(error) => {
                eprintln!("{}: {error}", path.display());
                failed = true;
            }
        }
    }
    if out.flush().is_err() || failed {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
