use super::assets::icon;
use super::theme::{
    Palette, THEME_FAMILIES, curated_code_fonts, curated_prose_fonts, curated_ui_fonts,
    default_mono_font, default_serif_font, default_ui_font, installed_fonts, resolve_code_font,
    resolve_prose_font, resolve_ui_font,
};
use super::ui::{
    ButtonScale, ButtonTone, SelectEntry, UiButton, UiKbd, UiSegmented, UiSelectPopover,
    UiSelectTrigger, UiStepper, UiSwitch,
};
use super::views::button;
use super::workbench::{FontPickerTarget, Workbench};
use crate::preferences::{AppearanceMode, LineEndingPref, ProseFont, UiLanguage};
use gpui_kit::{
    component::{
        Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        scroll::ScrollableElement,
    },
    prelude::*,
    *,
};
use std::rc::Rc;

/// A flattened selectable font item used for both rendering and keyboard `↑/↓/Enter` selection.
#[derive(Clone)]
enum FontOptionAction {
    Ui(String),
    Prose(ProseFont, String),
    Code(String),
}

struct FontOptionItem {
    label: SharedString,
    hint: Option<SharedString>,
    preview_font: SharedString,
    selected: bool,
    action: FontOptionAction,
}

enum FontMenuRow {
    Section(SharedString),
    Item(FontOptionItem),
    Hint(SharedString),
}

/// Render a clean, airy Settings row with a primary title, subtle description,
/// and right-aligned control slot.
fn setting_row(
    title: impl Into<SharedString>,
    desc: impl Into<SharedString>,
    p: Palette,
    control: impl IntoElement,
) -> Div {
    let desc: SharedString = desc.into();
    div()
        .w_full()
        .py(px(11.))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .border_b_1()
        .border_color(Hsla {
            a: 0.45,
            ..rgb(p.edge).into()
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(rgb(p.ink))
                        .child(title.into()),
                )
                .when(!desc.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(Hsla {
                                a: 0.80,
                                ..rgb(p.muted).into()
                            })
                            .child(desc),
                    )
                }),
        )
        .child(div().flex_shrink_0().child(control))
}

fn section_heading(title: impl Into<SharedString>, p: Palette) -> Div {
    div()
        .pt(px(12.))
        .pb(px(5.))
        .text_size(px(11.5))
        .font_weight(FontWeight::NORMAL)
        .text_color(Hsla {
            a: 0.72,
            ..rgb(p.muted).into()
        })
        .child(title.into())
}

impl Workbench {
    fn build_font_menu_rows(&self, target: FontPickerTarget, cx: &App) -> Vec<FontMenuRow> {
        let en = self.prefs.language == UiLanguage::En;
        let query = self.font_search.read(cx).value().trim().to_lowercase();
        let all_installed = installed_fonts(cx);
        let curated: Vec<&'static str> = match target {
            FontPickerTarget::Ui => curated_ui_fonts(cx),
            FontPickerTarget::Prose => curated_prose_fonts(cx),
            FontPickerTarget::Code => curated_code_fonts(cx),
        };
        let matches_query = |label: &str, hint: &str| -> bool {
            query.is_empty()
                || label.to_lowercase().contains(&query)
                || hint.to_lowercase().contains(&query)
        };

        let mut rows = Vec::new();

        // 1. Optimal built-in presets ("默认" first!)
        match target {
            FontPickerTarget::Ui => {
                let def = default_ui_font(cx);
                let lbl = if en { "Default" } else { "默认" };
                if matches_query(lbl, def.as_ref()) {
                    rows.push(FontMenuRow::Item(FontOptionItem {
                        label: lbl.into(),
                        hint: Some(def.clone()),
                        preview_font: def,
                        selected: self.prefs.ui_font.is_empty(),
                        action: FontOptionAction::Ui(String::new()),
                    }));
                }
            }
            FontPickerTarget::Prose => {
                let presets: [(ProseFont, &str, SharedString); 3] = [
                    (
                        ProseFont::System,
                        if en { "Default" } else { "默认" },
                        default_ui_font(cx),
                    ),
                    (
                        ProseFont::Serif,
                        if en {
                            "Editorial Serif"
                        } else {
                            "衬线阅读"
                        },
                        default_serif_font(cx),
                    ),
                    (
                        ProseFont::Mono,
                        if en { "Monospace" } else { "等宽字体" },
                        resolve_code_font(&self.prefs.code_font_family, cx),
                    ),
                ];
                for (preset, lbl, fam) in presets {
                    if matches_query(lbl, fam.as_ref()) {
                        rows.push(FontMenuRow::Item(FontOptionItem {
                            label: lbl.into(),
                            hint: Some(fam.clone()),
                            preview_font: fam,
                            selected: self.prefs.prose_font_family.is_empty()
                                && self.prefs.prose_font == preset,
                            action: FontOptionAction::Prose(preset, String::new()),
                        }));
                    }
                }
            }
            FontPickerTarget::Code => {
                let def = default_mono_font(cx);
                let lbl = if en { "Default" } else { "默认" };
                if matches_query(lbl, def.as_ref()) {
                    rows.push(FontMenuRow::Item(FontOptionItem {
                        label: lbl.into(),
                        hint: Some(def.clone()),
                        preview_font: def,
                        selected: self.prefs.code_font_family.is_empty(),
                        action: FontOptionAction::Code(String::new()),
                    }));
                }
            }
        }

