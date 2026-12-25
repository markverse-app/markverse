mod ai_actions;
mod ai_drawer;
mod ai_history;
pub mod assets;
mod controls;
mod docx_export;
mod graph_view;
mod highlight;
mod html_preview;
mod math_preview;
mod media_actions;
mod mermaid_preview;
mod navigation;
mod panels;
mod pdf_export;
pub(super) mod platform;
mod prose_view;
mod quicklook_window;
mod recovery;
mod settings_view;
mod single_instance;
pub mod theme;
mod ui;
mod views;
mod workbench;
pub mod writer;

use gpui_kit::{component::TitleBar, *};
use std::sync::OnceLock;
use theme::THEME_FAMILIES;
pub use workbench::Workbench;

static TRAY_HANDLE: OnceLock<markverse_win_jumplist::tray::TrayHandle> = OnceLock::new();
static QUICKLOOK_HANDLE: OnceLock<markverse_win_jumplist::quicklook::QuickLookHandle> =
    OnceLock::new();

pub(super) fn set_windows_quicklook_enabled(enabled: bool) {
    if let Some(ql) = QUICKLOOK_HANDLE.get() {
        ql.set_enabled(enabled);
    }
}

pub(super) fn open_path_from_quicklook(path: std::path::PathBuf, cx: &mut App) {
    restore_from_tray(cx);
    open_paths_in_app(false, vec![path], cx);
}

pub(super) fn tray_labels_for(
    lang: crate::preferences::UiLanguage,
) -> markverse_win_jumplist::tray::TrayLabels {
    let t = crate::i18n::t(lang);
    markverse_win_jumplist::tray::TrayLabels {
        tooltip: "MarkVerse".into(),
        show_hide: t.tray_show_hide.into(),
        new_document: t.tray_new_document.into(),
        open_document: t.menu_open_doc.into(),
        recent_documents: t.recent_opened.into(),
        settings: t.menu_settings.into(),
        quit: t.tray_quit.into(),
    }
}

pub(super) fn sync_tray_from_prefs(prefs: &crate::preferences::Preferences) -> Result<(), String> {
    let Some(tray) = TRAY_HANDLE.get() else {
        return Ok(());
    };
    tray.update_labels(tray_labels_for(prefs.language));
    let show_tray = prefs.close_behavior == crate::preferences::CloseBehavior::Minimize
        || prefs.global_hotkey_enabled;
    tray.set_visible(show_tray);
    let binding = if prefs.global_hotkey_enabled {
        Some(prefs.global_hotkey.as_str())
    } else {
        None
    };
    tray.set_global_hotkey(binding)
}

