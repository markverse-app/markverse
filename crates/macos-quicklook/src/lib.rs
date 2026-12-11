//! Pure-Rust Markdown-to-HTML static library powering MarkVerse's macOS Quick Look
//! Preview Extension (`MarkVerseQuickLook.appex`).
//!
//! Links directly against `markverse` core (`default-features = false`, no GPUI)
//! plus `syntect` and `mermaid-rs-renderer`, so Quick Look renders the same
//! typography, syntax highlighting, MathML formulas, and Mermaid SVG diagrams as
//! the main app while running completely inside macOS's App Sandbox.

use markverse::{
    export::{ExportRenderHooks, ExportTheme, to_html_with_options},
    preferences::UiLanguage,
};
use mermaid_rs_renderer::{
    Direction, LayoutConfig, Theme as MermaidTheme, compute_layout, parse_mermaid_strict,
    render_svg,
};
use std::{path::Path, slice, sync::LazyLock};
use syntect::{
    easy::HighlightLines,
    highlighting::{FontStyle, ThemeSet},
    parsing::SyntaxSet,
    util::LinesWithEndings,
};

/// Cap Quick Look input size (2 MiB) to respect macOS extension memory limits.
const MAX_QUICKLOOK_BYTES: usize = 2 * 1024 * 1024;
const MAX_HIGHLIGHT_BYTES: usize = 128 * 1024;

static SYNTAX_SET: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);
static THEME_SET: LazyLock<ThemeSet> = LazyLock::new(ThemeSet::load_defaults);

fn hex_rgb(rgb: u32) -> String {
    format!("#{:06x}", rgb & 0xff_ffff)
}

fn escape_html(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
}

fn highlight_code_html(language: &str, code: &str, dark: bool) -> Option<String> {
    if code.len() > MAX_HIGHLIGHT_BYTES || language.trim().is_empty() {
        return None;
    }
    let ss = &*SYNTAX_SET;
    let syntax = ss
        .find_syntax_by_token(language.trim())
        .or_else(|| ss.find_syntax_by_extension(language.trim()))?;
    let theme_name = if dark {
        "base16-ocean.dark"
    } else {
        "InspiredGitHub"
    };
    let theme = THEME_SET
        .themes
        .get(theme_name)
        .or_else(|| THEME_SET.themes.values().next())?;
    let mut h = HighlightLines::new(syntax, theme);
    let mut out = String::with_capacity(code.len() * 2);
    for line in LinesWithEndings::from(code) {
        let ranges = h.highlight_line(line, ss).ok()?;
        for (style, slice_str) in ranges {
            let fg = style.foreground;
            let bold = style.font_style.contains(FontStyle::BOLD);
            let italic = style.font_style.contains(FontStyle::ITALIC);
            out.push_str("<span style=\"color:#");
            use std::fmt::Write;
            let _ = write!(out, "{:02x}{:02x}{:02x}", fg.r, fg.g, fg.b);
            if bold {
                out.push_str(";font-weight:600");
            }
            if italic {
                out.push_str(";font-style:italic");
            }
            out.push_str("\">");
            escape_html(&mut out, slice_str);
            out.push_str("</span>");
        }
    }
    Some(out)
}

