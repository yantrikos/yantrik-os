//! What an HTML mail body looks like as text a person can read.
//!
//! The reading pane shows a mail body in a proportional font with word wrap of its own. The
//! default HTML-to-text conversion assumed the opposite reader: a fixed-width terminal, 80
//! columns. So a table-laid-out newsletter arrived drawn in box characters, links came with
//! `[1]` footnotes pointing at a URL list nobody asked for, every logo became `[Subreddit
//! Icon]`, and sentences were hard-wrapped at column 80 so the pane showed them broken in
//! places the sender never chose.
//!
//! This crate is the one rule for what that conversion is instead, shared by the email service
//! (which converts HTML-only mail for the reading pane) and the companion (which converts it
//! for notifications and summaries), so the two cannot drift apart:
//!
//! - no table borders — layout tables, which is what almost all marketing mail is made of,
//!   become plain paragraphs in the order they appear;
//! - links as their own text, with nothing after them and no footnote list at the end;
//! - images as nothing at all — an `alt` like "Subreddit Icon" names a picture, not content;
//! - no hard wrapping — every line stays whole and the window wraps it;
//! - runs of blank lines and trailing whitespace collapsed, so a mail padded with empty table
//!   cells reads as paragraphs, not as gaps.
//!
//! It is only ever asked about the HTML part of a mail that has no plain-text part: a
//! multipart/alternative message prefers its own `text/plain`, which its sender wrote for
//! exactly this reader, and that preference belongs to the callers, not here.

use html2text::config::with_decorator;
use html2text::render::text_renderer::{TaggedLine, TextDecorator};

/// The width the renderer is told to wrap to, i.e. effectively "do not wrap".
///
/// The renderer refuses a width of zero, and the largest possible width overflows its own
/// arithmetic when it adds positions to it, so this is a finite width no mail line will ever
/// reach rather than a limit anyone will notice.
const NO_WRAP_WIDTH: usize = 100_000;

/// The deepest a page may nest and still be rendered. The renderer calls itself once per level: 8 KB of
/// `<dl><dd>` overflowed a thread's stack, and that ends the whole program. A newsletter's tables in tables
/// reach a few dozen.
const MAX_DEPTH: usize = 100;

/// The most HTML that is parsed at all, in bytes; the rest is left out. Parsing nested `<div>`s costs more than
/// the size: 200 KB took 4.5 s, so what comes after this is never looked at.
pub const MAX_HTML: usize = 256 * 1024;

/// A page as text, and whether that text is all of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    pub text: String,
    /// The page was longer than [`MAX_HTML`], or could not be rendered (so its words stand without their
    /// layout): something of it may be missing or out of order.
    pub cut: bool,
}

/// The first [`MAX_HTML`] bytes of `html`, cut on a letter's edge, and whether anything was left out.
fn limited(html: &str) -> (&str, bool) {
    let mut end = html.len().min(MAX_HTML);
    while !html.is_char_boundary(end) {
        end -= 1;
    }
    (&html[..end], end < html.len())
}

/// Turn an HTML mail body into text for the reading pane.
///
/// Never fails and never returns markup: if the page nests too deep to be rendered safely, or the render
/// is refused, the words of the source survive with their whitespace collapsed, because a mail that reads
/// roughly still beats a mail that does not arrive. Only the first [`MAX_HTML`] bytes are read.
pub fn readable_text(html: &str) -> String {
    readable_text_checked(html).text
}

/// [`readable_text`], and whether it is all of the page: a caller that must not take a part for the whole
/// (the mail judge) asks this.
pub fn readable_text_checked(html: &str) -> Read {
    let how = with_decorator(ReadingDecorator)
        // Layout tables traverse as one column of cells: no borders drawn, every cell its own
        // paragraph, in document order.
        .raw_mode(true)
        // Never answer TooNarrow; a line longer than the width is exactly what this crate is
        // for, since the window does the wrapping.
        .allow_width_overflow();
    let (html, left_out) = limited(html);
    let (text, plain) = rendered(how, html, NO_WRAP_WIDTH);
    Read { text: harmless(&tidy(&text)), cut: left_out || plain }
}

