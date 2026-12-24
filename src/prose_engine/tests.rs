use super::*;
use crate::rich_editor::tables::CellSelection;

#[test]
fn markdown_roundtrip_preserves_tables_tasks_code_and_headings() {
    let src = "# MarkVerse\n\n**bold** and `code`\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n\n- [x] done\n- [ ] todo\n\n```rust\nlet x = 1;\n```\n";
    let mut engine = ProseEngine::from_markdown(src);
    assert_eq!(engine.headings().len(), 1);
    assert_eq!(engine.headings()[0].2, "MarkVerse");
    let md = engine.to_markdown();
    assert!(md.contains("# MarkVerse"));
    assert!(md.contains("**bold**"));
    assert!(md.contains("| A | B |"));
    assert!(md.contains("let x = 1;"));
}

#[test]
fn input_rules_convert_heading_and_bold_and_undo() {
    let mut engine = ProseEngine::from_markdown("");
    assert!(engine.insert_text("#"));
    assert!(engine.insert_text(" "));
    assert_eq!(engine.active_heading_level(), Some(1));
    assert!(engine.insert_text("Hello"));
    assert!(engine.to_markdown().starts_with("# Hello"));
    assert!(engine.undo());
}

#[test]
fn table_cell_tab_and_row_commands_work_in_prosemirror() {
    let mut engine = ProseEngine::from_markdown("| H1 | H2 |\n| --- | --- |\n| C1 | C2 |\n");
    let first_cell_pos = 4;
    engine.set_text_selection(first_cell_pos, first_cell_pos);
    assert!(engine.in_table());
    assert!(engine.handle_key("Tab"));
    assert!(engine.run_command("addRowAfter", Value::Null));
    let md = engine.to_markdown();
    assert!(md.contains("| H1 | H2 |"));
    assert!(md.contains("| C1 | C2 |"));
}

#[test]
fn smart_wrap_and_url_paste_work() {
    let mut engine = ProseEngine::from_markdown("hello world");
    engine.set_text_selection(1, 6);
    assert_eq!(engine.selected_text(), "hello");
    assert!(engine.insert_text("*"));
    assert!(engine.is_mark_active("italic"));
    assert!(engine.paste_text("https://markverse.dev"));
    assert!(engine.is_mark_active("link"));
    assert!(engine.to_markdown().contains("https://markverse.dev"));
}

#[test]
fn backspace_and_delete_remove_graphemes_inside_textblocks_and_join_blocks() {
    let mut engine = ProseEngine::from_markdown("你好👩‍💻ab");
    // Put caret at end of paragraph
    let end = engine.doc().child(0).content().size() + 1;
    engine.set_text_selection(end, end);
    assert!(engine.delete_backward());
    assert_eq!(engine.doc().text_content(), "你好👩‍💻a");
    assert!(engine.delete_backward());
    assert_eq!(engine.doc().text_content(), "你好👩‍💻");
    // Deletes the entire multi-codepoint emoji grapheme in one press!
    assert!(engine.delete_backward());
    assert_eq!(engine.doc().text_content(), "你好");
    // Move to start and forward-delete one Chinese character
    engine.set_text_selection(1, 1);
    assert!(engine.delete_forward());
    assert_eq!(engine.doc().text_content(), "好");
}

#[test]
fn right_arrow_at_end_exits_inline_code_mark() {
    let mut engine = ProseEngine::from_markdown("`code`");
    let end = engine.doc().child(0).content().size() + 1;
    engine.set_text_selection(end, end);
    assert!(engine.is_mark_active("code"));
    assert!(engine.move_horizontal(true, false));
    assert!(!engine.is_mark_active("code"));
    assert!(engine.insert_text(" plain"));
    assert!(engine.to_markdown().contains("`code` plain"));
}

#[test]
fn move_top_block_to_reorders_blocks_and_undoes_cleanly() {
    let mut engine = ProseEngine::from_markdown("111\n\n222\n\n333\n");
    assert_eq!(engine.top_block_preview(0), "111");
    assert!(engine.move_top_block_to(0, 2));
    assert_eq!(engine.doc().child(0).text_content(), "222");
    assert_eq!(engine.doc().child(1).text_content(), "111");
    assert_eq!(engine.doc().child(2).text_content(), "333");
    assert!(engine.undo());
    assert_eq!(engine.doc().child(0).text_content(), "111");
}

#[test]
fn copy_and_paste_preserve_full_markdown_formatting_and_crlf() {
    let src = "# 主标题\r\n\r\n包含**加粗**、*斜体*、`行内代码` 与 [链接](https://markverse.dev)。\r\n\r\n- [x] 已完成\r\n- [ ] 待办\r\n\r\n| 列A | 列B |\r\n| --- | --- |\r\n| 一 | 二 |\r\n\r\n```rust\r\nlet x = 1;\r\n```\r\n";
    let mut src_doc = ProseEngine::from_markdown(src);
    src_doc.select_all();
    let copied = src_doc.selected_markdown();
    assert!(copied.contains("# 主标题"), "copied={copied:?}");
    assert!(copied.contains("**加粗**"), "copied={copied:?}");
    assert!(copied.contains("| 列A | 列B |"), "copied={copied:?}");
    assert!(copied.contains("```rust"), "copied={copied:?}");

    // Paste into a brand-new empty document
    let mut dst = ProseEngine::from_markdown("");
    assert!(dst.paste_text(&copied));
    let out = dst.to_markdown();
    assert!(out.contains("# 主标题"), "out={out:?}");
    assert!(out.contains("**加粗**"), "out={out:?}");
    assert!(out.contains("`行内代码`"), "out={out:?}");
    assert!(out.contains("[链接](https://markverse.dev)"), "out={out:?}");
    assert!(out.contains("- [x] 已完成"), "out={out:?}");
    assert!(out.contains("| 列A | 列B |"), "out={out:?}");
    assert!(out.contains("```rust"), "out={out:?}");

    // Also test pasting raw Windows CRLF Markdown directly into an empty document
    let mut dst_crlf = ProseEngine::from_markdown("");
    assert!(dst_crlf.paste_text(src));
    assert_eq!(dst_crlf.headings().len(), 1);
    assert!(dst_crlf.to_markdown().contains("**加粗**"));

    // Partial inline selection copy -> paste into another paragraph preserves marks
    let mut partial = ProseEngine::from_markdown("前缀 **重要** 后缀");
    partial.set_text_selection(4, 6); // "重要"
    let inline_copied = partial.selected_markdown();
    assert_eq!(inline_copied, "**重要**");
    let mut target = ProseEngine::from_markdown("你好");
    let end = target.doc().child(0).content().size() + 1;
    target.set_text_selection(end, end);
    assert!(target.insert_text(" "));
    assert!(target.paste_text(&inline_copied));
    let merged = target.to_markdown();
    assert!(merged.contains("你好 **重要**"), "merged={merged:?}");
}

