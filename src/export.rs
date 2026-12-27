//! Self-contained, theme-matched standalone HTML & print-ready PDF export for Markdown documents.
use crate::{
    i18n, markdown,
    preferences::{ProseFont, UiLanguage},
};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PdfPageSize {
    #[default]
    A4,
    Letter,
}

impl PdfPageSize {
    pub const fn css_size(self) -> &'static str {
        match self {
            Self::A4 => "A4",
            Self::Letter => "letter",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PdfMargin {
    Compact,
    #[default]
    Normal,
    Wide,
}

impl PdfMargin {
    pub const fn css_margin(self) -> &'static str {
        match self {
            Self::Compact => "12mm",
            Self::Normal => "18mm",
            Self::Wide => "24mm",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PdfColorMode {
    #[default]
    LightPrint,
    MatchTheme,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PdfExportConfig {
    pub page_size: PdfPageSize,
    pub margin: PdfMargin,
    pub color_mode: PdfColorMode,
}

pub type CodeHighlightHook<'a> = &'a dyn Fn(&str, &str) -> Option<String>;
pub type MermaidRenderHook<'a> = &'a dyn Fn(&str) -> Option<String>;

#[derive(Default)]
pub struct ExportRenderHooks<'a> {
    pub base_dir: Option<&'a Path>,
    pub inline_local_images: bool,
    pub ql_placeholders: bool,
    pub highlight_code: Option<CodeHighlightHook<'a>>,
    pub render_mermaid: Option<MermaidRenderHook<'a>>,
    pub pdf: Option<PdfExportConfig>,
}

#[derive(Clone, Debug)]
pub struct ExportTheme {
    pub paper: u32,
    pub rail: u32,
    pub edge: u32,
    pub ink: u32,
    pub muted: u32,
    pub accent: u32,
    pub dark: bool,
    pub serif: bool,
    pub prose_font: ProseFont,
    pub prose_font_family: String,
    pub code_font_family: String,
    pub prose_size: u8,
    pub line_height_x100: u16,
    pub code_size: u8,
    pub code_ligatures: bool,
    pub column: u16,
    pub language: UiLanguage,
}

impl Default for ExportTheme {
    fn default() -> Self {
        Self {
            paper: 0xfdfcfa,
            rail: 0xf5f3ef,
            edge: 0xe6e2da,
            ink: 0x1e1d1a,
            muted: 0x6b675f,
            accent: 0x2d4f7c,
            dark: false,
            serif: false,
            prose_font: ProseFont::System,
            prose_font_family: String::new(),
            code_font_family: String::new(),
            prose_size: crate::typography::PROSE_SIZE_DEFAULT,
            line_height_x100: crate::typography::LINE_HEIGHT_DEFAULT_X100,
            code_size: crate::typography::CODE_SIZE_DEFAULT,
            code_ligatures: true,
            column: 720,
            language: UiLanguage::ZhCn,
        }
    }
}

fn css_quote_font_family(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let sanitized: String = trimmed
        .chars()
        .filter(|c| {
            !matches!(
                c,
                '"' | '\'' | ';' | '{' | '}' | '\\' | '<' | '>' | '\r' | '\n'
            )
        })
        .collect();
    let sanitized = sanitized.trim();
    if sanitized.is_empty() {
        None
    } else {
        Some(format!("\"{sanitized}\""))
    }
}

fn hex(rgb: u32) -> String {
    format!("#{:06x}", rgb & 0xffffff)
}

fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Strip a trailing Markdown filename extension (`.md`, `.markdown`, `.mdown`,
/// `.mkd`, `.mdx`, case-insensitively) for export titles and default filenames.
pub fn strip_markdown_extension(name: &str) -> &str {
    const EXTS: &[&str] = &[".markdown", ".mdown", ".mkd", ".mdx", ".md"];
    for ext in EXTS {
        if name.len() > ext.len()
            && let Some(idx) = name.len().checked_sub(ext.len())
            && name.is_char_boundary(idx)
            && name[idx..].eq_ignore_ascii_case(ext)
        {
            return &name[..idx];
        }
    }
    name
}

fn split_highlight(text: &str) -> Option<(&str, &str, &str)> {
    let mut from = 0;
    while let Some(open) = text[from..].find("==").map(|i| from + i) {
        let inner_start = open + 2;
        let rest = &text[inner_start..];
        if let Some(close) = rest.find('=') {
            let inner = &rest[..close];
            if rest[close..].starts_with("==")
                && !inner.is_empty()
                && !inner.starts_with(char::is_whitespace)
                && !inner.ends_with(char::is_whitespace)
            {
                let end = inner_start + close + 2;
                return Some((&text[..open], inner, &text[end..]));
            }
        }
        from = open + 1;
    }
    None
}

fn is_inline_br_html(raw: &str) -> bool {
    let trimmed = raw.trim_ascii();
    let Some(inner) = trimmed
        .strip_prefix('<')
        .and_then(|rest| rest.strip_suffix('>'))
    else {
        return false;
    };
    let Some(rest) = inner
        .get(..2)
        .filter(|tag| tag.eq_ignore_ascii_case("br"))
        .and_then(|_| inner.get(2..))
    else {
        return false;
    };
    let rest = rest.trim_ascii_start();
    rest.is_empty() || rest == "/"
}

fn flush_heading_break(
    heading_text: &mut String,
    heading_break_pending: &mut bool,
    next_text: &str,
) {
    if !*heading_break_pending || next_text.is_empty() {
        return;
    }
    if !heading_text.is_empty()
        && !heading_text.ends_with(char::is_whitespace)
        && !next_text.starts_with(char::is_whitespace)
    {
        heading_text.push(' ');
    }
    *heading_break_pending = false;
}

fn push_hard_break(
    body: &mut String,
    in_heading: bool,
    heading_text: &str,
    heading_break_pending: &mut bool,
) {
    if in_heading && !heading_text.is_empty() && !heading_text.ends_with(char::is_whitespace) {
        *heading_break_pending = true;
    }
    body.push_str("<br />\n");
}

fn push_text_with_highlights(out: &mut String, plain_out: Option<&mut String>, text: &str) {
    let mut rest = text;
    let mut plain_acc = plain_out;
    while let Some((before, inner, after)) = split_highlight(rest) {
        if !before.is_empty() {
            out.push_str(&escape_html(before));
            if let Some(p) = plain_acc.as_deref_mut() {
                p.push_str(before);
            }
        }
        out.push_str("<mark>");
        out.push_str(&escape_html(inner));
        out.push_str("</mark>");
        if let Some(p) = plain_acc.as_deref_mut() {
            p.push_str(inner);
        }
        rest = after;
    }
    if !rest.is_empty() {
        out.push_str(&escape_html(rest));
        if let Some(p) = plain_acc {
            p.push_str(rest);
        }
    }
}

fn sanitize_footnote_id(label: &str) -> String {
    let slug = markdown::github_heading_slug(label);
    if !slug.is_empty() {
        return slug;
    }
    let mut out = String::with_capacity(label.len() * 2);
    for byte in label.as_bytes() {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    if out.is_empty() {
        "note".to_owned()
    } else {
        out
    }
}

/// Render a Markdown document into a complete, offline-ready HTML5 file with
/// MarkVerse's active theme colors, responsive table of contents and print styles.
pub fn to_html(title: &str, source: &str, theme: ExportTheme) -> String {
    to_html_with_options(title, source, theme, ExportRenderHooks::default())
}

/// Render a Markdown document into HTML5 with optional syntax highlighting,
/// inline Mermaid vector SVGs, local image resolution, native MathML, and PDF `@page` rules.
pub fn to_html_with_options(
    title: &str,
    source: &str,
    mut theme: ExportTheme,
    hooks: ExportRenderHooks<'_>,
) -> String {
    if let Some(pdf) = hooks.pdf
        && pdf.color_mode == PdfColorMode::LightPrint
    {
        theme.paper = 0xffffff;
        theme.rail = 0xf5f4f0;
        theme.edge = 0xe2dfd7;
        theme.ink = 0x1a1917;
        theme.muted = 0x5c5850;
        theme.accent = 0x244c7a;
        theme.dark = false;
    }

    let t = i18n::t(theme.language);
    let mut body = String::with_capacity(source.len() * 2);
    let mut toc: Vec<(u8, String, String)> = Vec::new();
    let mut heading_open: Option<(u8, usize)> = None;
    let mut heading_text = String::new();
    let mut heading_break_pending = false;
    let mut heading_count = 0usize;
    let mut seen_slugs: HashMap<String, usize> = HashMap::new();
    let mut used_ids: HashSet<String> = HashSet::new();
    let mut in_metadata_block = false;
    let mut in_code_block: Option<String> = None;
    let mut code_buf = String::new();
    let mut mermaid_idx: usize = 0;
    let mut in_image: Option<(String, String, String)> = None;
    let mut alignments: Vec<Alignment> = Vec::new();
    let mut in_table_head = false;
    let mut col_idx = 0usize;
    let mut footnote_order: Vec<String> = Vec::new();
    let mut footnote_nums: HashMap<String, usize> = HashMap::new();
    let mut footnote_ref_counts: HashMap<String, usize> = HashMap::new();
    let mut footnote_defs: HashMap<String, String> = HashMap::new();
    let mut footnote_def_order: Vec<String> = Vec::new();
    let mut active_footnote: Option<(String, String)> = None;

    let parser_opts = markdown::options() | Options::ENABLE_FOOTNOTES;
    for event in Parser::new_ext(source, parser_opts) {
        if in_metadata_block {
            if matches!(event, Event::End(TagEnd::MetadataBlock(_))) {
                in_metadata_block = false;
            }
            continue;
        }
        if let Some(lang) = &in_code_block {
            match event {
                Event::Text(text) => code_buf.push_str(&text),
                Event::End(TagEnd::CodeBlock) => {
                    let lang_token = lang.split_whitespace().next().unwrap_or("");
                    if lang_token.eq_ignore_ascii_case("mermaid")
                        && let Some(render_svg) = hooks.render_mermaid
                        && let Some(svg) = render_svg(&code_buf)
                    {
                        let prefix = format!("mv-m{mermaid_idx}-");
                        mermaid_idx += 1;
                        body.push_str("<div class=\"mermaid-card\">");
                        body.push_str(&sanitize_mermaid_svg_with_prefix(&svg, Some(&prefix)));
                        body.push_str("</div>\n");
                    } else {
                        let lang_label = if lang_token.is_empty() {
                            String::new()
                        } else {
                            format!("<div class=\"code-lang\">{}</div>", escape_html(lang_token))
                        };
                        let code_html = hooks
                            .highlight_code
                            .and_then(|hl| hl(lang_token, &code_buf))
                            .unwrap_or_else(|| escape_html(&code_buf));
                        body.push_str("<div class=\"code-card\">");
                        body.push_str(&lang_label);
                        body.push_str("<pre><code>");
                        body.push_str(&code_html);
                        body.push_str("</code></pre></div>\n");
                    }
                    in_code_block = None;
                    code_buf.clear();
                }
                _ => {}
            }
            continue;
        }
        if let Some((ref src, ref title_attr, ref mut alt_buf)) = in_image {
            match event {
                Event::Text(text) | Event::Code(text) => alt_buf.push_str(&text),
                Event::End(TagEnd::Image) => {
                    let alt = if alt_buf.is_empty() {
                        title_attr.as_str()
                    } else {
                        alt_buf.as_str()
                    };
                    if hooks.ql_placeholders && !src.starts_with("data:image/") {
                        let label = if !alt.trim().is_empty() {
                            alt.trim()
                        } else {
                            src.rsplit('/').next().unwrap_or(src)
                        };
                        let hint = if src.starts_with("http://") || src.starts_with("https://") {
                            t.ql_remote_image_hint
                        } else {
                            t.ql_local_image_hint
                        };
                        body.push_str(&format!(
                            "<figure class=\"ql-img-placeholder\"><span class=\"ql-img-badge\">IMG</span><span class=\"ql-img-text\"><strong>{}</strong><small>{}</small></span></figure>",
                            escape_html(label),
                            escape_html(hint)
                        ));
                    } else {
                        body.push_str(&format!(
                            "<figure><img src=\"{}\" alt=\"{}\" /></figure>",
                            escape_html(src),
                            escape_html(alt)
                        ));
                    }
                    in_image = None;
                }
                _ => {}
            }
            continue;
        }
        match event {
            Event::Start(tag) => match tag {
                Tag::MetadataBlock(_) => {
                    in_metadata_block = true;
                }
                Tag::FootnoteDefinition(label) => {
                    if active_footnote.is_none() {
                        let saved_body = std::mem::take(&mut body);
                        active_footnote = Some((label.into_string(), saved_body));
                    }
                }
                Tag::Paragraph => body.push_str("<p>"),
                Tag::Heading { level, .. } => {
                    let n = match level {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        HeadingLevel::H3 => 3,
                        HeadingLevel::H4 => 4,
                        HeadingLevel::H5 => 5,
                        HeadingLevel::H6 => 6,
                    };
                    heading_open = Some((n, body.len()));
                    heading_text.clear();
                    heading_break_pending = false;
                }
                Tag::BlockQuote(_) => body.push_str("<blockquote>"),
                Tag::CodeBlock(kind) => {
                    let lang = match kind {
                        CodeBlockKind::Fenced(info) => info.into_string(),
                        CodeBlockKind::Indented => String::new(),
                    };
                    in_code_block = Some(lang);
                    code_buf.clear();
                }
                Tag::List(Some(start)) => {
                    if start == 1 {
                        body.push_str("<ol>");
                    } else {
                        body.push_str(&format!("<ol start=\"{start}\">"));
                    }
                }
                Tag::List(None) => body.push_str("<ul>"),
                Tag::Item => body.push_str("<li>"),
                Tag::Table(aligns) => {
                    alignments = aligns;
                    body.push_str("<div class=\"table-wrap\"><table>");
                }
                Tag::TableHead => {
                    in_table_head = true;
                    col_idx = 0;
                    body.push_str("<thead><tr>");
                }
                Tag::TableRow => {
                    col_idx = 0;
                    body.push_str("<tr>");
                }
                Tag::TableCell => {
                    let align = alignments.get(col_idx).copied().unwrap_or(Alignment::None);
                    let style = match align {
                        Alignment::Center => " style=\"text-align:center\"",
                        Alignment::Right => " style=\"text-align:right\"",
                        Alignment::Left => " style=\"text-align:left\"",
                        Alignment::None => "",
                    };
                    body.push_str(if in_table_head { "<th" } else { "<td" });
                    body.push_str(style);
                    body.push('>');
                    col_idx += 1;
                }
                Tag::Emphasis => body.push_str("<em>"),
                Tag::Strong => body.push_str("<strong>"),
                Tag::Strikethrough => body.push_str("<del>"),
                Tag::Link {
                    dest_url, title, ..
                } => {
                    let safe = sanitize_link_url(dest_url.as_ref());
                    body.push_str(&format!("<a href=\"{}\"", escape_html(safe)));
                    if !title.is_empty() {
                        body.push_str(&format!(" title=\"{}\"", escape_html(&title)));
                    }
                    body.push('>');
                }
                Tag::Image {
                    dest_url, title, ..
                } => {
                    let safe = resolve_image_src(
                        dest_url.as_ref(),
                        hooks.base_dir,
                        hooks.inline_local_images,
                    );
                    in_image = Some((safe, title.into_string(), String::new()));
                }
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::FootnoteDefinition => {
                    if let Some((label, saved_body)) = active_footnote.take() {
                        let rendered = std::mem::replace(&mut body, saved_body);
                        if !footnote_defs.contains_key(&label) {
                            footnote_def_order.push(label.clone());
                        }
                        footnote_defs.insert(label, rendered);
                    }
                }
                TagEnd::Paragraph => body.push_str("</p>\n"),
                TagEnd::Heading(_) => {
                    if let Some((n, start_idx)) = heading_open.take() {
                        heading_count += 1;
                        let base_slug = markdown::github_heading_slug(&heading_text);
                        let base = if base_slug.is_empty() {
                            format!("section-{heading_count}")
                        } else {
                            base_slug
                        };
                        let mut dup_idx = *seen_slugs
                            .entry(base.clone())
                            .and_modify(|c| *c += 1)
                            .or_insert(0);
                        let mut id = if dup_idx == 0 {
                            base.clone()
                        } else {
                            format!("{base}-{dup_idx}")
                        };
                        while !used_ids.insert(id.clone()) {
                            dup_idx += 1;
                            id = format!("{base}-{dup_idx}");
                        }
                        let open_tag = format!("<h{n} id=\"{}\">", escape_html(&id));
                        body.insert_str(start_idx, &open_tag);
                        body.push_str(&format!("</h{n}>\n"));
                        if !heading_text.trim().is_empty() && n <= 3 && active_footnote.is_none() {
                            toc.push((n, id, heading_text.trim().to_owned()));
                        }
                        heading_text.clear();
                        heading_break_pending = false;
                    }
                }
                TagEnd::BlockQuote(_) => body.push_str("</blockquote>\n"),
                TagEnd::List(true) => body.push_str("</ol>\n"),
                TagEnd::List(false) => body.push_str("</ul>\n"),
                TagEnd::Item => body.push_str("</li>\n"),
                TagEnd::Table => body.push_str("</tbody></table></div>\n"),
                TagEnd::TableHead => {
                    in_table_head = false;
                    body.push_str("</tr></thead><tbody>\n");
                }
                TagEnd::TableRow => body.push_str("</tr>\n"),
                TagEnd::TableCell => body.push_str(if in_table_head { "</th>" } else { "</td>" }),
                TagEnd::Emphasis => body.push_str("</em>"),
                TagEnd::Strong => body.push_str("</strong>"),
                TagEnd::Strikethrough => body.push_str("</del>"),
                TagEnd::Link => body.push_str("</a>"),
                _ => {}
            },
            Event::Text(text) => {
                let heading_acc = if heading_open.is_some() {
                    flush_heading_break(&mut heading_text, &mut heading_break_pending, &text);
                    Some(&mut heading_text)
                } else {
                    None
                };
                push_text_with_highlights(&mut body, heading_acc, &text);
            }
            Event::Code(code) => {
                if heading_open.is_some() {
                    flush_heading_break(&mut heading_text, &mut heading_break_pending, &code);
                    heading_text.push_str(&code);
                }
                body.push_str("<code>");
                body.push_str(&escape_html(&code));
                body.push_str("</code>");
            }
            Event::FootnoteReference(label) => {
                let label_str = label.into_string();
                let num = if let Some(&existing) = footnote_nums.get(&label_str) {
                    existing
                } else {
                    let next = footnote_order.len() + 1;
                    footnote_order.push(label_str.clone());
                    footnote_nums.insert(label_str.clone(), next);
                    next
                };
                let occ = footnote_ref_counts
                    .entry(label_str.clone())
                    .and_modify(|c| *c += 1)
                    .or_insert(1);
                let safe_id = sanitize_footnote_id(&label_str);
                let ref_id = if *occ == 1 {
                    format!("fnref-{safe_id}")
                } else {
                    format!("fnref-{safe_id}-{occ}")
                };
                body.push_str(&format!(
                    "<sup class=\"footnote-ref\" id=\"{ref_id}\"><a href=\"#fn-{safe_id}\">{num}</a></sup>"
                ));
            }
            Event::InlineMath(math) => {
                body.push_str(&latex_to_mathml(&math, false));
            }
            Event::DisplayMath(math) => {
                body.push_str("<div class=\"math-block\">");
                body.push_str(&latex_to_mathml(&math, true));
                body.push_str("</div>\n");
            }
            Event::SoftBreak => body.push('\n'),
            Event::HardBreak => push_hard_break(
                &mut body,
                heading_open.is_some(),
                &heading_text,
                &mut heading_break_pending,
            ),
            Event::InlineHtml(html) if is_inline_br_html(&html) => push_hard_break(
                &mut body,
                heading_open.is_some(),
                &heading_text,
                &mut heading_break_pending,
            ),
            Event::Rule => body.push_str("<hr />\n"),
            Event::TaskListMarker(checked) => {
                body.push_str(if checked {
                    "<span class=\"task-box checked\" aria-checked=\"true\"><svg viewBox=\"0 0 12 12\" width=\"10\" height=\"10\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M2.2 6.3 4.8 8.9 9.8 3.4\"/></svg></span>"
                } else {
                    "<span class=\"task-box\" aria-checked=\"false\"></span>"
                });
            }
            _ => {}
        }
    }

    if let Some((label, saved_body)) = active_footnote.take() {
        let rendered = std::mem::replace(&mut body, saved_body);
        if !footnote_defs.contains_key(&label) {
            footnote_def_order.push(label.clone());
        }
        footnote_defs.insert(label, rendered);
    }

    let mut body = upgrade_callouts(body);

    if !footnote_defs.is_empty() {
        let mut ordered_labels: Vec<String> = Vec::with_capacity(footnote_defs.len());
        let mut emitted: HashSet<String> = HashSet::new();
        for label in &footnote_order {
            if footnote_defs.contains_key(label) && emitted.insert(label.clone()) {
                ordered_labels.push(label.clone());
            }
        }
        for label in &footnote_def_order {
            if emitted.insert(label.clone()) {
                ordered_labels.push(label.clone());
            }
        }
        if !ordered_labels.is_empty() {
            body.push_str("\n<section class=\"footnotes\">\n<hr />\n<ol>\n");
            for label in ordered_labels {
                if let Some(def_html) = footnote_defs.get(&label) {
                    let safe_id = sanitize_footnote_id(&label);
                    let mut item_html = upgrade_callouts(def_html.clone());
                    let backref = if footnote_ref_counts.contains_key(&label) {
                        format!(
                            " <a class=\"footnote-backref\" href=\"#fnref-{safe_id}\" aria-label=\"Back to reference\">↩</a>"
                        )
                    } else {
                        String::new()
                    };
                    if !backref.is_empty() {
                        if let Some(pos) = item_html.rfind("</p>") {
                            item_html.insert_str(pos, &backref);
                        } else {
                            item_html.push_str(&backref);
                        }
                    }
                    body.push_str(&format!("<li id=\"fn-{safe_id}\">{item_html}</li>\n"));
                }
            }
            body.push_str("</ol>\n</section>\n");
        }
    }

    let toc_items_html: String = if toc.len() >= 2 {
        let mut items = String::new();
        for (level, id, label) in &toc {
            items.push_str(&format!(
                "<li class=\"l{level}\"><a href=\"#{}\">{}</a></li>",
                escape_html(id),
                escape_html(label)
            ));
        }
        items
    } else {
        String::new()
    };
    let toc_html = if !toc_items_html.is_empty() && hooks.pdf.is_none() {
        format!(
            "<aside class=\"toc\"><div class=\"toc-title\">{}</div><ul>{toc_items_html}</ul></aside>",
            escape_html(t.export_toc_title)
        )
    } else {
        String::new()
    };
    let page_size_css = hooks
        .pdf
        .map(|cfg| cfg.page_size.css_size())
        .unwrap_or("A4");
    let page_margin_css = hooks
        .pdf
        .map(|cfg| cfg.margin.css_margin())
        .unwrap_or("18mm");
    let print_bg_css = if hooks
        .pdf
        .is_some_and(|cfg| cfg.color_mode == PdfColorMode::MatchTheme)
    {
        "var(--paper)"
    } else {
        "#ffffff"
    };

    let effective_preset = if theme.serif && theme.prose_font == ProseFont::System {
        ProseFont::Serif
    } else {
        theme.prose_font
    };
    let effective_style =
        crate::typography::infer_font_style(&theme.prose_font_family, effective_preset);
    let default_code_stack = "\"JetBrains Mono\", ui-monospace, \"Cascadia Code\", \"SFMono-Regular\", Consolas, \"PingFang SC\", \"Microsoft YaHei\", monospace";
    let code_font_stack = match css_quote_font_family(&theme.code_font_family) {
        Some(custom) => format!("{custom}, {default_code_stack}"),
        None => default_code_stack.to_owned(),
    };
    let base_prose_stack = match effective_style {
        ProseFont::Serif => {
            "\"Source Serif 4\", \"Songti SC\", \"Source Han Serif SC\", \"Noto Serif CJK SC\", \"STSong\", Georgia, serif"
        }
        ProseFont::Mono => code_font_stack.as_str(),
        ProseFont::System => {
            "\"Inter\", -apple-system, BlinkMacSystemFont, \"PingFang SC\", \"HarmonyOS Sans SC\", \"Source Han Sans SC\", \"Noto Sans CJK SC\", \"Microsoft YaHei\", \"Segoe UI\", sans-serif"
        }
    };
    let font_stack = match css_quote_font_family(&theme.prose_font_family) {
        Some(custom) => format!("{custom}, {base_prose_stack}"),
        None => base_prose_stack.to_owned(),
    };
    let prose_px = theme.prose_size.clamp(
        crate::typography::PROSE_SIZE_MIN,
        crate::typography::PROSE_SIZE_MAX,
    );
    let line_height_ratio = f32::from(theme.line_height_x100.clamp(120, 220)) / 100.0;
    let code_px = theme.code_size.clamp(
        crate::typography::CODE_SIZE_MIN,
        crate::typography::CODE_SIZE_MAX,
    );
    let code_lh = crate::typography::CODE_BLOCK_LINE_HEIGHT;
    let inline_code_em = crate::typography::INLINE_CODE_SCALE;
    let table_em = crate::typography::TABLE_CELL_SCALE;
    let h1 = crate::typography::heading_metrics(1);
    let h2 = crate::typography::heading_metrics(2);
    let h3 = crate::typography::heading_metrics(3);
    let h4 = crate::typography::heading_metrics(4);
    let (h1_scale, h1_lh) = (h1.scale, h1.line_height);
    let (h2_scale, h2_lh) = (h2.scale, h2.line_height);
    let (h3_scale, h3_lh) = (h3.scale, h3.line_height);
    let (h4_scale, h4_lh) = (h4.scale, h4.line_height);
    let code_ligatures_css = if theme.code_ligatures {
        "normal"
    } else {
        "none"
    };
    let title_clean = escape_html(strip_markdown_extension(title));
    let mark_bg = if theme.dark {
        "rgba(235, 196, 52, 0.24)"
    } else {
        "rgba(245, 208, 66, 0.34)"
    };
    let paper = hex(theme.paper);
    let rail = hex(theme.rail);
    let edge = hex(theme.edge);
    let ink = hex(theme.ink);
    let muted = hex(theme.muted);
    let accent = hex(theme.accent);
    let has_toc = !toc_html.is_empty();
    let enable_scrollspy = has_toc && !hooks.ql_placeholders;
    const TOC_SCROLLSPY_SCRIPT: &str = "(function(){var links=Array.prototype.slice.call(document.querySelectorAll('aside.toc a[href^=\"#\"]'));if(!links.length)return;var items=links.map(function(a){var id=decodeURIComponent(a.getAttribute('href').slice(1));return{a:a,el:document.getElementById(id)};}).filter(function(x){return x.el;});if(!items.length)return;var active=null,raf=0;function setActive(it){if(active===it)return;if(active)active.a.classList.remove('active');active=it;if(active){active.a.classList.add('active');var toc=document.querySelector('aside.toc');if(toc){var r=active.a.getBoundingClientRect(),tr=toc.getBoundingClientRect();if(r.top<tr.top+24||r.bottom>tr.bottom-24){active.a.scrollIntoView({block:'nearest'});}}}}function update(){raf=0;var cur=items[0];if(window.innerHeight+window.scrollY>=document.documentElement.scrollHeight-4){cur=items[items.length-1];}else{for(var i=0;i<items.length;i++){if(items[i].el.getBoundingClientRect().top<=110){cur=items[i];}else{break;}}}setActive(cur);}function schedule(){if(!raf)raf=requestAnimationFrame(update);}window.addEventListener('scroll',schedule,{passive:true});window.addEventListener('resize',schedule,{passive:true});links.forEach(function(a){a.addEventListener('click',function(){var f=items.find(function(x){return x.a===a;});if(f)setActive(f);});});update();})();";
    let csp_script_directive = if enable_scrollspy {
        format!(" script-src {};", csp_script_sha256(TOC_SCROLLSPY_SCRIPT))
    } else {
        String::new()
    };
    let scrollspy_script_tag = if enable_scrollspy {
        format!("\n<script>{TOC_SCROLLSPY_SCRIPT}</script>")
    } else {
        String::new()
    };
    let layout_class = if has_toc { "layout has-toc" } else { "layout" };
    let toc_hover = if theme.dark {
        "rgba(255, 255, 255, 0.05)"
    } else {
        "rgba(0, 0, 0, 0.04)"
    };
    let (ar, ag, ab) = (
        (theme.accent >> 16) & 0xff,
        (theme.accent >> 8) & 0xff,
        theme.accent & 0xff,
    );
    let toc_active = format!(
        "rgba({ar}, {ag}, {ab}, {})",
        if theme.dark { 0.18 } else { 0.10 }
    );
    let export_col_css = match theme.column {
        0..=660 => "clamp(620px, 50vw, 820px)",
        661..=780 => "clamp(700px, 58vw, 980px)",
        781..=900 => "clamp(780px, 66vw, 1140px)",
        _ => "min(100%, 1360px)",
    };

    let html_lang = theme.language.html_lang();

    format!(
        r#"<!DOCTYPE html>
<html lang="{html_lang}">
<head>
<meta charset="utf-8" />
<meta http-equiv="Content-Security-Policy" content="default-src 'none';{csp_script_directive} img-src data: file: http: https:; style-src 'unsafe-inline'; font-src data: file:;" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>{title_clean}</title>
<style>
:root {{
  --paper: {paper};
  --rail: {rail};
  --edge: {edge};
  --ink: {ink};
  --muted: {muted};
  --accent: {accent};
  --toc-hover: {toc_hover};
  --toc-active: {toc_active};
  --toc-w: clamp(230px, 18vw, 310px);
}}
* {{ box-sizing: border-box; }}
html {{ scroll-behavior: smooth; }}
body {{
  margin: 0;
  background: var(--paper);
  color: var(--ink);
  font-family: {font_stack};
  font-size: {prose_px}px;
  line-height: {line_height_ratio:.2};
  text-autospace: normal;
  hanging-punctuation: allow-end;
  line-break: strict;
  -webkit-font-smoothing: antialiased;
}}
.layout {{
  display: flex;
  justify-content: center;
  padding: clamp(32px, 4vh, 56px) clamp(24px, 4vw, 64px) 96px;
}}
.layout.has-toc {{
  margin-left: var(--toc-w);
}}
article {{
  width: 100%;
  max-width: {export_col_css};
  min-width: 0;
}}
aside.toc {{
  position: fixed;
  top: 0;
  left: 0;
  bottom: 0;
  width: var(--toc-w);
  padding: 28px 14px 40px 18px;
  background: var(--rail);
  border-right: 1px solid var(--edge);
  overflow-y: auto;
  overscroll-behavior: contain;
  scrollbar-width: thin;
  scrollbar-color: var(--edge) transparent;
  font-size: 13px;
  line-height: 1.55;
  color: var(--muted);
}}
aside.toc::-webkit-scrollbar {{ width: 6px; }}
aside.toc::-webkit-scrollbar-thumb {{ background: var(--edge); border-radius: 3px; }}
aside.toc::-webkit-scrollbar-track {{ background: transparent; }}
.toc-title {{
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.06em;
  text-transform: uppercase;
  padding: 0 10px;
  margin-bottom: 10px;
  color: var(--muted);
}}
aside.toc ul {{ list-style: none; padding: 0; margin: 0; }}
aside.toc li {{ margin: 2px 0; }}
aside.toc li.l1 > a {{ font-weight: 500; }}
aside.toc li.l2 {{ padding-left: 12px; }}
aside.toc li.l3 {{ padding-left: 24px; }}
aside.toc li.l4 {{ padding-left: 36px; }}
aside.toc a {{
  display: block;
  padding: 5px 10px;
  border-radius: 6px;
  color: var(--muted);
  text-decoration: none;
  overflow-wrap: break-word;
  transition: color 0.15s ease, background-color 0.15s ease;
}}
aside.toc a:hover {{
  color: var(--ink);
  background: var(--toc-hover);
}}
aside.toc a.active {{
  color: var(--accent);
  font-weight: 500;
  background: var(--toc-active);
}}
h1, h2, h3, h4 {{ color: var(--ink); scroll-margin-top: 28px; }}
h1 {{ font-size: {h1_scale:.2}em; font-weight: 700; line-height: {h1_lh:.2}; margin: 0 0 0.65em; }}
h2 {{ font-size: {h2_scale:.2}em; font-weight: 700; line-height: {h2_lh:.2}; margin: 1.75em 0 0.5em; }}
h3 {{ font-size: {h3_scale:.2}em; font-weight: 600; line-height: {h3_lh:.2}; margin: 1.45em 0 0.42em; }}
h4 {{ font-size: {h4_scale:.2}em; font-weight: 600; line-height: {h4_lh:.2}; margin: 1.25em 0 0.35em; }}
p {{ margin: 0 0 1.05em; }}
a {{ color: var(--accent); text-underline-offset: 3px; overflow-wrap: anywhere; }}
mark {{ background: {mark_bg}; color: inherit; padding: 0.05em 0.28em; border-radius: 3px; }}
sup.footnote-ref {{ font-size: 0.78em; line-height: 0; margin-left: 1px; }}
sup.footnote-ref a {{ text-decoration: none; padding: 0 2px; }}
.footnotes {{ margin-top: 2.4em; font-size: 0.9em; color: var(--muted); }}
.footnotes hr {{ margin: 1.5em 0 1em; }}
.footnotes ol {{ padding-left: 1.4em; margin: 0; }}
.footnotes li {{ margin: 0.45em 0; }}
.footnotes p {{ margin: 0 0 0.4em; }}
.footnotes p:last-child {{ margin-bottom: 0; }}
a.footnote-backref {{ text-decoration: none; margin-left: 4px; }}
hr {{ border: 0; border-top: 1px solid var(--edge); margin: 2em 0; }}
blockquote {{
  margin: 1.2em 0;
  padding: 0.15em 0 0.15em 14px;
  border-left: 3px solid var(--accent);
  color: var(--muted);
}}
blockquote p {{ margin: 0 0 0.65em; }}
blockquote p:last-child {{ margin-bottom: 0; }}
li {{ margin: 0.28em 0; }}
li:has(> .task-box), li:has(> p > .task-box) {{
  list-style: none;
  margin-left: -1.35em;
}}
.task-box {{
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 15px;
  height: 15px;
  margin-right: 8px;
  vertical-align: -2.5px;
  border-radius: 4px;
  border: 1.5px solid var(--edge);
  background: var(--paper);
  color: #ffffff;
  box-sizing: border-box;
}}
.task-box.checked {{
  background: var(--accent);
  border-color: var(--accent);
}}
code {{
  font-family: {code_font_stack};
  font-size: {inline_code_em:.2}em;
  font-variant-ligatures: {code_ligatures_css};
  font-variant-numeric: tabular-nums;
  background: var(--rail);
  border: 1px solid var(--edge);
  color: var(--accent);
  padding: 1px 5px;
  border-radius: 4px;
  overflow-wrap: anywhere;
}}
.code-card {{
  margin: 1.25em 0;
  background: var(--rail);
  border: 1px solid var(--edge);
  border-radius: 10px;
  overflow: hidden;
}}
.code-lang {{
  font-family: {code_font_stack};
  font-size: 12px;
  color: var(--muted);
  padding: 8px 14px;
  border-bottom: 1px solid var(--edge);
}}
.code-card pre {{
  margin: 0;
  padding: 12px 16px;
  overflow-x: auto;
  white-space: pre;
  font-size: {code_px}px;
  line-height: {code_lh:.2};
  -webkit-overflow-scrolling: touch;
}}
.code-card code {{
  background: none;
  border: 0;
  font-size: inherit;
  color: var(--ink);
  padding: 0;
  white-space: pre;
  overflow-wrap: normal;
}}
.table-wrap {{
  margin: 1.3em 0;
  border: 1px solid var(--edge);
  border-radius: 10px;
  overflow-x: auto;
  -webkit-overflow-scrolling: touch;
}}
table {{
  width: 100%;
  min-width: max-content;
  border-collapse: collapse;
  font-size: {table_em:.2}em;
  font-variant-numeric: tabular-nums;
}}
th, td {{
  padding: 10px 14px;
  border-bottom: 1px solid var(--edge);
  text-align: left;
}}
th {{
  background: var(--rail);
  font-weight: 600;
}}
tr:last-child td {{ border-bottom: 0; }}
figure {{ margin: 1.4em 0; text-align: center; }}
figure img {{ max-width: 100%; height: auto; border-radius: 10px; border: 1px solid var(--edge); }}
.mermaid-card {{
  margin: 1.4em 0;
  padding: 14px 16px;
  background: var(--paper);
  border: 1px solid var(--edge);
  border-radius: 10px;
  overflow-x: auto;
  -webkit-overflow-scrolling: touch;
}}
.mermaid-card svg {{
  max-width: none;
  height: auto;
  display: block;
  margin: 0 auto;
}}
.mermaid-card svg > rect.background {{
  fill: transparent !important;
}}
.math-block {{
  margin: 1.2em 0;
  padding: 8px 4px;
  overflow-x: auto;
  overflow-y: hidden;
  -webkit-overflow-scrolling: touch;
}}
.math-block math {{
  display: block;
  width: max-content;
  margin: 0 auto;
}}
math {{
  font-size: 1.05em;
}}
.callout {{
  margin: 1.25em 0;
  padding: 12px 16px;
  border-left: 3.5px solid var(--callout-accent, var(--accent));
  background: var(--callout-bg, var(--rail));
  border-radius: 0 8px 8px 0;
}}
.callout-title {{
  font-size: 12px;
  font-weight: 600;
  letter-spacing: 0.04em;
  color: var(--callout-accent, var(--accent));
  margin-bottom: 4px;
}}
.callout p {{ margin: 0 0 0.5em; color: var(--ink); }}
.callout p:last-child {{ margin-bottom: 0; }}
.callout-note {{ --callout-accent: #2d6cdf; --callout-bg: rgba(45, 108, 223, 0.07); }}
.callout-tip {{ --callout-accent: #1d8a56; --callout-bg: rgba(29, 138, 86, 0.07); }}
.callout-important {{ --callout-accent: #7c4dff; --callout-bg: rgba(124, 77, 255, 0.07); }}
.callout-warning {{ --callout-accent: #c97a16; --callout-bg: rgba(201, 122, 22, 0.08); }}
.callout-caution {{ --callout-accent: #cf3a3a; --callout-bg: rgba(207, 58, 58, 0.07); }}
li:has(> input[type="checkbox"]) {{
  list-style: none;
  margin-left: -1.35em;
}}
li > input[type="checkbox"] {{
  margin-right: 0.4em;
  vertical-align: -1px;
  accent-color: var(--accent);
}}
thead {{ display: table-header-group; }}
@media (max-width: 1024px) {{
  aside.toc {{ display: none; }}
  .layout.has-toc {{ margin-left: 0; padding: 40px 24px 80px; }}
}}
@media print {{
  @page {{ size: {page_size_css}; margin: {page_margin_css}; background-color: {print_bg_css}; }}
  * {{ -webkit-print-color-adjust: exact; print-color-adjust: exact; }}
  html, body {{ background: {print_bg_css}; font-size: 12.5px; line-height: 1.6; }}
  aside.toc {{ display: none; }}
  .layout, .layout.has-toc {{ margin-left: 0; padding: 0; display: block; }}
  article {{ max-width: 100%; }}
  h1 {{ margin: 0 0 0.5em; }}
  h2 {{ margin: 1.25em 0 0.4em; }}
  h3 {{ margin: 1.05em 0 0.35em; }}
  h4 {{ margin: 0.9em 0 0.3em; }}
  p {{ margin: 0 0 0.72em; }}
  li {{ margin: 0.18em 0; }}
  hr {{ margin: 1.2em 0; }}
  blockquote {{ margin: 0.85em 0; }}
  .code-card, .table-wrap, figure, .mermaid-card, .callout {{ margin: 0.85em 0; }}
  .code-head {{ padding: 5px 12px; font-size: 10.5px; }}
  .code-card pre {{ padding: 9px 12px; font-size: 11px; line-height: 1.48; white-space: pre-wrap; overflow-wrap: anywhere; overflow-x: visible; }}
  .math-block {{ margin: 0.8em 0; padding: 4px 2px; }}
  th, td {{ padding: 6px 10px; }}
  thead {{ display: table-header-group; }}
  h1, h2, h3, h4 {{ break-after: avoid; page-break-after: avoid; }}
  .mermaid-card, .math-block, .callout, figure, img, tr {{ break-inside: avoid; page-break-inside: avoid; }}
  .mermaid-card svg {{ max-width: 100%; }}
  .table-wrap {{ overflow: visible; }}
  table {{ min-width: 0; }}
}}
</style>
</head>
<body>
{toc_html}
<div class="{layout_class}">
<article>
{body}</article>
</div>{scrollspy_script_tag}
</body>
</html>
"#
    )
}

fn upgrade_callouts(body: String) -> String {
    const KINDS: [(&str, &str, &str); 5] = [
        ("[!NOTE]", "note", "NOTE"),
        ("[!TIP]", "tip", "TIP"),
        ("[!IMPORTANT]", "important", "IMPORTANT"),
        ("[!WARNING]", "warning", "WARNING"),
        ("[!CAUTION]", "caution", "CAUTION"),
    ];
    let mut out = String::with_capacity(body.len());
    let mut rest = body.as_str();
    while let Some(bq_start) = rest.find("<blockquote><p>") {
        out.push_str(&rest[..bq_start]);
        let after_open = &rest[bq_start + "<blockquote><p>".len()..];
        let matched = KINDS.iter().find_map(|&(marker, cls, title)| {
            let tail = after_open.strip_prefix(marker)?;
            // Must be followed by whitespace, newline, `<br />`, or `</p>`.
            let trimmed = if let Some(t) = tail.strip_prefix("<br />\n") {
                t
            } else if let Some(t) = tail.strip_prefix("<br />") {
                t
            } else if let Some(t) = tail.strip_prefix("</p>\n") {
                return Some((cls, title, t, false));
            } else if let Some(t) = tail.strip_prefix("</p>") {
                return Some((cls, title, t, false));
            } else if tail.starts_with(char::is_whitespace) {
                tail.trim_start()
            } else {
                return None;
            };
            Some((cls, title, trimmed, true))
        });
        if let Some((cls, title, after_marker, keep_p)) = matched
            && let Some(bq_end) = after_marker.find("</blockquote>")
        {
            let inner = &after_marker[..bq_end];
            out.push_str(&format!(
                "<div class=\"callout callout-{cls}\"><div class=\"callout-title\">{title}</div>"
            ));
            if keep_p {
                out.push_str("<p>");
            }
            out.push_str(inner);
            out.push_str("</div>");
            rest = &after_marker[bq_end + "</blockquote>".len()..];
            continue;
        }
        out.push_str("<blockquote><p>");
        rest = after_open;
    }
    out.push_str(rest);
    out
}

fn normalized_url_scheme(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_ascii_control() && !c.is_ascii_whitespace())
        .collect::<String>()
        .to_ascii_lowercase()
}

fn has_scheme(normalized: &str) -> bool {
    let prefix = normalized.split(['/', '?', '#']).next().unwrap_or("");
    prefix.contains(':')
}

fn sanitize_link_url(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "#";
    }
    let norm = normalized_url_scheme(trimmed);
    if norm.starts_with("http://")
        || norm.starts_with("https://")
        || norm.starts_with("mailto:")
        || norm.starts_with('#')
        || !has_scheme(&norm)
    {
        trimmed
    } else {
        "#"
    }
}

fn sanitize_image_url(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "";
    }
    let norm = normalized_url_scheme(trimmed);
    if norm.starts_with("http://")
        || norm.starts_with("https://")
        || norm.starts_with("data:image/")
        || !has_scheme(&norm)
    {
        trimmed
    } else {
        ""
    }
}

fn resolve_image_src(raw: &str, base_dir: Option<&Path>, inline_local: bool) -> String {
    let safe = sanitize_image_url(raw);
    if safe.is_empty() {
        return String::new();
    }
    let norm = normalized_url_scheme(safe);
    if norm.starts_with("http://")
        || norm.starts_with("https://")
        || norm.starts_with("data:image/")
    {
        return safe.to_owned();
    }
    let Some(base) = base_dir else {
        return safe.to_owned();
    };
    let candidate = Path::new(safe);
    let resolved = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        crate::storage::join_relative_path(base, candidate)
    };
    let final_path = std::fs::canonicalize(&resolved).unwrap_or(resolved);
    if inline_local && let Some(data_uri) = inline_local_image_data_uri(&final_path) {
        return data_uri;
    }
    path_to_file_url(&final_path)
}

fn inline_local_image_data_uri(path: &Path) -> Option<String> {
    const MAX_INLINE_IMAGE_BYTES: u64 = 4 * 1024 * 1024;
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_INLINE_IMAGE_BYTES {
        return None;
    }
    let mime = match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        Some("bmp") => "image/bmp",
        Some("avif") => "image/avif",
        _ => return None,
    };
    let bytes = std::fs::read(path).ok()?;
    let b64 = encode_base64(&bytes);
    Some(format!("data:{mime};base64,{b64}"))
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Convert a local filesystem path into a properly percent-encoded `file:///` URL.
pub fn path_to_file_url(path: &Path) -> String {
    let display = crate::storage::display_path(path);
    let slashed = display.replace('\\', "/");
    let mut out = String::from("file://");
    if !slashed.starts_with('/') {
        out.push('/');
    }
    for byte in slashed.as_bytes() {
        match *byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => {
                out.push(*byte as char);
            }
            b => {
                use std::fmt::Write as _;
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

/// Compute a Content-Security-Policy `'sha256-...'` source expression for an
/// exact inline `<script>` body so trusted internal scripts can run without
/// enabling `'unsafe-inline'`.
pub fn csp_script_sha256(script: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(script.as_bytes());
    format!("'sha256-{}'", encode_base64(&digest))
}

/// Add a `'sha256-...'` hash to the document's `Content-Security-Policy` `script-src`
/// directive without creating duplicate `script-src` clauses.
pub fn append_csp_script_hash(html: String, script_hash: &str) -> String {
    if html.contains("script-src ") {
        html.replacen("script-src ", &format!("script-src {script_hash} "), 1)
    } else {
        html.replacen(
            "default-src 'none';",
            &format!("default-src 'none'; script-src {script_hash};"),
            1,
        )
    }
}

/// Sanitize an inline Mermaid SVG before embedding into exported/preview HTML
/// by parsing it with `html5ever` and re-serializing only allowlisted SVG
/// elements and safe attributes (stripping `<script>`, `<foreignObject>`,
/// `<animate>`/`<set>`, `on*` event handlers, and non-allowlisted `href` URLs).
pub fn sanitize_mermaid_svg(svg: &str) -> String {
    sanitize_mermaid_svg_with_prefix(svg, None)
}

/// Same as [`sanitize_mermaid_svg`], optionally prefixing all internal `id`
/// definitions and `#id` / `url(#id)` references so multiple inline SVGs in the
/// same HTML/PDF/Long-Image document never collide on `<clipPath id="clip1">`
/// or `<linearGradient>` IDs.
fn sanitize_mermaid_svg_with_prefix(svg: &str, id_prefix: Option<&str>) -> String {
    use html5ever::{ParseOpts, parse_document, tendril::TendrilSink};
    use markup5ever_rcdom::{Handle, NodeData, RcDom};

    fn prefix_url_fragments(val: &str, prefix: &str) -> String {
        let mut out = String::with_capacity(val.len() + 16);
        let mut rest = val;
        while let Some(idx) = rest.to_ascii_lowercase().find("url(") {
            out.push_str(&rest[..idx + 4]);
            rest = &rest[idx + 4..];
            let trimmed_start = rest.trim_start();
            let ws_len = rest.len() - trimmed_start.len();
            out.push_str(&rest[..ws_len]);
            rest = trimmed_start;
            if let Some(after_quote) = rest.strip_prefix('"') {
                out.push('"');
                rest = after_quote;
                if let Some(after_hash) = rest.strip_prefix('#') {
                    out.push('#');
                    out.push_str(prefix);
                    rest = after_hash;
                }
            } else if let Some(after_quote) = rest.strip_prefix('\'') {
                out.push('\'');
                rest = after_quote;
                if let Some(after_hash) = rest.strip_prefix('#') {
                    out.push('#');
                    out.push_str(prefix);
                    rest = after_hash;
                }
            } else if let Some(after_hash) = rest.strip_prefix('#') {
                out.push('#');
                out.push_str(prefix);
                rest = after_hash;
            }
        }
        out.push_str(rest);
        out
    }

    fn is_allowed_svg_tag(lower: &str) -> bool {
        matches!(
            lower,
            "svg"
                | "g"
                | "defs"
                | "symbol"
                | "use"
                | "title"
                | "desc"
                | "metadata"
                | "path"
                | "rect"
                | "circle"
                | "ellipse"
                | "line"
                | "polyline"
                | "polygon"
                | "text"
                | "tspan"
                | "textpath"
                | "marker"
                | "clippath"
                | "mask"
                | "pattern"
                | "lineargradient"
                | "radialgradient"
                | "stop"
                | "filter"
                | "fegaussianblur"
                | "fedropshadow"
                | "feoffset"
                | "feblend"
                | "fecolormatrix"
                | "femerge"
                | "femergenode"
                | "feflood"
                | "fecomposite"
                | "image"
                | "style"
                | "a"
        )
    }

    fn is_safe_svg_href(val: &str) -> bool {
        let norm = normalized_url_scheme(val.trim());
        norm.starts_with("https://") || norm.starts_with("http://") || norm.starts_with('#')
    }

    fn is_safe_svg_image_href(val: &str) -> bool {
        let norm = normalized_url_scheme(val.trim());
        norm.starts_with("data:image/png;base64,")
            || norm.starts_with("data:image/jpeg;base64,")
            || norm.starts_with("data:image/gif;base64,")
            || norm.starts_with("data:image/webp;base64,")
    }

    fn is_safe_svg_style_attr(val: &str) -> bool {
        let lower = val.to_ascii_lowercase();
        if lower.contains("javascript:")
            || lower.contains("expression(")
            || lower.contains("@import")
        {
            return false;
        }
        // Only allow internal fragment references `url(#...)` in inline style attributes.
        let mut rest = lower.as_str();
        while let Some(idx) = rest.find("url(") {
            let after = rest[idx + 4..].trim_start();
            let unquoted = after
                .strip_prefix('"')
                .or_else(|| after.strip_prefix('\''))
                .unwrap_or(after);
            if !unquoted.starts_with('#') {
                return false;
            }
            rest = &rest[idx + 4..];
        }
        true
    }

    fn strip_external_css_urls(css: &str) -> String {
        let mut out = String::with_capacity(css.len());
        let mut rest = css;
        loop {
            let lower = rest.to_ascii_lowercase();
            let Some(idx) = lower.find("url(") else {
                out.push_str(rest);
                break;
            };
            out.push_str(&rest[..idx]);
            let after_open = &rest[idx + 4..];
            let Some(close_rel) = after_open.find(')') else {
                // Unterminated url( — drop the remainder safely.
                out.push_str("none");
                break;
            };
            let inner = after_open[..close_rel].trim();
            let unquoted = inner
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| inner.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
                .unwrap_or(inner)
                .trim();
            if unquoted.starts_with('#') {
                out.push_str(&rest[idx..idx + 4 + close_rel + 1]);
            } else {
                out.push_str("none");
            }
            rest = &after_open[close_rel + 1..];
        }
        out
    }

    fn sanitize_style_text(css: &str) -> String {
        let filtered = css
            .lines()
            .filter(|line| {
                let l = line.to_ascii_lowercase();
                !l.contains("javascript:") && !l.contains("expression(") && !l.contains("@import")
            })
            .collect::<Vec<_>>()
            .join("\n");
        let no_ext_urls = strip_external_css_urls(&filtered);
        escape_html(&no_ext_urls)
    }

    fn serialize_svg_node(
        handle: &Handle,
        out: &mut String,
        in_style: bool,
        id_prefix: Option<&str>,
    ) {
        match &handle.data {
            NodeData::Text { contents } => {
                let text = contents.borrow();
                if in_style {
                    let mut css = sanitize_style_text(&text);
                    if let Some(prefix) = id_prefix {
                        css = prefix_url_fragments(&css, prefix);
                        // Also scope `#merman` root ID selectors if present.
                        css = css.replace("#merman", &format!("#{prefix}merman"));
                    }
                    out.push_str(&css);
                } else {
                    out.push_str(&escape_html(&text));
                }
            }
            NodeData::Element { name, attrs, .. } => {
                let tag = name.local.as_ref();
                let lower = tag.to_ascii_lowercase();
                if !is_allowed_svg_tag(&lower) {
                    return;
                }
                out.push('<');
                out.push_str(tag);
                for attr in attrs.borrow().iter() {
                    let attr_local = attr.name.local.as_ref();
                    let attr_lower = attr_local.to_ascii_lowercase();
                    if attr_lower.starts_with("on") {
                        continue;
                    }
                    let val = attr.value.as_ref();
                    let is_xlink_href = attr_lower == "href"
                        && attr
                            .name
                            .prefix
                            .as_ref()
                            .is_some_and(|p| p.as_ref().eq_ignore_ascii_case("xlink"));
                    if attr_lower == "href"
                        || attr_lower == "xlink:href"
                        || attr_lower == "src"
                        || attr_lower == "action"
                        || attr_lower == "formaction"
                    {
                        let allowed = if lower == "image" {
                            is_safe_svg_image_href(val)
                        } else {
                            is_safe_svg_href(val)
                        };
                        if !allowed {
                            continue;
                        }
                    } else if attr_lower == "style" && !is_safe_svg_style_attr(val) {
                        continue;
                    }
                    let scoped_val: std::borrow::Cow<'_, str> = if let Some(prefix) = id_prefix {
                        if attr_lower == "id" && !val.is_empty() {
                            std::borrow::Cow::Owned(format!("{prefix}{val}"))
                        } else if (attr_lower == "href" || attr_lower == "xlink:href")
                            && let Some(frag) = val.trim().strip_prefix('#')
                        {
                            std::borrow::Cow::Owned(format!("#{prefix}{frag}"))
                        } else if val.contains("url(") || val.contains("URL(") {
                            std::borrow::Cow::Owned(prefix_url_fragments(val, prefix))
                        } else {
                            std::borrow::Cow::Borrowed(val)
                        }
                    } else {
                        std::borrow::Cow::Borrowed(val)
                    };
                    out.push(' ');
                    if is_xlink_href {
                        out.push_str("xlink:href");
                    } else if let Some(prefix) = &attr.name.prefix
                        && !prefix.is_empty()
                    {
                        out.push_str(prefix.as_ref());
                        out.push(':');
                        out.push_str(attr_local);
                    } else {
                        out.push_str(attr_local);
                    }
                    out.push_str("=\"");
                    out.push_str(&escape_html(&scoped_val));
                    out.push('"');
                }
                let children = handle.children.borrow();
                if children.is_empty() {
                    out.push_str("/>");
                } else {
                    out.push('>');
                    let child_in_style = lower == "style";
                    for child in children.iter() {
                        serialize_svg_node(child, out, child_in_style, id_prefix);
                    }
                    out.push_str("</");
                    out.push_str(tag);
                    out.push('>');
                }
            }
            _ => {}
        }
    }

    fn collect_svgs(handle: &Handle, out: &mut String, id_prefix: Option<&str>) {
        if let NodeData::Element { name, .. } = &handle.data
            && name.local.as_ref().eq_ignore_ascii_case("svg")
        {
            serialize_svg_node(handle, out, false, id_prefix);
            return;
        }
        for child in handle.children.borrow().iter() {
            collect_svgs(child, out, id_prefix);
        }
    }

    let dom = parse_document(RcDom::default(), ParseOpts::default())
        .from_utf8()
        .read_from(&mut svg.as_bytes());
    let Ok(dom) = dom else {
        return String::new();
    };
    let mut out = String::with_capacity(svg.len());
    collect_svgs(&dom.document, &mut out, id_prefix);
    out
}

/// Lightweight, zero-JS LaTeX-to-MathML converter for offline HTML/PDF vector math rendering.
pub fn latex_to_mathml(latex: &str, display: bool) -> String {
    let trimmed = latex.trim();
    let mode = if display { "block" } else { "inline" };
    let inner = MathMlParser::new(trimmed).parse_until(None);
    format!(
        "<math xmlns=\"http://www.w3.org/1998/Math/MathML\" display=\"{mode}\"><mrow>{inner}</mrow></math>"
    )
}

struct MathMlParser<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> MathMlParser<'a> {
    fn new(src: &'a str) -> Self {
        Self { src, pos: 0 }
    }

    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += ch.len_utf8();
        Some(ch)
    }

    fn skip_ws(&mut self) {
        while let Some(ch) = self.peek() {
            if ch.is_whitespace() {
                self.bump();
            } else {
                break;
            }
        }
    }

    fn parse_until(&mut self, stop: Option<char>) -> String {
        let mut out = String::new();
        while let Some(ch) = self.peek() {
            if stop == Some(ch) {
                self.bump();
                break;
            }
            if ch.is_whitespace() {
                self.bump();
                continue;
            }
            if let Some(atom) = self.parse_scripted_atom() {
                out.push_str(&atom);
            } else {
                self.bump();
            }
        }
        out
    }

    fn parse_scripted_atom(&mut self) -> Option<String> {
        let base = self.parse_atom()?;
        let mut sub: Option<String> = None;
        let mut sup: Option<String> = None;
        loop {
            self.skip_ws();
            match self.peek() {
                Some('_') if sub.is_none() => {
                    self.bump();
                    sub = Some(self.parse_atom().unwrap_or_else(|| "<mrow></mrow>".into()));
                }
                Some('^') if sup.is_none() => {
                    self.bump();
                    sup = Some(self.parse_atom().unwrap_or_else(|| "<mrow></mrow>".into()));
                }
                _ => break,
            }
        }
        Some(match (sub, sup) {
            (Some(lo), Some(hi)) => format!("<msubsup>{base}{lo}{hi}</msubsup>"),
            (Some(lo), None) => format!("<msub>{base}{lo}</msub>"),
            (None, Some(hi)) => format!("<msup>{base}{hi}</msup>"),
            (None, None) => base,
        })
    }

    fn parse_group(&mut self) -> String {
        self.skip_ws();
        if self.peek() == Some('{') {
            self.bump();
            format!("<mrow>{}</mrow>", self.parse_until(Some('}')))
        } else {
            self.parse_atom().unwrap_or_else(|| "<mrow></mrow>".into())
        }
    }

    fn parse_bracket_opt(&mut self) -> Option<String> {
        self.skip_ws();
        if self.peek() == Some('[') {
            self.bump();
            Some(format!("<mrow>{}</mrow>", self.parse_until(Some(']'))))
        } else {
            None
        }
    }

    fn parse_atom(&mut self) -> Option<String> {
        self.skip_ws();
        let ch = self.peek()?;
        match ch {
            '{' => {
                self.bump();
                Some(format!("<mrow>{}</mrow>", self.parse_until(Some('}'))))
            }
            '}' => None,
            '\\' => {
                self.bump();
                Some(self.parse_command())
            }
            '0'..='9' => {
                let start = self.pos;
                while let Some(c) = self.peek() {
                    if c.is_ascii_digit() || c == '.' {
                        self.bump();
                    } else {
                        break;
                    }
                }
                Some(format!(
                    "<mn>{}</mn>",
                    escape_html(&self.src[start..self.pos])
                ))
            }
            c if c.is_alphabetic() => {
                self.bump();
                Some(format!("<mi>{}</mi>", escape_html(&c.to_string())))
            }
            c => {
                self.bump();
                Some(format!("<mo>{}</mo>", escape_html(&c.to_string())))
            }
        }
    }

    fn parse_command(&mut self) -> String {
        let Some(first) = self.peek() else {
            return String::new();
        };
        if !first.is_ascii_alphabetic() {
            self.bump();
            return match first {
                '\\' => "<mspace linebreak=\"newline\" />".into(),
                ',' | ';' | ':' | ' ' => "<mspace width=\"0.2em\" />".into(),
                '!' => String::new(),
                other => format!("<mo>{}</mo>", escape_html(&other.to_string())),
            };
        }
        let start = self.pos;
        while let Some(c) = self.peek() {
            if c.is_ascii_alphabetic() {
                self.bump();
            } else {
                break;
            }
        }
        let cmd = &self.src[start..self.pos];
        match cmd {
            "frac" | "dfrac" | "tfrac" => {
                let num = self.parse_group();
                let den = self.parse_group();
                format!("<mfrac>{num}{den}</mfrac>")
            }
            "sqrt" => {
                if let Some(root) = self.parse_bracket_opt() {
                    let body = self.parse_group();
                    format!("<mroot>{body}{root}</mroot>")
                } else {
                    let body = self.parse_group();
                    format!("<msqrt>{body}</msqrt>")
                }
            }
            "text" | "textrm" | "operatorname" => {
                self.skip_ws();
                if self.peek() == Some('{') {
                    self.bump();
                    let raw_start = self.pos;
                    let mut depth = 1usize;
                    while let Some(c) = self.bump() {
                        if c == '{' {
                            depth += 1;
                        } else if c == '}' {
                            depth -= 1;
                            if depth == 0 {
                                let text = &self.src[raw_start..self.pos - 1];
                                return format!("<mtext>{}</mtext>", escape_html(text));
                            }
                        }
                    }
                    format!("<mtext>{}</mtext>", escape_html(&self.src[raw_start..]))
                } else {
                    String::new()
                }
            }
            "mathbf" | "boldsymbol" => {
                let inner = self.parse_group();
                format!("<mstyle mathvariant=\"bold\">{inner}</mstyle>")
            }
            "mathrm" => {
                let inner = self.parse_group();
                format!("<mstyle mathvariant=\"normal\">{inner}</mstyle>")
            }
            "left" | "right" => {
                self.skip_ws();
                match self.peek() {
                    Some('.') => {
                        self.bump();
                        String::new()
                    }
                    Some('\\') => {
                        self.bump();
                        self.parse_command()
                    }
                    Some(c) => {
                        self.bump();
                        format!("<mo stretchy=\"true\">{}</mo>", escape_html(&c.to_string()))
                    }
                    None => String::new(),
                }
            }
            "quad" => "<mspace width=\"1em\" />".into(),
            "qquad" => "<mspace width=\"2em\" />".into(),
            "alpha" => "<mi>α</mi>".into(),
            "beta" => "<mi>β</mi>".into(),
            "gamma" => "<mi>γ</mi>".into(),
            "delta" => "<mi>δ</mi>".into(),
            "epsilon" | "varepsilon" => "<mi>ε</mi>".into(),
            "zeta" => "<mi>ζ</mi>".into(),
            "eta" => "<mi>η</mi>".into(),
            "theta" | "vartheta" => "<mi>θ</mi>".into(),
            "lambda" => "<mi>λ</mi>".into(),
            "mu" => "<mi>μ</mi>".into(),
            "nu" => "<mi>ν</mi>".into(),
            "xi" => "<mi>ξ</mi>".into(),
            "pi" => "<mi>π</mi>".into(),
            "rho" => "<mi>ρ</mi>".into(),
            "sigma" => "<mi>σ</mi>".into(),
            "tau" => "<mi>τ</mi>".into(),
            "phi" | "varphi" => "<mi>φ</mi>".into(),
            "chi" => "<mi>χ</mi>".into(),
            "psi" => "<mi>ψ</mi>".into(),
            "omega" => "<mi>ω</mi>".into(),
            "Gamma" => "<mi>Γ</mi>".into(),
            "Delta" => "<mi>Δ</mi>".into(),
            "Theta" => "<mi>Θ</mi>".into(),
            "Lambda" => "<mi>Λ</mi>".into(),
            "Pi" => "<mi>Π</mi>".into(),
            "Sigma" => "<mi>Σ</mi>".into(),
            "Phi" => "<mi>Φ</mi>".into(),
            "Psi" => "<mi>Ψ</mi>".into(),
            "Omega" => "<mi>Ω</mi>".into(),
            "infty" => "<mi>∞</mi>".into(),
            "partial" => "<mo>∂</mo>".into(),
            "nabla" => "<mo>∇</mo>".into(),
            "sum" => "<mo>∑</mo>".into(),
            "prod" => "<mo>∏</mo>".into(),
            "int" => "<mo>∫</mo>".into(),
            "iint" => "<mo>∬</mo>".into(),
            "oint" => "<mo>∮</mo>".into(),
            "pm" => "<mo>±</mo>".into(),
            "mp" => "<mo>∓</mo>".into(),
            "times" => "<mo>×</mo>".into(),
            "div" => "<mo>÷</mo>".into(),
            "cdot" => "<mo>·</mo>".into(),
            "cdots" => "<mo>⋯</mo>".into(),
            "ldots" | "dots" => "<mo>…</mo>".into(),
            "le" | "leq" => "<mo>≤</mo>".into(),
            "ge" | "geq" => "<mo>≥</mo>".into(),
            "ne" | "neq" => "<mo>≠</mo>".into(),
            "approx" => "<mo>≈</mo>".into(),
            "equiv" => "<mo>≡</mo>".into(),
            "sim" => "<mo>∼</mo>".into(),
            "propto" => "<mo>∝</mo>".into(),
            "to" | "rightarrow" => "<mo>→</mo>".into(),
            "leftarrow" => "<mo>←</mo>".into(),
            "leftrightarrow" => "<mo>↔</mo>".into(),
            "Rightarrow" | "implies" => "<mo>⇒</mo>".into(),
            "Leftarrow" => "<mo>⇐</mo>".into(),
            "Leftrightarrow" | "iff" => "<mo>⇔</mo>".into(),
            "in" => "<mo>∈</mo>".into(),
            "notin" => "<mo>∉</mo>".into(),
            "subset" => "<mo>⊂</mo>".into(),
            "subseteq" => "<mo>⊆</mo>".into(),
            "cup" => "<mo>∪</mo>".into(),
            "cap" => "<mo>∩</mo>".into(),
            "forall" => "<mo>∀</mo>".into(),
            "exists" => "<mo>∃</mo>".into(),
            "emptyset" | "varnothing" => "<mi>∅</mi>".into(),
            "sin" | "cos" | "tan" | "log" | "ln" | "exp" | "lim" | "max" | "min" | "sup"
            | "inf" | "det" | "arg" => format!("<mi>{cmd}</mi>"),
            _ => format!("<mi>{}</mi>", escape_html(cmd)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_sanitization_blocks_xss_schemes_and_allows_safe_urls() {
        assert_eq!(sanitize_link_url("javascript:alert(1)"), "#");
        assert_eq!(sanitize_link_url("java\tscript:alert(1)"), "#");
        assert_eq!(sanitize_link_url("java\nscript:alert(1)"), "#");
        assert_eq!(
            sanitize_link_url("data:text/html,<script>alert(1)</script>"),
            "#"
        );
        assert_eq!(sanitize_link_url("vbscript:msgbox(1)"), "#");
        assert_eq!(
            sanitize_link_url("https://example.com/a"),
            "https://example.com/a"
        );
        assert_eq!(
            sanitize_link_url("mailto:hi@example.com"),
            "mailto:hi@example.com"
        );
        assert_eq!(sanitize_link_url("#section-1"), "#section-1");
        assert_eq!(sanitize_link_url("./notes/guide.md"), "./notes/guide.md");
    }

    #[test]
    fn image_sanitization_blocks_script_and_html_data_urls() {
        assert_eq!(sanitize_image_url("javascript:alert(1)"), "");
        assert_eq!(
            sanitize_image_url("data:text/html,<svg onload=alert(1)>"),
            ""
        );
        assert_eq!(
            sanitize_image_url("data:image/png;base64,iVBORw0KGgo="),
            "data:image/png;base64,iVBORw0KGgo="
        );
        assert_eq!(sanitize_image_url("./assets/pic.png"), "./assets/pic.png");
    }

    #[test]
    fn pdf_html_export_renders_mathml_mermaid_code_and_page_rules() {
        let md = "# 标题\n\n> [!TIP] 提示内容\n\n## 公式\n\n$E = mc^2$\n\n$$\\frac{a+b}{\\sqrt{c}}$$\n\n## 图表\n\n```mermaid\ngraph LR\nA-->B\n```\n";
        let html = to_html_with_options(
            "demo.md",
            md,
            ExportTheme::default(),
            ExportRenderHooks {
                base_dir: None,
                inline_local_images: false,
                ql_placeholders: false,
                highlight_code: None,
                render_mermaid: Some(&|_| Some("<svg><rect/></svg>".into())),
                pdf: Some(PdfExportConfig {
                    page_size: PdfPageSize::Letter,
                    margin: PdfMargin::Compact,
                    color_mode: PdfColorMode::LightPrint,
                }),
            },
        );
        assert!(html.contains("@page { size: letter; margin: 12mm; background-color: #ffffff; }"));
        assert!(!html.contains("<aside class=\"toc\">"));
        assert!(html.contains("class=\"callout callout-tip\""));
        assert!(html.contains("<div class=\"mermaid-card\"><svg><rect/></svg></div>"));
        assert!(html.contains("<mfrac>"));
        assert!(html.contains("<msqrt>"));
        assert!(html.contains("<msup><mi>c</mi><mn>2</mn></msup>"));
    }

    #[test]
    fn export_suppresses_yaml_and_toml_frontmatter_blocks() {
        let yaml_md =
            "---\ntitle: Secret Meta\ntags: [rust, gpui]\n---\n\n# Visible Heading\n\nBody text.\n";
        let yaml_html = to_html("doc.md", yaml_md, ExportTheme::default());
        assert!(yaml_html.contains("Visible Heading"));
        assert!(yaml_html.contains("Body text."));
        assert!(!yaml_html.contains("Secret Meta"));
        assert!(!yaml_html.contains("tags: [rust, gpui]"));

        let toml_md = "+++\ntitle = \"TOML Meta\"\n+++\n\nHello TOML.\n";
        let toml_html = to_html("doc.md", toml_md, ExportTheme::default());
        assert!(toml_html.contains("Hello TOML."));
        assert!(!toml_html.contains("TOML Meta"));
    }

    #[test]
    fn export_generates_gfm_heading_slugs_with_duplicates_and_symbol_fallback() {
        let md =
            "# 1. 标题层级测试\n\n## FAQ\n\n## FAQ\n\n## !!!\n\n[跳到第一节](#1-标题层级测试)\n";
        let html = to_html("anchors.markdown", md, ExportTheme::default());
        assert!(html.contains("<title>anchors</title>"));
        assert!(html.contains("<h1 id=\"1-标题层级测试\">1. 标题层级测试</h1>"));
        assert!(html.contains("<h2 id=\"faq\">FAQ</h2>"));
        assert!(html.contains("<h2 id=\"faq-1\">FAQ</h2>"));
        assert!(html.contains("<h2 id=\"section-4\">!!!</h2>"));
        assert!(html.contains("href=\"#1-标题层级测试\""));
    }

    #[test]
    fn export_renders_highlights_and_footnotes_cleanly() {
        let md = "# ==重点== 章节\n\n这是一段 ==高亮内容==，保留 a == b == c 不误伤，带脚注[^note1]。\n\n[^note1]: 脚注说明内容。\n";
        let html = to_html("rich.md", md, ExportTheme::default());
        assert!(html.contains("<h1 id=\"重点-章节\"><mark>重点</mark> 章节</h1>"));
        assert!(html.contains("<mark>高亮内容</mark>"));
        assert!(html.contains("a == b == c"));
        assert!(html.contains(
            "<sup class=\"footnote-ref\" id=\"fnref-note1\"><a href=\"#fn-note1\">1</a></sup>"
        ));
        assert!(html.contains("<section class=\"footnotes\">"));
        assert!(html.contains("<li id=\"fn-note1\"><p>脚注说明内容。"));
        assert!(html.contains("href=\"#fnref-note1\""));
    }

    #[test]
    fn quicklook_image_placeholder_hints_follow_export_language() {
        let md = "![Diagram](https://example.com/a.png)\n\n![Local](./pic.png)\n";
        let en_html = to_html_with_options(
            "demo.md",
            md,
            ExportTheme {
                language: UiLanguage::En,
                ..ExportTheme::default()
            },
            ExportRenderHooks {
                inline_local_images: true,
                ql_placeholders: true,
                ..ExportRenderHooks::default()
            },
        );
        assert!(en_html.contains("Quick Look sandbox"));
        assert!(!en_html.contains("空格预览"));

        let zh_html = to_html_with_options(
            "demo.md",
            md,
            ExportTheme {
                language: UiLanguage::ZhCn,
                ..ExportTheme::default()
            },
            ExportRenderHooks {
                inline_local_images: true,
                ql_placeholders: true,
                ..ExportRenderHooks::default()
            },
        );
        assert!(zh_html.contains("空格预览"));
    }

    #[test]
    fn pdf_export_retains_remote_https_images_without_quicklook_placeholders() {
        let md =
            "![Remote](https://example.com/photo.png)\n\n![Http](http://example.com/old.png)\n";
        let html = to_html_with_options(
            "demo.md",
            md,
            ExportTheme::default(),
            ExportRenderHooks {
                inline_local_images: true,
                ql_placeholders: false,
                ..ExportRenderHooks::default()
            },
        );
        assert!(html.contains("<img src=\"https://example.com/photo.png\" alt=\"Remote\" />"));
        assert!(html.contains("<img src=\"http://example.com/old.png\" alt=\"Http\" />"));
        assert!(!html.contains("ql-img-placeholder"));
        assert!(html.contains("img-src data: file: http: https:;"));
    }

    #[test]
    fn strip_markdown_extension_handles_standard_suffixes_case_insensitively() {
        assert_eq!(strip_markdown_extension("notes.md"), "notes");
        assert_eq!(strip_markdown_extension("README.MD"), "README");
        assert_eq!(strip_markdown_extension("guide.markdown"), "guide");
        assert_eq!(strip_markdown_extension("draft.mdown"), "draft");
        assert_eq!(strip_markdown_extension("post.mkd"), "post");
        assert_eq!(strip_markdown_extension("page.mdx"), "page");
        assert_eq!(strip_markdown_extension("plain.txt"), "plain.txt");
        assert_eq!(strip_markdown_extension(".md"), ".md");
    }

    #[test]
    fn html_export_syncs_custom_typography_and_ligatures() {
        let html = to_html(
            "demo.md",
            "# Heading\n\nBody with `code`.\n",
            ExportTheme {
                prose_font_family: "LXGW WenKai".into(),
                code_font_family: "Fira Code".into(),
                prose_size: 18,
                line_height_x100: 185,
                code_size: 15,
                code_ligatures: false,
                ..ExportTheme::default()
            },
        );
        assert!(html.contains("\"LXGW WenKai\", \"Source Serif 4\""));
        assert!(html.contains("\"Fira Code\", \"JetBrains Mono\""));
        assert!(html.contains("font-size: 18px;"));
        assert!(html.contains("line-height: 1.85;"));
        assert!(html.contains("font-size: 15px;"));
        assert!(html.contains("font-variant-ligatures: none;"));
        assert!(html.contains("font-variant-numeric: tabular-nums;"));
    }

    #[test]
    fn sanitizes_mermaid_svg_scripts_handlers_and_javascript_hrefs() {
        let dirty = concat!(
            "<svg/onload=alert(0) xmlns=\"http://www.w3.org/2000/svg\" onload=\"alert(1)\">",
            "<script>alert(2)</script>",
            "<animate attributeName=\"href\" values=\"javascript:alert(24)\"/>",
            "<foreignObject><body><img src=x onerror=alert(3)></body></foreignObject>",
            "<a href=javascript:alert(44)><text>unquoted</text></a>",
            "<a href=\"javascript:alert(4)\" xlink:href='JaVaScRiPt:alert(5)'><text>bad</text></a>",
            "<a href=\"https://markverse.cc\"><text>ok</text></a>",
            "<use href=\"#arrow\"/>",
            "</svg>"
        );
        let clean = sanitize_mermaid_svg(dirty);
        let lower = clean.to_ascii_lowercase();
        assert!(
            clean.contains("xmlns=\"http://www.w3.org/2000/svg\""),
            "clean SVG was: {clean}"
        );
        assert!(!clean.contains(":xmlns"), "clean SVG was: {clean}");
        assert!(!lower.contains("<script"));
        assert!(!lower.contains("<foreignobject"));
        assert!(!lower.contains("<animate"));
        assert!(!lower.contains("onload="));
        assert!(!lower.contains("onerror="));
        assert!(!lower.contains("javascript:"));
        assert!(
            clean.contains("href=\"https://markverse.cc\""),
            "clean SVG was: {clean}"
        );
        assert!(clean.contains("href=\"#arrow\""), "clean SVG was: {clean}");

        let nested_script =
            sanitize_mermaid_svg("<svg><scr<script></script>ipt>alert(22)</script></svg>");
        assert!(!nested_script.to_ascii_lowercase().contains("<script"));
        assert!(!nested_script.to_ascii_lowercase().contains("alert(22)"));

        let img_breakout = sanitize_mermaid_svg("<svg><img/src=x/onerror=alert(23)></svg>");
        assert!(!img_breakout.to_ascii_lowercase().contains("<img"));
        assert!(!img_breakout.to_ascii_lowercase().contains("onerror"));

        // N1: entity-encoded tags inside <style> must stay escaped, and external url(...) must be stripped.
        let style_xss = sanitize_mermaid_svg(
            "<svg><style>.a{fill:red;background:url(https://evil.example/t.png);mask:url(#m1)} &lt;img src=x onerror=alert(1)&gt;</style></svg>",
        );
        assert!(
            !style_xss.contains("<img"),
            "decoded <img> must not appear raw in <style>: {style_xss}"
        );
        assert!(
            !style_xss.contains("https://evil.example"),
            "external CSS url() must be stripped: {style_xss}"
        );
        assert!(
            style_xss.contains("url(#m1)"),
            "internal fragment url(#m1) should be preserved: {style_xss}"
        );

        // N2: C4 Person raster <image> data URIs are preserved while svg+xml and remote URLs are stripped.
        let c4_svg = sanitize_mermaid_svg(concat!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\">",
            "<image xlink:href=\"data:image/png;base64,iVBORw0KGgo=\" width=\"24\" height=\"24\"/>",
            "<image href=\"data:image/svg+xml;base64,PHN2Zz4=\" width=\"24\" height=\"24\"/>",
            "<image href=\"https://evil.example/track.png\" width=\"24\" height=\"24\"/>",
            "</svg>"
        ));
        assert!(
            c4_svg.contains("xlink:href=\"data:image/png;base64,iVBORw0KGgo=\""),
            "C4 PNG image must be preserved: {c4_svg}"
        );
        assert!(
            !c4_svg.contains("image/svg+xml"),
            "SVG data URI in <image> must be stripped: {c4_svg}"
        );
        assert!(
            !c4_svg.contains("https://evil.example"),
            "remote href in <image> must be stripped: {c4_svg}"
        );

        let html = to_html("xss.md", "# Test\n", ExportTheme::default());
        assert!(html.contains("Content-Security-Policy"));
        assert!(html.contains("default-src 'none'"));
        assert!(csp_script_sha256("window.print();").starts_with("'sha256-"));

        // Multi-heading export uses fixed scrollable TOC sidebar + SHA-256-hashed scrollspy.
        let with_toc = to_html(
            "doc.md",
            "# One\n\n## Two\n\nBody\n",
            ExportTheme::default(),
        );
        assert!(with_toc.contains("position: fixed;"));
        assert!(with_toc.contains("overflow-y: auto;"));
        assert!(with_toc.contains("overscroll-behavior: contain;"));
        assert!(with_toc.contains("class=\"layout has-toc\""));
        assert!(with_toc.contains("script-src 'sha256-"));
        assert!(with_toc.contains("<script>"));
        let combined = append_csp_script_hash(with_toc, "'sha256-EXTRA='");
        assert_eq!(combined.matches("script-src ").count(), 1);
        assert!(combined.contains("script-src 'sha256-EXTRA=' 'sha256-"));
    }

    #[test]
    fn scopes_svg_ids_per_mermaid_diagram_to_prevent_clippath_collisions() {
        let md = "```mermaid\ngraph TD\nA-->B\n```\n\n```mermaid\nerDiagram\nUSER ||--o{ DOC : writes\n```\n";
        let mock_svg = r##"<svg xmlns="http://www.w3.org/2000/svg"><defs><clipPath id="clip1"><rect width="50" height="50"/></clipPath></defs><g clip-path="url(#clip1)"><path d="M0 0h10"/></g></svg>"##;
        let html = to_html_with_options(
            "multi.md",
            md,
            ExportTheme::default(),
            ExportRenderHooks {
                render_mermaid: Some(&|_| Some(mock_svg.to_owned())),
                ..ExportRenderHooks::default()
            },
        );
        assert!(
            html.contains(r#"id="mv-m0-clip1""#)
                && html.contains(r#"clip-path="url(#mv-m0-clip1)""#),
            "first diagram should get mv-m0- scoped IDs"
        );
        assert!(
            html.contains(r#"id="mv-m1-clip1""#)
                && html.contains(r#"clip-path="url(#mv-m1-clip1)""#),
            "second diagram should get mv-m1- scoped IDs"
        );
        assert!(
            !html.contains(r#"id="clip1""#),
            "unscoped clip1 ID must not leak into multi-diagram HTML"
        );
    }

    #[test]
    fn export_renders_inline_br_in_tables_and_headings_without_allowing_raw_html() {
        for valid in ["<br>", "<BR>", "<br/>", "<br />", "<br\t/>", "<br >"] {
            assert!(is_inline_br_html(valid), "expected valid br tag: {valid:?}");
        }
        for rejected in [
            "</br>",
            "<br onclick=\"alert(1)\">",
            "<br/onload=alert(1)>",
            "<br / >",
            "<br//>",
            "<break>",
            "<中>",
            "<b中>",
            "<br中>",
        ] {
            assert!(
                !is_inline_br_html(rejected),
                "expected rejected raw html tag: {rejected:?}"
            );
        }

        let md = "# Title<br>Subtitle\n\n## Spaced<br> Subtitle\n\n## Pre <br>Spaced\n\n## Mark<br>==Sub==\n\n## <br>Leading\n\n## Trailing<br>\n\n### Multi<br><br />`Code`\n\n| Col1<br>Unit | Col2 |\n| --- | --- |\n| Line 1<br>Line 2 | A<br />B<br/>C |\n\nInline `<br>` stays escaped; First<BR>Second.\n\nSafe<br onclick=\"alert(1)\">text <script>alert(2)</script>\n";
        let html = to_html("breaks.md", md, ExportTheme::default());
        assert!(
            html.contains("<h1 id=\"title-subtitle\">Title<br />\nSubtitle</h1>"),
            "expected heading line break and spaced slug in HTML: {html}"
        );
        assert!(
            html.contains("<a href=\"#title-subtitle\">Title Subtitle</a>"),
            "expected spaced TOC label for multi-line heading: {html}"
        );
        assert!(
            html.contains("<h2 id=\"spaced-subtitle\">Spaced<br />\n Subtitle</h2>"),
            "expected single hyphen when <br> is followed by space: {html}"
        );
        assert!(
            html.contains("<a href=\"#spaced-subtitle\">Spaced Subtitle</a>"),
            "expected no double space in TOC when <br> is followed by space: {html}"
        );
        assert!(
            html.contains("<h2 id=\"pre-spaced\">Pre <br />\nSpaced</h2>"),
            "expected single hyphen when <br> is preceded by space: {html}"
        );
        assert!(
            html.contains("<a href=\"#pre-spaced\">Pre Spaced</a>"),
            "expected no double space in TOC when <br> is preceded by space: {html}"
        );
        assert!(
            html.contains("<h2 id=\"mark-sub\">Mark<br />\n<mark>Sub</mark></h2>"),
            "expected heading <br> before highlight to separate slug and preserve <mark>: {html}"
        );
        assert!(
            html.contains("<a href=\"#mark-sub\">Mark Sub</a>"),
            "expected spaced TOC label before highlight: {html}"
        );
        assert!(
            html.contains("<h2 id=\"leading\"><br />\nLeading</h2>"),
            "expected leading <br> not to corrupt heading slug: {html}"
        );
        assert!(
            html.contains("<a href=\"#leading\">Leading</a>"),
            "expected leading <br> omitted from TOC text: {html}"
        );
        assert!(
            html.contains("<h2 id=\"trailing\">Trailing<br />\n</h2>"),
            "expected trailing <br> not to corrupt heading slug: {html}"
        );
        assert!(
            html.contains("<a href=\"#trailing\">Trailing</a>"),
            "expected trailing <br> trimmed in TOC: {html}"
        );
        assert!(
            html.contains("<h3 id=\"multi-code\">Multi<br />\n<br />\n<code>Code</code></h3>"),
            "expected consecutive <br> before inline code to produce single space: {html}"
        );
        assert!(
            html.contains("<a href=\"#multi-code\">Multi Code</a>"),
            "expected consecutive <br> collapsed to single space in TOC: {html}"
        );
        assert!(
            html.contains("<th>Col1<br />\nUnit</th>"),
            "expected table header cell <br> rendered in HTML: {html}"
        );
        assert!(
            html.contains("<td>Line 1<br />\nLine 2</td>"),
            "expected table cell <br> rendered in HTML: {html}"
        );
        assert!(
            html.contains("<td>A<br />\nB<br />\nC</td>"),
            "expected <br /> and <br/> rendered in HTML: {html}"
        );
        assert!(
            html.contains("<code>&lt;br&gt;</code>"),
            "code span <br> must remain escaped: {html}"
        );
        assert!(
            html.contains("First<br />\nSecond."),
            "case-insensitive inline <BR> should render as break: {html}"
        );
        let article_start = html.find("<article>").unwrap();
        let article_end = html.find("</article>").unwrap();
        let article = &html[article_start..article_end];
        assert!(
            article.contains("<p>Safetext "),
            "attributed <br> tag must be stripped rather than converted to <br />: {article}"
        );
        assert!(!article.contains("Safe<br"));
        assert!(!article.contains("onclick="));
        assert!(!article.contains("alert(1)"));
        assert!(!article.contains("<script"));
        assert!(!article.contains("</script>"));
    }
}
