//! Local-first, bounded, versioned AI chat session history store.
//!
//! Layout under `<app_data_dir>/ai_history/`:
//! - `index.json`: lightweight sorted session metadata + `active_id`
//! - `sessions/<session_id>.json`: full per-session turns with SHA-256 deduplicated
//!   `base_docs` snapshots for proposal diffs
//!
//! Invariants:
//! - Completely decoupled from `session.json` crash-recovery checkpoints.
//! - Never reads or writes disk in `--preview` / ephemeral mode (enforced by callers).
//! - Unknown newer `schema` versions are rejected read-only and never overwritten.
//! - All writes use same-directory temporary files with `sync_all` + atomic rename.
//! - Stored error diagnostics are redacted so credentials never land on disk.

use super::{
    AgentToolTrace, ChatConversation, ChatMode, ChatRole, ChatTurn, ProposalStatus,
    ProposalViewMode, Usage,
};
use crate::storage;
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

/// Current on-disk schema version for AI chat history files.
pub const HISTORY_SCHEMA: u16 = 1;
/// Maximum total retained sessions in `index.json` (pinned and active sessions are exempt from eviction).
pub const MAX_HISTORY_SESSIONS: usize = 100;
/// Maximum byte length accepted when reading/writing `index.json`.
pub const MAX_INDEX_BYTES: u64 = 2 * 1024 * 1024;
/// Maximum byte length accepted when reading/writing a single session file.
pub const MAX_SESSION_BYTES: u64 = 4 * 1024 * 1024;
/// Maximum character length for an automatically generated or manual session title.
pub const MAX_TITLE_CHARS: usize = 48;
/// Maximum character length for a session preview snippet stored in the index.
pub const MAX_PREVIEW_CHARS: usize = 120;

static SESSION_SEQ: AtomicU64 = AtomicU64::new(1);
static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Default persistent directory for AI chat history (`<app_data_dir>/ai_history`).
pub fn history_dir() -> Option<PathBuf> {
    crate::preferences::path().and_then(|p| p.parent().map(|dir| dir.join("ai_history")))
}

/// Normalize a document path into a cross-platform comparison key matching `recent_path_key`.
pub fn normalize_doc_key(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let clean = storage::display_path(Path::new(trimmed));
    if cfg!(target_os = "windows") {
        clean.replace('/', "\\").to_ascii_lowercase()
    } else {
        clean
    }
}

/// Validate that a session ID is safe to use as a flat filename stem under `sessions/`.
pub fn is_valid_session_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Generate a monotonic, human-sortable, filename-safe session identifier.
pub fn generate_session_id(now_secs: i64) -> String {
    let ts = chrono::DateTime::from_timestamp(now_secs.max(0), 0)
        .map(|dt| dt.format("%Y%m%d-%H%M%S").to_string())
        .unwrap_or_else(|| "00000000-000000".to_owned());
    let seq = SESSION_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id() & 0xffff;
    format!("{ts}-{pid:04x}-{seq:04x}")
}

/// Normalize a manual session title by collapsing whitespace and clamping to `MAX_TITLE_CHARS`.
pub fn normalize_session_title(raw: &str) -> String {
    let collapsed: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate_chars(&collapsed, MAX_TITLE_CHARS)
}

/// Build a clean, concise session title from the first user prompt (zero extra tokens).
pub fn auto_title_from_prompt(prompt: &str) -> String {
    let first_line = prompt
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let cleaned = first_line
        .trim_start_matches(['#', '>', '-', '*', '•', ' '])
        .trim();
    normalize_session_title(cleaned)
}

/// Build a compact single-line preview snippet for the history list & quick search.
pub fn summarize_preview(text: &str) -> String {
    let collapsed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate_chars(&collapsed, MAX_PREVIEW_CHARS)
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut chars = text.chars();
    let mut out = String::new();
    for _ in 0..max_chars {
        match chars.next() {
            Some(ch) => out.push(ch),
            None => return out,
        }
    }
    if chars.next().is_some() {
        out.pop();
        out.push('…');
    }
    out
}

