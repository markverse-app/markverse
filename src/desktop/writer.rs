use super::assets::icon;
use super::controls::IconButton;
use super::theme::Palette;
use crate::markdown::Block;
use crate::{
    document::{Selection, utf16_to_byte},
    editing::Editor,
};
use gpui_kit::{
    base::motion::{Presence, Transition},
    component::{
        ActiveTheme, Sizable,
        button::{Button, ButtonVariants},
        scroll::ScrollableElement,
    },
    prelude::*,
    *,
};
use std::{cell::RefCell, ops::Range, rc::Rc, time::Duration};

actions!(
    markverse_writer,
    [
        Left,
        Right,
        Up,
        Down,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        Home,
        End,
        SelectHome,
        SelectEnd,
        DocumentHome,
        DocumentEnd,
        SelectAll,
        Backspace,
        Delete,
        WordLeft,
        WordRight,
        SelectWordLeft,
        SelectWordRight,
        DeleteWordBackward,
        DeleteWordForward,
        Enter,
        Tab,
        Escape,
        Copy,
        Cut,
        Paste,
        PastePlainText,
        Undo,
        Redo,
        Bold,
        Italic,
        InlineCode,
        Strike,
        Outdent,
        ToggleTask,
        Paragraph,
        HeadingOne,
        HeadingTwo,
        HeadingThree,
        HeadingFour,
        HeadingFive,
        HeadingSix,
        MoveBlockUp,
        MoveBlockDown,
        InlineAi,
        GhostContinue
    ]
);

pub fn bind(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("left", Left, Some("MarkVerseWriter")),
        KeyBinding::new("right", Right, Some("MarkVerseWriter")),
        KeyBinding::new("up", Up, Some("MarkVerseWriter")),
        KeyBinding::new("down", Down, Some("MarkVerseWriter")),
        KeyBinding::new("shift-left", SelectLeft, Some("MarkVerseWriter")),
        KeyBinding::new("shift-right", SelectRight, Some("MarkVerseWriter")),
        KeyBinding::new("shift-up", SelectUp, Some("MarkVerseWriter")),
        KeyBinding::new("shift-down", SelectDown, Some("MarkVerseWriter")),
        KeyBinding::new("home", Home, Some("MarkVerseWriter")),
        KeyBinding::new("end", End, Some("MarkVerseWriter")),
        KeyBinding::new("shift-home", SelectHome, Some("MarkVerseWriter")),
        KeyBinding::new("shift-end", SelectEnd, Some("MarkVerseWriter")),
        KeyBinding::new("backspace", Backspace, Some("MarkVerseWriter")),
        KeyBinding::new("delete", Delete, Some("MarkVerseWriter")),
        KeyBinding::new("ctrl-left", WordLeft, Some("MarkVerseWriter")),
        KeyBinding::new("ctrl-right", WordRight, Some("MarkVerseWriter")),
        KeyBinding::new("alt-left", WordLeft, Some("MarkVerseWriter")),
        KeyBinding::new("alt-right", WordRight, Some("MarkVerseWriter")),
        KeyBinding::new("ctrl-shift-left", SelectWordLeft, Some("MarkVerseWriter")),
        KeyBinding::new("ctrl-shift-right", SelectWordRight, Some("MarkVerseWriter")),
        KeyBinding::new("alt-shift-left", SelectWordLeft, Some("MarkVerseWriter")),
        KeyBinding::new("alt-shift-right", SelectWordRight, Some("MarkVerseWriter")),
        KeyBinding::new(
            "ctrl-backspace",
            DeleteWordBackward,
            Some("MarkVerseWriter"),
        ),
        KeyBinding::new("ctrl-delete", DeleteWordForward, Some("MarkVerseWriter")),
        KeyBinding::new("alt-backspace", DeleteWordBackward, Some("MarkVerseWriter")),
        KeyBinding::new("alt-delete", DeleteWordForward, Some("MarkVerseWriter")),
        KeyBinding::new("enter", Enter, Some("MarkVerseWriter")),
        KeyBinding::new("tab", Tab, Some("MarkVerseWriter")),
        KeyBinding::new("shift-tab", Outdent, Some("MarkVerseWriter")),
        KeyBinding::new("cmd-enter", ToggleTask, Some("MarkVerseWriter")),
        KeyBinding::new("ctrl-enter", ToggleTask, Some("MarkVerseWriter")),
        KeyBinding::new("cmd-shift-x", Strike, Some("MarkVerseWriter")),
        KeyBinding::new("ctrl-shift-x", Strike, Some("MarkVerseWriter")),
        KeyBinding::new("escape", Escape, Some("MarkVerseWriter")),
        KeyBinding::new("cmd-0", Paragraph, Some("MarkVerseWriter")),
        KeyBinding::new("ctrl-0", Paragraph, Some("MarkVerseWriter")),
        KeyBinding::new("cmd-1", HeadingOne, Some("MarkVerseWriter")),
        KeyBinding::new("ctrl-1", HeadingOne, Some("MarkVerseWriter")),
        KeyBinding::new("cmd-2", HeadingTwo, Some("MarkVerseWriter")),
        KeyBinding::new("ctrl-2", HeadingTwo, Some("MarkVerseWriter")),
        KeyBinding::new("cmd-3", HeadingThree, Some("MarkVerseWriter")),
        KeyBinding::new("ctrl-3", HeadingThree, Some("MarkVerseWriter")),
        KeyBinding::new("cmd-4", HeadingFour, Some("MarkVerseWriter")),
        KeyBinding::new("ctrl-4", HeadingFour, Some("MarkVerseWriter")),
        KeyBinding::new("cmd-5", HeadingFive, Some("MarkVerseWriter")),
        KeyBinding::new("ctrl-5", HeadingFive, Some("MarkVerseWriter")),
        KeyBinding::new("cmd-6", HeadingSix, Some("MarkVerseWriter")),
        KeyBinding::new("ctrl-6", HeadingSix, Some("MarkVerseWriter")),
        KeyBinding::new("alt-up", MoveBlockUp, Some("MarkVerseWriter")),
        KeyBinding::new("alt-down", MoveBlockDown, Some("MarkVerseWriter")),
        KeyBinding::new("ctrl-y", Redo, Some("MarkVerseWriter")),
        KeyBinding::new("cmd-shift-v", PastePlainText, Some("MarkVerseWriter")),
        KeyBinding::new("ctrl-shift-v", PastePlainText, Some("MarkVerseWriter")),
        KeyBinding::new("cmd-shift-k", InlineAi, Some("MarkVerseWriter")),
        KeyBinding::new("ctrl-shift-k", InlineAi, Some("MarkVerseWriter")),
        KeyBinding::new("alt-space", InlineAi, Some("MarkVerseWriter")),
        KeyBinding::new("alt-\\", GhostContinue, Some("MarkVerseWriter")),
    ]);
    for modifier in ["cmd", "ctrl"] {
        cx.bind_keys([
            KeyBinding::new(
                if modifier == "cmd" { "cmd-a" } else { "ctrl-a" },
                SelectAll,
                Some("MarkVerseWriter"),
            ),
            KeyBinding::new(
                if modifier == "cmd" { "cmd-c" } else { "ctrl-c" },
                Copy,
                Some("MarkVerseWriter"),
            ),
            KeyBinding::new(
                if modifier == "cmd" { "cmd-x" } else { "ctrl-x" },
                Cut,
                Some("MarkVerseWriter"),
            ),
            KeyBinding::new(
                if modifier == "cmd" { "cmd-v" } else { "ctrl-v" },
                Paste,
                Some("MarkVerseWriter"),
            ),
            KeyBinding::new(
                if modifier == "cmd" { "cmd-z" } else { "ctrl-z" },
                Undo,
                Some("MarkVerseWriter"),
            ),
            KeyBinding::new(
                if modifier == "cmd" {
                    "cmd-shift-z"
                } else {
                    "ctrl-shift-z"
                },
                Redo,
                Some("MarkVerseWriter"),
            ),
            KeyBinding::new(
                if modifier == "cmd" { "cmd-b" } else { "ctrl-b" },
                Bold,
                Some("MarkVerseWriter"),
            ),
            KeyBinding::new(
                if modifier == "cmd" { "cmd-i" } else { "ctrl-i" },
                Italic,
                Some("MarkVerseWriter"),
            ),
            KeyBinding::new(
                if modifier == "cmd" { "cmd-e" } else { "ctrl-e" },
                InlineCode,
                Some("MarkVerseWriter"),
            ),
            KeyBinding::new(
                if modifier == "cmd" {
                    "cmd-home"
                } else {
                    "ctrl-home"
                },
                DocumentHome,
                Some("MarkVerseWriter"),
            ),
            KeyBinding::new(
                if modifier == "cmd" {
                    "cmd-end"
                } else {
                    "ctrl-end"
                },
                DocumentEnd,
                Some("MarkVerseWriter"),
            ),
        ]);
    }
}

pub enum Changed {
    Text,
    Selection,
    Code(usize),
    Link,
    OpenTarget(String),
    ContextMenu(Point<Pixels>),
    PasteImage(crate::media::ImagePayload),
    PasteImageFiles(Vec<std::path::PathBuf>),
    PickImage,
    Lightbox {
        path: std::path::PathBuf,
        caption: String,
        url: String,
    },
    InlineAiRun {
        generation: u64,
        extra_system: String,
        messages: Vec<crate::ai::ChatMessage>,
        temperature_cap: Option<f32>,
        abort: crate::ai::AbortHandle,
    },
    GhostContinueRun {
        generation: u64,
        extra_system: String,
        messages: Vec<crate::ai::ChatMessage>,
        temperature_cap: Option<f32>,
        abort: crate::ai::AbortHandle,
    },
    EnterWriteMode,
    AskAiSelection,
    ReadOnlyHint,
}
impl EventEmitter<Changed> for Writer {}

#[derive(Clone, Copy)]
pub(super) struct ScrollAnim {
    pub(super) start_y: f32,
    pub(super) target_y: f32,
    pub(super) started_at: std::time::Instant,
    pub(super) duration: std::time::Duration,
}

type CachedHeadings = (u64, bool, Vec<(usize, u8, String)>);

pub struct Writer {
    pub editor: Editor,
    pub prose: crate::prose_engine::ProseEngine,
    synced_prose_revision: u64,
    synced_doc_revision: u64,
    pub palette: Palette,
    pub prose_size: f32,
    pub line_height_ratio: f32,
    pub code_size: f32,
    pub column: f32,
    pub read_only: bool,
    pub serif: bool,
    pub prose_font: crate::preferences::ProseFont,
    pub prose_font_family: String,
    pub code_font_family: String,
    pub auto_pairs: bool,
    pub tab_size: u8,
    pub paragraph_focus: bool,
    pub typewriter: bool,
    pub base_dir: Option<std::path::PathBuf>,
    pub image_cache: crate::media::RemoteImageCache,
    pub load_remote_images: bool,
    pub ai_enabled: bool,
    pub language: crate::preferences::UiLanguage,
    focus: FocusHandle,
    pub(super) scroll: ScrollHandle,
    layout: Vec<Row>,
    pub(super) prose_layout: Rc<RefCell<super::prose_view::ProseLayout>>,
    pub(super) hovered_block: Option<usize>,
    pub(super) selected_image: Option<usize>,
    pub(super) image_dims:
        RefCell<std::collections::HashMap<std::path::PathBuf, Option<(u32, u32)>>>,
    cached_stats: RefCell<Option<(u64, crate::document::DocumentStats, bool)>>,
    cached_headings: RefCell<Option<CachedHeadings>>,
    pub(super) block_drag: Option<super::prose_view::BlockDrag>,
    pub(super) inline_ai: Option<crate::ai::InlineAiSession>,
    pub(super) inline_ai_prompt: Option<Entity<gpui_kit::component::input::TextareaState>>,
    pub(super) inline_ai_input_open: bool,
    pub(super) inline_ai_refine_open: bool,
    pub(super) inline_ai_diff_open: bool,
    pub(super) inline_ai_morph: Option<(std::time::Instant, f32, f32)>,
    pub(super) inline_ai_refine_morph: Option<(std::time::Instant, f32, f32)>,
    inline_ai_prompt_sub: Option<Subscription>,
    pub(super) text_color_picker:
        Option<Entity<gpui_kit::component::color_picker::ColorPickerState>>,
    pub(super) bg_color_picker: Option<Entity<gpui_kit::component::color_picker::ColorPickerState>>,
    pub(super) bubble_color_open: bool,
    _color_picker_subs: Vec<Subscription>,
    pub(super) ghost_ink: Option<crate::ai::GhostInkSession>,
    pub(super) ai_generation: u64,
    pub(super) ai_settle_flash: Option<(usize, std::time::Instant)>,
    pub(super) prose_overlay_dirty: bool,
    bounds: Bounds<Pixels>,
    pub(super) dragging: bool,
    pub(super) suppress_bubble: bool,
    pub(super) reveal: bool,
    pub(super) jump_to_top: bool,
    pub(super) scroll_anim: Option<ScrollAnim>,
    pub(super) heading_flash: Option<(usize, std::time::Instant)>,
    preferred_x: Option<Pixels>,
    pub(super) slash: Option<usize>,
    pub(super) table_picker: bool,
    pub(super) slash_table_dims: (usize, usize),
    slash_scroll: ScrollHandle,
    slash_resume: bool,
    pub(super) blink_on: bool,
    last_focused: bool,
    pub(super) caret_placed: bool,
    pub(super) caret_downstream: bool,
    last_typing: Option<(std::time::Instant, u64, usize)>,
    pub(super) copied_code: Option<(usize, std::time::Instant)>,
    pub(super) highlights: crate::desktop::highlight::Highlights,
    _blink: Task<()>,
}

#[derive(Clone)]
struct Row {
    range: Range<usize>,
    shape: Rc<WrappedLine>,
    origin: Point<Pixels>,
    height: Pixels,
    line_height: Pixels,
    font_size: Pixels,
    block: Block,
    marker: Option<Rc<WrappedLine>>,
    width: Pixels,
    thematic_break: bool,
    table_index: Option<usize>,
    image_index: Option<usize>,
    line_no: Option<usize>,
}

pub struct BlockEntry {
    pub group: &'static str,
    pub icon: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub keywords: &'static str,
    pub hint: &'static str,
    pub prefix: &'static str,
    pub suffix: &'static str,
}

pub const BLOCKS: [BlockEntry; 14] = [
    BlockEntry {
        group: "基础块",
        icon: "paragraph",
        title: "普通段落",
        description: "开始书写普通正文",
        keywords: "普通段落 paragraph p text",
        hint: if cfg!(target_os = "macos") {
            "⌘0"
        } else {
            "Ctrl+0"
        },
        prefix: "",
        suffix: "",
    },
    BlockEntry {
        group: "基础块",
        icon: "h1",
        title: "标题 1",
        description: "文档主标题或大章节",
        keywords: "一级标题 标题1 heading 1 h1 title",
        hint: if cfg!(target_os = "macos") {
            "⌘1"
        } else {
            "Ctrl+1"
        },
        prefix: "# ",
        suffix: "",
    },
    BlockEntry {
        group: "基础块",
        icon: "h2",
        title: "标题 2",
        description: "小节标题，自动收录大纲",
        keywords: "二级标题 标题2 heading 2 h2",
        hint: if cfg!(target_os = "macos") {
            "⌘2"
        } else {
            "Ctrl+2"
        },
        prefix: "## ",
        suffix: "",
    },
    BlockEntry {
        group: "基础块",
        icon: "h3",
        title: "标题 3",
        description: "次级段落小标题",
        keywords: "三级标题 标题3 heading 3 h3",
        hint: if cfg!(target_os = "macos") {
            "⌘3"
        } else {
            "Ctrl+3"
        },
        prefix: "### ",
        suffix: "",
    },
    BlockEntry {
        group: "列表",
        icon: "list",
        title: "无序列表",
        description: "要点符号列表，支持嵌套",
        keywords: "无序列表 bullet list ul",
        hint: "-",
        prefix: "- ",
        suffix: "",
    },
    BlockEntry {
        group: "列表",
        icon: "numbered-list",
        title: "有序列表",
        description: "自动递增编号的步骤列表",
        keywords: "有序列表 numbered list ol",
        hint: "1.",
        prefix: "1. ",
        suffix: "",
    },
    BlockEntry {
        group: "基础块",
        icon: "quote",
        title: "引用块",
        description: "引用摘录，支持 [!TIP] 提示卡片",
        keywords: "引用 quote blockquote callout tip note",
        hint: ">",
        prefix: "> ",
        suffix: "",
    },
    BlockEntry {
        group: "插入",
        icon: "code",
        title: "代码块",
        description: "带行号与语法高亮的代码卡片",
        keywords: "代码块 code block fence",
        hint: "```",
        prefix: "```\n",
        suffix: "\n```",
    },
    BlockEntry {
        group: "列表",
        icon: "task-list",
        title: "任务列表",
        description: "可点击勾选的待办清单",
        keywords: "任务列表 待办 task list todo check",
        hint: "[]",
        prefix: "- [ ] ",
        suffix: "",
    },
    BlockEntry {
        group: "插入",
        icon: "divider",
        title: "水平分割线",
        description: "在章节之间插入极细水平线",
        keywords: "分割线 水平分割线 divider hr rule line",
        hint: "---",
        prefix: "---",
        suffix: "",
    },
    BlockEntry {
        group: "插入",
        icon: "table",
        title: "表格",
        description: "可原地编辑的多列结构化表格",
        keywords: "表格 table grid",
        hint: "| |",
        prefix: "| 列 1 | 列 2 |\n| --- | --- |\n| ",
        suffix: " |  |",
    },
    BlockEntry {
        group: "插入",
        icon: "image",
        title: "图片",
        description: "从本地选择图片并按配置存储或上传 S3",
        keywords: "图片 图像 image img photo picture",
        hint: "![ ]",
        prefix: "![图片](",
        suffix: ")",
    },
    BlockEntry {
        group: "插入",
        icon: "sparkles",
        title: "AI 写作",
        description: "根据上下文起草段落、整理结构或生成表格",
        keywords: "ai 写作 起草 续写 润色 助手 write draft sparkles",
        #[cfg(target_os = "macos")]
        hint: "⇧⌘K",
        #[cfg(not(target_os = "macos"))]
        hint: "Ctrl+Shift+K",
        prefix: "",
        suffix: "",
    },
    BlockEntry {
        group: "插入",
        icon: "math",
        title: "数学公式",
        description: "LaTeX 块级公式，支持实时 2D 排版预览",
        keywords: "数学公式 公式 math latex equation formula $$ tex",
        hint: "$$",
        prefix: "$$\n",
        suffix: "\n$$",
    },
];

/// Display order for the grouped `/` Slash Menu (Pinned AI -> Style -> Lists -> Insert),
/// preserving `BLOCKS` indices and top Style muscle-memory positions.
const SLASH_ORDER: [usize; 14] = [12, 0, 1, 2, 3, 6, 4, 5, 8, 11, 7, 13, 10, 9];

pub fn localized_block_group(index: usize, lang: crate::preferences::UiLanguage) -> &'static str {
    let t = crate::i18n::t(lang);
    match BLOCKS.get(index).map(|b| b.group).unwrap_or("") {
        "基础块" => t.slash_group_basic,
        "列表" => t.slash_group_list,
        "插入" => t.slash_group_insert,
        other => other,
    }
}

pub fn localized_block_title(index: usize, lang: crate::preferences::UiLanguage) -> &'static str {
    let t = crate::i18n::t(lang);
    match index {
        0 => t.block_p_title,
        1 => t.ph_heading_1,
        2 => t.ph_heading_2,
        3 => t.ph_heading_3,
        4 => t.block_ul_title,
        5 => t.block_ol_title,
        6 => t.block_quote_title,
        7 => t.block_code_title,
        8 => t.block_task_title,
        9 => t.block_hr_title,
        10 => t.block_table_title,
        11 => t.block_image_title,
        12 => t.block_ai_title,
        13 => t.block_math_title,
        _ => BLOCKS.get(index).map(|b| b.title).unwrap_or(""),
    }
}

pub fn localized_block_desc(index: usize, lang: crate::preferences::UiLanguage) -> &'static str {
    let t = crate::i18n::t(lang);
    match index {
        0 => t.block_p_desc,
        1 => t.block_h1_desc,
        2 => t.block_h2_desc,
        3 => t.block_h3_desc,
        4 => t.block_ul_desc,
        5 => t.block_ol_desc,
        6 => t.block_quote_desc,
        7 => t.block_code_desc,
        8 => t.block_task_desc,
        9 => t.block_hr_desc,
        10 => t.block_table_desc,
        11 => t.block_image_desc,
        12 => t.block_ai_desc,
        13 => t.block_math_desc,
        _ => BLOCKS.get(index).map(|b| b.description).unwrap_or(""),
    }
}

pub fn localized_table_op(op: usize, lang: crate::preferences::UiLanguage) -> &'static str {
    let t = crate::i18n::t(lang);
    match op {
        0 => t.table_op_row_below,
        1 => t.table_op_row_above,
        2 => t.table_op_row_delete,
        3 => t.table_op_col_right,
        4 => t.table_op_col_left,
        5 => t.table_op_col_delete,
        6 => t.table_op_align_left,
        7 => t.table_op_align_center,
        8 => t.table_op_align_right,
        _ => TABLE_OPS.get(op).map(|b| b.1).unwrap_or(""),
    }
}

