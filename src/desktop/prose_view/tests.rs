use super::canvas::should_virtual_reveal_jump;
use super::layout::ProseLayout;
use super::preview::compute_table_col_shares;
use gpui_kit::*;

#[::core::prelude::v1::test]
fn table_col_shares_balance_short_and_long_columns_and_keep_empty_tables_even() {
    let empty = crate::prose_engine::ProseEngine::from_markdown(
        "|   |   |   |\n| --- | --- | --- |\n|   |   |   |\n",
    );
    let shares = compute_table_col_shares(empty.doc().child(0));
    assert_eq!(shares.len(), 3);
    assert!((shares.iter().sum::<f32>() - 1.0).abs() < 1e-4);
    assert!((shares[0] - shares[1]).abs() < 1e-4);
    assert!((shares[1] - shares[2]).abs() < 1e-4);

    let api = crate::prose_engine::ProseEngine::from_markdown(
        "| 参数 | 类型 | 必填 | 说明 |\n| --- | --- | --- | --- |\n| deviceId | string | 是 | 平台设备唯一标识，作为连接 MQTT 服务时的 clientId 与 username 使用 |\n",
    );
    let shares = compute_table_col_shares(api.doc().child(0));
    assert_eq!(shares.len(), 4);
    assert!((shares.iter().sum::<f32>() - 1.0).abs() < 1e-4);
    assert!(
        shares[3] > shares[2] * 3.0,
        "description column should be substantially wider than short column: {shares:?}"
    );
    assert!(
        shares[2] >= 0.10,
        "short column must retain a readable minimum share: {shares:?}"
    );
}

#[::core::prelude::v1::test]
fn prose_layout_table_at_distinguishes_table_interior_from_side_margins() {
    let mut layout = ProseLayout::default();
    layout.push_table_bounds(
        12,
        Bounds::new(point(px(200.), px(100.)), size(px(600.), px(140.))),
    );
    // Clicks in the blank left/right margin on the same horizontal row must NOT hit the table.
    assert_eq!(layout.table_at(point(px(80.), px(160.))), None);
    assert_eq!(layout.table_at(point(px(860.), px(160.))), None);
    // Clicks above/below the table box must NOT hit the table.
    assert_eq!(layout.table_at(point(px(400.), px(90.))), None);
    assert_eq!(layout.table_at(point(px(400.), px(250.))), None);
    // Click inside the table box hits the table.
    assert_eq!(layout.table_at(point(px(210.), px(160.))), Some(12));
    assert_eq!(layout.table_at(point(px(790.), px(230.))), Some(12));
}

#[::core::prelude::v1::test]
fn reconcile_measured_heights_preserves_untouched_blocks_on_insert_and_delete() {
    let mut prose = crate::prose_engine::ProseEngine::from_markdown(
        &(0..20)
            .map(|i| format!("Paragraph {i}"))
            .collect::<Vec<_>>()
            .join("\n\n"),
    );
    let mut layout = ProseLayout::default();
    let metrics = (16.0_f32, 720.0_f32);
    let doc0 = prose.doc().clone();
    assert_eq!(doc0.child_count(), 20);
    layout.reconcile_measured_heights(metrics, &doc0);
    for (i, h) in layout.measured_heights.iter_mut().enumerate() {
        *h = 40.0 + (i % 10) as f32 * 8.0;
    }
    let before_5 = layout.measured_heights[4];
    let after_5 = layout.measured_heights[6];

    // Paste 3 paragraphs at block 5: prefix (0..5) and suffix (6..20) stay aligned via Node::ptr_eq.
    let mut pos = 0usize;
    for i in 0..5 {
        pos += doc0.child(i).node_size();
    }
    let end_of_5 = pos + doc0.child(5).node_size() - 1;
    prose.set_text_selection(end_of_5, end_of_5);
    assert!(prose.paste_text("Inserted A\n\nInserted B\n\nInserted C"));

    let doc1 = prose.doc().clone();
    let added = doc1.child_count() - 20;
    assert!(added >= 2, "expected multi-block paste, added={added}");
    layout.reconcile_measured_heights(metrics, &doc1);
    assert_eq!(layout.measured_heights.len(), doc1.child_count());
    assert_eq!(layout.measured_heights[4], before_5);
    assert_eq!(layout.measured_heights[6 + added], after_5);

    // Undo restores exact prior alignment.
    assert!(prose.undo());
    let doc2 = prose.doc().clone();
    layout.reconcile_measured_heights(metrics, &doc2);
    assert_eq!(layout.measured_heights.len(), 20);
    assert_eq!(layout.measured_heights[4], before_5);
    assert_eq!(layout.measured_heights[6], after_5);

    // Changing font size or column width triggers a full reset.
    layout.reconcile_measured_heights((18.0, 720.0), &doc2);
    assert!(layout.measured_heights.iter().all(|&h| h == 0.0));
}