/// Redact credential-shaped tokens from error diagnostics before persisting to disk.
pub fn redact_secrets_for_storage(raw: &str) -> String {
    static PATTERNS: OnceLock<[Regex; 7]> = OnceLock::new();
    let regexes = PATTERNS.get_or_init(|| {
        [
            Regex::new(r"(?i)\bBearer\s+[A-Za-z0-9._~+/=-]{8,}").expect("valid bearer regex"),
            Regex::new(r"\bsk-[A-Za-z0-9_-]{8,}").expect("valid sk regex"),
            Regex::new(r"\bAIza[A-Za-z0-9_-]{12,}").expect("valid aiza regex"),
            Regex::new(r"\bgh[pousr]_[A-Za-z0-9]{12,}").expect("valid gh regex"),
            Regex::new(r"\bAKIA[0-9A-Z]{12,}").expect("valid aws regex"),
            Regex::new(r"(?i)([?&]key=)[A-Za-z0-9._~+/=-]{8,}").expect("valid query key regex"),
            Regex::new(r"(?i)(x-api-key\s*[:=]\s*)[A-Za-z0-9._~+/=-]{8,}")
                .expect("valid api-key header regex"),
        ]
    });
    let mut out = raw.to_owned();
    for (idx, re) in regexes.iter().enumerate() {
        let replacement = match idx {
            0 => "Bearer [REDACTED]",
            5 | 6 => "${1}[REDACTED]",
            _ => "[REDACTED]",
        };
        if let std::borrow::Cow::Owned(next) = re.replace_all(&out, replacement) {
            out = next;
        }
    }
    out
}

/// Lightweight per-session metadata stored in `index.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChatSessionMeta {
    pub id: String,
    pub title: String,
    pub title_manual: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub pinned: bool,
    pub mode: ChatMode,
    pub turn_count: usize,
    pub preview: String,
    /// Display-normalized path of the bound primary document (if saved on disk).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc_path: Option<String>,
    /// Platform-normalized key for matching the bound document across tabs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc_key: Option<String>,
    /// Friendly document filename (e.g. `notes.md`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc_name: Option<String>,
    /// Optional workspace folder root at the time the session was bound.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace_root: Option<String>,
    /// Last model identifier used in this session.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_model: Option<String>,
    /// Accumulated token usage across all turns in this session.
    pub total_usage: Usage,
}

impl ChatSessionMeta {
    pub fn matches_doc_key(&self, key: &str) -> bool {
        if key.is_empty() {
            return false;
        }
        self.doc_key
            .as_deref()
            .is_some_and(|bound| !bound.is_empty() && bound == key)
    }

    pub fn matches_query(&self, query_lower: &str) -> bool {
        if query_lower.is_empty() {
            return true;
        }
        self.title.to_lowercase().contains(query_lower)
            || self.preview.to_lowercase().contains(query_lower)
            || self
                .doc_name
                .as_deref()
                .is_some_and(|n| n.to_lowercase().contains(query_lower))
            || self
                .last_model
                .as_deref()
                .is_some_and(|m| m.to_lowercase().contains(query_lower))
    }
}

/// Top-level index persisted to `<ai_history>/index.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryIndex {
    pub schema: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_id: Option<String>,
    pub sessions: Vec<ChatSessionMeta>,
}

impl Default for HistoryIndex {
    fn default() -> Self {
        Self {
            schema: HISTORY_SCHEMA,
            active_id: None,
            sessions: Vec::new(),
        }
    }
}

impl HistoryIndex {
    pub fn sort_sessions(&mut self) {
        self.sessions.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.updated_at.cmp(&a.updated_at))
                .then_with(|| b.id.cmp(&a.id))
        });
    }

    pub fn find(&self, id: &str) -> Option<&ChatSessionMeta> {
        self.sessions.iter().find(|s| s.id == id)
    }

    /// Return the most recently updated session bound to `doc_key` (excluding `exclude_id`).
    pub fn latest_for_doc(
        &self,
        doc_key: &str,
        exclude_id: Option<&str>,
    ) -> Option<&ChatSessionMeta> {
        if doc_key.is_empty() {
            return None;
        }
        self.sessions
            .iter()
            .filter(|s| Some(s.id.as_str()) != exclude_id && s.matches_doc_key(doc_key))
            .max_by(|a, b| {
                a.updated_at
                    .cmp(&b.updated_at)
                    .then_with(|| a.id.cmp(&b.id))
            })
    }

    fn validate(&self) -> io::Result<()> {
        if self.schema == 0 || self.schema > HISTORY_SCHEMA {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "Unsupported AI history schema version (schema={}); original file preserved",
                    self.schema
                ),
            ));
        }
        for s in &self.sessions {
            if !is_valid_session_id(&s.id) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "AI history index contains an invalid session id; original file preserved",
                ));
            }
        }
        Ok(())
    }
}

/// Persisted representation of a single [`ChatTurn`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistedChatTurn {
    pub id: u64,
    pub role: ChatRole,
    pub content: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reasoning: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_doc_hash: Option<String>,
    pub proposal_status: ProposalStatus,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub accepted_hunks: Vec<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rejected_hunks: Vec<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tool_traces: Vec<AgentToolTrace>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attachment_labels: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
}

