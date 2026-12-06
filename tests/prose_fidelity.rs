//! Visual editing keeps the Markdown source the user wrote: untouched blocks
//! keep their exact bytes, constructs the editor does not model survive, and
//! edited blocks are written so they read back as edited.

use markverse::prose_engine::ProseEngine;
use serde_json::Value;

/// Hand-written Markdown in the many spellings real notes use.
const FIXTURE: &str = "---\r\ntitle: 笔记\r\ntags: [a, b]\r\n---\r\n\r\nTitle\r\n=====\r\n\r\n# 标题 ###\r\n\r\n* star bullet\r\n* second\r\n\r\n3) third\r\n4) fourth\r\n\r\n__bold__ and _it_, a_b_c, ~/path, a < b, [x] and $5 or $10.\r\n\r\nsee [docs][ref] and a note[^1] and $a_1*b$ and ==mark==.\r\n\r\n> [!TIP]\r\n> 提示内容\r\n\r\n<details>\r\n<summary>more</summary>\r\n\r\nhidden\r\n</details>\r\n\r\n| a   | b |\r\n|:----|--:|\r\n| 1   | 2 |\r\n\r\n~~~python\r\nprint('x')\r\n~~~\r\n\r\n***\r\n\r\nline with two spaces  \r\nnext\r\n\r\n$$\r\nE = mc^2\r\n$$\r\n\r\n[ref]: https://example.com \"Example\"\r\n[^1]: The note.\r\n";

const CASES: &[&str] = &[
    "---\ntitle: x\n---\n\nbody\n",
    "* a\n* b\n",
    "__bold__ and _it_\n",
    "Title\n=====\n",
    "see [t][ref]\n\n[ref]: https://e.com\n",
    "a[^1]\n\n[^1]: note\n",
    "<details>\n<summary>s</summary>\n\nx\n</details>\n",
    "$a_1*b$\n",
    "==mark==\n",
    "path ~/x and a_b_c, a < b [x]\n",
    "3) c\n4) d\n",
    "a\r\nb\r\n",
    "> [!TIP]\n> hi\n",
    "<!-- comment -->\n\ntext\n",
    "\n\nleading blank lines\n\n\n",
    "no trailing newline",
];

#[test]
fn unedited_documents_are_written_back_byte_for_byte() {
    for source in CASES.iter().copied().chain([FIXTURE]) {
        let mut engine = ProseEngine::from_markdown(source);
        assert_eq!(engine.load_error(), None, "{source:?}");
        assert_eq!(engine.to_markdown(), source, "rewrote {source:?}");
    }
}

#[test]
fn editing_one_block_keeps_every_other_block_byte_for_byte() {
    let mut engine = ProseEngine::from_markdown(FIXTURE);
    assert!(engine.select_text_match("third", 0));
    assert!(engine.insert_text("THIRD"));
    let out = engine.to_markdown();
    // Only the edited list is written fresh (and preserves its `)` delimiter);
    // every other block keeps its exact bytes and CRLF endings.
    let expected = FIXTURE.replace("3) third\r\n4) fourth", "3) THIRD\r\n4) fourth");
    assert_eq!(out, expected);
    for kept in [
        "---\r\ntitle: 笔记\r\ntags: [a, b]\r\n---",
        "Title\r\n=====",
        "# 标题 ###",
        "* star bullet\r\n* second",
        "__bold__ and _it_, a_b_c, ~/path, a < b, [x] and $5 or $10.",
        "see [docs][ref] and a note[^1] and $a_1*b$ and ==mark==.",
        "> [!TIP]\r\n> 提示内容",
        "<details>\r\n<summary>more</summary>\r\n\r\nhidden\r\n</details>",
        "| a   | b |\r\n|:----|--:|\r\n| 1   | 2 |",
        "~~~python\r\nprint('x')\r\n~~~",
        "***",
        "line with two spaces  \r\nnext",
        "$$\r\nE = mc^2\r\n$$",
        "[ref]: https://example.com \"Example\"\r\n[^1]: The note.\r\n",
    ] {
        assert!(out.contains(kept), "lost {kept:?} in:\n{out}");
    }
}

