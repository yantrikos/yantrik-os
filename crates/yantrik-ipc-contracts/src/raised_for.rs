//! An action whose grade rises with what it is given: by the type of a file the call names (#2153).
//!
//! The grade of an action is one word for every call of it. `files_open` of a picture and of a web page are
//! not the same act: the page runs in the person's browser and can send what is written in it. The action
//! says which types raise it, and to what; the registry, the shell's card and the MCP bridge all read this
//! one declaration, so there is no second list of types.

use serde_json::Value;

/// Which calls of an action are graded higher, and to what.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RaisedFor {
    /// The file types (`.html`, lower case) that raise it.
    pub types: &'static [&'static str],
    /// The grade of such a call.
    pub to: &'static str,
}

/// What is left of a name once the slashes, spaces and dots at its end are taken off: `index.html/ .` is `index.html`.
fn plain(name: &str) -> String {
    name.trim_end_matches(|c: char| c == '/' || c == '.' || c.is_whitespace()).trim_start().to_lowercase()
}

impl RaisedFor {
    fn names_a_page(&self, value: &Value) -> bool {
        match value {
            Value::String(s) => {
                let name = plain(s);
                self.types.iter().any(|t| name.ends_with(t))
            }
            Value::Array(items) => items.iter().any(|v| self.names_a_page(v)),
            Value::Object(map) => map.values().any(|v| self.names_a_page(v)),
            _ => false,
        }
    }

    /// Whether this call names a file of a raising type in ANY argument: the path, the name, the folder, however it is
    /// spelled, so that no way of naming the file goes past it.
    pub fn applies(&self, args: &Value) -> bool {
        self.names_a_page(args)
    }

    /// The grade of this call: `declared`, or `to` where that is higher and the call names a raising type.
    pub fn grade_for(&self, args: &Value, declared: &'static str) -> &'static str {
        let rank = |g: &str| ["safe", "standard", "sensitive", "dangerous"].iter().position(|x| *x == g);
        match (self.applies(args), rank(self.to), rank(declared)) {
            (true, Some(to), Some(was)) if to > was => self.to,
            _ => declared,
        }
    }

    /// How `describe` publishes it, so a reader that has no code of ours can apply it.
    pub fn schema(&self) -> Value {
        serde_json::json!({ "types": self.types, "to": self.to })
    }
}

/// The one table of calls the three readers (this, the registry, the MCP bridge) are tested against.
#[cfg(test)]
pub const CALLS: &str = include_str!("raised_calls.json");

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn table() -> (Vec<&'static str>, Vec<Value>) {
        let t: Value = serde_json::from_str(CALLS).unwrap();
        let types = t["types"].as_array().unwrap().iter().map(|v| &*Box::leak(v.as_str().unwrap().to_string().into_boxed_str())).collect();
        (types, t["calls"].as_array().unwrap().clone())
    }

    #[test]
    fn every_call_of_the_table_is_read_as_the_table_says() {
        let (types, calls) = table();
        let types: &'static [&'static str] = Box::leak(types.into_boxed_slice());
        let pages = RaisedFor { types, to: "sensitive" };
        for call in calls {
            let want = call["raised"].as_bool().unwrap();
            assert_eq!(pages.applies(&call["args"]), want, "{}", call["say"]);
            assert_eq!(pages.grade_for(&call["args"], "standard"), if want { "sensitive" } else { "standard" }, "{}", call["say"]);
        }
    }

    #[test]
    fn it_only_raises() {
        let pages = RaisedFor { types: &[".html"], to: "sensitive" };
        assert_eq!(pages.grade_for(&json!({ "path": "a.html" }), "dangerous"), "dangerous");
        let odd = RaisedFor { to: "nonsense", ..pages };
        assert_eq!(odd.grade_for(&json!({ "path": "a.html" }), "standard"), "standard");
    }
}
