//! The report the bar is chosen from (#1945): reads `spoken_transcripts.tsv`, labels each row as the right act
//! (the plan of the typed form), a wrong act (any other plan) or the mind's, and prints the best score among the
//! wrong acts and the share of right acts above it. Run by `tests/voice/collect_transcripts.sh`; the bar
//! `heard::MEASURED_BAR` is set from it by a person, and from nothing else.
//!
//!     cargo run -p yantrik-say --example spoken_report -- crates/yantrik-say/tests/spoken_transcripts.tsv
#[path = "../tests/desk/mod.rs"]
mod desk;

fn main() {
    let path = std::env::args().nth(1).unwrap_or_else(|| {
        eprintln!("usage: spoken_report TABLE.tsv");
        std::process::exit(2);
    });
    let table = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        eprintln!("{path}: {e}");
        std::process::exit(1);
    });
    let mut rows = Vec::new();
    for line in table.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
        match desk::labelled(line) {
            Some(row) => rows.push(row),
            None => {
                eprintln!("not a row of seven fields: {line}");
                std::process::exit(1);
            }
        }
    }
    println!("{}", yantrik_say::heard::report(&rows));
}
