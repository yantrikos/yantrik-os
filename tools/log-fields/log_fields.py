#!/usr/bin/env python3
"""Which words a log line may carry (#2174): reads the source, never builds it.

What the person wrote or keeps, what a mind said to them and what a server or another program answered in
words stands in no log line, at any level. So each `tracing` macro may use only
  * a field or format name from tools/log-fields/allowed.txt (`kind`, `id`, `count`, `len`, ...), or
  * a value that is a number, a bool or a fixed string by its form (a literal, `x.len()`, `a.is_empty()`).
Anything else fails with file and line. An exception is one line in tools/log-fields/exceptions.txt:
`path | words of the macro | reason`.

    tools/log-fields/log_fields.py            check the repo (exit 1 on a finding)
    tools/log-fields/log_fields.py --count    only the number of findings, and of exceptions used
    tools/log-fields/log_fields.py --exceptions=/abs/file   read the exceptions from another file (a draft)
"""
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SCAN = ["crates", "apps", "services", "frameworks", "adapters", "harnesses", "sdk", "tools", "bench", "examples", "templates"]
SKIP_DIRS = {"target", "tests", "node_modules", ".git", "third_party", "vendor"}
MACRO = re.compile(r"(?<![\w$])(?:(?:tracing|log)::)?(trace|debug|info|warn|error|event)!\s*[(\[{]")
NUMERIC_TAIL = re.compile(r"\.(len|count|as_millis|as_secs|as_micros|as_nanos|as_secs_f64|as_secs_f32|elapsed|is_\w+|capacity)\(\)$")
IDENT = r"[A-Za-z_]\w*"
PATH = re.compile(rf"^&?\*?{IDENT}(?:(?:\.|::){IDENT})*$")
NUMBER = re.compile(r"^-?\d[\d_]*(?:\.\d+)?(?:[eE][-+]?\d+)?(?:[iuf]\d+|usize|isize)?$|^(?:true|false)$")
STRING = re.compile(r'^b?"(?:[^"\\]|\\.)*"$', re.S)
FMT_HOLE = re.compile(r"\{\{|\}\}|\{([^{}:]*)(?::[^{}]*)?\}")


def load_list(name, cols):
    out = []
    p = name if os.path.isabs(name) else os.path.join(ROOT, "tools", "log-fields", name)
    for ln in open(p, encoding="utf-8") if os.path.exists(p) else []:
        ln = ln.strip()
        if ln and not ln.startswith("#"):
            out.append([c.strip() for c in ln.split("|", cols - 1)])
    return out


def blank_comments(src):
    """The source with comments blanked (newlines kept), and a flag per character: inside a string?"""
    n, out, ins = len(src), list(src), [False] * len(src)
    i = 0
    while i < n:
        c = src[i]
        if src.startswith("//", i):
            j = src.find("\n", i)
            j = n if j < 0 else j
            for k in range(i, j):
                out[k] = " "
            i = j
        elif src.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if src.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif src.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            for k in range(i, j):
                if out[k] != "\n":
                    out[k] = " "
            i = j
        elif c == "r" and re.match(r'r#*"', src[i:i + 40]) and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_")):
            m = re.match(r'r(#*)"', src[i:])
            end = src.find('"' + m.group(1), i + len(m.group(0)))
            end = n if end < 0 else end + 1 + len(m.group(1))
            for k in range(i, end):
                ins[k] = True
            i = end
        elif c == '"':
            j = i + 1
            while j < n and src[j] != '"':
                j += 2 if src[j] == "\\" else 1
            for k in range(i, min(j + 1, n)):
                ins[k] = True
            i = j + 1
        elif c == "'":
            m = re.match(r"'(?:\\.[^']*|[^'\\])'", src[i:i + 12], re.S)
            if m:
                end = i + len(m.group(0))
                ins[i:end] = [True] * (end - i)
                i = end
            else:
                i += 1
        else:
            i += 1
    return "".join(out), ins