impl Default for PersistedChatTurn {
    fn default() -> Self {
        Self {
            id: 0,
            role: ChatRole::User,
            content: String::new(),
            reasoning: String::new(),
            base_doc_hash: None,
            proposal_status: ProposalStatus::Pending,
            accepted_hunks: Vec::new(),
            rejected_hunks: Vec::new(),
            tool_traces: Vec::new(),
            attachment_labels: Vec::new(),
            error: None,
            usage: None,
        }
    }
}

/// Complete persisted record stored in `sessions/<id>.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistedChatSession {
    pub schema: u16,
    pub meta: ChatSessionMeta,
    pub next_turn_id: u64,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub base_docs: BTreeMap<String, String>,
    pub turns: Vec<PersistedChatTurn>,
}

impl Default for PersistedChatSession {
    fn default() -> Self {
        Self {
            schema: HISTORY_SCHEMA,
            meta: ChatSessionMeta::default(),
            next_turn_id: 0,
            base_docs: BTreeMap::new(),
            turns: Vec::new(),
        }
    }
}

fn reply_has_proposal_envelope(content: &str) -> bool {
    let lower = content.to_ascii_lowercase();
    lower.contains("<mv_patch") || lower.contains("<mv_doc")
}

fn sha256_hex(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    hex::encode(hasher.finalize())
}

impl PersistedChatSession {
    /// Snapshot an in-memory [`ChatConversation`] into a deduplicated, bounded persisted session.
    pub fn from_conversation(mut meta: ChatSessionMeta, conv: &ChatConversation) -> Self {
        let mut base_docs = BTreeMap::new();
        let mut turns = Vec::with_capacity(conv.turns.len());

        for turn in &conv.turns {
            // Only keep `base_document` for assistant turns that actually carry a structured
            // edit proposal; pure Q&A turns do not need full document snapshots on disk.
            let base_doc_hash =
                if turn.role == ChatRole::Assistant && reply_has_proposal_envelope(&turn.content) {
                    turn.base_document.as_deref().map(|doc| {
                        let hash = sha256_hex(doc);
                        base_docs
                            .entry(hash.clone())
                            .or_insert_with(|| doc.to_owned());
                        hash
                    })
                } else {
                    None
                };

            let mut accepted: Vec<usize> = turn.accepted_hunks.iter().copied().collect();
            accepted.sort_unstable();
            let mut rejected: Vec<usize> = turn.rejected_hunks.iter().copied().collect();
            rejected.sort_unstable();

            turns.push(PersistedChatTurn {
                id: turn.id,
                role: turn.role,
                content: turn.content.clone(),
                reasoning: turn.reasoning.clone(),
                base_doc_hash,
                proposal_status: turn.proposal_status,
                accepted_hunks: accepted,
                rejected_hunks: rejected,
                tool_traces: turn.tool_traces.clone(),
                attachment_labels: turn.attachment_labels.clone(),
                error: turn.error.as_deref().map(redact_secrets_for_storage),
                usage: turn.usage,
            });
        }

        meta.mode = conv.mode;
        meta.turn_count = conv.user_turn_count();
        meta.total_usage = conv.total_usage();
        if let Some(last_user) = conv
            .turns
            .iter()
            .rev()
            .find(|t| t.role == ChatRole::User && !t.content.trim().is_empty())
        {
            meta.preview = summarize_preview(&last_user.content);
        }

        Self {
            schema: HISTORY_SCHEMA,
            meta,
            next_turn_id: conv.next_turn_id(),
            base_docs,
            turns,
        }
    }

    /// Reconstruct an in-memory [`ChatConversation`] from persisted data.
    pub fn into_conversation(&self) -> ChatConversation {
        let turns: Vec<ChatTurn> = self
            .turns
            .iter()
            .map(|t| {
                let base_document = t
                    .base_doc_hash
                    .as_deref()
                    .and_then(|h| self.base_docs.get(h).cloned());
                ChatTurn {
                    id: t.id,
                    role: t.role,
                    content: t.content.clone(),
                    reasoning: t.reasoning.clone(),
                    show_reasoning: false,
                    proposal_view: ProposalViewMode::Collapsed,
                    base_document,
                    proposal_status: t.proposal_status,
                    accepted_hunks: t.accepted_hunks.iter().copied().collect(),
                    rejected_hunks: t.rejected_hunks.iter().copied().collect(),
                    tool_traces: t.tool_traces.clone(),
                    attachment_labels: t.attachment_labels.clone(),
                    streaming: false,
                    error: t.error.clone(),
                    usage: t.usage,
                }
            })
            .collect();
        ChatConversation::from_persisted(self.next_turn_id, self.meta.mode, turns)
    }