fn preprocess_mermaid_source(source: &str) -> String {
    fn visual_units(s: &str) -> f32 {
        s.chars()
            .map(|c| if c.is_ascii() { 0.55 } else { 1.0 })
            .sum()
    }

    fn wrap_diamond_label(inner: &str) -> String {
        if inner.contains("<br") || inner.contains('\n') || visual_units(inner) <= 9.5 {
            return inner.to_owned();
        }
        let chars: Vec<char> = inner.chars().collect();
        let total = visual_units(inner);
        let lines_needed = (total / 8.5).ceil().clamp(2.0, 3.0) as usize;
        let target_per_line = total / lines_needed as f32;
        let mut out = String::with_capacity(inner.len() + 16);
        let mut cur_units = 0.0_f32;
        let mut breaks = 0usize;
        for (i, &ch) in chars.iter().enumerate() {
            out.push(ch);
            cur_units += if ch.is_ascii() { 0.55 } else { 1.0 };
            let remaining = chars.len().saturating_sub(i + 1);
            if breaks + 1 < lines_needed && cur_units >= target_per_line && remaining >= 2 {
                out.push_str("<br/>");
                cur_units = 0.0;
                breaks += 1;
            }
        }
        out
    }

    let mut out_lines = Vec::new();
    for line in source.lines() {
        // 1. Strip outer quotes on `|"..."|` pipe edge labels.
        let mut rebuilt = String::with_capacity(line.len());
        let mut rest = line;
        while let Some(open) = rest.find("|\"") {
            rebuilt.push_str(&rest[..open]);
            let after_open = &rest[open + 2..];
            if let Some(close) = after_open.find("\"|") {
                let inner = &after_open[..close];
                if !inner.contains('"') && !inner.contains('|') {
                    rebuilt.push('|');
                    rebuilt.push_str(inner);
                    rebuilt.push('|');
                    rest = &after_open[close + 2..];
                    continue;
                }
            }
            rebuilt.push_str("|\"");
            rest = after_open;
        }
        rebuilt.push_str(rest);

        // 2. Wrap long single-line diamond labels `{"..."}` (excluding `{{...}}` hexagons).
        let mut wrapped = String::with_capacity(rebuilt.len());
        let bytes = rebuilt.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'{'
                && bytes.get(i + 1) == Some(&b'"')
                && (i == 0 || bytes[i - 1] != b'{')
            {
                let after = &rebuilt[i + 2..];
                if let Some(close) = after.find("\"}") {
                    let inner = &after[..close];
                    if !inner.contains('"') {
                        wrapped.push_str("{\"");
                        wrapped.push_str(&wrap_diamond_label(inner));
                        wrapped.push_str("\"}");
                        i += 2 + close + 2;
                        continue;
                    }
                }
            }
            let ch = rebuilt[i..].chars().next().unwrap();
            wrapped.push(ch);
            i += ch.len_utf8();
        }
        out_lines.push(wrapped);
    }
    out_lines.join("\n")
}

fn render_mermaid_svg_html(code: &str, dark: bool) -> Option<String> {
    let trimmed = code.trim();
    if trimmed.is_empty() || trimmed.len() > 64 * 1024 {
        return None;
    }
    let normalized = preprocess_mermaid_source(trimmed);
    let parsed = parse_mermaid_strict(&normalized).ok()?;
    let mut theme = MermaidTheme::modern();
    theme.font_family =
        "\"PingFang SC\", \"Hiragino Sans GB\", -apple-system, \"Helvetica Neue\", sans-serif"
            .to_owned();
    theme.background = "transparent".to_owned();
    if dark {
        theme.primary_color = hex_rgb(0x1b1c20);
        theme.primary_border_color = hex_rgb(0x30323a);
        theme.primary_text_color = hex_rgb(0xdcdce0);
        theme.line_color = hex_rgb(0x9799a3);
        theme.secondary_color = hex_rgb(0x151619);
        theme.tertiary_color = hex_rgb(0x26282e);
    } else {
        theme.primary_color = hex_rgb(0xf7f7f8);
        theme.primary_border_color = hex_rgb(0xe4e4e7);
        theme.primary_text_color = hex_rgb(0x18181b);
        theme.line_color = hex_rgb(0x676770);
        theme.secondary_color = hex_rgb(0xffffff);
        theme.tertiary_color = hex_rgb(0xededf0);
    }
    let mut layout = compute_layout(&parsed.graph, &theme, &LayoutConfig::default());
    // Polish LR flowchart edges so arrows attach cleanly to the vertical center
    // of target boxes instead of grazing top/bottom corners.
    if matches!(parsed.graph.direction, Direction::LeftRight) {
        let nodes = layout.nodes.clone();
        for edge in &mut layout.edges {
            if let (Some(src), Some(dst)) = (nodes.get(&edge.from), nodes.get(&edge.to))
                && src.x + src.width <= dst.x + 2.0
                && edge.points.len() >= 2
            {
                let sx = src.x + src.width;
                let sy = src.y + src.height * 0.5;
                let tx = dst.x;
                let ty = dst.y + dst.height * 0.5;
                let mid_x = (sx + tx) * 0.5;
                edge.points = if (sy - ty).abs() < 2.0 {
                    vec![(sx, sy), (tx, ty)]
                } else {
                    vec![(sx, sy), (mid_x, sy), (mid_x, ty), (tx, ty)]
                };
            }
        }
    }
    Some(render_svg(&layout, &theme, &LayoutConfig::default()))
}