#[test]
fn move_drag_unit_handles_lists_cross_lists_and_splits() {
    // Units: 0="Intro", 1="- A", 2="- B", 3="- C", 4="- [x] T1", 5="- [ ] T2"
    let src = "Intro\n\n- A\n- B\n- C\n\n- [x] T1\n- [ ] T2\n";
    let mut engine = ProseEngine::from_markdown(src);
    assert_eq!(engine.drag_unit_count(), 6);
    assert_eq!(engine.drag_unit_preview(1), "A");
    assert_eq!(engine.drag_unit_preview(4), "T1");

    // Scenario 2: Reorder individual bullet item `- C` (unit 3) before `- A` (unit 1)
    assert!(engine.move_drag_unit_to(3, 1));
    assert_eq!(engine.drag_unit_preview(1), "C");
    assert_eq!(engine.drag_unit_preview(2), "A");
    assert_eq!(engine.drag_unit_preview(3), "B");
    assert!(engine.undo());
    assert_eq!(engine.drag_unit_preview(1), "A");

    // Scenario 3: Drag bullet `- B` (unit 2) directly between task items T1 (4) and T2 (5)
    // -> adapts seamlessly into an unchecked taskItem inside the taskList!
    assert!(engine.move_drag_unit_to(2, 5));
    let md_cross = engine.to_markdown();
    assert!(
        md_cross.contains("- [x] T1\n- [ ] B\n- [ ] T2"),
        "cross-list adapt failed: {md_cross:?}"
    );
    assert!(engine.undo());

    // Scenario 4: Drag bullet `- B` (unit 2) out to very top (before "Intro", unit 0)
    assert!(engine.move_drag_unit_to(2, 0));
    let md_out = engine.to_markdown();
    assert!(md_out.starts_with("- B\n\nIntro"), "md_out={md_out:?}");
    assert!(engine.undo());

    // Scenario 5: Drag paragraph "Intro" (unit 0) between `- A` (1) and `- B` (2) -> splits list!
    assert!(engine.move_drag_unit_to(0, 2));
    let md_split = engine.to_markdown();
    assert!(
        md_split.contains("- A\n\nIntro\n\n- B"),
        "split failed: {md_split:?}"
    );
    assert!(engine.undo());
    assert!(engine.to_markdown().starts_with("Intro"));
}

#[test]
fn drag_and_heading_jump_place_caret_at_target_end() {
    // 1. Heading TOC jump lands at the end of the heading text (`标题|`)
    let mut engine = ProseEngine::from_markdown("# 主标题\n\n正文段落\n\n## 二级标题\n\n尾部\n");
    let headings = engine.headings();
    assert_eq!(headings.len(), 2);
    let h2_pos = headings[1].0;
    let h2_end = engine.textblock_end(h2_pos);
    assert!(h2_end > h2_pos);
    engine.set_text_selection(h2_end, h2_end);
    assert!(engine.insert_text("（续）"));
    assert!(
        engine.to_markdown().contains("## 二级标题（续）"),
        "heading jump should append at end: {:?}",
        engine.to_markdown()
    );

    // 2. Dragging a paragraph lands caret at the end of the moved paragraph
    let mut drag_doc = ProseEngine::from_markdown("第一段\n\n第二段\n\n- 列表甲\n- 列表乙\n");
    assert!(drag_doc.move_drag_unit_to(0, 2));
    assert!(drag_doc.insert_text("！"));
    assert!(
        drag_doc.to_markdown().contains("第二段\n\n第一段！"),
        "dragged paragraph caret should land at end: {:?}",
        drag_doc.to_markdown()
    );

    // 3. Dragging a list item lands caret at the end of the moved list item
    assert!(drag_doc.move_drag_unit_to(3, 2));
    assert!(drag_doc.insert_text("✓"));
    assert!(
        drag_doc.to_markdown().contains("- 列表乙✓\n- 列表甲"),
        "dragged list item caret should land at end: {:?}",
        drag_doc.to_markdown()
    );
}

#[test]
fn insert_image_creates_standalone_block_and_undoes_cleanly() {
    // 1. Inserting into an empty document places the image block + writable paragraph below
    let mut empty = ProseEngine::from_markdown("");
    assert!(empty.insert_image("./assets/demo.png", "封面图"));
    assert!(empty.insert_text("图片说明"));
    let md = empty.to_markdown();
    assert!(
        md.contains("![封面图](./assets/demo.png)") && md.contains("图片说明"),
        "md={md:?}"
    );

    // 2. Inserting from a non-empty paragraph creates a standalone image block below & undoes in one step
    let mut doc = ProseEngine::from_markdown("第一段文字\n");
    let end = doc.textblock_end(1);
    doc.set_text_selection(end, end);
    assert!(doc.insert_image("https://img.example.com/a.webp", "架构图"));
    let after = doc.to_markdown();
    assert!(
        after.contains("第一段文字") && after.contains("![架构图](https://img.example.com/a.webp)"),
        "after={after:?}"
    );
    assert!(doc.undo());
    assert_eq!(doc.to_markdown().trim(), "第一段文字");

    // 3. Two-step protective deletion: caret below image detects adjacent image block
    //    (1st Backspace selects it in Writer; 2nd Backspace deletes it via delete_block_at)
    assert!(doc.insert_image("./assets/pic.png", "示例"));
    assert!(doc.to_markdown().contains("![示例](./assets/pic.png)"));
    let img_block = doc.adjacent_image_block(false);
    assert!(
        img_block.is_some(),
        "caret below image should detect image block"
    );
    assert!(doc.delete_block_at(img_block.unwrap()));
    assert!(
        !doc.to_markdown().contains("pic.png"),
        "deleting selected image block should remove it: {:?}",
        doc.to_markdown()
    );
    assert!(doc.undo());
    assert!(doc.to_markdown().contains("![示例](./assets/pic.png)"));

    // 4. Caret at end of paragraph above image detects adjacent image block for Delete too
    let p1_end = doc.textblock_end(1);
    doc.set_text_selection(p1_end, p1_end);
    let next_img = doc.adjacent_image_block(true);
    assert!(
        next_img.is_some(),
        "caret above image should detect image block"
    );
    assert!(doc.delete_forward());
    assert!(
        !doc.to_markdown().contains("pic.png"),
        "delete before image should delete it: {:?}",
        doc.to_markdown()
    );

    // 5. Select All (Ctrl+A) + Copy (Ctrl+C) + Paste (Ctrl+V) preserves images cleanly
    let mut img_doc = ProseEngine::from_markdown("# 封面\n");
    assert!(img_doc.insert_image("C:/Users/demo/images/test.png", "示例图"));
    assert!(img_doc.select_all());
    let copied = img_doc.selected_markdown();
    assert!(
        copied.contains("![示例图](C:/Users/demo/images/test.png)"),
        "Ctrl+A copy must include image markdown: {copied:?}"
    );
    // Paste into an empty document
    let mut target_empty = ProseEngine::from_markdown("");
    assert!(target_empty.paste_text(&copied));
    assert!(
        target_empty
            .to_markdown()
            .contains("![示例图](C:/Users/demo/images/test.png)"),
        "paste into empty doc lost image: {:?}",
        target_empty.to_markdown()
    );
    // Paste over an AllSelection in a non-empty document
    let mut target_all = ProseEngine::from_markdown("旧内容\n");
    assert!(target_all.select_all());
    assert!(target_all.paste_text(&copied));
    assert!(
        target_all
            .to_markdown()
            .contains("![示例图](C:/Users/demo/images/test.png)"),
        "paste over Ctrl+A lost image: {:?}",
        target_all.to_markdown()
    );
    // Copy & paste a document containing ONLY an image
    let mut solo = ProseEngine::from_markdown("");
    assert!(solo.insert_image("./assets/only.png", ""));
    assert!(solo.select_all());
    let solo_md = solo.selected_markdown();
    assert!(
        solo_md.contains("![](./assets/only.png)"),
        "solo image Ctrl+A copy failed: {solo_md:?}"
    );
    let mut solo_dest = ProseEngine::from_markdown("段落文字\n");
    let end = solo_dest.textblock_end(1);
    solo_dest.set_text_selection(end, end);
    assert!(solo_dest.paste_text(&solo_md));
    assert!(
        solo_dest.to_markdown().contains("![](./assets/only.png)"),
        "pasting solo image markdown into text doc failed: {:?}",
        solo_dest.to_markdown()
    );

    // 6. Image alignment & width round-trip cleanly through GFM HTML and revert to pure Markdown
    let mut aligned = ProseEngine::from_markdown("");
    assert!(aligned.insert_image("./assets/fig.png", "结构图"));
    assert!(aligned.set_image_align(1, Some("center")));
    assert!(aligned.set_image_width(1, Some(480)));
    let md_html = aligned.to_markdown();
    assert!(
        md_html.contains(
            "<p align=\"center\"><img src=\"./assets/fig.png\" alt=\"结构图\" width=\"480\" /></p>"
        ),
        "aligned/resized image markdown={md_html:?}"
    );
    let reparsed = ProseEngine::from_markdown(&md_html);
    let img_node = reparsed.doc().child(0).child(0);
    assert_eq!(img_node.ty().name(), "image");
    assert_eq!(
        img_node.attrs().get("align").and_then(Value::as_str),
        Some("center")
    );
    assert_eq!(
        img_node.attrs().get("width").and_then(Value::as_u64),
        Some(480)
    );
    // Resetting back to default left + auto width returns to pure Markdown `![...](...)`
    assert!(aligned.set_image_align(1, None));
    assert!(aligned.set_image_width(1, None));
    assert!(
        aligned
            .to_markdown()
            .contains("![结构图](./assets/fig.png)"),
        "default align/width should stay pure markdown: {:?}",
        aligned.to_markdown()
    );
}

