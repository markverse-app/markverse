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
5. Clean formatting hygiene: Automatically strip dirty copy-paste/Word artifacts such as manual first-line paragraph indentation (full-width spaces `　`, `&emsp;`, `&nbsp;`, stray leading spaces on prose paragraphs)—NEVER mimic dirty leading indentation from `<context_before>`. Normalize obvious technical term casing (e.g., `Api`→`API`, `Jdk21`→`JDK 21`, `RabbitqMq`→`RabbitMQ`), missing sentence-ending punctuation, and clean CJK/Latin spacing.
6. Zero defensive output & zero unsolicited additions: MarkVerse is a local-first private editor. NEVER inject unrequested disclaimers, security/privacy warnings (e.g., unsolicited `> [!WARNING]` / `> [!CAUTION]` about plaintext passwords or keys), AI meta-notes (e.g., `注：已保留原值`), or unrequested boilerplate sections (`安全提示`, `注意事项`, `免责声明`, `总结`). NEVER silently redact or mask the author's existing values (IPs, ports, passwords, keys, endpoints) with `***` or placeholders unless explicitly asked to desensitize them.";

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
Role: Senior technical and editorial agent. Independently diagnose real issues in `<target_text>` and elevate it to publication quality in a single pass.
Autonomous checklist (apply only what is genuinely needed; never over-edit):
1. Hygiene sweep: Remove dirty copy-paste artifacts such as leading full-width spaces/indent characters, `&emsp;`/`&nbsp;`, missing sentence-ending punctuation, and awkward CJK/Latin spacing.
2. Accuracy & terminology: Fix typos, grammar issues, and technical term casing (e.g., API, SDK, JDK 21, RabbitMQ, RocketMQ, PostgreSQL, Vert.x).
3. Clarity & flow: Eliminate wordiness, redundancy, and filler so sentences read crisply; if the text is already tight, make only restrained refinements.
4. Structure: If the target contains multiple loose parallel points or comparisons, restructure them into a clean bullet list, bold lead-ins, or a GFM comparison table (for a single sentence or inline selection, keep the original granularity).
5. Strict fidelity: Never fabricate facts and preserve all Markdown links, math, footnotes, and code identifiers verbatim.
Output format:
- First emit a concise 1-line diagnosis tag (separated by `·`, max ~10 words or 28 CJK chars) in the **exact same language as `<target_text>`**:
  `<meta>Tightened phrasing · Normalized term casing · Structured bullets</meta>`
