//! Pure-Rust Mermaid source preprocessing, DAG layout polishing, and SVG refinement.
//! Shared between the GPUI desktop client and the macOS Quick Look extension so
//! both render identical Mermaid diagrams without depending on GPUI.

use mermaid_rs_renderer::{DiagramKind, Direction, Layout, NodeLayout, NodeShape};
use std::collections::HashMap;

/// Preprocess Mermaid source before `parse_mermaid_strict`:
/// 1. Strip outer double quotes on pipe edge labels (`|"是"|` -> `|是|`) since
///    `mermaid-rs-renderer` otherwise renders literal quote characters.
/// 2. Auto-wrap long single-line diamond labels (`F{"内网能查到本人在有效期内的记录"}`)
///    with `<br/>` so decision diamonds stay compact and well-proportioned.
pub fn preprocess_mermaid_source(source: &str) -> String {
    fn visual_units(s: &str) -> f32 {
        s.chars()
            .map(|c| if c.is_ascii() { 0.55 } else { 1.0 })
            .sum()
    }

    fn wrap_diamond_label(inner: &str) -> String {
        if inner.contains("<br") || inner.contains('\n') || visual_units(inner) <= 9.5 {
            return inner.to_owned();
        }
        let chars: Vec<char> = inner.chars().collect();
        let total = visual_units(inner);
        let lines_needed = (total / 8.5).ceil().clamp(2.0, 3.0) as usize;
        let target_per_line = total / lines_needed as f32;
        let mut out = String::with_capacity(inner.len() + 16);
        let mut cur_units = 0.0_f32;
        let mut breaks = 0usize;
        for (i, &ch) in chars.iter().enumerate() {
            out.push(ch);
            cur_units += if ch.is_ascii() { 0.55 } else { 1.0 };
            let remaining = chars.len().saturating_sub(i + 1);
            if breaks + 1 < lines_needed && cur_units >= target_per_line && remaining >= 2 {
                out.push_str("<br/>");
                cur_units = 0.0;
                breaks += 1;
            }
        }
        out
    }

    let mut out_lines = Vec::new();
    for line in source.lines() {
        let mut s = line.to_owned();

        // 1. Strip outer quotes on `|"..."|` pipe edge labels.
        let mut rebuilt = String::with_capacity(s.len());
        let mut rest = s.as_str();
        while let Some(open) = rest.find("|\"") {
            rebuilt.push_str(&rest[..open]);
            let after_open = &rest[open + 2..];
            if let Some(close) = after_open.find("\"|") {
                let inner = &after_open[..close];
                if !inner.contains('"') && !inner.contains('|') {
                    rebuilt.push('|');
                    rebuilt.push_str(inner);
                    rebuilt.push('|');
                    rest = &after_open[close + 2..];
                    continue;
                }
            }
            rebuilt.push_str("|\"");
            rest = after_open;
        }
        rebuilt.push_str(rest);
        s = rebuilt;

        // 2. Wrap long single-line diamond labels `{"..."}` (excluding `{{...}}` hexagons).
        let mut wrapped = String::with_capacity(s.len());
        let bytes = s.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'{'
                && bytes.get(i + 1) == Some(&b'"')
                && (i == 0 || bytes[i - 1] != b'{')
            {
                let after = &s[i + 2..];
                if let Some(close) = after.find("\"}") {
                    let inner = &after[..close];
                    if !inner.contains('"') {
                        wrapped.push_str("{\"");
                        wrapped.push_str(&wrap_diamond_label(inner));
                        wrapped.push_str("\"}");
                        i += 2 + close + 2;
                        continue;
                    }
                }
            }
            let ch = s[i..].chars().next().unwrap();
            wrapped.push(ch);
            i += ch.len_utf8();
        }
        out_lines.push(wrapped);
    }
    out_lines.join("\n")
}