#[test]
fn edited_paragraphs_keep_plain_text_unescaped() {
    let source = "path ~/x and a_b_c, a < b [x]\n";
    let mut engine = ProseEngine::from_markdown(source);
    assert!(engine.select_text_match("path", 0));
    assert!(engine.insert_text("Path"));
    assert_eq!(engine.to_markdown(), "Path ~/x and a_b_c, a < b [x]\n");
}

#[test]
fn edited_paragraphs_keep_their_inline_source_constructs() {
    let source = "see [docs][ref] and a note[^1] and $a_1*b$ and <kbd>K</kbd>.\n\n[ref]: https://example.com\n\n[^1]: The note.\n";
    let mut engine = ProseEngine::from_markdown(source);
    assert!(engine.select_text_match("see", 0));
    assert!(engine.insert_text("See"));
    let out = engine.to_markdown();
    assert_eq!(out, source.replacen("see", "See", 1), "{out}");
}

#[test]
fn a_changed_reference_link_url_is_written_inline() {
    let source = "see [docs][ref]\n\n[ref]: https://example.com\n";
    let mut engine = ProseEngine::from_markdown(source);
    assert!(engine.select_text_match("docs", 0));
    assert!(engine.run_command(
        "setLink",
        serde_json::json!({ "href": "https://new.example" })
    ));
    let out = engine.to_markdown();
    assert!(
        out.starts_with("see [docs](https://new.example)\n"),
        "{out}"
    );
    assert!(out.contains("[ref]: https://example.com"), "{out}");
}

#[test]
fn highlights_read_and_write_as_double_equals() {
    let mut engine = ProseEngine::from_markdown("plain words\n");
    assert!(engine.select_text_match("words", 0));
    assert!(engine.run_command("toggleHighlight", Value::Null));
    assert_eq!(engine.to_markdown(), "plain ==words==\n");

    let mut engine = ProseEngine::from_markdown("a ==mark== b\n");
    assert!(engine.select_text_match("mark", 0));
    assert!(engine.is_mark_active("highlight"));
}

#[test]
fn empty_paragraphs_do_not_change_the_source() {
    let source = "# Title\n\nbody\n";
    let mut engine = ProseEngine::from_markdown(source);
    assert!(engine.select_text_match("Title", 0));
    let end = engine.selection().to();
    assert!(engine.set_text_selection(end, end));
    assert!(engine.handle_key("Enter"));
    assert_eq!(engine.to_markdown(), source);
}

#[test]
fn undoing_an_edit_restores_the_original_bytes() {
    let mut engine = ProseEngine::from_markdown(FIXTURE);
    assert!(engine.select_text_match("third", 0));
    assert!(engine.insert_text("THIRD"));
    assert_ne!(engine.to_markdown(), FIXTURE);
    assert!(engine.undo());
    assert_eq!(engine.to_markdown(), FIXTURE);
}

#[test]
fn moving_a_block_keeps_both_blocks_bytes() {
    let source = "* one\n* two\n\n__bold__ para\n";
    let mut engine = ProseEngine::from_markdown(source);
    assert!(engine.move_top_block(1, true));
    let out = engine.to_markdown();
    assert!(out.starts_with("__bold__ para\n\n* one\n* two"), "{out}");
}

#[test]
fn replace_markdown_is_one_undoable_step_and_preserves_prior_history() {
    let source = "hello world\n";
    let mut engine = ProseEngine::from_markdown(source);
    assert!(engine.select_text_match("world", 0));
    assert!(engine.insert_text("MarkVerse"));
    assert_eq!(engine.to_markdown(), "hello MarkVerse\n");

    // Simulate Find/Replace All or Reload in visual mode.
    assert!(engine.replace_markdown("hi MarkVerse\n"));
    assert_eq!(engine.to_markdown(), "hi MarkVerse\n");

    // First undo reverts the replace; second undo reverts the earlier edit.
    assert!(engine.undo());
    assert_eq!(engine.to_markdown(), "hello MarkVerse\n");
    assert!(engine.undo());
    assert_eq!(engine.to_markdown(), "hello world\n");
}

