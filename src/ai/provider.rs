//! Pluggable AI wire-protocol adapters implementing the Strategy [`AiProvider`] trait.
//!
//! Pure JSON payload builders and SSE event parsers are always compiled (so unit
//! tests verify OpenAI/DeepSeek, Anthropic Claude, and Google Gemini protocols
//! offline under `--no-default-features`), while the HTTP streaming transport is
//! compiled under `#[cfg(feature = "desktop")]` using `ureq`.

use super::{
    AbortHandle, AiError, ChatMessage, ChatRequest, ChatRole, ProbeResult, StreamEvent, Usage,
    registry::AiProtocol,
    sse::{SseFrame, read_sse_stream},
};
use serde_json::{Value, json};

/// Canonical product name advertised to AI providers and gateways (`X-Title`).
pub const AI_CLIENT_NAME: &str = "MarkVerse";

/// Canonical `User-Agent` header sent on all AI HTTP requests (matches `updater.rs`).
pub const AI_USER_AGENT: &str = concat!("MarkVerse/", env!("CARGO_PKG_VERSION"));

/// Strategy trait implemented by every AI wire-protocol backend.
pub trait AiProvider: Send + Sync {
    /// Human-readable protocol name (for diagnostics).
    fn protocol_name(&self) -> &'static str;

    /// Stream a chat completion, invoking `on_event` for every text/reasoning delta.
    fn stream(
        &self,
        req: &ChatRequest,
        abort: &AbortHandle,
        on_event: &mut dyn FnMut(StreamEvent),
    ) -> Result<Usage, AiError>;

    /// Fetch the live list of available model IDs from the provider.
    fn list_models(&self, abort: &AbortHandle) -> Result<Vec<String>, AiError>;

    /// Lightweight live connectivity probe (sends a tiny bounded streaming prompt).
    fn probe(&self, model: &str, abort: &AbortHandle) -> Result<ProbeResult, AiError> {
        let started = std::time::Instant::now();
        let probe_req = ChatRequest {
            model: model.to_owned(),
            messages: vec![ChatMessage::user("Reply with a single word: OK")],
            system_prompt: Some("You are a connectivity test. Reply with OK.".into()),
            temperature: Some(0.0),
            max_tokens: Some(16),
        };
        let mut preview = String::new();
        self.stream(&probe_req, abort, &mut |ev| {
            if let StreamEvent::Delta(chunk) = ev
                && preview.chars().count() < 48
            {
                preview.push_str(&chunk);
            }
        })?;
        Ok(ProbeResult {
            latency_ms: started.elapsed().as_millis() as u64,
            model: model.to_owned(),
            reply_preview: preview.trim().to_owned(),
        })
    }
}

/// Prepared HTTP request description built cleanly without side effects (unit-testable).
#[derive(Clone)]
pub struct PreparedRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Value,
}

impl std::fmt::Debug for PreparedRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let redacted_headers: Vec<(&str, &str)> = self
            .headers
            .iter()
            .map(|(k, v)| {
                let lower = k.to_ascii_lowercase();
                if matches!(
                    lower.as_str(),
                    "authorization" | "x-api-key" | "x-goog-api-key"
                ) {
                    (k.as_str(), "[REDACTED]")
                } else {
                    (k.as_str(), v.as_str())
                }
            })
            .collect();
        f.debug_struct("PreparedRequest")
            .field("url", &self.url)
            .field("headers", &redacted_headers)
            .field("body", &self.body)
            .finish()
    }
}

/// Concrete provider adapter parameterized by wire protocol, base URL, and optional API key.
#[derive(Clone)]
pub struct HttpAiProvider {
    pub protocol: AiProtocol,
    pub base_url: String,
    pub api_key: Option<String>,
    pub requires_api_key: bool,
}

impl std::fmt::Debug for HttpAiProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpAiProvider")
            .field("protocol", &self.protocol)
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .field("requires_api_key", &self.requires_api_key)
            .finish()
    }
}

impl HttpAiProvider {
    pub fn validate_connection(&self) -> Result<(), AiError> {
        let url = self.base_url.trim();
        if url.is_empty() {
            return Err(AiError::Config("请先填写 AI 接口地址（Base URL）".into()));
        }
        if !url.starts_with("https://") && !url.starts_with("http://") {
            return Err(AiError::Config(
                "接口地址需以 https:// 或 http:// 开头".into(),
            ));
        }
        let has_key = self
            .api_key
            .as_deref()
            .is_some_and(|k| !k.trim().is_empty());
        if self.requires_api_key && !has_key {
            return Err(AiError::Config(
                "请先在「设置 → AI 助手」中填写 API Key".into(),
            ));
        }
        Ok(())
    }

    pub fn validate(&self, model: &str) -> Result<(), AiError> {
        self.validate_connection()?;
        if model.trim().is_empty() {
            return Err(AiError::Config("请先指定要使用的模型名称".into()));
        }
        Ok(())
    }

    /// Build the GET request URL & auth headers for fetching available models from the provider.
    pub fn build_list_models_request(&self) -> Result<PreparedRequest, AiError> {
        self.validate_connection()?;
        let base = self.base_url.trim().trim_end_matches('/');
        let key = self
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty());

        let (url, mut headers) = match self.protocol {
            AiProtocol::OpenAiCompat | AiProtocol::OpenAiResponses => {
                let root = base
                    .trim_end_matches("/chat/completions")
                    .trim_end_matches("/responses");
                let mut h = vec![
                    ("Accept".into(), "application/json".into()),
                    ("X-Title".into(), AI_CLIENT_NAME.into()),
                ];
                if let Some(k) = key {
                    h.push(("Authorization".into(), format!("Bearer {k}")));
                }
                (format!("{root}/models"), h)
            }
            AiProtocol::Anthropic => {
                let root = base
                    .trim_end_matches("/v1/messages")
                    .trim_end_matches("/v1");
                let mut h = vec![
                    ("Accept".into(), "application/json".into()),
                    ("anthropic-version".into(), "2023-06-01".into()),
                ];
                if let Some(k) = key {
                    h.push(("x-api-key".into(), k.to_owned()));
                }
                (format!("{root}/v1/models"), h)
            }
            AiProtocol::Gemini => {
                let mut h = vec![("Accept".into(), "application/json".into())];
                if let Some(k) = key {
                    h.push(("x-goog-api-key".into(), k.to_owned()));
                }
                (format!("{base}/models?pageSize=100"), h)
            }
            AiProtocol::LocalCli => {
                return Err(AiError::Config(
                    "Local CLI channel does not use HTTP /models requests".into(),
                ));
            }
        };
        headers.push(("User-Agent".into(), AI_USER_AGENT.into()));
        Ok(PreparedRequest {
            url,
            headers,
            body: Value::Null,
        })
    }

    /// Build the exact HTTP URL, headers, and JSON body for the configured wire protocol.
    pub fn build_request(&self, req: &ChatRequest) -> Result<PreparedRequest, AiError> {
        self.validate(&req.model)?;
        let base = self.base_url.trim().trim_end_matches('/');
        let key = self
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty());

        match self.protocol {
            AiProtocol::OpenAiCompat => Ok(build_openai_request(base, key, req)),
            AiProtocol::OpenAiResponses => Ok(build_openai_responses_request(base, key, req)),
            AiProtocol::Anthropic => Ok(build_anthropic_request(base, key, req)),
            AiProtocol::Gemini => Ok(build_gemini_request(base, key, req)),
            AiProtocol::LocalCli => Err(AiError::Config(
                "Local CLI channel does not use HTTP streaming".into(),
            )),
        }
    }
}

