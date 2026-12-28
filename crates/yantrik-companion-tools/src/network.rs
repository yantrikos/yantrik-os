//! Network tools — download_file, http_fetch, web_fetch.

use std::path::Path;
use std::time::Duration;

use yantrik_public_fetch::{Complete, Options, Page, UNKNOWN_LENGTH};

use super::{Tool, ToolContext, ToolRegistry, PermissionLevel, validate_write_path};

/// Register network tools. `ollama_base` and `model` are optional —
/// when provided, `web_fetch` uses LLM extraction for smart content processing.
/// When both are empty, web_fetch falls back to claude-cli extraction if available.
pub fn register(reg: &mut ToolRegistry, ollama_base: &crate::ToolServer, model: &str) {
    reg.register(Box::new(DownloadFileTool));
    reg.register(Box::new(HttpFetchTool));
    reg.register(Box::new(WebFetchTool {
        ollama_base: ollama_base.clone(),
        model: model.to_string(),
    }));
}

// ── Download File ──

pub struct DownloadFileTool;

impl Tool for DownloadFileTool {
    fn name(&self) -> &'static str { "download_file" }
    fn permission(&self) -> PermissionLevel { PermissionLevel::Standard }
    fn category(&self) -> &'static str { "network" }

    fn definition(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "function",
            "function": {
                "name": "download_file",
                "description": "Download URL to a local file; do not open or extract",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "url": {"type": "string", "description": "URL to download from"},
                        "path": {"type": "string", "description": "Local path to save to"}
                    },
                    "required": ["url", "path"]
                }
            }
        })
    }

    fn execute(&self, _ctx: &ToolContext, args: &serde_json::Value) -> String {
        let url = args.get("url").and_then(|v| v.as_str()).unwrap_or_default();
        let path = args.get("path").and_then(|v| v.as_str()).unwrap_or_default();

        if url.is_empty() || path.is_empty() {
            return "Error: url and path are required".to_string();
        }

        // The address is held to the internet like a page's: `https` only, no sign-in in it, no
        // `localhost` however it is written, and every redirect and every address its name gives.
        if let Err(e) = validate_fetch_url(url) {
            return format!("Error: {e}");
        }

        // A download is a write: never into a dotfile or hidden folder in the home, where
        // programs read their settings (a downloaded ~/.gitconfig runs code as the person).
        let path = match validate_write_path(path) {
            Ok(p) => p,
            Err(e) => return format!("Error: {e}"),
        };
        download(url, &path, &Options::new(DOWNLOAD_TIMEOUT, yantrik_public_fetch::PAGE_REDIRECTS))
    }
}

/// How long a download may take, and the most it may be.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60);
const DOWNLOAD_MOST_BYTES: u64 = 10 * 1024 * 1024;

/// What `download_file` says of fetching `url` into `path`: the file is whole or not there.
fn download(url: &str, path: &str, options: &Options) -> String {
    match yantrik_public_fetch::download(url, options, DOWNLOAD_MOST_BYTES, Path::new(path)) {
        Ok(got) if got.complete == Complete::Yes => format!("Downloaded {} bytes to {path}", got.bytes),
        Ok(got) => {
            let kept = if got.path == Path::new(path) {
                String::new()
            } else {
                format!(" It was saved as {}; the file that was there is unchanged.", got.path.display())
            };
            format!("Downloaded {} bytes to {}.{kept} {UNKNOWN_LENGTH}", got.bytes, got.path.display())
        }
        Err(e) => format!("Download failed: {e}"),
    }
}

// ── HTTP Fetch (raw, fast, no AI) ──

pub struct HttpFetchTool;

impl Tool for HttpFetchTool {
    fn name(&self) -> &'static str { "http_fetch" }
    fn permission(&self) -> PermissionLevel { PermissionLevel::Safe }
    fn category(&self) -> &'static str { "network" }

