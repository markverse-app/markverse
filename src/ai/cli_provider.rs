//! Local CLI AI provider (`claude`, `codex`, `gemini`, `opencode`).
//!
//! Enables users who already manage AI accounts, proxies, and models via local
//! CLI tools or switchers such as `ccs` or `magpie` to use MarkVerse's AI
//! assistant directly without duplicating API keys or Base URLs.
//!
//! Safety boundaries:
//! - Prompts are piped via `stdin` (never shell-interpolated).
//! - Subprocesses run in `std::env::temp_dir()` with read-only / no-tool flags
//!   so external CLI agents cannot mutate the user's writing workspace.
//! - Subprocess execution is strictly compiled under `#[cfg(feature = "desktop")]`;
//!   command builders and NDJSON stream parsers are pure and unit-tested offline.

use super::{
    AbortHandle, AiError, ChatRequest, ChatRole, ProbeResult, StreamEvent, Usage,
    provider::AiProvider, registry::ai_preset,
};
use crate::preferences::{AiProviderPresetId, LOCAL_CLI_DEFAULT_MODEL};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Supported local CLI AI agent families.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LocalCliKind {
    Claude,
    Codex,
    Gemini,
    Antigravity,
    OpenCode,
}

impl LocalCliKind {
    pub fn from_preset(preset: AiProviderPresetId) -> Option<Self> {
        match preset {
            AiProviderPresetId::ClaudeCli => Some(Self::Claude),
            AiProviderPresetId::CodexCli => Some(Self::Codex),
            AiProviderPresetId::GeminiCli => Some(Self::Gemini),
            AiProviderPresetId::AntigravityCli => Some(Self::Antigravity),
            AiProviderPresetId::OpenCodeCli => Some(Self::OpenCode),
            _ => None,
        }
    }

    pub fn preset(self) -> AiProviderPresetId {
        match self {
            Self::Claude => AiProviderPresetId::ClaudeCli,
            Self::Codex => AiProviderPresetId::CodexCli,
            Self::Gemini => AiProviderPresetId::GeminiCli,
            Self::Antigravity => AiProviderPresetId::AntigravityCli,
            Self::OpenCode => AiProviderPresetId::OpenCodeCli,
        }
    }

    pub fn default_command(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Gemini => "gemini",
            Self::Antigravity => "agy",
            Self::OpenCode => "opencode",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code CLI",
            Self::Codex => "Codex CLI",
            Self::Gemini => "Gemini CLI",
            Self::Antigravity => "Antigravity CLI",
            Self::OpenCode => "OpenCode CLI",
        }
    }
}

/// Prepared local CLI invocation (pure and unit-testable without spawning).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CliInvocation {
    pub program: String,
    pub args: Vec<String>,
    pub stdin_prompt: String,
}

/// Returns `true` when `model` means "follow the CLI's own default model"
/// (e.g. managed externally by `ccs` or `magpie`).
pub fn is_cli_default_model(model: &str) -> bool {
    let trimmed = model.trim();
    trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case(LOCAL_CLI_DEFAULT_MODEL)
        || trimmed.eq_ignore_ascii_case("auto")
}

/// Format system prompt and message history into a clean, self-contained prompt
/// sent over `stdin` (avoids Windows `.cmd` shim quoting issues and arg length limits).
pub fn format_cli_prompt(req: &ChatRequest) -> String {
    let mut out = String::new();
    if let Some(sys) = req
        .system_prompt
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        out.push_str("<system_instructions>\n");
        out.push_str(sys);
        out.push_str("\n</system_instructions>\n\n");
    }

    let non_system: Vec<_> = req
        .messages
        .iter()
        .filter(|m| m.role != ChatRole::System)
        .collect();
    if non_system.len() == 1 && non_system[0].role == ChatRole::User {
        out.push_str(non_system[0].content.trim());
    } else {
        for (idx, msg) in non_system.iter().enumerate() {
            if idx > 0 {
                out.push_str("\n\n");
            }
            let tag = match msg.role {
                ChatRole::User => "User",
                ChatRole::Assistant => "Assistant",
                ChatRole::System => "System",
            };
            out.push_str(tag);
            out.push_str(":\n");
            out.push_str(msg.content.trim());
        }
    }
    out
}

