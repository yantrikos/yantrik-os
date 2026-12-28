//! Tool names a provider takes, and the mind's own names back.
//!
//! Anthropic and OpenAI refuse a whole request for one tool whose name is not letters, digits, `_` and `-` ("tools.23.custom.name:
//! String should match pattern"): a mind that names a server's tools `yantrik-os.os_act` could not say a word to Claude (28 Dec 2026).
//! Such a name is sent in a form every provider takes, in the tools, the history and the tool choice alike, and the reply says the
//! mind's own name again. A request whose names are all fine is not touched, and neither is its reply.

use std::collections::HashSet;
use std::io::{self, Write};

use serde_json::Value;

/// The least any of them allows (OpenAI's 64; Anthropic takes 128).
const LONGEST: usize = 64;

/// What was changed: `(sent, the mind's own)`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Names(Vec<(String, String)>);

fn fits(name: &str) -> bool {
    !name.is_empty() && name.len() <= LONGEST && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Every place a tool's name stands in a chat request.
fn each_name(body: &mut Value, f: &mut dyn FnMut(&mut String)) {
    let mut at = |v: Option<&mut Value>| {
        if let Some(Value::String(name)) = v {
            f(name);
        }
    };
    for tool in body.get_mut("tools").and_then(Value::as_array_mut).into_iter().flatten() {
        at(tool.pointer_mut("/function/name"));
    }
    at(body.pointer_mut("/tool_choice/function/name"));
    for m in body.get_mut("messages").and_then(Value::as_array_mut).into_iter().flatten() {
        if m["role"] == "tool" {
            at(m.get_mut("name"));
        }
        for call in m.get_mut("tool_calls").and_then(Value::as_array_mut).into_iter().flatten() {
            at(call.pointer_mut("/function/name"));
        }
    }
}

impl Names {
    /// Give every name in `body` that a provider would refuse one it takes. The same request always gets the same names.
    pub(crate) fn fit(body: &mut Value) -> Names {
        let (mut taken, mut wrong): (HashSet<String>, Vec<String>) = Default::default();
        each_name(body, &mut |name| {
            if fits(name) {
                taken.insert(name.clone());
            } else if !wrong.contains(name) {
                wrong.push(name.clone());
            }
        });
        let mut names = Names::default();
        for own in wrong {
            let plain: String = own.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).take(LONGEST).collect();
            let plain = if plain.is_empty() { "tool".to_string() } else { plain };
            let (mut sent, mut n) = (plain.clone(), 1);
            while !taken.insert(sent.clone()) {
                n += 1;
                let end = format!("_{n}");
                sent = plain.chars().take(LONGEST - end.len()).collect::<String>() + &end;
            }
            names.0.push((sent, own));
        }
        if !names.0.is_empty() {
            each_name(body, &mut |name| {
                if let Some((sent, _)) = names.0.iter().find(|(_, own)| own == name) {
                    name.clone_from(sent);
                }
            });
            tracing::debug!(changed = names.0.len(), "tool names sent in a form every provider takes");
        }
        names
    }

    /// `line` of a reply with the mind's own names. A quote inside a text or an argument is escaped in JSON (`\"name\"`), so only a real
    /// `"name":"…"` is met here.
    fn own(&self, line: Vec<u8>) -> Vec<u8> {
        let mut text = match String::from_utf8(line) {
            Ok(text) => text,
            Err(broken) => return broken.into_bytes(),
        };
        if text.contains("\"name\"") {
            for (sent, own) in &self.0 {
                let own = Value::String(own.clone()).to_string();
                for gap in ["", " "] {
                    text = text.replace(&format!("\"name\":{gap}\"{sent}\""), &format!("\"name\":{gap}{own}"));
                }
            }
        }
        text.into_bytes()
    }
}

/// The way back to the mind: whole lines, with its own names in them. What has no line end yet is written when this is dropped.
pub(crate) struct Own<'a, W: Write> {
    out: &'a mut W,
    names: Names,
    held: Vec<u8>,
}