    fn definition(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "function",
            "function": {
                "name": "http_fetch",
                "description": "Fetch raw URL text; no AI extraction",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "url": {"type": "string", "description": "https:// URL to fetch"},
                        "extract": {"type": "string", "enum": ["text", "headers", "json"]}
                    },
                    "required": ["url"]
                }
            }
        })
    }

    fn execute(&self, _ctx: &ToolContext, args: &serde_json::Value) -> String {
        let url = args.get("url").and_then(|v| v.as_str()).unwrap_or_default();
        let extract = args.get("extract").and_then(|v| v.as_str()).unwrap_or("text");

        if let Err(e) = validate_fetch_url(url) {
            return format!("Error: {e}");
        }
        http_fetch(url, extract, &Options::new(HTTP_FETCH_TIMEOUT, yantrik_public_fetch::PAGE_REDIRECTS))
    }
}

/// How long `http_fetch` may take, and the most of a body it reads.
const HTTP_FETCH_TIMEOUT: Duration = Duration::from_secs(10);
const HTTP_FETCH_MOST_BYTES: u64 = 1024 * 1024;

/// What the page reader says when a page goes on past what was read.
pub(crate) const PAGE_CUT: &str = "the page is longer; this is its beginning";

/// A fetched page's text, and whether the page goes on past it: past what was fetched, or past what is laid
/// out (`yantrik_email_text::MAX_HTML`, far less than a fetch takes).
pub(crate) fn read_page(html: &str, fetch_cut: bool) -> (String, bool) {
    let read = yantrik_email_text::page_text_checked(html, 100);
    (read.text, fetch_cut || read.cut)
}

/// What `http_fetch` returns for `url`: the text of the page, its JSON, or the headers of one
/// request that is not followed.
fn http_fetch(url: &str, extract: &str, options: &Options) -> String {
    if extract == "headers" {
        return match yantrik_public_fetch::head(url, options) {
            Ok(headers) => headers[..headers.floor_char_boundary(2000)].to_string(),
            Err(e) => format!("Fetch failed: {e}"),
        };
    }
    let json = [yantrik_public_fetch::PAGE_TYPES.as_slice(), &["application/json"]].concat();
    let allowed = if extract == "json" { json.as_slice() } else { yantrik_public_fetch::PAGE_TYPES.as_slice() };
    let got = match yantrik_public_fetch::body(url, options, HTTP_FETCH_MOST_BYTES, allowed) {
        Ok(got) => got,
        Err(e) => return format!("Fetch failed: {e}"),
    };
    let body = yantrik_public_fetch::decode(&got.bytes, &got.content_type, got.cut);
    // html2text for clean readable output, unless the JSON itself was asked for.
    let (processed, cut) = if extract == "json" { (body, got.cut) } else { read_page(&body, got.cut) };
    let mut shown = if processed.len() > 6000 {
        format!("{}\n... (truncated, {} total chars)", &processed[..processed.floor_char_boundary(6000)], processed.len())
    } else {
        processed
    };
    if cut {
        shown.push_str(&format!("\n[{PAGE_CUT}]"));
    }
    shown
}

// ── Web Fetch (AI-powered, like Claude Code's WebFetch) ──

pub struct WebFetchTool {
    ollama_base: crate::ToolServer,
    model: String,
}

impl Tool for WebFetchTool {
    fn name(&self) -> &'static str { "web_fetch" }
    fn permission(&self) -> PermissionLevel { PermissionLevel::Safe }
    fn category(&self) -> &'static str { "network" }

