//! Pure-Rust Markdown → Microsoft Word (`.docx` / OOXML) exporter.
//!
//! Produces self-contained, spec-compliant `.docx` packages with zero external
//! runtime dependencies (no Pandoc, LibreOffice, or Office required):
//! - Native Word Heading 1–6 styles (`outlineLvl`) for automatic Navigation Pane & TOC
//! - CJK + Latin typography (`Microsoft YaHei` + `Calibri`) and A4 page layout with footer page numbers
//! - Full inline formatting (bold, italic, strike, underline, `==highlight==`, inline code, links, sub/sup)
//! - Native editable Word OMML equations (`<m:oMath>` / `<m:oMathPara>`) for inline & display LaTeX
//! - Multi-level bullet, ordered, and task lists (`☑` / `☐`)
//! - Styled GFM tables with repeating headers, column alignment, and inline cell formatting
//! - Syntax-highlighted code blocks (`syntect` InspiredGitHub)
//! - Blockquotes and color-coded GitHub Callout cards (`NOTE`, `TIP`, `IMPORTANT`, `WARNING`, `CAUTION`)
//! - Embedded local & cached remote images (auto-scaled to A4 width) and 2× rasterized Mermaid diagrams

mod omml;
mod zip_writer;

use crate::desktop::highlight::highlight_tokens;
use crate::desktop::mermaid_preview::rasterize_mermaid_png;
use crate::desktop::theme::resolve_palette;
use crate::media::RemoteImageCache;
use crate::preferences::UiLanguage;
use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
use zip_writer::ZipWriter;

static DOCX_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// A4 printable width in twips: 11906 - 2 * 1440 = 9026 twips (~15.9 cm).
const CONTENT_WIDTH_TWIPS: u32 = 9026;
/// Max embedded image width in EMUs (~15.5 cm = 5,580,000 EMU).
const MAX_IMAGE_WIDTH_EMU: u64 = 5_580_000;
/// Max embedded image height in EMUs (~20.5 cm = 7,380,000 EMU) so tall images fit one page.
const MAX_IMAGE_HEIGHT_EMU: u64 = 7_380_000;
/// 96 DPI: 1 pixel = 9525 EMU.
const EMU_PER_PX: u64 = 9525;

pub(super) fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // Strip XML 1.0 disallowed control chars except \t, \n, \r
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            other => out.push(other),
        }
    }
    out
}

/// Strip leading YAML (`---`) or TOML (`+++`) frontmatter before exporting to Word.
fn strip_frontmatter(source: &str) -> &str {
    let trimmed = source.strip_prefix('\u{feff}').unwrap_or(source);
    for delim in ["---", "+++"] {
        if let Some(after_open) = trimmed
            .strip_prefix(delim)
            .and_then(|s| s.strip_prefix("\r\n").or_else(|| s.strip_prefix('\n')))
        {
            let mut offset = 0usize;
            for line in after_open.split_inclusive('\n') {
                let clean = line.trim_end_matches(['\r', '\n']).trim();
                offset += line.len();
                if clean == delim || (delim == "---" && clean == "...") {
                    return &after_open[offset..];
                }
            }
        }
    }
    trimmed
}

#[derive(Clone, Default)]
struct RunStyle {
    bold: bool,
    italic: bool,
    strike: bool,
    underline: bool,
    highlight: bool,
    code: bool,
    superscript: bool,
    subscript: bool,
    color: Option<&'static str>,
}

impl RunStyle {
    fn rpr_xml(&self) -> String {
        let mut s = String::new();
        if self.code {
            s.push_str(
                "<w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\" w:cs=\"Consolas\" w:eastAsia=\"Microsoft YaHei\"/>",
            );
            s.push_str("<w:sz w:val=\"19\"/><w:szCs w:val=\"19\"/>");
            s.push_str("<w:color w:val=\"C7254E\"/>");
            s.push_str("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"F3F4F6\"/>");
        } else if let Some(col) = self.color {
            s.push_str(&format!("<w:color w:val=\"{col}\"/>"));
        }
        if self.bold {
            s.push_str("<w:b/><w:bCs/>");
        }
        if self.italic {
            s.push_str("<w:i/><w:iCs/>");
        }
        if self.strike {
            s.push_str("<w:strike/>");
        }
        if self.underline {
            s.push_str("<w:u w:val=\"single\"/>");
        }
        if self.highlight {
            s.push_str("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"FFF3A3\"/>");
        }
        if self.superscript {
            s.push_str("<w:vertAlign w:val=\"superscript\"/>");
        } else if self.subscript {
            s.push_str("<w:vertAlign w:val=\"subscript\"/>");
        }
        if s.is_empty() {
            String::new()
        } else {
            format!("<w:rPr>{s}</w:rPr>")
        }
    }
}

struct MediaFile {
    rel_id: String,
    path_in_zip: String,
    ext: &'static str,
    bytes: Vec<u8>,
}

struct HyperlinkRel {
    rel_id: String,
    url: String,
}

#[derive(Clone, Copy)]
struct CalloutStyle {
    label: &'static str,
    accent: &'static str,
    fill: &'static str,
}

fn detect_callout(text: &str) -> Option<(CalloutStyle, String)> {
    let trimmed = text.trim_start();
    let rest = trimmed.strip_prefix("[!")?;
    let end = rest.find(']')?;
    let kind = rest[..end].trim().to_ascii_uppercase();
    let after = rest[end + 1..].trim_start();
    let style = match kind.as_str() {
        "NOTE" => CalloutStyle {
            label: "NOTE",
            accent: "0969DA",
            fill: "F0F6FC",
        },
        "TIP" => CalloutStyle {
            label: "TIP",
            accent: "1A7F37",
            fill: "F0FAF3",
        },
        "IMPORTANT" => CalloutStyle {
            label: "IMPORTANT",
            accent: "8250DF",
            fill: "F7F2FE",
        },
        "WARNING" => CalloutStyle {
            label: "WARNING",
            accent: "9A6700",
            fill: "FFF8E5",
        },
        "CAUTION" => CalloutStyle {
            label: "CAUTION",
            accent: "CF222E",
            fill: "FFF0F0",
        },
        _ => return None,
    };
    Some((style, after.to_owned()))
}

struct DocxBuilder<'a> {
    body: String,
    base_dir: Option<&'a Path>,
    remote_cache: Option<&'a RemoteImageCache>,
    next_rel_id: usize,
    next_docpr_id: usize,
    media: Vec<MediaFile>,
    hyperlinks: Vec<HyperlinkRel>,
    // Active block/inline state
    para_runs: String,
    in_paragraph: bool,
    heading_level: Option<u8>,
    style: RunStyle,
    link_url: Option<String>,
    link_runs: String,
    // Lists: stack of (is_ordered, num_id)
    list_stack: Vec<(bool, u32)>,
    next_ordered_num_id: u32,
    extra_ordered_nums: Vec<u32>,
    pending_list_item: bool,
    task_prefix: Option<bool>,
    pending_footnote_label: Option<String>,
    // Blockquotes & callouts
    blockquote_depth: usize,
    blockquote_paragraphs: Vec<String>,
    // Code blocks
    in_code_block: bool,
    code_lang: String,
    code_buf: String,
    // Tables
    in_table: bool,
    table_aligns: Vec<Alignment>,
    table_rows: Vec<(bool, Vec<String>)>,
    current_row_is_header: bool,
    current_row_cells: Vec<String>,
    in_table_cell: bool,
    // Image alt buffer
    in_image: bool,
    image_src: String,
    image_alt: String,
}

