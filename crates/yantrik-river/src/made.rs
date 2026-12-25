//! What a mind made, as knots: which receipts are one knot, and the sentence for a knot of several.

use crate::record::{capital, join_names, number, MadeRec, GROUP_MINUTES};

/// A knot of several acts spans at most this many minutes in all, however each follows the one before.
pub const SPAN_MINUTES: f32 = 15.0;

/// Indexes into `made` (already in time order) grouped: acts of one non-empty group, each within [`GROUP_MINUTES`] of the
/// one before it, are one cluster; everything else stands alone. In order of the first of each.
pub(crate) fn clusters(made: &[(usize, &MadeRec)]) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = Vec::new();
    let mut open: Vec<(String, usize)> = Vec::new(); // group -> index into `out`
    for (k, (_, m)) in made.iter().enumerate() {
        let joined = (!m.group.is_empty())
            .then(|| open.iter().find(|(g, i)| *g == m.group && m.at - made[*out[*i].last().expect("not empty")].1.at <= GROUP_MINUTES && m.at - made[out[*i][0]].1.at <= SPAN_MINUTES).map(|(_, i)| *i))
            .flatten();
        match joined {
            Some(i) => out[i].push(k),
            None => {
                out.push(vec![k]);
                if !m.group.is_empty() {
                    open.retain(|(g, _)| *g != m.group);
                    open.push((m.group.clone(), out.len() - 1));
                }
            }
        }
    }
    out
}

/// The sentence for a knot, and what is said only when it is chosen (each of several, by name). Only distinct objects
/// are counted: one thing changed often is that thing, named when it has a title; without ids, the changes are counted.
pub(crate) fn said(acts: &[&MadeRec]) -> (String, String) {
    let rec = acts[0];
    if acts.len() == 1 {
        return (rec.what.clone(), String::new());
    }
    let n = acts.len();
    let ids: Vec<&str> = acts.iter().map(|m| m.id.as_str()).collect();
    let said = |template: &str, n: usize| template.replace("{N}", &capital(&number(n))).replace("{n}", &number(n));
    let changes = |n: usize| if rec.changes.is_empty() { said(&rec.many, n) } else { said(&rec.changes, n) };
    if ids.iter().any(|i| i.is_empty()) {
        return (changes(n), named(acts));
    }
    let mut distinct = ids.clone();
    distinct.sort_unstable();
    distinct.dedup();
    match distinct.len() {
        1 if !rec.label.trim().is_empty() => (rec.what.clone(), String::new()),
        1 => (changes(n), String::new()),
        d => (said(&rec.many, d), named(acts)),
    }
}