/// Build the exact program, read-only arguments, and `stdin` payload for a local CLI tool.
pub fn build_cli_invocation(kind: LocalCliKind, command: &str, req: &ChatRequest) -> CliInvocation {
    let program = {
        let trimmed = command.trim();
        if trimmed.is_empty() {
            kind.default_command().to_owned()
        } else {
            trimmed.to_owned()
        }
    };
    let explicit_model = (!is_cli_default_model(&req.model)).then(|| req.model.trim().to_owned());
    let mut args: Vec<String> = Vec::new();

    let mut stdin_prompt = format_cli_prompt(req);
    match kind {
        LocalCliKind::Claude => {
            args.extend([
                "-p".to_owned(),
                "--output-format".to_owned(),
                "stream-json".to_owned(),
                "--verbose".to_owned(),
                "--include-partial-messages".to_owned(),
                "--tools".to_owned(),
                String::new(),
                "--no-session-persistence".to_owned(),
                "--setting-sources".to_owned(),
                "user".to_owned(),
            ]);
            if let Some(m) = explicit_model {
                args.push("--model".to_owned());
                args.push(m);
            }
        }
        LocalCliKind::Codex => {
            args.extend([
                "exec".to_owned(),
                "--json".to_owned(),
                "--sandbox".to_owned(),
                "read-only".to_owned(),
                "--skip-git-repo-check".to_owned(),
            ]);
            if let Some(m) = explicit_model {
                args.push("-m".to_owned());
                args.push(m);
            }
            args.push("-".to_owned());
        }
        LocalCliKind::Gemini => {
            args.extend(["--output-format".to_owned(), "stream-json".to_owned()]);
            if let Some(m) = explicit_model {
                args.push("-m".to_owned());
                args.push(m);
            }
        }
        LocalCliKind::Antigravity => {
            args.extend([
                "--output-format".to_owned(),
                "stream-json".to_owned(),
                "--disable-slash-commands".to_owned(),
                "--print-timeout".to_owned(),
                "180s".to_owned(),
            ]);
            if let Some(m) = explicit_model {
                args.push("--model".to_owned());
                args.push(m);
            }
            args.push("--print".to_owned());
            args.push(std::mem::take(&mut stdin_prompt));
        }
        LocalCliKind::OpenCode => {
            args.extend(["run".to_owned(), "--format".to_owned(), "json".to_owned()]);
            if let Some(m) = explicit_model {
                args.push("--model".to_owned());
                args.push(m);
            }
        }
    }

    CliInvocation {
        program,
        args,
        stdin_prompt,
    }
}

/// Incremental NDJSON stream parser for local CLI stdout lines.
#[derive(Debug)]
pub struct CliStreamParser {
    kind: LocalCliKind,
    saw_text_delta: bool,
    usage: Usage,
}

impl CliStreamParser {
    pub fn new(kind: LocalCliKind) -> Self {
        Self {
            kind,
            saw_text_delta: false,
            usage: Usage::default(),
        }
    }

    pub fn usage(&self) -> Usage {
        self.usage
    }

    pub fn saw_text_delta(&self) -> bool {
        self.saw_text_delta
    }

    /// Parse a single stdout line, emitting `Delta` / `ReasoningDelta` events.
    pub fn parse_line(
        &mut self,
        raw_line: &str,
        on_event: &mut dyn FnMut(StreamEvent),
    ) -> Result<(), AiError> {
        let line = raw_line.trim();
        if line.is_empty() {
            return Ok(());
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            // Ignore non-JSON diagnostic banners (e.g. update notices on stdout).
            return Ok(());
        };
        match self.kind {
            LocalCliKind::Claude => self.parse_claude_event(&v, on_event),
            LocalCliKind::Codex => self.parse_codex_event(&v, on_event),
            LocalCliKind::Gemini => self.parse_gemini_event(&v, on_event),
            LocalCliKind::Antigravity => self.parse_antigravity_event(&v, on_event),
            LocalCliKind::OpenCode => self.parse_opencode_event(&v, on_event),
        }
    }

    fn emit_text(&mut self, text: &str, on_event: &mut dyn FnMut(StreamEvent)) {
        if !text.is_empty() {
            self.saw_text_delta = true;
            on_event(StreamEvent::Delta(text.to_owned()));
        }
    }

    fn emit_reasoning(&mut self, text: &str, on_event: &mut dyn FnMut(StreamEvent)) {
        if !text.is_empty() {
            on_event(StreamEvent::ReasoningDelta(text.to_owned()));
        }
    }