impl<'a> DocxBuilder<'a> {
    fn new(base_dir: Option<&'a Path>, remote_cache: Option<&'a RemoteImageCache>) -> Self {
        Self {
            body: String::with_capacity(32 * 1024),
            base_dir,
            remote_cache,
            // rId1=styles, rId2=numbering, rId3=footer1
            next_rel_id: 4,
            next_docpr_id: 1,
            media: Vec::new(),
            hyperlinks: Vec::new(),
            para_runs: String::new(),
            in_paragraph: false,
            heading_level: None,
            style: RunStyle::default(),
            link_url: None,
            link_runs: String::new(),
            list_stack: Vec::new(),
            next_ordered_num_id: 10,
            extra_ordered_nums: Vec::new(),
            pending_list_item: false,
            task_prefix: None,
            pending_footnote_label: None,
            blockquote_depth: 0,
            blockquote_paragraphs: Vec::new(),
            in_code_block: false,
            code_lang: String::new(),
            code_buf: String::new(),
            in_table: false,
            table_aligns: Vec::new(),
            table_rows: Vec::new(),
            current_row_is_header: false,
            current_row_cells: Vec::new(),
            in_table_cell: false,
            in_image: false,
            image_src: String::new(),
            image_alt: String::new(),
        }
    }

    fn alloc_rel_id(&mut self) -> String {
        let id = format!("rId{}", self.next_rel_id);
        self.next_rel_id += 1;
        id
    }

    fn alloc_docpr_id(&mut self) -> usize {
        let id = self.next_docpr_id;
        self.next_docpr_id += 1;
        id
    }

    fn add_hyperlink(&mut self, url: String) -> String {
        let rel_id = self.alloc_rel_id();
        self.hyperlinks.push(HyperlinkRel {
            rel_id: rel_id.clone(),
            url,
        });
        rel_id
    }

    fn push_run_xml(&mut self, xml: &str) {
        if self.link_url.is_some() {
            self.link_runs.push_str(xml);
        } else {
            self.para_runs.push_str(xml);
        }
    }

    fn push_text_with_highlights(&mut self, text: &str) {
        if self.in_image {
            self.image_alt.push_str(text);
            return;
        }
        // Parse `==highlight==` inline syntax inside ordinary text runs
        if !self.style.code && text.contains("==") {
            let mut rest = text;
            while let Some(open) = rest.find("==") {
                if open > 0 {
                    self.push_plain_run(&rest[..open]);
                }
                let after_open = &rest[open + 2..];
                if let Some(close) = after_open.find("==")
                    && close > 0
                {
                    let prev = self.style.highlight;
                    self.style.highlight = true;
                    self.push_plain_run(&after_open[..close]);
                    self.style.highlight = prev;
                    rest = &after_open[close + 2..];
                    continue;
                }
                self.push_plain_run("==");
                rest = after_open;
            }
            if !rest.is_empty() {
                self.push_plain_run(rest);
            }
            return;
        }
        self.push_plain_run(text);
    }

    fn push_plain_run(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let rpr = if self.link_url.is_some() {
            let mut st = self.style.clone();
            st.underline = true;
            if st.color.is_none() {
                st.color = Some("0969DA");
            }
            st.rpr_xml()
        } else {
            self.style.rpr_xml()
        };
        let xml = format!(
            "<w:r>{rpr}<w:t xml:space=\"preserve\">{}</w:t></w:r>",
            xml_escape(text)
        );
        self.push_run_xml(&xml);
    }

    fn emit_block_xml(&mut self, xml: &str) {
        if self.blockquote_depth > 0 {
            self.blockquote_paragraphs.push(xml.to_owned());
        } else {
            self.body.push_str(xml);
        }
    }

    fn flush_paragraph(&mut self) {
        if !self.in_paragraph && self.heading_level.is_none() {
            return;
        }
        let mut runs = std::mem::take(&mut self.para_runs);
        if let Some(label) = self.pending_footnote_label.take() {
            let prefix = format!(
                "<w:r><w:rPr><w:b/><w:bCs/><w:color w:val=\"0969DA\"/></w:rPr><w:t xml:space=\"preserve\">[{}]: </w:t></w:r>",
                xml_escape(&label)
            );
            runs.insert_str(0, &prefix);
        }
        if let Some(checked) = self.task_prefix.take() {
            let glyph = if checked { "\u{2611} " } else { "\u{2610} " };
            let col = if checked { "1A7F37" } else { "656D76" };
            let prefix = format!(
                "<w:r><w:rPr><w:color w:val=\"{col}\"/></w:rPr><w:t xml:space=\"preserve\">{glyph}</w:t></w:r>"
            );
            runs.insert_str(0, &prefix);
        }
        let level = self.heading_level.take();
        self.in_paragraph = false;

        if self.in_table_cell {
            self.current_row_cells.push(runs);
            return;
        }

        let mut ppr = String::new();
        if let Some(lvl) = level {
            ppr.push_str(&format!("<w:pStyle w:val=\"Heading{lvl}\"/>"));
        } else if self.pending_list_item && !self.list_stack.is_empty() {
            self.pending_list_item = false;
            let ilvl = (self.list_stack.len() - 1).min(8);
            let num_id = self.list_stack.last().map_or(1, |(_, id)| *id);
            ppr.push_str(&format!(
                "<w:numPr><w:ilvl w:val=\"{ilvl}\"/><w:numId w:val=\"{num_id}\"/></w:numPr>"
            ));
            ppr.push_str("<w:spacing w:before=\"40\" w:after=\"60\"/>");
        }

        let ppr_xml = if ppr.is_empty() {
            String::new()
        } else {
            format!("<w:pPr>{ppr}</w:pPr>")
        };
        let para_xml = format!("<w:p>{ppr_xml}{runs}</w:p>");
        self.emit_block_xml(&para_xml);
    }

