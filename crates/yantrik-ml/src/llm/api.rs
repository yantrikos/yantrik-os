//! API-based LLM backend â€” sends requests to OpenAI-compatible HTTP endpoints.
//!
//! Supports both OpenAI `/v1/chat/completions` and Ollama native `/api/chat`.
//! Auto-detects Ollama by URL pattern and uses native endpoint for proper
//! thinking mode control.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read as _};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use anyhow::{Context, Result};

use crate::chat_template;
use crate::chat_templates;
use crate::capability::{ModelFamily, ModelTier};
use crate::llm::strip_think_tags;
use crate::thinking::{sends_chat_template_thinking, ThoughtWithoutAnswer};
use crate::traits::LLMBackend;
mod tool_text;
#[cfg(test)]
mod gateway_tests;
#[cfg(test)]
mod quiet_tests;

use crate::types::{ApiToolCall, ApiToolCallFunction, ChatMessage, GenerationConfig, LLMResponse, ToolCall};

/// OpenAI-compatible API LLM backend with Ollama native support.
pub struct ApiLLM {
    base_url: String,
    api_key: Option<String>,
    model: String,
    /// True when talking to Ollama â€” use native /api/chat for think control.
    is_ollama: bool,
    /// Model family for family-aware template selection.
    family: ModelFamily,
    /// Capability tier, decides full-JSON vs compact tool definitions.
    tier: ModelTier,
    /// Whether requests carry `chat_template_kwargs: {"enable_thinking": false}`: set for a
    /// Qwen3 on a server the person runs ([`ApiLLM::for_provider`]), and cleared for good the
    /// first time that server refuses the field, so it is asked about once and not every turn.
    thinking_switch: AtomicBool,
    /// Set when the person removes the provider this backend talks to ([`ApiLLM::with_cut`]):
    /// no request is sent after it, and a reply being read is closed at its next line.
    cut: Option<Arc<super::cut_flag::CutFlag>>,
    /// Told it is Yantrik models ([`ApiLLM::for_gateway`]): tools go in the `tools` field.
    gateway: bool,
    /// No word of an error's body is logged or put into an error ([`ApiLLM::quiet_about_bodies`]).
    quiet: bool,
    /// The call may be sent only to a model at home ([`ApiLLM::home_only`]).
    home_only: bool,
}

/// A guess at whether a URL is an Ollama, for callers that were not told.
///
/// It matters because the two paths are not equivalent: Ollama's native `/api/chat` carries the
/// `think` control, and the OpenAI-compatible `/v1` path silently discards it. Getting this wrong
/// is not an error, it is a slower answer â€” measured on the sibling project at 188s against 86s
/// for the same prompt, a 2.2x penalty with no log line to explain it.
///
/// The old rule was `base_url.contains(":11434")`, which is wrong for the deployment we actually
/// recommend. A TLS gateway in front of Ollama â€” `https://aig.mycluster.cyou` â€” is better
/// transport than a plaintext LAN port, and it has no `:11434` in it, so following the advice
/// turned off the fast path. The documented best practice defeated the detection.
///
/// So: still a heuristic, now a wider one, and no longer the only way to answer the question.
/// [`ApiLLM::with_flavor`] exists because a guess should never be the only option when the
/// operator knows.
fn looks_like_ollama(base_url: &str) -> bool {
    let url = base_url.to_ascii_lowercase();
    url.contains(":11434") || url.contains("ollama")
}

impl ApiLLM {
    pub fn new(base_url: impl Into<String>, api_key: Option<String>, model: impl Into<String>) -> Self {
        let base_url: String = base_url.into();
        let is_ollama = looks_like_ollama(&base_url);
        Self::with_flavor(base_url, api_key, model, is_ollama)
    }

    /// Build one that is *told* what it is talking to, rather than guessing.
    ///
    /// Use this whenever the answer is known. The guess below is only a default for callers that
    /// have nothing better, and it is wrong for exactly the deployment we recommend.
    pub fn with_flavor(
        base_url: impl Into<String>,
        api_key: Option<String>,
        model: impl Into<String>,
        is_ollama: bool,
    ) -> Self {
        let base_url: String = base_url.into();
        let model: String = model.into();
        let family = ModelFamily::from_model_name(&model);
        let tier = ModelTier::from_model_name(&model);
        Self {
            base_url,
            api_key,
            is_ollama,
            family,
            tier,
            model,
            thinking_switch: AtomicBool::new(false),
            cut: None,
            gateway: false,
            quiet: false,
            home_only: false,
        }
    }

    /// Stop this backend when `cut` is set: a request not yet sent is not sent, and a reply being
    /// streamed is closed (the socket with it) at its next line, with [`crate::Stopped`]. A cut
    /// also shuts the sockets of the calls in flight, so one waiting for the server's first byte or
    /// for the rest of a body is released at once. A call that is not streamed is read as a stream
    /// and dropped, so it is closed at its next line too.
    pub fn with_cut(mut self, cut: Arc<super::cut_flag::CutFlag>) -> Self {
        self.cut = Some(cut);
        self
    }

    /// [`crate::Stopped`] once the cut flag is set.
    fn check_cut(&self) -> Result<()> {
        match &self.cut {
            Some(cut) if cut.is_cut() => Err(crate::Stopped.into()),
            _ => Ok(()),
        }
    }

    /// `err` as it is, or [`crate::Stopped`] when the cut is what ended the call: a socket shut
    /// by a cut surfaces as an I/O error or a clean end, and neither is the provider's answer.
    fn stopped_or(&self, err: anyhow::Error) -> anyhow::Error {
        match self.check_cut() {
            Err(stopped) => stopped,
            Ok(()) => err,
        }
    }

    /// An answer is thrown away when the cut came while the call ran.
    fn unless_cut(&self, answer: Result<LLMResponse>) -> Result<LLMResponse> {
        self.check_cut()?;
        answer
    }

    /// One agent for every request: a status other than 200 is read by the caller, and, when this
    /// backend can be cut, its sockets are the cut's to close.
    fn agent(&self) -> ureq::Agent {
        let config = ureq::config::Config::builder()
            .timeout_resolve(Some(std::time::Duration::from_secs(2)))
            .timeout_connect(Some(std::time::Duration::from_secs(3)))
            .timeout_global(Some(std::time::Duration::from_secs(300)))
            .http_status_as_error(false)
            .build();
        match &self.cut {
            Some(cut) => super::cut_connector::agent(config, cut),
            None => ureq::Agent::new_with_config(config),
        }
    }

    /// Say which kind of provider this is (`custom`, `llamacpp`, `groq`, â€¦), so the request can
    /// carry the switches that provider's servers read. Without it nothing provider-specific is
    /// sent, which is the safe default for a hosted service.
    pub fn for_provider(self, provider_type: &str) -> Self {
        let switch = sends_chat_template_thinking(provider_type, &self.model);
        self.thinking_switch.store(switch, Ordering::Relaxed);
        self
    }