/// Table operations, offered by the format menu while the caret is in a
/// table. Indices passed to `block` start at `BLOCKS.len()`.
pub const TABLE_OPS: [(&str, &str); 9] = [
    ("plus", "表格：下方插入行"),
    ("plus", "表格：上方插入行"),
    ("minus", "表格：删除当前行"),
    ("plus", "表格：右侧插入列"),
    ("plus", "表格：左侧插入列"),
    ("minus", "表格：删除当前列"),
    ("list", "表格：本列左对齐"),
    ("list", "表格：本列居中"),
    ("list", "表格：本列右对齐"),
];

impl Writer {
    pub fn new(source: impl Into<String>, palette: Palette, cx: &mut Context<Self>) -> Self {
        let initial = source.into();
        let start_empty = initial.is_empty();
        let prose = crate::prose_engine::ProseEngine::from_markdown(&initial);
        let synced_prose_revision = prose.revision();
        let blink = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(530))
                    .await;
                if this
                    .update(cx, |this, cx| {
                        if !this.read_only && this.caret_placed && this.last_focused {
                            this.blink_on = !this.blink_on;
                            // Refresh paint directly without notifying `Writer`, so caret blink
                            // never rebuilds the ProseMirror element tree.
                            cx.refresh_windows();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        let mut writer = Self {
            editor: Editor::new(initial),
            prose,
            synced_prose_revision,
            synced_doc_revision: 0,
            palette,
            prose_size: 16.,
            line_height_ratio: 1.68,
            code_size: 14.,
            column: 720.,
            read_only: false,
            serif: false,
            prose_font: crate::preferences::ProseFont::System,
            prose_font_family: String::new(),
            code_font_family: String::new(),
            auto_pairs: true,
            tab_size: 2,
            paragraph_focus: false,
            typewriter: false,
            base_dir: None,
            image_cache: crate::media::RemoteImageCache::new(false),
            load_remote_images: false,
            ai_enabled: false,
            language: crate::preferences::UiLanguage::ZhCn,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            layout: vec![],
            prose_layout: Rc::new(RefCell::new(super::prose_view::ProseLayout::default())),
            hovered_block: None,
            selected_image: None,
            image_dims: RefCell::new(std::collections::HashMap::new()),
            cached_stats: RefCell::new(None),
            cached_headings: RefCell::new(None),
            block_drag: None,
            inline_ai: None,
            inline_ai_prompt: None,
            inline_ai_input_open: false,
            inline_ai_refine_open: false,
            inline_ai_diff_open: false,
            inline_ai_morph: None,
            inline_ai_refine_morph: None,
            inline_ai_prompt_sub: None,
            text_color_picker: None,
            bg_color_picker: None,
            bubble_color_open: false,
            _color_picker_subs: Vec::new(),
            ghost_ink: None,
            ai_generation: 0,
            ai_settle_flash: None,
            prose_overlay_dirty: false,
            bounds: Bounds::default(),
            dragging: false,
            suppress_bubble: false,
            reveal: false,
            jump_to_top: false,
            scroll_anim: None,
            heading_flash: None,
            preferred_x: None,
            slash: None,
            table_picker: false,
            slash_table_dims: (3, 3),
            slash_scroll: ScrollHandle::new(),
            slash_resume: false,
            blink_on: true,
            last_focused: false,
            caret_placed: start_empty,
            caret_downstream: true,
            last_typing: None,
            copied_code: None,
            highlights: Default::default(),
            _blink: blink,
        };
        if writer.prose.load_error().is_some() {
            writer.editor.set_source_mode(true);
        }
        writer
    }
    pub fn is_prose_mode(&self) -> bool {
        !self.read_only && !self.editor.source_mode()
    }
    /// True for both Visual Writing AND Preview (Reader) modes, which share
    /// one unified `prose_view` rendering engine for zero-jump mode switching.
    pub fn uses_prose_canvas(&self) -> bool {
        !self.editor.source_mode()
    }

    /// Cached document word/char stats and CRLF flag keyed by document revision.
    pub(super) fn document_stats_and_crlf(&self) -> (crate::document::DocumentStats, bool) {
        let rev = self.editor.document.revision();
        if let Some((cached_rev, stats, has_crlf)) = *self.cached_stats.borrow()
            && cached_rev == rev
        {
            return (stats, has_crlf);
        }
        let source = self.editor.document.source();
        let stats = crate::document::count_document_stats(source);
        let has_crlf = source.contains("\r\n");
        *self.cached_stats.borrow_mut() = Some((rev, stats, has_crlf));
        (stats, has_crlf)
    }

    /// Cached TOC headings keyed by `(document revision, uses_prose_canvas)`.
    pub(super) fn cached_headings(&self) -> Vec<(usize, u8, String)> {
        let rev = self.editor.document.revision();
        let is_prose = self.uses_prose_canvas();
        if let Some((cached_rev, cached_prose, ref headings)) = *self.cached_headings.borrow()
            && cached_rev == rev
            && cached_prose == is_prose
        {
            return headings.clone();
        }
        let headings: Vec<(usize, u8, String)> = if is_prose {
            self.prose.headings()
        } else {
            let source = self.editor.document.source();
            self.editor
                .projection()
                .lines()
                .iter()
                .filter(|l| l.heading > 0)
                .filter_map(|l| {
                    source
                        .get(l.content.clone())
                        .map(|text| (l.content.start, l.heading, text.to_owned()))
                })
                .collect()
        };
        *self.cached_headings.borrow_mut() = Some((rev, is_prose, headings.clone()));
        headings
    }
    pub(super) fn focus_handle_clone(&self) -> FocusHandle {
        self.focus.clone()
    }
    pub fn sync_from_source(&mut self) {
        self.prose.set_markdown(self.editor.document.source());
        self.synced_prose_revision = self.prose.revision();
        self.synced_doc_revision = self.editor.document.revision();
        if self.prose.load_error().is_some() {
            self.editor.set_source_mode(true);
        }
        self.prose_overlay_dirty = true;
    }
    pub fn replace_prose_from_source(&mut self) {
        self.prose.replace_markdown(self.editor.document.source());
        self.synced_prose_revision = self.prose.revision();
        self.synced_doc_revision = self.editor.document.revision();
        if self.prose.load_error().is_some() {
            self.editor.set_source_mode(true);
        }
        self.prose_overlay_dirty = true;
    }
    pub fn sync_line_endings_from_source(&mut self) {
        let crlf = self.editor.document.source().contains("\r\n");
        self.prose.set_crlf(crlf);
        self.synced_doc_revision = self.editor.document.revision();
    }
    fn sync_prose_to_editor(&mut self) {
        if self.prose.load_error().is_some()
            || self.prose.preedit().is_some()
            || self.prose.revision() == self.synced_prose_revision
        {
            return;
        }
        self.synced_prose_revision = self.prose.revision();
        let md = self.prose.to_markdown();
        if md != self.editor.document.source() {
            let (start, old_end, new_end) =
                crate::document::changed_span(self.editor.document.source(), &md);
            self.editor.cancel_composition();
            let _ = self
                .editor
                .document
                .replace(start..old_end, &md[start..new_end]);
            self.editor.reproject();
        }
        self.synced_doc_revision = self.editor.document.revision();
    }
    pub(super) fn after_prose_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.caret_placed = true;
        self.sync_prose_to_editor();
        if !self.prose.selection().empty() || self.slash.is_some() {
            self.prose_overlay_dirty = true;
        }
        self.changed(window, cx);
    }
    pub(super) fn prose_cmd(
        &mut self,
        name: &str,
        args: serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.read_only && self.prose.run_command(name, args) {
            self.after_prose_edit(window, cx);
        }
        self.focus(window, cx);
    }

    pub(super) fn sync_color_pickers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let parse_hsla = |hex: &str| -> Option<Hsla> {
            let s = hex.trim().strip_prefix('#')?;
            let val = match s.len() {
                3 => {
                    let r = u8::from_str_radix(&s[0..1], 16).ok()? * 0x11;
                    let g = u8::from_str_radix(&s[1..2], 16).ok()? * 0x11;
                    let b = u8::from_str_radix(&s[2..3], 16).ok()? * 0x11;
                    ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
                }
                6 => u32::from_str_radix(s, 16).ok()?,
                8 => u32::from_str_radix(&s[..6], 16).ok()?,
                _ => return None,
            };
            Some(rgb(val).into())
        };
        let fg = self
            .prose
            .active_text_style_attr("color")
            .as_deref()
            .and_then(parse_hsla);
        let bg = self
            .prose
            .active_text_style_attr("backgroundColor")
            .as_deref()
            .and_then(parse_hsla);
        if let Some(picker) = &self.text_color_picker {
            picker.update(cx, |st, c| match fg {
                Some(col) => st.set_value(col, window, c),
                None => st.clear_value(window, c),
            });
        }
        if let Some(picker) = &self.bg_color_picker {
            picker.update(cx, |st, c| match bg {
                Some(col) => st.set_value(col, window, c),
                None => st.clear_value(window, c),
            });
        }
    }

    pub(super) fn prose_set_text_style_color(
        &mut self,
        attr: &str,
        hex: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.read_only && self.prose.set_text_style_color(attr, hex) {
            self.after_prose_edit(window, cx);
        }
        self.sync_color_pickers(window, cx);
        self.focus(window, cx);
    }

    pub(super) fn prose_reset_text_style_colors(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.read_only {
            let _ = self
                .prose
                .run_command("unsetTextStyle", serde_json::Value::Null);
            self.after_prose_edit(window, cx);
        }
        self.sync_color_pickers(window, cx);
        self.focus(window, cx);
    }

    pub(super) fn prose_toggle_inline_math(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.read_only && self.prose.toggle_inline_math() {
            self.after_prose_edit(window, cx);
        }
        self.focus(window, cx);
    }

    pub(super) fn ensure_color_pickers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui_kit::component::color_picker::{ColorPickerEvent, ColorPickerState};