    fn flush_blockquote(&mut self) {
        let items = std::mem::take(&mut self.blockquote_paragraphs);
        if items.is_empty() {
            return;
        }
        // Check if the first paragraph starts with a GitHub Callout marker (`[!NOTE]`, etc.)
        let first_plain = extract_plain_text_from_para(&items[0]);
        if let Some((callout, remainder)) = detect_callout(&first_plain) {
            let mut inner = String::new();
            inner.push_str(&format!(
                "<w:p><w:pPr><w:spacing w:before=\"40\" w:after=\"60\"/></w:pPr>\
                 <w:r><w:rPr><w:b/><w:bCs/><w:color w:val=\"{}\"/></w:rPr>\
                 <w:t>{}</w:t></w:r></w:p>",
                callout.accent, callout.label
            ));
            if !remainder.is_empty() {
                inner.push_str(&format!(
                    "<w:p><w:pPr><w:spacing w:before=\"20\" w:after=\"40\"/></w:pPr>\
                     <w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
                    xml_escape(&remainder)
                ));
            }
            for extra in items.into_iter().skip(1) {
                inner.push_str(&extra);
            }
            let tbl = format!(
                "<w:tbl>\
                 <w:tblPr>\
                   <w:tblW w:w=\"{CONTENT_WIDTH_TWIPS}\" w:type=\"dxa\"/>\
                   <w:tblBorders>\
                     <w:top w:val=\"none\"/>\
                     <w:bottom w:val=\"none\"/>\
                     <w:right w:val=\"none\"/>\
                     <w:insideH w:val=\"none\"/>\
                     <w:insideV w:val=\"none\"/>\
                     <w:left w:val=\"single\" w:sz=\"24\" w:space=\"0\" w:color=\"{accent}\"/>\
                   </w:tblBorders>\
                   <w:tblCellMar>\
                     <w:top w:w=\"100\" w:type=\"dxa\"/>\
                     <w:bottom w:w=\"100\" w:type=\"dxa\"/>\
                     <w:left w:w=\"180\" w:type=\"dxa\"/>\
                     <w:right w:w=\"140\" w:type=\"dxa\"/>\
                   </w:tblCellMar>\
                 </w:tblPr>\
                 <w:tblGrid><w:gridCol w:w=\"{CONTENT_WIDTH_TWIPS}\"/></w:tblGrid>\
                 <w:tr><w:tc>\
                   <w:tcPr>\
                     <w:tcW w:w=\"{CONTENT_WIDTH_TWIPS}\" w:type=\"dxa\"/>\
                     <w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{fill}\"/>\
                   </w:tcPr>\
                   {inner}\
                 </w:tc></w:tr></w:tbl>\
                 <w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"80\"/></w:pPr></w:p>",
                accent = callout.accent,
                fill = callout.fill
            );
            self.body.push_str(&tbl);
            return;
        }

        // Standard blockquote: left border + subtle indent + muted ink
        let mut inner = String::new();
        for p in items {
            inner.push_str(&p);
        }
        let tbl = format!(
            "<w:tbl>\
             <w:tblPr>\
               <w:tblW w:w=\"{CONTENT_WIDTH_TWIPS}\" w:type=\"dxa\"/>\
               <w:tblBorders>\
                 <w:top w:val=\"none\"/>\
                 <w:bottom w:val=\"none\"/>\
                 <w:right w:val=\"none\"/>\
                 <w:insideH w:val=\"none\"/>\
                 <w:insideV w:val=\"none\"/>\
                 <w:left w:val=\"single\" w:sz=\"18\" w:space=\"0\" w:color=\"D0D7DE\"/>\
               </w:tblBorders>\
               <w:tblCellMar>\
                 <w:top w:w=\"60\" w:type=\"dxa\"/>\
                 <w:bottom w:w=\"60\" w:type=\"dxa\"/>\
                 <w:left w:w=\"180\" w:type=\"dxa\"/>\
                 <w:right w:w=\"100\" w:type=\"dxa\"/>\
               </w:tblCellMar>\
             </w:tblPr>\
             <w:tblGrid><w:gridCol w:w=\"{CONTENT_WIDTH_TWIPS}\"/></w:tblGrid>\
             <w:tr><w:tc>\
               <w:tcPr>\
                 <w:tcW w:w=\"{CONTENT_WIDTH_TWIPS}\" w:type=\"dxa\"/>\
                 <w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"F8FAFC\"/>\
               </w:tcPr>\
               {inner}\
             </w:tc></w:tr></w:tbl>\
             <w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"80\"/></w:pPr></w:p>"
        );
        self.body.push_str(&tbl);
    }

    fn emit_code_block(&mut self, lang: &str, code: &str) {
        let lang_token = lang.split_whitespace().next().unwrap_or("").trim();

        // Mermaid diagram -> rasterize to crisp 2x PNG and embed directly!
        if lang_token.eq_ignore_ascii_case("mermaid") {
            let light_palette = resolve_palette(0, false);
            if let Some(png_bytes) = rasterize_mermaid_png(code, light_palette)
                && self.embed_image_bytes(png_bytes, "png", "Mermaid Diagram", false)
            {
                return;
            }
        }

        // Math fenced block (` ```math ` / ` ```latex `) -> native editable OMML!
        if lang_token.eq_ignore_ascii_case("math") || lang_token.eq_ignore_ascii_case("latex") {
            let xml = omml::latex_to_omml_display_paragraph(code);
            self.emit_block_xml(&xml);
            return;
        }

        let trimmed = code.trim_end_matches(['\r', '\n']);
        let tokens = if !lang_token.is_empty() {
            highlight_tokens(lang_token, trimmed, false)
        } else {
            Vec::new()
        };

        let mut cell_xml = String::new();
        if !lang_token.is_empty() {
            cell_xml.push_str(&format!(
                "<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"40\"/></w:pPr>\
                 <w:r><w:rPr>\
                   <w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\" w:eastAsia=\"Microsoft YaHei\"/>\
                   <w:sz w:val=\"16\"/><w:szCs w:val=\"16\"/>\
                   <w:color w:val=\"656D76\"/>\
                 </w:rPr><w:t>{}</w:t></w:r></w:p>",
                xml_escape(lang_token)
            ));
        }

        let mut code_runs = String::new();
        if tokens.is_empty() {
            for (li, line) in trimmed.split('\n').enumerate() {
                if li > 0 {
                    code_runs.push_str("<w:r><w:br/></w:r>");
                }
                let clean = line.trim_end_matches('\r');
                code_runs.push_str(&format!(
                    "<w:r><w:rPr>\
                       <w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\" w:cs=\"Consolas\" w:eastAsia=\"Microsoft YaHei\"/>\
                       <w:sz w:val=\"18\"/><w:szCs w:val=\"18\"/>\
                       <w:color w:val=\"24292F\"/>\
                     </w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>",
                    xml_escape(clean)
                ));
            }
        } else {
            for tok in &tokens {
                let slice = trimmed.get(tok.range.clone()).unwrap_or("");
                let hex = format!("{:06X}", tok.rgb & 0x00FF_FFFF);
                let bold = if tok.bold { "<w:b/>" } else { "" };
                let italic = if tok.italic { "<w:i/>" } else { "" };
                for (si, part) in slice.split('\n').enumerate() {
                    if si > 0 {
                        code_runs.push_str("<w:r><w:br/></w:r>");
                    }
                    let clean = part.trim_end_matches('\r');
                    if !clean.is_empty() {
                        code_runs.push_str(&format!(
                            "<w:r><w:rPr>\
                               <w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\" w:cs=\"Consolas\" w:eastAsia=\"Microsoft YaHei\"/>\
                               <w:sz w:val=\"18\"/><w:szCs w:val=\"18\"/>\
                               <w:color w:val=\"{hex}\"/>{bold}{italic}\
                             </w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>",
                            xml_escape(clean)
                        ));
                    }
                }
            }
        }
        cell_xml.push_str(&format!(
            "<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"0\" w:line=\"276\" w:lineRule=\"auto\"/></w:pPr>{code_runs}</w:p>"
        ));

        let cant_split = if trimmed.lines().count() <= 35 {
            "<w:trPr><w:cantSplit/></w:trPr>"
        } else {
            ""
        };
        let tbl = format!(
            "<w:tbl>\
             <w:tblPr>\
               <w:tblW w:w=\"{CONTENT_WIDTH_TWIPS}\" w:type=\"dxa\"/>\
               <w:tblBorders>\
                 <w:top w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"E1E4E8\"/>\
                 <w:bottom w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"E1E4E8\"/>\
                 <w:left w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"E1E4E8\"/>\
                 <w:right w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"E1E4E8\"/>\
                 <w:insideH w:val=\"none\"/>\
                 <w:insideV w:val=\"none\"/>\
               </w:tblBorders>\
               <w:tblCellMar>\
                 <w:top w:w=\"120\" w:type=\"dxa\"/>\
                 <w:bottom w:w=\"120\" w:type=\"dxa\"/>\
                 <w:left w:w=\"160\" w:type=\"dxa\"/>\
                 <w:right w:w=\"160\" w:type=\"dxa\"/>\
               </w:tblCellMar>\
             </w:tblPr>\
             <w:tblGrid><w:gridCol w:w=\"{CONTENT_WIDTH_TWIPS}\"/></w:tblGrid>\
             <w:tr>{cant_split}<w:tc>\
               <w:tcPr>\
                 <w:tcW w:w=\"{CONTENT_WIDTH_TWIPS}\" w:type=\"dxa\"/>\
                 <w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"F6F8FA\"/>\
               </w:tcPr>\
               {cell_xml}\
             </w:tc></w:tr></w:tbl>\
             <w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"80\"/></w:pPr></w:p>"
        );
        self.emit_block_xml(&tbl);
    }

