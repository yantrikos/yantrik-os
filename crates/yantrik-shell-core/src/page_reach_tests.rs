use super::*;

fn refused(text: &str) -> String {
    refusal(text).unwrap_or_else(|| panic!("should be refused: {text}"))
}

#[test]
fn a_page_that_names_a_file_of_the_persons_is_refused_and_says_which() {
    for (page, says) in [
        (r#"<img src="/home/a/photo.png">"#, "/home/a/photo.png"),
        (r#"<a href='~/notes/x.txt'>x</a>"#, "~/notes/x.txt"),
        (r#"<object data=/etc/passwd></object>"#, "/etc/passwd"),
        (r#"<iframe srcdoc="/x"></iframe>"#, "/x"),
        (r#"<form action = "/home/a/x">"#, "/home/a/x"),
        (r#"<video poster="~/v.png">"#, "~/v.png"),
        (r#"<div style="background:url(/home/a/p.png)">"#, "/home/a/p.png"),
        (r#"<div style="background:url( '/home/a/p.png' )">"#, "/home/a/p.png"),
        (r#"<style>@import "/home/a/x.css";</style>"#, "/home/a/x.css"),
        (r#"<style>@import url('~/x.css');</style>"#, "~/x.css"),
        (r#"<image xlink:href="/home/a/p.png"/>"#, "/home/a/p.png"),
        (r#"<IMG SRC="/home/a/photo.png">"#, "/home/a/photo.png"),
    ] {
        let said = refused(page);
        assert!(said.contains(says), "{page}: {said}");
        assert!(!said.contains('\n'), "{said}");
    }
}

#[test]
fn a_file_address_is_refused_wherever_it_stands() {
    for page in ["<a href=\"file:///home/a/x\">", "<p>see FILE:///etc/hosts</p>", "<script>var u = 'file:' + x</script>", "<style>a{b:url(File:/x)}</style>"] {
        assert!(refused(page).contains("file:"), "{page}");
    }
}

#[test]
fn pages_and_pictures_beside_it_and_the_internet_stay_allowed() {
    for page in [
        r#"<img src="logo.png"><a href="other.html">x</a><link href="css/site.css" rel=stylesheet>"#,
        r#"<img src="./a/b.png"><script src="../lib/x.js"></script>"#,
        r#"<a href="https://example.com/x?d=1">x</a><img src="http://example.com/p.png">"#,
        r##"<a href="#top">up</a><a href="mailto:a@b.c">m</a><img src="data:image/png;base64,AAAA">"##,
        r#"<div style="background:url(bg.png)"></div><style>@import "site.css"; @import url(more.css);</style>"#,
        "<p>The path /home is a word in a sentence, and so is ~ and src.</p>",
        r#"<div data-src="/x" class="src">text</div>"#,
    ] {
        assert_eq!(refusal(page), None, "{page}");
    }
}

#[test]
fn the_types_of_a_page_are_the_browsers_and_not_a_picture_or_a_pdf() {
    for name in ["a.html", "A.HTM", "a.xhtml", "a.svg", "a.xml"] {
        assert!(is_page(name), "{name}");
    }
    for name in ["a.png", "a.pdf", "a.txt", "a.md", "a.css", "a.js", "a.json", "a.html.txt", "html"] {
        assert!(!is_page(name), "{name}");
    }
}

#[test]
fn the_file_is_read_up_to_two_megabytes_and_a_larger_one_is_not_opened() {
    let dir = std::env::temp_dir().join(format!("page-reach-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let write = |name: &str, body: &str| {
        let p = dir.join(name);
        std::fs::write(&p, body).unwrap();
        p
    };
    assert!(check_file("a.html", &write("a.html", "<img src=a.png>")).is_ok());
    let err = check_file("b.html", &write("b.html", r#"<img src="/home/a/p.png">"#)).unwrap_err();
    assert!(err.contains("/home/a/p.png") && err.contains("nothing was opened"), "{err}");
    let big = format!("{}<img src=\"/etc/passwd\">", " ".repeat(MAX_PAGE_BYTES as usize));
    let err = check_file("c.html", &write("c.html", &big)).unwrap_err();
    assert!(err.contains("too large") && err.contains("nothing was opened"), "{err}");
    assert!(check_file("d.html", &dir.join("gone.html")).is_err());
    std::fs::remove_dir_all(&dir).ok();
}