#[test]
fn inline_ai_commit_and_ghost_ink_are_isolated_single_undo() {
    let original = "第一段原始文字。\n\n第二段保留内容。\n";
    let mut eng = ProseEngine::from_markdown(original);
    assert_eq!(eng.top_block_index_at(2), Some(0));

    // Detached preview parsing never mutates the live document
    let preview = eng.parse_markdown_preview("- 要点一\n- 要点二").unwrap();
    assert_eq!(preview.child_count(), 1);
    assert_eq!(eng.to_markdown().trim(), original.trim());

    // Atomic block replacement commits cleanly and rolls back in ONE undo
    assert_eq!(
        eng.replace_top_block_with_markdown(0, "**优化后的第一段。**"),
        Some(0)
    );
    assert!(eng.to_markdown().contains("**优化后的第一段。**"));
    assert!(eng.undo());
    assert_eq!(eng.to_markdown().trim(), original.trim());

    // Atomic insert after block + Ghost Ink single-undo
    assert_eq!(eng.insert_markdown_after_block(0, "> 补充引用"), Some(1));
    assert!(eng.to_markdown().contains("> 补充引用"));
    assert!(eng.undo());
    assert_eq!(eng.to_markdown().trim(), original.trim());

    let end0 = eng.textblock_end(1);
    assert!(eng.insert_ghost_ink_at(end0, "这是续写的句子。"));
    assert!(
        eng.to_markdown()
            .contains("第一段原始文字。这是续写的句子。")
    );
    assert!(eng.undo());
    assert_eq!(eng.to_markdown().trim(), original.trim());
}

#[test]
fn visual_search_ignores_hidden_urls_matches_unescaped_text_and_undoes_once() {
    let md = "访问 [官网链接](https://secret-url.example) 并查看 a\\_b 和 **本地**优先。\n";
    let mut eng = ProseEngine::from_markdown(md);
    let search = crate::search::Search::default();

    // Hidden link URL is NOT matched in visual mode.
    assert!(
        eng.find_visual_matches(&search, "secret-url")
            .unwrap()
            .is_empty()
    );
    // Escaped underscore `a\_b` IS matched as visible `a_b`.
    let u_matches = eng.find_visual_matches(&search, "a_b").unwrap();
    assert_eq!(u_matches.len(), 1);
    // Cross-mark bold text `**本地**优先` IS matched as visible `本地优先`.
    let bold_matches = eng.find_visual_matches(&search, "本地优先").unwrap();
    assert_eq!(bold_matches.len(), 1);

    // Visual replace commits in ONE undoable step and preserves link URL untouched.
    assert!(eng.replace_visual_matches(&bold_matches, "原生极速"));
    let after = eng.to_markdown();
    assert!(after.contains("https://secret-url.example"));
    assert!(after.contains("原生极速"));
    assert!(eng.undo());
    assert!(eng.to_markdown().contains("本地"));
}

#[test]
fn backspace_and_caret_step_cleanly_in_paragraph_with_hard_break_and_inline_image() {
    let mut eng = ProseEngine::from_markdown("Line 1\\\nLine 2");
    let end = eng.doc().child(0).content().size() + 1;
    eng.set_text_selection(end, end);
    // Backspace at the end must delete only '2', never the entire paragraph!
    assert!(eng.delete_backward());
    assert_eq!(eng.doc().text_content(), "Line 1\nLine ");
    assert_eq!(eng.doc().child(0).child_count(), 3);

    let before_hb = 1 + "Line 1".len();
    eng.set_text_selection(before_hb, before_hb);
    assert!(eng.move_horizontal(true, false));
    assert_eq!(eng.selection().head(), before_hb + 1);
    assert!(eng.move_horizontal(false, false));
    assert_eq!(eng.selection().head(), before_hb);

    let mut with_img = ProseEngine::from_markdown("See ![a](x.png) [[NoteOne]] and[^fn1]!");
    let end_img = with_img.doc().child(0).content().size() + 1;
    with_img.set_text_selection(end_img, end_img);
    assert!(with_img.delete_backward());
    assert!(with_img.doc().text_content().contains("NoteOne"));
    let wiki_pos = 1 + "See ".len() + 1 + " [[No".len();
    assert_eq!(with_img.wikilink_at(wiki_pos).as_deref(), Some("NoteOne"));
    let fn_pos = 1 + "See ".len() + 1 + " [[NoteOne]] and[^f".len();
    assert_eq!(with_img.footnote_at(fn_pos).as_deref(), Some("fn1"));

    // Non-ASCII inline HTML comment inside styled span parses safely with textStyle active.
    let styled = ProseEngine::from_markdown("<span style=\"color:red\">前 <!--注--> 后</span>");
    assert!(styled.doc().text_content().contains("前"));
    assert!(styled.doc().text_content().contains("后"));
}