        let make_action = |name: String| match target {
            FontPickerTarget::Ui => FontOptionAction::Ui(name),
            FontPickerTarget::Prose => FontOptionAction::Prose(ProseFont::System, name),
            FontPickerTarget::Code => FontOptionAction::Code(name),
        };
        let is_selected = |name: &str| match target {
            FontPickerTarget::Ui => self.prefs.ui_font == name,
            FontPickerTarget::Prose => self.prefs.prose_font_family == name,
            FontPickerTarget::Code => self.prefs.code_font_family == name,
        };

        // 2. Curated recommended installed fonts
        let matched_curated: Vec<&str> = curated
            .iter()
            .copied()
            .filter(|name| query.is_empty() || name.to_lowercase().contains(&query))
            .collect();
        if !matched_curated.is_empty() {
            rows.push(FontMenuRow::Section(
                if en { "Recommended" } else { "推荐字体" }.into(),
            ));
            for name in matched_curated {
                let owned = name.to_owned();
                rows.push(FontMenuRow::Item(FontOptionItem {
                    label: owned.clone().into(),
                    hint: None,
                    preview_font: owned.clone().into(),
                    selected: is_selected(name),
                    action: make_action(owned),
                }));
            }
        }

        // 3. All remaining installed system fonts (international & custom fonts)
        let remaining: Vec<&String> = all_installed
            .iter()
            .filter(|name| {
                !curated.contains(&name.as_str())
                    && (query.is_empty() || name.to_lowercase().contains(&query))
            })
            .collect();
        let total_remaining = remaining.len();
        let cap = if query.is_empty() { 80 } else { 120 };
        if !remaining.is_empty() {
            rows.push(FontMenuRow::Section(
                if en {
                    format!("All System Fonts ({})", all_installed.len())
                } else {
                    format!("全部系统字体（本机共 {} 款）", all_installed.len())
                }
                .into(),
            ));
            for name in remaining.into_iter().take(cap) {
                rows.push(FontMenuRow::Item(FontOptionItem {
                    label: name.clone().into(),
                    hint: None,
                    preview_font: name.clone().into(),
                    selected: is_selected(name),
                    action: make_action(name.clone()),
                }));
            }
            if total_remaining > cap {
                rows.push(FontMenuRow::Hint(
                    if en {
                        format!(
                            "Type above to filter all {} installed fonts…",
                            all_installed.len()
                        )
                    } else {
                        format!(
                            "在上方输入关键词可筛选本机全部 {} 款字体…",
                            all_installed.len()
                        )
                    }
                    .into(),
                ));
            }
        }