    /// Say this is Yantrik models, the gateway: an OpenAI-compatible API whose models take
    /// `tools` whatever the name sent, which is the placeholder `picked` and says nothing.
    pub fn for_gateway(mut self) -> Self {
        self.gateway = true;
        self
    }

    /// Say what is asked is a person's mail: an error's body (a server may send its input back) is
    /// neither logged nor kept. Only the status and the sizes are logged, and the error holds the status
    /// alone.
    pub fn quiet_about_bodies(mut self) -> Self {
        self.quiet = true;
        self
    }

    /// Ask the gateway to send this to the model it names, and only if that is at home
    /// ([`crate::asked::HOME_ONLY_HEADER`]).
    pub fn home_only(mut self) -> Self {
        self.home_only = true;
        self
    }

    /// Get the model name/identifier for capability profiling.
    pub fn model_name(&self) -> &str {
        &self.model
    }

    /// Get the family-aware chat template for this model.
    fn template(&self) -> Box<dyn chat_templates::ChatTemplate> {
        chat_templates::template_for_family(self.family)
    }

    /// Serialize a ChatMessage to JSON, including tool_calls/tool_call_id/name when present.
    fn serialize_message(m: &ChatMessage, ollama_compat: bool) -> serde_json::Value {
        let mut msg = serde_json::json!({ "role": m.role });

        // Content can be null for assistant messages that only have tool_calls
        if m.role == "assistant" && m.content.is_empty() && m.tool_calls.is_some() {
            msg["content"] = serde_json::Value::Null;
        } else {
            msg["content"] = serde_json::json!(m.content);
        }

        if let Some(ref calls) = m.tool_calls {
            if ollama_compat {
                // Ollama expects arguments as JSON objects, not strings
                let fixed: Vec<serde_json::Value> = calls.iter().map(|tc| {
                    let args = serde_json::from_str::<serde_json::Value>(&tc.function.arguments)
                        .unwrap_or(serde_json::json!({}));
                    serde_json::json!({
                        "id": tc.id,
                        "function": { "name": tc.function.name, "arguments": args }
                    })
                }).collect();
                msg["tool_calls"] = serde_json::json!(fixed);
            } else {
                msg["tool_calls"] = serde_json::json!(calls);
            }
        }
        if let Some(ref id) = m.tool_call_id {
            msg["tool_call_id"] = serde_json::json!(id);
        }
        if let Some(ref name) = m.name {
            msg["name"] = serde_json::json!(name);
        }

        msg
    }

    // â”€â”€ Ollama native API (/api/chat) â”€â”€

    /// Build request body for Ollama native /api/chat endpoint.
    fn build_ollama_body(
        &self,
        messages: &[ChatMessage],
        config: &GenerationConfig,
        tools: Option<&[serde_json::Value]>,
        stream: bool,
    ) -> serde_json::Value {
        let msgs: Vec<serde_json::Value> = messages
            .iter()
            .map(|m| Self::serialize_message(m, true))
            .collect();

        let mut options = serde_json::json!({
            "temperature": config.temperature,
            "num_predict": config.max_tokens,
            "num_ctx": config.max_context.unwrap_or(4096),
        });

        if let Some(p) = config.top_p {
            options["top_p"] = serde_json::json!(p);
        }
        if config.repeat_penalty != 1.0 {
            options["repeat_penalty"] = serde_json::json!(config.repeat_penalty);
        }
        if !config.stop.is_empty() {
            options["stop"] = serde_json::json!(config.stop);
        }

        let mut body = serde_json::json!({
            "model": self.model,
            "messages": msgs,
            "stream": stream,
            "keep_alive": -1,
            "options": options,
        });

        // Disable thinking mode for families that need it (Qwen, Nemotron, etc.)
        if self.template().disable_thinking() {
            body["think"] = serde_json::json!(false);
        }

        if let Some(tools) = tools {
            if !tools.is_empty() {
                body["tools"] = serde_json::json!(tools);
            }
        }

        body
    }

    /// Get Ollama base URL (strip /v1 suffix if present).
    fn ollama_base_url(&self) -> String {
        let base = self.base_url.trim_end_matches('/');
        base.trim_end_matches("/v1").to_string()
    }

    fn send_ollama_request(&self, body: &serde_json::Value) -> Result<ureq::Body> {
        self.check_cut()?;
        let url = format!("{}/api/chat", self.ollama_base_url());
        let body_str = serde_json::to_string(body)?;

        let tool_count = body.get("tools").and_then(|t| t.as_array()).map(|a| a.len()).unwrap_or(0);
        tracing::debug!(body_bytes = body_str.len(), tools = tool_count, url = %yantrik_shown_address::address_of(&url), "Ollama request");

        let agent = self.agent();

        let resp = agent.post(&url)
            .header("Content-Type", "application/json")
            .send(body_str.as_bytes())
            .map_err(crate::refusal::unanswered)
            .map_err(|e| self.stopped_or(e))
            .map_err(|e| {
                tracing::error!(error = %e, body_bytes = body_str.len(), tools = tool_count, "Ollama API request failed");
                e
            })
            .context("Ollama API request failed")?;

        let status = resp.status();
        if status != 200 {
            let err_body = resp.into_body().read_to_string().unwrap_or_default();
            if self.quiet {
                tracing::error!(status = status.as_u16(), body_bytes = body_str.len(), error_bytes = err_body.len(), "Ollama API returned error (its body is not logged)");
                anyhow::bail!("Ollama API request failed: http status: {}", status.as_u16());
            }
            let preview = &err_body[..err_body.len().min(1000)];
            tracing::error!(
                status = status.as_u16(),
                body_bytes = body_str.len(),
                tools = tool_count,
                error_response = %preview,
                "Ollama API returned error"
            );
            anyhow::bail!("Ollama API request failed: http status: {}", status.as_u16());
        }

        Ok(resp.into_body())
    }

    /// Non-streaming Ollama chat.
    fn ollama_chat(
        &self,
        messages: &[ChatMessage],
        config: &GenerationConfig,
        tools: Option<&[serde_json::Value]>,
    ) -> Result<LLMResponse> {
        // Text-injection: for non-Ollama backends OR when Ollama's native template
        // can't handle the tool count (e.g. Nemotron with >12 tools).
        let tool_count = tools.map(|t| t.len()).unwrap_or(0);
        let force_text = self.use_text_injection_tools()
            || self.needs_text_injection_for_tool_count(tool_count);
        let patched_messages;
        let (final_messages, final_tools) = if force_text {
            if let Some(tools) = tools.filter(|t| !t.is_empty()) {
                if self.needs_text_injection_for_tool_count(tool_count) {
                    tracing::info!(
                        tool_count, max = Self::MAX_OLLAMA_NEMOTRON_NATIVE_TOOLS,
                        "Nemotron: too many tools for native, falling back to text-injection"
                    );
                }
                patched_messages = self.inject_tools_into_messages(messages, tools);
                (patched_messages.as_slice(), None)
            } else {
                (messages, None)
            }
        } else {
            (messages, tools)
        };
        let body = self.build_ollama_body(final_messages, config, final_tools, false);
        let mut resp_body = self.send_ollama_request(&body)?;

        let json: serde_json::Value = resp_body.read_json()?;

        let message = &json["message"];
        let raw_text = message["content"].as_str().unwrap_or("").to_string();
        let text = strip_think_tags(&raw_text);

        let eval_count = json["eval_count"].as_u64().unwrap_or(0) as usize;
        let prompt_eval_count = json["prompt_eval_count"].as_u64().unwrap_or(0) as usize;

        // Parse tool calls (Ollama uses same format as OpenAI)
        let api_tool_calls = Self::parse_api_tool_calls(message);
        let tool_calls = if !api_tool_calls.is_empty() {
            api_tool_calls.iter().filter_map(ToolCall::from_api).collect()
        } else {
            self.template().parse_tool_calls(&text)
        };

        Ok(LLMResponse {
            text,
            prompt_tokens: prompt_eval_count,
            completion_tokens: eval_count,
            tool_calls,
            api_tool_calls,
            stop_reason: if json["done"].as_bool() == Some(true) { "stop".to_string() } else { "length".to_string() },
        })
    }