pub(super) fn hide_to_tray_or_minimize(w: &mut Window, cx: &mut App) {
    if markverse_win_jumplist::tray::is_supported()
        && let Some(tray) = TRAY_HANDLE.get()
    {
        tray.set_visible(true);
        if tray.hide_app_windows() {
            return;
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = w;
        cx.hide();
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = cx;
        w.minimize_window();
    }
}

fn restore_from_tray(cx: &mut App) {
    if let Some(tray) = TRAY_HANDLE.get() {
        tray.show_app_windows();
    }
    if let Some((handle, _)) = active_workbench_window(cx) {
        let _ = handle.update(cx, |_, w, c| {
            w.activate_window();
            c.activate(true);
        });
    } else {
        open_paths_in_app(false, Vec::new(), cx);
    }
}

fn toggle_tray_window(from_hotkey: bool, cx: &mut App) {
    if let Some(tray) = TRAY_HANDLE.get() {
        let should_hide = if from_hotkey {
            tray.is_app_foreground()
        } else {
            !tray.has_hidden_windows() && tray.has_visible_app_window()
        };
        if should_hide {
            tray.set_visible(true);
            tray.hide_app_windows();
            return;
        }
    }
    restore_from_tray(cx);
}

actions!(
    markverse,
    [
        NewDocument,
        NewWindow,
        OpenDocument,
        OpenFolder,
        SaveDocument,
        SaveAllDocuments,
        SaveAsDocument,
        CloseDocument,
        NextDocument,
        PreviousDocument,
        Search,
        OpenReplace,
        FolderSearch,
        Appearance,
        ToggleSidebar,
        ToggleAiDrawer,
        Dismiss,
        Quit,
        EditLink,
        ToggleSource,
        ToggleToolbar,
        CommandPalette,
        ToggleParagraphFocus,
        ToggleTypewriter,
        ToggleFocusMode,
        ExportHtml,
        ExportPdf,
        ExportDocx,
        ExportImage,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        UiScaleZoomReset,
        ToggleShortcutsHelp
    ]
);

pub const SAMPLE: &str = "# MarkVerse — 落笔如诗，存稿如初\n\n纯 Rust 与 GPUI 原生驱动，轻如一页纸。写作需要的，不是堆满按钮的控制台，而是一张安静、克制、随时响应思路的纸。选中任意文字即可浮现**快捷格式条**，在空行输入 `/` 即可插入块，按 `Ctrl+P` 打开全局命令面板。\n\n> [!TIP]\n> 选中任意文字后输入 `*`、`~`、`=` 或 `` ` `` 可一键包裹样式；粘贴网页链接到选中文字上会自动转为超链接。\n\n## 所见即所得，依然保留纯文本\n\n每一份文档都是标准本地 Markdown，支持**加粗**、_斜体_、~~删除线~~、`行内代码` 与嵌套块结构。点击下方任意表格单元格即可**原地直接编辑**，表格始终保持清晰网格，按 `Tab` 键在格间流转：\n\n| 能力 | 快捷方式 | 说明 |\n| --- | --- | --- |\n| 全局命令面板 | Ctrl+P | 切文档、跳大纲、换主题、导出 |\n| 段落聚焦模式 | F8 | 当前段落清晰，上下文柔和淡化 |\n| 打字机模式 | F9 | 光标始终停留在屏幕黄金中线 |\n| 主题化导出 | Ctrl+Shift+E | 导出带目录与配色的独立 HTML |\n\n---\n\n## 写作清单与结构块\n\n- [x] 纯 Rust + GPUI 原生渲染，零 WebView 与 Electron 负担\n- [x] 真正的 ProseMirror 文档树内核：表格原地编辑、行号代码卡片、Callout 与 8 套明暗双生主题\n- [ ] 在这里写下你的下一段想法\n\n> 好的写作工具应当退到文字背后——平时隐身，需要时触手可及。\n\n```rust\nfn write_calmly(thought: &str) -> String {\n    format!(\"# {thought}\\n\\n保留文字本来的样子。\")\n}\n```\n";

pub fn sample_document() -> String {
    if cfg!(target_os = "macos") {
        SAMPLE
            .replace("Ctrl+Shift+E", "⇧⌘E")
            .replace("Ctrl+P", "⌘P")
    } else {
        SAMPLE.to_owned()
    }
}

static STIX_TWO_MATH_OTF: &[u8] = include_bytes!("../../assets/fonts/STIXTwoMath-Regular.otf");
static INTER_VAR_TTF: &[u8] = include_bytes!("../../assets/fonts/Inter-Variable.ttf");
static INTER_ITALIC_VAR_TTF: &[u8] = include_bytes!("../../assets/fonts/Inter-Italic-Variable.ttf");
static SOURCE_SERIF_4_VAR_TTF: &[u8] =
    include_bytes!("../../assets/fonts/SourceSerif4-Variable.ttf");
static SOURCE_SERIF_4_ITALIC_VAR_TTF: &[u8] =
    include_bytes!("../../assets/fonts/SourceSerif4-Italic-Variable.ttf");
static JETBRAINS_MONO_VAR_TTF: &[u8] =
    include_bytes!("../../assets/fonts/JetBrainsMono-Variable.ttf");
static JETBRAINS_MONO_ITALIC_VAR_TTF: &[u8] =
    include_bytes!("../../assets/fonts/JetBrainsMono-Italic-Variable.ttf");

pub fn init(cx: &mut App) {
    gpui_kit::init(cx);
    if let Err(err) = cx.text_system().add_fonts(vec![
        std::borrow::Cow::Borrowed(STIX_TWO_MATH_OTF),
        std::borrow::Cow::Borrowed(INTER_VAR_TTF),
        std::borrow::Cow::Borrowed(INTER_ITALIC_VAR_TTF),
        std::borrow::Cow::Borrowed(SOURCE_SERIF_4_VAR_TTF),
        std::borrow::Cow::Borrowed(SOURCE_SERIF_4_ITALIC_VAR_TTF),
        std::borrow::Cow::Borrowed(JETBRAINS_MONO_VAR_TTF),
        std::borrow::Cow::Borrowed(JETBRAINS_MONO_ITALIC_VAR_TTF),
    ]) {
        log::warn!("failed to register bundled editorial fonts: {err}");
    }
    THEME_FAMILIES[0].light.apply(None, cx);
    writer::bind(cx);
    #[cfg(target_os = "macos")]
    cx.bind_keys([
        KeyBinding::new("cmd-n", NewDocument, Some("MarkVerse")),
        KeyBinding::new("cmd-o", OpenDocument, Some("MarkVerse")),
        KeyBinding::new("cmd-shift-o", OpenFolder, Some("MarkVerse")),
        KeyBinding::new("cmd-s", SaveDocument, Some("MarkVerse")),
        KeyBinding::new("cmd-shift-s", SaveAsDocument, Some("MarkVerse")),
        KeyBinding::new("cmd-alt-s", SaveAllDocuments, Some("MarkVerse")),
        KeyBinding::new("cmd-w", CloseDocument, Some("MarkVerse")),
        KeyBinding::new("cmd-f", Search, Some("MarkVerse")),
        KeyBinding::new("cmd-,", Appearance, Some("MarkVerse")),
        KeyBinding::new("cmd-\\", ToggleSidebar, Some("MarkVerse")),
        KeyBinding::new("cmd-shift-n", NewWindow, Some("MarkVerse")),
        KeyBinding::new("cmd-k", EditLink, Some("MarkVerse")),
        KeyBinding::new("cmd-p", CommandPalette, Some("MarkVerse")),
        KeyBinding::new("cmd-shift-p", CommandPalette, Some("MarkVerse")),
        KeyBinding::new("cmd-shift-e", ExportHtml, Some("MarkVerse")),
        KeyBinding::new("cmd-shift-m", ToggleSource, Some("MarkVerse")),
        KeyBinding::new("cmd-j", ToggleAiDrawer, Some("MarkVerse")),
        KeyBinding::new("cmd-l", ToggleAiDrawer, Some("MarkVerse")),
        KeyBinding::new("cmd-alt-f", OpenReplace, Some("MarkVerse")),
        KeyBinding::new("cmd-shift-f", FolderSearch, Some("MarkVerse")),
        KeyBinding::new("cmd-=", ZoomIn, Some("MarkVerse")),
        KeyBinding::new("cmd--", ZoomOut, Some("MarkVerse")),
        KeyBinding::new("cmd-shift-0", ZoomReset, Some("MarkVerse")),
        KeyBinding::new("cmd-alt-0", UiScaleZoomReset, Some("MarkVerse")),
        KeyBinding::new("cmd-/", ToggleShortcutsHelp, Some("MarkVerse")),
    ]);
    #[cfg(not(target_os = "macos"))]
    cx.bind_keys([
        KeyBinding::new("ctrl-n", NewDocument, Some("MarkVerse")),
        KeyBinding::new("ctrl-o", OpenDocument, Some("MarkVerse")),
        KeyBinding::new("ctrl-shift-o", OpenFolder, Some("MarkVerse")),
        KeyBinding::new("ctrl-s", SaveDocument, Some("MarkVerse")),
        KeyBinding::new("ctrl-shift-s", SaveAsDocument, Some("MarkVerse")),
        KeyBinding::new("ctrl-alt-s", SaveAllDocuments, Some("MarkVerse")),
        KeyBinding::new("ctrl-w", CloseDocument, Some("MarkVerse")),
        KeyBinding::new("ctrl-f", Search, Some("MarkVerse")),
        KeyBinding::new("ctrl-,", Appearance, Some("MarkVerse")),
        KeyBinding::new("ctrl-\\", ToggleSidebar, Some("MarkVerse")),
        KeyBinding::new("ctrl-shift-n", NewWindow, Some("MarkVerse")),
        KeyBinding::new("ctrl-k", EditLink, Some("MarkVerse")),
        KeyBinding::new("ctrl-p", CommandPalette, Some("MarkVerse")),
        KeyBinding::new("ctrl-shift-p", CommandPalette, Some("MarkVerse")),
        KeyBinding::new("ctrl-shift-e", ExportHtml, Some("MarkVerse")),
        KeyBinding::new("ctrl-shift-m", ToggleSource, Some("MarkVerse")),
        KeyBinding::new("ctrl-j", ToggleAiDrawer, Some("MarkVerse")),
        KeyBinding::new("ctrl-l", ToggleAiDrawer, Some("MarkVerse")),
        KeyBinding::new("ctrl-h", OpenReplace, Some("MarkVerse")),
        KeyBinding::new("ctrl-shift-f", FolderSearch, Some("MarkVerse")),
        KeyBinding::new("ctrl-=", ZoomIn, Some("MarkVerse")),
        KeyBinding::new("ctrl--", ZoomOut, Some("MarkVerse")),
        KeyBinding::new("ctrl-shift-0", ZoomReset, Some("MarkVerse")),
        KeyBinding::new("ctrl-alt-0", UiScaleZoomReset, Some("MarkVerse")),
        KeyBinding::new("ctrl-/", ToggleShortcutsHelp, Some("MarkVerse")),
    ]);
    cx.bind_keys([
        KeyBinding::new("f8", ToggleParagraphFocus, Some("MarkVerse")),
        KeyBinding::new("f9", ToggleTypewriter, Some("MarkVerse")),
        KeyBinding::new("f11", ToggleFocusMode, Some("MarkVerse")),
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("ctrl-q", Quit, None),
        KeyBinding::new("escape", Dismiss, Some("MarkVerseModal")),
        KeyBinding::new("ctrl-tab", NextDocument, Some("MarkVerse")),
        KeyBinding::new("ctrl-shift-tab", PreviousDocument, Some("MarkVerse")),
        KeyBinding::new("escape", Dismiss, Some("MarkVerse")),
    ]);
}

/// Convert a pressed GPUI [`Keystroke`] into a normalized GPUI binding string
/// (e.g. `"ctrl-shift-m"`, `"f10"`), rejecting bare modifier presses or
/// unmodified printable characters.
pub(super) fn keystroke_to_binding(ks: &gpui::Keystroke) -> Option<String> {
    let key = ks.key.to_ascii_lowercase();
    if key.is_empty()
        || matches!(
            key.as_str(),
            "control" | "shift" | "alt" | "platform" | "meta" | "super" | "fn" | "capslock"
        )
    {
        return None;
    }
    let is_fn_key =
        key.starts_with('f') && key.len() >= 2 && key[1..].bytes().all(|b| b.is_ascii_digit());
    let has_primary_mod = ks.modifiers.control || ks.modifiers.platform || ks.modifiers.alt;
    if !has_primary_mod && !is_fn_key {
        return None;
    }
    let mut parts = Vec::new();
    if ks.modifiers.control {
        parts.push("ctrl");
    }
    if ks.modifiers.platform {
        parts.push("cmd");
    }
    if ks.modifiers.alt {
        parts.push("alt");
    }
    if ks.modifiers.shift {
        parts.push("shift");
    }
    let mut out = parts.join("-");
    if !out.is_empty() {
        out.push('-');
    }
    out.push_str(&key);
    crate::preferences::valid_shortcut_binding(&out).then_some(out)
}

/// Live-apply user shortcut overrides in the `"MarkVerse"` key context without
/// disturbing GPUI Kit or editor-internal bindings.
pub(super) fn apply_custom_shortcuts(
    overrides: &std::collections::BTreeMap<String, String>,
    cx: &mut App,
) {
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};

    static INTERNED: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    static PREV_BOUND: OnceLock<Mutex<Vec<&'static str>>> = OnceLock::new();

    let intern = |raw: &str| -> &'static str {
        let pool = INTERNED.get_or_init(|| Mutex::new(HashSet::new()));
        if let Ok(mut set) = pool.lock() {
            if let Some(&existing) = set.get(raw) {
                return existing;
            }
            let leaked: &'static str = Box::leak(raw.to_owned().into_boxed_str());
            set.insert(leaked);
            return leaked;
        }
        ""
    };

    let prev_lock = PREV_BOUND.get_or_init(|| Mutex::new(Vec::new()));
    let mut unbinds: Vec<KeyBinding> = Vec::new();

    // Unbind all defaults for customizable actions plus any previously bound customs.
    for spec in crate::preferences::CUSTOMIZABLE_SHORTCUTS {
        unbinds.push(KeyBinding::new(
            spec.default_win,
            gpui::NoAction,
            Some("MarkVerse"),
        ));
        if spec.default_mac != spec.default_win {
            unbinds.push(KeyBinding::new(
                spec.default_mac,
                gpui::NoAction,
                Some("MarkVerse"),
            ));
        }
    }
    if let Ok(prev) = prev_lock.lock() {
        for &key in prev.iter() {
            if !key.is_empty() {
                unbinds.push(KeyBinding::new(key, gpui::NoAction, Some("MarkVerse")));
            }
        }
    }
    cx.bind_keys(unbinds);

    // Re-bind every customizable action to its effective keystroke (override or default).
    let mut bindings: Vec<KeyBinding> = Vec::new();
    let mut bound_keys: Vec<&'static str> = Vec::new();
    for spec in crate::preferences::CUSTOMIZABLE_SHORTCUTS {
        let effective: &'static str = match overrides.get(spec.id) {
            Some(custom) => intern(custom),
            None => spec.platform_default(),
        };
        if effective.is_empty() {
            continue;
        }
        bound_keys.push(effective);
        let bind_one = |k: &'static str, out: &mut Vec<KeyBinding>| match spec.id {
            "new_doc" => out.push(KeyBinding::new(k, NewDocument, Some("MarkVerse"))),
            "open_doc" => out.push(KeyBinding::new(k, OpenDocument, Some("MarkVerse"))),
            "save_doc" => out.push(KeyBinding::new(k, SaveDocument, Some("MarkVerse"))),
            "close_doc" => out.push(KeyBinding::new(k, CloseDocument, Some("MarkVerse"))),
            "command_palette" => out.push(KeyBinding::new(k, CommandPalette, Some("MarkVerse"))),
            "folder_search" => out.push(KeyBinding::new(k, FolderSearch, Some("MarkVerse"))),
            "toggle_sidebar" => out.push(KeyBinding::new(k, ToggleSidebar, Some("MarkVerse"))),
            "ai_drawer" => out.push(KeyBinding::new(k, ToggleAiDrawer, Some("MarkVerse"))),
            "find_replace" => out.push(KeyBinding::new(k, Search, Some("MarkVerse"))),
            "settings" => out.push(KeyBinding::new(k, Appearance, Some("MarkVerse"))),
            "toggle_source" => out.push(KeyBinding::new(k, ToggleSource, Some("MarkVerse"))),
            "export_html" => out.push(KeyBinding::new(k, ExportHtml, Some("MarkVerse"))),
            "paragraph_focus" => {
                out.push(KeyBinding::new(k, ToggleParagraphFocus, Some("MarkVerse")))
            }
            "typewriter" => out.push(KeyBinding::new(k, ToggleTypewriter, Some("MarkVerse"))),
            "quit" => out.push(KeyBinding::new(k, Quit, Some("MarkVerse"))),
            _ => {}
        };
        bind_one(effective, &mut bindings);
        // Keep `cmd-q` active on non-macOS when `quit` is at its default so headless tests pass.
        if spec.id == "quit" && !overrides.contains_key(spec.id) && effective != spec.default_mac {
            bind_one(spec.default_mac, &mut bindings);
            bound_keys.push(spec.default_mac);
        }
    }
    cx.bind_keys(bindings);

    if let Ok(mut prev) = prev_lock.lock() {
        *prev = bound_keys;
    }
}
#[cfg(not(target_os = "windows"))]
pub(super) fn dock_menu_items(lang: crate::preferences::UiLanguage) -> Vec<MenuItem> {
    let t = crate::i18n::t(lang);
    vec![MenuItem::action(t.menu_new_window, NewWindow)]
}

