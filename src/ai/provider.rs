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
#[derive(Clone, Debug)]
pub struct PreparedRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Value,
}

/// Concrete provider adapter parameterized by wire protocol, base URL, and optional API key.
#[derive(Clone, Debug)]
pub struct HttpAiProvider {
    pub protocol: AiProtocol,
    pub base_url: String,
    pub api_key: Option<String>,
    pub requires_api_key: bool,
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
            AiProtocol::OpenAiCompat => {
                let root = base.trim_end_matches("/chat/completions");
                let mut h = vec![("Accept".into(), "application/json".into())];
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
        };
        headers.push(("User-Agent".into(), "MarkVerse/1.0".into()));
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
            AiProtocol::Anthropic => Ok(build_anthropic_request(base, key, req)),
            AiProtocol::Gemini => Ok(build_gemini_request(base, key, req)),
        }
    }
}

impl AiProvider for HttpAiProvider {
    fn protocol_name(&self) -> &'static str {
        match self.protocol {
            AiProtocol::OpenAiCompat => "openai-compat",
            AiProtocol::Anthropic => "anthropic",
            AiProtocol::Gemini => "gemini",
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
        return Err(AiError::Api(msg.to_owned()));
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
            }
            if let Some(choices) = val.get("choices").and_then(Value::as_array) {
                for choice in choices {
                    if let Some(delta) = choice.get("delta") {
                        if let Some(reasoning) =
                            delta.get("reasoning_content").and_then(Value::as_str)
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
        AiProtocol::Anthropic => {
            let kind = frame
                .event
                .as_deref()
                .or_else(|| val.get("type").and_then(Value::as_str))
                .unwrap_or("");
            match kind {
                "message_start" => {
                    if let Some(u) = val.pointer("/message/usage")
                        && let Some(i) = u.get("input_tokens").and_then(Value::as_u64)
                    {
                        usage.input_tokens = i;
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
                    if let Some(o) = val.pointer("/usage/output_tokens").and_then(Value::as_u64) {
                        usage.output_tokens = o;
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
    for prefix in ["sk-", "AIza", "Bearer ", "x-api-key:"] {
        while let Some(idx) = out.find(prefix) {
            let after = idx + prefix.len();
            let end = out[after..]
                .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ')' | '}'))
                .map_or(out.len(), |off| after + off);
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
        AiProtocol::OpenAiCompat | AiProtocol::Anthropic => {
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
fn execute_http_list_models(
    protocol: AiProtocol,
    prepared: PreparedRequest,
    abort: &AbortHandle,
) -> Result<Vec<String>, AiError> {
    use std::time::Duration;

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(12)))
        .timeout_recv_response(Some(Duration::from_secs(20)))
        .timeout_global(Some(Duration::from_secs(25)))
        .http_status_as_error(false)
        .build()
        .into();

    let mut req = agent.get(&prepared.url);
    for (k, v) in &prepared.headers {
        req = req.header(k.as_str(), v.as_str());
    }

    let resp = req.call().map_err(|e| {
        if abort.is_aborted() {
            AiError::Cancelled
        } else {
            AiError::Network(format!("获取模型列表失败：{e}"))
        }
    })?;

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

#[cfg(feature = "desktop")]
fn execute_http_sse(
    protocol: AiProtocol,
    prepared: PreparedRequest,
    abort: &AbortHandle,
    on_event: &mut dyn FnMut(StreamEvent),
) -> Result<Usage, AiError> {
    use std::{io::BufReader, time::Duration};

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .timeout_recv_body(Some(Duration::from_secs(180)))
        .http_status_as_error(false)
        .build()
        .into();

    let mut req_builder = agent.post(&prepared.url);
    for (k, v) in &prepared.headers {
        req_builder = req_builder.header(k.as_str(), v.as_str());
    }

    let payload = serde_json::to_vec(&prepared.body)
        .map_err(|e| AiError::Protocol(format!("序列化请求体失败：{e}")))?;

    let resp = req_builder.send(&payload).map_err(|e| {
        if abort.is_aborted() {
            AiError::Cancelled
        } else {
            AiError::Network(format!("无法连接 AI 服务：{e}"))
        }
    })?;

    if abort.is_aborted() {
        return Err(AiError::Cancelled);
    }

    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        let body_text = resp.into_body().read_to_string().unwrap_or_default();
        return Err(format_http_status_error(status, &body_text));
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
}
