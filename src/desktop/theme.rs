use gpui_kit::{
    App, FontFallbacks, FontFeatures, Hsla, SharedString, Window,
    component::{Theme, ThemeMode},
    px, rgb, transparent_black,
};
use std::sync::{Arc, OnceLock};

/// OpenType tabular numerals (`tnum`) so status counters, line numbers, and
/// numeric table columns stay horizontally aligned without jitter.
pub fn tabular_numerals_features() -> FontFeatures {
    static TNUM: OnceLock<FontFeatures> = OnceLock::new();
    TNUM.get_or_init(|| FontFeatures(Arc::new(vec![("tnum".to_owned(), 1)])))
        .clone()
}

/// OpenType features for code blocks, inline code, and Markdown source mode:
/// always enables tabular digits (`tnum`), and toggles programming ligatures
/// (`calt`, `liga`) according to user preference.
pub fn code_font_features(ligatures: bool) -> FontFeatures {
    static LIG_ON: OnceLock<FontFeatures> = OnceLock::new();
    static LIG_OFF: OnceLock<FontFeatures> = OnceLock::new();
    if ligatures {
        LIG_ON
            .get_or_init(|| {
                FontFeatures(Arc::new(vec![
                    ("tnum".to_owned(), 1),
                    ("calt".to_owned(), 1),
                    ("liga".to_owned(), 1),
                ]))
            })
            .clone()
    } else {
        LIG_OFF
            .get_or_init(|| {
                FontFeatures(Arc::new(vec![
                    ("tnum".to_owned(), 1),
                    ("calt".to_owned(), 0),
                    ("liga".to_owned(), 0),
                ]))
            })
            .clone()
    }
}

/// Cached, deduplicated list of horizontal font families installed on this machine.
/// Filtering out Windows `@...` vertical CJK variants keeps the picker clean.
pub fn installed_fonts(cx: &App) -> &'static [String] {
    static FONTS: OnceLock<Vec<String>> = OnceLock::new();
    FONTS.get_or_init(|| {
        let mut names: Vec<String> = cx
            .text_system()
            .all_font_names()
            .into_iter()
            .filter(|n| !n.is_empty() && !n.starts_with('@'))
            .collect();
        names.sort_by_key(|a| a.to_lowercase());
        names.dedup();
        names
    })
}

pub fn is_font_installed(name: &str, cx: &App) -> bool {
    if name.is_empty() {
        return false;
    }
    installed_fonts(cx).iter().any(|n| n == name)
}

fn first_installed_font(candidates: &[&str], fallback: &str, cx: &App) -> SharedString {
    let installed = installed_fonts(cx);
    for &candidate in candidates {
        if installed.iter().any(|n| n == candidate) {
            return SharedString::from(candidate.to_owned());
        }
    }
    SharedString::from(fallback.to_owned())
}

pub fn default_ui_font(cx: &App) -> SharedString {
    if cfg!(target_os = "windows") {
        first_installed_font(
            &["Microsoft YaHei UI", "Segoe UI Variable", "Segoe UI"],
            ".SystemUIFont",
            cx,
        )
    } else {
        ".SystemUIFont".into()
    }
}

/// Editorial sans-serif primary font for long-form prose reading & writing.
/// Prefers the bundled SIL OFL `Inter` Variable font across all platforms so
/// Latin, punctuation, and numerals are crisp everywhere, paired with a clean
/// platform CJK fallback chain (`PingFang SC` / `HarmonyOS Sans SC` / `MiSans`
/// / `Source Han Sans SC` / `Noto Sans CJK SC` / standard `Microsoft YaHei`).
pub fn default_prose_font(cx: &App) -> SharedString {
    if cfg!(target_os = "windows") {
        first_installed_font(
            &[
                crate::typography::BUNDLED_SANS_FAMILY,
                "Segoe UI",
                "Segoe UI Variable",
                "Microsoft YaHei",
            ],
            ".SystemUIFont",
            cx,
        )
    } else if cfg!(target_os = "macos") {
        first_installed_font(
            &[crate::typography::BUNDLED_SANS_FAMILY],
            ".SystemUIFont",
            cx,
        )
    } else {
        first_installed_font(
            &[
                crate::typography::BUNDLED_SANS_FAMILY,
                "Noto Sans",
                "Ubuntu",
                "DejaVu Sans",
            ],
            ".SystemUIFont",
            cx,
        )
    }
}

/// Cached editorial CJK fallback chain so Latin primary faces (`Inter`,
/// `Source Serif 4`, `JetBrains Mono`, `Georgia`, `Segoe UI`) always pair with
/// matching-style CJK glyphs (Sans ↔ Sans, Serif ↔ Serif) and never fall back
/// to cramped UI glyphs or `SimSun`.
pub fn prose_font_fallbacks(
    preset: crate::preferences::ProseFont,
    cx: &App,
) -> Option<FontFallbacks> {
    static SANS_FALLBACKS: OnceLock<Option<FontFallbacks>> = OnceLock::new();
    static SERIF_FALLBACKS: OnceLock<Option<FontFallbacks>> = OnceLock::new();
    let slot = match preset {
        crate::preferences::ProseFont::Serif => &SERIF_FALLBACKS,
        _ => &SANS_FALLBACKS,
    };
    slot.get_or_init(|| {
        let candidates: &[&str] = if cfg!(target_os = "macos") {
            match preset {
                crate::preferences::ProseFont::Serif => &[
                    "Songti SC",
                    "STSong",
                    "Source Han Serif SC",
                    "Noto Serif CJK SC",
                    "PingFang SC",
                ],
                _ => &[
                    "PingFang SC",
                    "Hiragino Sans GB",
                    "Source Han Sans SC",
                    "Noto Sans CJK SC",
                ],
            }
        } else if cfg!(target_os = "windows") {
            match preset {
                crate::preferences::ProseFont::Serif => &[
                    "Source Han Serif SC",
                    "Noto Serif CJK SC",
                    "STZhongsong",
                    "STSong",
                    "FangSong",
                    "SimSun",
                    "Microsoft YaHei",
                ],
                _ => &[
                    "PingFang SC",
                    "HarmonyOS Sans SC",
                    "MiSans",
                    "Source Han Sans SC",
                    "Noto Sans CJK SC",
                    "Microsoft YaHei",
                ],
            }
        } else {
            match preset {
                crate::preferences::ProseFont::Serif => &[
                    "Noto Serif CJK SC",
                    "Source Han Serif SC",
                    "Noto Sans CJK SC",
                ],
                _ => &[
                    "Noto Sans CJK SC",
                    "Source Han Sans SC",
                    "WenQuanYi Micro Hei",
                ],
            }
        };
        let installed = installed_fonts(cx);
        let list: Vec<String> = candidates
            .iter()
            .filter(|&&name| installed.iter().any(|n| n == name))
            .map(|&name| name.to_owned())
            .collect();
        if list.is_empty() {
            None
        } else {
            Some(FontFallbacks::from_fonts(list))
        }
    })
    .clone()
}