#[test]
fn preedit_cancel_restores_selection_paste_cancels_preedit_and_snapshots_exclude_preedit() {
    let mut eng = ProseEngine::from_markdown("hello world");
    eng.set_text_selection(1, 6); // "hello"
    eng.set_preedit("ni");
    assert_eq!(eng.snapshot_markdown().trim(), "hello world");
    eng.set_preedit("nihao");
    assert_eq!(eng.snapshot_markdown().trim(), "hello world");
    eng.cancel_preedit();
    assert_eq!(eng.doc().text_content(), "hello world");
    assert_eq!(eng.selection().from(), 1);
    assert_eq!(eng.selection().to(), 6);

    eng.set_preedit("ni");
    assert!(eng.commit_preedit("你好"));
    assert_eq!(eng.doc().text_content(), "你好 world");
    assert!(eng.undo());
    assert_eq!(eng.doc().text_content(), "hello world");

    let end = eng.doc().child(0).content().size() + 1;
    eng.set_text_selection(end, end);
    eng.set_preedit("pinyin");
    assert_eq!(eng.snapshot_markdown().trim(), "hello world");
    assert!(eng.paste_text("!"));
    assert_eq!(eng.doc().text_content(), "hello world!");
    assert!(!eng.to_markdown().contains("pinyin"));

    // Single-paragraph AllSelection + preedit cancel / commit / undo must not corrupt blocks.
    let mut all_eng = ProseEngine::from_markdown("hello world");
    assert!(all_eng.select_all());
    all_eng.set_preedit("ni");
    assert_eq!(all_eng.snapshot_markdown().trim(), "hello world");
    all_eng.cancel_preedit();
    assert_eq!(all_eng.doc().child_count(), 1);
    assert_eq!(all_eng.doc().text_content(), "hello world");
    all_eng.set_preedit("ni");
    assert!(all_eng.commit_preedit("你好"));
    assert_eq!(all_eng.doc().text_content(), "你好");
    assert!(all_eng.undo());
    assert_eq!(all_eng.doc().text_content(), "hello world");

    // Commands during active preedit cancel preedit and do not freeze write_markdown().
    let mut cmd_eng = ProseEngine::from_markdown("abc");
    cmd_eng.set_text_selection(4, 4);
    cmd_eng.set_preedit("xyz");
    assert!(cmd_eng.insert_image("./a.png", "a"));
    assert!(cmd_eng.to_markdown().contains("![a](./a.png)"));
    assert!(!cmd_eng.to_markdown().contains("xyz"));
}

#[test]
fn table_cross_cell_drag_keeps_multi_cell_selection_and_copies_all_cells() {
    let mut eng = ProseEngine::from_markdown(
        "Before\n\n| A | B |\n| --- | --- |\n| C | D |\n| E | F |\n\nAfter\n",
    );
    // Find exact text positions for cells A, C, D, E, F and outside paragraphs.
    let doc = eng.doc().clone();
    let mut positions = std::collections::HashMap::new();
    let mut walk = |node: &Node, offset: usize| {
        if node.is_text()
            && let Some(t) = node.text()
        {
            positions.insert(t.to_owned(), offset);
        }
    };
    fn visit(node: &Node, base: usize, f: &mut impl FnMut(&Node, usize)) {
        let mut pos = base;
        for i in 0..node.child_count() {
            let child = node.child(i);
            f(child, pos);
            if !child.is_leaf() {
                visit(child, pos + 1, f);
            }
            pos += child.node_size();
        }
    }
    visit(&doc, 0, &mut walk);

    let pos_before = positions["Before"];
    let pos_a = positions["A"];
    let pos_c = positions["C"];
    let pos_d = positions["D"];
    let pos_e = positions["E"];
    let pos_f = positions["F"];

    // `table_pos_at` returns None outside the table and Some(table_pos) inside.
    assert_eq!(eng.table_pos_at(pos_before), None);
    let table_pos = eng.table_pos_at(pos_a).expect("A must be inside table");
    assert_eq!(eng.table_pos_at(pos_f), Some(table_pos));

    // Dragging from middle of cell A ("A") into cell C ("C") keeps character-level
    // TextSelection (NOT whole-cell block selection), preserving A through C.
    assert!(eng.set_text_selection(pos_a, pos_c + 1));
    assert!(
        eng.selection().as_custom::<CellSelection>().is_none(),
        "cross-cell drag must remain character-level TextSelection, not block CellSelection"
    );
    assert_eq!(eng.selection().from(), pos_a);
    assert_eq!(eng.selection().to(), pos_c + 1);
    assert_eq!(eng.selected_text(), "A\tB\nC");
    assert_eq!(eng.selected_markdown(), "A\tB\nC");

    // Subsequent drag move using `selection_anchor_pos()` extends down to E without dropping A!
    let anchor = eng.selection_anchor_pos();
    assert_eq!(anchor, pos_a);
    assert!(eng.set_text_selection(anchor, pos_e + 1));
    assert!(eng.selection().as_custom::<CellSelection>().is_none());
    assert_eq!(eng.selected_text(), "A\tB\nC\tD\nE");

    // Deleting a cross-cell text selection clears only the selected text and keeps the table intact.
    assert!(eng.set_text_selection(pos_c, pos_d + 1));
    assert_eq!(eng.selected_text(), "C\tD");
    assert!(eng.delete_selection());
    assert!(eng.to_markdown().contains("| A | B |"));
    assert!(eng.to_markdown().contains("| E | F |"));

    // Dragging back into a single cell selects just that cell's characters.
    let _ = pos_d;
    assert!(eng.set_text_selection(pos_a, pos_a + 1));
    assert!(eng.selection().as_custom::<CellSelection>().is_none());
    assert_eq!(eng.selected_text(), "A");
}

#[test]
fn backspace_at_heading_start_deletes_preceding_horizontal_rule_without_stripping_heading() {
    let mut eng = ProseEngine::from_markdown("Above\n\n---\n\n# 121\n");
    // Find the start of heading "121"
    let doc = eng.doc().clone();
    let mut heading_start = None;
    let mut pos = 0usize;
    for i in 0..doc.child_count() {
        let child = doc.child(i);
        if child.ty().name() == "heading" {
            heading_start = Some(pos + 1);
            break;
        }
        pos += child.node_size();
    }
    let heading_start = heading_start.expect("heading must exist");
    eng.set_text_selection(heading_start, heading_start);
    assert!(eng.delete_backward());
    let md = eng.to_markdown();
    assert!(
        !md.contains("---"),
        "horizontal rule should be deleted: {md}"
    );
    assert!(
        md.contains("# 121"),
        "heading format must stay intact after deleting horizontal rule: {md}"
    );
    // Single undo restores the horizontal rule cleanly.
    assert!(eng.undo());
    assert!(eng.to_markdown().contains("---"));
}

#[test]
fn horizontal_rule_requires_space_or_enter_and_never_fires_on_bare_dashes() {
    // Bare `---` stays plain text until Space or Enter confirms it.
    let mut eng = ProseEngine::from_markdown("");
    for ch in ["-", "-", "-"] {
        assert!(eng.insert_text(ch));
    }
    assert_eq!(eng.doc().child(0).ty().name(), "paragraph");
    assert_eq!(eng.doc().child(0).text_content(), "---");

    // Pressing Enter converts `---` into a horizontalRule + fresh paragraph below.
    assert!(eng.handle_key("Enter"));
    assert_eq!(eng.doc().child(0).ty().name(), "horizontalRule");
    assert_eq!(eng.doc().child(1).ty().name(), "paragraph");
    assert!(eng.insert_text("Next"));
    assert_eq!(eng.doc().child(1).text_content(), "Next");

    // Typing `--- ` (with trailing space) also converts to horizontalRule.
    let mut eng_space = ProseEngine::from_markdown("");
    for ch in ["-", "-", "-", " "] {
        assert!(eng_space.insert_text(ch));
    }
    assert_eq!(eng_space.doc().child(0).ty().name(), "horizontalRule");

    // `___` and `***` with Enter also convert cleanly.
    let mut eng_stars = ProseEngine::from_markdown("");
    for ch in ["*", "*", "*"] {
        assert!(eng_stars.insert_text(ch));
    }
    assert_eq!(eng_stars.doc().child(0).ty().name(), "paragraph");
    assert!(eng_stars.handle_key("Enter"));
    assert_eq!(eng_stars.doc().child(0).ty().name(), "horizontalRule");
}