pub(super) fn normalize_recent_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    crate::storage::display_path(std::path::Path::new(trimmed))
}

pub(super) fn recent_path_key(raw: &str) -> String {
    let clean = normalize_recent_path(raw);
    if cfg!(target_os = "windows") {
        clean.replace('/', "\\").to_ascii_lowercase()
    } else {
        clean
    }
}

pub(super) fn dedup_recent_paths(entries: Vec<String>, limit: usize) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(entries.len().min(limit));
    for raw in entries {
        let clean = normalize_recent_path(&raw);
        if clean.is_empty() {
            continue;
        }
        let key = recent_path_key(&clean);
        if seen.insert(key) {
            out.push(clean);
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}

pub(super) fn sync_os_jump_list(recent: &[String], lang: crate::preferences::UiLanguage, cx: &App) {
    #[cfg(target_os = "windows")]
    {
        let t = crate::i18n::t(lang);
        let files: Vec<std::path::PathBuf> = dedup_recent_paths(recent.to_vec(), 10)
            .into_iter()
            .map(std::path::PathBuf::from)
            .collect();
        if let Some(tray) = TRAY_HANDLE.get() {
            let top5: Vec<&std::path::PathBuf> = files.iter().take(5).collect();
            let mut name_counts: std::collections::HashMap<String, usize> =
                std::collections::HashMap::new();
            for p in &top5 {
                let fname = p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| p.to_string_lossy().into_owned());
                *name_counts.entry(fname).or_insert(0) += 1;
            }
            let tray_items: Vec<markverse_win_jumplist::tray::TrayRecentItem> = top5
                .into_iter()
                .map(|p| {
                    let fname = p
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| p.to_string_lossy().into_owned());
                    let label = if name_counts.get(&fname).copied().unwrap_or(0) > 1
                        && let Some(parent) = p.parent().and_then(|d| d.file_name())
                    {
                        format!("{fname} ({})", parent.to_string_lossy())
                    } else {
                        fname
                    };
                    markverse_win_jumplist::tray::TrayRecentItem {
                        label,
                        path: p.to_string_lossy().into_owned(),
                    }
                })
                .collect();
            tray.set_recent(tray_items);
        }
        let tasks = vec![markverse_win_jumplist::JumpTask {
            title: t.menu_new_window.into(),
            description: t.menu_new_window_desc.into(),
            args: "--new-window".into(),
        }];
        let category = t.jumplist_recent;
        cx.background_executor()
            .spawn(async move {
                if let Err(err) = markverse_win_jumplist::update_jump_list(
                    "dev.markverse.app",
                    category,
                    &files,
                    &tasks,
                ) {
                    log::warn!("failed to update Windows Jump List: {err}");
                }
            })
            .detach();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (recent, lang, cx);
    }
}