/// A web page as plain text, wrapped at `width`, with links as footnotes. Only the first [`MAX_HTML`] bytes
/// are read.
pub fn page_text(html: &str, width: usize) -> String {
    page_text_checked(html, width).text
}

/// [`page_text`], and whether it is all of the page: a page over [`MAX_HTML`] is read to there only, and a
/// page that cannot be laid out gives its words alone. Whoever tells somebody that a page ended asks this.
pub fn page_text_checked(html: &str, width: usize) -> Read {
    let (html, left_out) = limited(html);
    let (text, plain) = rendered(html2text::config::plain(), html, width);
    Read { text: harmless(&text), cut: left_out || plain }
}

/// The text, and whether it is only the page's words without their layout.
fn rendered<D: TextDecorator>(how: html2text::config::Config<D>, html: &str, width: usize) -> (String, bool) {
    let words = || (without_tags(html), true);
    let Ok(dom) = how.parse_html(html.as_bytes()) else { return words() };
    // The depth is the parsed page's own, level by level, so no odd markup can hide it.
    let mut level = vec![dom.document.clone()];
    let mut depth = 0;
    while !level.is_empty() {
        depth += 1;
        if depth > MAX_DEPTH {
            return words();
        }
        level = level.iter().flat_map(|n| n.children.borrow().clone()).collect();
    }
    match how.dom_to_render_tree(&dom).and_then(|tree| how.render_to_string(tree, width)) {
        Ok(text) => (text, false),
        Err(_) => words(),
    }
}

/// The text without control characters, line ends and tabs aside. A link's address reaches the list under a
/// page as it stands (RUSTSEC-2026-0736), and words can carry them too: an escape sequence could drive a
/// terminal that shows the text. This is why that advisory is on the list in `deny.toml`: the renderer that
/// mends it fails on ordinary tables with spans and grows with the square of `rowspan`.
fn harmless(text: &str) -> String {
    text.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect()
}