    /// Streaming Ollama chat (newline-delimited JSON, not SSE).
    fn ollama_chat_streaming(
        &self,
        messages: &[ChatMessage],
        config: &GenerationConfig,
        tools: Option<&[serde_json::Value]>,
        on_token: &mut dyn FnMut(&str),
    ) -> Result<LLMResponse> {
        // Text-injection: for non-Ollama backends OR when Ollama's native template
        // can't handle the tool count (e.g. Nemotron with >12 tools).
        let tool_count = tools.map(|t| t.len()).unwrap_or(0);
        let force_text = self.use_text_injection_tools()
            || self.needs_text_injection_for_tool_count(tool_count);
        let patched_messages;
        let (final_messages, final_tools) = if force_text {
            if let Some(tools) = tools.filter(|t| !t.is_empty()) {
                if self.needs_text_injection_for_tool_count(tool_count) {
                    tracing::info!(
                        tool_count, max = Self::MAX_OLLAMA_NEMOTRON_NATIVE_TOOLS,
                        "Nemotron: too many tools for native, falling back to text-injection"
                    );
                }
                patched_messages = self.inject_tools_into_messages(messages, tools);
                (patched_messages.as_slice(), None)
            } else {
                (messages, None)
            }
        } else {
            (messages, tools)
        };
        let body = self.build_ollama_body(final_messages, config, final_tools, true);
        let resp_body = self.send_ollama_request(&body)?;

        let reader = BufReader::new(resp_body.into_reader());

        let mut full_text = String::new();
        let mut stop_reason = "stop".to_string();
        let mut eval_count = 0usize;
        let mut api_tool_calls = Vec::new();
        let mut in_think = false;
        let mut think_buf = String::new();

        for line_result in reader.lines() {
            self.check_cut()?;
            let line: String = line_result.context("reading Ollama stream line")?;
            if line.trim().is_empty() {
                continue;
            }

            let chunk: serde_json::Value = match serde_json::from_str(&line) {
                Ok(v) => v,
                Err(_) => continue,
            };

            // Extract content token with think-tag filtering
            if let Some(content) = chunk["message"]["content"].as_str() {
                if !content.is_empty() {
                    if in_think {
                        think_buf.push_str(content);
                        if think_buf.contains("</think>") {
                            // Thinking block complete â€” discard it, emit any text after </think>
                            if let Some(after) = think_buf.split("</think>").last() {
                                let after = after.trim_start();
                                if !after.is_empty() {
                                    on_token(after);
                                    full_text.push_str(after);
                                }
                            }
                            in_think = false;
                            think_buf.clear();
                        }
                    } else if content.contains("<think>") {
                        // Start of think block â€” buffer any partial content after <think>
                        if let Some(before) = content.split("<think>").next() {
                            if !before.is_empty() {
                                on_token(before);
                                full_text.push_str(before);
                            }
                        }
                        let after_tag = content.splitn(2, "<think>").nth(1).unwrap_or("");
                        think_buf.push_str(after_tag);
                        if think_buf.contains("</think>") {
                            if let Some(after) = think_buf.split("</think>").last() {
                                let after = after.trim_start();
                                if !after.is_empty() {
                                    on_token(after);
                                    full_text.push_str(after);
                                }
                            }
                            think_buf.clear();
                        } else {
                            in_think = true;
                        }
                    } else {
                        on_token(content);
                        full_text.push_str(content);
                    }
                }
            }

            // Tool calls â€” Ollama sends them in a done:false chunk, not the final one
            let tc = Self::parse_api_tool_calls(&chunk["message"]);
            if !tc.is_empty() {
                api_tool_calls = tc;
            }

            if chunk["done"].as_bool() == Some(true) {
                eval_count = chunk["eval_count"].as_u64().unwrap_or(0) as usize;
                if chunk["done_reason"].as_str() == Some("length") {
                    stop_reason = "length".to_string();
                }
            }
        }

        // Final safety: strip any remaining think tags from assembled text
        let full_text = strip_think_tags(&full_text);

        let tool_calls = if !api_tool_calls.is_empty() {
            api_tool_calls.iter().filter_map(ToolCall::from_api).collect()
        } else {
            self.template().parse_tool_calls(&full_text)
        };

        Ok(LLMResponse {
            text: full_text,
            prompt_tokens: 0,
            completion_tokens: eval_count,
            tool_calls,
            api_tool_calls,
            stop_reason,
        })
    }

    // â”€â”€ OpenAI-compatible API (/v1/chat/completions) â”€â”€

    fn build_openai_body(
        &self,
        messages: &[ChatMessage],
        config: &GenerationConfig,
        tools: Option<&[serde_json::Value]>,
        stream: bool,
    ) -> serde_json::Value {
        // For local models on non-Ollama servers (e.g. llama-server), inject tools
        // into the system prompt instead of passing them via the API tools field.
        let use_text_injection = self.use_text_injection_tools();
        let patched_messages;
        let (final_messages, final_tools) = if use_text_injection {
            if let Some(tools) = tools.filter(|t| !t.is_empty()) {
                patched_messages = self.inject_tools_into_messages(messages, tools);
                tracing::debug!(
                    tool_count = tools.len(),
                    "Text-injecting tools into system prompt for non-Ollama endpoint"
                );
                (patched_messages.as_slice(), None)
            } else {
                (messages, None)
            }
        } else {
            (messages, tools)
        };

        let msgs: Vec<serde_json::Value> = final_messages
            .iter()
            .map(|m| Self::serialize_message(m, false))
            .collect();

        let mut body = serde_json::json!({
            "model": self.model,
            "messages": msgs,
            "max_tokens": config.max_tokens,
            "temperature": config.temperature,
            "stream": stream,
        });

        if let Some(p) = config.top_p {
            body["top_p"] = serde_json::json!(p);
        }

        if !config.stop.is_empty() {
            body["stop"] = serde_json::json!(config.stop);
        }

        if config.repeat_penalty != 1.0 {
            body["frequency_penalty"] = serde_json::json!((config.repeat_penalty - 1.0).clamp(-2.0, 2.0));
        }

        // Disable thinking mode for families that need it (Qwen, Nemotron, etc.)
        if self.template().disable_thinking() {
            body["think"] = serde_json::json!(false);
        }
        // `think` is Ollama's word and the servers on this path do not read it. A Qwen3 template
        // behind llama.cpp, vLLM, LM Studio or LocalAI reads this instead; without it the thinking
        // can use up the whole `max_tokens` before any answer (VM 542, 13 Oct 2026).
        if self.thinking_switch.load(Ordering::Relaxed) {
            body["chat_template_kwargs"] = serde_json::json!({ "enable_thinking": false });
        }

        if let Some(tools) = final_tools {
            if !tools.is_empty() {
                body["tools"] = serde_json::json!(tools);
            }
        }

        // What this provider takes: nothing the model refused, and on Anthropic's endpoint no
        // sampling value nobody chose (crate::refusal, VM 542 16 Oct 2026).
        crate::refusal::prepare(&self.base_url, &self.model, config, &mut body);
        body
    }