/// Style-aware CJK fallback resolution: when the user explicitly selects a font
/// family (e.g. `"Source Serif 4"`, `"Georgia"`, or `"LXGW WenKai"`), infers
/// whether it is Serif, Mono, or Sans so the CJK fallback chain matches its
/// visual style rather than forcing a Sans fallback onto a Serif primary font.
pub fn prose_font_fallbacks_for(
    preset: crate::preferences::ProseFont,
    explicit_family: &str,
    cx: &App,
) -> Option<FontFallbacks> {
    let style = crate::typography::infer_font_style(explicit_family, preset);
    prose_font_fallbacks(style, cx)
}

pub fn default_mono_font(cx: &App) -> SharedString {
    if cfg!(target_os = "macos") {
        first_installed_font(
            &[
                crate::typography::BUNDLED_MONO_FAMILY,
                "SF Mono",
                "Menlo",
                "Monaco",
                "Courier New",
            ],
            ".SystemUIFont",
            cx,
        )
    } else if cfg!(target_os = "windows") {
        first_installed_font(
            &[
                crate::typography::BUNDLED_MONO_FAMILY,
                "Cascadia Mono",
                "Cascadia Code",
                "Fira Code",
                "Consolas",
                "Courier New",
            ],
            ".SystemUIFont",
            cx,
        )
    } else {
        first_installed_font(
            &[
                crate::typography::BUNDLED_MONO_FAMILY,
                "Fira Code",
                "Noto Sans Mono",
                "DejaVu Sans Mono",
                "Liberation Mono",
                "Ubuntu Mono",
            ],
            ".SystemUIFont",
            cx,
        )
    }
}

pub fn default_serif_font(cx: &App) -> SharedString {
    let fallback = default_prose_font(cx);
    if cfg!(target_os = "macos") {
        first_installed_font(
            &[
                crate::typography::BUNDLED_SERIF_FAMILY,
                "Songti SC",
                "STSong",
                "New York",
                "Georgia",
            ],
            fallback.as_ref(),
            cx,
        )
    } else if cfg!(target_os = "windows") {
        first_installed_font(
            &[
                crate::typography::BUNDLED_SERIF_FAMILY,
                "Georgia",
                "Palatino Linotype",
                "Source Han Serif SC",
                "Noto Serif CJK SC",
                "STZhongsong",
                "STSong",
                "FangSong",
                "SimSun",
            ],
            fallback.as_ref(),
            cx,
        )
    } else {
        first_installed_font(
            &[
                crate::typography::BUNDLED_SERIF_FAMILY,
                "Noto Serif CJK SC",
                "Source Han Serif SC",
                "Noto Serif",
                "DejaVu Serif",
            ],
            fallback.as_ref(),
            cx,
        )
    }
}

/// Serif mathematical font with broad OpenType Math / Unicode symbol coverage
/// (cached once per process so rendering many math atoms stays allocation-free).
/// Prefers the bundled `STIX Two Math` font across all platforms for consistent
/// publication-grade TeX math glyphs.
pub fn default_math_font(cx: &App) -> SharedString {
    static MATH_FONT: OnceLock<SharedString> = OnceLock::new();
    MATH_FONT
        .get_or_init(|| {
            let fallback = default_serif_font(cx);
            if cfg!(target_os = "macos") {
                first_installed_font(
                    &[
                        "STIX Two Math",
                        "STIXGeneral",
                        "Cambria Math",
                        "Times New Roman",
                        "Georgia",
                    ],
                    fallback.as_ref(),
                    cx,
                )
            } else if cfg!(target_os = "windows") {
                first_installed_font(
                    &[
                        "STIX Two Math",
                        "Cambria Math",
                        "Latin Modern Math",
                        "Times New Roman",
                        "Georgia",
                    ],
                    fallback.as_ref(),
                    cx,
                )
            } else {
                first_installed_font(
                    &[
                        "STIX Two Math",
                        "Latin Modern Math",
                        "DejaVu Serif",
                        "Noto Serif",
                    ],
                    fallback.as_ref(),
                    cx,
                )
            }
        })
        .clone()
}

pub fn resolve_ui_font(preferred: &str, cx: &App) -> SharedString {
    if is_font_installed(preferred, cx) {
        SharedString::from(preferred.to_owned())
    } else {
        default_ui_font(cx)
    }
}

pub fn resolve_code_font(preferred: &str, cx: &App) -> SharedString {
    if is_font_installed(preferred, cx) {
        SharedString::from(preferred.to_owned())
    } else {
        default_mono_font(cx)
    }
}

pub fn resolve_prose_font(
    preset: crate::preferences::ProseFont,
    explicit: &str,
    code_preferred: &str,
    cx: &App,
) -> SharedString {
    if is_font_installed(explicit, cx) {
        return SharedString::from(explicit.to_owned());
    }
    match preset {
        crate::preferences::ProseFont::System => default_prose_font(cx),
        crate::preferences::ProseFont::Serif => default_serif_font(cx),
        crate::preferences::ProseFont::Mono => resolve_code_font(code_preferred, cx),
    }
}

/// Popular UI fonts available on this machine (international Latin + CJK).
pub fn curated_ui_fonts(cx: &App) -> Vec<&'static str> {
    const CANDIDATES: &[&str] = &[
        "Microsoft YaHei UI",
        "Segoe UI Variable",
        "Segoe UI",
        "PingFang SC",
        "Inter",
        "MiSans",
        "HarmonyOS Sans SC",
        "Source Han Sans SC",
        "Noto Sans CJK SC",
        "Noto Sans",
        "Yu Gothic UI",
        "Malgun Gothic",
        "Helvetica Neue",
        "Arial",
    ];
    let installed = installed_fonts(cx);
    CANDIDATES
        .iter()
        .copied()
        .filter(|name| installed.iter().any(|n| n == name))
        .collect()
}

