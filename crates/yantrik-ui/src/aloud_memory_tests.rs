use crate::aloud_memory::*;

#[test]
fn the_figures_are_those_of_the_room_and_a_machine_that_cannot_say_has_none_available() {
    let memory = now();
    assert!(memory.total > 0 || cfg!(not(target_os = "linux")));
    assert!(memory.available <= memory.total);
}