#[test]
fn select_all_progressive_selects_block_first_then_whole_doc_including_diagrams() {
    let md = "# 标题\n\n```mermaid\nflowchart TD\n  A --> B\n```\n\n正文段落\n";
    let mut eng = ProseEngine::from_markdown(md);
    // Place caret inside heading (pos 2).
    eng.set_text_selection(2, 2);
    let mermaid_pos = eng.doc().child(0).node_size();
    assert!(!eng.is_block_selected(mermaid_pos));

    // 1st Ctrl+A selects only the current heading block.
    assert!(eng.select_all_progressive());
    assert_eq!(eng.selected_markdown().trim(), "标题");
    assert!(!eng.is_block_selected(mermaid_pos));

    // 2nd Ctrl+A expands to the entire document, covering the Mermaid diagram.
    assert!(eng.select_all_progressive());
    assert!(eng.is_block_selected(mermaid_pos));
    let all_md = eng.selected_markdown();
    assert!(all_md.contains("```mermaid"));
    assert!(all_md.contains("正文段落"));
}

#[test]
fn line_edge_delete_active_block_delete_and_duplicate_undo_cleanly() {
    let mut eng = ProseEngine::from_markdown("Hello world!\n\nSecond paragraph.\n");
    // Place caret after "Hello " (doc pos 1 + 6 = 7).
    eng.set_text_selection(7, 7);
    assert!(eng.delete_to_line_edge(false));
    assert_eq!(eng.doc().child(0).text_content(), "world!");
    assert!(eng.undo());
    assert_eq!(eng.doc().child(0).text_content(), "Hello world!");

    // Delete to line end from pos 6 ("Hello| world!").
    eng.set_text_selection(6, 6);
    assert!(eng.delete_to_line_edge(true));
    assert_eq!(eng.doc().child(0).text_content(), "Hello");
    assert!(eng.undo());
    assert_eq!(eng.doc().child(0).text_content(), "Hello world!");

    // Delete entire active block in one undoable transaction.
    eng.set_text_selection(3, 3);
    assert!(eng.delete_active_block());
    assert_eq!(eng.doc().child_count(), 1);
    assert_eq!(eng.doc().child(0).text_content(), "Second paragraph.");
    assert!(eng.undo());
    assert_eq!(eng.doc().child_count(), 2);

    // Duplicate active block below and undo cleanly.
    eng.set_text_selection(3, 3);
    assert!(eng.duplicate_active_block(false));
    assert_eq!(eng.doc().child_count(), 3);
    assert_eq!(eng.doc().child(0).text_content(), "Hello world!");
    assert_eq!(eng.doc().child(1).text_content(), "Hello world!");
    assert!(eng.undo());
    assert_eq!(eng.doc().child_count(), 2);
}

#[test]
fn code_block_multiline_tab_indent_and_outdent_preserves_lines_and_undoes() {
    let mut eng = ProseEngine::from_markdown("```rust\nlet a = 1;\nlet b = 2;\nlet c = 3;\n```\n");
    // Select across lines 1 and 2 inside the codeBlock ("a = 1;\nlet b")
    let block_start = 1usize;
    assert!(eng.set_text_selection(block_start + 4, block_start + 16));
    assert!(eng.indent_code_block_selection(2));
    assert_eq!(
        eng.doc().child(0).text_content(),
        "  let a = 1;\n  let b = 2;\nlet c = 3;"
    );
    // Selection stays covering both indented lines, so Shift-Tab outdents them right back.
    assert!(eng.outdent_line(2));
    assert_eq!(
        eng.doc().child(0).text_content(),
        "let a = 1;\nlet b = 2;\nlet c = 3;"
    );
    // Single undo restores the indented state.
    assert!(eng.undo());
    assert_eq!(
        eng.doc().child(0).text_content(),
        "  let a = 1;\n  let b = 2;\nlet c = 3;"
    );
}

#[test]
fn preedit_does_not_bump_committed_revision_and_preserves_prior_committed_edits() {
    let mut eng = ProseEngine::from_markdown("Hello\n");
    let rev0 = eng.committed_revision();
    let vis0 = eng.revision();

    // Starting and updating preedit on a clean document must NOT advance committed_revision.
    eng.set_text_selection(6, 6);
    eng.set_preedit("ni");
    assert!(eng.revision() > vis0);
    assert_eq!(eng.committed_revision(), rev0);
    assert_eq!(eng.to_markdown(), "Hello\n");

    eng.set_preedit("nihao");
    assert_eq!(eng.committed_revision(), rev0);
    assert_eq!(eng.to_markdown(), "Hello\n");

    eng.cancel_preedit();
    assert_eq!(eng.committed_revision(), rev0);

    // Committed edit followed by preedit keeps committed_revision ahead and serializes committed text.
    assert!(eng.insert_text(" world"));
    let rev1 = eng.committed_revision();
    assert!(rev1 > rev0);
    eng.set_preedit("zhong");
    assert_eq!(eng.committed_revision(), rev1);
    assert_eq!(eng.to_markdown(), "Hello world\n");

    // Committing preedit advances committed_revision and writes the committed text.
    assert!(eng.commit_preedit("中文"));
    assert!(eng.committed_revision() > rev1);
    assert_eq!(eng.to_markdown(), "Hello world中文\n");
}

#[test]
fn replace_markdown_keeps_selection_near_previous_position_instead_of_eof() {
    let mut eng =
        ProseEngine::from_markdown("First paragraph.\n\nSecond paragraph.\n\nThird paragraph.\n");
    assert!(eng.set_text_selection(3, 3));
    assert!(eng.replace_markdown(
        "First paragraph.\n\nSecond paragraph edited.\n\nThird paragraph.\n\nFourth paragraph.\n"
    ));
    let head = eng.selection().head();
    let doc_end = eng.doc().content().size();
    assert!(
        head < doc_end / 2,
        "selection should stay near top, got {head} / {doc_end}"
    );
}

#[test]
fn ime_preedit_after_inline_mark_input_rule_preserves_exited_stored_marks() {
    let mut eng = ProseEngine::from_markdown("");
    for ch in ["*", "*", "加", "粗", "*", "*"] {
        assert!(eng.insert_text(ch));
    }
    assert_eq!(eng.to_markdown(), "**加粗**\n");

    // A no-op selection sync (e.g. Windows TSF `set_selected_text_range`) must NOT clear stored_marks,
    // while still reporting success so callers like `focus_block` can re-enter raw preview editing.
    let caret = eng.selection().head();
    assert!(eng.set_text_selection(caret, caret));

    // Multi-step IME preedit immediately after **加粗** must stay plain text
    // both during composition updates and after commit.
    eng.set_preedit("zh");
    eng.set_preedit("zheng");
    assert!(eng.commit_preedit("正常"));
    assert_eq!(eng.to_markdown(), "**加粗**正常\n");

    // Same for inline code `` `code` `` + IME composition, including cancel-then-commit.
    assert!(eng.insert_text(" "));
    for ch in ["`", "c", "o", "d", "e", "`"] {
        assert!(eng.insert_text(ch));
    }
    eng.set_preedit("ni");
    eng.cancel_preedit();
    eng.set_preedit("hao");
    assert!(eng.commit_preedit("好"));
    assert_eq!(eng.to_markdown(), "**加粗**正常 `code`好\n");
}