impl<'a, W: Write> Own<'a, W> {
    pub(crate) fn new(out: &'a mut W, names: Names) -> Own<'a, W> {
        Own { out, names, held: Vec::new() }
    }
}

impl<W: Write> Write for Own<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.names.0.is_empty() {
            return self.out.write(bytes);
        }
        self.held.extend_from_slice(bytes);
        if let Some(end) = self.held.iter().rposition(|b| *b == b'\n') {
            let rest = self.held.split_off(end + 1);
            let lines = std::mem::replace(&mut self.held, rest);
            self.out.write_all(&self.names.own(lines))?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

impl<W: Write> Drop for Own<'_, W> {
    fn drop(&mut self) {
        if !self.held.is_empty() {
            let last = self.names.own(std::mem::take(&mut self.held));
            let _ = self.out.write_all(&last).and_then(|_| self.out.flush());
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn tool(name: &str) -> Value {
        json!({"type": "function", "function": {"name": name, "parameters": {}}})
    }

    #[test]
    fn only_a_name_a_provider_refuses_is_changed_and_everywhere_alike() {
        let mut body = json!({
            "tools": [tool("remember"), tool("yantrik-os.os_act"), tool("yantrik-os_os_act"), tool(&"x".repeat(90)), tool("suche/für")],
            "tool_choice": {"type": "function", "function": {"name": "yantrik-os.os_act"}},
            "messages": [
                {"role": "user", "content": "call yantrik-os.os_act", "name": "a.b"},
                {"role": "assistant", "tool_calls": [{"id": "1", "function": {"name": "yantrik-os.os_act", "arguments": "{\"name\":\"yantrik-os.os_act\"}"}}]},
                {"role": "tool", "tool_call_id": "1", "name": "yantrik-os.os_act", "content": "done"}
            ]});
        let names = Names::fit(&mut body);
        let sent: Vec<&str> = body["tools"].as_array().unwrap().iter().map(|t| t["function"]["name"].as_str().unwrap()).collect();
        assert!(sent.iter().all(|n| fits(n)), "{sent:?}");
        assert_eq!((sent[0], sent[1], sent[2]), ("remember", "yantrik-os_os_act_2", "yantrik-os_os_act"), "two tools never become one");
        assert_eq!(sent.iter().collect::<HashSet<_>>().len(), 5);
        for at in ["/tool_choice/function/name", "/messages/1/tool_calls/0/function/name", "/messages/2/name"] {
            assert_eq!(body.pointer(at).unwrap(), "yantrik-os_os_act_2", "{at}");
        }
        assert_eq!(body["messages"][0], json!({"role": "user", "content": "call yantrik-os.os_act", "name": "a.b"}), "words are not names");
        assert_eq!(body["messages"][1]["tool_calls"][0]["function"]["arguments"], "{\"name\":\"yantrik-os.os_act\"}");
        assert_eq!(names.0.len(), 3);
    }

    #[test]
    fn a_request_whose_names_are_fine_is_left_alone_and_its_reply_too() {
        let mut body = json!({"tools": [tool("os_act"), tool("web-search")], "messages": [{"role": "user", "content": "hi"}]});
        let before = body.clone();
        let names = Names::fit(&mut body);
        assert_eq!((body, names.clone()), (before, Names::default()));
        let mut out = Vec::new();
        Own::new(&mut out, names).write_all(b"no line end \xff").unwrap();
        assert_eq!(out, b"no line end \xff");
    }

    #[test]
    fn bytes_that_are_no_text_go_on_as_they_came() {
        let names = Names::fit(&mut json!({"tools": [tool("a.b")]}));
        let mut out = Vec::new();
        Own::new(&mut out, names).write_all(b"one \xff").unwrap();
        assert_eq!(out, b"one \xff");
    }

    #[test]
    fn the_reply_has_the_minds_own_name_however_it_arrives() {
        let mut body = json!({"tools": [tool("yantrik-os.os_act")]});
        let names = Names::fit(&mut body);
        let reply = "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"function\":{\"name\":\"yantrik-os_os_act\",\"arguments\":\"\"}}]}}]}\n\n\
                     data: {\"choices\":[{\"delta\":{\"content\":\"\\\"name\\\":\\\"yantrik-os_os_act\\\" ü\"}}]}\n\ndata: [DONE]\n\n{\"name\": \"yantrik-os_os_act\"}";
        let want = reply.replacen("\"name\":\"yantrik-os_os_act\"", "\"name\":\"yantrik-os.os_act\"", 1).replace("{\"name\": \"yantrik-os_os_act\"}", "{\"name\": \"yantrik-os.os_act\"}");
        for size in [1, 7, 4096] {
            let mut out = Vec::new();
            {
                let mut own = Own::new(&mut out, names.clone());
                reply.as_bytes().chunks(size).for_each(|c| own.write_all(c).unwrap());
            }
            assert_eq!(String::from_utf8(out).unwrap(), want, "in pieces of {size}");
        }
    }
}