pub(super) fn apply_menus(lang: crate::preferences::UiLanguage, cx: &mut App) {
    crate::i18n::set_locale(lang);
    let t = crate::i18n::t(lang);
    #[cfg(not(target_os = "windows"))]
    cx.set_dock_menu(dock_menu_items(lang));
    cx.set_menus([
        Menu::new("MarkVerse").items([
            MenuItem::action(t.menu_settings, Appearance),
            MenuItem::separator(),
            MenuItem::action(t.menu_quit, Quit),
        ]),
        Menu::new(t.menu_file).items([
            MenuItem::action(t.menu_new_doc, NewDocument),
            MenuItem::action(t.menu_new_window, NewWindow),
            MenuItem::separator(),
            MenuItem::action(t.menu_open_doc, OpenDocument),
            MenuItem::action(t.menu_open_folder, OpenFolder),
            MenuItem::separator(),
            MenuItem::action(t.menu_save, SaveDocument),
            MenuItem::action(t.menu_save_all, SaveAllDocuments),
            MenuItem::action(t.menu_save_as, SaveAsDocument),
            MenuItem::action(t.menu_export_html, ExportHtml),
            MenuItem::action(t.menu_export_pdf, ExportPdf),
            MenuItem::action(t.menu_export_docx, ExportDocx),
            MenuItem::action(t.menu_export_image, ExportImage),
            MenuItem::separator(),
            MenuItem::action(t.menu_close_doc, CloseDocument),
        ]),
        Menu::new(t.menu_edit).items([
            MenuItem::action(t.menu_undo, writer::Undo),
            MenuItem::action(t.menu_redo, writer::Redo),
            MenuItem::separator(),
            MenuItem::action(t.menu_cut, writer::Cut),
            MenuItem::action(t.menu_copy, writer::Copy),
            MenuItem::action(t.menu_paste, writer::Paste),
            MenuItem::action(t.menu_select_all, writer::SelectAll),
            MenuItem::separator(),
            MenuItem::action(t.menu_find_replace, Search),
            MenuItem::action(t.cmd_folder_search, FolderSearch),
        ]),
        Menu::new(t.menu_format).items([
            MenuItem::action(t.fmt_h1, writer::HeadingOne),
            MenuItem::action(t.fmt_h2, writer::HeadingTwo),
            MenuItem::action(t.fmt_h3, writer::HeadingThree),
            MenuItem::separator(),
            MenuItem::action(t.fmt_bold, writer::Bold),
            MenuItem::action(t.fmt_italic, writer::Italic),
            MenuItem::action(t.fmt_strike, writer::Strike),
            MenuItem::action(t.fmt_inline_code, writer::InlineCode),
            MenuItem::action(t.fmt_highlight, writer::Highlight),
            MenuItem::separator(),
            MenuItem::action(t.fmt_edit_link, EditLink),
        ]),
        Menu::new(t.menu_view).items([
            MenuItem::action(t.menu_toggle_sidebar, ToggleSidebar),
            MenuItem::action(t.menu_toggle_toolbar, ToggleToolbar),
            MenuItem::action(t.menu_ai_drawer, ToggleAiDrawer),
            MenuItem::action(t.menu_toggle_source, ToggleSource),
            MenuItem::separator(),
            MenuItem::action(t.fullscreen_immersive, ToggleFocusMode),
            MenuItem::action(t.menu_paragraph_focus, ToggleParagraphFocus),
            MenuItem::action(t.menu_typewriter, ToggleTypewriter),
            MenuItem::separator(),
            MenuItem::action(t.menu_zoom_in, ZoomIn),
            MenuItem::action(t.menu_zoom_out, ZoomOut),
            MenuItem::action(t.menu_zoom_reset, ZoomReset),
            MenuItem::separator(),
            MenuItem::action(t.menu_command_palette, CommandPalette),
        ]),
        Menu::new(t.menu_window).items([
            MenuItem::action(t.menu_prev_tab, PreviousDocument),
            MenuItem::action(t.menu_next_tab, NextDocument),
            MenuItem::separator(),
            MenuItem::action(t.menu_new_window, NewWindow),
        ]),
        Menu::new(t.menu_help)
            .items([MenuItem::action(t.menu_shortcuts_help, ToggleShortcutsHelp)]),
    ]);
}

