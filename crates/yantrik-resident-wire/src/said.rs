//! A receipt, said as a person would say it: what was done, in a sentence, and who did it when a mind did. Never the
//! name of an action. An act this table does not know is "Something was changed in <app>."

/// One receipt's act, as the shell has it.
pub struct Act<'a> {
    pub app: &'a str,
    pub action: &'a str,
    /// The object's own name ("Stand-up"), or empty.
    pub label: &'a str,
    /// The agent the shell verified (`pi:c-7f3a91`), or empty.
    pub agent: &'a str,
    /// The shell's own companion made the call.
    pub companion: bool,
}

/// What `Act` says: the sentence, the group those like it join (a kind of act by one maker), and the sentence for
/// several (`{N}` is the number as a capitalised word, `{n}` as a word).
pub struct Said {
    pub what: String,
    pub group: String,
    pub many: String,
}

/// Who did it, said as a name: "Pi", "The companion"; `None` when it was not a mind (the person's own act).
pub fn maker(agent: &str, companion: bool) -> Option<String> {
    if companion {
        return Some("The companion".into());
    }
    let name: String = agent.split(':').next().unwrap_or("").chars().filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.')).take(24).collect();
    let mut c = name.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str())
}

fn app_name(app: &str) -> String {
    let n = app.replace(['_', '-'], " ");
    let mut c = n.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
}

/// The verbs of an act and where it happened: "was added to your calendar" / "added ... to your calendar".
struct Form {
    /// "Stand-up was added to your calendar." — `{x}` is the object.
    passive: &'static str,
    /// "{who} added {x} to your calendar."
    active: &'static str,
    /// What an object is called when it has no name.
    bare: &'static str,
    /// Several: "{N} things were added to your calendar."
    many_passive: &'static str,
    many_active: &'static str,
    group: &'static str,
}

fn form(app: &str, action: &str) -> Option<Form> {
    let f = |passive, active, bare, many_passive, many_active, group| Some(Form { passive, active, bare, many_passive, many_active, group });
    match (app, action) {
        ("calendar", "add_event" | "create_event") => f("{x} was added to your calendar.", "{who} added {x} to your calendar.", "An event", "{N} things were added to your calendar.", "{who} added {n} things to your calendar.", "calendar-add"),
        ("calendar", "update_event" | "edit_event") => f("{x} was changed in your calendar.", "{who} changed {x} in your calendar.", "An event", "{N} things were changed in your calendar.", "{who} changed {n} things in your calendar.", "calendar-change"),
        ("calendar", "delete_event" | "remove_event") => f("{x} was removed from your calendar.", "{who} removed {x} from your calendar.", "An event", "{N} things were removed from your calendar.", "{who} removed {n} things from your calendar.", "calendar-remove"),
        ("notes", "new_note" | "create_note") => f("The note {x} was made.", "{who} made the note {x}.", "A note", "{N} notes were made.", "{who} made {n} notes.", "notes-make"),
        ("notes", "append" | "append_note" | "update_note" | "edit_note") => f("The note {x} was changed.", "{who} changed the note {x}.", "A note", "{N} notes were changed.", "{who} changed {n} notes.", "notes-change"),
        ("notes", "delete" | "delete_note" | "trash_note") => f("The note {x} was thrown away.", "{who} threw away the note {x}.", "A note", "{N} notes were thrown away.", "{who} threw away {n} notes.", "notes-delete"),
        ("files", "create" | "create_file" | "new_file" | "write" | "write_file" | "save") => f("{x} was made.", "{who} made {x}.", "A file", "{N} files were made.", "{who} made {n} files.", "files-make"),
        ("files", "move" | "rename") => f("{x} was moved.", "{who} moved {x}.", "A file", "{N} files were moved.", "{who} moved {n} files.", "files-move"),
        ("files", "delete" | "trash") => f("{x} was moved to the Trash.", "{who} moved {x} to the Trash.", "A file", "{N} files were moved to the Trash.", "{who} moved {n} files to the Trash.", "files-trash"),
        ("email", "compose") => f("A draft {x} was written.", "{who} wrote a draft {x}.", "A draft", "{N} drafts were written.", "{who} wrote {n} drafts.", "email-draft"),
        _ => None,
    }
}

/// The object, said: its name, or its bare noun when it has none.
fn object(form: &Form, label: &str, passive_start: bool) -> String {
    let l = label.trim();
    if l.is_empty() {
        // "An event was added..." / "{who} added an event to ..." — the noun, lower-cased after a verb.
        let bare = form.bare.to_string();
        if passive_start { bare } else { bare.to_lowercase() }
    } else {
        l.to_string()
    }
}

pub fn say(act: &Act) -> Said {
    let who = maker(act.agent, act.companion);
    // A named mind's and the person's own acts never go together; neither do two minds'.
    let by = who.clone().unwrap_or_default();
    match form(act.app, act.action) {
        Some(form) => {
            let (template, many) = match &who {
                Some(_) => (form.active, form.many_active),
                None => (form.passive, form.many_passive),
            };
            let x = object(&form, act.label, who.is_none());
            // A draft with no subject reads "A draft was written.", not "A draft A draft was written."
            let what = if form.passive.starts_with("A draft") && act.label.trim().is_empty() {
                match &who {
                    Some(w) => format!("{w} wrote a draft."),
                    None => "A draft was written.".to_string(),
                }
            } else {
                template.replace("{who}", &by).replace("{x}", &x)
            };
            let group = if who.is_some() { format!("{}:{by}", form.group) } else { form.group.to_string() };
            Said { what, group, many: many.replace("{who}", &by) }
        }
        None => {
            let place = app_name(if act.app.trim().is_empty() { "your desktop" } else { act.app });
            let (what, many) = match &who {
                Some(w) => (format!("{w} changed something in {place}."), format!("{w} changed {{n}} things in {place}.")),
                None => (format!("Something was changed in {place}."), format!("{{N}} things were changed in {place}.")),
            };
            Said { what, group: format!("other:{}:{by}", act.app), many }
        }
    }
}
