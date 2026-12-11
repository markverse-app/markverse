//! Slash menu block catalog, localized labels/descriptions, and table command metadata.

pub struct BlockEntry {
    pub group: &'static str,
    pub icon: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub keywords: &'static str,
    pub hint: &'static str,
    pub prefix: &'static str,
    pub suffix: &'static str,
}

pub const BLOCKS: [BlockEntry; 15] = [
    BlockEntry {
        group: "基础块",
        icon: "paragraph",
        title: "普通段落",
        description: "开始书写普通正文",
        keywords: "普通段落 paragraph p text",
        hint: if cfg!(target_os = "macos") {
            "⌘0"
        } else {
            "Ctrl+0"
        },
        prefix: "",
        suffix: "",
    },
    BlockEntry {
        group: "基础块",
        icon: "h1",
        title: "标题 1",
        description: "文档主标题或大章节",
        keywords: "一级标题 标题1 heading 1 h1 title",
        hint: if cfg!(target_os = "macos") {
            "⌘1"
        } else {
            "Ctrl+1"
        },
        prefix: "# ",
        suffix: "",
    },
    BlockEntry {
        group: "基础块",
        icon: "h2",
        title: "标题 2",
        description: "小节标题，自动收录大纲",
        keywords: "二级标题 标题2 heading 2 h2",
        hint: if cfg!(target_os = "macos") {
            "⌘2"
        } else {
            "Ctrl+2"
        },
        prefix: "## ",
        suffix: "",
    },
    BlockEntry {
        group: "基础块",
        icon: "h3",
        title: "标题 3",
        description: "次级段落小标题",
        keywords: "三级标题 标题3 heading 3 h3",
        hint: if cfg!(target_os = "macos") {
            "⌘3"
        } else {
            "Ctrl+3"
        },
        prefix: "### ",
        suffix: "",
    },
    BlockEntry {
        group: "列表",
        icon: "list",
        title: "无序列表",
        description: "要点符号列表，支持嵌套",
        keywords: "无序列表 bullet list ul",
        hint: "-",
        prefix: "- ",
        suffix: "",
    },
    BlockEntry {
        group: "列表",
        icon: "numbered-list",
        title: "有序列表",
        description: "自动递增编号的步骤列表",
        keywords: "有序列表 numbered list ol",
        hint: "1.",
        prefix: "1. ",
        suffix: "",
    },
    BlockEntry {
        group: "基础块",
        icon: "quote",
        title: "引用块",
        description: "引用摘录，支持 [!TIP] 提示卡片",
        keywords: "引用 quote blockquote callout tip note",
        hint: ">",
        prefix: "> ",
        suffix: "",
    },
    BlockEntry {
        group: "插入",
        icon: "code",
        title: "代码块",
        description: "带行号与语法高亮的代码卡片",
        keywords: "代码块 code block fence",
        hint: "```",
        prefix: "```\n",
        suffix: "\n```",
    },
    BlockEntry {
        group: "列表",
        icon: "task-list",
        title: "任务列表",
        description: "可点击勾选的待办清单",
        keywords: "任务列表 待办 task list todo check",
        hint: "[]",
        prefix: "- [ ] ",
        suffix: "",
    },
    BlockEntry {
        group: "插入",
        icon: "divider",
        title: "水平分割线",
        description: "在章节之间插入极细水平线",
        keywords: "分割线 水平分割线 divider hr rule line",
        hint: "---",
        prefix: "---",
        suffix: "",
    },
    BlockEntry {
        group: "插入",
        icon: "table",
        title: "表格",
        description: "可原地编辑的多列结构化表格",
        keywords: "表格 table grid",
        hint: "| |",
        prefix: "| 列 1 | 列 2 |\n| --- | --- |\n| ",
        suffix: " |  |",
    },
    BlockEntry {
        group: "插入",
        icon: "image",
        title: "图片",
        description: "从本地选择图片并按配置存储或上传 S3",
        keywords: "图片 图像 image img photo picture",
        hint: "![ ]",
        prefix: "![图片](",
        suffix: ")",
    },
    BlockEntry {
        group: "插入",
        icon: "sparkles",
        title: "AI 写作",
        description: "根据上下文起草段落、整理结构或生成表格",
        keywords: "ai 写作 起草 续写 润色 助手 write draft sparkles",
        #[cfg(target_os = "macos")]
        hint: "⇧⌘K",
        #[cfg(not(target_os = "macos"))]
        hint: "Ctrl+Shift+K",
        prefix: "",
        suffix: "",
    },
    BlockEntry {
        group: "插入",
        icon: "math",
        title: "数学公式",
        description: "LaTeX 块级公式，支持实时 2D 排版预览",
        keywords: "数学公式 公式 math latex equation formula $$ tex",
        hint: "$$",
        prefix: "$$\n",
        suffix: "\n$$",
    },
    BlockEntry {
        group: "插入",
        icon: "diagram",
        title: "Mermaid 图表",
        description: "流程图、时序图、状态图、类图等原生矢量图表",
        keywords: "mermaid 图表 流程图 时序图 状态图 类图 diagram flowchart sequence state chart",
        hint: "mmd",
        prefix: "```mermaid\n",
        suffix: "\n```",
    },
];