def split_args(text):
    """Top-level comma split of the inside of a macro call; strings and brackets respected."""
    args, depth, cur, i, n = [], 0, [], 0, len(text)
    while i < n:
        c = text[i]
        if c == '"' or (c == "r" and re.match(r'r#*"', text[i:i + 40]) and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_"))):
            if c == "r":
                m = re.match(r'r(#*)"', text[i:])
                end = text.find('"' + m.group(1), i + len(m.group(0)))
                end = n if end < 0 else end + 1 + len(m.group(1))
            else:
                end = i + 1
                while end < n and text[end] != '"':
                    end += 2 if text[end] == "\\" else 1
                end += 1
            cur.append(text[i:end])
            i = end
            continue
        if c == "'":
            m = re.match(r"'(?:\\.[^']*|[^'\\])'", text[i:i + 12], re.S)
            if m:
                cur.append(m.group(0))
                i += len(m.group(0))
                continue
        if c in "([{":
            depth += 1
        elif c in ")]}":
            depth -= 1
        elif c == "," and depth == 0:
            args.append("".join(cur).strip())
            cur = []
            i += 1
            continue
        cur.append(c)
        i += 1
    last = "".join(cur).strip()
    if last:
        args.append(last)
    return args


def macro_body(code, ins, start):
    """The text between the macro's brackets, from the position of its opening bracket."""
    close = {"(": ")", "[": "]", "{": "}"}[code[start]]
    depth, i, n = 0, start, len(code)
    while i < n:
        if not ins[i]:
            c = code[i]
            if c in "([{":
                depth += 1
            elif c in ")]}":
                depth -= 1
                if depth == 0:
                    return code[start + 1:i] if c == close else None
        i += 1
    return None


def by_form_safe(expr):
    """A number, a bool or a fixed string by its form."""
    e = expr.strip()
    while e.startswith("(") and e.endswith(")") and split_args(e[1:-1]) == [e[1:-1].strip()]:
        e = e[1:-1].strip()
    e = re.sub(r"\s+as\s+[A-Za-z_]\w*\s*$", "", e)
    if NUMBER.match(e) or STRING.match(e):
        return True
    if NUMERIC_TAIL.search(re.sub(r"\s+as\s+[A-Za-z_]\w*\s*$", "", e)):
        return True
    parts = re.split(r"\s*(?:[-+*/%]|\bas\s+\w+)\s*", e)
    return len(parts) > 1 and all(p and by_form_safe(p) for p in parts if p.strip())


SAFE_SUFFIX = ("_id", "_count", "_len", "_ms", "_bytes", "_secs", "_kind")


def name_ok(name, allowed):
    last = name.split(".")[-1].split("::")[-1]
    return last in allowed or last.endswith(SAFE_SUFFIX)


def private_path(value):
    """An innocent field name cannot turn a direct subject, path or text into an id."""
    value = value.lstrip("%?&* ").strip()
    return PATH.fullmatch(value) and value.split(".")[-1] in {
        "subject", "title", "body", "text", "path", "address", "query", "prompt", "password", "secret", "token",
    }


def check_macro(args, allowed):
    """The reasons a macro's words are not safe (empty: safe)."""
    bad = []
    if args and args[0].startswith("Level::") or args and re.match(r"(tracing::)?Level::", args[0]):
        args = args[1:]
    msg_at = None
    for i, a in enumerate(args):
        if STRING.match(a) or re.match(r'^r#*"', a):
            msg_at = i
            break
    head = args if msg_at is None else args[:msg_at]
    tail = [] if msg_at is None else args[msg_at + 1:]
    for a in head:
        m = re.match(r"^(target|parent)\s*:", a)
        if m:
            continue
        m = re.match(r"^((?:\"[^\"]*\"|[\w.]+))\s*=(?!=)\s*(.*)$", a, re.S)
        if m:
            name, val = m.group(1).strip('"'), m.group(2).strip()
            if private_path(val):
                bad.append(f"field `{name}` is a private value")
            elif not name_ok(name, allowed) and not by_form_safe(val.lstrip("%?")):
                bad.append(f"field `{name}` is not on the list")
            continue
        m = re.match(r"^[%?]?\s*(.*)$", a, re.S)
        expr = m.group(1).strip()
        if PATH.match(expr):
            if not name_ok(expr.lstrip("&*"), allowed):
                bad.append(f"field `{expr}` is not on the list")
        else:
            bad.append(f"field value `{expr[:40]}` has no name on the list")
    if msg_at is None:
        return bad
    msg = args[msg_at]
    named, positional = {}, []
    for a in tail:
        m = re.match(rf"^({IDENT})\s*=(?!=)\s*(.*)$", a, re.S)
        if m:
            named[m.group(1)] = m.group(2).strip()
        else:
            positional.append(a)
    # All message literals, including Rust raw strings, use format holes.
    holes = [h.group(1).strip() for h in FMT_HOLE.finditer(msg) if h.group(0) not in ("{{", "}}")]
    nth = 0
    for h in holes:
        if h == "" or h.isdigit():
            idx = nth if h == "" else int(h)
            nth += h == ""
            val = positional[idx] if idx < len(positional) else None
            if val is None:
                bad.append("a `{}` with no value")
            elif not by_form_safe(val) and not (PATH.match(val.strip()) and name_ok(val.strip().lstrip("&*"), allowed)):
                bad.append(f"message value `{val[:40]}` is not safe by its form")
        elif h in named:
            if private_path(named[h]) or (not name_ok(h, allowed) and not by_form_safe(named[h])):
                bad.append(f"message name `{h}` is not on the list")
        elif not name_ok(h, allowed):
            bad.append(f"message name `{h}` is not on the list")
    used = {int(h) for h in holes if h.isdigit()} | set(range(nth))
    for i, v in enumerate(positional):
        if i not in used and not by_form_safe(v):
            bad.append(f"message value `{v[:40]}` is not safe by its form")
    return bad


def check_source(src, allowed):
    """[(line, text of the macro, [reasons])] for the macros of one source that carry unsafe words."""
    code, ins = blank_comments(src)
    # Skip only the test module. Production functions may follow its closing
    # brace, and a quoted attribute or bracket must not hide any code.
    for module in re.finditer(r"#\[cfg\(test\)\]\s*(?:pub\s+)?mod\s+\w+\s*\{", code):
        if ins[module.start()]:
            continue
        body = macro_body(code, ins, module.end() - 1)
        if body is not None:
            end = module.end() + len(body)
            ins[module.start():end] = [True] * (end - module.start())
    found = []
    for m in MACRO.finditer(code):
        if ins[m.start()]:
            continue
        body = macro_body(code, ins, m.end() - 1)
        if body is None:
            continue
        reasons = check_macro(split_args(body), allowed)
        if reasons:
            found.append((src.count("\n", 0, m.start()) + 1, " ".join(code[m.start():m.end() + len(body) + 1].split()), reasons))
    return found


def source_files():
    for top in SCAN:
        for dp, dns, fns in os.walk(os.path.join(ROOT, top)):
            dns[:] = [d for d in dns if d not in SKIP_DIRS]
            for f in fns:
                if f.endswith(".rs") and f != "tests.rs" and not f.endswith("_tests.rs") and not f.endswith("_test.rs"):
                    yield os.path.join(dp, f)


def main():
    allowed = {r[0] for r in load_list("allowed.txt", 1)}
    extra = [a.split("=", 1)[1] for a in sys.argv if a.startswith("--exceptions=")]
    excuses = load_list(extra[0] if extra else "exceptions.txt", 3)
    used, findings = set(), []
    for path in sorted(source_files()):
        rel = os.path.relpath(path, ROOT).replace(os.sep, "/")
        for line, text, reasons in check_source(open(path, encoding="utf-8", errors="replace").read(), allowed):
            hit = next((i for i, (p, needle, _) in enumerate(excuses) if p == rel and needle in text), None)
            if hit is not None:
                used.add(hit)
            else:
                findings.append((rel, line, reasons, text))
    stale = [e for i, e in enumerate(excuses) if i not in used]
    if extra:
        stale = []
    if "--count" in sys.argv:
        print(f"findings {len(findings)} exceptions-used {len(used)}")
        return 0
    for rel, line, reasons, text in findings:
        print(f"::error file={rel},line={line}::log line may carry the person's words: {'; '.join(sorted(set(reasons)))}  [{text[:110]}]")
    for p, needle, _ in stale:
        print(f"::error file={p}::exception in tools/log-fields/exceptions.txt matches no log line any more: {needle[:60]}")
    if findings or stale:
        print(f"{len(findings)} log line(s) with words that are not on tools/log-fields/allowed.txt, {len(stale)} stale exception(s)")
        return 1
    print(f"log fields: ok ({len(used)} exceptions stand, each with its reason)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