    fn parse_claude_event(
        &mut self,
        v: &Value,
        on_event: &mut dyn FnMut(StreamEvent),
    ) -> Result<(), AiError> {
        let ev_type = v.get("type").and_then(Value::as_str).unwrap_or("");
        match ev_type {
            "stream_event" => {
                if let Some(ev) = v.get("event") {
                    let inner_type = ev.get("type").and_then(Value::as_str).unwrap_or("");
                    if inner_type == "content_block_delta"
                        && let Some(delta) = ev.get("delta")
                    {
                        match delta.get("type").and_then(Value::as_str) {
                            Some("text_delta") => {
                                if let Some(t) = delta.get("text").and_then(Value::as_str) {
                                    self.emit_text(t, on_event);
                                }
                            }
                            Some("thinking_delta") => {
                                if let Some(t) = delta.get("thinking").and_then(Value::as_str) {
                                    self.emit_reasoning(t, on_event);
                                }
                            }
                            _ => {}
                        }
                    } else if inner_type == "message_delta"
                        && let Some(u) = ev.get("usage")
                        && let Some(o) = u.get("output_tokens").and_then(Value::as_u64)
                    {
                        self.usage.output_tokens = o;
                    } else if inner_type == "message_start"
                        && let Some(u) = ev.pointer("/message/usage")
                        && let Some(i) = u.get("input_tokens").and_then(Value::as_u64)
                    {
                        self.usage.input_tokens = i;
                    }
                }
            }
            "assistant" => {
                // Fallback for Claude CLI versions or invocations without partial-message deltas.
                if !self.saw_text_delta
                    && let Some(arr) = v.pointer("/message/content").and_then(Value::as_array)
                {
                    for item in arr {
                        match item.get("type").and_then(Value::as_str) {
                            Some("text") => {
                                if let Some(t) = item.get("text").and_then(Value::as_str) {
                                    self.emit_text(t, on_event);
                                }
                            }
                            Some("thinking") => {
                                if let Some(t) = item.get("thinking").and_then(Value::as_str) {
                                    self.emit_reasoning(t, on_event);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            "result" => {
                if v.get("is_error").and_then(Value::as_bool) == Some(true) {
                    let msg = v
                        .get("result")
                        .and_then(Value::as_str)
                        .unwrap_or("Claude Code CLI returned an error");
                    return Err(AiError::Api(msg.to_owned()));
                }
                if let Some(u) = v.get("usage") {
                    if let Some(i) = u.get("input_tokens").and_then(Value::as_u64) {
                        self.usage.input_tokens = i;
                    }
                    if let Some(o) = u.get("output_tokens").and_then(Value::as_u64) {
                        self.usage.output_tokens = o;
                    }
                }
                if !self.saw_text_delta
                    && let Some(res) = v.get("result").and_then(Value::as_str)
                {
                    self.emit_text(res, on_event);
                }
            }
            "error" => {
                let msg = extract_error_message(v, "Claude Code CLI error");
                return Err(AiError::Api(msg));
            }
            _ => {}
        }
        Ok(())
    }

    fn parse_codex_event(
        &mut self,
        v: &Value,
        on_event: &mut dyn FnMut(StreamEvent),
    ) -> Result<(), AiError> {
        let ev_type = v.get("type").and_then(Value::as_str).unwrap_or("");
        match ev_type {
            "item.delta" | "agent_message.delta" | "response.output_text.delta" => {
                if let Some(t) = v
                    .get("delta")
                    .and_then(Value::as_str)
                    .or_else(|| v.get("text").and_then(Value::as_str))
                {
                    self.emit_text(t, on_event);
                }
            }
            "item.completed" => {
                if let Some(item) = v.get("item") {
                    let item_type = item.get("type").and_then(Value::as_str).unwrap_or("");
                    if matches!(item_type, "agent_message" | "message") {
                        if !self.saw_text_delta {
                            if let Some(t) = item.get("text").and_then(Value::as_str) {
                                self.emit_text(t, on_event);
                            } else if let Some(arr) = item.get("content").and_then(Value::as_array)
                            {
                                for part in arr {
                                    if let Some(t) = part.get("text").and_then(Value::as_str) {
                                        self.emit_text(t, on_event);
                                    }
                                }
                            }
                        }
                    } else if item_type == "reasoning"
                        && let Some(t) = item.get("text").and_then(Value::as_str)
                    {
                        self.emit_reasoning(t, on_event);
                    }
                }
            }
            "turn.completed" => {
                if let Some(u) = v.get("usage") {
                    if let Some(i) = u.get("input_tokens").and_then(Value::as_u64) {
                        self.usage.input_tokens = i;
                    }
                    if let Some(o) = u.get("output_tokens").and_then(Value::as_u64) {
                        self.usage.output_tokens = o;
                    }
                }
            }
            "error" | "turn.failed" => {
                let msg = extract_error_message(v, "Codex CLI error");
                return Err(AiError::Api(msg));
            }
            _ => {}
        }
        Ok(())
    }

    fn parse_gemini_event(
        &mut self,
        v: &Value,
        on_event: &mut dyn FnMut(StreamEvent),
    ) -> Result<(), AiError> {
        let ev_type = v.get("type").and_then(Value::as_str).unwrap_or("");
        match ev_type {
            "message" => {
                let role = v.get("role").and_then(Value::as_str).unwrap_or("");
                if matches!(role, "assistant" | "model")
                    && let Some(t) = v.get("content").and_then(Value::as_str)
                {
                    self.emit_text(t, on_event);
                }
            }
            "result" => {
                if v.get("status").and_then(Value::as_str) == Some("error") {
                    let msg = extract_error_message(v, "Gemini CLI error");
                    return Err(AiError::Api(msg));
                }
                if let Some(stats) = v.get("stats") {
                    if let Some(i) = stats.get("input_tokens").and_then(Value::as_u64) {
                        self.usage.input_tokens = i;
                    }
                    if let Some(o) = stats.get("output_tokens").and_then(Value::as_u64) {
                        self.usage.output_tokens = o;
                    }
                }
            }
            "error" => {
                let msg = extract_error_message(v, "Gemini CLI error");
                return Err(AiError::Api(msg));
            }
            _ => {}
        }
        Ok(())
    }

    fn parse_antigravity_event(
        &mut self,
        v: &Value,
        on_event: &mut dyn FnMut(StreamEvent),
    ) -> Result<(), AiError> {
        let ev_type = v.get("event").and_then(Value::as_str).unwrap_or("");
        match ev_type {
            "step_update" => {
                if let Some(su) = v.get("step_update") {
                    if let Some(t) = su.get("thinking_delta").and_then(Value::as_str) {
                        self.emit_reasoning(t, on_event);
                    }
                    if let Some(t) = su.get("text_delta").and_then(Value::as_str) {
                        self.emit_text(t, on_event);
                    }
                    if let Some(u) = su.get("usage") {
                        self.apply_agy_usage(u);
                    }
                }
            }
            "result" => {
                if let Some(res) = v.get("result") {
                    let status = res.get("status").and_then(Value::as_str).unwrap_or("");
                    if !status.is_empty() && !status.eq_ignore_ascii_case("SUCCESS") {
                        let msg = extract_error_message(res, "Antigravity CLI error");
                        return Err(AiError::Api(msg));
                    }
                    if let Some(u) = res.get("usage") {
                        self.apply_agy_usage(u);
                    }
                    if !self.saw_text_delta
                        && let Some(text) = res.get("response").and_then(Value::as_str)
                    {
                        self.emit_text(text, on_event);
                    }
                }
            }
            "error" => {
                let msg = extract_error_message(v, "Antigravity CLI error");
                return Err(AiError::Api(msg));
            }
            _ => {}
        }
        Ok(())
    }

    fn apply_agy_usage(&mut self, u: &Value) {
        if let Some(i) = u.get("input_tokens").and_then(Value::as_u64) {
            self.usage.input_tokens = i;
        }
        if let Some(o) = u.get("output_tokens").and_then(Value::as_u64) {
            self.usage.output_tokens = o;
        }
        if let Some(c) = u.get("cache_read_tokens").and_then(Value::as_u64) {
            self.usage.cached_input_tokens = c;
        }
        if let Some(r) = u.get("thinking_tokens").and_then(Value::as_u64) {
            self.usage.reasoning_tokens = r;
        }
    }

    fn parse_opencode_event(
        &mut self,
        v: &Value,
        on_event: &mut dyn FnMut(StreamEvent),
    ) -> Result<(), AiError> {
        let ev_type = v.get("type").and_then(Value::as_str).unwrap_or("");
        match ev_type {
            "text" => {
                if let Some(t) = v
                    .pointer("/part/text")
                    .and_then(Value::as_str)
                    .or_else(|| v.get("text").and_then(Value::as_str))
                {
                    self.emit_text(t, on_event);
                }
            }
            "reasoning" => {
                if let Some(t) = v
                    .pointer("/part/text")
                    .and_then(Value::as_str)
                    .or_else(|| v.get("text").and_then(Value::as_str))
                {
                    self.emit_reasoning(t, on_event);
                }
            }
            "step_finish" => {
                if let Some(tokens) = v.pointer("/part/tokens") {
                    if let Some(i) = tokens.get("input").and_then(Value::as_u64) {
                        self.usage.input_tokens = i;
                    }
                    if let Some(o) = tokens.get("output").and_then(Value::as_u64) {
                        self.usage.output_tokens = o;
                    }
                }
            }
            "error" => {
                let msg = extract_error_message(v, "OpenCode CLI error");
                return Err(AiError::Api(msg));
            }
            _ => {}
        }
        Ok(())
    }
}

fn extract_error_message(v: &Value, fallback: &str) -> String {
    v.pointer("/error/message")
        .and_then(Value::as_str)
        .or_else(|| v.get("message").and_then(Value::as_str))
        .or_else(|| v.get("error").and_then(Value::as_str))
        .unwrap_or(fallback)
        .to_owned()
}

/// Extra directories searched when locating locally installed CLI binaries
/// (important for GUI launches on macOS/Linux where shell `PATH` isn't inherited,
/// and for global npm/cargo/local installs on Windows).
fn extra_cli_search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            dirs.push(PathBuf::from(appdata).join("npm"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let local_p = PathBuf::from(&local);
            dirs.push(local_p.join("agy").join("bin"));
            dirs.push(local_p.join("Programs"));
            dirs.push(local_p.join("pnpm"));
            dirs.push(local_p.join("Microsoft").join("WinGet").join("Links"));
        }
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            let home = PathBuf::from(profile);
            dirs.push(home.join(".local").join("bin"));
            dirs.push(home.join(".cargo").join("bin"));
            dirs.push(home.join(".bun").join("bin"));
            dirs.push(home.join("scoop").join("shims"));
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        dirs.push(PathBuf::from("/opt/homebrew/bin"));
        dirs.push(PathBuf::from("/usr/local/bin"));
        if let Some(home) = std::env::var_os("HOME") {
            let home = PathBuf::from(home);
            dirs.push(home.join(".local").join("bin"));
            dirs.push(home.join(".npm-global").join("bin"));
            dirs.push(home.join(".bun").join("bin"));
            dirs.push(home.join(".cargo").join("bin"));
            dirs.push(home.join(".volta").join("bin"));
            dirs.push(home.join(".asdf").join("shims"));
            dirs.push(home.join(".mise").join("shims"));
        }
    }
    dirs
}

/// Expand a leading `~/` or `~\` using the user's home directory.
fn expand_home_prefix(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\"))
        && let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))
    {
        return PathBuf::from(home).join(rest);
    }
    PathBuf::from(raw)
}

/// Resolve a CLI command name, explicit file path, or directory containing the CLI binary.
pub fn detect_cli_binary(command: &str) -> Option<PathBuf> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return None;
    }
    let expanded = expand_home_prefix(trimmed);
    let path = expanded.as_path();
    if path.components().count() > 1 || path.is_absolute() {
        if path.is_file() {
            return Some(expanded);
        }
        if path.is_dir() {
            for bin in ["claude", "codex", "gemini", "agy", "opencode"] {
                if let Some(found) = find_in_dir(path, bin) {
                    return Some(found);
                }
            }
        }
        return None;
    }

    let mut search_dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    for extra in extra_cli_search_dirs() {
        if !search_dirs.contains(&extra) {
            search_dirs.push(extra);
        }
    }

    for dir in search_dirs {
        if let Some(found) = find_in_dir(&dir, trimmed) {
            return Some(found);
        }
    }
    None
}

fn find_in_dir(dir: &Path, name: &str) -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let exts: &[&str] = if Path::new(name).extension().is_some() {
        &[""]
    } else {
        &[".exe", ".cmd", ".bat", ""]
    };
    #[cfg(not(target_os = "windows"))]
    let exts: &[&str] = &[""];