    fn flush_table(&mut self) {
        let rows = std::mem::take(&mut self.table_rows);
        let aligns = std::mem::take(&mut self.table_aligns);
        self.in_table = false;
        if rows.is_empty() {
            return;
        }
        let col_count = rows
            .iter()
            .map(|(_, cells)| cells.len())
            .max()
            .unwrap_or(1)
            .max(1);
        let col_w = CONTENT_WIDTH_TWIPS / (col_count as u32);
        let mut grid = String::from("<w:tblGrid>");
        for _ in 0..col_count {
            grid.push_str(&format!("<w:gridCol w:w=\"{col_w}\"/>"));
        }
        grid.push_str("</w:tblGrid>");

        let mut rows_xml = String::new();
        for (is_header, cells) in rows {
            let tr_pr = if is_header {
                "<w:trPr><w:tblHeader/><w:cantSplit/></w:trPr>"
            } else {
                "<w:trPr><w:cantSplit/></w:trPr>"
            };
            rows_xml.push_str("<w:tr>");
            rows_xml.push_str(tr_pr);
            for ci in 0..col_count {
                let cell_runs = cells.get(ci).map(String::as_str).unwrap_or("");
                let jc = match aligns.get(ci).copied().unwrap_or(Alignment::None) {
                    Alignment::Center => "<w:jc w:val=\"center\"/>",
                    Alignment::Right => "<w:jc w:val=\"right\"/>",
                    Alignment::Left | Alignment::None => "<w:jc w:val=\"left\"/>",
                };
                let shd = if is_header {
                    "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"F4F6F8\"/>"
                } else {
                    ""
                };
                let hdr_bold = if is_header {
                    "<w:rPr><w:b/><w:bCs/></w:rPr>"
                } else {
                    ""
                };
                rows_xml.push_str(&format!(
                    "<w:tc>\
                       <w:tcPr><w:tcW w:w=\"{col_w}\" w:type=\"dxa\"/>{shd}<w:vAlign w:val=\"center\"/></w:tcPr>\
                       <w:p><w:pPr><w:spacing w:before=\"20\" w:after=\"20\"/>{jc}{hdr_bold}</w:pPr>{cell_runs}</w:p>\
                     </w:tc>"
                ));
            }
            rows_xml.push_str("</w:tr>");
        }

        let tbl = format!(
            "<w:tbl>\
             <w:tblPr>\
               <w:tblW w:w=\"{CONTENT_WIDTH_TWIPS}\" w:type=\"dxa\"/>\
               <w:tblBorders>\
                 <w:top w:val=\"single\" w:sz=\"6\" w:space=\"0\" w:color=\"D0D7DE\"/>\
                 <w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"0\" w:color=\"D0D7DE\"/>\
                 <w:left w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"D8DEE4\"/>\
                 <w:right w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"D8DEE4\"/>\
                 <w:insideH w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"D8DEE4\"/>\
                 <w:insideV w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"D8DEE4\"/>\
               </w:tblBorders>\
               <w:tblCellMar>\
                 <w:top w:w=\"90\" w:type=\"dxa\"/>\
                 <w:bottom w:w=\"90\" w:type=\"dxa\"/>\
                 <w:left w:w=\"130\" w:type=\"dxa\"/>\
                 <w:right w:w=\"130\" w:type=\"dxa\"/>\
               </w:tblCellMar>\
             </w:tblPr>\
             {grid}{rows_xml}</w:tbl>\
             <w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"100\"/></w:pPr></w:p>"
        );
        self.emit_block_xml(&tbl);
    }

    fn resolve_image_bytes(&self, src: &str) -> Option<(Vec<u8>, &'static str)> {
        let trimmed = src.trim();
        if trimmed.is_empty() {
            return None;
        }
        // Check remote image cache if http(s)
        if crate::media::cache::is_allowed_remote_url(trimmed) {
            if let Some(cache) = self.remote_cache
                && let crate::media::RemoteImageState::Ready(path) = cache.state(trimmed)
            {
                return load_word_compatible_image(&path);
            }
            return None;
        }
        let raw = strip_file_uri(trimmed).unwrap_or(trimmed);
        let decoded = percent_decode_utf8(raw);
        for cand_str in [raw, decoded.as_str()] {
            let p = Path::new(cand_str);
            let candidate = if p.is_absolute() {
                Some(p.to_path_buf())
            } else {
                self.base_dir
                    .map(|b| crate::storage::join_relative_path(b, p))
            };
            if let Some(found) = candidate.filter(|f| f.is_file()) {
                return load_word_compatible_image(&found);
            }
        }
        None
    }

    fn embed_image_bytes(
        &mut self,
        bytes: Vec<u8>,
        ext: &'static str,
        alt: &str,
        inline_mode: bool,
    ) -> bool {
        let (w_px, h_px) = image::load_from_memory(&bytes)
            .map(|img| (img.width().max(1), img.height().max(1)))
            .unwrap_or((600, 400));

        // Scale proportionally to fit A4 content width & page height
        let mut cx = u64::from(w_px) * EMU_PER_PX;
        let mut cy = u64::from(h_px) * EMU_PER_PX;
        if cx > MAX_IMAGE_WIDTH_EMU {
            cy = (cy as f64 * (MAX_IMAGE_WIDTH_EMU as f64 / cx as f64)).round() as u64;
            cx = MAX_IMAGE_WIDTH_EMU;
        }
        if cy > MAX_IMAGE_HEIGHT_EMU {
            cx = (cx as f64 * (MAX_IMAGE_HEIGHT_EMU as f64 / cy as f64)).round() as u64;
            cy = MAX_IMAGE_HEIGHT_EMU;
        }
        cx = cx.max(EMU_PER_PX * 16);
        cy = cy.max(EMU_PER_PX * 16);

        let rel_id = self.alloc_rel_id();
        let docpr_id = self.alloc_docpr_id();
        let idx = self.media.len() + 1;
        let path_in_zip = format!("word/media/image{idx}.{ext}");
        self.media.push(MediaFile {
            rel_id: rel_id.clone(),
            path_in_zip,
            ext,
            bytes,
        });

        let desc = xml_escape(if alt.is_empty() { "Image" } else { alt });
        let drawing_run = format!(
            "<w:r><w:drawing>\
               <wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
                 <wp:extent cx=\"{cx}\" cy=\"{cy}\"/>\
                 <wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>\
                 <wp:docPr id=\"{docpr_id}\" name=\"Picture {docpr_id}\" descr=\"{desc}\"/>\
                 <wp:cNvGraphicFramePr>\
                   <a:graphicFrameLocks xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" noChangeAspect=\"1\"/>\
                 </wp:cNvGraphicFramePr>\
                 <a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\">\
                   <a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
                     <pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
                       <pic:nvPicPr>\
                         <pic:cNvPr id=\"{docpr_id}\" name=\"image{idx}.{ext}\" descr=\"{desc}\"/>\
                         <pic:cNvPicPr/>\
                       </pic:nvPicPr>\
                       <pic:blipFill>\
                         <a:blip r:embed=\"{rel_id}\"/>\
                         <a:stretch><a:fillRect/></a:stretch>\
                       </pic:blipFill>\
                       <pic:spPr>\
                         <a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>\
                         <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>\
                       </pic:spPr>\
                     </pic:pic>\
                   </a:graphicData>\
                 </a:graphic>\
               </wp:inline>\
             </w:drawing></w:r>"
        );

        if inline_mode {
            self.push_run_xml(&drawing_run);
        } else {
            let p = format!(
                "<w:p><w:pPr><w:jc w:val=\"center\"/><w:spacing w:before=\"100\" w:after=\"100\"/></w:pPr>{drawing_run}</w:p>"
            );
            self.emit_block_xml(&p);
        }
        true
    }

