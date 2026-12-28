//! Vision tools — screenshot analysis, image description, smart rename.
//!
//! Uses Ollama's native `/api/chat` endpoint with multimodal `images` field.
//! The screen itself is read by the shell, which asks the person (`screen_read.rs`).

use super::{Tool, ToolContext, ToolRegistry, PermissionLevel, validate_path, validate_write_path};

/// Register vision tools with the Ollama base URL (e.g. "http://192.168.4.35:11434").
pub fn register(reg: &mut ToolRegistry, ollama_base: &crate::ToolServer, model: &str) {
    let base = ollama_base.clone();
    let mdl = model.to_string();
    reg.register(Box::new(AnalyzeScreenTool));
    reg.register(Box::new(DescribeImageTool { ollama_base: base.clone(), model: mdl.clone() }));
    reg.register(Box::new(SmartRenameTool { ollama_base: base, model: mdl }));
}

/// Base64-encode a file using the `base64` CLI tool (avoids Rust crate dep).
fn base64_encode_file(path: &str) -> Result<String, String> {
    let output = std::process::Command::new("base64")
        .args(["-w", "0", path])
        .output()
        .map_err(|e| format!("base64 command failed: {e}"))?;

    if !output.status.success() {
        return Err("base64 encoding failed".to_string());
    }

    String::from_utf8(output.stdout).map_err(|e| format!("Invalid UTF-8 from base64: {e}"))
}

/// Send an image file to Ollama's vision API and get a text response.
fn vision_request(ollama_base: &str, model: &str, prompt: &str, image_path: &str) -> Result<String, String> {
    vision_request_b64(ollama_base, model, prompt, base64_encode_file(image_path)?)
}

/// Send a base64 image to Ollama's vision API and get a text response. The body goes to curl on
/// its stdin, which also keeps a large base64 image clear of argument length limits.
fn vision_request_b64(ollama_base: &str, model: &str, prompt: &str, b64: String) -> Result<String, String> {
    // Build JSON payload for Ollama native /api/chat
    let payload = serde_json::json!({
        "model": model,
        "messages": [{
            "role": "user",
            "content": prompt,
            "images": [b64]
        }],
        "stream": false
    });

    let url = format!("{}/api/chat", ollama_base);
    let output = crate::pipe::post_json(&url, 120, payload.to_string().into_bytes())
        .map_err(|e| format!("curl failed: {e}"))?;

    if !output.status.success() {
        return Err(format!("Ollama vision request failed: {}", String::from_utf8_lossy(&output.stderr)));
    }

    let response: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("Invalid JSON from Ollama: {e}"))?;

    response["message"]["content"]
        .as_str()
        .map(|s| s.to_string())
        .ok_or_else(|| "No content in Ollama response".to_string())
}

// ── analyze_screen ──

pub struct AnalyzeScreenTool;

impl AnalyzeScreenTool {
    /// `execute` with the desk to ask on, which a test points at its own sockets.
    pub(crate) fn run(&self, desk: &crate::app_ui::Desk, args: &serde_json::Value) -> String {
        let question = args.get("question")
            .and_then(|v| v.as_str())
            .unwrap_or("Describe what's currently visible on this screen. Be specific about applications, text, and content you can see.");
        crate::screen_read::analyze(desk, question)
    }
}

impl Tool for AnalyzeScreenTool {
    fn name(&self) -> &'static str { "analyze_screen" }
    fn permission(&self) -> PermissionLevel { PermissionLevel::Safe }
    fn category(&self) -> &'static str { "vision" }

    fn definition(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "function",
            "function": {
                "name": "analyze_screen",
                "description": "Read the text on the whole screen, from the pixels, with the person asked first on every call. This is the LAST resort: it is only as accurate as text read off pixels, and it is stale the moment it is read. Try describe_app first for Yantrik's own apps, then describe_window for other applications (Firefox, LibreOffice, anything GTK or Qt) — both are exact, free and current. Use this for what neither can see: a game, a video, a remote desktop, an app with no accessibility bridge.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "question": {
                            "type": "string",
                            "description": "What to look for or analyze on screen (default: general description)"
                        }
                    }
                }
            }
        })
    }

    fn execute(&self, _ctx: &ToolContext, args: &serde_json::Value) -> String {
        self.run(&crate::app_ui::Desk::session(), args)
    }
}

// ── describe_image ──

pub struct DescribeImageTool {
    ollama_base: crate::ToolServer,
    model: String,
}

impl Tool for DescribeImageTool {
    fn name(&self) -> &'static str { "describe_image" }
    fn permission(&self) -> PermissionLevel { PermissionLevel::Safe }
    fn category(&self) -> &'static str { "vision" }