    fn prune_unused_base_docs(&mut self) {
        let referenced: HashSet<&str> = self
            .turns
            .iter()
            .filter_map(|t| t.base_doc_hash.as_deref())
            .collect();
        self.base_docs
            .retain(|k, _| referenced.contains(k.as_str()));
    }

    /// Encode to JSON while respecting `MAX_SESSION_BYTES` by progressively dropping
    /// oldest `base_document` snapshots if needed.
    pub fn encode_bounded(&self) -> io::Result<Vec<u8>> {
        let bytes = serde_json::to_vec(self).map_err(io::Error::other)?;
        if bytes.len() as u64 <= MAX_SESSION_BYTES {
            return Ok(bytes);
        }

        let mut trimmed = self.clone();
        for idx in 0..trimmed.turns.len() {
            if trimmed.turns[idx].base_doc_hash.take().is_some() {
                trimmed.prune_unused_base_docs();
                let candidate = serde_json::to_vec(&trimmed).map_err(io::Error::other)?;
                if candidate.len() as u64 <= MAX_SESSION_BYTES {
                    return Ok(candidate);
                }
            }
        }

        Err(io::Error::other(
            "Single AI session exceeds 4 MiB limit; skipped disk write",
        ))
    }
}

/// Manages local-first persistent AI chat history files under a root directory.
pub struct ChatHistoryStore {
    root: PathBuf,
    read_only_foreign: bool,
}

impl ChatHistoryStore {
    /// Open or initialize a history store at `root`, returning the current [`HistoryIndex`].
    pub fn open(root: PathBuf) -> io::Result<(Self, HistoryIndex)> {
        let index_path = root.join("index.json");
        match read_bounded_bytes(&index_path, MAX_INDEX_BYTES) {
            Ok(bytes) => {
                let mut index: HistoryIndex =
                    serde_json::from_slice(&bytes).map_err(io::Error::other)?;
                index.validate()?;
                index.sort_sessions();
                Ok((
                    Self {
                        root,
                        read_only_foreign: false,
                    },
                    index,
                ))
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok((
                Self {
                    root,
                    read_only_foreign: false,
                },
                HistoryIndex::default(),
            )),
            Err(err) => Err(err),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn index_path(&self) -> PathBuf {
        self.root.join("index.json")
    }

    fn sessions_dir(&self) -> PathBuf {
        self.root.join("sessions")
    }

    fn session_path(&self, id: &str) -> io::Result<PathBuf> {
        if !is_valid_session_id(id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid AI session id",
            ));
        }
        Ok(self.sessions_dir().join(format!("{id}.json")))
    }

    fn read_latest_index(&mut self) -> io::Result<HistoryIndex> {
        let path = self.index_path();
        match read_bounded_bytes(&path, MAX_INDEX_BYTES) {
            Ok(bytes) => {
                let mut index: HistoryIndex =
                    serde_json::from_slice(&bytes).map_err(io::Error::other)?;
                if let Err(err) = index.validate() {
                    self.read_only_foreign = true;
                    return Err(err);
                }
                index.sort_sessions();
                Ok(index)
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(HistoryIndex::default()),
            Err(err) => Err(err),
        }
    }

    fn write_index(&self, index: &mut HistoryIndex) -> io::Result<()> {
        if self.read_only_foreign {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "History index was created by a newer schema version; original file preserved",
            ));
        }
        index.schema = HISTORY_SCHEMA;
        index.sort_sessions();
        let bytes = serde_json::to_vec(index).map_err(io::Error::other)?;
        if bytes.len() as u64 > MAX_INDEX_BYTES {
            return Err(io::Error::other("AI history index exceeds 2 MiB limit"));
        }
        write_atomic(&self.index_path(), &bytes)
    }