thread_local! {
    static LIVE_WORKBENCHES: std::cell::RefCell<
        Vec<(gpui::AnyWindowHandle, gpui::WeakEntity<Workbench>)>,
    > = const { std::cell::RefCell::new(Vec::new()) };
}

pub(super) fn register_workbench_window(
    handle: gpui::AnyWindowHandle,
    view: gpui::WeakEntity<Workbench>,
) {
    LIVE_WORKBENCHES.with(|cell| {
        let mut list = cell.borrow_mut();
        list.retain(|(h, w)| *h != handle && w.upgrade().is_some());
        list.push((handle, view));
    });
}

pub(super) fn unregister_workbench_window(handle: gpui::AnyWindowHandle) {
    LIVE_WORKBENCHES.with(|cell| cell.borrow_mut().retain(|(h, _)| *h != handle));
}

pub(super) fn live_workbench_windows(cx: &App) -> Vec<(gpui::AnyWindowHandle, Entity<Workbench>)> {
    let open = cx.windows();
    LIVE_WORKBENCHES.with(|cell| {
        let mut list = cell.borrow_mut();
        let mut result = Vec::new();
        list.retain(|(h, w)| {
            if !open.contains(h) {
                return false;
            }
            if let Some(entity) = w.upgrade() {
                result.push((*h, entity));
                true
            } else {
                false
            }
        });
        result
    })
}

fn active_workbench_window(cx: &App) -> Option<(gpui::AnyWindowHandle, Entity<Workbench>)> {
    live_workbench_windows(cx).pop()
}

fn open_paths_in_app(open_new_window: bool, paths: Vec<std::path::PathBuf>, cx: &mut App) {
    let existing = if open_new_window {
        None
    } else {
        active_workbench_window(cx)
    };
    if let Some((handle, view)) = existing {
        if let Some(tray) = TRAY_HANDLE.get()
            && tray.has_hidden_windows()
        {
            tray.show_app_windows();
        }
        let _ = handle.update(cx, |_, w, c| {
            if !paths.is_empty() {
                view.update(c, |s, c| s.open_external(paths, w, c));
            }
            w.activate_window();
            c.activate(true);
        });
        return;
    }
    let restore_session = cx.windows().is_empty();
    let opts = self::options_for(false, cx);
    let open_task = gpui_kit::open_window(opts, cx, move |window, cx| {
        cx.new(|cx| Workbench::new_window(false, restore_session, window, cx))
    });
    cx.spawn(async move |cx| {
        if let Ok((new_handle, new_view)) = open_task.await {
            let _ = cx.update_window(new_handle, |_, w, c| {
                if !paths.is_empty() {
                    new_view.update(c, |s, c| s.open_external(paths, w, c));
                }
            });
        }
    })
    .detach();
    cx.activate(true);
}

pub(super) fn quit_application(cx: &mut App) {
    let windows = live_workbench_windows(cx);
    if windows.is_empty() {
        cx.quit();
        return;
    }
    // Prompt on any window that is currently saving or has unsaved edits first.
    for (handle, view) in &windows {
        if view.read(cx).has_saving_or_dirty_tabs(cx) {
            if let Some(tray) = TRAY_HANDLE.get()
                && tray.has_hidden_windows()
            {
                tray.show_app_windows();
            }
            let view = view.clone();
            let _ = handle.update(cx, |_, w, c| {
                w.activate_window();
                c.activate(true);
                view.update(c, |s, c| s.request_quit_this_window(w, c));
            });
            return;
        }
    }
    // All windows are clean: flush the primary journal window before exiting.
    if let Some((handle, view)) = windows
        .into_iter()
        .find(|(_, v)| v.read(cx).has_persistent_journal())
    {
        let _ = handle.update(cx, |_, w, c| {
            view.update(c, |s, c| s.request_quit_this_window(w, c));
        });
        return;
    }
    cx.quit();
}

/// Capture the window's current logical DIP geometry for persistence.
/// Returns `None` when the OS reports collapsed or minimized coordinates
/// (such as Windows `-32000,-32000`).
pub(super) fn capture_window_bounds(
    window: &Window,
) -> Option<crate::preferences::WindowBoundsPref> {
    let wb = window.window_bounds();
    let (bounds, maximized) = match wb {
        WindowBounds::Windowed(b) => (b, false),
        WindowBounds::Maximized(b) | WindowBounds::Fullscreen(b) => (b, true),
    };
    let x = f32::from(bounds.origin.x).round() as i32;
    let y = f32::from(bounds.origin.y).round() as i32;
    let w = f32::from(bounds.size.width).round();
    let h = f32::from(bounds.size.height).round();
    if w < 400.0 || h < 300.0 || x <= -16_000 || y <= -16_000 {
        return None;
    }
    crate::preferences::WindowBoundsPref::new(x, y, w as u16, h as u16, maximized)
}

