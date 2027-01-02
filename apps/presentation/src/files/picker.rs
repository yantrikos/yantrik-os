//! Choosing a file: the desktop's own file picker, asked in yPresent's words.

use std::path::PathBuf;

pub use yantrik_file_picker::Choice;
use yantrik_file_picker::{open_file, save_file, Question};

/// What the person is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wanted {
    /// Where to save the deck, with the place to suggest.
    SaveAs(PathBuf),
    /// The picture beside the selected slide's text.
    Picture,
}

/// Who is asked.
pub type Ask = std::sync::Arc<dyn Fn(&Wanted) -> Choice + Send + Sync>;

/// The desktop's picker. A test puts a stand-in in the model, so it never opens a real one.
pub fn desktop() -> Ask {
    std::sync::Arc::new(|wanted| match wanted {
        Wanted::SaveAs(suggested) => {
            let question = Question {
                title: "Save the deck as".into(),
                kind: "yPresent decks".into(),
                patterns: vec![format!("*.{}", crate::deck::EXTENSION)],
                ..Question::default()
            };
            save_file(&question, Some(suggested))
        }
        Wanted::Picture => open_file(&Question {
            title: "Choose a picture".into(),
            kind: "Pictures".into(),
            patterns: ["*.png", "*.jpg", "*.jpeg"].map(String::from).to_vec(),
            media: ["image/png", "image/jpeg"].map(String::from).to_vec(),
            ..Question::default()
        }),
    })
}
