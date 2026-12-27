//! Pure-Rust Markdown-to-HTML static library powering MarkVerse's macOS Quick Look
//! Preview Extension (`MarkVerseQuickLook.appex`).
//!
//! Links directly against `markverse` core (`default-features = false`, no GPUI)
//! plus `syntect` and `merman`, so Quick Look renders the same typography,
//! syntax highlighting, MathML formulas, and Mermaid ELK SVG diagrams as the
//! main app while running completely inside macOS's App Sandbox.

use markverse::{
    export::{ExportRenderHooks, ExportTheme, to_html_with_options},
    mermaid_layout::{
        mask_non_ascii_sankey_labels, preprocess_mermaid_source, refine_mermaid_svg,
        restore_sankey_labels,
    },
    preferences::UiLanguage,
};
use merman::{
    OperationControl, OutlinedSvgRequest, Renderer as MermanRenderer, SvgRequest,
    theme::{Appearance, BuiltinPreset, ThemePrecedence, ThemeSelection},
};
use merman_export::{NativeFontContext, NativeFontLimits, OutlinedSvgOptions};
use std::{
    path::Path,
    slice,
    sync::{LazyLock, OnceLock},
};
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
static MERMAN_FONT_CTX: OnceLock<Option<NativeFontContext>> = OnceLock::new();

fn merman_font_context() -> Option<&'static NativeFontContext> {
    MERMAN_FONT_CTX
        .get_or_init(|| {
            #[cfg(target_os = "macos")]
            const CANDIDATE_FONTS: &[&str] = &[
                "/System/Library/Fonts/PingFang.ttc",
                "/System/Library/Fonts/Hiragino Sans GB.ttc",
                "/System/Library/Fonts/HelveticaNeue.ttc",
            ];
            #[cfg(target_os = "windows")]
            const CANDIDATE_FONTS: &[&str] = &[
                r"C:\Windows\Fonts\msyh.ttc",
                r"C:\Windows\Fonts\segoeui.ttf",
            ];
            #[cfg(not(any(target_os = "windows", target_os = "macos")))]
            const CANDIDATE_FONTS: &[&str] = &[
                "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            ];

            let mut font_bytes: Vec<Vec<u8>> = Vec::new();
            for path in CANDIDATE_FONTS {
                if let Ok(bytes) = std::fs::read(path)
                    && !bytes.is_empty()
                {
                    font_bytes.push(bytes);
                    break;
                }
            }
            if font_bytes.is_empty() {
                return None;
            }
            let limits = NativeFontLimits {
                max_bytes: 96 * 1024 * 1024,
                ..NativeFontLimits::default()
            };
            NativeFontContext::from_font_bytes(font_bytes, limits, &OperationControl::default())
                .ok()
        })
        .as_ref()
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

fn render_mermaid_svg_html(code: &str, dark: bool) -> Option<String> {
    let trimmed = code.trim();
    if trimmed.is_empty() || trimmed.len() > 64 * 1024 {
        return None;
    }
    let sankey_masked = mask_non_ascii_sankey_labels(trimmed);
    let normalized = sankey_masked
        .as_ref()
        .map(|(m, _)| m.clone())
        .unwrap_or_else(|| preprocess_mermaid_source(trimmed));
    let appearance = if dark {
        Appearance::Dark
    } else {
        Appearance::Light
    };
    let theme = ThemeSelection::preset(BuiltinPreset::Paper, Some(appearance))
        .with_precedence(ThemePrecedence::Source);
    let make_req = || SvgRequest::default().with_native_theme(theme.clone());
    let renderer = MermanRenderer::new();
    let raw_svg = if sankey_masked.is_none()
        && let Some(font_ctx) = merman_font_context()
    {
        let make_outlined = || {
            let opts = OutlinedSvgOptions::default().with_font_context(font_ctx.clone());
            OutlinedSvgRequest::default()
                .with_svg(make_req())
                .with_options(opts)
        };
        renderer
            .render_outlined_svg_with(&normalized, make_outlined(), OperationControl::default())
            .or_else(|_| {
                renderer.render_outlined_svg_with(
                    trimmed,
                    make_outlined(),
                    OperationControl::default(),
                )
            })
            .ok()
            .map(|out| out.svg().to_owned())
    } else {
        None
    }
    .or_else(|| {
        renderer
            .render_svg_with(&normalized, make_req(), OperationControl::default())
            .or_else(|_| renderer.render_svg_with(trimmed, make_req(), OperationControl::default()))
            .ok()
            .map(|out| out.svg().to_owned())
    })?;
    let svg = match &sankey_masked {
        Some((_, map)) => restore_sankey_labels(raw_svg, map),
        None => raw_svg,
    };
    Some(refine_mermaid_svg(svg))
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
            ..ExportTheme::default()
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
            ..ExportTheme::default()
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
            ql_placeholders: true,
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

    #[test]
    fn quicklook_preserves_inline_br_in_tables_and_headings() {
        let html = render_quicklook_html_with_lang(
            "breaks",
            "# Main<br>Sub\n\n| A | B |\n| --- | --- |\n| L1<br>L2 | ok |\n",
            None,
            false,
            UiLanguage::En,
        );
        assert!(html.contains("<h1 id=\"main-sub\">Main<br />\nSub</h1>"));
        assert!(html.contains("<td>L1<br />\nL2</td>"));
    }
}