impl AiProvider for HttpAiProvider {
    fn protocol_name(&self) -> &'static str {
        match self.protocol {
            AiProtocol::OpenAiCompat => "openai-compat",
            AiProtocol::OpenAiResponses => "openai-responses",
            AiProtocol::Anthropic => "anthropic",
            AiProtocol::Gemini => "gemini",
            AiProtocol::LocalCli => "local-cli",
        }
    }

    fn stream(
        &self,
        req: &ChatRequest,
        abort: &AbortHandle,
        on_event: &mut dyn FnMut(StreamEvent),
    ) -> Result<Usage, AiError> {
        if abort.is_aborted() {
            return Err(AiError::Cancelled);
        }
        let prepared = self.build_request(req)?;

        #[cfg(feature = "desktop")]
        {
            execute_http_sse(self.protocol, prepared, abort, on_event)
        }

        #[cfg(not(feature = "desktop"))]
        {
            let _ = (prepared, on_event);
            Err(AiError::Config(
                "当前构建未启用网络能力（需 desktop 特性）".into(),
            ))
        }
    }

    fn list_models(&self, abort: &AbortHandle) -> Result<Vec<String>, AiError> {
        if abort.is_aborted() {
            return Err(AiError::Cancelled);
        }
        let prepared = self.build_list_models_request()?;

        #[cfg(feature = "desktop")]
        {
            execute_http_list_models(self.protocol, prepared, abort)
        }

        #[cfg(not(feature = "desktop"))]
        {
            let _ = prepared;
            Err(AiError::Config(
                "当前构建未启用网络能力（需 desktop 特性）".into(),
            ))
        }
    }
}

/// Build an OpenAI Responses API streaming request (`POST /responses`).
pub fn build_openai_responses_request(
    base_url: &str,
    api_key: Option<&str>,
    req: &ChatRequest,
) -> PreparedRequest {
    let url = if base_url.ends_with("/responses") {
        base_url.to_owned()
    } else {
        format!("{base_url}/responses")
    };
    let mut input = Vec::with_capacity(req.messages.len());
    for m in &req.messages {
        input.push(json!({
            "role": match m.role {
                ChatRole::System => "developer",
                ChatRole::User => "user",
                ChatRole::Assistant => "assistant",
            },
            "content": m.content,
        }));
    }
    let mut body = json!({
        "model": req.model.trim(),
        "input": input,
        "stream": true,
    });
    if let Some(sys) = req
        .system_prompt
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        body["instructions"] = json!(sys);
    }
    if let Some(t) = req.temperature {
        body["temperature"] = json!(t.clamp(0.0, 2.0));
    }
    if let Some(max) = req.max_tokens {
        body["max_output_tokens"] = json!(max);
    }
    let mut headers = vec![
        ("Content-Type".into(), "application/json".into()),
        ("Accept".into(), "text/event-stream".into()),
        ("User-Agent".into(), AI_USER_AGENT.into()),
        ("X-Title".into(), AI_CLIENT_NAME.into()),
    ];
    if let Some(k) = api_key {
        headers.push(("Authorization".into(), format!("Bearer {k}")));
    }
    PreparedRequest { url, headers, body }
}

/// Build an OpenAI Chat Completions streaming request (also used by DeepSeek, Qwen, Kimi, OpenRouter, Ollama).
pub fn build_openai_request(
    base_url: &str,
    api_key: Option<&str>,
    req: &ChatRequest,
) -> PreparedRequest {
    let url = if base_url.ends_with("/chat/completions") {
        base_url.to_owned()
    } else {
        format!("{base_url}/chat/completions")
    };
    let mut messages = Vec::with_capacity(req.messages.len() + 1);
    if let Some(sys) = req
        .system_prompt
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        messages.push(json!({ "role": "system", "content": sys }));
    }
    for m in &req.messages {
        messages.push(json!({
            "role": match m.role {
                ChatRole::System => "system",
                ChatRole::User => "user",
                ChatRole::Assistant => "assistant",
            },
            "content": m.content,
        }));
    }
    let mut body = json!({
        "model": req.model.trim(),
        "messages": messages,
        "stream": true,
        "stream_options": { "include_usage": true },
    });
    if let Some(temp) = req.temperature {
        body["temperature"] = json!(temp);
    }
    if let Some(max_tok) = req.max_tokens {
        body["max_tokens"] = json!(max_tok);
    }

    let mut headers = vec![
        ("Content-Type".into(), "application/json".into()),
        ("Accept".into(), "text/event-stream".into()),
        ("User-Agent".into(), AI_USER_AGENT.into()),
        ("X-Title".into(), AI_CLIENT_NAME.into()),
    ];
    if let Some(key) = api_key {
        headers.push(("Authorization".into(), format!("Bearer {key}")));
    }
    PreparedRequest { url, headers, body }
}

/// Build an Anthropic Claude Messages API streaming request.
pub fn build_anthropic_request(
    base_url: &str,
    api_key: Option<&str>,
    req: &ChatRequest,
) -> PreparedRequest {
    let root = base_url
        .trim_end_matches("/v1/messages")
        .trim_end_matches("/v1");
    let url = format!("{root}/v1/messages");

    let mut sys_parts: Vec<&str> = Vec::new();
    if let Some(sys) = req
        .system_prompt
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        sys_parts.push(sys);
    }
    let mut messages = Vec::with_capacity(req.messages.len());
    for m in &req.messages {
        match m.role {
            ChatRole::System => {
                if !m.content.trim().is_empty() {
                    sys_parts.push(&m.content);
                }
            }
            ChatRole::User => messages.push(json!({ "role": "user", "content": m.content })),
            ChatRole::Assistant => {
                messages.push(json!({ "role": "assistant", "content": m.content }))
            }
        }
    }

    let mut body = json!({
        "model": req.model.trim(),
        "messages": messages,
        "max_tokens": req.max_tokens.unwrap_or(4096),
        "stream": true,
    });
    if !sys_parts.is_empty() {
        body["system"] = json!(sys_parts.join("\n\n"));
    }
    if let Some(temp) = req.temperature {
        body["temperature"] = json!(temp.clamp(0.0, 1.0));
    }

    let mut headers = vec![
        ("Content-Type".into(), "application/json".into()),
        ("Accept".into(), "text/event-stream".into()),
        ("User-Agent".into(), AI_USER_AGENT.into()),
        ("anthropic-version".into(), "2023-06-01".into()),
    ];
    if let Some(key) = api_key {
        headers.push(("x-api-key".into(), key.to_owned()));
    }
    PreparedRequest { url, headers, body }
}