    /// Persist a full session and update `index.json`, enforcing `MAX_HISTORY_SESSIONS`.
    pub fn save_session(
        &mut self,
        session: &PersistedChatSession,
        set_active: bool,
    ) -> io::Result<HistoryIndex> {
        if self.read_only_foreign {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "History index was created by a newer schema version; original file preserved",
            ));
        }
        let session_path = self.session_path(&session.meta.id)?;
        let encoded = session.encode_bounded()?;
        // Validate the on-disk index schema *before* writing any session file so a
        // newer foreign schema is never modified and no orphan session file is left behind.
        let mut index = self.read_latest_index()?;
        write_atomic(&session_path, &encoded)?;

        if let Some(existing) = index.sessions.iter_mut().find(|s| s.id == session.meta.id) {
            *existing = session.meta.clone();
        } else {
            index.sessions.push(session.meta.clone());
        }
        if set_active {
            index.active_id = Some(session.meta.id.clone());
        }
        index.sort_sessions();

        // Evict oldest unpinned sessions beyond `MAX_HISTORY_SESSIONS`.
        let mut evicted_ids = Vec::new();
        while index.sessions.len() > MAX_HISTORY_SESSIONS {
            if let Some(pos) = index
                .sessions
                .iter()
                .rposition(|s| !s.pinned && index.active_id.as_deref() != Some(s.id.as_str()))
            {
                let removed = index.sessions.remove(pos);
                evicted_ids.push(removed.id);
            } else {
                break;
            }
        }

        self.write_index(&mut index)?;
        for id in evicted_ids {
            if let Ok(path) = self.session_path(&id) {
                let _ = fs::remove_file(path);
            }
        }
        Ok(index)
    }

    /// Load a single persisted session by ID.
    pub fn load_session(&self, id: &str) -> io::Result<PersistedChatSession> {
        let path = self.session_path(id)?;
        let bytes = read_bounded_bytes(&path, MAX_SESSION_BYTES)?;
        let session: PersistedChatSession =
            serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        if session.schema == 0 || session.schema > HISTORY_SCHEMA {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "Unsupported AI session schema version (schema={})",
                    session.schema
                ),
            ));
        }
        Ok(session)
    }

    /// Update only `active_id` in `index.json`.
    pub fn set_active(&mut self, active_id: Option<&str>) -> io::Result<HistoryIndex> {
        let mut index = self.read_latest_index()?;
        index.active_id = active_id
            .filter(|id| is_valid_session_id(id) && index.find(id).is_some())
            .map(str::to_owned);
        self.write_index(&mut index)?;
        Ok(index)
    }

    /// Rename a session in both `index.json` and its session file.
    pub fn rename_session(&mut self, id: &str, new_title: &str) -> io::Result<HistoryIndex> {
        let cleaned = normalize_session_title(new_title);
        if cleaned.is_empty() {
            return self.read_latest_index();
        }
        let mut index = self.read_latest_index()?;
        let mut found = false;
        if let Some(meta) = index.sessions.iter_mut().find(|s| s.id == id) {
            meta.title = cleaned.clone();
            meta.title_manual = true;
            found = true;
        }
        if !found {
            return Ok(index);
        }
        if let Ok(mut session) = self.load_session(id) {
            session.meta.title = cleaned;
            session.meta.title_manual = true;
            if let Ok(encoded) = session.encode_bounded()
                && let Ok(path) = self.session_path(id)
            {
                let _ = write_atomic(&path, &encoded);
            }
        }
        self.write_index(&mut index)?;
        Ok(index)
    }

    /// Toggle the pinned flag of a session.
    pub fn toggle_pin(&mut self, id: &str) -> io::Result<HistoryIndex> {
        let mut index = self.read_latest_index()?;
        let mut new_pinned = None;
        if let Some(meta) = index.sessions.iter_mut().find(|s| s.id == id) {
            meta.pinned = !meta.pinned;
            new_pinned = Some(meta.pinned);
        }
        if let Some(pinned) = new_pinned {
            if let Ok(mut session) = self.load_session(id) {
                session.meta.pinned = pinned;
                if let Ok(encoded) = session.encode_bounded()
                    && let Ok(path) = self.session_path(id)
                {
                    let _ = write_atomic(&path, &encoded);
                }
            }
            self.write_index(&mut index)?;
        }
        Ok(index)
    }

    /// Update the bound document path/name (e.g. after Save or Save As).
    pub fn update_session_doc(
        &mut self,
        id: &str,
        doc_path: String,
        doc_key: String,
        doc_name: String,
    ) -> io::Result<HistoryIndex> {
        let mut index = self.read_latest_index()?;
        let mut found = false;
        if let Some(meta) = index.sessions.iter_mut().find(|s| s.id == id) {
            meta.doc_path = Some(doc_path.clone());
            meta.doc_key = Some(doc_key.clone());
            meta.doc_name = Some(doc_name.clone());
            found = true;
        }
        if found {
            if let Ok(mut session) = self.load_session(id) {
                session.meta.doc_path = Some(doc_path);
                session.meta.doc_key = Some(doc_key);
                session.meta.doc_name = Some(doc_name);
                if let Ok(encoded) = session.encode_bounded()
                    && let Ok(path) = self.session_path(id)
                {
                    let _ = write_atomic(&path, &encoded);
                }
            }
            self.write_index(&mut index)?;
        }
        Ok(index)
    }

    /// Delete one session from both `index.json` and `sessions/`.
    pub fn delete_session(&mut self, id: &str) -> io::Result<HistoryIndex> {
        let mut index = self.read_latest_index()?;
        index.sessions.retain(|s| s.id != id);
        if index.active_id.as_deref() == Some(id) {
            index.active_id = None;
        }
        self.write_index(&mut index)?;
        if let Ok(path) = self.session_path(id) {
            let _ = fs::remove_file(path);
        }
        Ok(index)
    }

    /// Remove all stored chat sessions and reset `index.json`.
    pub fn clear_all(&mut self) -> io::Result<HistoryIndex> {
        if self.read_only_foreign {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "History index was created by a newer schema version; original file preserved",
            ));
        }
        // Re-validate the on-disk index first so an externally upgraded newer schema
        // is never overwritten or wiped.
        let _ = self.read_latest_index()?;
        let mut index = HistoryIndex::default();
        self.write_index(&mut index)?;
        let dir = self.sessions_dir();
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("json") {
                    let _ = fs::remove_file(path);
                }
            }
        }
        Ok(index)
    }

    /// Compute total bytes used on disk by the AI history directory.
    pub fn disk_usage_bytes(&self) -> u64 {
        let mut total = fs::metadata(self.index_path())
            .map(|m| m.len())
            .unwrap_or(0);
        if let Ok(entries) = fs::read_dir(self.sessions_dir()) {
            for entry in entries.flatten() {
                if let Ok(meta) = entry.metadata()
                    && meta.is_file()
                {
                    total = total.saturating_add(meta.len());
                }
            }
        }
        total
    }
}