    fn definition(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "function",
            "function": {
                "name": "web_fetch",
                "description": "Fetch webpage and extract answers with AI",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "url": {
                            "type": "string",
                            "description": "URL to fetch (https:// only)"
                        },
                        "prompt": {
                            "type": "string",
                            "description": "What to extract or analyze from the page (e.g., 'summarize the main article', 'extract all prices', 'find the author and publication date')"
                        },
                        "plain": {
                            "type": "boolean",
                            "description": "Return the page's own text, with no model reading it: no redirects, and no loopback, private or link-local address. Used by background jobs."
                        }
                    },
                    "required": ["url", "prompt"]
                }
            }
        })
    }

    fn execute(&self, _ctx: &ToolContext, args: &serde_json::Value) -> String {
        let url = args.get("url").and_then(|v| v.as_str()).unwrap_or_default();
        let prompt = args.get("prompt").and_then(|v| v.as_str()).unwrap_or("Summarize the main content of this page.");

        if let Err(e) = validate_fetch_url(url) {
            return format!("Error: {e}");
        }

        if prompt.is_empty() {
            return "Error: prompt is required".to_string();
        }

        // A background job's fetch: the page's text and nothing else. No model reads it here (the
        // job's own writer does, through the gateway), nothing is followed to another address, and
        // no address on this machine or its network is asked.
        if args.get("plain").and_then(|v| v.as_bool()).unwrap_or(false) {
            return match fetch_plain(url) {
                Ok(page) => {
                    let (text, cut) = read_page(&page.text, page.cut);
                    let end = text.floor_char_boundary(PLAIN_MAX);
                    format!("Page: {url}\n\n{}{}", &text[..end], cut_note(cut))
                }
                Err(e) => format!("Fetch error: {e}"),
            };
        }

        // Step 1: Fetch HTML via ureq (pure Rust, no curl dependency)
        let page = match fetch_html(url) {
            Ok(page) => page,
            Err(e) => return format!("Fetch error: {e}"),
        };

        self.extract(url, prompt, page)
    }
}

impl WebFetchTool {
    fn extract(&self, url: &str, prompt: &str, page: Page) -> String {
        // Step 2: Convert HTML → clean markdown via html2text
        let (markdown, cut) = read_page(&page.text, page.cut);

        // Truncate to reasonable size for LLM context
        let max_content = 12000;
        let mut content = if markdown.len() > max_content {
            let boundary = markdown.floor_char_boundary(max_content);
            format!("{}\n\n[Content truncated — {} total chars]", &markdown[..boundary], markdown.len())
        } else {
            markdown
        };
        content.push_str(&cut_note(cut));

        // Step 3: If LLM is available, extract with AI
        if !self.ollama_base.is_empty() {
            let base = match self.ollama_base.checked(&self.model) {
                Ok(base) => base,
                Err(_) => return plain_page(url, &content),
            };
            match llm_extract(base, &self.model, &content, prompt, url) {
                Ok(result) => return result,
                Err(e) => {
                    tracing::warn!("web_fetch LLM extraction failed: {e}, trying claude-cli");
                }
            }
        }

        // Fallback: try claude-cli for extraction (works when backend is claude-cli)
        match claude_cli_extract(&content, prompt, url) {
            Ok(result) => return result,
            Err(e) => {
                tracing::debug!("web_fetch claude-cli extraction unavailable: {e}");
            }
        }

        plain_page(url, &content)
    }
}

// A refused model may not be replaced with a CLI. Keep the readable page.
fn plain_page(url: &str, content: &str) -> String {
    if content.len() > 6000 {
        let boundary = content.floor_char_boundary(6000);
        format!("Page: {url}\n\n{}\n\n[Truncated — AI extraction unavailable]", &content[..boundary])
    } else {
        format!("Page: {url}\n\n{content}")
    }
}

// ── Shared helpers ──

/// Validate a URL for fetch operations: what only a model can get wrong. The rest (`https`, a host,
/// no user name or password, where it leads) is `yantrik_public_fetch`'s, and a character is
/// never a reason: `&` and `;` are ordinary in an address.
fn validate_fetch_url(url: &str) -> Result<(), String> {
    if url.is_empty() {
        return Err("url is required".to_string());
    }
    // Reject truncated URLs (from tool trace ellipsis in memory)
    if url.contains('\u{2026}') || url.ends_with("...") {
        return Err("URL appears truncated (contains '...'). Construct the full URL instead of copying from memory traces.".to_string());
    }
    yantrik_public_fetch::parse(url, &yantrik_public_fetch::Options::page(yantrik_public_fetch::PAGE_REDIRECTS)).map(drop)
}

/// The most of a page's text a plain fetch returns.
pub const PLAIN_MAX: usize = 12_000;

/// [`fetch_html`] for a background job: no redirect is followed (a 3xx is an error).
fn fetch_plain(url: &str) -> Result<Page, String> {
    yantrik_public_fetch::page(url, 0)
}

/// What follows a page's text when the page goes on past what was read.
fn cut_note(cut: bool) -> String {
    if cut { format!("\n\n[{PAGE_CUT}]") } else { String::new() }
}