        rows
    }

    pub(super) fn font_picker_option_count(&self, target: FontPickerTarget, cx: &App) -> usize {
        self.build_font_menu_rows(target, cx)
            .into_iter()
            .filter(|r| matches!(r, FontMenuRow::Item(_)))
            .count()
    }

    pub(super) fn confirm_highlighted_font(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(target) = self.font_picker else {
            return;
        };
        let mut items = self
            .build_font_menu_rows(target, c)
            .into_iter()
            .filter_map(|r| match r {
                FontMenuRow::Item(item) => Some(item.action),
                _ => None,
            });
        if let Some(action) = items.nth(self.font_picker_highlight) {
            match action {
                FontOptionAction::Ui(fam) => self.set_ui_font(fam, w, c),
                FontOptionAction::Prose(preset, fam) => self.set_prose_font_family(preset, fam, c),
                FontOptionAction::Code(fam) => self.set_code_font_family(fam, w, c),
            }
            w.focus(&self.panel_focus, c);
        }
    }

    fn font_trigger_row(
        &self,
        target: FontPickerTarget,
        title: &'static str,
        desc: &'static str,
        fp: Palette,
        en: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let open = self.font_picker == Some(target);
        let (trigger_id, label, preview): (&'static str, String, SharedString) = match target {
            FontPickerTarget::Ui => {
                let resolved = resolve_ui_font(&self.prefs.ui_font, cx);
                let label = if self.prefs.ui_font.is_empty() {
                    if en {
                        format!("Default ({resolved})")
                    } else {
                        format!("默认（{resolved}）")
                    }
                } else {
                    self.prefs.ui_font.clone()
                };
                ("font-picker-ui", label, resolved)
            }
            FontPickerTarget::Prose => {
                let resolved = resolve_prose_font(
                    self.prefs.prose_font,
                    &self.prefs.prose_font_family,
                    &self.prefs.code_font_family,
                    cx,
                );
                let label = if !self.prefs.prose_font_family.is_empty() {
                    self.prefs.prose_font_family.clone()
                } else {
                    match self.prefs.prose_font {
                        ProseFont::System => {
                            if en {
                                format!("Default ({resolved})")
                            } else {
                                format!("默认（{resolved}）")
                            }
                        }
                        ProseFont::Serif => {
                            if en {
                                format!("Editorial Serif ({resolved})")
                            } else {
                                format!("衬线阅读（{resolved}）")
                            }
                        }
                        ProseFont::Mono => {
                            if en {
                                format!("Monospace ({resolved})")
                            } else {
                                format!("等宽字体（{resolved}）")
                            }
                        }
                    }
                };
                ("font-picker-prose", label, resolved)
            }
            FontPickerTarget::Code => {
                let resolved = resolve_code_font(&self.prefs.code_font_family, cx);
                let label = if self.prefs.code_font_family.is_empty() {
                    if en {
                        format!("Default ({resolved})")
                    } else {
                        format!("默认（{resolved}）")
                    }
                } else {
                    self.prefs.code_font_family.clone()
                };
                ("font-picker-code", label, resolved)
            }
        };

        let anchor = self.font_picker_anchors[target.index()].clone();
        let trigger = UiSelectTrigger::new(trigger_id, label, open, anchor, fp)
            .preview_font(preview)
            .width(248.)
            .on_click(cx.listener(move |s, _, w, c| s.toggle_font_picker(target, w, c)));

        setting_row(title, desc, fp, trigger)
    }

    /// Complete 2-column, 5-category Settings experience (`Ctrl+,` / `⌘,`).
    pub(super) fn settings_modal(
        &self,
        progress: f32,
        interactive: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let base = self.p();
        let fp = base.floating();
        let en = self.prefs.language == UiLanguage::En;
        let viewport = window.viewport_size();
        let modal_w = (viewport.width - px(56.)).min(px(780.)).max(px(620.));
        let modal_h = (viewport.height - px(64.)).min(px(560.)).max(px(420.));
        let shift = if cx.reduce_motion() {
            0.
        } else {
            (1. - progress) * if interactive { -5. } else { -2. }
        };

        let tabs: [(&str, &str, &str); 5] = if en {
            [
                (
                    "appearance",
                    "Appearance",
                    "Light/Dark mode, 8 paired themes & language",
                ),
                (
                    "paragraph",
                    "Fonts & Typography",
                    "UI font, editor prose, code font, sizes & rhythm",
                ),
                ("read", "Reading", "Preview defaults, TOC & file shelf"),
                ("edit", "Writing", "Focus, quiet chrome & editing habits"),
                ("folder", "Files & Keys", "Line endings, reset & shortcuts"),
            ]
        } else {
            [
                (
                    "appearance",
                    "外观与主题",
                    "明暗模式、8 套日夜双生主题与语言",
                ),
                (
                    "paragraph",
                    "字体与排版",
                    "界面字体、正文字体、代码字体、字号与行高",
                ),
                ("read", "阅读与预览", "打开默认模式、进度线、目录与书架"),
                ("edit", "写作体验", "落笔隐退、段落聚焦、打字机与缩进"),
                ("folder", "文件与快捷键", "换行符、恢复默认与常用快捷键"),
            ]
        };

        let active_tab = self.settings_tab.min(tabs.len() - 1);
        let (_, tab_title, tab_subtitle) = tabs[active_tab];

        // ── Left Navigation Rail ────────────────────────────────────────────
        let mut nav = div()
            .w(px(184.))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(base.rail))
            .border_r_1()
            .border_color(rgb(fp.edge))
            .px(px(10.))
            .py(px(14.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .px(px(8.))
                    .pb(px(12.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(rgb(base.ink))
                            .child(if en { "Settings" } else { "设置" }),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(Hsla {
                                a: 0.65,
                                ..rgb(base.muted).into()
                            })
                            .child(if cfg!(target_os = "macos") {
                                "⌘,"
                            } else {
                                "Ctrl+,"
                            }),
                    ),
            );

        for (idx, (ic, label, _)) in tabs.iter().enumerate() {
            let selected = idx == active_tab;
            let row_bg: Hsla = if selected {
                rgb(base.nav_selected_bg(true)).into()
            } else {
                transparent_black()
            };
            let hover_bg: Hsla = if selected {
                rgb(base.nav_selected_hover_bg(true)).into()
            } else {
                rgb(base.hover).into()
            };
            let active_bg: Hsla = rgb(base.pressed).into();
            nav = nav.child(
                Button::new(("settings-tab", idx))
                    .h(px(34.))
                    .w_full()
                    .px(px(10.))
                    .rounded(px(7.))
                    .justify_start()
                    .custom(
                        ButtonCustomVariant::new(cx)
                            .color(row_bg)
                            .foreground(rgb(if selected { base.ink } else { base.muted }).into())
                            .hover(hover_bg)
                            .active(active_bg),
                    )
                    .bg(row_bg)
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(9.))
                            .text_size(px(12.5))
                            .font_weight(FontWeight::NORMAL)
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(rgb(if selected {
                                        base.accent
                                    } else {
                                        base.muted
                                    }))
                                    .child(icon(ic).with_size(px(14.5))),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_ellipsis()
                                    .text_color(rgb(if selected { base.ink } else { base.muted }))
                                    .child(*label),
                            ),
                    )
                    .on_click(cx.listener(move |s, _, _, c| {
                        s.settings_tab = idx;
                        s.font_picker = None;
                        s.settings_scroll.set_offset(point(px(0.), px(0.)));
                        c.notify();
                    })),
            );
        }

        nav = nav.child(div().flex_1()).child(
            UiButton::new(
                "settings-reset-nav",
                if en {
                    "Reset defaults"
                } else {
                    "恢复默认设置"
                },
                base,
            )
            .tone(ButtonTone::Ghost)
            .scale(ButtonScale::Md)
            .icon("refresh")
            .full_width()
            .tooltip(if en {
                "Restore all preferences to recommended defaults"
            } else {
                "将全部设置恢复为推荐默认值"
            })
            .on_click(cx.listener(|s, _, w, c| s.reset_preferences(w, c))),
        );

        // ── Right Scrollable Content ────────────────────────────────────────
        let mut body = div()
            .id("settings-scroll-body")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.settings_scroll)
            .px(px(24.))
            .pt(px(8.))
            .pb(px(24.))
            .flex()
            .flex_col();

        match active_tab {
            0 => {
                // ── Tab 0: 外观与主题（明暗模式 × 8 套日夜双生配色主题）─────────
                body = body
                    .child(setting_row(
                        if en {
                            "Appearance mode"
                        } else {
                            "外观模式"
                        },
                        if en {
                            "Each theme family ships with a dedicated Light and Dark edition"
                        } else {
                            "每套配色主题均内置专属浅色与深色双生版本，随模式无缝切换"
                        },
                        fp,
                        UiSegmented::render(
                            "appearance-mode",
                            if en {
                                &[
                                    ("Light", AppearanceMode::Light),
                                    ("Dark", AppearanceMode::Dark),
                                    ("System", AppearanceMode::System),
                                ]
                            } else {
                                &[
                                    ("浅色", AppearanceMode::Light),
                                    ("深色", AppearanceMode::Dark),
                                    ("跟随系统", AppearanceMode::System),
                                ]
                            },
                            self.prefs.appearance,
                            fp,
                            |s, mode, w, c| s.set_appearance(mode, w, c),
                            window,
                            cx,
                        ),
                    ))
                    .child(section_heading(
                        if en {
                            if self.dark {
                                "Theme Palettes (Dark edition)"
                            } else {
                                "Theme Palettes (Light edition)"
                            }
                        } else if self.dark {
                            "配色主题（当前预览：深色版）"
                        } else {
                            "配色主题（当前预览：浅色版）"
                        },
                        fp,
                    ))
                    .child(self.theme_swatch_grid(en, cx))
                    .child(div().h(px(6.)))
                    .child(setting_row(
                        if en { "Language" } else { "界面语言" },
                        if en {
                            "Choose display language for menus and settings"
                        } else {
                            "选择界面与设置页的显示语言"
                        },
                        fp,
                        UiSegmented::render(
                            "ui-lang",
                            &[("简体中文", UiLanguage::ZhCn), ("English", UiLanguage::En)],
                            self.prefs.language,
                            fp,
                            |s, lang, _, c| s.set_language(lang, c),
                            window,
                            cx,
                        ),
                    ));
            }
            1 => {
                // ── Tab 1: 字体与排版（全部字体与排版统一归集）─────────────────
                let resolved_prose = resolve_prose_font(
                    self.prefs.prose_font,
                    &self.prefs.prose_font_family,
                    &self.prefs.code_font_family,
                    cx,
                );
                let resolved_code = resolve_code_font(&self.prefs.code_font_family, cx);
                let preview_lh = f32::from(self.prefs.line_height_x100) / 100.;
                body = body
                    .child(section_heading(
                        if en { "Interface" } else { "界面字体" },
                        fp,
                    ))
                    .child(self.font_trigger_row(
                        FontPickerTarget::Ui,
                        if en { "Interface font" } else { "界面字体" },
                        if en {
                            "Controls sidebar, titlebar, menus and dialogs independently of prose"
                        } else {
                            "控制侧边栏、顶栏、菜单与设置字体，与编辑区正文互不干扰"
                        },
                        fp,
                        en,
                        cx,
                    ))
                    .child(setting_row(
                        if en {
                            "Interface font size"
                        } else {
                            "系统界面字号"
                        },
                        if en {
                            "Scales menus, tabs, sidebar and TOC independently of prose"
                        } else {
                            "独立调整顶栏、侧边栏、目录与菜单字号，不影响正文排版"
                        },
                        fp,
                        UiSegmented::render(
                            "ui-scale",
                            if en {
                                &[("12px", 12u8), ("Default 13", 13u8), ("14px", 14u8)]
                            } else {
                                &[("紧凑 12", 12u8), ("默认 13", 13u8), ("舒适 14", 14u8)]
                            },
                            self.prefs.ui_scale,
                            fp,
                            |s, val, w, c| s.set_ui_scale(val, w, c),
                            window,
                            cx,
                        ),
                    ))
                    .child(section_heading(
                        if en {
                            "Editor & Code Fonts"
                        } else {
                            "编辑区与代码字体"
                        },
                        fp,
                    ))
                    .child(self.font_trigger_row(
                        FontPickerTarget::Prose,
                        if en {
                            "Editor prose font"
                        } else {
                            "编辑区正文字体"
                        },
                        if en {
                            "Applies to Preview and Writing; searchable across all installed fonts"
                        } else {
                            "同时作用于预览与写作正文，支持搜索选用本机任意中英文及多语言字体"
                        },
                        fp,
                        en,
                        cx,
                    ))
                    .child(self.font_trigger_row(
                        FontPickerTarget::Code,
                        if en {
                            "Code & monospace font"
                        } else {
                            "代码与源码字体"
                        },
                        if en {
                            "Used for code blocks, inline code and Markdown source mode"
                        } else {
                            "独立控制代码块、行内代码与源码编辑模式所使用的等宽字体"
                        },
                        fp,
                        en,
                        cx,
                    ))
                    .child(
                        div()
                            .my(px(10.))
                            .px(px(14.))
                            .py(px(12.))
                            .rounded(px(10.))
                            .bg(rgb(base.rail))
                            .border_1()
                            .border_color(Hsla {
                                a: 0.65,
                                ..rgb(fp.edge).into()
                            })
                            .flex()
                            .flex_col()
                            .gap(px(7.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_size(px(11.))
                                    .text_color(Hsla {
                                        a: 0.72,
                                        ..rgb(fp.muted).into()
                                    })
                                    .child(if en {
                                        "Live typography preview"
                                    } else {
                                        "实时排版预览"
                                    })
                                    .child(format!(
                                        "{} · {}px / {:.2}",
                                        resolved_prose, self.prose as u8, preview_lh
                                    )),
                            )
                            .child(
                                div()
                                    .font_family(resolved_prose)
                                    .text_size(px(self.prose.clamp(14., 20.)))
                                    .line_height(px(self.prose.clamp(14., 20.) * preview_lh))
                                    .text_color(rgb(fp.ink))
                                    .child(if en {
                                        "Effortless Markdown — clear hierarchy, calm rhythm, zero distraction."
                                    } else {
                                        "清朗纸面，落笔如水 · Effortless Markdown with calm rhythm."
                                    }),
                            )
                            .child(
                                div()
                                    .font_family(resolved_code)
                                    .text_size(px(f32::from(self.prefs.code_size).clamp(12., 16.)))
                                    .px(px(8.))
                                    .py(px(4.))
                                    .rounded(px(6.))
                                    .bg(rgb(fp.paper))
                                    .border_1()
                                    .border_color(Hsla {
                                        a: 0.55,
                                        ..rgb(fp.edge).into()
                                    })
                                    .text_color(rgb(fp.muted))
                                    .child(
                                        "fn markverse(clarity: f32) -> &'static str { \"graceful\" }",
                                    ),
                            ),
                    )
                    .child(section_heading(
                        if en {
                            "Size & Rhythm"
                        } else {
                            "字号与版式"
                        },
                        fp,
                    ))
                    .child(setting_row(
                        if en {
                            "Editor font size"
                        } else {
                            "编辑区正文字号"
                        },
                        if en {
                            "Range 14–24 px (default 16 px)"
                        } else {
                            "支持 14–24 px 精细调节（默认 16 px）"
                        },
                        fp,
                        UiStepper::new(
                            "smaller",
                            "larger",
                            format!("{} px", self.prose as u8),
                            "减小字号",
                            "增大字号",
                            self.prose > 14.,
                            self.prose < 24.,
                            fp,
                        )
                        .on_dec(cx.listener(|s, _, _, c| s.resize_prose(-1., c)))
                        .on_inc(cx.listener(|s, _, _, c| s.resize_prose(1., c))),
                    ))
                    .child(setting_row(
                        if en { "Line height" } else { "正文行高" },
                        if en {
                            "Controls vertical breathing room between wrapped lines"
                        } else {
                            "控制长段文字的垂直呼吸节奏"
                        },
                        fp,
                        UiSegmented::render(
                            "line-height",
                            if en {
                                &[("1.5", 150u16), ("Default 1.68", 168u16), ("1.85", 185u16)]
                            } else {
                                &[
                                    ("紧凑 1.5", 150u16),
                                    ("默认 1.68", 168u16),
                                    ("宽松 1.85", 185u16),
                                ]
                            },
                            self.prefs.line_height_x100,
                            fp,
                            |s, lh, _, c| s.set_line_height(lh, c),
                            window,
                            cx,
                        ),
                    ))
                    .child(setting_row(
                        if en {
                            "Code block font size"
                        } else {
                            "代码块字号"
                        },
                        if en {
                            "Independent monospace size for code cards (default 14 px)"
                        } else {
                            "独立控制代码块卡片中的等宽字号（默认 14 px）"
                        },
                        fp,
                        UiStepper::new(
                            "code-smaller",
                            "code-larger",
                            format!("{} px", self.prefs.code_size),
                            "减小代码字号",
                            "增大代码字号",
                            self.prefs.code_size > 12,
                            self.prefs.code_size < 18,
                            fp,
                        )
                        .on_dec(cx.listener(|s, _, _, c| s.resize_code(-1, c)))
                        .on_inc(cx.listener(|s, _, _, c| s.resize_code(1, c))),
                    ))
                    .child(setting_row(
                        if en {
                            "Reading column width"
                        } else {
                            "页面阅读栏宽"
                        },
                        if en {
                            "Maximum line measure for comfortable long-form reading"
                        } else {
                            "控制正文最大排版宽度，兼顾长文沉浸阅读与宽表格展示"
                        },
                        fp,
                        UiSegmented::render(
                            "col-width",
                            if en {
                                &[
                                    ("640", 640u16),
                                    ("Default 720", 720u16),
                                    ("840", 840u16),
                                    ("960", 960u16),
                                ]
                            } else {
                                &[
                                    ("紧凑 640", 640u16),
                                    ("默认 720", 720u16),
                                    ("宽松 840", 840u16),
                                    ("宽幅 960", 960u16),
                                ]
                            },
                            self.column as u16,
                            fp,
                            |s, w, _, c| s.set_column(f32::from(w), c),
                            window,
                            cx,
                        ),
                    ));
            }
            2 => {
                // ── Tab 2: 阅读与预览 ────────────────────────────────────────
                body = body
                    .child(setting_row(
                        if en {
                            "Open local files in Preview mode"
                        } else {
                            "打开本地文件默认进入只读预览"
                        },
                        if en {
                            "Prevents accidental edits when opening desktop .md files"
                        } else {
                            "双击或拖入桌面 Markdown 文档时默认保护防误改，随时一键切写作"
                        },
                        fp,
                        UiSwitch::new(
                            "pref-open-preview",
                            self.prefs.open_in_preview,
                            "默认只读预览",
                            fp,
                        )
                        .on_click(cx.listener(|s, _, _, c| s.toggle_open_in_preview(c))),
                    ))
                    .child(setting_row(
                        if en {
                            "Top reading progress line"
                        } else {
                            "预览顶部阅读进度线"
                        },
                        if en {
                            "Shows a whisper-thin 1.5 px accent line while scrolling long docs"
                        } else {
                            "阅读长文档滚动时，在画布顶边显示 1.5px 极细主题色进度线"
                        },
                        fp,
                        UiSwitch::new(
                            "pref-reading-ribbon",
                            self.prefs.reading_ribbon,
                            "阅读进度线",
                            fp,
                        )
                        .on_click(cx.listener(|s, _, _, c| s.toggle_reading_ribbon(c))),
                    ))
                    .child(setting_row(
                        if en {
                            "Auto-expand in-canvas TOC on wide windows"
                        } else {
                            "宽屏自动展开正文左侧目录"
                        },
                        if en {
                            "Automatically docks the borderless outline when canvas width ≥ 1120 px"
                        } else {
                            "窗口较宽且文档含标题时自动展开无边框目录，窄屏自动收起为悬浮标"
                        },
                        fp,
                        UiSwitch::new(
                            "pref-toc-auto",
                            self.prefs.toc_auto_open,
                            "宽屏自动展开目录",
                            fp,
                        )
                        .on_click(cx.listener(|s, _, _, c| s.toggle_toc_auto_open(c))),
                    ))
                    .child(setting_row(
                        if en {
                            "Hide .md extension in sidebar & tabs"
                        } else {
                            "侧边栏与标签隐藏 .md 后缀"
                        },
                        if en {
                            "Shows cleaner titles while keeping full paths in tooltips"
                        } else {
                            "呈现更清爽的文档标题，鼠标悬浮仍可查看完整路径与后缀"
                        },
                        fp,
                        UiSwitch::new("pref-hide-ext", self.prefs.hide_md_ext, "隐藏 .md 后缀", fp)
                            .on_click(cx.listener(|s, _, _, c| s.toggle_hide_md_ext(c))),
                    ))
                    .child(setting_row(
                        if en {
                            "Hide folders without Markdown files"
                        } else {
                            "隐藏不含 Markdown 的文件夹"
                        },
                        if en {
                            "Keeps the workspace shelf focused on readable notes"
                        } else {
                            "自动过滤纯配置或附件子目录，让文档书架保持纯净有序"
                        },
                        fp,
                        UiSwitch::new(
                            "pref-prune-dirs",
                            self.prefs.prune_empty_dirs,
                            "隐藏空文件夹",
                            fp,
                        )
                        .on_click(cx.listener(|s, _, w, c| s.toggle_prune_empty_dirs(w, c))),
                    ));
            }
            3 => {
                // ── Tab 3: 写作体验 ──────────────────────────────────────────
                body = body
                    .child(setting_row(
                        if en {
                            "Auto-quiet chrome while typing"
                        } else {
                            "落笔隐退顶部工具栏"
                        },
                        if en {
                            "Gently fades titlebar & footer while writing; restores on pointer move"
                        } else {
                            "连续输入时自动淡出顶栏与底栏，移动鼠标或停笔后轻柔恢复"
                        },
                        fp,
                        UiSwitch::new(
                            "pref-auto-quiet",
                            self.prefs.auto_quiet_chrome,
                            "落笔隐退",
                            fp,
                        )
                        .on_click(cx.listener(|s, _, _, c| s.toggle_auto_quiet_chrome(c))),
                    ))
                    .child(setting_row(
                        if en {
                            "Paragraph focus mode (F8)"
                        } else {
                            "段落专注模式（F8）"
                        },
                        if en {
                            "Keeps the active block crisp while softening surrounding paragraphs"
                        } else {
                            "仅突出当前正在书写的段落，柔和淡化上下文减少分心"
                        },
                        fp,
                        UiSwitch::new("pref-para-focus", self.paragraph_focus, "段落专注", fp)
                            .on_click(cx.listener(|s, _, _, c| s.toggle_paragraph_focus(c))),
                    ))
                    .child(setting_row(
                        if en {
                            "Typewriter scrolling (F9)"
                        } else {
                            "打字机居中模式（F9）"
                        },
                        if en {
                            "Keeps the editing caret comfortably centered vertically"
                        } else {
                            "输入时始终将当前光标行保持在视口黄金视觉中心"
                        },
                        fp,
                        UiSwitch::new("pref-typewriter", self.typewriter, "打字机模式", fp)
                            .on_click(cx.listener(|s, _, w, c| s.toggle_typewriter(w, c))),
                    ))
                    .child(setting_row(
                        if en {
                            "Auto-wrap paired Markdown symbols"
                        } else {
                            "选中文本自动成对包裹符号"
                        },
                        if en {
                            "Typing *, ~, = or ` wraps selected text cleanly in one undo step"
                        } else {
                            "选中文字后键入 *、~、= 或 ` 自动两端包裹，支持一键撤销"
                        },
                        fp,
                        UiSwitch::new("pref-auto-pairs", self.prefs.auto_pairs, "自动成对包裹", fp)
                            .on_click(cx.listener(|s, _, _, c| s.toggle_auto_pairs(c))),
                    ))
                    .child(setting_row(
                        if en {
                            "Code block Tab width"
                        } else {
                            "代码块 Tab 缩进宽度"
                        },
                        if en {
                            "Number of spaces inserted when pressing Tab inside code blocks"
                        } else {
                            "在代码块内按下 Tab 键时插入的空格数"
                        },
                        fp,
                        UiSegmented::render(
                            "tab-size",
                            if en {
                                &[("Default 2", 2u8), ("4 spaces", 4u8)]
                            } else {
                                &[("默认 2 空格", 2u8), ("4 空格", 4u8)]
                            },
                            self.prefs.tab_size,
                            fp,
                            |s, sz, _, c| s.set_tab_size(sz, c),
                            window,
                            cx,
                        ),
                    ));
            }
            _ => {
                // ── Tab 4: 文件与快捷键 ──────────────────────────────────────
                let mod_key = if cfg!(target_os = "macos") {
                    "⌘"
                } else {
                    "Ctrl+"
                };
                let shortcuts: [(&str, String); 12] = if en {
                    [
                        ("New document", format!("{mod_key}N")),
                        ("Open file", format!("{mod_key}O")),
                        ("Save document", format!("{mod_key}S")),
                        ("Close tab", format!("{mod_key}W")),
                        ("Command palette", format!("{mod_key}P")),
                        ("Toggle sidebar", format!("{mod_key}\\")),
                        ("Find & replace", format!("{mod_key}F")),
                        ("Settings", format!("{mod_key},")),
                        ("Markdown source", format!("{mod_key}Shift+M")),
                        ("Export HTML", format!("{mod_key}Shift+E")),
                        ("Paragraph focus", "F8".into()),
                        ("Typewriter mode", "F9".into()),
                    ]
                } else {
                    [
                        ("新建文档", format!("{mod_key}N")),
                        ("打开文件", format!("{mod_key}O")),
                        ("保存文档", format!("{mod_key}S")),
                        ("关闭标签", format!("{mod_key}W")),
                        ("命令面板", format!("{mod_key}P")),
                        ("展开 / 收起书架", format!("{mod_key}\\")),
                        ("查找与替换", format!("{mod_key}F")),
                        ("打开设置", format!("{mod_key},")),
                        ("切换源码模式", format!("{mod_key}Shift+M")),
                        ("导出 HTML", format!("{mod_key}Shift+E")),
                        ("段落专注模式", "F8".into()),
                        ("打字机模式", "F9".into()),
                    ]
                };

                let mut grid = div().flex().flex_wrap().gap(px(8.)).pt(px(6.));
                for (name, key) in shortcuts {
                    grid = grid.child(
                        div()
                            .w(px(252.))
                            .px(px(10.))
                            .py(px(7.))
                            .rounded(px(7.))
                            .bg(Hsla {
                                a: if fp.dark { 0.45 } else { 0.65 },
                                ..rgb(base.rail).into()
                            })
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(div().text_size(px(12.)).text_color(rgb(fp.ink)).child(name))
                            .child(UiKbd::new(key, fp).keycap()),
                    );
                }

                body = body
                    .child(setting_row(
                        if en {
                            "Default line ending on save"
                        } else {
                            "保存时换行符风格"
                        },
                        if en {
                            "Default preserves each file's existing line endings safely"
                        } else {
                            "默认保留原文件换行符，也可统一为 Unix (LF) 或 Windows (CRLF)"
                        },
                        fp,
                        UiSegmented::render(
                            "line-ending",
                            if en {
                                &[
                                    ("Default", LineEndingPref::Auto),
                                    ("LF", LineEndingPref::Lf),
                                    ("CRLF", LineEndingPref::Crlf),
                                ]
                            } else {
                                &[
                                    ("默认", LineEndingPref::Auto),
                                    ("LF", LineEndingPref::Lf),
                                    ("CRLF", LineEndingPref::Crlf),
                                ]
                            },
                            self.prefs.line_ending,
                            fp,
                            |s, le, _, c| s.set_line_ending(le, c),
                            window,
                            cx,
                        ),
                    ))
                    .child(section_heading(
                        if en {
                            "Keyboard Shortcuts"
                        } else {
                            "常用快捷键速查"
                        },
                        fp,
                    ))
                    .child(grid);
            }
        }

        // Right panel container (fixed header + scrollable body with native scrollbar)
        let right_col = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(fp.paper))
            .child(
                div()
                    .px(px(24.))
                    .pt(px(16.))
                    .pb(px(12.))
                    .border_b_1()
                    .border_color(Hsla {
                        a: 0.50,
                        ..rgb(fp.edge).into()
                    })
                    .flex()
                    .items_start()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(rgb(fp.ink))
                                    .child(tab_title),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(fp.muted))
                                    .child(tab_subtitle),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(UiKbd::new("Esc", fp).compact())
                            .child(
                                button("close-panel", "close", "关闭设置 (Esc)", fp, cx)
                                    .compact()
                                    .quiet()
                                    .on_click(cx.listener(|s, _, w, c| {
                                        s.font_picker = None;
                                        s.dismiss(w, c);
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(body)
                    .vertical_scrollbar(&self.settings_scroll),
            );

        let modal = div()
            .id("panel-body")
            .w(modal_w)
            .h(modal_h)
            .bg(rgb(fp.paper))
            .border_1()
            .border_color(rgb(fp.edge))
            .rounded(px(14.))
            .shadow_lg()
            .overflow_hidden()
            .flex()
            .opacity(progress)
            .relative()
            .top(px(shift))
            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
            .on_scroll(|_, _, c| c.stop_propagation())
            .child(nav)
            .child(right_col);

        // Optional floating UiSelectPopover rendered ABOVE the Settings modal so it is
        // never clipped by `settings-scroll-body` and never leaks scroll events.
        let select_overlay = self.font_picker.map(|target| {
            let anchor = self.font_picker_anchors[target.index()].get();
            let weak = cx.entity().downgrade();
            let entries: Vec<SelectEntry> = self
                .build_font_menu_rows(target, cx)
                .into_iter()
                .map(|row| match row {
                    FontMenuRow::Section(s) => SelectEntry::Section(s),
                    FontMenuRow::Hint(h) => SelectEntry::Hint(h),
                    FontMenuRow::Item(item) => {
                        let weak_item = weak.clone();
                        let action = item.action;
                        SelectEntry::Item {
                            label: item.label,
                            hint: item.hint,
                            preview_font: Some(item.preview_font),
                            selected: item.selected,
                            on_select: Rc::new(move |w, c| {
                                let _ = weak_item.update(c, |s, c| match &action {
                                    FontOptionAction::Ui(fam) => s.set_ui_font(fam.clone(), w, c),
                                    FontOptionAction::Prose(preset, fam) => {
                                        s.set_prose_font_family(*preset, fam.clone(), c)
                                    }
                                    FontOptionAction::Code(fam) => {
                                        s.set_code_font_family(fam.clone(), w, c)
                                    }
                                });
                            }),
                        }
                    }
                })
                .collect();
            let weak_dismiss = weak.clone();
            UiSelectPopover::new(
                "font-select-popover",
                anchor,
                fp,
                self.font_picker_scroll.clone(),
                self.font_picker_highlight,
                entries,
                if en {
                    "No matching fonts installed"
                } else {
                    "未找到匹配的已安装字体"
                },
                move |w, c| {
                    let _ = weak_dismiss.update(c, |s, c| {
                        s.font_picker = None;
                        w.focus(&s.panel_focus, c);
                        c.notify();
                    });
                },
            )
            .width(304.)
            .search(&self.font_search)
        });

        div()
            .id("panel-layer")
            .occlude()
            .track_focus(&self.panel_focus)
            .key_context("MarkVerseModal")
            .on_action(cx.listener(|s, _: &super::Dismiss, w, c| s.dismiss(w, c)))
            .on_key_down(cx.listener(|s, event: &KeyDownEvent, w, c| {
                if s.font_picker.is_none() {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "down" => {
                        s.step_font_picker(1, c);
                        c.stop_propagation();
                    }
                    "up" => {
                        s.step_font_picker(-1, c);
                        c.stop_propagation();
                    }
                    "enter" => {
                        s.confirm_highlighted_font(w, c);
                        c.stop_propagation();
                    }
                    "escape" => {
                        s.font_picker = None;
                        w.focus(&s.panel_focus, c);
                        c.notify();
                        c.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .absolute()
            .inset_0()
            .bg(Hsla {
                a: progress * if base.dark { 0.48 } else { 0.20 },
                ..rgb(0x000000).into()
            })
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, cx.listener(|s, _, w, c| s.dismiss(w, c)))
            .on_scroll(|_, _, c| c.stop_propagation())
            .child(modal)
            .children(select_overlay)
            .into_any_element()
    }

    fn theme_swatch_grid(&self, en: bool, cx: &mut Context<Self>) -> Div {
        let mut grid = div().flex().flex_wrap().gap(px(10.)).pb(px(6.));
        for (index, family) in THEME_FAMILIES.iter().enumerate() {
            let theme = family.resolve(self.dark);
            let selected = self.palette == index;
            let hovered = self.hovered_theme == Some(index);
            let label = if en { family.name_en } else { family.name };
            grid = grid.child(
                Button::new(("theme", index))
                    .h(px(74.))
                    .w(px(126.))
                    .p(px(0.))
                    .rounded(px(10.))
                    .overflow_hidden()
                    .accessibility_label(label)
                    .custom(
                        ButtonCustomVariant::new(cx)
                            .color(rgb(theme.paper).into())
                            .foreground(rgb(theme.ink).into())
                            .hover(rgb(theme.paper).into())
                            .active(rgb(theme.paper).into()),
                    )
                    .bg(rgb(theme.paper))
                    .border(px(if selected { 2. } else { 1. }))
                    .border_color(if selected {
                        rgb(theme.accent)
                    } else if hovered {
                        rgb(theme.muted)
                    } else {
                        rgb(theme.edge)
                    })
                    .when(selected, |b| b.shadow_xs())
                    .on_hover(cx.listener(move |s, is_hovered: &bool, _, c| {
                        s.hovered_theme = if *is_hovered { Some(index) } else { None };
                        c.notify();
                    }))
                    .on_click(cx.listener(move |s, _, w, c| s.set_palette(index, w, c)))
                    .child(
                        // Miniature workbench preview: sidebar rail on left + paper canvas on right
                        div()
                            .size_full()
                            .flex()
                            .child(
                                div()
                                    .w(px(28.))
                                    .h_full()
                                    .bg(rgb(theme.rail))
                                    .border_r_1()
                                    .border_color(rgb(theme.edge))
                                    .px(px(6.))
                                    .py(px(10.))
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .h(px(3.))
                                            .w(px(14.))
                                            .rounded_full()
                                            .bg(rgb(theme.accent)),
                                    )
                                    .child(div().h(px(2.5)).w(px(12.)).rounded_full().bg(Hsla {
                                        a: 0.35,
                                        ..rgb(theme.muted).into()
                                    }))
                                    .child(div().h(px(2.5)).w(px(10.)).rounded_full().bg(Hsla {
                                        a: 0.25,
                                        ..rgb(theme.muted).into()
                                    })),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .h_full()
                                    .px(px(9.))
                                    .py(px(8.))
                                    .flex()
                                    .flex_col()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::NORMAL)
                                                    .text_color(rgb(theme.ink))
                                                    .child(label),
                                            )
                                            .when(selected, |d| {
                                                d.child(
                                                    div()
                                                        .text_color(rgb(theme.accent))
                                                        .child(icon("check").with_size(px(13.))),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(4.))
                                            .child(div().h(px(3.)).w(px(46.)).rounded_full().bg(
                                                Hsla {
                                                    a: 0.55,
                                                    ..rgb(theme.ink).into()
                                                },
                                            ))
                                            .child(div().h(px(2.5)).w(px(68.)).rounded_full().bg(
                                                Hsla {
                                                    a: 0.28,
                                                    ..rgb(theme.muted).into()
                                                },
                                            )),
                                    ),
                            ),
                    ),
            );
        }
        grid
    }
}