        if self.text_color_picker.is_some() {
            return;
        }
        let hsla_to_hex = |color: Hsla| {
            let rgba = Rgba::from(color);
            let ch = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
            format!("#{:02X}{:02X}{:02X}", ch(rgba.r), ch(rgba.g), ch(rgba.b))
        };
        let fg_state = cx.new(|c| ColorPickerState::new(window, c));
        let bg_state = cx.new(|c| ColorPickerState::new(window, c));
        let fg_sub = cx.subscribe_in(
            &fg_state,
            window,
            move |s, _, ev: &ColorPickerEvent, w, c| {
                let ColorPickerEvent::Change(color) = ev;
                let hex = color.map(hsla_to_hex);
                s.prose_set_text_style_color("color", hex.as_deref(), w, c);
            },
        );
        let bg_sub = cx.subscribe_in(
            &bg_state,
            window,
            move |s, _, ev: &ColorPickerEvent, w, c| {
                let ColorPickerEvent::Change(color) = ev;
                let hex = color.map(hsla_to_hex);
                s.prose_set_text_style_color("backgroundColor", hex.as_deref(), w, c);
            },
        );
        self.text_color_picker = Some(fg_state);
        self.bg_color_picker = Some(bg_state);
        self._color_picker_subs.push(fg_sub);
        self._color_picker_subs.push(bg_sub);
    }
    pub(super) fn request_remote_image(
        &mut self,
        url: String,
        force_retry: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.image_cache.begin_fetch(&url, force_retry) {
            return;
        }
        let cache = self.image_cache.clone();
        let worker = cx
            .background_executor()
            .spawn(async move { cache.fetch_blocking(&url) });
        cx.spawn(async move |this, cx| {
            let _ = worker.await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    /// Open the in-editor Inline AI staging bar on the current selection, enclosing block,
    /// or an explicit `block_override` (e.g. from the left gutter wand button).
    /// Defaults to Spotlight input mode (keyboard-triggered `Ctrl+K` / `/ai`).
    pub(super) fn open_inline_ai(
        &mut self,
        block_override: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_inline_ai_mode(block_override, true, window, cx);
    }

    /// Modality-adaptive entry for the Magic Wand:
    /// - `open_input = false`: pointer-first compact one-click spell pill (gutter wand / selection bubble)
    /// - `open_input = true`: keyboard-first single-line Spotlight command capsule (`Ctrl+K`)
    pub(super) fn open_inline_ai_mode(
        &mut self,
        block_override: Option<usize>,
        open_input: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_inline_ai_inner(block_override, None, open_input, window, cx);
    }

    /// Open inline AI scoped specifically to ONE direct item (`item_index`, draggable `unit_index`)
    /// inside a list (`bulletList` / `orderedList` / `taskList`), rather than selecting the entire list.
    pub(super) fn open_inline_ai_for_list_item(
        &mut self,
        block_index: usize,
        item_index: usize,
        unit_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_inline_ai_inner(
            Some(block_index),
            Some((block_index, item_index, unit_index)),
            false,
            window,
            cx,
        );
    }

    fn open_inline_ai_inner(
        &mut self,
        block_override: Option<usize>,
        list_item_override: Option<(usize, usize, usize)>,
        open_input: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only || !self.ai_enabled || !self.is_prose_mode() {
            return;
        }
        self.caret_placed = true;
        self.slash = None;
        self.selected_image = None;
        self.dismiss_ghost_ink(cx);
        if let Some(prev) = self.inline_ai.as_mut() {
            prev.cancel_inflight();
        }
        let sel = self.prose.selection();
        let (start_block_index, block_index, selection_range, original_text) =
            if let Some((b_idx, item_idx, _)) = list_item_override {
                let md = self
                    .prose
                    .list_item_markdown(b_idx, item_idx)
                    .unwrap_or_default();
                (b_idx, b_idx, None, md)
            } else if let Some(b_idx) = block_override {
                let md = self.prose.top_block_markdown(b_idx).unwrap_or_default();
                (b_idx, b_idx, None, md)
            } else if !sel.empty() {
                let start_b = self
                    .prose
                    .top_block_index_at(sel.from())
                    .or_else(|| self.prose.top_block_index_at(sel.to()))
                    .unwrap_or(0);
                let end_b = self
                    .prose
                    .top_block_index_at(sel.to())
                    .or_else(|| self.prose.top_block_index_at(sel.from()))
                    .unwrap_or(start_b);
                let (mut lo_b, mut hi_b) = (start_b.min(end_b), start_b.max(end_b));
                // Trim invisible leading/trailing empty paragraphs from multi-block
                // selections (e.g. Ctrl+A when a trailing empty paragraph sits below a
                // list or code block) so the AI highlight and command bar anchor snugly
                // on real content instead of an empty blank row.
                let doc = self.prose.doc();
                let is_empty_para = |idx: usize| -> bool {
                    idx < doc.child_count() && {
                        let node = doc.child(idx);
                        node.ty().name() == "paragraph" && node.content().size() == 0
                    }
                };
                while hi_b > lo_b && is_empty_para(hi_b) {
                    hi_b -= 1;
                }
                while lo_b < hi_b && is_empty_para(lo_b) {
                    lo_b += 1;
                }
                // If the user selected a single block and only whitespace / full-width
                // indentation sits outside the selection, upgrade to whole-block rewrite
                // so dirty leading spaces (e.g. `\u{3000}`, `&emsp;`) get cleaned up!
                if lo_b == hi_b
                    && self
                        .prose
                        .selection_prefix_suffix(sel.from(), sel.to())
                        .is_none()
                {
                    let md = self.prose.top_block_markdown(lo_b).unwrap_or_default();
                    (lo_b, lo_b, None, md)
                } else {
                    let sel_md = self.prose.selected_markdown();
                    (lo_b, hi_b, Some((sel.from(), sel.to())), sel_md)
                }
            } else {
                let b_idx = self.prose.top_block_index_at(sel.head()).unwrap_or(0);
                let md = self.prose.top_block_markdown(b_idx).unwrap_or_default();
                (b_idx, b_idx, None, md)
            };
        let (before, after) = self
            .prose
            .surrounding_context_range(start_block_index, block_index);
        let meta = crate::ai::DocumentMeta {
            title: self.prose.document_title(),
            breadcrumb: self.prose.heading_breadcrumb(start_block_index),
            target_kind: self.prose.target_kind_for(
                start_block_index,
                block_index,
                selection_range,
                &original_text,
            ),
        };
        let locked_h: f32 = {
            let layout = self.prose_layout.borrow();
            (start_block_index..=block_index)
                .filter_map(|i| layout.measured_heights.get(i).copied())
                .filter(|&h| h > 1.0)
                .sum()
        };
        let block_specs = if list_item_override.is_some() {
            Vec::new()
        } else {
            self.prose.build_block_specs(start_block_index, block_index)
        };
        self.ai_generation = self.ai_generation.wrapping_add(1);
        let mut session = crate::ai::InlineAiSession::new(
            block_index,
            selection_range,
            original_text,
            before,
            after,
            self.ai_generation,
        )
        .with_start_block(start_block_index)
        .with_meta(meta)
        .with_block_specs(block_specs)
        .with_locked_height(locked_h);
        if let Some((_, item_idx, unit_idx)) = list_item_override {
            session = session.with_list_item(unit_idx, item_idx);
        }
        let t = crate::i18n::t(self.language);
        let placeholder = if session.is_draft() {
            t.inline_ai_ph_draft
        } else {
            t.inline_ai_ph_edit
        };
        if self.inline_ai_prompt.is_none() {
            let input = cx.new(|c| {
                gpui_kit::component::input::TextareaState::new(window, c)
                    .placeholder(placeholder)
                    .soft_wrap(true)
                    .auto_grow(1, 5)
                    .submit_on_enter(true)
            });
            let sub = cx.subscribe_in(
                &input,
                window,
                |s, _, ev: &gpui_kit::component::input::InputEvent, w, c| match ev {
                    gpui_kit::component::input::InputEvent::PressEnter { shift: false, .. } => {
                        s.submit_inline_ai_input(w, c);
                    }
                    gpui_kit::component::input::InputEvent::Change => {
                        c.notify();
                    }
                    _ => {}
                },
            );
            self.inline_ai_prompt = Some(input);
            self.inline_ai_prompt_sub = Some(sub);
        } else if let Some(input) = &self.inline_ai_prompt {
            input.update(cx, |st, c| {
                st.set_value("", window, c);
                st.set_placeholder(placeholder, window, c);
            });
        }
        self.inline_ai = Some(session);
        self.inline_ai_input_open = true;
        self.inline_ai_refine_open = false;
        self.inline_ai_diff_open = false;
        self.inline_ai_morph = None;
        self.inline_ai_refine_morph = None;
        if let Some(input) = &self.inline_ai_prompt {
            window.focus(&input.focus_handle(cx), cx);
        }
        let _ = open_input;
        cx.notify();
    }

    pub(super) fn inline_ai_morph_t(&self, cx: &App) -> f32 {
        let rest = if self.inline_ai_input_open { 1.0 } else { 0.0 };
        let Some((started, from, to)) = self.inline_ai_morph else {
            return rest;
        };
        if cx.reduce_motion() {
            return to;
        }
        let u = (cx
            .background_executor()
            .now()
            .saturating_duration_since(started)
            .as_secs_f32()
            / 0.34)
            .clamp(0.0, 1.0);
        // Graceful cubic ease-out: smooth launch, unhurried settle.
        let eased = 1.0 - (1.0 - u).powi(3);
        from + (to - from) * eased
    }

    pub(super) fn inline_ai_refine_morph_t(&self, cx: &App) -> f32 {
        let rest = if self.inline_ai_refine_open { 1.0 } else { 0.0 };
        let Some((started, from, to)) = self.inline_ai_refine_morph else {
            return rest;
        };
        if cx.reduce_motion() {
            return to;
        }
        let u = (cx
            .background_executor()
            .now()
            .saturating_duration_since(started)
            .as_secs_f32()
            / 0.34)
            .clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - u).powi(3);
        from + (to - from) * eased
    }

    pub(super) fn set_inline_ai_refine_open(
        &mut self,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cur = self.inline_ai_refine_morph_t(cx);
        let target = if open { 1.0 } else { 0.0 };
        self.inline_ai_refine_open = open;
        self.inline_ai_refine_morph = if cx.reduce_motion() {
            None
        } else {
            Some((cx.background_executor().now(), cur, target))
        };
        if open {
            if let Some(input) = &self.inline_ai_prompt {
                input.update(cx, |st, c| st.set_value("", window, c));
                window.focus(&input.focus_handle(cx), cx);
            }
        } else {
            self.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn submit_inline_ai_action(
        &mut self,
        action: crate::ai::InlineAiAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let label = action.label_zh().to_owned();
        if let Some(session) = self.inline_ai.as_mut() {
            session.temperature_cap = action.temperature_cap();
        }
        self.submit_inline_ai_with_label(action.directive(), Some(label), window, cx);
    }

    pub(super) fn submit_inline_ai(
        &mut self,
        instruction: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.submit_inline_ai_with_label(instruction, None, window, cx);
    }

    fn submit_inline_ai_with_label(
        &mut self,
        instruction: String,
        display_label: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let trimmed = instruction.trim().to_owned();
        if trimmed.is_empty() {
            return;
        }
        let Some(session) = self.inline_ai.as_mut() else {
            return;
        };
        let (extra_system, messages) = session.build_messages(&trimmed);
        let temperature_cap = session.temperature_cap;
        self.ai_generation = self.ai_generation.wrapping_add(1);
        let generation = self.ai_generation;
        let abort = crate::ai::AbortHandle::new();
        session.generation = generation;
        if let Some(label) = display_label {
            session.begin_thinking_with_label(trimmed, label, abort.clone());
        } else {
            session.begin_thinking(trimmed, abort.clone());
        }
        self.inline_ai_refine_open = false;
        self.inline_ai_diff_open = false;
        if let Some(input) = &self.inline_ai_prompt {
            input.update(cx, |st, c| st.set_value("", window, c));
        }
        self.focus(window, cx);
        cx.emit(Changed::InlineAiRun {
            generation,
            extra_system,
            messages,
            temperature_cap,
            abort,
        });
        cx.notify();
    }

    pub(super) fn submit_inline_ai_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.inline_ai_prompt.clone() else {
            return;
        };
        let text = input.read(cx).value().trim().to_owned();
        if !text.is_empty() {
            self.submit_inline_ai(text, window, cx);
        } else if let Some(is_draft) = self.inline_ai.as_ref().map(|s| s.is_draft()) {
            // Pressing Enter or clicking the primary button with an empty input
            // triggers autonomous Agent optimization (or smart drafting on empty blocks).
            let action = if is_draft {
                crate::ai::InlineAiAction::Draft
            } else {
                crate::ai::InlineAiAction::AutoOptimize
            };
            self.submit_inline_ai_action(action, window, cx);
        }
    }

    pub(super) fn retry_inline_ai(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((inst, label)) = self
            .inline_ai
            .as_ref()
            .map(|s| (s.instruction.clone(), s.display_label.clone()))
        else {
            return;
        };
        if !inst.trim().is_empty() {
            if let Some(s) = self.inline_ai.as_mut() {
                s.phase = crate::ai::InlineAiPhase::Prompting;
            }
            let lbl = (!label.is_empty()).then_some(label);
            self.submit_inline_ai_with_label(inst, lbl, window, cx);
        }
    }

    pub(super) fn toggle_inline_ai_diff(&mut self, cx: &mut Context<Self>) {
        self.inline_ai_diff_open = !self.inline_ai_diff_open;
        cx.notify();
    }

    pub(super) fn accept_inline_ai(
        &mut self,
        append: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let Some(mut session) = self.inline_ai.take() else {
            return;
        };
        self.inline_ai_input_open = false;
        self.inline_ai_refine_open = false;
        self.inline_ai_diff_open = false;
        session.cancel_inflight();
        let md = session.commit_markdown();
        if md.is_empty() && session.edit_ops.is_empty() {
            self.focus(window, cx);
            cx.notify();
            return;
        }
        let settled_block = if append {
            if md.is_empty() {
                None
            } else {
                self.prose
                    .insert_markdown_after_block(session.block_index, &md)
            }
        } else if let Some(item_idx) = session.target_item_index {
            if !md.is_empty() {
                self.prose
                    .replace_list_item_with_markdown(session.block_index, item_idx, &md)
            } else {
                None
            }
        } else if !session.edit_ops.is_empty() {
            self.prose
                .apply_edit_ops(&session.edit_ops, session.selection_range)
        } else if let Some((from, to)) = session.selection_range {
            if !md.is_empty() && self.prose.replace_range_with_markdown(from, to, &md) {
                Some(session.block_index)
            } else {
                None
            }
        } else if !md.is_empty() {
            self.prose.replace_top_block_range_with_markdown(
                session.start_block_index,
                session.block_index,
                &md,
            )
        } else {
            None
        };
        if let Some(b_idx) = settled_block {
            self.ai_settle_flash = Some((b_idx, cx.background_executor().now()));
            self.after_prose_edit(window, cx);
        } else {
            cx.notify();
        }
        self.focus(window, cx);
    }

    pub(super) fn dismiss_inline_ai(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(mut session) = self.inline_ai.take() {
            session.cancel_inflight();
            self.inline_ai_input_open = false;
            self.inline_ai_refine_open = false;
            self.focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn on_inline_ai_delta(
        &mut self,
        generation: u64,
        delta: &str,
        reasoning: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.inline_ai.as_mut()
            && session.generation == generation
        {
            if reasoning {
                session.push_reasoning(delta);
            } else {
                session.push_delta(delta);
            }
            cx.notify();
        }
    }

    pub(super) fn on_inline_ai_finish(
        &mut self,
        generation: u64,
        err: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.inline_ai.as_mut()
            && session.generation == generation
        {
            match err {
                Some(msg) => session.fail(msg),
                None => session.finish_stream(),
            }
            cx.notify();
        }
    }

    /// Trigger quiet Ghost Ink continuation (`Alt+\`) at the current caret position.
    pub(super) fn trigger_ghost_continue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only || !self.ai_enabled || !self.is_prose_mode() {
            return;
        }
        self.caret_placed = true;
        self.slash = None;
        self.selected_image = None;
        self.dismiss_inline_ai(window, cx);
        self.dismiss_ghost_ink(cx);

        let caret_pos = self.prose.selection().head();
        let block_index = self.prose.top_block_index_at(caret_pos).unwrap_or(0);
        let (before_blocks, after_blocks) = self.prose.surrounding_context(block_index);
        let (before_in_block, after_in_block) = self.prose.cursor_split_in_block(caret_pos);
        let before = if before_blocks.is_empty() {
            before_in_block
        } else if before_in_block.is_empty() {
            before_blocks
        } else {
            format!("{before_blocks}\n\n{before_in_block}")
        };
        let after = if after_in_block.is_empty() {
            after_blocks
        } else if after_blocks.is_empty() {
            after_in_block
        } else {
            format!("{after_in_block}\n\n{after_blocks}")
        };
        if before.trim().is_empty() {
            return;
        }
        let meta = crate::ai::DocumentMeta {
            title: self.prose.document_title(),
            breadcrumb: self.prose.heading_breadcrumb(block_index),
            target_kind: crate::ai::TargetKind::Paragraph,
        };
        let (extra_system, messages) =
            crate::ai::GhostInkSession::build_continuation_messages_with_meta(
                &meta, &before, &after,
            );
        self.ai_generation = self.ai_generation.wrapping_add(1);
        let generation = self.ai_generation;
        let abort = crate::ai::AbortHandle::new();
        self.ghost_ink = Some(
            crate::ai::GhostInkSession::new(caret_pos, block_index, abort.clone(), generation)
                .with_context(before, after),
        );
        cx.emit(Changed::GhostContinueRun {
            generation,
            extra_system,
            messages,
            temperature_cap: Some(crate::ai::GHOST_CONTINUE_TEMPERATURE_CAP),
            abort,
        });
        cx.notify();
    }

    pub(super) fn accept_ghost_ink(
        &mut self,
        all: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let Some(mut ghost) = self.ghost_ink.take() else {
            return;
        };
        let chunk = if all {
            ghost.cancel();
            std::mem::take(&mut ghost.text)
        } else {
            let next = ghost.take_next_sentence().unwrap_or_default();
            if !ghost.text.is_empty() || ghost.streaming || ghost.thinking {
                let inserted_u16 = crate::rich_editor::model::utf16_len(&next);
                ghost.caret_pos = ghost.caret_pos.saturating_add(inserted_u16);
                self.ghost_ink = Some(ghost);
            } else {
                ghost.cancel();
            }
            next
        };
        if !chunk.is_empty() {
            let pos = self.prose.selection().head();
            if self.prose.insert_ghost_ink_at(pos, &chunk) {
                let b_idx = self.prose.top_block_index_at(pos).unwrap_or(0);
                self.ai_settle_flash = Some((b_idx, cx.background_executor().now()));
                self.after_prose_edit(window, cx);
                return;
            }
        }
        cx.notify();
    }

    pub(super) fn dismiss_ghost_ink(&mut self, cx: &mut Context<Self>) {
        if let Some(mut ghost) = self.ghost_ink.take() {
            ghost.cancel();
            cx.notify();
        }
    }

    pub(super) fn on_ghost_ink_delta(
        &mut self,
        generation: u64,
        delta: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(ghost) = self.ghost_ink.as_mut()
            && ghost.generation == generation
        {
            ghost.push_delta(delta);
            cx.notify();
        }
    }

    pub(super) fn on_ghost_ink_finish(
        &mut self,
        generation: u64,
        err: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(ghost) = self.ghost_ink.as_mut()
            && ghost.generation == generation
        {
            if err.is_some() || ghost.text.trim().is_empty() {
                self.ghost_ink = None;
            } else {
                ghost.finish();
            }
            cx.notify();
        }
    }
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus, cx);
    }
    pub fn cancel_composition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let had_active = self.editor.marked_range().is_some()
            || self.prose.preedit().is_some()
            || self.slash.is_some()
            || self.slash_resume;
        self.editor.cancel_composition();
        self.prose.cancel_preedit();
        self.slash = None;
        self.slash_resume = false;
        if had_active {
            self.changed(window, cx);
        }
    }
    pub(super) fn active_prose_pos(&self) -> usize {
        if self.scroll_anim.is_some() {
            return self.prose.selection().head();
        }
        let sel = self.prose.selection();
        let doc_size = self.prose.doc().content().size();
        let is_all_selected =
            !sel.empty() && sel.from() <= 1 && sel.to() >= doc_size.saturating_sub(1);
        if (self.read_only || is_all_selected) && self.uses_prose_canvas() {
            let scrolled = f32::from(-self.scroll.offset().y);
            if scrolled > 2.0 {
                let viewport_top = self.scroll.bounds().top() + px(96.);
                let layout = self.prose_layout.borrow();
                if let Some(block) = layout
                    .blocks
                    .iter()
                    .rev()
                    .find(|b| b.bounds.top() <= viewport_top)
                {
                    return block.content_start;
                }
            }
            if is_all_selected {
                return 0;
            }
        }
        sel.head()
    }
    pub(super) fn start_smooth_scroll(&mut self, target_y: f32, cx: &mut Context<Self>) {
        let max_y = f32::from(self.scroll.max_offset().y).abs();
        let target_y = target_y.clamp(0.0, max_y);
        let start_y = f32::from(-self.scroll.offset().y).clamp(0.0, max_y);
        let dist = (target_y - start_y).abs();
        if cx.reduce_motion() || dist < 1.5 {
            self.scroll_anim = None;
            self.scroll.set_offset(point(px(0.), px(-target_y)));
            cx.notify();
            return;
        }
        let ms = (200.0 + (dist / 800.0).sqrt() * 160.0).clamp(200.0, 380.0);
        self.scroll_anim = Some(ScrollAnim {
            start_y,
            target_y,
            started_at: cx.background_executor().now(),
            duration: std::time::Duration::from_secs_f32(ms / 1000.0),
        });
        cx.notify();
    }
    pub(super) fn jump_to_heading(
        &mut self,
        pos: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.uses_prose_canvas() {
            let caret_pos = self.prose.textblock_end(pos);
            self.prose.set_text_selection(caret_pos, caret_pos);
            if !cx.reduce_motion() {
                self.heading_flash = Some((pos, cx.background_executor().now()));
            }
            let caret = self
                .prose_layout
                .borrow()
                .caret_bounds(pos)
                .or_else(|| self.prose_layout.borrow().caret_bounds(caret_pos));
            if let Some(caret) = caret {
                let viewport = self.scroll.bounds();
                let current_offset = self.scroll.offset();
                let caret_content_y = f32::from(caret.top() - viewport.top() - current_offset.y);
                let target_y = (caret_content_y - 36.0).max(0.0);
                self.jump_to_top = false;
                self.reveal = false;
                self.start_smooth_scroll(target_y, cx);
            } else {
                // On virtualized large documents, immediately jump to the target block's
                // estimated offset so it enters the rendered viewport on the next frame.
                if let Some(target_block) = self.prose.top_block_index_at(pos)
                    && let Some(est_y) = self
                        .prose_layout
                        .borrow()
                        .estimated_y_for_block(target_block)
                {
                    self.scroll
                        .set_offset(point(px(0.), px(-(est_y - 36.0).max(0.0))));
                }
                self.jump_to_top = true;
                self.reveal = true;
                cx.notify();
            }
        } else {
            let end_pos = self
                .editor
                .projection()
                .lines()
                .iter()
                .find(|l| l.content.start <= pos && pos <= l.content.end)
                .map(|l| l.content.end)
                .unwrap_or(pos);
            self.select_source(end_pos..end_pos, window, cx);
            let row_origin_y = self
                .layout
                .iter()
                .find(|r| r.range.start <= pos && pos <= r.range.end)
                .map(|r| r.origin.y);
            if let Some(origin_y) = row_origin_y {
                let viewport = self.scroll.bounds();
                let current_offset = self.scroll.offset();
                let row_content_y = f32::from(origin_y - viewport.top() - current_offset.y);
                let target_y = (row_content_y - 36.0).max(0.0);
                self.reveal = false;
                self.start_smooth_scroll(target_y, cx);
            }
        }
    }
    pub(super) fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.blink_on = true;
        self.reveal = self.caret_placed;
        self.preferred_x = None;
        if self.editor.marked_range().is_some() || self.prose.preedit().is_some() {
            self.slash = None;
        }
        if self.slash.is_some() && self.slash_query().is_none() {
            self.slash = None;
        }
        window.notify_text_input_changed(&self.focus);
        cx.emit(Changed::Text);
        cx.notify();
    }
    pub fn mode(
        &mut self,
        source: bool,
        read_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_source = self.editor.source_mode();
        if !was_source && source {
            self.prose.cancel_preedit();
            self.sync_prose_to_editor();
            self.editor.reproject();
        }
        if !source && was_source && self.editor.document.revision() != self.synced_doc_revision {
            self.sync_from_source();
        }
        let source = source || self.prose.load_error().is_some();
        self.editor.set_source_mode(source);
        self.read_only = read_only;
        self.slash = None;
        self.block_drag = None;
        self.hovered_block = None;
        self.selected_image = None;
        self.prose_overlay_dirty = true;
        self.changed(window, cx);
        self.focus(window, cx);
    }
    pub fn format(&mut self, marker: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.read_only {
            if self.is_prose_mode() {
                let cmd = match marker {
                    "**" => "toggleBold",
                    "*" | "_" => "toggleItalic",
                    "~~" => "toggleStrike",
                    "`" => "toggleCode",
                    "==" => "toggleHighlight",
                    _ => "",
                };
                if !cmd.is_empty() && self.prose.run_command(cmd, serde_json::Value::Null) {
                    self.after_prose_edit(window, cx);
                }
            } else {
                self.caret_placed = true;
                self.editor.format_inline(marker);
                self.changed(window, cx);
            }
        }
        self.focus(window, cx);
    }
    pub fn heading_level(&mut self, level: u8, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if self.is_prose_mode() {
            if self
                .prose
                .run_command("toggleHeading", serde_json::json!({ "level": level }))
            {
                self.after_prose_edit(window, cx);
            }
        } else {
            let prefix = format!("{} ", "#".repeat(usize::from(level.clamp(1, 6))));
            self.caret_placed = true;
            self.editor.block(&prefix, "");
            self.changed(window, cx);
        }
        self.focus(window, cx);
    }
    pub fn move_active_block(&mut self, up: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only || !self.is_prose_mode() {
            return;
        }
        let idx = self.prose.active_top_block_index();
        if self.prose.move_top_block(idx, up) {
            self.after_prose_edit(window, cx);
        }
        self.focus(window, cx);
    }
    pub fn block(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.read_only {
            if index == 10 && !self.table_picker {
                self.slash = None;
                self.table_picker = true;
                self.slash_table_dims = (3, 3);
                self.focus(window, cx);
                cx.notify();
                return;
            }
            if self.is_prose_mode() {
                if self.slash.is_some() || (index == 10 && self.table_picker) {
                    self.prose.delete_slash_prefix();
                    if matches!(index, 0 | 1 | 2 | 3 | 6 | 7 | 9 | 10 | 13) {
                        self.prose.lift_out_of_list();
                    }
                }
                let changed = match index {
                    0 => self
                        .prose
                        .run_command("setParagraph", serde_json::Value::Null),
                    1 => self
                        .prose
                        .run_command("toggleHeading", serde_json::json!({ "level": 1 })),
                    2 => self
                        .prose
                        .run_command("toggleHeading", serde_json::json!({ "level": 2 })),
                    3 => self
                        .prose
                        .run_command("toggleHeading", serde_json::json!({ "level": 3 })),
                    4 => self
                        .prose
                        .run_command("toggleBulletList", serde_json::Value::Null),
                    5 => self
                        .prose
                        .run_command("toggleOrderedList", serde_json::Value::Null),
                    6 => self
                        .prose
                        .run_command("toggleBlockquote", serde_json::Value::Null),
                    7 => self
                        .prose
                        .run_command("toggleCodeBlock", serde_json::Value::Null),
                    8 => self
                        .prose
                        .run_command("toggleTaskList", serde_json::Value::Null),
                    9 => self
                        .prose
                        .run_command("setHorizontalRule", serde_json::Value::Null),
                    10 => {
                        let (rows, cols) = self.slash_table_dims;
                        self.prose.run_command(
                            "insertTable",
                            serde_json::json!({
                                "rows": rows.clamp(2, 12),
                                "cols": cols.clamp(1, 10),
                                "withHeaderRow": true
                            }),
                        )
                    }
                    11 => {
                        self.slash = None;
                        self.after_prose_edit(window, cx);
                        cx.emit(Changed::PickImage);
                        return;
                    }
                    12 => {
                        self.slash = None;
                        self.after_prose_edit(window, cx);
                        self.open_inline_ai(None, window, cx);
                        return;
                    }
                    13 => self.prose.insert_math_block(),
                    op if op >= BLOCKS.len() => match op - BLOCKS.len() {
                        0 => self
                            .prose
                            .run_command("addRowAfter", serde_json::Value::Null),
                        1 => self
                            .prose
                            .run_command("addRowBefore", serde_json::Value::Null),
                        2 => self.prose.run_command("deleteRow", serde_json::Value::Null),
                        3 => self
                            .prose
                            .run_command("addColumnAfter", serde_json::Value::Null),
                        4 => self
                            .prose
                            .run_command("addColumnBefore", serde_json::Value::Null),
                        5 => self
                            .prose
                            .run_command("deleteColumn", serde_json::Value::Null),
                        6 => self.prose.set_table_column_align("left"),
                        7 => self.prose.set_table_column_align("center"),
                        8 => self.prose.set_table_column_align("right"),
                        _ => false,
                    },
                    _ => false,
                };
                self.slash = None;
                self.table_picker = false;
                if changed {
                    self.after_prose_edit(window, cx);
                } else {
                    self.changed(window, cx);
                }
            } else {
                if index == 11 {
                    self.slash = None;
                    cx.emit(Changed::PickImage);
                    return;
                }
                if index == 10 {
                    let (rows, cols) = self.slash_table_dims;
                    let rows = rows.clamp(2, 12);
                    let cols = cols.clamp(1, 10);
                    let header = (1..=cols)
                        .map(|c| format!(" Col {c} "))
                        .collect::<Vec<_>>()
                        .join("|");
                    let sep = (0..cols).map(|_| " --- ").collect::<Vec<_>>().join("|");
                    let empty_row = (0..cols).map(|_| "     ").collect::<Vec<_>>().join("|");
                    let mut table = format!("|{header}|\n|{sep}|");
                    for _ in 1..rows {
                        table.push_str(&format!("\n|{empty_row}|"));
                    }
                    self.editor.block(&table, "");
                } else if index < BLOCKS.len() {
                    let block = &BLOCKS[index];
                    self.editor.block(block.prefix, block.suffix);
                } else {
                    self.table_op(index - BLOCKS.len());
                }
                self.caret_placed = true;
                self.slash = None;
                self.table_picker = false;
                self.changed(window, cx);
            }
        }
        self.focus(window, cx);
    }
    pub(super) fn insert_slash_table(
        &mut self,
        rows: usize,
        cols: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.slash_table_dims = (rows.clamp(2, 12), cols.clamp(1, 10));
        self.table_picker = true;
        self.block(10, window, cx);
    }
    /// Highlight tokens of a code block, mapped to visible offsets of `line`.
    /// Tokens are cached per block by content hash, so typing re-highlights
    /// only the block being edited.
    pub fn code_tokens(
        &self,
        index: usize,
        line: Range<usize>,
    ) -> Vec<(Range<usize>, u32, bool, bool)> {
        let projection = self.editor.projection();
        let Some(code) = projection.syntax.codes.get(index) else {
            return vec![];
        };
        let body = &self.editor.document.source()[code.body.clone()];
        let tokens = self
            .highlights
            .tokens(index, &code.language, body, self.palette.dark)
            .unwrap_or_default();
        if tokens.is_empty() {
            return vec![];
        }
        let (Ok(start), Ok(end)) = (
            projection.source_offset(line.start),
            projection.source_offset(line.end),
        ) else {
            return vec![];
        };
        tokens
            .iter()
            .filter_map(|t| {
                let absolute = code.body.start + t.range.start..code.body.start + t.range.end;
                let s = absolute.start.max(start);
                let e = absolute.end.min(end);
                if s >= e {
                    return None;
                }
                Some((
                    projection.visible_offset(s).ok()?..projection.visible_offset(e).ok()?,
                    t.rgb,
                    t.bold,
                    t.italic,
                ))
            })
            .collect()
    }
    pub fn table_context(&self) -> bool {
        if self.is_prose_mode() {
            return self.prose.in_table();
        }
        !self.read_only
            && self
                .editor
                .table_at(self.editor.document.selection().head)
                .is_some()
    }
    fn table_op(&mut self, op: usize) {
        use crate::markdown::Align;
        let head = self.editor.document.selection().head;
        let Some(table) = self.editor.table_at(head) else {
            return;
        };
        let (row, column) = self.editor.table_cell_at(table, head).unwrap_or((None, 0));
        let _ = match op {
            0 => self.editor.table_insert_row(table, row),
            1 => match row {
                Some(row) => self.editor.table_insert_row(table, row.checked_sub(1)),
                None => Ok(false),
            },
            2 => match row {
                Some(row) => self.editor.table_delete_row(table, row),
                None => Ok(false),
            },
            3 => self.editor.table_insert_column(table, column + 1),
            4 => self.editor.table_insert_column(table, column),
            5 => self.editor.table_delete_column(table, column),
            6 => self.editor.table_align(table, column, Align::Left),
            7 => self.editor.table_align(table, column, Align::Center),
            8 => self.editor.table_align(table, column, Align::Right),
            _ => Ok(false),
        };
    }
    pub fn history(&mut self, redo: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.read_only {
            if self.is_prose_mode() {
                let changed = if redo {
                    self.prose.redo()
                } else {
                    self.prose.undo()
                };
                self.slash = None;
                self.table_picker = false;
                if changed {
                    self.after_prose_edit(window, cx);
                } else {
                    self.changed(window, cx);
                }
            } else {
                self.caret_placed = true;
                if redo {
                    self.editor.redo()
                } else {
                    self.editor.undo()
                };
                self.slash = None;
                self.changed(window, cx);
            }
        }
        self.focus(window, cx);
    }
    pub fn select_source(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor.cancel_composition();
        self.prose.cancel_preedit();
        if self.uses_prose_canvas() {
            let source = self.editor.document.source();
            if let Some(needle) = source.get(range.clone()).filter(|s| !s.is_empty()) {
                let occurrence = source[..range.start].matches(needle).count();
                self.prose.select_text_match(needle, occurrence);
                self.prose_overlay_dirty = true;
            }
        }
        let _ = self.editor.document.select(Selection {
            anchor: range.start,
            head: range.end,
        });
        self.changed(window, cx);
        self.reveal = true;
    }
    fn slash_query(&self) -> Option<String> {
        if self.is_prose_mode() {
            return self.prose.current_slash_query();
        }
        let text = self.editor.text();
        let head = self.editor.selection().head;
        let start = text[..head].rfind('\n').map_or(0, |i| i + 1);
        text[start..head]
            .strip_prefix('/')
            .filter(|q| q.len() < 48 && !q.contains(' '))
            .map(str::to_lowercase)
    }
    fn choices(&self) -> Vec<usize> {
        let query = self.slash_query().unwrap_or_default();
        SLASH_ORDER
            .into_iter()
            .filter(|&index| {
                if index == 12 && !self.ai_enabled {
                    return false;
                }
                let b = &BLOCKS[index];
                b.keywords.to_lowercase().contains(&query)
                    || (1..=3).contains(&index) && query == format!("h{index}")
            })
            .collect()
    }
    fn move_horizontal(
        &mut self,
        forward: bool,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_image = None;
        self.caret_placed = true;
        self.caret_downstream = true;
        if self.is_prose_mode() {
            self.prose.move_horizontal(forward, extend);
            self.slash = None;
            self.prose_overlay_dirty = true;
            self.changed(window, cx);
            return;
        }
        self.editor.horizontal(forward, extend);
        self.slash = None;
        self.changed(window, cx);
    }
    fn move_vertical(
        &mut self,
        down: bool,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_image = None;
        if self.table_picker {
            let (rows, cols) = self.slash_table_dims;
            self.insert_slash_table(rows, cols, window, cx);
            return;
        }
        if let Some(selected) = self.slash {
            let choices = self.choices();
            let count = choices.len();
            if count > 0 {
                let next = if down {
                    (selected + 1) % count
                } else {
                    (selected + count - 1) % count
                };
                self.slash = Some(next);
                // Account for group header rows inserted before `next` inside `slash-choices`
                let mut child_idx = next;
                let mut last_group = "";
                for &blk_idx in choices.iter().take(next + 1) {
                    let g = BLOCKS[blk_idx].group;
                    if g != last_group {
                        child_idx += 1;
                        last_group = g;
                    }
                }
                self.slash_scroll.scroll_to_item(child_idx);
                cx.notify();
            }
            return;
        }
        if self.is_prose_mode() {
            self.caret_placed = true;
            self.prose.cancel_preedit();
            let head = self.prose.selection().head();
            let anchor = self.prose.selection().anchor();
            let moved = {
                let layout = self.prose_layout.borrow();
                let x = self.preferred_x.or_else(|| {
                    layout
                        .caret_bounds_with_affinity(head, self.caret_downstream)
                        .map(|b| b.left())
                });
                x.and_then(|x| {
                    layout
                        .move_vertical(head, self.caret_downstream, down, x)
                        .map(|(target, downstream)| (target, downstream, x))
                })
            };
            if let Some((target, downstream, x)) = moved {
                self.caret_downstream = downstream;
                self.prose
                    .set_text_selection(if extend { anchor } else { target }, target);
                self.prose_overlay_dirty = true;
                self.changed(window, cx);
                self.preferred_x = Some(x);
                return;
            }
            self.changed(window, cx);
            return;
        }
        self.caret_placed = true;
        self.editor.cancel_composition();
        let selection = self.editor.selection();
        if let Some(bounds) = self.caret(selection.head) {
            let x = self.preferred_x.unwrap_or_else(|| bounds.left());
            let target = point(
                x,
                bounds.top()
                    + if down {
                        bounds.size.height * 1.15
                    } else {
                        -bounds.size.height * 0.65
                    },
            );
            let at = self.hit(target);
            let _ = self.editor.select(Selection {
                anchor: if extend { selection.anchor } else { at },
                head: at,
            });
            self.changed(window, cx);
            self.preferred_x = Some(x);
            return;
        }
        self.changed(window, cx);
    }
    fn line_edge(
        &mut self,
        end: bool,
        extend: bool,
        whole: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.caret_placed = true;
        self.caret_downstream = !end;
        if self.is_prose_mode() {
            if whole {
                self.prose.cancel_preedit();
                let anchor = self.prose.selection().anchor();
                let max = self.prose.doc().content().size().saturating_sub(1).max(1);
                let target = if end { max } else { 1 };
                self.prose
                    .set_text_selection(if extend { anchor } else { target }, target);
            } else {
                self.prose.move_line_edge(end, extend);
            }
            self.prose_overlay_dirty = true;
            self.changed(window, cx);
            return;
        }
        self.editor.cancel_composition();
        let text = self.editor.text();
        let s = self.editor.selection();
        let at = if whole {
            if end { text.len() } else { 0 }
        } else if end {
            text[s.head..].find('\n').map_or(text.len(), |i| s.head + i)
        } else {
            text[..s.head].rfind('\n').map_or(0, |i| i + 1)
        };
        let _ = self.editor.select_native(Selection {
            anchor: if extend { s.anchor } else { at },
            head: at,
        });
        self.changed(window, cx);
    }
    fn hit(&self, point: Point<Pixels>) -> usize {
        let Some(row) = self
            .layout
            .iter()
            .find(|r| point.y < r.origin.y + r.height)
            .or(self.layout.last())
        else {
            return 0;
        };
        let local = point - row.origin;
        let index = row
            .shape
            .closest_index_for_position(
                point_fn(local.x, local.y.max(px(0.)).min(row.height - px(1.))),
                row.line_height,
            )
            .unwrap_or_else(|i| i);
        (row.range.start + index).min(row.range.end)
    }
    fn caret(&self, index: usize) -> Option<Bounds<Pixels>> {
        let row = self
            .layout
            .iter()
            .find(|r| r.range.contains(&index) || r.range.end == index)
            .or(self.layout.last())?;
        let position = row
            .shape
            .position_for_index(
                index.saturating_sub(row.range.start).min(row.shape.len()),
                row.line_height,
            )
            .unwrap_or_default();
        // Track the glyphs, not the line box: a heading's caret is taller and
        // a list item's shorter, each centered in its line.
        let height = (row.font_size * 1.25).min(row.line_height);
        let top = row.origin.y + position.y + (row.line_height - height) / 2.;
        Some(Bounds::new(
            point(row.origin.x + position.x, top),
            size(px(1.5), height),
        ))
    }
    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.scroll_anim = None;
        self.selected_image = None;
        self.table_picker = false;
        if self.uses_prose_canvas() {
            self.prose.cancel_preedit();
            self.slash = None;
            self.focus(window, cx);
            let direct_hit = self.prose_layout.borrow().hit_test_block(event.position);
            if !direct_hit && self.caret_placed && self.prose.in_raw_block() {
                self.caret_placed = false;
                self.dragging = false;
                self.prose_overlay_dirty = true;
                self.changed(window, cx);
                return;
            }
            self.dragging = event.click_count == 1;
            let hit = self
                .prose_layout
                .borrow()
                .pos_at_with_affinity(event.position);
            if let Some((pos, downstream)) = hit {
                self.caret_placed = true;
                self.caret_downstream = downstream;
                if event.click_count == 2 {
                    self.prose.select_word_at(pos);
                } else if event.click_count >= 3 {
                    self.prose.select_block_at(pos);
                } else {
                    let anchor = if event.modifiers.shift {
                        self.prose.selection().anchor()
                    } else {
                        pos
                    };
                    self.prose.set_text_selection(anchor, pos);
                    if self.read_only || event.modifiers.control || event.modifiers.platform {
                        if let Some(href) = self.prose.active_link_href() {
                            if href.starts_with("https://") || href.starts_with("http://") {
                                cx.open_url(&href);
                            } else if !href.trim().is_empty()
                                && !href.to_ascii_lowercase().starts_with("javascript:")
                            {
                                cx.emit(Changed::OpenTarget(href));
                            }
                        } else if let Some(wiki_target) = self.prose.wikilink_at(pos) {
                            cx.emit(Changed::OpenTarget(wiki_target));
                        } else if let Some(fn_id) = self.prose.footnote_at(pos) {
                            cx.emit(Changed::OpenTarget(format!("^{fn_id}")));
                        }
                    }
                }
            }
            self.prose_overlay_dirty = true;
            self.changed(window, cx);
            return;
        }
        let index = self
            .editor
            .committed_display_offset(self.hit(event.position), false);
        self.editor.cancel_composition();
        self.slash = None;
        self.caret_placed = true;
        self.focus(window, cx);
        self.dragging = event.click_count == 1;
        let selection = self.editor.selection();
        let mut next = Selection {
            anchor: if event.modifiers.shift {
                selection.anchor
            } else {
                index
            },
            head: index,
        };
        if event.click_count == 2 {
            let text = self.editor.text();
            if let Some(range) = crate::editing::word_range_at(&text, index) {
                next = Selection {
                    anchor: range.start,
                    head: range.end,
                };
            }
        } else if event.click_count >= 3 {
            let text = self.editor.text();
            let start = text[..index].rfind('\n').map_or(0, |i| i + 1);
            let end = text[index..].find('\n').map_or(text.len(), |i| index + i);
            next = Selection {
                anchor: start,
                head: end,
            };
        }
        let _ = self.editor.select(next);
        self.changed(window, cx);
    }
    fn mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(drag) = &mut self.block_drag {
            let dx = f32::from(event.position.x - drag.start_pos.x);
            let dy = f32::from(event.position.y - drag.start_pos.y);
            if !drag.dragging && (dx * dx + dy * dy).sqrt() > 2. {
                drag.dragging = true;
            }
            drag.current_pos = event.position;
            if drag.dragging {
                let total = self.prose.drag_unit_count();
                drag.drop_before = self
                    .prose_layout
                    .borrow()
                    .drop_before_for_y(event.position.y, total);
                cx.notify();
            }
            return;
        }
        if self.dragging {
            if event.pressed_button != Some(MouseButton::Left) {
                self.dragging = false;
                return;
            }
            if self.uses_prose_canvas() {
                let hit = self
                    .prose_layout
                    .borrow()
                    .pos_at_with_affinity(event.position);
                if let Some((pos, downstream)) = hit {
                    self.caret_downstream = downstream;
                    let anchor = self.prose.selection().anchor();
                    self.prose.set_text_selection(anchor, pos);
                    self.prose_overlay_dirty = true;
                    self.changed(window, cx);
                }
                return;
            }
            let at = self.hit(event.position);
            let _ = self.editor.select(Selection {
                anchor: self.editor.selection().anchor,
                head: at,
            });
            self.changed(window, cx);
            return;
        }
        // Flicker-free block hover tracking directly against measured top-block vertical bounds.
        if self.is_prose_mode() && !self.read_only && self.slash.is_none() {
            let viewport = self.scroll.bounds();
            let next = if viewport.contains(&event.position) {
                self.prose_layout.borrow().top_block_at_y(event.position.y)
            } else {
                None
            };
            if next != self.hovered_block {
                self.hovered_block = next;
                cx.notify();
            }
        }
    }
    fn finish_mouse_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(drag) = self.block_drag.take() {
            if drag.dragging
                && !self.read_only
                && self
                    .prose
                    .move_drag_unit_to(drag.from_index, drag.drop_before)
            {
                let landed = if drag.drop_before > drag.from_index {
                    drag.drop_before.saturating_sub(1)
                } else {
                    drag.drop_before
                };
                self.hovered_block = Some(landed);
                self.after_prose_edit(window, cx);
            } else {
                cx.notify();
            }
            self.focus(window, cx);
            return;
        }
        self.dragging = false;
        if self.is_prose_mode() && !self.prose.selection().empty() {
            self.prose_overlay_dirty = true;
        }
        cx.emit(Changed::Selection);
        cx.notify();
    }
    pub(super) fn has_selection(&self) -> bool {
        if self.uses_prose_canvas() {
            self.selected_image.is_some() || !self.prose.selection().empty()
        } else {
            !self.editor.document.selection().range().is_empty()
        }
    }

    pub(super) fn cut_current_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.copy(true, window, cx);
    }

    pub(super) fn copy_current_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.copy(false, window, cx);
    }

    pub(super) fn select_all_content(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_image = None;
        if self.uses_prose_canvas() {
            self.prose.select_all();
            self.prose_overlay_dirty = true;
            self.changed(window, cx);
            return;
        }
        self.editor.cancel_composition();
        let len = self.editor.text().len();
        let _ = self.editor.select(Selection {
            anchor: 0,
            head: len,
        });
        self.changed(window, cx);
    }

    pub(super) fn insert_paragraph_above(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if self.is_prose_mode() {
            let ok = if let Some(img_pos) = self.selected_image.take() {
                self.prose.insert_paragraph_before_block(img_pos)
            } else {
                self.prose.insert_paragraph_before_active()
            };
            if ok {
                self.after_prose_edit(window, cx);
            }
            return;
        }
        let head = self.editor.document.selection().head;
        let src = self.editor.document.source();
        let line_start = src[..head.min(src.len())]
            .rfind('\n')
            .map(|i| i + 1)
            .unwrap_or(0);
        let _ = self.editor.document.select(Selection::caret(line_start));
        let _ = self.editor.insert("\n\n");
        let _ = self.editor.document.select(Selection::caret(line_start));
        self.changed(window, cx);
    }

    pub(super) fn insert_paragraph_below(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if self.is_prose_mode() {
            let ok = if let Some(img_pos) = self.selected_image.take() {
                self.prose.continue_after_block(img_pos)
            } else {
                self.prose.insert_paragraph_after_active()
            };
            if ok {
                self.after_prose_edit(window, cx);
            }
            return;
        }
        let head = self.editor.document.selection().head;
        let src = self.editor.document.source();
        let line_end = src[head.min(src.len())..]
            .find('\n')
            .map(|i| head.min(src.len()) + i)
            .unwrap_or(src.len());
        let _ = self.editor.document.select(Selection::caret(line_end));
        let _ = self.editor.insert("\n\n");
        self.changed(window, cx);
    }

    pub(super) fn paste_from_clipboard(
        &mut self,
        plain: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let Some(item) = c.read_from_clipboard() else {
            return;
        };
        if plain {
            if let Some(text) = item.text() {
                self.slash = None;
                if self.is_prose_mode() {
                    if self.prose.paste_plain_text(&text) {
                        self.after_prose_edit(w, c);
                    }
                } else {
                    self.caret_placed = true;
                    let _ = self.editor.insert(&text);
                    self.changed(w, c);
                }
            }
            return;
        }
        // 1. Clipboard bitmap image (e.g. screenshot / copied image)
        for entry in item.entries() {
            if let ClipboardEntry::Image(img) = entry
                && !img.bytes.is_empty()
                && let Some(format) =
                    crate::media::MediaFormat::sniff(&img.bytes, None).or(match img.format {
                        ImageFormat::Png => Some(crate::media::MediaFormat::Png),
                        ImageFormat::Jpeg => Some(crate::media::MediaFormat::Jpeg),
                        ImageFormat::Webp => Some(crate::media::MediaFormat::Webp),
                        ImageFormat::Gif => Some(crate::media::MediaFormat::Gif),
                        ImageFormat::Svg => Some(crate::media::MediaFormat::Svg),
                        _ => None,
                    })
            {
                self.slash = None;
                c.emit(Changed::PasteImage(crate::media::ImagePayload {
                    bytes: img.bytes.clone(),
                    format,
                    alt: String::new(),
                    original_name: None,
                }));
                return;
            }
        }
        // 2. Copied image file(s) from Finder / File Explorer
        let mut pasted_images = Vec::new();
        for entry in item.entries() {
            if let ClipboardEntry::ExternalPaths(ext) = entry {
                for path in ext.paths() {
                    if crate::media::is_image_path(path) {
                        pasted_images.push(path.clone());
                    }
                }
            }
        }
        if !pasted_images.is_empty() {
            self.slash = None;
            c.emit(Changed::PasteImageFiles(pasted_images));
            return;
        }
        // 3. Standard text / rich Markdown paste
        if let Some(text) = item.text() {
            self.slash = None;
            if self.is_prose_mode() {
                if self.prose.paste_text(&text) {
                    self.after_prose_edit(w, c);
                }
                return;
            }
            self.caret_placed = true;
            let _ = self.editor.insert(&text);
            self.changed(w, c);
        }
    }

    fn copy(&mut self, cut: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.uses_prose_canvas() {
            if let Some(img_pos) = self.selected_image {
                if let Some(md) = self.prose.block_markdown_at(img_pos) {
                    cx.write_to_clipboard(ClipboardItem::new_string(md));
                    if cut && !self.read_only {
                        self.selected_image = None;
                        if self.prose.delete_block_at(img_pos) {
                            self.after_prose_edit(window, cx);
                        }
                    }
                }
                return;
            }
            self.prose.cancel_preedit();
            let text = self.prose.selected_markdown();
            if text.is_empty() {
                return;
            }
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            if cut && !self.read_only && self.prose.delete_selection() {
                self.after_prose_edit(window, cx);
            }
            return;
        }
        self.editor.cancel_composition();
        let selection = self.editor.document.selection();
        if selection.range().is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(
            self.editor.document.source()[selection.range()].to_owned(),
        ));
        if cut && !self.read_only {
            let _ = self.editor.insert("");
            self.changed(window, cx);
        }
    }
    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if let Some(img_pos) = self.selected_image.take() {
            if self.is_prose_mode() && self.prose.continue_after_block(img_pos) {
                self.after_prose_edit(window, cx);
            } else {
                cx.notify();
            }
            return;
        }
        if matches!(
            self.inline_ai.as_ref().map(|s| &s.phase),
            Some(crate::ai::InlineAiPhase::Reviewing)
        ) {
            self.accept_inline_ai(false, window, cx);
            return;
        }
        if self.table_picker {
            let (rows, cols) = self.slash_table_dims;
            self.insert_slash_table(rows, cols, window, cx);
            return;
        }
        if let Some(selected) = self.slash {
            if let Some(&index) = self.choices().get(selected) {
                self.block(index, window, cx);
            }
            return;
        }
        if self.is_prose_mode() {
            let handled = self.prose.handle_key("Enter")
                || (self.prose.in_code_block() && self.prose.insert_text("\n"));
            if handled {
                self.after_prose_edit(window, cx);
            }
            return;
        }
        self.caret_placed = true;
        let _ = self.editor.enter();
        self.changed(window, cx);
    }
}
fn point_fn(x: Pixels, y: Pixels) -> Point<Pixels> {
    point(x, y)
}
impl Focusable for Writer {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EntityInputHandler for Writer {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        if self.is_prose_mode() {
            let (_, _, text) = self.prose.active_textblock_snapshot()?;
            let s = utf16_to_byte(&text, range.start, false);
            let e = utf16_to_byte(&text, range.end, true);
            let s_u16 = text[..s].encode_utf16().count();
            let e_u16 = text[..e].encode_utf16().count();
            *actual = Some(s_u16..e_u16);
            return Some(text[s..e].to_owned());
        }
        let range = self.editor.byte_range(range);
        *actual = Some(self.editor.utf16_range(range.clone()));
        Some(self.editor.text()[range].to_owned())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        if self.is_prose_mode() {
            let (start, end, _) = self.prose.active_textblock_snapshot()?;
            let sel = self.prose.selection();
            let from = sel.from().clamp(start, end) - start;
            let to = sel.to().clamp(start, end) - start;
            return Some(UTF16Selection {
                range: from..to,
                reversed: sel.anchor() > sel.head(),
            });
        }
        let s = self.editor.selection();
        Some(UTF16Selection {
            range: self.editor.utf16_range(s.range()),
            reversed: s.anchor > s.head,
        })
    }
    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.caret_placed = true;
        if self.is_prose_mode() {
            if let Some((start, end, _)) = self.prose.active_textblock_snapshot() {
                let a = (start + range.start).min(end);
                let b = (start + range.end).min(end);
                self.prose.set_text_selection(a, b);
                self.prose_overlay_dirty = true;
                self.changed(window, cx);
            }
            return;
        }
        let range = self.editor.byte_range(range);
        let _ = self.editor.select_native(Selection {
            anchor: range.start,
            head: range.end,
        });
        self.changed(window, cx);
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        if self.is_prose_mode() {
            let (_, _, text) = self.prose.active_textblock_snapshot()?;
            return Some(text.encode_utf16().count());
        }
        Some(self.editor.text().encode_utf16().count())
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        if self.is_prose_mode() {
            let pre = self.prose.preedit()?;
            let (start, end, _) = self.prose.active_textblock_snapshot()?;
            let from = pre.from.clamp(start, end) - start;
            let to = pre.to.clamp(start, end) - start;
            return Some(from..to);
        }
        self.editor
            .marked_range()
            .map(|r| self.editor.utf16_range(r))
    }
    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_prose_mode() {
            self.prose.cancel_preedit();
            if self.slash_resume {
                self.slash = Some(0);
                self.slash_resume = false;
            }
            self.changed(window, cx);
            return;
        }
        let _ = self.editor.commit_composition(None);
        if self.slash_resume {
            self.slash = Some(0);
            self.slash_resume = false;
        }
        self.changed(window, cx);
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            if !text.is_empty() {
                cx.emit(Changed::ReadOnlyHint);
            }
            return;
        }
        self.caret_placed = true;
        self.selected_image = None;
        if let Some(mut ghost) = self.ghost_ink.take() {
            ghost.cancel();
        }
        // Typing while the compact Magic Wand spell pill is open seamlessly expands it
        // into the single-line Spotlight input capsule with the first keystroke preserved.
        if !text.is_empty()
            && !self.inline_ai_input_open
            && matches!(
                self.inline_ai.as_ref().map(|s| &s.phase),
                Some(crate::ai::InlineAiPhase::Prompting)
            )
        {
            let cur = self.inline_ai_morph_t(cx);
            self.inline_ai_input_open = true;
            self.inline_ai_morph = if cx.reduce_motion() {
                None
            } else {
                Some((cx.background_executor().now(), cur, 1.0))
            };
            if let Some(input) = &self.inline_ai_prompt {
                let initial = text.to_owned();
                input.update(cx, |st, c| st.set_value(initial, window, c));
                window.focus(&input.focus_handle(cx), cx);
            }
            cx.notify();
            return;
        }
        if self.is_prose_mode() {
            let trigger = text == "/" && self.prose.can_open_slash();
            let had_preedit = self.prose.preedit().is_some();
            if had_preedit {
                self.prose.commit_preedit(text);
            } else {
                if let Some(r) = range
                    && let Some((start, end, _)) = self.prose.active_textblock_snapshot()
                {
                    let a = (start + r.start).min(end);
                    let b = (start + r.end).min(end);
                    self.prose.set_text_selection(a, b);
                }
                if self.auto_pairs && !self.prose.selection().empty() {
                    let wrapped = match text {
                        "*" => self
                            .prose
                            .run_command("toggleItalic", serde_json::Value::Null),
                        "~" => self
                            .prose
                            .run_command("toggleStrike", serde_json::Value::Null),
                        "=" => self
                            .prose
                            .run_command("toggleHighlight", serde_json::Value::Null),
                        "`" => self
                            .prose
                            .run_command("toggleCode", serde_json::Value::Null),
                        _ => false,
                    };
                    if !wrapped {
                        self.prose.insert_text(text);
                    }
                } else {
                    self.prose.insert_text(text);
                }
            }
            if trigger || self.slash_resume || self.slash.is_some() {
                self.slash = Some(0);
            }
            self.slash_resume = false;
            if self.slash.is_some() {
                self.slash_scroll.scroll_to_item(0);
            }
            self.after_prose_edit(window, cx);
            return;
        }
        let now = std::time::Instant::now();
        let before = self.editor.document.selection();
        let revision = self.editor.document.revision();
        let typing = range.is_none()
            && self.editor.marked_range().is_none()
            && !text.is_empty()
            && !text.contains(['\r', '\n']);
        let group = typing
            && before.range().is_empty()
            && self.last_typing.is_some_and(|(time, version, head)| {
                now.duration_since(time).as_millis() < 750
                    && version == revision
                    && head == before.head
            });
        let trigger = text == "/" && self.editor.can_open_slash();
        let range = range.map(|r| self.editor.byte_range(r));
        let _ = self.editor.replace_native(range, text);
        if group {
            self.editor.document.coalesce_typing();
        }
        self.last_typing = typing.then_some((
            now,
            self.editor.document.revision(),
            self.editor.document.selection().head,
        ));
        if trigger || self.slash_resume || self.slash.is_some() {
            self.slash = Some(0)
        }
        self.slash_resume = false;
        if self.slash.is_some() {
            self.slash_scroll.scroll_to_item(0);
        }
        self.changed(window, cx);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            if !text.is_empty() {
                cx.emit(Changed::ReadOnlyHint);
            }
            return;
        }
        self.caret_placed = true;
        if self.is_prose_mode() {
            if let Some(r) = range
                && self.prose.preedit().is_none()
                && let Some((start, end, _)) = self.prose.active_textblock_snapshot()
            {
                let a = (start + r.start).min(end);
                let b = (start + r.end).min(end);
                self.prose.set_text_selection(a, b);
            }
            self.prose.set_preedit(text);
            self.slash_resume |= self.slash.is_some();
            self.slash = None;
            self.changed(window, cx);
            return;
        }
        let range = range.map(|r| self.editor.byte_range(r));
        let selection =
            selected.map(|r| utf16_to_byte(text, r.start, false)..utf16_to_byte(text, r.end, true));
        let _ = self.editor.mark(range, text, selection);
        self.slash_resume |= self.slash.is_some();
        self.slash = None;
        self.changed(window, cx);
    }
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if self.is_prose_mode() {
            let head = self.prose.selection().head();
            return self
                .prose_layout
                .borrow()
                .caret_bounds_with_affinity(head, self.caret_downstream);
        }
        let range = self.editor.byte_range(range);
        self.caret(range.start)
    }
    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        if self.is_prose_mode() {
            let sel = self.prose.selection();
            return self
                .prose_layout
                .borrow()
                .selection_rects(sel.from(), sel.to());
        }
        selection_rects(&self.layout, self.editor.byte_range(range))
    }
    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        if self.is_prose_mode() {
            let pos = self.prose_layout.borrow().pos_at(point)?;
            let (start, _, _) = self.prose.active_textblock_snapshot()?;
            return Some(pos.saturating_sub(start));
        }
        let at = self.hit(point);
        Some(self.editor.utf16_range(at..at).start)
    }
}

