"""The rules of the closing sentence (#2066): `harnesses/lib/closing.py`. Every condition with a case on each side."""

import json
import unittest
from datetime import datetime

from pathlib import Path

import support  # noqa: F401  (the paths)

import closing

NOW = datetime(2026, 12, 28, 10, 0)           # a Monday
ACCEPTED = "accepted: True, settled: True"
ASKED = ("The person at the machine was asked and allowed this once, just now, for exactly these arguments. The grant is "
         "spent by the action and cannot be used again.\n")


def answer(summary, body=None, shown=None, accepted=ACCEPTED):
    lines = [summary, accepted, "revision: 3f"]
    if shown:
        lines.append("shown: " + shown)
    if body is not None:
        lines.append(json.dumps(body, indent=2))
    lines.append("state: {}")
    return "\n".join(lines)


CAL = answer("Added: Dentist", {"added": "Dentist", "on": "2026-12-29 15:00", "id": "evt-9", "all_day": False, "reminder_minutes": 10})
NOTE = answer("Note made", {"filename": "note-1.md", "title": "Clouds", "words": 3, "saved": True})
VOL = answer("Volume set", {"volume": 65, "muted": False})
OPEN = answer("Opened notes", {"app": "notes"}, shown="person")
CAL_ARGS = {"title": "Dentist", "date": "2026-12-29", "time": "15:00"}


def call(app, action, args, cid="c1", name="os_act"):
    return {"id": cid, "name": name, "arguments": json.dumps({"app": app, "action": action, "args": args})}


def run(app, action, args, told, said="Done.", ledger=None, **kw):
    calls = [call(app, action, args)]
    return closing.close(calls, {"c1": told}, {"c1": said}, ledger or closing.Ledger(), now=NOW, **kw)


def calendar(said, told=CAL, args=CAL_ARGS):
    return run("calendar", "add_event", args, told, said)


