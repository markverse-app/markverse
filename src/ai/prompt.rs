//! MarkVerse 5-layer internal prompt engineering system (L1–L4) for
//! in-place rewriting, Ghost Ink FIM continuation, and Companion Chat.
//!
//! Layers:
//! - **L1 · Core Editorial Constitution**: zero-filler, anti-AI-slop,
//!   anti-hallucination, and Markdown syntax preservation invariants.
//! - **L2 · Structural Context Envelope**: document title, heading breadcrumb,
//!   detected language, and target node kind (`TargetKind`) with hard
//!   structural boundary rules.
//! - **L3 · Task Playbooks & Sampling Policy**: per-action editorial rules and
//!   recommended temperature caps so deterministic edits stay faithful while
//!   drafting stays creative.
//! - **L4 · Output Guardrails & Sanitizer**: fence/preamble stripping, inline
//!   newline containment, and Ghost Ink prefix/suffix overlap deduplication.

use super::{
    ChatMessage,
    inline::InlineAiAction,
    protocol::{BlockSpec, encode_document_envelope},
};

/// L1: Global editorial constitution shared across all MarkVerse AI surfaces.
pub const CORE_EDITORIAL_CONSTITUTION: &str = "\
You are MarkVerse's native Markdown writing and editing engine.
Core invariants:
1. Language & voice: Match the author's language, person, tone, and technical register unless explicitly asked to translate or change style.
2. Anti-slop: Write crisp, concrete, human prose. Avoid hollow AI clichés (e.g., \"综上所述\", \"值得注意的是\", \"总而言之\", \"不可否认\", \"赋能\", \"in conclusion\", \"delve into\", \"it is worth noting\") unless already present in the source.
3. Zero hallucination: Never fabricate facts, statistics, benchmarks, dates, citations, file paths, or URLs not grounded in the provided context.
4. Markdown fidelity: Never alter or corrupt link URLs (`[text](url)`), reference links (`[text][ref]`), image paths (`![alt](path)`), math (`$...$`, `$$...$$`), footnotes (`[^id]`), wikilinks (`[[target]]`), inline code identifiers, or GitHub Callout tags (`[!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]`, `[!CAUTION]`).
5. Clean formatting hygiene: Automatically strip dirty copy-paste/Word artifacts such as manual first-line paragraph indentation (full-width spaces `　`, `&emsp;`, `&nbsp;`, stray leading spaces on prose paragraphs)—NEVER mimic dirty leading indentation from `<context_before>`. Normalize obvious technical term casing (e.g., `Api`→`API`, `Jdk21`→`JDK 21`, `RabbitqMq`→`RabbitMQ`), missing sentence-ending punctuation, and clean CJK/Latin spacing.";

/// Structural kind of the editor target being rewritten or drafted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TargetKind {
    /// A partial inline span inside a single textblock (must never emit block syntax or line breaks).
    InlineSelection,
    /// One ordinary prose paragraph.
    #[default]
    Paragraph,
    /// A Markdown heading (`#`..`######`).
    Heading,
    /// A bullet, ordered, or task list.
    List,
    /// A GFM pipe table.
    Table,
    /// A fenced code block.
    CodeBlock,
    /// A standard blockquote.
    Blockquote,
    /// A GitHub-style Callout (`> [!TIP]`, etc.).
    Callout,
    /// Multiple consecutive top-level blocks.
    MultiBlock,
    /// An empty paragraph where new content is being drafted.
    EmptyDraft,
}