    /// The chat-completions body a turn with `config` sends, for a caller that sends it itself:
    /// the first run's key test, so that a key that passes is a key a real turn works with.
    pub fn chat_completions_body(&self, messages: &[ChatMessage], config: &GenerationConfig, stream: bool) -> serde_json::Value {
        self.build_openai_body(messages, config, None, stream)
    }

    fn openai_endpoint_url(&self) -> String {
        format!("{}/chat/completions", self.base_url.trim_end_matches('/'))
    }

    /// Send `body`, dropping what the server refuses: a sampling parameter the model will not take
    /// ([`crate::refusal::send_dropping_refused`]), or the thinking switch.
    ///
    /// A server that does not know `chat_template_kwargs` may answer 400 rather than ignore it.
    /// The switch is then dropped for this backend's life, so the next turn does not pay for
    /// the refusal again. Any other refusal is [`crate::ProviderRefused`], in the provider's words.
    fn send_openai_request(&self, body: &serde_json::Value) -> Result<ureq::Body> {
        let send = |b: &serde_json::Value| {
            crate::refusal::send_dropping_refused(&self.base_url, &self.model, b, |b| self.post_openai(b))
        };
        let refusal = match send(body)? {
            Ok(resp) => return Ok(resp),
            Err((400, _)) if body.get("chat_template_kwargs").is_some() => {
                tracing::warn!(
                    model = %self.model,
                    "the server refused chat_template_kwargs (400); asking once more without it"
                );
                self.thinking_switch.store(false, Ordering::Relaxed);
                let mut without = body.clone();
                if let Some(fields) = without.as_object_mut() {
                    fields.remove("chat_template_kwargs");
                }
                match send(&without)? {
                    Ok(resp) => return Ok(resp),
                    Err(refusal) => refusal,
                }
            }
            Err(refusal) => refusal,
        };
        let (status, text) = refusal;
        if self.quiet {
            anyhow::bail!("API request failed: http status: {status}");
        }
        match crate::asked::kept(status, &text).map(anyhow::Error::from).or_else(|| crate::ProviderRefused::of(status, &self.base_url, &text, self.api_key.as_deref()).map(Into::into)) {
            Some(refused) => Err(refused),
            None => anyhow::bail!("API request failed: http status: {status}"),
        }
    }

    /// One POST to the chat endpoint: the body to read on a 200, else the status and what the
    /// server said (logged here, where it is still at hand).
    fn post_openai(&self, body: &serde_json::Value) -> Result<std::result::Result<ureq::Body, (u16, String)>> {
        self.check_cut()?;
        let url = self.openai_endpoint_url();
        let body_str = serde_json::to_string(body)?;

        let agent = self.agent();

        let mut req = crate::asked::stamp(agent.post(&url)
            .header("Content-Type", "application/json"), self.gateway);
        if self.home_only && self.gateway {
            req = req.header(crate::asked::HOME_ONLY_HEADER, crate::asked::HOME_ONLY);
        }

        if let Some(ref key) = self.api_key {
            req = req.header("Authorization", &format!("Bearer {key}"));
        }

        let resp = req
            .send(body_str.as_bytes())
            .map_err(crate::refusal::unanswered)
            .map_err(|e| self.stopped_or(e))
            .context("API request failed")?;

        let status = resp.status();
        if status != 200 {
            let err_body = resp.into_body().read_to_string().unwrap_or_default();
            if self.quiet {
                tracing::error!(status = status.as_u16(), body_bytes = body_str.len(), error_bytes = err_body.len(), "OpenAI-compatible API returned error (its body is not logged)");
                return Ok(Err((status.as_u16(), err_body)));
            }
            let preview = crate::refusal::excerpt(&err_body, self.api_key.as_deref());
            tracing::error!(
                status = status.as_u16(),
                body_bytes = body_str.len(),
                error_response = %preview,
                "OpenAI-compatible API returned error"
            );
            return Ok(Err((status.as_u16(), err_body)));
        }

        Ok(Ok(resp.into_body()))
    }

    /// Parse native tool_calls from the response JSON.
    fn parse_api_tool_calls(message: &serde_json::Value) -> Vec<ApiToolCall> {
        let Some(calls) = message["tool_calls"].as_array() else {
            return Vec::new();
        };

        calls
            .iter()
            .filter_map(|tc| {
                let id = tc["id"].as_str()?.to_string();
                let call_type = tc["type"].as_str().unwrap_or("function").to_string();
                let name = tc["function"]["name"].as_str()?.to_string();
                // Ollama native returns arguments as JSON object; OpenAI returns as string
                let arguments = match &tc["function"]["arguments"] {
                    v if v.is_string() => v.as_str().unwrap().to_string(),
                    v if v.is_object() || v.is_array() => serde_json::to_string(v).unwrap_or_else(|_| "{}".to_string()),
                    _ => "{}".to_string(),
                };
                Some(ApiToolCall {
                    id,
                    call_type,
                    function: ApiToolCallFunction { name, arguments },
                })
            })
            .collect()
    }

    /// Read a whole (non-streamed) OpenAI-style reply.
    fn read_openai_reply(&self, json: &serde_json::Value) -> Result<LLMResponse> {
        let message = &json["choices"][0]["message"];

        let text = strip_think_tags(
            message["content"].as_str().unwrap_or("")
        );

        let prompt_tokens = json["usage"]["prompt_tokens"]
            .as_u64()
            .unwrap_or(0) as usize;
        let completion_tokens = json["usage"]["completion_tokens"]
            .as_u64()
            .unwrap_or(0) as usize;

        let stop_reason = json["choices"][0]["finish_reason"]
            .as_str()
            .unwrap_or("stop")
            .to_string();

        let api_tool_calls = Self::parse_api_tool_calls(message);
        let reasoning_chars = REASONING_FIELDS
            .iter()
            .filter_map(|k| message[*k].as_str())
            .map(|r| r.chars().count())
            .sum();
        no_answer_after_thinking(&text, &api_tool_calls, reasoning_chars, &stop_reason, self.quiet)?;
        warn_unreadable_calls(&api_tool_calls, self.quiet);

        let tool_calls = if !api_tool_calls.is_empty() {
            api_tool_calls
                .iter()
                .filter_map(ToolCall::from_api)
                .collect()
        } else {
            self.template().parse_tool_calls(&text)
        };

        Ok(LLMResponse {
            text,
            prompt_tokens,
            completion_tokens,
            tool_calls,
            api_tool_calls,
            stop_reason,
        })
    }