fn export_theme_for_appearance(dark: bool, language: UiLanguage) -> ExportTheme {
    // Matches the main app's signature Paper theme (vermilion terracotta accent).
    if dark {
        ExportTheme {
            paper: 0x151619,
            rail: 0x1b1c20,
            edge: 0x30323a,
            ink: 0xdcdce0,
            muted: 0x9799a3,
            accent: 0xe06d49,
            dark: true,
            serif: false,
            column: 760,
            language,
        }
    } else {
        ExportTheme {
            paper: 0xffffff,
            rail: 0xf7f7f8,
            edge: 0xe4e4e7,
            ink: 0x18181b,
            muted: 0x676770,
            accent: 0xc25431,
            dark: false,
            serif: false,
            column: 760,
            language,
        }
    }
}

/// Render Markdown into a self-contained HTML5 document tailored for macOS Quick Look.
pub fn render_quicklook_html(
    title: &str,
    markdown: &str,
    base_dir: Option<&Path>,
    dark: bool,
) -> String {
    render_quicklook_html_with_lang(title, markdown, base_dir, dark, UiLanguage::En)
}

/// Render Markdown into a self-contained HTML5 document tailored for macOS Quick Look
/// using an explicit UI language for localized labels and sandbox image notices.
pub fn render_quicklook_html_with_lang(
    title: &str,
    markdown: &str,
    base_dir: Option<&Path>,
    dark: bool,
    language: UiLanguage,
) -> String {
    let bounded = if markdown.len() > MAX_QUICKLOOK_BYTES {
        let mut end = MAX_QUICKLOOK_BYTES;
        while end > 0 && !markdown.is_char_boundary(end) {
            end -= 1;
        }
        &markdown[..end]
    } else {
        markdown
    };

    let theme = export_theme_for_appearance(dark, language);
    let hl = |lang: &str, code: &str| highlight_code_html(lang, code, dark);
    let mermaid = |code: &str| render_mermaid_svg_html(code, dark);

    let mut html = to_html_with_options(
        title,
        bounded,
        theme,
        ExportRenderHooks {
            base_dir,
            inline_local_images: true,
            highlight_code: Some(&hl),
            render_mermaid: Some(&mermaid),
            pdf: None,
        },
    );

    // Quick Look popup polish: refined compact typography scale for Finder's
    // preview window (crisp 14.5px prose, tighter headings/cards, hidden TOC).
    const QL_CSS: &str = "\n<style>\n\
        .toc { display: none !important; }\n\
        body { font-size: 14.5px; line-height: 1.72; -webkit-font-smoothing: antialiased; }\n\
        .page { max-width: 760px; margin: 0 auto; padding: 24px 32px 42px; }\n\
        h1 { font-size: 1.72em; margin: 0 0 0.6em; letter-spacing: -0.015em; }\n\
        h2 { font-size: 1.32em; margin: 1.5em 0 0.5em; letter-spacing: -0.01em; }\n\
        h3 { font-size: 1.12em; margin: 1.3em 0 0.4em; }\n\
        p { margin: 0 0 0.9em; }\n\
        hr { margin: 1.5em 0; }\n\
        blockquote { margin: 1em 0; padding: 0.1em 0 0.1em 13px; }\n\
        code { font-size: 0.86em; padding: 1.5px 5px; }\n\
        .code-card { margin: 1em 0; border-radius: 8px; }\n\
        .code-lang { font-size: 11px; padding: 6px 12px; }\n\
        .code-card pre { padding: 10px 14px; font-size: 12.5px; line-height: 1.58; overflow-x: auto; }\n\
        .callout { margin: 1em 0; padding: 10px 14px; border-radius: 8px; }\n\
        .mermaid-card { margin: 1.1em 0; padding: 12px 14px; border-radius: 8px; }\n\
        .math-block { margin: 1em 0; padding: 6px 4px; }\n\
        math { font-size: 1em; }\n\
        .table-wrap { margin: 1.1em 0; border-radius: 8px; }\n\
        th, td { padding: 7px 12px; font-size: 0.9em; }\n\
        .task-box { width: 14px; height: 14px; margin-right: 7px; vertical-align: -2px; }\n\
        .ql-img-placeholder { display: flex; align-items: center; gap: 10px; margin: 0.95em 0; padding: 9px 12px; border-radius: 8px; background: var(--rail); border: 1px dashed var(--edge); color: var(--muted); }\n\
        .ql-img-badge { flex-shrink: 0; font-size: 10px; font-weight: 600; letter-spacing: 0.04em; padding: 2px 6px; border-radius: 4px; background: var(--paper); border: 1px solid var(--edge); color: var(--muted); }\n\
        .ql-img-text { display: flex; flex-direction: column; gap: 2px; min-width: 0; font-size: 12px; line-height: 1.4; }\n\
        .ql-img-text strong { color: var(--ink); font-weight: 500; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }\n\
        .ql-img-text small { color: var(--muted); font-size: 11px; }\n\
    </style>\n";
    if let Some(idx) = html.rfind("</head>") {
        html.insert_str(idx, QL_CSS);
    }
    html
}

