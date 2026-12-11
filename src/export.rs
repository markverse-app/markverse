//! Self-contained, theme-matched standalone HTML & print-ready PDF export for Markdown documents.
use crate::{i18n, markdown, preferences::UiLanguage};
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
    pub highlight_code: Option<CodeHighlightHook<'a>>,
    pub render_mermaid: Option<MermaidRenderHook<'a>>,
    pub pdf: Option<PdfExportConfig>,
}

#[derive(Clone, Copy, Debug)]
pub struct ExportTheme {
    pub paper: u32,
    pub rail: u32,
    pub edge: u32,
    pub ink: u32,
    pub muted: u32,
    pub accent: u32,
    pub dark: bool,
    pub serif: bool,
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
            column: 720,
            language: UiLanguage::ZhCn,
        }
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
    let mut heading_count = 0usize;
    let mut seen_slugs: HashMap<String, usize> = HashMap::new();
    let mut used_ids: HashSet<String> = HashSet::new();
    let mut in_metadata_block = false;
    let mut in_code_block: Option<String> = None;
    let mut code_buf = String::new();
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
                        body.push_str("<div class=\"mermaid-card\">");
                        body.push_str(&svg);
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
                    if hooks.inline_local_images && !src.starts_with("data:image/") {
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
                    Some(&mut heading_text)
                } else {
                    None
                };
                push_text_with_highlights(&mut body, heading_acc, &text);
            }
            Event::Code(code) => {
                if heading_open.is_some() {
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
            Event::HardBreak => body.push_str("<br />\n"),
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

    let font_stack = if theme.serif {
        "\"Songti SC\", \"Noto Serif CJK SC\", \"SimSun\", Georgia, serif"
    } else {
        "-apple-system, BlinkMacSystemFont, \"PingFang SC\", \"Microsoft YaHei UI\", \"Segoe UI\", sans-serif"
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
    let col = theme.column;

    let html_lang = theme.language.html_lang();

    format!(
        r#"<!DOCTYPE html>
<html lang="{html_lang}">
<head>
<meta charset="utf-8" />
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
}}
* {{ box-sizing: border-box; }}
body {{
  margin: 0;
  background: var(--paper);
  color: var(--ink);
  font-family: {font_stack};
  font-size: 17px;
  line-height: 1.78;
  text-autospace: normal;
  hanging-punctuation: allow-end;
  line-break: strict;
  -webkit-font-smoothing: antialiased;
}}
.layout {{
  display: flex;
  justify-content: center;
  gap: 48px;
  padding: 56px 28px 96px;
}}
article {{
  width: 100%;
  max-width: {col}px;
  min-width: 0;
}}
aside.toc {{
  width: 210px;
  flex-shrink: 0;
  position: sticky;
  top: 48px;
  align-self: flex-start;
  font-size: 13px;
  line-height: 1.6;
  color: var(--muted);
}}
.toc-title {{
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.06em;
  margin-bottom: 10px;
  color: var(--muted);
}}
aside.toc ul {{ list-style: none; padding: 0; margin: 0; }}
aside.toc li {{ margin: 4px 0; }}
aside.toc li.l2 {{ padding-left: 12px; }}
aside.toc li.l3 {{ padding-left: 24px; }}
aside.toc a {{
  color: var(--muted);
  text-decoration: none;
}}
aside.toc a:hover {{ color: var(--accent); }}
h1, h2, h3 {{ font-weight: 600; line-height: 1.35; color: var(--ink); }}
h1 {{ font-size: 2em; margin: 0 0 0.7em; }}
h2 {{ font-size: 1.48em; margin: 1.8em 0 0.55em; }}
h3 {{ font-size: 1.24em; margin: 1.5em 0 0.45em; }}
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
  font-family: ui-monospace, "Cascadia Code", "SFMono-Regular", Consolas, monospace;
  font-size: 0.88em;
  background: var(--rail);
  color: var(--accent);
  padding: 2px 6px;
  border-radius: 5px;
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
  font-family: ui-monospace, Consolas, monospace;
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
  line-height: 1.6;
  -webkit-overflow-scrolling: touch;
}}
.code-card code {{
  background: none;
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
  font-size: 0.92em;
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
@media (max-width: 980px) {{
  aside.toc {{ display: none; }}
}}
@media print {{
  @page {{ size: {page_size_css}; margin: {page_margin_css}; background-color: {print_bg_css}; }}
  * {{ -webkit-print-color-adjust: exact; print-color-adjust: exact; }}
  html, body {{ background: {print_bg_css}; font-size: 14.5px; line-height: 1.72; }}
  aside.toc {{ display: none; }}
  .layout {{ padding: 0; display: block; }}
  article {{ max-width: 100%; }}
  h1, h2, h3, h4 {{ break-after: avoid; page-break-after: avoid; }}
  .code-card, .mermaid-card, .math-block, .callout, blockquote, figure, img, tr {{ break-inside: avoid; page-break-inside: avoid; }}
  .code-card pre {{ white-space: pre-wrap; overflow-wrap: anywhere; overflow-x: visible; }}
  .mermaid-card svg {{ max-width: 100%; }}
  .table-wrap {{ overflow: visible; }}
  table {{ min-width: 0; }}
}}
</style>
</head>
<body>
<div class="layout">
{toc_html}
<article>
{body}</article>
</div>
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
        base.join(candidate)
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
                ..ExportRenderHooks::default()
            },
        );
        assert!(zh_html.contains("空格预览"));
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
}