#[test]
fn auto_pairs_closes_expands_steps_out_deletes_and_respects_markdown_rules() {
    // 1. `*` -> `*|*` -> `*` -> `**|**`, type text, step out with Right Arrow -> renders bold & exits
    let mut eng = ProseEngine::from_markdown("");
    eng.set_auto_pairs(true);
    assert!(eng.insert_text("*"));
    assert_eq!(eng.doc().text_content(), "**");
    assert_eq!(eng.selection().head(), 2);
    assert!(eng.insert_text("*"));
    assert_eq!(eng.doc().text_content(), "****");
    assert_eq!(eng.selection().head(), 3);
    assert!(eng.insert_text("加粗"));
    assert_eq!(eng.doc().text_content(), "**加粗**");
    assert!(eng.move_horizontal(true, false));
    assert_eq!(eng.to_markdown(), "**加粗**\n");
    // Typing immediately after stepping out stays plain text
    assert!(eng.insert_text("后续"));
    assert_eq!(eng.to_markdown(), "**加粗**后续\n");

    // 2. Typing closing `**` directly (muscle memory) also overtypes and renders bold
    let mut eng2 = ProseEngine::from_markdown("");
    eng2.set_auto_pairs(true);
    for ch in ["*", "*", "b", "o", "l", "d", "*", "*"] {
        assert!(eng2.insert_text(ch));
    }
    assert_eq!(eng2.to_markdown(), "**bold**\n");
    assert!(eng2.insert_text(" plain"));
    assert_eq!(eng2.to_markdown(), "**bold** plain\n");

    // 3. `*` at paragraph start followed by space strips trailing `*` and creates a bullet list
    let mut list_eng = ProseEngine::from_markdown("");
    list_eng.set_auto_pairs(true);
    assert!(list_eng.insert_text("*"));
    assert_eq!(list_eng.doc().text_content(), "**");
    assert!(list_eng.insert_text(" "));
    assert_eq!(list_eng.doc().child(0).ty().name(), "bulletList");

    // 4. Three backticks at paragraph start still create a fenced codeBlock (not 6 backticks)
    let mut code_eng = ProseEngine::from_markdown("");
    code_eng.set_auto_pairs(true);
    assert!(code_eng.insert_text("`"));
    assert_eq!(code_eng.doc().text_content(), "``");
    assert!(code_eng.insert_text("`"));
    assert_eq!(code_eng.doc().text_content(), "``");
    assert!(code_eng.insert_text("`"));
    assert_eq!(code_eng.doc().text_content(), "```");
    assert!(code_eng.insert_text(" "));
    assert_eq!(code_eng.doc().child(0).ty().name(), "codeBlock");

    // 5. Brackets auto-close, overtype closing char, and Backspace deletes empty pairs
    let mut br = ProseEngine::from_markdown("");
    br.set_auto_pairs(true);
    assert!(br.insert_text("("));
    assert_eq!(br.doc().text_content(), "()");
    assert!(br.insert_text("ok"));
    assert!(br.insert_text(")"));
    assert_eq!(br.doc().text_content(), "(ok)");
    assert_eq!(br.selection().head(), 5);

    let mut del = ProseEngine::from_markdown("");
    del.set_auto_pairs(true);
    assert!(del.insert_text("*"));
    assert!(del.insert_text("*"));
    assert_eq!(del.doc().text_content(), "****");
    assert!(del.delete_backward());
    assert_eq!(del.doc().text_content(), "**");
    assert!(del.delete_backward());
    assert_eq!(del.doc().text_content(), "");

    // 6. Wrapping selected text with `(` wraps and keeps inner text selected
    let mut wrap = ProseEngine::from_markdown("hello");
    wrap.set_auto_pairs(true);
    assert!(wrap.set_text_selection(1, 6));
    assert!(wrap.insert_text("("));
    assert_eq!(wrap.doc().text_content(), "(hello)");
    assert_eq!((wrap.selection().from(), wrap.selection().to()), (2, 7));

    // 7. Inline code `` `12121` `` converts on closing `` ` ``, Right Arrow, or Enter
    let mut ic1 = ProseEngine::from_markdown("");
    ic1.set_auto_pairs(true);
    for ch in ["`", "1", "2", "1", "2", "1", "`"] {
        assert!(ic1.insert_text(ch));
    }
    assert_eq!(ic1.to_markdown(), "`12121`\n");
    assert!(
        ic1.doc()
            .child(0)
            .child(0)
            .marks()
            .iter()
            .any(|m| m.ty().name() == "code")
    );

    let mut ic2 = ProseEngine::from_markdown("");
    ic2.set_auto_pairs(true);
    assert!(ic2.insert_text("`"));
    assert!(ic2.insert_text("12121"));
    assert!(ic2.handle_key("Enter"));
    assert!(
        ic2.doc()
            .child(0)
            .child(0)
            .marks()
            .iter()
            .any(|m| m.ty().name() == "code")
    );
    // 8. Expanding `*` -> `**|**` immediately after CJK text (no space) works cleanly
    let mut cjk = ProseEngine::from_markdown("");
    cjk.set_auto_pairs(true);
    assert!(cjk.insert_text("地方都是"));
    assert!(cjk.insert_text("*"));
    assert_eq!(cjk.doc().text_content(), "地方都是**");
    assert!(cjk.insert_text("*"));
    assert_eq!(cjk.doc().text_content(), "地方都是****");
    assert!(cjk.insert_text("重点"));
    assert!(cjk.move_horizontal(true, false));
    assert_eq!(cjk.to_markdown(), "地方都是**重点**\n");
    assert!(cjk.insert_text("后续"));
    assert_eq!(cjk.to_markdown(), "地方都是**重点**后续\n");

    // 9. Pressing Space at the right edge of an inline code pill inserts outside the pill
    let mut sp = ProseEngine::from_markdown("`121`12121\n");
    // Caret right between `121` (pos 1..4) and 12121 (pos 4..9)
    assert!(sp.set_text_selection(4, 4));
    assert!(sp.insert_text(" "));
    assert_eq!(sp.to_markdown(), "`121` 12121\n");
    // Space inside inline code (pos 2, between `1` and `21`) stays inside inline code
    assert!(sp.set_text_selection(2, 2));
    assert!(sp.insert_text(" "));
    assert_eq!(sp.to_markdown(), "`1 21` 12121\n");

    // 10. Typing ```` ```mermaid ```` + Enter converts directly into a mermaid codeBlock
    let mut fence = ProseEngine::from_markdown("");
    fence.set_auto_pairs(true);
    for ch in ["`", "`", "`", "m", "e", "r", "m", "a", "i", "d"] {
        assert!(fence.insert_text(ch));
    }
    assert!(fence.handle_key("Enter"));
    assert_eq!(fence.doc().child(0).ty().name(), "codeBlock");
    assert_eq!(
        fence
            .doc()
            .child(0)
            .attrs()
            .get("language")
            .and_then(|v| v.as_str()),
        Some("mermaid")
    );
}

