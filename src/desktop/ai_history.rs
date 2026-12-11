//! Local-first AI conversation history coordination, document-binding switch prompts,
//! and in-drawer history list rendering for [`Workbench`].

use super::{
    assets::icon,
    ui::{ButtonScale, ButtonTone, UiButton, UiTextField},
    views::button,
    workbench::{Panel, Workbench},
};
use crate::ai::{
    ChatHistoryStore, ChatSessionMeta, HistoryIndex, MAX_HISTORY_SESSIONS, PersistedChatSession,
    auto_title_from_prompt, generate_session_id, history_dir, normalize_doc_key,
    normalize_session_title,
};
use gpui_kit::{
    component::{Sizable, input::InputState, scroll::ScrollableElement},
    prelude::*,
    *,
};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::Path,
    sync::{Arc, Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

/// Cohesive per-window AI conversation history state owned by [`Workbench`].
pub(in crate::desktop) struct AiHistoryState {
    pub(in crate::desktop) index: HistoryIndex,
    pub(in crate::desktop) session_meta: Option<ChatSessionMeta>,
    pub(in crate::desktop) bound_tab: Option<usize>,
    pub(in crate::desktop) open: bool,
    pub(in crate::desktop) filter_doc: bool,
    pub(in crate::desktop) search: Entity<InputState>,
    pub(in crate::desktop) scroll: ScrollHandle,
    pub(in crate::desktop) load_gen: u64,
    pub(in crate::desktop) save_gen: u64,
    pub(in crate::desktop) writing: bool,
    pub(in crate::desktop) in_flight_save: Option<PersistedChatSession>,
    pub(in crate::desktop) write_queue: VecDeque<(u64, AiHistoryWriteOp)>,
    pub(in crate::desktop) dismissed_docs: HashSet<(String, String)>,
    pub(in crate::desktop) ephemeral_sessions: HashMap<String, PersistedChatSession>,
}

impl AiHistoryState {
    pub(in crate::desktop) fn new(search: Entity<InputState>) -> Self {
        Self {
            index: HistoryIndex::default(),
            session_meta: None,
            bound_tab: None,
            open: false,
            filter_doc: false,
            search,
            scroll: ScrollHandle::new(),
            load_gen: 0,
            save_gen: 0,
            writing: false,
            in_flight_save: None,
            write_queue: VecDeque::new(),
            dismissed_docs: HashSet::new(),
            ephemeral_sessions: HashMap::new(),
        }
    }
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}

/// Process-wide AI history store lock so multiple windows never race on `index.json`.
fn shared_ai_history_store() -> &'static Arc<Mutex<Option<ChatHistoryStore>>> {
    static STORE: OnceLock<Arc<Mutex<Option<ChatHistoryStore>>>> = OnceLock::new();
    STORE.get_or_init(|| Arc::new(Mutex::new(None)))
}

/// Ordered persistence operation executed serially on the background executor so
/// concurrent workers can never race or resurrect deleted/cleared sessions.
pub(super) enum AiHistoryWriteOp {
    SaveSession {
        session: Box<PersistedChatSession>,
        set_active: bool,
    },
    SetActive(Option<String>),
    TogglePin(String),
    Rename {
        id: String,
        title: String,
    },
    Delete(String),
    ClearAll,
    UpdateDocs {
        ids: Vec<String>,
        doc_path: String,
        doc_key: String,
        doc_name: String,
    },
}

fn execute_ai_history_write_op(
    root: &Path,
    shared: &Arc<Mutex<Option<ChatHistoryStore>>>,
    op: AiHistoryWriteOp,
) -> std::io::Result<HistoryIndex> {
    let mut guard = shared
        .lock()
        .map_err(|_| std::io::Error::other("AI history store lock poisoned"))?;
    if guard.is_none() {
        let (store, _) = ChatHistoryStore::open(root.to_path_buf())?;
        *guard = Some(store);
    }
    let store = guard
        .as_mut()
        .ok_or_else(|| std::io::Error::other("AI history store not initialized"))?;
    match op {
        AiHistoryWriteOp::SaveSession {
            session,
            set_active,
        } => store.save_session(&session, set_active),
        AiHistoryWriteOp::SetActive(active_id) => store.set_active(active_id.as_deref()),
        AiHistoryWriteOp::TogglePin(id) => store.toggle_pin(&id),
        AiHistoryWriteOp::Rename { id, title } => store.rename_session(&id, &title),
        AiHistoryWriteOp::Delete(id) => store.delete_session(&id),
        AiHistoryWriteOp::ClearAll => store.clear_all(),
        AiHistoryWriteOp::UpdateDocs {
            ids,
            doc_path,
            doc_key,
            doc_name,
        } => {
            let mut latest = None;
            for sid in ids {
                latest = Some(store.update_session_doc(
                    &sid,
                    doc_path.clone(),
                    doc_key.clone(),
                    doc_name.clone(),
                )?);
            }
            latest.ok_or_else(|| std::io::Error::other("No AI sessions to update"))
        }
    }
}

/// Wait for any in-flight AI history write holding the shared store lock, then drain
/// remaining queued operations synchronously on the shutdown worker.
pub(super) fn flush_pending_ai_history_ops(root: std::path::PathBuf, ops: Vec<AiHistoryWriteOp>) {
    let shared = Arc::clone(shared_ai_history_store());
    if ops.is_empty() {
        // Acquiring and immediately dropping the mutex waits for any in-flight write worker to finish.
        drop(shared.lock());
        return;
    }
    for op in ops {
        if let Err(err) = execute_ai_history_write_op(&root, &shared, op) {
            eprintln!("MarkVerse: shutdown AI history flush failed: {err}");
            // Stop immediately on foreign/corrupt schema errors to preserve on-disk data,
            // but keep flushing remaining independent ops after per-session errors (e.g. >4 MiB).
            if matches!(
                err.kind(),
                std::io::ErrorKind::InvalidData | std::io::ErrorKind::PermissionDenied
            ) {
                break;
            }
        }
    }
}

/// Actionable banner data shown when the active tab differs from the document bound to the
/// current non-empty AI conversation.
#[derive(Clone, Debug)]
pub(super) struct AiDocSwitchPrompt {
    pub session_id: String,
    pub bound_doc_name: String,
    pub current_doc_name: String,
    pub current_doc_token: String,
    pub existing_session_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HistoryGroup {
    Pinned,
    Today,
    Yesterday,
    Week,
    Earlier,
}

fn classify_history_group(meta: &ChatSessionMeta, now_secs: i64) -> HistoryGroup {
    if meta.pinned {
        return HistoryGroup::Pinned;
    }
    let today_date = chrono::DateTime::from_timestamp(now_secs.max(0), 0)
        .map(|dt| dt.with_timezone(&chrono::Local).date_naive());
    let item_date = chrono::DateTime::from_timestamp(meta.updated_at.max(0), 0)
        .map(|dt| dt.with_timezone(&chrono::Local).date_naive());
    if let (Some(today), Some(item)) = (today_date, item_date) {
        let days = today.signed_duration_since(item).num_days();
        if days <= 0 {
            return HistoryGroup::Today;
        }
        if days == 1 {
            return HistoryGroup::Yesterday;
        }
        if days <= 7 {
            return HistoryGroup::Week;
        }
    }
    HistoryGroup::Earlier
}

impl Workbench {
    pub(super) fn active_doc_key_and_name(&self) -> Option<(String, String)> {
        let tab = self.active_tab()?;
        let path = tab.path.as_ref()?;
        let key = normalize_doc_key(&path.to_string_lossy());
        if key.is_empty() {
            return None;
        }
        Some((key, tab.name.clone()))
    }