/// Fetch HTML content from a URL: `https` only, at most five redirects, each to a public address.
fn fetch_html(url: &str) -> Result<Page, String> {
    yantrik_public_fetch::page(url, yantrik_public_fetch::PAGE_REDIRECTS)
}

/// Call LLM to extract/summarize content from a web page.
fn llm_extract(ollama_base: &str, model: &str, content: &str, prompt: &str, url: &str) -> Result<String, String> {
    let system = format!(
        "You are a web content extraction assistant. The user has fetched a web page and wants specific information from it.\n\
         Page URL: {url}\n\n\
         RULES:\n\
         - Answer based ONLY on the page content provided\n\
         - Be concise and direct\n\
         - If the requested information is not in the page, say so clearly\n\
         - Format your response in clean markdown"
    );

    let user_msg = format!(
        "PAGE CONTENT:\n{content}\n\n---\n\nEXTRACT: {prompt}"
    );

    let payload = serde_json::json!({
        "model": model,
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": user_msg}
        ],
        "stream": false,
        "options": {
            "temperature": 0.1,
            "num_predict": 1024
        }
    });

    let api_url = format!("{}/api/chat", ollama_base);

    let resp: serde_json::Value = ureq::post(&api_url)
        .set("Content-Type", "application/json")
        .send_string(&payload.to_string())
        // ureq 2's error text starts with the whole address, sign-in details included.
        .map_err(|e| format!("LLM request failed: {}", yantrik_shown_address::without_sign_in(&e.to_string())))?
        .into_json()
        .map_err(|e| format!("LLM response parse error: {e}"))?;

    let answer = resp["message"]["content"]
        .as_str()
        .ok_or("No content in LLM response")?
        .trim()
        .to_string();

    if answer.is_empty() {
        return Err("Empty LLM response".to_string());
    }

    Ok(answer)
}

/// The words for the extraction fallback's `claude` start: print mode, the sealed flags (which carry no
/// `-p` of their own, #1435), then plain text out.
fn extract_words() -> Vec<String> {
    ["-p"].into_iter().chain(crate::claude::SEALED_PRINT_FLAGS).chain(["--output-format", "text"]).map(String::from).collect()
}

/// Use claude-cli for web content extraction (when Ollama is not available).
fn claude_cli_extract(content: &str, prompt: &str, url: &str) -> Result<String, String> {
    // Check if claude CLI is available
    let which = std::process::Command::new("which")
        .arg("claude")
        .output();
    match which {
        Ok(o) if o.status.success() => {}
        _ => return Err("claude CLI not available".to_string()),
    }

    // Truncate content to avoid overwhelming the CLI
    let max_chars = 8000;
    let content = if content.len() > max_chars {
        &content[..content.floor_char_boundary(max_chars)]
    } else {
        content
    };

    let input = format!(
        "Extract information from this web page. Page URL: {url}\n\n\
         PAGE CONTENT:\n{content}\n\n---\n\n\
         EXTRACT: {prompt}\n\n\
         Be concise and direct. Answer based ONLY on the page content."
    );

    // The page text is untrusted: the CLI gets no tools, no MCP servers and no file reads, exactly as
    // `claude_think` does, through the one shared list.
    let words = extract_words();
    let quiet = [("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC".to_string(), "1".to_string())];
    let mut command = crate::spawn::mind_command(&crate::spawn::account_home()?, &crate::spawn::here(), "claude", &words, &quiet)?;
    let output = command
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .and_then(|mut child| {
            if let Some(stdin) = child.stdin.as_mut() {
                use std::io::Write;
                let _ = stdin.write_all(input.as_bytes());
            }
            child.wait_with_output()
        })
        .map_err(|e| format!("claude-cli error: {e}"))?;

    if !output.status.success() {
        return Err("claude-cli returned non-zero".to_string());
    }

    let result = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if result.is_empty() {
        return Err("Empty claude-cli response".to_string());
    }

    Ok(result)
}