/// The source without its tags, for a page that cannot be rendered.
fn without_tags(html: &str) -> String {
    let (mut out, mut inside) = (String::new(), false);
    for c in html.chars() {
        match c {
            '<' => inside = true,
            '>' if inside => {
                inside = false;
                out.push(' ');
            }
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Trim trailing whitespace from every line, replace no-break spaces with plain ones, collapse
/// runs of blank lines to one, and trim the whole.
///
/// HTML mail is padded with empty cells and spacer elements; the renderer hands each of those
/// back as blank lines, and without this pass a newsletter reads as one sentence per screen.
fn tidy(rendered: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for line in rendered.split('\n') {
        let cleaned: String = line
            .chars()
            .map(|c| if c == '\u{a0}' { ' ' } else { c })
            .collect();
        let cleaned = cleaned.trim_end();
        if cleaned.is_empty() {
            // Keep at most one blank line in a row: the gap between paragraphs, not the shape
            // of the sender's layout.
            if lines.last().is_some_and(|l| !l.is_empty()) {
                lines.push(String::new());
            }
        } else {
            lines.push(cleaned.to_string());
        }
    }
    lines.join("\n").trim().to_string()
}

/// How markup is dressed for the reading pane: it is not.
///
/// html2text's own decorators write for a terminal — `PlainDecorator` brackets every link and
/// collects footnotes, `TrivialDecorator` still leaves image `alt` text inline — so this one
/// renders nothing for emphasis, links, images and headings and keeps only the markers that
/// carry meaning a proportional font cannot show: `> ` before quoted lines and list numbers.
#[derive(Clone, Copy, Debug, Default)]
struct ReadingDecorator;

impl TextDecorator for ReadingDecorator {
    type Annotation = ();

    fn decorate_link_start(&mut self, _url: &str) -> (String, ()) {
        (String::new(), ())
    }
    fn decorate_link_end(&mut self) -> String {
        String::new()
    }
    fn decorate_em_start(&self) -> (String, ()) {
        (String::new(), ())
    }
    fn decorate_em_end(&self) -> String {
        String::new()
    }
    fn decorate_strong_start(&self) -> (String, ()) {
        (String::new(), ())
    }
    fn decorate_strong_end(&self) -> String {
        String::new()
    }
    fn decorate_strikeout_start(&self) -> (String, ()) {
        (String::new(), ())
    }
    fn decorate_strikeout_end(&self) -> String {
        String::new()
    }
    fn decorate_code_start(&self) -> (String, ()) {
        (String::new(), ())
    }
    fn decorate_code_end(&self) -> String {
        String::new()
    }
    fn decorate_preformat_first(&self) -> () {}
    fn decorate_preformat_cont(&self) -> () {}
    /// Nothing for a picture, not even its `alt`: an alt is written for a screen reader at the
    /// sender's whim — "Subreddit Icon", "spacer", a logo's filename — and none of that is the
    /// mail's words. A logo that matters says so in text nearby.
    fn decorate_image(&mut self, _src: &str, _title: &str) -> (String, ()) {
        (String::new(), ())
    }
    fn header_prefix(&self, _level: usize) -> String {
        String::new()
    }
    fn quote_prefix(&self) -> String {
        "> ".to_string()
    }
    fn unordered_item_prefix(&self) -> String {
        "- ".to_string()
    }
    fn ordered_item_prefix(&self, i: i64) -> String {
        format!("{i}. ")
    }
    fn decorate_superscript_start(&self) -> (String, ()) {
        (String::new(), ())
    }
    fn decorate_superscript_end(&self) -> String {
        String::new()
    }
    fn make_subblock_decorator(&self) -> Self {
        *self
    }
    /// No footnotes: the link list at the end of the document is exactly the `[1]: <url>`
    /// block the reading pane should not show.
    fn finalise(&mut self, _links: Vec<String>) -> Vec<TaggedLine<()>> {
        Vec::new()
    }
}

/// The most parts a mail may have and still be parsed.
pub const MAX_PARTS: usize = 500;

/// Whether a mail must not be given to `mailparse`, which calls itself once per part inside a part and has no
/// limit of its own: 4,000 of them, a mail of some 200 KB, overflow the stack, and that ends the whole
/// program. Every part has a `Content-Type` line of its own (a header's name cannot be written in
/// another way), so counting them bounds the depth without parsing. Ask this before every `parse_mail`.
pub fn too_many_parts(raw: &[u8]) -> bool {
    const NAME: &[u8] = b"content-type";
    let starts_a_line = |at: usize| {
        let before = raw[..at].iter().rev().find(|b| !matches!(b, b' ' | b'\t'));
        before.map_or(true, |b| matches!(b, b'\n' | b'\r'))
    };
    let lines = raw.windows(NAME.len()).enumerate().filter(|(i, w)| w.eq_ignore_ascii_case(NAME) && starts_a_line(*i));
    lines.take(MAX_PARTS + 1).count() > MAX_PARTS
}

#[cfg(test)]
mod tests {
    use super::{page_text, page_text_checked, readable_text, readable_text_checked, too_many_parts, MAX_DEPTH, MAX_HTML};

    /// A notification mail laid out the way marketing mail is actually laid out: nested tables
    /// for the frame, a logo with an alt, a linked title, a paragraph, and a footer row of
    /// linked cells. This is the shape that arrived in the reading pane drawn in box
    /// characters with `[1]` footnotes under it (#275).
    const NEWSLETTER: &str = r#"<html><body>
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0">
  <tr>
    <td align="center">
      <table width="600" cellpadding="0" cellspacing="0">
        <tr>
          <td width="24"><a href="https://reddit.example/r/yantrikdb"><img src="https://reddit.example/static/icon.png" alt="Subreddit Icon" width="24" height="24"></a></td>
          <td><a href="https://reddit.example/r/yantrikdb" style="font-weight:bold">yantrikdb</a></td>
        </tr>
      </table>
    </td>
  </tr>
  <tr>
    <td align="center">
      <table width="600" cellpadding="8" cellspacing="0">
        <tr>
          <td>
            <a href="https://reddit.example/comments/1abc"><b>New post: Yantrik OS grows a reading pane that reads mail the way people do</b></a>
            <p>Someone posted this to r/yantrikdb yesterday evening, and the discussion about the new reading pane has already grown well past twenty replies and keeps going.</p>
          </td>
        </tr>
        <tr>
          <td>
            <table cellpadding="0" cellspacing="0">
              <tr>
                <td width="120"><a href="https://reddit.example/comments/1abc/up">24 upvotes</a></td>
                <td width="120"><a href="https://reddit.example/comments/1abc">21 comments</a></td>
              </tr>
            </table>
          </td>
        </tr>
      </table>
    </td>
  </tr>
</table>
</body></html>"#;

    #[test]
    fn newsletter_has_no_box_drawing() {
        let out = readable_text(NEWSLETTER);
        for c in "─│┼┬┐└├┤┴┘━┃┏┓┗┛".chars() {
            assert!(!out.contains(c), "found table border {c:?} in:\n{out}");
        }
    }

    #[test]
    fn newsletter_has_no_link_footnotes() {
        let out = readable_text(NEWSLETTER);
        // Every bracket the old conversion produced was a footnote reference (`[1]`), a link
        // target (`][n]`) or an image alt (`[Subreddit Icon]`). Nothing in this mail's words
        // contains a bracket, so nothing in the reading should either.
        assert!(!out.contains('['), "found a bracket in:\n{out}");
        assert!(!out.contains(']'), "found a bracket in:\n{out}");
        assert!(!out.contains("https://"), "found a URL in:\n{out}");
    }

    #[test]
    fn newsletter_drops_picture_alts() {
        let out = readable_text(NEWSLETTER);
        assert!(!out.contains("Subreddit Icon"), "image alt leaked into:\n{out}");
    }

    #[test]
    fn newsletter_keeps_words_in_order() {
        let out = readable_text(NEWSLETTER);
        let title = "New post: Yantrik OS grows a reading pane that reads mail the way people do";
        let body = "Someone posted this to r/yantrikdb yesterday evening";
        let title_at = out.find(title).unwrap_or_else(|| panic!("title missing from:\n{out}"));
        let body_at = out.find(body).unwrap_or_else(|| panic!("body missing from:\n{out}"));
        assert!(title_at < body_at, "title and body out of order in:\n{out}");
        assert!(out.contains("yantrikdb"), "link text missing from:\n{out}");
        assert!(out.contains("24 upvotes"), "footer cell missing from:\n{out}");
        assert!(out.contains("21 comments"), "footer cell missing from:\n{out}");
    }

    #[test]
    fn newsletter_is_not_hard_wrapped_at_80() {
        let out = readable_text(NEWSLETTER);
        // The body sentence is well over 80 columns; if the conversion wrapped at 80 it could
        // not survive on one line, and the reading pane would show it broken mid-sentence.
        let sentence = "the discussion about the new reading pane has already grown well past twenty replies and keeps going.";
        assert!(
            out.lines().any(|line| line.contains(sentence)),
            "sentence was broken across lines in:\n{out}"
        );
    }

    #[test]
    fn blank_runs_and_trailing_space_collapse() {
        let out = readable_text("<p>a</p><br><br><br><br><p>b&nbsp;&nbsp; </p><p></p><p>c</p>");
        assert_eq!(out, "a\n\nb\n\nc");
        assert!(!out.lines().any(|l| l.ends_with(' ')), "trailing space in:\n{out:?}");
        assert!(!out.contains("\n\n\n"), "blank run survived in:\n{out:?}");
    }

    #[test]
    fn lists_keep_their_markers() {
        let out = readable_text("<ul><li>one</li><li>two</li></ul><ol><li>first</li><li>second</li></ol>");
        assert_eq!(out, "- one\n- two\n\n1. first\n2. second");
    }

    #[test]
    fn quotes_keep_their_marker() {
        let out = readable_text("<blockquote><p>quoted words</p></blockquote>");
        assert!(out.contains("> "), "quote marker missing from:\n{out:?}");
        assert!(out.contains("quoted words"), "quote text missing from:\n{out:?}");
    }

    #[test]
    fn markup_leaves_only_words() {
        let out = readable_text("<p>Hello <b>bold</b> <i>italic</i> <code>code</code> <a href=\"https://x.example\">link</a> world</p>");
        assert_eq!(out, "Hello bold italic code link world");
    }

    /// Review of #1935: these ended the program they were read in. On a thread with the usual stack.
    #[test]
    fn a_page_nested_without_end_is_read_by_its_words() {
        for (open, levels) in [("<dl><dd>", 1000), ("<dl><dd>", 3000), ("<div>", 6000), ("<b><table><td>", 2000), ("<ul><li>", 2000), ("<blockquote>", 2000)] {
            let page = format!("{}Please pay EUR 86.40", open.repeat(levels));
            let run = move || (readable_text(&page), page_text(&page, 100));
            let (mail, web) = std::thread::Builder::new().stack_size(2 * 1024 * 1024).spawn(run).unwrap().join().unwrap();
            assert_eq!((mail.as_str(), web.as_str()), ("Please pay EUR 86.40", "Please pay EUR 86.40"), "{open} {levels}");
        }
    }

    /// The deepest that is rendered must fit the same stack, whatever it is made of.
    #[test]
    fn the_deepest_page_that_is_rendered_fits_the_stack() {
        for open in ["<dl><dd>", "<ul><li>", "<blockquote>", "<div>", "<table><tr><td>", "<b><i>", "<ol><li>", "<pre><div>"] {
            for levels in (20..200).step_by(3) {
                let page = format!("{}word", open.repeat(levels));
                let run = move || (readable_text(&page), page_text(&page, 100));
                std::thread::Builder::new().stack_size(1024 * 1024).spawn(run).unwrap().join().unwrap();
            }
        }
    }

    #[test]
    fn a_newsletter_of_tables_in_tables_is_still_rendered() {
        let (open, close) = ("<table><tr><td>".repeat(12), "</td></tr></table>".repeat(12));
        let out = readable_text(&format!("{open}<p>One</p><p>Two <a href='https://x.example'>here</a></p>{close}"));
        assert_eq!(out, "One\n\nTwo here");
    }

    #[test]
    fn a_web_page_reads_as_it_did() {
        let page = "<h1>Title</h1><p>Some words with a <a href='https://x.example/a'>link</a>.</p><ul><li>one</li></ul>";
        assert_eq!(page_text(page, 100), html2text::from_read(page.as_bytes(), 100));
    }

    /// RUSTSEC-2026-0736, in a link's address, in words, as an entity, and in a page too deep to be laid out.
    #[test]
    fn no_escape_sequence_leaves_a_page_or_a_mail() {
        let link = "<p>See <a href=\"https://x.example/item?id=1&amp;b=2%203\u{1b}]0;x\u{7}#c\">this</a> \u{9b}31m &#27;[2J</p>";
        let deep = format!("{}{link}{}", "<div>".repeat(MAX_DEPTH + 5), "</div>".repeat(MAX_DEPTH + 5));
        for page in [link, &deep] {
            for out in [page_text(page, 100), readable_text(page)] {
                assert!(!out.chars().any(|c| c.is_control() && c != '\n'), "{out:?}");
                assert!(out.contains("See") && out.contains("this"), "{out:?}");
            }
        }
        let out = page_text(link, 200);
        assert!(out.contains("https://x.example/item?id=1&b=2%203]0;x#c"), "the rest of the address stands: {out:?}");
    }

    /// What a renderer must do before it takes this one's place: html2text 0.17.5 panicked on the first and
    /// took 1.8 GB for the second.
    #[test]
    fn tables_with_spans_are_read_and_stay_small() {
        let spans = "<table><tr><td>One</td><td colspan=3 rowspan=2>Two</td></tr></table>";
        let flood = format!("<table>{}</table>", "<tr><td rowspan=9999>a</td></tr>".repeat(3_000));
        for page in [spans, "<table><tr><td colspan=\"4294967295\">One</td><td rowspan=\"4294967295\">Two</td></tr></table>"] {
            for out in [page_text(page, 100), readable_text(page)] {
                assert!(out.contains("One") && out.contains("Two"), "{out:?}");
            }
        }
        let began = std::time::Instant::now();
        assert!(readable_text(&flood).contains('a') && page_text(&flood, 100).contains('a'));
        assert!(began.elapsed() < std::time::Duration::from_secs(3), "{:?}", began.elapsed());
    }

    #[test]
    fn words_about_parts_are_not_parts() {
        assert!(!too_many_parts("see its content-type: text/plain here\n".repeat(900).as_bytes()));
        assert!(too_many_parts("x\r\n \tConTent-Type: a\r\n".repeat(501).as_bytes()));
        assert!(!too_many_parts("Content-Type: a\n".repeat(500).as_bytes()));
    }

    /// The stack a worker thread has.
    fn on_a_small_stack<T: Send + 'static>(run: impl FnOnce() -> T + Send + 'static) -> T {
        std::thread::Builder::new().stack_size(2 * 1024 * 1024).spawn(run).unwrap().join().unwrap()
    }

    #[test]
    fn a_page_that_was_rendered_whole_says_so() {
        let r = readable_text_checked("<p>Please pay EUR 86.40 by Friday.</p>");
        assert_eq!((r.text.as_str(), r.cut), ("Please pay EUR 86.40 by Friday.", false));
        assert_eq!(readable_text("<p>Hi</p>"), readable_text_checked("<p>Hi</p>").text, "the old call is the same text");
    }

    #[test]
    fn a_page_that_nests_too_deep_is_read_as_words_and_says_so() {
        let html = format!("{}pay now{}", "<dl><dd>".repeat(5000), "</dd></dl>".repeat(5000));
        let r = on_a_small_stack(move || readable_text_checked(&html));
        assert!(r.cut, "the words of the source stand in place of the page");
        assert!(r.text.contains("pay now") && !r.text.contains('<'), "{}", r.text);
    }

    #[test]
    fn a_page_past_the_limit_is_left_out_beyond_it_and_says_so() {
        let body = "<p>word</p>".repeat(MAX_HTML / 11 + 10);
        assert!(body.len() > MAX_HTML);
        let r = readable_text_checked(&format!("<p>First line.</p>{body}<p>LAST-MARK</p>"));
        assert!(r.cut);
        assert!(r.text.starts_with("First line."), "the start is read");
        assert!(!r.text.contains("LAST-MARK"), "what is past the limit is not");
        // A multi-byte letter on the limit is not cut in two.
        let r = readable_text_checked(&format!("{}{}", "a".repeat(MAX_HTML - 1), "é".repeat(10)));
        assert!(r.cut);
        // The same for a web page.
        let page = page_text(&format!("<p>First line.</p>{body}<p>LAST-MARK</p>"), 100);
        assert!(page.starts_with("First line.") && !page.contains("LAST-MARK"));
        let read = page_text_checked(&format!("<p>First line.</p>{body}<p>LAST-MARK</p>"), 100);
        assert!(read.cut && read.text == page, "a page past the limit is not called whole");
    }

    #[test]
    fn a_page_inside_the_limit_is_whole_and_a_page_that_cannot_be_laid_out_is_not() {
        let read = page_text_checked("<p>All of it.</p>", 100);
        assert_eq!((read.text.trim(), read.cut), ("All of it.", false));
        let deep = format!("{}pay now{}", "<dl><dd>".repeat(5000), "</dd></dl>".repeat(5000));
        assert!(on_a_small_stack(move || page_text_checked(&deep, 100)).cut);
    }
}