    fn active_doc_token(&self) -> Option<(String, String, Option<String>)> {
        let tab = self.active_tab()?;
        if let Some(path) = tab.path.as_ref() {
            let key = normalize_doc_key(&path.to_string_lossy());
            if !key.is_empty() {
                return Some((key.clone(), tab.name.clone(), Some(key)));
            }
        }
        Some((format!("tab:{}", tab.id), tab.name.clone(), None))
    }

    /// Whether the current active tab differs from the document bound to this non-empty chat.
    pub(super) fn ai_proposal_doc_mismatch(&self) -> bool {
        if !self.ai_chat.has_turns() {
            return false;
        }
        let Some(meta) = self.ai_history.session_meta.as_ref() else {
            return false;
        };
        let Some(tab) = self.active_tab() else {
            return false;
        };
        if let Some(bound_key) = meta.doc_key.as_deref().filter(|k| !k.is_empty()) {
            let cur_key = tab
                .path
                .as_ref()
                .map(|p| normalize_doc_key(&p.to_string_lossy()))
                .unwrap_or_default();
            return cur_key != bound_key;
        }
        if let Some(bound_tab_id) = self.ai_history.bound_tab {
            return tab.id != bound_tab_id;
        }
        false
    }

    /// Compute whether an unobtrusive L1 switch prompt should be shown in the AI drawer.
    pub(super) fn ai_doc_switch_prompt(&self) -> Option<AiDocSwitchPrompt> {
        if !self.ai_chat.has_turns() {
            return None;
        }
        let meta = self.ai_history.session_meta.as_ref()?;
        let (current_doc_token, current_doc_name, current_doc_key) = self.active_doc_token()?;

        let bound_doc_name =
            if let Some(bound_key) = meta.doc_key.as_deref().filter(|k| !k.is_empty()) {
                if current_doc_key.as_deref() == Some(bound_key) {
                    return None;
                }
                meta.doc_name
                    .clone()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| {
                        meta.doc_path
                            .as_deref()
                            .and_then(|p| Path::new(p).file_name())
                            .and_then(|n| n.to_str())
                            .unwrap_or("Document")
                            .to_owned()
                    })
            } else {
                let bound_tab_id = self.ai_history.bound_tab?;
                let tab = self.active_tab()?;
                if tab.id == bound_tab_id {
                    return None;
                }
                meta.doc_name
                    .clone()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "Untitled".to_owned())
            };

        if self
            .ai_history
            .dismissed_docs
            .contains(&(meta.id.clone(), current_doc_token.clone()))
        {
            return None;
        }

        let existing_session_id = current_doc_key
            .as_deref()
            .and_then(|k| self.ai_history.index.latest_for_doc(k, Some(&meta.id)))
            .map(|s| s.id.clone());