    /// Read an OpenAI-style server-sent-event stream, passing the answer's words to `on_token`.
    ///
    /// Thinking is never shown, wherever it arrives: inline in `<think>` tags, or (llama.cpp,
    /// vLLM, LM Studio) in `delta.reasoning_content` beside the answer. It is counted, so a stream
    /// that was all thinking ends as [`ThoughtWithoutAnswer`] and not as an empty answer.
    fn read_openai_stream(
        &self,
        reader: impl BufRead,
        on_token: &mut dyn FnMut(&str),
    ) -> Result<LLMResponse> {
        let mut full_text = String::new();
        let mut stop_reason = "stop".to_string();
        let mut in_think = false;
        let mut think_buf = String::new();
        let mut reasoning_chars = 0usize;

        let mut tc_ids: HashMap<usize, String> = HashMap::new();
        let mut tc_names: HashMap<usize, String> = HashMap::new();
        let mut tc_args: HashMap<usize, String> = HashMap::new();

        for line_result in reader.lines() {
            self.check_cut()?;
            let line: String = line_result.context("reading SSE line")?;

            let data = if let Some(stripped) = line.strip_prefix("data: ") {
                stripped
            } else {
                continue;
            };

            if data == "[DONE]" {
                break;
            }

            let chunk: serde_json::Value = match serde_json::from_str(data) {
                Ok(v) => v,
                Err(_) => continue,
            };

            // The server's own failure, sent as an event after its 200 (crate::stream_error).
            if let Some(error) = chunk.get("error").filter(|e| !e.is_null()) {
                // A quiet call keeps none of the server's words: they can quote what it was sent.
                let failure = if self.quiet {
                    crate::stream_error::StreamError { message: "its words are not kept".to_string() }
                } else {
                    crate::stream_error::StreamError::of(error)
                };
                return Err(failure.into());
            }

            let delta = &chunk["choices"][0]["delta"];

            for field in REASONING_FIELDS {
                if let Some(r) = delta[field].as_str() {
                    reasoning_chars += r.chars().count();
                }
            }

            if let Some(content) = delta["content"].as_str() {
                if in_think {
                    think_buf.push_str(content);
                    if think_buf.contains("</think>") {
                        reasoning_chars += think_buf.split("</think>").next().unwrap_or("").chars().count();
                        if let Some(after) = think_buf.split("</think>").last() {
                            let after = after.trim_start();
                            if !after.is_empty() {
                                on_token(after);
                                full_text.push_str(after);
                            }
                        }
                        in_think = false;
                        think_buf.clear();
                    }
                } else if content.contains("<think>") {
                    if let Some(before) = content.split("<think>").next() {
                        if !before.is_empty() {
                            on_token(before);
                            full_text.push_str(before);
                        }
                    }
                    let after_tag = content.splitn(2, "<think>").nth(1).unwrap_or("");
                    think_buf.push_str(after_tag);
                    if think_buf.contains("</think>") {
                        reasoning_chars += think_buf.split("</think>").next().unwrap_or("").chars().count();
                        if let Some(after) = think_buf.split("</think>").last() {
                            let after = after.trim_start();
                            if !after.is_empty() {
                                on_token(after);
                                full_text.push_str(after);
                            }
                        }
                        think_buf.clear();
                    } else {
                        in_think = true;
                    }
                } else {
                    on_token(content);
                    full_text.push_str(content);
                }
            }

            if let Some(tool_calls) = delta["tool_calls"].as_array() {
                for tc_delta in tool_calls {
                    let idx = tc_delta["index"].as_u64().unwrap_or(0) as usize;
                    if let Some(id) = tc_delta["id"].as_str() {
                        tc_ids.insert(idx, id.to_string());
                    }
                    if let Some(name) = tc_delta["function"]["name"].as_str() {
                        tc_names.entry(idx).or_default().push_str(name);
                    }
                    match &tc_delta["function"]["arguments"] {
                        serde_json::Value::String(args) => tc_args.entry(idx).or_default().push_str(args),
                        // llama.cpp after its autoparser rewrite sends the arguments as an object,
                        // whole, rather than as a string in pieces (ggml-org/llama.cpp#20198).
                        args @ (serde_json::Value::Object(_) | serde_json::Value::Array(_)) => {
                            tc_args.insert(idx, args.to_string());
                        }
                        _ => {}
                    }
                }
            }

            if let Some(reason) = chunk["choices"][0]["finish_reason"].as_str() {
                stop_reason = reason.to_string();
            }
        }
        // A `<think>` the stream never closed was thinking all the same.
        reasoning_chars += think_buf.chars().count();

        let mut api_tool_calls = Vec::new();
        let max_idx = tc_names.keys().copied().max().unwrap_or(0);
        for idx in 0..=max_idx {
            if let Some(name) = tc_names.get(&idx) {
                let id = tc_ids.get(&idx).cloned().unwrap_or_else(|| format!("call_{idx}"));
                let arguments = tc_args.get(&idx).cloned().unwrap_or_else(|| "{}".to_string());
                api_tool_calls.push(ApiToolCall {
                    id,
                    call_type: "function".to_string(),
                    function: ApiToolCallFunction {
                        name: name.clone(),
                        arguments,
                    },
                });
            }
        }

        let full_text = strip_think_tags(&full_text);
        no_answer_after_thinking(&full_text, &api_tool_calls, reasoning_chars, &stop_reason, self.quiet)?;
        warn_unreadable_calls(&api_tool_calls, self.quiet);
        if reasoning_chars > 0 {
            tracing::debug!(reasoning_chars, finish_reason = %logged_finish(&stop_reason, self.quiet), "the model thought before answering");
        }

        let tool_calls = if !api_tool_calls.is_empty() {
            api_tool_calls
                .iter()
                .filter_map(ToolCall::from_api)
                .collect()
        } else {
            self.template().parse_tool_calls(&full_text)
        };

        Ok(LLMResponse {
            text: full_text,
            prompt_tokens: 0,
            completion_tokens: 0,
            tool_calls,
            api_tool_calls,
            stop_reason,
        })
    }
}

/// Where OpenAI-compatible servers put thinking: `reasoning_content` (llama.cpp, vLLM, LM Studio,
/// DeepSeek) and `reasoning` (newer vLLM and some gateways).
const REASONING_FIELDS: [&str; 2] = ["reasoning_content", "reasoning"];