    fn handle_inline_html(&mut self, raw: &str) {
        let lower = raw.trim().to_ascii_lowercase();
        if lower == "<br>" || lower == "<br/>" || lower == "<br />" {
            self.push_run_xml("<w:r><w:br/></w:r>");
        } else if lower == "<u>" {
            self.style.underline = true;
        } else if lower == "</u>" {
            self.style.underline = false;
        } else if lower == "<mark>" {
            self.style.highlight = true;
        } else if lower == "</mark>" {
            self.style.highlight = false;
        } else if lower == "<sup>" {
            self.style.superscript = true;
        } else if lower == "</sup>" {
            self.style.superscript = false;
        } else if lower == "<sub>" {
            self.style.subscript = true;
        } else if lower == "</sub>" {
            self.style.subscript = false;
        } else if lower == "<kbd>" {
            self.style.code = true;
        } else if lower == "</kbd>" {
            self.style.code = false;
        } else if lower.starts_with("<img ")
            && let Some(src) = extract_html_attr(raw, "src")
        {
            let alt = extract_html_attr(raw, "alt").unwrap_or_default();
            if let Some((bytes, ext)) = self.resolve_image_bytes(&src) {
                self.embed_image_bytes(bytes, ext, &alt, true);
            } else if !alt.is_empty() {
                self.push_plain_run(&format!("[{alt}]"));
            }
        }
    }

    fn process(&mut self, markdown: &str) {
        let clean = strip_frontmatter(markdown);
        let mut opts = Options::empty();
        opts.insert(Options::ENABLE_TABLES);
        opts.insert(Options::ENABLE_STRIKETHROUGH);
        opts.insert(Options::ENABLE_TASKLISTS);
        opts.insert(Options::ENABLE_MATH);
        opts.insert(Options::ENABLE_FOOTNOTES);

        let parser = Parser::new_ext(clean, opts);
        for ev in parser {
            match ev {
                Event::Start(tag) => self.start_tag(tag),
                Event::End(tag) => self.end_tag(tag),
                Event::Text(text) => {
                    if self.in_code_block {
                        self.code_buf.push_str(&text);
                    } else {
                        self.push_text_with_highlights(&text);
                    }
                }
                Event::Code(code) => {
                    if self.in_image {
                        self.image_alt.push_str(&code);
                    } else {
                        let prev = self.style.code;
                        self.style.code = true;
                        self.push_plain_run(&code);
                        self.style.code = prev;
                    }
                }
                Event::InlineMath(latex) => {
                    let xml = omml::latex_to_omml_inline(&latex);
                    self.push_run_xml(&xml);
                }
                Event::DisplayMath(latex) => {
                    if self.in_paragraph && !self.para_runs.is_empty() {
                        self.flush_paragraph();
                    }
                    let xml = omml::latex_to_omml_display_paragraph(&latex);
                    self.emit_block_xml(&xml);
                }
                Event::SoftBreak => {
                    if self.in_code_block {
                        self.code_buf.push('\n');
                    } else {
                        self.push_plain_run(" ");
                    }
                }
                Event::HardBreak => {
                    if self.in_code_block {
                        self.code_buf.push('\n');
                    } else {
                        self.push_run_xml("<w:r><w:br/></w:r>");
                    }
                }
                Event::Rule => {
                    self.emit_block_xml(
                        "<w:p><w:pPr><w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"1\" w:color=\"D0D7DE\"/></w:pBdr>\
                         <w:spacing w:before=\"120\" w:after=\"120\"/></w:pPr></w:p>",
                    );
                }
                Event::TaskListMarker(checked) => {
                    self.task_prefix = Some(checked);
                }
                Event::FootnoteReference(label) => {
                    let prev_sup = self.style.superscript;
                    let prev_col = self.style.color;
                    self.style.superscript = true;
                    self.style.color = Some("0969DA");
                    self.push_plain_run(&format!("[{label}]"));
                    self.style.superscript = prev_sup;
                    self.style.color = prev_col;
                }
                Event::InlineHtml(html) | Event::Html(html) => {
                    self.handle_inline_html(&html);
                }
            }
        }
    }

