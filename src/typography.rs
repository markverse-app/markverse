//! Single source of truth for MarkVerse's typography scale, bundled editorial
//! font identities, and font-style classification.
//!
//! Shared across the ProseMirror visual canvas, Markdown source editor,
//! Settings live preview, and HTML/PDF export so on-screen and exported
//! typography stay strictly consistent.

use crate::preferences::ProseFont;

// ── Bundled SIL OFL editorial font family names ──────────────────────────────

/// Bundled humanist sans-serif for crisp Latin/numeric prose (`Inter`, SIL OFL).
pub const BUNDLED_SANS_FAMILY: &str = "Inter";
/// Bundled editorial serif for book-grade reading & writing (`Source Serif 4`, SIL OFL).
pub const BUNDLED_SERIF_FAMILY: &str = "Source Serif 4";
/// Bundled monospace for code cards, inline code, and source mode (`JetBrains Mono`, SIL OFL).
pub const BUNDLED_MONO_FAMILY: &str = "JetBrains Mono";
/// Bundled OpenType Math font for publication-grade TeX formulas (`STIX Two Math`, SIL OFL).
pub const BUNDLED_MATH_FAMILY: &str = "STIX Two Math";

// ── UI chrome scale (decoupled from prose preferences) ───────────────────────

/// Bounds for the interface text scale (also driven by `Ctrl`+mouse wheel).
pub const UI_SCALE_MIN: u8 = 11;
pub const UI_SCALE_DEFAULT: u8 = 13;
pub const UI_SCALE_MAX: u8 = 17;

/// Compute the interface monospace size (used for shortcut keycaps and small badges).
#[inline]
pub fn ui_mono_size(ui_scale: f32) -> f32 {
    (ui_scale - 0.5).clamp(
        f32::from(UI_SCALE_MIN) - 0.5,
        f32::from(UI_SCALE_MAX) - 0.5,
    )
}

// ── Prose & code bounds / defaults ───────────────────────────────────────────

pub const PROSE_SIZE_MIN: u8 = 14;
pub const PROSE_SIZE_DEFAULT: u8 = 16;
pub const PROSE_SIZE_MAX: u8 = 24;

pub const LINE_HEIGHT_COMPACT_X100: u16 = 150;
pub const LINE_HEIGHT_DEFAULT_X100: u16 = 168;
pub const LINE_HEIGHT_RELAXED_X100: u16 = 185;

pub const CODE_SIZE_MIN: u8 = 12;
pub const CODE_SIZE_DEFAULT: u8 = 14;
pub const CODE_SIZE_MAX: u8 = 18;

// ── Block & inline ratios ────────────────────────────────────────────────────

/// Table cell font size relative to prose size.
pub const TABLE_CELL_SCALE: f32 = 0.89;
/// Table cell line-height multiplier.
pub const TABLE_CELL_LINE_HEIGHT: f32 = 1.46;

/// Code block line-height multiplier (also used for Markdown source mode).
pub const CODE_BLOCK_LINE_HEIGHT: f32 = 1.62;
/// Code block line-number gutter font size relative to prose size.
pub const CODE_LINE_NUMBER_SCALE: f32 = 0.76;

/// Inline code visual scale relative to surrounding prose (also used in HTML/PDF export).
pub const INLINE_CODE_SCALE: f32 = 0.88;
/// Inline rendered math visual scale relative to surrounding prose.
pub const INLINE_MATH_SCALE: f32 = 0.98;

/// Editorial heading metrics (H1..=H6) shared across visual canvas and export.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeadingMetrics {
    /// Font size multiplier relative to base prose size.
    pub scale: f32,
    /// Line-height multiplier relative to the heading's own font size.
    pub line_height: f32,
    /// Bottom spacing in DIP below the heading.
    pub margin_bottom: f32,
    /// Whether this heading uses Bold (700) vs Semibold (600).
    pub bold: bool,
    /// Whether this heading uses muted secondary ink (H5/H6).
    pub muted: bool,
}