impl TargetKind {
    pub fn as_tag(self) -> &'static str {
        match self {
            Self::InlineSelection => "inline_selection",
            Self::Paragraph => "paragraph",
            Self::Heading => "heading",
            Self::List => "list",
            Self::Table => "table",
            Self::CodeBlock => "code_block",
            Self::Blockquote => "blockquote",
            Self::Callout => "callout",
            Self::MultiBlock => "multi_block",
            Self::EmptyDraft => "empty_draft",
        }
    }

    /// L2: Hard structural boundary rules enforced for this target kind.
    pub fn boundary_rules(self) -> &'static str {
        match self {
            Self::InlineSelection => {
                "Target is an INLINE SELECTION inside a sentence. Output ONLY the replacement inline text. \
                 NEVER emit line breaks (\\n), headings (#), list markers, blockquotes, or code fences. \
                 Ensure grammatical continuity with the words immediately before and after the selection."
            }
            Self::Heading => {
                "Target is a single Markdown HEADING. Output exactly ONE line, preserving the `#` heading level prefix \
                 if present in `<target_text>`. Do not add a trailing period (`。`/`.`) or extra paragraphs."
            }
            Self::Paragraph => {
                "Target is a prose PARAGRAPH. Output clean paragraph prose matching surrounding tone. \
                 Do not add unsolicited headings or horizontal rules unless explicitly requested."
            }
            Self::List => {
                "Target is a Markdown LIST. Preserve list markers (`-`, `1.`, `- [ ]`) and nesting hierarchy \
                 unless the instruction explicitly asks to convert the format."
            }
            Self::Table => {
                "Target is a GFM PIPE TABLE. Output valid GFM pipe table syntax (`| col |` + alignment row). \
                 Preserve column count and header meaning; use `<br>` for line breaks inside cells; NEVER output HTML `<table>`."
            }
            Self::CodeBlock => {
                "Target is a FENCED CODE BLOCK. Preserve the opening/closing fence and language tag; modify only the code \
                 or comments inside. Do not add any prose explanation outside the fence."
            }
            Self::Callout => {
                "Target is a GitHub CALLOUT. Preserve the exact Callout tag on the first line (e.g., `> [!TIP]`) \
                 and keep every line prefixed with `> `."
            }
            Self::Blockquote => {
                "Target is a BLOCKQUOTE. Keep every output line prefixed with `> `."
            }
            Self::MultiBlock => {
                "Target spans MULTIPLE BLOCKS. Preserve the document's section hierarchy and Markdown structure \
                 across blocks while fulfilling the instruction."
            }
            Self::EmptyDraft => {
                "Target is an EMPTY PARAGRAPH for drafting new content. Write clean Markdown that fits naturally \
                 between `<context_before>` and `<context_after>` under the current heading path. \
                 Do NOT repeat the section heading already present above the cursor."
            }
        }
    }
}

/// L2: Structural document metadata injected into prompts so the model sees
/// where in the document the edit or continuation occurs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocumentMeta {
    pub title: Option<String>,
    pub breadcrumb: Vec<String>,
    pub target_kind: TargetKind,
}

impl DocumentMeta {
    pub fn format_xml(&self, sample_text: &str) -> String {
        let lang = detect_primary_language(sample_text);
        let mut lines = Vec::new();
        if let Some(title) = self
            .title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            lines.push(format!("title: {title}"));
        }
        if !self.breadcrumb.is_empty() {
            lines.push(format!("section_path: {}", self.breadcrumb.join(" > ")));
        }
        lines.push(format!("target_kind: {}", self.target_kind.as_tag()));
        lines.push(format!("language: {lang}"));
        format!("<document_meta>\n{}\n</document_meta>", lines.join("\n"))
    }
}

/// Detect dominant language (`zh-CN`, `en`, or `zh-en-mixed`) from a text sample.
pub fn detect_primary_language(text: &str) -> &'static str {
    let mut cjk = 0usize;
    let mut latin = 0usize;
    for ch in text.chars() {
        if crate::editing::char_class(ch) == 1 {
            cjk += 1;
        } else if ch.is_ascii_alphabetic() {
            latin += 1;
        }
    }
    if cjk == 0 && latin == 0 {
        "auto"
    } else if cjk > 0 && latin == 0 {
        "zh-CN"
    } else if cjk == 0 {
        "en"
    } else if cjk * 3 >= latin {
        if latin >= cjk * 2 {
            "zh-en-mixed"
        } else {
            "zh-CN"
        }
    } else {
        "en"
    }
}

/// L3: Recommended maximum temperature cap for an editorial action.
/// Deterministic tasks (fix, translate, format) are capped low even if the
/// user's global temperature is high; creative tasks honor the user's setting.
pub fn recommended_temperature_cap(action: &InlineAiAction) -> Option<f32> {
    match action {
        InlineAiAction::Fix => Some(0.15),
        InlineAiAction::Translate => Some(0.25),
        InlineAiAction::Format => Some(0.25),
        InlineAiAction::AutoOptimize => Some(0.35),
        InlineAiAction::Condense => Some(0.40),
        InlineAiAction::Polish => Some(0.45),
        InlineAiAction::Expand | InlineAiAction::Draft | InlineAiAction::Custom(_) => None,
    }
}

/// Temperature cap for Ghost Ink continuation.
pub const GHOST_CONTINUE_TEMPERATURE_CAP: f32 = 0.35;