    fn definition(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "function",
            "function": {
                "name": "describe_image",
                "description": "Describe contents of an image file with AI",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {
                            "type": "string",
                            "description": "Absolute path to the image file"
                        }
                    },
                    "required": ["path"]
                }
            }
        })
    }

    fn execute(&self, _ctx: &ToolContext, args: &serde_json::Value) -> String {
        let path = match args.get("path").and_then(|v| v.as_str()) {
            Some(p) => p,
            None => return "Error: path parameter required".to_string(),
        };
        // The same rule as every file tool: the picture goes to a model, and a path anywhere the
        // person can read was a screenshot of their desktop, or ~/.ssh, with no check at all
        // (security review of #828, finding 1).
        let path = match validate_path(path) {
            Ok(p) => p,
            Err(e) => return format!("Error: {e}"),
        };

        if !std::path::Path::new(&path).exists() {
            return format!("File not found: {path}");
        }

        // Limit file size to 20MB
        if let Ok(meta) = std::fs::metadata(&path) {
            if meta.len() > 20 * 1024 * 1024 {
                return "Error: image file too large (max 20MB)".to_string();
            }
        }

        let prompt = "Describe this image in detail. Include: main subject, colors, composition, text visible, and overall mood or context.";

        let base = match self.ollama_base.checked(&self.model) {
            Ok(base) => base,
            Err(why) => return why,
        };
        match vision_request(base, &self.model, prompt, &path) {
            Ok(description) => description,
            Err(e) => format!("Vision analysis failed: {e}"),
        }
    }
}

// ── smart_rename ──

pub struct SmartRenameTool {
    ollama_base: crate::ToolServer,
    model: String,
}

impl Tool for SmartRenameTool {
    fn name(&self) -> &'static str { "smart_rename" }
    fn permission(&self) -> PermissionLevel { PermissionLevel::Standard }
    fn category(&self) -> &'static str { "vision" }

    fn definition(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "function",
            "function": {
                "name": "smart_rename",
                "description": "Analyze an image and rename the file based on its content",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {
                            "type": "string",
                            "description": "Absolute path to the image file to rename"
                        }
                    },
                    "required": ["path"]
                }
            }
        })
    }

    fn execute(&self, _ctx: &ToolContext, args: &serde_json::Value) -> String {
        // Read by a model and then renamed: both ends under the file tools' rule, as for
        // describe_image.
        let path = match args.get("path").and_then(|v| v.as_str()) {
            Some(p) => match validate_write_path(p) {
                Ok(p) => p,
                Err(e) => return format!("Error: {e}"),
            },
            None => return "Error: path parameter required".to_string(),
        };

        let file_path = std::path::Path::new(&path);
        if !file_path.exists() {
            return format!("File not found: {path}");
        }

        let ext = file_path.extension()
            .and_then(|e| e.to_str())
            .unwrap_or("png")
            .to_lowercase();

        if let Ok(meta) = std::fs::metadata(&path) {
            if meta.len() > 20 * 1024 * 1024 {
                return "Error: image file too large (max 20MB)".to_string();
            }
        }

        let prompt = "Generate a short, descriptive filename for this image. Rules: use kebab-case (hyphens), max 5 words, no file extension, be specific about content. Reply with ONLY the filename, nothing else.";

        let base = match self.ollama_base.checked(&self.model) {
            Ok(base) => base,
            Err(why) => return why,
        };
        let new_name = match vision_request(base, &self.model, prompt, &path) {
            Ok(name) => name.trim().to_lowercase()
                .replace(' ', "-")
                .replace('_', "-")
                .chars()
                .filter(|c| c.is_alphanumeric() || *c == '-')
                .collect::<String>(),
            Err(e) => return format!("Vision analysis failed: {e}"),
        };

        if new_name.is_empty() {
            return "Error: vision model returned empty filename".to_string();
        }

        // A rename stays beside the file; there is no sensible elsewhere, least of all /tmp.
        let Some(parent) = file_path.parent() else {
            return format!("Error: cannot rename {}", file_path.display());
        };
        let new_path = parent.join(format!("{new_name}.{ext}"));
        if let Err(e) = validate_write_path(&new_path.to_string_lossy()) {
            return format!("Error: {e}");
        }

        if new_path.exists() {
            return format!("Target already exists: {}", new_path.display());
        }

        match std::fs::rename(&path, &new_path) {
            Ok(()) => format!(
                "Renamed: {} → {}",
                file_path.file_name().unwrap_or_default().to_string_lossy(),
                new_path.file_name().unwrap_or_default().to_string_lossy()
            ),
            Err(e) => format!("Rename failed: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(tool: &dyn Tool, args: serde_json::Value) -> String {
        let db = yantrikdb_core::YantrikDB::new(":memory:", 384).expect("in-memory database");
        let ctx = ToolContext {
            db: &db,
            max_permission: PermissionLevel::Dangerous,
            registry_metadata: None,
            task_manager: None,
            incognito: true,
            agent_spawner: None,
        };
        tool.execute(&ctx, &args)
    }

    /// Security review of #828, finding 1: the picture goes to a model, so a saved screenshot of
    /// the person's desktop, or anything outside the home, is refused before anything is read.
    /// The model's address leads nowhere: a refusal that came after a request would fail
    /// differently.
    #[test]
    fn a_picture_a_tool_may_not_read_is_never_sent_to_the_model() {
        let describe = DescribeImageTool { ollama_base: Default::default(), model: "none".into() };
        let rename = SmartRenameTool { ollama_base: Default::default(), model: "none".into() };
        for path in [
            "~/Pictures/Screenshots/Screenshot 2026-10-15 at 14.32.07.png",
            "~/Videos/Recordings/Recording 2026-10-15 at 14.32.07.mp4",
            "~/.ssh/id_ed25519",
            "/etc/hostname",
        ] {
            for tool in [&describe as &dyn Tool, &rename] {
                let said = run(tool, serde_json::json!({ "path": path }));
                assert!(said.starts_with("Error:"), "{} {path}: {said}", tool.name());
            }
        }
    }
}