/// A reply with no answer and no tool call after the model thought is a failure, not an empty
/// answer: an empty answer shows as an empty bubble, and nobody can tell what went wrong.
fn no_answer_after_thinking(
    text: &str,
    tool_calls: &[ApiToolCall],
    reasoning_chars: usize,
    finish_reason: &str,
    quiet: bool,
) -> Result<()> {
    if reasoning_chars == 0 || !text.trim().is_empty() || !tool_calls.is_empty() {
        return Ok(());
    }
    let failure = ThoughtWithoutAnswer { finish_reason: logged_finish(finish_reason, quiet).to_string(), reasoning_chars };
    tracing::warn!(
        finish_reason = %failure.finish_reason,
        reasoning_chars,
        "the model thought but gave no answer"
    );
    Err(failure.into())
}

/// A server's finish reason as it may be logged and put in an error: its own words, but when the call
/// is quiet only the ones the API defines (the field is the server's, and can hold anything).
fn logged_finish(reason: &str, quiet: bool) -> &str {
    match reason {
        _ if !quiet => reason,
        "stop" | "length" | "tool_calls" | "function_call" | "content_filter" | "end_turn" | "max_tokens" => reason,
        _ => "other",
    }
}

/// A native call whose arguments are not JSON drops out of `tool_calls`; until 14 Oct 2026 it
/// did so without a word, and the turn ended as an empty answer nobody could explain.
///
/// A quiet call logs how many, and no name or argument: they are the model's words.
fn warn_unreadable_calls(calls: &[ApiToolCall], quiet: bool) {
    if quiet {
        let unreadable = calls.iter().filter(|c| ToolCall::from_api(c).is_none()).count();
        if unreadable > 0 {
            tracing::warn!(unreadable, "the model's native tool calls have arguments that are not JSON (not logged)");
        }
        return;
    }
    for call in calls.iter().filter(|c| ToolCall::from_api(c).is_none()) {
        let arguments: String = call.function.arguments.chars().take(200).collect();
        tracing::warn!(tool = %call.function.name, %arguments, "the model's native tool call has arguments that are not JSON");
    }
}

impl ApiLLM {
    fn stream_reply(
        &self,
        messages: &[ChatMessage],
        config: &GenerationConfig,
        tools: Option<&[serde_json::Value]>,
        on_token: &mut dyn FnMut(&str),
    ) -> Result<LLMResponse> {
        // Use Ollama native streaming for proper think control
        if self.is_ollama {
            return self.ollama_chat_streaming(messages, config, tools, on_token);
        }

        let body = self.build_openai_body(messages, config, tools, true);
        let resp_body = self.send_openai_request(&body)?;
        self.read_openai_stream(BufReader::new(resp_body.into_reader()), on_token)
    }
}

impl LLMBackend for ApiLLM {
    fn chat(
        &self,
        messages: &[ChatMessage],
        config: &GenerationConfig,
        tools: Option<&[serde_json::Value]>,
    ) -> Result<LLMResponse> {
        // A backend that can be cut reads even a whole answer as a stream: a body read in one go
        // cannot be stopped between its bytes, a stream is dropped at its next line. The stream
        // reader assembles tool calls as the whole-body reader does.
        if self.cut.is_some() {
            return self.chat_streaming(messages, config, tools, &mut |_| {});
        }
        // Use Ollama native API for proper think control
        if self.is_ollama {
            return self.ollama_chat(messages, config, tools);
        }

        let body = self.build_openai_body(messages, config, tools, false);
        let mut resp_body = self.send_openai_request(&body)?;

        let json: serde_json::Value = resp_body.read_json()?;
        self.read_openai_reply(&json)
    }

    fn chat_streaming(
        &self,
        messages: &[ChatMessage],
        config: &GenerationConfig,
        tools: Option<&[serde_json::Value]>,
        on_token: &mut dyn FnMut(&str),
    ) -> Result<LLMResponse> {
        // Sockets opened for this call are the cut's to close until it ends.
        let _open = self.cut.as_ref().map(|cut| cut.scope());
        let answer = self.stream_reply(messages, config, tools, on_token);
        self.unless_cut(answer)
    }

    fn count_tokens(&self, text: &str) -> Result<usize> {
        Ok(text.len() / 4)
    }

    fn backend_name(&self) -> &str {
        "api"
    }

    fn model_id(&self) -> &str {
        &self.model
    }

    fn is_gateway(&self) -> bool {
        self.gateway
    }
}

#[cfg(test)]
mod flavor_tests {
    use super::*;

    #[test]
    fn connection_setup_is_short_but_a_connected_model_can_think() {
        use std::time::Duration;
        let agent = ApiLLM::new("https://provider.invalid", None, "demo").agent();
        let timeouts = agent.config().timeouts();
        assert_eq!(timeouts.resolve, Some(Duration::from_secs(2)));
        assert_eq!(timeouts.connect, Some(Duration::from_secs(3)));
        assert_eq!(timeouts.global, Some(Duration::from_secs(300)));
    }

    #[test]
    fn a_plain_lan_ollama_is_recognised() {
        assert!(looks_like_ollama("http://192.168.4.35:11434/v1"));
        assert!(looks_like_ollama("http://localhost:11434"));
    }

    #[test]
    fn a_tls_gateway_in_front_of_ollama_is_not_recognised_by_url_alone() {
        // The case that motivated `with_flavor`. This gateway *is* an Ollama, and no amount of
        // looking at the URL can establish that â€” the name says nothing about the backend.
        // Documented as a limitation rather than papered over with a longer pattern list, because
        // the next gateway will have a different name again.
        assert!(!looks_like_ollama("https://aig.mycluster.cyou"));

        // Told, rather than guessed:
        let told = ApiLLM::with_flavor("https://aig.mycluster.cyou", None, "qwen3.8:27b", true);
        assert!(told.is_ollama, "an operator who knows must be able to say so");
    }

    #[test]
    fn the_widened_guess_still_catches_the_obvious_names() {
        assert!(looks_like_ollama("https://ollama.com/v1"));
        assert!(looks_like_ollama("http://my-ollama.internal/v1"));
    }

    #[test]
    fn an_openai_compatible_endpoint_is_not_mistaken_for_one() {
        // The other direction matters just as much: claiming Ollama at an endpoint that is not one
        // sends `think` to a server that will reject or ignore it.
        for url in ["https://api.openai.com/v1", "https://api.deepseek.com", "http://localhost:8083/v1"] {
            assert!(!looks_like_ollama(url), "{url} is not an Ollama");
        }
    }
}

#[cfg(test)]
mod thinking_tests {
    //! A Qwen3 behind llama.cpp, as VM 542 met it on 13 Oct 2026. The streams in `testdata/` are
    //! in llama-server's own shape: thinking in `delta.reasoning_content`, the answer in
    //! `delta.content`, the finish reason on a last empty delta.

    use std::io::{BufRead as _, BufReader, Read as _, Write as _};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::thinking::{ThoughtWithoutAnswer, THOUGHT_WITHOUT_ANSWER};