/// L3: Detailed task playbook for each built-in inline action.
pub fn action_playbook(action: &InlineAiAction) -> String {
    match action {
        InlineAiAction::AutoOptimize => "\
角色：你是资深技术与内容编辑 Agent，请自主诊断 `<target_text>` 的真实问题并一次性改到出版级水准。
自主判断清单（按需执行，不要画蛇添足）：
1. 脏格式大扫除：若存在段首全角空格/缩进符、`&emsp;`/`&nbsp;`、缺失句末标点、中英粘连，立刻清理干净。
2. 纠错与术语规范：修正明显错别字、漏字、语病与技术名词大小写（如 API、SDK、JDK 21、RabbitMQ、RocketMQ、PostgreSQL、Vert.x 等）。
3. 表达提质：消除口语化拖沓、重复赘述，让句式更专业凝练；若原文已很精炼，仅做克制微调。
4. 结构自判断：若目标是多段松散的并列要点或方案对比，主动重构为清晰的要点列表、关键短语加粗或 GFM 对比表格（单句/行内选区则保持原粒度）。
5. 严格遵守零编造与 Markdown 链接/公式/代码保真铁律。
输出格式：
- 必须先输出一行极简诊断标签（不超过 28 字，用 `·` 分隔你实际做了哪些优化）：
  `<meta>清除首行缩进 · 修正术语大小写 · 重构要点</meta>`
- 紧接着用 MVE-1 编辑指令（如 `<replace blocks=\"b12..b14\">...</replace>` 或 `<replace_span>...</replace_span>`）输出纯净 Markdown 正文，不附加任何其他解释。"
            .into(),
        InlineAiAction::Polish => "\
目标：润色并显著提升文字的表达质量、专业度、流畅度与排版洁净度。
执行边界：
- 保留全部核心事实、逻辑关系与人称视角，不编造不存在的数据或结论。
- 消除口语化拖沓、语病、错别字与重复用词，让句子更干练有力。
- 顺手清理脏格式：去除段首多余的全角空格/缩进符（Markdown 正文不手动首行缩进），规范中英文混排空格、技术专有名词大小写（如 API、SDK、JDK 21、RabbitMQ 等）与句末标点。
- 严格保留原有链接 URL、图片路径、公式、脚注与代码标识符原样不变。"
            .into(),
        InlineAiAction::Condense => "\
目标：高密度精简，在零丢失核心结论与关键数据的前提下压缩 30%–50% 字数。
执行边界：
- 删除铺垫、套话、重复解释与弱修饰词，保留关键数字、条件与结论。
- 不改变原意与立场，不省略必要的限定条件。
- 保持原有 Markdown 结构与语法完整。"
            .into(),
        InlineAiAction::Expand => "\
目标：围绕现有核心观点补充有信息量的细节、论据、操作步骤或自然过渡。
执行边界：
- 严禁灌水凑字数或堆砌空泛形容词；新增内容必须与上下文和当前章节路径紧密贴合。
- 严禁编造具体统计数字、真实案例名称或不存在的 URL。
- 延续上下文的语气、人称与 Markdown 排版风格。"
            .into(),
        InlineAiAction::Format => "\
目标：优化信息层级与排版洁净度，将内容整理为规范清晰的 GFM Markdown。
执行边界：
- 清除所有脏格式（段首全角空格/缩进符、`&nbsp;`/`&emsp;`、多余空行、中英粘连与缺失标点）。
- 合理使用列表、加粗关键短语、小标题或表格呈现并列/对比信息，避免过度嵌套。
- 零新增事实、零删减关键信息，严格保留原有链接、图片、公式、脚注与代码块内容。"
            .into(),
        InlineAiAction::Translate => "\
目标：准确、自然、地道的中英互译（中文为主则译为地道英文，英文为主则译为自然中文）。
执行边界：
- 忠实传达原意与专业语境，避免生硬直译与翻译腔。
- 技术专有名词、产品名、代码标识符、URL、路径、数学公式与 Markdown 语法标记保持原样不翻译。
- 译文保持与原文完全一致的段落与 Markdown 结构。"
            .into(),
        InlineAiAction::Fix => "\
目标：最小改动校对纠错。
执行边界：
- 仅修正错别字、语法错误、标点误用（含中英文标点混用）与破损的 Markdown 语法。
- 绝不重写原句风格、不替换同义词、不改变语气或句式结构。
- 若原文无明显错误，原样返回即可。"
            .into(),
        InlineAiAction::Draft => "\
目标：根据当前章节定位、前后文语境与用户要求，直接起草高质量、可落地的 Markdown 内容。
执行边界：
- 内容紧扣 `<document_meta>` 中的章节路径与前后文逻辑衔接，不重复上文已写过的标题或内容。
- 行文凝练、结构清晰，避免空话与模板腔。"
            .into(),
        InlineAiAction::Custom(s) => format!(
            "用户具体指令：\n{}\n\n执行边界：\n- 严格按用户指令完成编辑，同时遵守全部 Markdown 保真与结构边界约束。",
            s.trim()
        ),
    }
}