/// Replace awkward side-entry grid hooks, corner-stabbing back-edges, stray
/// spikes, misplaced terminal state sinks, and colliding edge labels across
/// all node-and-edge DAG diagrams (`Flowchart`, `State`, `Class`, `Er`).
pub fn polish_graph_layout(layout: &mut Layout, direction: Direction) {
    let is_td = matches!(direction, Direction::TopDown);
    let is_lr = matches!(direction, Direction::LeftRight);
    if !is_td && !is_lr {
        return;
    }

    // For State diagrams, upstream layout packs ranks and sibling states very
    // tightly (~35px gaps), causing Chinese transition labels to crowd arrows
    // and neighboring states. Expand rank spacing (>= 68px) and sibling spacing
    // (>= 76px) and push any terminal `[*]` sink cleanly below all sources.
    if layout.kind == DiagramKind::State && is_td {
        // 1. Group visible nodes into Y-ranks and ensure >= 68px vertical gap between ranks.
        let mut ids_by_y: Vec<String> = layout
            .nodes
            .iter()
            .filter(|(_, n)| !n.hidden)
            .map(|(id, _)| id.clone())
            .collect();
        ids_by_y.sort_by(|a, b| layout.nodes[a].y.total_cmp(&layout.nodes[b].y));
        let mut ranks: Vec<Vec<String>> = Vec::new();
        for id in ids_by_y {
            let y = layout.nodes[&id].y;
            if let Some(last_rank) = ranks.last_mut()
                && (y - layout.nodes[&last_rank[0]].y).abs() < 18.0
            {
                last_rank.push(id);
            } else {
                ranks.push(vec![id]);
            }
        }
        const MIN_STATE_RANK_GAP: f32 = 68.0;
        const MIN_STATE_SIBLING_GAP: f32 = 84.0;
        let mut prev_bottom: Option<f32> = None;
        for rank in &ranks {
            let rank_top = rank
                .iter()
                .map(|id| layout.nodes[id].y)
                .fold(f32::INFINITY, f32::min);
            if let Some(pb) = prev_bottom {
                let needed_top = pb + MIN_STATE_RANK_GAP;
                if rank_top < needed_top {
                    let dy = needed_top - rank_top;
                    for id in rank {
                        if let Some(n) = layout.nodes.get_mut(id) {
                            n.y += dy;
                        }
                    }
                }
            }
            // Ensure sibling nodes on the same rank have generous horizontal gap.
            if rank.len() > 1 {
                let mut row = rank.clone();
                row.sort_by(|a, b| layout.nodes[a].x.total_cmp(&layout.nodes[b].x));
                let orig_center = 0.5
                    * (layout.nodes[&row[0]].x
                        + layout.nodes[row.last().unwrap()].x
                        + layout.nodes[row.last().unwrap()].width);
                for pair in row.windows(2) {
                    let left_right = layout.nodes[&pair[0]].x + layout.nodes[&pair[0]].width;
                    let right_x = layout.nodes[&pair[1]].x;
                    if right_x < left_right + MIN_STATE_SIBLING_GAP {
                        let dx = (left_right + MIN_STATE_SIBLING_GAP) - right_x;
                        if let Some(n) = layout.nodes.get_mut(&pair[1]) {
                            n.x += dx;
                        }
                    }
                }
                let new_center = 0.5
                    * (layout.nodes[&row[0]].x
                        + layout.nodes[row.last().unwrap()].x
                        + layout.nodes[row.last().unwrap()].width);
                let recenter = orig_center - new_center;
                for id in &row {
                    if let Some(n) = layout.nodes.get_mut(id) {
                        n.x += recenter;
                    }
                }
            }
            let rank_bottom = rank
                .iter()
                .map(|id| layout.nodes[id].y + layout.nodes[id].height)
                .fold(f32::NEG_INFINITY, f32::max);
            prev_bottom = Some(rank_bottom);
        }

        // 2. Push any terminal sink node (out-degree == 0) cleanly below all incoming sources.
        let mut out_deg: HashMap<String, usize> = HashMap::new();
        let mut incoming_srcs: HashMap<String, Vec<String>> = HashMap::new();
        for edge in &layout.edges {
            if edge.from != edge.to {
                *out_deg.entry(edge.from.clone()).or_default() += 1;
                incoming_srcs
                    .entry(edge.to.clone())
                    .or_default()
                    .push(edge.from.clone());
            }
        }
        let sink_ids: Vec<String> = layout
            .nodes
            .iter()
            .filter(|(id, n)| {
                !n.hidden
                    && out_deg.get(*id).copied().unwrap_or(0) == 0
                    && incoming_srcs.get(*id).is_some_and(|v| !v.is_empty())
            })
            .map(|(id, _)| id.clone())
            .collect();
        for sink_id in sink_ids {
            let Some(srcs) = incoming_srcs.get(&sink_id) else {
                continue;
            };
            let mut max_src_bottom = f32::NEG_INFINITY;
            let mut sum_cx = 0.0_f32;
            let mut count = 0usize;
            for src_id in srcs {
                if let Some(src) = layout.nodes.get(src_id)
                    && !src.hidden
                {
                    max_src_bottom = max_src_bottom.max(src.y + src.height);
                    sum_cx += src.x + src.width * 0.5;
                    count += 1;
                }
            }
            if count > 0
                && let Some(sink) = layout.nodes.get_mut(&sink_id)
                && sink.y < max_src_bottom + MIN_STATE_RANK_GAP
            {
                sink.y = max_src_bottom + MIN_STATE_RANK_GAP;
                sink.x = (sum_cx / count as f32) - sink.width * 0.5;
            }
        }
    }

    // Compact cascading TopDown flowcharts (e.g. sequential decision chains with
    // terminal side branches) so the main spine stays centered instead of drifting
    // diagonally off the right edge.
    let mut compacted_td = false;
    if layout.kind == DiagramKind::Flowchart && is_td && layout.subgraphs.is_empty() {
        let mut out_deg: HashMap<String, usize> = HashMap::new();
        for edge in &layout.edges {
            if edge.from != edge.to {
                *out_deg.entry(edge.from.clone()).or_default() += 1;
            }
        }
        let mut ids_by_y: Vec<String> = layout
            .nodes
            .iter()
            .filter(|(_, n)| !n.hidden)
            .map(|(id, _)| id.clone())
            .collect();
        ids_by_y.sort_by(|a, b| layout.nodes[a].y.total_cmp(&layout.nodes[b].y));
        let mut ranks: Vec<Vec<String>> = Vec::new();
        for id in ids_by_y {
            let y = layout.nodes[&id].y;
            if let Some(last_rank) = ranks.last_mut()
                && (y - layout.nodes[&last_rank[0]].y).abs() < 24.0
            {
                last_rank.push(id);
            } else {
                ranks.push(vec![id]);
            }
        }

        // Only compact when every rank is narrow (<= 3 nodes) and there are multiple ranks.
        let max_rank_len = ranks.iter().map(Vec::len).max().unwrap_or(0);
        if ranks.len() >= 3 && max_rank_len <= 3 {
            const SIBLING_GAP: f32 = 56.0;
            for rank in &ranks {
                if rank.len() == 1 {
                    if let Some(n) = layout.nodes.get_mut(&rank[0]) {
                        n.x = -n.width * 0.5;
                    }
                } else if rank.len() == 2 {
                    let mut row = rank.clone();
                    row.sort_by(|a, b| layout.nodes[a].x.total_cmp(&layout.nodes[b].x));
                    let left_out = out_deg.get(&row[0]).copied().unwrap_or(0);
                    let right_out = out_deg.get(&row[1]).copied().unwrap_or(0);
                    if left_out == 0 && right_out > 0 {
                        // Left is a terminal rejection/leaf branch; keep right on the main spine.
                        let rw = layout.nodes[&row[1]].width;
                        let lw = layout.nodes[&row[0]].width;
                        if let Some(rn) = layout.nodes.get_mut(&row[1]) {
                            rn.x = -rw * 0.5;
                        }
                        if let Some(ln) = layout.nodes.get_mut(&row[0]) {
                            ln.x = -rw * 0.5 - SIBLING_GAP - lw;
                        }
                    } else if right_out == 0 && left_out > 0 {
                        // Right is a terminal leaf branch; keep left on the main spine.
                        let lw = layout.nodes[&row[0]].width;
                        if let Some(ln) = layout.nodes.get_mut(&row[0]) {
                            ln.x = -lw * 0.5;
                        }
                        if let Some(rn) = layout.nodes.get_mut(&row[1]) {
                            rn.x = lw * 0.5 + SIBLING_GAP;
                        }
                    } else {
                        // Symmetric parallel fork: center the pair around x = 0.
                        let lw = layout.nodes[&row[0]].width;
                        let rw = layout.nodes[&row[1]].width;
                        let total = lw + SIBLING_GAP + rw;
                        if let Some(ln) = layout.nodes.get_mut(&row[0]) {
                            ln.x = -total * 0.5;
                        }
                        if let Some(rn) = layout.nodes.get_mut(&row[1]) {
                            rn.x = -total * 0.5 + lw + SIBLING_GAP;
                        }
                    }
                } else {
                    let mut row = rank.clone();
                    row.sort_by(|a, b| layout.nodes[a].x.total_cmp(&layout.nodes[b].x));
                    let total: f32 = row.iter().map(|id| layout.nodes[id].width).sum::<f32>()
                        + SIBLING_GAP * (row.len().saturating_sub(1)) as f32;
                    let mut cur_x = -total * 0.5;
                    for id in &row {
                        let w = layout.nodes[id].width;
                        if let Some(n) = layout.nodes.get_mut(id) {
                            n.x = cur_x;
                        }
                        cur_x += w + SIBLING_GAP;
                    }
                }
            }

            let min_node_x = layout
                .nodes
                .values()
                .filter(|n| !n.hidden)
                .map(|n| n.x)
                .fold(f32::INFINITY, f32::min);
            if min_node_x.is_finite() {
                let offset = 28.0 - min_node_x;
                for n in layout.nodes.values_mut() {
                    if !n.hidden {
                        n.x += offset;
                    }
                }
            }
            compacted_td = true;
        }
    }

    let nodes: HashMap<String, NodeLayout> = layout
        .nodes
        .iter()
        .filter(|(_, n)| !n.hidden)
        .map(|(id, n)| (id.clone(), n.clone()))
        .collect();

    // Unwrap subgraph titles that were prematurely wrapped despite fitting comfortably
    // on one line inside their subgraph box (e.g. "Core 服务端（权威校验与持久化）").
    for sg in &mut layout.subgraphs {
        let single_line = sg.label.trim();
        if !single_line.is_empty() && !single_line.contains('\n') && sg.label_block.lines.len() > 1
        {
            let est_w: f32 = single_line
                .chars()
                .map(|c| if c.is_ascii() { 7.6 } else { 14.0 })
                .sum();
            if est_w <= (sg.width - 36.0).max(0.0) {
                sg.label_block.lines = vec![single_line.to_owned()];
                sg.label_block.width = est_w;
                sg.label_block.height = 18.0;
            }
        }
    }

    // Resolve hidden subgraph anchor nodes (created by mermaid-rs-renderer when an edge
    // targets or originates from a subgraph ID such as `SDK --> Backend`) to their
    // enclosing SubgraphLayout bounds so they get clean orthogonal Direct/SideGutter
    // routing instead of upstream's oscillating multi-bounce fallback.
    let mut subgraph_endpoints: HashMap<String, NodeLayout> = HashMap::new();
    for (id, n) in &layout.nodes {
        if !n.hidden {
            continue;
        }
        let cx = n.x + n.width * 0.5;
        let cy = n.y + n.height * 0.5;
        if let Some(sg) = layout
            .subgraphs
            .iter()
            .filter(|sg| {
                cx >= sg.x - 4.0
                    && cx <= sg.x + sg.width + 4.0
                    && cy >= sg.y - 4.0
                    && cy <= sg.y + sg.height + 4.0
            })
            .min_by(|a, b| (a.width * a.height).total_cmp(&(b.width * b.height)))
        {
            let mut box_node = n.clone();
            box_node.x = sg.x;
            box_node.y = sg.y;
            box_node.width = sg.width;
            box_node.height = sg.height;
            box_node.shape = NodeShape::Rectangle;
            subgraph_endpoints.insert(id.clone(), box_node);
        }
    }
    let endpoint =
        |id: &str| -> Option<&NodeLayout> { nodes.get(id).or_else(|| subgraph_endpoints.get(id)) };

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum RouteKind {
        Direct,
        SideGutter,
    }

    let mut incoming_direct: HashMap<String, Vec<usize>> = HashMap::new();
    let mut route_kinds = vec![RouteKind::SideGutter; layout.edges.len()];

    for (idx, edge) in layout.edges.iter().enumerate() {
        if edge.from == edge.to {
            continue;
        }
        let (Some(src), Some(dst)) = (endpoint(&edge.from), endpoint(&edge.to)) else {
            continue;
        };

        let unobstructed = if is_td {
            let from_bottom = src.y + src.height;
            let to_top = dst.y;
            if to_top < from_bottom + 10.0 {
                false
            } else {
                let min_x = (src.x + src.width * 0.5).min(dst.x + dst.width * 0.5) - 6.0;
                let max_x = (src.x + src.width * 0.5).max(dst.x + dst.width * 0.5) + 6.0;
                !nodes.values().any(|other| {
                    other.id != src.id
                        && other.id != dst.id
                        && other.y < to_top - 4.0
                        && other.y + other.height > from_bottom + 4.0
                        && other.x < max_x
                        && other.x + other.width > min_x
                })
            }
        } else {
            let from_right = src.x + src.width;
            let to_left = dst.x;
            if to_left < from_right + 10.0 {
                false
            } else {
                let min_y = (src.y + src.height * 0.5).min(dst.y + dst.height * 0.5) - 6.0;
                let max_y = (src.y + src.height * 0.5).max(dst.y + dst.height * 0.5) + 6.0;
                !nodes.values().any(|other| {
                    other.id != src.id
                        && other.id != dst.id
                        && other.x < to_left - 4.0
                        && other.x + other.width > from_right + 4.0
                        && other.y < max_y
                        && other.y + other.height > min_y
                })
            }
        };

        if unobstructed {
            route_kinds[idx] = RouteKind::Direct;
            incoming_direct
                .entry(edge.to.clone())
                .or_default()
                .push(idx);
        }
    }

    // Sort incoming direct edge indices left-to-right (TD) or top-to-bottom (LR) by source center.
    for list in incoming_direct.values_mut() {
        list.sort_by(|&a, &b| {
            let sa = nodes.get(&layout.edges[a].from);
            let sb = nodes.get(&layout.edges[b].from);
            let ca = sa
                .map(|n| {
                    if is_td {
                        n.x + n.width * 0.5
                    } else {
                        n.y + n.height * 0.5
                    }
                })
                .unwrap_or(0.0);
            let cb = sb
                .map(|n| {
                    if is_td {
                        n.x + n.width * 0.5
                    } else {
                        n.y + n.height * 0.5
                    }
                })
                .unwrap_or(0.0);
            ca.total_cmp(&cb)
        });
    }

    // Track used side-gutter lanes so multiple back-edges / skip-edges on the same
    // side never overlap each other.
    let mut left_lanes: Vec<(f32, f32, f32)> = Vec::new(); // (y_min, y_max, x)
    let mut right_lanes: Vec<(f32, f32, f32)> = Vec::new();
    let mut top_lanes: Vec<(f32, f32, f32)> = Vec::new(); // (x_min, x_max, y)
    let mut bottom_lanes: Vec<(f32, f32, f32)> = Vec::new();

    const ARROW_INSET: f32 = 4.0;
    const GUTTER_MARGIN: f32 = 24.0;
    const LANE_STEP: f32 = 18.0;

    for (idx, edge) in layout.edges.iter_mut().enumerate() {
        if edge.from == edge.to {
            continue;
        }
        let (Some(src), Some(dst)) = (endpoint(&edge.from), endpoint(&edge.to)) else {
            continue;
        };
        let dst_is_subgraph = subgraph_endpoints.contains_key(&edge.to);

        if route_kinds[idx] == RouteKind::Direct {
            let in_list = incoming_direct.get(&edge.to);
            let in_rank = in_list
                .and_then(|l| l.iter().position(|&i| i == idx))
                .unwrap_or(0);
            let in_count = in_list.map(Vec::len).unwrap_or(1);

            if is_td {
                let src_cx = src.x + src.width * 0.5;
                let src_cy = src.y + src.height * 0.5;
                let dst_cx = dst.x + dst.width * 0.5;
                let dst_offset = if in_count > 1 {
                    let spread = (dst.width * 0.35).min(24.0 * (in_count as f32 - 1.0));
                    let t = in_rank as f32 / (in_count as f32 - 1.0) - 0.5;
                    t * spread
                } else {
                    0.0
                };
                let end_x = if dst_is_subgraph
                    && in_count == 1
                    && src_cx >= dst.x + 24.0
                    && src_cx <= dst.x + dst.width - 24.0
                {
                    src_cx
                } else {
                    dst_cx + dst_offset
                };
                let end_y = dst.y - if edge.arrow_end { ARROW_INSET } else { 0.0 };

                let (start_x, start_y) =
                    if src.shape == NodeShape::Diamond && (end_x - src_cx).abs() > 14.0 {
                        let sign = (end_x - src_cx).signum();
                        let frac = 0.16_f32;
                        let sx = src_cx + sign * (src.width * 0.5) * frac;
                        let sy = src_cy + (src.height * 0.5) * (1.0 - frac);
                        (sx, sy)
                    } else {
                        (src_cx, src.y + src.height)
                    };

                if (start_x - end_x).abs() < 2.0 {
                    let x = (start_x + end_x) * 0.5;
                    edge.points = vec![(x, start_y), (x, end_y)];
                    if edge.label.is_some() {
                        // When an edge exits a subgraph downward, center the label in the
                        // clean gap below the subgraph's bottom border so the label box
                        // never covers the subgraph frame.
                        let mut gap_top = start_y;
                        for sg in &layout.subgraphs {
                            let sg_bottom = sg.y + sg.height;
                            if sg.nodes.iter().any(|n| n == &edge.from)
                                && sg_bottom > gap_top
                                && sg_bottom < end_y - 24.0
                            {
                                gap_top = sg_bottom;
                            }
                        }
                        edge.label_anchor = Some((x, (gap_top + end_y) * 0.5));
                    }
                } else {
                    let gap = (end_y - start_y).max(16.0);
                    let mid_y = start_y + (gap * 0.34).clamp(10.0, 22.0);
                    edge.points = vec![
                        (start_x, start_y),
                        (start_x, mid_y),
                        (end_x, mid_y),
                        (end_x, end_y),
                    ];
                    if edge.label.is_some() {
                        let label_y = mid_y + (end_y - mid_y) * 0.48;
                        edge.label_anchor = Some((end_x, label_y));
                    }
                }
            } else {
                let src_cx = src.x + src.width * 0.5;
                let src_cy = src.y + src.height * 0.5;
                let dst_cy = dst.y + dst.height * 0.5;
                let dst_offset = if in_count > 1 {
                    let spread = (dst.height * 0.35).min(18.0 * (in_count as f32 - 1.0));
                    let t = in_rank as f32 / (in_count as f32 - 1.0) - 0.5;
                    t * spread
                } else {
                    0.0
                };
                let end_x = dst.x - if edge.arrow_end { ARROW_INSET } else { 0.0 };
                let end_y = if dst_is_subgraph
                    && in_count == 1
                    && src_cy >= dst.y + 24.0
                    && src_cy <= dst.y + dst.height - 24.0
                {
                    src_cy
                } else {
                    dst_cy + dst_offset
                };

                let (start_x, start_y) =
                    if src.shape == NodeShape::Diamond && (end_y - src_cy).abs() > 14.0 {
                        let sign = (end_y - src_cy).signum();
                        let frac = 0.22_f32;
                        let sy = src_cy + sign * (src.height * 0.5) * frac;
                        let sx = src_cx + (src.width * 0.5) * (1.0 - frac);
                        (sx, sy)
                    } else {
                        (src.x + src.width, src_cy)
                    };

                if (start_y - end_y).abs() < 2.0 {
                    let y = (start_y + end_y) * 0.5;
                    edge.points = vec![(start_x, y), (end_x, y)];
                    if edge.label.is_some() {
                        edge.label_anchor = Some(((start_x + end_x) * 0.5, y));
                    }
                } else {
                    let gap = (end_x - start_x).max(16.0);
                    let mid_x = start_x + (gap * 0.34).clamp(10.0, 24.0);
                    edge.points = vec![
                        (start_x, start_y),
                        (mid_x, start_y),
                        (mid_x, end_y),
                        (end_x, end_y),
                    ];
                    if edge.label.is_some() {
                        let label_x = mid_x + (end_x - mid_x) * 0.50;
                        edge.label_anchor = Some((label_x, end_y));
                    }
                }
            }
            continue;
        }

        // Case B & C: Multi-rank obstacle-spanning edges and back-edges/upward edges.
        // Route cleanly from exact side midpoint to exact side midpoint along an
        // obstacle-free outer gutter lane (never corner-stabbing or leaving stubs).
        if is_td {
            let src_cy = src.y + src.height * 0.5;
            let dst_cy = dst.y + dst.height * 0.5;
            let y_min = src.y.min(dst.y) - 4.0;
            let y_max = (src.y + src.height).max(dst.y + dst.height) + 4.0;

            let mut band_min_x = src.x.min(dst.x);
            let mut band_max_x = (src.x + src.width).max(dst.x + dst.width);
            for other in nodes.values() {
                if other.y < y_max && other.y + other.height > y_min {
                    band_min_x = band_min_x.min(other.x);
                    band_max_x = band_max_x.max(other.x + other.width);
                }
            }

            let blocks_horizontal = |from_x: f32, to_x: f32, y: f32, skip_a: &str, skip_b: &str| {
                let lo = from_x.min(to_x) + 1.0;
                let hi = from_x.max(to_x) - 1.0;
                nodes.values().any(|other| {
                    other.id != skip_a
                        && other.id != skip_b
                        && y > other.y - 2.0
                        && y < other.y + other.height + 2.0
                        && other.x < hi
                        && other.x + other.width > lo
                })
            };

            let left_gx_probe = band_min_x - GUTTER_MARGIN;
            let right_gx_probe = band_max_x + GUTTER_MARGIN;
            let left_blocked = blocks_horizontal(src.x, left_gx_probe, src_cy, &src.id, &dst.id)
                || blocks_horizontal(dst.x, left_gx_probe, dst_cy, &src.id, &dst.id);
            let right_blocked =
                blocks_horizontal(src.x + src.width, right_gx_probe, src_cy, &src.id, &dst.id)
                    || blocks_horizontal(
                        dst.x + dst.width,
                        right_gx_probe,
                        dst_cy,
                        &src.id,
                        &dst.id,
                    );

            let left_dist = (src.x - band_min_x) + (dst.x - band_min_x);
            let right_dist =
                (band_max_x - (src.x + src.width)) + (band_max_x - (dst.x + dst.width));
            let go_left = match (left_blocked, right_blocked) {
                (false, true) => true,
                (true, false) => false,
                _ => left_dist <= right_dist,
            };

            let (start_x, end_x, gutter_x) = if go_left {
                let mut gx = band_min_x - GUTTER_MARGIN;
                while left_lanes.iter().any(|&(ly0, ly1, lx)| {
                    ly0 < y_max && ly1 > y_min && (lx - gx).abs() < LANE_STEP - 1.0
                }) {
                    gx -= LANE_STEP;
                }
                left_lanes.push((y_min, y_max, gx));
                (
                    src.x,
                    dst.x - if edge.arrow_end { ARROW_INSET } else { 0.0 },
                    gx,
                )
            } else {
                let mut gx = band_max_x + GUTTER_MARGIN;
                while right_lanes.iter().any(|&(ry0, ry1, rx)| {
                    ry0 < y_max && ry1 > y_min && (rx - gx).abs() < LANE_STEP - 1.0
                }) {
                    gx += LANE_STEP;
                }
                right_lanes.push((y_min, y_max, gx));
                (
                    src.x + src.width,
                    dst.x + dst.width + if edge.arrow_end { ARROW_INSET } else { 0.0 },
                    gx,
                )
            };

            let src_blocked_now = blocks_horizontal(start_x, gutter_x, src_cy, &src.id, &dst.id);
            let dst_blocked_now = blocks_horizontal(end_x, gutter_x, dst_cy, &src.id, &dst.id);
            let mut pts = Vec::with_capacity(6);
            if src_blocked_now {
                let exit_y = if dst_cy >= src_cy {
                    src.y + src.height
                } else {
                    src.y
                };
                let jog_y = if dst_cy >= src_cy {
                    exit_y + 12.0
                } else {
                    exit_y - 12.0
                };
                let sx = src.x + src.width * 0.5;
                pts.push((sx, exit_y));
                pts.push((sx, jog_y));
                pts.push((gutter_x, jog_y));
            } else {
                pts.push((start_x, src_cy));
                pts.push((gutter_x, src_cy));
            }
            if dst_blocked_now {
                let enter_y = if src_cy <= dst_cy {
                    dst.y - if edge.arrow_end { ARROW_INSET } else { 0.0 }
                } else {
                    dst.y + dst.height + if edge.arrow_end { ARROW_INSET } else { 0.0 }
                };
                let jog_y = if src_cy <= dst_cy {
                    dst.y - 14.0
                } else {
                    dst.y + dst.height + 14.0
                };
                let dx = dst.x + dst.width * 0.5;
                pts.push((gutter_x, jog_y));
                pts.push((dx, jog_y));
                pts.push((dx, enter_y));
            } else {
                pts.push((gutter_x, dst_cy));
                pts.push((end_x, dst_cy));
            }
            edge.points = pts;
            if edge.label.is_some() {
                edge.label_anchor = Some((gutter_x, (src_cy + dst_cy) * 0.5));
            }
        } else {
            let src_cx = src.x + src.width * 0.5;
            let dst_cx = dst.x + dst.width * 0.5;
            let x_min = src.x.min(dst.x) - 4.0;
            let x_max = (src.x + src.width).max(dst.x + dst.width) + 4.0;

            let mut band_min_y = src.y.min(dst.y);
            let mut band_max_y = (src.y + src.height).max(dst.y + dst.height);
            for other in nodes.values() {
                if other.x < x_max && other.x + other.width > x_min {
                    band_min_y = band_min_y.min(other.y);
                    band_max_y = band_max_y.max(other.y + other.height);
                }
            }

            let top_dist = (src.y - band_min_y) + (dst.y - band_min_y);
            let bottom_dist =
                (band_max_y - (src.y + src.height)) + (band_max_y - (dst.y + dst.height));
            let go_top = top_dist <= bottom_dist;

            let (start_y, end_y, gutter_y) = if go_top {
                let mut gy = band_min_y - GUTTER_MARGIN;
                while top_lanes.iter().any(|&(tx0, tx1, ty)| {
                    tx0 < x_max && tx1 > x_min && (ty - gy).abs() < LANE_STEP - 1.0
                }) {
                    gy -= LANE_STEP;
                }
                top_lanes.push((x_min, x_max, gy));
                (
                    src.y,
                    dst.y - if edge.arrow_end { ARROW_INSET } else { 0.0 },
                    gy,
                )
            } else {
                let mut gy = band_max_y + GUTTER_MARGIN;
                while bottom_lanes.iter().any(|&(bx0, bx1, by)| {
                    bx0 < x_max && bx1 > x_min && (by - gy).abs() < LANE_STEP - 1.0
                }) {
                    gy += LANE_STEP;
                }
                bottom_lanes.push((x_min, x_max, gy));
                (
                    src.y + src.height,
                    dst.y + dst.height + if edge.arrow_end { ARROW_INSET } else { 0.0 },
                    gy,
                )
            };

            edge.points = vec![
                (src_cx, start_y),
                (src_cx, gutter_y),
                (dst_cx, gutter_y),
                (dst_cx, end_y),
            ];
            if edge.label.is_some() {
                edge.label_anchor = Some(((src_cx + dst_cx) * 0.5, gutter_y));
            }
        }
    }

    // De-overlap any edge label boxes that collide with each other by nudging
    // horizontally (TD) or vertically (LR) so labels are never pushed behind nodes.
    let mut placed_labels: Vec<(f32, f32, f32, f32)> = Vec::new();
    for edge in &mut layout.edges {
        let (Some(label), Some((lx, ly))) = (edge.label.as_ref(), edge.label_anchor) else {
            continue;
        };
        let hw = label.width * 0.5 + 6.0;
        let hh = label.height * 0.5 + 4.0;
        let mut x = lx;
        let mut y = ly;
        for _ in 0..6 {
            let Some(&(px, py, phw, phh)) = placed_labels.iter().find(|&&(px, py, phw, phh)| {
                (x - px).abs() < hw + phw && (y - py).abs() < hh + phh
            }) else {
                break;
            };
            if is_td {
                let shift = (hw + phw) - (x - px).abs() + 4.0;
                if x >= px {
                    x += shift;
                } else {
                    x -= shift;
                }
            } else {
                let shift = (hh + phh) - (y - py).abs() + 4.0;
                if y >= py {
                    y += shift;
                } else {
                    y -= shift;
                }
            }
        }
        edge.label_anchor = Some((x, y));
        placed_labels.push((x, y, hw, hh));
    }

    // Ensure layout bounds comfortably enclose all routed gutter edges & labels.
    let mut min_x = 0.0_f32;
    let mut min_y = 0.0_f32;
    let mut max_x = if compacted_td { 0.0 } else { layout.width };
    let mut max_y = layout.height;
    for node in layout.nodes.values() {
        if !node.hidden {
            min_x = min_x.min(node.x - 16.0);
            min_y = min_y.min(node.y - 16.0);
            max_x = max_x.max(node.x + node.width + 16.0);
            max_y = max_y.max(node.y + node.height + 16.0);
        }
    }
    for edge in &layout.edges {
        for &(x, y) in &edge.points {
            min_x = min_x.min(x - 20.0);
            min_y = min_y.min(y - 16.0);
            max_x = max_x.max(x + 24.0);
            max_y = max_y.max(y + 18.0);
        }
        if let Some((lx, ly)) = edge.label_anchor {
            let half_w = edge
                .label
                .as_ref()
                .map(|l| l.width * 0.5 + 12.0)
                .unwrap_or(16.0);
            let half_h = edge
                .label
                .as_ref()
                .map(|l| l.height * 0.5 + 8.0)
                .unwrap_or(12.0);
            min_x = min_x.min(lx - half_w);
            min_y = min_y.min(ly - half_h);
            max_x = max_x.max(lx + half_w);
            max_y = max_y.max(ly + half_h);
        }
    }

    let shift_x = if min_x < 0.0 { -min_x } else { 0.0 };
    let shift_y = if min_y < 0.0 { -min_y } else { 0.0 };
    if shift_x > 0.0 || shift_y > 0.0 {
        for node in layout.nodes.values_mut() {
            node.x += shift_x;
            node.y += shift_y;
        }
        for sg in &mut layout.subgraphs {
            sg.x += shift_x;
            sg.y += shift_y;
        }
        for edge in &mut layout.edges {
            for pt in &mut edge.points {
                pt.0 += shift_x;
                pt.1 += shift_y;
            }
            if let Some(anchor) = &mut edge.label_anchor {
                anchor.0 += shift_x;
                anchor.1 += shift_y;
            }
            if let Some(anchor) = &mut edge.start_label_anchor {
                anchor.0 += shift_x;
                anchor.1 += shift_y;
            }
            if let Some(anchor) = &mut edge.end_label_anchor {
                anchor.0 += shift_x;
                anchor.1 += shift_y;
            }
        }
    }
    layout.width = if compacted_td {
        (max_x + shift_x).max(1.0)
    } else {
        (max_x + shift_x).max(layout.width + shift_x)
    };
    layout.height = (max_y + shift_y).max(layout.height + shift_y);
}