/// Popular reading & writing fonts available on this machine (sans + editorial serif + CJK).
pub fn curated_prose_fonts(cx: &App) -> Vec<&'static str> {
    const CANDIDATES: &[&str] = &[
        "Inter",
        "Source Serif 4",
        "Segoe UI",
        "Segoe UI Variable",
        "Microsoft YaHei",
        "PingFang SC",
        "HarmonyOS Sans SC",
        "MiSans",
        "Source Han Sans SC",
        "Noto Sans CJK SC",
        "DengXian",
        "Microsoft YaHei UI",
        "Source Han Serif SC",
        "Noto Serif CJK SC",
        "Songti SC",
        "STZhongsong",
        "STSong",
        "FangSong",
        "KaiTi",
        "Georgia",
        "Palatino Linotype",
        "Yu Mincho",
        "Yu Gothic",
        "Malgun Gothic",
        "SimSun",
    ];
    let installed = installed_fonts(cx);
    CANDIDATES
        .iter()
        .copied()
        .filter(|name| installed.iter().any(|n| n == name))
        .collect()
}

/// Popular coding / monospace fonts available on this machine.
pub fn curated_code_fonts(cx: &App) -> Vec<&'static str> {
    const CANDIDATES: &[&str] = &[
        "JetBrains Mono",
        "Cascadia Mono",
        "Cascadia Code",
        "Fira Code",
        "Source Code Pro",
        "SF Mono",
        "Menlo",
        "Monaco",
        "Consolas",
        "Sarasa Mono SC",
        "Maple Mono",
        "Iosevka",
        "Hack",
        "Noto Sans Mono",
        "DejaVu Sans Mono",
        "Ubuntu Mono",
        "Courier New",
    ];
    let installed = installed_fonts(cx);
    CANDIDATES
        .iter()
        .copied()
        .filter(|name| installed.iter().any(|n| n == name))
        .collect()
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub id: &'static str,
    pub name: &'static str,
    pub paper: u32,
    pub rail: u32,
    pub hover: u32,
    pub pressed: u32,
    pub edge: u32,
    pub ink: u32,
    pub muted: u32,
    pub accent: u32,
    pub dark: bool,
}

macro_rules! palette {
    ($id:literal,$name:literal,$paper:literal,$rail:literal,$hover:literal,$pressed:literal,$edge:literal,$ink:literal,$muted:literal,$accent:literal,$dark:literal) => {
        Palette {
            id: $id,
            name: $name,
            paper: $paper,
            rail: $rail,
            hover: $hover,
            pressed: $pressed,
            edge: $edge,
            ink: $ink,
            muted: $muted,
            accent: $accent,
            dark: $dark,
        }
    };
}

#[derive(Clone, Copy)]
pub struct ThemeFamily {
    pub id: &'static str,
    pub name: &'static str,
    pub name_en: &'static str,
    pub light: Palette,
    pub dark: Palette,
}

impl ThemeFamily {
    pub const fn resolve(self, dark: bool) -> Palette {
        if dark { self.dark } else { self.light }
    }
}

/// Eight curated editorial theme families — each hand-crafted as a paired
/// Light + Dark twin tailored for long-form Markdown reading and writing.
///
/// Design invariants inspired by calm modern workspaces:
/// - Light editions keep the reading canvas ultra-clean and crisp (`#ffffff`..`#fffdf7`),
///   confining subtle hue tints to the sidebar (`rail`) and interactive surfaces.
/// - Dark editions pair a low-fatigue charcoal canvas with a slightly *elevated* sidebar
///   (`rail` lighter than `paper`), soft off-white ink (never harsh pure white), and
///   luminous pastel accents.
pub const THEME_FAMILIES: [ThemeFamily; 8] = [
    // 1. 素白 (Paper — Signature default: crisp neutral paper + vermilion terracotta accent)
    ThemeFamily {
        id: "paper",
        name: "素白",
        name_en: "Paper",
        light: palette!(
            "paper", "素白", 0xffffff, 0xf7f7f8, 0xededf0, 0xe2e2e7, 0xe4e4e7, 0x18181b, 0x676770,
            0xc25431, false
        ),
        dark: palette!(
            "paper", "素白", 0x151619, 0x1b1c20, 0x26282e, 0x31343c, 0x30323a, 0xdcdce0, 0x9799a3,
            0xe06d49, true
        ),
    },
    // 2. 暖陶 (Warm — Warm bookroom paper & terracotta editorial accent)
    ThemeFamily {
        id: "warm",
        name: "暖陶",
        name_en: "Warm",
        light: palette!(
            "warm", "暖陶", 0xfffdf8, 0xf4ede3, 0xeae0d2, 0xdfd1be, 0xe2d5c3, 0x332b23, 0x6f5e4e,
            0x9e5328, false
        ),
        dark: palette!(
            "warm", "暖陶", 0x211f1c, 0x2a2723, 0x36312b, 0x423b34, 0x433c34, 0xd8d0c4, 0xa39686,
            0xd89268, true
        ),
    },
    // 3. 晨雾 (Mist — Cool airy slate-blue for crisp focused reading)
    ThemeFamily {
        id: "mist",
        name: "晨雾",
        name_en: "Mist",
        light: palette!(
            "mist", "晨雾", 0xfcfdff, 0xeef3f9, 0xe2eaf5, 0xd4e0ef, 0xd7e1ee, 0x202b3a, 0x556478,
            0x2b62ad, false
        ),
        dark: palette!(
            "mist", "晨雾", 0x181e28, 0x1f2633, 0x2a3344, 0x354054, 0x344054, 0xcfd8e6, 0x93a1b5,
            0x7fb0ee, true
        ),
    },
    // 4. 青松 (Sage — Restful low-saturation botanical green for long sessions)
    ThemeFamily {
        id: "sage",
        name: "青松",
        name_en: "Sage",
        light: palette!(
            "sage", "青松", 0xfcfefc, 0xedf4f0, 0xe1ece6, 0xd2e2d9, 0xd5e2db, 0x23302b, 0x53665e,
            0x2f6f5c, false
        ),
        dark: palette!(
            "sage", "青松", 0x1a221f, 0x212b27, 0x2b3833, 0x364640, 0x35453f, 0xccd8d3, 0x94a69f,
            0x86bda9, true
        ),
    },
    // 5. 石墨 (Graphite — Calm neutral cool gray, zero hue distraction)
    ThemeFamily {
        id: "graphite",
        name: "石墨",
        name_en: "Graphite",
        light: palette!(
            "graphite", "石墨", 0xfdfdfe, 0xeff1f5, 0xe3e6ec, 0xd6dbe3, 0xd8dde6, 0x272b33,
            0x5d6470, 0x454f5e, false
        ),
        dark: palette!(
            "graphite", "石墨", 0x1d1f24, 0x24272d, 0x2f333b, 0x3a3f49, 0x3a3f4a, 0xcfd3db,
            0x969ca8, 0xaeb7c8, true
        ),
    },
    // 6. 樱雾 (Sakura — Soft dusty rose-blush, restrained and refined)
    ThemeFamily {
        id: "sakura",
        name: "樱雾",
        name_en: "Sakura",
        light: palette!(
            "sakura", "樱雾", 0xfffcfd, 0xf7edf2, 0xefe0e8, 0xe5d0db, 0xe6d4de, 0x3b2d35, 0x735968,
            0xa8456c, false
        ),
        dark: palette!(
            "sakura", "樱雾", 0x251e23, 0x2f262d, 0x3d313a, 0x4a3b46, 0x493b45, 0xdfd0d8, 0xab94a2,
            0xe0a0b8, true
        ),
    },
    // 7. 暮紫 (Lavender — Subtle editorial violet-indigo)
    ThemeFamily {
        id: "lavender",
        name: "暮紫",
        name_en: "Lavender",
        light: palette!(
            "lavender", "暮紫", 0xfdfcff, 0xf2eff9, 0xe7e1f4, 0xdad2ec, 0xddd6ee, 0x2f293d,
            0x625778, 0x674fb3, false
        ),
        dark: palette!(
            "lavender", "暮紫", 0x1f1c28, 0x272332, 0x332e42, 0x403952, 0x3f3950, 0xd8d2e6,
            0x9f95b5, 0xaf9eeb, true
        ),
    },
    // 8. 琥珀 (Amber — Gentle sunlit parchment gold, warm & eye-friendly)
    ThemeFamily {
        id: "amber",
        name: "琥珀",
        name_en: "Amber",
        light: palette!(
            "amber", "琥珀", 0xfffdf7, 0xf6eedc, 0xede2c9, 0xe2d3b2, 0xe3d6b9, 0x383020, 0x6e5f44,
            0x8c5918, false
        ),
        dark: palette!(
            "amber", "琥珀", 0x232019, 0x2c281f, 0x393326, 0x463e2e, 0x453e2e, 0xdcd2be, 0xa89b82,
            0xd9ae58, true
        ),
    },
];