#[::core::prelude::v1::test]
fn virtual_reveal_does_not_yank_scroll_to_top_of_tall_table() {
    // Tall table spanning y = 3000..6500 (height 3500px), user scrolled to y = 5500
    // inside a 900px viewport with 1200px overscan: the table intersects the viewport,
    // so reveal must NOT jump scroll_y back up to block_top (3000).
    assert!(!should_virtual_reveal_jump(
        3000.0, 3500.0, 5500.0, 900.0, 1200.0
    ));
    // Completely above the active reveal band -> should jump.
    assert!(should_virtual_reveal_jump(
        500.0, 400.0, 5500.0, 900.0, 1200.0
    ));
    // Completely below the active reveal band -> should jump.
    assert!(should_virtual_reveal_jump(
        8000.0, 600.0, 5500.0, 900.0, 1200.0
    ));
}

#[::core::prelude::v1::test]
fn table_cell_hit_stays_in_short_column_padding_instead_of_jumping_to_tall_neighbor() {
    let mut layout = ProseLayout::default();
    // Grid table at pos 10 spanning x = 100..700, row 0 y = 100..250 (150px tall).
    layout.push_table_bounds(
        10,
        Bounds::new(point(px(100.), px(100.)), size(px(600.), px(150.))),
    );
    layout.push_table_row_bounds(
        10,
        0,
        Bounds::new(point(px(100.), px(100.)), size(px(600.), px(150.))),
    );
    layout.push_table_col_bounds(
        10,
        0,
        Bounds::new(point(px(100.), px(100.)), size(px(200.), px(150.))),
    );
    layout.push_table_col_bounds(
        10,
        1,
        Bounds::new(point(px(300.), px(100.)), size(px(400.), px(150.))),
    );
    // Col 0 has a 1-line block at top (y = 106..132); Col 1 has a tall block (y = 106..244).
    layout.push(super::layout::TextBlockLayout {
        content_start: 14,
        content_end: 18,
        text: "col0".into(),
        lines: Vec::new(),
        bounds: Bounds::new(point(px(111.), px(106.)), size(px(178.), px(26.))),
        font_size: px(16.),
        line_height: px(26.),
    });
    layout.push(super::layout::TextBlockLayout {
        content_start: 22,
        content_end: 30,
        text: "col1long".into(),
        lines: Vec::new(),
        bounds: Bounds::new(point(px(311.), px(106.)), size(px(378.), px(138.))),
        font_size: px(16.),
        line_height: px(26.),
    });
    // Clicking in the empty bottom half of col 0 (x = 180, y = 220) must resolve
    // to block 0 inside col 0's cell box, NOT jump horizontally to taller col 1!
    let cell = layout
        .table_cell_bounds_at(point(px(180.), px(220.)))
        .expect("expected col 0 cell bounds");
    assert_eq!(cell.left(), px(100.));
    assert_eq!(cell.right(), px(300.));
    assert_eq!(
        layout.best_block_index_at(point(px(180.), px(220.))),
        Some(0)
    );
    // Clicking the left inner padding or body of col 1 resolves to block 1.
    assert_eq!(
        layout.best_block_index_at(point(px(305.), px(220.))),
        Some(1)
    );
    assert_eq!(
        layout.best_block_index_at(point(px(500.), px(220.))),
        Some(1)
    );
}