class ConditionsOfTheStep(unittest.TestCase):
    def test_an_act_that_is_done_ends_the_turn_with_the_sentence(self):
        out = calendar("Dentist is on your calendar.")
        self.assertEqual((out.text, out.how), ("Dentist is on your calendar.", "sentence"))

    def test_two_calls_in_one_answer_end_nothing(self):
        calls = [call("notes", "new_note", {"title": "Clouds"}, "c1"), call("calendar", "add_event", CAL_ARGS, "c2")]
        out = closing.close(calls, {"c1": NOTE, "c2": CAL}, {"c1": "Done.", "c2": "Done."}, closing.Ledger(), now=NOW)
        self.assertEqual((out.text, out.why), ("", "several_calls"))

    def test_a_refusal_earlier_in_the_turn_ends_nothing(self):
        ledger = closing.Ledger()
        refused = ("REFUSED — nothing was run. refused: the person at the machine was asked to allow email.send_mail and said no. "
                   "Nothing was run.")
        closing.close([call("email", "send_mail", {"to": "a@b.c"}, "m1")], {"m1": refused}, {}, ledger, refused=True, now=NOW)
        out = run("notes", "new_note", {"title": "Clouds"}, NOTE, "All done.", ledger=ledger, refused=True)
        self.assertEqual((out.text, out.why), ("", "spoiled"))

    def test_a_failure_earlier_in_the_turn_ends_nothing(self):
        for failed in ("failed: files is not running", "not run: its text was not whole", "REFUSED: plan mode is on",
                       "the arguments were not valid JSON (x); send them again as a JSON object"):
            ledger = closing.Ledger()
            closing.close([call("shell", "files_new_file", {}, "f1")], {"f1": failed}, {}, ledger, now=NOW)
            out = run("notes", "new_note", {"title": "Clouds"}, NOTE, "The note is there.", ledger=ledger)
            self.assertEqual(out.why, "spoiled", failed)

    def test_something_read_from_outside_earlier_ends_nothing(self):
        for name, args in (("web_read", {"url": "http://x"}), ("run_command", {"command": "ls"}), ("read_agent", {}),
                           ("os_act", {"app": "email", "action": "read_mail", "args": {}}),
                           ("os_act", {"app": "browser", "action": "search", "args": {"q": "x"}})):
            ledger = closing.Ledger()
            closing.close([{"id": "r1", "name": name, "arguments": json.dumps(args)}], {"r1": "text from outside"}, {}, ledger, now=NOW)
            out = run("notes", "new_note", {"title": "Clouds"}, NOTE, "The note is there.", ledger=ledger)
            self.assertEqual(out.why, "outside", name)

    def test_looking_at_the_desktop_first_is_not_reading_outside(self):
        ledger = closing.Ledger()
        for name in ("os_apps", "os_describe", "more_tools", "memory_recall"):
            closing.close([{"id": "d1", "name": name, "arguments": "{}"}], {"d1": "notes, calendar"}, {}, ledger, now=NOW)
        self.assertEqual(run("notes", "new_note", {"title": "Clouds"}, NOTE, "The note is there.", ledger=ledger).how, "sentence")

    def test_a_loop_that_is_not_clear_ends_nothing(self):
        out = run("notes", "new_note", {"title": "Clouds"}, NOTE, "The note is there.", clear=False)
        self.assertEqual((out.text, out.why), ("", "not_clear"))

    def test_the_acts_on_the_list_and_only_those(self):
        cases = [("notes", "new_note", {"title": "Clouds"}, NOTE),
                 ("notes", "append", {"title": "Clouds", "text": "x"}, NOTE),
                 ("calendar", "add_event", CAL_ARGS, CAL),
                 ("shell", "open_app", {"name": "notes"}, OPEN),
                 ("shell", "show_to_person", {"name": "notes"}, OPEN),
                 ("shell", "set_volume", {"level": 65}, VOL),
                 ("shell", "set_mute", {"muted": True}, answer("Muted", {"volume": 65, "muted": True})),
                 ("shell", "set_brightness", {"level": 40}, answer("Set", {"available": True, "level": 40})),
                 ("shell", "set_dark_style", {"dark": True}, answer("Set", {"dark": True, "changed": True})),
                 ("shell", "set_do_not_disturb", {"on": True}, answer("Set", {"do_not_disturb": True}))]
        for app, action, args, told in cases:
            self.assertEqual(run(app, action, args, told).how, "sentence", action)
        for app, action in (("shell", "files_go"), ("shell", "files_new_file"), ("notes", "set_content"), ("notes", "open_note"),
                            ("calendar", "delete_event"), ("email", "send_mail"), ("shell", "run_command"), ("music", "pause")):
            out = run(app, action, {"path": "~"}, answer("Done", {}, shown="person"))
            self.assertEqual((out.text, out.why), ("", "not_listed"), action)

    def test_append_only_with_a_title(self):
        self.assertEqual(run("notes", "append", {"text": "x"}, NOTE).why, "not_listed")
        self.assertEqual(run("notes", "append", {"text": "x", "title": "  "}, NOTE).why, "not_listed")

    def test_an_event_with_attendees_in_the_past_or_with_no_real_date_is_not_on_the_list(self):
        for args in (dict(CAL_ARGS, attendees="a@b.c"), dict(CAL_ARGS, date="2026-12-27"), dict(CAL_ARGS, date="2026-12-28", time="09:00"),
                     dict(CAL_ARGS, date="2026-02-30"), dict(CAL_ARGS, date="next friday"), dict(CAL_ARGS, time=None)):
            self.assertEqual(calendar("Dentist is on your calendar.", args=args).why, "not_listed", args)
        self.assertEqual(calendar("Dentist is on your calendar.", args=dict(CAL_ARGS, date="2026-12-28", time="11:00")).how, "sentence")
        self.assertEqual(calendar("Dentist is on your calendar.", args=dict(CAL_ARGS, time=None, all_day=True)).how, "sentence")
        self.assertEqual(calendar("Dentist is on your calendar.", args=dict(CAL_ARGS, attendees="")).how, "sentence")

    def test_the_answer_must_say_accepted_and_settled(self):
        for told in ("Done.", answer("x", accepted="accepted: False, settled: True"), answer("x", accepted="accepted: True, settled: False"),
                     "failed: " + NOTE, "Note made\nnot accepted: True, settled: True"):
            self.assertEqual(run("notes", "new_note", {"title": "Clouds"}, told, "The note is there.").why, "not_done", told)

    def test_opening_needs_shown_person(self):
        for shown in ("mind-view", "nowhere", None):
            out = run("shell", "open_app", {"name": "notes"}, answer("Opened notes", {}, shown=shown), "Notes is open.")
            self.assertEqual(out.why, "not_done", shown)
        self.assertEqual(run("shell", "open_app", {"name": "notes"}, OPEN, "Notes is open.").how, "sentence")

    def test_an_act_the_person_was_asked_about_ends_nothing(self):
        out = run("notes", "new_note", {"title": "Clouds"}, ASKED + NOTE, "The note is there.")
        self.assertEqual((out.text, out.why), ("", "asked"))


