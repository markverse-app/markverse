//! Core GPUI `Writer` entity bridging the visual ProseMirror canvas and virtualized Source Mode.

mod actions;
mod blocks_catalog;
mod commands;
mod ime;
mod inline_ai;
mod navigation;
mod render;
mod source_surface;

#[cfg(test)]
mod tests;

pub use actions::*;
pub use blocks_catalog::*;

use crate::desktop::theme::Palette;
use crate::editing::Editor;
use crate::markdown::Block;
use gpui_kit::{prelude::*, *};
use std::{cell::RefCell, ops::Range, rc::Rc};

/// Persisted sentinel value in `Preferences::column` representing Full-Width ("通栏") mode.
pub(crate) const COLUMN_FULL_SENTINEL: f32 = 960.0;

/// Compute an adaptive target text column width (in DIP) from the user's
/// column tier preference (`640` narrow / `720` standard / `840` wide) and the
/// live available canvas width `avail_w`, keeping comfortable reading line
/// lengths across 13" laptops, 1080p, 2K, and 4K monitors.
fn adaptive_column_width(column: f32, avail_w: f32) -> f32 {
    if avail_w <= 1.0 {
        return column;
    }
    if column <= 660.0 {
        (avail_w * 0.62).clamp(580.0, 780.0)
    } else if column <= 780.0 {
        (avail_w * 0.72).clamp(680.0, 940.0)
    } else {
        (avail_w * 0.82).clamp(780.0, 1120.0)
    }
}

/// Compute `(max_box_w, pad_left, pad_right)` for the writing canvas given the
/// configured column tier, canvas mode, and available scroll viewport width.
///
/// - `column >= 960` ("通栏") removes the width cap so the column fills the
///   available canvas width on both 13" laptops and wide desktop monitors.
/// - Constrained tiers (`640` / `720` / `840`) adapt smoothly to `avail_w` via
///   [`adaptive_column_width`] with symmetric optical margins on wide canvases
///   and trimmed right-side slack on tighter viewports.
pub(crate) fn resolve_column_layout(
    column: f32,
    is_prose_canvas: bool,
    avail_w: f32,
) -> (Option<f32>, f32, f32) {
    let is_full = column >= COLUMN_FULL_SENTINEL - 0.5;
    let target_col = adaptive_column_width(column, avail_w);
    if is_prose_canvas {
        const LEFT_PAD: f32 = 12.0;
        const GUTTER_W: f32 = 74.0;
        const MIN_RIGHT_PAD: f32 = 36.0;
        const SYMMETRIC_RIGHT_PAD: f32 = LEFT_PAD + GUTTER_W; // 86.0
        if is_full {
            (None, LEFT_PAD, MIN_RIGHT_PAD)
        } else {
            let right_pad = if avail_w > 1.0 && avail_w < target_col + SYMMETRIC_RIGHT_PAD * 2.0 {
                // Trim excess right padding before pinching the text column on compact screens.
                (avail_w - target_col - SYMMETRIC_RIGHT_PAD)
                    .clamp(MIN_RIGHT_PAD, SYMMETRIC_RIGHT_PAD)
            } else {
                SYMMETRIC_RIGHT_PAD
            };
            (
                Some(target_col + SYMMETRIC_RIGHT_PAD + right_pad),
                LEFT_PAD,
                right_pad,
            )
        }
    } else if is_full {
        (None, 36.0, 36.0)
    } else {
        (Some(target_col + 96.0), 48.0, 48.0)
    }
}

/// Effective inner prose text width (in DIP) available for images and height estimates.
pub(crate) fn effective_prose_column(column: f32, avail_w: f32) -> f32 {
    let (max_box_w, pad_left, pad_right) = resolve_column_layout(column, true, avail_w);
    const GUTTER_W: f32 = 74.0;
    let overhead = pad_left + GUTTER_W + pad_right;
    if avail_w > 1.0 {
        let box_w = max_box_w.map_or(avail_w, |cap| cap.min(avail_w));
        (box_w - overhead).max(180.0)
    } else if max_box_w.is_none() {
        COLUMN_FULL_SENTINEL
    } else {
        column.max(180.0)
    }
}