    fn start_tag(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Heading { level, .. } => {
                self.heading_level = Some(match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    HeadingLevel::H4 => 4,
                    HeadingLevel::H5 => 5,
                    HeadingLevel::H6 => 6,
                });
                self.para_runs.clear();
            }
            Tag::Paragraph => {
                self.in_paragraph = true;
                self.para_runs.clear();
            }
            Tag::BlockQuote(_) => {
                if self.in_paragraph && !self.para_runs.is_empty() {
                    self.flush_paragraph();
                }
                self.blockquote_depth += 1;
            }
            Tag::CodeBlock(kind) => {
                if self.in_paragraph && !self.para_runs.is_empty() {
                    self.flush_paragraph();
                }
                self.in_code_block = true;
                self.code_buf.clear();
                self.code_lang = match kind {
                    CodeBlockKind::Fenced(info) => info.into_string(),
                    CodeBlockKind::Indented => String::new(),
                };
            }
            Tag::List(start) => {
                // Flush tight parent list item text before descending into a nested sub-list!
                if self.in_paragraph && !self.para_runs.is_empty() {
                    self.flush_paragraph();
                }
                let is_ordered = start.is_some();
                let num_id = if is_ordered {
                    let id = self.next_ordered_num_id;
                    self.next_ordered_num_id += 1;
                    self.extra_ordered_nums.push(id);
                    id
                } else {
                    1
                };
                self.list_stack.push((is_ordered, num_id));
            }
            Tag::Item => {
                self.pending_list_item = true;
                self.in_paragraph = true;
                self.para_runs.clear();
            }
            Tag::FootnoteDefinition(label) => {
                if self.in_paragraph && !self.para_runs.is_empty() {
                    self.flush_paragraph();
                }
                self.pending_footnote_label = Some(label.into_string());
            }
            Tag::Table(aligns) => {
                if self.in_paragraph && !self.para_runs.is_empty() {
                    self.flush_paragraph();
                }
                self.in_table = true;
                self.table_aligns = aligns;
                self.table_rows.clear();
            }
            Tag::TableHead => {
                self.current_row_is_header = true;
                self.style.bold = true;
                self.current_row_cells.clear();
            }
            Tag::TableRow => {
                self.current_row_is_header = false;
                self.current_row_cells.clear();
            }
            Tag::TableCell => {
                self.in_table_cell = true;
                self.in_paragraph = true;
                self.para_runs.clear();
            }
            Tag::Emphasis => self.style.italic = true,
            Tag::Strong => self.style.bold = true,
            Tag::Strikethrough => self.style.strike = true,
            Tag::Link { dest_url, .. } => {
                self.link_url = Some(dest_url.into_string());
                self.link_runs.clear();
            }
            Tag::Image { dest_url, .. } => {
                self.in_image = true;
                self.image_src = dest_url.into_string();
                self.image_alt.clear();
            }
            _ => {}
        }
    }

    fn end_tag(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Heading(_) | TagEnd::Paragraph => {
                self.flush_paragraph();
            }
            TagEnd::BlockQuote(_) => {
                self.blockquote_depth = self.blockquote_depth.saturating_sub(1);
                if self.blockquote_depth == 0 {
                    self.flush_blockquote();
                }
            }
            TagEnd::CodeBlock => {
                self.in_code_block = false;
                let lang = std::mem::take(&mut self.code_lang);
                let code = std::mem::take(&mut self.code_buf);
                self.emit_code_block(&lang, &code);
            }
            TagEnd::List(_) => {
                self.list_stack.pop();
            }
            TagEnd::Item => {
                if self.in_paragraph && !self.para_runs.is_empty() {
                    self.flush_paragraph();
                }
                self.pending_list_item = false;
                self.task_prefix = None;
            }
            TagEnd::FootnoteDefinition => {
                if self.in_paragraph && !self.para_runs.is_empty() {
                    self.flush_paragraph();
                }
                self.pending_footnote_label = None;
            }
            TagEnd::TableHead => {
                self.style.bold = false;
                let cells = std::mem::take(&mut self.current_row_cells);
                if !cells.is_empty() {
                    self.table_rows.push((true, cells));
                }
            }
            TagEnd::TableRow => {
                let cells = std::mem::take(&mut self.current_row_cells);
                if !cells.is_empty() {
                    self.table_rows.push((false, cells));
                }
            }
            TagEnd::TableCell => {
                self.flush_paragraph();
                self.in_table_cell = false;
            }
            TagEnd::Table => {
                self.flush_table();
            }
            TagEnd::Emphasis => self.style.italic = false,
            TagEnd::Strong => self.style.bold = false,
            TagEnd::Strikethrough => self.style.strike = false,
            TagEnd::Link => {
                let url = self.link_url.take();
                let runs = std::mem::take(&mut self.link_runs);
                if let Some(url) = url {
                    let trimmed = url.trim();
                    if trimmed.starts_with("http://")
                        || trimmed.starts_with("https://")
                        || trimmed.starts_with("mailto:")
                    {
                        let rel_id = self.add_hyperlink(trimmed.to_owned());
                        self.para_runs.push_str(&format!(
                            "<w:hyperlink r:id=\"{rel_id}\" w:history=\"1\">{runs}</w:hyperlink>"
                        ));
                    } else {
                        self.para_runs.push_str(&runs);
                    }
                }
            }
            TagEnd::Image => {
                self.in_image = false;
                let src = std::mem::take(&mut self.image_src);
                let alt = std::mem::take(&mut self.image_alt);
                if let Some((bytes, ext)) = self.resolve_image_bytes(&src) {
                    self.embed_image_bytes(bytes, ext, &alt, true);
                } else {
                    let fallback = if alt.is_empty() {
                        format!("[Image: {src}]")
                    } else {
                        format!("[{alt}]")
                    };
                    self.push_plain_run(&fallback);
                }
            }
            _ => {}
        }
    }

    fn finish(self, title: &str) -> Vec<u8> {
        let mut zip = ZipWriter::new();

        // 1. [Content_Types].xml
        let has_png = self.media.iter().any(|m| m.ext == "png");
        let has_jpg = self.media.iter().any(|m| m.ext == "jpg");
        let has_gif = self.media.iter().any(|m| m.ext == "gif");
        let mut content_types = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
             <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
               <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
               <Default Extension=\"xml\" ContentType=\"application/xml\"/>",
        );
        if has_png {
            content_types.push_str("<Default Extension=\"png\" ContentType=\"image/png\"/>");
        }
        if has_jpg {
            content_types.push_str("<Default Extension=\"jpg\" ContentType=\"image/jpeg\"/>");
        }
        if has_gif {
            content_types.push_str("<Default Extension=\"gif\" ContentType=\"image/gif\"/>");
        }
        content_types.push_str(
            "<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
             <Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
             <Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/>\
             <Override PartName=\"/word/footer1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/>\
             <Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>\
             </Types>",
        );
        zip.add_file("[Content_Types].xml", content_types.as_bytes());

        // 2. _rels/.rels
        let root_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
            <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
              <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/>\
              <Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/>\
            </Relationships>";
        zip.add_file("_rels/.rels", root_rels.as_bytes());

        // 3. docProps/core.xml
        let core_xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
             <cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" \
               xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\
               <dc:title>{}</dc:title>\
               <dc:creator>MarkVerse</dc:creator>\
             </cp:coreProperties>",
            xml_escape(title)
        );
        zip.add_file("docProps/core.xml", core_xml.as_bytes());

        // 4. word/_rels/document.xml.rels
        let mut doc_rels = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
             <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
               <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>\
               <Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering\" Target=\"numbering.xml\"/>\
               <Relationship Id=\"rId3\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer\" Target=\"footer1.xml\"/>",
        );
        for link in &self.hyperlinks {
            doc_rels.push_str(&format!(
                "<Relationship Id=\"{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"{}\" TargetMode=\"External\"/>",
                link.rel_id,
                xml_escape(&link.url)
            ));
        }
        for m in &self.media {
            let target = m
                .path_in_zip
                .strip_prefix("word/")
                .unwrap_or(&m.path_in_zip);
            doc_rels.push_str(&format!(
                "<Relationship Id=\"{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"{target}\"/>",
                m.rel_id
            ));
        }
        doc_rels.push_str("</Relationships>");
        zip.add_file("word/_rels/document.xml.rels", doc_rels.as_bytes());

        // 5. word/styles.xml
        zip.add_file("word/styles.xml", styles_xml().as_bytes());

        // 6. word/numbering.xml
        zip.add_file(
            "word/numbering.xml",
            numbering_xml(&self.extra_ordered_nums).as_bytes(),
        );

        // 7. word/footer1.xml (centered page X / Y)
        zip.add_file("word/footer1.xml", footer_xml().as_bytes());

        // 8. word/media/*
        for m in self.media {
            zip.add_file(&m.path_in_zip, &m.bytes);
        }

        // 9. word/document.xml
        let body_xml = if self.body.is_empty() {
            "<w:p/>"
        } else {
            self.body.as_str()
        };
        let doc_xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
             <w:document \
               xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
               xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
               xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\" \
               xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\">\
               <w:body>\
                 {}\
                 <w:sectPr>\
                   <w:footerReference w:type=\"default\" r:id=\"rId3\"/>\
                   <w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
                   <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/>\
                 </w:sectPr>\
               </w:body>\
             </w:document>",
            body_xml
        );
        zip.add_file("word/document.xml", doc_xml.as_bytes());

        zip.finish()
    }
}