const MAX_CUSTOM_THEMES: usize = 32;
const MAX_CUSTOM_THEME_BYTES: u64 = 64 * 1024;

fn parse_hex_color(raw: &str) -> Option<u32> {
    let s = raw.trim().trim_matches('"').trim_matches('\'').trim();
    let hex = s
        .strip_prefix('#')
        .or_else(|| s.strip_prefix("0x"))
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(s);
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

fn unquote_toml_str(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        return inner.to_owned();
    }
    if let Some(inner) = trimmed
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
    {
        return inner.to_owned();
    }
    trimmed.to_owned()
}

#[derive(Default)]
struct RawPaletteDraft {
    paper: Option<u32>,
    rail: Option<u32>,
    hover: Option<u32>,
    pressed: Option<u32>,
    edge: Option<u32>,
    ink: Option<u32>,
    muted: Option<u32>,
    accent: Option<u32>,
}

impl RawPaletteDraft {
    fn set(&mut self, key: &str, val: &str) {
        let Some(rgb) = parse_hex_color(val) else {
            return;
        };
        match key {
            "paper" => self.paper = Some(rgb),
            "rail" => self.rail = Some(rgb),
            "hover" => self.hover = Some(rgb),
            "pressed" => self.pressed = Some(rgb),
            "edge" => self.edge = Some(rgb),
            "ink" => self.ink = Some(rgb),
            "muted" => self.muted = Some(rgb),
            "accent" => self.accent = Some(rgb),
            _ => {}
        }
    }

    fn build(&self, id: &'static str, name: &'static str, dark: bool) -> Option<Palette> {
        let paper = self.paper?;
        let ink = self.ink?;
        let accent = self.accent?;
        let rail = self.rail.unwrap_or_else(|| {
            if dark {
                mix_rgb(paper, ink, 0.05)
            } else {
                mix_rgb(paper, ink, 0.04)
            }
        });
        let hover = self.hover.unwrap_or_else(|| {
            if dark {
                mix_rgb(rail, ink, 0.08)
            } else {
                mix_rgb(rail, ink, 0.06)
            }
        });
        let pressed = self.pressed.unwrap_or_else(|| {
            if dark {
                mix_rgb(rail, ink, 0.14)
            } else {
                mix_rgb(rail, ink, 0.11)
            }
        });
        let edge = self.edge.unwrap_or_else(|| {
            if dark {
                mix_rgb(rail, ink, 0.12)
            } else {
                mix_rgb(rail, ink, 0.10)
            }
        });
        let muted = self
            .muted
            .unwrap_or_else(|| mix_rgb(ink, paper, if dark { 0.34 } else { 0.42 }));
        Some(Palette {
            id,
            name,
            paper,
            rail,
            hover,
            pressed,
            edge,
            ink,
            muted,
            accent,
            dark,
        })
    }
}