/// Content displayed inside MarkVerse's unified visual-block Lightbox modal.
#[derive(Clone, Debug, PartialEq)]
pub enum LightboxContent {
    Image {
        path: std::path::PathBuf,
        caption: String,
        url: String,
    },
    Mermaid {
        source: String,
        node_pos: usize,
    },
    Math {
        source: String,
        node_pos: usize,
    },
}

pub enum Changed {
    Text,
    Selection,
    Code(usize),
    Link,
    OpenTarget(String),
    ContextMenu(Point<Pixels>),
    PasteImage(crate::media::PastedImage),
    PasteImageFiles(Vec<std::path::PathBuf>),
    PickImage,
    Lightbox(LightboxContent),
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
    SpeechError(gpui_kit::component::speech::SpeechError),
    TocScroll(usize),
}
impl EventEmitter<Changed> for Writer {}

#[derive(Clone, Copy)]
pub(in crate::desktop) struct ScrollAnim {
    pub(in crate::desktop) start_y: f32,
    pub(in crate::desktop) target_y: f32,
    pub(in crate::desktop) started_at: std::time::Instant,
    pub(in crate::desktop) duration: std::time::Duration,
}

/// Above this line count in Source Mode (`Ctrl+Shift+M`), `WriterElement` activates
/// viewport virtualization so only lines inside the visible window + overscan are shaped.
const SOURCE_VIRTUALIZE_THRESHOLD: usize = 300;

#[derive(Default)]
struct SourceVirtualState {
    line_heights: Vec<f32>,
    cached_metrics: (f32, f32),
    total_lines: usize,
    last_virtual_scroll_y: f32,
}

impl SourceVirtualState {
    fn is_virtualized(&self) -> bool {
        self.total_lines > SOURCE_VIRTUALIZE_THRESHOLD
    }

    fn reconcile(&mut self, metrics: (f32, f32), total_lines: usize) {
        self.total_lines = total_lines;
        if self.cached_metrics != metrics || self.line_heights.is_empty() {
            self.cached_metrics = metrics;
            self.line_heights.clear();
            self.line_heights.resize(total_lines, 0.0);
        } else if self.line_heights.len() != total_lines {
            self.line_heights.resize(total_lines, 0.0);
        }
    }
}

type CachedHeadings = (u64, bool, Vec<(usize, u8, String)>);