/// Refine stroke weight and arrowhead proportions so diagrams feel editorial
/// and crisp rather than heavy.
pub fn refine_mermaid_svg(svg: String) -> String {
    svg.replace("stroke-width=\"2\" ", "stroke-width=\"1.35\" ")
        .replace(
            "markerWidth=\"8\" markerHeight=\"8\"",
            "markerWidth=\"7\" markerHeight=\"7\"",
        )
        .replace(
            "markerWidth=\"12\" markerHeight=\"12\"",
            "markerWidth=\"9\" markerHeight=\"9\"",
        )
        .replace(
            "refX=\"19\" refY=\"7\" markerUnits=\"userSpaceOnUse\" markerWidth=\"20\" markerHeight=\"14\"",
            "refX=\"19\" refY=\"7\" markerUnits=\"userSpaceOnUse\" markerWidth=\"11\" markerHeight=\"8\"",
        )
        .replace("fill-opacity=\"0.95\"", "fill-opacity=\"1\"")
        .replace("fill-opacity=\"0.90\"", "fill-opacity=\"1\"")
        .replace("fill-opacity=\"0.88\"", "fill-opacity=\"1\"")
        .replace("fill-opacity=\"0.85\"", "fill-opacity=\"1\"")
        .replace("fill-opacity=\"0.7\"", "fill-opacity=\"1\"")
        .replace("stroke-opacity=\"0.45\"", "stroke-opacity=\"0\"")
        .replace("stroke-opacity=\"0.35\"", "stroke-opacity=\"0\"")
        .replace("stroke-opacity=\"0.25\"", "stroke-opacity=\"0\"")
}