fn read_bounded_bytes(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() {
        return Err(io::Error::other(
            "History entry is not a regular file; refused to read",
        ));
    }
    if meta.len() > limit {
        return Err(io::Error::other(
            "History file exceeds size limit; original file preserved",
        ));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::other(
            "History file exceeded size limit while reading",
        ));
    }
    Ok(bytes)
}

fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("History path has no parent directory"))?;
    fs::create_dir_all(parent)?;

    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }

    let mut temp_path = None;
    for _ in 0..64 {
        let candidate = parent.join(format!(
            ".mv-ai-history-{}-{}.tmp",
            std::process::id(),
            TEMP_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        match options.open(&candidate) {
            Ok(mut file) => {
                if let Err(err) = file.write_all(data).and_then(|()| file.sync_all()) {
                    drop(file);
                    let _ = fs::remove_file(&candidate);
                    return Err(err);
                }
                temp_path = Some(candidate);
                break;
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    let temp =
        temp_path.ok_or_else(|| io::Error::other("Failed to create temporary history file"))?;
    if let Err(err) = fs::rename(&temp, path) {
        // Windows `MoveFileEx` occasionally hits transient sharing violations from AV/indexers.
        #[cfg(target_os = "windows")]
        {
            std::thread::sleep(std::time::Duration::from_millis(12));
            if fs::rename(&temp, path).is_ok() {
                return Ok(());
            }
        }
        let _ = fs::remove_file(&temp);
        return Err(err);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::ChatAttachment;
    use crate::ai::ContextKind;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(label: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "markverse-ai-history-{label}-{}-{}",
                std::process::id(),
                TEMP_SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn auto_title_and_secret_redaction_work() {
        assert_eq!(
            auto_title_from_prompt("## 帮我润色一下这段技术文档\n第二行忽略"),
            "帮我润色一下这段技术文档"
        );
        let long = "这是一段非常非常非常非常非常非常非常非常非常非常非常非常非常非常非常非常长的提问内容用于测试截断逻辑";
        let titled = auto_title_from_prompt(long);
        assert!(titled.ends_with('…'));
        assert!(titled.chars().count() <= MAX_TITLE_CHARS);

        let err = "HTTP 401: Authorization: Bearer eyJhbGciOi1234567890 key sk-proj1234567890abcd AIzaSyA1234567890abcdef https://api.example/v1?key=secret_query_token_99 x-api-key: anthropic_secret_99";
        let clean = redact_secrets_for_storage(err);
        assert!(!clean.contains("eyJhbGciOi"));
        assert!(!clean.contains("sk-proj"));
        assert!(!clean.contains("AIzaSyA"));
        assert!(!clean.contains("secret_query_token_99"));
        assert!(!clean.contains("anthropic_secret_99"));
        assert!(clean.contains("[REDACTED]"));
    }

    #[test]
    fn round_trip_deduplicates_base_docs_and_skips_plain_qa_snapshots() {
        let dir = TempDir::new("roundtrip");
        let (mut store, idx) = ChatHistoryStore::open(dir.0.clone()).unwrap();
        assert!(idx.sessions.is_empty());

        let mut conv = ChatConversation::new();
        conv.add_attachment(ChatAttachment {
            id: "tab:1".into(),
            kind: ContextKind::ActiveDocument,
            label: "plan.md".into(),
            path: Some(PathBuf::from("/notes/plan.md")),
            content: "# Plan\n\nSame large doc content.".into(),
        });

        // Turn 1: pure Q&A (no proposal) -> base_doc should NOT be stored
        let (t1, _, _) = conv.begin_turn("总结这篇文章".into());
        conv.push_delta(t1, "这是总结。", false);
        conv.finish_turn(t1, None);

        // Turn 2 & 3: proposal turns against identical base_doc -> deduplicated to 1 entry
        let (t2, _, _) = conv.begin_turn("润色第一段".into());
        conv.push_delta(
            t2,
            "已优化。<mv_doc op=\"replace_doc\" summary=\"润色\"># Plan\n\nBetter.</mv_doc>",
            false,
        );
        conv.push_delta(t2, "先分析结构", true);
        conv.record_turn_usage(
            t2,
            Usage {
                input_tokens: 120,
                output_tokens: 40,
                ..Usage::default()
            },
        );
        conv.set_proposal_status(t2, ProposalStatus::Applied);
        conv.finish_turn(t2, None);

        let (t3, _, _) = conv.begin_turn("再加个结论".into());
        conv.push_delta(
            t3,
            "<mv_patch summary=\"加结论\"><op action=\"append\">## 结论</op></mv_patch>",
            false,
        );
        conv.toggle_proposal_hunk(t3, 0);
        conv.finish_turn(t3, Some("sk-secret1234567890 failed".into()));

        let meta = ChatSessionMeta {
            id: generate_session_id(1_765_000_000),
            title: auto_title_from_prompt("总结这篇文章"),
            created_at: 1_765_000_000,
            updated_at: 1_765_000_010,
            doc_path: Some("/notes/plan.md".into()),
            doc_key: Some(normalize_doc_key("/notes/plan.md")),
            doc_name: Some("plan.md".into()),
            last_model: Some("gpt-4o".into()),
            ..ChatSessionMeta::default()
        };
        let persisted = PersistedChatSession::from_conversation(meta.clone(), &conv);
        assert_eq!(persisted.base_docs.len(), 1);
        assert!(persisted.turns[1].base_doc_hash.is_none());
        assert!(persisted.turns[3].base_doc_hash.is_some());
        assert!(persisted.turns[5].base_doc_hash.is_some());
        assert!(
            persisted.turns[5]
                .error
                .as_deref()
                .unwrap()
                .contains("[REDACTED]")
        );

        let idx = store.save_session(&persisted, true).unwrap();
        assert_eq!(idx.active_id.as_deref(), Some(meta.id.as_str()));
        assert_eq!(idx.sessions.len(), 1);
        assert_eq!(idx.sessions[0].turn_count, 3);
        assert_eq!(idx.sessions[0].total_usage.input_tokens, 120);

        let loaded = store.load_session(&meta.id).unwrap();
        let restored = loaded.into_conversation();
        assert_eq!(restored.turns.len(), 6);
        assert_eq!(restored.turns[3].proposal_status, ProposalStatus::Applied);
        assert!(restored.turns[3].base_document.is_some());
        assert!(restored.turns[5].rejected_hunks.contains(&0));
        assert!(!restored.turns[3].show_reasoning);
        assert!(!restored.turns[3].streaming);
    }

    #[test]
    fn eviction_preserves_pinned_and_active_sessions() {
        let dir = TempDir::new("evict");
        let (mut store, _) = ChatHistoryStore::open(dir.0.clone()).unwrap();

        let pinned_id = "20260101-000001-pinned".to_owned();
        let mut pinned_session = PersistedChatSession {
            schema: HISTORY_SCHEMA,
            meta: ChatSessionMeta {
                id: pinned_id.clone(),
                title: "置顶会话".into(),
                created_at: 1,
                updated_at: 1,
                pinned: true,
                ..ChatSessionMeta::default()
            },
            ..PersistedChatSession::default()
        };
        pinned_session.meta.turn_count = 1;
        store.save_session(&pinned_session, false).unwrap();

        for i in 0..(MAX_HISTORY_SESSIONS + 5) {
            let id = format!("20260102-{i:06}");
            let session = PersistedChatSession {
                schema: HISTORY_SCHEMA,
                meta: ChatSessionMeta {
                    id,
                    title: format!("会话 {i}"),
                    created_at: 100 + i as i64,
                    updated_at: 100 + i as i64,
                    ..ChatSessionMeta::default()
                },
                ..PersistedChatSession::default()
            };
            store.save_session(&session, true).unwrap();
        }

        let (_, index) = ChatHistoryStore::open(dir.0.clone()).unwrap();
        assert_eq!(index.sessions.len(), MAX_HISTORY_SESSIONS);
        assert!(index.find(&pinned_id).is_some());
        assert_eq!(index.sessions[0].id, pinned_id);
    }

    #[test]
    fn unknown_newer_schema_is_rejected_without_overwriting() {
        let dir = TempDir::new("foreign");
        let raw = r#"{"schema":99,"sessions":[]}"#;
        fs::write(dir.0.join("index.json"), raw).unwrap();
        assert!(ChatHistoryStore::open(dir.0.clone()).is_err());
        assert_eq!(fs::read_to_string(dir.0.join("index.json")).unwrap(), raw);
    }

    #[test]
    fn runtime_foreign_schema_upgrade_blocks_save_and_clear_without_orphans() {
        let dir = TempDir::new("foreign-runtime");
        let (mut store, _) = ChatHistoryStore::open(dir.0.clone()).unwrap();

        let initial = PersistedChatSession {
            schema: HISTORY_SCHEMA,
            meta: ChatSessionMeta {
                id: "20261211-100000-init".into(),
                title: "已有会话".into(),
                created_at: 10,
                updated_at: 10,
                ..ChatSessionMeta::default()
            },
            ..PersistedChatSession::default()
        };
        store.save_session(&initial, true).unwrap();
        let existing_file = dir.0.join("sessions").join("20261211-100000-init.json");
        assert!(existing_file.is_file());

        // Simulate a newer version upgrading index.json while this older instance is still open.
        let newer_raw = r#"{"schema":99,"sessions":[]}"#;
        fs::write(dir.0.join("index.json"), newer_raw).unwrap();

        let orphan_candidate = PersistedChatSession {
            schema: HISTORY_SCHEMA,
            meta: ChatSessionMeta {
                id: "20261211-100001-orphan".into(),
                title: "不应落盘".into(),
                created_at: 20,
                updated_at: 20,
                ..ChatSessionMeta::default()
            },
            ..PersistedChatSession::default()
        };
        assert!(store.save_session(&orphan_candidate, true).is_err());
        assert!(
            !dir.0
                .join("sessions")
                .join("20261211-100001-orphan.json")
                .exists()
        );
        assert_eq!(
            fs::read_to_string(dir.0.join("index.json")).unwrap(),
            newer_raw
        );

        // Fresh store instance (read_only_foreign=false) attempting clear_all must also refuse.
        let mut clear_store = ChatHistoryStore {
            root: dir.0.clone(),
            read_only_foreign: false,
        };
        assert!(clear_store.clear_all().is_err());
        assert_eq!(
            fs::read_to_string(dir.0.join("index.json")).unwrap(),
            newer_raw
        );
        assert!(existing_file.is_file());
    }

    #[test]
    fn rename_pin_doc_update_delete_and_clear_work() {
        let dir = TempDir::new("crud");
        let (mut store, _) = ChatHistoryStore::open(dir.0.clone()).unwrap();
        let id = "20261211-100000-abcd".to_owned();
        let session = PersistedChatSession {
            schema: HISTORY_SCHEMA,
            meta: ChatSessionMeta {
                id: id.clone(),
                title: "原标题".into(),
                created_at: 10,
                updated_at: 10,
                ..ChatSessionMeta::default()
            },
            ..PersistedChatSession::default()
        };
        store.save_session(&session, true).unwrap();

        let idx = store.rename_session(&id, "新标题").unwrap();
        assert_eq!(idx.find(&id).unwrap().title, "新标题");
        assert!(idx.find(&id).unwrap().title_manual);

        let idx = store.toggle_pin(&id).unwrap();
        assert!(idx.find(&id).unwrap().pinned);

        let key = normalize_doc_key("/tmp/a.md");
        let idx = store
            .update_session_doc(&id, "/tmp/a.md".into(), key.clone(), "a.md".into())
            .unwrap();
        assert_eq!(idx.latest_for_doc(&key, None).unwrap().id, id);

        assert!(store.disk_usage_bytes() > 0);
        let idx = store.delete_session(&id).unwrap();
        assert!(idx.sessions.is_empty());
        assert!(idx.active_id.is_none());

        store.save_session(&session, true).unwrap();
        let idx = store.clear_all().unwrap();
        assert!(idx.sessions.is_empty());
    }
}