pub struct Writer {
    pub editor: Editor,
    pub prose: crate::prose_engine::ProseEngine,
    // Per-tab view state only. Persistent nodes keep their identity across unrelated edits.
    pub(in crate::desktop) folded_headings: RefCell<crate::desktop::prose_view::HeadingFolds>,
    synced_prose_revision: u64,
    synced_doc_revision: u64,
    pub palette: Palette,
    pub prose_size: f32,
    pub line_height_ratio: f32,
    pub code_size: f32,
    pub code_ligatures: bool,
    pub column: f32,
    pub table_auto_width: bool,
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
    pub(in crate::desktop) scroll: ScrollHandle,
    layout: Vec<Row>,
    pub(in crate::desktop) prose_layout: Rc<RefCell<crate::desktop::prose_view::ProseLayout>>,
    source_virtual: Rc<RefCell<SourceVirtualState>>,
    pub(in crate::desktop) hovered_block: Option<usize>,
    pub(in crate::desktop) selected_image: Option<usize>,
    pub(in crate::desktop) block_select_all_armed: bool,
    pub(in crate::desktop) image_dims:
        RefCell<std::collections::HashMap<std::path::PathBuf, Option<(u32, u32)>>>,
    cached_stats: RefCell<
        Option<(
            u64,
            crate::document::DocumentStats,
            bool,
            std::time::Instant,
        )>,
    >,
    cached_headings: RefCell<Option<CachedHeadings>>,
    pub(in crate::desktop) scroll_follow_toc: bool,
    pub(in crate::desktop) last_scroll_toc_heading: Option<usize>,
    pub(in crate::desktop) block_drag: Option<crate::desktop::prose_view::BlockDrag>,
    pub(in crate::desktop) table_drag: Option<crate::desktop::prose_view::TableDrag>,
    pub(in crate::desktop) table_multi_select: Option<crate::desktop::prose_view::TableMultiSelect>,
    pub(in crate::desktop) table_resize: Option<crate::desktop::prose_view::TableResize>,
    pub(in crate::desktop) table_col_shares: std::collections::HashMap<usize, Vec<f32>>,
    pub(in crate::desktop) table_row_heights: std::collections::HashMap<(usize, usize), f32>,
    pub(in crate::desktop) hovered_table: Option<(usize, Option<usize>, Option<usize>)>,
    pub(in crate::desktop) inline_ai: Option<crate::ai::InlineAiSession>,
    pub(in crate::desktop) inline_ai_prompt:
        Option<Entity<gpui_kit::component::input::TextareaState>>,
    pub(in crate::desktop) inline_ai_speech:
        Option<Entity<gpui_kit::component::speech::SpeechState>>,
    pub(in crate::desktop) inline_ai_speech_base: String,
    pub(in crate::desktop) ai_speech_enabled: bool,
    pub(in crate::desktop) inline_ai_input_open: bool,
    pub(in crate::desktop) inline_ai_refine_open: bool,
    pub(in crate::desktop) inline_ai_diff_open: bool,
    pub(in crate::desktop) inline_ai_morph: Option<(std::time::Instant, f32, f32)>,
    pub(in crate::desktop) inline_ai_refine_morph: Option<(std::time::Instant, f32, f32)>,
    inline_ai_prompt_sub: Option<Subscription>,
    inline_ai_speech_sub: Option<Subscription>,
    pub(in crate::desktop) text_color_picker:
        Option<Entity<gpui_kit::component::color_picker::ColorPickerState>>,
    pub(in crate::desktop) bg_color_picker:
        Option<Entity<gpui_kit::component::color_picker::ColorPickerState>>,
    pub(in crate::desktop) bubble_color_open: bool,
    _color_picker_subs: Vec<Subscription>,
    pub(in crate::desktop) ghost_ink: Option<crate::ai::GhostInkSession>,
    pub(in crate::desktop) ai_generation: u64,
    /// Brief calm settle highlight over `(start_block, end_block)` after an AI
    /// edit or chat proposal is applied to the document.
    pub(in crate::desktop) ai_settle_flash: Option<(usize, usize, std::time::Instant)>,
    /// Brief in-place settled capsule anchored below `end_block` after accepting
    /// an inline AI edit (`(anchor_block, started_at)`). Yields immediately to
    /// any subsequent user edit and auto-dismisses after 3.6s.
    pub(in crate::desktop) ai_settled_capsule: Option<(usize, std::time::Instant)>,
    pub(in crate::desktop) prose_overlay_dirty: bool,
    bounds: Bounds<Pixels>,
    pub(in crate::desktop) dragging: bool,
    pub(in crate::desktop) drag_anchor: Option<usize>,
    pub(in crate::desktop) suppress_bubble: bool,
    pub(in crate::desktop) search_matches: Vec<std::ops::Range<usize>>,
    pub(in crate::desktop) search_active_match: Option<usize>,
    prose_sync_task: Option<Task<()>>,
    pub(in crate::desktop) reveal: bool,
    pub(in crate::desktop) jump_to_top: bool,
    pub(in crate::desktop) scroll_anim: Option<ScrollAnim>,
    pub(in crate::desktop) heading_flash: Option<(usize, std::time::Instant)>,
    preferred_x: Option<Pixels>,
    pub(in crate::desktop) slash: Option<usize>,
    pub(in crate::desktop) table_picker: bool,
    pub(in crate::desktop) slash_table_dims: (usize, usize),
    slash_scroll: ScrollHandle,
    slash_resume: bool,
    pub(in crate::desktop) blink_on: bool,
    last_focused: bool,
    pub(in crate::desktop) caret_placed: bool,
    pub(in crate::desktop) caret_downstream: bool,
    last_typing: Option<(std::time::Instant, u64, usize)>,
    pub(in crate::desktop) copied_code: Option<(usize, std::time::Instant)>,
    /// Per-block opt-out set for code blocks toggled to horizontal scroll (default = soft-wrap).
    pub(in crate::desktop) unwrapped_code_blocks: std::collections::HashSet<usize>,
    pub(in crate::desktop) copied_badge: Option<(SharedString, std::time::Instant)>,
    pub(in crate::desktop) highlights: crate::desktop::highlight::Highlights,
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

impl Writer {
    pub fn new(source: impl Into<String>, palette: Palette, cx: &mut Context<Self>) -> Self {
        let initial = source.into();
        let start_empty = initial.is_empty();
        let mut prose = crate::prose_engine::ProseEngine::from_markdown(&initial);
        prose.set_auto_pairs(true);
        let synced_prose_revision = prose.committed_revision();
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
            folded_headings: RefCell::default(),
            synced_prose_revision,
            synced_doc_revision: 0,
            palette,
            prose_size: 16.,
            line_height_ratio: f32::from(crate::typography::LINE_HEIGHT_DEFAULT_X100) / 100.,
            code_size: f32::from(crate::typography::CODE_SIZE_DEFAULT),
            code_ligatures: true,
            column: 720.,
            table_auto_width: true,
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
            prose_layout: Rc::new(RefCell::new(
                crate::desktop::prose_view::ProseLayout::default(),
            )),
            source_virtual: Rc::new(RefCell::new(SourceVirtualState::default())),
            hovered_block: None,
            selected_image: None,
            block_select_all_armed: false,
            image_dims: RefCell::new(std::collections::HashMap::new()),
            cached_stats: RefCell::new(None),
            cached_headings: RefCell::new(None),
            scroll_follow_toc: false,
            last_scroll_toc_heading: None,
            block_drag: None,
            table_drag: None,
            table_multi_select: None,
            table_resize: None,
            table_col_shares: std::collections::HashMap::new(),
            table_row_heights: std::collections::HashMap::new(),
            hovered_table: None,
            inline_ai: None,
            inline_ai_prompt: None,
            inline_ai_speech: None,
            inline_ai_speech_base: String::new(),
            ai_speech_enabled: true,
            inline_ai_input_open: false,
            inline_ai_refine_open: false,
            inline_ai_diff_open: false,
            inline_ai_morph: None,
            inline_ai_refine_morph: None,
            inline_ai_prompt_sub: None,
            inline_ai_speech_sub: None,
            text_color_picker: None,
            bg_color_picker: None,
            bubble_color_open: false,
            _color_picker_subs: Vec::new(),
            ghost_ink: None,
            ai_generation: 0,
            ai_settle_flash: None,
            ai_settled_capsule: None,
            prose_overlay_dirty: false,
            bounds: Bounds::default(),
            dragging: false,
            drag_anchor: None,
            suppress_bubble: false,
            search_matches: Vec::new(),
            search_active_match: None,
            prose_sync_task: None,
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
            unwrapped_code_blocks: std::collections::HashSet::new(),
            copied_badge: None,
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
    /// True for both Visual Writing AND Preview (Reader) modes, which share
    /// one unified `prose_view` rendering engine for zero-jump mode switching.
    pub fn uses_prose_canvas(&self) -> bool {
        !self.editor.source_mode()
    }

    /// Window-space anchor point directly below the active link or text selection
    /// for placing inline anchored popovers (e.g. Link editor card) next to the caret.
    pub(in crate::desktop) fn active_link_anchor_point(&self) -> Option<Point<Pixels>> {
        if !self.is_prose_mode() {
            return None;
        }
        let layout = self.prose_layout.borrow();
        let (from, to) = if let Some((s, e, _, _)) = self.prose.active_link_info() {
            (s, e)
        } else {
            let sel = self.prose.selection();
            (sel.from(), sel.to())
        };
        if from < to
            && let Some(first) = layout.selection_rects(from, to).first()
        {
            return Some(point(first.left(), first.bottom() + px(8.)));
        }
        layout
            .caret_bounds(from)
            .map(|r| point(r.left(), r.bottom() + px(8.)))
    }

    /// Cached document word/char stats and CRLF flag keyed by document revision.
    /// For large documents (>= 32 KiB), continuous typing is debounced (250ms) so
    /// status-bar statistics never stall the UI thread on every keystroke.
    pub(in crate::desktop) fn document_stats_and_crlf(
        &self,
    ) -> (crate::document::DocumentStats, bool) {
        const LARGE_DOC_BYTES: usize = 32 * 1024;
        const LARGE_DOC_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(250);

        let rev = self.editor.document.revision();
        let source = self.editor.document.source();
        if let Some((cached_rev, stats, has_crlf, computed_at)) = *self.cached_stats.borrow() {
            if cached_rev == rev {
                return (stats, has_crlf);
            }
            if source.len() >= LARGE_DOC_BYTES && computed_at.elapsed() < LARGE_DOC_DEBOUNCE {
                return (stats, has_crlf);
            }
        }
        let stats = crate::document::count_document_stats(source);
        let has_crlf = source.contains("\r\n");
        *self.cached_stats.borrow_mut() = Some((rev, stats, has_crlf, std::time::Instant::now()));
        (stats, has_crlf)
    }

    /// Cached TOC headings keyed by `(revision, uses_prose_canvas)`.
    pub(in crate::desktop) fn cached_headings(&self) -> Vec<(usize, u8, String)> {
        let is_prose = self.uses_prose_canvas();
        let rev = if is_prose {
            self.prose.revision()
        } else {
            self.editor.document.revision()
        };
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
    pub(in crate::desktop) fn focus_handle_clone(&self) -> FocusHandle {
        self.focus.clone()
    }
    pub fn sync_from_source(&mut self) {
        self.prose.set_markdown(self.editor.document.source());
        self.synced_prose_revision = self.prose.committed_revision();
        self.synced_doc_revision = self.editor.document.revision();
        if self.prose.load_error().is_some() {
            self.editor.set_source_mode(true);
        }
        self.prose_overlay_dirty = true;
    }
    pub fn replace_prose_from_source(&mut self) {
        self.prose.replace_markdown(self.editor.document.source());
        self.synced_prose_revision = self.prose.committed_revision();
        self.synced_doc_revision = self.editor.document.revision();
        if self.prose.load_error().is_some() {
            self.editor.set_source_mode(true);
        }
        self.prose_overlay_dirty = true;
    }
    pub fn sync_line_endings_from_source(&mut self) {
        self.prose
            .sync_line_endings_from_source(self.editor.document.source());
        self.synced_doc_revision = self.editor.document.revision();
    }
    pub(in crate::desktop) fn has_unsynced_prose(&self) -> bool {
        self.prose.load_error().is_none()
            && self.prose.committed_revision() != self.synced_prose_revision
    }
    pub(in crate::desktop) fn flush_prose_to_editor(&mut self) {
        self.prose_sync_task = None;
        self.sync_prose_to_editor();
    }
    fn sync_prose_to_editor(&mut self) {
        if self.prose.load_error().is_some()
            || self.prose.committed_revision() == self.synced_prose_revision
        {
            return;
        }
        self.synced_prose_revision = self.prose.committed_revision();
        let md = self.prose.to_markdown();
        if md != self.editor.document.source() {
            let (start, old_end, new_end) =
                crate::document::changed_span(self.editor.document.source(), &md);
            self.editor.cancel_composition();
            let _ = self
                .editor
                .document
                .replace(start..old_end, &md[start..new_end]);
            // Source-mode syntax projection is only needed when Source Mode is active;
            // `Writer::mode` reprojects on demand when switching into Source Mode.
            if self.editor.source_mode() {
                self.editor.reproject();
            }
        }
        self.synced_doc_revision = self.editor.document.revision();
    }
    pub(in crate::desktop) fn after_prose_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        const LARGE_DOC_SYNC_BYTES: usize = 16 * 1024;
        const PROSE_SYNC_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(220);

        self.caret_placed = true;
        self.ai_settled_capsule = None;
        if self.editor.document.source().len() < LARGE_DOC_SYNC_BYTES {
            self.flush_prose_to_editor();
        } else {
            // Large document: keep keystroke path O(1) by debouncing full Markdown
            // splicing & source-buffer diff; saves, exports, checkpoints, AI, and
            // mode switches call `flush_prose_to_editor()` synchronously.
            self.prose_sync_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(PROSE_SYNC_DEBOUNCE).await;
                let _ = this.update(cx, |writer, cx| {
                    writer.prose_sync_task = None;
                    writer.sync_prose_to_editor();
                    cx.notify();
                });
            }));
        }
        if !self.prose.selection().empty() || self.slash.is_some() {
            self.prose_overlay_dirty = true;
        }
        self.changed(window, cx);
    }
    pub(in crate::desktop) fn prose_cmd(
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

    pub(in crate::desktop) fn sync_color_pickers(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

    pub(in crate::desktop) fn prose_set_text_style_color(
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

    pub(in crate::desktop) fn prose_reset_text_style_colors(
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

    pub(in crate::desktop) fn prose_toggle_inline_math(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.read_only && self.prose.toggle_inline_math() {
            self.after_prose_edit(window, cx);
        }
        self.focus(window, cx);
    }

    pub(in crate::desktop) fn ensure_color_pickers(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
    pub(in crate::desktop) fn request_remote_image(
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
    pub(in crate::desktop) fn active_prose_pos(&self) -> usize {
        if self.scroll_anim.is_some() {
            return self.prose.selection().head();
        }
        let sel = self.prose.selection();
        let doc_size = self.prose.doc().content().size();
        let is_all_selected =
            !sel.empty() && sel.from() <= 1 && sel.to() >= doc_size.saturating_sub(1);
        if (self.read_only || is_all_selected || self.scroll_follow_toc) && self.uses_prose_canvas()
        {
            let scrolled = f32::from(-self.scroll.offset().y);
            let max_y = f32::from(self.scroll.max_offset().y).abs();
            if max_y > 4.0 && scrolled >= max_y - 4.0 {
                return doc_size;
            }
            if scrolled > 2.0 {
                let viewport_top = self.scroll.bounds().top() + px(110.);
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
            if is_all_selected || self.scroll_follow_toc {
                return 0;
            }
        }
        sel.head()
    }
    pub(in crate::desktop) fn start_smooth_scroll(
        &mut self,
        target_y: f32,
        cx: &mut Context<Self>,
    ) {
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
    pub(in crate::desktop) fn jump_to_heading(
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
            cx.emit(Changed::Selection);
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

    /// Smooth-scroll the editor to the block/line corresponding to a 1-based source
    /// line (with an optional text snippet hint from a diff hunk) and flash the target
    /// block calmly so the user immediately sees where an AI hunk applies.
    pub(in crate::desktop) fn reveal_source_line(
        &mut self,
        line_1based: usize,
        hint_text: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = self.editor.document.source().to_owned();
        let total_lines = source.lines().count().max(1);
        let target_line_idx = line_1based.saturating_sub(1).min(total_lines - 1);

        if self.uses_prose_canvas() {
            let doc = self.prose.doc();
            let block_count = doc.child_count();
            if block_count == 0 {
                return;
            }
            let expected_ratio = (target_line_idx as f32) / (total_lines as f32);
            let needle = hint_text
                .map(strip_md_hint_for_match)
                .filter(|s| s.chars().count() >= 3);

            let mut target_block = None;
            if let Some(ref needle) = needle {
                let mut best: Option<(usize, f32)> = None;
                for idx in 0..block_count {
                    let block_text = doc.child(idx).text_content();
                    if block_text.contains(needle.as_str()) {
                        let ratio = (idx as f32) / (block_count as f32);
                        let dist = (ratio - expected_ratio).abs();
                        if best.is_none_or(|(_, best_d)| dist < best_d) {
                            best = Some((idx, dist));
                        }
                    }
                }
                target_block = best.map(|(idx, _)| idx);
            }
            let target_block = target_block.unwrap_or_else(|| {
                ((expected_ratio * block_count as f32).round() as usize)
                    .min(block_count.saturating_sub(1))
            });

            self.ai_settle_flash =
                Some((target_block, target_block, cx.background_executor().now()));

            let block_bounds = {
                let layout = self.prose_layout.borrow();
                layout
                    .top_blocks
                    .iter()
                    .find(|(b_idx, _)| *b_idx == target_block)
                    .map(|(_, b)| *b)
                    .or_else(|| {
                        self.prose
                            .top_block_bounds(target_block)
                            .and_then(|(start, _)| layout.caret_bounds(start + 1))
                    })
            };

            let viewport = self.scroll.bounds();
            let viewport_h = f32::from(viewport.size.height);
            let pad_top = (viewport_h * 0.25).clamp(48.0, 180.0);
            let est_y = self
                .prose_layout
                .borrow()
                .estimated_y_for_block(target_block);
            if let Some(bounds) = block_bounds {
                let current_offset = self.scroll.offset();
                let content_y = f32::from(bounds.top() - viewport.top() - current_offset.y);
                let target_y = (content_y - pad_top).max(0.0);
                self.jump_to_top = false;
                self.reveal = false;
                self.start_smooth_scroll(target_y, cx);
            } else if let Some(est_y) = est_y {
                let target_y = (est_y - pad_top).max(0.0);
                self.jump_to_top = false;
                self.reveal = false;
                self.start_smooth_scroll(target_y, cx);
            } else {
                cx.notify();
            }
        } else {
            let mut byte_off = 0usize;
            for (i, line) in source.split_inclusive('\n').enumerate() {
                if i == target_line_idx {
                    break;
                }
                byte_off += line.len();
            }
            let byte_off = byte_off.min(source.len());
            self.select_source(byte_off..byte_off, window, cx);
            let row_origin_y = self
                .layout
                .iter()
                .find(|r| r.range.start <= byte_off && byte_off <= r.range.end)
                .map(|r| r.origin.y);
            if let Some(origin_y) = row_origin_y {
                let viewport = self.scroll.bounds();
                let viewport_h = f32::from(viewport.size.height);
                let pad_top = (viewport_h * 0.25).clamp(48.0, 180.0);
                let current_offset = self.scroll.offset();
                let row_content_y = f32::from(origin_y - viewport.top() - current_offset.y);
                let target_y = (row_content_y - pad_top).max(0.0);
                self.reveal = false;
                self.start_smooth_scroll(target_y, cx);
            }
        }
    }
    pub(in crate::desktop) fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.blink_on = true;
        self.block_select_all_armed = false;
        self.scroll_follow_toc = false;
        self.last_scroll_toc_heading = None;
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
        self.table_drag = None;
        self.table_multi_select = None;
        self.table_resize = None;
        self.hovered_block = None;
        self.hovered_table = None;
        self.selected_image = None;
        self.prose_overlay_dirty = true;
        self.changed(window, cx);
        self.focus(window, cx);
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
}

impl Focusable for Writer {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Strip leading Markdown block/inline markers from a diff line so it matches
/// `Node::text_content()` inside the ProseMirror document tree.
fn strip_md_hint_for_match(raw: &str) -> String {
    let mut s = raw.trim();
    // Strip heading hashes, list bullets, ordered list prefixes, blockquotes, and task checkboxes.
    loop {
        let prev = s;
        s = s.trim_start_matches(['#', '>', '-', '*', '+']).trim_start();
        if let Some(rest) = s
            .strip_prefix("[ ] ")
            .or_else(|| s.strip_prefix("[x] "))
            .or_else(|| s.strip_prefix("[X] "))
        {
            s = rest.trim_start();
        }
        // Strip ordered list prefix like `1. ` or `2) `
        let digits = s.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digits > 0
            && let Some(after) = s.get(digits..)
            && let Some(rest) = after
                .strip_prefix(". ")
                .or_else(|| after.strip_prefix(") "))
        {
            s = rest.trim_start();
        }
        if s == prev {
            break;
        }
    }
    // Strip table pipe wrappers and take the first non-empty cell if it's a table row.
    if s.starts_with('|')
        && let Some(cell) = s
            .split('|')
            .map(str::trim)
            .find(|c| !c.is_empty() && !c.chars().all(|ch| ch == '-' || ch == ':'))
    {
        s = cell;
    }
    // Remove common inline markdown markers (`**`, `__`, `~~`, `` ` ``) and take a clean prefix.
    let cleaned: String = s
        .replace("**", "")
        .replace("__", "")
        .replace("~~", "")
        .replace('`', "");
    // Stop before `[label](url)` link target if present so we match visible text.
    let cleaned = if let Some(idx) = cleaned.find("](") {
        cleaned[..idx].replace('[', "")
    } else {
        cleaned
    };
    cleaned.trim().chars().take(48).collect()
}
