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
#[cfg(not(target_os = "windows"))]
pub(super) fn dock_menu_items() -> Vec<MenuItem> {
    vec![MenuItem::action("新建窗口", NewWindow)]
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

pub(super) fn sync_os_jump_list(recent: &[String], cx: &App) {
    #[cfg(target_os = "windows")]
    {
        let files: Vec<std::path::PathBuf> = dedup_recent_paths(recent.to_vec(), 10)
            .into_iter()
            .map(std::path::PathBuf::from)
            .collect();
        let tasks = vec![markverse_win_jumplist::JumpTask {
            title: "新建窗口".into(),
            description: "打开一个新的 MarkVerse 窗口".into(),
            args: "--new-window".into(),
        }];
        cx.background_executor()
            .spawn(async move {
                if let Err(err) = markverse_win_jumplist::update_jump_list(
                    "dev.markverse.app",
                    "最近",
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
        let _ = (recent, cx);
    }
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
            cx.set_dock_menu(dock_menu_items());
            #[cfg(target_os = "windows")]
            sync_os_jump_list(&[], cx);
        }
        cx.set_quit_mode(if cfg!(target_os = "macos") {
            QuitMode::Explicit
        } else {
            QuitMode::LastWindowClosed
        });
        cx.set_menus([
            Menu::new("MarkVerse").items([
                MenuItem::action("设置…", Appearance),
                MenuItem::separator(),
                MenuItem::action("退出 MarkVerse", Quit),
            ]),
            Menu::new("文件").items([
                MenuItem::action("新建文档", NewDocument),
                MenuItem::action("新建窗口", NewWindow),
                MenuItem::separator(),
                MenuItem::action("打开文档…", OpenDocument),
                MenuItem::action("打开文件夹…", OpenFolder),
                MenuItem::separator(),
                MenuItem::action("保存", SaveDocument),
                MenuItem::action("另存为…", SaveAsDocument),
                MenuItem::action("导出为 HTML…", ExportHtml),
                MenuItem::separator(),
                MenuItem::action("关闭文档", CloseDocument),
            ]),
            Menu::new("编辑").items([
                MenuItem::action("撤销", writer::Undo),
                MenuItem::action("重做", writer::Redo),
                MenuItem::separator(),
                MenuItem::action("剪切", writer::Cut),
                MenuItem::action("复制", writer::Copy),
                MenuItem::action("粘贴", writer::Paste),
                MenuItem::action("全选", writer::SelectAll),
                MenuItem::separator(),
                MenuItem::action("查找与替换", Search),
            ]),
            Menu::new("视图").items([
                MenuItem::action("切换文件栏", ToggleSidebar),
                MenuItem::action("AI 伴写对话", ToggleAiDrawer),
                MenuItem::action("切换 Markdown 源码", ToggleSource),
                MenuItem::separator(),
                MenuItem::action("段落聚焦模式", ToggleParagraphFocus),
                MenuItem::action("打字机模式", ToggleTypewriter),
                MenuItem::separator(),
                MenuItem::action("全局命令面板…", CommandPalette),
            ]),
        ]);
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
                let ipc_view = view.clone();
                let rx = std::sync::Arc::new(std::sync::Mutex::new(rx));
                cx.spawn(async move |cx| {
                    loop {
                        let rx_bg = rx.clone();
                        let received =
                            cx.background_executor()
                                .spawn(async move {
                                    rx_bg.lock().ok().and_then(|guard| guard.recv().ok())
                                })
                                .await;
                        let Some((open_new_window, ipc_paths)) = received else {
                            break;
                        };
                        if open_new_window {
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
                        } else {
                            let _ = cx.update_window(handle, |_, w, c| {
                                if !ipc_paths.is_empty() {
                                    ipc_view.update(c, |s, c| s.open_external(ipc_paths, w, c));
                                }
                                w.activate_window();
                                c.activate(true);
                            });
                        }
                    }
                })
                .detach();
            }
            let callback = Box::new(move |urls: Vec<String>| {
                let mut async_cx = async_cx.clone();
                let paths = urls
                    .iter()
                    .filter_map(|s| url::Url::parse(s).ok().and_then(|u| u.to_file_path().ok()))
                    .collect();
                let _ = async_cx.update_window(handle, |_, w, c| {
                    view.update(c, |s, c| s.open_external(paths, w, c))
                });
            });
            *handler.borrow_mut() = Some(callback);
        }
        cx.activate(true);
    });
}