    for ext in exts {
        let candidate = if ext.is_empty() {
            dir.join(name)
        } else {
            dir.join(format!("{name}{ext}"))
        };
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// RAII isolated empty working directory per CLI invocation so stray `.claude`/`.git` files
/// in the shared temp folder never affect execution, cleaned up automatically on drop.
#[cfg(feature = "desktop")]
struct IsolatedCliCwd {
    path: PathBuf,
}

#[cfg(feature = "desktop")]
impl IsolatedCliCwd {
    fn create() -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("markverse-cli-{}-{id}", std::process::id()));
        if std::fs::create_dir_all(&dir).is_ok() {
            dir
        } else {
            std::env::temp_dir()
        }
    }

    fn new() -> Self {
        Self {
            path: Self::create(),
        }
    }
}

#[cfg(feature = "desktop")]
impl Drop for IsolatedCliCwd {
    fn drop(&mut self) {
        if self.path != std::env::temp_dir() {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

/// On Windows, unwrap global npm `.cmd`/`.bat` shims directly to `node <entry.js>` so
/// `child.kill()` terminates `node.exe` cleanly without leaving orphan processes behind `cmd.exe`.
#[cfg(all(feature = "desktop", target_os = "windows"))]
fn unwrap_windows_npm_shim(kind: LocalCliKind, program: &Path) -> Option<(String, Vec<String>)> {
    let ext = program.extension()?.to_str()?.to_ascii_lowercase();
    if ext != "cmd" && ext != "bat" {
        return None;
    }
    let parent = program.parent()?;
    let rel_candidates: &[&[&str]] = match kind {
        LocalCliKind::Claude => &[&["node_modules", "@anthropic-ai", "claude-code", "cli.js"]],
        LocalCliKind::Codex => &[&["node_modules", "@openai", "codex", "bin", "codex.js"]],
        LocalCliKind::Gemini => &[&["node_modules", "@google", "gemini-cli", "dist", "index.js"]],
        LocalCliKind::Antigravity => &[],
        LocalCliKind::OpenCode => &[&["node_modules", "opencode-ai", "bin", "opencode"]],
    };
    for rel in rel_candidates {
        let mut entry = parent.to_path_buf();
        for seg in *rel {
            entry.push(seg);
        }
        if entry.is_file() {
            let bundled_node = parent.join("node.exe");
            let node = if bundled_node.is_file() {
                bundled_node.to_string_lossy().into_owned()
            } else {
                "node".to_owned()
            };
            return Some((node, vec![entry.to_string_lossy().into_owned()]));
        }
    }
    None
}

/// Local CLI provider implementing [`AiProvider`].
#[derive(Clone, Debug)]
pub struct CliAiProvider {
    pub kind: LocalCliKind,
    /// Optional user-overridden executable path or command name (empty = default binary name).
    pub command: String,
}

impl CliAiProvider {
    pub fn effective_command(&self) -> &str {
        let trimmed = self.command.trim();
        if trimmed.is_empty() {
            self.kind.default_command()
        } else {
            trimmed
        }
    }
}

impl AiProvider for CliAiProvider {
    fn protocol_name(&self) -> &'static str {
        "local-cli"
    }

    #[cfg(feature = "desktop")]
    fn stream(
        &self,
        req: &ChatRequest,
        abort: &AbortHandle,
        on_event: &mut dyn FnMut(StreamEvent),
    ) -> Result<Usage, AiError> {
        use std::io::{BufRead, BufReader, Read, Write};
        use std::process::{Command, Stdio};
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        if abort.is_aborted() {
            return Err(AiError::Cancelled);
        }

        let cmd_name = self.effective_command();
        let resolved = detect_cli_binary(cmd_name).ok_or_else(|| {
            AiError::Config(format!(
                "未找到本地命令「{cmd_name}」。请确认已安装 {}，或在渠道设置中填写完整可执行路径。",
                self.kind.display_name()
            ))
        })?;

        let inv = build_cli_invocation(self.kind, &resolved.to_string_lossy(), req);
        let isolated_cwd = IsolatedCliCwd::new();

        #[cfg(target_os = "windows")]
        let (spawn_prog, prefix_args) = unwrap_windows_npm_shim(self.kind, &resolved)
            .unwrap_or_else(|| (inv.program.clone(), Vec::new()));
        #[cfg(not(target_os = "windows"))]
        let (spawn_prog, prefix_args) = (inv.program.clone(), Vec::<String>::new());

        let mut command = Command::new(&spawn_prog);
        command
            .args(&prefix_args)
            .args(&inv.args)
            .current_dir(&isolated_cwd.path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        if self.kind == LocalCliKind::OpenCode {
            command.env("OPENCODE_DISABLE_PROJECT_CONFIG", "1");
        }

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }

        // Prepend the resolved binary's parent dir + common dirs to PATH so sibling `node`
        // runtimes (nvm / volta / Homebrew / npm) always resolve reliably.
        {
            let mut paths: Vec<PathBuf> = Vec::new();
            if let Some(parent) = resolved.parent()
                && !parent.as_os_str().is_empty()
            {
                paths.push(parent.to_path_buf());
            }
            if let Some(existing) = std::env::var_os("PATH") {
                for p in std::env::split_paths(&existing) {
                    if !paths.contains(&p) {
                        paths.push(p);
                    }
                }
            }
            for extra in extra_cli_search_dirs() {
                if !paths.contains(&extra) {
                    paths.push(extra);
                }
            }
            if let Ok(joined) = std::env::join_paths(paths) {
                command.env("PATH", joined);
            }
        }

        let mut child = command.spawn().map_err(|e| {
            AiError::Network(format!(
                "启动本地 CLI「{}」失败：{e}",
                self.kind.display_name()
            ))
        })?;

        // Write prompt on a dedicated thread so large prompts never deadlock against stdout.
        if let Some(mut stdin) = child.stdin.take() {
            let payload = inv.stdin_prompt;
            std::thread::spawn(move || {
                let _ = stdin.write_all(payload.as_bytes());
                let _ = stdin.flush();
            });
        }

        // Drain stderr concurrently (bounded to 8 KiB) for clear error diagnostics.
        let stderr_handle = child.stderr.take().map(|stderr| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = stderr.take(8 * 1024).read_to_end(&mut buf);
                String::from_utf8_lossy(&buf).trim().to_owned()
            })
        });

