use super::*;
use std::os::unix::fs::symlink;
use std::time::UNIX_EPOCH;

fn put(path: &Path, data: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

fn read(home: &Path, path: &str) -> Value {
    look(path, home, Instant::now() + WAIT).unwrap()
}

#[test]
fn the_editor_and_files_guards_apply_to_files_folders_and_aliases() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let outside = tempfile::tempdir().unwrap();
    put(&outside.path().join("other"), "not here");
    symlink(outside.path(), home.join("out")).unwrap();
    for name in [
        ".ssh/id_ed25519",
        ".local/share/yantrik/snippets/snippets.json",
        ".local/share/yantrik/email/draft.json",
        ".local/state/yantrik/email/drafts/composing.json",
        ".local/state/yantrik/notes/drafts/note-today.json",
        ".local/share/yantrik-mind/yantrik-memory.token",
        "Pictures/Screenshots/shot.png",
    ] {
        put(&home.join(name), "not here");
        assert!(
            look(&format!("~/{name}"), home, Instant::now() + WAIT).is_err(),
            "{name}"
        );
    }
    symlink(home.join(".ssh"), home.join("keys")).unwrap();
    symlink(home.join(".ssh/id_ed25519"), home.join("letter")).unwrap();
    for path in [
        "~/keys",
        "~/letter",
        "~/out",
        "~/out/other",
        "~/Pictures/Screenshots",
        "~/../no",
        "relative",
        "missing",
        "~/missing",
        "/etc/hostname",
        "/etc",
    ] {
        assert!(look(path, home, Instant::now() + WAIT).is_err(), "{path}");
    }
    let listing = read(home, "~").to_string();
    for word in ["not here", "letter", "keys", "shot.png"] {
        assert!(!listing.contains(word), "{listing}");
    }
}

#[test]
fn protected_names_count_and_never_appear_in_a_preview() {
    let tmp = tempfile::tempdir().unwrap();
    let h = tmp.path();
    for name in [
        "tokens.json",
        "server.pem",
        "id_ed25519",
        "client_secret_1.json",
        "tokens.json.bak",
        ".dot",
    ] {
        put(&h.join(name), "secret");
    }
    put(&h.join("notes.md"), "text\nline two\nnot shown");
    let answer = read(h, "~");
    assert_eq!(answer["counts"]["hidden"], 5, "{answer}");
    assert_eq!(answer["entries"].as_array().unwrap().len(), 1);
    assert_eq!(answer["entries"][0]["text"], "text\nline two\n");
    for s in ["secret", "tokens", "pem", "not shown", ".dot"] {
        assert!(!answer.to_string().contains(s));
    }
}

#[test]
fn newest_first_both_text_budgets_and_more() {
    let tmp = tempfile::tempdir().unwrap();
    for i in 1..=43 {
        let path = tmp.path().join(format!("file{i}"));
        put(&path, "🐈".repeat(180));
        File::open(&path)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(i))
            .unwrap();
    }
    let answer = read(tmp.path(), "~");
    let rows = answer["entries"].as_array().unwrap();
    assert_eq!(rows.len(), SHOW);
    assert_eq!(answer["counts"]["more"], 3);
    assert_eq!(answer["counts"]["partial"], false);
    assert_eq!(rows[0]["name"], "file43");
    assert_eq!(rows[0]["size"], 720);
    let local: chrono::DateTime<chrono::Local> = (UNIX_EPOCH + Duration::from_secs(43)).into();
    assert_eq!(rows[0]["date"], local.format("%Y-%m-%d %H:%M").to_string());
    assert!(rows[0].get("modified").is_none());
    assert_eq!(rows[39]["name"], "file4");
    let counts: Vec<_> = rows
        .iter()
        .map(|r| r["text"].as_str().unwrap_or("").chars().count())
        .collect();
    assert!(counts.iter().all(|&n| n <= PREVIEW));
    assert_eq!(counts.iter().sum::<usize>(), TOGETHER);
}

#[test]
fn single_file_stops_at_forty_lines_or_a_long_line() {
    let tmp = tempfile::tempdir().unwrap();
    let h = tmp.path();
    put(&h.join("file"), "abc\n".repeat(41));
    put(&h.join("file "), "not the same path");
    symlink(h.join("file "), h.join("ambiguous")).unwrap();
    assert!(look("~/ambiguous", h, Instant::now() + WAIT).is_err());
    symlink(h.join("file"), h.join("alias")).unwrap();
    let one = read(h, "~/alias");
    assert_eq!(one["text"], "abc\n".repeat(40));
    assert_eq!(one["truncated"], true);
    assert!(one["rest"].as_str().unwrap().contains("editor.read"));
    put(&h.join("file"), "ä".repeat(SINGLE + 1));
    assert_eq!(read(h, "~/file")["text"], "ä".repeat(SINGLE));
}