#[test]
fn document_undo_is_bounded_and_changed_span_handles_utf8() {
    use markverse::document::{Document, MAX_UNDO_BYTES, changed_span};

    let (start, old_end, new_end) = changed_span("你好世界", "你好宇宙");
    assert_eq!(&"你好世界"[start..old_end], "世界");
    assert_eq!(&"你好宇宙"[start..new_end], "宇宙");

    // Repeated large replacements must not grow undo history without bound.
    let mut doc = Document::new("a".repeat(2 * 1024 * 1024));
    for i in 0..40 {
        let len = doc.source().len();
        let ch = if i % 2 == 0 { "b" } else { "a" };
        doc.replace(0..len, &ch.repeat(2 * 1024 * 1024)).unwrap();
    }
    let mut undos = 0;
    while doc.undo() {
        undos += 1;
    }
    assert!(
        undos <= MAX_UNDO_BYTES / (4 * 1024 * 1024) + 1,
        "undo history was not bounded: {undos} large entries retained"
    );
}

#[test]
fn typing_ascii_punctuation_is_not_rewritten_by_smart_typography() {
    let mut engine = ProseEngine::from_markdown("");
    for ch in "run --flag ... \"hi\" 1/2".chars() {
        assert!(engine.insert_text(&ch.to_string()));
    }
    assert_eq!(engine.to_markdown(), "run --flag ... \"hi\" 1/2\n");
}

#[test]
fn table_column_alignment_works_and_undoes_in_one_step() {
    let source = "| a | b |\n| --- | --- |\n| 1 | 2 |\n";
    let mut engine = ProseEngine::from_markdown(source);
    assert!(engine.select_text_match("b", 0));
    assert!(engine.set_table_column_align("right"));
    let aligned = engine.to_markdown();
    assert!(aligned.contains("| --- | ---: |"), "{aligned}");
    assert!(engine.undo());
    assert_eq!(engine.to_markdown(), source);
}

#[test]
fn editing_inside_a_callout_keeps_the_callout_tag_unescaped() {
    let source = "> [!TIP]\n> hello world\n";
    let mut engine = ProseEngine::from_markdown(source);
    assert!(engine.select_text_match("world", 0));
    assert!(engine.insert_text("MarkVerse"));
    assert_eq!(engine.to_markdown(), "> [!TIP]\n> hello MarkVerse\n");
}

#[test]
fn copying_plain_or_code_text_does_not_escape_and_paste_plain_text_is_literal() {
    let mut engine = ProseEngine::from_markdown("use foo_bar_baz here\n");
    assert!(engine.select_text_match("foo_bar_baz", 0));
    assert_eq!(engine.selected_markdown(), "foo_bar_baz");

    let mut code = ProseEngine::from_markdown("```rs\nlet a_b = c * d;\n```\n");
    assert!(code.select_text_match("a_b = c * d", 0));
    assert_eq!(code.selected_markdown(), "a_b = c * d");

    let mut plain = ProseEngine::from_markdown("");
    assert!(plain.paste_text("foo_bar_baz"));
    assert_eq!(plain.to_markdown(), "foo_bar_baz\n");

    let mut literal = ProseEngine::from_markdown("");
    assert!(literal.paste_plain_text("**not bold**"));
    assert_eq!(literal.to_markdown(), "\\*\\*not bold\\*\\*\n");
}

#[test]
fn backspace_at_heading_start_after_html_block_never_merges_into_html() {
    let source = "</div>\n\n## 为什么选择 MarkVerse?\n";
    let mut engine = ProseEngine::from_markdown(source);
    assert!(engine.select_text_match("为什么选择", 0));
    let start = engine.selection().from();
    assert!(engine.set_text_selection(start, start));
    // First Backspace converts H2 -> paragraph without touching `</div>`.
    assert!(engine.delete_backward());
    let after_first = engine.to_markdown();
    assert_eq!(after_first, "</div>\n\n为什么选择 MarkVerse?\n");
    // Second Backspace at start of paragraph stops at the raw HTML boundary.
    assert!(!engine.delete_backward());
    assert_eq!(engine.to_markdown(), "</div>\n\n为什么选择 MarkVerse?\n");
}