impl Render for Writer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(anim) = self.scroll_anim {
            let now = cx.background_executor().now();
            let elapsed = now.saturating_duration_since(anim.started_at);
            let raw_t = if cx.reduce_motion() || anim.duration.is_zero() {
                1.0
            } else {
                (elapsed.as_secs_f32() / anim.duration.as_secs_f32()).clamp(0.0, 1.0)
            };
            // Quartic ease-out: decisive glide start, feather-soft landing
            let ease = 1.0 - (1.0 - raw_t).powi(4);
            let max_y = f32::from(self.scroll.max_offset().y).abs();
            let target = anim.target_y.clamp(0.0, max_y);
            let y = (anim.start_y + (target - anim.start_y) * ease).clamp(0.0, max_y);
            self.scroll.set_offset(point(px(0.), px(-y)));
            if raw_t < 1.0 {
                window.request_animation_frame();
            } else {
                self.scroll_anim = None;
            }
        }
        if let Some((_, started)) = self.heading_flash {
            let elapsed = cx
                .background_executor()
                .now()
                .saturating_duration_since(started)
                .as_secs_f32();
            if elapsed < 0.78 && !cx.reduce_motion() {
                window.request_animation_frame();
            } else {
                self.heading_flash = None;
            }
        }
        if let Some((_, started)) = self.ai_settle_flash {
            let elapsed = cx
                .background_executor()
                .now()
                .saturating_duration_since(started)
                .as_secs_f32();
            if elapsed < 0.68 && !cx.reduce_motion() {
                window.request_animation_frame();
            } else {
                self.ai_settle_flash = None;
            }
        }
        if let Some((started, _, _)) = self.inline_ai_morph {
            let elapsed = cx
                .background_executor()
                .now()
                .saturating_duration_since(started)
                .as_secs_f32();
            if elapsed < 0.34 && !cx.reduce_motion() {
                window.request_animation_frame();
            } else {
                self.inline_ai_morph = None;
            }
        }
        if let Some((started, _, _)) = self.inline_ai_refine_morph {
            let elapsed = cx
                .background_executor()
                .now()
                .saturating_duration_since(started)
                .as_secs_f32();
            if elapsed < 0.34 && !cx.reduce_motion() {
                window.request_animation_frame();
            } else {
                self.inline_ai_refine_morph = None;
            }
        }
        let now = cx.background_executor().now();
        let reduced = cx.reduce_motion();
        let ai_revealing = self
            .inline_ai
            .as_mut()
            .is_some_and(|s| s.advance_reveal(now, reduced));
        let ai_settling = self.inline_ai.as_ref().is_some_and(|s| {
            s.finished_at
                .is_some_and(|t| now.saturating_duration_since(t).as_secs_f32() < 1.38)
        });
        if !reduced
            && (ai_revealing
                || self.inline_ai.as_ref().is_some_and(|s| s.is_busy())
                || ai_settling
                || self
                    .ghost_ink
                    .as_ref()
                    .is_some_and(|g| g.thinking || g.streaming))
        {
            window.request_animation_frame();
        }
        self.last_focused = self.focus.is_focused(window);
        let p = self.palette;
        let mut root = div()
            .id("writer")
            .role(Role::MultilineTextInput)
            .aria_label(crate::i18n::t(self.language).canvas_aria)
            .key_context("MarkVerseWriter")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .min_h_0()
            .on_action(cx.listener(|s, _: &Left, w, c| s.move_horizontal(false, false, w, c)))
            .on_action(cx.listener(|s, _: &Right, w, c| s.move_horizontal(true, false, w, c)))
            .on_action(cx.listener(|s, _: &SelectLeft, w, c| s.move_horizontal(false, true, w, c)))
            .on_action(cx.listener(|s, _: &SelectRight, w, c| s.move_horizontal(true, true, w, c)))
            .on_action(cx.listener(|s, _: &Up, w, c| s.move_vertical(false, false, w, c)))
            .on_action(cx.listener(|s, _: &Down, w, c| s.move_vertical(true, false, w, c)))
            .on_action(cx.listener(|s, _: &SelectUp, w, c| s.move_vertical(false, true, w, c)))
            .on_action(cx.listener(|s, _: &SelectDown, w, c| s.move_vertical(true, true, w, c)))
            .on_action(cx.listener(|s, _: &Home, w, c| s.line_edge(false, false, false, w, c)))
            .on_action(cx.listener(|s, _: &End, w, c| s.line_edge(true, false, false, w, c)))
            .on_action(cx.listener(|s, _: &SelectHome, w, c| s.line_edge(false, true, false, w, c)))
            .on_action(cx.listener(|s, _: &SelectEnd, w, c| s.line_edge(true, true, false, w, c)))
            .on_action(
                cx.listener(|s, _: &DocumentHome, w, c| s.line_edge(false, false, true, w, c)),
            )
            .on_action(cx.listener(|s, _: &DocumentEnd, w, c| s.line_edge(true, false, true, w, c)))
            .on_action(cx.listener(|s, _: &SelectAll, w, c| {
                s.selected_image = None;
                if s.uses_prose_canvas() {
                    s.prose.select_all();
                    s.prose_overlay_dirty = true;
                    s.changed(w, c);
                    return;
                }
                s.editor.cancel_composition();
                let len = s.editor.text().len();
                let _ = s.editor.select(Selection {
                    anchor: 0,
                    head: len,
                });
                s.changed(w, c);
            }))
            .on_action(cx.listener(|s, _: &Backspace, w, c| {
                if !s.read_only {
                    if let Some(img_pos) = s.selected_image.take() {
                        if s.is_prose_mode() && s.prose.delete_block_at(img_pos) {
                            s.after_prose_edit(w, c);
                        } else {
                            c.notify();
                        }
                        return;
                    }
                    if s.is_prose_mode() {
                        // First Backspace below an image selects it; second press deletes it.
                        if let Some(img_pos) = s.prose.adjacent_image_block(false) {
                            s.slash = None;
                            s.selected_image = Some(img_pos);
                            c.notify();
                            return;
                        }
                        if s.prose.delete_backward() {
                            s.after_prose_edit(w, c);
                        }
                        return;
                    }
                    s.caret_placed = true;
                    s.editor.delete(false);
                    s.changed(w, c);
                }
            }))
            .on_action(cx.listener(|s, _: &Delete, w, c| {
                if !s.read_only {
                    if let Some(img_pos) = s.selected_image.take() {
                        if s.is_prose_mode() && s.prose.delete_block_at(img_pos) {
                            s.after_prose_edit(w, c);
                        } else {
                            c.notify();
                        }
                        return;
                    }
                    if s.is_prose_mode() {
                        // First Delete above an image selects it; second press deletes it.
                        if let Some(img_pos) = s.prose.adjacent_image_block(true) {
                            s.slash = None;
                            s.selected_image = Some(img_pos);
                            c.notify();
                            return;
                        }
                        if s.prose.delete_forward() {
                            s.after_prose_edit(w, c);
                        }
                        return;
                    }
                    s.caret_placed = true;
                    s.editor.delete(true);
                    s.changed(w, c);
                }
            }))
            .on_action(cx.listener(|s, _: &WordLeft, w, c| {
                s.caret_placed = true;
                if s.is_prose_mode() {
                    s.prose.word_move(false, false);
                    s.prose_overlay_dirty = true;
                    s.changed(w, c);
                    return;
                }
                s.editor.word_move(false, false);
                s.changed(w, c);
            }))
            .on_action(cx.listener(|s, _: &WordRight, w, c| {
                if s.ghost_ink.as_ref().is_some_and(|g| !g.text.is_empty()) {
                    s.accept_ghost_ink(false, w, c);
                    return;
                }
                s.caret_placed = true;
                if s.is_prose_mode() {
                    s.prose.word_move(true, false);
                    s.prose_overlay_dirty = true;
                    s.changed(w, c);
                    return;
                }
                s.editor.word_move(true, false);
                s.changed(w, c);
            }))
            .on_action(cx.listener(|s, _: &SelectWordLeft, w, c| {
                s.caret_placed = true;
                if s.is_prose_mode() {
                    s.prose.word_move(false, true);
                    s.prose_overlay_dirty = true;
                    s.changed(w, c);
                    return;
                }
                s.editor.word_move(false, true);
                s.changed(w, c);
            }))
            .on_action(cx.listener(|s, _: &SelectWordRight, w, c| {
                s.caret_placed = true;
                if s.is_prose_mode() {
                    s.prose.word_move(true, true);
                    s.prose_overlay_dirty = true;
                    s.changed(w, c);
                    return;
                }
                s.editor.word_move(true, true);
                s.changed(w, c);
            }))
            .on_action(cx.listener(|s, _: &DeleteWordBackward, w, c| {
                if !s.read_only {
                    if s.is_prose_mode() {
                        if s.prose.delete_word(false) {
                            s.after_prose_edit(w, c);
                        }
                        return;
                    }
                    s.caret_placed = true;
                    s.editor.delete_word(false);
                    s.changed(w, c);
                }
            }))
            .on_action(cx.listener(|s, _: &DeleteWordForward, w, c| {
                if !s.read_only {
                    if s.is_prose_mode() {
                        if s.prose.delete_word(true) {
                            s.after_prose_edit(w, c);
                        }
                        return;
                    }
                    s.caret_placed = true;
                    s.editor.delete_word(true);
                    s.changed(w, c);
                }
            }))
            .on_action(cx.listener(|s, _: &Enter, w, c| s.enter(w, c)))
            .on_action(cx.listener(|s, _: &Tab, w, c| {
                if s.ghost_ink.as_ref().is_some_and(|g| !g.text.is_empty()) {
                    s.accept_ghost_ink(true, w, c);
                } else if matches!(
                    s.inline_ai.as_ref().map(|a| &a.phase),
                    Some(crate::ai::InlineAiPhase::Reviewing)
                ) {
                    s.accept_inline_ai(false, w, c);
                } else if s.slash.is_some() {
                    s.enter(w, c)
                } else if !s.read_only {
                    if s.is_prose_mode() {
                        let spaces = if s.tab_size == 4 { "    " } else { "  " };
                        let handled = s.prose.handle_key("Tab") || s.prose.insert_text(spaces);
                        if handled {
                            s.after_prose_edit(w, c);
                        }
                        return;
                    }
                    s.caret_placed = true;
                    if !s.editor.table_tab(false) {
                        s.editor.indent(false);
                    }
                    s.changed(w, c);
                }
            }))
            .on_action(cx.listener(|s, _: &Outdent, w, c| {
                if !s.read_only {
                    if s.is_prose_mode() {
                        let handled = s.prose.handle_key("Shift-Tab")
                            || s.prose.outdent_line(s.tab_size as usize);
                        if handled {
                            s.after_prose_edit(w, c);
                        }
                        return;
                    }
                    s.caret_placed = true;
                    if !s.editor.table_tab(true) {
                        s.editor.indent(true);
                    }
                    s.changed(w, c);
                }
            }))
            .on_action(cx.listener(|s, _: &ToggleTask, w, c| {
                if !s.read_only {
                    if s.is_prose_mode() {
                        if s.prose.toggle_current_task() {
                            s.after_prose_edit(w, c);
                        }
                        return;
                    }
                    if let Block::List {
                        task: Some((range, _)),
                        ..
                    } = s.editor.block_at(s.editor.selection().head)
                    {
                        let _ = s.editor.toggle_task(range);
                        s.changed(w, c);
                    }
                }
            }))
            .on_action(cx.listener(|s, _: &Escape, w, c| {
                if s.inline_ai.is_some() {
                    s.dismiss_inline_ai(w, c);
                    return;
                }
                if s.ghost_ink.is_some() {
                    s.dismiss_ghost_ink(c);
                    return;
                }
                let had_table_picker = std::mem::take(&mut s.table_picker);
                let had_transient = had_table_picker
                    | s.slash.take().is_some()
                    | s.block_drag.take().is_some()
                    | s.selected_image.take().is_some()
                    | s.editor.cancel_composition();
                let exited_raw = if s.caret_placed && s.prose.in_raw_block() {
                    s.caret_placed = false;
                    true
                } else {
                    false
                };
                s.prose.cancel_preedit();
                if had_transient || exited_raw {
                    s.changed(w, c);
                } else {
                    c.propagate();
                }
            }))
            .on_action(cx.listener(|s, _: &Copy, w, c| s.copy(false, w, c)))
            .on_action(cx.listener(|s, _: &Cut, w, c| s.copy(true, w, c)))
            .on_action(cx.listener(|s, _: &Paste, w, c| s.paste_from_clipboard(false, w, c)))
            .on_action(cx.listener(|s, _: &Undo, w, c| s.history(false, w, c)))
            .on_action(cx.listener(|s, _: &Redo, w, c| s.history(true, w, c)))
            .on_action(cx.listener(|s, _: &Bold, w, c| s.format("**", w, c)))
            .on_action(cx.listener(|s, _: &Italic, w, c| s.format("*", w, c)))
            .on_action(cx.listener(|s, _: &Strike, w, c| s.format("~~", w, c)))
            .on_action(cx.listener(|s, _: &InlineCode, w, c| s.format("`", w, c)));
        root = root
            .on_action(cx.listener(|s, _: &Paragraph, w, c| s.block(0, w, c)))
            .on_action(cx.listener(|s, _: &HeadingOne, w, c| s.block(1, w, c)))
            .on_action(cx.listener(|s, _: &HeadingTwo, w, c| s.block(2, w, c)))
            .on_action(cx.listener(|s, _: &HeadingThree, w, c| s.block(3, w, c)))
            .on_action(cx.listener(|s, _: &HeadingFour, w, c| s.heading_level(4, w, c)))
            .on_action(cx.listener(|s, _: &HeadingFive, w, c| s.heading_level(5, w, c)))
            .on_action(cx.listener(|s, _: &HeadingSix, w, c| s.heading_level(6, w, c)))
            .on_action(cx.listener(|s, _: &MoveBlockUp, w, c| s.move_active_block(true, w, c)))
            .on_action(cx.listener(|s, _: &MoveBlockDown, w, c| s.move_active_block(false, w, c)))
            .on_action(
                cx.listener(|s, _: &PastePlainText, w, c| s.paste_from_clipboard(true, w, c)),
            )
            .on_action(cx.listener(|s, _: &InlineAi, w, c| s.open_inline_ai(None, w, c)))
            .on_action(cx.listener(|s, _: &GhostContinue, w, c| s.trigger_ghost_continue(w, c)));
        let pad_top = if self.typewriter && !self.read_only {
            px(240.)
        } else {
            px(48.)
        };
        let pad_bottom = if self.typewriter && !self.read_only {
            px(320.)
        } else {
            px(200.)
        };
        let is_prose_canvas = self.uses_prose_canvas();
        let is_prose = self.is_prose_mode();
        let canvas_empty = if is_prose_canvas {
            self.prose.is_empty()
        } else {
            self.editor.document.source().is_empty()
        };
        let canvas_body = if is_prose_canvas {
            super::prose_view::render_prose_canvas(self, cx)
        } else {
            Surface {
                writer: cx.entity(),
            }
            .into_any_element()
        };
        let box_w = if is_prose_canvas {
            self.column + 172.
        } else {
            self.column.max(880.) + 96.
        };
        // Optical window-compensated centering: gently pull the prose column toward the
        // true window center when asymmetric side chrome (sidebar/TOC on left, or future
        // AI drawer on right) is open, while keeping comfortable clearance and a flush
        // right-edge scrollbar.
        let viewport_w = f32::from(window.viewport_size().width);
        let scroll_bounds = self.scroll.bounds();
        let avail_w = f32::from(scroll_bounds.size.width);
        let optical_shift = if avail_w > 1.0 && viewport_w > 1.0 {
            let left_chrome = f32::from(scroll_bounds.left()).max(0.0);
            let right_chrome = (viewport_w - f32::from(scroll_bounds.right())).max(0.0);
            let imbalance = left_chrome - right_chrome;
            let free_half = ((avail_w - box_w) * 0.5).max(0.0);
            let max_pull = (free_half - 16.0).max(0.0);
            (imbalance * 0.45).clamp(-max_pull, max_pull)
        } else {
            0.0
        };
        root = root
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, _, w, c| s.finish_mouse_up(w, c)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|s, _, w, c| s.finish_mouse_up(w, c)),
            )
            .child(
                div()
                    .id("writer-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .on_scroll(cx.listener(|s, _, _, c| {
                        s.scroll_anim = None;
                        let layout = s.prose_layout.borrow();
                        if layout.is_virtualized() {
                            let cur_y = f32::from(-s.scroll.offset().y).max(0.0);
                            if (cur_y - layout.last_virtual_scroll_y).abs() >= 240.0 {
                                drop(layout);
                                c.notify();
                            }
                        }
                    }))
                    .on_hover(cx.listener(|s, hovered: &bool, _, c| {
                        if !*hovered && s.block_drag.is_none() && s.hovered_block.is_some() {
                            s.hovered_block = None;
                            c.notify();
                        }
                    }))
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
                    .on_key_down(cx.listener(|s, ev: &KeyDownEvent, _, c| {
                        if !s.read_only {
                            return;
                        }
                        let m = &ev.keystroke.modifiers;
                        if m.control || m.platform || m.alt {
                            return;
                        }
                        let key = ev.keystroke.key.as_str();
                        let is_edit_key = matches!(key, "backspace" | "delete" | "enter")
                            || ev
                                .keystroke
                                .key_char
                                .as_deref()
                                .is_some_and(|ch| !ch.is_empty() && ch != " ");
                        if is_edit_key {
                            c.emit(Changed::ReadOnlyHint);
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|_, event: &MouseDownEvent, _, c| {
                            c.emit(Changed::ContextMenu(event.position));
                        }),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .justify_center()
                            .when(optical_shift > 0.5, |d| d.pr(px(optical_shift * 2.0)))
                            .when(optical_shift < -0.5, |d| d.pl(px((-optical_shift) * 2.0)))
                            .child(
                                div()
                                    .w_full()
                                    .max_w(px(box_w))
                                    .pl(px(if is_prose_canvas { 12. } else { 48. }))
                                    .pr(px(if is_prose_canvas { 86. } else { 48. }))
                                    .pt(pad_top)
                                    .pb(pad_bottom)
                                    .when(self.block_drag.is_some(), |d| {
                                        #[cfg(target_os = "windows")]
                                        {
                                            d.cursor_pointer()
                                        }
                                        #[cfg(not(target_os = "windows"))]
                                        {
                                            d.cursor_grabbing()
                                        }
                                    })
                                    .when(self.block_drag.is_none(), |d| d.cursor_text())
                                    .child(canvas_body)
                                    .when(
                                        canvas_empty && !self.read_only && self.slash.is_none(),
                                        |d| {
                                            let kbd = |key: &'static str, label: &'static str| {
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.))
                                                    .child(
                                                        div()
                                                            .px(px(6.))
                                                            .py(px(2.))
                                                            .rounded(px(5.))
                                                            .bg(rgb(p.rail))
                                                            .border_1()
                                                            .border_color(rgb(p.edge))
                                                            .font_family(
                                                                cx.theme().mono_font_family.clone(),
                                                            )
                                                            .text_size(px(11.))
                                                            .text_color(rgb(p.muted))
                                                            .child(key),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(12.))
                                                            .text_color(Hsla {
                                                                a: 0.72,
                                                                ..rgb(p.muted).into()
                                                            })
                                                            .child(label),
                                                    )
                                            };
                                            d.child(
                                                div()
                                                    .mt(px(28.))
                                                    .flex()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap(px(18.))
                                                    .child(kbd(
                                                        "/",
                                                        crate::i18n::t(self.language)
                                                            .hint_slash_insert,
                                                    ))
                                                    .child(kbd(
                                                        if cfg!(target_os = "macos") {
                                                            "⌘P"
                                                        } else {
                                                            "Ctrl+P"
                                                        },
                                                        crate::i18n::t(self.language)
                                                            .hint_command_palette,
                                                    ))
                                                    .child(kbd(
                                                        "F8",
                                                        crate::i18n::t(self.language).hint_focus,
                                                    ))
                                                    .child(kbd(
                                                        "F9",
                                                        crate::i18n::t(self.language)
                                                            .hint_typewriter,
                                                    )),
                                            )
                                        },
                                    ),
                            ),
                    ),
            );
        let viewport = self.scroll.bounds();
        if is_prose_canvas {
            if is_prose {
                if self.prose.selection().empty() {
                    self.bubble_color_open = false;
                }
                self.ensure_color_pickers(window, cx);
            }
            if let Some(bubble) =
                super::prose_view::render_prose_bubble_menu(self, viewport, window, cx)
            {
                root = root.child(bubble);
            }
            if is_prose
                && let Some(ghost) = super::prose_view::render_block_drag_ghost(self, viewport)
            {
                root = root.child(ghost);
            }
        } else {
            for row in self.layout.iter().filter(|r| {
                r.origin.y + r.height >= viewport.top() && r.origin.y < viewport.bottom()
            }) {
                if let Block::List {
                    task: Some((range, checked)),
                    ..
                } = &row.block
                {
                    let range = range.clone();
                    let checked = *checked;
                    let box_top = row.origin.y - viewport.top() + (row.line_height - px(32.)) / 2.;
                    root = root.child(
                        Button::new(("task", range.start))
                            .ghost()
                            .w(px(32.))
                            .h(px(32.))
                            .rounded(px(6.))
                            .absolute()
                            .left(row.origin.x - viewport.left() - px(36.))
                            .top(box_top)
                            .accessibility_label(if checked {
                                crate::i18n::t(self.language).task_mark_incomplete
                            } else {
                                crate::i18n::t(self.language).task_mark_complete
                            })
                            .child(
                                div()
                                    .size(px(16.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .border_1()
                                    .border_color(rgb(if checked { p.accent } else { p.muted }))
                                    .when(checked, |d| {
                                        d.bg(rgb(p.accent)).text_color(rgb(p.on_accent()))
                                    })
                                    .rounded(px(4.5))
                                    .when(checked, |d| d.child(icon("check").with_size(px(12.)))),
                            )
                            .on_click(cx.listener(move |s, _, w, c| {
                                if !s.read_only {
                                    let _ = s.editor.toggle_task(range.clone());
                                    s.changed(w, c);
                                }
                                s.focus(w, c);
                            })),
                    );
                }
                if let Block::Code {
                    index,
                    language,
                    first: true,
                } = &row.block
                {
                    let index = *index;
                    let label = if language.is_empty() {
                        crate::i18n::t(self.language).code_plain_text.to_owned()
                    } else {
                        language.clone()
                    };
                    let copied = self.copied_code.is_some_and(|(i, t)| {
                        i == index && t.elapsed() < std::time::Duration::from_secs(2)
                    });
                    root = root.child(
                        div()
                            .absolute()
                            .left(row.origin.x - viewport.left() - px(16.))
                            .top(row.origin.y - viewport.top() - px(46.))
                            .w(row.width + px(32.))
                            .h(px(36.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(px(11.5))
                            .text_color(rgb(p.muted))
                            .child(
                                Button::new(("code-language", index))
                                    .ghost()
                                    .h(px(26.))
                                    .px(px(8.))
                                    .rounded(px(6.))
                                    .text_size(px(11.5))
                                    .text_color(rgb(p.muted))
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .label(label)
                                    .tooltip(crate::i18n::t(self.language).code_set_language)
                                    .on_click(
                                        cx.listener(move |_, _, _, c| c.emit(Changed::Code(index))),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(2.))
                                    .child(
                                        Button::new(("copy-code", index))
                                            .ghost()
                                            .h(px(26.))
                                            .px(px(8.))
                                            .rounded(px(6.))
                                            .text_size(px(11.5))
                                            .text_color(rgb(if copied {
                                                p.accent
                                            } else {
                                                p.muted
                                            }))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(4.))
                                                    .child(
                                                        icon(if copied { "check" } else { "copy" })
                                                            .with_size(px(13.)),
                                                    )
                                                    .child(if copied {
                                                        crate::i18n::t(self.language).copied
                                                    } else {
                                                        crate::i18n::t(self.language).copy
                                                    }),
                                            )
                                            .on_click(cx.listener(move |s, _, w, c| {
                                                if let Some(code) =
                                                    s.editor.projection().syntax.codes.get(index)
                                                {
                                                    c.write_to_clipboard(
                                                        ClipboardItem::new_string(
                                                            s.editor.document.source()
                                                                [code.body.clone()]
                                                            .to_owned(),
                                                        ),
                                                    );
                                                    s.copied_code =
                                                        Some((index, std::time::Instant::now()));
                                                    c.notify();
                                                }
                                                s.focus(w, c);
                                            })),
                                    )
                                    .child(
                                        Button::new(("continue-code", index))
                                            .ghost()
                                            .h(px(26.))
                                            .px(px(8.))
                                            .rounded(px(6.))
                                            .text_size(px(11.5))
                                            .text_color(rgb(p.muted))
                                            .label(
                                                crate::i18n::t(self.language).code_continue_writing,
                                            )
                                            .on_click(cx.listener(move |s, _, w, c| {
                                                if !s.read_only {
                                                    s.editor.continue_code(index);
                                                    s.changed(w, c);
                                                }
                                                s.focus(w, c);
                                            })),
                                    ),
                            ),
                    );
                }
            }
            // Visual Table Grids (when caret is outside) & Floating Table Toolbar (when editing inside)
            if !self.editor.source_mode() {
                let active_table = self.editor.table_at(self.editor.document.selection().head);
                let mut idx = 0usize;
                while idx < self.layout.len() {
                    let Some(ti) = self.layout[idx].table_index else {
                        idx += 1;
                        continue;
                    };
                    let first_origin = self.layout[idx].origin;
                    let width = self.layout[idx].width;
                    let mut end = idx;
                    while end + 1 < self.layout.len()
                        && self.layout[end + 1].table_index == Some(ti)
                    {
                        end += 1;
                    }
                    let table_bottom = self.layout[end].origin.y + self.layout[end].height;
                    let visible =
                        table_bottom >= viewport.top() && first_origin.y < viewport.bottom();
                    if visible {
                        let left = first_origin.x - viewport.left();
                        let top = first_origin.y - viewport.top();
                        if active_table == Some(ti) {
                            // Floating Table Control Bar right above the active table
                            let bar_top = (top - px(38.)).max(px(6.));
                            let make_btn = |id: (&'static str, usize),
                                            label: &'static str,
                                            tip: &'static str,
                                            op: usize| {
                                Button::new(id)
                                    .ghost()
                                    .h(px(26.))
                                    .px(px(7.))
                                    .rounded(px(6.))
                                    .text_size(px(11.5))
                                    .text_color(rgb(p.ink))
                                    .tooltip(tip)
                                    .label(label)
                                    .on_click(cx.listener(move |s, _, w, c| {
                                        s.block(BLOCKS.len() + op, w, c);
                                    }))
                            };
                            root = root.child(
                                div()
                                    .id(("table-toolbar", ti))
                                    .occlude()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .absolute()
                                    .left(left)
                                    .top(bar_top)
                                    .h(px(32.))
                                    .px(px(6.))
                                    .flex()
                                    .items_center()
                                    .gap(px(2.))
                                    .bg(rgb(p.paper))
                                    .border_1()
                                    .border_color(rgb(p.edge))
                                    .rounded(px(9.))
                                    .shadow_sm()
                                    .child(make_btn(
                                        ("tbl-row-down", ti),
                                        crate::i18n::t(self.language).table_legacy_add_row,
                                        crate::i18n::t(self.language).table_row_below,
                                        0,
                                    ))
                                    .child(make_btn(
                                        ("tbl-row-del", ti),
                                        crate::i18n::t(self.language).table_legacy_del_row,
                                        crate::i18n::t(self.language).table_row_delete,
                                        2,
                                    ))
                                    .child(div().w(px(1.)).h(px(14.)).mx(px(3.)).bg(rgb(p.edge)))
                                    .child(make_btn(
                                        ("tbl-col-right", ti),
                                        crate::i18n::t(self.language).table_legacy_add_col,
                                        crate::i18n::t(self.language).table_col_right,
                                        3,
                                    ))
                                    .child(make_btn(
                                        ("tbl-col-del", ti),
                                        crate::i18n::t(self.language).table_legacy_del_col,
                                        crate::i18n::t(self.language).table_col_delete,
                                        5,
                                    ))
                                    .child(div().w(px(1.)).h(px(14.)).mx(px(3.)).bg(rgb(p.edge)))
                                    .child(make_btn(
                                        ("tbl-align-l", ti),
                                        crate::i18n::t(self.language).table_legacy_left,
                                        crate::i18n::t(self.language).table_align_left,
                                        6,
                                    ))
                                    .child(make_btn(
                                        ("tbl-align-c", ti),
                                        crate::i18n::t(self.language).table_legacy_center,
                                        crate::i18n::t(self.language).table_align_center,
                                        7,
                                    ))
                                    .child(make_btn(
                                        ("tbl-align-r", ti),
                                        crate::i18n::t(self.language).table_legacy_right,
                                        crate::i18n::t(self.language).table_align_right,
                                        8,
                                    ))
                                    .child(
                                        div()
                                            .pl(px(8.))
                                            .text_size(px(11.))
                                            .text_color(rgb(p.muted))
                                            .child(
                                                crate::i18n::t(self.language).table_legacy_tab_hint,
                                            ),
                                    ),
                            );
                        } else if let Some(table) =
                            self.editor.projection().syntax.tables.get(ti).cloned()
                        {
                            let source = self.editor.document.source();
                            let head_cells = crate::markdown::table_cells(
                                source.get(table.head.clone()).unwrap_or_default(),
                            );
                            let cols = table.alignments.len().max(head_cells.len()).max(1);
                            let mut grid = div()
                                .id(("visual-table", ti))
                                .occlude()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .absolute()
                                .left(left)
                                .top(top)
                                .w(width)
                                .bg(rgb(p.paper))
                                .border_1()
                                .border_color(rgb(p.edge))
                                .rounded(px(10.))
                                .overflow_hidden()
                                .flex()
                                .flex_col();
                            // Header row
                            let mut header_row = div()
                                .h(px(40.))
                                .w_full()
                                .bg(rgb(p.rail))
                                .border_b_1()
                                .border_color(rgb(p.edge))
                                .flex()
                                .items_center();
                            for col in 0..cols {
                                let text = head_cells
                                    .get(col)
                                    .map(|(_, s)| s.clone())
                                    .unwrap_or_default();
                                let align = table.alignments.get(col).copied().unwrap_or_default();
                                header_row = header_row.child(
                                    div()
                                        .id(("tcell-h", ti * 1024 + col))
                                        .flex_1()
                                        .min_w_0()
                                        .h_full()
                                        .px(px(12.))
                                        .when(col > 0, |d| d.border_l_1().border_color(rgb(p.edge)))
                                        .flex()
                                        .items_center()
                                        .when(
                                            matches!(align, crate::markdown::Align::Center),
                                            |d| d.justify_center(),
                                        )
                                        .when(matches!(align, crate::markdown::Align::Right), |d| {
                                            d.justify_end()
                                        })
                                        .cursor_text()
                                        .text_size(px((self.prose_size * 0.88).clamp(13., 17.)))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(p.ink))
                                        .child(div().min_w_0().text_ellipsis().child(text))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |s, _, w, c| {
                                                s.editor.table_select_cell(ti, None, col);
                                                s.changed(w, c);
                                                s.focus(w, c);
                                            }),
                                        ),
                                );
                            }
                            grid = grid.child(header_row);
                            // Body rows
                            for (r_idx, row_range) in table.rows.iter().enumerate() {
                                let cells = crate::markdown::table_cells(
                                    source.get(row_range.clone()).unwrap_or_default(),
                                );
                                let mut body_row = div()
                                    .h(px(38.))
                                    .w_full()
                                    .when(r_idx > 0, |d| d.border_t_1().border_color(rgb(p.edge)))
                                    .flex()
                                    .items_center();
                                for col in 0..cols {
                                    let text =
                                        cells.get(col).map(|(_, s)| s.clone()).unwrap_or_default();
                                    let align =
                                        table.alignments.get(col).copied().unwrap_or_default();
                                    body_row = body_row.child(
                                        div()
                                            .id(("tcell-b", ti * 65536 + r_idx * 128 + col))
                                            .flex_1()
                                            .min_w_0()
                                            .h_full()
                                            .px(px(12.))
                                            .when(col > 0, |d| {
                                                d.border_l_1().border_color(rgb(p.edge))
                                            })
                                            .flex()
                                            .items_center()
                                            .when(
                                                matches!(align, crate::markdown::Align::Center),
                                                |d| d.justify_center(),
                                            )
                                            .when(
                                                matches!(align, crate::markdown::Align::Right),
                                                |d| d.justify_end(),
                                            )
                                            .cursor_text()
                                            .text_size(px((self.prose_size * 0.88).clamp(13., 17.)))
                                            .text_color(rgb(p.ink))
                                            .child(div().min_w_0().text_ellipsis().child(text))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |s, _, w, c| {
                                                    s.editor.table_select_cell(
                                                        ti,
                                                        Some(r_idx),
                                                        col,
                                                    );
                                                    s.changed(w, c);
                                                    s.focus(w, c);
                                                }),
                                            ),
                                    );
                                }
                                grid = grid.child(body_row);
                            }
                            root = root.child(grid);
                        }
                    }
                    idx = end + 1;
                }

                // Inline Local Image Previews (when caret is away from image line)
                let sel_head = self.editor.selection().head;
                for row in self.layout.iter().filter(|r| {
                    r.origin.y + r.height >= viewport.top() && r.origin.y < viewport.bottom()
                }) {
                    let Some(img_i) = row.image_index else {
                        continue;
                    };
                    if sel_head >= row.range.start && sel_head <= row.range.end {
                        continue;
                    }
                    let Some(image) = self.editor.projection().syntax.images.get(img_i).cloned()
                    else {
                        continue;
                    };
                    let left = row.origin.x - viewport.left();
                    let top = row.origin.y - viewport.top();
                    let is_remote = image.url.contains("://")
                        || image.url.starts_with("data:")
                        || image.url.starts_with("//");
                    let resolved_local = if is_remote {
                        None
                    } else {
                        let path = std::path::Path::new(&image.url);
                        let candidate = if path.is_absolute() {
                            Some(path.to_path_buf())
                        } else {
                            self.base_dir.as_ref().map(|b| b.join(path))
                        };
                        candidate.filter(|p| p.is_file())
                    };
                    let caption = if image.alt.is_empty() {
                        image.url.clone()
                    } else {
                        image.alt.clone()
                    };
                    let full_start = image.full.start;
                    let full_end = image.full.end;
                    let card = div()
                        .id(("inline-image", img_i))
                        .occlude()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |s, _, w, c| {
                                c.stop_propagation();
                                s.select_source(full_start..full_end, w, c);
                                s.focus(w, c);
                            }),
                        )
                        .absolute()
                        .left(left)
                        .top(top + px(6.))
                        .w(row.width)
                        .h(px(208.))
                        .bg(rgb(p.rail))
                        .border_1()
                        .border_color(rgb(p.edge))
                        .rounded(px(10.))
                        .overflow_hidden()
                        .cursor_pointer()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(6.));
                    let card = if let Some(path) = resolved_local {
                        card.child(
                            img(ImageSource::from(path))
                                .max_h(px(174.))
                                .max_w_full()
                                .object_fit(ObjectFit::Contain),
                        )
                        .when(!image.alt.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(rgb(p.muted))
                                    .child(image.alt.clone()),
                            )
                        })
                    } else {
                        card.child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.ink))
                                .child(caption),
                        )
                        .child(
                            div().text_size(px(11.5)).text_color(rgb(p.muted)).child(
                                if is_remote {
                                    crate::i18n::t(self.language).img_legacy_remote_disabled
                                } else {
                                    crate::i18n::t(self.language).img_legacy_local_not_found
                                },
                            ),
                        )
                    };
                    root = root.child(card);
                }
            }
            // Contextual Selection Bubble Menu — high-contrast editorial floating capsule
            let selection = self.editor.selection();
            if !self.read_only
                && !self.editor.source_mode()
                && !selection.range().is_empty()
                && !self.dragging
                && self.slash.is_none()
                && self.editor.marked_range().is_none()
            {
                let rects = selection_rects(&self.layout, selection.range());
                if let Some(first) = rects.first() {
                    let bubble_w = px(296.);
                    let bubble_h = px(38.);
                    let center_x = first.left() + first.size.width / 2. - viewport.left();
                    let left = (center_x - bubble_w / 2.)
                        .max(px(12.))
                        .min((viewport.size.width - bubble_w - px(12.)).max(px(12.)));
                    let above = first.top() - viewport.top() - bubble_h - px(10.);
                    let top = if above >= px(8.) {
                        above
                    } else {
                        (first.bottom() - viewport.top() + px(10.))
                            .min((viewport.size.height - bubble_h - px(8.)).max(px(8.)))
                    };
                    let bp = p.floating();
                    root = root.child(
                        div()
                            .id("bubble-menu")
                            .role(Role::Toolbar)
                            .aria_label(crate::i18n::t(self.language).bubble_aria)
                            .occlude()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .absolute()
                            .left(left)
                            .top(top)
                            .h(bubble_h)
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .bg(rgb(bp.paper))
                            .border_1()
                            .border_color(rgb(bp.edge))
                            .rounded(px(10.))
                            .shadow_lg()
                            .child(
                                IconButton::new(
                                    "bubble-bold",
                                    "bold",
                                    super::platform::labeled_shortcut(
                                        crate::i18n::t(self.language).fmt_bold,
                                        "B",
                                    ),
                                    bp,
                                )
                                .compact()
                                .on_click(cx.listener(|s, _, w, c| s.format("**", w, c))),
                            )
                            .child(
                                IconButton::new(
                                    "bubble-italic",
                                    "italic",
                                    super::platform::labeled_shortcut(
                                        crate::i18n::t(self.language).fmt_italic,
                                        "I",
                                    ),
                                    bp,
                                )
                                .compact()
                                .on_click(cx.listener(|s, _, w, c| s.format("*", w, c))),
                            )
                            .child(
                                IconButton::new(
                                    "bubble-strike",
                                    "strikethrough",
                                    super::platform::labeled_shift_shortcut(
                                        crate::i18n::t(self.language).fmt_strike,
                                        "X",
                                    ),
                                    bp,
                                )
                                .compact()
                                .on_click(cx.listener(|s, _, w, c| s.format("~~", w, c))),
                            )
                            .child(
                                IconButton::new(
                                    "bubble-code",
                                    "code",
                                    super::platform::labeled_shortcut(
                                        crate::i18n::t(self.language).fmt_inline_code,
                                        "E",
                                    ),
                                    bp,
                                )
                                .compact()
                                .on_click(cx.listener(|s, _, w, c| s.format("`", w, c))),
                            )
                            .child(div().w(px(1.)).h(px(16.)).mx(px(3.)).bg(rgb(bp.edge)))
                            .child(
                                IconButton::new(
                                    "bubble-h1",
                                    "h1",
                                    super::platform::labeled_shortcut(
                                        crate::i18n::t(self.language).fmt_h1,
                                        "1",
                                    ),
                                    bp,
                                )
                                .compact()
                                .on_click(cx.listener(|s, _, w, c| s.block(1, w, c))),
                            )
                            .child(
                                IconButton::new(
                                    "bubble-h2",
                                    "h2",
                                    super::platform::labeled_shortcut(
                                        crate::i18n::t(self.language).fmt_h2,
                                        "2",
                                    ),
                                    bp,
                                )
                                .compact()
                                .on_click(cx.listener(|s, _, w, c| s.block(2, w, c))),
                            )
                            .child(
                                IconButton::new(
                                    "bubble-h3",
                                    "h3",
                                    super::platform::labeled_shortcut(
                                        crate::i18n::t(self.language).fmt_h3,
                                        "3",
                                    ),
                                    bp,
                                )
                                .compact()
                                .on_click(cx.listener(|s, _, w, c| s.block(3, w, c))),
                            )
                            .child(div().w(px(1.)).h(px(16.)).mx(px(3.)).bg(rgb(bp.edge)))
                            .child(
                                IconButton::new(
                                    "bubble-link",
                                    "link",
                                    super::platform::labeled_shortcut(
                                        crate::i18n::t(self.language).fmt_edit_link,
                                        "K",
                                    ),
                                    bp,
                                )
                                .compact()
                                .on_click(cx.listener(|_, _, _, c| c.emit(Changed::Link))),
                            ),
                    );
                }
            }
        }
        let slash_open = self.slash.is_some();
        let slash_presence = Presence::new("writer-slash", slash_open)
            .transition(Transition::new(Duration::from_millis(if slash_open {
                120
            } else {
                75
            })))
            .sample(window, cx);
        if slash_presence.should_render() {
            let selected = self.slash.unwrap_or(0);
            let caret = if is_prose {
                let head = self.prose.selection().head();
                let layout = self.prose_layout.borrow();
                layout
                    .caret_bounds(head)
                    .or_else(|| layout.caret_bounds(head.saturating_sub(1)))
                    .unwrap_or(viewport)
            } else {
                self.caret(self.editor.selection().head)
                    .unwrap_or(self.bounds)
            };
            let viewport = self.scroll.bounds();
            let choices = self.choices();
            let row_h = 32.;
            let group_h = 24.;
            // Measure exact cumulative heights so we NEVER clip a row in half at the bottom edge.
            let mut item_heights: Vec<f32> = Vec::new();
            let mut prev_group = "";
            if choices.is_empty() {
                item_heights.push(row_h);
            } else {
                for &idx in &choices {
                    let g = BLOCKS[idx].group;
                    if g != prev_group {
                        item_heights.push(group_h);
                        prev_group = g;
                    }
                    item_heights.push(row_h);
                }
            }
            let content_height: f32 = item_heights.iter().sum();
            let pad_v = 10.;
            let max_list_h = 392.0_f32;
            let above = (caret.top() - viewport.top() - px(8.)).max(px(0.));
            let below_start = caret.bottom() - viewport.top() + px(6.);
            let below_space = (viewport.size.height - below_start - px(8.)).max(px(0.));
            let desired_h = content_height.min(max_list_h) + pad_v;
            let flip = below_space < px(desired_h) && above > below_space;
            let available = if flip { above } else { below_space };
            let budget = (f32::from(available) - pad_v).min(max_list_h).max(row_h);
            let final_list_h = if content_height <= budget {
                content_height
            } else {
                let mut acc = 0.0_f32;
                for h in &item_heights {
                    if acc + *h > budget {
                        break;
                    }
                    acc += *h;
                }
                acc.max(row_h)
            };
            let height = final_list_h + pad_v;
            let menu_w = px(240.);
            let preview_w = px(192.);
            let preview_gap = px(6.);
            let left = (caret.left() - viewport.left())
                .max(px(12.))
                .min((viewport.size.width - menu_w - px(12.)).max(px(12.)));
            let base_top = if flip {
                caret.top() - viewport.top() - px(height + 6.)
            } else {
                below_start
            };
            let shift = if cx.reduce_motion() {
                0.
            } else {
                let d = (1. - slash_presence.progress) * 4.;
                if flip { d } else { -d }
            };
            let top = (base_top + px(shift)).max(px(8.));
            let sp = super::prose_view::floating_palette(p);
            let active_choice = choices.get(selected).or_else(|| choices.first()).copied();
            let mut menu = div()
                .id("slash-menu")
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .absolute()
                .left(left)
                .top(top)
                .opacity(slash_presence.progress)
                .w(menu_w)
                .p(px(5.))
                .bg(rgb(sp.paper))
                .border_1()
                .border_color(rgb(sp.edge))
                .rounded(px(9.))
                .shadow_md();
            let has_pinned_ai = choices.first() == Some(&12);
            let pinned_ai_h = if has_pinned_ai { row_h + 9. } else { 0. };
            let scroll_list_h = if has_pinned_ai {
                (final_list_h - pinned_ai_h).max(row_h)
            } else {
                final_list_h
            };

            if has_pinned_ai {
                let b = &BLOCKS[12];
                let is_selected = selected == 0;
                let hint_label = super::platform::shift_shortcut("K");
                menu = menu.child(
                    div()
                        .id(("slash-row", 12usize))
                        .pb(px(4.))
                        .mb(px(4.))
                        .border_b_1()
                        .border_color(Hsla {
                            a: 0.55,
                            ..rgb(sp.edge).into()
                        })
                        .on_hover(cx.listener(|s, hovered: &bool, _, c| {
                            if *hovered && s.slash != Some(0) {
                                s.slash = Some(0);
                                c.notify();
                            }
                        }))
                        .child(
                            Button::new(("slash", 12usize))
                                .ghost()
                                .h(px(row_h))
                                .w_full()
                                .px(px(8.))
                                .rounded(px(6.))
                                .justify_start()
                                .when(is_selected, |btn| btn.bg(rgb(sp.hover)))
                                .accessibility_label(localized_block_title(12, self.language))
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(9.))
                                        .child(
                                            div()
                                                .size(px(16.))
                                                .flex_shrink_0()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .text_color(rgb(sp.accent))
                                                .child(icon(b.icon).with_size(px(15.))),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_size(px(13.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(rgb(sp.ink))
                                                .text_ellipsis()
                                                .child(localized_block_title(12, self.language)),
                                        )
                                        .child(
                                            super::ui::UiKbd::new(hint_label, sp)
                                                .compact()
                                                .active(is_selected),
                                        ),
                                )
                                .on_click(cx.listener(|s, _, w, c| s.block(12, w, c))),
                        ),
                );
            }

            let mut items = div()
                .id("slash-choices")
                .h(px(scroll_list_h))
                .overflow_y_scroll()
                .track_scroll(&self.slash_scroll);
            if choices.is_empty() {
                items = items.child(
                    div()
                        .h(px(row_h))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .text_size(px(12.5))
                        .text_color(rgb(sp.muted))
                        .child(crate::i18n::t(self.language).slash_no_match),
                );
            }
            let mut last_group = "";
            let mut first_in_scroll = true;
            for (position, index) in choices.iter().copied().enumerate() {
                if has_pinned_ai && position == 0 {
                    continue;
                }
                let b = &BLOCKS[index];
                if b.group != last_group {
                    last_group = b.group;
                    items = items.child(
                        div()
                            .h(px(group_h))
                            .px(px(8.))
                            .pt(px(if first_in_scroll { 2. } else { 5. }))
                            .flex()
                            .items_center()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(Hsla {
                                a: 0.72,
                                ..rgb(sp.muted).into()
                            })
                            .child(localized_block_group(index, self.language)),
                    );
                }
                first_in_scroll = false;
                let is_selected = position == selected;
                items = items.child(
                    div()
                        .id(("slash-row", index))
                        .on_hover(cx.listener(move |s, hovered: &bool, _, c| {
                            if *hovered && s.slash != Some(position) {
                                s.slash = Some(position);
                                c.notify();
                            }
                        }))
                        .child(
                            Button::new(("slash", index))
                                .ghost()
                                .h(px(row_h))
                                .w_full()
                                .px(px(8.))
                                .rounded(px(6.))
                                .justify_start()
                                .when(is_selected, |btn| btn.bg(rgb(sp.hover)))
                                .accessibility_label(localized_block_title(index, self.language))
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(9.))
                                        .child(
                                            div()
                                                .size(px(16.))
                                                .flex_shrink_0()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .text_color(rgb(if is_selected {
                                                    sp.accent
                                                } else {
                                                    sp.muted
                                                }))
                                                .child(icon(b.icon).with_size(px(15.))),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_size(px(13.))
                                                .font_weight(FontWeight::NORMAL)
                                                .text_color(rgb(sp.ink))
                                                .text_ellipsis()
                                                .child(localized_block_title(index, self.language)),
                                        )
                                        .when(!b.hint.is_empty(), |d| {
                                            d.child(
                                                super::ui::UiKbd::new(b.hint, sp)
                                                    .compact()
                                                    .active(is_selected),
                                            )
                                        }),
                                )
                                .on_click(cx.listener(move |s, _, w, c| s.block(index, w, c))),
                        ),
                );
            }
            menu = menu.child(items);
            root = root.child(menu);
            // Side Live Visual Preview Card (shown beside slash menu when window has room!)
            if let Some(preview_idx) = active_choice {
                let b = &BLOCKS[preview_idx];
                let right_slot = left + menu_w + preview_gap;
                let preview_left = if right_slot + preview_w + px(12.) <= viewport.size.width {
                    Some(right_slot)
                } else if left >= preview_w + preview_gap + px(12.) {
                    Some(left - preview_w - preview_gap)
                } else {
                    None
                };
                if let Some(pl) = preview_left {
                    root = root.child(super::prose_view::render_slash_preview_card(
                        preview_idx,
                        b,
                        pl,
                        top,
                        slash_presence.progress,
                        p,
                        cx.theme().mono_font_family.clone(),
                    ));
                }
            }
        }
        if self.table_picker && !self.read_only {
            let caret = if is_prose {
                let head = self.prose.selection().head();
                let layout = self.prose_layout.borrow();
                layout
                    .caret_bounds(head)
                    .or_else(|| layout.caret_bounds(head.saturating_sub(1)))
                    .unwrap_or(viewport)
            } else {
                self.caret(self.editor.selection().head)
                    .unwrap_or(self.bounds)
            };
            let picker_w = px(214.);
            let picker_h = 192.0_f32;
            let below_start = caret.bottom() - viewport.top() + px(6.);
            let below_space = (viewport.size.height - below_start - px(8.)).max(px(0.));
            let above = (caret.top() - viewport.top() - px(8.)).max(px(0.));
            let flip = below_space < px(picker_h) && above > below_space;
            let picker_left = (caret.left() - viewport.left())
                .max(px(12.))
                .min((viewport.size.width - picker_w - px(12.)).max(px(12.)));
            let picker_top = if flip {
                (caret.top() - viewport.top() - px(picker_h + 6.)).max(px(8.))
            } else {
                below_start.max(px(8.))
            };
            root = root.child(super::prose_view::render_slash_table_picker(
                self.slash_table_dims,
                picker_left,
                picker_top,
                1.0,
                p,
                cx,
            ));
        }
        root = root.vertical_scrollbar(&self.scroll);
        root.into_any_element()
    }
}

