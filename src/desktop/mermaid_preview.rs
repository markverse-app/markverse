//! Pure-Rust native GPUI Mermaid preview for `flowchart` / `graph` and
//! `sequenceDiagram` code blocks.
//!
//! Unsupported diagram types (e.g. `gantt`, `pie`, `erDiagram`) return `None`
//! so `prose_view.rs` cleanly keeps the standard syntax-highlighted code card.

use super::{theme::Palette, writer::Writer};
use gpui_kit::{prelude::*, *};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum MermaidDiagram {
    Flowchart {
        horizontal: bool,
        edges: Vec<FlowEdge>,
    },
    Sequence {
        actors: Vec<String>,
        messages: Vec<SeqMessage>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FlowEdge {
    pub from: String,
    pub to: String,
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SeqMessage {
    pub from: String,
    pub to: String,
    pub text: String,
    pub dashed: bool,
}

/// Parse a `flowchart` / `graph` or `sequenceDiagram` block into a renderable
/// diagram model. Returns `None` for unsupported or empty Mermaid blocks.
pub(super) fn parse_mermaid(source: &str) -> Option<MermaidDiagram> {
    let mut lines = source
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("%%"));
    let header = lines.next()?;
    let lower = header.to_ascii_lowercase();

    if lower.starts_with("flowchart") || lower.starts_with("graph") {
        let horizontal = lower.contains(" lr") || lower.contains(" rl");
        let mut labels: HashMap<String, String> = HashMap::new();
        let mut edges = Vec::new();
        for line in lines {
            if line.starts_with("subgraph")
                || line == "end"
                || line.starts_with("style ")
                || line.starts_with("classDef ")
                || line.starts_with("class ")
            {
                continue;
            }
            if let Some((lhs, edge_label, rhs)) = split_flow_edge(line) {
                let from = register_flow_node(lhs, &mut labels);
                let to = register_flow_node(rhs, &mut labels);
                if !from.is_empty() && !to.is_empty() {
                    edges.push(FlowEdge {
                        from,
                        to,
                        label: edge_label,
                    });
                }
            }
        }
        // Resolve final labels for nodes defined later.
        for edge in &mut edges {
            if let Some(l) = labels.get(&edge.from) {
                edge.from = l.clone();
            }
            if let Some(l) = labels.get(&edge.to) {
                edge.to = l.clone();
            }
        }
        return (!edges.is_empty()).then_some(MermaidDiagram::Flowchart { horizontal, edges });
    }

    if lower.starts_with("sequencediagram") {
        let mut actors: Vec<String> = Vec::new();
        let mut messages = Vec::new();
        let mut push_actor = |name: &str| {
            let clean = name.trim();
            if !clean.is_empty() && !actors.iter().any(|a| a == clean) {
                actors.push(clean.to_owned());
            }
        };
        for line in lines {
            if let Some(rest) = line
                .strip_prefix("participant ")
                .or_else(|| line.strip_prefix("actor "))
            {
                let name = rest.split(" as ").next().unwrap_or(rest).trim();
                push_actor(name);
                continue;
            }
            if let Some((from, to, text, dashed)) = parse_seq_message(line) {
                push_actor(&from);
                push_actor(&to);
                messages.push(SeqMessage {
                    from,
                    to,
                    text,
                    dashed,
                });
            }
        }
        return (!messages.is_empty()).then_some(MermaidDiagram::Sequence { actors, messages });
    }

    None
}

fn split_flow_edge(line: &str) -> Option<(&str, Option<String>, &str)> {
    const ARROWS: &[&str] = &["-->", "==>", "-.->", "---"];
    for arrow in ARROWS {
        if let Some(idx) = line.find(arrow) {
            let lhs = line[..idx].trim();
            let mut rhs = line[idx + arrow.len()..].trim();
            let mut label = None;
            if let Some(rest) = rhs.strip_prefix('|')
                && let Some(end_pipe) = rest.find('|')
            {
                let lbl = rest[..end_pipe].trim();
                if !lbl.is_empty() {
                    label = Some(lbl.to_owned());
                }
                rhs = rest[end_pipe + 1..].trim();
            }
            return Some((lhs, label, rhs));
        }
    }
    None
}

fn register_flow_node(raw: &str, labels: &mut HashMap<String, String>) -> String {
    let trimmed = raw.trim().trim_end_matches(';');
    for (open, close) in [('[', ']'), ('(', ')'), ('{', '}')] {
        if let Some(start) = trimmed.find(open)
            && let Some(end) = trimmed.rfind(close)
            && end > start
        {
            let id = trimmed[..start].trim();
            let label = trimmed[start + 1..end]
                .trim()
                .trim_matches('"')
                .trim_matches('[')
                .trim_matches(']')
                .trim_matches('(')
                .trim_matches(')')
                .replace("<br/>", " ")
                .replace("<br />", " ")
                .replace("<br>", " ");
            if !id.is_empty() && !label.is_empty() {
                labels.insert(id.to_owned(), label.clone());
                return id.to_owned();
            }
        }
    }
    trimmed.to_owned()
}

fn parse_seq_message(line: &str) -> Option<(String, String, String, bool)> {
    const ARROWS: &[(&str, bool)] = &[("-->>", true), ("->>", false), ("-->", true), ("->", false)];
    for (arrow, dashed) in ARROWS {
        if let Some(idx) = line.find(arrow) {
            let from = line[..idx].trim();
            let rest = line[idx + arrow.len()..].trim();
            let (to, msg) = rest
                .split_once(':')
                .map(|(a, b)| (a.trim(), b.trim()))
                .unwrap_or((rest, ""));
            if !from.is_empty() && !to.is_empty() {
                return Some((from.to_owned(), to.to_owned(), msg.to_owned(), *dashed));
            }
        }
    }
    None
}

/// Render a Mermaid diagram natively in GPUI if supported (`flowchart`/`graph`
/// or `sequenceDiagram`), returning `None` for unsupported types.
pub(super) fn render_mermaid_preview(
    writer: &Writer,
    source: &str,
    node_pos: usize,
    p: Palette,
    cx: &mut Context<Writer>,
) -> Option<AnyElement> {
    let diagram = parse_mermaid(source)?;
    let group_id = SharedString::from(format!("mermaid-preview-{node_pos}"));

    let inner: AnyElement = match diagram {
        MermaidDiagram::Flowchart { horizontal, edges } => {
            let mut body = div()
                .w_full()
                .flex()
                .when(horizontal, |d| d.flex_wrap().items_center().gap(px(10.)))
                .when(!horizontal, |d| d.flex_col().gap(px(8.)));
            for edge in edges {
                let node_box = |label: String| {
                    div()
                        .px(px(11.))
                        .py(px(6.))
                        .rounded(px(7.))
                        .bg(rgb(p.paper))
                        .border_1()
                        .border_color(Hsla {
                            a: 0.72,
                            ..rgb(p.edge).into()
                        })
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.ink))
                        .child(label)
                };
                let arrow_el = div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_size(px(11.5))
                    .text_color(rgb(p.muted))
                    .child("→")
                    .when_some(edge.label, |d, lbl| {
                        d.child(
                            div()
                                .px(px(6.))
                                .py(px(1.))
                                .rounded(px(4.))
                                .bg(Hsla {
                                    a: 0.16,
                                    ..rgb(p.accent).into()
                                })
                                .text_color(rgb(p.accent))
                                .text_size(px(11.))
                                .child(lbl),
                        )
                        .child("→")
                    });
                body = body.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .child(node_box(edge.from))
                        .child(arrow_el)
                        .child(node_box(edge.to)),
                );
            }
            body.into_any_element()
        }
        MermaidDiagram::Sequence { actors, messages } => {
            let mut actors_row = div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .pb(px(8.))
                .border_b_1()
                .border_color(Hsla {
                    a: 0.45,
                    ..rgb(p.edge).into()
                });
            for actor in actors {
                actors_row = actors_row.child(
                    div()
                        .px(px(10.))
                        .py(px(4.))
                        .rounded(px(6.))
                        .bg(rgb(p.paper))
                        .border_1()
                        .border_color(Hsla {
                            a: 0.72,
                            ..rgb(p.edge).into()
                        })
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(p.ink))
                        .child(actor),
                );
            }
            let mut msg_list = div().w_full().flex().flex_col().gap(px(6.)).pt(px(8.));
            for (idx, msg) in messages.into_iter().enumerate() {
                msg_list = msg_list.child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(12.5))
                        .child(
                            div()
                                .w(px(20.))
                                .flex_shrink_0()
                                .text_size(px(11.))
                                .text_color(rgb(p.muted))
                                .child(format!("{}.", idx + 1)),
                        )
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.ink))
                                .child(msg.from),
                        )
                        .child(div().text_color(rgb(p.accent)).child(if msg.dashed {
                            "⇢"
                        } else {
                            "→"
                        }))
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.ink))
                                .child(msg.to),
                        )
                        .when(!msg.text.is_empty(), |d| {
                            d.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_color(rgb(p.muted))
                                    .child(format!("：{}", msg.text)),
                            )
                        }),
                );
            }
            div()
                .w_full()
                .flex()
                .flex_col()
                .child(actors_row)
                .child(msg_list)
                .into_any_element()
        }
    };

    let selected = writer.prose.is_block_selected(node_pos);
    Some(
        div()
            .id(("mermaid-preview", node_pos))
            .group(group_id.clone())
            .relative()
            .w_full()
            .my(px(10.))
            .px(px(16.))
            .py(px(14.))
            .rounded(px(9.))
            .bg(if selected {
                p.selection_bg()
            } else {
                rgb(p.rail).into()
            })
            .border_1()
            .border_color(Hsla {
                a: 0.55,
                ..rgb(p.edge).into()
            })
            .when(!writer.read_only, |d| {
                d.cursor_pointer()
                    .hover(move |s| {
                        s.border_color(Hsla {
                            a: 0.72,
                            ..rgb(p.accent).into()
                        })
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                    .on_click(cx.listener(move |s, _, w, c| {
                        if !s.read_only && s.prose.focus_block(node_pos) {
                            s.caret_placed = true;
                            s.changed(w, c);
                            s.focus(w, c);
                        }
                    }))
            })
            .child(inner)
            .when(!writer.read_only, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(px(-9.))
                        .right(px(10.))
                        .px(px(7.))
                        .py(px(1.5))
                        .rounded(px(5.))
                        .bg(rgb(p.paper))
                        .border_1()
                        .border_color(Hsla {
                            a: 0.72,
                            ..rgb(p.edge).into()
                        })
                        .shadow_xs()
                        .text_size(px(10.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.muted))
                        .opacity(0.)
                        .group_hover(group_id, |s| s.opacity(1.))
                        .child(crate::i18n::current().mermaid_click_edit),
                )
            })
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::{MermaidDiagram, parse_mermaid};

    #[test]
    fn parses_flowchart_and_sequence_diagrams_and_skips_unsupported() {
        let flow = parse_mermaid("flowchart LR\n  A[写作] -->|导出| B[HTML]\n  B --> C[PDF]\n")
            .expect("flowchart");
        let MermaidDiagram::Flowchart { horizontal, edges } = flow else {
            panic!("expected flowchart");
        };
        assert!(horizontal);
        assert_eq!(edges.len(), 2);
        assert_eq!(edges[0].from, "写作");
        assert_eq!(edges[0].label.as_deref(), Some("导出"));
        assert_eq!(edges[0].to, "HTML");

        let seq = parse_mermaid("sequenceDiagram\n  User->>App: Ctrl+S\n  App-->>User: 已保存\n")
            .expect("sequence");
        let MermaidDiagram::Sequence { actors, messages } = seq else {
            panic!("expected sequence");
        };
        assert_eq!(actors, vec!["User", "App"]);
        assert_eq!(messages.len(), 2);
        assert!(messages[1].dashed);

        assert!(parse_mermaid("pie\n  \"Rust\" : 100\n").is_none());
    }
}