#[test]
fn active_link_href_and_unset_link_work_on_bare_url_at_block_start() {
    let url = "http://localhost:6001/creative/apps";
    let mut eng = ProseEngine::from_markdown(&format!("### {url}\n"));
    let end = 1 + url.len();
    // Selecting the entire URL from pos 1 (start of heading, before the non-inclusive link mark)
    assert!(eng.set_text_selection(1, end));
    assert!(eng.is_mark_active("link"));
    assert_eq!(eng.active_link_href().as_deref(), Some(url));

    // Caret right at the start of the link (pos 1) also detects the link href
    assert!(eng.set_text_selection(1, 1));
    assert_eq!(eng.active_link_href().as_deref(), Some(url));

    // Unsetting the link removes the link mark cleanly
    assert!(eng.set_text_selection(1, end));
    assert!(eng.run_command("unsetLink", serde_json::Value::Null));
    assert!(!eng.is_mark_active("link"));
    assert_eq!(eng.active_link_href(), None);

    // Pasting a bare URL at an empty caret creates a link immediately, and typing afterwards exits the link
    let mut paste_eng = ProseEngine::from_markdown("");
    assert!(paste_eng.paste_text("https://markverse.cc/docs"));
    let paste_end = 1 + "https://markverse.cc/docs".len();
    assert!(paste_eng.set_text_selection(1, paste_end));
    assert!(paste_eng.is_mark_active("link"));
    assert_eq!(
        paste_eng.active_link_href().as_deref(),
        Some("https://markverse.cc/docs")
    );
    assert!(paste_eng.set_text_selection(paste_end, paste_end));
    assert!(paste_eng.insert_text(" 后文"));
    assert!(!paste_eng.is_mark_active("link"));
}

#[test]
fn copy_plain_text_strips_link_and_inline_markdown() {
    let mut eng = ProseEngine::from_markdown(
        "Visit [MarkVerse](https://markverse.cc) for **fast** `Markdown`.\n",
    );
    let plain_expected = "Visit MarkVerse for fast Markdown.";
    assert!(eng.set_text_selection(1, 1 + plain_expected.len()));
    assert_eq!(eng.selected_text(), plain_expected);
    assert!(
        eng.selected_markdown()
            .contains("[MarkVerse](https://markverse.cc)")
    );

    let pos = eng.active_top_block_pos().expect("top block pos");
    assert_eq!(
        eng.block_plain_text_at(pos).as_deref(),
        Some(plain_expected)
    );
}

#[test]
fn paste_plain_text_splits_paragraphs_and_prevents_autolink() {
    let mut eng = ProseEngine::from_markdown("");
    assert!(eng.paste_plain_text("# Heading\n**bold**\nhttps://markverse.cc"));
    let doc = eng.state().doc();
    assert_eq!(doc.child_count(), 3);
    assert_eq!(doc.child(0).ty().name(), "paragraph");
    assert_eq!(doc.child(0).text_content(), "# Heading");
    assert_eq!(doc.child(1).ty().name(), "paragraph");
    assert_eq!(doc.child(1).text_content(), "**bold**");
    assert_eq!(doc.child(2).ty().name(), "paragraph");
    assert_eq!(doc.child(2).text_content(), "https://markverse.cc");
    assert!(!eng.is_mark_active("link"));
}

#[test]
fn auto_pair_bold_commits_on_end_key_and_space_after_closing_delim() {
    // Case 1: Type `**重点|**`, then press End + Space
    let mut eng = ProseEngine::from_markdown("");
    eng.set_auto_pairs(true);
    assert!(eng.insert_text("*"));
    assert!(eng.insert_text("*"));
    assert_eq!(eng.doc().text_content(), "****");
    assert!(eng.insert_text("重点"));
    assert_eq!(eng.doc().text_content(), "**重点**");

    assert!(eng.move_line_edge(true, false));
    assert_eq!(eng.to_markdown(), "**重点**\n");
    assert!(eng.insert_text(" 后文"));
    assert_eq!(eng.to_markdown(), "**重点** 后文\n");
    assert!(!eng.is_mark_active("bold"));

    // Case 2: Caret moved right after closing `**` (e.g. mouse click) commits immediately,
    // and Space inserts cleanly outside bold.
    let mut eng2 = ProseEngine::from_markdown("");
    eng2.set_auto_pairs(true);
    assert!(eng2.insert_text("*"));
    assert!(eng2.insert_text("*"));
    assert!(eng2.insert_text("加粗"));
    let end_pos = eng2.doc().content().size().saturating_sub(1);
    assert!(eng2.set_text_selection(end_pos, end_pos));
    assert_eq!(eng2.to_markdown(), "**加粗**\n");
    assert!(eng2.insert_text(" "));
    assert_eq!(eng2.to_markdown(), "**加粗** \n");
    assert!(!eng2.is_mark_active("bold"));

    // Case 3: Moving caret *inside* `**重|点**` does NOT commit prematurely,
    // while clicking onto another paragraph commits and maps target position accurately.
    let mut eng3 = ProseEngine::from_markdown("第一行\n\n第二行");
    eng3.set_auto_pairs(true);
    assert!(eng3.set_text_selection(1, 4));
    assert!(eng3.delete_backward());
    assert!(eng3.insert_text("*"));
    assert!(eng3.insert_text("*"));
    assert!(eng3.insert_text("重点"));
    // Move left inside `**重|点**` (still inside inner span -> remains raw)
    assert!(eng3.set_text_selection(4, 4));
    assert_eq!(eng3.doc().child(0).text_content(), "**重点**");
    // Now click onto the second paragraph (after "第二")
    let second_para_target = eng3.doc().child(0).node_size() + 1 + 2;
    assert!(eng3.set_text_selection(second_para_target, second_para_target));
    assert_eq!(eng3.doc().child(0).text_content(), "重点");
    assert_eq!(eng3.to_markdown(), "**重点**\n\n第二行");
    // Caret landed right between "第二" and "行"
    let expected_caret = eng3.doc().child(0).node_size() + 1 + 2;
    assert_eq!(eng3.selection().head(), expected_caret);
}

#[test]
fn underline_and_bold_in_middle_of_cjk_sentence_roundtrips_cleanly() {
    let mut eng = ProseEngine::from_markdown("这是一段文字");
    // Select "一段" (positions 3..5)
    assert!(eng.set_text_selection(3, 5));
    assert!(eng.run_command("toggleUnderline", serde_json::Value::Null));
    assert!(eng.run_command("toggleBold", serde_json::Value::Null));
    let saved = eng.to_markdown();

    let mut reopened = ProseEngine::from_markdown(&saved);
    assert_eq!(reopened.doc().text_content(), "这是一段文字");
    assert!(reopened.set_text_selection(3, 5));
    assert!(
        reopened.is_mark_active("underline"),
        "underline lost after reopen; saved={saved:?}"
    );
    assert!(
        reopened.is_mark_active("bold"),
        "bold lost after reopen; saved={saved:?}"
    );
}