struct Surface {
    writer: Entity<Writer>,
}
impl Element for Surface {
    type RequestLayoutState = Rc<RefCell<Vec<Row>>>;
    type PrepaintState = Vec<Row>;
    fn id(&self) -> Option<ElementId> {
        Some("writing-surface".into())
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let rows = Rc::new(RefCell::new(vec![]));
        let output = rows.clone();
        let writer = self.writer.clone();
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let id = window.request_measured_layout(style, move |known, available, window, cx| {
            let width = known
                .width
                .unwrap_or_else(|| match available.width {
                    AvailableSpace::Definite(w) => w,
                    _ => px(720.),
                })
                .max(px(80.));
            let view = writer.read(cx);
            let text = view.editor.text();
            let source_mode = view.editor.source_mode();
            let projection = view.editor.projection();
            let sel_head = view.editor.selection().head;
            let doc_head = view.editor.document.selection().head;
            let active_table = if source_mode {
                None
            } else {
                view.editor.table_at(doc_head)
            };
            let focus_range = if view.paragraph_focus && !text.is_empty() {
                let clamped = sel_head.min(text.len());
                let mut f_start = 0usize;
                for (pos, _) in text[..clamped].match_indices("\n\n") {
                    f_start = pos + 2;
                }
                let f_end = text[clamped..]
                    .find("\n\n")
                    .map_or(text.len(), |i| clamped + i);
                Some(f_start..f_end)
            } else {
                None
            };
            let mut top = px(0.);
            let mut start = 0;
            let mut prev_code = false;
            let mut prev_table: Option<usize> = None;
            let mut shaped = vec![];
            for (line_idx, line) in text.split('\n').enumerate() {
                let heading = view.editor.heading_at(start);
                let block = view.editor.block_at(start);
                let code = matches!(block, Block::Code { .. });
                let src_start = projection.source_offset(start).unwrap_or(usize::MAX);
                let table_index = if !source_mode {
                    projection
                        .syntax
                        .tables
                        .iter()
                        .position(|t| t.full.start <= src_start && src_start < t.full.end)
                } else {
                    None
                };
                let image_index = if !source_mode
                    && table_index.is_none()
                    && matches!(block, Block::Paragraph)
                    && heading == 0
                {
                    let src_end = projection
                        .source_offset(start + line.len())
                        .unwrap_or(src_start);
                    projection
                        .syntax
                        .images
                        .iter()
                        .position(|img| img.full.start == src_start && img.full.end == src_end)
                } else {
                    None
                };
                if prev_code && !code {
                    top += px(14.);
                }
                if prev_table.is_some() && prev_table != table_index {
                    top += px(14.);
                }
                if let Some(ti) = table_index
                    && prev_table != Some(ti)
                {
                    top += if active_table == Some(ti) {
                        px(42.)
                    } else {
                        px(10.)
                    };
                }
                let thematic_break = !source_mode
                    && table_index.is_none()
                    && image_index.is_none()
                    && matches!(block, Block::Paragraph)
                    && heading == 0
                    && is_thematic_break(line);
                let gutter = if source_mode {
                    px(52.)
                } else {
                    match &block {
                        Block::List { depth, .. } => px(36. + *depth as f32 * 24.),
                        Block::Quote { depth } => px(16. + (*depth).saturating_sub(1) as f32 * 20.),
                        Block::Code { .. } => px(16.),
                        _ => px(0.),
                    }
                };
                let line_width =
                    (width - gutter - if code { px(16.) } else { px(0.) }).max(px(40.));
                if matches!(block, Block::Code { first: true, .. }) {
                    top += px(48.);
                } else if start > 0 && heading > 0 && !source_mode {
                    top += match heading {
                        1 => px(16.),
                        2 => px(14.),
                        3 => px(10.),
                        _ => px(6.),
                    };
                }
                let table_visual = table_index.is_some() && table_index != active_table;
                let image_visual =
                    image_index.is_some() && !(sel_head >= start && sel_head <= start + line.len());
                let font_size = if source_mode {
                    px(view.code_size.clamp(12., 18.))
                } else {
                    px(view.prose_size
                        * if code || table_index.is_some() {
                            0.88
                        } else {
                            match heading {
                                1 => 2.0,
                                2 => 1.48,
                                3 => 1.24,
                                _ => 1.,
                            }
                        })
                };
                let line_height = if source_mode {
                    font_size * 1.62
                } else if let (Some(ti), true) = (table_index, table_visual) {
                    let t = &projection.syntax.tables[ti];
                    if t.head.start <= src_start && src_start < t.head.end {
                        px(40.)
                    } else if t.delimiter.start <= src_start && src_start < t.delimiter.end {
                        px(1.)
                    } else {
                        px(38.)
                    }
                } else if image_visual {
                    px(220.)
                } else if matches!(block, Block::List { task: Some(_), .. }) {
                    px((view.prose_size * 1.85).max(34.))
                } else if thematic_break {
                    px(28.)
                } else if line.is_empty() && !text.is_empty() && !code {
                    px(view.prose_size * 0.85)
                } else if code || table_index.is_some() {
                    font_size * view.line_height_ratio
                } else if heading > 0 {
                    font_size
                        * match heading {
                            1 => 1.28,
                            2 => 1.32,
                            _ => 1.38,
                        }
                } else {
                    font_size * view.line_height_ratio
                };
                let effective_prose_font =
                    if view.serif && view.prose_font == crate::preferences::ProseFont::System {
                        crate::preferences::ProseFont::Serif
                    } else {
                        view.prose_font
                    };
                let use_code_font = source_mode || code || table_index.is_some();
                let mut font = font(if use_code_font {
                    super::theme::resolve_code_font(&view.code_font_family, cx)
                } else {
                    super::theme::resolve_prose_font(
                        effective_prose_font,
                        &view.prose_font_family,
                        &view.code_font_family,
                        cx,
                    )
                });
                font.fallbacks = super::theme::prose_font_fallbacks(
                    if use_code_font {
                        crate::preferences::ProseFont::Mono
                    } else {
                        effective_prose_font
                    },
                    cx,
                );
                if heading > 0 {
                    font.weight = FontWeight::SEMIBOLD;
                }
                let shown: SharedString = if text.is_empty() {
                    match heading {
                        1 => crate::i18n::current().fmt_h1,
                        2 => crate::i18n::current().fmt_h2,
                        3 => crate::i18n::current().fmt_h3,
                        4..=6 => crate::i18n::current().ph_heading,
                        _ => crate::i18n::current().ph_legacy_empty,
                    }
                    .into()
                } else if line.is_empty() {
                    " ".into()
                } else {
                    line.to_owned().into()
                };
                let task_done = matches!(
                    block,
                    Block::List {
                        task: Some((_, true)),
                        ..
                    }
                );
                let is_quote = matches!(block, Block::Quote { .. });
                let dimmed = focus_range
                    .as_ref()
                    .is_some_and(|r| start + line.len() < r.start || start > r.end);
                let mut base_color: Hsla = if text.is_empty() {
                    Hsla {
                        a: 0.65,
                        ..rgb(view.palette.muted).into()
                    }
                } else if task_done {
                    rgb(view.palette.muted).into()
                } else if is_quote {
                    Hsla {
                        a: 0.82,
                        ..rgb(view.palette.ink).into()
                    }
                } else {
                    rgb(view.palette.ink).into()
                };
                if dimmed {
                    base_color.a *= 0.26;
                }
                let base_run = TextRun {
                    len: shown.len(),
                    font,
                    color: base_color,
                    background_color: None,
                    underline: None,
                    strikethrough: if task_done && !line.is_empty() {
                        Some(StrikethroughStyle {
                            thickness: px(1.),
                            color: Some(base_color),
                        })
                    } else {
                        None
                    },
                };
                let mut runs = Vec::new();
                if !line.is_empty() {
                    if source_mode {
                        runs = source_markdown_runs(line, &base_run, view.palette, dimmed);
                    } else if let Block::Code { index, .. } = &block {
                        let mut cursor = start;
                        for (range, color, bold, italic) in
                            view.code_tokens(*index, start..start + line.len())
                        {
                            if range.start > cursor {
                                let mut gap = base_run.clone();
                                gap.len = range.start - cursor;
                                runs.push(gap);
                            }
                            let mut run = base_run.clone();
                            run.len = range.len();
                            let mut c: Hsla = rgb(color).into();
                            if dimmed {
                                c.a *= 0.26;
                            }
                            run.color = c;
                            if bold {
                                run.font.weight = FontWeight::BOLD;
                            }
                            if italic {
                                run.font.style = FontStyle::Italic;
                            }
                            runs.push(run);
                            cursor = range.end;
                        }
                        if cursor > start && cursor < start + line.len() {
                            let mut tail = base_run.clone();
                            tail.len = start + line.len() - cursor;
                            runs.push(tail);
                        }
                    }
                    if runs.is_empty() {
                        for (range, style) in view.editor.styled_ranges(start..start + line.len()) {
                            let mut run = base_run.clone();
                            run.len = range.len();
                            if style.bold {
                                run.font.weight = FontWeight::BOLD;
                            }
                            if style.italic {
                                run.font.style = FontStyle::Italic;
                            }
                            if style.code {
                                run.font = gpui_kit::font(cx.theme().mono_font_family.clone());
                                let mut c: Hsla = rgb(view.palette.accent).into();
                                if dimmed {
                                    c.a *= 0.26;
                                }
                                run.color = c;
                                run.background_color = Some(Hsla {
                                    a: if dimmed { 0.2 } else { 0.72 },
                                    ..rgb(view.palette.hover).into()
                                });
                            }
                            if style.math {
                                run.font = gpui_kit::font(cx.theme().mono_font_family.clone());
                                let mut c: Hsla = rgb(view.palette.accent).into();
                                if dimmed {
                                    c.a *= 0.26;
                                }
                                run.color = c;
                                run.background_color = Some(Hsla {
                                    a: if dimmed { 0.15 } else { 0.45 },
                                    ..rgb(view.palette.hover).into()
                                });
                            }
                            if style.link.is_some() {
                                let mut c: Hsla = rgb(view.palette.accent).into();
                                if dimmed {
                                    c.a *= 0.26;
                                }
                                run.color = c;
                                run.underline = Some(UnderlineStyle {
                                    thickness: px(1.),
                                    color: Some(Hsla {
                                        a: if dimmed { 0.18 } else { 0.55 },
                                        ..rgb(view.palette.accent).into()
                                    }),
                                    wavy: false,
                                });
                            }
                            if style.strike {
                                run.strikethrough = Some(StrikethroughStyle {
                                    thickness: px(1.),
                                    color: None,
                                });
                            }
                            runs.push(run);
                        }
                    }
                }
                if runs.is_empty() {
                    runs.push(base_run.clone());
                }
                let marker = if let Block::List {
                    marker, task: None, ..
                } = &block
                {
                    if marker.is_empty() {
                        None
                    } else {
                        let mut run = base_run.clone();
                        run.len = marker.len();
                        let mut mc: Hsla = rgb(view.palette.muted).into();
                        if dimmed {
                            mc.a *= 0.26;
                        }
                        run.color = mc;
                        window
                            .text_system()
                            .shape_text(
                                marker.clone().into(),
                                px(view.prose_size),
                                &[run],
                                None,
                                None,
                            )
                            .ok()
                            .and_then(|v| v.into_iter().next())
                            .map(Rc::new)
                    }
                } else {
                    None
                };
                if let Ok(lines) =
                    window
                        .text_system()
                        .shape_text(shown, font_size, &runs, Some(line_width), None)
                {
                    for shape in lines {
                        let height = if table_visual || image_visual {
                            line_height
                        } else {
                            shape.size(line_height).height
                        };
                        shaped.push(Row {
                            range: start..start + line.len(),
                            shape: Rc::new(shape),
                            origin: point(gutter, top),
                            height,
                            line_height,
                            font_size,
                            block: block.clone(),
                            marker: marker.clone(),
                            width: line_width,
                            thematic_break,
                            table_index,
                            image_index,
                            line_no: source_mode.then_some(line_idx + 1),
                        });
                        top += height;
                    }
                }
                prev_code = code;
                prev_table = table_index;
                start += line.len() + 1;
            }
            if prev_code || prev_table.is_some() {
                top += px(14.);
            }
            *output.borrow_mut() = shaped;
            size(width, top.max(px(40.)))
        });
        (id, rows)
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<Row> {
        let mut rows = state.borrow().clone();
        for row in &mut rows {
            row.origin += bounds.origin;
        }
        self.writer.update(cx, |writer, cx| {
            let controls_changed = writer.layout.len() != rows.len()
                || writer.layout.iter().zip(&rows).any(|(a, b)| {
                    a.origin != b.origin
                        || a.height != b.height
                        || a.width != b.width
                        || a.block != b.block
                        || a.table_index != b.table_index
                        || a.image_index != b.image_index
                });
            writer.layout = rows.clone();
            writer.bounds = bounds;
            // Child controls use the measured text geometry. Schedule their
            // next frame immediately after reflow rather than waiting for blink.
            if controls_changed {
                cx.notify();
            }
            if writer.reveal {
                if let Some(caret) = writer.caret(writer.editor.selection().head) {
                    if writer.typewriter {
                        let viewport = writer.scroll.bounds();
                        let current_offset = writer.scroll.offset();
                        let caret_content_y = caret.top() - viewport.top() - current_offset.y;
                        let target_y = (caret_content_y - viewport.size.height * 0.42).max(px(0.));
                        writer.scroll.set_offset(point(px(0.), -target_y));
                    } else {
                        window.request_autoscroll(caret);
                    }
                }
                writer.reveal = false;
            }
        });
        rows
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        rows: &mut Vec<Row>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let writer = self.writer.read(cx);
        let focus = writer.focus.clone();
        let selection = writer.editor.selection();
        let sel_range = selection.range();
        let p = writer.palette;
        let caret = writer.caret(selection.head);
        let marked = writer.editor.marked_range();
        let caret_visible =
            writer.caret_placed && writer.blink_on && !writer.read_only && focus.is_focused(window);
        let read_only = writer.read_only;
        let source_mode = writer.editor.source_mode();
        let active_table = if source_mode {
            None
        } else {
            writer
                .editor
                .table_at(writer.editor.document.selection().head)
        };

        if source_mode {
            // Subtle vertical gutter hairline separating line numbers from source text
            window.paint_quad(fill(
                Bounds::new(
                    point(bounds.left() + px(40.), bounds.top()),
                    size(px(1.), bounds.size.height),
                ),
                Hsla {
                    a: if p.dark { 0.45 } else { 0.55 },
                    ..rgb(p.edge).into()
                },
            ));
            let gutter_font = gpui_kit::font(cx.theme().mono_font_family.clone());
            let gutter_size = px((writer.code_size - 2.0).clamp(10.5, 13.0));
            for row in rows.iter() {
                let is_active =
                    selection.head >= row.range.start && selection.head <= row.range.end;
                if is_active {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(bounds.left() + px(42.), row.origin.y),
                            size((bounds.size.width - px(42.)).max(px(0.)), row.height),
                        ),
                        p.accent_soft(if p.dark { 0.10 } else { 0.055 }),
                    ));
                }
                if let Some(no) = row.line_no {
                    let num_str: SharedString = no.to_string().into();
                    let num_color: Hsla = if is_active {
                        rgb(p.accent).into()
                    } else {
                        Hsla {
                            a: if p.dark { 0.52 } else { 0.58 },
                            ..rgb(p.muted).into()
                        }
                    };
                    let run = TextRun {
                        len: num_str.len(),
                        font: gutter_font.clone(),
                        color: num_color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    if let Ok(shaped) = window.text_system().shape_text(
                        num_str,
                        gutter_size,
                        &[run],
                        Some(px(34.)),
                        None,
                    ) && let Some(line_shape) = shaped.into_iter().next()
                    {
                        let _ = line_shape.paint(
                            point(bounds.left(), row.origin.y),
                            row.line_height,
                            TextAlign::Right,
                            None,
                            window,
                            cx,
                        );
                    }
                }
            }
        }

