//! Main `Workbench` entity, tab/panel state types, window construction, and preferences persistence.

mod commands;
mod export;
mod files;
mod prefs;
mod search;
mod tabs;
mod updates;

#[allow(unused_imports)]
pub(in crate::desktop) use commands::{CommandAction, CommandItem, CommandScope};

use crate::desktop::{
    sample_document,
    theme::{Palette, all_theme_families, resolve_palette},
    writer::Writer,
};
use crate::preferences::{self, AppearanceMode, Preferences, UiLanguage};
use crate::storage::{FileSnapshot, FolderEntry};
use gpui_kit::{
    component::input::{InputEvent, InputState, TextareaState},
    *,
};
use std::{
    ops::Range,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
};

/// Sentinel recording ID for capturing the OS-level global summon/hide hotkey.
pub(in crate::desktop) const GLOBAL_HOTKEY_RECORD_ID: &str = "__global_hotkey__";

type SharedPreferencesStore = Arc<Mutex<(Option<preferences::Store>, u64)>>;

/// Process-wide preferences store shared across all open windows, paired with
/// the highest committed write sequence so an older worker can never overwrite
/// a newer write (including the final window-bounds flush on close).
fn shared_preferences_store() -> &'static SharedPreferencesStore {
    static STORE: OnceLock<SharedPreferencesStore> = OnceLock::new();
    STORE.get_or_init(|| Arc::new(Mutex::new((None, 0))))
}

fn next_preferences_write_seq() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    SEQ.fetch_add(1, Ordering::AcqRel) + 1
}

/// Best-effort user Documents directory (falls back to home, then current dir)
/// so Save-As / Export dialogs on Windows never open inside System32 or the install dir.
fn default_user_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from);
    if let Some(ref h) = home {
        let docs = h.join("Documents");
        if docs.is_dir() {
            return docs;
        }
        return h.clone();
    }
    PathBuf::from(".")
}

