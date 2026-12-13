//! What the assistant offers here: the one question worth asking about a forecast — not what
//! the numbers are, they are right there, but what to do about them. The window draws it as one
//! action under the conditions (`weather.slint`), not as a rail; the framework's rail model
//! still asks the Mind and keeps the answer.

use yantrik_app::mind::Reach;
use yantrik_app::rail::{ContextItem, HasRail, Prompt, Proposal, Rail, Source, Suggestion};

use crate::forecast::Current;
use crate::model::Model;

/// The one question, built from the reading on screen. The suggestion's prompt and the only
/// place the question is written.
pub fn conditions_prompt(c: &Current) -> String {
    format!(
        "It is {} at {}, feels like {}. In at most three short lines say what to plan for \
         today. Use only these conditions.",
        c.condition, c.temperature, c.feels_like
    )
}

impl Source for Model {
    /// Nothing: the window has no rail. What it knows (the temperature, when it was read) is
    /// on the screen already, and a row that says so again is not the assistant's to list.
    fn context(&self) -> Vec<ContextItem> {
        Vec::new()
    }

    fn suggestions(&self, reach: Reach) -> Vec<Suggestion> {
        let has_reading = self.reading.current.as_ref().is_some_and(|c| !c.temperature.is_empty());
        if reach != Reach::Ready || !has_reading || self.private {
            return Vec::new();
        }
        vec![Suggestion {
            id: "advise".into(),
            label: "What should I plan for?".into(),
            detail: "reads today's conditions".into(),
            icon: "spark".into(),
            proposes: false,
        }]
    }

    fn prompt(&self, suggestion: &str) -> Option<Prompt> {
        if suggestion != "advise" {
            return None;
        }
        let current = self.reading.current.as_ref()?;
        Some(Prompt {
            text: conditions_prompt(current),
            title: "Today outside".into(),
            source: "from today's conditions".into(),
        })
    }

    fn proposal(&self, _suggestion: &str, answer: &str) -> Proposal {
        // An answer to read: no impact, nothing to apply, Close goes to dismiss.
        Proposal {
            title: "Today outside".into(),
            body: answer.into(),
            source: "from today's conditions".into(),
            verb: "Close".into(),
            ..Default::default()
        }
    }
}

impl HasRail for Model {
    fn rail(&self) -> &Rail {
        &self.rail
    }

    fn rail_mut(&mut self) -> &mut Rail {
        &mut self.rail
    }
}