#[cfg(test)]
mod tests {
    use super::*;
    use mermaid_rs_renderer::{LayoutConfig, Theme, compute_layout, parse_mermaid_strict};

    #[test]
    fn routes_edge_to_subgraph_vertically_into_top_border() {
        let src = r#"flowchart TB
    subgraph Browser["浏览器端 AI 应用工坊（设计态）"]
        MA["多 Agent 编排引擎<br/>libfx (fx-core.wasm)"]
        VFS["虚拟多文件工程<br/>files_json (App.tsx + pages/* + components/*)"]
        ESB["多文件实时打包器<br/>esbuild-wasm + Virtual FS Plugin"]
        VG["4 重确定性质检门<br/>Manifest / 语义白名单 / 安全与禁手绘SVG / 编译"]
        MA --> VFS --> VG --> ESB
    end

    subgraph Runtime["匿名源沙箱运行时（设计态 & 独立运行态复用）"]
        SB["iframe sandbox='allow-scripts'<br/>CSP: connect-src 'none'"]
        LIB["共享离线运行时<br/>React 19 + Tailwind v4 + ECharts + @eco/icons"]
        SDK["@eco/app-sdk<br/>useApp / usePoi / useDevices / useDeviceTelemetry / useDeviceHistory / invokeDeviceService"]
        SB --- LIB
        SB --- SDK
    end

    subgraph Backend["Core 服务端（权威校验与持久化）"]
        AUTH["权限 & 订阅守卫<br/>SCENE_APPS / MAX_POIS / MAX_SCENE_APPS<br/>scene:read / scene:manage / embodiment:execute"]
        SVC["PoiService & SceneAppService<br/>设备归属校验 + 静态安全复检 + 事务锁限额"]
        PG["PostgreSQL<br/>poi / poi_device / scene_app / scene_app_version"]
        OSS["平台对象存储 (OSS/MinIO)<br/>图片素材 & 二期独立托管静态包"]
        AUTH --> SVC --> PG
        SVC -. "大素材/二期发布包" .-> OSS
    end

    ESB -- "bundle_code" --> SB
    SDK -- "一期: MessageChannel 桥接<br/>二期: OpenAPI + App Token" --> Backend
"#;
        let parsed = parse_mermaid_strict(&preprocess_mermaid_source(src)).expect("parse");
        let mut layout = compute_layout(&parsed.graph, &Theme::modern(), &LayoutConfig::default());
        polish_graph_layout(&mut layout, parsed.graph.direction);

        let backend_sg = layout
            .subgraphs
            .iter()
            .find(|sg| sg.label.contains("Core 服务端"))
            .expect("Backend subgraph");
        assert_eq!(
            backend_sg.label_block.lines.len(),
            1,
            "Backend subgraph title should stay on one line when it fits"
        );

        let sdk = layout.nodes.get("SDK").expect("SDK node");
        let edge = layout
            .edges
            .iter()
            .find(|e| e.from == "SDK" && e.to == "Backend")
            .expect("SDK -> Backend edge");
        assert_eq!(
            edge.points.len(),
            2,
            "SDK -> Backend should route as a straight vertical 2-point line, got {:?}",
            edge.points
        );
        let (x0, y0) = edge.points[0];
        let (x1, y1) = edge.points[1];
        assert!(
            (x0 - x1).abs() < 1.0,
            "edge should be vertical: {:?}",
            edge.points
        );
        assert!(
            (y0 - (sdk.y + sdk.height)).abs() < 2.0,
            "edge should start at SDK bottom"
        );
        assert!(
            y1 < backend_sg.y && (backend_sg.y - y1) <= 6.0,
            "edge should enter Backend top border cleanly from above: y1={y1}, sg.y={}",
            backend_sg.y
        );
        let runtime_sg = layout
            .subgraphs
            .iter()
            .find(|sg| sg.nodes.iter().any(|n| n == "SDK"))
            .expect("Runtime subgraph");
        let anchor = edge.label_anchor.expect("label anchor");
        assert!(
            (anchor.0 - x0).abs() < 2.0
                && anchor.1 > runtime_sg.y + runtime_sg.height + 24.0
                && anchor.1 < y1 - 20.0,
            "label anchor should sit cleanly between Runtime bottom ({}) and Backend top ({}): {anchor:?}",
            runtime_sg.y + runtime_sg.height,
            y1
        );
    }
}