pub(in crate::desktop) struct TabState {
    pub id: usize,
    pub name: String,
    pub writer: Entity<Writer>,
    pub file: Option<FileSnapshot>,
    pub saved: Arc<str>,
    pub saving: bool,
    pub path: Option<PathBuf>,
    pub recovered: bool,
    pub conflict: bool,
    /// Latest disk snapshot seen externally while awaiting user Reload / Keep Current.
    pub external_disk_change: Option<FileSnapshot>,
    /// Cached `(mtime, len)` from the watcher so unchanged files skip full disk reads.
    pub external_last_meta: Option<(Option<std::time::SystemTime>, u64)>,
    pub autosave_failed_rev: Option<u64>,
    _subscription: Subscription,
}
impl TabState {
    pub fn dirty(&self, cx: &App) -> bool {
        let writer = self.writer.read(cx);
        writer.has_unsynced_prose() || writer.editor.document.source() != self.saved.as_ref()
    }
}
#[derive(Clone, PartialEq)]
pub(in crate::desktop) enum Panel {
    Appearance,
    ShortcutsHelp,
    View,
    Format,
    Close {
        index: usize,
        window: bool,
    },
    Error(String),
    SpeechSetup {
        title: String,
        body: String,
        settings_url: Option<String>,
        action_label: String,
    },
    Exit,
    Recent,
    RecentFolders,
    Tabs,
    Document(usize),
    Reload {
        tab: usize,
        revision: u64,
    },
    Link {
        tab: usize,
        revision: u64,
        range: Range<usize>,
        existing: bool,
    },
    Code {
        tab: usize,
        revision: u64,
        index: usize,
    },
    CommandPalette,
    FolderSearch,
    ContextMenu,
    SidebarFile {
        path: PathBuf,
        directory: bool,
    },
    RenameFile(PathBuf),
    NewFolder(PathBuf),
    DeleteFile(PathBuf),
    NewFile(PathBuf),
    Lightbox(crate::desktop::writer::LightboxContent),
    UpdateCenter,
    ExportPdf,
    ExportImage,
    ImageUploadFailed {
        error: String,
        tab_id: usize,
    },
    RenameAiSession(String),
    DeleteAiSession {
        id: String,
        title: String,
    },
    ClearAiHistory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum SettingsConflictPrompt {
    /// User chose "Quit on close" while Windows Quick Look is enabled.
    QuitDisablesQuickLook,
    /// User enabled Windows Quick Look while "Quit on close" is active.
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    EnableQuickLookNeedsTray,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum FontPickerTarget {
    Ui,
    Prose,
    Code,
    S3Preset,
    AiAddChannel,
    AiPrimaryModel,
    AiFastModel,
    Language,
}

impl FontPickerTarget {
    pub(in crate::desktop) fn index(self) -> usize {
        match self {
            Self::Ui => 0,
            Self::Prose => 1,
            Self::Code => 2,
            Self::S3Preset => 3,
            Self::AiAddChannel => 4,
            Self::AiPrimaryModel => 5,
            Self::AiFastModel => 6,
            Self::Language => 7,
        }
    }
}

/// Live state of an in-flight or completed software update download.
#[derive(Clone, Debug, Default)]
pub(in crate::desktop) enum UpdateDownloadState {
    #[default]
    Idle,
    Downloading {
        tag: String,
        downloaded: u64,
        total: u64,
    },
    Ready {
        tag: String,
        path: PathBuf,
    },
    Installing,
    Error(String),
}

/// UI-thread state for Settings → Software Updates (network I/O runs on workers
/// and publishes only when `generation` still matches).
#[derive(Default)]
pub(in crate::desktop) struct UpdateUiState {
    pub generation: u64,
    pub checking: bool,
    pub fetched_source: Option<crate::updater::UpdateSource>,
    pub releases: Vec<crate::updater::ReleaseInfo>,
    pub expanded_tag: Option<String>,
    pub history_open: bool,
    pub error: Option<String>,
    pub download: UpdateDownloadState,
    pub download_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

pub(in crate::desktop) enum ExportImageState {
    Rendering,
    Ready {
        bytes: Arc<Vec<u8>>,
        image: Arc<gpui_kit::Image>,
        width: u32,
        height: u32,
    },
    Error(String),
}

pub struct Workbench {
    pub(in crate::desktop) tabs: Vec<TabState>,
    pub(in crate::desktop) active: usize,
    next_id: usize,
    pub(in crate::desktop) palette: usize,
    pub(in crate::desktop) dark: bool,
    pub(in crate::desktop) hovered_theme: Option<usize>,
    pub(in crate::desktop) hovered_tab: Option<usize>,
    pub(in crate::desktop) prose: f32,
    pub(in crate::desktop) column: f32,
    pub(in crate::desktop) serif: bool,
    pub(in crate::desktop) follow_system: bool,
    pub(in crate::desktop) prefs: Preferences,
    pub(in crate::desktop) update: UpdateUiState,
    pub(in crate::desktop) settings_tab: usize,
    pub(in crate::desktop) settings_conflict_prompt: Option<SettingsConflictPrompt>,
    pub(in crate::desktop) wheel_zoom_accum: f32,
    #[cfg(target_os = "windows")]
    pub(in crate::desktop) win_folder_menu_enabled: bool,
    pub(in crate::desktop) settings_scroll: ScrollHandle,
    pub(in crate::desktop) update_changelog_scroll: ScrollHandle,
    pub(in crate::desktop) recording_shortcut: Option<&'static str>,
    pub(in crate::desktop) shortcut_conflict: Option<String>,
    pub(in crate::desktop) global_hotkey_error: Option<String>,
    pub(in crate::desktop) occupied_shortcuts: std::collections::HashSet<String>,
    pub(in crate::desktop) font_picker: Option<FontPickerTarget>,
    pub(in crate::desktop) font_picker_anchors: [std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>; 8],
    pub(in crate::desktop) font_picker_highlight: Option<usize>,
    pub(in crate::desktop) font_search: Entity<InputState>,
    pub(in crate::desktop) font_picker_scroll: ScrollHandle,
    pub(in crate::desktop) language_before_preview: Option<UiLanguage>,
    pub(in crate::desktop) sidebar: bool,
    pub(in crate::desktop) sidebar_width: f32,
    pub(in crate::desktop) sidebar_resizing: bool,
    pub(in crate::desktop) sidebar_resize_hover: bool,
    pub(in crate::desktop) sidebar_resize_anchor: Option<(f32, f32)>,
    pub(in crate::desktop) toc_width: f32,
    pub(in crate::desktop) toc_resizing: bool,
    pub(in crate::desktop) toc_resize_hover: bool,
    pub(in crate::desktop) toc_resize_anchor: Option<(f32, f32)>,
    pub(in crate::desktop) outline: bool,
    pub(in crate::desktop) toc_pinned: bool,
    pub(in crate::desktop) toc_hover: bool,
    pub(in crate::desktop) copied_badge: Option<(SharedString, std::time::Instant)>,
    pub(in crate::desktop) toc_narrow_open: bool,
    pub(in crate::desktop) toc_collapsed: std::collections::HashSet<usize>,
    pub(in crate::desktop) toc_scroll: ScrollHandle,
    pub(in crate::desktop) toc_scroll_anim: Option<crate::desktop::writer::ScrollAnim>,
    pub(in crate::desktop) show_toolbar: bool,
    pub(in crate::desktop) focus_mode: bool,
    pub(in crate::desktop) paragraph_focus: bool,
    pub(in crate::desktop) typewriter: bool,
    pub(in crate::desktop) typing_quiet: bool,
    pub(in crate::desktop) last_mouse: Option<Point<Pixels>>,
    pub(in crate::desktop) command_query: Entity<InputState>,
    pub(in crate::desktop) folder_search_query: Entity<InputState>,
    pub(in crate::desktop) folder_search_results: Vec<crate::search::FolderMatch>,
    pub(in crate::desktop) folder_search_loading: bool,
    folder_search_gen: u64,
    pub(in crate::desktop) new_file_name: Entity<InputState>,
    pub(in crate::desktop) panel: Option<Panel>,
    pub(in crate::desktop) presented_panel: Option<Panel>,
    pub(in crate::desktop) panel_anchor: Point<Pixels>,
    pub(in crate::desktop) panel_epoch: u64,
    pub(in crate::desktop) panel_highlight: Option<usize>,
    pub(in crate::desktop) command_scroll: ScrollHandle,
    pub(in crate::desktop) panel_focus: FocusHandle,
    pub(in crate::desktop) panel_focus_pending: bool,
    pub(in crate::desktop) root_focus: FocusHandle,
    pub(in crate::desktop) tab_scroll: ScrollHandle,
    pub(in crate::desktop) last_viewport_w: f32,
    pub(in crate::desktop) sidebar_scroll: ScrollHandle,
    pub(in crate::desktop) search: Entity<InputState>,
    pub(in crate::desktop) replace: Entity<InputState>,
    pub(in crate::desktop) entry_label: Entity<InputState>,
    pub(in crate::desktop) entry_value: Entity<InputState>,
    pub(in crate::desktop) entry_error: Option<String>,
    pub(in crate::desktop) entry_label_invalid: bool,
    pub(in crate::desktop) search_open: bool,
    pub(in crate::desktop) search_options: crate::search::Search,
    prose_search_scope: Option<std::ops::Range<usize>>,
    pub(in crate::desktop) search_error: Option<String>,
    pub(in crate::desktop) replace_open: bool,
    pub(in crate::desktop) matches: Vec<Range<usize>>,
    pub(in crate::desktop) match_index: usize,
    pub(in crate::desktop) folder: Option<PathBuf>,
    pub(in crate::desktop) files: Vec<FolderEntry>,
    pub(in crate::desktop) folder_filter: Entity<InputState>,
    pub(in crate::desktop) recent_filter: Entity<InputState>,
    pub(in crate::desktop) file_tree_focus: FocusHandle,
    pub(in crate::desktop) file_tree_cursor: Option<usize>,
    pub(in crate::desktop) collapsed: std::collections::HashSet<PathBuf>,
    pub(in crate::desktop) sec_open_collapsed: bool,
    pub(in crate::desktop) sec_folder_collapsed: bool,
    pub(in crate::desktop) sec_recent_collapsed: bool,
    pub(in crate::desktop) folder_generation: u64,
    pub(in crate::desktop) loading: bool,
    pub(in crate::desktop) ephemeral: bool,
    pub(in crate::desktop) notice: Option<String>,
    pub(in crate::desktop) secrets: Arc<dyn crate::secrets::SecretStore>,
    pub(in crate::desktop) image_cache: crate::media::RemoteImageCache,
    pub(in crate::desktop) media_uploading: bool,
    pub(in crate::desktop) s3_secret_loaded: bool,
    pub(in crate::desktop) s3_probe_busy: bool,
    pub(in crate::desktop) s3_probe_status: Option<(bool, String)>,
    pub(in crate::desktop) picgo_probe_busy: bool,
    pub(in crate::desktop) picgo_probe_status: Option<(bool, String)>,
    pub(in crate::desktop) media_custom_dir: Entity<InputState>,
    pub(in crate::desktop) s3_endpoint: Entity<InputState>,
    pub(in crate::desktop) picgo_server_url: Entity<InputState>,
    pub(in crate::desktop) s3_region: Entity<InputState>,
    pub(in crate::desktop) s3_bucket: Entity<InputState>,
    pub(in crate::desktop) s3_prefix: Entity<InputState>,
    pub(in crate::desktop) s3_public_domain: Entity<InputState>,
    pub(in crate::desktop) s3_access_key: Entity<InputState>,
    pub(in crate::desktop) s3_secret_key: Entity<InputState>,
    pub(in crate::desktop) ai_expanded_channel: Option<String>,
    pub(in crate::desktop) ai_key_generation: u64,
    pub(in crate::desktop) ai_channel_keys_saved: std::collections::HashMap<String, bool>,
    pub(in crate::desktop) ai_probe_busy: bool,
    pub(in crate::desktop) ai_probe_channel_id: Option<String>,
    pub(in crate::desktop) ai_probe_abort: Option<crate::ai::AbortHandle>,
    pub(in crate::desktop) ai_probe_status: Option<(String, bool, String)>,
    pub(in crate::desktop) ai_models_busy: bool,
    pub(in crate::desktop) ai_models_channel_id: Option<String>,
    pub(in crate::desktop) ai_models_generation: u64,
    pub(in crate::desktop) ai_fetched_by_channel: std::collections::HashMap<String, Vec<String>>,
    pub(in crate::desktop) ai_models_status: Option<(String, bool, String)>,
    pub(in crate::desktop) ai_channel_name: Entity<InputState>,
    pub(in crate::desktop) ai_base_url: Entity<InputState>,
    pub(in crate::desktop) ai_api_key: Entity<InputState>,
    pub(in crate::desktop) ai_model_picker_scroll: ScrollHandle,
    pub(in crate::desktop) ai_system_prompt: Entity<TextareaState>,
    pub(in crate::desktop) ai_drawer_open: bool,
    pub(in crate::desktop) ai_drawer_width: f32,
    pub(in crate::desktop) ai_drawer_resizing: bool,
    pub(in crate::desktop) ai_drawer_resize_hover: bool,
    pub(in crate::desktop) ai_drawer_resize_anchor: Option<(f32, f32)>,
    pub(in crate::desktop) ai_context_picker_open: bool,
    pub(in crate::desktop) ai_model_picker_open: bool,
    pub(in crate::desktop) ai_send_picker_open: bool,
    pub(in crate::desktop) ai_review_pane: Option<(u64, crate::ai::ProposalViewMode)>,
    pub(in crate::desktop) ai_last_active_tab:
        Option<(usize, String, crate::preferences::UiLanguage, bool)>,
    pub(in crate::desktop) lightbox_zoom: f32,
    pub(in crate::desktop) lightbox_pan: (f32, f32),
    pub(in crate::desktop) lightbox_drag: Option<(Point<Pixels>, (f32, f32))>,
    pub(in crate::desktop) graph_view: Option<Entity<crate::desktop::graph_view::GraphView>>,
    pub(in crate::desktop) graph_open: bool,
    pub(in crate::desktop) graph_expanded: bool,
    pub(in crate::desktop) graph_drawer_width: f32,
    pub(in crate::desktop) graph_drawer_resizing: bool,
    pub(in crate::desktop) graph_drawer_resize_hover: bool,
    pub(in crate::desktop) graph_drawer_resize_anchor: Option<(f32, f32)>,
    _graph_sub: Option<Subscription>,
    pub(in crate::desktop) ai_chat: crate::ai::ChatConversation,
    pub(in crate::desktop) ai_chat_input: Entity<TextareaState>,
    pub(in crate::desktop) ai_speech: Entity<gpui_kit::component::speech::SpeechState>,
    pub(in crate::desktop) ai_speech_base: String,
    pub(in crate::desktop) ai_chat_scroll: ScrollHandle,
    pub(in crate::desktop) ai_chat_busy: bool,
    pub(in crate::desktop) ai_chat_abort: Option<crate::ai::AbortHandle>,
    pub(in crate::desktop) ai_chat_active_turn: Option<u64>,
    pub(in crate::desktop) ai_chat_stream_gen: u64,
    pub(in crate::desktop) ai_history: crate::desktop::ai_history::AiHistoryState,
    _subscriptions: Vec<Subscription>,
    preferences_generation: u64,
    pub(in crate::desktop) preferences_writing: bool,
    window_bounds_save_seq: u64,
    window_bounds_dirty: bool,
    pub(in crate::desktop) window_handle: gpui::AnyWindowHandle,
    pub(in crate::desktop) journal: Option<Arc<std::sync::Mutex<crate::session::OrderedJournal>>>,
    pub(in crate::desktop) session_loading: bool,
    pub(in crate::desktop) restoring: bool,
    pub(in crate::desktop) session_writing: bool,
    pub(in crate::desktop) session_generation: u64,
    pub(in crate::desktop) session_saved: u64,
    pub(in crate::desktop) session_error: Option<String>,
    pub(in crate::desktop) session_first_change: Option<std::time::Instant>,
    pub(in crate::desktop) session_last_change: std::time::Instant,
    pub(in crate::desktop) recent: Vec<String>,
    pub(in crate::desktop) recent_folders: Vec<String>,
    /// Map from canonicalized `recent_path_key` to Unix epoch seconds when the document was last viewed.
    pub(in crate::desktop) recent_viewed_at: std::collections::BTreeMap<String, i64>,
    pub(in crate::desktop) last_window_title: String,
    pub(in crate::desktop) last_window_edited: Option<bool>,
    pub(in crate::desktop) last_document_path: Option<Option<PathBuf>>,
    pub(in crate::desktop) exit_after_checkpoint: bool,
    pub(in crate::desktop) save_and_exit: bool,
    pub(in crate::desktop) discard_on_exit: bool,
    pub(in crate::desktop) quit_after_close: bool,
    pub(in crate::desktop) pending_update_install: Option<(String, PathBuf)>,
    pub(in crate::desktop) pdf_export_config: crate::export::PdfExportConfig,
    pub(in crate::desktop) export_image_state: Option<ExportImageState>,
    pub(in crate::desktop) export_image_light_card: bool,
    pub(in crate::desktop) export_image_gen: u64,
    pub(in crate::desktop) export_image_title: String,
    pub(in crate::desktop) export_image_dir: Option<PathBuf>,
    pub(in crate::desktop) view_export_submenu: bool,
    pub(in crate::desktop) view_recent_submenu: bool,
    pub(in crate::desktop) pending_failed_image: Option<crate::media::ImagePayload>,
    _checkpoint: Task<()>,
}

impl Workbench {
    /// Synchronously load the tiny `appearance.conf` file during `Workbench::new`
    /// so Frame 1 immediately renders with the user's real theme, dark mode,
    /// language, and sidebar width (eliminating the cold-start light-to-dark flash).
    fn load_preferences(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(path) = preferences::path() else {
            return;
        };
        let previous = preferences::legacy_path()
            .filter(|p| p.is_file())
            .or_else(|| {
                path.parent()
                    .and_then(|p| p.parent())
                    .map(|p| p.join("appearance.json"))
            });
        match preferences::Store::load_with_fallback(path, previous) {
            Ok((store, prefs)) => {
                if let Ok(mut guard) = shared_preferences_store().lock() {
                    guard.0 = Some(store);
                }
                self.apply_loaded_preferences(prefs, w, c);
            }
            Err(error) => {
                self.notice =
                    Some(crate::i18n::t(self.prefs.language).prefs_load_error(&error.to_string()));
            }
        }
        self.load_ai_history_index(c);
    }
    pub(in crate::desktop) fn is_copied(&self, key: &str) -> bool {
        self.copied_badge.as_ref().is_some_and(|(k, at)| {
            k.as_ref() == key && at.elapsed() < std::time::Duration::from_millis(1600)
        })
    }

    pub(in crate::desktop) fn mark_copied(
        &mut self,
        key: impl Into<SharedString>,
        c: &mut Context<Self>,
    ) {
        let key: SharedString = key.into();
        let now = std::time::Instant::now();
        self.copied_badge = Some((key.clone(), now));
        c.notify();
        c.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1650))
                .await;
            let _ = this.update(cx, |s, c| {
                if s.copied_badge
                    .as_ref()
                    .is_some_and(|(k, at)| *k == key && *at == now)
                {
                    s.copied_badge = None;
                    c.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::desktop) fn toggle_ai_speech_enabled(&mut self, c: &mut Context<Self>) {
        self.prefs.ai.speech_enabled = !self.prefs.ai.speech_enabled;
        if !self.prefs.ai.speech_enabled {
            if self.ai_speech.read(c).status().is_active() {
                self.ai_speech_base.clear();
                self.ai_speech.update(c, |st, c| st.cancel(c));
            }
            for tab in &self.tabs {
                tab.writer.update(c, |wr, c| {
                    wr.ai_speech_enabled = false;
                    if let Some(sp) = &wr.inline_ai_speech
                        && sp.read(c).status().is_active()
                    {
                        wr.inline_ai_speech_base.clear();
                        sp.update(c, |st, c| st.cancel(c));
                    }
                    c.notify();
                });
            }
        } else {
            for tab in &self.tabs {
                tab.writer.update(c, |wr, c| {
                    wr.ai_speech_enabled = true;
                    c.notify();
                });
            }
        }
        c.notify();
        self.persist_preferences(c);
    }

    pub(in crate::desktop) fn handle_speech_error(
        &mut self,
        err: &gpui_kit::component::speech::SpeechError,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        use gpui_kit::component::speech::SpeechError;
        let is_zh = matches!(self.prefs.language, UiLanguage::ZhCn | UiLanguage::ZhTw);
        match err {
            SpeechError::PermissionDenied => {
                let settings_url = if cfg!(target_os = "windows") {
                    Some("ms-settings:privacy-microphone".to_owned())
                } else if cfg!(target_os = "macos") {
                    Some(
                        "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
                            .to_owned(),
                    )
                } else {
                    None
                };
                self.show_panel(
                    Panel::SpeechSetup {
                        title: if is_zh {
                            "需要麦克风与语音识别权限".into()
                        } else {
                            "Microphone & Speech Permission Required".into()
                        },
                        body: if is_zh {
                            "MarkVerse 未获得麦克风或系统语音识别授权，请在系统隐私设置中允许 MarkVerse 访问后重试。".into()
                        } else {
                            "MarkVerse does not have permission to access the microphone or system speech recognition. Enable access in System Settings and try again.".into()
                        },
                        settings_url,
                        action_label: if is_zh {
                            "前往系统设置".into()
                        } else {
                            "Open System Settings".into()
                        },
                    },
                    w,
                    c,
                );
            }
            SpeechError::NoInputDevice => {
                self.notice = Some(if is_zh {
                    "未检测到可用的麦克风输入设备".into()
                } else {
                    "No microphone input device detected".into()
                });
                c.notify();
            }
            SpeechError::Unsupported => {
                self.notice = Some(if is_zh {
                    "当前系统不支持原生语音识别".into()
                } else {
                    "Native speech recognition is not supported on this platform".into()
                });
                c.notify();
            }
            SpeechError::Input(e) | SpeechError::Recognizer(e) => {
                let raw = e.to_string();
                if raw.contains("Online speech recognition is turned off") {
                    self.show_panel(
                        Panel::SpeechSetup {
                            title: if is_zh {
                                "需要开启系统联机语音识别".into()
                            } else {
                                "Enable Online Speech Recognition".into()
                            },
                            body: if is_zh {
                                "Windows「联机语音识别」当前处于关闭状态。点击下方按钮跳转到「设置 → 隐私和安全性 → 语音」开启开关后，即可直接使用语音输入。".into()
                            } else {
                                "Windows Online Speech Recognition is currently turned off. Open Settings → Privacy & security → Speech and turn on Online speech recognition to use voice dictation.".into()
                            },
                            settings_url: Some("ms-settings:privacy-speech".to_owned()),
                            action_label: if is_zh {
                                "前往语音设置".into()
                            } else {
                                "Open Speech Settings".into()
                            },
                        },
                        w,
                        c,
                    );
                } else {
                    self.notice = Some(if is_zh {
                        format!("语音识别失败：{raw}")
                    } else {
                        format!("Speech recognition failed: {raw}")
                    });
                    c.notify();
                }
            }
        }
    }

    pub(in crate::desktop) fn persist_preferences(&mut self, c: &mut Context<Self>) {
        if self.ephemeral {
            return;
        }
        self.preferences_generation += 1;
        if self.preferences_writing {
            return;
        }
        let shared = Arc::clone(shared_preferences_store());
        let has_store = shared.lock().ok().is_some_and(|g| g.0.is_some());
        if !has_store {
            return;
        }
        self.preferences_writing = true;
        let generation = self.preferences_generation;
        let write_seq = next_preferences_write_seq();
        let mut prefs = self.prefs.clone();
        let families = all_theme_families();
        let known_theme =
            !prefs.theme.trim().is_empty() && families.iter().any(|f| f.id == prefs.theme);
        if prefs.theme.trim().is_empty() || known_theme {
            prefs.theme = families.get(self.palette).unwrap_or(&families[0]).id.into();
        }
        prefs.prose = self.prose as u8;
        prefs.column = self.column as u16;
        prefs.sidebar_width = self.sidebar_width.round().clamp(
            f32::from(preferences::SIDEBAR_WIDTH_MIN),
            f32::from(preferences::SIDEBAR_WIDTH_MAX),
        ) as u16;
        prefs.toc_width = self.toc_width.round().clamp(
            f32::from(preferences::TOC_WIDTH_MIN),
            f32::from(preferences::TOC_WIDTH_MAX),
        ) as u16;
        prefs.serif = self.serif;
        prefs.system = prefs.appearance == AppearanceMode::System;
        prefs.paragraph_focus = self.paragraph_focus;
        prefs.focus_mode = self.focus_mode;
        prefs.typewriter = self.typewriter;
        self.prefs = prefs.clone();
        let err_lock = crate::i18n::t(self.prefs.language).err_prefs_lock;
        let err_not_loaded = crate::i18n::t(self.prefs.language).err_prefs_not_loaded;
        let job = c.background_executor().spawn(async move {
            let mut guard = shared.lock().map_err(|_| std::io::Error::other(err_lock))?;
            if write_seq < guard.1 {
                return Ok(());
            }
            let Some(store) = guard.0.as_mut() else {
                return Err(std::io::Error::other(err_not_loaded));
            };
            store.write_in_place(prefs)?;
            guard.1 = write_seq;
            Ok(())
        });
        c.spawn(async move |this, c| {
            let result = job.await;
            let _ = this.update(c, |s, c| {
                s.preferences_writing = false;
                match result {
                    Ok(()) => {
                        if s.preferences_generation == generation {
                            s.window_bounds_dirty = false;
                        }
                        if s.preferences_generation != generation {
                            s.persist_preferences(c);
                        }
                    }
                    Err(error) => {
                        s.notice = Some(
                            crate::i18n::t(s.prefs.language).prefs_save_error(&error.to_string()),
                        )
                    }
                }
                c.notify();
            });
        })
        .detach();
    }
    fn on_window_bounds_changed(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.ephemeral || self.restoring {
            return;
        }
        let has_store = shared_preferences_store()
            .lock()
            .ok()
            .is_some_and(|g| g.0.is_some());
        if !has_store {
            return;
        }
        let Some(wb) = super::capture_window_bounds(w) else {
            return;
        };
        if self.prefs.window_bounds == Some(wb) {
            return;
        }
        self.prefs.window_bounds = Some(wb);
        self.window_bounds_dirty = true;
        self.window_bounds_save_seq = self.window_bounds_save_seq.wrapping_add(1);
        let seq = self.window_bounds_save_seq;
        c.spawn(async move |this, c| {
            c.background_executor()
                .timer(std::time::Duration::from_millis(500))
                .await;
            let _ = this.update(c, |s, c| {
                if s.window_bounds_save_seq == seq && s.window_bounds_dirty {
                    s.persist_preferences(c);
                }
            });
        })
        .detach();
    }
    pub(in crate::desktop) fn toggle_graph_view(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if !self.prefs.experimental_graph_view {
            self.close_graph_view(c);
            return;
        }
        if self.graph_open {
            self.close_graph_view(c);
            return;
        }
        // Right-side drawers are mutually exclusive so the writing canvas never gets crushed.
        self.ai_drawer_open = false;
        let vw = f32::from(w.viewport_size().width);
        if self.sidebar && vw - self.sidebar_width - self.graph_drawer_width < 600.0 {
            self.sidebar = false;
        }
        let folder_root = self.folder.clone();
        let active_path = self.active_tab().and_then(|t| t.path.clone());
        if let Some(gv) = &self.graph_view {
            let p = self.p();
            gv.update(c, |g, c| {
                g.set_palette(p, c);
                g.set_expanded(false, c);
                g.sync_folder(folder_root, c);
                g.sync_active_document(active_path, c);
            });
        } else {
            let p = self.p();
            let entity = c.new(|cx| {
                crate::desktop::graph_view::GraphView::new(folder_root, active_path, p, w, cx)
            });
            let sub = c.subscribe_in(&entity, w, |this, _, ev, w, c| match ev {
                crate::desktop::graph_view::GraphEvent::OpenFile(path) => {
                    let path = path.clone();
                    if this.graph_expanded {
                        this.graph_expanded = false;
                        if let Some(gv) = &this.graph_view {
                            gv.update(c, |g, c| g.set_expanded(false, c));
                        }
                    }
                    this.open_path_from_sidebar(path, w, c);
                }
                crate::desktop::graph_view::GraphEvent::OpenFolder => {
                    this.prompt_open(true, w, c);
                }
                crate::desktop::graph_view::GraphEvent::ToggleExpand => {
                    this.graph_expanded = !this.graph_expanded;
                    let expanded = this.graph_expanded;
                    if let Some(gv) = &this.graph_view {
                        gv.update(c, |g, c| g.set_expanded(expanded, c));
                    }
                    c.notify();
                }
                crate::desktop::graph_view::GraphEvent::Close => {
                    this.close_graph_view(c);
                }
            });
            self.graph_view = Some(entity);
            self._graph_sub = Some(sub);
        }
        self.panel = None;
        self.graph_open = true;
        self.graph_expanded = false;
        c.notify();
    }

    pub(in crate::desktop) fn sync_graph_active_doc(&mut self, c: &mut Context<Self>) {
        if !self.graph_open && self.graph_view.is_none() {
            return;
        }
        if self.graph_expanded {
            self.graph_expanded = false;
        }
        let path = self.active_tab().and_then(|t| t.path.clone());
        if let Some(gv) = &self.graph_view {
            gv.update(c, |g, c| {
                g.set_expanded(false, c);
                g.sync_active_document(path, c);
            });
        }
    }

    pub(in crate::desktop) fn sync_graph_folder(&mut self, c: &mut Context<Self>) {
        let folder = self.folder.clone();
        if let Some(gv) = &self.graph_view {
            gv.update(c, |g, c| g.sync_folder(folder, c));
        }
    }

    pub(in crate::desktop) fn close_graph_view(&mut self, c: &mut Context<Self>) {
        if self.graph_open || self.graph_expanded {
            self.graph_open = false;
            self.graph_expanded = false;
            if let Some(gv) = &self.graph_view {
                gv.update(c, |g, c| g.set_expanded(false, c));
            }
            c.notify();
        }
    }

    pub(super) fn flush_window_bounds_before_close(&mut self, w: &Window) {
        if self.ephemeral {
            return;
        }
        if let Some(wb) = super::capture_window_bounds(w)
            && self.prefs.window_bounds != Some(wb)
        {
            self.prefs.window_bounds = Some(wb);
            self.window_bounds_dirty = true;
        }
        if !self.window_bounds_dirty {
            return;
        }
        let mut prefs = self.prefs.clone();
        let families = all_theme_families();
        let known_theme =
            !prefs.theme.trim().is_empty() && families.iter().any(|f| f.id == prefs.theme);
        if prefs.theme.trim().is_empty() || known_theme {
            prefs.theme = families.get(self.palette).unwrap_or(&families[0]).id.into();
        }
        prefs.prose = self.prose as u8;
        prefs.column = self.column as u16;
        prefs.sidebar_width = self.sidebar_width.round().clamp(
            f32::from(preferences::SIDEBAR_WIDTH_MIN),
            f32::from(preferences::SIDEBAR_WIDTH_MAX),
        ) as u16;
        prefs.toc_width = self.toc_width.round().clamp(
            f32::from(preferences::TOC_WIDTH_MIN),
            f32::from(preferences::TOC_WIDTH_MAX),
        ) as u16;
        prefs.serif = self.serif;
        prefs.system = prefs.appearance == AppearanceMode::System;
        prefs.paragraph_focus = self.paragraph_focus;
        prefs.focus_mode = self.focus_mode;
        prefs.typewriter = self.typewriter;
        self.prefs = prefs.clone();
        let write_seq = next_preferences_write_seq();
        let shared = Arc::clone(shared_preferences_store());
        // Run the final close write on a short-lived worker thread (never directly
        // on the UI thread) while advancing `write_seq` so no older worker can clobber it.
        let handle = std::thread::spawn(move || {
            if let Ok(mut guard) = shared.lock()
                && write_seq >= guard.1
                && let Some(store) = guard.0.as_mut()
                && store.write_in_place(prefs).is_ok()
            {
                guard.1 = write_seq;
                return true;
            }
            false
        });
        if handle.join().unwrap_or(false) {
            self.window_bounds_dirty = false;
        }
    }
    pub fn new(preview: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_window(preview, true, window, cx)
    }
    pub fn new_window(
        preview: bool,
        restore_session: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let t = crate::i18n::t(UiLanguage::ZhCn);
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t.ph_search));
        let replace = cx.new(|cx| InputState::new(window, cx).placeholder(t.ph_replace));
        let entry_label = cx.new(|cx| InputState::new(window, cx).placeholder(t.ph_entry_label));
        let entry_value = cx.new(|cx| InputState::new(window, cx).placeholder(t.ph_entry_value));
        let folder_filter =
            cx.new(|cx| InputState::new(window, cx).placeholder(t.ph_folder_filter));
        let recent_filter = cx.new(|c| InputState::new(window, c).placeholder(t.ph_recent_filter));
        let command_query = cx.new(|c| InputState::new(window, c).placeholder(t.ph_command_query));
        let folder_search_query =
            cx.new(|c| InputState::new(window, c).placeholder(t.ph_folder_search));
        let new_file_name = cx.new(|c| InputState::new(window, c).placeholder(t.ph_new_file_name));
        let font_search = cx.new(|c| InputState::new(window, c).placeholder(t.ph_font_search));
        let media_custom_dir =
            cx.new(|c| InputState::new(window, c).placeholder(t.ph_media_custom_dir));
        let s3_endpoint = cx.new(|c| {
            InputState::new(window, c).placeholder("https://<account>.r2.cloudflarestorage.com")
        });
        let picgo_server_url = cx.new(|c| {
            InputState::new(window, c).placeholder(crate::preferences::DEFAULT_PICGO_SERVER_URL)
        });
        let s3_region = cx.new(|c| InputState::new(window, c).placeholder("auto"));
        let s3_bucket = cx.new(|c| InputState::new(window, c).placeholder(t.ph_s3_bucket));
        let s3_prefix =
            cx.new(|c| InputState::new(window, c).placeholder("markverse/{YYYY}/{MM}/"));
        let s3_public_domain =
            cx.new(|c| InputState::new(window, c).placeholder(t.ph_s3_public_domain));
        let s3_access_key = cx.new(|c| InputState::new(window, c).placeholder("Access Key ID"));
        let s3_secret_key = cx.new(|c| {
            InputState::new(window, c)
                .masked(true)
                .placeholder(t.ph_secret_keychain)
        });
        let ai_channel_name =
            cx.new(|c| InputState::new(window, c).placeholder(t.set_ai_channel_name_ph));
        let ai_base_url =
            cx.new(|c| InputState::new(window, c).placeholder("https://api.deepseek.com/v1"));
        let ai_api_key = cx.new(|c| {
            InputState::new(window, c)
                .masked(true)
                .placeholder(t.ph_secret_keychain)
        });
        let ai_system_prompt =
            cx.new(|c| TextareaState::new(window, c).placeholder(t.ph_ai_system_prompt));
        let ai_chat_input = cx.new(|c| {
            TextareaState::new(window, c)
                .placeholder(t.ph_ai_chat_input)
                .submit_on_enter(Preferences::default().ai.enter_to_send)
        });
        let ai_speech = cx.new(gpui_kit::component::speech::SpeechState::new);
        let ai_history_search =
            cx.new(|c| InputState::new(window, c).placeholder(t.ai_history_search_ph));
        let secrets = crate::secrets::default_store(preview);
        let image_cache = crate::media::RemoteImageCache::new(preview);
        let subscriptions = vec![
            cx.on_app_quit(|s, c| s.shutdown_checkpoint(c)),
            cx.observe_window_appearance(window, |s, w, c| {
                if s.prefs.appearance == AppearanceMode::System {
                    s.dark = matches!(
                        w.appearance(),
                        WindowAppearance::Dark | WindowAppearance::VibrantDark
                    );
                    s.apply_active_palette(w, c);
                }
            }),
            cx.subscribe(&folder_filter, |_, _, _: &InputEvent, c| c.notify()),
            cx.subscribe(&ai_history_search, |s, _, _: &InputEvent, c| {
                s.ai_history.scroll.set_offset(point(px(0.), px(0.)));
                c.notify();
            }),
            cx.subscribe_in(&recent_filter, window, |s, _, event, w, c| match event {
                InputEvent::Change => {
                    s.panel_highlight = None;
                    c.notify();
                }
                InputEvent::PressEnter { .. } => {
                    s.activate_panel_menu(w, c);
                }
                _ => {}
            }),
            cx.subscribe_in(&font_search, window, |s, state, event, w, c| match event {
                InputEvent::Change => {
                    let has_query = !state.read(c).value().trim().is_empty();
                    s.font_picker_highlight = has_query.then_some(0);
                    s.font_picker_scroll.set_offset(point(px(0.), px(0.)));
                    c.notify();
                }
                InputEvent::PressEnter { .. } => {
                    s.confirm_highlighted_font(w, c);
                }
                _ => {}
            }),
            cx.subscribe_in(&command_query, window, |s, _, event, w, c| match event {
                InputEvent::Change => {
                    s.panel_highlight = Some(0);
                    s.command_scroll.set_offset(point(px(0.), px(0.)));
                    c.notify();
                }
                InputEvent::PressEnter { .. } => s.run_highlighted_command(w, c),
                _ => {}
            }),
            cx.subscribe_in(
                &folder_search_query,
                window,
                |s, _, event, w, c| match event {
                    InputEvent::Change => {
                        s.run_folder_search(w, c);
                    }
                    InputEvent::PressEnter { .. } => s.open_highlighted_folder_match(w, c),
                    _ => {}
                },
            ),
            cx.subscribe_in(&new_file_name, window, |s, _, event, w, c| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    match s.panel.clone() {
                        Some(Panel::RenameFile(old)) => s.confirm_rename_file(old, w, c),
                        Some(Panel::NewFolder(parent)) => s.confirm_new_folder(parent, w, c),
                        Some(Panel::NewFile(parent)) => s.create_folder_file(parent, w, c),
                        Some(Panel::RenameAiSession(id)) => s.confirm_rename_ai_session(id, w, c),
                        _ => {}
                    }
                }
            }),
            cx.subscribe_in(&entry_value, window, |s, _, event, w, c| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    s.apply_entry(false, w, c);
                }
            }),
            cx.subscribe_in(&search, window, |s, _, event, w, c| match event {
                InputEvent::Change => {
                    s.find_matches(c);
                    s.reveal_match(w, c);
                }
                InputEvent::PressEnter { shift, .. } => s.next_match(!shift, w, c),
                _ => {}
            }),
            cx.subscribe(&media_custom_dir, |s, state, event: &InputEvent, c| {
                if matches!(event, InputEvent::Change | InputEvent::Blur) {
                    let val = state.read(c).value().trim().to_owned();
                    let default_display = if s.ephemeral {
                        "MarkVerse/images".to_owned()
                    } else {
                        crate::storage::display_path(&crate::media::default_local_media_dir())
                    };
                    let normalized = if val == default_display {
                        String::new()
                    } else {
                        val
                    };
                    if s.prefs.media.local_custom_dir != normalized {
                        s.prefs.media.local_custom_dir = normalized;
                        s.persist_preferences(c);
                    }
                }
            }),
            cx.subscribe(&s3_endpoint, |s, state, event: &InputEvent, c| {
                if matches!(event, InputEvent::Change | InputEvent::Blur) {
                    let val = state.read(c).value().trim().to_owned();
                    if s.prefs.media.s3.endpoint != val {
                        s.prefs.media.s3.endpoint = val;
                        s.s3_probe_status = None;
                        s.persist_preferences(c);
                    }
                }
            }),
            cx.subscribe(&picgo_server_url, |s, state, event: &InputEvent, c| {
                if matches!(event, InputEvent::Change | InputEvent::Blur) {
                    let val = state.read(c).value().trim().to_owned();
                    if s.prefs.media.picgo_server_url != val {
                        s.prefs.media.picgo_server_url = val;
                        s.picgo_probe_status = None;
                        s.persist_preferences(c);
                    }
                }
            }),
            cx.subscribe(&s3_region, |s, state, event: &InputEvent, c| {
                if matches!(event, InputEvent::Change | InputEvent::Blur) {
                    let val = state.read(c).value().trim().to_owned();
                    if s.prefs.media.s3.region != val {
                        s.prefs.media.s3.region = val;
                        s.s3_probe_status = None;
                        s.persist_preferences(c);
                    }
                }
            }),
            cx.subscribe(&s3_bucket, |s, state, event: &InputEvent, c| {
                if matches!(event, InputEvent::Change | InputEvent::Blur) {
                    let val = state.read(c).value().trim().to_owned();
                    if s.prefs.media.s3.bucket != val {
                        s.prefs.media.s3.bucket = val;
                        s.s3_probe_status = None;
                        s.persist_preferences(c);
                    }
                }
            }),
            cx.subscribe(&s3_prefix, |s, state, event: &InputEvent, c| {
                if matches!(event, InputEvent::Change | InputEvent::Blur) {
                    let val = state.read(c).value().trim().to_owned();
                    if s.prefs.media.s3.path_prefix != val {
                        s.prefs.media.s3.path_prefix = val;
                        s.persist_preferences(c);
                    }
                }
            }),
            cx.subscribe(&s3_public_domain, |s, state, event: &InputEvent, c| {
                if matches!(event, InputEvent::Change | InputEvent::Blur) {
                    let val = state.read(c).value().trim().to_owned();
                    if s.prefs.media.s3.public_domain != val {
                        s.prefs.media.s3.public_domain = val;
                        s.persist_preferences(c);
                    }
                }
            }),
            cx.subscribe(&s3_access_key, |s, state, event: &InputEvent, c| {
                if matches!(event, InputEvent::Change | InputEvent::Blur) {
                    let val = state.read(c).value().trim().to_owned();
                    if s.prefs.media.s3.access_key_id != val {
                        s.prefs.media.s3.access_key_id = val;
                        s.s3_probe_status = None;
                        s.persist_preferences(c);
                    }
                }
            }),
            cx.subscribe(&s3_secret_key, |s, _, event: &InputEvent, c| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    s.s3_probe_status = None;
                    s.persist_s3_secret(c);
                }
            }),
            cx.subscribe(&ai_channel_name, |s, state, event: &InputEvent, c| {
                if matches!(event, InputEvent::Change | InputEvent::Blur)
                    && let Some(ch_id) = s.ai_expanded_channel.clone()
                {
                    let val = state.read(c).value().trim().to_owned();
                    if let Some(ch) = s.prefs.ai.channel_mut(&ch_id)
                        && ch.name != val
                    {
                        ch.name = val;
                        c.notify();
                        s.persist_preferences(c);
                    }
                }
            }),
            cx.subscribe(&ai_base_url, |s, state, event: &InputEvent, c| {
                if matches!(event, InputEvent::Change | InputEvent::Blur)
                    && let Some(ch_id) = s.ai_expanded_channel.clone()
                {
                    let val = state.read(c).value().trim().to_owned();
                    let changed = if let Some(ch) = s.prefs.ai.channel_mut(&ch_id) {
                        let def = ch.preset.default_base_url();
                        let normalized = if val == def { String::new() } else { val };
                        if ch.base_url != normalized {
                            ch.base_url = normalized;
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    if changed {
                        if s.ai_probe_status
                            .as_ref()
                            .is_some_and(|(id, _, _)| id == &ch_id)
                        {
                            s.ai_probe_status = None;
                        }
                        s.persist_preferences(c);
                    }
                }
            }),
            cx.subscribe(&ai_api_key, |s, _, event: &InputEvent, c| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    if let Some(ch_id) = s.ai_expanded_channel.as_deref()
                        && s.ai_probe_status
                            .as_ref()
                            .is_some_and(|(id, _, _)| id == ch_id)
                    {
                        s.ai_probe_status = None;
                    }
                    s.persist_ai_api_key(c);
                }
            }),
            cx.subscribe(&ai_system_prompt, |s, state, event: &InputEvent, c| {
                if matches!(event, InputEvent::Change | InputEvent::Blur) {
                    let val = state.read(c).value().trim().to_owned();
                    if s.prefs.ai.system_prompt != val {
                        s.prefs.ai.system_prompt = val;
                        s.persist_preferences(c);
                    }
                }
            }),
            cx.subscribe_in(
                &ai_speech,
                window,
                |s, _, event: &gpui_kit::component::speech::SpeechEvent, w, c| {
                    use gpui_kit::component::speech::SpeechEvent;
                    let merge = |base: &str, spoken: &str| -> String {
                        let spoken = spoken.trim();
                        if base.is_empty() {
                            return spoken.to_owned();
                        }
                        if spoken.is_empty() {
                            return base.to_owned();
                        }
                        let needs_space = base
                            .chars()
                            .last()
                            .is_some_and(|ch| ch.is_ascii_alphanumeric())
                            && spoken
                                .chars()
                                .next()
                                .is_some_and(|ch| ch.is_ascii_alphanumeric());
                        if needs_space {
                            format!("{base} {spoken}")
                        } else {
                            format!("{base}{spoken}")
                        }
                    };
                    let end_pos = |text: &str| {
                        let mut line = 0u32;
                        let mut tail = text;
                        for (i, ch) in text.char_indices() {
                            if ch == '\n' {
                                line += 1;
                                tail = &text[i + 1..];
                            }
                        }
                        gpui_kit::component::input::Position::new(line, tail.chars().count() as u32)
                    };
                    match event {
                        SpeechEvent::Started => {
                            s.ai_speech_base = s.ai_chat_input.read(c).value().to_string();
                            c.notify();
                        }
                        SpeechEvent::Partial(text) => {
                            let merged = merge(&s.ai_speech_base, text.as_ref());
                            let pos = end_pos(&merged);
                            s.ai_chat_input.update(c, |st, c| {
                                st.set_value(&merged, w, c);
                                st.set_cursor_position(pos, w, c);
                            });
                            c.notify();
                        }
                        SpeechEvent::Final(text) => {
                            let base = std::mem::take(&mut s.ai_speech_base);
                            let merged = merge(&base, text.as_ref());
                            let pos = end_pos(&merged);
                            s.ai_chat_input.update(c, |st, c| {
                                st.set_value(&merged, w, c);
                                st.set_cursor_position(pos, w, c);
                            });
                            c.notify();
                        }
                        SpeechEvent::Cancelled => {
                            let base = std::mem::take(&mut s.ai_speech_base);
                            let pos = end_pos(&base);
                            s.ai_chat_input.update(c, |st, c| {
                                st.set_value(&base, w, c);
                                st.set_cursor_position(pos, w, c);
                            });
                            c.notify();
                        }
                        SpeechEvent::Error(err) => {
                            s.ai_speech_base.clear();
                            s.handle_speech_error(err, w, c);
                        }
                    }
                },
            ),
            cx.subscribe_in(
                &ai_chat_input,
                window,
                |s, state, event: &InputEvent, w, c| match event {
                    InputEvent::Change => {
                        let val = state.read(c).value();
                        if val.ends_with('@') && !s.ai_context_picker_open {
                            s.ai_context_picker_open = true;
                            s.ai_model_picker_open = false;
                        }
                        c.notify();
                    }
                    InputEvent::PressEnter { secondary, shift }
                        if *secondary || (s.prefs.ai.enter_to_send && !*shift) =>
                    {
                        s.send_ai_chat_message(None, w, c);
                    }
                    _ => {}
                },
            ),
        ];
        let mut s = Self {
            tabs: vec![],
            active: 0,
            next_id: 1,
            palette: 0,
            dark: false,
            hovered_theme: None,
            prose: 16.,
            column: 720.,
            serif: false,
            follow_system: false,
            prefs: Preferences::default(),
            update: UpdateUiState::default(),
            settings_tab: 0,
            settings_conflict_prompt: None,
            wheel_zoom_accum: 0.0,
            #[cfg(target_os = "windows")]
            win_folder_menu_enabled: false,
            settings_scroll: ScrollHandle::new(),
            update_changelog_scroll: ScrollHandle::new(),
            recording_shortcut: None,
            shortcut_conflict: None,
            global_hotkey_error: None,
            occupied_shortcuts: std::collections::HashSet::new(),
            font_picker: None,
            font_picker_anchors: [
                std::rc::Rc::new(std::cell::Cell::new(Bounds::default())),
                std::rc::Rc::new(std::cell::Cell::new(Bounds::default())),
                std::rc::Rc::new(std::cell::Cell::new(Bounds::default())),
                std::rc::Rc::new(std::cell::Cell::new(Bounds::default())),
                std::rc::Rc::new(std::cell::Cell::new(Bounds::default())),
                std::rc::Rc::new(std::cell::Cell::new(Bounds::default())),
                std::rc::Rc::new(std::cell::Cell::new(Bounds::default())),
                std::rc::Rc::new(std::cell::Cell::new(Bounds::default())),
            ],
            font_picker_highlight: None,
            font_search,
            font_picker_scroll: ScrollHandle::new(),
            language_before_preview: None,
            sidebar: false,
            sidebar_width: f32::from(preferences::SIDEBAR_WIDTH_DEFAULT),
            sidebar_resizing: false,
            sidebar_resize_hover: false,
            sidebar_resize_anchor: None,
            toc_width: f32::from(preferences::TOC_WIDTH_DEFAULT),
            toc_resizing: false,
            toc_resize_hover: false,
            toc_resize_anchor: None,
            outline: false,
            toc_pinned: true,
            toc_hover: false,
            copied_badge: None,
            toc_narrow_open: false,
            toc_collapsed: Default::default(),
            toc_scroll: ScrollHandle::new(),
            toc_scroll_anim: None,
            show_toolbar: false,
            focus_mode: false,
            paragraph_focus: false,
            typewriter: false,
            typing_quiet: false,
            last_mouse: None,
            command_query,
            folder_search_query,
            folder_search_results: Vec::new(),
            folder_search_loading: false,
            folder_search_gen: 0,
            new_file_name,
            panel: None,
            presented_panel: None,
            panel_anchor: point(px(0.), px(56.)),
            panel_epoch: 0,
            panel_highlight: None,
            command_scroll: ScrollHandle::new(),
            hovered_tab: None,
            panel_focus: cx.focus_handle(),
            panel_focus_pending: false,
            root_focus: cx.focus_handle(),
            tab_scroll: ScrollHandle::new(),
            last_viewport_w: 0.0,
            sidebar_scroll: ScrollHandle::new(),
            search,
            replace,
            entry_label,
            entry_value,
            entry_error: None,
            entry_label_invalid: false,
            search_open: false,
            search_options: crate::search::Search::default(),
            prose_search_scope: None,
            search_error: None,
            replace_open: false,
            matches: vec![],
            match_index: 0,
            folder: None,
            files: vec![],
            folder_filter,
            recent_filter,
            file_tree_focus: cx.focus_handle(),
            file_tree_cursor: None,
            collapsed: Default::default(),
            sec_open_collapsed: false,
            sec_folder_collapsed: false,
            sec_recent_collapsed: true,
            folder_generation: 0,
            loading: false,
            ephemeral: preview,
            notice: None,
            secrets,
            image_cache,
            media_uploading: false,
            s3_secret_loaded: preview,
            s3_probe_busy: false,
            s3_probe_status: None,
            picgo_probe_busy: false,
            picgo_probe_status: None,
            media_custom_dir,
            s3_endpoint,
            picgo_server_url,
            s3_region,
            s3_bucket,
            s3_prefix,
            s3_public_domain,
            s3_access_key,
            s3_secret_key,
            ai_expanded_channel: Some(Preferences::default().ai.primary_channel_id),
            ai_key_generation: 0,
            ai_channel_keys_saved: std::collections::HashMap::new(),
            ai_probe_busy: false,
            ai_probe_channel_id: None,
            ai_probe_abort: None,
            ai_probe_status: None,
            ai_models_busy: false,
            ai_models_channel_id: None,
            ai_models_generation: 0,
            ai_fetched_by_channel: std::collections::HashMap::new(),
            ai_models_status: None,
            ai_channel_name,
            ai_base_url,
            ai_api_key,
            ai_model_picker_scroll: ScrollHandle::new(),
            ai_system_prompt,
            ai_drawer_open: false,
            ai_drawer_width: super::ai_drawer::AI_DRAWER_WIDTH_DEFAULT,
            ai_drawer_resizing: false,
            ai_drawer_resize_hover: false,
            ai_drawer_resize_anchor: None,
            ai_context_picker_open: false,
            ai_model_picker_open: false,
            ai_send_picker_open: false,
            ai_review_pane: None,
            ai_last_active_tab: None,
            lightbox_zoom: 1.0,
            lightbox_pan: (0.0, 0.0),
            lightbox_drag: None,
            graph_view: None,
            graph_open: false,
            graph_expanded: false,
            graph_drawer_width: 520.0,
            graph_drawer_resizing: false,
            graph_drawer_resize_hover: false,
            graph_drawer_resize_anchor: None,
            _graph_sub: None,
            ai_chat: crate::ai::ChatConversation::new(),
            ai_chat_input,
            ai_speech,
            ai_speech_base: String::new(),
            ai_chat_scroll: ScrollHandle::new(),
            ai_chat_busy: false,
            ai_chat_abort: None,
            ai_chat_active_turn: None,
            ai_chat_stream_gen: 0,
            ai_history: crate::desktop::ai_history::AiHistoryState::new(ai_history_search),
            _subscriptions: subscriptions,
            preferences_generation: 0,
            preferences_writing: false,
            window_bounds_save_seq: 0,
            window_bounds_dirty: false,
            window_handle: window.window_handle(),
            journal: None,
            session_loading: !preview,
            restoring: true,
            session_writing: false,
            session_generation: 0,
            session_saved: 0,
            session_error: None,
            session_first_change: None,
            session_last_change: std::time::Instant::now(),
            recent: vec![],
            recent_folders: vec![],
            recent_viewed_at: std::collections::BTreeMap::new(),
            last_window_title: String::new(),
            last_window_edited: None,
            last_document_path: None,
            exit_after_checkpoint: false,
            save_and_exit: false,
            discard_on_exit: false,
            quit_after_close: false,
            pending_update_install: None,
            pdf_export_config: crate::export::PdfExportConfig::default(),
            export_image_state: None,
            export_image_light_card: false,
            export_image_gen: 0,
            export_image_title: String::new(),
            export_image_dir: None,
            view_export_submenu: false,
            view_recent_submenu: false,
            pending_failed_image: None,
            _checkpoint: cx.spawn_in(window, async move |this, c| {
                loop {
                    c.background_executor()
                        .timer(std::time::Duration::from_millis(250))
                        .await;
                    if this
                        .update_in(c, |s, w, c| {
                            s.checkpoint_due(c);
                            if s.prefs.autosave
                                && !s.ephemeral
                                && s.session_last_change.elapsed()
                                    >= std::time::Duration::from_millis(1200)
                            {
                                s.autosave_dirty_tabs(w, c);
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            }),
        };
        if preview {
            s.add_tab(
                "写作，从这里开始.md".into(),
                sample_document(),
                None,
                window,
                cx,
            );
            s.active = 0;
        }
        let weak = cx.weak_entity();
        super::register_workbench_window(window.window_handle(), weak.clone());
        window.on_window_should_close(cx, move |w, c| {
            weak.update(c, |s, c| s.request_window_close(w, c))
                .unwrap_or(true)
        });
        let blur_sub = cx.observe_window_activation(window, |s, w, c| {
            if w.is_window_active() {
                super::register_workbench_window(w.window_handle(), c.weak_entity());
                s.prune_missing_recent(c);
                s.prune_missing_recent_folders(c);
            } else if s.prefs.autosave_on_blur && !s.ephemeral {
                s.autosave_dirty_tabs(w, c);
            }
        });
        s._subscriptions.push(blur_sub);
        let bounds_sub = cx.observe_window_bounds(window, |s, w, c| {
            s.on_window_bounds_changed(w, c);
        });
        s._subscriptions.push(bounds_sub);
        s.focus_writer(window, cx);
        s.restoring = false;
        s.sync_media_inputs_from_prefs(window, cx);
        s.sync_ai_inputs_from_prefs(window, cx);
        if !preview {
            s.load_preferences(window, cx);
            if restore_session {
                s.load_session(window, cx);
            } else {
                s.session_loading = false;
            }
            s.start_external_file_watcher(window, cx);
            // Silent background update check 3 seconds after startup, then every 4 hours
            // while the app stays open (exits cleanly once the window drops).
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(3))
                    .await;
                loop {
                    if this
                        .update(cx, |s, cx| s.check_for_updates_silent(cx))
                        .is_err()
                    {
                        break;
                    }
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(4 * 3600))
                        .await;
                }
            })
            .detach();
        }
        s
    }
    pub(in crate::desktop) fn p(&self) -> Palette {
        resolve_palette(self.palette, self.dark)
    }
    pub(in crate::desktop) fn active_tab(&self) -> Option<&TabState> {
        self.tabs.get(self.active)
    }
    pub(in crate::desktop) fn active_writer(&self) -> Option<Entity<Writer>> {
        self.tabs.get(self.active).map(|t| t.writer.clone())
    }
    pub(in crate::desktop) fn flush_active_prose(&self, c: &mut Context<Self>) {
        if let Some(writer) = self.active_writer() {
            writer.update(c, |w, _| w.flush_prose_to_editor());
        }
    }
    pub(in crate::desktop) fn flush_all_prose(&self, c: &mut Context<Self>) {
        for tab in &self.tabs {
            tab.writer.update(c, |w, _| w.flush_prose_to_editor());
        }
    }
    #[cfg(feature = "render-check")]
    pub fn inspection(&self, cx: &App) -> (usize, usize, String, crate::document::Selection, bool) {
        let Some(tab) = self.active_tab() else {
            return (
                0,
                0,
                String::new(),
                crate::document::Selection::caret(0),
                false,
            );
        };
        let writer = tab.writer.read(cx);
        (
            self.tabs.len(),
            tab.id,
            writer.editor.document.source().to_owned(),
            writer.editor.document.selection(),
            tab.dirty(cx),
        )
    }
    #[cfg(feature = "render-check")]
    pub fn input_entity(&self) -> Entity<Writer> {
        self.active_writer()
            .expect("render-check fixture has an active document")
    }
    #[cfg(feature = "render-check")]
    pub fn empty_preview(w: &mut Window, c: &mut Context<Self>) -> Self {
        let mut s = Self::new(true, w, c);
        s.tabs.clear();
        s.next_id = 1;
        s.new_document(w, c);
        s
    }
    #[cfg(feature = "render-check")]
    pub fn render_error_fixture(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.show_panel(
            Panel::Error("文件已被其他程序修改。你的修改仍保留在编辑器中，请另存副本。".into()),
            w,
            c,
        );
        // A cancelled asynchronous file dialog also restores focus. It must
        // respect a still-open modal rather than expose the editor below it.
        self.focus_writer(w, c);
    }
    #[cfg(feature = "render-check")]
    pub fn scroll_settings_to_bottom(&self) {
        self.settings_scroll.scroll_to_bottom();
    }
    #[cfg(feature = "render-check")]
    pub fn ai_history_fixture(
        &mut self,
        open_history_panel: bool,
        switch_to_second_doc: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        use crate::ai::{
            ChatMode, ChatSessionMeta, HistoryIndex, PersistedChatSession, Usage, normalize_doc_key,
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_secs()).ok())
            .unwrap_or(1_765_000_000);
        self.prefs.ai.enabled = true;
        self.ai_drawer_open = true;
        self.sidebar = false;

        let path_a = PathBuf::from(r"C:\Writing\architecture-notes.md");
        let path_b = PathBuf::from(r"C:\Writing\release-plan.md");
        if let Some(first) = self.tabs.first_mut() {
            first.name = "architecture-notes.md".into();
            first.path = Some(path_a.clone());
        }
        if self.tabs.len() < 2 {
            self.add_tab(
                "release-plan.md".into(),
                "# 发布计划 v0.2\n\n整理本周发版清单与验收里程碑。\n".into(),
                None,
                w,
                c,
            );
        }
        if let Some(second) = self.tabs.get_mut(1) {
            second.name = "release-plan.md".into();
            second.path = Some(path_b.clone());
        }

        let mut conv_a = crate::ai::ChatConversation::new();
        let (t1, _, _) = conv_a.begin_turn("帮我梳理架构文档里的模块边界".into());
        conv_a.push_delta(
            t1,
            "已按核心层与桌面端边界完成梳理。\n\n<mv_doc op=\"replace_doc\" summary=\"补充存储层与 UI 线程边界说明\"># 架构笔记\n\n- `ai::history` 负责原子落盘与去重。\n- `desktop` 仅在 UI 线程调度异步任务。</mv_doc>",
            false,
        );
        conv_a.record_turn_usage(
            t1,
            Usage {
                input_tokens: 420,
                output_tokens: 180,
                ..Usage::default()
            },
        );
        conv_a.finish_turn(t1, None);

        let key_a = normalize_doc_key(&path_a.to_string_lossy());
        let key_b = normalize_doc_key(&path_b.to_string_lossy());
        let meta_a = ChatSessionMeta {
            id: "20261211-140000-0001".into(),
            title: "梳理架构文档里的模块边界与持久化方案".into(),
            title_manual: false,
            created_at: now - 900,
            updated_at: now - 300,
            pinned: true,
            mode: ChatMode::Edit,
            turn_count: 3,
            preview: "帮我梳理架构文档里的模块边界".into(),
            doc_path: Some(path_a.to_string_lossy().into_owned()),
            doc_key: Some(key_a),
            doc_name: Some("architecture-notes.md".into()),
            workspace_root: None,
            last_model: Some("claude-sonnet-4".into()),
            total_usage: Usage::default(),
        };
        let meta_b = ChatSessionMeta {
            id: "20261211-130000-0002".into(),
            title: "整理 v0.2 发布计划验收项".into(),
            title_manual: false,
            created_at: now - 3600,
            updated_at: now - 1800,
            pinned: false,
            mode: ChatMode::Edit,
            turn_count: 2,
            preview: "整理本周发版清单与验收里程碑".into(),
            doc_path: Some(path_b.to_string_lossy().into_owned()),
            doc_key: Some(key_b),
            doc_name: Some("release-plan.md".into()),
            workspace_root: None,
            last_model: Some("gpt-4o".into()),
            total_usage: Usage::default(),
        };
        let meta_c = ChatSessionMeta {
            id: "20261210-100000-0003".into(),
            title: "润色中英文混排的排版指南并检查标点规范与长标题截断效果".into(),
            title_manual: true,
            created_at: now - 90_000,
            updated_at: now - 88_000,
            pinned: false,
            mode: ChatMode::Ask,
            turn_count: 5,
            preview: "润色中英文混排的排版指南".into(),
            doc_path: None,
            doc_key: None,
            doc_name: Some("style-guide.md".into()),
            workspace_root: None,
            last_model: Some("deepseek-chat".into()),
            total_usage: Usage::default(),
        };

        let persisted_a = PersistedChatSession::from_conversation(meta_a.clone(), &conv_a);
        self.ai_chat = conv_a;
        self.ai_history.session_meta = Some(meta_a.clone());
        self.ai_history.index = HistoryIndex {
            schema: crate::ai::HISTORY_SCHEMA,
            active_id: Some(meta_a.id.clone()),
            sessions: vec![meta_a.clone(), meta_b, meta_c],
        };
        self.ai_history
            .ephemeral_sessions
            .insert(meta_a.id, persisted_a);
        self.ai_history.dismissed_docs.clear();
        self.ai_history.open = open_history_panel;
        self.active = if switch_to_second_doc { 1 } else { 0 };
        c.notify();
    }
    #[cfg(feature = "render-check")]
    pub fn menu_fixture(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.tabs.len() == 1 {
            self.add_tab(
                "设计笔记.md".into(),
                "# 设计笔记\n\n让工具安静，让文字发光。\n".into(),
                None,
                w,
                c,
            );
            self.add_tab(
                "一个很长的文档名称，用来检查标签栏布局.md".into(),
                "# 长标题\n\n每一份文档拥有自己的编辑状态。\n".into(),
                None,
                w,
                c,
            );
            self.active = 0;
        }
        // Display-only paths in ephemeral sample tabs, never opened or saved.
        for tab in self.tabs.iter_mut().take(3) {
            tab.path = Some(PathBuf::from(format!(
                r"\\?\C:\Writing\很长的项目文件夹\{}",
                tab.name
            )));
        }
        self.recent = self
            .tabs
            .iter()
            .take(3)
            .map(|t| format!("/Writing/很长的项目文件夹/{}", t.name))
            .collect();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        if now > 0 {
            let offsets = [180_i64, 7_200, 90_000];
            for (path, offset) in self.recent.iter().zip(offsets) {
                self.recent_viewed_at
                    .insert(super::recent_path_key(path), now.saturating_sub(offset));
            }
        }
    }
    pub(in crate::desktop) fn focus_writer(&self, w: &mut Window, c: &mut App) {
        let focus = if self.panel.is_some() {
            self.panel_focus.clone()
        } else if let Some(writer) = self.active_writer() {
            writer.focus_handle(c)
        } else {
            self.root_focus.clone()
        };
        w.focus(&focus, c);
    }
}

pub(in crate::desktop) fn notice_looks_like_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    msg.contains("失败")
        || msg.contains("失敗")
        || msg.contains("无法")
        || msg.contains("無法")
        || msg.contains("错误")
        || msg.contains("錯誤")
        || msg.contains("无效")
        || msg.contains("無效")
        || msg.contains("异常")
        || msg.contains("異常")
        || msg.contains("できません")
        || msg.contains("エラー")
        || msg.contains("실패")
        || msg.contains("오류")
        || msg.contains("할 수 없습니다")
        || lower.contains("failed")
        || lower.contains("error")
        || lower.contains("could not")
        || lower.contains("invalid")
        || lower.contains("cannot")
}
