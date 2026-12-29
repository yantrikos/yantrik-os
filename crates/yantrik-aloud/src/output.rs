//! Which sinks of the sound server are a sound output: a card, a speaker, a screen. Not the virtual ones.

/// Sinks that nobody hears: the capture sink that our own image makes (`yantrik_capture`, so that a machine with no card can listen), and
/// the dummy a sound server falls back to when it has no device (`auto_null`, anything called `null` or `dummy`).
fn is_virtual(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("yantrik_capture") || name.contains("null") || name.contains("dummy")
}

/// Whether the lines of `pactl list short sinks` (`id<TAB>name<TAB>driver<TAB>...`) name a sink that a person can hear.
pub fn has_a_real_sink(listing: &str) -> bool {
    listing.lines().filter_map(|line| line.split('\t').nth(1)).any(|name| !name.trim().is_empty() && !is_virtual(name))
}