        // Paint unified rounded cards for contiguous code blocks & active editable tables
        let mut i = 0;
        while i < rows.len() {
            if let Block::Code { index, .. } = rows[i].block {
                let first_origin = rows[i].origin;
                let card_width = rows[i].width + px(32.);
                let mut end = i;
                while end + 1 < rows.len()
                    && matches!(rows[end + 1].block, Block::Code { index: next, .. } if next == index)
                {
                    end += 1;
                }
                let card_top = first_origin.y - px(46.);
                let card_bottom = rows[end].origin.y + rows[end].height + px(12.);
                let card_bounds = Bounds::new(
                    point(first_origin.x - px(16.), card_top),
                    size(card_width, card_bottom - card_top),
                );
                window.paint_quad(quad(
                    card_bounds,
                    Corners::all(px(10.)),
                    rgb(p.rail),
                    Edges::all(px(1.)),
                    rgb(p.edge),
                    BorderStyle::Solid,
                ));
                window.paint_quad(fill(
                    Bounds::new(
                        point(card_bounds.left() + px(1.), card_top + px(36.)),
                        size(card_width - px(2.), px(1.)),
                    ),
                    Hsla {
                        a: 0.7,
                        ..rgb(p.edge).into()
                    },
                ));
                i = end + 1;
            } else if let Some(ti) = rows[i].table_index
                && active_table == Some(ti)
            {
                let first_origin = rows[i].origin;
                let width = rows[i].width;
                let mut end = i;
                while end + 1 < rows.len() && rows[end + 1].table_index == Some(ti) {
                    end += 1;
                }
                let card_top = first_origin.y - px(6.);
                let card_bottom = rows[end].origin.y + rows[end].height + px(8.);
                window.paint_quad(quad(
                    Bounds::new(
                        point(first_origin.x - px(10.), card_top),
                        size(width + px(20.), card_bottom - card_top),
                    ),
                    Corners::all(px(10.)),
                    rgb(p.rail),
                    Edges::all(px(1.)),
                    Hsla {
                        a: 0.65,
                        ..rgb(p.accent).into()
                    },
                    BorderStyle::Solid,
                ));
                i = end + 1;
            } else {
                i += 1;
            }
        }