fn styles_xml() -> &'static str {
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
     <w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
       <w:docDefaults>\
         <w:rPrDefault><w:rPr>\
           <w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\" w:cs=\"Calibri\" w:eastAsia=\"Microsoft YaHei\"/>\
           <w:sz w:val=\"21\"/><w:szCs w:val=\"21\"/>\
           <w:color w:val=\"1F2328\"/>\
         </w:rPr></w:rPrDefault>\
         <w:pPrDefault><w:pPr>\
           <w:spacing w:before=\"0\" w:after=\"120\" w:line=\"340\" w:lineRule=\"auto\"/>\
         </w:pPr></w:pPrDefault>\
       </w:docDefaults>\
       <w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
         <w:name w:val=\"Normal\"/>\
       </w:style>\
       <w:style w:type=\"paragraph\" w:styleId=\"Heading1\">\
         <w:name w:val=\"heading 1\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/>\
         <w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before=\"320\" w:after=\"140\"/>\
           <w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"4\" w:color=\"E5E7EB\"/></w:pBdr>\
           <w:outlineLvl w:val=\"0\"/></w:pPr>\
         <w:rPr><w:b/><w:bCs/><w:sz w:val=\"40\"/><w:szCs w:val=\"40\"/><w:color w:val=\"111827\"/></w:rPr>\
       </w:style>\
       <w:style w:type=\"paragraph\" w:styleId=\"Heading2\">\
         <w:name w:val=\"heading 2\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/>\
         <w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before=\"260\" w:after=\"110\"/>\
           <w:outlineLvl w:val=\"1\"/></w:pPr>\
         <w:rPr><w:b/><w:bCs/><w:sz w:val=\"32\"/><w:szCs w:val=\"32\"/><w:color w:val=\"111827\"/></w:rPr>\
       </w:style>\
       <w:style w:type=\"paragraph\" w:styleId=\"Heading3\">\
         <w:name w:val=\"heading 3\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/>\
         <w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before=\"220\" w:after=\"90\"/>\
           <w:outlineLvl w:val=\"2\"/></w:pPr>\
         <w:rPr><w:b/><w:bCs/><w:sz w:val=\"27\"/><w:szCs w:val=\"27\"/><w:color w:val=\"1F2937\"/></w:rPr>\
       </w:style>\
       <w:style w:type=\"paragraph\" w:styleId=\"Heading4\">\
         <w:name w:val=\"heading 4\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/>\
         <w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before=\"180\" w:after=\"80\"/>\
           <w:outlineLvl w:val=\"3\"/></w:pPr>\
         <w:rPr><w:b/><w:bCs/><w:sz w:val=\"24\"/><w:szCs w:val=\"24\"/><w:color w:val=\"1F2937\"/></w:rPr>\
       </w:style>\
       <w:style w:type=\"paragraph\" w:styleId=\"Heading5\">\
         <w:name w:val=\"heading 5\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/>\
         <w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before=\"160\" w:after=\"60\"/>\
           <w:outlineLvl w:val=\"4\"/></w:pPr>\
         <w:rPr><w:b/><w:bCs/><w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/><w:color w:val=\"374151\"/></w:rPr>\
       </w:style>\
       <w:style w:type=\"paragraph\" w:styleId=\"Heading6\">\
         <w:name w:val=\"heading 6\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/>\
         <w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before=\"140\" w:after=\"60\"/>\
           <w:outlineLvl w:val=\"5\"/></w:pPr>\
         <w:rPr><w:b/><w:bCs/><w:sz w:val=\"21\"/><w:szCs w:val=\"21\"/><w:color w:val=\"4B5563\"/></w:rPr>\
       </w:style>\
     </w:styles>"
}

fn numbering_xml(ordered_num_ids: &[u32]) -> String {
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
           <w:abstractNum w:abstractNumId=\"1\">",
    );
    let bullets = [
        "\u{2022}", "\u{25E6}", "\u{25AA}", "\u{2022}", "\u{25E6}", "\u{25AA}", "\u{2022}",
        "\u{25E6}", "\u{25AA}",
    ];
    for (lvl, b) in bullets.iter().enumerate() {
        let left = 420 * (lvl as u32 + 1);
        xml.push_str(&format!(
            "<w:lvl w:ilvl=\"{lvl}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/>\
             <w:lvlText w:val=\"{b}\"/><w:lvlJc w:val=\"left\"/>\
             <w:pPr><w:ind w:left=\"{left}\" w:hanging=\"260\"/></w:pPr></w:lvl>"
        ));
    }
    xml.push_str("</w:abstractNum><w:abstractNum w:abstractNumId=\"2\">");
    let fmts = [
        "decimal",
        "lowerLetter",
        "lowerRoman",
        "decimal",
        "lowerLetter",
        "lowerRoman",
        "decimal",
        "lowerLetter",
        "lowerRoman",
    ];
    for (lvl, fmt) in fmts.iter().enumerate() {
        let left = 420 * (lvl as u32 + 1);
        let idx = lvl + 1;
        xml.push_str(&format!(
            "<w:lvl w:ilvl=\"{lvl}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"{fmt}\"/>\
             <w:lvlText w:val=\"%{idx}.\"/><w:lvlJc w:val=\"left\"/>\
             <w:pPr><w:ind w:left=\"{left}\" w:hanging=\"260\"/></w:pPr></w:lvl>"
        ));
    }
    xml.push_str("</w:abstractNum>");
    xml.push_str("<w:num w:numId=\"1\"><w:abstractNumId w:val=\"1\"/></w:num>");
    for &num_id in ordered_num_ids {
        xml.push_str(&format!(
            "<w:num w:numId=\"{num_id}\"><w:abstractNumId w:val=\"2\"/>\
             <w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"1\"/></w:lvlOverride></w:num>"
        ));
    }
    xml.push_str("</w:numbering>");
    xml
}

fn footer_xml() -> &'static str {
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
     <w:ftr xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
       <w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr>\
         <w:r><w:rPr><w:sz w:val=\"18\"/><w:color w:val=\"8C959F\"/></w:rPr><w:fldChar w:fldCharType=\"begin\"/></w:r>\
         <w:r><w:rPr><w:sz w:val=\"18\"/><w:color w:val=\"8C959F\"/></w:rPr><w:instrText xml:space=\"preserve\"> PAGE </w:instrText></w:r>\
         <w:r><w:rPr><w:sz w:val=\"18\"/><w:color w:val=\"8C959F\"/></w:rPr><w:fldChar w:fldCharType=\"end\"/></w:r>\
         <w:r><w:rPr><w:sz w:val=\"18\"/><w:color w:val=\"8C959F\"/></w:rPr><w:t xml:space=\"preserve\"> / </w:t></w:r>\
         <w:r><w:rPr><w:sz w:val=\"18\"/><w:color w:val=\"8C959F\"/></w:rPr><w:fldChar w:fldCharType=\"begin\"/></w:r>\
         <w:r><w:rPr><w:sz w:val=\"18\"/><w:color w:val=\"8C959F\"/></w:rPr><w:instrText xml:space=\"preserve\"> NUMPAGES </w:instrText></w:r>\
         <w:r><w:rPr><w:sz w:val=\"18\"/><w:color w:val=\"8C959F\"/></w:rPr><w:fldChar w:fldCharType=\"end\"/></w:r>\
       </w:p>\
     </w:ftr>"
}