/// Strip HTML tags from text. Simple approach: remove <...> sequences.
fn strip_html(html: &str) -> String {
    let mut result = String::with_capacity(html.len());
    let mut in_tag = false;
    let mut last_was_space = false;

    for ch in html.chars() {
        if ch == '<' {
            in_tag = true;
        } else if ch == '>' {
            in_tag = false;
        } else if !in_tag {
            if ch.is_whitespace() {
                if !last_was_space {
                    result.push(' ');
                    last_was_space = true;
                }
            } else {
                result.push(ch);
                last_was_space = false;
            }
        }
    }

    result.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn denied_extraction_returns_the_readable_page_without_another_model() {
        let config = yantrik_companion_core::config::LLMConfig {
            api_base_url: Some("http://127.0.0.1:9/v1".into()),
            tool_model_check: Some(|_, _, _| Err("Sharing is off".into())),
            ..Default::default()
        };
        let tool = WebFetchTool { ollama_base: crate::ToolServer::configured(&config), model: "alias".into() };
        assert!(!tool.ollama_base.is_empty());
        let url = "https://page.example";
        let page = Page { text: "<p>Cedar Street Books</p>".into(), cut: false, address: url.into() };
        let text = tool.extract(url, "summarize", page);
        assert!(text.starts_with("Page: https://page.example") && text.contains("Cedar Street Books"), "{text}");
        assert!(!text.contains("<p>"));
    }

    #[test]
    fn a_chat_model_that_cannot_be_reached_is_named_without_its_sign_in() {
        // Nothing listens on port 9, so ureq 2 fails in transport, and its text starts with the URL.
        let err = llm_extract("http://user:pw@127.0.0.1:9", "m", "page", "what?", "https://page.example").unwrap_err();
        assert!(err.starts_with("LLM request failed: http://127.0.0.1:9/api/chat"), "{err}");
        assert!(!err.contains("user") && !err.contains("pw") && !err.contains('@'), "{err}");
    }

    /// What `forbidden_address` refused before the page reader was one crate's: every range in this
    /// table is not the internet to `place_of`, the one answer the proxy and Downloads also use.
    #[test]
    fn what_the_old_forbidden_address_refused_is_not_the_internet_to_place_of() {
        use yantrik_address_place::{place_of, Place};
        for bad in ["127.0.0.1", "127.8.8.8", "10.1.2.3", "172.16.0.1", "172.31.255.255", "192.168.1.1", "169.254.169.254", "0.0.0.0", "100.64.0.1", "224.0.0.1", "255.255.255.255", "::1", "::", "fc00::1", "fd12:3456::1", "fe80::1", "::ffff:127.0.0.1", "::ffff:169.254.169.254", "::ffff:10.0.0.1", "64:ff9b::7f00:1", "ff02::1", "198.18.0.1", "198.19.255.254", "2002:a00:1::1", "2002:7f00:1::1", "64:ff9b:1::a00:1", "fec0::1", "::a00:1", "::7f00:1", "192.0.0.1", "240.0.0.1", "250.1.2.3"] {
            assert_ne!(place_of(bad.parse().unwrap()), Place::Internet, "{bad} must be refused");
        }
        for good in ["93.184.216.34", "8.8.8.8", "172.32.0.1", "1.1.1.1", "2606:4700:4700::1111", "2a00:1450:4001::200e"] {
            assert_eq!(place_of(good.parse().unwrap()), Place::Internet, "{good} is public");
        }
    }

    #[test]
    fn a_plain_fetch_will_not_reach_this_machine_or_follow_a_redirect() {
        for url in ["https://localhost/", "https://127.0.0.1/", "https://[::1]/", "https://169.254.169.254/latest/meta-data/", "https://10.0.0.5/", "http://example.com/", "https://user:pw@example.com/"] {
            let refused = fetch_plain(url).unwrap_err();
            assert!(!refused.contains("pw@"), "{refused}");
        }
    }

    use yantrik_public_fetch::testing::{html, local, Reply, Server};

    /// A folder of the test's own, empty, in the home: `download_file` writes only there.
    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::path::PathBuf::from(std::env::var_os("HOME").expect("a home")).join(format!("yantrik-network-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_redirect_to_a_private_address_is_refused_by_each_of_the_three_tools() {
        let secret = Server::unlisted(vec![("/history", html("SECRET-LOCAL-SERVICE-BODY"))]);
        let front = Server::listed(vec![("/away", Reply::Redirect(secret.url("/history")))]);
        let away = front.url("/away");
        for extract in ["text", "json"] {
            let out = http_fetch(&away, extract, &local(5));
            assert!(out.starts_with("Fetch failed:") && out.contains("on this machine or a private network"), "{extract}: {out}");
        }
        // The headers are of one request: the redirect is shown, and nothing is asked of its target.
        let out = http_fetch(&away, "headers", &local(5));
        assert!(out.starts_with("HTTP/1.1 302 Found") && !out.contains("SECRET"), "{out}");
        let dir = scratch("redirect");
        let target = dir.join("got.html");
        let out = download(&away, target.to_str().unwrap(), &local(5));
        assert!(out.starts_with("Download failed:") && out.contains("on this machine or a private network"), "{out}");
        assert!(!target.exists());
        assert!(secret.requests().is_empty(), "the server on this machine was asked: {:?}", secret.requests());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_download_without_a_length_says_it_cannot_be_told_whole_and_says_where_it_went() {
        let server = Server::listed(vec![("/a.zip", Reply::Chunked { body: vec![3u8; 50] }), ("/b.bin", Reply::Page { content_type: "application/octet-stream", body: vec![5u8; 9] })]);
        let dir = scratch("unknown");
        let target = dir.join("a.zip");
        std::fs::write(&target, b"the good file").unwrap();
        let out = download(&server.url("/a.zip"), target.to_str().unwrap(), &local(0));
        assert!(out.contains("The server did not say how long this file is, so it cannot be told whether it is complete."), "{out}");
        assert!(out.contains("a (2).zip") && out.contains("the file that was there is unchanged"), "{out}");
        assert_eq!(std::fs::read(&target).unwrap(), b"the good file");
        let fresh = dir.join("fresh.zip");
        let out = download(&server.url("/a.zip"), fresh.to_str().unwrap(), &local(0));
        assert!(out.contains("cannot be told whether it is complete") && out.contains("fresh.zip") && !out.contains("(2)"), "{out}");
        let whole = download(&server.url("/b.bin"), dir.join("b.bin").to_str().unwrap(), &local(0));
        assert_eq!(whole, format!("Downloaded 9 bytes to {}", dir.join("b.bin").display()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_file_takes_https_only_and_no_address_that_merely_begins_with_localhost() {
        let secret = Server::unlisted(vec![("/f", html("SECRET-LOCAL-SERVICE-BODY"))]);
        let dir = scratch("localhost");
        let target = dir.join("got.html");
        let port = secret.url("/").rsplit(':').next().unwrap().trim_end_matches('/').to_string();
        for url in [
            format!("http://localhost@127.0.0.1:{port}/f"),
            format!("http://localhost.example.com:{port}/f"),
            format!("http://localhost:{port}/f"),
            format!("http://127.0.0.1:{port}/f"),
            format!("https://localhost@127.0.0.1:{port}/f"),
        ] {
            let db = yantrikdb_core::YantrikDB::new(":memory:", 384).expect("in-memory database");
            let ctx = ToolContext { db: &db, max_permission: PermissionLevel::Dangerous, registry_metadata: None, task_manager: None, incognito: true, agent_spawner: None };
            let out = DownloadFileTool.execute(&ctx, &serde_json::json!({"url": url, "path": target.to_str().unwrap()}));
            assert!(out.starts_with("Error:") && (out.contains("only https") || out.contains("user name or password")), "{url}: {out}");
        }
        assert!(secret.requests().is_empty(), "the server on this machine was asked: {:?}", secret.requests());
        assert!(!target.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_long_page_is_read_from_its_beginning_and_says_so() {
        let mut long = String::from("<p>the beginning</p>");
        long.push_str(&"<p>and on and on</p>".repeat(3 * 1024 * 1024 / 20));
        let server = Server::listed(vec![
            ("/long", html(&long)),
            ("/short", html("<p>all of it</p>")),
            ("/json", Reply::Page { content_type: "application/json", body: b"{\"a\":1}".to_vec() }),
            ("/huge-json", Reply::Page { content_type: "application/json", body: vec![b' '; 2 * 1024 * 1024] }),
            ("/picture", Reply::Page { content_type: "image/png", body: vec![0u8; 16] }),
        ]);
        let options = yantrik_public_fetch::Options { timeout: Some(Duration::from_secs(20)), ..local(0) };
        let out = http_fetch(&server.url("/long"), "text", &options);
        assert!(out.starts_with("the beginning") && out.ends_with(&format!("[{PAGE_CUT}]")), "{}", &out[..80.min(out.len())]);
        assert_eq!(http_fetch(&server.url("/short"), "text", &options).trim(), "all of it");
        assert_eq!(http_fetch(&server.url("/json"), "json", &options), "{\"a\":1}");
        // JSON is only for `json`; a document that is cut is no document; a picture is not read.
        assert!(http_fetch(&server.url("/json"), "text", &options).contains("application/json"));
        assert!(http_fetch(&server.url("/huge-json"), "json", &options).contains("larger than"));
        assert!(http_fetch(&server.url("/picture"), "text", &options).contains("image/png"));
        let page = yantrik_public_fetch::page_with(&server.url("/long"), &options, yantrik_public_fetch::PAGE_MOST_BYTES).unwrap();
        assert!(page.cut && cut_note(page.cut).contains(PAGE_CUT));
        assert_eq!(cut_note(yantrik_public_fetch::page_with(&server.url("/short"), &options, yantrik_public_fetch::PAGE_MOST_BYTES).unwrap().cut), "");
    }

    #[test]
    fn a_page_past_what_is_laid_out_says_it_is_longer_though_all_of_it_was_fetched() {
        // 900,000 bytes: under what a fetch takes (1 MiB), over what is laid out (256 KB).
        let body = format!("<p>the beginning</p>{}", "<p>and on and on</p>".repeat(45_000));
        let server = Server::listed(vec![("/mid", html(&body)), ("/short", html("<p>all of it</p>"))]);
        let options = yantrik_public_fetch::Options { timeout: Some(Duration::from_secs(20)), ..local(0) };
        let page = yantrik_public_fetch::page_with(&server.url("/mid"), &options, yantrik_public_fetch::PAGE_MOST_BYTES).unwrap();
        assert!(!page.cut && page.text.len() > 800_000, "the fetch took all of it");
        let out = http_fetch(&server.url("/mid"), "text", &options);
        assert!(out.starts_with("the beginning") && out.ends_with(&format!("[{PAGE_CUT}]")), "{}", &out[out.len().saturating_sub(80)..]);
        assert!(read_page(&page.text, page.cut).1, "the plain fetch and web_fetch say it too");
        assert!(!http_fetch(&server.url("/short"), "text", &options).contains(PAGE_CUT));
        assert!(!read_page("<p>all of it</p>", false).1);
    }

    #[test]
    fn an_address_is_judged_as_an_address_not_by_its_characters() {
        for url in ["https://example.com/search?q=salt&pepper=1", "https://example.com/a;b", "https://example.com/a|b$c`d", "https://example.com/caf\u{e9}"] {
            assert_eq!(validate_fetch_url(url), Ok(()), "{url}");
        }
        assert_eq!(validate_fetch_url(""), Err("url is required".to_string()));
        assert!(validate_fetch_url("https://example.com/the-article...").unwrap_err().contains("truncated"));
        assert!(validate_fetch_url("http://example.com/").unwrap_err().contains("only https"));
        assert!(validate_fetch_url("https://admin:pw@example.com/").unwrap_err().contains("user name or password"));
    }
}

#[cfg(test)]
mod sealed_extract_tests {
    /// A fetched page is untrusted: the extraction fallback must start `claude` with no tools, none of
    /// the person's MCP servers and no file reads, the same flags as `claude_think`.
    #[test]
    fn the_extraction_fallback_starts_claude_sealed() {
        let words = super::extract_words();
        let at = |w: &str| words.iter().position(|x| x == w);
        let tools = at("--tools").expect("--tools is passed");
        assert_eq!(words[tools + 1], "", "--tools takes the empty list");
        assert!(at("--strict-mcp-config").is_some());
        let settings = at("--settings").expect("--settings is passed");
        assert_eq!(words[settings + 1], crate::claude::CLAUDE_THINK_SETTINGS);
        assert!(at("-p").is_some());
    }
}