    const MODEL: &str = "qwen3.8-flash-next-unsloth-ud-iq4_xs";
    const THINKS_THEN_ANSWERS: &str = include_str!("testdata/qwen3_thinks_then_answers.sse");
    const THINKS_UNTIL_LENGTH: &str = include_str!("testdata/qwen3_thinks_until_length.sse");
    const NATIVE_TOOL_CALL: &str = include_str!("testdata/qwen3_native_tool_call.sse");
    // As VM 542's server sent it (15 Oct 2026, captured on the wire): a 200, one empty delta,
    // keep-alive comments, then its own error event and [DONE].
    const SERVER_ERROR_MID_STREAM: &str = include_str!("testdata/server_error_mid_stream.sse");

    fn custom_qwen() -> ApiLLM {
        ApiLLM::new("http://127.0.0.1:1/v1", None, MODEL).for_provider("custom")
    }

    fn stream(llm: &ApiLLM, recorded: &str) -> (Result<LLMResponse>, String) {
        let mut shown = String::new();
        let result = llm.read_openai_stream(recorded.as_bytes(), &mut |t| shown.push_str(t));
        (result, shown)
    }

    #[test]
    fn an_error_the_server_sends_inside_the_stream_is_the_replys_failure_and_not_an_empty_answer() {
        let (result, shown) = stream(&custom_qwen(), SERVER_ERROR_MID_STREAM);
        let err = result.expect_err("the server's error is not an empty answer");
        let failure = err.downcast_ref::<crate::StreamError>().expect("the typed failure");
        assert!(failure.message.starts_with("malformed tool call: {"), "{}", failure.message);
        assert!(shown.is_empty(), "nothing was shown before it: {shown:?}");
    }

    #[test]
    fn a_stream_that_thinks_and_then_answers_gives_the_answer() {
        let (result, shown) = stream(&custom_qwen(), THINKS_THEN_ANSWERS);
        let reply = result.expect("an answer");
        assert!(reply.text.contains("I created the Groceries note"), "{}", reply.text);
        assert!(!shown.contains("Okay, the user"), "the thinking is never shown: {shown}");
        assert_eq!(reply.stop_reason, "stop");
    }

    #[test]
    fn a_stream_that_thinks_until_length_is_a_failure_and_not_an_empty_answer() {
        let (result, shown) = stream(&custom_qwen(), THINKS_UNTIL_LENGTH);
        let err = result.expect_err("thinking alone is not an answer");
        let failure = err.downcast_ref::<ThoughtWithoutAnswer>().expect("the typed failure");
        assert_eq!(failure.finish_reason, "length");
        assert!(failure.reasoning_chars > 100, "{failure:?}");
        assert!(shown.is_empty(), "nothing was shown as if it were the answer: {shown:?}");
        assert_eq!(THOUGHT_WITHOUT_ANSWER, "The model thought but gave no answer; try again or choose another model.");
    }

    #[test]
    fn an_unclosed_inline_think_block_is_a_failure_too() {
        let recorded = "data: {\"choices\":[{\"delta\":{\"content\":\"<think>Let me see\"}}]}\n\n\
                        data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}]}\n\ndata: [DONE]\n\n";
        let (result, _) = stream(&custom_qwen(), recorded);
        assert!(result.unwrap_err().downcast_ref::<ThoughtWithoutAnswer>().is_some());
    }

    #[test]
    fn a_reply_that_is_all_reasoning_content_is_a_failure_without_streaming_too() {
        let reply = serde_json::json!({
            "choices": [{"message": {"role": "assistant", "content": "", "reasoning_content": "Okay, the user wantsâ€¦"},
                         "finish_reason": "length"}]
        });
        let err = custom_qwen().read_openai_reply(&reply).unwrap_err();
        assert_eq!(err.downcast_ref::<ThoughtWithoutAnswer>().unwrap().finish_reason, "length");
    }

    #[test]
    fn a_native_call_the_request_did_not_ask_for_is_read_as_a_call() {
        // VM 542, 14 Oct 2026: no `tools` in the request, and the server answered natively.
        let llm = ApiLLM::new("http://127.0.0.1:1/v1", None, MODEL).for_provider("llamacpp");
        let (result, shown) = stream(&llm, NATIVE_TOOL_CALL);
        let reply = result.expect("a call is not a failure");
        assert_eq!(reply.stop_reason, "tool_calls");
        assert!(reply.text.is_empty() && shown.is_empty(), "no words: {shown:?}");
        assert_eq!(reply.tool_calls.len(), 1);
        assert_eq!(reply.tool_calls[0].name, "calculate");
        assert_eq!(reply.tool_calls[0].arguments, serde_json::json!({"expression": "17 * 23"}));
        assert!(!reply.is_unread_tool_call());
    }

    #[test]
    fn arguments_sent_as_an_object_are_read_too() {
        let recorded = "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"type\":\"function\",\
                        \"function\":{\"name\":\"calculate\",\"arguments\":{\"expression\":\"17 * 23\"}}}]}}]}\n\n\
                        data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\ndata: [DONE]\n\n";
        let reply = stream(&custom_qwen(), recorded).0.unwrap();
        assert_eq!(reply.tool_calls[0].arguments, serde_json::json!({"expression": "17 * 23"}));
    }

    #[test]
    fn a_native_call_with_arguments_that_are_not_json_is_an_unread_call_and_not_an_empty_answer() {
        let recorded = "data: {\"choices\":[{\"delta\":{\"content\":\"\"}}]}\n\n\
                        data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"type\":\"function\",\
                        \"function\":{\"name\":\"calculate\",\"arguments\":\"{\\\"expression\\\": 17 * 23\"}}]}}]}\n\n\
                        data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\ndata: [DONE]\n\n";
        let reply = stream(&custom_qwen(), recorded).0.unwrap();
        assert!(reply.tool_calls.is_empty(), "nothing a caller can run");
        assert_eq!(reply.unread_tool_calls().len(), 1);
        assert!(reply.is_unread_tool_call(), "the caller can tell it from an answer");
    }

    #[test]
    fn a_qwen3_on_a_server_the_person_runs_is_sent_the_switch() {
        for provider in ["custom", "llamacpp", "vllm", "lmstudio", "localai"] {
            let llm = ApiLLM::new("http://127.0.0.1:8080/v1", None, MODEL).for_provider(provider);
            let body = llm.build_openai_body(&[ChatMessage::user("hi")], &GenerationConfig::default(), None, true);
            assert_eq!(body["chat_template_kwargs"], serde_json::json!({"enable_thinking": false}), "{provider}");
        }
    }

    #[test]
    fn the_switch_is_not_sent_to_a_hosted_service_or_to_another_model() {
        let cases = [("groq", "qwen/qwen3-32b"), ("openrouter", "qwen/qwen3-32b"), ("custom", "llama-3.1-8b-instruct")];
        for (provider, model) in cases {
            let llm = ApiLLM::new("http://127.0.0.1:8080/v1", None, model).for_provider(provider);
            let body = llm.build_openai_body(&[ChatMessage::user("hi")], &GenerationConfig::default(), None, true);
            assert!(body.get("chat_template_kwargs").is_none(), "{provider} {model}");
        }
        // Not told the provider at all: nothing provider-specific is sent.
        let untold = ApiLLM::new("http://127.0.0.1:8080/v1", None, MODEL);
        let body = untold.build_openai_body(&[ChatMessage::user("hi")], &GenerationConfig::default(), None, true);
        assert!(body.get("chat_template_kwargs").is_none());
    }