fn titlebar_visible_on_display(win_x: f32, win_y: f32, win_w: f32, disp: Bounds<Pixels>) -> bool {
    let dx0 = f32::from(disp.origin.x);
    let dy0 = f32::from(disp.origin.y);
    let dx1 = dx0 + f32::from(disp.size.width);
    let dy1 = dy0 + f32::from(disp.size.height);
    let overlap_x = (win_x + win_w).min(dx1) - win_x.max(dx0);
    let overlap_y = (win_y + 48.0).min(dy1) - win_y.max(dy0);
    overlap_x >= 120.0 && overlap_y >= 24.0
}

fn resolve_window_bounds(
    saved: Option<crate::preferences::WindowBoundsPref>,
    cascade: bool,
    cx: &App,
) -> WindowBounds {
    let Some(wb) = saved else {
        return WindowBounds::Maximized(Bounds::centered(None, size(px(1320.), px(840.)), cx));
    };
    let mut x = wb.x as f32;
    let mut y = wb.y as f32;
    let w = f32::from(wb.width.max(crate::preferences::WINDOW_MIN_WIDTH));
    let h = f32::from(wb.height.max(crate::preferences::WINDOW_MIN_HEIGHT));
    if cascade && !wb.maximized {
        x += 28.0;
        y += 28.0;
    }
    let displays = cx.displays();
    let on_screen = displays
        .iter()
        .any(|d| titlebar_visible_on_display(x, y, w, d.visible_bounds()));
    let bounds = if on_screen {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    } else {
        let (clamped_w, clamped_h) = cx
            .primary_display()
            .map(|d| {
                let vb = d.visible_bounds();
                let max_w = f32::from(vb.size.width).max(960.0);
                let max_h = f32::from(vb.size.height).max(640.0);
                (w.min(max_w), h.min(max_h))
            })
            .unwrap_or((w.min(1320.0), h.min(840.0)));
        Bounds::centered(None, size(px(clamped_w), px(clamped_h)), cx)
    };
    if wb.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    }
}

pub fn options(cx: &App) -> WindowOptions {
    options_for(false, cx)
}