#[::core::prelude::v1::test]
fn move_vertical_crosses_very_tall_table_row_into_same_column_below() {
    use super::layout::{ShapedSegment, TextBlockLayout};
    use std::rc::Rc;

    let mut layout = ProseLayout::default();
    // 2-row grid table: row 0 is 350px tall (y = 100..450), row 1 is y = 450..500.
    layout.push_table_bounds(
        10,
        Bounds::new(point(px(100.), px(100.)), size(px(600.), px(400.))),
    );
    layout.push_table_row_bounds(
        10,
        0,
        Bounds::new(point(px(100.), px(100.)), size(px(600.), px(350.))),
    );
    layout.push_table_row_bounds(
        10,
        1,
        Bounds::new(point(px(100.), px(450.)), size(px(600.), px(50.))),
    );
    layout.push_table_col_bounds(
        10,
        0,
        Bounds::new(point(px(100.), px(100.)), size(px(200.), px(350.))),
    );
    layout.push_table_col_bounds(
        10,
        1,
        Bounds::new(point(px(300.), px(100.)), size(px(400.), px(350.))),
    );
    let make_cell = |start: usize, origin: Point<Pixels>, sz: Size<Pixels>| TextBlockLayout {
        content_start: start,
        content_end: start,
        text: String::new(),
        lines: vec![ShapedSegment {
            byte_range: 0..0,
            u16_range: 0..0,
            pills: Vec::new(),
            shape: Rc::new(WrappedLine::default()),
            origin,
            height: sz.height,
        }],
        bounds: Bounds::new(origin, sz),
        font_size: px(16.),
        line_height: px(26.),
    };
    // Row 0 Col 0 (1 line at top) & Col 1 (338px tall neighbor).
    layout.push(make_cell(
        14,
        point(px(111.), px(106.)),
        size(px(178.), px(26.)),
    ));
    layout.push(make_cell(
        20,
        point(px(311.), px(106.)),
        size(px(378.), px(338.)),
    ));
    // Row 1 Col 0 & Col 1.
    layout.push(make_cell(
        30,
        point(px(111.), px(456.)),
        size(px(178.), px(26.)),
    ));
    layout.push(make_cell(
        36,
        point(px(311.), px(456.)),
        size(px(378.), px(26.)),
    ));

    // Pressing Down from Row 0 Col 0 (pos 14) must step past the 350px tall row and
    // land cleanly in Row 1 Col 0 (pos 30), NOT get stuck and NOT jump sideways to Col 1!
    let down = layout.move_vertical(14, true, true, px(120.));
    assert_eq!(down.map(|(p, _)| p), Some(30));
    // Pressing Up from Row 1 Col 0 (pos 30) must land back in Row 0 Col 0 (pos 14).
    let up = layout.move_vertical(30, true, false, px(120.));
    assert_eq!(up.map(|(p, _)| p), Some(14));

    // EOF tall-last-row guard: if a tall row is the last block in the document (no block
    // below it), pressing Down in its short column must return None instead of bouncing
    // back upward into the taller sibling column in the same row.
    let mut eof_layout = ProseLayout::default();
    eof_layout.push_table_bounds(
        10,
        Bounds::new(point(px(100.), px(100.)), size(px(600.), px(350.))),
    );
    eof_layout.push_table_row_bounds(
        10,
        0,
        Bounds::new(point(px(100.), px(100.)), size(px(600.), px(350.))),
    );
    eof_layout.push_table_col_bounds(
        10,
        0,
        Bounds::new(point(px(100.), px(100.)), size(px(200.), px(350.))),
    );
    eof_layout.push_table_col_bounds(
        10,
        1,
        Bounds::new(point(px(300.), px(100.)), size(px(400.), px(350.))),
    );
    // Col 0 has 1 line at top (y = 106..132); Col 1 has a lower line at y = 418..444.
    eof_layout.push(make_cell(
        14,
        point(px(111.), px(106.)),
        size(px(178.), px(26.)),
    ));
    eof_layout.push(make_cell(
        20,
        point(px(311.), px(418.)),
        size(px(378.), px(26.)),
    ));
    assert_eq!(eof_layout.move_vertical(14, true, true, px(120.)), None);
}