/// Build the system instruction + message list for an Inline AI rewrite/draft or refine turn.
pub struct InlinePromptInput<'a> {
    pub meta: &'a DocumentMeta,
    pub block_specs: &'a [BlockSpec],
    pub original_text: &'a str,
    pub surrounding_before: &'a str,
    pub surrounding_after: &'a str,
    pub instruction: &'a str,
    pub prior_instruction: Option<&'a str>,
    pub prior_proposal: Option<&'a str>,
}

pub fn build_inline_prompt(input: InlinePromptInput<'_>) -> (String, Vec<ChatMessage>) {
    let is_draft = input.original_text.trim().is_empty();
    let has_blocks = !input.block_specs.is_empty();
    let protocol_contract = if !has_blocks {
        "- Output ONLY the final replacement/inserted Markdown text.\n\
         - NO preamble, NO closing remarks, NO outer ```markdown fences unless the target is a code block."
    } else if input.meta.target_kind == TargetKind::InlineSelection {
        "- Use MarkVerse Edit Protocol (MVE-1) XML tags:\n\
           * Optional 1-line diagnosis: `<meta>简短说明</meta>`\n\
           * Required inline replacement: `<replace_span>最终行内文本</replace_span>`\n\
         - NO preamble, NO explanations outside tags, NO outer ```markdown fences."
    } else {
        "- Use MarkVerse Edit Protocol (MVE-1) XML tags addressing exact block IDs from `<doc>`:\n\
           * Optional 1-line diagnosis: `<meta>简短说明</meta>`\n\
           * Replace block(s): `<replace blocks=\"bN\">...Markdown...</replace>` or `<replace blocks=\"bN..bM\">...Markdown...</replace>`\n\
           * Insert after a block: `<insert after=\"bN\">...Markdown...</insert>`\n\
           * Delete block(s): `<delete blocks=\"bN\"/>`\n\
         - Only modify `target=\"true\"` blocks; leave untouched blocks unmentioned so they stay byte-identical.\n\
         - NO preamble, NO explanations outside tags, NO outer ```markdown fences unless the target is a code block."
    };

    let extra_system = format!(
        "Mode: IN-PLACE MARKDOWN EDIT (MVE-1).\n\
         Output contract:\n\
         {protocol_contract}\n\
         - Structural boundary: {}",
        input.meta.target_kind.boundary_rules()
    );

    let sample = if !input.original_text.trim().is_empty() {
        input.original_text
    } else {
        input.surrounding_before
    };

    let mut base_context = String::new();
    if has_blocks {
        let lang = detect_primary_language(sample);
        let inline_span =
            (input.meta.target_kind == TargetKind::InlineSelection).then_some(input.original_text);
        base_context.push_str(&encode_document_envelope(
            input.meta.title.as_deref(),
            &input.meta.breadcrumb,
            input.block_specs,
            inline_span,
            lang,
        ));
        base_context.push_str("\n\n");
    } else {
        base_context.push_str(&input.meta.format_xml(sample));
        base_context.push_str("\n\n");
        if !input.surrounding_before.trim().is_empty() {
            base_context.push_str("<context_before>\n");
            base_context.push_str(input.surrounding_before.trim());
            base_context.push_str("\n</context_before>\n\n");
        }
        if !is_draft {
            base_context.push_str(&format!(
                "<target_text kind=\"{}\">\n{}\n</target_text>\n\n",
                input.meta.target_kind.as_tag(),
                input.original_text.trim()
            ));
        }
        if !input.surrounding_after.trim().is_empty() {
            base_context.push_str("<context_after>\n");
            base_context.push_str(input.surrounding_after.trim());
            base_context.push_str("\n</context_after>\n\n");
        }
    }

    let mut msgs = Vec::new();
    if let (Some(prev_inst), Some(prev_prop)) = (input.prior_instruction, input.prior_proposal)
        && !prev_prop.trim().is_empty()
    {
        // Multi-turn refine: preserve full document meta and surrounding context!
        let mut first_turn = base_context;
        if is_draft {
            first_turn.push_str("任务：在当前空段落位置直接起草内容。\n");
        } else {
            first_turn.push_str("任务：请按以下要求改写 `<target_text>`。\n");
        }
        first_turn.push_str(prev_inst.trim());
        msgs.push(ChatMessage::user(first_turn));
        msgs.push(ChatMessage::assistant(prev_prop.trim()));
        msgs.push(ChatMessage::user(format!(
            "请基于上一版输出继续微调（仍严格遵守原有结构边界，仅输出最终 Markdown 正文，不附加任何说明）：\n{}",
            input.instruction.trim()
        )));
    } else {
        let mut prompt = base_context;
        if is_draft {
            prompt.push_str("任务：在当前空段落位置直接起草内容。\n");
        } else {
            prompt.push_str("任务：请按以下要求改写 `<target_text>`。\n");
        }
        prompt.push_str(input.instruction.trim());
        msgs.push(ChatMessage::user(prompt));
    }

    (extra_system, msgs)
}