/// Display order for the grouped `/` Slash Menu (Pinned AI -> Style -> Lists -> Insert),
/// preserving `BLOCKS` indices and top Style muscle-memory positions.
pub(super) const SLASH_ORDER: [usize; 15] = [12, 0, 1, 2, 3, 6, 4, 5, 8, 11, 7, 13, 14, 10, 9];

pub fn localized_block_group(index: usize, lang: crate::preferences::UiLanguage) -> &'static str {
    let t = crate::i18n::t(lang);
    match BLOCKS.get(index).map(|b| b.group).unwrap_or("") {
        "基础块" => t.slash_group_basic,
        "列表" => t.slash_group_list,
        "插入" => t.slash_group_insert,
        other => other,
    }
}

pub fn localized_block_title(index: usize, lang: crate::preferences::UiLanguage) -> &'static str {
    let t = crate::i18n::t(lang);
    match index {
        0 => t.block_p_title,
        1 => t.ph_heading_1,
        2 => t.ph_heading_2,
        3 => t.ph_heading_3,
        4 => t.block_ul_title,
        5 => t.block_ol_title,
        6 => t.block_quote_title,
        7 => t.block_code_title,
        8 => t.block_task_title,
        9 => t.block_hr_title,
        10 => t.block_table_title,
        11 => t.block_image_title,
        12 => t.block_ai_title,
        13 => t.block_math_title,
        14 => t.block_mermaid_title,
        _ => BLOCKS.get(index).map(|b| b.title).unwrap_or(""),
    }
}

pub fn localized_block_desc(index: usize, lang: crate::preferences::UiLanguage) -> &'static str {
    let t = crate::i18n::t(lang);
    match index {
        0 => t.block_p_desc,
        1 => t.block_h1_desc,
        2 => t.block_h2_desc,
        3 => t.block_h3_desc,
        4 => t.block_ul_desc,
        5 => t.block_ol_desc,
        6 => t.block_quote_desc,
        7 => t.block_code_desc,
        8 => t.block_task_desc,
        9 => t.block_hr_desc,
        10 => t.block_table_desc,
        11 => t.block_image_desc,
        12 => t.block_ai_desc,
        13 => t.block_math_desc,
        14 => t.block_mermaid_desc,
        _ => BLOCKS.get(index).map(|b| b.description).unwrap_or(""),
    }
}

pub fn localized_table_op(op: usize, lang: crate::preferences::UiLanguage) -> &'static str {
    let t = crate::i18n::t(lang);
    match op {
        0 => t.table_op_row_below,
        1 => t.table_op_row_above,
        2 => t.table_op_row_delete,
        3 => t.table_op_col_right,
        4 => t.table_op_col_left,
        5 => t.table_op_col_delete,
        6 => t.table_op_align_left,
        7 => t.table_op_align_center,
        8 => t.table_op_align_right,
        _ => TABLE_OPS.get(op).map(|b| b.1).unwrap_or(""),
    }
}

/// Table operations, offered by the format menu while the caret is in a
/// table. Indices passed to `block` start at `BLOCKS.len()`.
pub const TABLE_OPS: [(&str, &str); 9] = [
    ("plus", "表格：下方插入行"),
    ("plus", "表格：上方插入行"),
    ("minus", "表格：删除当前行"),
    ("plus", "表格：右侧插入列"),
    ("plus", "表格：左侧插入列"),
    ("minus", "表格：删除当前列"),
    ("list", "表格：本列左对齐"),
    ("list", "表格：本列居中"),
    ("list", "表格：本列右对齐"),
];