#[test]
fn backspace_at_heading_start_below_image_peels_heading_before_touching_image() {
    let source = "![MarkVerse](resources/icon.png)\n\n# MarkVerse\n";
    let mut engine = ProseEngine::from_markdown(source);
    assert!(engine.select_text_match("MarkVerse", 0));
    let start = engine.selection().from();
    assert!(engine.set_text_selection(start, start));
    // While still a heading, adjacent_image_block must NOT intercept Backspace.
    assert_eq!(engine.adjacent_image_block(false), None);
    // First Backspace peels `# MarkVerse` -> plain paragraph, keeping the image intact.
    assert!(engine.delete_backward());
    assert_eq!(
        engine.to_markdown(),
        "![MarkVerse](resources/icon.png)\n\nMarkVerse\n"
    );
    // Now that it is a plain paragraph at offset 0, adjacent_image_block detects the image above.
    assert!(engine.adjacent_image_block(false).is_some());
}

#[test]
fn copy_as_html_and_smart_html_paste() {
    let engine =
        ProseEngine::from_markdown("# 标题\n\n一段 **加粗** 和 [链接](https://example.com)。\n");
    let html = engine.selected_html();
    assert!(html.contains("<h1>标题</h1>"), "got: {html}");
    assert!(html.contains("<strong>加粗</strong>"), "got: {html}");
    assert!(html.contains("href=\"https://example.com\""), "got: {html}");

    let mut target = ProseEngine::from_markdown("");
    assert!(
        target.paste_text("<h2>粘贴标题</h2><p>包含 <strong>粗体</strong> 与 <em>斜体</em></p>")
    );
    let md = target.to_markdown();
    assert!(md.contains("## 粘贴标题"), "got: {md}");
    assert!(md.contains("**粗体**"), "got: {md}");
    assert!(md.contains("*斜体*"), "got: {md}");

    // Raw HTML passthrough blocks must emit real HTML, never escaped `<pre><code>` blocks.
    let with_raw_html = ProseEngine::from_markdown(
        "---\ntitle: demo\n---\n\n<div align=\"center\">\n\n# MarkVerse\n\n</div>\n",
    );
    let raw_html = with_raw_html.selected_html();
    assert!(
        raw_html.contains("<div align=\"center\">"),
        "got: {raw_html}"
    );
    assert!(!raw_html.contains("language-html"), "got: {raw_html}");
    assert!(!raw_html.contains("title: demo"), "got: {raw_html}");
}

#[test]
fn pasting_tsv_from_spreadsheet_creates_gfm_table() {
    let mut engine = ProseEngine::from_markdown("");
    assert!(engine.paste_text(
        "功能\t快捷键\t状态\n命令面板\tCtrl+P\t已完成\n全文搜索\tCtrl+Shift+F\t已完成\n"
    ));
    let md = engine.to_markdown();
    assert!(md.contains("| 功能 | 快捷键 | 状态 |"), "got: {md}");
    assert!(md.contains("| 命令面板 | Ctrl+P | 已完成 |"), "got: {md}");
    assert!(engine.undo());
    assert!(engine.is_empty());
}

#[test]
fn wikilink_detection_handles_plain_alias_and_heading_targets() {
    let mut engine = ProseEngine::from_markdown("参考 [[架构说明|Architecture]] 与 [[#概述]]。\n");
    assert!(engine.select_text_match("架构说明", 0));
    let pos = engine.selection().from();
    assert_eq!(engine.wikilink_at(pos).as_deref(), Some("架构说明"));

    assert!(engine.select_text_match("#概述", 0));
    let pos2 = engine.selection().from();
    assert_eq!(engine.wikilink_at(pos2).as_deref(), Some("#概述"));
}

#[test]
fn footnote_reference_detection_and_definition_lookup() {
    let mut engine =
        ProseEngine::from_markdown("这是一段正文[^note1]。\n\n[^note1]: 这是脚注说明。\n");
    assert!(engine.select_text_match("note1", 0));
    let pos = engine.selection().from();
    assert_eq!(engine.footnote_at(pos).as_deref(), Some("note1"));
    assert!(engine.find_footnote_definition("note1").is_some());
    assert!(engine.find_footnote_definition("missing").is_none());
}