/// Build FIM-style prompt messages for Ghost Ink inline continuation (`Alt+\`).
pub fn build_ghost_continuation_prompt(
    meta: &DocumentMeta,
    before_caret: &str,
    after_caret: &str,
) -> (String, Vec<ChatMessage>) {
    let extra_system = "\
Mode: INLINE GHOST-INK AUTOCOMPLETE (Fill-In-The-Middle).
Output contract:
- Continue directly from `<cursor/>` using the exact same language, tone, and Markdown syntax as `<prefix>`.
- Write 1 to 2 concise, natural sentences ONLY.
- NEVER repeat ANY trailing words or characters from `<prefix>`.
- NEVER repeat ANY leading words or characters from `<suffix>`.
- NEVER emit `<prefix>`, `<suffix>`, `<cursor/>`, quotes, code fences, or explanations.
- Connect smoothly to the character immediately preceding `<cursor/>` (including spacing and punctuation).";

    let mut prompt = String::new();
    prompt.push_str(&meta.format_xml(before_caret));
    prompt.push_str("\n\n<prefix>\n");
    prompt.push_str(before_caret);
    prompt.push_str("\n</prefix>\n<cursor/>\n");
    if !after_caret.trim().is_empty() {
        prompt.push_str("<suffix>\n");
        prompt.push_str(after_caret.trim());
        prompt.push_str("\n</suffix>\n");
    }
    prompt.push_str("\nOutput ONLY the text to insert at `<cursor/>`:");

    (extra_system.to_owned(), vec![ChatMessage::user(prompt)])
}

/// System prompt for the persistent Companion Chat side drawer.
pub const COMPANION_CHAT_SYSTEM_PROMPT: &str = "\
Mode: COMPANION WRITING CHAT (Side Drawer).
Guidelines:
1. Grounding: Reference attached `<context>` blocks accurately by their `label` or heading. If information is not in the attached context, state clearly that it is not attached rather than guessing.
2. Actionable proposals: When proposing a rewrite, new section, or table meant to be inserted into the user's document, present the insertable Markdown cleanly so the user can apply it with one click; keep brief commentary clearly separated from the Markdown block.
3. Structure & clarity: Be concise and structured. Match the user's language and preserve all Markdown syntax (links, math, footnotes, wikilinks, Callouts) verbatim when quoting or revising.";

/// Extract an optional first-line `<!-- markverse-agent: ... -->` diagnosis
/// comment emitted by `AutoOptimize`, returning `(rationale, remaining_body)`.
/// Also strips any incomplete `<!-- markverse-agent:` line during streaming so
/// the raw HTML comment never flashes onto the paper!
pub fn extract_agent_rationale(raw: &str) -> (Option<String>, String) {
    let trimmed = raw.trim_start();
    if let Some(rest) = trimmed.strip_prefix("<!-- markverse-agent:") {
        if let Some((note, after)) = rest.split_once("-->") {
            let clean_note = note.trim().to_owned();
            let body = after.trim_start_matches(['\r', '\n']).to_owned();
            return ((!clean_note.is_empty()).then_some(clean_note), body);
        }
        // Still streaming the first-line comment: hide it until `-->` arrives.
        return (None, String::new());
    }
    (None, raw.to_owned())
}