class TheSentence(unittest.TestCase):
    def line_for(self, said, **kw):
        out = calendar(said, **kw)
        self.assertEqual(out.how, "line", (said, out))
        self.assertEqual(out.text, "Dentist, tomorrow 15:00, is on your calendar.")
        return out

    def test_the_forms_that_are_dropped_for_the_desktops_line(self):
        for said, why in (("Dentist is on your calendar. " + "More words. " * 25, "too_long"),
                          ("Done. Dentist is set. It is on your calendar.", "too_long"),
                          ("Dentist is set.\nIt is on your calendar.\nAll done.", "too_long"),
                          ("| a | b |\n|---|---|", "table"),
                          ("Dentist is set, see https://example.com.", "link"),
                          ("Dentist is set, see www.example.com.", "link"),
                          ("Dentist is set, see [here](x).", "link"),
                          ("Dentist is set. Want a reminder too?", "question"),
                          ("Dentist is set. I'll check your mail next.", "announces"),
                          ("Dentist is set. I also told Anna.", "second_deed"),
                          ("Dentist is set and I sent the invitation.", "second_deed"),
                          ("Dentist is set, and I invited Sam and reminded you.", "second_deed"),
                          ("Dentist is set and shared with the family.", "second_deed"),
                          ("Dentist is set, and you are free that day.", "claims_more"),
                          ("Dentist is set. Nothing else clashes.", "claims_more")):
            out = self.line_for(said)
            self.assertEqual(out.why, why, said)

    def test_the_forms_that_stand(self):
        for said in ("Dentist is on your calendar.", "Dentist is set for 3 pm.", "Dentist is set for 15:00.", "Booked Dentist for tomorrow at 3 pm.",
                     "Dentist is on Tuesday 29 December at 15:00.", "Dentist is set for 29 December.", "Dentist is set, 2026-12-29 at 15:00.",
                     "Dentist is set for tomorrow.", "Your “Dentist” is booked.", 'Your "Dentist" is booked.', "Done. The Dentist is booked."):
            out = calendar(said)
            self.assertEqual((out.how, out.text), ("sentence", said), said)

    def test_a_time_a_date_a_weekday_or_a_day_the_receipt_does_not_hold(self):
        for said in ("Dentist is set for 4 pm.", "Dentist is set for 15:30.", "Dentist is set for noon.", "Dentist is set for 30 December.",
                     "Dentist is set for January 2.", "Dentist is set for 2026-12-30.", "Dentist is set for Friday.",
                     "Dentist is set for Monday at 15:00.", "Dentist is set for today.", "Dentist is set for yesterday.",
                     "Dentist is set for 3 pm in March.", "Dentist is set for 5 minutes."):
            self.assertEqual(calendar(said).why, "unknown_fact", said)

    def test_a_number_the_answer_does_not_hold_is_dropped_and_the_answer_beats_the_arguments(self):
        out = run("shell", "set_volume", {"level": 80}, VOL, "Volume is at 80.")
        self.assertEqual((out.how, out.why, out.text), ("line", "unknown_fact", "Volume is at 65 percent."))
        out = run("shell", "set_volume", {"level": 80}, VOL, "Volume is at 65.")
        self.assertEqual((out.how, out.text), ("sentence", "Volume is at 65."))

    def test_the_arguments_stand_in_where_the_answer_says_nothing(self):
        self.assertEqual(run("shell", "set_brightness", {"level": 40}, answer("Set", {}), "Brightness is at 40.").how, "sentence")
        self.assertNotEqual(run("shell", "set_brightness", {"level": 40}, answer("Set", {}), "Brightness is at 50.").how, "sentence")

    def test_a_name_the_receipt_does_not_hold_is_dropped(self):
        for said in ("Dentist with Anna is booked.", "Dentist is set in your Work calendar.", "It is in your Work folder.",
                     "Your “Doctor” is booked.", "Dentist is set, Sam."):
            self.assertEqual(calendar(said).why, "unknown_name", said)

    def test_the_first_word_of_a_sentence_may_be_any_word(self):
        self.assertEqual(calendar("Lunch is booked.").how, "sentence")
        self.assertEqual(calendar("Dentist is booked, Lunch too.").why, "unknown_name")

    def test_the_review_examples(self):
        self.assertEqual(calendar("I also told Anna.").why, "second_deed")
        out = run("notes", "new_note", {"title": "Clouds"}, NOTE, "It is in your Work folder.")
        self.assertEqual((out.how, out.why, out.text), ("line", "unknown_name", "The note “Clouds” is there."))
        self.assertEqual(calendar("You are free that day.").why, "claims_more")