        let stdout = child.stdout.take().ok_or_else(|| {
            let _ = child.kill();
            let _ = child.wait();
            AiError::Network("无法读取本地 CLI 输出流".into())
        })?;

        let (tx, rx) = mpsc::channel::<std::io::Result<String>>();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => break,
                    Ok(_) => {
                        if tx.send(Ok(std::mem::take(&mut line))).is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        break;
                    }
                }
            }
        });

        let mut parser = CliStreamParser::new(self.kind);
        let deadline = Instant::now() + Duration::from_secs(180);
        let mut stream_err: Option<AiError> = None;

        loop {
            if abort.is_aborted() {
                let _ = child.kill();
                let _ = child.wait();
                return Err(AiError::Cancelled);
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(AiError::Network(format!(
                    "{} 响应超时（超过 180 秒）",
                    self.kind.display_name()
                )));
            }
            match rx.recv_timeout(Duration::from_millis(120)) {
                Ok(Ok(line)) => {
                    if let Err(err) = parser.parse_line(&line, on_event) {
                        stream_err = Some(err);
                        let _ = child.kill();
                        break;
                    }
                }
                Ok(Err(io_err)) => {
                    stream_err = Some(AiError::Network(format!("读取本地 CLI 输出失败：{io_err}")));
                    let _ = child.kill();
                    break;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }

        let status = child.wait();
        let stderr_text = stderr_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();

        if let Some(err) = stream_err {
            return Err(err);
        }

        match status {
            Ok(st) if !st.success() && !parser.saw_text_delta() => {
                let detail = if stderr_text.is_empty() {
                    format!("退出码 {}", st.code().unwrap_or(-1))
                } else {
                    stderr_text
                };
                return Err(AiError::Api(format!(
                    "{} 执行失败：{detail}",
                    self.kind.display_name()
                )));
            }
            Err(e) if !parser.saw_text_delta() => {
                return Err(AiError::Network(format!("等待本地 CLI 结束失败：{e}")));
            }
            _ => {}
        }

        let usage = parser.usage();
        on_event(StreamEvent::Done(usage));
        Ok(usage)
    }

    #[cfg(not(feature = "desktop"))]
    fn stream(
        &self,
        _req: &ChatRequest,
        _abort: &AbortHandle,
        _on_event: &mut dyn FnMut(StreamEvent),
    ) -> Result<Usage, AiError> {
        Err(AiError::Config(
            "Local CLI AI requires the `desktop` feature".into(),
        ))
    }

    fn list_models(&self, _abort: &AbortHandle) -> Result<Vec<String>, AiError> {
        #[cfg(feature = "desktop")]
        if self.kind == LocalCliKind::Antigravity
            && let Some(bin) = detect_cli_binary(self.effective_command())
        {
            let mut cmd = std::process::Command::new(&bin);
            cmd.arg("models");
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000);
            }
            if let Ok(out) = cmd.output()
                && out.status.success()
            {
                let parsed = parse_agy_models_output(&String::from_utf8_lossy(&out.stdout));
                if !parsed.is_empty() {
                    let mut all = vec![LOCAL_CLI_DEFAULT_MODEL.to_owned()];
                    for m in parsed {
                        if !all.contains(&m) {
                            all.push(m);
                        }
                    }
                    return Ok(all);
                }
            }
        }

        let preset = ai_preset(self.kind.preset());
        Ok(preset
            .suggested_models
            .iter()
            .map(|m| (*m).to_owned())
            .collect())
    }

    fn probe(&self, model: &str, abort: &AbortHandle) -> Result<ProbeResult, AiError> {
        let started = std::time::Instant::now();
        let probe_req = ChatRequest {
            model: model.to_owned(),
            messages: vec![super::ChatMessage::user("Reply with a single word: OK")],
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
            model: if is_cli_default_model(model) {
                LOCAL_CLI_DEFAULT_MODEL.to_owned()
            } else {
                model.to_owned()
            },
            reply_preview: preview.trim().to_owned(),
        })
    }
}