/// L4: Sanitize inline AI output against common LLM formatting leaks.
pub fn sanitize_inline_output(raw: &str, kind: TargetKind, original: &str) -> String {
    let mut text = raw.trim().to_owned();

    // 1. Strip conversational preamble lines (only if followed by actual content).
    text = strip_conversational_preamble(&text);

    // 2. Strip trailing change-note footer (e.g., "\n\n---\n修改说明：...") before
    //    checking outer fences so a fence followed by a footer still unwraps cleanly.
    text = strip_trailing_meta_notes(&text);

    // 3. Strip accidental outer Markdown fence unless target is a code block.
    if kind != TargetKind::CodeBlock {
        text = strip_outer_markdown_fence(&text).to_owned();
    }

    // 4. Strip accidental wrapping quotes if original did not have them.
    text = strip_accidental_outer_quotes(&text, original);

    // 5. Enforce target-kind structural invariants & strip dirty prose indentation.
    match kind {
        TargetKind::InlineSelection => {
            text = flatten_inline_selection(&text, original);
        }
        TargetKind::Heading => {
            if let Some(first) = text.lines().find(|l| !l.trim().is_empty()) {
                text = strip_dirty_leading_indent(first.trim()).to_owned();
                let orig_trim = original.trim();
                if !orig_trim.ends_with('。')
                    && !orig_trim.ends_with('.')
                    && (text.ends_with('。') || text.ends_with('.'))
                {
                    text.pop();
                }
            }
        }
        TargetKind::Paragraph | TargetKind::MultiBlock | TargetKind::EmptyDraft => {
            text = clean_dirty_prose_indentation(&text);
        }
        _ => {}
    }

    text
}

/// L4: Sanitize Ghost Ink continuation by removing accidental wrappers and
/// deduplicating any overlap with the end of `before_caret` or start of `after_caret`.
pub fn sanitize_ghost_continuation(raw: &str, before_caret: &str, after_caret: &str) -> String {
    let mut text = strip_outer_markdown_fence(raw)
        .replace("<cursor/>", "")
        .replace("<prefix>", "")
        .replace("</prefix>", "")
        .replace("<suffix>", "")
        .replace("</suffix>", "");

    // Strip leading newline if before_caret didn't end with one and we're mid-sentence.
    if !before_caret.ends_with('\n') && text.starts_with('\n') {
        text = text.trim_start_matches(['\r', '\n']).to_owned();
    }

    // Deduplicate overlap with the tail of `before_caret` (longest suffix of
    // `before_caret` that matches a prefix of `text`, up to 48 chars).
    let tail_chars: Vec<char> = before_caret.chars().rev().take(48).collect();
    let tail: String = tail_chars.into_iter().rev().collect();
    let mut best_prefix_strip = 0usize;
    for (byte_idx, _) in tail.char_indices() {
        let suffix = &tail[byte_idx..];
        let char_len = suffix.chars().count();
        // Require at least 2 chars (or 1 non-ASCII char if followed by same continuation)
        // to avoid stripping a legitimate repeated single ASCII letter/space.
        if char_len >= 2 && text.starts_with(suffix) {
            best_prefix_strip = suffix.len();
            break;
        }
    }
    if best_prefix_strip > 0 {
        text = text[best_prefix_strip..].to_owned();
    }

    // Deduplicate overlap with the head of `after_caret`.
    let after_trim = after_caret.trim_start();
    if !after_trim.is_empty() {
        let head: String = after_trim.chars().take(48).collect();
        let mut best_suffix_strip = 0usize;
        for (byte_idx, ch) in head.char_indices() {
            let end = byte_idx + ch.len_utf8();
            let prefix = &head[..end];
            if prefix.chars().count() >= 2 && text.ends_with(prefix) {
                best_suffix_strip = prefix.len();
            }
        }
        if best_suffix_strip > 0 && best_suffix_strip <= text.len() {
            text.truncate(text.len() - best_suffix_strip);
        }
    }

    text
}

/// Remove an accidental outer ` ```markdown ... ``` `, ` ```md ... ``` `, or bare ` ``` ... ``` ` wrapper.
pub fn strip_outer_markdown_fence(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed
        .strip_prefix("```markdown\n")
        .or_else(|| trimmed.strip_prefix("```md\n"))
        .or_else(|| trimmed.strip_prefix("```text\n"))
        .or_else(|| trimmed.strip_prefix("```markdown\r\n"))
        .or_else(|| trimmed.strip_prefix("```md\r\n"))
        .or_else(|| trimmed.strip_prefix("```text\r\n"))
        .or_else(|| trimmed.strip_prefix("```\n"))
        .or_else(|| trimmed.strip_prefix("```\r\n"))
        && let Some(inner) = rest
            .strip_suffix("\n```")
            .or_else(|| rest.strip_suffix("\r\n```"))
    {
        // Only unwrap if there isn't another closing fence inside (which would
        // mean the answer contains two separate code blocks).
        if !inner.contains("\n```") {
            return inner.trim();
        }
    }
    trimmed
}

