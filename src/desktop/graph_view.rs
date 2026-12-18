//! Native GPUI interactive Knowledge Graph View (Obsidian-style Graph View).
//!
//! Renders an opened workspace folder's Markdown notes, wiki-links (`[[...]]`),
//! relative Markdown links, and optional `#tags` as a 60/120fps force-directed
//! constellation synced to MarkVerse's 16 paired Light/Dark palettes.

use crate::desktop::assets::icon;
use crate::desktop::theme::Palette;
use crate::graph::{EdgeKind, KnowledgeGraph, NodeKind, build_folder_graph, step_physics};
use crate::i18n;
use gpui_kit::{
    component::{
        Sizable,
        input::{InputEvent, InputState},
    },
    prelude::*,
    *,
};
use std::{
    cell::Cell,
    collections::HashSet,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

const MIN_ZOOM: f32 = 0.28;
const MAX_ZOOM: f32 = 2.8;
const PHYSICS_SLEEP_ENERGY: f32 = 0.08;
const LABEL_BOX_W: f32 = 140.0;
const LABEL_BOX_H: f32 = 16.0;

/// Sub-linear screen radius scaling: zooming in spreads nodes apart linearly while
/// keeping planets refined and jewel-like instead of inflating into giant balls.
fn visual_radius(base_r: f32, zoom: f32) -> f32 {
    (base_r * zoom.max(0.1).powf(0.55)).clamp(3.2, 20.0)
}

#[derive(Clone, Debug)]
pub(in crate::desktop) enum GraphEvent {
    OpenFile(PathBuf),
    OpenFolder,
    ToggleExpand,
    Close,
}

#[derive(Clone, Copy, PartialEq)]
enum DragMode {
    Pan {
        start_mouse: Point<Pixels>,
        start_pan: (f32, f32),
    },
    Node {
        node_id: usize,
        start_mouse: Point<Pixels>,
        moved: bool,
    },
}

pub(in crate::desktop) struct GraphView {
    pub palette: Palette,
    pub expanded: bool,
    pub folder_root: Option<PathBuf>,
    pub graph: KnowledgeGraph,
    pub loading: bool,
    pub active_path: Option<PathBuf>,
    pub zoom: f32,
    pub pan: (f32, f32),
    target_camera: Option<(f32, (f32, f32))>,
    pub hovered: Option<usize>,
    drag: Option<DragMode>,
    pub local_mode: bool,
    pub show_tags: bool,
    pub show_orphans: bool,
    pub search_input: Entity<InputState>,
    pub search_query: String,
    canvas_bounds: Rc<Cell<Bounds<Pixels>>>,
    last_viewport_size: (f32, f32),
    needs_initial_fit: bool,
    auto_fit_on_settle: bool,
    user_moved_camera: bool,
    animating: bool,
    energy: f32,
    pulse_phase: f32,
    _search_sub: Subscription,
}

impl EventEmitter<GraphEvent> for GraphView {}

impl GraphView {
    pub fn new(
        folder_root: Option<PathBuf>,
        active_path: Option<PathBuf>,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(i18n::current().graph_search_placeholder)
                .clean_on_escape()
        });
        let search_sub = cx.subscribe_in(&search_input, window, |this, entity, ev, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.search_query = entity.read(cx).value().trim().to_ascii_lowercase();
                cx.notify();
            }
        });

        let mut view = Self {
            palette,
            expanded: false,
            folder_root: folder_root.clone(),
            graph: KnowledgeGraph::empty(folder_root.clone().unwrap_or_default()),
            loading: folder_root.is_some(),
            active_path,
            zoom: 1.0,
            pan: (0.0, 0.0),
            target_camera: None,
            hovered: None,
            drag: None,
            local_mode: false,
            show_tags: false,
            show_orphans: true,
            search_input,
            search_query: String::new(),
            canvas_bounds: Rc::new(Cell::new(Bounds::default())),
            last_viewport_size: (0.0, 0.0),
            needs_initial_fit: true,
            auto_fit_on_settle: true,
            user_moved_camera: false,
            animating: false,
            energy: 10.0,
            pulse_phase: 0.0,
            _search_sub: search_sub,
        };
        if let Some(root) = folder_root {
            view.reload_folder_graph(root, cx);
        }
        view
    }

    pub fn reload_folder_graph(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.folder_root = Some(root.clone());
        self.loading = true;
        self.hovered = None;
        self.drag = None;
        cx.notify();

        let worker = cx
            .background_executor()
            .spawn(async move { build_folder_graph(&root) });
        cx.spawn(async move |this, cx| {
            let graph = worker.await;
            let _ = this.update(cx, |s, cx| {
                s.graph = graph;
                s.loading = false;
                s.energy = 10.0;
                s.needs_initial_fit = true;
                s.auto_fit_on_settle = true;
                s.user_moved_camera = false;
                s.fit_to_view();
                s.ensure_animating(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn sync_active_document(&mut self, active_path: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.active_path == active_path {
            return;
        }
        self.active_path = active_path;
        if self.local_mode {
            self.user_moved_camera = false;
            self.animate_fit_to_view(cx);
        }
        cx.notify();
    }

    pub fn sync_folder(&mut self, folder_root: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.folder_root == folder_root {
            return;
        }
        if let Some(root) = folder_root {
            self.reload_folder_graph(root, cx);
        } else {
            self.folder_root = None;
            self.loading = false;
            self.graph = KnowledgeGraph::empty(PathBuf::new());
            cx.notify();
        }
    }

    pub fn set_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        if self.expanded != expanded {
            self.expanded = expanded;
            self.user_moved_camera = false;
            self.needs_initial_fit = true;
            cx.notify();
        }
    }

    pub fn set_palette(&mut self, palette: Palette, cx: &mut Context<Self>) {
        self.palette = palette;
        cx.notify();
    }

    fn ensure_animating(&mut self, cx: &mut Context<Self>) {
        if self.animating || self.graph.nodes.is_empty() {
            return;
        }
        self.animating = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let keep_going = this
                    .update(cx, |s, cx| {
                        let mut active = false;
                        if s.energy > PHYSICS_SLEEP_ENERGY
                            || matches!(s.drag, Some(DragMode::Node { .. }))
                        {
                            let energy = step_physics(&mut s.graph, 0.016, s.show_tags);
                            s.energy = energy;
                            if energy > PHYSICS_SLEEP_ENERGY
                                || matches!(s.drag, Some(DragMode::Node { .. }))
                            {
                                active = true;
                            } else if s.auto_fit_on_settle && !s.user_moved_camera {
                                // Re-fit smoothly once nodes finish expanding so edge labels
                                // stay comfortably inside the viewport.
                                s.auto_fit_on_settle = false;
                                s.target_camera = Some(s.compute_fit_camera());
                                active = true;
                            }
                        }

                        // Smooth ease-out camera fly-to animation.
                        if let Some((tz, (tx, ty))) = s.target_camera {
                            let dz = tz - s.zoom;
                            let dx = tx - s.pan.0;
                            let dy = ty - s.pan.1;
                            if dz.abs() < 0.002 && dx.abs() < 0.5 && dy.abs() < 0.5 {
                                s.zoom = tz;
                                s.pan = (tx, ty);
                                s.target_camera = None;
                            } else {
                                s.zoom += dz * 0.18;
                                s.pan.0 += dx * 0.18;
                                s.pan.1 += dy * 0.18;
                                active = true;
                            }
                        }

                        // Gentle orbital starlight pulse along highlighted edges while hovering.
                        if s.hovered.is_some() {
                            s.pulse_phase = (s.pulse_phase + 0.014) % 1.0;
                            active = true;
                        }

                        cx.notify();
                        if active {
                            true
                        } else {
                            s.animating = false;
                            false
                        }
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    fn visible_mask(&self) -> Vec<bool> {
        let n = self.graph.nodes.len();
        let mut mask = vec![true; n];

        if self.local_mode
            && let Some(active) = self.active_path.as_deref()
            && let Some(focus_id) = self.graph.find_note_by_path(active)
        {
            mask = self.graph.local_mask(focus_id, 2, self.show_tags);
        }

        for (i, node) in self.graph.nodes.iter().enumerate() {
            if !mask[i] {
                continue;
            }
            if !self.show_tags && node.is_tag() {
                mask[i] = false;
                continue;
            }
            if !self.show_orphans && !node.is_tag() {
                let effective_deg = self
                    .graph
                    .edges
                    .iter()
                    .filter(|e| {
                        (self.show_tags || e.kind != EdgeKind::TagLink)
                            && (e.source == i || e.target == i)
                    })
                    .count();
                if effective_deg == 0 {
                    mask[i] = false;
                }
            }
        }
        mask
    }

    fn compute_fit_camera(&self) -> (f32, (f32, f32)) {
        let mask = self.visible_mask();
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut count = 0usize;

        for (i, node) in self.graph.nodes.iter().enumerate() {
            if mask[i] {
                min_x = min_x.min(node.x);
                max_x = max_x.max(node.x);
                min_y = min_y.min(node.y);
                max_y = max_y.max(node.y);
                count += 1;
            }
        }

        if count == 0 {
            return (1.0, (0.0, 0.0));
        }

        let bounds = self.canvas_bounds.get();
        let bw = f32::from(bounds.size.width).max(320.0);
        let bh = f32::from(bounds.size.height).max(260.0);
        // Responsive label-aware padding: reserve space for outer node labels on desktop
        // while staying proportional on compact 13" / split-screen drawers.
        let label_w = if bw < 440.0 { 116.0 } else { LABEL_BOX_W };
        let pad_x = if self.expanded {
            (label_w + 48.0).min(bw * 0.36)
        } else {
            (label_w + 18.0).min(bw * 0.38)
        };
        let pad_y = if self.expanded {
            148.0_f32.min(bh * 0.34)
        } else {
            116.0_f32.min(bh * 0.34)
        };
        let vw = (bw - pad_x).max(140.0);
        let vh = (bh - pad_y).max(140.0);
        let span_x = (max_x - min_x).max(160.0);
        let span_y = (max_y - min_y).max(140.0);
        let fit_z = (vw / span_x).min(vh / span_y).clamp(MIN_ZOOM, 1.85);
        let cx = (min_x + max_x) * 0.5;
        let cy = (min_y + max_y) * 0.5;
        (fit_z, (-cx * fit_z, -cy * fit_z))
    }

    fn fit_to_view(&mut self) {
        let bounds = self.canvas_bounds.get();
        if f32::from(bounds.size.width) > 100.0 && f32::from(bounds.size.height) > 100.0 {
            self.needs_initial_fit = false;
        }
        let (z, p) = self.compute_fit_camera();
        self.target_camera = None;
        self.zoom = z;
        self.pan = p;
    }

    fn animate_fit_to_view(&mut self, cx: &mut Context<Self>) {
        self.needs_initial_fit = false;
        self.user_moved_camera = false;
        self.target_camera = Some(self.compute_fit_camera());
        self.ensure_animating(cx);
    }

    /// Content-aware zoom range relative to the current graph's fit-to-view scale.
    /// Prevents shrinking small graphs into microscopic dots or over-inflating nodes.
    fn zoom_bounds(&self) -> (f32, f32) {
        let (fit_z, _) = self.compute_fit_camera();
        let min_z = (fit_z * 0.58).clamp(MIN_ZOOM, 0.72);
        let max_z = (fit_z * 2.5).clamp(1.75, MAX_ZOOM);
        (min_z, max_z)
    }

    /// Keep the graph's center within a comfortable margin of the viewport so panning
    /// or zooming out never loses the constellation off-screen.
    fn clamp_pan(&self, pan: (f32, f32), zoom: f32) -> (f32, f32) {
        let (fit_z, (fit_px, fit_py)) = self.compute_fit_camera();
        let bounds = self.canvas_bounds.get();
        let bw = f32::from(bounds.size.width).max(320.0);
        let bh = f32::from(bounds.size.height).max(260.0);
        // Scale expected center pan from fit_z to current zoom.
        let scale = zoom / fit_z.max(0.05);
        let center_px = fit_px * scale;
        let center_py = fit_py * scale;
        let slack_x = (bw * 0.42 * scale.max(0.65)).max(120.0);
        let slack_y = (bh * 0.42 * scale.max(0.65)).max(100.0);
        (
            pan.0.clamp(center_px - slack_x, center_px + slack_x),
            pan.1.clamp(center_py - slack_y, center_py + slack_y),
        )
    }

    fn zoom_by_step(&mut self, factor: f32, cx: &mut Context<Self>) {
        let (min_z, max_z) = self.zoom_bounds();
        let cur_z = self.target_camera.map_or(self.zoom, |(tz, _)| tz);
        let cur_pan = self.target_camera.map_or(self.pan, |(_, tp)| tp);
        let next_z = (cur_z * factor).clamp(min_z, max_z);
        if (next_z - cur_z).abs() < 0.0005 {
            return;
        }
        let ratio = next_z / cur_z.max(0.05);
        let next_pan = self.clamp_pan((cur_pan.0 * ratio, cur_pan.1 * ratio), next_z);
        self.user_moved_camera = true;
        self.target_camera = Some((next_z, next_pan));
        self.ensure_animating(cx);
        cx.notify();
    }

    fn world_to_screen(&self, wx: f32, wy: f32, bounds: Bounds<Pixels>) -> (f32, f32) {
        let center_x = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
        let center_y = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
        (
            center_x + self.pan.0 + wx * self.zoom,
            center_y + self.pan.1 + wy * self.zoom,
        )
    }

    fn screen_to_world(&self, pos: Point<Pixels>, bounds: Bounds<Pixels>) -> (f32, f32) {
        let center_x = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
        let center_y = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
        let z = self.zoom.max(0.05);
        (
            (f32::from(pos.x) - center_x - self.pan.0) / z,
            (f32::from(pos.y) - center_y - self.pan.1) / z,
        )
    }

    fn effective_degree(&self, node_id: usize) -> usize {
        self.graph
            .edges
            .iter()
            .filter(|e| {
                (self.show_tags || e.kind != EdgeKind::TagLink)
                    && (e.source == node_id || e.target == node_id)
            })
            .count()
    }

    fn node_radius(&self, node_id: usize) -> f32 {
        let node = &self.graph.nodes[node_id];
        let deg = self.effective_degree(node_id) as f32;
        if node.is_tag() {
            (4.2 + deg.sqrt() * 1.4).clamp(4.2, 8.5)
        } else {
            (4.8 + deg.sqrt() * 2.5).clamp(4.8, 14.0)
        }
    }

    fn hit_test(&self, pos: Point<Pixels>, bounds: Bounds<Pixels>, mask: &[bool]) -> Option<usize> {
        let mx = f32::from(pos.x);
        let my = f32::from(pos.y);
        let mut best: Option<(usize, f32)> = None;
        for (i, node) in self.graph.nodes.iter().enumerate() {
            if !mask[i] {
                continue;
            }
            let (sx, sy) = self.world_to_screen(node.x, node.y, bounds);
            let r = visual_radius(self.node_radius(i), self.zoom).max(5.0) + 6.0;
            let dx = mx - sx;
            let dy = my - sy;
            let d2 = dx * dx + dy * dy;
            if d2 <= r * r && best.is_none_or(|(_, bd2)| d2 < bd2) {
                best = Some((i, d2));
            }
        }
        best.map(|(id, _)| id)
    }
}

fn estimate_label_width(text: &str, max_w: f32) -> f32 {
    let mut w = 0.0f32;
    for ch in text.chars() {
        w += if ch.is_ascii() { 6.6 } else { 11.5 };
    }
    w.clamp(24.0, max_w)
}

fn mix_rgb(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ar = ((a >> 16) & 0xFF) as f32;
    let ag = ((a >> 8) & 0xFF) as f32;
    let ab = (a & 0xFF) as f32;
    let br = ((b >> 16) & 0xFF) as f32;
    let bg = ((b >> 8) & 0xFF) as f32;
    let bb = (b & 0xFF) as f32;
    let r = (ar + (br - ar) * t).round().clamp(0.0, 255.0) as u32;
    let g = (ag + (bg - ag) * t).round().clamp(0.0, 255.0) as u32;
    let bl = (ab + (bb - ab) * t).round().clamp(0.0, 255.0) as u32;
    (r << 16) | (g << 8) | bl
}

/// Curated editorial cluster colors harmonized with MarkVerse's active theme.
fn group_node_color(p: Palette, group_index: usize, is_tag: bool) -> u32 {
    if is_tag {
        return if p.dark {
            mix_rgb(p.muted, 0x52B788, 0.55)
        } else {
            mix_rgb(p.muted, 0x2D8A68, 0.58)
        };
    }
    if group_index == 0 {
        return p.accent;
    }
    const LIGHT_ACCENTS: [u32; 6] = [
        0x3B82A6, // slate ocean
        0x4D8B6F, // botanical sage
        0x8A63A8, // muted plum
        0xC07B3E, // warm ochre
        0xB65B7A, // dusty rose
        0x5A7C99, // steel blue
    ];
    const DARK_ACCENTS: [u32; 6] = [
        0x66B2D6, // luminous ocean
        0x6BC499, // soft sage
        0xB58ED6, // soft lavender
        0xE3A464, // warm amber
        0xDE85A2, // dusty sakura
        0x85A8C7, // cool slate
    ];
    let palette = if p.dark { DARK_ACCENTS } else { LIGHT_ACCENTS };
    let base = palette[(group_index - 1) % palette.len()];
    mix_rgb(base, p.accent, 0.16)
}

fn with_alpha(color: u32, alpha: f32) -> Hsla {
    Hsla {
        a: alpha.clamp(0.0, 1.0),
        ..rgb(color).into()
    }
}

impl Render for GraphView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cur_bounds = self.canvas_bounds.get();
        let cur_w = f32::from(cur_bounds.size.width);
        let cur_h = f32::from(cur_bounds.size.height);
        if cur_w > 100.0 && cur_h > 100.0 && !self.loading && !self.graph.nodes.is_empty() {
            let resized = (cur_w - self.last_viewport_size.0).abs() > 6.0
                || (cur_h - self.last_viewport_size.1).abs() > 6.0;
            if self.needs_initial_fit {
                self.last_viewport_size = (cur_w, cur_h);
                self.fit_to_view();
            } else if resized {
                self.last_viewport_size = (cur_w, cur_h);
                if !self.user_moved_camera {
                    self.fit_to_view();
                }
            }
        }

        let p = self.palette;
        let fp = p.floating();
        let t = i18n::current();
        let mask = self.visible_mask();
        let active_id = self
            .active_path
            .as_deref()
            .and_then(|ap| self.graph.find_note_by_path(ap));

        let focus_id = self.hovered;
        let focus_neighbors: HashSet<usize> = focus_id
            .map(|id| self.graph.neighbors(id, self.show_tags))
            .unwrap_or_default();

        let query = self.search_query.clone();
        let has_query = !query.is_empty();
        let query_matches: Vec<bool> = self
            .graph
            .nodes
            .iter()
            .map(|n| {
                if !has_query {
                    false
                } else {
                    n.label.to_ascii_lowercase().contains(&query)
                        || n.folder_group().to_ascii_lowercase().contains(&query)
                }
            })
            .collect();

        // Snapshot render data for the GPUI canvas closure.
        let zoom = self.zoom;
        let pan = self.pan;
        let show_tags = self.show_tags;
        let pulse_phase = self.pulse_phase;
        let has_hover = focus_id.is_some();
        let bounds_cell = self.canvas_bounds.clone();

        struct PaintNode {
            x: f32,
            y: f32,
            r: f32,
            color: u32,
            alpha: f32,
            is_tag: bool,
            is_hub: bool,
            is_focused: bool,
            is_active: bool,
            is_matched: bool,
        }
        struct PaintEdge {
            x1: f32,
            y1: f32,
            x2: f32,
            y2: f32,
            highlighted: bool,
            dimmed: bool,
            is_tag_edge: bool,
        }

        struct LabelCandidate {
            x: f32,
            y: f32,
            est_w: f32,
            text: String,
            alpha: f32,
            bold: bool,
            priority: u32,
            order: usize,
        }

        let mut paint_nodes = Vec::with_capacity(self.graph.nodes.len());
        let mut label_candidates: Vec<LabelCandidate> = Vec::new();
        let bounds_now = self.canvas_bounds.get();
        let compact_viewport = cur_w > 10.0 && cur_w < 440.0;
        let label_box_w = if compact_viewport { 116.0 } else { LABEL_BOX_W };
        let hover_card_max_w = if cur_w > 40.0 {
            (cur_w - 24.0).clamp(200.0, 360.0)
        } else {
            340.0
        };

        for (i, node) in self.graph.nodes.iter().enumerate() {
            if !mask[i] {
                continue;
            }
            let is_focused = focus_id == Some(i);
            let is_neighbor = focus_neighbors.contains(&i);
            let is_active = active_id == Some(i);
            let is_matched = query_matches[i];

            let alpha = if is_focused || is_matched {
                1.0
            } else if focus_id.is_some() {
                if is_neighbor { 0.94 } else { 0.18 }
            } else if has_query {
                0.16
            } else if is_active {
                1.0
            } else {
                0.88
            };

            let r = self.node_radius(i);
            let eff_deg = self.effective_degree(i);
            let is_hub = !node.is_tag() && eff_deg >= 3;
            let color = group_node_color(p, node.group_index, node.is_tag());
            paint_nodes.push(PaintNode {
                x: node.x,
                y: node.y,
                r,
                color,
                alpha,
                is_tag: node.is_tag(),
                is_hub,
                is_focused,
                is_active,
                is_matched,
            });

            // Show labels smartly: always for hovered/neighbors/active/matched/hubs,
            // and for all visible nodes when zoomed in enough.
            let show_label = is_focused
                || is_neighbor
                || is_active
                || is_matched
                || node.degree >= 4
                || zoom >= 0.68;
            if show_label && f32::from(bounds_now.size.width) > 10.0 {
                let (sx, sy) = self.world_to_screen(node.x, node.y, bounds_now);
                let rel_x = sx - f32::from(bounds_now.origin.x);
                let rel_y = sy - f32::from(bounds_now.origin.y) + visual_radius(r, zoom) + 5.0;
                let w = f32::from(bounds_now.size.width);
                let h = f32::from(bounds_now.size.height);
                if rel_x > -24.0 && rel_x < w + 24.0 && rel_y > -12.0 && rel_y < h + 16.0 {
                    let label_alpha = if is_focused || is_matched {
                        1.0
                    } else if focus_id.is_some() {
                        if is_neighbor { 0.92 } else { 0.0 }
                    } else if has_query {
                        0.0
                    } else if is_active || node.degree >= 4 {
                        0.90
                    } else {
                        ((zoom - 0.62) / 0.35).clamp(0.0, 0.78)
                    };
                    if label_alpha > 0.04 {
                        let est_w = estimate_label_width(&node.label, label_box_w);
                        let half_w = est_w * 0.5;
                        // Nudge edge labels inward so they never get sliced by viewport borders.
                        let clamped_x =
                            rel_x.clamp(10.0 + half_w, (w - 10.0 - half_w).max(10.0 + half_w));
                        let clamped_y = rel_y.clamp(8.0, (h - LABEL_BOX_H - 8.0).max(8.0));
                        let priority = if is_focused {
                            10_000
                        } else if is_matched {
                            8_000
                        } else if is_active {
                            6_000
                        } else if is_neighbor {
                            4_000 + (node.degree as u32)
                        } else {
                            (node.degree as u32) * 10 + u32::from(!node.is_tag()) * 5
                        };
                        label_candidates.push(LabelCandidate {
                            x: clamped_x,
                            y: clamped_y,
                            est_w,
                            text: node.label.clone(),
                            alpha: label_alpha,
                            bold: is_focused || is_active || is_matched,
                            priority,
                            order: i,
                        });
                    }
                }
            }
        }

        // Priority-ordered screen-space collision avoidance so nearby labels never overlap.
        label_candidates.sort_by(|a, b| b.priority.cmp(&a.priority).then(a.order.cmp(&b.order)));
        let mut placed_boxes: Vec<(f32, f32, f32, f32)> =
            Vec::with_capacity(label_candidates.len());
        let mut label_items: Vec<(f32, f32, String, f32, bool)> =
            Vec::with_capacity(label_candidates.len());
        for cand in label_candidates {
            let x0 = cand.x - cand.est_w * 0.5 - 4.0;
            let x1 = cand.x + cand.est_w * 0.5 + 4.0;
            let y0 = cand.y - 2.0;
            let y1 = cand.y + LABEL_BOX_H + 2.0;
            let force_show = cand.priority >= 10_000;
            let overlaps = !force_show
                && placed_boxes
                    .iter()
                    .any(|&(bx0, by0, bx1, by1)| x0 < bx1 && x1 > bx0 && y0 < by1 && y1 > by0);
            if !overlaps {
                placed_boxes.push((x0, y0, x1, y1));
                label_items.push((cand.x, cand.y, cand.text, cand.alpha, cand.bold));
            }
        }

        let mut paint_edges = Vec::with_capacity(self.graph.edges.len());
        for e in &self.graph.edges {
            if !show_tags && e.kind == EdgeKind::TagLink {
                continue;
            }
            if !mask[e.source] || !mask[e.target] {
                continue;
            }
            let a = &self.graph.nodes[e.source];
            let b = &self.graph.nodes[e.target];
            let highlighted = focus_id == Some(e.source)
                || focus_id == Some(e.target)
                || (has_query && (query_matches[e.source] || query_matches[e.target]));
            let dimmed = (focus_id.is_some() || has_query) && !highlighted;
            paint_edges.push(PaintEdge {
                x1: a.x,
                y1: a.y,
                x2: b.x,
                y2: b.y,
                highlighted,
                dimmed,
                is_tag_edge: e.kind == EdgeKind::TagLink,
            });
        }

        let visible_notes = self
            .graph
            .nodes
            .iter()
            .enumerate()
            .filter(|(i, n)| mask[*i] && !n.is_tag())
            .count();
        let visible_edges = paint_edges.len();

        let hovered_info = focus_id.and_then(|id| self.graph.nodes.get(id)).map(|n| {
            let folder = match &n.kind {
                NodeKind::Note { folder_group, .. } => {
                    if folder_group.is_empty() {
                        t.graph_root_folder.to_owned()
                    } else {
                        folder_group.clone()
                    }
                }
                NodeKind::Tag { .. } => t.graph_tag_label.to_owned(),
                NodeKind::Heading { .. } => n.folder_group().to_owned(),
            };
            let action_hint = match &n.kind {
                NodeKind::Note { .. } => Some(t.graph_click_to_open),
                NodeKind::Tag { .. } | NodeKind::Heading { .. } => None,
            };
            (
                n.label.clone(),
                folder,
                n.in_degree,
                n.out_degree,
                action_hint,
            )
        });

        let mask_down = mask.clone();
        let mask_move = mask;

        let graph_canvas = canvas(
            move |bounds, _, _| {
                bounds_cell.set(bounds);
            },
            move |bounds, (), window, _| {
                let ox = f32::from(bounds.origin.x);
                let oy = f32::from(bounds.origin.y);
                let bw = f32::from(bounds.size.width);
                let bh = f32::from(bounds.size.height);
                if bw < 4.0 || bh < 4.0 {
                    return;
                }
                let cx = ox + bw * 0.5 + pan.0;
                let cy = oy + bh * 0.5 + pan.1;

                // 1a. Theme-tailored quiet background:
                // - Dark mode: crisp two-layer parallax starfield (observatory night sky).
                // - Light mode: refined editorial dot matrix (zero hard-edged circles).
                if p.dark {
                    const STAR_COUNT: usize = 120;
                    let tile_w = bw.max(960.0);
                    let tile_h = bh.max(640.0);
                    for i in 0..STAR_COUNT {
                        let is_mid = i % 3 == 0;
                        let parallax = if is_mid { 0.38 } else { 0.18 };
                        let u = ((i as f32 * 0.618_034) % 1.0).abs();
                        let v = (((i as f32 * 0.381_966) + (i % 7) as f32 * 0.137) % 1.0).abs();
                        let sx = ox + (u * tile_w + pan.0 * parallax).rem_euclid(tile_w);
                        let sy = oy + (v * tile_h + pan.1 * parallax).rem_euclid(tile_h);
                        if sx > ox + bw || sy > oy + bh {
                            continue;
                        }
                        let size_px = if i % 17 == 0 {
                            2.4
                        } else if is_mid {
                            1.8
                        } else {
                            1.3
                        };
                        let star_color = if i % 13 == 0 {
                            with_alpha(p.accent, 0.52)
                        } else if is_mid {
                            with_alpha(p.ink, 0.38)
                        } else {
                            with_alpha(p.ink, 0.20)
                        };
                        window.paint_quad(
                            fill(
                                Bounds::new(
                                    point(px(sx - size_px * 0.5), px(sy - size_px * 0.5)),
                                    size(px(size_px), px(size_px)),
                                ),
                                star_color,
                            )
                            .corner_radii(px(size_px * 0.5)),
                        );
                    }
                } else {
                    let grid_step = (30.0 * zoom).clamp(20.0, 52.0);
                    let dot_color = with_alpha(p.edge, 0.52);
                    let start_gx = ox + ((cx - ox).rem_euclid(grid_step));
                    let start_gy = oy + ((cy - oy).rem_euclid(grid_step));
                    let mut gy = start_gy;
                    while gy < oy + bh {
                        let mut gx = start_gx;
                        while gx < ox + bw {
                            window.paint_quad(
                                fill(
                                    Bounds::new(
                                        point(px(gx - 0.8), px(gy - 0.8)),
                                        size(px(1.6), px(1.6)),
                                    ),
                                    dot_color,
                                )
                                .corner_radii(px(0.8)),
                            );
                            gx += grid_step;
                        }
                        gy += grid_step;
                    }
                }

                // 1b. Delicate concentric orbital rings around the constellation center.
                let ring_alpha = if p.dark { 0.24 } else { 0.32 };
                let ring_color = with_alpha(p.edge, ring_alpha);
                for &world_r in &[170.0_f32, 340.0, 520.0] {
                    let sr = world_r * zoom;
                    if sr > 36.0 && sr < bw.max(bh) * 1.4 {
                        window.paint_quad(quad(
                            Bounds::new(
                                point(px(cx - sr), px(cy - sr)),
                                size(px(sr * 2.0), px(sr * 2.0)),
                            ),
                            px(sr),
                            Hsla::transparent_black(),
                            px(0.9),
                            ring_color,
                            BorderStyle::Solid,
                        ));
                    }
                }

                // 2. Micro-curved orbital edges + directional starlight pulse on hover.
                for (edge_idx, e) in paint_edges.iter().enumerate() {
                    let sx1 = cx + e.x1 * zoom;
                    let sy1 = cy + e.y1 * zoom;
                    let sx2 = cx + e.x2 * zoom;
                    let sy2 = cy + e.y2 * zoom;
                    let dx = sx2 - sx1;
                    let dy = sy2 - sy1;
                    let dist = (dx * dx + dy * dy).sqrt().max(1.0);
                    let bend = (dist * 0.085).clamp(6.0, 24.0);
                    let nx = -dy / dist;
                    let ny = dx / dist;
                    let ctrl_x = (sx1 + sx2) * 0.5 + nx * bend;
                    let ctrl_y = (sy1 + sy2) * 0.5 + ny * bend;

                    let (stroke_w, color) = if e.highlighted {
                        (
                            1.8_f32,
                            with_alpha(p.accent, if p.dark { 0.86 } else { 0.78 }),
                        )
                    } else if e.dimmed {
                        (
                            0.95_f32,
                            with_alpha(p.edge, if p.dark { 0.12 } else { 0.15 }),
                        )
                    } else if e.is_tag_edge {
                        (
                            1.0_f32,
                            with_alpha(p.muted, if p.dark { 0.24 } else { 0.26 }),
                        )
                    } else {
                        (
                            1.2_f32,
                            with_alpha(p.muted, if p.dark { 0.36 } else { 0.38 }),
                        )
                    };
                    let mut pb = PathBuilder::stroke(px(stroke_w));
                    pb.move_to(point(px(sx1), px(sy1)));
                    pb.curve_to(point(px(sx2), px(sy2)), point(px(ctrl_x), px(ctrl_y)));
                    if let Ok(path) = pb.build() {
                        window.paint_path(path, color);
                    }

                    // Smooth directional starlight pulse gliding along highlighted arcs (source -> target).
                    if has_hover && e.highlighted && dist > 28.0 {
                        let t = (pulse_phase + (edge_idx as f32 * 0.17)) % 1.0;
                        let inv = 1.0 - t;
                        let px_pos = inv * inv * sx1 + 2.0 * inv * t * ctrl_x + t * t * sx2;
                        let py_pos = inv * inv * sy1 + 2.0 * inv * t * ctrl_y + t * t * sy2;
                        let fade = (t * 4.0).min(1.0) * ((1.0 - t) * 4.0).min(1.0);
                        let glow_r = 5.5;
                        window.paint_quad(
                            fill(
                                Bounds::new(
                                    point(px(px_pos - glow_r), px(py_pos - glow_r)),
                                    size(px(glow_r * 2.0), px(glow_r * 2.0)),
                                ),
                                with_alpha(p.accent, 0.28 * fade),
                            )
                            .corner_radii(px(glow_r)),
                        );
                        let dot_r = 2.3;
                        window.paint_quad(
                            fill(
                                Bounds::new(
                                    point(px(px_pos - dot_r), px(py_pos - dot_r)),
                                    size(px(dot_r * 2.0), px(dot_r * 2.0)),
                                ),
                                with_alpha(if p.dark { p.ink } else { p.accent }, 0.95 * fade),
                            )
                            .corner_radii(px(dot_r)),
                        );
                    }
                }

                // 3. Planetary nodes (stars with orbital rings, planets with soft sheen, tag satellites).
                for n in &paint_nodes {
                    let sx = cx + n.x * zoom;
                    let sy = cy + n.y * zoom;
                    let sr = visual_radius(n.r, zoom);

                    if n.is_hub {
                        let aura_r = sr + 8.0;
                        window.paint_quad(
                            fill(
                                Bounds::new(
                                    point(px(sx - aura_r), px(sy - aura_r)),
                                    size(px(aura_r * 2.0), px(aura_r * 2.0)),
                                ),
                                with_alpha(n.color, if p.dark { 0.15 } else { 0.10 } * n.alpha),
                            )
                            .corner_radii(px(aura_r)),
                        );
                        let orbit_r = sr + 5.0;
                        window.paint_quad(quad(
                            Bounds::new(
                                point(px(sx - orbit_r), px(sy - orbit_r)),
                                size(px(orbit_r * 2.0), px(orbit_r * 2.0)),
                            ),
                            px(orbit_r),
                            Hsla::transparent_black(),
                            px(0.9),
                            with_alpha(n.color, if p.dark { 0.42 } else { 0.34 } * n.alpha),
                            BorderStyle::Solid,
                        ));
                    }

                    if n.is_focused || n.is_active || n.is_matched {
                        let halo_r = sr + if n.is_focused { 6.5 } else { 5.0 };
                        let halo_alpha = if n.is_focused {
                            if p.dark { 0.36 } else { 0.24 }
                        } else if p.dark {
                            0.26
                        } else {
                            0.18
                        };
                        window.paint_quad(
                            fill(
                                Bounds::new(
                                    point(px(sx - halo_r), px(sy - halo_r)),
                                    size(px(halo_r * 2.0), px(halo_r * 2.0)),
                                ),
                                with_alpha(n.color, halo_alpha),
                            )
                            .corner_radii(px(halo_r)),
                        );
                    }

                    if n.is_tag {
                        window.paint_quad(quad(
                            Bounds::new(
                                point(px(sx - sr), px(sy - sr)),
                                size(px(sr * 2.0), px(sr * 2.0)),
                            ),
                            px(sr),
                            with_alpha(p.paper, n.alpha),
                            px(1.6),
                            with_alpha(n.color, n.alpha),
                            BorderStyle::Solid,
                        ));
                    } else {
                        window.paint_quad(quad(
                            Bounds::new(
                                point(px(sx - sr), px(sy - sr)),
                                size(px(sr * 2.0), px(sr * 2.0)),
                            ),
                            px(sr),
                            with_alpha(n.color, n.alpha),
                            px(if n.is_focused || n.is_active {
                                1.5
                            } else {
                                1.0
                            }),
                            with_alpha(p.paper, if n.is_focused { 0.95 } else { 0.72 * n.alpha }),
                            BorderStyle::Solid,
                        ));
                        if sr >= 5.5 {
                            let spec_r = (sr * 0.28).clamp(1.4, 3.6);
                            let spec_x = sx - sr * 0.32;
                            let spec_y = sy - sr * 0.32;
                            window.paint_quad(
                                fill(
                                    Bounds::new(
                                        point(px(spec_x - spec_r), px(spec_y - spec_r)),
                                        size(px(spec_r * 2.0), px(spec_r * 2.0)),
                                    ),
                                    with_alpha(
                                        0xFFFFFF,
                                        if p.dark { 0.26 } else { 0.32 } * n.alpha,
                                    ),
                                )
                                .corner_radii(px(spec_r)),
                            );
                        }
                    }
                }
            },
        )
        .size_full();

        let toggle_pill = |id: &'static str, label: &'static str, active: bool| {
            div()
                .id(id)
                .h(px(28.))
                .px(px(10.))
                .rounded(px(8.))
                .cursor_pointer()
                .flex()
                .items_center()
                .text_xs()
                .bg(if active {
                    with_alpha(p.accent, if p.dark { 0.22 } else { 0.13 })
                } else {
                    Hsla::transparent_black()
                })
                .text_color(if active { rgb(p.accent) } else { rgb(fp.muted) })
                .hover(move |s| {
                    s.bg(if active {
                        with_alpha(p.accent, if p.dark { 0.28 } else { 0.18 })
                    } else {
                        rgb(fp.hover).into()
                    })
                    .text_color(if active {
                        rgb(p.accent)
                    } else {
                        rgb(fp.ink)
                    })
                })
                .child(label)
        };

        let has_active_file = self.active_path.is_some();
        let has_folder = self.folder_root.is_some();
        let show_empty = !has_folder || self.loading || self.graph.note_count() == 0;
        let cursor_style = if matches!(self.drag, Some(DragMode::Pan { .. })) {
            CursorStyle::ClosedHand
        } else if self.hovered.is_some() {
            CursorStyle::PointingHand
        } else {
            CursorStyle::OpenHand
        };

        let interactive_stage = div()
            .id("graph-view-stage")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .bg(rgb(p.paper))
            .cursor(cursor_style)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, ev: &MouseDownEvent, _, cx| {
                    let bounds = s.canvas_bounds.get();
                    if let Some(node_id) = s.hit_test(ev.position, bounds, &mask_down) {
                        s.graph.nodes[node_id].pinned = true;
                        s.drag = Some(DragMode::Node {
                            node_id,
                            start_mouse: ev.position,
                            moved: false,
                        });
                        s.hovered = Some(node_id);
                        s.ensure_animating(cx);
                    } else if ev.click_count >= 2 {
                        s.animate_fit_to_view(cx);
                    } else {
                        s.target_camera = None;
                        s.user_moved_camera = true;
                        s.drag = Some(DragMode::Pan {
                            start_mouse: ev.position,
                            start_pan: s.pan,
                        });
                    }
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |s, ev: &MouseMoveEvent, _, cx| {
                let bounds = s.canvas_bounds.get();
                match s.drag {
                    Some(DragMode::Pan {
                        start_mouse,
                        start_pan,
                    }) => {
                        let dx = f32::from(ev.position.x - start_mouse.x);
                        let dy = f32::from(ev.position.y - start_mouse.y);
                        let raw_pan = (start_pan.0 + dx, start_pan.1 + dy);
                        s.pan = s.clamp_pan(raw_pan, s.zoom);
                        cx.notify();
                    }
                    Some(DragMode::Node {
                        node_id,
                        start_mouse,
                        moved,
                    }) => {
                        let (wx, wy) = s.screen_to_world(ev.position, bounds);
                        if let Some(node) = s.graph.nodes.get_mut(node_id) {
                            node.x = wx;
                            node.y = wy;
                            node.vx = 0.0;
                            node.vy = 0.0;
                        }
                        let dx = f32::from(ev.position.x - start_mouse.x);
                        let dy = f32::from(ev.position.y - start_mouse.y);
                        if !moved && (dx * dx + dy * dy) > 25.0 {
                            s.drag = Some(DragMode::Node {
                                node_id,
                                start_mouse,
                                moved: true,
                            });
                        }
                        s.ensure_animating(cx);
                        cx.notify();
                    }
                    None => {
                        let hit = s.hit_test(ev.position, bounds, &mask_move);
                        if hit != s.hovered {
                            s.hovered = hit;
                            if hit.is_some() {
                                s.ensure_animating(cx);
                            }
                            cx.notify();
                        }
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, _ev: &MouseUpEvent, _, cx| {
                    if let Some(DragMode::Node { node_id, moved, .. }) = s.drag.take() {
                        if let Some(node) = s.graph.nodes.get_mut(node_id) {
                            node.pinned = false;
                        }
                        if !moved
                            && let Some(node) = s.graph.nodes.get(node_id)
                            && let Some(path) = node.note_path().map(Path::to_path_buf)
                        {
                            cx.emit(GraphEvent::OpenFile(path));
                        }
                        s.ensure_animating(cx);
                        cx.notify();
                    } else if s.drag.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_scroll(cx.listener(|s, ev: &ScrollEvent, _, cx| {
                let bounds = s.canvas_bounds.get();
                let dy = f32::from(ev.delta.pixel_delta(px(28.)).y);
                if dy.abs() < 0.01 {
                    return;
                }
                // Proportional zoom step: crisp ~15% per mouse-wheel notch and
                // silky micro-scaling on macOS high-frequency trackpads.
                let step = (dy / 84.0).clamp(-1.0, 1.0);
                let factor = 1.16_f32.powf(step);
                let (min_z, max_z) = s.zoom_bounds();
                let old_zoom = s.zoom;
                let new_zoom = (old_zoom * factor).clamp(min_z, max_z);
                if (new_zoom - old_zoom).abs() > 0.0001 {
                    let center_x = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                    let center_y = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                    let mx = f32::from(ev.position.x) - center_x;
                    let my = f32::from(ev.position.y) - center_y;
                    let ratio = new_zoom / old_zoom;
                    s.target_camera = None;
                    s.user_moved_camera = true;
                    let raw_pan = (mx - (mx - s.pan.0) * ratio, my - (my - s.pan.1) * ratio);
                    s.pan = s.clamp_pan(raw_pan, new_zoom);
                    s.zoom = new_zoom;
                    cx.notify();
                }
                cx.stop_propagation();
            }))
            .child(graph_canvas)
            .children(label_items.into_iter().map(|(lx, ly, text, alpha, bold)| {
                div()
                    .absolute()
                    .left(px(lx - label_box_w * 0.5))
                    .top(px(ly))
                    .w(px(label_box_w))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .max_w(px(label_box_w))
                            .truncate()
                            .text_size(px(if bold { 12.0 } else { 11.0 }))
                            .text_color(with_alpha(p.ink, alpha))
                            .child(text),
                    )
            }))
            .when(show_empty, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .px(px(24.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(10.))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .text_sm()
                                .text_color(rgb(p.ink))
                                .child(if !has_folder {
                                    t.graph_need_folder
                                } else if self.loading {
                                    t.graph_loading
                                } else {
                                    t.graph_empty_title
                                }),
                        )
                        .when(has_folder && !self.loading, |col| {
                            col.child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(p.muted))
                                    .child(t.graph_empty_hint),
                            )
                        })
                        .when(!has_folder, |col| {
                            col.child(
                                div().mt(px(4.)).child(
                                    crate::desktop::ui::UiButton::new(
                                        "graph-empty-open-folder",
                                        t.prompt_open_folder,
                                        p,
                                    )
                                    .tone(crate::desktop::ui::ButtonTone::Primary)
                                    .on_click(cx.listener(
                                        |_, _, _, cx| {
                                            cx.emit(GraphEvent::OpenFolder);
                                        },
                                    )),
                                ),
                            )
                        }),
                )
            })
            .when_some(
                hovered_info,
                |d, (title, folder, in_deg, out_deg, action_hint)| {
                    d.child(
                        div()
                            .absolute()
                            .bottom(px(12.))
                            .left(px(12.))
                            .max_w(px(hover_card_max_w))
                            .px(px(11.))
                            .py(px(8.))
                            .rounded(px(10.))
                            .bg(rgb(fp.paper))
                            .border_1()
                            .border_color(rgb(fp.edge))
                            .shadow_md()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(fp.ink))
                                    .child(title),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_xs()
                                            .text_color(rgb(fp.muted))
                                            .child(format!("{folder} · ←{in_deg} →{out_deg}")),
                                    )
                                    .when_some(action_hint, |row, hint| {
                                        row.child(
                                            div()
                                                .flex_shrink_0()
                                                .text_xs()
                                                .text_color(rgb(p.accent))
                                                .child(hint),
                                        )
                                    }),
                            ),
                    )
                },
            )
            .when(!show_empty, |d| {
                let (fit_z, _) = self.compute_fit_camera();
                let min_z = (fit_z * 0.58).clamp(MIN_ZOOM, 0.72);
                let max_z = (fit_z * 2.5).clamp(1.75, MAX_ZOOM);
                let pct = ((self.zoom / fit_z.max(0.05)) * 100.0)
                    .round()
                    .clamp(10.0, 999.0) as u32;
                let can_zoom_out = self.zoom > min_z + 0.005;
                let can_zoom_in = self.zoom < max_z - 0.005;
                let has_legend = self.expanded && self.graph.group_names.len() > 1;
                d.child(
                    div()
                        .absolute()
                        .bottom(px(if has_legend { 48. } else { 12. }))
                        .right(px(12.))
                        .h(px(28.))
                        .px(px(4.))
                        .rounded(px(9.))
                        .bg(rgb(fp.paper))
                        .border_1()
                        .border_color(rgb(fp.edge))
                        .shadow_sm()
                        .flex()
                        .items_center()
                        .gap(px(2.))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .id("graph-zoom-out")
                                .size(px(22.))
                                .rounded(px(6.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_xs()
                                .text_color(if can_zoom_out {
                                    with_alpha(fp.ink, 1.0)
                                } else {
                                    with_alpha(fp.muted, 0.45)
                                })
                                .when(can_zoom_out, |btn| {
                                    btn.cursor_pointer()
                                        .hover(move |s| s.bg(rgb(fp.hover)))
                                        .on_click(cx.listener(|s, _, _, cx| {
                                            s.zoom_by_step(1.0 / 1.22, cx);
                                        }))
                                })
                                .child("−"),
                        )
                        .child(
                            div()
                                .id("graph-zoom-reset")
                                .h(px(22.))
                                .px(px(6.))
                                .rounded(px(6.))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_xs()
                                .text_color(rgb(fp.muted))
                                .hover(move |s| s.bg(rgb(fp.hover)).text_color(rgb(fp.ink)))
                                .on_click(cx.listener(|s, _, _, cx| {
                                    s.animate_fit_to_view(cx);
                                    cx.notify();
                                }))
                                .child(format!("{pct}%")),
                        )
                        .child(
                            div()
                                .id("graph-zoom-in")
                                .size(px(22.))
                                .rounded(px(6.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_xs()
                                .text_color(if can_zoom_in {
                                    with_alpha(fp.ink, 1.0)
                                } else {
                                    with_alpha(fp.muted, 0.45)
                                })
                                .when(can_zoom_in, |btn| {
                                    btn.cursor_pointer()
                                        .hover(move |s| s.bg(rgb(fp.hover)))
                                        .on_click(cx.listener(|s, _, _, cx| {
                                            s.zoom_by_step(1.22, cx);
                                        }))
                                })
                                .child("+"),
                        ),
                )
            })
            .when(self.expanded && self.graph.group_names.len() > 1, |d| {
                let legend_items: Vec<(String, u32)> = self
                    .graph
                    .group_names
                    .iter()
                    .enumerate()
                    .take(6)
                    .map(|(idx, name)| {
                        let display = if name.is_empty() {
                            t.graph_root_folder.to_owned()
                        } else {
                            name.clone()
                        };
                        (display, group_node_color(p, idx, false))
                    })
                    .collect();
                d.child(
                    div()
                        .absolute()
                        .bottom(px(12.))
                        .right(px(12.))
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(10.))
                        .bg(rgb(fp.paper))
                        .border_1()
                        .border_color(rgb(fp.edge))
                        .shadow_sm()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .children(legend_items.into_iter().map(|(label, color)| {
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .child(div().size(px(7.)).rounded(px(4.)).bg(rgb(color)))
                                .child(div().text_xs().text_color(rgb(fp.muted)).child(label))
                        })),
                )
            });

        div()
            .id("graph-view-root")
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(p.paper))
            // Row 1: Clean drawer header with Graph title + folder badge + Expand/Dock + Close
            .child(
                div()
                    .h(px(40.))
                    .px(px(12.))
                    .flex_shrink_0()
                    .bg(rgb(p.rail))
                    .border_b_1()
                    .border_color(rgb(p.edge))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .child({
                        let folder_name = self
                            .folder_root
                            .as_ref()
                            .and_then(|r| r.file_name())
                            .map(|n| n.to_string_lossy().into_owned());
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .min_w_0()
                            .child(
                                div()
                                    .size(px(22.))
                                    .rounded(px(6.))
                                    .bg(with_alpha(p.accent, if p.dark { 0.20 } else { 0.12 }))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(rgb(p.accent))
                                    .child(icon("graph").with_size(px(13.))),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.ink))
                                    .flex_shrink_0()
                                    .child(t.graph_title),
                            )
                            .when_some(folder_name, |row, name| {
                                row.child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_xs()
                                        .text_color(rgb(p.muted))
                                        .child(format!("· {name}")),
                                )
                            })
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .when(!compact_viewport, |row| {
                                row.child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(p.muted))
                                        .px(px(4.))
                                        .child(format!("{visible_notes} · {visible_edges}")),
                                )
                            })
                            .child(
                                toggle_pill(
                                    "graph-expand-btn",
                                    if self.expanded {
                                        t.graph_dock
                                    } else {
                                        t.graph_expand
                                    },
                                    false,
                                )
                                .h(px(26.))
                                .px(px(8.))
                                .on_click(cx.listener(
                                    |_, _, _, cx| {
                                        cx.emit(GraphEvent::ToggleExpand);
                                    },
                                )),
                            )
                            .child(
                                div()
                                    .id("graph-close-btn")
                                    .size(px(26.))
                                    .rounded(px(7.))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(rgb(p.muted))
                                    .hover(move |s| s.bg(rgb(p.hover)).text_color(rgb(p.ink)))
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(GraphEvent::Close);
                                    }))
                                    .child(icon("close").with_size(px(13.5))),
                            ),
                    ),
            )
            // Row 2: Search & filter bar using MarkVerse's standard UiTextField
            .child(
                div()
                    .px(px(12.))
                    .py(px(8.))
                    .flex_shrink_0()
                    .bg(rgb(p.paper))
                    .border_b_1()
                    .border_color(with_alpha(p.edge, 0.55))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(8.))
                    .gap_y(px(6.))
                    .child(
                        div().flex_1().min_w(px(150.)).child(
                            crate::desktop::ui::UiTextField::new(
                                "graph-search-field",
                                &self.search_input,
                                p,
                            )
                            .icon("search")
                            .height(32.)
                            .clearable()
                            .recessed(),
                        ),
                    )
                    .when(has_active_file, |bar| {
                        bar.child(
                            toggle_pill(
                                "graph-toggle-local",
                                if self.local_mode {
                                    t.graph_scope_local
                                } else {
                                    t.graph_scope_global
                                },
                                self.local_mode,
                            )
                            .h(px(30.))
                            .px(px(10.))
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.local_mode = !s.local_mode;
                                s.animate_fit_to_view(cx);
                                cx.notify();
                            })),
                        )
                    })
                    .child(
                        toggle_pill("graph-toggle-tags", t.graph_show_tags, self.show_tags)
                            .h(px(30.))
                            .px(px(10.))
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.show_tags = !s.show_tags;
                                s.energy = 8.0;
                                s.ensure_animating(cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        toggle_pill(
                            "graph-toggle-orphans",
                            t.graph_show_orphans,
                            self.show_orphans,
                        )
                        .h(px(30.))
                        .px(px(10.))
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.show_orphans = !s.show_orphans;
                            s.animate_fit_to_view(cx);
                            cx.notify();
                        })),
                    )
                    .child(
                        toggle_pill("graph-fit-btn", t.graph_fit_view, false)
                            .h(px(30.))
                            .px(px(10.))
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.animate_fit_to_view(cx);
                                cx.notify();
                            })),
                    ),
            )
            // Row 3: Interactive constellation canvas
            .child(interactive_stage)
    }
}