fn extract_plain_text_from_para(xml: &str) -> String {
    let mut out = String::new();
    let mut rest = xml;
    while let Some(pos) = rest.find("<w:t") {
        let after_tag = &rest[pos..];
        let Some(gt) = after_tag.find('>') else {
            break;
        };
        let content_start = &after_tag[gt + 1..];
        let Some(end) = content_start.find("</w:t>") else {
            break;
        };
        out.push_str(
            &content_start[..end]
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&quot;", "\"")
                .replace("&apos;", "'")
                .replace("&amp;", "&"),
        );
        rest = &content_start[end + 6..];
    }
    out
}

fn extract_html_attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let needle = format!("{name}=");
    let pos = lower.find(&needle)?;
    let rest = tag[pos + needle.len()..].trim_start();
    let (quote, after) = if let Some(r) = rest.strip_prefix('"') {
        ('"', r)
    } else {
        let r = rest.strip_prefix('\'')?;
        ('\'', r)
    };
    let end = after.find(quote)?;
    Some(after[..end].to_owned())
}

fn strip_file_uri(src: &str) -> Option<&str> {
    let rest = src
        .strip_prefix("file://")
        .or_else(|| src.strip_prefix("FILE://"))?;
    let path_part = rest
        .strip_prefix("localhost/")
        .map(|_| &rest["localhost".len()..])
        .unwrap_or(rest);
    let bytes = path_part.as_bytes();
    if bytes.len() >= 3 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b':' {
        Some(&path_part[1..])
    } else {
        Some(path_part)
    }
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            )
        {
            out.push(((hi << 4) | lo) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| input.replace("%20", " "))
}

/// Load a local image file in a Word-compatible format (PNG / JPEG / GIF),
/// transcoding WebP / BMP / TIFF to PNG automatically.
fn load_word_compatible_image(path: &Path) -> Option<(Vec<u8>, &'static str)> {
    const MAX_BYTES: u64 = 20 * 1024 * 1024;
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_BYTES {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some((bytes, "png"));
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some((bytes, "jpg"));
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some((bytes, "gif"));
    }
    // Transcode WebP / BMP / TIFF / etc. to PNG for universal Word/WPS compatibility
    let img = image::load_from_memory(&bytes).ok()?;
    let mut png = Vec::new();
    img.write_to(&mut io::Cursor::new(&mut png), image::ImageFormat::Png)
        .ok()?;
    Some((png, "png"))
}

/// Render Markdown into in-memory `.docx` (OOXML ZIP) bytes.
pub(super) fn build_docx_bytes(
    title: &str,
    markdown: &str,
    base_dir: Option<&Path>,
    remote_cache: Option<&RemoteImageCache>,
) -> Vec<u8> {
    let mut builder = DocxBuilder::new(base_dir, remote_cache);
    builder.process(markdown);
    builder.finish(title)
}

/// Build and atomically write a `.docx` file to `dest` (temp file → sync → rename).
pub(super) fn export_docx_to_path(
    title: &str,
    markdown: &str,
    base_dir: Option<&Path>,
    remote_cache: Option<&RemoteImageCache>,
    dest: &Path,
    _lang: UiLanguage,
) -> io::Result<PathBuf> {
    let bytes = build_docx_bytes(title, markdown, base_dir, remote_cache);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let seq = DOCX_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_dest = dest.with_extension(format!("docx.tmp-{}-{seq}", std::process::id()));
    {
        use std::io::Write as _;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_dest)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
    }
    if let Err(err) = fs::rename(&tmp_dest, dest) {
        // On Windows, fs::rename can fail if dest already exists; replace atomically.
        #[cfg(target_os = "windows")]
        {
            if dest.exists() {
                let _ = fs::remove_file(dest);
                if fs::rename(&tmp_dest, dest).is_ok() {
                    return Ok(dest.to_path_buf());
                }
            }
        }
        let _ = fs::remove_file(&tmp_dest);
        return Err(err);
    }
    Ok(dest.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_docx_with_headings_tables_code_callouts_omml_and_embedded_images() {
        let dir = std::env::temp_dir().join(format!("mv-docx-export-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let assets = dir.join("assets");
        fs::create_dir_all(&assets).unwrap();

        // Create a real 4x4 PNG image
        let mut png_bytes = Vec::new();
        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([220, 60, 40, 255]));
        image::DynamicImage::ImageRgba8(img)
            .write_to(
                &mut io::Cursor::new(&mut png_bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        fs::write(assets.join("sample.png"), &png_bytes).unwrap();

        let md = "\
---
title: 测试文档
---

# 一级标题

普通段落包含 **加粗**、*斜体*、~~删除线~~、==高亮文本==、`inline_code` 与 [链接](https://example.com)。

行内公式：$E = mc^2 + \\frac{\\alpha}{\\beta}$。

$$
\\sum_{i=1}^{n} x_i^2 = \\sqrt{a + b}
$$

- 无序项 1
  - 嵌套项 1.1
- [x] 已完成任务
- [ ] 待办任务

1. 有序项一
2. 有序项二

> [!TIP]
> 这是一条提示卡片。

| 名称 | 数量 | 说明 |
| :--- | :---: | ---: |
| **苹果** | `3` | 红色 |
| 香蕉 | 5 | 黄色 |

```rust
fn main() {
    println!(\"hello\");
}
```

![示例图片](./assets/sample.png)

---
";

        let out_path = dir.join("output.docx");
        export_docx_to_path(
            "测试文档",
            md,
            Some(&dir),
            None,
            &out_path,
            UiLanguage::ZhCn,
        )
        .expect("docx export should succeed");

        let data = fs::read(&out_path).unwrap();
        // Valid ZIP local file header & EOCD signature
        assert!(data.starts_with(b"PK\x03\x04"));
        assert!(data.windows(4).any(|w| w == b"PK\x05\x06"));

        let text = String::from_utf8_lossy(&data);
        for part in [
            "[Content_Types].xml",
            "_rels/.rels",
            "docProps/core.xml",
            "word/_rels/document.xml.rels",
            "word/styles.xml",
            "word/numbering.xml",
            "word/footer1.xml",
            "word/document.xml",
            "word/media/image1.png",
        ] {
            assert!(text.contains(part), "missing OOXML part {part}");
        }
        // Frontmatter stripped
        assert!(!text.contains("title: 测试文档"));
        // Nested list parent AND child both preserved!
        assert!(
            text.contains("无序项 1"),
            "parent list item must not be lost"
        );
        assert!(
            text.contains("嵌套项 1.1"),
            "nested list item must be present"
        );
        // Native Word Heading1 style, OMML math, highlight, callout, hyperlink, table, drawing
        assert!(text.contains("Heading1"));
        assert!(text.contains("<m:oMath>"));
        assert!(text.contains("<m:oMathPara>"));
        assert!(text.contains("<m:f>"));
        assert!(text.contains("<m:nary>"));
        assert!(text.contains("<m:rad>"));
        assert!(text.contains("FFF3A3"));
        assert!(text.contains("TIP"));
        assert!(text.contains("https://example.com"));
        assert!(text.contains("<w:tblHeader/>"));
        assert!(text.contains("<w:drawing>"));
        assert!(text.contains("\u{2611}"));

        let _ = fs::remove_dir_all(&dir);
    }
}
