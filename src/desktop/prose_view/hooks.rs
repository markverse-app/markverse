//! Lightweight GPUI layout-probe elements and horizontal code-scroll wrapper.

use super::layout::ProseLayout;
use crate::desktop::writer::Writer;
use gpui_kit::{IntoElement, component::scroll::ScrollableElement, prelude::*, *};
use std::{cell::RefCell, rc::Rc};

#[derive(IntoElement)]
pub(super) struct CodeHorizontalScroll {
    pub(super) id: ElementId,
    pub(super) content: Div,
}

impl RenderOnce for CodeHorizontalScroll {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = window
            .use_keyed_state(self.id.clone(), cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .id(self.id)
                    .w_full()
                    .flex()
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .track_scroll(&handle)
                    .child(self.content.flex_shrink_0()),
            )
            .horizontal_scrollbar(&handle)
    }
}

/// Zero-interaction bounds recorder placed inside each top-level block row so
/// drag-and-drop knows the exact vertical span of every block (including tables,
/// images, code cards, and horizontal rules).
pub(super) struct BlockBoundsProbe {
    pub(super) index: usize,
    pub(super) block_index: usize,
    pub(super) layout: Rc<RefCell<ProseLayout>>,
}

impl Element for BlockBoundsProbe {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(("pm-top-probe", self.index).into())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            position: Position::Absolute,
            inset: Edges::all(px(0.).into()),
            ..Default::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
        self.layout
            .borrow_mut()
            .push_top_block(self.index, self.block_index, bounds);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
}

/// Zero-paint overlay element that records a table's exact visual bounding box
/// during `prepaint` so clicks in the empty page margin beside a table never
/// falsely activate the table or its floating toolbar.
pub(super) struct TableBoundsHook {
    pub(super) table_pos: usize,
    pub(super) layout: Rc<RefCell<ProseLayout>>,
}

impl Element for TableBoundsHook {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            position: Position::Absolute,
            inset: Edges::all(px(0.).into()),
            ..Default::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
        self.layout
            .borrow_mut()
            .push_table_bounds(self.table_pos, bounds);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
}

/// Zero-paint probe recording a single table row's visual bounding box for row drag reordering.
pub(super) struct TableRowBoundsProbe {
    pub(super) table_pos: usize,
    pub(super) row_idx: usize,
    pub(super) layout: Rc<RefCell<ProseLayout>>,
}

impl Element for TableRowBoundsProbe {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            position: Position::Absolute,
            inset: Edges::all(px(0.).into()),
            ..Default::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
        self.layout
            .borrow_mut()
            .push_table_row_bounds(self.table_pos, self.row_idx, bounds);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
}

/// Zero-paint probe recording a table header column's visual bounding box for column drag reordering.
pub(super) struct TableColBoundsProbe {
    pub(super) table_pos: usize,
    pub(super) col_idx: usize,
    pub(super) layout: Rc<RefCell<ProseLayout>>,
}

impl Element for TableColBoundsProbe {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            position: Position::Absolute,
            inset: Edges::all(px(0.).into()),
            ..Default::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
        self.layout
            .borrow_mut()
            .push_table_col_bounds(self.table_pos, self.col_idx, bounds);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
}

/// Transparent wrapper that clears `ProseLayout` before children prepaint and
/// hooks GPUI's native `ElementInputHandler` for IME & OS text services.
pub(super) struct ProseRootHook {
    pub(super) writer: Entity<Writer>,
    pub(super) layout: Rc<RefCell<ProseLayout>>,
}

impl Element for ProseRootHook {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some("prose-root-hook".into())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = px(0.).into();
        style.size.height = px(0.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
        self.layout.borrow_mut().clear();
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let writer = self.writer.read(cx);
        if !writer.read_only {
            let focus = writer.focus_handle_clone();
            window.handle_input(
                &focus,
                ElementInputHandler::new(bounds, self.writer.clone()),
                cx,
            );
        }
    }
}

/// Transparent tail element appended at the end of `render_prose_canvas`.
/// Runs `prepaint` AFTER every `TextBlockElement` has recorded its bounds into
/// `ProseLayout`, so autoscroll / Typewriter centering and floating overlays
/// (Bubble Menu / Slash Menu) always see up-to-date coordinates.
pub(super) struct ProseTailHook {
    pub(super) writer: Entity<Writer>,
    pub(super) layout: Rc<RefCell<ProseLayout>>,
}

impl Element for ProseTailHook {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some("prose-tail-hook".into())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = px(0.).into();
        style.size.height = px(0.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        cx: &mut App,
    ) {
        let layout_count = self.layout.borrow().blocks.len();
        self.writer.update(cx, |writer, cx| {
            let need_overlay_refresh = writer.prose_overlay_dirty;
            writer.prose_overlay_dirty = false;
            if writer.reveal {
                let head = writer.prose.selection().head();
                if let Some(caret) = self.layout.borrow().caret_bounds(head) {
                    let viewport = writer.scroll.bounds();
                    let current_offset = writer.scroll.offset();
                    let max_y = f32::from(writer.scroll.max_offset().y).abs();
                    let caret_content_y =
                        f32::from(caret.top() - viewport.top() - current_offset.y);
                    let view_h = f32::from(viewport.size.height);
                    if writer.jump_to_top {
                        let target_y = (caret_content_y - 36.0).clamp(0.0, max_y);
                        writer.start_smooth_scroll(target_y, cx);
                    } else if writer.typewriter {
                        let target_y = (caret_content_y - view_h * 0.42).clamp(0.0, max_y);
                        writer.start_smooth_scroll(target_y, cx);
                    } else if view_h > 40.0 {
                        let margin_top = 36.0_f32;
                        let margin_bottom = (view_h * 0.22).clamp(48.0, 120.0);
                        let cur_scroll = f32::from(-current_offset.y).max(0.0);
                        let caret_h = f32::from(caret.size.height);
                        if caret_content_y < cur_scroll + margin_top {
                            let target_y = (caret_content_y - margin_top).clamp(0.0, max_y);
                            writer.scroll.set_offset(point(px(0.), px(-target_y)));
                        } else if caret_content_y + caret_h > cur_scroll + view_h - margin_bottom {
                            let target_y = (caret_content_y + caret_h - view_h + margin_bottom)
                                .clamp(0.0, max_y);
                            writer.scroll.set_offset(point(px(0.), px(-target_y)));
                        }
                    }
                }
                writer.jump_to_top = false;
                writer.reveal = false;
            }
            if need_overlay_refresh && layout_count > 0 {
                cx.notify();
            }
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
}
