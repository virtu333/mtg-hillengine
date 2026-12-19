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
//!
//! ```text
//! phase-decisions --cards card-data.json --positions LOG... > positions.jsonl
//! ```
//!
//! writes positions for the simulator instead (`server_core::position`): for
//! each LOG a header line, then one line per position. The output holds both
//! hands and the library order, like the logs it is made from.

use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use engine::database::CardDatabase;
use flate2::read::GzDecoder;
use server_core::decision_log::{export_decisions, ExportOptions};
use server_core::position::export_positions;

fn usage() -> ExitCode {
    eprintln!("usage: phase-decisions --cards card-data.json [--no-view] [--no-legal] LOG...");
    eprintln!("       phase-decisions --cards card-data.json --positions LOG...");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let mut cards: Option<PathBuf> = None;
    let mut options = ExportOptions::default();
    let mut positions = false;
    let mut logs: Vec<PathBuf> = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--cards" => cards = args.next().map(PathBuf::from),
            "--no-view" => options.no_view = true,
            "--no-legal" => options.no_legal = true,
            "--positions" => positions = true,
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
        let mut reader: Box<dyn BufRead> = if path.extension().is_some_and(|e| e == "gz") {
            Box::new(BufReader::new(GzDecoder::new(file)))
        } else {
            Box::new(BufReader::new(file))
        };
        if positions {
            if !write_positions(&path, &mut reader, &db, &mut out) {
                failed = true;
            }
            continue;
        }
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

/// One log's positions: a header line, then a line per position. Says on
/// stderr what the log gave; false when it gave nothing that can be read.
fn write_positions(
    path: &std::path::Path,
    reader: &mut dyn BufRead,
    db: &Arc<CardDatabase>,
    out: &mut impl Write,
) -> bool {
    let mut text = String::new();
    if let Err(error) = reader.read_to_string(&mut text) {
        eprintln!("{}: {error}", path.display());
        return false;
    }
    // A log that never reached its end line names no record: its file does.
    let stem = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.split('.').next())
        .map(str::to_string);
    let export = match export_positions(&text, db, stem.as_deref()) {
        Ok(export) => export,
        Err(error) => {
            eprintln!("{}: {error}", path.display());
            return false;
        }
    };
    let mut write = |value: &serde_json::Value| writeln!(out, "{value}").is_ok();
    if !write(&export.header) {
        return false;
    }
    for position in &export.positions {
        let mut value = match serde_json::to_value(position) {
            Ok(value) => value,
            Err(error) => {
                eprintln!("{}: {error}", path.display());
                return false;
            }
        };
        value["t"] = serde_json::Value::from("position");
        if !write(&value) {
            return false;
        }
    }
    let s = &export.summary;
    eprintln!(
        "{}: {} decisions ({} not replayable, {} taken back), {} at a clean point; {} positions ({} at the start of a turn, {} mulligans), {} plays",
        path.display(),
        s.decisions,
        s.unverified,
        s.taken_back,
        s.clean,
        s.positions,
        s.turn_starts,
        s.mulligans,
        s.plays
    );
    true
}