pub fn options_for(preview: bool, cx: &App) -> WindowOptions {
    let saved = if preview {
        None
    } else {
        active_workbench_window(cx)
            .and_then(|(_, view)| view.read(cx).prefs.window_bounds)
            .or_else(crate::preferences::load_saved_window_bounds)
    };
    let cascade = !cx.windows().is_empty();
    WindowOptions {
        window_bounds: Some(resolve_window_bounds(saved, cascade, cx)),
        window_min_size: Some(size(px(960.), px(640.))),
        app_id: Some("dev.markverse.app".into()),
        titlebar: Some(TitlebarOptions {
            title: Some("MarkVerse".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(
                px(platform::MACOS_TRAFFIC_LIGHT_ORIGIN.0),
                px(platform::MACOS_TRAFFIC_LIGHT_ORIGIN.1),
            )),
        }),
        ..TitleBar::window_options()
    }
}
pub fn run() {
    let preview = std::env::args().any(|s| s == "--preview")
        || std::env::var("MARKVERSE_EPHEMERAL").is_ok_and(|s| s == "1")
        || std::env::var("MARKGO_EPHEMERAL").is_ok_and(|s| s == "1");
    let application = application().with_assets(assets::Assets);
    // The platform may deliver file URLs before the window exists.
    let pending = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    type OpenHandler = std::rc::Rc<std::cell::RefCell<Option<Box<dyn Fn(Vec<String>)>>>>;
    let handler: OpenHandler = Default::default();
    let queued = pending.clone();
    let handler_copy = handler.clone();
    application.on_open_urls(move |urls| {
        if let Some(handler) = handler_copy.borrow().as_ref() {
            handler(urls);
        } else {
            queued.borrow_mut().extend(urls);
        }
    });
    application.on_reopen(move |cx| {
        if cx.windows().is_empty() {
            let mut opts = options_for(preview, cx);
            if preview {
                opts.app_id = Some("dev.markverse.writing-preview".into());
            }
            gpui_kit::open_window(opts, cx, move |window, cx| {
                cx.new(|cx| Workbench::new(preview, window, cx))
            })
            .detach_and_log_err(cx);
        }
        cx.activate(true);
    });
    let mut paths = Vec::new();
    let mut new_window_flag = false;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let lossy = arg.to_string_lossy();
        if lossy == "--dock-action" {
            // Consume the numeric dock action index so it is never treated as a file path.
            let _ = args.next();
            continue;
        }
        if lossy == "--new-window" {
            new_window_flag = true;
            continue;
        }
        if lossy.starts_with('-') {
            continue;
        }
        paths.push(std::path::PathBuf::from(arg));
    }
    let instance_guard = if preview {
        None
    } else {
        match single_instance::elect_or_forward(new_window_flag, &paths) {
            single_instance::Election::Forwarded => return,
            single_instance::Election::Primary(guard) => Some(guard),
            single_instance::Election::Standalone => None,
        }
    };
    application.run(move |cx| {
        init(cx);
        cx.set_app_identity(
            if preview {
                "dev.markverse.writing-preview"
            } else {
                "dev.markverse.app"
            },
            "MarkVerse",
        );
        cx.on_action(move |_: &NewWindow, cx| {
            let restore_session = cx.windows().is_empty();
            let mut opts = options_for(preview, cx);
            if preview {
                opts.app_id = Some("dev.markverse.writing-preview".into());
            }
            gpui_kit::open_window(opts, cx, move |window, cx| {
                cx.new(|cx| Workbench::new_window(preview, restore_session, window, cx))
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
        cx.on_action(|_: &Quit, cx| quit_application(cx));
        if !preview {
            #[cfg(not(target_os = "windows"))]
            cx.set_dock_menu(dock_menu_items(crate::preferences::UiLanguage::ZhCn));
            #[cfg(target_os = "windows")]
            sync_os_jump_list(&[], crate::preferences::UiLanguage::ZhCn, cx);
        }
        cx.set_quit_mode(if cfg!(target_os = "macos") {
            QuitMode::Explicit
        } else {
            QuitMode::LastWindowClosed
        });
        apply_menus(crate::preferences::UiLanguage::ZhCn, cx);
        let mut options = options_for(preview, cx);
        if preview {
            options.app_id = Some("dev.markverse.writing-preview".into());
        }
        if !preview && markverse_win_jumplist::tray::is_supported() {
            let initial_labels = tray_labels_for(crate::preferences::UiLanguage::ZhCn);
            if let Ok((tray_handle, tray_rx)) = markverse_win_jumplist::tray::start(initial_labels)
            {
                let _ = TRAY_HANDLE.set(tray_handle.clone());
                let quit_tray = tray_handle.clone();
                cx.on_app_quit(move |_| {
                    quit_tray.shutdown();
                    async {}
                })
                .detach();
                cx.spawn(async move |cx| {
                    let _keep = tray_handle;
                    loop {
                        let ev = match tray_rx.try_recv() {
                            Ok(ev) => Some(ev),
                            Err(std::sync::mpsc::TryRecvError::Empty) => {
                                cx.background_executor()
                                    .timer(std::time::Duration::from_millis(50))
                                    .await;
                                continue;
                            }
                            Err(std::sync::mpsc::TryRecvError::Disconnected) => None,
                        };
                        let Some(ev) = ev else {
                            break;
                        };
                        cx.update(|cx| match ev {
                            markverse_win_jumplist::tray::TrayEvent::ToggleWindow => {
                                toggle_tray_window(false, cx);
                            }
                            markverse_win_jumplist::tray::TrayEvent::GlobalHotkey => {
                                toggle_tray_window(true, cx);
                            }
                            markverse_win_jumplist::tray::TrayEvent::NewDocument => {
                                restore_from_tray(cx);
                                if let Some((handle, view)) = active_workbench_window(cx) {
                                    let _ = handle.update(cx, |_, w, c| {
                                        view.update(c, |s, c| s.new_document_from_tray(w, c));
                                    });
                                }
                            }
                            markverse_win_jumplist::tray::TrayEvent::OpenDocument => {
                                restore_from_tray(cx);
                                if let Some((handle, view)) = active_workbench_window(cx) {
                                    let _ = handle.update(cx, |_, w, c| {
                                        view.update(c, |s, c| s.open_document_from_tray(w, c));
                                    });
                                }
                            }
                            markverse_win_jumplist::tray::TrayEvent::OpenRecent(path) => {
                                restore_from_tray(cx);
                                if let Some((handle, view)) = active_workbench_window(cx) {
                                    let _ = handle.update(cx, |_, w, c| {
                                        view.update(c, |s, c| {
                                            s.open_external(
                                                vec![std::path::PathBuf::from(path)],
                                                w,
                                                c,
                                            )
                                        });
                                    });
                                }
                            }
                            markverse_win_jumplist::tray::TrayEvent::OpenSettings => {
                                restore_from_tray(cx);
                                if let Some((handle, view)) = active_workbench_window(cx) {
                                    let _ = handle.update(cx, |_, w, c| {
                                        view.update(c, |s, c| s.open_settings_from_tray(w, c));
                                    });
                                }
                            }
                            markverse_win_jumplist::tray::TrayEvent::Quit => {
                                quit_application(cx);
                            }
                        });
                    }
                })
                .detach();
            }
        }
        if !preview && markverse_win_jumplist::quicklook::is_supported() {
            let initial_ql = crate::preferences::path()
                .and_then(|p| crate::preferences::Store::load(p).ok())
                .is_some_and(|(_, prefs)| prefs.windows_quicklook);
            if let Ok((ql_handle, ql_rx)) = markverse_win_jumplist::quicklook::start(initial_ql) {
                let _ = QUICKLOOK_HANDLE.set(ql_handle.clone());
                let quit_ql = ql_handle.clone();
                cx.on_app_quit(move |_| {
                    quit_ql.shutdown();
                    async {}
                })
                .detach();
                cx.spawn(async move |cx| {
                    let _keep = ql_handle;
                    loop {
                        let ev = match ql_rx.try_recv() {
                            Ok(ev) => Some(ev),
                            Err(std::sync::mpsc::TryRecvError::Empty) => {
                                cx.background_executor()
                                    .timer(std::time::Duration::from_millis(30))
                                    .await;
                                continue;
                            }
                            Err(std::sync::mpsc::TryRecvError::Disconnected) => None,
                        };
                        let Some(ev) = ev else {
                            break;
                        };
                        cx.update(|cx| match ev {
                            markverse_win_jumplist::quicklook::QuickLookEvent::Preview {
                                path,
                                source_hwnd,
                            } => {
                                quicklook_window::show_or_toggle(path, source_hwnd, cx);
                            }
                        });
                    }
                })
                .detach();
            }
        }
        let open_task = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| Workbench::new(preview, window, cx))
        });
        if !preview {
            let mut paths = paths;
            paths.extend(
                pending
                    .borrow_mut()
                    .drain(..)
                    .filter_map(|s| url::Url::parse(&s).ok().and_then(|u| u.to_file_path().ok())),
            );
            cx.spawn(async move |cx| {
                let (handle, view) = open_task.await.expect("无法打开 MarkVerse 窗口");
                let _ = cx.update_window(handle, |_, w, c| {
                    view.update(c, |s, c| s.open_external(paths, w, c))
                });
            })
            .detach();
            let async_cx = cx.to_async();
            if let Some(guard) = instance_guard {
                let single_instance::InstanceGuard { rx, cleanup } = guard;
                let quit_cleanup = cleanup.clone();
                cx.on_app_quit(move |cx| {
                    let quit_cleanup = quit_cleanup.clone();
                    cx.background_executor().spawn(async move {
                        quit_cleanup.remove_if_owned();
                    })
                })
                .detach();
                cx.spawn(async move |cx| {
                    let _keep_cleanup = cleanup;
                    loop {
                        let received = match rx.try_recv() {
                            Ok(msg) => Some(msg),
                            Err(std::sync::mpsc::TryRecvError::Empty) => {
                                cx.background_executor()
                                    .timer(std::time::Duration::from_millis(100))
                                    .await;
                                continue;
                            }
                            Err(std::sync::mpsc::TryRecvError::Disconnected) => None,
                        };
                        let Some((open_new_window, ipc_paths)) = received else {
                            break;
                        };
                        cx.update(|cx| open_paths_in_app(open_new_window, ipc_paths, cx));
                    }
                })
                .detach();
            }
            let callback = Box::new(move |urls: Vec<String>| {
                let mut async_cx = async_cx.clone();
                let paths: Vec<std::path::PathBuf> = urls
                    .iter()
                    .filter_map(|s| url::Url::parse(s).ok().and_then(|u| u.to_file_path().ok()))
                    .collect();
                if let Some((handle, view)) = async_cx.update(|cx| active_workbench_window(cx)) {
                    let _ = async_cx.update_window(handle, |_, w, c| {
                        if !paths.is_empty() {
                            view.update(c, |s, c| s.open_external(paths, w, c));
                        }
                        w.activate_window();
                        c.activate(true);
                    });
                } else {
                    async_cx.update(|cx| open_paths_in_app(true, paths, cx));
                }
            });
            *handler.borrow_mut() = Some(callback);
        } else {
            open_task.detach_and_log_err(cx);
        }
        cx.activate(true);
    });
}