    /// A server on a local port that answers each request with the next of `replies` (status,
    /// body) and keeps every request body it was sent.
    fn server(replies: Vec<(u16, String)>) -> (String, Arc<Mutex<Vec<serde_json::Value>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let kept = seen.clone();
        std::thread::spawn(move || {
            for (status, body) in replies {
                let Ok((mut conn, _)) = listener.accept() else { return };
                let mut reader = BufReader::new(conn.try_clone().unwrap());
                let mut length = 0usize;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                }
                let mut request = vec![0u8; length];
                reader.read_exact(&mut request).unwrap();
                kept.lock().unwrap().push(serde_json::from_slice(&request).unwrap());
                let kind = if status == 200 { "text/event-stream" } else { "application/json" };
                let head = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                conn.write_all(head.as_bytes()).unwrap();
                conn.write_all(body.as_bytes()).unwrap();
            }
        });
        (url, seen)
    }

    #[test]
    fn a_server_that_refuses_the_switch_is_asked_once_more_without_it() {
        let refusal = r#"{"error":{"code":400,"message":"Unrecognized request argument: chat_template_kwargs"}}"#;
        let (url, seen) = server(vec![
            (400, refusal.to_string()),
            (200, THINKS_THEN_ANSWERS.to_string()),
            (200, THINKS_THEN_ANSWERS.to_string()),
        ]);
        let llm = ApiLLM::new(url, None, MODEL).for_provider("custom");
        let config = GenerationConfig::default();

        let reply = llm.chat_streaming(&[ChatMessage::user("Make a note")], &config, None, &mut |_| {}).unwrap();
        assert!(reply.text.contains("Groceries"));
        // And the next turn does not pay for the refusal again.
        llm.chat_streaming(&[ChatMessage::user("And another")], &config, None, &mut |_| {}).unwrap();

        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 3, "the refusal, the retry, the next turn");
        assert!(seen[0].get("chat_template_kwargs").is_some());
        assert!(seen[1].get("chat_template_kwargs").is_none(), "the retry goes without the switch");
        assert!(seen[2].get("chat_template_kwargs").is_none(), "and so does every turn after it");
    }

    #[test]
    fn a_400_to_a_request_without_the_switch_is_not_retried() {
        let (url, seen) = server(vec![(400, "{}".into()), (200, THINKS_THEN_ANSWERS.to_string())]);
        let llm = ApiLLM::new(url, None, "llama-3.1-8b-instruct").for_provider("custom");
        let result = llm.chat_streaming(&[ChatMessage::user("hi")], &GenerationConfig::default(), None, &mut |_| {});
        assert!(result.is_err());
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    // Claude on Anthropic's OpenAI-compatible endpoint, as VM 542 met it on 16 Oct 2026.
    const TEMPERATURE_DEPRECATED: &str = include_str!("testdata/anthropic_temperature_deprecated.json");

    #[test]
    fn a_model_that_refuses_temperature_is_asked_once_more_without_it_and_never_sent_it_again() {
        let (url, seen) = server(vec![
            (400, TEMPERATURE_DEPRECATED.to_string()),
            (200, THINKS_THEN_ANSWERS.to_string()),
            (200, THINKS_THEN_ANSWERS.to_string()),
        ]);
        let llm = ApiLLM::new(url, Some("sk-ant-test".into()), "claude-sonnet-5-5").for_provider("anthropic");
        let chosen = GenerationConfig { temperature: 0.1, ..Default::default() };

        let reply = llm.chat_streaming(&[ChatMessage::user("Make a note")], &chosen, None, &mut |_| {}).unwrap();
        assert!(reply.text.contains("Groceries"));
        llm.chat_streaming(&[ChatMessage::user("And another")], &chosen, None, &mut |_| {}).unwrap();

        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 3, "the refusal, the retry, the next turn");
        assert_eq!(seen[0]["temperature"], 0.1);
        assert!(seen[1].get("temperature").is_none(), "the retry goes without it");
        assert_eq!(seen[1]["messages"], seen[0]["messages"], "and is otherwise the same request");
        assert!(seen[2].get("temperature").is_none(), "and so does every turn after it");
    }

    #[test]
    fn any_other_refusal_is_the_providers_reason_and_not_an_offline_model() {
        let refusal = r#"{"error":{"type":"invalid_request_error","message":"model: claude-sonnet-9 not found"}}"#;
        let (url, seen) = server(vec![(404, refusal.to_string())]);
        let llm = ApiLLM::new(url, None, "claude-sonnet-9");
        let err = llm.chat_streaming(&[ChatMessage::user("hi")], &GenerationConfig::default(), None, &mut |_| {}).unwrap_err();
        let refused = err.downcast_ref::<crate::ProviderRefused>().expect("the typed refusal");
        assert_eq!(refused.status, 404);
        assert_eq!(refused.reason, "model: claude-sonnet-9 not found");
        assert_eq!(seen.lock().unwrap().len(), 1, "not retried");
    }

    #[test]
    fn the_body_a_caller_sends_itself_is_the_body_a_turn_sends() {
        let (url, seen) = server(vec![(200, THINKS_THEN_ANSWERS.to_string())]);
        let llm = ApiLLM::new(url, None, "claude-sonnet-5-5").for_provider("anthropic");
        let config = GenerationConfig { max_tokens: 1, ..Default::default() };
        let asked = [ChatMessage::user("Reply with OK.")];
        llm.chat_streaming(&asked, &config, None, &mut |_| {}).unwrap();
        // As JSON on the wire: a float read back from text can differ in its last digit.
        let wire = |v: &serde_json::Value| serde_json::from_str::<serde_json::Value>(&v.to_string()).unwrap();
        assert_eq!(wire(&seen.lock().unwrap()[0]), wire(&llm.chat_completions_body(&asked, &config, true)));
    }

    #[test]
    fn on_anthropics_endpoint_a_turn_sends_no_sampling_value_nobody_chose() {
        let llm = ApiLLM::new("https://api.anthropic.com/v1", None, "claude-sonnet-5-5").for_provider("anthropic");
        let body = llm.chat_completions_body(&[ChatMessage::user("hi")], &GenerationConfig::default(), true);
        assert!(body.get("temperature").is_none() && body.get("top_p").is_none(), "{body}");
        // Elsewhere the same turn still carries them.
        let elsewhere = ApiLLM::new("https://api.openai.com/v1", None, "gpt-4o").for_provider("openai");
        let body = elsewhere.chat_completions_body(&[ChatMessage::user("hi")], &GenerationConfig::default(), true);
        assert!(body.get("temperature").is_some());
    }
}
