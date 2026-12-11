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
    let mut layout = ProseLayout::default();
    let metrics = (16.0_f32, 720.0_f32);
    layout.reconcile_measured_heights(metrics, 1000, 0);
    for (i, h) in layout.measured_heights.iter_mut().enumerate() {
        *h = 40.0 + (i % 10) as f32 * 8.0;
    }
    let before_500 = layout.measured_heights[499];
    let after_500 = layout.measured_heights[500];

    // Inserting 2 blocks at block 500 preserves all measured heights before and after.
    layout.reconcile_measured_heights(metrics, 1002, 500);
    assert_eq!(layout.measured_heights.len(), 1002);
    assert_eq!(layout.measured_heights[499], before_500);
    assert_eq!(layout.measured_heights[500], 0.0);
    assert_eq!(layout.measured_heights[501], 0.0);
    assert_eq!(layout.measured_heights[502], after_500);

    // Deleting those 2 blocks restores exact prior alignment.
    layout.reconcile_measured_heights(metrics, 1000, 500);
    assert_eq!(layout.measured_heights.len(), 1000);
    assert_eq!(layout.measured_heights[499], before_500);
    assert_eq!(layout.measured_heights[500], after_500);

    // Changing font size or column width triggers a full reset.
    layout.reconcile_measured_heights((18.0, 720.0), 1000, 500);
    assert!(layout.measured_heights.iter().all(|&h| h == 0.0));
}