/// Each object once, in the order of its first act, in quotes as everywhere a title is said.
fn named(acts: &[&MadeRec]) -> String {
    let mut seen: Vec<&str> = Vec::new();
    for l in acts.iter().map(|m| m.label.trim()).filter(|l| !l.is_empty()) {
        if !seen.contains(&l) {
            seen.push(l);
        }
    }
    let quoted: Vec<String> = seen.iter().map(|l| format!("\"{}\"", l.replace(['"', '\u{201c}', '\u{201d}'], "'"))).collect();
    join_names(&quoted.iter().map(String::as_str).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use crate::record::*;
    use crate::words::Unread;

    fn none() -> Records {
        Records { events: Source::Read(vec![]), unread_events: 0, promises: Source::Read(vec![]), mail: Source::Read(vec![]), made: Source::Read(vec![]) }
    }

    /// Pi changed a note: its sentence, and its sentence for several, as `said.rs` writes them.
    fn changed(at: f32, id: &str, label: &str) -> MadeRec {
        let what = if label.is_empty() { "Pi changed a note.".to_string() } else { format!("Pi changed the note \"{label}\".") };
        MadeRec { what, at, group: "notes-change:Pi".into(), many: "Pi changed {n} notes.".into(), label: label.into(), id: id.into(), changes: "Pi made {n} changes in Notes.".into() }
    }

    fn line(made: Vec<MadeRec>) -> (Vec<String>, Vec<String>) {
        let mut r = none();
        r.made = Source::Read(made);
        let b = build(&r, 1000.0, Guard::Open);
        (b.lines, b.notes.iter().map(|n| n.more.clone()).collect())
    }

    #[test]
    fn one_note_changed_three_times_is_one_note_not_three_notes() {
        let (lines, _) = line(vec![changed(600.0, "n1", "Plan"), changed(602.0, "n1", "Plan"), changed(604.0, "n1", "Plan")]);
        assert_eq!(lines, vec!["Pi changed the note \"Plan\"."]);
    }

    #[test]
    fn without_its_title_it_is_the_changes_that_are_counted() {
        let (lines, _) = line(vec![changed(600.0, "n1", ""), changed(602.0, "n1", ""), changed(604.0, "n1", "")]);
        assert_eq!(lines, vec!["Pi made three changes in Notes."]);
        let (lines, _) = line(vec![changed(600.0, "", "A"), changed(602.0, "", "A"), changed(604.0, "", "B")]);
        assert_eq!(lines, vec!["Pi made three changes in Notes."], "no ids: changes are counted, not notes");
    }

    #[test]
    fn one_event_changed_thirty_times_is_thirty_changes() {
        let all = (0..30)
            .map(|i| MadeRec { what: "Pi changed an event in your calendar.".into(), at: 600.0 + (i % 5) as f32, group: "calendar-change:Pi".into(), many: "Pi changed {n} things in your calendar.".into(), id: "e1".into(), changes: "Pi made {n} changes in your calendar.".into(), ..MadeRec::default() })
            .collect();
        let (lines, _) = line(all);
        assert_eq!(lines, vec!["Pi made 30 changes in your calendar."]);
    }

    #[test]
    fn only_distinct_objects_are_counted_and_named() {
        let (lines, more) = line(vec![changed(600.0, "a", "Plan"), changed(601.0, "b", "Shopping"), changed(602.0, "a", "Plan"), changed(603.0, "c", "Ideas")]);
        assert_eq!(lines, vec!["Pi changed three notes."]);
        assert_eq!(more, vec!["\"Plan\", \"Shopping\" and \"Ideas\"."]);
    }

    #[test]
    fn a_knot_of_several_is_not_named_after_one_of_them() {
        let mut r = none();
        r.made = Source::Read(vec![changed(600.0, "a", "Plan"), changed(601.0, "b", "Shopping")]);
        assert_eq!(build(&r, 1000.0, Guard::Open).notes[0].name, "Pi changed two notes");
        r.made = Source::Read(vec![changed(600.0, "a", "Plan")]);
        assert_eq!(build(&r, 1000.0, Guard::Open).notes[0].name, "Plan");
    }

    #[test]
    fn what_is_stamped_later_than_now_is_not_drawn_as_done_and_is_said() {
        let mut r = none();
        r.made = Source::Read(vec![changed(912.0, "a", "Plan"), changed(500.0, "b", "Shopping")]);
        let b = build(&r, 543.0, Guard::Open);
        assert_eq!(b.lines, vec!["Pi changed the note \"Shopping\"."]);
        assert_eq!(b.unreadable, vec![LATER_THAN_NOW]);
        r.made = Source::Read(vec![changed(543.9, "a", "Plan")]);
        assert_eq!(build(&r, 543.0, Guard::Open).lines.len(), 1, "a receipt of this very minute is not later");
    }

    #[test]
    fn a_knot_of_several_acts_spans_at_most_fifteen_minutes_in_all() {
        // Each within five minutes of the one before, for twenty minutes: not one knot.
        let acts: Vec<MadeRec> = (0..5).map(|i| changed(600.0 + 5.0 * i as f32, &format!("n{i}"), &format!("N{i}"))).collect();
        let (lines, _) = line(acts);
        assert_eq!(lines, vec!["Pi changed four notes.", "Pi changed the note \"N4\"."]);
    }

    #[test]
    fn what_could_not_be_read_comes_to_the_calendar_or_a_part() {
        let mut r = none();
        r.events = Source::Unreadable;
        assert_eq!(unread_of(&build(&r, 600.0, Guard::Open).unreadable), Unread::Calendar);
        let mut r = none();
        r.unread_events = 2;
        assert_eq!(unread_of(&build(&r, 600.0, Guard::Open).unreadable), Unread::Part);
        let mut r = none();
        r.made = Source::Unreadable;
        assert_eq!(unread_of(&build(&r, 600.0, Guard::Open).unreadable), Unread::Part);
        assert_eq!(unread_of(&[]), Unread::No);
        assert_eq!(unread_of(&[CALENDAR_UNREADABLE.to_string(), "x".into()]), Unread::Calendar);
    }

    #[test]
    fn a_carried_event_is_on_until_its_end() {
        let mut r = none();
        r.events = Source::Read(vec![EventRec::carried("Night shift", 840.0), EventRec::all_day("Offsite")]);
        let b = build(&r, 600.0, Guard::Open);
        let shift = b.lines.iter().position(|l| l.starts_with("Night shift")).unwrap();
        assert_eq!((b.notes[shift].end, b.notes[shift].carried), (Some(840.0), true));
        let off = b.lines.iter().position(|l| l.starts_with("Offsite")).unwrap();
        assert_eq!((b.notes[off].end, b.notes[off].carried), (None, false));
    }

    #[test]
    fn direction_changing_and_invisible_characters_are_lost_from_a_title() {
        let bad = ["\u{202a}", "\u{202e}", "\u{2066}", "\u{2069}", "\u{200b}", "\u{200f}", "\u{2028}", "\u{2029}", "\u{feff}", "\u{61c}", "\u{2060}", "\u{2064}", "\u{ad}"];
        for c in bad {
            assert_eq!(tidy(&format!("Pl{c}an"), 200), "Plan", "U+{:04X}", c.chars().next().unwrap() as u32);
        }
        assert_eq!(tidy("Zoë 会議", 200), "Zoë 会議", "letters of any script stay");
    }
}