/// Parse a user-supplied custom theme TOML file.
/// Supports `[light]` and `[dark]` sections with hex colors (`#RRGGBB` or `0xRRGGBB`).
/// Only `paper`, `ink`, and `accent` are required per section; `rail`, `hover`, `pressed`,
/// `edge`, and `muted` are derived smoothly when omitted.
pub(crate) fn parse_custom_theme_toml(source: &str, fallback_id: &str) -> Option<ThemeFamily> {
    let mut id = String::new();
    let mut name = String::new();
    let mut name_en = String::new();
    let mut light = RawPaletteDraft::default();
    let mut dark = RawPaletteDraft::default();
    let mut section = "";

    for raw_line in source.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        // Preserve `#RRGGBB` inside quoted values!
        let line = if raw_line.contains('"') || raw_line.contains('\'') {
            let trimmed = raw_line.trim();
            if trimmed.starts_with('#') {
                ""
            } else {
                trimmed
            }
        } else {
            line
        };
        if line.is_empty() {
            continue;
        }
        if let Some(sec) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = sec.trim();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        match section {
            "" => match key {
                "id" => id = unquote_toml_str(val),
                "name" => name = unquote_toml_str(val),
                "name_en" => name_en = unquote_toml_str(val),
                _ => {}
            },
            "light" => light.set(key, val),
            "dark" => dark.set(key, val),
            _ => {}
        }
    }

    let final_id = if id.trim().is_empty() {
        fallback_id.trim().to_owned()
    } else {
        id.trim().to_owned()
    };
    if final_id.is_empty() || final_id.len() > 64 {
        return None;
    }
    let final_name = if name.trim().is_empty() {
        final_id.clone()
    } else {
        name.trim().to_owned()
    };
    let final_name_en = if name_en.trim().is_empty() {
        final_name.clone()
    } else {
        name_en.trim().to_owned()
    };

    // Validate before leaking static strings so invalid files leak zero bytes.
    let probe_light = light.build("", "", false);
    let probe_dark = dark.build("", "", true);
    if probe_light.is_none() && probe_dark.is_none() {
        return None;
    }

    let id_static: &'static str = Box::leak(final_id.into_boxed_str());
    let name_static: &'static str = Box::leak(final_name.into_boxed_str());
    let name_en_static: &'static str = Box::leak(final_name_en.into_boxed_str());

    let light_pal = light
        .build(id_static, name_static, false)
        .unwrap_or_else(|| {
            let mut p = THEME_FAMILIES[0].light;
            p.id = id_static;
            p.name = name_static;
            if let Some(d) = probe_dark {
                p.accent = d.accent;
            }
            p
        });
    let dark_pal = dark.build(id_static, name_static, true).unwrap_or_else(|| {
        let mut p = THEME_FAMILIES[0].dark;
        p.id = id_static;
        p.name = name_static;
        if let Some(l) = probe_light {
            p.accent = l.accent;
        }
        p
    });

    Some(ThemeFamily {
        id: id_static,
        name: name_static,
        name_en: name_en_static,
        light: light_pal,
        dark: dark_pal,
    })
}

/// All available theme families: the 8 built-in paired themes followed by any valid
/// user-defined `*.toml` themes loaded from `<config_dir>/MarkVerse/themes/`.
/// Preview/ephemeral sessions never load external user themes.
pub fn all_theme_families() -> &'static [ThemeFamily] {
    static ALL: OnceLock<Vec<ThemeFamily>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut out: Vec<ThemeFamily> = THEME_FAMILIES.to_vec();
        let ephemeral = std::env::var_os("MARKVERSE_EPHEMERAL").is_some()
            || std::env::args().any(|a| a == "--preview");
        if ephemeral {
            return out;
        }
        let Some(dir) = crate::preferences::themes_dir() else {
            return out;
        };
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return out;
        };
        let mut files: Vec<std::path::PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("toml"))
            .collect();
        files.sort();
        for path in files.into_iter().take(MAX_CUSTOM_THEMES) {
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            if meta.len() > MAX_CUSTOM_THEME_BYTES {
                continue;
            }
            let Ok(content) = std::fs::read_to_string(&path) else {
                continue;
            };
            let fallback_id = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("custom");
            if let Some(family) = parse_custom_theme_toml(&content, fallback_id)
                && !out.iter().any(|existing| existing.id == family.id)
            {
                out.push(family);
            }
        }
        out
    })
}

pub fn family_index(id: &str) -> usize {
    all_theme_families()
        .iter()
        .position(|f| f.id == id)
        .unwrap_or(0)
}

pub fn resolve_palette(family: usize, dark: bool) -> Palette {
    let all = all_theme_families();
    all.get(family)
        .copied()
        .unwrap_or(THEME_FAMILIES[0])
        .resolve(dark)
}

/// Linear sRGB channel blend between two `0xRRGGBB` colors (`t` in `0.0..=1.0`).
#[inline]
pub fn mix_rgb(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let mix_ch = |shift: u32| -> u32 {
        let ca = ((a >> shift) & 0xff) as f32;
        let cb = ((b >> shift) & 0xff) as f32;
        (ca + (cb - ca) * t).round().clamp(0.0, 255.0) as u32
    };
    (mix_ch(16) << 16) | (mix_ch(8) << 8) | mix_ch(0)
}

impl Palette {
    /// Deep, grounded ink for document headings (H1–H4) so headings anchor the page
    /// with a quiet tonal step above body prose without looking harsh.
    pub fn heading_ink(self) -> u32 {
        if self.dark {
            self.ink
        } else {
            mix_rgb(self.ink, self.paper, 0.05)
        }
    }

    /// Calm, low-fatigue ink for long-form body paragraphs — one gentle tonal step
    /// softer than headings on light paper while staying well above WCAG AAA contrast
    /// (~8–11:1) across every theme.
    pub fn prose_ink(self) -> u32 {
        if self.dark {
            mix_rgb(self.ink, self.paper, 0.08)
        } else {
            mix_rgb(self.ink, self.paper, 0.16)
        }
    }

    /// Subtle vertical tree guide rail hairline for nested sidebar folders.
    pub fn tree_guide(self) -> Hsla {
        Hsla {
            a: if self.dark { 0.42 } else { 0.62 },
            ..rgb(self.edge).into()
        }
    }

    /// Elevated surface color for popovers, menus, tooltips, floating TOC cards,
    /// and bubble toolbars. Light themes lift to crisp white; dark themes lift
    /// one clear step above `rail` so floating layers sit cleanly above both
    /// the reading canvas and the sidebar.
    pub fn elevated(self) -> u32 {
        if self.dark {
            mix_rgb(self.rail, self.hover, 0.55)
        } else {
            mix_rgb(self.paper, 0xffffff, 0.85)
        }
    }

    /// Complete stepped sub-palette for any elevated floating surface so buttons,
    /// hover states, pressed states, and hairline borders inside popovers never
    /// flatten into the surface background.
    pub fn floating(self) -> Palette {
        let surface = self.elevated();
        if self.dark {
            Palette {
                paper: surface,
                rail: self.rail,
                hover: mix_rgb(surface, self.ink, 0.105),
                pressed: mix_rgb(surface, self.ink, 0.16),
                edge: mix_rgb(self.edge, self.ink, 0.08),
                ..self
            }
        } else {
            Palette {
                paper: surface,
                hover: mix_rgb(surface, self.ink, 0.055),
                pressed: mix_rgb(surface, self.ink, 0.105),
                edge: mix_rgb(self.edge, self.ink, 0.04),
                ..self
            }
        }
    }

