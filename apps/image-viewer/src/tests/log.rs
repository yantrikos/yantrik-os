//! What the viewer logs of a file it could not show: that it could not, never the file's name or folder (#2174).

#[test]
fn a_file_that_is_not_a_picture_is_logged_without_its_name() {
    let dir = std::env::temp_dir().join(format!("yantrik-viewer-log-{}-ZZMARKERZZ", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("ZZMARKERZZ holiday.png");
    std::fs::write(&file, b"this is not a picture").unwrap();
    let (loaded, lines) = yantrik_log_catch::logged(|| crate::open::load(&file));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(loaded.picture.is_none());
    assert!(lines.iter().any(|l| l.contains("could not load image")), "the line was not caught: {lines:?}");
    assert!(!lines.join("\n").contains("ZZMARKERZZ"), "the log: {lines:?}");
}