fn strip_conversational_preamble(text: &str) -> String {
    let Some((first_line, rest)) = text.split_once('\n') else {
        return text.to_owned();
    };
    let head = first_line.trim();
    let rest_trim = rest.trim_start_matches(['\r', '\n']);
    if rest_trim.is_empty() {
        return text.to_owned();
    }
    let lower = head.to_ascii_lowercase();
    let is_preamble = (head.ends_with('：') || head.ends_with(':'))
        && head.chars().count() <= 48
        && (head.contains("以下是")
            || head.contains("修改后")
            || head.contains("润色后")
            || head.contains("改写后")
            || head.contains("翻译如下")
            || head.contains("整理如下")
            || head.starts_with("好的")
            || head.starts_with("当然")
            || lower.starts_with("here is")
            || lower.starts_with("here's")
            || lower.starts_with("sure,")
            || lower.starts_with("certainly,")
            || lower.starts_with("revised"));
    if is_preamble {
        rest_trim.to_owned()
    } else {
        text.to_owned()
    }
}

fn strip_trailing_meta_notes(text: &str) -> String {
    for marker in [
        "\n\n---\n修改说明",
        "\n\n---\n改动说明",
        "\n\n---\n注：",
        "\n\n修改说明：",
        "\n\n改动说明：",
        "\n\nChanges made:",
        "\n\nNote:",
    ] {
        if let Some((body, _)) = text.split_once(marker)
            && !body.trim().is_empty()
        {
            return body.trim_end().to_owned();
        }
    }
    text.to_owned()
}

fn strip_accidental_outer_quotes(text: &str, original: &str) -> String {
    let orig = original.trim();
    for (open, close) in [('"', '"'), ('「', '」'), ('“', '”')] {
        if text.starts_with(open)
            && text.ends_with(close)
            && !(orig.starts_with(open) && orig.ends_with(close))
        {
            let inner = &text[open.len_utf8()..text.len() - close.len_utf8()];
            if !inner.contains(open) && !inner.contains(close) && !inner.trim().is_empty() {
                return inner.to_owned();
            }
        }
    }
    text.to_owned()
}

fn strip_dirty_leading_indent(mut line: &str) -> &str {
    loop {
        let before = line;
        line = line.trim_start_matches(['\u{3000}', '\u{00A0}', '\u{2002}', '\u{2003}']);
        for entity in ["&emsp;", "&ensp;", "&nbsp;", "&#160;", "&#xA0;"] {
            if let Some(rest) = line.strip_prefix(entity) {
                line = rest;
            }
        }
        if line == before {
            break;
        }
    }
    line
}

/// Strip dirty Word/copy-paste first-line indentation (`　`, `&emsp;`, `&nbsp;`,
/// or stray leading spaces on plain prose paragraphs) while leaving fenced code
/// blocks and indented list items completely untouched.
fn clean_dirty_prose_indentation(text: &str) -> String {
    let mut in_fence = false;
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            out.push(line.to_owned());
            continue;
        }
        if in_fence {
            out.push(line.to_owned());
            continue;
        }
        // Preserve intentional list indentation (e.g. `  - subitem`, `  1. subitem`).
        let is_list_line = trimmed.starts_with("- ")
            || trimmed.starts_with("* ")
            || trimmed.starts_with("+ ")
            || trimmed
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .starts_with(". ")
            || trimmed
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .starts_with(") ");
        if is_list_line {
            out.push(line.to_owned());
            continue;
        }
        let cleaned = strip_dirty_leading_indent(line);
        let flush = cleaned.trim_start_matches([' ', '\t']);
        out.push(flush.to_owned());
    }
    out.join("\n")
}