/// C-ABI entry point invoked by `PreviewProvider.swift` with explicit BCP-47 locale.
///
/// # Safety
/// - `title_ptr`, `md_ptr`, `base_dir_ptr`, and `lang_ptr` (when non-null) must be valid
///   for their respective lengths.
/// - `out_ptr` and `out_len` must be valid, writable, non-null pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn markverse_ql_render_html_localized(
    title_ptr: *const u8,
    title_len: usize,
    md_ptr: *const u8,
    md_len: usize,
    base_dir_ptr: *const u8,
    base_dir_len: usize,
    lang_ptr: *const u8,
    lang_len: usize,
    dark: u8,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
) -> i32 {
    if out_ptr.is_null() || out_len.is_null() {
        return -1;
    }

    let result = std::panic::catch_unwind(|| {
        let title = if title_ptr.is_null() || title_len == 0 {
            "MarkVerse"
        } else {
            let bytes = unsafe { slice::from_raw_parts(title_ptr, title_len) };
            std::str::from_utf8(bytes).unwrap_or("MarkVerse")
        };
        let markdown = if md_ptr.is_null() || md_len == 0 {
            ""
        } else {
            let bytes = unsafe { slice::from_raw_parts(md_ptr, md_len) };
            std::str::from_utf8(bytes).unwrap_or("")
        };
        let base_dir_str = if base_dir_ptr.is_null() || base_dir_len == 0 {
            None
        } else {
            let bytes = unsafe { slice::from_raw_parts(base_dir_ptr, base_dir_len) };
            std::str::from_utf8(bytes).ok()
        };
        let language = if lang_ptr.is_null() || lang_len == 0 {
            UiLanguage::En
        } else {
            let bytes = unsafe { slice::from_raw_parts(lang_ptr, lang_len) };
            std::str::from_utf8(bytes)
                .ok()
                .and_then(UiLanguage::parse)
                .unwrap_or(UiLanguage::En)
        };
        let base_dir = base_dir_str.map(Path::new);
        render_quicklook_html_with_lang(title, markdown, base_dir, dark != 0, language)
    });

    match result {
        Ok(html) => {
            let mut boxed = html.into_bytes().into_boxed_slice();
            let len = boxed.len();
            let ptr = boxed.as_mut_ptr();
            std::mem::forget(boxed);
            unsafe {
                *out_ptr = ptr;
                *out_len = len;
            }
            0
        }
        Err(_) => -2,
    }
}

/// Backward-compatible C-ABI entry point defaulting to English locale.
///
/// # Safety
/// - `title_ptr`, `md_ptr`, and `base_dir_ptr` (when non-null) must be valid for their
///   respective lengths.
/// - `out_ptr` and `out_len` must be valid, writable, non-null pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn markverse_ql_render_html(
    title_ptr: *const u8,
    title_len: usize,
    md_ptr: *const u8,
    md_len: usize,
    base_dir_ptr: *const u8,
    base_dir_len: usize,
    dark: u8,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
) -> i32 {
    unsafe {
        markverse_ql_render_html_localized(
            title_ptr,
            title_len,
            md_ptr,
            md_len,
            base_dir_ptr,
            base_dir_len,
            std::ptr::null(),
            0,
            dark,
            out_ptr,
            out_len,
        )
    }
}

