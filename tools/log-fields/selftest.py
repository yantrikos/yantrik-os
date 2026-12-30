#!/usr/bin/env python3
"""The log-fields check refuses a line of each shape that can carry the person's words and lets the others through (#2174)."""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import log_fields  # noqa: E402

ALLOWED = {"kind", "id", "count", "len", "ms", "bytes", "status", "step"}

REFUSED = {
    "live after a test module": '#[cfg(test)] mod tests {} fn live(){ tracing::info!(%subject,"x"); }',
    "a test attribute in a string": 'let text = "#[cfg(test)] mod tests {"; tracing::info!(%subject,"x");',
    "a raw format capture": 'tracing::info!(r#"Subject {subject}"#);',
    "a raw format argument": 'tracing::info!(r##"Subject {}"##, subject);',
    "private words under an id": 'info!(id = %mail.subject, "received");',
    "private words under a named hole": 'info!("received {id}", id = subject);',
    "a field named for a title": 'tracing::info!(title = %mail.subject, "opened");',
    "a field with a value of the error": 'warn!(error = %e, "failed");',
    "a short field": 'warn!(subject, "failed");',
    "a short field with ?": 'debug!(?query, "asked");',
    "a short field with %": 'info!(%text, "said");',
    "a short field of a path": 'info!(self.title, "shown");',
    "a field over several lines": 'tracing::warn!(\n    id = 3,\n    name = %person.name,\n    "saved"\n);',
    "{} in the message": 'info!("opened {}", title);',
    "{:?} in the message": 'info!("opened {:?}", title);',
    "{x} in the message": 'info!("opened {title}");',
    "{x:?} in the message": 'info!("opened {title:?}");',
    "a named argument of the message": 'info!("opened {t}", t = title);',
    "a second {} with a first that is fine": 'info!("{} of {}", n.len(), title);',
    "an argument the message never names": 'info!("opened", title);',
    "a slice of a text, the first 60 letters": 'info!(id = 1, preview = &text[..60], "said");',
    "a call that makes a text": 'info!(count = 1, note = format!("{}", text), "said");',
    "the event macro": 'tracing::event!(Level::INFO, subject = %s, "x");',
    "a call in the message": 'warn!("failed: {}", describe(e));',
    "a line below a test module declared in another file": '#[cfg(test)]\nmod tests;\nfn a() { info!(title = %t, "x"); }',
    "the log crate": 'log::warn!("failed: {}", e);',
}

LET_THROUGH = {
    "a test followed by safe code": '#[cfg(test)] mod tests { fn probe(){ let s = "}"; info!(%subject); } } info!(%id);',
    "raw escaped braces": 'info!(r#"{{subject}} {count}"#);',
    "a fixed sentence": 'info!("the pump stopped");',
    "a kind": 'warn!(kind = "other", "failed");',
    "a kind from a function": 'warn!(kind = service_kind(&e), "failed");',
    "an id": 'info!(id = %mail.id, "opened");',
    "a short field that is on the list": 'info!(count, len, "shown");',
    "a short field with ? that is on the list": 'info!(?status, "shown");',
    "a field with a suffix": 'info!(task_id = %t.id, retry_count = n, "queued");',
    "a number": 'info!(width = 5, ratio = 0.5, "sized");',
    "a typed number": 'info!(limit = 5u64, "sized");',
    "a bool": 'info!(shown = true, "sized");',
    "a fixed string": 'info!(place = "the bar", "shown");',
    "a length": 'info!(size = text.len(), "said");',
    "a length cast": 'info!(size = text.len() as u64, "said");',
    "a flag by its form": 'info!(empty = text.is_empty(), "said");',
    "a time": 'info!(took = began.elapsed().as_millis(), "done");',
    "{} with a length": 'info!("said {} letters", text.len());',
    "{} with an id": 'info!("opened {}", id);',
    "{x} on the list": 'info!("opened {id}");',
    "{x:?} on the list": 'info!("kind {kind:?}");',
    "braces that are escaped": 'info!("a {{braced}} word");',
    "a target": 'info!(target: "mail", kind = "x", "failed");',
    "a sum of numbers": 'info!("total {}", a.len() + b.len());',
    "the event macro with a kind": 'tracing::event!(Level::INFO, kind = "x", "failed");',
    "a macro in a comment": '// info!(title = %t, "x")\nlet a = 1;',
    "a macro in a string": 'let s = "info!(title = %t)";',
    "a macro in a block comment": '/* warn!(error = %e) */',
    "a line of the tests": '#[cfg(test)]\nmod tests {\n    fn a() { info!(title = %t, "x"); }\n}',
}


def main():
    bad = []
    for what, src in REFUSED.items():
        if not log_fields.check_source(src, ALLOWED):
            bad.append(f"should be refused, was let through: {what}")
    for what, src in LET_THROUGH.items():
        got = log_fields.check_source(src, ALLOWED)
        if got:
            bad.append(f"should be let through, was refused ({got[0][2]}): {what}")
    found = log_fields.check_source("fn a() {\n\n    info!(\n        title = %t,\n        \"x\"\n    );\n}", ALLOWED)
    if [f[0] for f in found] != [3]:
        bad.append(f"the line of a macro over several lines is its first: {found}")
    for b in bad:
        print("FAIL", b)
    print(f"log fields selftest: {len(REFUSED)} refused, {len(LET_THROUGH)} let through, {len(bad)} wrong")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
