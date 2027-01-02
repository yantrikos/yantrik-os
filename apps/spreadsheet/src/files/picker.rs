//! Choosing a CSV file: the desktop's own file picker, asked in ySheets' words.

use std::path::PathBuf;

pub use yantrik_file_picker::Choice;
use yantrik_file_picker::{open_file, save_file, Question};

/// Who is asked for a file: `saving`, and the sheet's current file to suggest.
pub type Ask = std::sync::Arc<dyn Fn(bool, Option<PathBuf>) -> Choice + Send + Sync>;

/// The desktop's picker. A test puts a stand-in in the model, so it never opens a real one.
pub fn desktop() -> Ask {
    std::sync::Arc::new(|saving, current| {
        let question = Question {
            title: if saving { "Save the sheet as CSV" } else { "Open a sheet" }.into(),
            kind: "CSV files".into(),
            patterns: vec!["*.csv".into()],
            media: vec!["text/csv".into()],
            name: "sheet.csv".into(),
        };
        if saving {
            save_file(&question, current.as_deref())
        } else {
            open_file(&question)
        }
    })
}
