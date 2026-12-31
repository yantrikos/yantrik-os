use crate::heard::{legacy, record, verdict, Heard, Verdict, Why};
use crate::marks::Kind;

fn h(name: &str, kind: Kind, turn: u64) -> Heard {
    Heard::new(name, kind, turn, false)
}

fn recorded(items: &[Heard]) -> Vec<Heard> {
    let mut list = Vec::new();
    for i in items {
        record(&mut list, i.clone(), 64);
    }
    list
}

#[test]
fn a_read_of_this_answer_counts_in_its_own_turn_only() {
    let list = recorded(&[h("os_describe", Kind::ThisAnswer, 3)]);
    assert_eq!(verdict(&list, 3, false), Verdict::ThisAnswer);
    assert_eq!(verdict(&list, 4, false), Verdict::Clear);
    assert_eq!(verdict(&list, 2, false), Verdict::Clear);
}

#[test]
fn a_second_read_of_the_same_name_in_a_later_turn_is_noticed() {
    let list = recorded(&[h("os_describe", Kind::ThisAnswer, 3), h("os_describe", Kind::ThisAnswer, 4)]);
    assert_eq!(verdict(&list, 3, false), Verdict::ThisAnswer);
    assert_eq!(verdict(&list, 4, false), Verdict::ThisAnswer, "the chat had read it before, and the turn read it again");
    assert_eq!(verdict(&list, 5, false), Verdict::Clear);
}

#[test]
fn a_read_whose_turn_cannot_be_told_counts_for_the_running_turn_and_the_next() {
    let list = recorded(&[Heard::new("terminal.run", Kind::ThisAnswer, 7, true)]);
    assert_eq!(verdict(&list, 7, false), Verdict::ThisAnswer);
    assert_eq!(verdict(&list, 8, false), Verdict::ThisAnswer);
    assert_eq!(verdict(&list, 9, false), Verdict::Clear);
}

#[test]
fn the_whole_chat_stays_whole_in_every_turn_and_names_its_reason() {
    for (name, why) in [("email.search", Why::Mail), ("mail.read", Why::Mail), ("vault.get", Why::Password), ("browser.password_fill", Why::Password), ("card.details", Why::Private), ("brand_new", Why::Private)] {
        let list = recorded(&[h("calendar.list", Kind::Said, 1), h(name, Kind::WholeChat, 1)]);
        for turn in [1, 2, 50] {
            assert_eq!(verdict(&list, turn, false), Verdict::WholeChat(why), "{name} in turn {turn}");
        }
    }
    let both = recorded(&[h("vault.get", Kind::WholeChat, 1), h("email.read", Kind::WholeChat, 2)]);
    assert_eq!(verdict(&both, 3, false), Verdict::WholeChat(Why::Mail));
}

#[test]
fn nothing_said_is_recorded_and_nothing_else_is_lost() {
    let list = recorded(&[h("clock.now", Kind::Said, 1), h("email.read", Kind::WholeChat, 1), h("email.read", Kind::WholeChat, 2), h("x", Kind::ThisAnswer, 2), h("x", Kind::ThisAnswer, 2)]);
    assert_eq!(list.len(), 2, "{list:?}");
    assert_eq!(verdict(&[], 1, false), Verdict::Clear);
}

#[test]
fn old_reads_of_this_answer_are_let_go_and_a_whole_chat_read_never() {
    let mut list = Vec::new();
    record(&mut list, h("email.read", Kind::WholeChat, 1), 64);
    for turn in 1..=30 {
        record(&mut list, h("terminal.run", Kind::ThisAnswer, turn), 64);
    }
    assert!(list.len() <= 4, "{list:?}");
    assert_eq!(verdict(&list, 31, false), Verdict::WholeChat(Why::Mail));
}

#[test]
fn a_full_list_counts_as_the_whole_chat() {
    assert_eq!(verdict(&[], 1, true), Verdict::WholeChat(Why::Private));
    let mut list = Vec::new();
    for n in 0..70 {
        record(&mut list, h(&format!("tool.read{n}"), Kind::WholeChat, 1), 64);
    }
    assert_eq!(verdict(&list, 2, false), Verdict::WholeChat(Why::Private));
}

#[test]
fn the_kinds_survive_a_restart() {
    let list = recorded(&[h("email.read", Kind::WholeChat, 1), Heard::new("os_describe", Kind::ThisAnswer, 5, true), h("it's a | tricky name", Kind::WholeChat, 2)]);
    let kept: Vec<String> = list.iter().map(Heard::encode).collect();
    let back: Vec<Heard> = kept.iter().map(|s| Heard::decode(s)).collect();
    assert_eq!(back, list);
    assert_eq!(verdict(&back, 5, false), Verdict::WholeChat(Why::Mail));
    assert_eq!(verdict(&back[1..2], 6, false), Verdict::ThisAnswer);
}

#[test]
fn a_record_that_cannot_be_read_is_the_whole_chat() {
    for bad in ["", "garbage", "q|1|0|x", "t|x|0|x", "t|1|2|x", "w|1|0"] {
        assert_eq!(Heard::decode(bad).kind, Kind::WholeChat, "{bad:?}");
    }
}

#[test]
fn an_old_chat_keeps_the_third_kind_for_its_names_and_for_a_describe_without_an_app() {
    let names: Vec<String> = ["calendar.list", "os_describe", "os_perception", "os_screen", "email.read", "terminal.run", "browser.go", "shell.read_screen", "memory_recall", "brand_new_tool"].iter().map(|s| s.to_string()).collect();
    let old = legacy(&names, 9);
    let kind = |n: &str| old.iter().find(|h| h.name == n).map(|h| h.kind);
    for n in ["calendar.list", "memory_recall"] {
        assert_eq!(kind(n), None, "{n}: said, so not kept");
    }
    for n in ["os_describe", "os_perception", "os_screen", "email.read", "brand_new_tool", "terminal.run", "browser.go"] {
        assert_eq!(kind(n), Some(Kind::WholeChat), "{n}");
    }
    assert_eq!(kind("shell.read_screen"), Some(Kind::ThisAnswer));
    assert!(old.iter().find(|h| h.name == "shell.read_screen").unwrap().loose, "its turn is not known: this one and the next");
}