        Some(AiDocSwitchPrompt {
            session_id: meta.id.clone(),
            bound_doc_name,
            current_doc_name,
            current_doc_token,
            existing_session_id,
        })
    }

    /// True while a document-switch prompt is awaiting user decision, preventing
    /// `reconcile_ai_active_document` from silently replacing the bound document chip.
    pub(super) fn is_ai_doc_switch_pending(&self) -> bool {
        self.ai_doc_switch_prompt().is_some()
    }

    /// User chose "Stay here": silence the prompt for this `(session, doc)` pair and
    /// sync the newly viewed tab into the active context chip.
    pub(super) fn dismiss_ai_doc_switch_and_stay(&mut self, c: &mut Context<Self>) {
        if let Some(prompt) = self.ai_doc_switch_prompt() {
            self.ai_history
                .dismissed_docs
                .insert((prompt.session_id, prompt.current_doc_token));
            self.ai_last_active_tab = None;
            self.attach_active_document_to_chat(c);
            c.notify();
        }
    }

    /// Load `index.json` asynchronously on startup and auto-restore the last active
    /// session (Scheme A) when local history is enabled and not in `--preview` mode.
    pub(super) fn load_ai_history_index(&mut self, c: &mut Context<Self>) {
        if self.ephemeral {
            return;
        }
        let Some(root) = history_dir() else {
            return;
        };
        let shared = Arc::clone(shared_ai_history_store());
        let restore_active = self.prefs.ai.save_history;
        self.ai_history.load_gen = self.ai_history.load_gen.wrapping_add(1);
        let generation = self.ai_history.load_gen;
        let worker = c.background_executor().spawn(async move {
            let (store, index) = ChatHistoryStore::open(root)?;
            let restored = if restore_active && let Some(active_id) = index.active_id.as_deref() {
                store.load_session(active_id).ok()
            } else {
                None
            };
            if let Ok(mut guard) = shared.lock() {
                *guard = Some(store);
            }
            Ok::<(HistoryIndex, Option<PersistedChatSession>), std::io::Error>((index, restored))
        });
        c.spawn(async move |this, cx| {
            let result = worker.await;
            let _ = this.update(cx, |s, c| {
                if s.ai_history.load_gen != generation || s.ai_history.save_gen != 0 {
                    return;
                }
                match result {
                    Ok((index, restored)) => {
                        s.ai_history.index = index;
                        if s.prefs.ai.save_history
                            && !s.ai_chat.has_turns()
                            && s.ai_history.session_meta.is_none()
                            && let Some(session) = restored
                        {
                            s.apply_restored_ai_session(session, c);
                        }
                        c.notify();
                    }
                    Err(err) => {
                        s.notice = Some(
                            crate::i18n::t(s.prefs.language)
                                .ai_history_load_failed(&err.to_string()),
                        );
                        c.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// Cancel any in-flight async `load_session` / startup history load so a stale disk
    /// read can never overwrite a newer conversation transition or mutation.
    pub(super) fn invalidate_pending_ai_history_load(&mut self) {
        self.ai_history.load_gen = self.ai_history.load_gen.wrapping_add(1);
    }

    fn apply_restored_ai_session(&mut self, session: PersistedChatSession, c: &mut Context<Self>) {
        self.ai_chat_stream_gen = self.ai_chat_stream_gen.wrapping_add(1);
        if let Some(handle) = self.ai_chat_abort.take() {
            handle.abort();
        }
        self.ai_chat_busy = false;
        self.ai_chat_active_turn = None;
        self.ai_chat = session.into_conversation();
        self.ai_history.session_meta = Some(session.meta);
        self.ai_history.bound_tab = None;
        self.ai_review_pane = None;
        self.ai_last_active_tab = None;
        if !self.is_ai_doc_switch_pending() {
            self.attach_active_document_to_chat(c);
        }
        self.ai_chat_scroll.scroll_to_bottom();
    }

    /// Enqueue a disk mutation on the per-window serial AI history queue so writes never
    /// race, reorder, or resurrect deleted/cleared sessions.
    fn enqueue_ai_history_write(&mut self, op: AiHistoryWriteOp, c: &mut Context<Self>) {
        self.ai_history.save_gen = self.ai_history.save_gen.wrapping_add(1);
        let op_gen = self.ai_history.save_gen;
        if self.ephemeral {
            return;
        }
        match &op {
            AiHistoryWriteOp::ClearAll => {
                self.ai_history.write_queue.clear();
            }
            AiHistoryWriteOp::Delete(del_id) => {
                self.ai_history
                    .write_queue
                    .retain(|(_, queued)| match queued {
                        AiHistoryWriteOp::SaveSession { session, .. } => &session.meta.id != del_id,
                        AiHistoryWriteOp::TogglePin(id) => id != del_id,
                        AiHistoryWriteOp::Rename { id, .. } => id != del_id,
                        AiHistoryWriteOp::SetActive(Some(id)) => id != del_id,
                        _ => true,
                    });
            }
            AiHistoryWriteOp::SaveSession { session, .. } => {
                if let Some((_, AiHistoryWriteOp::SaveSession { session: prev, .. })) =
                    self.ai_history.write_queue.back()
                    && prev.meta.id == session.meta.id
                {
                    self.ai_history.write_queue.pop_back();
                }
            }
            AiHistoryWriteOp::SetActive(_) => {
                if matches!(
                    self.ai_history.write_queue.back(),
                    Some((_, AiHistoryWriteOp::SetActive(_)))
                ) {
                    self.ai_history.write_queue.pop_back();
                }
            }
            _ => {}
        }
        self.ai_history.write_queue.push_back((op_gen, op));
        if !self.ai_history.writing {
            self.pump_ai_history_write_queue(c);
        }
    }

    fn pump_ai_history_write_queue(&mut self, c: &mut Context<Self>) {
        if self.ephemeral || self.ai_history.writing {
            return;
        }
        let Some((op_gen, op)) = self.ai_history.write_queue.pop_front() else {
            return;
        };
        let Some(root) = history_dir() else {
            self.ai_history.write_queue.clear();
            return;
        };
        let report_error = !matches!(
            op,
            AiHistoryWriteOp::SetActive(_) | AiHistoryWriteOp::UpdateDocs { .. }
        );
        self.ai_history.in_flight_save = match &op {
            AiHistoryWriteOp::SaveSession { session, .. } => Some((**session).clone()),
            _ => None,
        };
        let shared = Arc::clone(shared_ai_history_store());
        self.ai_history.writing = true;

        let worker = c
            .background_executor()
            .spawn(async move { execute_ai_history_write_op(&root, &shared, op) });
        c.spawn(async move |this, cx| {
            let res = worker.await;
            let _ = this.update(cx, |s, c| {
                s.ai_history.writing = false;
                s.ai_history.in_flight_save = None;
                let is_latest =
                    s.ai_history.save_gen == op_gen && s.ai_history.write_queue.is_empty();
                match res {
                    Ok(index) => {
                        if is_latest {
                            s.ai_history.index = index;
                            c.notify();
                        }
                    }
                    Err(err) => {
                        if report_error {
                            s.notice = Some(
                                crate::i18n::t(s.prefs.language)
                                    .ai_history_save_failed(&err.to_string()),
                            );
                            c.notify();
                        }
                    }
                }
                if !s.ai_history.write_queue.is_empty() {
                    s.pump_ai_history_write_queue(c);
                }
            });
        })
        .detach();
    }

    /// Drain queued AI history writes for `shutdown_checkpoint` so normal app quit waits
    /// for both any in-flight write and pending queued operations.
    pub(super) fn take_pending_ai_history_flush(
        &mut self,
    ) -> (Option<std::path::PathBuf>, Vec<AiHistoryWriteOp>, bool) {
        if self.ephemeral {
            self.ai_history.write_queue.clear();
            return (None, Vec::new(), false);
        }
        let mut ops: Vec<AiHistoryWriteOp> = self
            .ai_history
            .write_queue
            .drain(..)
            .map(|(_, op)| op)
            .collect();
        if self.ai_chat_busy
            && self.prefs.ai.save_history
            && self.ai_chat.has_turns()
            && let Some(mut meta) = self.ai_history.session_meta.clone()
        {
            meta.updated_at = now_unix_secs();
            let persisted = PersistedChatSession::from_conversation(meta, &self.ai_chat);
            ops.push(AiHistoryWriteOp::SaveSession {
                session: Box::new(persisted),
                set_active: true,
            });
        }
        (history_dir(), ops, self.ai_history.writing)
    }

    /// Ensure the active conversation has a [`ChatSessionMeta`] before sending a turn.
    /// Binds the primary document on the first turn so later tab switches can warn against
    /// context pollution.
    pub(super) fn ensure_active_ai_session_meta(&mut self, first_prompt: &str) {
        let now = now_unix_secs();
        let active_model = self
            .prefs
            .ai
            .resolved_primary()
            .map(|(_, m)| m)
            .filter(|m| !m.is_empty());

        if let Some(meta) = self.ai_history.session_meta.as_mut() {
            meta.updated_at = now;
            if let Some(model) = active_model {
                meta.last_model = Some(model);
            }
            if !meta.title_manual && meta.title.trim().is_empty() {
                meta.title = auto_title_from_prompt(first_prompt);
            }
            return;
        }

        let (doc_path, doc_key, doc_name, bound_tab) = if let Some(tab) = self.active_tab() {
            if let Some(path) = tab.path.as_ref() {
                let display = crate::storage::display_path(path);
                let key = normalize_doc_key(&display);
                (
                    Some(display),
                    (!key.is_empty()).then_some(key),
                    Some(tab.name.clone()),
                    Some(tab.id),
                )
            } else {
                (None, None, Some(tab.name.clone()), Some(tab.id))
            }
        } else {
            (None, None, None, None)
        };

        let workspace_root = self.folder.as_deref().map(crate::storage::display_path);

        let title = auto_title_from_prompt(first_prompt);
        self.ai_history.bound_tab = bound_tab;
        self.ai_history.session_meta = Some(ChatSessionMeta {
            id: generate_session_id(now),
            title,
            title_manual: false,
            created_at: now,
            updated_at: now,
            pinned: false,
            mode: self.ai_chat.mode,
            turn_count: 0,
            preview: String::new(),
            doc_path,
            doc_key,
            doc_name,
            workspace_root,
            last_model: active_model,
            total_usage: crate::ai::Usage::default(),
        });
    }

    /// Return the latest in-flight or queued (not-yet-flushed) session snapshot for `id`,
    /// replaying any subsequent queued metadata mutations so rapid back-and-forth switches
    /// stay exact without keeping an unbounded or stale multi-window memory cache.
    fn pending_session_in_queue(&self, id: &str) -> Option<PersistedChatSession> {
        let mut latest: Option<PersistedChatSession> = self
            .ai_history
            .in_flight_save
            .as_ref()
            .filter(|s| s.meta.id == id)
            .cloned();
        for (_, op) in &self.ai_history.write_queue {
            match op {
                AiHistoryWriteOp::SaveSession { session, .. } if session.meta.id == id => {
                    latest = Some((**session).clone());
                }
                AiHistoryWriteOp::TogglePin(target) if target == id => {
                    if let Some(session) = latest.as_mut() {
                        session.meta.pinned = !session.meta.pinned;
                    }
                }
                AiHistoryWriteOp::Rename { id: target, title } if target == id => {
                    if let Some(session) = latest.as_mut() {
                        session.meta.title = normalize_session_title(title);
                        session.meta.title_manual = true;
                    }
                }
                AiHistoryWriteOp::UpdateDocs {
                    ids,
                    doc_path,
                    doc_key,
                    doc_name,
                } if ids.iter().any(|sid| sid == id) => {
                    if let Some(session) = latest.as_mut() {
                        session.meta.doc_path = Some(doc_path.clone());
                        session.meta.doc_key = Some(doc_key.clone());
                        session.meta.doc_name = Some(doc_name.clone());
                    }
                }
                AiHistoryWriteOp::Delete(target) if target == id => {
                    latest = None;
                }
                AiHistoryWriteOp::ClearAll => {
                    latest = None;
                }
                _ => {}
            }
        }
        latest
    }

    /// Snapshot and persist the active conversation when history retention is enabled
    /// (`prefs.ai.save_history`). In `--preview` mode, updates remain bounded in-memory only.
    pub(super) fn persist_active_ai_session(&mut self, set_active: bool, c: &mut Context<Self>) {
        if !self.prefs.ai.save_history || !self.ai_chat.has_turns() {
            return;
        }
        let Some(mut meta) = self.ai_history.session_meta.clone() else {
            return;
        };
        meta.updated_at = now_unix_secs();
        let persisted = PersistedChatSession::from_conversation(meta, &self.ai_chat);
        self.ai_history.session_meta = Some(persisted.meta.clone());

        // Update in-memory index immediately so the UI is instant.
        if let Some(existing) = self
            .ai_history
            .index
            .sessions
            .iter_mut()
            .find(|s| s.id == persisted.meta.id)
        {
            *existing = persisted.meta.clone();
        } else {
            self.ai_history.index.sessions.push(persisted.meta.clone());
        }
        if set_active {
            self.ai_history.index.active_id = Some(persisted.meta.id.clone());
        }
        self.ai_history.index.sort_sessions();

        if self.ephemeral {
            self.ai_history
                .ephemeral_sessions
                .insert(persisted.meta.id.clone(), persisted);
            while self.ai_history.index.sessions.len() > MAX_HISTORY_SESSIONS {
                if let Some(pos) = self.ai_history.index.sessions.iter().rposition(|s| {
                    !s.pinned && self.ai_history.index.active_id.as_deref() != Some(s.id.as_str())
                }) {
                    let removed = self.ai_history.index.sessions.remove(pos);
                    self.ai_history.ephemeral_sessions.remove(&removed.id);
                } else {
                    break;
                }
            }
            return;
        }

        self.enqueue_ai_history_write(
            AiHistoryWriteOp::SaveSession {
                session: Box::new(persisted),
                set_active,
            },
            c,
        );
    }

    /// Start a fresh blank AI conversation (archiving the current one first if non-empty).
    pub(super) fn start_new_ai_chat_session(&mut self, c: &mut Context<Self>) {
        self.invalidate_pending_ai_history_load();
        if self.ai_chat_busy {
            self.cancel_ai_chat(c);
        } else if self.ai_chat.has_turns() {
            self.persist_active_ai_session(false, c);
        }
        self.ai_chat_stream_gen = self.ai_chat_stream_gen.wrapping_add(1);
        self.ai_chat.clear();
        self.ai_history.session_meta = None;
        self.ai_history.bound_tab = None;
        self.ai_history.open = false;
        self.ai_context_picker_open = false;
        self.ai_model_picker_open = false;
        self.ai_send_picker_open = false;
        self.ai_review_pane = None;
        self.ai_last_active_tab = None;
        self.ai_history.index.active_id = None;
        self.attach_active_document_to_chat(c);

        if !self.ephemeral && self.prefs.ai.save_history {
            self.enqueue_ai_history_write(AiHistoryWriteOp::SetActive(None), c);
        }
        c.notify();
    }

    /// Switch to an existing history session by ID (cancelling & saving any in-flight stream first).
    pub(super) fn open_ai_history_session(
        &mut self,
        session_id: String,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self
            .ai_history
            .session_meta
            .as_ref()
            .is_some_and(|m| m.id == session_id)
        {
            self.invalidate_pending_ai_history_load();
            self.ai_history.open = false;
            w.focus(&self.ai_chat_input.focus_handle(c), c);
            c.notify();
            return;
        }

        if self.ai_chat_busy {
            self.cancel_ai_chat(c);
        } else if self.ai_chat.has_turns() {
            self.persist_active_ai_session(false, c);
        }

        if self.ephemeral {
            self.invalidate_pending_ai_history_load();
            if let Some(cached) = self.ai_history.ephemeral_sessions.get(&session_id).cloned() {
                self.ai_history.open = false;
                self.ai_history.index.active_id = Some(session_id);
                self.apply_restored_ai_session(cached, c);
                w.focus(&self.ai_chat_input.focus_handle(c), c);
                c.notify();
            }
            return;
        }

        // If this session still has an in-flight or queued write in this window, use that
        // exact snapshot immediately; otherwise always read fresh from disk so edits made in
        // another window are never shadowed by a stale memory cache.
        if let Some(pending) = self.pending_session_in_queue(&session_id) {
            self.invalidate_pending_ai_history_load();
            self.ai_history.open = false;
            self.ai_history.index.active_id = Some(session_id.clone());
            self.apply_restored_ai_session(pending, c);
            self.persist_active_id_async(Some(session_id), c);
            w.focus(&self.ai_chat_input.focus_handle(c), c);
            c.notify();
            return;
        }

        let Some(root) = history_dir() else {
            return;
        };
        let shared = Arc::clone(shared_ai_history_store());
        self.ai_history.load_gen = self.ai_history.load_gen.wrapping_add(1);
        let generation = self.ai_history.load_gen;
        let target_id = session_id.clone();

        let worker = c.background_executor().spawn(async move {
            let mut guard = shared
                .lock()
                .map_err(|_| std::io::Error::other("AI history store lock poisoned"))?;
            if guard.is_none() {
                let (store, _) = ChatHistoryStore::open(root)?;
                *guard = Some(store);
            }
            let store = guard
                .as_ref()
                .ok_or_else(|| std::io::Error::other("AI history store not initialized"))?;
            store.load_session(&target_id)
        });

        c.spawn_in(w, async move |this, cx| {
            let res = worker.await;
            let _ = this.update_in(cx, |s, w, c| {
                if s.ai_history.load_gen != generation {
                    return;
                }
                match res {
                    Ok(mut session) => {
                        let loaded_id = session.meta.id.clone();
                        // Replay any queued-but-not-yet-flushed metadata mutations so a rapid
                        // Rename/TogglePin/UpdateDocs is never overwritten by a stale disk read.
                        for (_, op) in &s.ai_history.write_queue {
                            match op {
                                AiHistoryWriteOp::TogglePin(target) if target == &loaded_id => {
                                    session.meta.pinned = !session.meta.pinned;
                                }
                                AiHistoryWriteOp::Rename { id: target, title }
                                    if target == &loaded_id =>
                                {
                                    session.meta.title = normalize_session_title(title);
                                    session.meta.title_manual = true;
                                }
                                AiHistoryWriteOp::UpdateDocs {
                                    ids,
                                    doc_path,
                                    doc_key,
                                    doc_name,
                                } if ids.iter().any(|sid| sid == &loaded_id) => {
                                    session.meta.doc_path = Some(doc_path.clone());
                                    session.meta.doc_key = Some(doc_key.clone());
                                    session.meta.doc_name = Some(doc_name.clone());
                                }
                                _ => {}
                            }
                        }
                        s.ai_history.index.active_id = Some(loaded_id.clone());
                        s.ai_history.open = false;
                        s.apply_restored_ai_session(session, c);
                        s.persist_active_id_async(Some(loaded_id), c);
                        w.focus(&s.ai_chat_input.focus_handle(c), c);
                    }
                    Err(err) => {
                        s.notice = Some(
                            crate::i18n::t(s.prefs.language)
                                .ai_history_load_failed(&err.to_string()),
                        );
                    }
                }
                c.notify();
            });
        })
        .detach();
        c.notify();
    }

    fn persist_active_id_async(&mut self, active_id: Option<String>, c: &mut Context<Self>) {
        if self.ephemeral || !self.prefs.ai.save_history {
            return;
        }
        self.enqueue_ai_history_write(AiHistoryWriteOp::SetActive(active_id), c);
    }

    pub(super) fn toggle_ai_history_view(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.ai_history.open = !self.ai_history.open;
        if self.ai_history.open {
            self.ai_context_picker_open = false;
            self.ai_model_picker_open = false;
            self.ai_send_picker_open = false;
            w.focus(&self.ai_history.search.focus_handle(c), c);
        } else {
            w.focus(&self.ai_chat_input.focus_handle(c), c);
        }
        c.notify();
    }

    pub(super) fn toggle_pin_ai_session(&mut self, id: String, c: &mut Context<Self>) {
        if let Some(meta) = self
            .ai_history
            .index
            .sessions
            .iter_mut()
            .find(|s| s.id == id)
        {
            meta.pinned = !meta.pinned;
            let pinned = meta.pinned;
            if let Some(active) = self.ai_history.session_meta.as_mut()
                && active.id == id
            {
                active.pinned = pinned;
            }
            if let Some(cached) = self.ai_history.ephemeral_sessions.get_mut(&id) {
                cached.meta.pinned = pinned;
            }
            self.ai_history.index.sort_sessions();
            c.notify();
        }
        if self.ephemeral {
            return;
        }
        self.enqueue_ai_history_write(AiHistoryWriteOp::TogglePin(id), c);
    }

    pub(super) fn prompt_rename_ai_session(
        &mut self,
        id: String,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let current = self
            .ai_history
            .index
            .find(&id)
            .map(|m| m.title.clone())
            .unwrap_or_default();
        self.entry_error = None;
        let ph = crate::i18n::t(self.prefs.language).ai_history_rename_ph;
        self.new_file_name.update(c, |input, c| {
            input.set_placeholder(ph, w, c);
            input.set_value(&current, w, c);
        });
        self.show_panel(Panel::RenameAiSession(id), w, c);
        w.focus(&self.new_file_name.focus_handle(c), c);
        c.notify();
    }

    pub(super) fn confirm_rename_ai_session(
        &mut self,
        id: String,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let cleaned = normalize_session_title(&self.new_file_name.read(c).value());
        if cleaned.is_empty() {
            self.entry_error = Some(crate::i18n::t(self.prefs.language).err_invalid_name.into());
            c.notify();
            return;
        }
        if let Some(meta) = self
            .ai_history
            .index
            .sessions
            .iter_mut()
            .find(|s| s.id == id)
        {
            meta.title = cleaned.clone();
            meta.title_manual = true;
        }
        if let Some(active) = self.ai_history.session_meta.as_mut()
            && active.id == id
        {
            active.title = cleaned.clone();
            active.title_manual = true;
        }
        if let Some(cached) = self.ai_history.ephemeral_sessions.get_mut(&id) {
            cached.meta.title = cleaned.clone();
            cached.meta.title_manual = true;
        }
        self.panel = None;
        self.entry_error = None;
        self.notice = Some(
            crate::i18n::t(self.prefs.language)
                .ai_history_renamed
                .into(),
        );
        if self.ai_history.open {
            w.focus(&self.ai_history.search.focus_handle(c), c);
        } else {
            w.focus(&self.ai_chat_input.focus_handle(c), c);
        }
        c.notify();

        if self.ephemeral {
            return;
        }
        self.enqueue_ai_history_write(AiHistoryWriteOp::Rename { id, title: cleaned }, c);
    }

    pub(super) fn confirm_delete_ai_session(
        &mut self,
        id: String,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.invalidate_pending_ai_history_load();
        let deleting_active = self
            .ai_history
            .session_meta
            .as_ref()
            .is_some_and(|m| m.id == id);
        if deleting_active {
            self.ai_chat_stream_gen = self.ai_chat_stream_gen.wrapping_add(1);
            if self.ai_chat_busy {
                if let Some(handle) = self.ai_chat_abort.take() {
                    handle.abort();
                }
                self.ai_chat_busy = false;
                self.ai_chat_active_turn = None;
            }
            self.ai_chat.clear();
            self.ai_history.session_meta = None;
            self.ai_history.bound_tab = None;
            self.ai_review_pane = None;
            self.ai_last_active_tab = None;
            self.attach_active_document_to_chat(c);
        }
        self.ai_history.index.sessions.retain(|s| s.id != id);
        if self.ai_history.index.active_id.as_deref() == Some(id.as_str()) {
            self.ai_history.index.active_id = None;
        }
        self.ai_history.ephemeral_sessions.remove(&id);
        self.ai_history.dismissed_docs.retain(|(sid, _)| sid != &id);
        self.panel = None;
        self.notice = Some(
            crate::i18n::t(self.prefs.language)
                .ai_history_deleted
                .into(),
        );
        if self.ai_history.open {
            w.focus(&self.ai_history.search.focus_handle(c), c);
        } else {
            self.focus_writer(w, c);
        }
        c.notify();

        if self.ephemeral {
            return;
        }
        self.enqueue_ai_history_write(AiHistoryWriteOp::Delete(id), c);
    }

    pub(super) fn confirm_clear_ai_history(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.invalidate_pending_ai_history_load();
        self.ai_chat_stream_gen = self.ai_chat_stream_gen.wrapping_add(1);
        if self.ai_chat_busy {
            if let Some(handle) = self.ai_chat_abort.take() {
                handle.abort();
            }
            self.ai_chat_busy = false;
            self.ai_chat_active_turn = None;
        }
        self.ai_chat.clear();
        self.ai_history.session_meta = None;
        self.ai_history.bound_tab = None;
        self.ai_review_pane = None;
        self.ai_last_active_tab = None;
        self.ai_history.index = HistoryIndex::default();
        self.ai_history.ephemeral_sessions.clear();
        self.ai_history.dismissed_docs.clear();
        self.attach_active_document_to_chat(c);
        self.panel = None;
        self.notice = Some(
            crate::i18n::t(self.prefs.language)
                .ai_history_cleared
                .into(),
        );
        self.focus_writer(w, c);
        c.notify();

        if self.ephemeral {
            return;
        }
        self.enqueue_ai_history_write(AiHistoryWriteOp::ClearAll, c);
    }

    pub(super) fn toggle_ai_save_history(&mut self, c: &mut Context<Self>) {
        self.prefs.ai.save_history = !self.prefs.ai.save_history;
        if self.prefs.ai.save_history {
            if self.ai_chat.has_turns() {
                self.persist_active_ai_session(true, c);
            }
        } else {
            self.ai_history.index.active_id = None;
            if !self.ephemeral {
                self.enqueue_ai_history_write(AiHistoryWriteOp::SetActive(None), c);
            }
        }
        c.notify();
        self.persist_preferences(c);
    }

    /// Keep bound document metadata in sync when an untitled draft is first saved or an
    /// existing file is renamed. `Save As` on an already-saved file leaves the original
    /// document's historical conversations intact so they remain tied to the original file.
    pub(super) fn sync_ai_session_bound_doc_on_save(
        &mut self,
        tab_id: usize,
        old_path: Option<&Path>,
        new_path: &Path,
        new_name: &str,
        is_rename: bool,
        c: &mut Context<Self>,
    ) {
        // Save / Save As on an already-saved document: do not migrate the original file's history.
        if !is_rename && old_path.is_some() {
            return;
        }
        let display = crate::storage::display_path(new_path);
        let new_key = normalize_doc_key(&display);
        if new_key.is_empty() {
            return;
        }
        let old_key = if is_rename {
            old_path.map(|p| normalize_doc_key(&p.to_string_lossy()))
        } else {
            None
        };

        let mut active_updated_id: Option<String> = None;
        if let Some(meta) = self.ai_history.session_meta.as_mut() {
            let matches_tab = self.ai_history.bound_tab == Some(tab_id);
            let matches_old = old_key
                .as_deref()
                .is_some_and(|ok| !ok.is_empty() && meta.matches_doc_key(ok));
            if matches_tab || matches_old {
                meta.doc_path = Some(display.clone());
                meta.doc_key = Some(new_key.clone());
                meta.doc_name = Some(new_name.to_owned());
                active_updated_id = Some(meta.id.clone());
            }
        }
        let mut persisted_ids: Vec<String> = Vec::new();
        for item in &mut self.ai_history.index.sessions {
            let matches_old = old_key
                .as_deref()
                .is_some_and(|ok| !ok.is_empty() && item.matches_doc_key(ok));
            let matches_active = active_updated_id.as_deref() == Some(item.id.as_str());
            if matches_old || matches_active {
                item.doc_path = Some(display.clone());
                item.doc_key = Some(new_key.clone());
                item.doc_name = Some(new_name.to_owned());
                persisted_ids.push(item.id.clone());
            }
        }
        for sid in &persisted_ids {
            if let Some(cached) = self.ai_history.ephemeral_sessions.get_mut(sid) {
                cached.meta.doc_path = Some(display.clone());
                cached.meta.doc_key = Some(new_key.clone());
                cached.meta.doc_name = Some(new_name.to_owned());
            }
        }
        if persisted_ids.is_empty() || self.ephemeral {
            return;
        }
        self.enqueue_ai_history_write(
            AiHistoryWriteOp::UpdateDocs {
                ids: persisted_ids,
                doc_path: display,
                doc_key: new_key,
                doc_name: new_name.to_owned(),
            },
            c,
        );
    }

    /// Render the quiet L1 inline banner prompting the user when switching away from a
    /// bound document on a non-empty AI conversation.
    pub(super) fn ai_doc_switch_banner_view(
        &self,
        prompt: AiDocSwitchPrompt,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.p();
        let t = crate::i18n::t(self.prefs.language);
        let notice_text =
            t.ai_history_doc_switch_notice(&prompt.bound_doc_name, &prompt.current_doc_name);
        let resume_id = prompt.existing_session_id.clone();
        let resume_label = t.ai_history_switch_resume_doc(&prompt.current_doc_name);
        let new_label = if resume_id.is_some() {
            t.ai_history_switch_new.to_owned()
        } else {
            t.ai_history_switch_new_doc(&prompt.current_doc_name)
        };

        div()
            .w_full()
            .flex_shrink_0()
            .px(px(12.))
            .py(px(8.))
            .bg(p.accent_soft(if p.dark { 0.14 } else { 0.08 }))
            .border_b_1()
            .border_color(p.accent_soft(if p.dark { 0.34 } else { 0.22 }))
            .flex()
            .flex_col()
            .gap(px(7.))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_start()
                            .gap(px(6.))
                            .child(
                                div()
                                    .pt(px(2.))
                                    .flex_shrink_0()
                                    .text_color(rgb(p.accent))
                                    .child(icon("file").with_size(px(13.))),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(11.5))
                                    .line_height(relative(1.45))
                                    .text_color(rgb(p.ink))
                                    .child(notice_text),
                            ),
                    )
                    .child(
                        button(
                            "ai-switch-dismiss",
                            "close",
                            t.ai_history_switch_stay,
                            p,
                            cx,
                        )
                        .compact()
                        .quiet()
                        .on_click(cx.listener(|s, _, _, c| {
                            s.dismiss_ai_doc_switch_and_stay(c);
                        })),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .when_some(resume_id, |d, sid| {
                        d.child(
                            UiButton::new("ai-switch-resume", resume_label, p)
                                .scale(ButtonScale::Sm)
                                .tone(ButtonTone::Primary)
                                .icon("history")
                                .on_click(cx.listener(move |s, _, w, c| {
                                    s.open_ai_history_session(sid.clone(), w, c);
                                })),
                        )
                    })
                    .child(
                        UiButton::new("ai-switch-new", new_label, p)
                            .scale(ButtonScale::Sm)
                            .tone(if prompt.existing_session_id.is_some() {
                                ButtonTone::Secondary
                            } else {
                                ButtonTone::Primary
                            })
                            .icon("plus")
                            .on_click(cx.listener(|s, _, w, c| {
                                s.start_new_ai_chat_session(c);
                                w.focus(&s.ai_chat_input.focus_handle(c), c);
                            })),
                    )
                    .child(
                        UiButton::new("ai-switch-stay", t.ai_history_switch_stay, p)
                            .scale(ButtonScale::Sm)
                            .tone(ButtonTone::Ghost)
                            .on_click(cx.listener(|s, _, _, c| {
                                s.dismiss_ai_doc_switch_and_stay(c);
                            })),
                    ),
            )
    }

    /// Render the in-drawer conversation history browser (search, doc filter, time groups,
    /// pin/rename/delete actions, and clear-all footer).
    pub(super) fn ai_history_panel_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.p();
        let t = crate::i18n::t(self.prefs.language);
        let query_raw = self.ai_history.search.read(cx).value();
        let query_lower = query_raw.trim().to_lowercase();
        let active_doc = self.active_doc_key_and_name();
        let filter_doc_enabled = self.ai_history.filter_doc && active_doc.is_some();
        let active_session_id = self.ai_history.session_meta.as_ref().map(|m| m.id.as_str());
        let now = now_unix_secs();

        let filtered: Vec<&ChatSessionMeta> = self
            .ai_history
            .index
            .sessions
            .iter()
            .filter(|m| {
                if filter_doc_enabled
                    && let Some((doc_key, _)) = active_doc.as_ref()
                    && !m.matches_doc_key(doc_key)
                {
                    return false;
                }
                m.matches_query(&query_lower)
            })
            .collect();

        // ── Search & Scope Filter Bar ───────────────────────────────────────
        let mut toolbar = div()
            .w_full()
            .flex_shrink_0()
            .px(px(12.))
            .py(px(10.))
            .border_b_1()
            .border_color(Hsla {
                a: 0.45,
                ..rgb(p.edge).into()
            })
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .w_full()
                    .capture_key_down(cx.listener(|s, ev: &KeyDownEvent, w, c| {
                        if ev.keystroke.key == "escape" {
                            c.stop_propagation();
                            s.ai_history.open = false;
                            w.focus(&s.ai_chat_input.focus_handle(c), c);
                            c.notify();
                        }
                    }))
                    .child(
                        UiTextField::new("ai-history-search-input", &self.ai_history.search, p)
                            .height(32.)
                            .aria_label(t.ai_history_search_ph),
                    ),
            );

        if let Some((_, ref doc_name)) = active_doc {
            let doc_filter_label = format!("{} · {doc_name}", t.ai_history_filter_doc);
            toolbar = toolbar.child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        UiButton::new("ai-history-scope-all", t.ai_history_filter_all, p)
                            .scale(ButtonScale::Sm)
                            .tone(if !self.ai_history.filter_doc {
                                ButtonTone::Primary
                            } else {
                                ButtonTone::Secondary
                            })
                            .on_click(cx.listener(|s, _, _, c| {
                                s.ai_history.filter_doc = false;
                                c.notify();
                            })),
                    )
                    .child(
                        UiButton::new("ai-history-scope-doc", doc_filter_label, p)
                            .scale(ButtonScale::Sm)
                            .tone(if self.ai_history.filter_doc {
                                ButtonTone::Primary
                            } else {
                                ButtonTone::Secondary
                            })
                            .on_click(cx.listener(|s, _, _, c| {
                                s.ai_history.filter_doc = true;
                                c.notify();
                            })),
                    ),
            );
        }

        // ── Scrollable Grouped List ─────────────────────────────────────────
        let mut list_col = div()
            .id("ai-history-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.ai_history.scroll)
            .px(px(10.))
            .py(px(10.))
            .flex()
            .flex_col()
            .gap(px(4.));

        if filtered.is_empty() {
            let empty_msg = if !query_lower.is_empty() {
                t.ai_history_no_match
            } else if filter_doc_enabled {
                t.ai_history_empty_doc
            } else {
                t.ai_history_empty
            };
            list_col = list_col.child(
                div()
                    .w_full()
                    .pt(px(44.))
                    .px(px(16.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_color(Hsla {
                                a: 0.55,
                                ..rgb(p.muted).into()
                            })
                            .child(icon("history").with_size(px(22.))),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(rgb(p.muted))
                            .text_center()
                            .child(empty_msg),
                    )
                    .when(!query_lower.is_empty(), |d| {
                        d.child(
                            UiButton::new("ai-history-clear-search", t.clear_input, p)
                                .scale(ButtonScale::Sm)
                                .tone(ButtonTone::Secondary)
                                .on_click(cx.listener(|s, _, w, c| {
                                    s.ai_history
                                        .search
                                        .update(c, |st, c| st.set_value("", w, c));
                                    c.notify();
                                })),
                        )
                    }),
            );
        } else {
            let groups = [
                (HistoryGroup::Pinned, t.ai_history_group_pinned),
                (HistoryGroup::Today, t.ai_history_group_today),
                (HistoryGroup::Yesterday, t.ai_history_group_yesterday),
                (HistoryGroup::Week, t.ai_history_group_week),
                (HistoryGroup::Earlier, t.ai_history_group_earlier),
            ];
            let mut rendered_groups = 0usize;
            for (group_kind, group_label) in groups {
                let items: Vec<&ChatSessionMeta> = filtered
                    .iter()
                    .copied()
                    .filter(|m| classify_history_group(m, now) == group_kind)
                    .collect();
                if items.is_empty() {
                    continue;
                }
                list_col = list_col.child(
                    div()
                        .w_full()
                        .pt(px(if rendered_groups == 0 { 2. } else { 10. }))
                        .pb(px(4.))
                        .px(px(6.))
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.muted))
                        .child(group_label),
                );
                rendered_groups += 1;

                for meta in items {
                    let is_active = active_session_id == Some(meta.id.as_str());
                    let title = if meta.title.trim().is_empty() {
                        t.ai_history_untitled.to_owned()
                    } else {
                        meta.title.clone()
                    };
                    let rel_time = t.recent_relative_time(meta.updated_at, now);
                    let turns_text = t.ai_history_turns_badge(meta.turn_count.max(1));
                    let doc_badge = meta.doc_name.clone().filter(|s| !s.is_empty());

                    let open_id = meta.id.clone();
                    let pin_id = meta.id.clone();
                    let rename_id = meta.id.clone();
                    let del_id = meta.id.clone();
                    let del_title = title.clone();
                    let is_pinned = meta.pinned;
                    let row_key = format!("ai-hist-row-{}", meta.id);
                    let pin_key = format!("ai-hist-pin-{}", meta.id);
                    let rename_key = format!("ai-hist-ren-{}", meta.id);
                    let del_key = format!("ai-hist-del-{}", meta.id);

                    let row_bg: Hsla = if is_active {
                        p.accent_soft(if p.dark { 0.18 } else { 0.10 })
                    } else {
                        rgb(p.paper).into()
                    };
                    let row_border: Hsla = if is_active {
                        p.accent_soft(if p.dark { 0.45 } else { 0.30 })
                    } else {
                        Hsla {
                            a: 0.45,
                            ..rgb(p.edge).into()
                        }
                    };

                    list_col = list_col.child(
                        div()
                            .id(SharedString::from(row_key))
                            .w_full()
                            .px(px(10.))
                            .py(px(8.))
                            .rounded(px(9.))
                            .bg(row_bg)
                            .border_1()
                            .border_color(row_border)
                            .cursor_pointer()
                            .hover(move |s| if is_active { s } else { s.bg(rgb(p.hover)) })
                            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                            .on_click(cx.listener(move |s, _, w, c| {
                                s.open_ai_history_session(open_id.clone(), w, c);
                            }))
                            .flex()
                            .items_start()
                            .justify_between()
                            .gap(px(6.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap(px(5.))
                                            .when(is_pinned, |d| {
                                                d.child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .text_color(rgb(p.accent))
                                                        .child(icon("pin").with_size(px(11.))),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(px(12.5))
                                                    .font_weight(if is_active {
                                                        FontWeight::SEMIBOLD
                                                    } else {
                                                        FontWeight::MEDIUM
                                                    })
                                                    .text_color(rgb(if is_active {
                                                        p.accent
                                                    } else {
                                                        p.ink
                                                    }))
                                                    .child(title),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.))
                                            .text_size(px(11.))
                                            .text_color(rgb(p.muted))
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .child(format!("{rel_time} · {turns_text}")),
                                            )
                                            .when_some(doc_badge, |d, doc_lbl| {
                                                d.child(
                                                    div()
                                                        .min_w_0()
                                                        .max_w(px(140.))
                                                        .px(px(5.))
                                                        .py(px(1.))
                                                        .rounded(px(4.))
                                                        .bg(rgb(p.rail))
                                                        .border_1()
                                                        .border_color(Hsla {
                                                            a: 0.42,
                                                            ..rgb(p.edge).into()
                                                        })
                                                        .overflow_hidden()
                                                        .whitespace_nowrap()
                                                        .text_ellipsis()
                                                        .text_size(px(10.5))
                                                        .text_color(rgb(p.muted))
                                                        .child(doc_lbl),
                                                )
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(1.))
                                    .on_mouse_down(MouseButton::Left, |_, _, c| {
                                        c.stop_propagation()
                                    })
                                    .child(
                                        button(
                                            SharedString::from(pin_key),
                                            "pin",
                                            if is_pinned {
                                                t.ai_history_unpin
                                            } else {
                                                t.ai_history_pin
                                            },
                                            p,
                                            cx,
                                        )
                                        .compact()
                                        .quiet()
                                        .active(is_pinned)
                                        .on_click(
                                            cx.listener(move |s, _, _, c| {
                                                s.toggle_pin_ai_session(pin_id.clone(), c);
                                            }),
                                        ),
                                    )
                                    .child(
                                        button(
                                            SharedString::from(rename_key),
                                            "edit",
                                            t.ai_history_rename,
                                            p,
                                            cx,
                                        )
                                        .compact()
                                        .quiet()
                                        .on_click(
                                            cx.listener(move |s, _, w, c| {
                                                s.prompt_rename_ai_session(rename_id.clone(), w, c);
                                            }),
                                        ),
                                    )
                                    .child(
                                        button(
                                            SharedString::from(del_key),
                                            "trash",
                                            t.ai_history_delete,
                                            p,
                                            cx,
                                        )
                                        .compact()
                                        .quiet()
                                        .danger()
                                        .on_click(
                                            cx.listener(move |s, _, w, c| {
                                                s.show_panel(
                                                    Panel::DeleteAiSession {
                                                        id: del_id.clone(),
                                                        title: del_title.clone(),
                                                    },
                                                    w,
                                                    c,
                                                );
                                            }),
                                        ),
                                    ),
                            ),
                    );
                }
            }
        }

        // ── Quiet Footer with Return & Clear All ────────────────────────────
        let footer = div()
            .w_full()
            .flex_shrink_0()
            .px(px(12.))
            .py(px(8.))
            .border_t_1()
            .border_color(Hsla {
                a: 0.45,
                ..rgb(p.edge).into()
            })
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                UiButton::new("ai-history-back", t.ai_history_back, p)
                    .scale(ButtonScale::Sm)
                    .tone(ButtonTone::Ghost)
                    .icon("chevrons-left")
                    .on_click(cx.listener(|s, _, w, c| {
                        s.ai_history.open = false;
                        w.focus(&s.ai_chat_input.focus_handle(c), c);
                        c.notify();
                    })),
            )
            .when(!self.ai_history.index.sessions.is_empty(), |d| {
                d.child(
                    UiButton::new("ai-history-clear-all", t.ai_history_clear_all, p)
                        .scale(ButtonScale::Sm)
                        .tone(ButtonTone::Ghost)
                        .icon("trash")
                        .on_click(cx.listener(|s, _, w, c| {
                            s.show_panel(Panel::ClearAiHistory, w, c);
                        })),
                )
            });

        let disabled_banner = (!self.prefs.ai.save_history).then(|| {
            div()
                .w_full()
                .flex_shrink_0()
                .px(px(12.))
                .py(px(8.))
                .bg(p.accent_soft(if p.dark { 0.12 } else { 0.06 }))
                .border_b_1()
                .border_color(Hsla {
                    a: 0.45,
                    ..rgb(p.edge).into()
                })
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(11.5))
                        .line_height(relative(1.4))
                        .text_color(rgb(p.muted))
                        .child(t.ai_history_disabled_notice),
                )
                .child(
                    UiButton::new("ai-history-open-settings", t.ai_history_open_settings, p)
                        .scale(ButtonScale::Sm)
                        .tone(ButtonTone::Secondary)
                        .on_click(cx.listener(|s, _, w, c| {
                            s.open_ai_settings(w, c);
                        })),
                )
        });

        div()
            .size_full()
            .flex()
            .flex_col()
            .children(disabled_banner)
            .child(toolbar)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list_col)
                    .vertical_scrollbar(&self.ai_history.scroll),
            )
            .child(footer)
    }
}
