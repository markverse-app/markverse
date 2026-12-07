//! Self-contained, theme-matched standalone HTML export for Markdown documents.
use crate::{i18n, markdown, preferences::UiLanguage};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Parser, Tag, TagEnd};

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

/// Render a Markdown document into a complete, offline-ready HTML5 file with
/// MarkVerse's active theme colors, responsive table of contents and print styles.
pub fn to_html(title: &str, source: &str, theme: ExportTheme) -> String {
    let mut body = String::with_capacity(source.len() * 2);
    let mut toc: Vec<(u8, String, String)> = Vec::new();
    let mut heading_open: Option<(u8, String)> = None;
    let mut heading_text = String::new();
    let mut in_code_block: Option<String> = None;
    let mut code_buf = String::new();
    let mut alignments: Vec<Alignment> = Vec::new();
    let mut in_table_head = false;
    let mut col_idx = 0usize;

    for event in Parser::new_ext(source, markdown::options()) {
        if let Some(lang) = &in_code_block {
            match event {
                Event::Text(text) => code_buf.push_str(&text),
                Event::End(TagEnd::CodeBlock) => {
                    let lang_label = if lang.is_empty() {
                        String::new()
                    } else {
                        format!(
                            "<div class=\"code-lang\">{}</div>",
                            escape_html(lang.split_whitespace().next().unwrap_or(""))
                        )
                    };
                    body.push_str("<div class=\"code-card\">");
                    body.push_str(&lang_label);
                    body.push_str("<pre><code>");
                    body.push_str(&escape_html(&code_buf));
                    body.push_str("</code></pre></div>\n");
                    in_code_block = None;
                    code_buf.clear();
                }
                _ => {}
            }
            continue;
        }
        match event {
            Event::Start(tag) => match tag {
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
                    let id = format!("section-{}", toc.len() + 1);
                    body.push_str(&format!("<h{n} id=\"{id}\">"));
                    heading_open = Some((n, id));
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
                    let safe = if dest_url
                        .trim()
                        .to_ascii_lowercase()
                        .starts_with("javascript:")
                    {
                        "#"
                    } else {
                        dest_url.as_ref()
                    };
                    body.push_str(&format!("<a href=\"{}\"", escape_html(safe)));
                    if !title.is_empty() {
                        body.push_str(&format!(" title=\"{}\"", escape_html(&title)));
                    }
                    body.push('>');
                }
                Tag::Image {
                    dest_url, title, ..
                } => {
                    body.push_str(&format!(
                        "<figure><img src=\"{}\" alt=\"",
                        escape_html(&dest_url)
                    ));
                    if !title.is_empty() {
                        body.push_str(&escape_html(&title));
                    }
                    body.push_str("\" /></figure>");
                }
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Paragraph => body.push_str("</p>\n"),
                TagEnd::Heading(_) => {
                    if let Some((n, id)) = heading_open.take() {
                        body.push_str(&format!("</h{n}>\n"));
                        if !heading_text.trim().is_empty() && n <= 3 {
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
                if heading_open.is_some() {
                    heading_text.push_str(&text);
                }
                body.push_str(&escape_html(&text));
            }
            Event::Code(code) => {
                if heading_open.is_some() {
                    heading_text.push_str(&code);
                }
                body.push_str("<code>");
                body.push_str(&escape_html(&code));
                body.push_str("</code>");
            }
            Event::InlineMath(math) | Event::DisplayMath(math) => {
                body.push_str("<code class=\"math\">");
                body.push_str(&escape_html(&math));
                body.push_str("</code>");
            }
            Event::SoftBreak => body.push('\n'),
            Event::HardBreak => body.push_str("<br />\n"),
            Event::Rule => body.push_str("<hr />\n"),
            Event::TaskListMarker(checked) => {
                body.push_str(if checked {
                    "<input type=\"checkbox\" checked disabled /> "
                } else {
                    "<input type=\"checkbox\" disabled /> "
                });
            }
            _ => {}
        }
    }

    let t = i18n::t(theme.language);
    let toc_html = if toc.len() >= 2 {
        let mut nav = format!(
            "<aside class=\"toc\"><div class=\"toc-title\">{}</div><ul>",
            escape_html(t.export_toc_title)
        );
        for (level, id, label) in &toc {
            nav.push_str(&format!(
                "<li class=\"l{level}\"><a href=\"#{id}\">{}</a></li>",
                escape_html(label)
            ));
        }
        nav.push_str("</ul></aside>");
        nav
    } else {
        String::new()
    };

    let font_stack = if theme.serif {
        "\"Songti SC\", \"Noto Serif CJK SC\", \"SimSun\", Georgia, serif"
    } else {
        "-apple-system, BlinkMacSystemFont, \"PingFang SC\", \"Microsoft YaHei UI\", \"Segoe UI\", sans-serif"
    };
    let title_clean = escape_html(title.trim_end_matches(".md"));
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
a {{ color: var(--accent); text-underline-offset: 3px; }}
hr {{ border: 0; border-top: 1px solid var(--edge); margin: 2em 0; }}
blockquote {{
  margin: 1.2em 0;
  padding: 0.2em 0 0.2em 16px;
  border-left: 3px solid var(--accent);
  color: var(--muted);
}}
code {{
  font-family: ui-monospace, "Cascadia Code", "SFMono-Regular", Consolas, monospace;
  font-size: 0.88em;
  background: var(--rail);
  color: var(--accent);
  padding: 2px 6px;
  border-radius: 5px;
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
  padding: 14px 16px;
  overflow-x: auto;
  line-height: 1.6;
}}
.code-card code {{
  background: none;
  color: var(--ink);
  padding: 0;
}}
.table-wrap {{
  margin: 1.3em 0;
  border: 1px solid var(--edge);
  border-radius: 10px;
  overflow: hidden;
}}
table {{
  width: 100%;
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
figure img {{ max-width: 100%; border-radius: 10px; border: 1px solid var(--edge); }}
@media (max-width: 980px) {{
  aside.toc {{ display: none; }}
}}
@media print {{
  @page {{ margin: 18mm; }}
  body {{ background: #ffffff; }}
  aside.toc {{ display: none; }}
  .layout {{ padding: 0; }}
  article {{ max-width: 100%; }}
  h1, h2, h3, h4 {{ break-after: avoid; page-break-after: avoid; }}
  pre, blockquote, table, figure, img {{ break-inside: avoid; page-break-inside: avoid; }}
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