#[inline]
pub const fn heading_metrics(level: u8) -> HeadingMetrics {
    match level {
        1 => HeadingMetrics {
            scale: 1.85,
            line_height: 1.28,
            margin_bottom: 6.0,
            bold: true,
            muted: false,
        },
        2 => HeadingMetrics {
            scale: 1.44,
            line_height: 1.32,
            margin_bottom: 4.0,
            bold: true,
            muted: false,
        },
        3 => HeadingMetrics {
            scale: 1.22,
            line_height: 1.36,
            margin_bottom: 2.0,
            bold: false,
            muted: false,
        },
        4 => HeadingMetrics {
            scale: 1.08,
            line_height: 1.42,
            margin_bottom: 0.0,
            bold: false,
            muted: false,
        },
        _ => HeadingMetrics {
            scale: 0.98,
            line_height: 1.42,
            margin_bottom: 0.0,
            bold: false,
            muted: true,
        },
    }
}

/// Infer whether an explicit user-chosen font family is Sans (`System`), `Serif`,
/// or `Mono` so the CJK fallback chain matches the primary font's visual style
/// (preventing mismatches such as Latin serif falling back to CJK sans).
pub fn infer_font_style(explicit_family: &str, fallback: ProseFont) -> ProseFont {
    let trimmed = explicit_family.trim();
    if trimmed.is_empty() {
        return fallback;
    }
    let lower = trimmed.to_ascii_lowercase();

    // Check monospace indicators first (e.g. "JetBrains Mono", "Source Code Pro").
    const MONO_TOKENS: &[&str] = &[
        "mono", "code", "consolas", "menlo", "monaco", "courier", "iosevka", "hack", "sarasa",
        "cascadia", "fixedsys", "terminal", "等距", "等宽",
    ];
    if MONO_TOKENS.iter().any(|tok| lower.contains(tok)) {
        return ProseFont::Mono;
    }

    // Check serif indicators (Latin & CJK Song/Ming/Kai/FangSong families).
    // Guard against "sans-serif" / "sans serif".
    let without_sans_serif = lower.replace("sans-serif", "").replace("sans serif", "");
    const SERIF_TOKENS: &[&str] = &[
        "serif",
        "song",
        "mincho",
        "ming",
        "georgia",
        "palatino",
        "times",
        "garamond",
        "baskerville",
        "cambria",
        "newsreader",
        "lora",
        "merriweather",
        "bookerly",
        "charter",
        "fangsong",
        "kaiti",
        "wenkai",
        "kai ",
        "stzhongsong",
        "simsun",
        "nsimsun",
        "pmingliu",
        "mingliu",
        "宋体",
        "明体",
        "明朝",
        "仿宋",
        "楷体",
        "文楷",
    ];
    if SERIF_TOKENS
        .iter()
        .any(|tok| without_sans_serif.contains(tok))
    {
        return ProseFont::Serif;
    }

    ProseFont::System
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heading_scale_is_strictly_decreasing() {
        let mut prev = f32::INFINITY;
        for level in 1..=6 {
            let m = heading_metrics(level);
            assert!(
                m.scale <= prev,
                "H{level} scale {} should be <= previous {prev}",
                m.scale
            );
            prev = m.scale;
        }
    }

    #[test]
    fn infer_font_style_classifies_serif_mono_and_sans() {
        assert_eq!(
            infer_font_style("Source Serif 4", ProseFont::System),
            ProseFont::Serif
        );
        assert_eq!(
            infer_font_style("Georgia", ProseFont::System),
            ProseFont::Serif
        );
        assert_eq!(
            infer_font_style("思源宋体", ProseFont::System),
            ProseFont::Serif
        );
        assert_eq!(
            infer_font_style("LXGW WenKai", ProseFont::System),
            ProseFont::Serif
        );
        assert_eq!(
            infer_font_style("JetBrains Mono", ProseFont::System),
            ProseFont::Mono
        );
        assert_eq!(
            infer_font_style("Fira Code", ProseFont::System),
            ProseFont::Mono
        );
        assert_eq!(
            infer_font_style("Inter", ProseFont::Serif),
            ProseFont::System
        );
        assert_eq!(
            infer_font_style("Noto Sans CJK SC", ProseFont::Serif),
            ProseFont::System
        );
        assert_eq!(infer_font_style("", ProseFont::Serif), ProseFont::Serif);
    }
}