fn flatten_inline_selection(text: &str, original: &str) -> String {
    let mut out = if text.contains('\n') {
        let mut joined = String::new();
        for part in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            if !joined.is_empty() {
                let prev_cjk = joined
                    .chars()
                    .last()
                    .is_some_and(|c| crate::editing::char_class(c) == 1);
                let next_cjk = part
                    .chars()
                    .next()
                    .is_some_and(|c| crate::editing::char_class(c) == 1);
                if !(prev_cjk && next_cjk) {
                    joined.push(' ');
                }
            }
            joined.push_str(part);
        }
        joined
    } else {
        text.to_owned()
    };
    // Preserve leading/trailing single space if original had it so inline replacement
    // never glues adjacent English words together.
    if original.starts_with(' ') && !out.starts_with(' ') {
        out.insert(0, ' ');
    }
    if original.ends_with(' ') && !out.ends_with(' ') {
        out.push(' ');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_prompt_includes_structural_meta_and_preserves_context_on_refine() {
        let meta = DocumentMeta {
            title: Some("MarkVerse 架构".into()),
            breadcrumb: vec!["架构设计".into(), "存储层".into()],
            target_kind: TargetKind::InlineSelection,
        };
        let (sys, msgs) = build_inline_prompt(InlinePromptInput {
            meta: &meta,
            block_specs: &[],
            original_text: "非常快速且稳定",
            surrounding_before: "本系统在写入时",
            surrounding_after: "，不会丢失草稿。",
            instruction: "再精简一点",
            prior_instruction: Some(&action_playbook(&InlineAiAction::Polish)),
            prior_proposal: Some("高效稳定"),
        });
        assert!(sys.contains("INLINE SELECTION"));
        assert!(sys.contains("NEVER emit line breaks"));
        assert_eq!(msgs.len(), 3);
        assert!(msgs[0].content.contains("section_path: 架构设计 > 存储层"));
        assert!(msgs[0].content.contains("<context_before>"));
        assert!(msgs[0].content.contains("<context_after>"));
        assert_eq!(msgs[1].content, "高效稳定");
        assert!(msgs[2].content.contains("再精简一点"));
    }

    #[test]
    fn sanitizer_strips_preamble_fences_meta_notes_and_flattens_inline() {
        let dirty = "好的，以下是润色后的版本：\n\n```markdown\n高效\n稳定\n```\n\n---\n修改说明：精简了形容词";
        let clean = sanitize_inline_output(dirty, TargetKind::InlineSelection, "非常快速且稳定");
        assert_eq!(clean, "高效稳定");

        // CodeBlock target keeps its code fence intact!
        let code = "```rust\nfn main() {}\n```";
        assert_eq!(
            sanitize_inline_output(code, TargetKind::CodeBlock, code),
            code
        );

        // Heading strips trailing period and keeps single line.
        let heading = "## 架构设计。\n额外解释";
        assert_eq!(
            sanitize_inline_output(heading, TargetKind::Heading, "## 架构"),
            "## 架构设计"
        );

        // Dirty Word/copy-paste full-width spaces and &emsp; are stripped from prose paragraphs.
        let indented = "\u{3000}\u{3000}&emsp;目前看来这些改进效果不错。\n\n\u{3000}\u{3000}后续仍需持续优化。";
        assert_eq!(
            sanitize_inline_output(indented, TargetKind::Paragraph, indented),
            "目前看来这些改进效果不错。\n\n后续仍需持续优化。"
        );

        // Agent rationale comment is cleanly extracted and stripped from body.
        let with_note = "<!-- markverse-agent: 清除首行缩进 · 修正 3 处术语 -->\n优化后的正文。";
        let (note, body) = extract_agent_rationale(with_note);
        assert_eq!(note.as_deref(), Some("清除首行缩进 · 修正 3 处术语"));
        assert_eq!(body, "优化后的正文。");
    }

    #[test]
    fn ghost_sanitizer_deduplicates_prefix_and_suffix_overlaps() {
        let before = "MarkVerse 采用纯 Rust 与 GPUI 构建，";
        let after = "不会引入任何 WebView 运行时。";
        let raw = "GPUI 构建，因此启动极快，不会引入任何";
        let clean = sanitize_ghost_continuation(raw, before, after);
        assert_eq!(clean, "因此启动极快，");
    }

    #[test]
    fn deterministic_actions_cap_temperature_low() {
        assert!(recommended_temperature_cap(&InlineAiAction::Fix).unwrap() <= 0.2);
        assert!(recommended_temperature_cap(&InlineAiAction::Translate).unwrap() <= 0.3);
        assert!(recommended_temperature_cap(&InlineAiAction::Format).unwrap() <= 0.3);
        assert!(recommended_temperature_cap(&InlineAiAction::Draft).is_none());
    }
}
