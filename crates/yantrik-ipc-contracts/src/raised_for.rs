//! An action whose grade rises with what it is given: by the type of the file a parameter names (#2153).
//!
//! The grade of an action is one word for every call of it. `files_open` of a picture and of a web page are
//! not the same act: the page runs in the person's browser and can send what is written in it. The action
//! says which types raise it, and to what; the registry, the shell's card and the MCP bridge all read this
//! one declaration, so there is no second list of types.

use serde_json::Value;

/// Which calls of an action are graded higher, and to what.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RaisedFor {
    /// The parameters that name a file: the call is judged by the first one that is given.
    pub params: &'static [&'static str],
    /// The file types (`.html`, lower case) that raise it.
    pub types: &'static [&'static str],
    /// The grade of such a call.
    pub to: &'static str,
}

impl RaisedFor {
    /// The file this call names, by the first of `params` that holds text.
    fn named<'a>(&self, args: &'a Value) -> Option<&'a str> {
        self.params.iter().find_map(|p| args.get(*p).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()))
    }

    /// Whether this call names a file of a raising type.
    pub fn applies(&self, args: &Value) -> bool {
        let Some(name) = self.named(args) else { return false };
        let name = name.to_lowercase();
        self.types.iter().any(|t| name.ends_with(t))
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
        serde_json::json!({ "params": self.params, "types": self.types, "to": self.to })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const PAGES: RaisedFor = RaisedFor { params: &["path", "name"], types: &[".html", ".svg"], to: "sensitive" };

    #[test]
    fn a_page_raises_the_call_and_a_picture_does_not() {
        assert_eq!(PAGES.grade_for(&json!({ "path": "~/site/index.html" }), "standard"), "sensitive");
        assert_eq!(PAGES.grade_for(&json!({ "name": "~/site/LOGO.SVG" }), "standard"), "sensitive");
        assert_eq!(PAGES.grade_for(&json!({ "path": "~/site/a.png" }), "standard"), "standard");
        assert_eq!(PAGES.grade_for(&json!({}), "standard"), "standard");
    }

    #[test]
    fn the_first_parameter_given_is_the_file() {
        assert_eq!(PAGES.grade_for(&json!({ "path": "~/a.png", "name": "x.html" }), "standard"), "standard");
        assert_eq!(PAGES.grade_for(&json!({ "path": " ", "name": "x.html" }), "standard"), "sensitive");
    }

    #[test]
    fn it_only_raises() {
        assert_eq!(PAGES.grade_for(&json!({ "path": "a.html" }), "dangerous"), "dangerous");
        let odd = RaisedFor { to: "nonsense", ..PAGES };
        assert_eq!(odd.grade_for(&json!({ "path": "a.html" }), "standard"), "standard");
    }
}