#[test]
fn table_drag_reorder_rows_and_columns_preserves_alignment_and_undoes_cleanly() {
    let md = "\
| 名称 | 数量 | 价格 |
| :--- | :---: | ---: |
| 苹果 | 3 | 12 |
| 香蕉 | 5 | 8 |
| 樱桃 | 2 | 30 |
";
    let mut eng = ProseEngine::from_markdown(md);
    let table_pos = 0usize;

    // Header row (0) cannot be moved and nothing can drop before row 0.
    assert!(!eng.move_table_row_to(table_pos, 0, 2));
    assert!(!eng.move_table_row_to(table_pos, 2, 0));
    // Dropping onto itself or right after itself is a no-op.
    assert!(!eng.move_table_row_to(table_pos, 1, 1));
    assert!(!eng.move_table_row_to(table_pos, 1, 2));

    // Move body row 3 ("樱桃") before body row 1 ("苹果").
    assert_eq!(eng.table_row_preview(table_pos, 3), "樱桃 · 2 · 30");
    assert!(eng.move_table_row_to(table_pos, 3, 1));
    let after_row = eng.to_markdown();
    assert!(
        after_row.find("樱桃").unwrap() < after_row.find("苹果").unwrap(),
        "expected 樱桃 before 苹果, got:\n{after_row}"
    );
    assert!(
        after_row.find("苹果").unwrap() < after_row.find("香蕉").unwrap(),
        "expected 苹果 before 香蕉, got:\n{after_row}"
    );
    // Single undo restores the original row order.
    assert!(eng.undo());
    let undone_row = eng.to_markdown();
    assert!(undone_row.find("苹果").unwrap() < undone_row.find("香蕉").unwrap());
    assert!(undone_row.find("香蕉").unwrap() < undone_row.find("樱桃").unwrap());

    // Move column 2 ("价格", right-aligned) before column 0 ("名称", left-aligned).
    assert_eq!(eng.table_col_preview(table_pos, 2), "价格");
    assert!(!eng.move_table_column_to(table_pos, 2, 2));
    assert!(!eng.move_table_column_to(table_pos, 2, 3));
    assert!(eng.move_table_column_to(table_pos, 2, 0));
    let after_col = eng.to_markdown();
    let lines: Vec<&str> = after_col.lines().collect();
    assert!(
        lines[0].find("价格").unwrap() < lines[0].find("名称").unwrap(),
        "header column did not move:\n{after_col}"
    );
    assert!(
        lines[1].trim_start_matches('|').trim_start().ends_with(':')
            || lines[1]
                .split('|')
                .nth(1)
                .unwrap_or("")
                .trim()
                .ends_with(':'),
        "right alignment should move with 价格 column:\n{after_col}"
    );
    assert!(
        lines[2].find("12").unwrap() < lines[2].find("苹果").unwrap(),
        "body cells did not move with column:\n{after_col}"
    );

    // Single undo restores the original column order.
    assert!(eng.undo());
    let undone_col = eng.to_markdown();
    assert!(
        undone_col.lines().next().unwrap().find("名称").unwrap()
            < undone_col.lines().next().unwrap().find("价格").unwrap()
    );
}

#[test]
fn table_select_single_row_and_column_copies_formatted_markdown_and_html() {
    let md = "\
| 名称 | 数量 | 说明 |
| :--- | :---: | ---: |
| **苹果** | `3` | [详情](https://example.com) |
| *香蕉* | 5 | 普通 |
";
    let mut eng = ProseEngine::from_markdown(md);
    let table_pos = 0usize;

    // 1. Select single body row (row 1) -> CellSelection covers whole row, copies formatted Markdown & HTML
    assert!(eng.select_table_row(table_pos, 1));
    let row_sel = eng
        .selection()
        .as_custom::<CellSelection>()
        .expect("row selection must be a CellSelection");
    assert!(row_sel.is_row_selection());
    assert_eq!(row_sel.cell_positions().len(), 3);
    let row_md = eng.selected_markdown();
    assert_eq!(row_md, "| **苹果** | `3` | [详情](https://example.com) |");
    let row_html = eng.selected_html();
    assert!(
        row_html.contains("<strong>苹果</strong>") && row_html.contains("<code>3</code>"),
        "expected formatted HTML for body row, got: {row_html}"
    );
    assert_eq!(eng.selected_text(), "苹果\t3\t详情");

    // 2. Select header row (row 0) -> CellSelection covers header row
    assert!(eng.select_table_row(table_pos, 0));
    let hdr_sel = eng
        .selection()
        .as_custom::<CellSelection>()
        .expect("header row selection must be a CellSelection");
    assert!(hdr_sel.is_row_selection());
    let hdr_md = eng.selected_markdown();
    assert!(
        hdr_md.contains("名称") && hdr_md.contains("数量") && hdr_md.contains("说明"),
        "expected header cells in copied markdown, got: {hdr_md}"
    );

    // 3. Select single column (col 0) -> CellSelection covers whole column, copies valid GFM table
    assert!(eng.select_table_col(table_pos, 0));
    let col_sel = eng
        .selection()
        .as_custom::<CellSelection>()
        .expect("column selection must be a CellSelection");
    assert!(col_sel.is_col_selection());
    assert_eq!(col_sel.cell_positions().len(), 3);
    let col_md = eng.selected_markdown();
    assert!(
        col_md.contains("名称") && col_md.contains("**苹果**") && col_md.contains("*香蕉*"),
        "expected formatted GFM column markdown, got:\n{col_md}"
    );
    assert!(
        col_md.contains("---"),
        "expected GFM table separator in single-column copy, got:\n{col_md}"
    );
    let col_html = eng.selected_html();
    assert!(
        col_html.contains("<strong>苹果</strong>") && col_html.contains("<em>香蕉</em>"),
        "expected formatted HTML for single column, got: {col_html}"
    );

    // 4. Extend column selection (Shift+Click col 1 from anchor col 0) -> selects cols 0..=1 (6 cells)
    assert_eq!(eng.table_selection_anchor_col(table_pos), Some(0));
    assert!(eng.select_table_col_range(table_pos, 0, 1));
    let multi_col = eng
        .selection()
        .as_custom::<CellSelection>()
        .expect("multi-column selection must be a CellSelection");
    assert!(multi_col.is_col_selection());
    assert_eq!(multi_col.cell_positions().len(), 6);
    let multi_col_md = eng.selected_markdown();
    assert!(
        multi_col_md.contains("名称")
            && multi_col_md.contains("数量")
            && multi_col_md.contains("**苹果**")
            && multi_col_md.contains("`3`")
            && !multi_col_md.contains("说明"),
        "expected 2-column formatted GFM table, got:\n{multi_col_md}"
    );

    // 5. Extend row selection (Shift+Click row 2 from anchor row 1) -> selects rows 1..=2 (6 cells)
    assert!(eng.select_table_row(table_pos, 1));
    assert_eq!(eng.table_selection_anchor_row(table_pos), Some(1));
    assert!(eng.select_table_row_range(table_pos, 1, 2));
    let multi_row = eng
        .selection()
        .as_custom::<CellSelection>()
        .expect("multi-row selection must be a CellSelection");
    assert!(multi_row.is_row_selection());
    assert_eq!(multi_row.cell_positions().len(), 6);
    let multi_row_md = eng.selected_markdown();
    assert_eq!(
        multi_row_md,
        "| **苹果** | `3` | [详情](https://example.com) |\n| *香蕉* | 5 | 普通 |"
    );

    // 6. Non-contiguous multi-column (cols 0 and 2, skipping col 1) -> formatted 2-col GFM table, HTML, and TSV
    let non_contig_col_md = eng.table_multi_markdown(table_pos, false, &[2, 0]);
    assert_eq!(
        non_contig_col_md,
        "| 名称 | 说明 |\n| :--- | ---: |\n| **苹果** | [详情](https://example.com) |\n| *香蕉* | 普通 |"
    );
    let non_contig_col_html = eng.table_multi_html(table_pos, false, &[0, 2]);
    assert!(
        non_contig_col_html.contains("<strong>苹果</strong>")
            && non_contig_col_html.contains("普通")
            && !non_contig_col_html.contains("数量"),
        "expected 2-column HTML without skipped column, got: {non_contig_col_html}"
    );
    assert_eq!(
        eng.table_multi_text(table_pos, false, &[0, 2]),
        "名称\t说明\n苹果\t详情\n香蕉\t普通"
    );

    // 7. Non-contiguous multi-row including header (rows 0 and 2, skipping row 1) -> valid GFM table
    let non_contig_row_md = eng.table_multi_markdown(table_pos, true, &[0, 2]);
    assert_eq!(
        non_contig_row_md,
        "| 名称 | 数量 | 说明 |\n| :--- | :---: | ---: |\n| *香蕉* | 5 | 普通 |"
    );
}
