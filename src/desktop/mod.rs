mod ai_actions;
mod ai_drawer;
pub mod assets;
mod controls;
mod highlight;
mod html_preview;
mod math_preview;
mod media_actions;
mod mermaid_preview;
mod navigation;
mod panels;
pub(super) mod platform;
mod prose_view;
mod recovery;
mod settings_view;
mod single_instance;
pub mod theme;
mod ui;
mod views;
mod workbench;
pub mod writer;

use gpui_kit::{component::TitleBar, *};
use theme::THEME_FAMILIES;
pub use workbench::Workbench;

actions!(
    markverse,
    [
        NewDocument,
        NewWindow,
        OpenDocument,
        OpenFolder,
        SaveDocument,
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
        ZoomIn,
        ZoomOut,
        ZoomReset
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

pub fn init(cx: &mut App) {
    gpui_kit::init(cx);
    THEME_FAMILIES[0].light.apply(None, cx);
    writer::bind(cx);
    for modifier in ["cmd", "ctrl"] {
        cx.bind_keys([
            KeyBinding::new(
                if modifier == "cmd" { "cmd-n" } else { "ctrl-n" },
                NewDocument,
                Some("MarkVerse"),
            ),
            KeyBinding::new(
                if modifier == "cmd" { "cmd-o" } else { "ctrl-o" },
                OpenDocument,
                Some("MarkVerse"),
            ),
            KeyBinding::new(
                if modifier == "cmd" {
                    "cmd-shift-o"
                } else {
                    "ctrl-shift-o"
                },
                OpenFolder,
                Some("MarkVerse"),
            ),
            KeyBinding::new(
                if modifier == "cmd" { "cmd-s" } else { "ctrl-s" },
                SaveDocument,
                Some("MarkVerse"),
            ),
            KeyBinding::new(
                if modifier == "cmd" {
                    "cmd-shift-s"
                } else {
                    "ctrl-shift-s"
                },
                SaveAsDocument,
                Some("MarkVerse"),
            ),
            KeyBinding::new(
                if modifier == "cmd" { "cmd-w" } else { "ctrl-w" },
                CloseDocument,
                Some("MarkVerse"),
            ),
            KeyBinding::new(
                if modifier == "cmd" { "cmd-f" } else { "ctrl-f" },
                Search,
                Some("MarkVerse"),
            ),
            KeyBinding::new(
                if modifier == "cmd" { "cmd-," } else { "ctrl-," },
                Appearance,
                Some("MarkVerse"),
            ),
            KeyBinding::new(
                if modifier == "cmd" {
                    "cmd-\\"
                } else {
                    "ctrl-\\"
                },
                ToggleSidebar,
                Some("MarkVerse"),
            ),
        ]);
    }
    cx.bind_keys([
        KeyBinding::new("cmd-shift-n", NewWindow, Some("MarkVerse")),
        KeyBinding::new("ctrl-shift-n", NewWindow, Some("MarkVerse")),
        KeyBinding::new("cmd-k", EditLink, Some("MarkVerse")),
        KeyBinding::new("ctrl-k", EditLink, Some("MarkVerse")),
        KeyBinding::new("cmd-p", CommandPalette, Some("MarkVerse")),
        KeyBinding::new("ctrl-p", CommandPalette, Some("MarkVerse")),
        KeyBinding::new("cmd-shift-p", CommandPalette, Some("MarkVerse")),
        KeyBinding::new("ctrl-shift-p", CommandPalette, Some("MarkVerse")),
        KeyBinding::new("cmd-shift-e", ExportHtml, Some("MarkVerse")),
        KeyBinding::new("ctrl-shift-e", ExportHtml, Some("MarkVerse")),
        KeyBinding::new("f8", ToggleParagraphFocus, Some("MarkVerse")),
        KeyBinding::new("f9", ToggleTypewriter, Some("MarkVerse")),
        KeyBinding::new("f11", ToggleFocusMode, Some("MarkVerse")),
        KeyBinding::new("cmd-shift-m", ToggleSource, Some("MarkVerse")),
        KeyBinding::new("ctrl-shift-m", ToggleSource, Some("MarkVerse")),
        KeyBinding::new("cmd-j", ToggleAiDrawer, Some("MarkVerse")),
        KeyBinding::new("ctrl-j", ToggleAiDrawer, Some("MarkVerse")),
        KeyBinding::new("cmd-l", ToggleAiDrawer, Some("MarkVerse")),
        KeyBinding::new("ctrl-l", ToggleAiDrawer, Some("MarkVerse")),
        KeyBinding::new("ctrl-h", OpenReplace, Some("MarkVerse")),
        KeyBinding::new("cmd-alt-f", OpenReplace, Some("MarkVerse")),
        KeyBinding::new("ctrl-shift-f", FolderSearch, Some("MarkVerse")),
        KeyBinding::new("cmd-shift-f", FolderSearch, Some("MarkVerse")),
        KeyBinding::new("cmd-q", Quit, Some("MarkVerse")),
        KeyBinding::new("ctrl-q", Quit, Some("MarkVerse")),
        KeyBinding::new("cmd-=", ZoomIn, Some("MarkVerse")),
        KeyBinding::new("ctrl-=", ZoomIn, Some("MarkVerse")),
        KeyBinding::new("cmd--", ZoomOut, Some("MarkVerse")),
        KeyBinding::new("ctrl--", ZoomOut, Some("MarkVerse")),
        KeyBinding::new("cmd-0", ZoomReset, Some("MarkVerse")),
        KeyBinding::new("ctrl-0", ZoomReset, Some("MarkVerse")),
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
        // When using default (no user override), keep both cmd/ctrl aliases working cross-platform.
        if !overrides.contains_key(spec.id) && spec.default_mac != spec.default_win {
            let alt = if effective == spec.default_win {
                spec.default_mac
            } else {
                spec.default_win
            };
            bind_one(alt, &mut bindings);
            bound_keys.push(alt);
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
            MenuItem::action(t.menu_save_as, SaveAsDocument),
            MenuItem::action(t.menu_export_html, ExportHtml),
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
        ]),
        Menu::new(t.menu_view).items([
            MenuItem::action(t.menu_toggle_sidebar, ToggleSidebar),
            MenuItem::action(t.menu_ai_drawer, ToggleAiDrawer),
            MenuItem::action(t.menu_toggle_source, ToggleSource),
            MenuItem::separator(),
            MenuItem::action(t.menu_paragraph_focus, ToggleParagraphFocus),
            MenuItem::action(t.menu_typewriter, ToggleTypewriter),
            MenuItem::separator(),
            MenuItem::action(t.menu_command_palette, CommandPalette),
        ]),
    ]);
}

pub fn options(cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Maximized(Bounds::centered(
            None,
            size(px(1320.), px(840.)),
            cx,
        ))),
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
            let mut opts = options(cx);
            if preview {
                opts.app_id = Some("dev.markverse.writing-preview".into());
            }
            let _ = gpui_kit::open_window(opts, cx, |window, cx| {
                cx.new(|cx| Workbench::new(preview, window, cx))
            });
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
    if !preview && single_instance::try_forward_to_existing(new_window_flag, &paths) {
        return;
    }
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
            let mut opts = options(cx);
            if preview {
                opts.app_id = Some("dev.markverse.writing-preview".into());
            }
            let _ = gpui_kit::open_window(opts, cx, |window, cx| {
                cx.new(|cx| Workbench::new_window(preview, false, window, cx))
            });
            cx.activate(true);
        });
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
        let mut options = options(cx);
        if preview {
            options.app_id = Some("dev.markverse.writing-preview".into());
        }
        let (handle, view) = gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| Workbench::new(preview, window, cx))
        })
        .expect("无法打开 MarkVerse 窗口");
        if !preview {
            let mut paths = paths;
            paths.extend(
                pending
                    .borrow_mut()
                    .drain(..)
                    .filter_map(|s| url::Url::parse(&s).ok().and_then(|u| u.to_file_path().ok())),
            );
            let _ = handle.update(cx, |_, w, c| {
                view.update(c, |s, c| s.open_external(paths, w, c))
            });
            let async_cx = cx.to_async();
            if let Some(rx) = single_instance::start_listener() {
                let ipc_view = view.downgrade();
                cx.spawn(async move |cx| {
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
                        let needs_new_window = open_new_window || ipc_view.upgrade().is_none();
                        if needs_new_window {
                            cx.update(|cx| {
                                let opts = self::options(cx);
                                let opened = gpui_kit::open_window(opts, cx, |window, cx| {
                                    cx.new(|cx| Workbench::new_window(false, false, window, cx))
                                });
                                if let Ok((new_handle, new_view)) = opened
                                    && !ipc_paths.is_empty()
                                {
                                    let _ = new_handle.update(cx, |_, w, c| {
                                        new_view.update(c, |s, c| s.open_external(ipc_paths, w, c))
                                    });
                                }
                                cx.activate(true);
                            });
                        } else if let Some(view) = ipc_view.upgrade() {
                            let _ = cx.update_window(handle, |_, w, c| {
                                if !ipc_paths.is_empty() {
                                    view.update(c, |s, c| s.open_external(ipc_paths, w, c));
                                }
                                w.activate_window();
                                c.activate(true);
                            });
                        }
                    }
                })
                .detach();
            }
            let url_view = view.downgrade();
            let callback = Box::new(move |urls: Vec<String>| {
                let mut async_cx = async_cx.clone();
                let paths: Vec<std::path::PathBuf> = urls
                    .iter()
                    .filter_map(|s| url::Url::parse(s).ok().and_then(|u| u.to_file_path().ok()))
                    .collect();
                if let Some(view) = url_view.upgrade() {
                    let _ = async_cx.update_window(handle, |_, w, c| {
                        view.update(c, |s, c| s.open_external(paths, w, c))
                    });
                } else {
                    async_cx.update(|cx| {
                        let opts = self::options(cx);
                        let opened = gpui_kit::open_window(opts, cx, |window, cx| {
                            cx.new(|cx| Workbench::new_window(false, false, window, cx))
                        });
                        if let Ok((new_handle, new_view)) = opened
                            && !paths.is_empty()
                        {
                            let _ = new_handle.update(cx, |_, w, c| {
                                new_view.update(c, |s, c| s.open_external(paths, w, c))
                            });
                        }
                        cx.activate(true);
                    });
                }
            });
            *handler.borrow_mut() = Some(callback);
        }
        cx.activate(true);
    });
}