/// Free a buffer previously returned by [`markverse_ql_render_html`].
///
/// # Safety
/// `ptr` and `len` must match the exact values returned by [`markverse_ql_render_html`]
/// and must only be freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn markverse_ql_free_buffer(ptr: *mut u8, len: usize) {
    if ptr.is_null() || len == 0 {
        return;
    }
    let slice_ptr = std::ptr::slice_from_raw_parts_mut(ptr, len);
    unsafe {
        drop(Box::from_raw(slice_ptr));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_markdown_with_code_math_and_mermaid_svg() {
        let md = "# Quick Look Test\n\n\
            Inline math $E = mc^2$.\n\n\
            ```rust\nfn main() { println!(\"hi\"); }\n```\n\n\
            ```mermaid\ngraph TD\n  A[Start] --> B[End]\n```\n";
        let html = render_quicklook_html("demo", md, None, false);
        assert!(html.contains("Quick Look Test"));
        assert!(html.contains("<math"));
        assert!(html.contains("<span style=\"color:#"));
        assert!(html.contains("<svg"));
        assert!(html.contains(".toc { display: none !important; }"));
    }

    #[test]
    fn renders_dark_palette_and_ffi_round_trip() {
        let title = "dark-doc";
        let md = "## Dark Mode\n\nHello **world**!";
        let mut out_ptr: *mut u8 = std::ptr::null_mut();
        let mut out_len: usize = 0;

        let rc = unsafe {
            markverse_ql_render_html(
                title.as_ptr(),
                title.len(),
                md.as_ptr(),
                md.len(),
                std::ptr::null(),
                0,
                1,
                &mut out_ptr,
                &mut out_len,
            )
        };
        assert_eq!(rc, 0);
        assert!(!out_ptr.is_null());
        assert!(out_len > 0);

        let html = unsafe {
            let bytes = slice::from_raw_parts(out_ptr, out_len);
            std::str::from_utf8(bytes).unwrap().to_owned()
        };
        unsafe { markverse_ql_free_buffer(out_ptr, out_len) };

        assert!(html.contains("#151619"));
        assert!(html.contains("#e06d49"));
        assert!(html.contains("<strong>world</strong>"));
    }

    #[test]
    fn renders_paper_terracotta_accent_and_localized_ffi_locale() {
        let light = render_quicklook_html_with_lang(
            "demo",
            "![Photo](https://example.com/a.png)\n",
            None,
            false,
            UiLanguage::En,
        );
        assert!(light.contains("#c25431"));
        assert!(light.contains("lang=\"en\""));
        assert!(light.contains("Quick Look sandbox"));

        let title = "zh-doc";
        let md = "![封面](./cover.png)\n";
        let lang = "zh-Hans-CN";
        let mut out_ptr: *mut u8 = std::ptr::null_mut();
        let mut out_len: usize = 0;

        let rc = unsafe {
            markverse_ql_render_html_localized(
                title.as_ptr(),
                title.len(),
                md.as_ptr(),
                md.len(),
                std::ptr::null(),
                0,
                lang.as_ptr(),
                lang.len(),
                0,
                &mut out_ptr,
                &mut out_len,
            )
        };
        assert_eq!(rc, 0);
        let html = unsafe {
            let bytes = slice::from_raw_parts(out_ptr, out_len);
            std::str::from_utf8(bytes).unwrap().to_owned()
        };
        unsafe { markverse_ql_free_buffer(out_ptr, out_len) };
        assert!(html.contains("lang=\"zh-CN\""));
        assert!(html.contains("空格预览"));
    }

    #[test]
    fn preprocess_mermaid_strips_quoted_edge_labels_and_wraps_long_diamonds() {
        let src = "graph TD\n  A -->|\"是\"| B{\"这是一个很长很长的决策判断节点文本\"}\n";
        let out = preprocess_mermaid_source(src);
        assert!(out.contains("|是|"));
        assert!(out.contains("<br/>"));
    }
}