#[cfg(test)]
mod shortcut_tests {
    use std::collections::HashSet;

    /// Verify that default keybindings across `MarkVerse` and `MarkVerseWriter`
    /// have zero intra-context duplicates and zero accidental cross-context
    /// shadowing on both macOS and Windows/Linux.
    #[test]
    fn default_keybindings_have_no_conflicts_on_macos_or_windows() {
        let common_app = ["f8", "f9", "f11", "ctrl-tab", "ctrl-shift-tab", "escape"];
        let mac_app = [
            "cmd-n",
            "cmd-o",
            "cmd-shift-o",
            "cmd-s",
            "cmd-shift-s",
            "cmd-alt-s",
            "cmd-w",
            "cmd-f",
            "cmd-,",
            "cmd-\\",
            "cmd-shift-n",
            "cmd-k",
            "cmd-p",
            "cmd-shift-p",
            "cmd-shift-e",
            "cmd-shift-m",
            "cmd-j",
            "cmd-l",
            "cmd-alt-f",
            "cmd-shift-f",
            "cmd-=",
            "cmd--",
            "cmd-shift-0",
            "cmd-/",
            "cmd-q",
        ];
        let win_app = [
            "ctrl-n",
            "ctrl-o",
            "ctrl-shift-o",
            "ctrl-s",
            "ctrl-shift-s",
            "ctrl-alt-s",
            "ctrl-w",
            "ctrl-f",
            "ctrl-,",
            "ctrl-\\",
            "ctrl-shift-n",
            "ctrl-k",
            "ctrl-p",
            "ctrl-shift-p",
            "ctrl-shift-e",
            "ctrl-shift-m",
            "ctrl-j",
            "ctrl-l",
            "ctrl-h",
            "ctrl-shift-f",
            "ctrl-=",
            "ctrl--",
            "ctrl-shift-0",
            "ctrl-/",
            "ctrl-q",
        ];

        let common_writer = [
            "left",
            "right",
            "up",
            "down",
            "shift-left",
            "shift-right",
            "shift-up",
            "shift-down",
            "home",
            "end",
            "shift-home",
            "shift-end",
            "pageup",
            "pagedown",
            "shift-pageup",
            "shift-pagedown",
            "backspace",
            "delete",
            "enter",
            "tab",
            "shift-tab",
            "escape",
            "alt-up",
            "alt-down",
            "shift-alt-up",
            "shift-alt-down",
            "alt-space",
            "alt-\\",
        ];
        let mac_writer = [
            "cmd-left",
            "cmd-right",
            "cmd-shift-left",
            "cmd-shift-right",
            "cmd-up",
            "cmd-down",
            "cmd-shift-up",
            "cmd-shift-down",
            "cmd-home",
            "cmd-end",
            "cmd-shift-home",
            "cmd-shift-end",
            "alt-left",
            "alt-right",
            "alt-shift-left",
            "alt-shift-right",
            "alt-backspace",
            "alt-delete",
            "cmd-backspace",
            "cmd-delete",
            "cmd-shift-backspace",
            "ctrl-a",
            "ctrl-e",
            "ctrl-k",
            "ctrl-h",
            "ctrl-d",
            "cmd-a",
            "cmd-c",
            "cmd-x",
            "cmd-v",
            "cmd-shift-v",
            "cmd-z",
            "cmd-shift-z",
            "cmd-b",
            "cmd-i",
            "cmd-u",
            "cmd-e",
            "cmd-shift-x",
            "cmd-shift-h",
            "cmd-enter",
            "cmd-0",
            "cmd-1",
            "cmd-2",
            "cmd-3",
            "cmd-4",
            "cmd-5",
            "cmd-6",
            "cmd-shift-k",
        ];
        let win_writer = [
            "ctrl-home",
            "ctrl-end",
            "ctrl-shift-home",
            "ctrl-shift-end",
            "ctrl-left",
            "ctrl-right",
            "ctrl-shift-left",
            "ctrl-shift-right",
            "ctrl-backspace",
            "ctrl-delete",
            "ctrl-shift-backspace",
            "ctrl-shift-delete",
            "ctrl-a",
            "ctrl-c",
            "ctrl-x",
            "ctrl-v",
            "ctrl-shift-v",
            "ctrl-z",
            "ctrl-shift-z",
            "ctrl-y",
            "ctrl-b",
            "ctrl-i",
            "ctrl-u",
            "ctrl-e",
            "ctrl-shift-x",
            "ctrl-shift-h",
            "ctrl-enter",
            "ctrl-0",
            "ctrl-1",
            "ctrl-2",
            "ctrl-3",
            "ctrl-4",
            "ctrl-5",
            "ctrl-6",
            "ctrl-shift-k",
        ];

        for (label, app_os, writer_os) in [
            ("macOS", &mac_app[..], &mac_writer[..]),
            ("Windows/Linux", &win_app[..], &win_writer[..]),
        ] {
            let mut app_set = HashSet::new();
            for &k in common_app.iter().chain(app_os.iter()) {
                assert!(
                    app_set.insert(k),
                    "duplicate MarkVerse binding on {label}: {k}"
                );
            }
            let mut writer_set = HashSet::new();
            for &k in common_writer.iter().chain(writer_os.iter()) {
                assert!(
                    writer_set.insert(k),
                    "duplicate MarkVerseWriter binding on {label}: {k}"
                );
                if k != "escape" {
                    assert!(
                        !app_set.contains(k),
                        "MarkVerseWriter shadows MarkVerse binding on {label}: {k}"
                    );
                }
            }
        }

        // Also verify CUSTOMIZABLE_SHORTCUTS have zero duplicate defaults on either OS.
        let mut custom_mac = HashSet::new();
        let mut custom_win = HashSet::new();
        for spec in crate::preferences::CUSTOMIZABLE_SHORTCUTS {
            assert!(
                custom_mac.insert(spec.default_mac),
                "duplicate customizable macOS default: {}",
                spec.default_mac
            );
            assert!(
                custom_win.insert(spec.default_win),
                "duplicate customizable Windows default: {}",
                spec.default_win
            );
        }
    }
}