class WhenTheSentenceIsDroppedButTheStepEnds(unittest.TestCase):
    def test_the_desktops_line_for_each_act(self):
        for app, action, args, told, line in (
                ("notes", "new_note", {"title": "Clouds"}, NOTE, "The note “Clouds” is there."),
                ("notes", "append", {"title": "Clouds", "text": "x"}, NOTE, "The text is added to “Clouds”."),
                ("calendar", "add_event", CAL_ARGS, CAL, "Dentist, tomorrow 15:00, is on your calendar."),
                ("calendar", "add_event", dict(CAL_ARGS, date="2026-12-31", time=None, all_day=True),
                 answer("Added", {"added": "Dentist", "on": "2026-12-31", "all_day": True}), "Dentist, Thursday 31 December, is on your calendar."),
                ("shell", "open_app", {"name": "notes"}, OPEN, "Notes is open."),
                ("shell", "set_volume", {"level": 80}, VOL, "Volume is at 65 percent."),
                ("shell", "set_mute", {"muted": True}, answer("x", {"volume": 65, "muted": True}), "Sound is muted."),
                ("shell", "set_mute", {"muted": False}, answer("x", {"volume": 65, "muted": False}), "Sound is on."),
                ("shell", "set_brightness", {"level": 40}, answer("x", {"available": True, "level": 40}), "Brightness is at 40 percent."),
                ("shell", "set_dark_style", {"dark": True}, answer("x", {"dark": True}), "The dark style is on."),
                ("shell", "set_dark_style", {"dark": False}, answer("x", {"dark": False}), "The light style is on."),
                ("shell", "set_do_not_disturb", {"on": True}, answer("x", {"do_not_disturb": True}), "Do not disturb is on."),
                ("shell", "set_do_not_disturb", {"on": False}, answer("x", {"do_not_disturb": False}), "Do not disturb is off.")):
            out = run(app, action, args, told, "I also told Anna.")
            self.assertEqual((out.how, out.text), ("line", line), action)

    def test_no_line_can_be_made_when_the_answer_lacks_what_it_needs(self):
        out = run("shell", "set_volume", {"level": 80}, answer("Volume set", {}), "Volume is at 80 percent. I also told Anna.")
        self.assertEqual((out.text, out.why), ("", "no_line"))

    def test_without_a_sentence_of_the_models_the_loop_goes_on(self):
        for said in (None, "", "   ", 5, ["Done."], {"a": 1}, True):
            out = run("notes", "new_note", {"title": "Clouds"}, NOTE, said)
            self.assertEqual((out.text, out.why), ("", "no_sentence"), said)

    def test_a_sentence_of_another_kind_than_a_string_is_never_shown(self):
        for said in (5, ["The note is there."]):
            self.assertEqual(run("notes", "new_note", {"title": "Clouds"}, NOTE, said).text, "")


class TheNamesAreTheApps(unittest.TestCase):
    def test_every_act_on_the_list_and_every_name_it_reads_stands_in_the_apps_own_code(self):
        root = Path(__file__).resolve().parents[2]
        read = lambda *names: "".join((root / n).read_text(encoding="utf-8") for n in names)
        notes = read("apps/notes/src/intents/writing.rs", "apps/notes/src/update/surface/answer.rs", "apps/notes/src/describe.rs")
        calendar = read("apps/calendar/src/intents/writing.rs", "apps/calendar/src/update/form.rs")
        levels = read("crates/yantrik-ui/src/control_levels_actions.rs", "crates/yantrik-ui/src/control_levels.rs")
        shell = read("crates/yantrik-ui/src/control.rs", "crates/yantrik-ui/src/control_theme.rs")
        for source, names in ((notes, ("new_note", "append", '"title"', '"text"')),
                              (calendar, ("add_event", '"title"', '"date"', '"time"', '"attendees"', '"all_day"', '"added"', '"on"')),
                              (levels, ("set_volume", "set_mute", "set_brightness", '"volume"', '"muted"', '"level"')),
                              (shell, ("open_app", "show_to_person", "set_dark_style", "set_do_not_disturb", '"dark"', '"on"', '"do_not_disturb"',
                                       '"name"', '"target"', '"app"'))):
            for name in names:
                self.assertIn(name, source, name)
        # The list is these and no others, and each is one the module has a line for.
        import closing
        self.assertEqual(sorted("%s.%s" % key for key in closing._ACTS),
                         sorted(["notes.new_note", "notes.append", "calendar.add_event", "shell.open_app", "shell.show_to_person",
                                 "shell.set_volume", "shell.set_mute", "shell.set_brightness", "shell.set_dark_style", "shell.set_do_not_disturb"]))