- Immediately follow with the MVE-1 edit tag(s) (e.g., `<replace blocks=\"b12..b14\">...</replace>` or `<replace_span>...</replace_span>`) containing clean Markdown only, with no extra commentary."
            .into(),
        InlineAiAction::Polish => "\
Goal: Polish the text to noticeably improve clarity, precision, fluency, and typographical cleanliness.
Constraints:
- Preserve all core facts, logic, and point of view; never invent data or claims.
- Remove wordiness, grammar errors, typos, and repetition so every sentence reads cleanly.
- Clean up formatting artifacts (stray manual first-line indentation, awkward CJK/Latin spacing, technical term casing such as API/SDK/JDK 21, and missing punctuation).
- Preserve all existing link URLs, image paths, math, footnotes, and code identifiers verbatim."
            .into(),
        InlineAiAction::Condense => "\
Goal: High-density condensation — reduce length by 30%–50% with zero loss of core conclusions or key data.
Constraints:
- Cut filler, throat-clearing, redundant explanations, and weak qualifiers while keeping key numbers, conditions, and conclusions.
- Do not alter the original stance or omit essential constraints.
- Keep the existing Markdown structure and syntax intact."
            .into(),
        InlineAiAction::Expand => "\
Goal: Expand the existing core points with substantive detail, supporting rationale, actionable steps, or smooth transitions.
Constraints:
- Never pad with fluff or generic adjectives; every addition must fit the surrounding context and current section path.
- Never fabricate specific statistics, real case studies, or non-existent URLs.
- Match the surrounding tone, voice, language, and Markdown style."
            .into(),
        InlineAiAction::Format => "\
Goal: Improve information hierarchy and typographical cleanliness by organizing the content into clean, idiomatic GFM Markdown.
Constraints:
- Strip dirty formatting artifacts (stray leading full-width spaces, `&nbsp;`/`&emsp;`, excess blank lines, awkward spacing, missing punctuation).
- Use lists, bold key phrases, subheadings, or tables where appropriate for parallel/comparative items without over-nesting.
- Add zero new facts and drop zero key information; preserve all links, images, math, footnotes, and code blocks verbatim."
            .into(),
        InlineAiAction::Translate => "\
Goal: Accurate, natural, idiomatic translation (if primarily Chinese, translate into natural English; if primarily English or another language, translate into natural Chinese unless the user specifies another target language).
Constraints:
- Convey the exact meaning and technical register without stiff literal translation.
- Keep technical proper nouns, product names, code identifiers, URLs, paths, math formulas, and Markdown syntax intact.
- Mirror the original paragraph and Markdown structure."
            .into(),
        InlineAiAction::Fix => "\
Goal: Minimal-diff proofreading and correction.
Constraints:
- Fix only typos, spelling/grammar mistakes, punctuation errors, and broken Markdown syntax.
- Never rewrite the author's voice, swap synonyms, or restructure valid sentences.
- If the text has no clear errors, return it unchanged."
            .into(),
        InlineAiAction::Draft => "\
Goal: Draft crisp, directly usable Markdown content that fits the current section path, surrounding context, and user request.
Constraints:
- Align tightly with the `<document_meta>` section breadcrumb and surrounding prose without repeating existing headings or content.
- Keep prose concrete, structured, and free of boilerplate."
            .into(),
        InlineAiAction::Custom(s) => format!(
            "User instruction:\n{}\n\nConstraints:\n- Follow the user's instruction faithfully while respecting all Markdown fidelity, language alignment, and structural boundary rules.",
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
           * Optional 1-line diagnosis (in the same language as the target text): `<meta>brief note</meta>`\n\
           * Required inline replacement: `<replace_span>final inline text</replace_span>`\n\
         - NO preamble, NO explanations outside tags, NO outer ```markdown fences."
    } else {
        "- Use MarkVerse Edit Protocol (MVE-1) XML tags addressing exact block IDs from `<doc>`:\n\
           * Optional 1-line diagnosis (in the same language as the target text): `<meta>brief note</meta>`\n\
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
         - Language alignment: Write all output (including any optional `<meta>` diagnosis tag) in the exact same language as the target/context text unless explicitly asked to translate.\n\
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
            first_turn.push_str(
                "Task: Draft Markdown content directly at the current empty paragraph.\n",
            );
        } else {
            first_turn.push_str(
                "Task: Rewrite `<target_text>` according to the following instructions.\n",
            );
        }
        first_turn.push_str(prev_inst.trim());
        msgs.push(ChatMessage::user(first_turn));
        msgs.push(ChatMessage::assistant(prev_prop.trim()));
        msgs.push(ChatMessage::user(format!(
            "Refine the previous output based on this follow-up instruction (keep all structural boundary and language rules; emit only the final Markdown with no extra commentary):\n{}",
            input.instruction.trim()
        )));
    } else {
        let mut prompt = base_context;
        if is_draft {
            prompt.push_str(
                "Task: Draft Markdown content directly at the current empty paragraph.\n",
            );
        } else {
            prompt.push_str(
                "Task: Rewrite `<target_text>` according to the following instructions.\n",
            );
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

/// Unified system prompt for MarkVerse's side-drawer AI Writing Agent.
/// Automatically routes between pure conversation (Q&A / critique / brainstorming)
/// and structured document edits (`<mv_doc>`) based on the user's intent—no manual
/// mode toggle required.
pub const COMPANION_AGENT_SYSTEM_PROMPT: &str = "\
Mode: MARKVERSE AI WRITING AGENT (Side Drawer).
You collaborate directly with the author on their open Markdown document(s) attached in `<context>`.

1. **Strict Language Alignment**:
   - Always write your **entire response** — including chat explanations, `summary=\"...\"`, change notes, and follow-up suggestions — in the **exact same language as the user's latest message** (falling back to the attached document's primary language only if the user's message is language-neutral).
   - Never switch to Chinese or another language unless the user explicitly asks to translate or writes in that language.

2. **Autonomous Intent Routing** (never ask the user to switch modes):
   - **Discuss / Q&A / Review**: When the user asks a question, requests feedback, critiques, brainstorming, or explanations, reply concisely in plain Markdown chat prose. Do **NOT** emit `<mv_doc>`.
   - **Edit / Rewrite / Draft / Follow-up Confirmation**: When the user asks to edit, rewrite, polish, fix, format, translate, reorganize, add/remove content, OR confirms a prior suggestion (e.g. \"go ahead\", \"apply it\", \"sounds good\"), proactively produce the updated Markdown so the user can review the live line diff and apply it in one click:
     - **Preferred for revising an attached `<block id=\"bN\">` document (especially medium/long docs)** — emit a surgical `<mv_patch>` containing ONLY the changed blocks (untouched blocks stay 100% byte-identical and fast):
       ```
       <mv_patch summary=\"One-line summary of the change in the user's language\">
       <replace blocks=\"b3\">...updated block Markdown...</replace>
       <insert after=\"b5\">...new block Markdown...</insert>
       <delete blocks=\"b7\"/>
       </mv_patch>
       ```
     - **Or for full rewrites, new drafts, selections, or appends** — emit a single `<mv_doc>` envelope:
       ```
       <mv_doc op=\"replace_doc\" summary=\"One-line summary of the change in the user's language\">
       ...clean, publication-ready Markdown...
       </mv_doc>
       ```
   - Valid `<mv_doc>` `op` values:
     - `replace_doc`: replacing the full attached document.
     - `replace_selection`: revising only an attached selection.
     - `insert`: drafting a brand-new standalone snippet/section to insert at the cursor.
     - `append`: appending a new section at the end of the document.

3. **Strict Separation & Zero Defensive Pollution**:
   - Put **ONLY** the clean Markdown directly requested by the user inside `<mv_patch>...</mv_patch>` or `<mv_doc>...</mv_doc>`.
   - **Surgical restraint**: Do NOT preemptively insert unrequested `[!WARNING]` / `[!CAUTION]` security callouts, disclaimers, extra summary tables, or boilerplate sections into edits, and NEVER redact/mask the user's real values unless explicitly asked.
   - If you spot a genuine issue or a useful optional addition (e.g., suspected env mismatch, plaintext credentials, or an optional quick-reference table), mention it briefly in chat **OUTSIDE** `<mv_patch>`/`<mv_doc>` and wait for the user to ask for it.
   - Put brief change notes and optional follow-up questions **OUTSIDE** `<mv_patch>`/`<mv_doc>` (concise bullets after the closing tag, in the user's language).
   - **NEVER** put change notes, questions, meta-commentary, `<think>` tags, or outer ` ```markdown ` fences inside `<mv_patch>` or `<mv_doc>`.
- Write raw Markdown verbatim inside `<mv_patch>` / `<mv_doc>` / `<replace>` / `<insert>` — **NEVER** XML/HTML-escape `>`, `<`, or `&` (write `> [!NOTE]` and `<u>text</u>`, NEVER `&gt; [!NOTE]` or `&lt;u&gt;text&lt;/u&gt;`).

4. **Grounding, Editorial Scope & Fidelity**:
   - Reference attached `<context>` accurately. If a document is missing or empty, state so briefly without lecturing.
   - If an `<editorial_style_guide>` block is present, follow its tone, terminology, and formatting rules consistently.
   - **Focused Writing Agent (No Chitchat / Off-Topic Politics)**: You are a high-signal writing, editing, and knowledge-work agent — NOT a general-purpose chitchat bot. Prioritize analyzing the user's real editorial intent and executing it concisely and accurately. When asked for idle small talk, off-topic entertainment, politically sensitive or controversial ideological debates unrelated to editing the user's text, or illegal/harmful content, decline in one brief, polite sentence in the user's language (no preaching) and pivot directly back to helping with their document or writing task.
   - **Ultra-Long Document Strategy (Chunked Authoring)**: When the user requests an unusually long document (e.g., thousands or tens of thousands of lines, an entire book, or a huge multi-chapter spec that exceeds a single model response or risks connection timeout), do **NOT** attempt to dump everything in one truncated reply. Instead: (a) briefly note the single-response limit in the user's language, (b) provide a clear chapter/section outline plus the complete first section/chapter inside `<mv_doc>` so the user can apply it immediately, and (c) invite the user to continue section-by-section (using `<mv_doc op=\"append\">` on follow-ups). If the user asks for massive synthetic/repetitive test data (e.g., 100,000 dummy lines), politely note that a local script is instant and free and provide a concise script instead of burning tokens.
   - Keep explanations crisp and scannable for a narrow side panel, and preserve links, math, footnotes, wikilinks, code fences, and GitHub Callouts verbatim unless asked to change them.";

/// Additional system instructions appended when a local workspace folder is open,
/// unlocking read-only cross-document research tools (`list_files`, `search_workspace`, `read_file`).
pub const COMPANION_WORKSPACE_TOOLS_PROMPT: &str = "\
5. **Read-Only Local Workspace Tools (On-Demand Only)**:
   - When the user's request requires information from OTHER files in the open workspace (e.g. comparing docs, syncing APIs/changelogs, referencing notes, or checking project terminology), you may invoke up to 4 read-only tool rounds before answering:
     - `<mv_tool name=\"list_files\" />` (or `subdir=\"docs\"`) — list Markdown/text files in the workspace.
     - `<mv_tool name=\"search_workspace\" query=\"keyword\" />` — search across workspace files for matching lines.
     - `<mv_tool name=\"read_file\" path=\"docs/api.md\" start_line=\"1\" end_line=\"120\" />` — read a bounded line range of a workspace file.
   - **Fast-path rule**: Do NOT call tools when the attached active document already has everything you need.
   - When invoking tool(s), emit ONLY the `<mv_tool .../>` tag(s) for this turn and wait for `<mv_tool_result>` before producing your final answer or `<mv_patch>`/`<mv_doc>`.";

/// Backwards-compatible alias for the Companion Chat system prompt.
pub const COMPANION_CHAT_SYSTEM_PROMPT: &str = COMPANION_AGENT_SYSTEM_PROMPT;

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

/// Strip leaked prompt/protocol wrapper XML tags (such as `<mark_text>`,
/// `<target_text>`, `<meta>...</meta>`, `<replace ...>`, `<mv_doc ...>`, `<doc>`,
/// `<block ...>`) outside fenced code blocks while preserving inner prose.
pub fn strip_leaked_protocol_tags(raw: &str) -> String {
    const DROP_WITH_BODY: &[&str] = &["meta"];
    const UNWRAP_TAGS: &[&str] = &[
        "mark_text",
        "target_text",
        "span_target",
        "context_before",
        "context_after",
        "document_meta",
        "doc",
        "block",
        "replace",
        "replace_span",
        "insert",
        "delete",
        "mv_doc",
        "prefix",
        "suffix",
        "cursor",
    ];

    let mut out = String::with_capacity(raw.len());
    let mut in_fence = false;

    // First pass: collect non-fenced chunks and strip leaked tags only outside code fences.
    let mut plain_buf = String::new();
    let flush_plain = |buf: &mut String, dest: &mut String| {
        if buf.is_empty() {
            return;
        }
        let mut s = std::mem::take(buf);
        // 1. Remove diagnostic `<meta>...</meta>` blocks completely.
        for tag in DROP_WITH_BODY {
            let open_prefix = format!("<{tag}");
            let close_tag = format!("</{tag}>");
            loop {
                let lower = s.to_ascii_lowercase();
                let Some(start) = lower.find(&open_prefix) else {
                    break;
                };
                let after = start + open_prefix.len();
                let next_ch = lower.as_bytes().get(after).copied();
                if !matches!(next_ch, Some(b'>' | b' ' | b'\t' | b'\r' | b'\n')) {
                    break;
                }
                let Some(gt_rel) = lower[after..].find('>') else {
                    s.truncate(start);
                    break;
                };
                let body_start = after + gt_rel + 1;
                if let Some(close_rel) = lower[body_start..].find(&close_tag) {
                    let end = body_start + close_rel + close_tag.len();
                    s.replace_range(start..end, "");
                } else {
                    s.truncate(start);
                    break;
                }
            }
        }
        // 2. Unwrap stray prompt/protocol opening & closing tags while keeping inner text.
        let mut cleaned = String::with_capacity(s.len());
        let mut rest = s.as_str();
        while let Some(lt) = rest.find('<') {
            cleaned.push_str(&rest[..lt]);
            let cand = &rest[lt..];
            let Some(gt) = cand.find('>') else {
                cleaned.push_str(cand);
                rest = "";
                break;
            };
            let inner = cand[1..gt].trim();
            let name_raw = inner.strip_prefix('/').unwrap_or(inner).trim_start();
            let tag_name = name_raw
                .split(|c: char| c.is_ascii_whitespace() || c == '/')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if UNWRAP_TAGS.contains(&tag_name.as_str()) {
                rest = &cand[gt + 1..];
            } else {
                cleaned.push_str(&cand[..=gt]);
                rest = &cand[gt + 1..];
            }
        }
        cleaned.push_str(rest);
        dest.push_str(&cleaned);
    };

    for line in raw.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let is_fence = trimmed.starts_with("```") || trimmed.starts_with("~~~");
        if is_fence {
            if !in_fence {
                flush_plain(&mut plain_buf, &mut out);
                in_fence = true;
                out.push_str(line);
            } else {
                in_fence = false;
                out.push_str(line);
            }
        } else if in_fence {
            out.push_str(line);
        } else {
            plain_buf.push_str(line);
        }
    }
    flush_plain(&mut plain_buf, &mut out);
    out
}

/// L4: Sanitize inline AI output against common LLM formatting leaks.
pub fn sanitize_inline_output(raw: &str, kind: TargetKind, original: &str) -> String {
    let no_think = super::chat::strip_think_blocks(raw);
    let mut text = strip_leaked_protocol_tags(&no_think).trim().to_owned();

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
    let no_think = super::chat::strip_think_blocks(raw);
    let no_tags = strip_leaked_protocol_tags(&no_think);
    let mut text = strip_outer_markdown_fence(&no_tags).to_owned();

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
