use crate::output::has_a_real_sink;

#[test]
fn a_virtual_sink_is_no_sound_output_and_a_real_one_is() {
    // The capture sink that our own image makes, and the dummy that a sound server falls back to, are not outputs.
    assert!(!has_a_real_sink("0\tyantrik_capture\tPipeWire\ts16le 2ch 48000Hz\tSUSPENDED\n"));
    assert!(!has_a_real_sink("0\tauto_null\tmodule-null-sink.c\ts16le 2ch 44100Hz\tIDLE\n"));
    assert!(!has_a_real_sink("0\tyantrik_capture\tPipeWire\ts16le\tIDLE\n1\tauto_null\tPipeWire\ts16le\tIDLE\n"));
    assert!(!has_a_real_sink(""));
    assert!(!has_a_real_sink("\n  \n"));
    // A sink that appears next to it is found.
    assert!(has_a_real_sink("0\tyantrik_capture\tPipeWire\ts16le\tIDLE\n47\talsa_output.pci-0000_00_1f.3.analog-stereo\tPipeWire\ts32le 2ch 48000Hz\tRUNNING\n"));
    assert!(has_a_real_sink("3\tbluez_output.AA_BB_CC.1\tPipeWire\ts16le 2ch 48000Hz\tIDLE\n"));
}