/// Build a Google Gemini `streamGenerateContent?alt=sse` request.
/// Sends the API key via `x-goog-api-key` header (never in the URL query string).
pub fn build_gemini_request(
    base_url: &str,
    api_key: Option<&str>,
    req: &ChatRequest,
) -> PreparedRequest {
    let model = req.model.trim().trim_start_matches("models/");
    let url = format!("{base_url}/models/{model}:streamGenerateContent?alt=sse");

    let mut sys_parts: Vec<&str> = Vec::new();
    if let Some(sys) = req
        .system_prompt
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        sys_parts.push(sys);
    }
    let mut contents = Vec::with_capacity(req.messages.len());
    for m in &req.messages {
        match m.role {
            ChatRole::System => {
                if !m.content.trim().is_empty() {
                    sys_parts.push(&m.content);
                }
            }
            ChatRole::User => contents.push(json!({
                "role": "user",
                "parts": [{ "text": m.content }],
            })),
            ChatRole::Assistant => contents.push(json!({
                "role": "model",
                "parts": [{ "text": m.content }],
            })),
        }
    }

    let mut body = json!({ "contents": contents });
    if !sys_parts.is_empty() {
        body["systemInstruction"] = json!({
            "parts": [{ "text": sys_parts.join("\n\n") }]
        });
    }
    let mut gen_cfg = serde_json::Map::new();
    if let Some(temp) = req.temperature {
        gen_cfg.insert("temperature".into(), json!(temp));
    }
    if let Some(max_tok) = req.max_tokens {
        gen_cfg.insert("maxOutputTokens".into(), json!(max_tok));
    }
    if !gen_cfg.is_empty() {
        body["generationConfig"] = Value::Object(gen_cfg);
    }

    let mut headers = vec![
        ("Content-Type".into(), "application/json".into()),
        ("Accept".into(), "text/event-stream".into()),
        ("User-Agent".into(), AI_USER_AGENT.into()),
    ];
    if let Some(key) = api_key {
        headers.push(("x-goog-api-key".into(), key.to_owned()));
    }
    PreparedRequest { url, headers, body }
}

/// Parse one protocol-specific SSE frame and emit [`StreamEvent`]s + accumulate [`Usage`].
/// Returns `Ok(false)` when the stream reached its logical end sentinel.
pub fn parse_protocol_sse_frame(
    protocol: AiProtocol,
    frame: &SseFrame,
    usage: &mut Usage,
    on_event: &mut dyn FnMut(StreamEvent),
) -> Result<bool, AiError> {
    let data = frame.data.trim();
    if data.is_empty() {
        return Ok(true);
    }
    if data == "[DONE]" {
        return Ok(false);
    }

    let val: Value = serde_json::from_str(data)
        .map_err(|e| AiError::Protocol(format!("解析流式响应 JSON 失败：{e}")))?;

    // Check embedded API error payloads inside SSE streams
    if let Some(err_obj) = val.get("error") {
        let msg = err_obj
            .get("message")
            .and_then(Value::as_str)
            .or_else(|| err_obj.as_str())
            .unwrap_or("服务商返回未知流式错误");
        return Err(AiError::Api(redact_secrets(msg)));
    }

    match protocol {
        AiProtocol::OpenAiCompat => {
            if let Some(u) = val.get("usage") {
                if let Some(p) = u.get("prompt_tokens").and_then(Value::as_u64) {
                    usage.input_tokens = p;
                }
                if let Some(c) = u.get("completion_tokens").and_then(Value::as_u64) {
                    usage.output_tokens = c;
                }
                if let Some(cached) = u
                    .pointer("/prompt_tokens_details/cached_tokens")
                    .or_else(|| u.get("prompt_cache_hit_tokens"))
                    .and_then(Value::as_u64)
                {
                    usage.cached_input_tokens = cached;
                }
                if let Some(reasoning) = u
                    .pointer("/completion_tokens_details/reasoning_tokens")
                    .and_then(Value::as_u64)
                {
                    usage.reasoning_tokens = reasoning;
                }
            }
            if let Some(choices) = val.get("choices").and_then(Value::as_array) {
                for choice in choices {
                    if let Some(delta) = choice.get("delta") {
                        if let Some(reasoning) = delta
                            .get("reasoning_content")
                            .or_else(|| delta.get("reasoning"))
                            .and_then(Value::as_str)
                            && !reasoning.is_empty()
                        {
                            on_event(StreamEvent::ReasoningDelta(reasoning.to_owned()));
                        }
                        if let Some(content) = delta.get("content").and_then(Value::as_str)
                            && !content.is_empty()
                        {
                            on_event(StreamEvent::Delta(content.to_owned()));
                        }
                    }
                }
            }
            Ok(true)
        }
        AiProtocol::OpenAiResponses => {
            let ev_type = val
                .get("type")
                .and_then(Value::as_str)
                .or(frame.event.as_deref())
                .unwrap_or("");
            match ev_type {
                "response.output_text.delta" => {
                    if let Some(text) = val.get("delta").and_then(Value::as_str)
                        && !text.is_empty()
                    {
                        on_event(StreamEvent::Delta(text.to_owned()));
                    }
                }
                "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                    if let Some(text) = val.get("delta").and_then(Value::as_str)
                        && !text.is_empty()
                    {
                        on_event(StreamEvent::ReasoningDelta(text.to_owned()));
                    }
                }
                "response.completed" => {
                    if let Some(u) = val.pointer("/response/usage") {
                        if let Some(i) = u.get("input_tokens").and_then(Value::as_u64) {
                            usage.input_tokens = i;
                        }
                        if let Some(o) = u.get("output_tokens").and_then(Value::as_u64) {
                            usage.output_tokens = o;
                        }
                        if let Some(c) = u
                            .pointer("/input_tokens_details/cached_tokens")
                            .and_then(Value::as_u64)
                        {
                            usage.cached_input_tokens = c;
                        }
                        if let Some(r) = u
                            .pointer("/output_tokens_details/reasoning_tokens")
                            .and_then(Value::as_u64)
                        {
                            usage.reasoning_tokens = r;
                        }
                    }
                    return Ok(false);
                }
                "response.failed" => {
                    let msg = val
                        .pointer("/response/error/message")
                        .and_then(Value::as_str)
                        .unwrap_or("Responses API 请求失败");
                    return Err(AiError::Api(redact_secrets(msg)));
                }
                _ => {}
            }
            Ok(true)
        }
        AiProtocol::Anthropic => {
            let kind = frame
                .event
                .as_deref()
                .or_else(|| val.get("type").and_then(Value::as_str))
                .unwrap_or("");
            match kind {
                "message_start" => {
                    if let Some(u) = val.pointer("/message/usage") {
                        let uncached = u.get("input_tokens").and_then(Value::as_u64);
                        let cache_read = u.get("cache_read_input_tokens").and_then(Value::as_u64);
                        let cache_create =
                            u.get("cache_creation_input_tokens").and_then(Value::as_u64);
                        if let Some(r) = cache_read {
                            usage.cached_input_tokens = r;
                        }
                        if let Some(c) = cache_create {
                            usage.cache_creation_input_tokens = c;
                        }
                        if uncached.is_some() || cache_read.is_some() || cache_create.is_some() {
                            usage.input_tokens = uncached
                                .unwrap_or(0)
                                .saturating_add(usage.cached_input_tokens)
                                .saturating_add(usage.cache_creation_input_tokens);
                        }
                    }
                }
                "content_block_delta" => {
                    if let Some(delta) = val.get("delta") {
                        match delta.get("type").and_then(Value::as_str) {
                            Some("text_delta") => {
                                if let Some(text) = delta.get("text").and_then(Value::as_str)
                                    && !text.is_empty()
                                {
                                    on_event(StreamEvent::Delta(text.to_owned()));
                                }
                            }
                            Some("thinking_delta") => {
                                if let Some(text) = delta.get("thinking").and_then(Value::as_str)
                                    && !text.is_empty()
                                {
                                    on_event(StreamEvent::ReasoningDelta(text.to_owned()));
                                }
                            }
                            _ => {}
                        }
                    }
                }
                "message_delta" => {
                    if let Some(u) = val.get("usage") {
                        if let Some(o) = u.get("output_tokens").and_then(Value::as_u64) {
                            usage.output_tokens = o;
                        }
                        let uncached = u.get("input_tokens").and_then(Value::as_u64);
                        let cache_read = u.get("cache_read_input_tokens").and_then(Value::as_u64);
                        let cache_create =
                            u.get("cache_creation_input_tokens").and_then(Value::as_u64);
                        if let Some(r) = cache_read {
                            usage.cached_input_tokens = r;
                        }
                        if let Some(c) = cache_create {
                            usage.cache_creation_input_tokens = c;
                        }
                        if let Some(i) = uncached {
                            usage.input_tokens = i
                                .saturating_add(usage.cached_input_tokens)
                                .saturating_add(usage.cache_creation_input_tokens);
                        }
                    }
                }
                "message_stop" => return Ok(false),
                _ => {}
            }
            Ok(true)
        }
        AiProtocol::Gemini => {
            if let Some(u) = val.get("usageMetadata") {
                if let Some(i) = u.get("promptTokenCount").and_then(Value::as_u64) {
                    usage.input_tokens = i;
                }
                if let Some(o) = u.get("candidatesTokenCount").and_then(Value::as_u64) {
                    usage.output_tokens = o;
                }
                if let Some(cached) = u.get("cachedContentTokenCount").and_then(Value::as_u64) {
                    usage.cached_input_tokens = cached;
                }
                if let Some(thoughts) = u.get("thoughtsTokenCount").and_then(Value::as_u64) {
                    usage.reasoning_tokens = thoughts;
                }
            }
            if let Some(candidates) = val.get("candidates").and_then(Value::as_array) {
                for cand in candidates {
                    if let Some(parts) = cand.pointer("/content/parts").and_then(Value::as_array) {
                        for part in parts {
                            if let Some(text) = part.get("text").and_then(Value::as_str)
                                && !text.is_empty()
                            {
                                let is_thought = part
                                    .get("thought")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false);
                                if is_thought {
                                    on_event(StreamEvent::ReasoningDelta(text.to_owned()));
                                } else {
                                    on_event(StreamEvent::Delta(text.to_owned()));
                                }
                            }
                        }
                    }
                }
            }
            Ok(true)
        }
        AiProtocol::LocalCli => Ok(true),
    }
}