        for row in rows.iter() {
            if let Block::Quote { depth } = row.block {
                for level in 0..depth {
                    window.paint_quad(quad(
                        Bounds::new(
                            point(
                                bounds.origin.x + px(level as f32 * 20.),
                                row.origin.y + px(2.),
                            ),
                            size(px(2.5), (row.height - px(4.)).max(px(2.))),
                        ),
                        Corners::all(px(1.25)),
                        Hsla {
                            a: 0.42,
                            ..rgb(p.accent).into()
                        },
                        Edges::default(),
                        transparent_black(),
                        BorderStyle::Solid,
                    ));
                }
            }
            if row.thematic_break {
                let caret_inside = selection.head >= row.range.start
                    && selection.head <= row.range.end
                    || (!sel_range.is_empty()
                        && sel_range.start <= row.range.end
                        && sel_range.end >= row.range.start);
                if !caret_inside {
                    let rule_y = row.origin.y + row.height / 2.;
                    window.paint_quad(fill(
                        Bounds::new(point(row.origin.x, rule_y), size(row.width, px(1.))),
                        rgb(p.edge),
                    ));
                }
            }
            if let Some(marker) = &row.marker {
                let _ = marker.paint(
                    row.origin - point(px(26.), px(0.)),
                    row.line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
        }
        if !read_only {
            window.handle_input(
                &focus,
                ElementInputHandler::new(bounds, self.writer.clone()),
                cx,
            );
        }
        for rect in selection_rects(rows, sel_range.clone()) {
            window.paint_quad(fill(
                rect,
                Hsla {
                    a: 0.18,
                    ..rgb(p.accent).into()
                },
            ));
        }
        for row in rows.iter() {
            if row.table_index.is_some() && row.table_index != active_table {
                continue;
            }
            if row.image_index.is_some()
                && !(selection.head >= row.range.start && selection.head <= row.range.end)
            {
                continue;
            }
            if row.thematic_break {
                let caret_inside = selection.head >= row.range.start
                    && selection.head <= row.range.end
                    || (!sel_range.is_empty()
                        && sel_range.start <= row.range.end
                        && sel_range.end >= row.range.start);
                if !caret_inside {
                    continue;
                }
            }
            let _ = row.shape.paint(
                row.origin,
                row.line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
        if let Some(marked) = marked {
            for rect in selection_rects(rows, marked) {
                window.paint_quad(fill(
                    Bounds::new(
                        point(rect.left(), rect.bottom() - px(2.)),
                        size(rect.size.width, px(1.)),
                    ),
                    rgb(p.accent),
                ));
            }
        }
        if sel_range.is_empty()
            && caret_visible
            && let Some(caret) = caret
        {
            window.paint_quad(fill(caret, rgb(p.accent)));
        }
    }
}

fn source_markdown_runs(line: &str, base: &TextRun, p: Palette, dimmed: bool) -> Vec<TextRun> {
    let tint = |hex: u32, alpha: f32| {
        let mut c: Hsla = rgb(hex).into();
        c.a = if dimmed { alpha * 0.26 } else { alpha };
        c
    };
    let make_run = |len: usize, color: Hsla, weight: Option<FontWeight>, italic: bool| {
        let mut r = base.clone();
        r.len = len;
        r.color = color;
        if let Some(w) = weight {
            r.font.weight = w;
        }
        if italic {
            r.font.style = FontStyle::Italic;
        }
        r
    };

    let bytes = line.as_bytes();
    let indent = bytes
        .iter()
        .take_while(|&&b| b == b' ' || b == b'\t')
        .count();
    let rest = &line[indent..];

    // 1. ATX Headings (`# Title`)
    let hashes = rest.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) && rest.as_bytes().get(hashes) == Some(&b' ') {
        let prefix_len = indent + hashes + 1;
        let mut out = vec![make_run(
            prefix_len,
            tint(p.muted, 0.65),
            Some(FontWeight::SEMIBOLD),
            false,
        )];
        if line.len() > prefix_len {
            out.push(make_run(
                line.len() - prefix_len,
                tint(p.accent, 0.96),
                Some(FontWeight::SEMIBOLD),
                false,
            ));
        }
        return out;
    }

    // 2. Code fences (``` / ~~~)
    if rest.starts_with("```") || rest.starts_with("~~~") {
        let fence_ch = rest.as_bytes()[0];
        let fence_len = rest.bytes().take_while(|&b| b == fence_ch).count();
        let split = indent + fence_len;
        let mut out = vec![make_run(split, tint(p.accent, 0.90), None, false)];
        if line.len() > split {
            out.push(make_run(
                line.len() - split,
                tint(p.muted, 0.85),
                None,
                true,
            ));
        }
        return out;
    }

    // 3. Blockquotes (`> `)
    if rest.starts_with('>') {
        let mut q = 0usize;
        while q < rest.len() && matches!(rest.as_bytes()[q], b'>' | b' ') {
            q += 1;
        }
        let split = indent + q;
        let mut out = vec![make_run(split, tint(p.accent, 0.85), None, false)];
        if line.len() > split {
            out.push(make_run(
                line.len() - split,
                tint(p.muted, 0.92),
                None,
                false,
            ));
        }
        return out;
    }

    // 4. Table rows (`| ... |`)
    if rest.starts_with('|') {
        let is_delim = rest
            .bytes()
            .all(|b| matches!(b, b'|' | b'-' | b':' | b' ' | b'\t'));
        if is_delim {
            return vec![make_run(line.len(), tint(p.muted, 0.58), None, false)];
        }
        let mut out = Vec::new();
        let mut cur = 0usize;
        for (i, ch) in line.char_indices() {
            if ch == '|' {
                if i > cur {
                    out.push(make_run(i - cur, base.color, None, false));
                }
                out.push(make_run(1, tint(p.muted, 0.62), None, false));
                cur = i + 1;
            }
        }
        if cur < line.len() {
            out.push(make_run(line.len() - cur, base.color, None, false));
        }
        return out;
    }

    // 5. List / task markers (`- [ ] `, `- `, `1. `) + inline syntax highlights
    let mut out = Vec::new();
    let mut cursor = 0usize;
    let marker_len = if let Some(after) = rest
        .strip_prefix("- [ ] ")
        .or_else(|| rest.strip_prefix("- [x] "))
        .or_else(|| rest.strip_prefix("- [X] "))
        .or_else(|| rest.strip_prefix("* [ ] "))
        .or_else(|| rest.strip_prefix("* [x] "))
    {
        Some(rest.len() - after.len())
    } else if rest.starts_with("- ") || rest.starts_with("* ") || rest.starts_with("+ ") {
        Some(2)
    } else {
        let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digits > 0
            && rest.as_bytes().get(digits) == Some(&b'.')
            && rest.as_bytes().get(digits + 1) == Some(&b' ')
        {
            Some(digits + 2)
        } else {
            None
        }
    };
    if let Some(mlen) = marker_len {
        let split = indent + mlen;
        out.push(make_run(
            split,
            tint(p.accent, 0.88),
            Some(FontWeight::MEDIUM),
            false,
        ));
        cursor = split;
    }

    // Inline scan for `<html ...>`, `` `code` ``, `**bold**`, `[label](url)`
    let tag_color = tint(if p.dark { 0x7EB8DA } else { 0x2E6B8A }, 0.92);
    let code_color = tint(p.accent, 0.95);
    let link_color = tint(p.accent, 0.90);
    let muted_punct = tint(p.muted, 0.72);
    let mut i = cursor;
    while i < bytes.len() {
        if bytes[i] == b'`'
            && let Some(rel_end) = line[i + 1..].find('`')
        {
            let end = i + 1 + rel_end + 1;
            if i > cursor {
                out.push(make_run(i - cursor, base.color, None, false));
            }
            let mut r = make_run(end - i, code_color, None, false);
            r.background_color = Some(Hsla {
                a: if dimmed { 0.18 } else { 0.55 },
                ..rgb(p.hover).into()
            });
            out.push(r);
            cursor = end;
            i = end;
            continue;
        }
        if bytes[i] == b'<'
            && bytes
                .get(i + 1)
                .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'/')
            && let Some(rel_end) = line[i + 1..].find('>')
        {
            let end = i + 1 + rel_end + 1;
            if i > cursor {
                out.push(make_run(i - cursor, base.color, None, false));
            }
            out.push(make_run(end - i, tag_color, None, false));
            cursor = end;
            i = end;
            continue;
        }
        if i + 3 < bytes.len()
            && bytes[i] == b'*'
            && bytes[i + 1] == b'*'
            && let Some(rel_end) = line[i + 2..].find("**")
        {
            let end = i + 2 + rel_end + 2;
            if i > cursor {
                out.push(make_run(i - cursor, base.color, None, false));
            }
            out.push(make_run(2, muted_punct, None, false));
            if rel_end > 0 {
                out.push(make_run(rel_end, base.color, Some(FontWeight::BOLD), false));
            }
            out.push(make_run(2, muted_punct, None, false));
            cursor = end;
            i = end;
            continue;
        }
        if bytes[i] == b'['
            && let Some(rel_mid) = line[i + 1..].find("](")
            && let Some(rel_close) = line[i + 1 + rel_mid + 2..].find(')')
        {
            let mid = i + 1 + rel_mid;
            let end = mid + 2 + rel_close + 1;
            if i > cursor {
                out.push(make_run(i - cursor, base.color, None, false));
            }
            out.push(make_run(mid + 1 - i, link_color, None, false));
            out.push(make_run(end - (mid + 1), muted_punct, None, false));
            cursor = end;
            i = end;
            continue;
        }
        // Advance to next UTF-8 char boundary
        let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
        i += ch_len;
    }
    if cursor < line.len() {
        out.push(make_run(line.len() - cursor, base.color, None, false));
    }
    out
}

fn is_thematic_break(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.len() < 3 {
        return false;
    }
    let mut marker: Option<char> = None;
    let mut count = 0usize;
    for ch in trimmed.chars() {
        if ch == ' ' || ch == '\t' {
            continue;
        }
        if !matches!(ch, '-' | '*' | '_') {
            return false;
        }
        match marker {
            None => marker = Some(ch),
            Some(m) if m != ch => return false,
            _ => {}
        }
        count += 1;
    }
    count >= 3
}

fn selection_rects(rows: &[Row], range: Range<usize>) -> Vec<Bounds<Pixels>> {
    if range.is_empty() {
        return vec![];
    }
    let mut rects = vec![];
    for row in rows {
        let start = range.start.max(row.range.start);
        let end = range.end.min(row.range.end);
        if start > end || range.end <= row.range.start || range.start > row.range.end {
            continue;
        }
        let a = row
            .shape
            .position_for_index(start - row.range.start, row.line_height)
            .unwrap_or_default();
        let b = row
            .shape
            .position_for_index(end - row.range.start, row.line_height)
            .unwrap_or_default();
        let mut y = a.y;
        while y <= b.y {
            let x = if y == a.y { a.x } else { px(0.) };
            let right = if y == b.y { b.x } else { row.shape.width() };
            rects.push(Bounds::new(
                row.origin + point(x, y),
                size((right - x).max(px(2.)), row.line_height),
            ));
            y += row.line_height;
        }
    }
    rects
}