class TheField(unittest.TestCase):
    def test_the_schema_of_os_act_has_the_field_and_no_other_tool_has(self):
        schemas = [{"type": "function", "function": {"name": "os_act", "description": "d", "parameters": {
                       "type": "object", "properties": {"app": {"type": "string"}}, "required": ["app"]}}},
                   {"type": "function", "function": {"name": "os_apps", "description": "d", "parameters": {"type": "object", "properties": {}}}}]
        before = json.dumps(schemas)
        shown = closing.with_field(schemas)
        self.assertEqual(json.dumps(schemas), before, "the tools of the bridge are not changed in place")
        self.assertIn("then_say", shown[0]["function"]["parameters"]["properties"])
        prop = shown[0]["function"]["parameters"]["properties"]["then_say"]
        self.assertEqual(prop["type"], "string")
        self.assertTrue(prop["description"].startswith("Only when this act finishes everything that was asked: the one or two sentences you would close with."))
        self.assertIn("no further step is taken", prop["description"])
        self.assertNotIn("then_say", shown[0]["function"]["parameters"]["required"])
        self.assertEqual(shown[1], schemas[1])

    def test_the_field_is_taken_out_everywhere_before_anything_is_stored(self):
        for arguments, kept in (
                ({"app": "notes", "action": "new_note", "args": {"title": "x"}, "then_say": "Done."}, {"app": "notes", "action": "new_note", "args": {"title": "x"}}),
                ({"app": "notes", "action": "new_note", "args": {"title": "x", "then_say": "Done."}}, {"app": "notes", "action": "new_note", "args": {"title": "x"}}),
                ({"app": "notes", "action": "new_note", "args": {"title": "x", "more": {"then_say": "Done."}}}, {"app": "notes", "action": "new_note", "args": {"title": "x", "more": {}}}),
                ({"app": "notes", "action": "new_note", "args": {"title": "x", "more": [{"then_say": "Done."}]}}, {"app": "notes", "action": "new_note", "args": {"title": "x", "more": [{}]}})):
            calls, said = closing.take_out([{"id": "c1", "name": "os_act", "arguments": json.dumps(arguments)}])
            self.assertEqual(json.loads(calls[0]["arguments"]), kept)
            self.assertNotIn("then_say", calls[0]["arguments"])
            self.assertEqual(said, {"c1": "Done."})

    def test_inside_another_tool_and_as_a_number_or_a_list(self):
        for name, value in (("web_read", "Done."), ("os_describe", "Done."), ("os_act", 5), ("os_act", ["Done."]), ("os_act", {"x": 1})):
            calls, said = closing.take_out([{"id": "c1", "name": name, "arguments": json.dumps({"app": "notes", "then_say": value})}])
            self.assertNotIn("then_say", calls[0]["arguments"], (name, value))
            self.assertNotIn("then_say", json.dumps(calls))

    def test_a_call_without_the_field_is_the_same_bytes(self):
        raw = '{"app": "notes",  "action":"new_note"}'
        calls, said = closing.take_out([{"id": "c1", "name": "os_act", "arguments": raw}, {"id": "c2", "name": "os_apps", "arguments": ""},
                                        {"id": "c3", "name": "os_act", "arguments": "{not json then_say"}])
        self.assertEqual([c["arguments"] for c in calls], [raw, "", "{not json then_say"])
        self.assertEqual(said, {})

    def test_the_switch(self):
        self.assertTrue(closing.enabled({}))
        self.assertTrue(closing.enabled({"YANTRIK_MIND_CLOSING": "1"}))
        self.assertFalse(closing.enabled({"YANTRIK_MIND_CLOSING": "0"}))


if __name__ == "__main__":
    unittest.main()
