use super::{
    sample_document,
    theme::{Palette, all_theme_families, family_index, resolve_palette},
    writer::Writer,
};
use crate::preferences::{
    self, AppearanceMode, LineEndingPref, Preferences, ProseFont, UiLanguage,
};
use crate::storage::{self, FileSnapshot, FolderEntry};
use gpui_kit::{
    component::input::{InputEvent, InputState, TextareaState},
    *,
};
use std::{
    ops::Range,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
};

/// Process-wide preferences store shared across all open windows so saving
/// settings from a second window never conflicts with the first window's snapshot.
fn shared_preferences_store() -> &'static Arc<Mutex<Option<preferences::Store>>> {
    static STORE: OnceLock<Arc<Mutex<Option<preferences::Store>>>> = OnceLock::new();
    STORE.get_or_init(|| Arc::new(Mutex::new(None)))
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

pub(super) struct TabState {
    pub id: usize,
    pub name: String,
    pub writer: Entity<Writer>,
    pub file: Option<FileSnapshot>,
    pub saved: Arc<str>,
    pub saving: bool,
    pub path: Option<PathBuf>,
    pub recovered: bool,
    pub conflict: bool,
    _subscription: Subscription,
}
impl TabState {
    pub fn dirty(&self, cx: &App) -> bool {
        self.writer.read(cx).editor.document.source() != self.saved.as_ref()
    }
}
#[derive(Clone, PartialEq)]
pub(super) enum Panel {
    Appearance,
    View,
    Format,
    Close {
        index: usize,
        window: bool,
    },
    Error(String),
    Exit,
    Recent,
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
    NewFile,
    ImageLightbox {
        path: PathBuf,
        caption: String,
        url: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FontPickerTarget {
    Ui,
    Prose,
    Code,
    S3Preset,
    AiProvider,
    AiPrimaryModel,
    AiFastModel,
}

impl FontPickerTarget {
    pub(super) fn index(self) -> usize {
        match self {
            Self::Ui => 0,
            Self::Prose => 1,
            Self::Code => 2,
            Self::S3Preset => 3,
            Self::AiProvider => 4,
            Self::AiPrimaryModel => 5,
            Self::AiFastModel => 6,
        }
    }
}

pub struct Workbench {
    pub(super) tabs: Vec<TabState>,
    pub(super) active: usize,
    next_id: usize,
    pub(super) palette: usize,
    pub(super) dark: bool,
    pub(super) hovered_theme: Option<usize>,
    pub(super) hovered_tab: Option<usize>,
    pub(super) prose: f32,
    pub(super) column: f32,
    pub(super) serif: bool,
    pub(super) follow_system: bool,
    pub(super) prefs: Preferences,
    pub(super) settings_tab: usize,
    pub(super) settings_scroll: ScrollHandle,
    pub(super) font_picker: Option<FontPickerTarget>,
    pub(super) font_picker_anchors: [std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>; 7],
    pub(super) font_picker_highlight: usize,
    pub(super) font_search: Entity<InputState>,
    pub(super) font_picker_scroll: ScrollHandle,
    pub(super) sidebar: bool,
    pub(super) sidebar_width: f32,
    pub(super) sidebar_resizing: bool,
    pub(super) sidebar_resize_hover: bool,
    pub(super) sidebar_resize_anchor: Option<(f32, f32)>,
    pub(super) outline: bool,
    pub(super) toc_pinned: bool,
    pub(super) toc_hover: bool,
    pub(super) toc_narrow_open: bool,
    pub(super) toc_collapsed: std::collections::HashSet<usize>,
    pub(super) toc_scroll: ScrollHandle,
    pub(super) show_toolbar: bool,
    pub(super) focus_mode: bool,
    pub(super) paragraph_focus: bool,
    pub(super) typewriter: bool,
    pub(super) typing_quiet: bool,
    pub(super) last_mouse: Option<Point<Pixels>>,
    pub(super) command_query: Entity<InputState>,
    pub(super) folder_search_query: Entity<InputState>,
    pub(super) folder_search_results: Vec<crate::search::FolderMatch>,
    pub(super) folder_search_loading: bool,
    folder_search_gen: u64,
    pub(super) new_file_name: Entity<InputState>,
    pub(super) panel: Option<Panel>,
    pub(super) presented_panel: Option<Panel>,
    pub(super) panel_anchor: Point<Pixels>,
    pub(super) panel_epoch: u64,
    pub(super) panel_highlight: Option<usize>,
    pub(super) command_scroll: ScrollHandle,
    pub(super) panel_focus: FocusHandle,
    pub(super) panel_focus_pending: bool,
    pub(super) root_focus: FocusHandle,
    pub(super) tab_scroll: ScrollHandle,
    pub(super) sidebar_scroll: ScrollHandle,
    pub(super) search: Entity<InputState>,
    pub(super) replace: Entity<InputState>,
    pub(super) entry_label: Entity<InputState>,
    pub(super) entry_value: Entity<InputState>,
    pub(super) entry_error: Option<String>,
    pub(super) entry_label_invalid: bool,
    pub(super) search_open: bool,
    pub(super) search_options: crate::search::Search,
    pub(super) search_error: Option<String>,
    pub(super) replace_open: bool,
    pub(super) matches: Vec<Range<usize>>,
    pub(super) match_index: usize,
    pub(super) folder: Option<PathBuf>,
    pub(super) files: Vec<FolderEntry>,
    pub(super) folder_filter: Entity<InputState>,
    pub(super) recent_filter: Entity<InputState>,
    pub(super) file_tree_focus: FocusHandle,
    pub(super) file_tree_cursor: Option<usize>,
    pub(super) collapsed: std::collections::HashSet<PathBuf>,
    pub(super) sec_open_collapsed: bool,
    pub(super) sec_folder_collapsed: bool,
    pub(super) sec_recent_collapsed: bool,
    pub(super) folder_generation: u64,
    pub(super) loading: bool,
    pub(super) ephemeral: bool,
    pub(super) notice: Option<String>,
    pub(super) secrets: Arc<dyn crate::secrets::SecretStore>,
    pub(super) image_cache: crate::media::RemoteImageCache,
    pub(super) media_uploading: bool,
    pub(super) s3_secret_loaded: bool,
    pub(super) s3_probe_busy: bool,
    pub(super) s3_probe_status: Option<(bool, String)>,
    pub(super) media_custom_dir: Entity<InputState>,
    pub(super) s3_endpoint: Entity<InputState>,
    pub(super) s3_region: Entity<InputState>,
    pub(super) s3_bucket: Entity<InputState>,
    pub(super) s3_prefix: Entity<InputState>,
    pub(super) s3_public_domain: Entity<InputState>,
    pub(super) s3_access_key: Entity<InputState>,
    pub(super) s3_secret_key: Entity<InputState>,
    pub(super) ai_key_generation: u64,
    pub(super) ai_key_has_saved: bool,
    pub(super) ai_probe_busy: bool,
    pub(super) ai_probe_abort: Option<crate::ai::AbortHandle>,
    pub(super) ai_probe_status: Option<(bool, String)>,
    pub(super) ai_models_busy: bool,
    pub(super) ai_models_generation: u64,
    pub(super) ai_models_fetched: Vec<String>,
    pub(super) ai_models_status: Option<(bool, String)>,
    pub(super) ai_base_url: Entity<InputState>,
    pub(super) ai_api_key: Entity<InputState>,
    pub(super) ai_system_prompt: Entity<TextareaState>,
    pub(super) ai_drawer_open: bool,
    pub(super) ai_drawer_width: f32,
    pub(super) ai_drawer_resizing: bool,
    pub(super) ai_drawer_resize_hover: bool,
    pub(super) ai_drawer_resize_anchor: Option<(f32, f32)>,
    pub(super) ai_context_picker_open: bool,
    pub(super) ai_chat: crate::ai::ChatConversation,
    pub(super) ai_chat_input: Entity<TextareaState>,
    pub(super) ai_chat_scroll: ScrollHandle,
    pub(super) ai_chat_busy: bool,
    pub(super) ai_chat_abort: Option<crate::ai::AbortHandle>,
    pub(super) ai_chat_active_turn: Option<u64>,
    _subscriptions: Vec<Subscription>,
    preferences_generation: u64,
    pub(super) preferences_writing: bool,
    pub(super) window_handle: gpui::AnyWindowHandle,
    pub(super) journal: Option<Arc<std::sync::Mutex<crate::session::OrderedJournal>>>,
    pub(super) session_loading: bool,
    pub(super) restoring: bool,
    pub(super) session_writing: bool,
    pub(super) session_generation: u64,
    pub(super) session_saved: u64,
    pub(super) session_error: Option<String>,
    pub(super) session_first_change: Option<std::time::Instant>,
    pub(super) session_last_change: std::time::Instant,
    pub(super) recent: Vec<String>,
    pub(super) last_window_title: String,
    pub(super) last_window_edited: Option<bool>,
    pub(super) last_document_path: Option<Option<PathBuf>>,
    pub(super) exit_after_checkpoint: bool,
    pub(super) save_and_exit: bool,
    pub(super) discard_on_exit: bool,
    _checkpoint: Task<()>,
}
impl Workbench {
    fn load_preferences(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(path) = preferences::path() else {
            return;
        };
        let job = c.background_executor().spawn(async move {
            let previous = preferences::legacy_path()
                .filter(|p| p.is_file())
                .or_else(|| {
                    path.parent()
                        .and_then(|p| p.parent())
                        .map(|p| p.join("appearance.json"))
                });
            preferences::Store::load_with_fallback(path, previous)
        });
        c.spawn_in(w, async move |this, c| {
            let result = job.await;
            let _ = this.update_in(c, |s, w, c| match result {
                Ok((store, prefs)) => {
                    if let Ok(mut guard) = shared_preferences_store().lock() {
                        *guard = Some(store);
                    }
                    if s.preferences_generation == 0 {
                        s.apply_loaded_preferences(prefs, w, c);
                    } else {
                        s.persist_preferences(c);
                    }
                    c.notify();
                }
                Err(error) => {
                    s.notice = Some(format!("未加载外观设置：{error}"));
                    c.notify();
                }
            });
        })
        .detach();
    }
    pub(super) fn persist_preferences(&mut self, c: &mut Context<Self>) {
        if self.ephemeral {
            return;
        }
        self.preferences_generation += 1;
        if self.preferences_writing {
            return;
        }
        let shared = Arc::clone(shared_preferences_store());
        let has_store = shared.lock().ok().is_some_and(|g| g.is_some());
        if !has_store {
            return;
        }
        self.preferences_writing = true;
        let generation = self.preferences_generation;
        let mut prefs = self.prefs.clone();
        let families = all_theme_families();
        prefs.theme = families.get(self.palette).unwrap_or(&families[0]).id.into();
        prefs.prose = self.prose as u8;
        prefs.column = self.column as u16;
        prefs.sidebar_width = self.sidebar_width.round().clamp(
            f32::from(preferences::SIDEBAR_WIDTH_MIN),
            f32::from(preferences::SIDEBAR_WIDTH_MAX),
        ) as u16;
        prefs.serif = self.serif;
        prefs.system = prefs.appearance == AppearanceMode::System;
        prefs.paragraph_focus = self.paragraph_focus;
        prefs.focus_mode = self.focus_mode;
        prefs.typewriter = self.typewriter;
        self.prefs = prefs.clone();
        let job = c.background_executor().spawn(async move {
            let mut guard = shared
                .lock()
                .map_err(|_| std::io::Error::other("设置存储锁异常"))?;
            let Some(store) = guard.as_mut() else {
                return Err(std::io::Error::other("设置尚未加载"));
            };
            store.write_in_place(prefs)
        });
        c.spawn(async move |this, c| {
            let result = job.await;
            let _ = this.update(c, |s, c| {
                s.preferences_writing = false;
                match result {
                    Ok(()) => {
                        if s.preferences_generation != generation {
                            s.persist_preferences(c);
                        }
                    }
                    Err(error) => s.notice = Some(format!("外观已应用，但未能保存设置：{error}")),
                }
                c.notify();
            });
        })
        .detach();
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
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("查找文档内容"));
        let replace = cx.new(|cx| InputState::new(window, cx).placeholder("替换为…"));
        let entry_label = cx.new(|cx| InputState::new(window, cx).placeholder("链接文字"));
        let entry_value = cx.new(|cx| InputState::new(window, cx).placeholder("地址或代码语言"));
        let folder_filter = cx.new(|cx| InputState::new(window, cx).placeholder("筛选文件…"));
        let recent_filter =
            cx.new(|c| InputState::new(window, c).placeholder("搜索最近文件的名称或路径…"));
        let command_query =
            cx.new(|c| InputState::new(window, c).placeholder("搜索命令、文档、大纲或主题…"));
        let folder_search_query = cx
            .new(|c| InputState::new(window, c).placeholder("在当前文件夹的所有 Markdown 中搜索…"));
        let new_file_name = cx.new(|c| InputState::new(window, c).placeholder("例如 读书笔记.md"));
        let font_search = cx.new(|c| InputState::new(window, c).placeholder("搜索或输入自定义项…"));
        let media_custom_dir =
            cx.new(|c| InputState::new(window, c).placeholder("例如 ./images 或 D:/Notes/Assets"));
        let s3_endpoint = cx.new(|c| {
            InputState::new(window, c).placeholder("https://<account>.r2.cloudflarestorage.com")
        });
        let s3_region = cx.new(|c| InputState::new(window, c).placeholder("auto"));
        let s3_bucket = cx.new(|c| InputState::new(window, c).placeholder("例如 markverse-images"));
        let s3_prefix =
            cx.new(|c| InputState::new(window, c).placeholder("markverse/{YYYY}/{MM}/"));
        let s3_public_domain =
            cx.new(|c| InputState::new(window, c).placeholder("https://img.example.com（可选）"));
        let s3_access_key = cx.new(|c| InputState::new(window, c).placeholder("Access Key ID"));
        let s3_secret_key = cx.new(|c| {
            InputState::new(window, c)
                .masked(true)
                .placeholder("保存在系统密钥链，不写入明文配置")
        });
        let ai_base_url =
            cx.new(|c| InputState::new(window, c).placeholder("https://api.deepseek.com/v1"));
        let ai_api_key = cx.new(|c| {
            InputState::new(window, c)
                .masked(true)
                .placeholder("保存在系统密钥链，不写入明文配置")
        });
        let ai_system_prompt = cx.new(|c| {
            TextareaState::new(window, c)
                .placeholder("例如：\n- 保持克制、准确的中文技术写作风格\n- 优先使用简洁短句与清晰列表（支持多行）")
        });
        let ai_chat_input =
            cx.new(|c| TextareaState::new(window, c).placeholder("输入问题、润色或起草指令…"));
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
            cx.subscribe_in(&font_search, window, |s, _, event, w, c| match event {
                InputEvent::Change => {
                    s.font_picker_highlight = 0;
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
                        _ => s.create_folder_file(w, c),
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
            cx.subscribe(&ai_base_url, |s, state, event: &InputEvent, c| {
                if matches!(event, InputEvent::Change | InputEvent::Blur) {
                    let val = state.read(c).value().trim().to_owned();
                    let def = crate::ai::ai_preset(s.prefs.ai.preset).default_base_url;
                    let normalized = if val == def { String::new() } else { val };
                    if s.prefs.ai.base_url != normalized {
                        s.prefs.ai.base_url = normalized;
                        s.ai_probe_status = None;
                        s.persist_preferences(c);
                    }
                }
            }),
            cx.subscribe(&ai_api_key, |s, _, event: &InputEvent, c| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    s.ai_probe_status = None;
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
            cx.subscribe(&ai_chat_input, |s, state, event: &InputEvent, c| {
                if matches!(event, InputEvent::Change) {
                    let val = state.read(c).value();
                    if val.ends_with('@') && !s.ai_context_picker_open {
                        s.ai_context_picker_open = true;
                    }
                    c.notify();
                }
            }),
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
            settings_tab: 0,
            settings_scroll: ScrollHandle::new(),
            font_picker: None,
            font_picker_anchors: [
                std::rc::Rc::new(std::cell::Cell::new(Bounds::default())),
                std::rc::Rc::new(std::cell::Cell::new(Bounds::default())),
                std::rc::Rc::new(std::cell::Cell::new(Bounds::default())),
                std::rc::Rc::new(std::cell::Cell::new(Bounds::default())),
                std::rc::Rc::new(std::cell::Cell::new(Bounds::default())),
                std::rc::Rc::new(std::cell::Cell::new(Bounds::default())),
                std::rc::Rc::new(std::cell::Cell::new(Bounds::default())),
            ],
            font_picker_highlight: 0,
            font_search,
            font_picker_scroll: ScrollHandle::new(),
            sidebar: false,
            sidebar_width: f32::from(preferences::SIDEBAR_WIDTH_DEFAULT),
            sidebar_resizing: false,
            sidebar_resize_hover: false,
            sidebar_resize_anchor: None,
            outline: false,
            toc_pinned: true,
            toc_hover: false,
            toc_narrow_open: false,
            toc_collapsed: Default::default(),
            toc_scroll: ScrollHandle::new(),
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
            sidebar_scroll: ScrollHandle::new(),
            search,
            replace,
            entry_label,
            entry_value,
            entry_error: None,
            entry_label_invalid: false,
            search_open: false,
            search_options: crate::search::Search::default(),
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
            media_custom_dir,
            s3_endpoint,
            s3_region,
            s3_bucket,
            s3_prefix,
            s3_public_domain,
            s3_access_key,
            s3_secret_key,
            ai_key_generation: 0,
            ai_key_has_saved: false,
            ai_probe_busy: false,
            ai_probe_abort: None,
            ai_probe_status: None,
            ai_models_busy: false,
            ai_models_generation: 0,
            ai_models_fetched: Vec::new(),
            ai_models_status: None,
            ai_base_url,
            ai_api_key,
            ai_system_prompt,
            ai_drawer_open: false,
            ai_drawer_width: super::ai_drawer::AI_DRAWER_WIDTH_DEFAULT,
            ai_drawer_resizing: false,
            ai_drawer_resize_hover: false,
            ai_drawer_resize_anchor: None,
            ai_context_picker_open: false,
            ai_chat: crate::ai::ChatConversation::new(),
            ai_chat_input,
            ai_chat_scroll: ScrollHandle::new(),
            ai_chat_busy: false,
            ai_chat_abort: None,
            ai_chat_active_turn: None,
            _subscriptions: subscriptions,
            preferences_generation: 0,
            preferences_writing: false,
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
            last_window_title: String::new(),
            last_window_edited: None,
            last_document_path: None,
            exit_after_checkpoint: false,
            save_and_exit: false,
            discard_on_exit: false,
            _checkpoint: cx.spawn(async move |this, c| {
                loop {
                    c.background_executor()
                        .timer(std::time::Duration::from_millis(250))
                        .await;
                    if this.update(c, |s, c| s.checkpoint_due(c)).is_err() {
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
        window.on_window_should_close(cx, move |w, c| {
            weak.update(c, |s, c| s.request_window_close(w, c))
                .unwrap_or(true)
        });
        s.focus_writer(window, cx);
        s.restoring = false;
        s.sync_media_inputs_from_prefs(window, cx);
        s.sync_ai_inputs_from_prefs(window, cx);
        if !preview {
            s.load_preferences(window, cx);
            s.load_s3_secret(window, cx);
            if restore_session {
                s.load_session(window, cx);
            } else {
                s.session_loading = false;
            }
            s.start_external_file_watcher(window, cx);
        }
        s
    }
    pub(super) fn p(&self) -> Palette {
        resolve_palette(self.palette, self.dark)
    }
    pub(super) fn active_tab(&self) -> Option<&TabState> {
        self.tabs.get(self.active)
    }
    pub(super) fn active_writer(&self) -> Option<Entity<Writer>> {
        self.tabs.get(self.active).map(|t| t.writer.clone())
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
    }
    pub(super) fn focus_writer(&self, w: &mut Window, c: &mut App) {
        let focus = if self.panel.is_some() {
            self.panel_focus.clone()
        } else if let Some(writer) = self.active_writer() {
            writer.focus_handle(c)
        } else {
            self.root_focus.clone()
        };
        w.focus(&focus, c);
    }
    pub(super) fn add_tab(
        &mut self,
        name: String,
        source: String,
        file: Option<FileSnapshot>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let saved: Arc<str> = Arc::from(source.as_str());
        let entity = c.new(|c| Writer::new(source, self.p(), c));
        entity.update(c, |writer, _| {
            writer.prose_size = self.prose;
            writer.line_height_ratio = f32::from(self.prefs.line_height_x100) / 100.;
            writer.code_size = f32::from(self.prefs.code_size);
            writer.column = self.column;
            writer.serif = self.serif;
            writer.prose_font = self.prefs.prose_font;
            writer.prose_font_family = self.prefs.prose_font_family.clone();
            writer.code_font_family = self.prefs.code_font_family.clone();
            writer.reading_ribbon = self.prefs.reading_ribbon;
            writer.auto_pairs = self.prefs.auto_pairs;
            writer.tab_size = self.prefs.tab_size;
            writer.paragraph_focus = self.paragraph_focus;
            writer.typewriter = self.typewriter;
            writer.base_dir = file
                .as_ref()
                .and_then(|f| f.path.parent().map(PathBuf::from));
            writer.image_cache = self.image_cache.clone();
            writer.load_remote_images = self.prefs.media.load_remote_images;
            writer.ai_enabled = self.prefs.ai.enabled;
        });
        let id = self.next_id;
        self.next_id += 1;
        let sub = c.subscribe_in(&entity, w, |s, writer_entity, event, w, c| {
            match event {
                super::writer::Changed::Code(index) => {
                    s.open_code(*index, w, c);
                    return;
                }
                super::writer::Changed::Link => {
                    s.open_link(w, c);
                    return;
                }
                super::writer::Changed::OpenTarget(target) => {
                    s.open_link_target(target, w, c);
                    return;
                }
                super::writer::Changed::ContextMenu(pos) => {
                    s.cancel_input(w, c);
                    s.panel_anchor = *pos;
                    s.panel_epoch = s.panel_epoch.wrapping_add(1);
                    s.panel = Some(Panel::ContextMenu);
                    w.focus(&s.panel_focus, c);
                    c.notify();
                    return;
                }
                super::writer::Changed::PasteImage(payload) => {
                    s.insert_image_payload(payload.clone(), w, c);
                    return;
                }
                super::writer::Changed::PasteImageFiles(paths) => {
                    for path in paths.clone() {
                        s.insert_image_file(path, w, c);
                    }
                    return;
                }
                super::writer::Changed::PickImage => {
                    s.prompt_insert_image(w, c);
                    return;
                }
                super::writer::Changed::Lightbox { path, caption, url } => {
                    s.show_panel(
                        Panel::ImageLightbox {
                            path: path.clone(),
                            caption: caption.clone(),
                            url: url.clone(),
                        },
                        w,
                        c,
                    );
                    return;
                }
                super::writer::Changed::InlineAiRun {
                    generation,
                    extra_system,
                    messages,
                    temperature_cap,
                    abort,
                } => {
                    s.dispatch_writer_ai_stream(
                        super::ai_actions::WriterAiJob {
                            writer: writer_entity.clone(),
                            generation: *generation,
                            extra_system: extra_system.clone(),
                            messages: messages.clone(),
                            temperature_cap: *temperature_cap,
                            abort: abort.clone(),
                            ghost_mode: false,
                        },
                        c,
                    );
                    return;
                }
                super::writer::Changed::GhostContinueRun {
                    generation,
                    extra_system,
                    messages,
                    temperature_cap,
                    abort,
                } => {
                    s.dispatch_writer_ai_stream(
                        super::ai_actions::WriterAiJob {
                            writer: writer_entity.clone(),
                            generation: *generation,
                            extra_system: extra_system.clone(),
                            messages: messages.clone(),
                            temperature_cap: *temperature_cap,
                            abort: abort.clone(),
                            ghost_mode: true,
                        },
                        c,
                    );
                    return;
                }
                super::writer::Changed::Text => {
                    if s.active_writer().is_some_and(|w| !w.read(c).read_only)
                        && s.panel.is_none()
                        && !s.search_open
                        && !s.sidebar
                    {
                        s.typing_quiet = true;
                    }
                }
            }
            s.notice = None;
            if s.search_open {
                s.find_matches(c);
            }
            s.session_changed();
            c.notify();
        });
        self.tabs.push(TabState {
            id,
            name,
            writer: entity,
            path: file.as_ref().map(|f| f.path.clone()),
            file,
            saved,
            saving: false,
            recovered: false,
            conflict: false,
            _subscription: sub,
        });
        self.active = self.tabs.len() - 1;
        self.tab_scroll.scroll_to_item(self.active);
        self.focus_writer(w, c);
        self.session_changed();
        c.notify();
    }
    pub(super) fn new_document(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.tabs.len() >= 100 {
            self.notice = Some("已打开 100 篇文档，请先关闭部分文档".into());
            c.notify();
            return;
        }
        if !self.tabs.is_empty() {
            self.cancel_input(w, c);
        }
        self.add_tab(
            format!("未命名 {}.md", self.next_id),
            String::new(),
            None,
            w,
            c,
        );
    }
    pub(super) fn cancel_input(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.typing_quiet = false;
        self.toc_narrow_open = false;
        self.toc_hover = false;
        if let Some(writer) = self.active_writer() {
            writer.update(c, |writer, c| writer.cancel_composition(w, c));
        }
        self.panel = None;
        self.panel_highlight = None;
        self.font_picker = None;
        self.search_open = false;
        self.matches.clear();
        self.search_options.clear_scope();
    }
    pub(super) fn activate(&mut self, index: usize, w: &mut Window, c: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        self.cancel_input(w, c);
        self.toc_collapsed.clear();
        self.active = index;
        self.session_changed();
        self.tab_scroll.scroll_to_item(index);
        self.focus_writer(w, c);
        c.notify();
    }
    pub(super) fn show_panel(&mut self, panel: Panel, w: &mut Window, c: &mut Context<Self>) {
        self.cancel_input(w, c);
        self.panel_anchor = w.mouse_position();
        self.panel_highlight = None;
        self.panel = Some(panel);
        w.focus(&self.panel_focus, c);
        c.notify();
    }
    pub(super) fn dismiss(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.font_picker.is_some() {
            self.font_picker = None;
            w.focus(&self.panel_focus, c);
            c.notify();
            return;
        }
        self.typing_quiet = false;
        self.toc_narrow_open = false;
        self.toc_hover = false;
        self.save_and_exit = false;
        self.exit_after_checkpoint = false;
        self.discard_on_exit = false;
        self.panel = None;
        self.panel_highlight = None;
        self.font_picker = None;
        self.search_open = false;
        self.matches.clear();
        self.search_options.clear_scope();
        self.focus_writer(w, c);
        c.notify();
    }
    pub(super) fn request_close(&mut self, index: usize, w: &mut Window, c: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        if self.tabs[index].saving {
            return;
        }
        if self.tabs[index].dirty(c) {
            self.show_panel(
                Panel::Close {
                    index,
                    window: false,
                },
                w,
                c,
            );
        } else {
            self.remove_tab(index, w, c);
        }
    }
    pub(super) fn request_window_close(&mut self, w: &mut Window, c: &mut Context<Self>) -> bool {
        if self.tabs.iter().any(|t| t.saving) {
            self.notice = Some("正在保存，请稍候再关闭".into());
            c.notify();
            return false;
        }
        if self.tabs.iter().any(|t| t.dirty(c)) {
            self.show_panel(Panel::Exit, w, c);
            false
        } else if self.ephemeral || self.journal.is_none() {
            true
        } else {
            self.keep_and_quit(w, c);
            false
        }
    }
    fn remove_tab(&mut self, index: usize, w: &mut Window, c: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        self.panel = None;
        self.tabs.remove(index);
        self.session_changed();
        if self.tabs.is_empty() {
            self.active = 0;
            self.search_open = false;
            self.toc_narrow_open = false;
            self.toc_hover = false;
            self.focus_writer(w, c);
        } else {
            if index < self.active {
                self.active -= 1
            }
            self.active = self.active.min(self.tabs.len() - 1);
            self.focus_writer(w, c);
        }
        c.notify();
    }
    pub(super) fn discard_close(
        &mut self,
        index: usize,
        all: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.remove_tab(index, w, c);
        if all && self.request_window_close(w, c) {
            w.remove_window();
        }
    }
    fn close_tabs_matching(
        &mut self,
        predicate: impl Fn(usize, &TabState, &App) -> bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let mut closed = 0usize;
        let mut skipped_dirty = 0usize;
        // Iterate in reverse so indices remain valid as tabs are removed.
        for i in (0..self.tabs.len()).rev() {
            let tab = &self.tabs[i];
            if !predicate(i, tab, c) {
                continue;
            }
            if tab.dirty(c) {
                skipped_dirty += 1;
                continue;
            }
            self.remove_tab(i, w, c);
            closed += 1;
        }
        self.panel = None;
        // Visually obvious batch closes need no noisy toast; only notify when
        // unsaved dirty tabs were intentionally kept safe.
        if skipped_dirty > 0 {
            self.notice = Some(if closed == 0 {
                format!("已保留 {skipped_dirty} 个有未保存修改的文档")
            } else {
                format!("已保留 {skipped_dirty} 个未保存文档，其余已关闭")
            });
        } else {
            self.notice = None;
        }
        c.notify();
    }
    pub(super) fn close_other_tabs(
        &mut self,
        keep_index: usize,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(keep_id) = self.tabs.get(keep_index).map(|t| t.id) else {
            return;
        };
        self.close_tabs_matching(|_, tab, _| tab.id != keep_id, w, c);
    }
    pub(super) fn close_tabs_right(
        &mut self,
        pivot_index: usize,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.close_tabs_matching(|i, _, _| i > pivot_index, w, c);
    }
    pub(super) fn close_clean_tabs(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.close_tabs_matching(|_, tab, cx| !tab.dirty(cx), w, c);
    }
    pub(super) fn prompt_open(&mut self, folder: bool, w: &mut Window, c: &mut Context<Self>) {
        if self.ephemeral {
            self.notice = Some("预览使用内存中的示例文档".into());
            c.notify();
            return;
        }
        self.cancel_input(w, c);
        let receiver = c.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: !folder,
            prompt: Some(
                if folder {
                    "打开文件夹"
                } else {
                    "打开 Markdown 文档"
                }
                .into(),
            ),
        });
        c.spawn_in(w, async move |this, c| match receiver.await {
            Ok(Ok(Some(paths))) => {
                let _ = this.update_in(c, |s, w, c| {
                    if folder {
                        if let Some(path) = paths.first() {
                            s.load_folder(path.clone(), w, c)
                        }
                    } else {
                        for path in paths {
                            s.open_path(path, w, c)
                        }
                    }
                });
            }
            Ok(Err(error)) => {
                let _ = this.update_in(c, |s, w, c| {
                    s.show_panel(Panel::Error(error.to_string()), w, c)
                });
            }
            _ => {}
        })
        .detach();
    }
    pub(super) fn open_path(&mut self, path: PathBuf, w: &mut Window, c: &mut Context<Self>) {
        self.open_path_with_mode(path, self.prefs.open_in_preview, w, c);
    }
    pub(super) fn open_path_with_mode(
        &mut self,
        path: PathBuf,
        preview: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.ephemeral {
            return;
        }
        let worker = c
            .background_executor()
            .spawn(async move { storage::open(&path) });
        c.spawn_in(w, async move |this, c| {
            let result = worker.await;
            let _ = this.update_in(c, |s, w, c| match result {
                Ok(file) => {
                    if let Some(index) = s.tabs.iter().position(|t| {
                        t.path.as_ref().is_some_and(|p| {
                            #[cfg(target_os = "windows")]
                            {
                                p.to_string_lossy()
                                    .eq_ignore_ascii_case(&file.path.to_string_lossy())
                            }
                            #[cfg(not(target_os = "windows"))]
                            {
                                p == &file.path
                            }
                        })
                    }) {
                        s.activate(index, w, c);
                        return;
                    }
                    let name = file
                        .path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    let source = file.source.to_string();
                    if s.tabs.len() >= 100 {
                        s.notice = Some("已打开 100 篇文档，请先关闭部分文档".into());
                        c.notify();
                        return;
                    }
                    // Replace a single pristine blank untitled tab so opening a file enters
                    // borderless single-document Preview Mode cleanly without leaving a ghost tab.
                    let replace_blank = s.tabs.len() == 1
                        && s.tabs[0].path.is_none()
                        && !s.tabs[0].dirty(c)
                        && s.tabs[0].writer.read(c).editor.document.source().is_empty();
                    s.remember(&file.path, c);
                    s.cancel_input(w, c);
                    if replace_blank {
                        s.tabs.clear();
                    }
                    s.add_tab(name, source, Some(file), w, c);
                    if preview && let Some(writer) = s.active_writer() {
                        writer.update(c, |writer, c| writer.mode(false, true, w, c));
                    }
                }
                Err(error) => s.show_panel(Panel::Error(format!("无法打开文档：{error}")), w, c),
            });
        })
        .detach();
    }
    pub(super) fn load_folder(&mut self, path: PathBuf, w: &mut Window, c: &mut Context<Self>) {
        self.load_folder_inner(path, true, w, c);
    }
    pub(super) fn load_folder_quiet(
        &mut self,
        path: PathBuf,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.load_folder_inner(path, false, w, c);
    }
    fn load_folder_inner(
        &mut self,
        path: PathBuf,
        reveal: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.ephemeral {
            return;
        }
        self.folder_generation += 1;
        let generation = self.folder_generation;
        self.loading = reveal;
        c.notify();
        let copy = path.clone();
        let prune_empty = self.prefs.prune_empty_dirs;
        let worker = c
            .background_executor()
            .spawn(async move { storage::list_folder_with_options(&copy, prune_empty) });
        c.spawn_in(w, async move |this, c| {
            let result = worker.await;
            let _ = this.update_in(c, |s, w, c| {
                if generation != s.folder_generation {
                    return;
                }
                s.loading = false;
                match result {
                    Ok(files) => {
                        // Start with subfolders tidily collapsed, but keep ancestor
                        // folders of the currently active document expanded.
                        s.collapsed.clear();
                        let active_path = s.tabs.get(s.active).and_then(|t| t.path.clone());
                        for entry in &files {
                            if entry.directory {
                                let is_ancestor = active_path
                                    .as_ref()
                                    .is_some_and(|ap| ap.starts_with(&entry.path));
                                if !is_ancestor {
                                    s.collapsed.insert(entry.path.clone());
                                }
                            }
                        }
                        s.files = files;
                        s.folder = Some(path);
                        if reveal {
                            s.sidebar = true;
                            s.outline = false;
                        }
                        s.session_changed();
                    }
                    Err(error) => {
                        if reveal {
                            s.show_panel(Panel::Error(format!("无法读取文件夹：{error}")), w, c)
                        }
                    }
                }
                c.notify();
            });
        })
        .detach();
    }
    pub(super) fn save(
        &mut self,
        save_as: bool,
        close: Option<(usize, bool)>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let index = close.map_or(self.active, |c| c.0);
        if self.ephemeral {
            self.notice = Some("预览文档保留在内存中，不写入磁盘".into());
            c.notify();
            return;
        }
        if index >= self.tabs.len() {
            return;
        }
        if self.tabs[index].saving {
            return;
        }
        let id = self.tabs[index].id;
        if save_as || self.tabs[index].file.is_none() {
            let directory = self.tabs[index]
                .file
                .as_ref()
                .and_then(|f| f.path.parent())
                .map(PathBuf::from)
                .or_else(|| self.folder.clone())
                .unwrap_or_else(default_user_dir);
            let receiver = c.prompt_for_new_path(&directory, Some(&self.tabs[index].name));
            c.spawn_in(w, async move |this, c| match receiver.await {
                Ok(Ok(Some(path))) => {
                    let _ = this.update_in(c, |s, w, c| {
                        s.write_document(id, Some(path), close.map(|c| c.1), w, c)
                    });
                }
                Ok(Err(error)) => {
                    let _ = this.update_in(c, |s, w, c| {
                        s.save_and_exit = false;
                        s.show_panel(Panel::Error(error.to_string()), w, c)
                    });
                }
                _ => {
                    let _ = this.update_in(c, |s, w, c| {
                        s.save_and_exit = false;
                        s.focus_writer(w, c);
                        c.notify();
                    });
                }
            })
            .detach();
        } else {
            self.write_document(id, None, close.map(|c| c.1), w, c);
        }
    }
    fn write_document(
        &mut self,
        id: usize,
        path: Option<PathBuf>,
        close: Option<bool>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(index) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        if index >= self.tabs.len() {
            return;
        }
        if self.tabs[index].saving {
            return;
        }
        self.tabs[index].saving = true;
        c.notify();
        let snapshot = self.tabs[index].writer.read(c).editor.snapshot();
        let snapshot_rev = snapshot.revision;
        let payload: Arc<str> = match self.prefs.line_ending {
            LineEndingPref::Auto => snapshot.source.clone(),
            LineEndingPref::Lf => Arc::from(snapshot.source.replace("\r\n", "\n")),
            LineEndingPref::Crlf => {
                Arc::from(snapshot.source.replace("\r\n", "\n").replace('\n', "\r\n"))
            }
        };
        let normalized_line_endings = payload.as_ref() != snapshot.source.as_ref();
        let file = self.tabs[index].file.clone();
        let worker = c.background_executor().spawn(async move {
            if let Some(path) = path {
                storage::create(&path, payload)
            } else if let Some(existing) = file {
                storage::save(&existing, payload)
            } else {
                Err(std::io::Error::other("文档尚未指定保存路径，请使用另存为"))
            }
        });
        c.spawn_in(w, async move |this, c| {
            let result = worker.await;
            let _ = this.update_in(c, |s, w, c| {
                let Some(index) = s.tabs.iter().position(|t| t.id == id) else {
                    return;
                };
                s.tabs[index].saving = false;
                match result {
                    Ok(file) => {
                        if normalized_line_endings {
                            s.tabs[index].writer.update(c, |writer, _| {
                                if writer.editor.document.revision() == snapshot_rev {
                                    let (start, old_end, new_end) = crate::document::changed_span(
                                        writer.editor.document.source(),
                                        &file.source,
                                    );
                                    writer.editor.cancel_composition();
                                    let _ = writer
                                        .editor
                                        .document
                                        .replace(start..old_end, &file.source[start..new_end]);
                                    writer.editor.reproject();
                                    writer.sync_line_endings_from_source();
                                }
                            });
                        }
                        s.tabs[index].saved = file.source.clone();
                        s.tabs[index].name = file.path.file_name().unwrap_or_default()
                            .to_string_lossy().into_owned();
                        s.tabs[index].file = Some(file);
                        s.tabs[index].path = s.tabs[index].file.as_ref().map(|f|f.path.clone());
                        let base=s.tabs[index].path.as_ref().and_then(|p|p.parent().map(PathBuf::from));
                        s.tabs[index].writer.update(c,|writer,_|writer.base_dir=base);
                        s.tabs[index].recovered=false;s.tabs[index].conflict=false;
                        if let Some(path)=s.tabs[index].path.clone(){s.remember(&path, c);}
                        s.session_changed();
                        if let Some(all) = close {
                            if !s.tabs[index].dirty(c) {
                                s.discard_close(index, all, w, c);
                            } else {
                                s.show_panel(Panel::Close { index, window: all }, w, c);
                            }
                        }
                        if s.save_and_exit {s.save_next_and_quit(w,c);}
                    }
                    Err(error) => {s.save_and_exit=false;s.show_panel(
                        Panel::Error(format!("保存没有完成：{error}\n\n修改仍在编辑器中。可返回继续编辑，或另存为新文件。")),
                        w, c,
                    )},
                }
                c.notify();
            });
        }).detach();
    }
    pub(super) fn open_search(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.cancel_input(w, c);
        let Some(entity) = self.active_writer() else {
            return;
        };
        let writer = entity.read(c);
        self.search_options.begin(
            writer.editor.document.source(),
            writer.editor.document.selection().range(),
        );
        self.search_open = true;
        self.find_matches(c);
        self.reveal_match(w, c);
        w.focus(&self.search.focus_handle(c), c);
        c.notify();
    }
    pub(super) fn open_replace(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.open_search(w, c);
        self.replace_open = true;
        c.notify();
    }
    fn find_matches(&mut self, c: &mut Context<Self>) {
        let query = self.search.read(c).value();
        let Some(writer) = self.active_writer() else {
            self.matches.clear();
            self.match_index = 0;
            return;
        };
        let prose_mode = writer.read(c).is_prose_mode();
        let outcome = if prose_mode {
            writer
                .read(c)
                .prose
                .find_visual_matches(&self.search_options, query.as_str())
        } else {
            let source = writer.read(c).editor.document.source();
            self.search_options.reconcile(source);
            self.search_options.matches(source, query.as_str())
        };
        match outcome {
            Ok(matches) => {
                self.matches = matches;
                self.search_error = None;
            }
            Err(error) => {
                self.matches.clear();
                self.search_error = Some(error);
            }
        }
        self.match_index = self.match_index.min(self.matches.len().saturating_sub(1));
        c.notify();
    }
    fn reveal_match(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if let Some(range) = self.matches.get(self.match_index).cloned()
            && let Some(writer) = self.active_writer()
        {
            writer.update(c, |writer, c| {
                if writer.is_prose_mode() {
                    writer.prose.set_text_selection(range.start, range.end);
                    writer.caret_placed = true;
                    writer.reveal = true;
                    c.notify();
                } else {
                    writer.select_source(range, w, c);
                }
            });
        }
    }
    pub(super) fn next_match(&mut self, forward: bool, w: &mut Window, c: &mut Context<Self>) {
        if self.matches.is_empty() {
            return;
        }
        self.match_index = if forward {
            (self.match_index + 1) % self.matches.len()
        } else {
            (self.match_index + self.matches.len() - 1) % self.matches.len()
        };
        self.reveal_match(w, c);
        c.notify();
    }
    pub(super) fn replace_match(&mut self, all: bool, w: &mut Window, c: &mut Context<Self>) {
        let Some(entity) = self.active_writer() else {
            return;
        };
        if self.matches.is_empty() || entity.read(c).read_only {
            return;
        }
        let replacement = self.replace.read(c).value().to_string();
        if entity.read(c).is_prose_mode() {
            let targets: Vec<std::ops::Range<usize>> = if all {
                self.matches.clone()
            } else if let Some(r) = self.matches.get(self.match_index).cloned() {
                vec![r]
            } else {
                return;
            };
            entity.update(c, |writer, c| {
                if writer.prose.replace_visual_matches(&targets, &replacement) {
                    writer.after_prose_edit(w, c);
                }
            });
            self.find_matches(c);
            return;
        }
        let result = self.search_options.replacement(
            entity.read(c).editor.document.source(),
            self.search.read(c).value().as_str(),
            &replacement,
            (!all).then_some(self.match_index),
        );
        let (range, replacement) = match result {
            Ok(Some(edit)) => edit,
            Ok(None) => return,
            Err(error) => {
                self.search_error = Some(error);
                c.notify();
                return;
            }
        };
        entity.update(c, |writer, c| {
            writer.editor.cancel_composition();
            let _ = writer.editor.document.replace(range, &replacement);
            writer.editor.reproject();
            writer.select_source(writer.editor.document.selection().range(), w, c);
        });
        self.find_matches(c);
    }
    pub(super) fn toggle_search_option(
        &mut self,
        index: usize,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        match index {
            0 => self.search_options.case = !self.search_options.case,
            1 => self.search_options.words = !self.search_options.words,
            2 => self.search_options.regex = !self.search_options.regex,
            _ => self.search_options.scoped = !self.search_options.scoped,
        }
        self.find_matches(c);
        self.reveal_match(w, c);
    }
    pub(super) fn open_link(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(entity) = self.active_writer() else {
            return;
        };
        if entity.read(c).read_only {
            return;
        }
        self.cancel_input(w, c);
        let writer = entity.read(c);
        let (range, label, url, existing) = if writer.is_prose_mode() {
            let sel = writer.prose.selection();
            let range = sel.from()..sel.to();
            let label = writer.prose.selected_text();
            let url = writer.prose.active_link_href().unwrap_or_default();
            let existing = !url.is_empty();
            (range, label, url, existing)
        } else {
            let selection = writer.editor.document.selection();
            let mut range = selection.range();
            let mut label = writer.editor.document.source()[range.clone()].to_owned();
            let mut url = String::new();
            let mut existing = false;
            if let Some(link) = writer.editor.projection().syntax.inlines.iter().find(|i| {
                i.style.link.is_some() && i.full.start <= range.start && range.end <= i.full.end
            }) {
                range = link.full.clone();
                label = writer.editor.document.source()[link.body.clone()].to_owned();
                url = link.style.link.clone().unwrap_or_default();
                existing = true;
            }
            (range, label, url, existing)
        };
        let Some(tab_id) = self.active_tab().map(|t| t.id) else {
            return;
        };
        let panel = Panel::Link {
            tab: tab_id,
            revision: writer.editor.document.revision(),
            range,
            existing,
        };
        self.entry_label.update(c, |s, c| s.set_value(label, w, c));
        self.entry_value.update(c, |s, c| s.set_value(url, w, c));
        self.entry_error = None;
        self.show_panel(panel, w, c);
        w.focus(&self.entry_value.focus_handle(c), c);
    }
    pub(super) fn open_code(&mut self, index: usize, w: &mut Window, c: &mut Context<Self>) {
        let Some(entity) = self.active_writer() else {
            return;
        };
        let writer = entity.read(c);
        if writer.read_only {
            return;
        }
        let value = if writer.is_prose_mode() {
            let Some(lang) = writer.prose.code_language_at(index) else {
                return;
            };
            lang
        } else {
            let Some(code) = writer.editor.projection().syntax.codes.get(index) else {
                return;
            };
            code.language.clone()
        };
        let Some(tab_id) = self.active_tab().map(|t| t.id) else {
            return;
        };
        let panel = Panel::Code {
            tab: tab_id,
            revision: writer.editor.document.revision(),
            index,
        };
        self.entry_value.update(c, |s, c| s.set_value(value, w, c));
        self.entry_error = None;
        self.show_panel(panel, w, c);
        w.focus(&self.entry_value.focus_handle(c), c);
    }
    pub(super) fn apply_entry(&mut self, remove: bool, w: &mut Window, c: &mut Context<Self>) {
        let Some(panel) = self.panel.clone() else {
            return;
        };
        let label = self.entry_label.read(c).value().to_string();
        let value = self.entry_value.read(c).value().trim().to_string();
        self.entry_label_invalid = matches!(panel, Panel::Link { .. })
            && (label.trim().is_empty() || label.contains(['\n', '\r']) || label.len() > 4096);
        let (tab, revision) = match &panel {
            Panel::Link { tab, revision, .. } | Panel::Code { tab, revision, .. } => {
                (*tab, *revision)
            }
            _ => return,
        };
        let Some(entity) = self.active_writer() else {
            return;
        };
        if self.active_tab().is_none_or(|t| t.id != tab)
            || entity.read(c).editor.document.revision() != revision
        {
            self.entry_error = Some("文档已改变，请重新打开编辑面板".into());
            c.notify();
            return;
        }
        let result = entity.update(c, |writer, c| {
            let is_prose = writer.is_prose_mode();
            match panel {
                Panel::Code { index, .. } => {
                    if is_prose {
                        let lang = value.trim();
                        let valid = lang.len() <= 64
                            && lang.chars().all(|ch| {
                                ch.is_ascii_alphanumeric()
                                    || matches!(ch, '-' | '_' | '+' | '.' | '#')
                            });
                        if !valid {
                            return Err("语言名仅支持字母、数字及 - _ + . #".to_owned());
                        }
                        writer.prose.set_code_language(index, lang);
                        writer.after_prose_edit(w, c);
                        return Ok(());
                    } else {
                        writer.editor.code_language(index, value.trim())?;
                    }
                }
                Panel::Link { range, .. } => {
                    if label.trim().is_empty() || label.contains(['\n', '\r']) || label.len() > 4096
                    {
                        return Err("请输入单行链接文字".to_owned());
                    }
                    let lower = value.to_ascii_lowercase();
                    if !remove
                        && (value.trim().is_empty()
                            || value.contains(['\n', '\r', '\0', '<', '>'])
                            || lower.starts_with("javascript:")
                            || lower.starts_with("data:")
                            || value.len() > 8192)
                    {
                        return Err("请输入有效的网页地址或本地路径".to_owned());
                    }
                    if is_prose {
                        writer.prose.set_text_selection(range.start, range.end);
                        if remove {
                            writer
                                .prose
                                .run_command("unsetLink", serde_json::Value::Null);
                        } else {
                            let current_sel = writer.prose.selected_text();
                            if current_sel != label {
                                let start = range.start;
                                writer.prose.insert_text(&label);
                                let end = start + label.encode_utf16().count();
                                writer.prose.set_text_selection(start, end);
                            }
                            writer.prose.run_command(
                                "setLink",
                                serde_json::json!({ "href": value.trim() }),
                            );
                        }
                        writer.after_prose_edit(w, c);
                        return Ok(());
                    }
                    let label = label
                        .replace('\\', "\\\\")
                        .replace('[', "\\[")
                        .replace(']', "\\]");
                    let text = if remove {
                        label.clone()
                    } else {
                        format!("[{label}](<{}>)", value.trim())
                    };
                    let start = range.start + usize::from(!remove);
                    writer
                        .editor
                        .document
                        .replace_and_select(
                            range,
                            &text,
                            crate::document::Selection {
                                anchor: start,
                                head: start + label.len(),
                            },
                        )
                        .map_err(|e| e.to_string())?;
                    writer.editor.reproject();
                }
                _ => return Ok(()),
            }
            writer.changed(w, c);
            Ok(())
        });
        if let Err(error) = result {
            self.entry_error = Some(error);
            c.notify();
        } else {
            self.dismiss(w, c);
        }
    }
    fn apply_loaded_preferences(
        &mut self,
        prefs: Preferences,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.palette = family_index(&prefs.theme);
        self.prose = f32::from(prefs.prose);
        self.column = f32::from(prefs.column);
        self.sidebar_width = f32::from(prefs.sidebar_width.clamp(
            preferences::SIDEBAR_WIDTH_MIN,
            preferences::SIDEBAR_WIDTH_MAX,
        ));
        self.serif = prefs.serif || prefs.prose_font == ProseFont::Serif;
        self.follow_system = prefs.appearance == AppearanceMode::System;
        self.dark = match prefs.appearance {
            AppearanceMode::Light => false,
            AppearanceMode::Dark => true,
            AppearanceMode::System => matches!(
                w.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };
        self.paragraph_focus = prefs.paragraph_focus;
        self.focus_mode = prefs.focus_mode;
        self.typewriter = prefs.typewriter;
        self.toc_pinned = prefs.toc_auto_open;
        self.prefs = prefs;
        let p = self.p();
        p.apply_with_typography(
            Some(w),
            f32::from(self.prefs.ui_scale),
            &self.prefs.ui_font,
            &self.prefs.code_font_family,
            c,
        );
        self.sync_media_inputs_from_prefs(w, c);
        self.sync_ai_inputs_from_prefs(w, c);
        self.sync_writers_preferences(c);
    }
    fn apply_active_palette(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let p = self.p();
        p.apply_with_typography(
            Some(w),
            f32::from(self.prefs.ui_scale),
            &self.prefs.ui_font,
            &self.prefs.code_font_family,
            c,
        );
        for tab in &self.tabs {
            tab.writer.update(c, |writer, c| {
                writer.palette = p;
                c.notify();
            });
        }
        c.notify();
    }
    pub(super) fn sync_writers_preferences(&mut self, c: &mut Context<Self>) {
        let p = self.p();
        let lh = f32::from(self.prefs.line_height_x100) / 100.;
        let code_size = f32::from(self.prefs.code_size);
        let prose_font = self.prefs.prose_font;
        let prose_font_family = self.prefs.prose_font_family.clone();
        let code_font_family = self.prefs.code_font_family.clone();
        let reading_ribbon = self.prefs.reading_ribbon;
        let auto_pairs = self.prefs.auto_pairs;
        let tab_size = self.prefs.tab_size;
        let load_remote_images = self.prefs.media.load_remote_images;
        let ai_enabled = self.prefs.ai.enabled;
        for tab in &self.tabs {
            tab.writer.update(c, |writer, c| {
                writer.palette = p;
                writer.prose_size = self.prose;
                writer.line_height_ratio = lh;
                writer.code_size = code_size;
                writer.ai_enabled = ai_enabled;
                writer.column = self.column;
                writer.serif = self.serif;
                writer.prose_font = prose_font;
                writer.prose_font_family = prose_font_family.clone();
                writer.code_font_family = code_font_family.clone();
                writer.reading_ribbon = reading_ribbon;
                writer.auto_pairs = auto_pairs;
                writer.tab_size = tab_size;
                writer.paragraph_focus = self.paragraph_focus;
                writer.typewriter = self.typewriter;
                writer.load_remote_images = load_remote_images;
                c.notify();
            });
        }
    }
    pub fn set_palette(&mut self, index: usize, w: &mut Window, c: &mut Context<Self>) {
        let families = all_theme_families();
        self.palette = index.min(families.len().saturating_sub(1));
        self.prefs.theme = families[self.palette].id.into();
        self.apply_active_palette(w, c);
        self.persist_preferences(c);
    }
    pub fn set_appearance(&mut self, mode: AppearanceMode, w: &mut Window, c: &mut Context<Self>) {
        self.prefs.appearance = mode;
        self.prefs.system = mode == AppearanceMode::System;
        self.follow_system = self.prefs.system;
        self.dark = match mode {
            AppearanceMode::Light => false,
            AppearanceMode::Dark => true,
            AppearanceMode::System => matches!(
                w.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };
        self.apply_active_palette(w, c);
        self.persist_preferences(c);
    }
    pub(super) fn set_ui_scale(&mut self, scale: u8, w: &mut Window, c: &mut Context<Self>) {
        self.prefs.ui_scale = scale.clamp(12, 14);
        self.p().apply_with_typography(
            Some(w),
            f32::from(self.prefs.ui_scale),
            &self.prefs.ui_font,
            &self.prefs.code_font_family,
            c,
        );
        c.notify();
        self.persist_preferences(c);
    }
    pub(super) fn toggle_font_picker(
        &mut self,
        target: FontPickerTarget,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.font_picker == Some(target) {
            self.font_picker = None;
        } else {
            self.font_picker = Some(target);
            self.font_picker_highlight = 0;
            self.font_picker_scroll.set_offset(point(px(0.), px(0.)));
            self.font_search.update(c, |input, c| {
                input.set_value("", w, c);
            });
            w.focus(&self.font_search.focus_handle(c), c);
        }
        c.notify();
    }
    pub(super) fn step_font_picker(&mut self, delta: isize, c: &mut Context<Self>) {
        let Some(target) = self.font_picker else {
            return;
        };
        let count = self.font_picker_option_count(target, c);
        if count == 0 {
            return;
        }
        let next = if delta < 0 {
            if self.font_picker_highlight == 0 {
                count - 1
            } else {
                self.font_picker_highlight - 1
            }
        } else {
            (self.font_picker_highlight + 1) % count
        };
        self.font_picker_highlight = next;
        // Gently keep highlighted row visible inside the popover list
        let est_y = (next as f32) * 33.0;
        let cur = f32::from(-self.font_picker_scroll.offset().y).max(0.0);
        if est_y < cur {
            self.font_picker_scroll
                .set_offset(point(px(0.), px(-est_y)));
        } else if est_y + 40.0 > cur + 220.0 {
            self.font_picker_scroll
                .set_offset(point(px(0.), px(-(est_y + 40.0 - 220.0))));
        }
        c.notify();
    }
    pub(super) fn set_ui_font(&mut self, family: String, w: &mut Window, c: &mut Context<Self>) {
        self.prefs.ui_font = family;
        self.font_picker = None;
        self.p().apply_with_typography(
            Some(w),
            f32::from(self.prefs.ui_scale),
            &self.prefs.ui_font,
            &self.prefs.code_font_family,
            c,
        );
        c.notify();
        self.persist_preferences(c);
    }
    pub(super) fn set_prose_font_family(
        &mut self,
        preset: ProseFont,
        family: String,
        c: &mut Context<Self>,
    ) {
        self.prefs.prose_font = preset;
        self.prefs.prose_font_family = family;
        self.serif = self.prefs.prose_font_family.is_empty() && preset == ProseFont::Serif;
        self.prefs.serif = self.serif;
        self.font_picker = None;
        self.sync_writers_preferences(c);
        c.notify();
        self.persist_preferences(c);
    }
    pub(super) fn set_code_font_family(
        &mut self,
        family: String,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.prefs.code_font_family = family;
        self.font_picker = None;
        self.p().apply_with_typography(
            Some(w),
            f32::from(self.prefs.ui_scale),
            &self.prefs.ui_font,
            &self.prefs.code_font_family,
            c,
        );
        self.sync_writers_preferences(c);
        c.notify();
        self.persist_preferences(c);
    }
    pub(super) fn set_language(&mut self, lang: UiLanguage, c: &mut Context<Self>) {
        self.prefs.language = lang;
        c.notify();
        self.persist_preferences(c);
    }
    pub(super) fn set_line_height(&mut self, lh_x100: u16, c: &mut Context<Self>) {
        self.prefs.line_height_x100 = lh_x100;
        self.sync_writers_preferences(c);
        c.notify();
        self.persist_preferences(c);
    }
    pub(super) fn resize_code(&mut self, delta: i8, c: &mut Context<Self>) {
        let next = (i16::from(self.prefs.code_size) + i16::from(delta)).clamp(12, 18) as u8;
        self.prefs.code_size = next;
        self.sync_writers_preferences(c);
        c.notify();
        self.persist_preferences(c);
    }
    pub(super) fn toggle_open_in_preview(&mut self, c: &mut Context<Self>) {
        self.prefs.open_in_preview = !self.prefs.open_in_preview;
        c.notify();
        self.persist_preferences(c);
    }
    pub(super) fn toggle_reading_ribbon(&mut self, c: &mut Context<Self>) {
        self.prefs.reading_ribbon = !self.prefs.reading_ribbon;
        self.sync_writers_preferences(c);
        c.notify();
        self.persist_preferences(c);
    }
    pub(super) fn toggle_toc_auto_open(&mut self, c: &mut Context<Self>) {
        self.prefs.toc_auto_open = !self.prefs.toc_auto_open;
        self.toc_pinned = self.prefs.toc_auto_open;
        c.notify();
        self.persist_preferences(c);
    }
    pub(super) fn toggle_hide_md_ext(&mut self, c: &mut Context<Self>) {
        self.prefs.hide_md_ext = !self.prefs.hide_md_ext;
        c.notify();
        self.persist_preferences(c);
    }
    pub(super) fn toggle_prune_empty_dirs(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.prefs.prune_empty_dirs = !self.prefs.prune_empty_dirs;
        if let Some(dir) = self.folder.clone() {
            self.load_folder_quiet(dir, w, c);
        }
        c.notify();
        self.persist_preferences(c);
    }
    pub(super) fn toggle_auto_quiet_chrome(&mut self, c: &mut Context<Self>) {
        self.prefs.auto_quiet_chrome = !self.prefs.auto_quiet_chrome;
        if !self.prefs.auto_quiet_chrome {
            self.typing_quiet = false;
        }
        c.notify();
        self.persist_preferences(c);
    }
    pub(super) fn toggle_auto_pairs(&mut self, c: &mut Context<Self>) {
        self.prefs.auto_pairs = !self.prefs.auto_pairs;
        self.sync_writers_preferences(c);
        c.notify();
        self.persist_preferences(c);
    }
    pub(super) fn set_tab_size(&mut self, size: u8, c: &mut Context<Self>) {
        self.prefs.tab_size = if size == 4 { 4 } else { 2 };
        self.sync_writers_preferences(c);
        c.notify();
        self.persist_preferences(c);
    }
    pub(super) fn set_line_ending(&mut self, ending: LineEndingPref, c: &mut Context<Self>) {
        self.prefs.line_ending = ending;
        c.notify();
        self.persist_preferences(c);
    }
    pub(super) fn reset_preferences(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let defaults = Preferences::default();
        self.apply_loaded_preferences(defaults, w, c);
        if let Some(dir) = self.folder.clone() {
            self.load_folder_quiet(dir, w, c);
        }
        self.notice = Some(if self.prefs.language == UiLanguage::En {
            "Settings restored to defaults".into()
        } else {
            "已恢复为默认设置".into()
        });
        c.notify();
        self.persist_preferences(c);
    }
    pub(super) fn visible_folder_file_indices(&self, cx: &App) -> Vec<usize> {
        let query = self.folder_filter.read(cx).value().trim().to_lowercase();
        let mut out = Vec::new();
        for (index, file) in self.files.iter().enumerate() {
            if !query.is_empty() {
                let rel = self
                    .folder
                    .as_ref()
                    .and_then(|root| file.path.strip_prefix(root).ok())
                    .unwrap_or(&file.path);
                if !rel.to_string_lossy().to_lowercase().contains(&query) {
                    continue;
                }
            }
            if query.is_empty()
                && self
                    .collapsed
                    .iter()
                    .any(|dir| dir != &file.path && file.path.starts_with(dir))
            {
                continue;
            }
            out.push(index);
        }
        out
    }

    pub(super) fn handle_file_tree_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let visible = self.visible_folder_file_indices(c);
        if visible.is_empty() {
            return;
        }
        let key = event.keystroke.key.as_str();
        match key {
            "down" => {
                let next = match self.file_tree_cursor {
                    Some(cur) => (cur + 1).min(visible.len() - 1),
                    None => 0,
                };
                self.file_tree_cursor = Some(next);
                c.stop_propagation();
                c.notify();
            }
            "up" => {
                let next = match self.file_tree_cursor {
                    Some(cur) => cur.saturating_sub(1),
                    None => visible.len() - 1,
                };
                self.file_tree_cursor = Some(next);
                c.stop_propagation();
                c.notify();
            }
            "right" => {
                if let Some(pos) = self.file_tree_cursor
                    && let Some(&file_idx) = visible.get(pos)
                    && let Some(file) = self.files.get(file_idx)
                    && file.directory
                    && self.collapsed.remove(&file.path)
                {
                    c.stop_propagation();
                    c.notify();
                }
            }
            "left" => {
                if let Some(pos) = self.file_tree_cursor
                    && let Some(&file_idx) = visible.get(pos)
                    && let Some(file) = self.files.get(file_idx)
                    && file.directory
                    && self.collapsed.insert(file.path.clone())
                {
                    c.stop_propagation();
                    c.notify();
                }
            }
            "enter" | "space" => {
                if let Some(pos) = self.file_tree_cursor
                    && let Some(&file_idx) = visible.get(pos)
                    && let Some(file) = self.files.get(file_idx).cloned()
                {
                    c.stop_propagation();
                    if file.directory {
                        if !self.collapsed.remove(&file.path) {
                            self.collapsed.insert(file.path);
                        }
                        c.notify();
                    } else {
                        let keep_write = self.active_writer().is_some_and(|w| !w.read(c).read_only);
                        self.open_path_with_mode(file.path, !keep_write, w, c);
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn resize_prose(&mut self, delta: f32, c: &mut Context<Self>) {
        self.prose = (self.prose + delta).clamp(14., 24.);
        for t in &self.tabs {
            t.writer.update(c, |w, c| {
                w.prose_size = self.prose;
                c.notify();
            });
        }
        c.notify();
        self.persist_preferences(c);
    }
    pub(super) fn reset_prose_size(&mut self, c: &mut Context<Self>) {
        self.prose = 16.0;
        for t in &self.tabs {
            t.writer.update(c, |w, c| {
                w.prose_size = self.prose;
                c.notify();
            });
        }
        c.notify();
        self.persist_preferences(c);
    }
    pub(super) fn set_column(&mut self, column: f32, c: &mut Context<Self>) {
        self.column = column;
        for t in &self.tabs {
            t.writer.update(c, |w, c| {
                w.column = column;
                c.notify();
            });
        }
        c.notify();
        self.persist_preferences(c);
    }
    pub(super) fn finish_sidebar_resize(&mut self, c: &mut Context<Self>) {
        if !self.sidebar_resizing {
            return;
        }
        self.sidebar_resizing = false;
        self.sidebar_resize_anchor = None;
        let rounded = self.sidebar_width.round().clamp(
            f32::from(preferences::SIDEBAR_WIDTH_MIN),
            f32::from(preferences::SIDEBAR_WIDTH_MAX),
        ) as u16;
        self.sidebar_width = f32::from(rounded);
        if self.prefs.sidebar_width != rounded {
            self.prefs.sidebar_width = rounded;
            self.persist_preferences(c);
        }
        c.notify();
    }
    pub(super) fn set_mode(
        &mut self,
        source: bool,
        read_only: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.typing_quiet = false;
        self.panel = None;
        let Some(writer) = self.active_writer() else {
            c.notify();
            return;
        };
        let load_err = writer.update(c, |writer, c| {
            writer.mode(source, read_only, w, c);
            if !source {
                writer.prose.load_error().map(str::to_owned)
            } else {
                None
            }
        });
        if let Some(err) = load_err {
            self.notice = Some(format!(
                "当前文档暂不支持可视化解析，已保持源码模式（{err}）"
            ));
        }
        c.notify();
    }
    pub(super) fn set_autosave(&mut self, on: bool, c: &mut Context<Self>) {
        self.prefs.autosave = on;
        c.notify();
        self.persist_preferences(c);
    }
    pub(super) fn toggle_paragraph_focus(&mut self, c: &mut Context<Self>) {
        self.paragraph_focus = !self.paragraph_focus;
        for tab in &self.tabs {
            tab.writer.update(c, |writer, c| {
                writer.paragraph_focus = self.paragraph_focus;
                c.notify();
            });
        }
        c.notify();
        self.persist_preferences(c);
    }
    pub(super) fn toggle_typewriter(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.typewriter = !self.typewriter;
        for tab in &self.tabs {
            tab.writer.update(c, |writer, c| {
                writer.typewriter = self.typewriter;
                writer.changed(w, c);
            });
        }
        c.notify();
        self.persist_preferences(c);
    }
    pub(super) fn open_command_palette(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.cancel_input(w, c);
        self.command_query
            .update(c, |input, c| input.set_value("", w, c));
        self.panel_highlight = Some(0);
        self.command_scroll.set_offset(point(px(0.), px(0.)));
        self.panel = Some(Panel::CommandPalette);
        w.focus(&self.command_query.focus_handle(c), c);
        c.notify();
    }
    pub(super) fn open_new_file(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.folder.is_none() {
            self.new_document(w, c);
            return;
        }
        self.cancel_input(w, c);
        self.entry_error = None;
        self.new_file_name
            .update(c, |input, c| input.set_value("", w, c));
        self.panel = Some(Panel::NewFile);
        w.focus(&self.new_file_name.focus_handle(c), c);
        c.notify();
    }
    pub(super) fn open_sidebar_menu(
        &mut self,
        path: PathBuf,
        directory: bool,
        pos: Point<Pixels>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.cancel_input(w, c);
        self.panel_anchor = pos;
        self.panel_epoch = self.panel_epoch.wrapping_add(1);
        self.panel_highlight = None;
        self.panel = Some(Panel::SidebarFile { path, directory });
        w.focus(&self.panel_focus, c);
        c.notify();
    }
    pub(super) fn open_new_folder(
        &mut self,
        parent: PathBuf,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.entry_error = None;
        self.new_file_name
            .update(c, |input, c| input.set_value("", w, c));
        self.panel = Some(Panel::NewFolder(parent));
        w.focus(&self.new_file_name.focus_handle(c), c);
        c.notify();
    }
    pub(super) fn confirm_new_folder(
        &mut self,
        parent: PathBuf,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let raw = self.new_file_name.read(c).value().trim().to_owned();
        if raw.is_empty()
            || raw == "."
            || raw == ".."
            || raw.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        {
            self.entry_error = Some("请输入合法的文件夹名称".into());
            c.notify();
            return;
        }
        let target = parent.join(&raw);
        if target.exists() {
            self.entry_error = Some("目标文件夹已存在".into());
            c.notify();
            return;
        }
        match std::fs::create_dir(&target) {
            Ok(()) => {
                self.collapsed.remove(&parent);
                self.panel = None;
                self.entry_error = None;
                self.notice = Some(format!("已创建文件夹：{raw}"));
                if let Some(root) = self.folder.clone() {
                    self.load_folder(root, w, c);
                }
                self.focus_writer(w, c);
            }
            Err(err) => {
                self.entry_error = Some(format!("创建文件夹失败：{err}"));
                c.notify();
            }
        }
    }
    pub(super) fn open_rename_file(
        &mut self,
        path: PathBuf,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let current = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        self.entry_error = None;
        self.new_file_name
            .update(c, |input, c| input.set_value(&current, w, c));
        self.panel = Some(Panel::RenameFile(path));
        w.focus(&self.new_file_name.focus_handle(c), c);
        c.notify();
    }
    pub(super) fn confirm_rename_file(
        &mut self,
        old_path: PathBuf,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let raw = self.new_file_name.read(c).value().trim().to_owned();
        if raw.is_empty() || raw.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
            self.entry_error = Some("请输入合法名称（不含路径分隔符或特殊字符）".into());
            c.notify();
            return;
        }
        let Some(parent) = old_path.parent() else {
            return;
        };
        let new_path = parent.join(&raw);
        if new_path == old_path {
            self.dismiss(w, c);
            return;
        }
        let old_c = old_path.clone();
        let new_c = new_path.clone();
        let worker = c.background_executor().spawn(async move {
            if new_c.try_exists()? {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    "目标位置已存在同名文件或文件夹",
                ));
            }
            if old_c.is_file() {
                match std::fs::hard_link(&old_c, &new_c) {
                    Ok(()) => return std::fs::remove_file(&old_c),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::AlreadyExists,
                            "目标位置已存在同名文件或文件夹",
                        ));
                    }
                    Err(_) => {
                        // Cross-device or filesystem without hard links: re-check then rename.
                        if new_c.try_exists()? {
                            return Err(std::io::Error::new(
                                std::io::ErrorKind::AlreadyExists,
                                "目标位置已存在同名文件或文件夹",
                            ));
                        }
                    }
                }
            }
            std::fs::rename(&old_c, &new_c)
        });
        c.spawn_in(w, async move |this, c| {
            let result = worker.await;
            let _ = this.update_in(c, |s, w, c| match result {
                Ok(()) => {
                    let old_key = super::recent_path_key(&old_path.to_string_lossy());
                    for tab in &mut s.tabs {
                        if tab.path.as_ref().is_some_and(|p| {
                            super::recent_path_key(&p.to_string_lossy()) == old_key
                        }) {
                            tab.path = Some(new_path.clone());
                            tab.name = raw.clone();
                            if let Some(f) = &mut tab.file {
                                f.path = new_path.clone();
                            }
                            let base = new_path.parent().map(PathBuf::from);
                            tab.writer.update(c, |wr, _| wr.base_dir = base);
                        }
                    }
                    s.panel = None;
                    s.entry_error = None;
                    s.notice = Some(format!("已重命名为：{raw}"));
                    if let Some(dir) = s.folder.clone() {
                        s.load_folder_quiet(dir, w, c);
                    }
                    s.session_changed();
                    c.notify();
                }
                Err(error) => {
                    s.entry_error = Some(format!("重命名失败：{error}"));
                    c.notify();
                }
            });
        })
        .detach();
    }
    pub(super) fn open_custom_themes_folder(&mut self, cx: &mut Context<Self>) {
        if self.ephemeral {
            self.notice = Some("预览模式下不访问本地主题目录".into());
            cx.notify();
            return;
        }
        let Some(dir) = crate::preferences::themes_dir() else {
            self.notice = Some("无法定位本地配置目录".into());
            cx.notify();
            return;
        };
        if let Err(err) = std::fs::create_dir_all(&dir) {
            self.notice = Some(format!("无法创建主题目录：{err}"));
            cx.notify();
            return;
        }
        let sample = dir.join("nord-paper.toml.example");
        if !sample.exists() {
            let template = r##"# Rename this file to `nord-paper.toml` and restart MarkVerse to load it.
id = "nord-paper"
name = "北欧纸"
name_en = "Nord Paper"

[light]
paper = "#f7f9fc"
rail = "#ecf0f6"
ink = "#2e3440"
accent = "#5e81ac"

[dark]
paper = "#2e3440"
rail = "#252a34"
ink = "#eceff4"
accent = "#88c0d0"
"##;
            let _ = std::fs::write(&sample, template);
        }
        self.reveal_in_file_manager(&dir);
    }

    pub(super) fn reveal_in_file_manager(&self, path: &std::path::Path) {
        #[cfg(target_os = "windows")]
        {
            let _ = std::process::Command::new("explorer")
                .arg(format!("/select,{}", path.display()))
                .spawn();
        }
        #[cfg(target_os = "macos")]
        {
            let _ = std::process::Command::new("open")
                .args(["-R", &path.to_string_lossy()])
                .spawn();
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            let target = if path.is_dir() {
                path
            } else {
                path.parent().unwrap_or(path)
            };
            let _ = std::process::Command::new("xdg-open").arg(target).spawn();
        }
    }
    pub(super) fn confirm_delete_file(
        &mut self,
        path: PathBuf,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let target = path.clone();
        let worker = c
            .background_executor()
            .spawn(async move { std::fs::remove_file(&target) });
        c.spawn_in(w, async move |this, c| {
            let result = worker.await;
            let _ = this.update_in(c, |s, w, c| match result {
                Ok(()) => {
                    let del_key = super::recent_path_key(&path.to_string_lossy());
                    if let Some(idx) = s.tabs.iter().position(|t| {
                        t.path.as_ref().is_some_and(|p| {
                            super::recent_path_key(&p.to_string_lossy()) == del_key
                        })
                    }) {
                        s.discard_close(idx, false, w, c);
                    }
                    s.panel = None;
                    s.notice = Some(format!(
                        "已删除：{}",
                        path.file_name().unwrap_or_default().to_string_lossy()
                    ));
                    if let Some(dir) = s.folder.clone() {
                        s.load_folder_quiet(dir, w, c);
                    }
                    c.notify();
                }
                Err(error) => {
                    s.show_panel(Panel::Error(format!("删除文件失败：{error}")), w, c);
                }
            });
        })
        .detach();
    }
    pub(super) fn create_folder_file(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let raw = self.new_file_name.read(c).value().trim().to_owned();
        if raw.is_empty() || raw.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
            self.entry_error = Some("请输入合法的文件名（不含路径分隔符或特殊字符）".into());
            c.notify();
            return;
        }
        let filename = if raw.ends_with(".md") || raw.ends_with(".markdown") {
            raw
        } else {
            format!("{raw}.md")
        };
        let target = folder.join(&filename);
        let title = filename
            .trim_end_matches(".markdown")
            .trim_end_matches(".md")
            .to_owned();
        let initial: Arc<str> = Arc::from(format!("# {title}\n\n"));
        let worker = c
            .background_executor()
            .spawn(async move { storage::create(&target, initial) });
        c.spawn_in(w, async move |this, c| {
            let result = worker.await;
            let _ = this.update_in(c, |s, w, c| match result {
                Ok(snapshot) => {
                    s.panel = None;
                    s.entry_error = None;
                    let name = snapshot
                        .path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    let source = snapshot.source.to_string();
                    s.remember(&snapshot.path, c);
                    s.add_tab(name, source, Some(snapshot), w, c);
                    if let Some(dir) = s.folder.clone() {
                        s.load_folder(dir, w, c);
                    }
                }
                Err(error) => {
                    s.entry_error = Some(format!("无法创建文件：{error}"));
                    c.notify();
                }
            });
        })
        .detach();
    }
    pub(super) fn open_link_target(&mut self, target: &str, w: &mut Window, c: &mut Context<Self>) {
        let trimmed = target.trim();
        if trimmed.is_empty() {
            return;
        }
        // 0. Same-document footnote jump (`^id` from `[^id]`)
        if let Some(fn_id) = trimmed.strip_prefix('^') {
            if let Some(writer) = self.active_writer()
                && let Some(pos) = writer.read(c).prose.find_footnote_definition(fn_id)
            {
                writer.update(c, |writer, c| writer.jump_to_heading(pos, w, c));
                self.focus_writer(w, c);
            } else {
                self.notice = Some(format!("未找到脚注定义 [^{fn_id}]"));
                c.notify();
            }
            return;
        }
        // 1. Same-document heading jump (`#Heading` or `[[#Heading]]`)
        if let Some(heading_query) = trimmed.strip_prefix('#') {
            let needle = heading_query.trim().to_lowercase();
            let hit = self.active_writer().and_then(|writer| {
                writer
                    .read(c)
                    .prose
                    .headings()
                    .into_iter()
                    .find(|(_, _, text)| {
                        let lower = text.trim().to_lowercase();
                        lower == needle || lower.replace(' ', "-") == needle
                    })
                    .map(|(pos, _, _)| pos)
            });
            if let Some(pos) = hit
                && let Some(writer) = self.active_writer()
            {
                writer.update(c, |writer, c| writer.jump_to_heading(pos, w, c));
                self.focus_writer(w, c);
            } else {
                self.notice = Some(format!("当前文档未找到标题「{heading_query}」"));
                c.notify();
            }
            return;
        }
        // 2. Local Markdown file or Obsidian `[[page]]` / `[[page#heading]]`
        let file_part = trimmed.split('#').next().unwrap_or(trimmed).trim();
        let file_part = file_part.split('?').next().unwrap_or(file_part).trim();
        if file_part.is_empty() {
            return;
        }
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(base_dir) = self
            .active_tab()
            .and_then(|tab| tab.path.as_ref())
            .and_then(|p| p.parent())
        {
            candidates.push(base_dir.join(file_part));
            if !file_part.ends_with(".md") && !file_part.ends_with(".markdown") {
                candidates.push(base_dir.join(format!("{file_part}.md")));
            }
        }
        if let Some(folder) = &self.folder {
            candidates.push(folder.join(file_part));
            if !file_part.ends_with(".md") && !file_part.ends_with(".markdown") {
                candidates.push(folder.join(format!("{file_part}.md")));
            }
        }
        let mut resolved = candidates.into_iter().find(|p| p.is_file());
        if resolved.is_none() {
            let want_lower = file_part
                .trim_end_matches(".md")
                .trim_end_matches(".markdown")
                .to_lowercase();
            resolved = self
                .files
                .iter()
                .filter(|e| !e.directory)
                .find(|e| {
                    let stem = e
                        .path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_lowercase();
                    let rel = self
                        .folder
                        .as_ref()
                        .and_then(|root| e.path.strip_prefix(root).ok())
                        .map(|p| p.to_string_lossy().replace('\\', "/").to_lowercase())
                        .unwrap_or_else(|| e.name.to_lowercase());
                    stem == want_lower || rel == want_lower || rel == format!("{want_lower}.md")
                })
                .map(|e| e.path.clone());
        }
        if let Some(path) = resolved {
            let keep_preview = self
                .active_writer()
                .map_or(self.prefs.open_in_preview, |w| w.read(c).read_only);
            self.open_path_with_mode(path, keep_preview, w, c);
        } else {
            self.notice = Some(format!("未找到目标文档：{file_part}"));
            c.notify();
        }
    }
    pub(super) fn export_pdf(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.ephemeral {
            self.notice = Some("预览模式下不导出本地 PDF".into());
            self.dismiss(w, c);
            return;
        }
        let p = self.p();
        let Some(tab) = self.active_tab() else {
            self.dismiss(w, c);
            return;
        };
        let title = tab.name.clone();
        let source = tab.writer.read(c).editor.document.source().to_owned();
        let base_dir = tab
            .path
            .as_ref()
            .and_then(|p| p.parent())
            .map(PathBuf::from);
        let mut html = crate::export::to_html(
            &title,
            &source,
            crate::export::ExportTheme {
                paper: p.paper,
                ink: p.ink,
                muted: p.muted,
                accent: p.accent,
                rail: p.rail,
                edge: p.edge,
                dark: p.dark,
                serif: self.serif,
                column: self.column.round() as u16,
            },
        );
        if let Some(ref dir) = base_dir
            && let Ok(base_url) = url::Url::from_directory_path(dir)
            && let Some(pos) = html.find("<head>")
        {
            let tag = format!("<head>\n<base href=\"{base_url}\">");
            html.replace_range(pos..pos + 6, &tag);
        }
        let default_name = format!("{}.pdf", title.trim_end_matches(".md"));
        let directory = base_dir
            .or_else(|| self.folder.clone())
            .unwrap_or_else(default_user_dir);
        self.dismiss(w, c);
        let receiver = c.prompt_for_new_path(&directory, Some(&default_name));
        c.spawn_in(w, async move |this, c| {
            let Ok(Ok(Some(mut dest))) = receiver.await else {
                return;
            };
            if dest.extension().is_none() {
                dest.set_extension("pdf");
            }
            let _ = this.update_in(c, |s, _w, c| {
                s.notice = Some("正在生成 PDF…".into());
                c.notify();
            });
            let dest_for_worker = dest.clone();
            let result = c
                .background_executor()
                .spawn(async move { render_html_to_pdf(&html, &dest_for_worker) })
                .await;
            let _ = this.update_in(c, |s, w, c| match result {
                Ok(()) => {
                    s.notice = Some(format!(
                        "已导出 PDF：{}",
                        dest.file_name().unwrap_or_default().to_string_lossy()
                    ));
                    c.notify();
                }
                Err(error) => {
                    s.show_panel(Panel::Error(format!("导出 PDF 失败：{error}")), w, c);
                }
            });
        })
        .detach();
    }
    pub(super) fn print_document(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let p = self.p();
        let Some(tab) = self.active_tab() else {
            self.dismiss(w, c);
            return;
        };
        let title = tab.name.clone();
        let source = tab.writer.read(c).editor.document.source().to_owned();
        let mut html = crate::export::to_html(
            &title,
            &source,
            crate::export::ExportTheme {
                paper: p.paper,
                ink: p.ink,
                muted: p.muted,
                accent: p.accent,
                rail: p.rail,
                edge: p.edge,
                dark: p.dark,
                serif: self.serif,
                column: self.column.round() as u16,
            },
        );
        if let Some(dir) = tab.path.as_ref().and_then(|p| p.parent())
            && let Ok(base_url) = url::Url::from_directory_path(dir)
            && let Some(pos) = html.find("<head>")
        {
            let tag = format!("<head>\n<base href=\"{base_url}\">");
            html.replace_range(pos..pos + 6, &tag);
        }
        let print_script = "<script>window.addEventListener('load',function(){setTimeout(function(){window.print();},120);});</script></body>";
        if let Some(pos) = html.rfind("</body>") {
            html.replace_range(pos..pos + 7, print_script);
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let temp_path = std::env::temp_dir().join(format!("markverse-print-{stamp}.html"));
        match std::fs::write(&temp_path, html) {
            Ok(()) => {
                if let Ok(url) = url::Url::from_file_path(&temp_path) {
                    c.open_url(url.as_str());
                    self.dismiss(w, c);
                    self.notice = Some("已在浏览器打开打印预览".into());
                    c.notify();
                } else {
                    self.show_panel(Panel::Error("无法构造本地打印预览地址".into()), w, c);
                }
            }
            Err(error) => {
                self.show_panel(Panel::Error(format!("生成打印预览失败：{error}")), w, c);
            }
        }
    }
    pub(super) fn copy_as_html(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(writer_ent) = self.active_writer() else {
            self.dismiss(w, c);
            return;
        };
        let html = {
            let writer = writer_ent.read(c);
            if writer.is_prose_mode() {
                writer.prose.selected_html()
            } else {
                let source = writer.editor.document.source().to_owned();
                crate::prose_engine::ProseEngine::from_markdown(&source).selected_html()
            }
        };
        c.write_to_clipboard(ClipboardItem::new_string(html));
        self.dismiss(w, c);
        self.notice = Some("已复制为 HTML".into());
        c.notify();
    }
    pub(super) fn export_html(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let p = self.p();
        let Some(tab) = self.active_tab() else {
            self.dismiss(w, c);
            return;
        };
        let title = tab.name.clone();
        let source = tab.writer.read(c).editor.document.source().to_owned();
        let html = crate::export::to_html(
            &title,
            &source,
            crate::export::ExportTheme {
                paper: p.paper,
                rail: p.rail,
                edge: p.edge,
                ink: p.ink,
                muted: p.muted,
                accent: p.accent,
                dark: p.dark,
                serif: self.serif,
                column: self.column as u16,
            },
        );
        if self.ephemeral {
            c.write_to_clipboard(ClipboardItem::new_string(html));
            self.notice = Some("预览模式：已将主题化 HTML 复制到剪贴板".into());
            self.dismiss(w, c);
            return;
        }
        let default_name = format!("{}.html", title.trim_end_matches(".md"));
        let directory = tab
            .path
            .as_ref()
            .and_then(|p| p.parent())
            .map(PathBuf::from)
            .or_else(|| self.folder.clone())
            .unwrap_or_else(default_user_dir);
        self.dismiss(w, c);
        let receiver = c.prompt_for_new_path(&directory, Some(&default_name));
        c.spawn_in(w, async move |this, c| {
            if let Ok(Ok(Some(path))) = receiver.await {
                let worker = c
                    .background_executor()
                    .spawn(async move { storage::create(&path, Arc::from(html)) });
                let result = worker.await;
                let _ = this.update_in(c, |s, w, c| match result {
                    Ok(file) => {
                        s.notice = Some(format!(
                            "已导出 HTML：{}",
                            file.path.file_name().unwrap_or_default().to_string_lossy()
                        ));
                        c.notify();
                    }
                    Err(error) => {
                        s.show_panel(Panel::Error(format!("导出 HTML 失败：{error}")), w, c)
                    }
                });
            }
        })
        .detach();
    }
    fn start_external_file_watcher(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let mut last_notice_seen: Option<(String, std::time::Instant)> = None;
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(2500))
                    .await;
                // Auto-dismiss transient toasts (~2.5s for info/success, ~5s for errors)
                // and run optional idle autosave for named, clean-conflict dirty tabs.
                let _ = this.update_in(cx, |s, w, c| {
                    match s.notice.as_deref() {
                        Some(msg) => {
                            let is_error = msg.contains("失败")
                                || msg.contains("无法")
                                || msg.contains("错误")
                                || msg.contains("异常");
                            let ttl = if is_error {
                                std::time::Duration::from_secs(5)
                            } else {
                                std::time::Duration::from_millis(2400)
                            };
                            match &last_notice_seen {
                                Some((prev, since)) if prev == msg && since.elapsed() >= ttl => {
                                    s.notice = None;
                                    last_notice_seen = None;
                                    c.notify();
                                }
                                Some((prev, _)) if prev == msg => {}
                                _ => {
                                    last_notice_seen =
                                        Some((msg.to_owned(), std::time::Instant::now()));
                                }
                            }
                        }
                        None => {
                            last_notice_seen = None;
                        }
                    }
                    if s.prefs.autosave
                        && s.session_last_change.elapsed() >= std::time::Duration::from_millis(1500)
                    {
                        let to_save: Vec<usize> = s
                            .tabs
                            .iter()
                            .filter(|t| {
                                t.file.is_some()
                                    && !t.saving
                                    && !t.conflict
                                    && !t.recovered
                                    && t.dirty(c)
                            })
                            .map(|t| t.id)
                            .collect();
                        for tab_id in to_save {
                            s.write_document(tab_id, None, None, w, c);
                        }
                    }
                });
                let targets: Vec<(usize, PathBuf, Arc<str>, u64, bool)> =
                    match this.read_with(cx, |s, c| {
                        s.tabs
                            .iter()
                            .filter_map(|t| {
                                if t.saving {
                                    return None;
                                }
                                let file = t.file.as_ref()?;
                                let rev = t.writer.read(c).editor.document.revision();
                                Some((
                                    t.id,
                                    file.path.clone(),
                                    file.source.clone(),
                                    rev,
                                    t.dirty(c),
                                ))
                            })
                            .collect()
                    }) {
                        Ok(v) => v,
                        Err(_) => break,
                    };
                if targets.is_empty() {
                    continue;
                }
                let changed = cx
                    .background_executor()
                    .spawn(async move {
                        let mut updates = Vec::new();
                        for (id, path, last_disk, rev, was_dirty) in targets {
                            if let Ok(fresh) = storage::open(&path)
                                && fresh.source != last_disk
                            {
                                updates.push((id, fresh, last_disk, rev, was_dirty));
                            }
                        }
                        updates
                    })
                    .await;
                if changed.is_empty() {
                    continue;
                }
                let ok = this.update_in(cx, |s, w, c| {
                    for (id, fresh, last_disk, rev, _was_dirty) in changed {
                        let Some(idx) = s.tabs.iter().position(|t| t.id == id) else {
                            continue;
                        };
                        if s.tabs[idx].saving {
                            continue;
                        }
                        // Reject stale disk reads if a save finished while the
                        // watcher worker was reading the previous disk bytes.
                        if !s.tabs[idx]
                            .file
                            .as_ref()
                            .is_some_and(|f| f.source == last_disk)
                        {
                            continue;
                        }
                        let cur_rev = s.tabs[idx].writer.read(c).editor.document.revision();
                        if !s.tabs[idx].dirty(c) && cur_rev == rev {
                            let name = s.tabs[idx].name.clone();
                            s.tabs[idx].writer.update(c, |writer, c| {
                                writer.cancel_composition(w, c);
                                let (start, old_end, new_end) = crate::document::changed_span(
                                    writer.editor.document.source(),
                                    &fresh.source,
                                );
                                let _ = writer
                                    .editor
                                    .document
                                    .replace(start..old_end, &fresh.source[start..new_end]);
                                writer.editor.reproject();
                                writer.replace_prose_from_source();
                                writer.changed(w, c);
                            });
                            s.tabs[idx].saved = fresh.source.clone();
                            s.tabs[idx].file = Some(fresh);
                            s.tabs[idx].conflict = false;
                            s.notice = Some(format!("已自动同步外部修改：{name}"));
                        } else if !s.tabs[idx].conflict {
                            let name = s.tabs[idx].name.clone();
                            s.tabs[idx].conflict = true;
                            s.notice = Some(format!(
                                "「{name}」已在外部修改，右键标签可重新载入或另存为"
                            ));
                        }
                    }
                    c.notify();
                });
                if ok.is_err() {
                    break;
                }
            }
        })
        .detach();
    }
    pub(super) fn open_folder_search(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.cancel_input(w, c);
        self.panel_highlight = Some(0);
        self.command_scroll.set_offset(point(px(0.), px(0.)));
        self.panel = Some(Panel::FolderSearch);
        w.focus(&self.folder_search_query.focus_handle(c), c);
        self.run_folder_search(w, c);
        c.notify();
    }
    pub(super) fn run_folder_search(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let query = self.folder_search_query.read(c).value().trim().to_string();
        self.folder_search_gen = self.folder_search_gen.wrapping_add(1);
        let search_gen = self.folder_search_gen;
        self.panel_highlight = Some(0);
        self.command_scroll.set_offset(point(px(0.), px(0.)));
        if query.is_empty() {
            self.folder_search_results.clear();
            self.folder_search_loading = false;
            c.notify();
            return;
        }
        let files: Vec<PathBuf> = self
            .files
            .iter()
            .filter(|e| !e.directory)
            .map(|e| e.path.clone())
            .collect();
        if files.is_empty() {
            self.folder_search_results.clear();
            self.folder_search_loading = false;
            c.notify();
            return;
        }
        self.folder_search_loading = true;
        c.notify();
        let worker = c
            .background_executor()
            .spawn(async move { crate::search::search_folder(&files, &query, 200) });
        c.spawn_in(w, async move |this, c| {
            let results = worker.await;
            let _ = this.update(c, |s, c| {
                if s.folder_search_gen != search_gen {
                    return;
                }
                s.folder_search_results = results;
                s.folder_search_loading = false;
                s.panel_highlight = (!s.folder_search_results.is_empty()).then_some(0);
                c.notify();
            });
        })
        .detach();
    }
    pub(super) fn open_highlighted_folder_match(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let idx = self.panel_highlight.unwrap_or(0);
        if let Some(hit) = self.folder_search_results.get(idx).cloned() {
            self.open_folder_match(hit, w, c);
        }
    }
    pub(super) fn open_folder_match(
        &mut self,
        hit: crate::search::FolderMatch,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let query = self.folder_search_query.read(c).value().trim().to_string();
        self.panel = None;
        self.open_path(hit.path, w, c);
        if !query.is_empty() {
            self.search
                .update(c, |input, c| input.set_value(&query, w, c));
        }
        c.notify();
    }
    pub(super) fn command_items(&self, cx: &App) -> Vec<CommandItem> {
        let query = self.command_query.read(cx).value().trim().to_lowercase();
        let mut items = Vec::new();
        let mut seen_paths = std::collections::HashSet::new();

        // 1. Open tabs
        for (idx, tab) in self.tabs.iter().enumerate() {
            if let Some(path) = &tab.path {
                seen_paths.insert(super::recent_path_key(&path.to_string_lossy()));
            }
            items.push(CommandItem {
                icon: "file",
                category: "文档",
                title: tab.name.clone(),
                hint: if idx == self.active {
                    "当前"
                } else {
                    "切换"
                }
                .into(),
                is_shortcut: false,
                action: CommandAction::ActivateTab(idx),
            });
        }

        // 1b. Folder files (Quick Open)
        for entry in &self.files {
            if entry.directory {
                continue;
            }
            let key = super::recent_path_key(&entry.path.to_string_lossy());
            if !seen_paths.insert(key) {
                continue;
            }
            let rel_parent = self
                .folder
                .as_ref()
                .and_then(|root| entry.path.strip_prefix(root).ok())
                .and_then(|rel| rel.parent())
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            items.push(CommandItem {
                icon: "file",
                category: "文件",
                title: entry.name.clone(),
                hint: rel_parent,
                is_shortcut: false,
                action: CommandAction::OpenFile(entry.path.clone()),
            });
        }

        // 1c. Recent files (deduplicated)
        for recent in &self.recent {
            let key = super::recent_path_key(recent);
            if !seen_paths.insert(key) {
                continue;
            }
            let path = PathBuf::from(recent);
            let title = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            if title.is_empty() {
                continue;
            }
            items.push(CommandItem {
                icon: "file",
                category: "最近",
                title,
                hint: recent.clone(),
                is_shortcut: false,
                action: CommandAction::OpenFile(path),
            });
        }

        // 2. Active document outline headings
        let is_preview = if let Some(writer) = self.active_writer() {
            let writer_ref = writer.read(cx);
            if writer_ref.uses_prose_canvas() {
                for (pos, level, text) in writer_ref.prose.headings() {
                    let text = text.trim().to_owned();
                    if !text.is_empty() {
                        items.push(CommandItem {
                            icon: match level {
                                1 => "h1",
                                2 => "h2",
                                _ => "h3",
                            },
                            category: "大纲",
                            title: text,
                            hint: format!("H{level}"),
                            is_shortcut: false,
                            action: CommandAction::JumpHeading(pos),
                        });
                    }
                }
            } else {
                let source = writer_ref.editor.document.source();
                for line in writer_ref
                    .editor
                    .projection()
                    .lines()
                    .iter()
                    .filter(|l| l.heading > 0)
                {
                    let text = source
                        .get(line.content.clone())
                        .unwrap_or_default()
                        .trim()
                        .to_owned();
                    if !text.is_empty() {
                        items.push(CommandItem {
                            icon: match line.heading {
                                1 => "h1",
                                2 => "h2",
                                _ => "h3",
                            },
                            category: "大纲",
                            title: text,
                            hint: format!("H{}", line.heading),
                            is_shortcut: false,
                            action: CommandAction::JumpHeading(line.content.start),
                        });
                    }
                }
            }
            writer_ref.read_only
        } else {
            false
        };

        // 3. Core product commands
        let mac = cfg!(target_os = "macos");
        let commands = [
            (
                if is_preview { "edit" } else { "read" },
                if is_preview {
                    "切换到写作模式"
                } else {
                    "切换到预览模式"
                },
                "",
                CommandAction::TogglePreview,
            ),
            (
                "plus",
                "新建文档",
                if mac { "⌘N" } else { "Ctrl+N" },
                CommandAction::NewDoc,
            ),
            (
                "folder",
                "打开文件夹…",
                if mac { "⇧⌘O" } else { "Ctrl+Shift+O" },
                CommandAction::OpenFolder,
            ),
            (
                "search",
                "在文件夹中全局搜索…",
                if mac { "⇧⌘F" } else { "Ctrl+Shift+F" },
                CommandAction::OpenFolderSearch,
            ),
            (
                "focus",
                if self.paragraph_focus {
                    "关闭段落聚焦模式"
                } else {
                    "开启段落聚焦模式"
                },
                "F8",
                CommandAction::ToggleParagraphFocus,
            ),
            (
                "edit",
                if self.typewriter {
                    "关闭打字机居中模式"
                } else {
                    "开启打字机居中模式"
                },
                "F9",
                CommandAction::ToggleTypewriter,
            ),
            ("image", "插入图片…", "/image", CommandAction::InsertImage),
            (
                "table",
                "插入表格",
                "/table",
                CommandAction::InsertBlock(10),
            ),
            ("code", "插入代码块", "```", CommandAction::InsertBlock(7)),
            (
                "divider",
                "插入水平分割线",
                "---",
                CommandAction::InsertBlock(9),
            ),
            ("copy", "复制为 HTML", "", CommandAction::CopyAsHtml),
            ("read", "导出 PDF…", "", CommandAction::ExportPdf),
            ("read", "在浏览器中打印…", "", CommandAction::PrintDocument),
            (
                "read",
                "导出主题化 HTML…",
                if mac { "⇧⌘E" } else { "Ctrl+Shift+E" },
                CommandAction::ExportHtml,
            ),
            (
                "sidebar",
                if self.sidebar {
                    "收起侧边栏"
                } else {
                    "展开侧边栏"
                },
                if mac { "⌘\\" } else { "Ctrl+\\" },
                CommandAction::ToggleSidebar,
            ),
            (
                "sparkles",
                if self.ai_drawer_open {
                    "收起 AI 伴写对话"
                } else {
                    "打开 AI 伴写对话"
                },
                if mac { "⌘J" } else { "Ctrl+J" },
                CommandAction::ToggleAiDrawer,
            ),
            (
                "format",
                if self.show_toolbar {
                    "隐藏格式工具栏"
                } else {
                    "显示格式工具栏"
                },
                "",
                CommandAction::ToggleToolbar,
            ),
            (
                "code",
                "切换 Markdown 源码 / 所见即所得",
                if mac { "⇧⌘M" } else { "Ctrl+Shift+M" },
                CommandAction::ToggleSource,
            ),
            (
                "appearance",
                "打开外观与纸张设置…",
                if mac { "⌘," } else { "Ctrl+," },
                CommandAction::OpenAppearance,
            ),
        ];
        for (ic, title, hint, action) in commands {
            items.push(CommandItem {
                icon: ic,
                category: "命令",
                title: title.into(),
                hint: hint.into(),
                is_shortcut: !hint.is_empty(),
                action,
            });
        }

        // 4. Appearance modes + 8 paired theme families
        for (title, mode) in [
            ("切换浅色外观", AppearanceMode::Light),
            ("切换深色外观", AppearanceMode::Dark),
            ("外观跟随系统", AppearanceMode::System),
        ] {
            items.push(CommandItem {
                icon: "appearance",
                category: "外观",
                title: title.into(),
                hint: if self.prefs.appearance == mode {
                    "当前"
                } else {
                    mode.as_str()
                }
                .into(),
                is_shortcut: false,
                action: CommandAction::SetAppearance(mode),
            });
        }
        for (idx, family) in all_theme_families().iter().enumerate() {
            items.push(CommandItem {
                icon: "appearance",
                category: "主题",
                title: format!("切换配色主题：{}", family.name),
                hint: if idx == self.palette {
                    "当前"
                } else {
                    family.id
                }
                .into(),
                is_shortcut: false,
                action: CommandAction::SetPalette(idx),
            });
        }

        // Support Raycast/VS Code style prefix scopes: `>` commands, `#` headings, `@` documents.
        let (scope, rest) = if let Some(r) = query.strip_prefix('>') {
            (Some("cmd"), r.trim())
        } else if let Some(r) = query.strip_prefix('#') {
            (Some("heading"), r.trim())
        } else if let Some(r) = query.strip_prefix('@') {
            (Some("doc"), r.trim())
        } else {
            (None, query.as_str())
        };
        let scoped: Vec<CommandItem> = match scope {
            Some("cmd") => items
                .into_iter()
                .filter(|i| matches!(i.category, "命令" | "外观" | "主题"))
                .collect(),
            Some("heading") => items.into_iter().filter(|i| i.category == "大纲").collect(),
            Some("doc") => items
                .into_iter()
                .filter(|i| matches!(i.category, "标签" | "文档" | "文件" | "最近"))
                .collect(),
            _ => items,
        };
        if rest.is_empty() {
            scoped
        } else {
            let tokens: Vec<&str> = rest.split_whitespace().collect();
            scoped
                .into_iter()
                .filter(|item| {
                    let hay = format!(
                        "{} {} {}",
                        item.title.to_lowercase(),
                        item.category.to_lowercase(),
                        item.hint.to_lowercase()
                    );
                    tokens.iter().all(|tok| hay.contains(tok))
                })
                .collect()
        }
    }
    pub(super) fn run_highlighted_command(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let items = self.command_items(c);
        let idx = self
            .panel_highlight
            .unwrap_or(0)
            .min(items.len().saturating_sub(1));
        if let Some(item) = items.into_iter().nth(idx) {
            self.run_command(item.action, w, c);
        }
    }
    pub(super) fn run_command(
        &mut self,
        action: CommandAction,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.panel = None;
        match action {
            CommandAction::ActivateTab(idx) => self.activate(idx, w, c),
            CommandAction::OpenFile(path) => self.open_path(path, w, c),
            CommandAction::OpenFolderSearch => self.open_folder_search(w, c),
            CommandAction::JumpHeading(offset) => {
                if let Some(writer) = self.active_writer() {
                    writer.update(c, |writer, c| writer.jump_to_heading(offset, w, c));
                    self.focus_writer(w, c);
                }
            }
            CommandAction::TogglePreview => {
                if let Some(writer) = self.active_writer() {
                    let next_preview = !writer.read(c).read_only;
                    self.set_mode(false, next_preview, w, c);
                }
            }
            CommandAction::NewDoc => self.new_document(w, c),
            CommandAction::OpenFolder => self.prompt_open(true, w, c),
            CommandAction::ToggleParagraphFocus => {
                self.toggle_paragraph_focus(c);
                self.focus_writer(w, c);
            }
            CommandAction::ToggleTypewriter => {
                self.toggle_typewriter(w, c);
                self.focus_writer(w, c);
            }
            CommandAction::InsertImage => self.prompt_insert_image(w, c),
            CommandAction::InsertBlock(idx) => {
                if let Some(writer) = self.active_writer() {
                    writer.update(c, |writer, c| writer.block(idx, w, c));
                    self.focus_writer(w, c);
                }
            }
            CommandAction::CopyAsHtml => self.copy_as_html(w, c),
            CommandAction::ExportPdf => self.export_pdf(w, c),
            CommandAction::PrintDocument => self.print_document(w, c),
            CommandAction::ExportHtml => self.export_html(w, c),
            CommandAction::ToggleSidebar => {
                self.sidebar = !self.sidebar;
                self.focus_writer(w, c);
                c.notify();
            }
            CommandAction::ToggleAiDrawer => self.toggle_ai_drawer(w, c),
            CommandAction::ToggleToolbar => {
                self.show_toolbar = !self.show_toolbar;
                self.focus_writer(w, c);
                c.notify();
            }
            CommandAction::ToggleSource => {
                if let Some(writer) = self.active_writer() {
                    let next = !writer.read(c).editor.source_mode();
                    self.set_mode(next, false, w, c);
                }
            }
            CommandAction::OpenAppearance => self.show_panel(Panel::Appearance, w, c),
            CommandAction::SetPalette(idx) => {
                self.set_palette(idx, w, c);
                self.focus_writer(w, c);
            }
            CommandAction::SetAppearance(mode) => {
                self.set_appearance(mode, w, c);
                self.focus_writer(w, c);
            }
        }
    }
}

#[derive(Clone)]
pub(super) struct CommandItem {
    pub icon: &'static str,
    pub category: &'static str,
    pub title: String,
    pub hint: String,
    pub is_shortcut: bool,
    pub action: CommandAction,
}

#[derive(Clone)]
pub(super) enum CommandAction {
    ActivateTab(usize),
    OpenFile(PathBuf),
    OpenFolderSearch,
    JumpHeading(usize),
    TogglePreview,
    NewDoc,
    OpenFolder,
    ToggleParagraphFocus,
    ToggleTypewriter,
    InsertImage,
    InsertBlock(usize),
    CopyAsHtml,
    ExportPdf,
    PrintDocument,
    ExportHtml,
    ToggleSidebar,
    ToggleAiDrawer,
    ToggleToolbar,
    ToggleSource,
    OpenAppearance,
    SetPalette(usize),
    SetAppearance(AppearanceMode),
}

fn find_headless_browser() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let candidates: &[&str] = &[
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
        "msedge.exe",
        "chrome.exe",
    ];
    #[cfg(target_os = "macos")]
    let candidates: &[&str] = &[
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
    ];
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    let candidates: &[&str] = &[
        "chromium",
        "chromium-browser",
        "google-chrome",
        "microsoft-edge",
    ];
    for c in candidates {
        let p = PathBuf::from(c);
        if p.is_absolute() {
            if p.is_file() {
                return Some(p);
            }
        } else if std::process::Command::new(c)
            .arg("--version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok()
        {
            return Some(p);
        }
    }
    None
}

fn render_html_to_pdf(html: &str, dest: &std::path::Path) -> Result<(), String> {
    if dest.exists() {
        return Err("此位置已有文件，请选择新名称".to_owned());
    }
    let browser = find_headless_browser().ok_or_else(|| {
        "未检测到本机 Edge / Chrome / Chromium，无法直接生成 PDF（可使用「在浏览器中打印…」或「导出主题化 HTML…」）".to_owned()
    })?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let pid = std::process::id();
    let temp_html = std::env::temp_dir().join(format!("markverse-pdf-{pid}-{stamp}.html"));
    let temp_pdf = std::env::temp_dir().join(format!("markverse-pdf-{pid}-{stamp}.pdf"));
    std::fs::write(&temp_html, html).map_err(|e| format!("写入临时 HTML 失败：{e}"))?;
    let html_url = url::Url::from_file_path(&temp_html)
        .map_err(|_| "无法构造临时 HTML 文件地址".to_owned())?;

    let mut cmd = std::process::Command::new(&browser);
    cmd.arg("--headless=new")
        .arg("--disable-gpu")
        .arg("--no-pdf-header-footer")
        .arg(format!("--print-to-pdf={}", temp_pdf.display()))
        .arg(html_url.as_str())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = std::fs::remove_file(&temp_html);
            return Err(format!("启动 PDF 渲染器失败：{e}"));
        }
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Ok(st),
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err("PDF 渲染超时（30 秒），请重试或使用「在浏览器中打印…」".to_owned());
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(e) => break Err(format!("等待 PDF 渲染器失败：{e}")),
        }
    };
    let _ = std::fs::remove_file(&temp_html);
    let status = match status {
        Ok(st) => st,
        Err(err) => {
            let _ = std::fs::remove_file(&temp_pdf);
            return Err(err);
        }
    };
    if !status.success() || !temp_pdf.is_file() {
        let _ = std::fs::remove_file(&temp_pdf);
        return Err("PDF 生成未成功完成，请重试或使用「在浏览器中打印…」".into());
    }
    let write_res = (|| -> std::io::Result<()> {
        let mut src = std::fs::File::open(&temp_pdf)?;
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dest)?;
        std::io::copy(&mut src, &mut out)?;
        out.sync_all()
    })();
    let _ = std::fs::remove_file(&temp_pdf);
    write_res.map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            "此位置已有文件，请选择新名称".to_owned()
        } else {
            format!("写入目标 PDF 失败：{e}")
        }
    })
}
