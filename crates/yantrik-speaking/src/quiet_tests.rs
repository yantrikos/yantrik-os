//! Nothing spoken is logged, put in an error or kept: held by reading the program's and the client's own sources.

const SOURCES: [(&str, &str); 12] = [
    ("client.rs", include_str!("client.rs")),
    ("engine.rs", include_str!("engine.rs")),
    ("espeak.rs", include_str!("espeak.rs")),
    ("first.rs", include_str!("first.rs")),
    ("ids.rs", include_str!("ids.rs")),
    ("main.rs", include_str!("main.rs")),
    ("pcm.rs", include_str!("pcm.rs")),
    ("pieces.rs", include_str!("pieces.rs")),
    ("server.rs", include_str!("server.rs")),
    ("speak.rs", include_str!("speak.rs")),
    ("style.rs", include_str!("style.rs")),
    ("wire.rs", include_str!("wire.rs")),
];

#[test]
fn no_source_logs_prints_or_writes_a_file() {
    for (name, src) in SOURCES {
        for word in ["tracing", "println!", "eprintln!", "print!(", "dbg!", "log::", "File::create", "fs::write", "OpenOptions", "format!(\"{text", "{text}", "{sentence}"] {
            assert!(!src.contains(word), "{name}: {word}");
        }
    }
}

#[test]
fn the_only_program_the_worker_starts_is_espeak_ng_by_its_full_name_with_nothing_of_the_text_in_its_arguments() {
    let espeak = include_str!("espeak.rs");
    assert_eq!(espeak.matches("Command::new(").count(), 1);
    assert!(espeak.contains("const PROGRAM: &str = \"/usr/bin/espeak-ng\";") && espeak.contains(".env_clear()") && espeak.contains(".stderr(Stdio::null())"));
    let args = &espeak[espeak.find(".args([").unwrap()..];
    let args = &args[..args.find("])").unwrap()];
    assert!(!args.contains("text") && !args.contains("words"), "the text goes in on its stdin: {args}");
    for (name, src) in SOURCES {
        if name != "espeak.rs" && name != "client.rs" {
            assert!(!src.contains("Command::new"), "{name}");
        }
    }
}

#[test]
fn an_error_is_a_kind_and_never_a_text() {
    let speak = include_str!("speak.rs");
    let failed = &speak[speak.find("pub enum Failed").unwrap()..];
    let failed = &failed[..failed.find('}').unwrap()];
    assert!(!failed.contains('(') && !failed.contains("String"), "{failed}");
}