/// Decode an entire SSE stream from any [`std::io::BufRead`] source using the given protocol.
pub fn decode_protocol_sse_stream<R: std::io::BufRead>(
    protocol: AiProtocol,
    reader: &mut R,
    abort: &AbortHandle,
    on_event: &mut dyn FnMut(StreamEvent),
) -> Result<Usage, AiError> {
    let mut usage = Usage::default();
    read_sse_stream(reader, abort, |frame| {
        parse_protocol_sse_frame(protocol, &frame, &mut usage, on_event)
    })?;
    on_event(StreamEvent::Done(usage));
    Ok(usage)
}

/// Redact potential credentials or tokens before any diagnostic text reaches logs or UI.
pub fn redact_secrets(raw: &str) -> String {
    let mut out = raw.to_owned();
    for prefix in [
        "sk-",
        "AIza",
        "Bearer ",
        "Authorization:",
        "authorization:",
        "x-api-key:",
        "x-goog-api-key:",
    ] {
        while let Some(idx) = out.find(prefix) {
            let after = idx + prefix.len();
            let rest = &out[after..];
            let trimmed_ws = rest.len() - rest.trim_start().len();
            let val_start = after + trimmed_ws;
            let end = out[val_start..]
                .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ')' | '}'))
                .map_or(out.len(), |off| val_start + off);
            out.replace_range(idx..end, "[REDACTED]");
        }
    }
    out
}

/// Map a non-2xx HTTP status into a concise, safe, human-first error message.
///
/// Per MarkVerse's Error & Feedback Standard, raw third-party response bodies
/// (which providers like OpenAI use to echo back invalid API keys in plaintext)
/// are never dumped verbatim into user-facing UI.
pub fn format_http_status_error(status: u16, body: &str) -> AiError {
    let lower = body.to_lowercase();
    let msg = match status {
        400 => {
            if lower.contains("model") {
                "模型名称无效或当前账号不可用（HTTP 400）"
            } else {
                "请求参数不被服务商接受，请检查模型与配置（HTTP 400）"
            }
        }
        401 => "API Key 无效或已过期，请检查密钥（HTTP 401）",
        403 => "当前 API Key 无权访问此接口或模型（HTTP 403）",
        404 => "接口地址或模型不存在，请检查 Base URL 与模型名（HTTP 404）",
        429 => {
            if lower.contains("quota")
                || lower.contains("insufficient")
                || lower.contains("balance")
            {
                "账号额度不足或欠费，请检查服务商余额（HTTP 429）"
            } else {
                "请求频率超限，请稍后再试（HTTP 429）"
            }
        }
        500..=599 => "模型服务商暂时不可用，请稍后重试（HTTP 5xx）",
        _ => "AI 服务返回异常状态，请检查接口配置",
    };
    let final_msg = if status >= 500 || matches!(status, 400 | 401 | 403 | 404 | 429) {
        msg.to_owned()
    } else {
        format!("{msg}（HTTP {status}）")
    };
    AiError::Api(final_msg)
}