#[test]
fn neither_weird_bytes_nor_a_plausible_prefix_leak_as_text() {
    let tmp = tempfile::tempdir().unwrap();
    let h = tmp.path();
    put(&h.join("odd"), b"ordinary\nline\ncontrol\x01");
    put(&h.join("binary"), b"ordinary\nline\n\xff");
    put(&h.join("many"), "ordinary\n".repeat(MAX_LINES + 1));
    put(&h.join("large"), "a".repeat(MAX_BYTES as usize + 1));
    put(&h.join("photo.ppm"), "P3\n2 1\n255\n24 82 145 255 180 40\n");
    for name in ["odd", "binary", "many", "large", "photo.ppm"] {
        let item = read(h, &format!("~/{name}"));
        assert!(item.get("text").is_none(), "{name}");
    }
    let photo = read(h, "~/photo.ppm");
    assert_eq!(photo["kind"], "image");
    assert_eq!(photo["width"], 2);
    assert_eq!(photo["height"], 1);
    assert!(!read(h, "~").to_string().contains("ordinary"));
}

#[test]
fn a_chain_to_a_protected_name_is_counted_but_not_named() {
    let tmp = tempfile::tempdir().unwrap();
    let h = tmp.path();
    put(&h.join("tokens.json"), "private");
    symlink("tokens.json", h.join("tok")).unwrap();
    symlink("tok", h.join("a")).unwrap();
    let answer = read(h, "~");
    assert_eq!(answer["counts"]["hidden"], 3);
    assert_eq!(answer["entries"], json!([]));
}

#[test]
fn only_a_sample_can_end_inside_a_letter() {
    let tmp = tempfile::tempdir().unwrap();
    let h = tmp.path();
    put(&h.join("one"), "न".repeat(400_000));
    let item = read(h, "~/one");
    assert_eq!(item["kind"], "text");
    assert!(item.get("text").is_none());
    put(&h.join("one"), b"partial\xe0\xa4");
    assert_eq!(read(h, "~/one")["kind"], "binary");
}

#[test]
fn large_folders_return_a_partial_answer_before_the_caller_times_out() {
    let tmp = tempfile::tempdir().unwrap();
    for i in 0..3000 {
        put(&tmp.path().join(format!("note{i}")), "a short note");
    }
    let answer = bounded("~", tmp.path().to_owned()).unwrap();
    assert_eq!(answer["counts"]["partial"], true);
    assert_eq!(answer["entries"].as_array().unwrap().len(), SHOW);
    assert!(answer["counts"]["more"].as_u64().unwrap() <= (SCAN - SHOW) as u64);
}

#[test]
fn links_and_mounts_are_named_without_visiting_their_contents() {
    let mounts = mount_names(
        Path::new("/home/test"),
        "1 2 3 / /home/test/Cloud\\040Drive rw\n1 2 3 / /other rw",
    );
    assert_eq!(mounts, HashSet::from(["Cloud Drive".into()]));
    let tmp = tempfile::tempdir().unwrap();
    symlink(tmp.path().join("missing"), tmp.path().join("link")).unwrap();
    let answer = read(tmp.path(), "~");
    assert_eq!(answer["entries"][0]["kind"], "link");
    assert!(answer["entries"][0].get("text").is_none());
    put(&tmp.path().join("missing"), "words");
    let answer = read(tmp.path(), "~");
    assert!(answer["entries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["kind"] == "link" && e.get("text").is_none()));
}

#[test]
fn words_which_start_like_picture_headers_are_still_words() {
    let tmp = tempfile::tempdir().unwrap();
    for words in [
        "BMW service is due on Friday",
        "P2 200 300 chairs",
        "GIF89a is a format",
        "DDS stands for",
    ] {
        put(&tmp.path().join("note"), words);
        assert_eq!(read(tmp.path(), "~/note")["text"], words);
    }
    put(&tmp.path().join("photo"), b"GIF89a\x08\x00\x05\x00\x00\x00\x00");
    let image = read(tmp.path(), "~/photo");
    assert_eq!(image["width"], 8);
    assert_eq!(image["height"], 5);
}

#[test]
fn unreadable_entries_still_have_names_and_no_words() {
    let tmp = tempfile::tempdir().unwrap();
    let h = tmp.path();
    put(&h.join("one"), "unreadable");
    fs::hard_link(h.join("one"), h.join("two")).unwrap();
    let _socket = std::os::unix::net::UnixListener::bind(h.join("three")).unwrap();
    let listing = bounded("~", h.to_owned()).unwrap();
    assert_eq!(listing["entries"].as_array().unwrap().len(), 3);
    assert!(!listing.to_string().contains("unreadable"));
    for name in ["one", "two", "three"] {
        assert!(look(&format!("~/{name}"), h, Instant::now() + WAIT).is_err());
    }
    assert_eq!(look("~", h, Instant::now()).unwrap()["counts"]["partial"], true);
}

#[test]
fn the_action_is_standard_marks_the_conversation_and_defers_the_read() {
    let surface = include_str!("control_files.rs");
    let at = surface.find("\"files_look\"").unwrap();
    let action = &surface[at..surface[at..].find("crate::control_files_look::run").unwrap() + at];
    assert!(action.contains(".risk(\"standard\")"));
    assert!(action.contains("Param::text(\"path\")"));
    let src = include_str!("control_files_look.rs")
        .split("#[cfg(test)]")
        .next()
        .unwrap();
    assert!(src.find("mark_read(").unwrap() < src.find("::deferred(").unwrap());
    assert!(!src.contains("open_window") && !src.contains("get_file_browser_path"));
}
