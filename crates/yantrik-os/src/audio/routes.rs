//! Source and sink choices from the sound server.
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub source: String,
    pub port: String,
    pub label: String,
    pub input: bool,
    pub active: bool,
    pub card: String,
    pub alsa: String,
    available: bool,
}

impl Route {
    pub fn key(&self) -> String {
        format!(
            "{}:{}:{}",
            if self.input { "in" } else { "out" },
            self.source,
            self.port
        )
    }

    /// Switch only to a row from a fresh list. Check the active route again after this returns.
    pub fn select(&self, mut run: impl FnMut(&[&str]) -> bool) -> bool {
        let (port, default) = if self.input {
            ("set-source-port", "set-default-source")
        } else {
            ("set-sink-port", "set-default-sink")
        };
        (self.port.is_empty() || run(&[port, &self.source, &self.port]))
            && run(&[default, &self.source])
    }
}

fn field<'a>(item: &'a Value, key: &str) -> &'a str {
    item[key].as_str().unwrap_or_default()
}

fn id(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

fn label(s: &str) -> String {
    s.chars()
        .filter(|c| {
            !c.is_control() && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(80)
        .collect()
}

/// Keep unknown ports selectable. A source monitoring a sink is never a microphone.
pub fn parse(data: &Value, input: bool, default: &str) -> Vec<Route> {
    let mut rows = Vec::new();
    for device in data.as_array().into_iter().flatten().take(64) {
        let source = field(device, "name");
        let props = &device["properties"];
        if !id(source)
            || (input
                && (source.ends_with(".monitor") || field(props, "device.class") == "monitor"))
        {
            continue;
        }
        let alsa = field(props, "alsa.card");
        let card = [
            "device.bus_path",
            "device.bus-path",
            "alsa.card_name",
            "alsa.card",
        ]
        .into_iter()
        .map(|k| field(props, k))
        .find(|s| !s.is_empty() && s.len() <= 160)
        .unwrap_or_default();
        let ports = device["ports"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let current = field(device, "active_port");
        let no_port = [Value::Null];
        for port in (if ports.is_empty() {
            &no_port[..]
        } else {
            ports
        })
        .iter()
        .take(24)
        {
            let name = field(port, "name");
            let availability = field(port, "availability");
            if (!ports.is_empty() && !id(name))
                || matches!(availability, "not available" | "no" | "unavailable")
            {
                continue;
            }
            let desc = field(port, "description");
            let desc = if desc.is_empty() {
                field(device, "description")
            } else {
                desc
            };
            rows.push(Route {
                source: source.into(),
                port: name.into(),
                input,
                card: card.into(),
                alsa: alsa.into(),
                label: label(if desc.is_empty() { source } else { desc }),
                active: source == default && (ports.is_empty() || current == name),
                available: matches!(availability, "available" | "yes"),
            });
            if rows.len() == 64 {
                break;
            }
        }
        if rows.len() == 64 {
            break;
        }
    }
    let labels: Vec<_> = rows.iter().map(|r| r.label.clone()).collect();
    for (i, row) in rows.iter_mut().enumerate() {
        if labels.iter().filter(|l| **l == row.label).count() > 1 {
            row.label = format!("{} ({})", row.label, i + 1);
        }
    }
    rows
}

/// Pair the jack with the headset input on the same sound card. Unknown
/// microphone availability is common, but never guess that a plug went in.
pub fn socket(inputs: &[Route], outputs: &[Route]) -> Option<String> {
    outputs
        .iter()
        .find(|r| {
            !r.card.is_empty()
                && r.available
                && r.port.contains("headphone")
                && inputs
                    .iter()
                    .any(|i| i.card == r.card && i.port.contains("headset-mic"))
        })
        .map(|r| format!("{}:{}", r.source, r.port))
}

pub fn capture_changed(before: &str, after: &str, listening: bool) -> bool {
    listening && !before.is_empty() && before != after
}

/// Maximum channel level in the mixer report. Never infer dB from a percent.
fn db(line: &str) -> Option<f32> {
    line.split('[')
        .filter_map(|s| s.split_once("dB]")?.0.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite() && (-120.0..=100.0).contains(v))
        .reduce(f32::max)
}

/// Initial attenuation only. A quiet or muted microphone is never amplified.
pub fn trim_db(capture: &str, boost: &str) -> Option<u32> {
    Some((db(capture)? + db(boost)? - 30.0).ceil().clamp(0.0, 90.0) as u32)
}

pub fn route_event(line: &str) -> bool {
    let Some((kind, target)) = line.trim().split_once(" on ") else {
        return false;
    };
    matches!(kind, "Event 'change'" | "Event 'new'" | "Event 'remove'")
        && matches!(
            target.split_whitespace().next(),
            Some("card" | "source" | "sink" | "server")
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn device(name: &str, port: &str, availability: &str) -> Value {
        json!({"name":name,"description":"USB Audio","properties":{"alsa.card":"1"},
               "ports":[{"name":port,"description":"Headset microphone","availability":availability}],
               "active_port":port})
    }

    #[test]
    fn unknown_mic_is_selectable_and_two_matching_labels_keep_distinct_ids() {
        let data = json!([
            device("usb.a", "headset-mic", "availability unknown"),
            device("usb.b", "headset-mic", "available"),
            device("gone", "mic", "not available")
        ]);
        let rows = parse(&data, true, "usb.a");
        assert_eq!(rows.len(), 2);
        assert!(rows[0].active && !rows[1].active);
        assert_ne!(rows[0].key(), rows[1].key());
        assert_ne!(rows[0].label, rows[1].label);
        assert!(!rows.iter().any(|row| row.source == "gone"));
    }

    #[test]
    fn only_a_reported_headphone_connection_on_the_same_card_asks() {
        let mut rows = parse(
            &json!([device(
                "in",
                "analog-input-headset-mic",
                "availability unknown"
            )]),
            true,
            "in",
        );
        let out = |a| {
            parse(
                &json!([device("out", "analog-output-headphones", a)]),
                false,
                "out",
            )
        };
        assert!(socket(&rows, &out("availability unknown")).is_none());
        let sinks = out("available");
        assert!(socket(&rows, &sinks).is_some());
        rows[0].card = "different".into();
        assert!(socket(&rows, &sinks).is_none());
        assert!(socket(&[], &sinks).is_none());
    }

    #[test]
    fn unplug_or_change_while_listening_ends_the_old_capture() {
        assert!(capture_changed("old", "", true));
        assert!(capture_changed("old", "new", true));
        assert!(!capture_changed("old", "old", true));
        assert!(!capture_changed("", "first", true));
        assert!(!capture_changed("old", "new", false));
    }

    #[test]
    fn level_uses_both_controls_and_never_guesses_missing_units() {
        assert_eq!(trim_db("Capture [30.00dB]", "Boost [30.00dB]"), Some(30));
        assert_eq!(trim_db("Capture [12.00dB]", "Boost [30.00dB]"), Some(12));
        assert_eq!(trim_db("Capture [0.00dB]", "Boost [15.00dB]"), Some(0));
        assert_eq!(trim_db("unavailable", "[30.00dB]"), None);
    }
}
