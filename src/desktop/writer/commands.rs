//! Formatting, block/table editing, history, slash query filtering, and clipboard commands.

use super::{BLOCKS, Changed, SLASH_ORDER, Writer};
use crate::document::Selection;
use crate::media::{ImagePayload, PastedImage};
use gpui_kit::{prelude::*, *};
use std::ops::Range;

impl Writer {
    pub fn format(&mut self, marker: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.read_only {
            if self.is_prose_mode() {
                let cmd = match marker {
                    "**" => "toggleBold",
                    "*" | "_" => "toggleItalic",
                    "<u>" => "toggleUnderline",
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
                if marker == "<u>" {
                    let sel = self.editor.document.selection();
                    let range = sel.range();
                    let selected = self.editor.document.source()[range].to_owned();
                    let replacement = if selected.starts_with("<u>") && selected.ends_with("</u>") {
                        selected[3..selected.len() - 4].to_owned()
                    } else {
                        format!("<u>{selected}</u>")
                    };
                    let _ = self.editor.insert(&replacement);
                } else {
                    self.editor.format_inline(marker);
                }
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
    pub fn duplicate_active_block(
        &mut self,
        up: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        if self.is_prose_mode() {
            if self.prose.duplicate_active_block(up) {
                self.after_prose_edit(window, cx);
            }
            self.focus(window, cx);
            return;
        }
        // Source mode: duplicate the current line above or below in one undoable edit.
        self.editor.cancel_composition();
        let text = self.editor.text().to_owned();
        let head = self.editor.selection().head.min(text.len());
        let line_start = text[..head].rfind('\n').map_or(0, |i| i + 1);
        let line_end = text[head..].find('\n').map_or(text.len(), |i| head + i);
        let line = text[line_start..line_end].to_owned();
        let (ins_at, payload) = if up {
            (line_start, format!("{line}\n"))
        } else {
            (line_end, format!("\n{line}"))
        };
        let _ = self.editor.select(Selection {
            anchor: ins_at,
            head: ins_at,
        });
        let _ = self.editor.insert(&payload);
        self.changed(window, cx);
    }
    pub(super) fn delete_to_line_edge(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        if let Some(img_pos) = self.selected_image.take() {
            if self.is_prose_mode() && self.prose.delete_block_at(img_pos) {
                self.after_prose_edit(window, cx);
            } else {
                cx.notify();
            }
            return;
        }
        if self.is_prose_mode() {
            if self.unfold_before_delete(forward) {
                cx.notify();
            } else if self.prose.delete_to_line_edge(forward) {
                self.after_prose_edit(window, cx);
            }
            return;
        }
        self.caret_placed = true;
        self.editor.cancel_composition();
        let sel = self.editor.selection();
        if !sel.range().is_empty() {
            let _ = self.editor.insert("");
            self.changed(window, cx);
            return;
        }
        let text = self.editor.text().to_owned();
        let head = sel.head.min(text.len());
        let (from, to) = if !forward {
            let start = text[..head].rfind('\n').map_or(0, |i| i + 1);
            (start, head)
        } else {
            let end = text[head..].find('\n').map_or(text.len(), |i| head + i);
            (head, end)
        };
        if from < to {
            let _ = self.editor.select(Selection {
                anchor: from,
                head: to,
            });
            let _ = self.editor.insert("");
        } else {
            self.editor.delete(forward);
        }
        self.changed(window, cx);
    }
    pub(super) fn delete_active_block(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if let Some(img_pos) = self.selected_image.take() {
            if self.is_prose_mode() && self.prose.delete_block_at(img_pos) {
                self.after_prose_edit(window, cx);
            } else {
                cx.notify();
            }
            return;
        }
        if self.is_prose_mode() {
            if self.prose.delete_active_block() {
                self.after_prose_edit(window, cx);
            }
            return;
        }
        self.caret_placed = true;
        self.editor.cancel_composition();
        let text = self.editor.text().to_owned();
        if text.is_empty() {
            return;
        }
        let head = self.editor.selection().head.min(text.len());
        let line_start = text[..head].rfind('\n').map_or(0, |i| i + 1);
        let line_end = text[head..].find('\n').map_or(text.len(), |i| head + i);
        let (del_from, del_to) = if line_end < text.len() {
            (line_start, line_end + 1)
        } else if line_start > 0 {
            (line_start - 1, line_end)
        } else {
            (0, text.len())
        };
        let _ = self.editor.select(Selection {
            anchor: del_from,
            head: del_to,
        });
        let _ = self.editor.insert("");
        self.changed(window, cx);
    }
    pub(super) fn move_page(
        &mut self,
        down: bool,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        const PAGE_LINES: usize = 12;
        for _ in 0..PAGE_LINES {
            self.move_vertical(down, extend, window, cx);
        }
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
                    if matches!(index, 0 | 1 | 2 | 3 | 6 | 7 | 9 | 10 | 13 | 14) {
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
                    14 => self.prose.insert_mermaid_block(),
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
    pub(in crate::desktop) fn insert_slash_table(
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
    pub(super) fn table_op(&mut self, op: usize) {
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
    pub(super) fn slash_query(&self) -> Option<String> {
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
    pub(super) fn choices(&self) -> Vec<usize> {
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
    pub(in crate::desktop) fn has_selection(&self) -> bool {
        if self.uses_prose_canvas() {
            self.selected_image.is_some() || !self.prose.selection().empty()
        } else {
            !self.editor.document.selection().range().is_empty()
        }
    }

    pub(in crate::desktop) fn cut_current_selection(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy(true, window, cx);
    }

    pub(in crate::desktop) fn copy_current_selection(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy(false, window, cx);
    }

    pub(in crate::desktop) fn select_all_content(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_image = None;
        self.table_multi_select = None;
        if self.uses_prose_canvas() {
            self.prose.select_all();
            self.prose_overlay_dirty = true;
            self.changed(window, cx);
            self.reveal = false;
            return;
        }
        self.editor.cancel_composition();
        let len = self.editor.text().len();
        let _ = self.editor.select(Selection {
            anchor: 0,
            head: len,
        });
        self.changed(window, cx);
        self.reveal = false;
    }

    pub(in crate::desktop) fn insert_paragraph_above(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

    pub(in crate::desktop) fn insert_paragraph_below(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

    pub(in crate::desktop) fn paste_from_clipboard(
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
            {
                let payload = if let Some(format) =
                    crate::media::MediaFormat::sniff(&img.bytes, None).or(match img.format {
                        ImageFormat::Png => Some(crate::media::MediaFormat::Png),
                        ImageFormat::Jpeg => Some(crate::media::MediaFormat::Jpeg),
                        ImageFormat::Webp => Some(crate::media::MediaFormat::Webp),
                        ImageFormat::Gif => Some(crate::media::MediaFormat::Gif),
                        ImageFormat::Svg => Some(crate::media::MediaFormat::Svg),
                        _ => None,
                    }) {
                    Some((img.bytes.clone(), format))
                } else if img.format == ImageFormat::Bmp || img.bytes.starts_with(b"BM") {
                    transcode_bmp_to_png(&img.bytes)
                        .map(|png| (png, crate::media::MediaFormat::Png))
                } else {
                    None
                };
                if let Some((bytes, format)) = payload {
                    self.slash = None;
                    c.emit(Changed::PasteImage(PastedImage::Ready(ImagePayload {
                        bytes,
                        format,
                        alt: String::new(),
                        original_name: None,
                    })));
                    return;
                }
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
        } else if let Some(bytes) = clipboard_tiff(item) {
            self.slash = None;
            c.emit(Changed::PasteImage(PastedImage::Tiff(bytes.into())));
        }
    }

    pub(super) fn copy(&mut self, cut: bool, window: &mut Window, cx: &mut Context<Self>) {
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
            if let Some(multi) = &self.table_multi_select {
                let indices: Vec<usize> = multi.indices.iter().copied().collect();
                let is_row = multi.axis == crate::desktop::prose_view::TableDragAxis::Row;
                let md = self
                    .prose
                    .table_multi_markdown(multi.table_pos, is_row, &indices);
                if !md.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(md));
                }
                return;
            }
            let text = self.prose.selected_markdown();
            if text.is_empty() {
                // VS Code / Typora ergonomics: Copy or Cut with empty selection targets the active block.
                if let Some(pos) = self.prose.active_top_block_pos()
                    && let Some(md) = self.prose.block_markdown_at(pos)
                    && !md.is_empty()
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(md));
                    if cut && !self.read_only && self.prose.delete_block_at(pos) {
                        self.after_prose_edit(window, cx);
                    }
                }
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
            let text = self.editor.document.source().to_owned();
            if text.is_empty() {
                return;
            }
            let head = selection.head.min(text.len());
            let line_start = text[..head].rfind('\n').map_or(0, |i| i + 1);
            let line_end = text[head..].find('\n').map_or(text.len(), |i| head + i);
            let copied = text[line_start..line_end].to_owned();
            if copied.is_empty() && line_start == line_end {
                return;
            }
            cx.write_to_clipboard(ClipboardItem::new_string(copied));
            if cut && !self.read_only {
                let (del_from, del_to) = if line_end < text.len() {
                    (line_start, line_end + 1)
                } else if line_start > 0 {
                    (line_start - 1, line_end)
                } else {
                    (0, text.len())
                };
                let _ = self.editor.select(Selection {
                    anchor: del_from,
                    head: del_to,
                });
                let _ = self.editor.insert("");
                self.changed(window, cx);
            }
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

    /// Copy selection (or active block/line when empty) as plain text with Markdown syntax stripped.
    pub(in crate::desktop) fn copy_plain_text(&mut self, cx: &mut Context<Self>) {
        if self.uses_prose_canvas() {
            if let Some(img_pos) = self.selected_image {
                if let Some(text) = self.prose.block_plain_text_at(img_pos) {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
                return;
            }
            self.prose.cancel_preedit();
            if let Some(multi) = &self.table_multi_select {
                let indices: Vec<usize> = multi.indices.iter().copied().collect();
                let is_row = multi.axis == crate::desktop::prose_view::TableDragAxis::Row;
                let plain = self
                    .prose
                    .table_multi_text(multi.table_pos, is_row, &indices);
                if !plain.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(plain));
                }
                return;
            }
            let text = self.prose.selected_text();
            if text.is_empty() {
                if let Some(pos) = self.prose.active_top_block_pos()
                    && let Some(plain) = self.prose.block_plain_text_at(pos)
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(plain));
                }
                return;
            }
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            return;
        }
        self.editor.cancel_composition();
        let selection = self.editor.document.selection();
        if selection.range().is_empty() {
            let text = self.editor.document.source().to_owned();
            if text.is_empty() {
                return;
            }
            let head = selection.head.min(text.len());
            let line_start = text[..head].rfind('\n').map_or(0, |i| i + 1);
            let line_end = text[head..].find('\n').map_or(text.len(), |i| head + i);
            let copied = text[line_start..line_end].to_owned();
            if copied.is_empty() && line_start == line_end {
                return;
            }
            cx.write_to_clipboard(ClipboardItem::new_string(copied));
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(
            self.editor.document.source()[selection.range()].to_owned(),
        ));
    }
    pub(super) fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

/// GPUI on macOS returns a single TIFF entry when no preferred representation is available.
pub(super) fn clipboard_tiff(item: ClipboardItem) -> Option<Vec<u8>> {
    if item.entries().len() == 1
        && let Some(ClipboardEntry::Image(img)) = item.into_entries().next()
        && img.format == ImageFormat::Tiff
        && !img.bytes.is_empty()
    {
        return Some(img.bytes);
    }
    None
}

/// Transcode a Windows clipboard BMP (`CF_DIB` wrapped with a 14-byte `BM` header)
/// into a compact lossless PNG so direct screenshot pastes work seamlessly.
pub(super) fn transcode_bmp_to_png(bmp: &[u8]) -> Option<Vec<u8>> {
    if bmp.len() < 54 || &bmp[0..2] != b"BM" {
        return None;
    }
    let pixel_offset = u32::from_le_bytes(bmp[10..14].try_into().ok()?) as usize;
    let dib_size = u32::from_le_bytes(bmp[14..18].try_into().ok()?) as usize;
    if dib_size < 40 || pixel_offset >= bmp.len() {
        return None;
    }
    let width_i32 = i32::from_le_bytes(bmp[18..22].try_into().ok()?);
    let height_i32 = i32::from_le_bytes(bmp[22..26].try_into().ok()?);
    if width_i32 <= 0 || height_i32 == 0 {
        return None;
    }
    let width = width_i32 as u32;
    let height = height_i32.unsigned_abs();
    if width > 16_384 || height > 16_384 {
        return None;
    }
    let top_down = height_i32 < 0;
    let bit_count = u16::from_le_bytes(bmp[28..30].try_into().ok()?);
    let compression = u32::from_le_bytes(bmp[30..34].try_into().ok()?);
    if !matches!((bit_count, compression), (24, 0) | (32, 0 | 3)) {
        return None;
    }

    let bpp = (bit_count / 8) as usize;
    let row_stride = ((width as usize) * bpp).div_ceil(4) * 4;
    let required = pixel_offset.checked_add(row_stride.checked_mul(height as usize)?)?;
    if bmp.len() < required {
        return None;
    }

    let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];
    let mut any_nonzero_alpha = false;
    for y in 0..(height as usize) {
        let src_row_idx = if top_down {
            y
        } else {
            (height as usize) - 1 - y
        };
        let src_row = &bmp[pixel_offset + src_row_idx * row_stride..];
        let dst_row = &mut rgba[y * (width as usize) * 4..(y + 1) * (width as usize) * 4];
        for x in 0..(width as usize) {
            let s = x * bpp;
            let d = x * 4;
            dst_row[d] = src_row[s + 2]; // R
            dst_row[d + 1] = src_row[s + 1]; // G
            dst_row[d + 2] = src_row[s]; // B
            let a = if bpp == 4 { src_row[s + 3] } else { 255 };
            if a != 0 {
                any_nonzero_alpha = true;
            }
            dst_row[d + 3] = a;
        }
    }
    // Windows CF_DIB screenshots (Snipping Tool / PrintScreen / WeChat) commonly leave
    // the alpha channel zeroed on 32-bit bitmaps; treat an all-zero alpha channel as opaque.
    if bpp == 4 && !any_nonzero_alpha {
        for chunk in rgba.as_chunks_mut::<4>().0 {
            chunk[3] = 255;
        }
    }

    let mut png_bytes = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut png_bytes);
    image::ImageEncoder::write_image(
        encoder,
        &rgba,
        width,
        height,
        image::ExtendedColorType::Rgba8,
    )
    .ok()?;
    Some(png_bytes)
}
