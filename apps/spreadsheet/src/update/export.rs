//! A values copy is independent of saving the editable sheet. It never
//! replaces a file, moves the document, clears its draft or changes its watcher.

use std::path::PathBuf;

use serde_json::json;
use yantrik_app::effects::Effects;

use super::{cells, say, surface};
use crate::caller::Caller;
use crate::command::Command;
use crate::files::save::{save_csv, SaveJob};
use crate::model::{Model, Work};
use crate::YSheets;

pub fn start(m: &mut Model, fx: &mut Effects<YSheets>, target: PathBuf, caller: Option<Caller>) {
    if m.busy.is_some() {
        return say(m, "Finish the current file operation first.");
    }
    let surface = caller.is_some();
    let agent = caller.is_some_and(|c| c.agent);
    let disk = m.disk.clone();
    let snapshot = m.sheet().snapshot();
    let elsewhere = m.state_dir.join("kept");
    m.busy = Some(Work::Export);
    say(m, "Exporting values…");
    let lost = Command::Exported { surface, result: Err("The export did not finish.".into()) };
    fx.spawn_or(lost, move |_| {
        // Solve the revision the person requested, even if its normal calculation is in flight.
        let solved = snapshot.solve();
        let (rows, cols) = solved.used();
        let mut text = String::new();
        for row in solved.values().chunks(solved.cols().max(1)).take(rows) {
            let fields = row[..cols].iter().map(|v| v.display()).collect();
            text.push_str(&crate::csv::write(&[fields]));
            if text.len() as u64 > crate::files::MAX_FILE_BYTES {
                return Command::Exported { surface, result: Err("The exported values exceed the 16 MB CSV limit.".into()) };
            }
        }
        let job = SaveJob {
            text, target, own: None, on_disk: None, unsure: None, inode: None,
            overwrite: false, agent, others: Vec::new(), elsewhere,
        };
        let result = save_csv(job, true, disk.as_ref())
            .map(|saved| (rows, cols, saved.wrote.bytes))
            .map_err(|why| {
                if why.there {
                    "Choose a new filename to export values. That file already exists.".into()
                } else {
                    why.failed.error.sentence
                }
            });
        Command::Exported { surface, result }
    });
}

pub fn landed(m: &mut Model, fx: &mut Effects<YSheets>, surface: bool, result: Result<(usize, usize, u64), String>) {
    m.busy = None;
    match result {
        Ok((rows, cols, bytes)) => {
            cells::done(m, format!("Exported values from {rows} rows and {cols} columns to CSV."));
            if surface {
                surface::answer(m, fx, json!({ "rows": rows, "cols": cols, "bytes": bytes, "dirty": m.modified() }));
            }
        }
        Err(error) if surface => surface::refuse(m, fx, error),
        Err(error) => { cells::failed(m, error); }
    }
}