/// Parse tab-separated `agy models` stdout lines (`<model-id>\t<Display Name>`).
pub fn parse_agy_models_output(stdout: &str) -> Vec<String> {
    let mut models = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("Fetching ") {
            continue;
        }
        let id = trimmed.split('\t').next().map(str::trim).unwrap_or("");
        if !id.is_empty()
            && !id.contains(' ')
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/'))
            && !models.iter().any(|m| m == id)
        {
            models.push(id.to_owned());
        }
    }
    models
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::ChatMessage;

    fn sample_request(model: &str) -> ChatRequest {
        ChatRequest {
            model: model.into(),
            messages: vec![ChatMessage::user("Summarize this paragraph.")],
            system_prompt: Some("Be concise.".into()),
            temperature: Some(0.3),
            max_tokens: Some(256),
        }
    }

    #[test]
    fn claude_invocation_is_read_only_and_omits_default_model() {
        let inv = build_cli_invocation(LocalCliKind::Claude, "", &sample_request("default"));
        assert_eq!(inv.program, "claude");
        assert!(inv.args.contains(&"--output-format".to_owned()));
        assert!(inv.args.contains(&"stream-json".to_owned()));
        assert!(inv.args.contains(&"--tools".to_owned()));
        assert!(inv.args.contains(&"--no-session-persistence".to_owned()));
        assert!(!inv.args.contains(&"--model".to_owned()));
        assert!(inv.stdin_prompt.contains("Be concise."));
        assert!(inv.stdin_prompt.contains("Summarize this paragraph."));
    }

    #[test]
    fn claude_invocation_passes_explicit_model_override() {
        let inv = build_cli_invocation(
            LocalCliKind::Claude,
            "/opt/bin/claude",
            &sample_request("claude-sonnet-4-5"),
        );
        assert_eq!(inv.program, "/opt/bin/claude");
        let idx = inv.args.iter().position(|a| a == "--model").unwrap();
        assert_eq!(inv.args[idx + 1], "claude-sonnet-4-5");
    }

    #[test]
    fn codex_invocation_uses_read_only_sandbox_and_stdin() {
        let inv = build_cli_invocation(LocalCliKind::Codex, "", &sample_request("gpt-5.4"));
        assert_eq!(inv.program, "codex");
        assert_eq!(inv.args[0], "exec");
        assert!(inv.args.contains(&"--json".to_owned()));
        assert!(inv.args.contains(&"read-only".to_owned()));
        assert!(inv.args.contains(&"--skip-git-repo-check".to_owned()));
        assert_eq!(inv.args.last().map(String::as_str), Some("-"));
        let idx = inv.args.iter().position(|a| a == "-m").unwrap();
        assert_eq!(inv.args[idx + 1], "gpt-5.4");
    }

    #[test]
    fn parses_claude_stream_json_deltas_and_thinking() {
        let mut parser = CliStreamParser::new(LocalCliKind::Claude);
        let mut text = String::new();
        let mut thinking = String::new();
        let lines = [
            r#"{"type":"stream_event","event":{"type":"message_start","message":{"usage":{"input_tokens":42}}}}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"plan"}}}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hello "}}}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"world"}}}"#,
            r#"{"type":"result","is_error":false,"result":"Hello world","usage":{"input_tokens":42,"output_tokens":12}}"#,
        ];
        for line in lines {
            parser
                .parse_line(line, &mut |ev| match ev {
                    StreamEvent::Delta(s) => text.push_str(&s),
                    StreamEvent::ReasoningDelta(s) => thinking.push_str(&s),
                    StreamEvent::Done(_) => {}
                })
                .unwrap();
        }
        assert_eq!(thinking, "plan");
        assert_eq!(text, "Hello world");
        assert_eq!(parser.usage().input_tokens, 42);
        assert_eq!(parser.usage().output_tokens, 12);
    }

    #[test]
    fn parses_codex_gemini_and_opencode_streams() {
        let mut codex = CliStreamParser::new(LocalCliKind::Codex);
        let mut out = String::new();
        codex
            .parse_line(
                r#"{"type":"item.completed","item":{"type":"agent_message","text":"Codex OK"}}"#,
                &mut |ev| {
                    if let StreamEvent::Delta(s) = ev {
                        out.push_str(&s);
                    }
                },
            )
            .unwrap();
        codex
            .parse_line(
                r#"{"type":"turn.completed","usage":{"input_tokens":10,"output_tokens":5}}"#,
                &mut |_| {},
            )
            .unwrap();
        assert_eq!(out, "Codex OK");
        assert_eq!(codex.usage().output_tokens, 5);

        let mut gemini = CliStreamParser::new(LocalCliKind::Gemini);
        let mut g_out = String::new();
        gemini
            .parse_line(
                r#"{"type":"message","role":"assistant","content":"Gemini OK"}"#,
                &mut |ev| {
                    if let StreamEvent::Delta(s) = ev {
                        g_out.push_str(&s);
                    }
                },
            )
            .unwrap();
        assert_eq!(g_out, "Gemini OK");

        let mut oc = CliStreamParser::new(LocalCliKind::OpenCode);
        let mut oc_out = String::new();
        oc.parse_line(
            r#"{"type":"text","part":{"text":"OpenCode OK"}}"#,
            &mut |ev| {
                if let StreamEvent::Delta(s) = ev {
                    oc_out.push_str(&s);
                }
            },
        )
        .unwrap();
        assert_eq!(oc_out, "OpenCode OK");
    }

    #[test]
    fn claude_error_result_returns_api_error() {
        let mut parser = CliStreamParser::new(LocalCliKind::Claude);
        let err = parser
            .parse_line(
                r#"{"type":"result","is_error":true,"result":"Authentication failed"}"#,
                &mut |_| {},
            )
            .unwrap_err();
        match err {
            AiError::Api(message) => assert!(message.contains("Authentication failed")),
            other => panic!("expected Api error, got {other:?}"),
        }
    }

    #[test]
    fn antigravity_invocation_and_stream_json_parsing() {
        let inv = build_cli_invocation(
            LocalCliKind::Antigravity,
            "",
            &sample_request("gemini-4-neon-medium"),
        );
        assert_eq!(inv.program, "agy");
        assert!(inv.args.contains(&"--output-format".to_owned()));
        assert!(inv.args.contains(&"stream-json".to_owned()));
        assert!(inv.args.contains(&"--disable-slash-commands".to_owned()));
        let m_idx = inv.args.iter().position(|a| a == "--model").unwrap();
        assert_eq!(inv.args[m_idx + 1], "gemini-4-neon-medium");
        let p_idx = inv.args.iter().position(|a| a == "--print").unwrap();
        assert!(inv.args[p_idx + 1].contains("Summarize this paragraph."));
        assert!(inv.stdin_prompt.is_empty());

        let mut parser = CliStreamParser::new(LocalCliKind::Antigravity);
        let mut out = String::new();
        let mut thinking = String::new();
        for line in [
            r#"{"event":"step_update","step_update":{"step_type":"agent_response","thinking_delta":"plan"}}"#,
            r#"{"event":"step_update","step_update":{"step_type":"agent_response","text_delta":"OK"}}"#,
            r#"{"event":"result","result":{"status":"SUCCESS","response":"OK\n","usage":{"input_tokens":100,"output_tokens":22,"thinking_tokens":15,"cache_read_tokens":40}}}"#,
        ] {
            parser
                .parse_line(line, &mut |ev| match ev {
                    StreamEvent::Delta(s) => out.push_str(&s),
                    StreamEvent::ReasoningDelta(s) => thinking.push_str(&s),
                    StreamEvent::Done(_) => {}
                })
                .unwrap();
        }
        assert_eq!(thinking, "plan");
        assert_eq!(out, "OK");
        assert_eq!(parser.usage().input_tokens, 100);
        assert_eq!(parser.usage().output_tokens, 22);
        assert_eq!(parser.usage().reasoning_tokens, 15);
        assert_eq!(parser.usage().cached_input_tokens, 40);

        let models = parse_agy_models_output(
            "Fetching available models...\ngemini-4-neon-high\tGemini Neon (High)\nclaude-sonnet-5-5-medium\tClaude Sonnet 5.5 (Medium)\n",
        );
        assert_eq!(
            models,
            vec!["gemini-4-neon-high", "claude-sonnet-5-5-medium"]
        );
    }
}
