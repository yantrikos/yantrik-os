use crate::aloud_memory::*;

#[test]
fn the_two_figures_are_read_in_bytes() {
    let text = "MemTotal:       16384000 kB\nMemFree:         1000000 kB\nMemAvailable:    8192000 kB\nBuffers:            1 kB\n";
    assert_eq!(parse(text), Some(Memory { total: 16_384_000 * 1024, available: 8_192_000 * 1024 }));
}

#[test]
fn a_text_without_either_figure_is_nothing_and_a_machine_that_cannot_say_has_none_available() {
    assert_eq!(parse("MemTotal: 5 kB\n"), None);
    assert_eq!(parse("MemAvailable: 5 kB\n"), None);
    assert_eq!(parse(""), None);
    assert_eq!(parse("MemTotal: many kB\nMemAvailable: 5 kB"), None);
    assert!(now().total > 0 || cfg!(not(target_os = "linux")));
}