/// Parse a provider's `/models` JSON payload into a deduplicated, sorted list of model IDs.
pub fn parse_models_list_response(
    protocol: AiProtocol,
    body: &str,
) -> Result<Vec<String>, AiError> {
    let val: Value = serde_json::from_str(body)
        .map_err(|e| AiError::Protocol(format!("解析模型列表 JSON 失败：{e}")))?;

    let mut models: Vec<String> = Vec::new();
    match protocol {
        AiProtocol::OpenAiCompat | AiProtocol::OpenAiResponses | AiProtocol::Anthropic => {
            if let Some(arr) = val
                .get("data")
                .and_then(Value::as_array)
                .or_else(|| val.get("models").and_then(Value::as_array))
                .or_else(|| val.as_array())
            {
                for item in arr {
                    let id = item
                        .get("id")
                        .or_else(|| item.get("name"))
                        .and_then(Value::as_str)
                        .or_else(|| item.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    if let Some(id) = id {
                        models.push(id.to_owned());
                    }
                }
            }
        }
        AiProtocol::Gemini => {
            if let Some(arr) = val.get("models").and_then(Value::as_array) {
                for item in arr {
                    let supports_gen = item
                        .get("supportedGenerationMethods")
                        .and_then(Value::as_array)
                        .is_none_or(|methods| {
                            methods
                                .iter()
                                .any(|m| m.as_str() == Some("generateContent"))
                        });
                    if !supports_gen {
                        continue;
                    }
                    if let Some(name) = item.get("name").and_then(Value::as_str) {
                        let clean = name.trim().trim_start_matches("models/");
                        if !clean.is_empty() {
                            models.push(clean.to_owned());
                        }
                    }
                }
            }
        }
        AiProtocol::LocalCli => {}
    }

    models.sort();
    models.dedup();
    if models.is_empty() {
        return Err(AiError::Protocol(
            "接口未返回可用模型列表，可手动输入模型名称".into(),
        ));
    }
    Ok(models)
}

#[cfg(feature = "desktop")]
fn is_loopback_target(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let lower = host.trim_matches(['[', ']']).to_ascii_lowercase();
    lower == "localhost" || lower == "127.0.0.1" || lower == "::1" || lower == "0.0.0.0"
}

#[cfg(feature = "desktop")]
fn host_matches_no_proxy(target_url: &str, no_proxy_raw: &str) -> bool {
    let Ok(parsed) = url::Url::parse(target_url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let host_lower = host.trim_matches(['[', ']']).to_ascii_lowercase();
    for raw_entry in no_proxy_raw.split([',', ';']) {
        let entry = raw_entry.trim().to_ascii_lowercase();
        if entry.is_empty() {
            continue;
        }
        if entry == "*" {
            return true;
        }
        if entry == "<local>" && !host_lower.contains('.') {
            return true;
        }
        let pattern = entry.split(':').next().unwrap_or(&entry);
        if let Some(prefix) = pattern.strip_suffix('*') {
            if host_lower.starts_with(prefix) {
                return true;
            }
            continue;
        }
        let suffix = pattern.trim_start_matches("*.").trim_start_matches('.');
        if !suffix.is_empty()
            && (host_lower == suffix || host_lower.ends_with(&format!(".{suffix}")))
        {
            return true;
        }
    }
    false
}

/// Convert a `socks*://...` proxy URI into an `http://...` URI targeting the same
/// authority (covers mixed HTTP+SOCKS5 desktop proxies such as sing-box, Clash, v2rayN).
#[cfg(feature = "desktop")]
fn socks_uri_as_http_connect(raw: &str) -> Option<ureq::Proxy> {
    let trimmed = raw.trim();
    let rest = trimmed
        .strip_prefix("socks5h://")
        .or_else(|| trimmed.strip_prefix("socks5://"))
        .or_else(|| trimmed.strip_prefix("socks4a://"))
        .or_else(|| trimmed.strip_prefix("socks4://"))
        .or_else(|| trimmed.strip_prefix("socks://"))?;
    let http_candidate = format!("http://{rest}");
    let proxy = ureq::Proxy::new(&http_candidate).ok()?;
    matches!(
        proxy.protocol(),
        ureq::ProxyProtocol::Http | ureq::ProxyProtocol::Https
    )
    .then_some(proxy)
}

/// Resolve an HTTP/HTTPS CONNECT proxy for `target_url` without ever handing `ureq` an
/// unsupported `ProxyProtocol::Socks*` (when built without `ureq/socks-proxy`, `ureq`
/// skips DNS resolution and fails with a synthetic `io: Connection refused`).
///
/// Returns `(proxy, allow_direct_fallback)`.
#[cfg(feature = "desktop")]
fn resolve_ai_proxy(target_url: &str) -> (Option<ureq::Proxy>, bool) {
    if is_loopback_target(target_url) {
        return (None, false);
    }
    for no_proxy_key in ["NO_PROXY", "no_proxy"] {
        if let Ok(val) = std::env::var(no_proxy_key)
            && host_matches_no_proxy(target_url, &val)
        {
            return (None, false);
        }
    }

    let is_https = target_url
        .trim()
        .to_ascii_lowercase()
        .starts_with("https://");
    let env_order: &[&str] = if is_https {
        &[
            "HTTPS_PROXY",
            "https_proxy",
            "HTTP_PROXY",
            "http_proxy",
            "ALL_PROXY",
            "all_proxy",
        ]
    } else {
        &[
            "HTTP_PROXY",
            "http_proxy",
            "HTTPS_PROXY",
            "https_proxy",
            "ALL_PROXY",
            "all_proxy",
        ]
    };

    let mut socks_fallback: Option<ureq::Proxy> = None;
    for key in env_order {
        let Ok(raw) = std::env::var(key) else {
            continue;
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(proxy) = ureq::Proxy::new(trimmed) {
            if matches!(
                proxy.protocol(),
                ureq::ProxyProtocol::Http | ureq::ProxyProtocol::Https
            ) {
                return (Some(proxy), true);
            }
            if socks_fallback.is_none() {
                socks_fallback = socks_uri_as_http_connect(trimmed);
            }
        }
    }

    // Fall back to ureq's platform system proxy (e.g. Windows Registry ProxyServer)
    // only when it resolves to a supported HTTP/HTTPS CONNECT proxy.
    if let Some(sys_proxy) = ureq::Proxy::try_from_env()
        && matches!(
            sys_proxy.protocol(),
            ureq::ProxyProtocol::Http | ureq::ProxyProtocol::Https
        )
    {
        return (Some(sys_proxy), true);
    }

    if let Some(mixed_http) = socks_fallback {
        return (Some(mixed_http), true);
    }

    (None, false)
}

#[cfg(feature = "desktop")]
fn is_proxy_transport_error(err: &ureq::Error) -> bool {
    matches!(err, ureq::Error::ConnectProxyFailed(_) | ureq::Error::Io(_))
}

#[cfg(feature = "desktop")]
fn execute_http_list_models(
    protocol: AiProtocol,
    prepared: PreparedRequest,
    abort: &AbortHandle,
) -> Result<Vec<String>, AiError> {
    use std::time::Duration;

    let build_agent = |proxy: Option<ureq::Proxy>| -> ureq::Agent {
        ureq::Agent::config_builder()
            .user_agent(AI_USER_AGENT)
            .proxy(proxy)
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(12)))
            .timeout_recv_response(Some(Duration::from_secs(20)))
            .timeout_global(Some(Duration::from_secs(25)))
            .http_status_as_error(false)
            .build()
            .into()
    };

    let send_once = |proxy: Option<ureq::Proxy>| {
        let agent = build_agent(proxy);
        let mut req = agent.get(&prepared.url);
        for (k, v) in &prepared.headers {
            req = req.header(k.as_str(), v.as_str());
        }
        req.call()
    };

    let (proxy, allow_direct_fallback) = resolve_ai_proxy(&prepared.url);
    let first = send_once(proxy);
    let resp = match first {
        Ok(r) => r,
        Err(err)
            if allow_direct_fallback && !abort.is_aborted() && is_proxy_transport_error(&err) =>
        {
            send_once(None).map_err(|direct_err| {
                if abort.is_aborted() {
                    AiError::Cancelled
                } else {
                    AiError::Network(format!(
                        "获取模型列表失败：{}",
                        redact_secrets(&direct_err.to_string())
                    ))
                }
            })?
        }
        Err(e) => {
            return Err(if abort.is_aborted() {
                AiError::Cancelled
            } else {
                AiError::Network(format!(
                    "获取模型列表失败：{}",
                    redact_secrets(&e.to_string())
                ))
            });
        }
    };

    if abort.is_aborted() {
        return Err(AiError::Cancelled);
    }

    let status = resp.status().as_u16();
    let body_text = resp.into_body().read_to_string().unwrap_or_default();
    if !(200..300).contains(&status) {
        return Err(format_http_status_error(status, &body_text));
    }
    parse_models_list_response(protocol, &body_text)
}

/// Detect legacy OpenAI-compatible servers that reject `stream_options.include_usage`
/// with HTTP 400/422 so the client can transparently retry once without `stream_options`.
#[cfg(any(feature = "desktop", test))]
fn should_retry_without_stream_options(
    protocol: AiProtocol,
    status: u16,
    body_text: &str,
    request_body: &Value,
) -> bool {
    if protocol != AiProtocol::OpenAiCompat || !matches!(status, 400 | 422) {
        return false;
    }
    if request_body.get("stream_options").is_none() {
        return false;
    }
    let lower = body_text.to_ascii_lowercase();
    lower.contains("stream_options") || lower.contains("include_usage")
}

#[cfg(feature = "desktop")]
fn execute_http_sse(
    protocol: AiProtocol,
    mut prepared: PreparedRequest,
    abort: &AbortHandle,
    on_event: &mut dyn FnMut(StreamEvent),
) -> Result<Usage, AiError> {
    use std::{io::BufReader, time::Duration};

    let build_agent = |proxy: Option<ureq::Proxy>| -> ureq::Agent {
        ureq::Agent::config_builder()
            .user_agent(AI_USER_AGENT)
            .proxy(proxy)
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(90)))
            .timeout_recv_body(Some(Duration::from_secs(600)))
            .http_status_as_error(false)
            .build()
            .into()
    };

    let (proxy, allow_direct_fallback) = resolve_ai_proxy(&prepared.url);
    let send_payload = |payload: &[u8]| {
        let send_once = |proxy_opt: Option<ureq::Proxy>| {
            let agent = build_agent(proxy_opt);
            let mut req_builder = agent.post(&prepared.url);
            for (k, v) in &prepared.headers {
                req_builder = req_builder.header(k.as_str(), v.as_str());
            }
            req_builder.send(payload)
        };
        let first = send_once(proxy.clone());
        match first {
            Ok(r) => Ok(r),
            Err(err)
                if allow_direct_fallback
                    && !abort.is_aborted()
                    && is_proxy_transport_error(&err) =>
            {
                send_once(None).map_err(|direct_err| {
                    if abort.is_aborted() {
                        AiError::Cancelled
                    } else {
                        AiError::Network(format!(
                            "无法连接 AI 服务：{}",
                            redact_secrets(&direct_err.to_string())
                        ))
                    }
                })
            }
            Err(e) => Err(if abort.is_aborted() {
                AiError::Cancelled
            } else {
                AiError::Network(format!(
                    "无法连接 AI 服务：{}",
                    redact_secrets(&e.to_string())
                ))
            }),
        }
    };

    let payload = serde_json::to_vec(&prepared.body)
        .map_err(|e| AiError::Protocol(format!("序列化请求体失败：{e}")))?;
    let mut resp = send_payload(&payload)?;

    if abort.is_aborted() {
        return Err(AiError::Cancelled);
    }

    let mut status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        let body_text = resp.into_body().read_to_string().unwrap_or_default();
        if should_retry_without_stream_options(protocol, status, &body_text, &prepared.body) {
            if let Some(obj) = prepared.body.as_object_mut() {
                obj.remove("stream_options");
            }
            let fallback_payload = serde_json::to_vec(&prepared.body)
                .map_err(|e| AiError::Protocol(format!("序列化请求体失败：{e}")))?;
            resp = send_payload(&fallback_payload)?;
            if abort.is_aborted() {
                return Err(AiError::Cancelled);
            }
            status = resp.status().as_u16();
            if !(200..300).contains(&status) {
                let retry_body = resp.into_body().read_to_string().unwrap_or_default();
                return Err(format_http_status_error(status, &retry_body));
            }
        } else {
            return Err(format_http_status_error(status, &body_text));
        }
    }

    let mut reader = BufReader::new(resp.into_body().into_reader());
    decode_protocol_sse_stream(protocol, &mut reader, abort, on_event)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn openai_and_deepseek_sse_decoding() {
        let sse = concat!(
            "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"先思考\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"，世界\"}}],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":5}}\n\n",
            "data: [DONE]\n\n"
        );
        let mut cursor = Cursor::new(sse.as_bytes());
        let abort = AbortHandle::new();
        let mut text = String::new();
        let mut thought = String::new();
        let usage =
            decode_protocol_sse_stream(AiProtocol::OpenAiCompat, &mut cursor, &abort, &mut |ev| {
                match ev {
                    StreamEvent::Delta(s) => text.push_str(&s),
                    StreamEvent::ReasoningDelta(s) => thought.push_str(&s),
                    StreamEvent::Done(_) => {}
                }
            })
            .unwrap();
        assert_eq!(thought, "先思考");
        assert_eq!(text, "你好，世界");
        assert_eq!(usage.input_tokens, 12);
        assert_eq!(usage.output_tokens, 5);
    }

    #[test]
    fn anthropic_sse_decoding_and_url_normalization() {
        let req = ChatRequest {
            model: "claude-sonnet-4-5".into(),
            messages: vec![ChatMessage::user("Hi")],
            system_prompt: Some("Be concise".into()),
            temperature: Some(0.5),
            max_tokens: Some(128),
        };
        let built = build_anthropic_request("https://api.anthropic.com/v1", Some("sk-ant"), &req);
        assert_eq!(built.url, "https://api.anthropic.com/v1/messages");
        assert_eq!(built.body["system"], "Be concise");

        let sse = concat!(
            "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":25}}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"落笔\"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"如诗\"}}\n\n",
            "event: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":8}}\n\n",
            "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"
        );
        let mut cursor = Cursor::new(sse.as_bytes());
        let abort = AbortHandle::new();
        let mut text = String::new();
        let usage =
            decode_protocol_sse_stream(AiProtocol::Anthropic, &mut cursor, &abort, &mut |ev| {
                if let StreamEvent::Delta(s) = ev {
                    text.push_str(&s);
                }
            })
            .unwrap();
        assert_eq!(text, "落笔如诗");
        assert_eq!(usage.input_tokens, 25);
        assert_eq!(usage.output_tokens, 8);
    }

    #[test]
    fn gemini_sse_decoding_uses_header_auth() {
        let req = ChatRequest {
            model: "gemini-2.5-flash".into(),
            messages: vec![ChatMessage::user("Hello")],
            system_prompt: Some("Markdown editor".into()),
            temperature: Some(0.7),
            max_tokens: Some(64),
        };
        let built = build_gemini_request(
            "https://generativelanguage.googleapis.com/v1beta",
            Some("AIzaSecret"),
            &req,
        );
        assert!(!built.url.contains("AIzaSecret"));
        assert!(
            built
                .headers
                .iter()
                .any(|(k, v)| k == "x-goog-api-key" && v == "AIzaSecret")
        );

        let sse = concat!(
            "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Hello \"}]}}]}\n\n",
            "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"MarkVerse\"}]}}],\"usageMetadata\":{\"promptTokenCount\":9,\"candidatesTokenCount\":3}}\n\n"
        );
        let mut cursor = Cursor::new(sse.as_bytes());
        let abort = AbortHandle::new();
        let mut text = String::new();
        let usage =
            decode_protocol_sse_stream(AiProtocol::Gemini, &mut cursor, &abort, &mut |ev| {
                if let StreamEvent::Delta(s) = ev {
                    text.push_str(&s);
                }
            })
            .unwrap();
        assert_eq!(text, "Hello MarkVerse");
        assert_eq!(usage.input_tokens, 9);
        assert_eq!(usage.output_tokens, 3);
    }

    #[test]
    fn all_ai_requests_advertise_markverse_identity_and_openai_requests_usage() {
        let req = ChatRequest {
            model: "gpt-4o-mini".into(),
            messages: vec![ChatMessage::user("Hi")],
            system_prompt: None,
            temperature: Some(0.5),
            max_tokens: Some(64),
        };

        let openai = build_openai_request("https://api.openai.com/v1", Some("sk-test"), &req);
        assert_eq!(openai.body["stream"], true);
        assert_eq!(openai.body["stream_options"]["include_usage"], true);
        assert!(
            openai
                .headers
                .iter()
                .any(|(k, v)| k == "User-Agent" && v == AI_USER_AGENT)
        );
        assert!(
            openai
                .headers
                .iter()
                .any(|(k, v)| k == "X-Title" && v == AI_CLIENT_NAME)
        );

        let anthropic =
            build_anthropic_request("https://api.anthropic.com/v1", Some("sk-ant"), &req);
        assert!(
            anthropic
                .headers
                .iter()
                .any(|(k, v)| k == "User-Agent" && v == AI_USER_AGENT)
        );

        let gemini = build_gemini_request(
            "https://generativelanguage.googleapis.com/v1beta",
            Some("AIzaKey"),
            &req,
        );
        assert!(
            gemini
                .headers
                .iter()
                .any(|(k, v)| k == "User-Agent" && v == AI_USER_AGENT)
        );

        let provider = HttpAiProvider {
            protocol: AiProtocol::OpenAiCompat,
            base_url: "https://api.openai.com/v1".into(),
            api_key: Some("sk-test".into()),
            requires_api_key: false,
        };
        let list_req = provider.build_list_models_request().unwrap();
        assert!(
            list_req
                .headers
                .iter()
                .any(|(k, v)| k == "User-Agent" && v == AI_USER_AGENT)
        );
        assert!(
            list_req
                .headers
                .iter()
                .any(|(k, v)| k == "X-Title" && v == AI_CLIENT_NAME)
        );

        assert!(should_retry_without_stream_options(
            AiProtocol::OpenAiCompat,
            400,
            r#"{"error":{"message":"Unrecognized request argument supplied: stream_options"}}"#,
            &openai.body
        ));
        assert!(!should_retry_without_stream_options(
            AiProtocol::OpenAiCompat,
            401,
            "stream_options",
            &openai.body
        ));
        assert!(!should_retry_without_stream_options(
            AiProtocol::Anthropic,
            400,
            "stream_options",
            &openai.body
        ));
    }

    #[test]
    fn parses_cached_and_reasoning_usage_across_all_protocols() {
        let abort = AbortHandle::new();

        // OpenAI / vLLM / Qwen standard prompt_tokens_details.cached_tokens + reasoning_tokens
        let openai_sse = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\n",
            "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":1000,\"completion_tokens\":250,\"prompt_tokens_details\":{\"cached_tokens\":800},\"completion_tokens_details\":{\"reasoning_tokens\":90}}}\n\n",
            "data: [DONE]\n\n"
        );
        let usage = decode_protocol_sse_stream(
            AiProtocol::OpenAiCompat,
            &mut Cursor::new(openai_sse.as_bytes()),
            &abort,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(usage.input_tokens, 1000);
        assert_eq!(usage.output_tokens, 250);
        assert_eq!(usage.cached_input_tokens, 800);
        assert_eq!(usage.reasoning_tokens, 90);
        assert!((usage.cache_hit_ratio().unwrap() - 0.8).abs() < 1e-6);

        // DeepSeek prompt_cache_hit_tokens fallback
        let deepseek_sse = concat!(
            "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":500,\"completion_tokens\":100,\"prompt_cache_hit_tokens\":300}}\n\n",
            "data: [DONE]\n\n"
        );
        let ds_usage = decode_protocol_sse_stream(
            AiProtocol::OpenAiCompat,
            &mut Cursor::new(deepseek_sse.as_bytes()),
            &abort,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(ds_usage.input_tokens, 500);
        assert_eq!(ds_usage.cached_input_tokens, 300);

        // Anthropic cache_read_input_tokens + cache_creation_input_tokens
        let anthropic_sse = concat!(
            "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":100,\"cache_read_input_tokens\":700,\"cache_creation_input_tokens\":200}}}\n\n",
            "event: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":42}}\n\n",
            "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"
        );
        let ant_usage = decode_protocol_sse_stream(
            AiProtocol::Anthropic,
            &mut Cursor::new(anthropic_sse.as_bytes()),
            &abort,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(ant_usage.input_tokens, 1000);
        assert_eq!(ant_usage.cached_input_tokens, 700);
        assert_eq!(ant_usage.cache_creation_input_tokens, 200);
        assert_eq!(ant_usage.output_tokens, 42);

        // Gemini cachedContentTokenCount + thoughtsTokenCount
        let gemini_sse = "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"hi\"}]}}],\"usageMetadata\":{\"promptTokenCount\":400,\"candidatesTokenCount\":60,\"cachedContentTokenCount\":250,\"thoughtsTokenCount\":20}}\n\n";
        let gem_usage = decode_protocol_sse_stream(
            AiProtocol::Gemini,
            &mut Cursor::new(gemini_sse.as_bytes()),
            &abort,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(gem_usage.input_tokens, 400);
        assert_eq!(gem_usage.output_tokens, 60);
        assert_eq!(gem_usage.cached_input_tokens, 250);
        assert_eq!(gem_usage.reasoning_tokens, 20);
    }

    #[test]
    fn parses_model_lists_across_all_protocols() {
        let openai_body = r#"{"data":[{"id":"deepseek-reasoner"},{"id":"deepseek-chat"},{"id":"deepseek-chat"}]}"#;
        let openai = parse_models_list_response(AiProtocol::OpenAiCompat, openai_body).unwrap();
        assert_eq!(openai, vec!["deepseek-chat", "deepseek-reasoner"]);

        let anthropic_body =
            r#"{"data":[{"id":"claude-sonnet-4-5"},{"id":"claude-3-5-haiku-latest"}]}"#;
        let claude = parse_models_list_response(AiProtocol::Anthropic, anthropic_body).unwrap();
        assert_eq!(claude, vec!["claude-3-5-haiku-latest", "claude-sonnet-4-5"]);

        let gemini_body = r#"{"models":[
            {"name":"models/gemini-2.5-flash","supportedGenerationMethods":["generateContent"]},
            {"name":"models/text-embedding-004","supportedGenerationMethods":["embedContent"]},
            {"name":"models/gemini-2.5-pro","supportedGenerationMethods":["generateContent"]}
        ]}"#;
        let gemini = parse_models_list_response(AiProtocol::Gemini, gemini_body).unwrap();
        assert_eq!(gemini, vec!["gemini-2.5-flash", "gemini-2.5-pro"]);
    }

    #[test]
    fn http_status_errors_never_leak_echoed_api_keys() {
        let body = r#"{"error":{"message":"Incorrect API key provided: sk-secret123456. You can find your API key at https://platform.openai.com/account/api-keys."}}"#;
        let err = format_http_status_error(401, body);
        let msg = err.to_string();
        assert!(!msg.contains("sk-secret123456"));
        assert!(!msg.contains("platform.openai.com"));
        assert!(msg.contains("HTTP 401"));
        assert!(!redact_secrets("Bearer sk-abc123 failed").contains("sk-abc123"));
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn proxy_helpers_bypass_loopback_and_convert_socks_uris_safely() {
        assert!(is_loopback_target("http://127.0.0.1:3425/v1/models"));
        assert!(is_loopback_target("http://localhost:11434/v1/models"));
        assert!(is_loopback_target("http://[::1]:8080/v1/models"));
        assert!(!is_loopback_target("https://api.kimi.com/coding/v1/models"));

        assert!(host_matches_no_proxy(
            "https://api.kimi.com/coding/v1/models",
            "localhost,*.kimi.com"
        ));
        assert!(host_matches_no_proxy(
            "http://127.0.0.1:3425/v1/models",
            "localhost;127.*;<local>"
        ));
        assert!(!host_matches_no_proxy(
            "https://api.kimi.com/coding/v1/models",
            "localhost;127.*;<local>"
        ));

        let converted = socks_uri_as_http_connect("socks5h://127.0.0.1:2080").unwrap();
        assert_eq!(converted.protocol(), ureq::ProxyProtocol::Http);
        assert_eq!(converted.host(), "127.0.0.1");
        assert_eq!(converted.port(), 2080);

        let (local_proxy, allow_fallback) = resolve_ai_proxy("http://127.0.0.1:3425/v1/models");
        assert!(local_proxy.is_none());
        assert!(!allow_fallback);
    }

    #[test]
    fn openai_responses_request_and_sse_decoding() {
        let req = ChatRequest {
            model: "gpt-5.4".into(),
            messages: vec![ChatMessage::user("Hi")],
            system_prompt: Some("Be brief.".into()),
            temperature: Some(0.2),
            max_tokens: Some(128),
        };
        let prep =
            build_openai_responses_request("https://api.openai.com/v1", Some("sk-test"), &req);
        assert_eq!(prep.url, "https://api.openai.com/v1/responses");
        assert_eq!(prep.body["instructions"], "Be brief.");
        assert_eq!(prep.body["max_output_tokens"], 128);

        let sse = concat!(
            "event: response.reasoning_summary_text.delta\n",
            "data: {\"type\":\"response.reasoning_summary_text.delta\",\"delta\":\"think\"}\n\n",
            "event: response.output_text.delta\n",
            "data: {\"type\":\"response.output_text.delta\",\"delta\":\"Hello \"}\n\n",
            "event: response.output_text.delta\n",
            "data: {\"type\":\"response.output_text.delta\",\"delta\":\"Responses\"}\n\n",
            "event: response.completed\n",
            "data: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":14,\"output_tokens\":7,\"input_tokens_details\":{\"cached_tokens\":3}}}}\n\n",
        );
        let mut cursor = std::io::Cursor::new(sse.as_bytes());
        let abort = AbortHandle::new();
        let mut text = String::new();
        let mut reasoning = String::new();
        let usage = decode_protocol_sse_stream(
            AiProtocol::OpenAiResponses,
            &mut cursor,
            &abort,
            &mut |ev| match ev {
                StreamEvent::Delta(s) => text.push_str(&s),
                StreamEvent::ReasoningDelta(s) => reasoning.push_str(&s),
                StreamEvent::Done(_) => {}
            },
        )
        .unwrap();
        assert_eq!(reasoning, "think");
        assert_eq!(text, "Hello Responses");
        assert_eq!(usage.input_tokens, 14);
        assert_eq!(usage.output_tokens, 7);
        assert_eq!(usage.cached_input_tokens, 3);
    }
}