#[test]
fn table_enter_adds_row_and_shift_enter_keeps_pipe_table_with_br() {
    let mut engine = ProseEngine::from_markdown("| a | b |\n| --- | --- |\n| 1 | 2 |\n");
    assert!(engine.select_text_match("1", 0));
    engine.move_horizontal(true, false);
    assert!(engine.handle_key("Enter"));
    assert!(engine.insert_text("3"));
    let md = engine.to_markdown();
    assert!(
        !md.contains("<table"),
        "Enter must not degrade pipe table to HTML: {md}"
    );
    assert!(
        md.contains("| 3 |  |"),
        "Enter should add a row and place caret in its first cell: {md}"
    );

    let mut engine2 = ProseEngine::from_markdown("| a | b |\n| --- | --- |\n| 1 | 2 |\n");
    assert!(engine2.select_text_match("1", 0));
    engine2.move_horizontal(true, false);
    assert!(engine2.handle_key("Shift-Enter"));
    assert!(engine2.insert_text("line2"));
    let md2 = engine2.to_markdown();
    assert!(
        !md2.contains("<table"),
        "Shift-Enter must not degrade pipe table to HTML: {md2}"
    );
    assert!(
        md2.contains("| 1<br>line2 | 2 |"),
        "Shift-Enter should emit <br> in pipe table: {md2}"
    );
}

#[test]
fn slash_menu_only_opens_in_empty_ordinary_paragraph() {
    let empty = ProseEngine::from_markdown("");
    assert!(empty.can_open_slash());

    let mut in_table = ProseEngine::from_markdown("| a | b |\n| --- | --- |\n|  | x |\n");
    assert!(in_table.select_text_match("x", 0));
    in_table.handle_key("Shift-Tab");
    assert!(
        !in_table.can_open_slash(),
        "slash must not open inside a table cell"
    );

    let mut in_quote = ProseEngine::from_markdown("> a\n");
    assert!(in_quote.select_text_match("a", 0));
    in_quote.delete_selection();
    assert!(
        !in_quote.can_open_slash(),
        "slash must not open inside a blockquote"
    );
}

#[test]
fn edited_blocks_preserve_bullet_marker_tilde_fence_and_code_info_suffix() {
    let mut star = ProseEngine::from_markdown("* one\n* two\n");
    assert!(star.select_text_match("two", 0));
    star.move_horizontal(true, false);
    star.insert_text("!");
    assert_eq!(star.to_markdown(), "* one\n* two!\n");

    let mut plus = ProseEngine::from_markdown("+ alpha\n+ beta\n");
    assert!(plus.select_text_match("beta", 0));
    plus.move_horizontal(true, false);
    plus.insert_text("!");
    assert_eq!(plus.to_markdown(), "+ alpha\n+ beta!\n");

    let mut tilde = ProseEngine::from_markdown("~~~python\nprint(1)\n~~~\n");
    assert!(tilde.select_text_match("1", 0));
    tilde.insert_text("2");
    assert_eq!(tilde.to_markdown(), "~~~python\nprint(2)\n~~~\n");

    let mut info = ProseEngine::from_markdown("```rust title=\"a.rs\" {1}\nfn x() {}\n```\n");
    assert!(info.select_text_match("x", 0));
    info.insert_text("y");
    assert_eq!(
        info.to_markdown(),
        "```rust title=\"a.rs\" {1}\nfn y() {}\n```\n"
    );
}

#[test]
fn inline_image_in_paragraph_does_not_drift_search_or_word_offsets() {
    let mut engine = ProseEngine::from_markdown("![img](a.png \"t\") end\n");
    assert!(engine.select_text_match("end", 0));
    engine.move_horizontal(true, false);
    engine.insert_text("!");
    assert_eq!(engine.to_markdown(), "![img](a.png \"t\") end!\n");
}

#[test]
fn cjk_bold_input_rule_triggers_immediately_after_hanzi() {
    let mut engine = ProseEngine::from_markdown("");
    for ch in "中文**粗**".chars() {
        engine.insert_text(&ch.to_string());
    }
    assert_eq!(engine.to_markdown(), "中文**粗**\n");
}