    /// Legible foreground ink painted on top of solid `accent` fills (primary buttons,
    /// checked checkboxes, badges).
    pub fn on_accent(self) -> u32 {
        if self.dark { self.paper } else { 0xffffff }
    }

    pub fn accent_hover(self) -> u32 {
        if self.dark {
            mix_rgb(self.accent, 0xffffff, 0.14)
        } else {
            mix_rgb(self.accent, self.ink, 0.15)
        }
    }

    pub fn accent_pressed(self) -> u32 {
        if self.dark {
            mix_rgb(self.accent, 0xffffff, 0.24)
        } else {
            mix_rgb(self.accent, self.ink, 0.26)
        }
    }

    pub fn accent_soft(self, alpha: f32) -> Hsla {
        Hsla {
            a: alpha,
            ..rgb(self.accent).into()
        }
    }

    /// Restrained, unmistakable selection pill surface for navigation lists
    /// (sidebar open/folder rows, settings nav, TOC) across all 16 palettes.
    pub fn nav_selected_bg(self, on_rail: bool) -> u32 {
        let base = if on_rail { self.rail } else { self.paper };
        mix_rgb(base, self.accent, if self.dark { 0.20 } else { 0.11 })
    }

    pub fn nav_selected_hover_bg(self, on_rail: bool) -> u32 {
        let base = if on_rail { self.rail } else { self.paper };
        mix_rgb(base, self.accent, if self.dark { 0.26 } else { 0.15 })
    }

    /// Calibrated text selection tint (keeps ink, bold, links, and inline code legible).
    pub fn selection_bg(self) -> Hsla {
        self.accent_soft(if self.dark { 0.28 } else { 0.18 })
    }

    /// Calibrated inline code pill wash harmonized with each theme's paper hue.
    pub fn code_bg(self, dimmed: bool) -> Hsla {
        let base = if self.dark {
            mix_rgb(self.paper, self.ink, 0.14)
        } else {
            mix_rgb(self.paper, self.ink, 0.065)
        };
        Hsla {
            a: if dimmed { 0.35 } else { 0.92 },
            ..rgb(base).into()
        }
    }

    /// Calibrated `==highlight==` marker wash (warm sunlit paper on light; soft amber on dark).
    pub fn highlight_bg(self, dimmed: bool) -> Hsla {
        if self.dark {
            Hsla {
                h: 0.12,
                s: 0.68,
                l: 0.34,
                a: if dimmed { 0.18 } else { 0.46 },
            }
        } else {
            Hsla {
                h: 0.135,
                s: 0.88,
                l: 0.85,
                a: if dimmed { 0.22 } else { 0.66 },
            }
        }
    }

    /// High-legibility fill for all non-active `Ctrl+F` search matches across all 16 palettes.
    pub fn search_match_bg(self) -> Hsla {
        if self.dark {
            Hsla {
                h: 0.115,
                s: 0.78,
                l: 0.40,
                a: 0.42,
            }
        } else {
            Hsla {
                h: 0.128,
                s: 0.96,
                l: 0.72,
                a: 0.52,
            }
        }
    }

    /// High-contrast fill for the currently focused `Ctrl+F` search match.
    pub fn search_active_match_bg(self) -> Hsla {
        if self.dark {
            Hsla {
                h: 0.088,
                s: 0.90,
                l: 0.40,
                a: 0.72,
            }
        } else {
            Hsla {
                h: 0.082,
                s: 0.96,
                l: 0.58,
                a: 0.62,
            }
        }
    }

    /// Crisp 1px hairline border around the currently focused `Ctrl+F` search match.
    pub fn search_active_match_border(self) -> Hsla {
        if self.dark {
            Hsla {
                h: 0.105,
                s: 0.96,
                l: 0.66,
                a: 0.95,
            }
        } else {
            Hsla {
                h: 0.072,
                s: 0.92,
                l: 0.44,
                a: 0.92,
            }
        }
    }

    // ── Harmonized semantic state colors (tuned for Light & Dark readability) ──
    pub fn danger(self) -> u32 {
        if self.dark { 0xf07575 } else { 0xc53939 }
    }
    pub fn danger_hover(self) -> u32 {
        if self.dark {
            mix_rgb(self.danger(), 0xffffff, 0.14)
        } else {
            mix_rgb(self.danger(), self.ink, 0.14)
        }
    }
    pub fn danger_pressed(self) -> u32 {
        if self.dark {
            mix_rgb(self.danger(), 0xffffff, 0.24)
        } else {
            mix_rgb(self.danger(), self.ink, 0.24)
        }
    }
    pub fn warning(self) -> u32 {
        if self.dark { 0xe6ad5c } else { 0xb56b16 }
    }
    pub fn success(self) -> u32 {
        if self.dark { 0x6bc494 } else { 0x267a52 }
    }
    pub fn info(self) -> u32 {
        if self.dark { 0x76aef2 } else { 0x2b6cb0 }
    }
    pub fn important(self) -> u32 {
        if self.dark { 0xb491ee } else { 0x6d47b0 }
    }

    pub fn apply(self, window: Option<&mut Window>, cx: &mut App) {
        self.apply_with_typography(window, 13., "", "", cx);
    }

    pub fn apply_with_typography(
        self,
        window: Option<&mut Window>,
        ui_scale: f32,
        ui_font_pref: &str,
        code_font_pref: &str,
        cx: &mut App,
    ) {
        Theme::change(
            if self.dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            window,
            cx,
        );
        let ui_font = resolve_ui_font(ui_font_pref, cx);
        let mono_font = resolve_code_font(code_font_pref, cx);
        let floating = self.floating();
        let on_accent = rgb(self.on_accent()).into();
        let accent_hover: Hsla = rgb(self.accent_hover()).into();
        let accent_pressed: Hsla = rgb(self.accent_pressed()).into();
        let danger: Hsla = rgb(self.danger()).into();
        let danger_hover: Hsla = rgb(self.danger_hover()).into();
        let danger_pressed: Hsla = rgb(self.danger_pressed()).into();
        let warning: Hsla = rgb(self.warning()).into();
        let warning_hover: Hsla = rgb(mix_rgb(
            self.warning(),
            if self.dark { 0xffffff } else { self.ink },
            0.14,
        ))
        .into();
        let warning_active: Hsla = rgb(mix_rgb(
            self.warning(),
            if self.dark { 0xffffff } else { self.ink },
            0.24,
        ))
        .into();
        let success: Hsla = rgb(self.success()).into();
        let success_hover: Hsla = rgb(mix_rgb(
            self.success(),
            if self.dark { 0xffffff } else { self.ink },
            0.14,
        ))
        .into();
        let success_active: Hsla = rgb(mix_rgb(
            self.success(),
            if self.dark { 0xffffff } else { self.ink },
            0.24,
        ))
        .into();
        let info: Hsla = rgb(self.info()).into();
        let info_hover: Hsla = rgb(mix_rgb(
            self.info(),
            if self.dark { 0xffffff } else { self.ink },
            0.14,
        ))
        .into();
        let info_active: Hsla = rgb(mix_rgb(
            self.info(),
            if self.dark { 0xffffff } else { self.ink },
            0.24,
        ))
        .into();
        let scrollbar_thumb = Hsla {
            a: if self.dark { 0.26 } else { 0.20 },
            ..rgb(self.muted).into()
        };
        let scrollbar_thumb_hover = Hsla {
            a: if self.dark { 0.44 } else { 0.36 },
            ..rgb(self.muted).into()
        };

        Theme::update(cx, |t| {
            t.font_size = px(ui_scale.clamp(
                f32::from(crate::typography::UI_SCALE_MIN),
                f32::from(crate::typography::UI_SCALE_MAX),
            ));
            t.font_family = ui_font;
            t.mono_font_family = mono_font;
            t.mono_font_size = px(crate::typography::ui_mono_size(ui_scale));
            t.radius = px(8.);
            t.radius_lg = px(16.);
            t.window_radius = px(0.);
            t.focus_ring = false;
            let c = &mut t.colors;

            // Core surfaces & text
            c.background = rgb(self.paper).into();
            c.foreground = rgb(self.ink).into();
            c.border = rgb(self.edge).into();
            c.input = rgb(self.edge).into();
            c.window_border = rgb(self.edge).into();
            c.muted = rgb(self.rail).into();
            c.muted_foreground = rgb(self.muted).into();
            c.accent = rgb(self.hover).into();
            c.accent_foreground = rgb(self.ink).into();
            c.caret = rgb(self.accent).into();
            c.ring = rgb(self.accent).into();
            c.selection = self.selection_bg();
            c.drag_border = rgb(self.accent).into();
            c.drop_target = self.accent_soft(if self.dark { 0.16 } else { 0.10 });
            c.progress_bar = rgb(self.accent).into();
            c.skeleton = rgb(self.hover).into();

            // Chrome bars & sidebar
            c.title_bar = rgb(self.rail).into();
            c.title_bar_border = rgb(self.edge).into();
            c.status_bar = rgb(self.paper).into();
            c.status_bar_border = rgb(self.edge).into();
            c.sidebar = rgb(self.rail).into();
            c.sidebar_foreground = rgb(self.ink).into();
            c.sidebar_border = rgb(self.edge).into();
            c.sidebar_accent = rgb(self.hover).into();
            c.sidebar_accent_foreground = rgb(self.ink).into();
            c.sidebar_primary = rgb(self.accent).into();
            c.sidebar_primary_foreground = on_accent;

            // Floating surfaces & backdrop
            c.popover = rgb(floating.paper).into();
            c.popover_foreground = rgb(floating.ink).into();
            c.overlay = Hsla {
                a: if self.dark { 0.48 } else { 0.16 },
                ..rgb(0x000000).into()
            };

            // Primary buttons
            c.primary = rgb(self.accent).into();
            c.primary_foreground = on_accent;
            c.primary_hover = accent_hover;
            c.primary_active = accent_pressed;
            c.button_primary = c.primary;
            c.button_primary_foreground = on_accent;
            c.button_primary_hover = accent_hover;
            c.button_primary_active = accent_pressed;

            // Standard & secondary buttons
            c.button = rgb(self.paper).into();
            c.button_foreground = rgb(self.ink).into();
            c.button_hover = rgb(self.hover).into();
            c.button_active = rgb(self.pressed).into();
            c.secondary = rgb(self.rail).into();
            c.secondary_foreground = rgb(self.ink).into();
            c.secondary_hover = rgb(self.hover).into();
            c.secondary_active = rgb(self.pressed).into();
            c.button_secondary = c.secondary;
            c.button_secondary_foreground = c.secondary_foreground;
            c.button_secondary_hover = c.secondary_hover;
            c.button_secondary_active = c.secondary_active;

            // Semantic states & buttons
            c.danger = danger;
            c.danger_foreground = on_accent;
            c.danger_hover = danger_hover;
            c.danger_active = danger_pressed;
            c.button_danger = danger;
            c.button_danger_foreground = on_accent;
            c.button_danger_hover = danger_hover;
            c.button_danger_active = danger_pressed;

            c.warning = warning;
            c.warning_foreground = on_accent;
            c.warning_hover = warning_hover;
            c.warning_active = warning_active;
            c.button_warning = warning;
            c.button_warning_foreground = on_accent;
            c.button_warning_hover = warning_hover;
            c.button_warning_active = warning_active;

            c.success = success;
            c.success_foreground = on_accent;
            c.success_hover = success_hover;
            c.success_active = success_active;
            c.button_success = success;
            c.button_success_foreground = on_accent;
            c.button_success_hover = success_hover;
            c.button_success_active = success_active;

            c.info = info;
            c.info_foreground = on_accent;
            c.info_hover = info_hover;
            c.info_active = info_active;
            c.button_info = info;
            c.button_info_foreground = on_accent;
            c.button_info_hover = info_hover;
            c.button_info_active = info_active;

            // Links
            c.link = rgb(self.accent).into();
            c.link_hover = accent_hover;
            c.link_active = accent_pressed;

            // Lists, tables, tabs & controls
            c.list = rgb(floating.paper).into();
            c.list_head = rgb(self.rail).into();
            c.list_even = rgb(self.paper).into();
            c.list_hover = rgb(floating.hover).into();
            c.list_active = self.accent_soft(if self.dark { 0.20 } else { 0.12 });
            c.list_active_border = rgb(self.accent).into();
            c.list_highlight_foreground = rgb(self.accent).into();

            c.table = rgb(self.paper).into();
            c.table_even = rgb(self.paper).into();
            c.table_head = rgb(self.rail).into();
            c.table_head_foreground = rgb(self.ink).into();
            c.table_hover = rgb(self.hover).into();
            c.table_active = self.accent_soft(if self.dark { 0.18 } else { 0.10 });
            c.table_active_border = rgb(self.accent).into();
            c.table_row_border = rgb(self.edge).into();

            c.tab = rgb(self.rail).into();
            c.tab_bar = rgb(self.rail).into();
            c.tab_bar_segmented = rgb(self.hover).into();
            c.tab_active = rgb(self.paper).into();
            c.tab_foreground = rgb(self.muted).into();
            c.tab_active_foreground = rgb(self.ink).into();

            c.scrollbar = transparent_black();
            c.scrollbar_thumb = scrollbar_thumb;
            c.scrollbar_thumb_hover = scrollbar_thumb_hover;

            c.group_box = rgb(self.rail).into();
            c.group_box_foreground = rgb(self.ink).into();
            c.switch = rgb(self.edge).into();
            c.switch_thumb = rgb(if self.dark { floating.ink } else { 0xffffff }).into();
            c.slider_bar = rgb(self.accent).into();
            c.slider_thumb = rgb(floating.paper).into();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relative_luminance(hex: u32) -> f64 {
        let ch = |shift: u32| -> f64 {
            let v = (((hex >> shift) & 0xff) as f64) / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0)
    }

    fn contrast_ratio(a: u32, b: u32) -> f64 {
        let la = relative_luminance(a);
        let lb = relative_luminance(b);
        let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn all_paired_themes_satisfy_readability_and_elevation_invariants() {
        for family in THEME_FAMILIES {
            for p in [family.light, family.dark] {
                let fp = p.floating();
                let mode = if p.dark { "dark" } else { "light" };
                let ink_paper = contrast_ratio(p.ink, p.paper);
                let ink_rail = contrast_ratio(p.ink, p.rail);
                let ink_float = contrast_ratio(fp.ink, fp.paper);
                let muted_paper = contrast_ratio(p.muted, p.paper);
                let muted_rail = contrast_ratio(p.muted, p.rail);
                let accent_paper = contrast_ratio(p.accent, p.paper);
                let on_accent = contrast_ratio(p.on_accent(), p.accent);

                assert!(ink_paper >= 9.5, "{}.{mode} ink/paper={ink_paper:.2}", p.id);
                assert!(ink_rail >= 8.5, "{}.{mode} ink/rail={ink_rail:.2}", p.id);
                assert!(ink_float >= 8.0, "{}.{mode} ink/float={ink_float:.2}", p.id);
                assert!(
                    muted_paper >= 4.5,
                    "{}.{mode} muted/paper={muted_paper:.2}",
                    p.id
                );
                assert!(
                    muted_rail >= 4.5,
                    "{}.{mode} muted/rail={muted_rail:.2}",
                    p.id
                );
                assert!(
                    accent_paper >= 4.5,
                    "{}.{mode} accent/paper={accent_paper:.2}",
                    p.id
                );
                assert!(
                    on_accent >= 4.5,
                    "{}.{mode} on_accent/accent={on_accent:.2}",
                    p.id
                );

                // DBX-inspired surface elevation:
                // - Light: reading paper brighter than sidebar (`paper > rail`)
                // - Dark: canvas < sidebar < floating surface (`paper < rail < floating`)
                if p.dark {
                    assert!(
                        relative_luminance(p.rail) > relative_luminance(p.paper),
                        "{}.dark sidebar must elevate above canvas",
                        p.id
                    );
                    assert!(
                        relative_luminance(fp.paper) > relative_luminance(p.rail),
                        "{}.dark floating surface must elevate above sidebar",
                        p.id
                    );
                } else {
                    assert!(
                        relative_luminance(p.paper) > relative_luminance(p.rail),
                        "{}.light paper must stay brighter than sidebar",
                        p.id
                    );
                }
                assert_ne!(
                    p.accent,
                    p.accent_hover(),
                    "{}.{mode} accent hover differs",
                    p.id
                );
                assert_ne!(
                    p.accent_hover(),
                    p.accent_pressed(),
                    "{}.{mode} accent press differs",
                    p.id
                );
            }
        }
    }

    #[test]
    fn custom_theme_toml_parses_full_minimal_and_rejects_invalid() {
        let full = r##"
id = "nord-paper"
name = "北欧纸"
name_en = "Nord Paper"

[light]
paper = "#f7f9fc"
rail = "#ecf0f6"
ink = "#2e3440"
accent = "#5e81ac"

[dark]
paper = "#2e3440"
rail = "#252a34"
ink = "#eceff4"
accent = "#88c0d0"
"##;
        let family = parse_custom_theme_toml(full, "fallback").expect("valid custom theme");
        assert_eq!(family.id, "nord-paper");
        assert_eq!(family.name, "北欧纸");
        assert_eq!(family.name_en, "Nord Paper");
        assert_eq!(family.light.paper, 0xf7f9fc);
        assert_eq!(family.light.accent, 0x5e81ac);
        assert_eq!(family.dark.paper, 0x2e3440);
        assert_eq!(family.dark.accent, 0x88c0d0);
        assert!(!family.light.dark);
        assert!(family.dark.dark);

        // Minimal single-section theme derives missing mode & secondary surfaces cleanly.
        let minimal = r##"
[light]
paper = "#ffffff"
ink = "#111111"
accent = "#2563eb"
"##;
        let fam2 = parse_custom_theme_toml(minimal, "my-minimal").expect("minimal theme");
        assert_eq!(fam2.id, "my-minimal");
        assert_eq!(fam2.light.paper, 0xffffff);
        assert_eq!(fam2.dark.accent, 0x2563eb);

        // Malformed / invalid hex rejected safely.
        assert!(parse_custom_theme_toml("not valid toml", "bad").is_none());
        assert!(
            parse_custom_theme_toml(
                "[light]\npaper = \"#zzzzzz\"\nink = \"#111111\"\naccent = \"#2563eb\"",
                "bad"
            )
            .is_none()
        );
    }
}
