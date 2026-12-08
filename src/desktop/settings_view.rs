use super::assets::{icon, language_flag_asset};
use super::theme::{
    Palette, all_theme_families, curated_code_fonts, curated_prose_fonts, curated_ui_fonts,
    default_mono_font, default_prose_font, default_serif_font, default_ui_font, installed_fonts,
    resolve_code_font, resolve_prose_font, resolve_ui_font,
};
use super::ui::{
    ButtonScale, ButtonTone, FeedbackTone, SelectEntry, SelectLeading, UiButton, UiInlineNotice,
    UiKbd, UiSegmented, UiSelectPopover, UiSelectTrigger, UiStepper, UiSwitch, UiTextArea,
    UiTextField,
};
use super::views::button;
use super::workbench::{FontPickerTarget, Panel, UpdateDownloadState, Workbench};
use crate::ai::{AI_PRESETS, AiProtocol, ai_preset};
use crate::media::{S3_PRESETS, preview_local_markdown_path, s3_preset};
use crate::preferences::{
    AiProviderPresetId, AppearanceMode, CloseBehavior, ExternalChangePolicy, ImageNamingRule,
    ImageStorageMode, LineEndingPref, LocalImageLayout, ProseFont, S3PresetId, StartupBehavior,
    UiLanguage,
};
use crate::updater::{CURRENT_VERSION, SemVer, UpdateSource, find_latest_update, format_bytes};
use gpui_kit::{
    component::{
        ActiveTheme, Disableable, Sizable,
        button::{Button, ButtonVariants},
        collapsible::Collapsible,
        group_box::{GroupBox, GroupBoxVariants},
        progress::Progress,
        scroll::ScrollableElement,
        spinner::Spinner,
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
    S3Preset(S3PresetId),
    AiProvider(AiProviderPresetId),
    AiPrimaryModel(String),
    AiFastModel(String),
    Language(UiLanguage),
}

struct FontOptionItem {
    label: SharedString,
    hint: Option<SharedString>,
    preview_font: Option<SharedString>,
    selected: bool,
    action: FontOptionAction,
}

enum FontMenuRow {
    Section(SharedString),
    Item(FontOptionItem),
    Hint(SharedString),
}

fn language_leading(lang: UiLanguage) -> SelectLeading {
    match language_flag_asset(lang) {
        Some(path) => SelectLeading::Image(path.into()),
        None => SelectLeading::Glyph("繁".into()),
    }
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

/// GPUI Kit [`GroupBox`] configured for Settings sections (outlined card with
/// compact internal padding so [`setting_row`] dividers align cleanly).
fn setting_group(id: impl Into<ElementId>, title: Option<SharedString>) -> GroupBox {
    let mut content = StyleRefinement::default();
    content.padding.left = Some(px(14.).into());
    content.padding.right = Some(px(14.).into());
    content.padding.top = Some(px(2.).into());
    content.padding.bottom = Some(px(2.).into());
    content.gap.width = Some(px(0.).into());
    content.gap.height = Some(px(0.).into());

    let mut title_style = StyleRefinement::default();
    title_style.text.font_size = Some(px(11.5).into());

    let mut gb = GroupBox::new()
        .id(id)
        .outline()
        .mt(px(10.))
        .gap(px(6.))
        .title_style(title_style)
        .content_style(content);
    if let Some(title) = title {
        gb = gb.title(title);
    }
    gb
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
        let t = crate::i18n::t(self.prefs.language);
        let raw_query = self.font_search.read(cx).value().trim().to_owned();
        let query = raw_query.to_lowercase();
        let matches_query = |label: &str, hint: &str| -> bool {
            query.is_empty()
                || label.to_lowercase().contains(&query)
                || hint.to_lowercase().contains(&query)
        };

        // Non-font Settings dropdowns share the same crisp anchored searchable popover!
        match target {
            FontPickerTarget::Language => {
                let mut rows = Vec::new();
                let committed = self.committed_language();
                for lang in UiLanguage::ALL {
                    let lbl = lang.native_name();
                    let hint = lang.as_str();
                    if matches_query(lbl, hint) {
                        rows.push(FontMenuRow::Item(FontOptionItem {
                            label: lbl.into(),
                            hint: Some(hint.into()),
                            preview_font: None,
                            selected: committed == lang,
                            action: FontOptionAction::Language(lang),
                        }));
                    }
                }
                return rows;
            }
            FontPickerTarget::S3Preset => {
                let mut rows = Vec::new();
                for preset in S3_PRESETS {
                    let lbl = t.s3_preset_label(preset.id);
                    let hint = preset.default_region;
                    if matches_query(lbl, hint) {
                        rows.push(FontMenuRow::Item(FontOptionItem {
                            label: lbl.into(),
                            hint: Some(hint.into()),
                            preview_font: None,
                            selected: self.prefs.media.s3.preset == preset.id,
                            action: FontOptionAction::S3Preset(preset.id),
                        }));
                    }
                }
                return rows;
            }
            FontPickerTarget::AiProvider => {
                let mut rows = Vec::new();
                let proto_label = |p: AiProtocol| match p {
                    AiProtocol::OpenAiCompat => "OpenAI SSE",
                    AiProtocol::Anthropic => "Anthropic",
                    AiProtocol::Gemini => "Gemini",
                };
                let cloud: Vec<_> = AI_PRESETS
                    .iter()
                    .filter(|p| p.requires_api_key)
                    .filter(|p| {
                        let lbl = t.ai_preset_label(p.id);
                        matches_query(lbl, proto_label(p.protocol))
                    })
                    .collect();
                if !cloud.is_empty() {
                    rows.push(FontMenuRow::Section(t.set_ai_cloud_providers.into()));
                    for preset in cloud {
                        let lbl = t.ai_preset_label(preset.id);
                        rows.push(FontMenuRow::Item(FontOptionItem {
                            label: lbl.into(),
                            hint: Some(proto_label(preset.protocol).into()),
                            preview_font: None,
                            selected: self.prefs.ai.preset == preset.id,
                            action: FontOptionAction::AiProvider(preset.id),
                        }));
                    }
                }
                let local: Vec<_> = AI_PRESETS
                    .iter()
                    .filter(|p| !p.requires_api_key)
                    .filter(|p| {
                        let lbl = t.ai_preset_label(p.id);
                        matches_query(lbl, proto_label(p.protocol))
                    })
                    .collect();
                if !local.is_empty() {
                    rows.push(FontMenuRow::Section(t.set_ai_local_custom.into()));
                    for preset in local {
                        let lbl = t.ai_preset_label(preset.id);
                        rows.push(FontMenuRow::Item(FontOptionItem {
                            label: lbl.into(),
                            hint: Some(proto_label(preset.protocol).into()),
                            preview_font: None,
                            selected: self.prefs.ai.preset == preset.id,
                            action: FontOptionAction::AiProvider(preset.id),
                        }));
                    }
                }
                return rows;
            }
            FontPickerTarget::AiPrimaryModel | FontPickerTarget::AiFastModel => {
                let is_fast = target == FontPickerTarget::AiFastModel;
                let preset = ai_preset(self.prefs.ai.preset);
                let current = if is_fast {
                    self.prefs.ai.fast_model.trim()
                } else if self.prefs.ai.model.trim().is_empty() {
                    preset.default_model
                } else {
                    self.prefs.ai.model.trim()
                };
                let mut rows = Vec::new();
                if is_fast {
                    let lbl = t.set_ai_same_as_primary;
                    if matches_query(lbl, "") {
                        rows.push(FontMenuRow::Item(FontOptionItem {
                            label: lbl.into(),
                            hint: None,
                            preview_font: None,
                            selected: current.is_empty(),
                            action: FontOptionAction::AiFastModel(String::new()),
                        }));
                    }
                }

                let has_fetched = !self.ai_models_fetched.is_empty();
                let source: Vec<String> = if has_fetched {
                    self.ai_models_fetched.clone()
                } else {
                    preset
                        .suggested_models
                        .iter()
                        .map(|&s| s.to_owned())
                        .collect()
                };
                let exact_match = !raw_query.is_empty()
                    && source.iter().any(|m| m.eq_ignore_ascii_case(&raw_query));
                if !raw_query.is_empty() && !exact_match {
                    let custom_lbl = t.set_use_custom_model(&raw_query);
                    rows.push(FontMenuRow::Item(FontOptionItem {
                        label: custom_lbl.into(),
                        hint: Some(t.custom_badge.into()),
                        preview_font: None,
                        selected: false,
                        action: if is_fast {
                            FontOptionAction::AiFastModel(raw_query.clone())
                        } else {
                            FontOptionAction::AiPrimaryModel(raw_query.clone())
                        },
                    }));
                }

                let filtered: Vec<String> = source
                    .into_iter()
                    .filter(|m| matches_query(m, ""))
                    .collect();
                if !filtered.is_empty() {
                    rows.push(FontMenuRow::Section(
                        if has_fetched {
                            t.set_fetched_models_section(filtered.len())
                        } else {
                            t.set_ai_recommended_models.into()
                        }
                        .into(),
                    ));
                    let cap = if query.is_empty() { 80 } else { 120 };
                    let total = filtered.len();
                    for m in filtered.into_iter().take(cap) {
                        let is_def = m == preset.default_model;
                        rows.push(FontMenuRow::Item(FontOptionItem {
                            label: m.clone().into(),
                            hint: if is_def {
                                Some(t.default_badge.into())
                            } else {
                                None
                            },
                            preview_font: None,
                            selected: current == m,
                            action: if is_fast {
                                FontOptionAction::AiFastModel(m)
                            } else {
                                FontOptionAction::AiPrimaryModel(m)
                            },
                        }));
                    }
                    if total > cap {
                        rows.push(FontMenuRow::Hint(t.set_filter_models_hint(total).into()));
                    }
                }
                return rows;
            }
            _ => {}
        }

        let all_installed = installed_fonts(cx);
        let curated: Vec<&'static str> = match target {
            FontPickerTarget::Ui => curated_ui_fonts(cx),
            FontPickerTarget::Prose => curated_prose_fonts(cx),
            FontPickerTarget::Code => curated_code_fonts(cx),
            _ => Vec::new(),
        };

        let mut rows = Vec::new();

        // 1. Optimal built-in presets ("默认" first!)
        match target {
            FontPickerTarget::Ui => {
                let def = default_ui_font(cx);
                let lbl = t.default_badge;
                if matches_query(lbl, def.as_ref()) {
                    rows.push(FontMenuRow::Item(FontOptionItem {
                        label: lbl.into(),
                        hint: Some(def.clone()),
                        preview_font: Some(def),
                        selected: self.prefs.ui_font.is_empty(),
                        action: FontOptionAction::Ui(String::new()),
                    }));
                }
            }
            FontPickerTarget::Prose => {
                let presets: [(ProseFont, &str, SharedString); 3] = [
                    (ProseFont::System, t.default_badge, default_prose_font(cx)),
                    (
                        ProseFont::Serif,
                        t.set_font_editorial_serif,
                        default_serif_font(cx),
                    ),
                    (
                        ProseFont::Mono,
                        t.set_font_mono,
                        resolve_code_font(&self.prefs.code_font_family, cx),
                    ),
                ];
                for (preset, lbl, fam) in presets {
                    if matches_query(lbl, fam.as_ref()) {
                        rows.push(FontMenuRow::Item(FontOptionItem {
                            label: lbl.into(),
                            hint: Some(fam.clone()),
                            preview_font: Some(fam),
                            selected: self.prefs.prose_font_family.is_empty()
                                && self.prefs.prose_font == preset,
                            action: FontOptionAction::Prose(preset, String::new()),
                        }));
                    }
                }
            }
            FontPickerTarget::Code => {
                let def = default_mono_font(cx);
                let lbl = t.default_badge;
                if matches_query(lbl, def.as_ref()) {
                    rows.push(FontMenuRow::Item(FontOptionItem {
                        label: lbl.into(),
                        hint: Some(def.clone()),
                        preview_font: Some(def),
                        selected: self.prefs.code_font_family.is_empty(),
                        action: FontOptionAction::Code(String::new()),
                    }));
                }
            }
            _ => {}
        }

        let make_action = |name: String| match target {
            FontPickerTarget::Ui => FontOptionAction::Ui(name),
            FontPickerTarget::Prose => FontOptionAction::Prose(ProseFont::System, name),
            _ => FontOptionAction::Code(name),
        };
        let is_selected = |name: &str| match target {
            FontPickerTarget::Ui => self.prefs.ui_font == name,
            FontPickerTarget::Prose => self.prefs.prose_font_family == name,
            FontPickerTarget::Code => self.prefs.code_font_family == name,
            _ => false,
        };

        // 2. Curated recommended installed fonts
        let matched_curated: Vec<&str> = curated
            .iter()
            .copied()
            .filter(|name| query.is_empty() || name.to_lowercase().contains(&query))
            .collect();
        if !matched_curated.is_empty() {
            rows.push(FontMenuRow::Section(t.set_font_recommended.into()));
            for name in matched_curated {
                let owned = name.to_owned();
                rows.push(FontMenuRow::Item(FontOptionItem {
                    label: owned.clone().into(),
                    hint: None,
                    preview_font: Some(owned.clone().into()),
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
                t.set_all_system_fonts(all_installed.len()).into(),
            ));
            for name in remaining.into_iter().take(cap) {
                rows.push(FontMenuRow::Item(FontOptionItem {
                    label: name.clone().into(),
                    hint: None,
                    preview_font: Some(name.clone().into()),
                    selected: is_selected(name),
                    action: make_action(name.clone()),
                }));
            }
            if total_remaining > cap {
                rows.push(FontMenuRow::Hint(
                    t.set_filter_fonts_hint(all_installed.len()).into(),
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

    pub(super) fn highlighted_language_option(&self, cx: &App) -> Option<UiLanguage> {
        self.build_font_menu_rows(FontPickerTarget::Language, cx)
            .into_iter()
            .filter_map(|r| match r {
                FontMenuRow::Item(FontOptionItem {
                    action: FontOptionAction::Language(lang),
                    ..
                }) => Some(lang),
                _ => None,
            })
            .nth(self.font_picker_highlight)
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
                FontOptionAction::S3Preset(preset) => self.apply_s3_preset(preset, w, c),
                FontOptionAction::AiProvider(preset) => self.select_ai_preset(preset, w, c),
                FontOptionAction::AiPrimaryModel(m) => self.apply_ai_model_name(m, false, c),
                FontOptionAction::AiFastModel(m) => self.apply_ai_model_name(m, true, c),
                FontOptionAction::Language(lang) => {
                    self.font_picker = None;
                    self.set_language(lang, w, c);
                }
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
        cx: &mut Context<Self>,
    ) -> Div {
        let t = crate::i18n::t(self.prefs.language);
        let open = self.font_picker == Some(target);
        let (trigger_id, label, preview): (&'static str, String, SharedString) = match target {
            FontPickerTarget::Ui => {
                let resolved = resolve_ui_font(&self.prefs.ui_font, cx);
                let label = if self.prefs.ui_font.is_empty() {
                    t.set_font_default_resolved(resolved.as_ref())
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
                        ProseFont::System => t.set_font_default_resolved(resolved.as_ref()),
                        ProseFont::Serif => t.set_font_serif_resolved(resolved.as_ref()),
                        ProseFont::Mono => t.set_font_mono_resolved(resolved.as_ref()),
                    }
                };
                ("font-picker-prose", label, resolved)
            }
            _ => {
                let resolved = resolve_code_font(&self.prefs.code_font_family, cx);
                let label = if self.prefs.code_font_family.is_empty() {
                    t.set_font_default_resolved(resolved.as_ref())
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
        let t = crate::i18n::t(self.prefs.language);
        let viewport = window.viewport_size();
        let modal_w = (viewport.width - px(56.)).min(px(780.)).max(px(620.));
        let modal_h = (viewport.height - px(64.)).min(px(560.)).max(px(420.));
        let shift = if cx.reduce_motion() {
            0.
        } else {
            (1. - progress) * if interactive { -5. } else { -2. }
        };

        let tabs: [(&str, &str, &str); 7] = [
            ("settings", t.set_tab_general, t.set_tab_general_sub),
            ("appearance", t.set_tab_appearance, t.set_tab_appearance_sub),
            ("edit", t.set_tab_editor, t.set_tab_editor_sub),
            ("image", t.set_tab_media, t.set_tab_media_sub),
            ("sparkles", t.set_tab_ai, t.set_tab_ai_sub),
            ("code", t.set_tab_shortcuts, t.set_tab_shortcuts_sub),
            ("refresh", t.set_tab_updates, t.set_tab_updates_sub),
        ];

        let active_tab = self.settings_tab.min(tabs.len() - 1);
        let (_, tab_title, tab_subtitle) = tabs[active_tab];

        // ── Left Navigation Rail ────────────────────────────────────────────
        let mut nav = div()
            .w(px(184.))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(base.rail))
            .rounded_tl(px(13.))
            .rounded_bl(px(13.))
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
                            .child(t.settings),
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
            nav = nav.child(
                Button::new(("settings-tab", idx))
                    .ghost()
                    .h(px(34.))
                    .w_full()
                    .px(px(10.))
                    .rounded(px(7.))
                    .justify_start()
                    .bg(row_bg)
                    .text_color(rgb(if selected { base.ink } else { base.muted }))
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
                    .on_click(cx.listener(move |s, _, w, c| {
                        s.settings_tab = idx;
                        s.font_picker = None;
                        s.revert_language_preview(w, c);
                        s.recording_shortcut = None;
                        s.shortcut_conflict = None;
                        s.settings_scroll.set_offset(point(px(0.), px(0.)));
                        if idx == 6
                            && s.update.fetched_source.is_none()
                            && !s.update.checking
                            && !s.ephemeral
                        {
                            s.check_for_updates(c);
                        }
                        c.notify();
                    })),
            );
        }

        nav = nav.child(div().flex_1()).child(
            UiButton::new("settings-reset-nav", t.set_reset_defaults, base)
                .tone(ButtonTone::Ghost)
                .scale(ButtonScale::Md)
                .icon("refresh")
                .full_width()
                .tooltip(t.set_reset_tooltip)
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
                // ── Tab 0: 通用（语言、启动与窗口、自动保存与文件、数据目录）─────
                let lang_trigger = UiSelectTrigger::new(
                    "ui-lang-select",
                    self.prefs.language.native_name(),
                    self.font_picker == Some(FontPickerTarget::Language),
                    self.font_picker_anchors[FontPickerTarget::Language.index()].clone(),
                    fp,
                )
                .leading(language_leading(self.prefs.language))
                .width(184.)
                .on_click(cx.listener(|s, _, w, c| {
                    s.toggle_font_picker(FontPickerTarget::Language, w, c);
                }));
                body = body
                    .child(
                        setting_group("set-grp-general-lang", None).child(
                            setting_row(t.set_language, t.set_language_desc, fp, lang_trigger)
                                .border_b_0(),
                        ),
                    )
                    .child(
                        setting_group(
                            "set-grp-startup-window",
                            Some(t.set_sec_startup_window.into()),
                        )
                        .child(setting_row(
                            t.set_startup_behavior,
                            t.set_startup_behavior_desc,
                            fp,
                            UiSegmented::render(
                                "startup-behavior",
                                &[
                                    (t.set_startup_restore, StartupBehavior::RestoreSession),
                                    (t.set_startup_blank, StartupBehavior::BlankPage),
                                ],
                                self.prefs.startup_behavior,
                                fp,
                                |s, b, _, c| s.set_startup_behavior(b, c),
                                window,
                                cx,
                            ),
                        ))
                        .child(
                            setting_row(
                                t.set_close_behavior,
                                t.set_close_behavior_desc,
                                fp,
                                UiSegmented::render(
                                    "close-behavior",
                                    &[
                                        (t.set_close_quit, CloseBehavior::Quit),
                                        (t.set_close_minimize, CloseBehavior::Minimize),
                                    ],
                                    self.prefs.close_behavior,
                                    fp,
                                    |s, b, _, c| s.set_close_behavior(b, c),
                                    window,
                                    cx,
                                ),
                            )
                            .border_b_0(),
                        ),
                    )
                    .child(
                        setting_group("set-grp-saving-files", Some(t.set_sec_saving_files.into()))
                            .child(setting_row(
                                t.set_autosave,
                                t.set_autosave_desc,
                                fp,
                                UiSwitch::new(
                                    "pref-autosave",
                                    self.prefs.autosave,
                                    t.set_autosave,
                                    fp,
                                )
                                .on_click(cx.listener(
                                    |s, _, _, c| {
                                        let next = !s.prefs.autosave;
                                        s.set_autosave(next, c);
                                    },
                                )),
                            ))
                            .child(setting_row(
                                t.set_autosave_blur,
                                t.set_autosave_blur_desc,
                                fp,
                                UiSwitch::new(
                                    "pref-autosave-blur",
                                    self.prefs.autosave_on_blur,
                                    t.set_autosave_blur,
                                    fp,
                                )
                                .on_click(cx.listener(
                                    |s, _, _, c| {
                                        let next = !s.prefs.autosave_on_blur;
                                        s.set_autosave_on_blur(next, c);
                                    },
                                )),
                            ))
                            .child(setting_row(
                                t.set_ext_change,
                                t.set_ext_change_desc,
                                fp,
                                UiSegmented::render(
                                    "ext-change-policy",
                                    &[
                                        (t.set_ext_prompt, ExternalChangePolicy::Prompt),
                                        (t.set_ext_auto_reload, ExternalChangePolicy::AutoReload),
                                    ],
                                    self.prefs.external_change_policy,
                                    fp,
                                    |s, pol, _, c| s.set_external_change_policy(pol, c),
                                    window,
                                    cx,
                                ),
                            ))
                            .child(
                                setting_row(
                                    t.set_line_ending,
                                    t.set_line_ending_desc,
                                    fp,
                                    UiSegmented::render(
                                        "line-ending",
                                        &[
                                            (t.set_le_auto, LineEndingPref::Auto),
                                            ("LF", LineEndingPref::Lf),
                                            ("CRLF", LineEndingPref::Crlf),
                                        ],
                                        self.prefs.line_ending,
                                        fp,
                                        |s, le, _, c| s.set_line_ending(le, c),
                                        window,
                                        cx,
                                    ),
                                )
                                .border_b_0(),
                            ),
                    )
                    .child(
                        setting_group("set-grp-data-dirs", Some(t.set_sec_data_dirs.into())).child(
                            setting_row(
                                t.set_open_config_dir,
                                t.set_open_config_dir_desc,
                                fp,
                                UiButton::new("settings-open-config-dir", t.set_open_dir_btn, fp)
                                    .scale(ButtonScale::Sm)
                                    .tone(ButtonTone::Secondary)
                                    .icon("folder")
                                    .on_click(cx.listener(|s, _, _, c| s.open_config_directory(c))),
                            )
                            .border_b_0(),
                        ),
                    );
            }
            1 => {
                // ── Tab 1: 外观（明暗模式 × 16 套主题画廊 + 界面字体/缩放）────────
                body = body
                    .child(setting_row(
                        t.set_appearance_mode,
                        t.set_appearance_mode_desc,
                        fp,
                        UiSegmented::render(
                            "appearance-mode",
                            &[
                                (t.set_mode_light, AppearanceMode::Light),
                                (t.set_mode_dark, AppearanceMode::Dark),
                                (t.set_mode_system, AppearanceMode::System),
                            ],
                            self.prefs.appearance,
                            fp,
                            |s, mode, w, c| s.set_appearance(mode, w, c),
                            window,
                            cx,
                        ),
                    ))
                    .child(
                        setting_group(
                            "set-grp-palette",
                            Some(
                                if self.dark {
                                    t.set_palette_dark
                                } else {
                                    t.set_palette_light
                                }
                                .into(),
                            ),
                        )
                        .child(div().py(px(10.)).child(self.theme_swatch_grid(cx)))
                        .child(
                            setting_row(
                                t.set_custom_themes,
                                t.set_custom_themes_desc,
                                fp,
                                UiButton::new(
                                    "settings-open-themes-dir",
                                    t.set_open_themes_dir,
                                    fp,
                                )
                                .scale(ButtonScale::Sm)
                                .tone(ButtonTone::Secondary)
                                .icon("folder")
                                .on_click(cx.listener(|s, _, _, c| s.open_custom_themes_folder(c))),
                            )
                            .border_b_0(),
                        ),
                    )
                    .child(
                        setting_group("set-grp-interface", Some(t.set_sec_interface.into()))
                            .child(self.font_trigger_row(
                                FontPickerTarget::Ui,
                                t.set_ui_font,
                                t.set_ui_font_desc,
                                fp,
                                cx,
                            ))
                            .child(setting_row(
                                t.set_ui_scale,
                                t.set_ui_scale_desc,
                                fp,
                                UiSegmented::render(
                                    "ui-scale",
                                    &[
                                        (t.set_scale_compact, 12u8),
                                        (t.set_scale_default, 13u8),
                                        (t.set_scale_comfortable, 14u8),
                                    ],
                                    self.prefs.ui_scale,
                                    fp,
                                    |s, val, w, c| s.set_ui_scale(val, w, c),
                                    window,
                                    cx,
                                ),
                            ))
                            .child(
                                setting_row(
                                    t.set_auto_quiet,
                                    t.set_auto_quiet_desc,
                                    fp,
                                    UiSwitch::new(
                                        "pref-auto-quiet",
                                        self.prefs.auto_quiet_chrome,
                                        t.set_auto_quiet,
                                        fp,
                                    )
                                    .on_click(
                                        cx.listener(|s, _, _, c| s.toggle_auto_quiet_chrome(c)),
                                    ),
                                )
                                .border_b_0(),
                            ),
                    );
            }
            2 => {
                // ── Tab 2: 编辑器（多标签页、字体排版、写作辅助与阅读侧栏）────────
                let resolved_prose = resolve_prose_font(
                    self.prefs.prose_font,
                    &self.prefs.prose_font_family,
                    &self.prefs.code_font_family,
                    cx,
                );
                let resolved_code = resolve_code_font(&self.prefs.code_font_family, cx);
                let preview_lh = f32::from(self.prefs.line_height_x100) / 100.;
                let mut preview_content = StyleRefinement::default();
                preview_content.padding.left = Some(px(14.).into());
                preview_content.padding.right = Some(px(14.).into());
                preview_content.padding.top = Some(px(12.).into());
                preview_content.padding.bottom = Some(px(12.).into());
                preview_content.gap.height = Some(px(7.).into());
                body = body
                    .child(
                        setting_group(
                            "set-grp-editor-tabs",
                            Some(t.set_sec_editor_tabs.into()),
                        )
                        .child(setting_row(
                            t.set_multi_tab,
                            t.set_multi_tab_desc,
                            fp,
                            UiSwitch::new(
                                "pref-multi-tab",
                                self.prefs.multi_tab,
                                t.set_multi_tab,
                                fp,
                            )
                            .on_click(cx.listener(|s, _, _, c| {
                                let next = !s.prefs.multi_tab;
                                s.set_multi_tab(next, c);
                            })),
                        ))
                        .child(
                            setting_row(
                                t.set_open_preview,
                                t.set_open_preview_desc,
                                fp,
                                UiSwitch::new(
                                    "pref-open-preview",
                                    self.prefs.open_in_preview,
                                    t.set_open_preview,
                                    fp,
                                )
                                .on_click(cx.listener(|s, _, _, c| s.toggle_open_in_preview(c))),
                            )
                            .border_b_0(),
                        ),
                    )
                    .child(
                        setting_group("set-grp-doc-fonts", Some(t.set_sec_doc_fonts.into()))
                            .child(self.font_trigger_row(
                                FontPickerTarget::Prose,
                                t.set_prose_font,
                                t.set_prose_font_desc,
                                fp,
                                cx,
                            ))
                            .child(
                                self.font_trigger_row(
                                    FontPickerTarget::Code,
                                    t.set_code_font,
                                    t.set_code_font_desc,
                                    fp,
                                    cx,
                                )
                                .border_b_0(),
                            ),
                    )
                    .child(
                        GroupBox::new()
                            .id("set-font-preview")
                            .fill()
                            .my(px(10.))
                            .content_style(preview_content)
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
                                    .child(t.set_preview_label)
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
                                    .child(t.set_preview_sample),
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
                    .child(
                        setting_group("set-grp-size-rhythm", Some(t.set_sec_size_rhythm.into()))
                            .child(setting_row(
                                t.set_prose_size,
                                t.set_prose_size_desc,
                                fp,
                                UiStepper::new(
                                    "smaller",
                                    "larger",
                                    format!("{} px", self.prose as u8),
                                    t.set_dec_font_size,
                                    t.set_inc_font_size,
                                    self.prose > 14.,
                                    self.prose < 24.,
                                    fp,
                                )
                                .on_dec(cx.listener(|s, _, _, c| s.resize_prose(-1., c)))
                                .on_inc(cx.listener(|s, _, _, c| s.resize_prose(1., c))),
                            ))
                            .child(setting_row(
                                t.set_line_height,
                                t.set_line_height_desc,
                                fp,
                                UiSegmented::render(
                                    "line-height",
                                    &[
                                        (t.set_lh_compact, 150u16),
                                        (t.set_lh_comfortable, 168u16),
                                        (t.set_lh_relaxed, 185u16),
                                    ],
                                    self.prefs.line_height_x100,
                                    fp,
                                    |s, lh, _, c| s.set_line_height(lh, c),
                                    window,
                                    cx,
                                ),
                            ))
                            .child(setting_row(
                                t.set_code_size,
                                t.set_code_size_desc,
                                fp,
                                UiStepper::new(
                                    "code-smaller",
                                    "code-larger",
                                    format!("{} px", self.prefs.code_size),
                                    t.set_dec_code_size,
                                    t.set_inc_code_size,
                                    self.prefs.code_size > 12,
                                    self.prefs.code_size < 18,
                                    fp,
                                )
                                .on_dec(cx.listener(|s, _, _, c| s.resize_code(-1, c)))
                                .on_inc(cx.listener(|s, _, _, c| s.resize_code(1, c))),
                            ))
                            .child(
                                setting_row(
                                    t.set_column_width,
                                    t.set_column_width_desc,
                                    fp,
                                    UiSegmented::render(
                                        "col-width",
                                        &[
                                            (t.set_col_narrow, 640u16),
                                            (t.set_col_standard, 720u16),
                                            (t.set_col_wide, 840u16),
                                            (t.set_col_full, 960u16),
                                        ],
                                        self.column as u16,
                                        fp,
                                        |s, w, _, c| s.set_column(f32::from(w), c),
                                        window,
                                        cx,
                                    ),
                                )
                                .border_b_0(),
                            ),
                    )
                    .child(
                        setting_group(
                            "set-grp-writing",
                            Some(t.set_sec_editor_writing.into()),
                        )
                        .child(setting_row(
                            t.set_paragraph_focus,
                            t.set_paragraph_focus_desc,
                            fp,
                            UiSwitch::new(
                                "pref-para-focus",
                                self.paragraph_focus,
                                t.set_paragraph_focus,
                                fp,
                            )
                            .on_click(cx.listener(|s, _, _, c| s.toggle_paragraph_focus(c))),
                        ))
                        .child(setting_row(
                            t.set_typewriter,
                            t.set_typewriter_desc,
                            fp,
                            UiSwitch::new("pref-typewriter", self.typewriter, t.set_typewriter, fp)
                                .on_click(cx.listener(|s, _, w, c| s.toggle_typewriter(w, c))),
                        ))
                        .child(setting_row(
                            t.set_auto_pairs,
                            t.set_auto_pairs_desc,
                            fp,
                            UiSwitch::new(
                                "pref-auto-pairs",
                                self.prefs.auto_pairs,
                                t.set_auto_pairs,
                                fp,
                            )
                            .on_click(cx.listener(|s, _, _, c| s.toggle_auto_pairs(c))),
                        ))
                        .child(
                            setting_row(
                                t.set_tab_size,
                                t.set_tab_size_desc,
                                fp,
                                UiSegmented::render(
                                    "tab-size",
                                    &[(t.set_spaces_2, 2u8), (t.set_spaces_4, 4u8)],
                                    self.prefs.tab_size,
                                    fp,
                                    |s, sz, _, c| s.set_tab_size(sz, c),
                                    window,
                                    cx,
                                ),
                            )
                            .border_b_0(),
                        ),
                    )
                    .child(
                        setting_group(
                            "set-grp-reading",
                            Some(t.set_sec_editor_reading_sidebar.into()),
                        )
                        .child(setting_row(
                            t.set_toc_auto,
                            t.set_toc_auto_desc,
                            fp,
                            UiSwitch::new(
                                "pref-toc-auto",
                                self.prefs.toc_auto_open,
                                t.set_toc_auto,
                                fp,
                            )
                            .on_click(cx.listener(|s, _, _, c| s.toggle_toc_auto_open(c))),
                        ))
                        .child(setting_row(
                            t.set_hide_md,
                            t.set_hide_md_desc,
                            fp,
                            UiSwitch::new(
                                "pref-hide-ext",
                                self.prefs.hide_md_ext,
                                t.set_hide_md,
                                fp,
                            )
                            .on_click(cx.listener(|s, _, _, c| s.toggle_hide_md_ext(c))),
                        ))
                        .child(
                            setting_row(
                                t.set_prune_empty,
                                t.set_prune_empty_desc,
                                fp,
                                UiSwitch::new(
                                    "pref-prune-dirs",
                                    self.prefs.prune_empty_dirs,
                                    t.set_prune_empty,
                                    fp,
                                )
                                .on_click(
                                    cx.listener(|s, _, w, c| s.toggle_prune_empty_dirs(w, c)),
                                ),
                            )
                            .border_b_0(),
                        ),
                    );
            }
            3 => {
                // ── Tab 3: 图片与媒体（本地存储 + S3 对象存储 + 远程缓存）──────────
                let media = &self.prefs.media;
                let active_preset = s3_preset(media.s3.preset);
                let field_block = |label: &'static str, hint: Option<&str>, field: UiTextField| {
                    let hint_owned = hint.map(str::to_owned);
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(fp.ink))
                                .child(label),
                        )
                        .child(field)
                        .when_some(hint_owned, |d, h| {
                            d.child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(Hsla {
                                        a: 0.78,
                                        ..rgb(fp.muted).into()
                                    })
                                    .child(h),
                            )
                        })
                };

                body = body
                    .child(setting_row(
                        t.set_remote_images,
                        t.set_remote_images_desc,
                        fp,
                        UiSwitch::new(
                            "pref-load-remote-img",
                            media.load_remote_images,
                            t.set_remote_images,
                            fp,
                        )
                        .on_click(cx.listener(|s, _, _, c| s.toggle_load_remote_images(c))),
                    ))
                    .child(setting_row(
                        t.set_img_storage,
                        t.set_img_storage_desc,
                        fp,
                        UiSegmented::render(
                            "media-storage-mode",
                            &[
                                (t.set_storage_local, ImageStorageMode::Local),
                                (t.set_storage_s3, ImageStorageMode::S3),
                            ],
                            media.storage,
                            fp,
                            |s, mode, _, c| s.set_image_storage_mode(mode, c),
                            window,
                            cx,
                        ),
                    ));

                let make_naming_pills = |cx: &mut Context<Self>| {
                    let naming_options: [(ImageNamingRule, &str); 5] = [
                        (ImageNamingRule::DateHash, t.set_naming_ts_rand),
                        (ImageNamingRule::Uuid, t.set_naming_uuid),
                        (ImageNamingRule::OriginalName, t.set_naming_orig),
                        (ImageNamingRule::Timestamp, t.set_naming_ts_orig),
                        (ImageNamingRule::DocPrefix, t.set_naming_sha),
                    ];
                    let mut row = div().flex().flex_wrap().gap(px(6.)).pb(px(4.));
                    for (idx, (rule, lbl)) in naming_options.into_iter().enumerate() {
                        let selected = media.naming == rule;
                        let bg: Hsla = if selected {
                            rgb(fp.nav_selected_bg(true)).into()
                        } else {
                            rgb(base.rail).into()
                        };
                        row = row.child(
                            Button::new(("media-naming", idx))
                                .ghost()
                                .h(px(28.))
                                .px(px(10.))
                                .rounded(px(7.))
                                .border_1()
                                .border_color(if selected {
                                    rgb(fp.accent)
                                } else {
                                    rgb(fp.edge)
                                })
                                .bg(bg)
                                .text_color(rgb(if selected { fp.ink } else { fp.muted }))
                                .text_size(px(12.))
                                .font_weight(FontWeight::NORMAL)
                                .label(lbl)
                                .on_click(cx.listener(move |s, _, _, c| {
                                    s.set_image_naming_rule(rule, c);
                                })),
                        );
                    }
                    row
                };

                if media.storage == ImageStorageMode::Local {
                    let layout_options: [(LocalImageLayout, &str); 4] = [
                        (LocalImageLayout::AdjacentAssets, t.set_layout_adjacent),
                        (LocalImageLayout::DocumentAssets, t.set_layout_same_dir),
                        (LocalImageLayout::DateSubdir, t.set_layout_date),
                        (LocalImageLayout::CustomDir, t.set_layout_custom),
                    ];
                    let mut layout_row = div().flex().flex_wrap().gap(px(6.)).pb(px(6.));
                    for (idx, (layout, lbl)) in layout_options.into_iter().enumerate() {
                        let selected = media.local_layout == layout;
                        let bg: Hsla = if selected {
                            rgb(fp.nav_selected_bg(true)).into()
                        } else {
                            rgb(base.rail).into()
                        };
                        layout_row = layout_row.child(
                            Button::new(("media-local-layout", idx))
                                .ghost()
                                .h(px(28.))
                                .px(px(10.))
                                .rounded(px(7.))
                                .border_1()
                                .border_color(if selected {
                                    rgb(fp.accent)
                                } else {
                                    rgb(fp.edge)
                                })
                                .bg(bg)
                                .text_color(rgb(if selected { fp.ink } else { fp.muted }))
                                .text_size(px(12.))
                                .font_weight(FontWeight::NORMAL)
                                .label(lbl)
                                .on_click(cx.listener(move |s, _, _, c| {
                                    s.set_local_image_layout(layout, c);
                                })),
                        );
                    }

                    let preview_snippet = preview_local_markdown_path(
                        media,
                        t.set_img_preview_note,
                        t.set_img_preview_file,
                    );
                    let mono_font = resolve_code_font(&self.prefs.code_font_family, cx);

                    body = body
                        .child(section_heading(t.set_local_layout, fp))
                        .child(layout_row)
                        .when(media.local_layout == LocalImageLayout::CustomDir, |d| {
                            d.child(
                                div()
                                    .pt(px(6.))
                                    .pb(px(4.))
                                    .flex()
                                    .flex_col()
                                    .gap(px(5.))
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(rgb(fp.ink))
                                            .child(t.set_custom_img_dir),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .child(
                                                div().flex_1().min_w_0().child(
                                                    UiTextField::new(
                                                        "media-custom-dir-field",
                                                        &self.media_custom_dir,
                                                        fp,
                                                    )
                                                    .icon("folder")
                                                    .height(34.)
                                                    .clearable()
                                                    .recessed()
                                                    .aria_label(t.set_custom_img_dir),
                                                ),
                                            )
                                            .child(
                                                UiButton::new(
                                                    "media-pick-dir-btn",
                                                    t.set_choose_folder,
                                                    fp,
                                                )
                                                .tone(ButtonTone::Secondary)
                                                .scale(ButtonScale::Lg)
                                                .icon("folder")
                                                .on_click(cx.listener(|s, _, w, c| {
                                                    s.pick_local_media_dir(w, c);
                                                })),
                                            )
                                            .when(!media.local_custom_dir.trim().is_empty(), |d| {
                                                d.child(
                                                    UiButton::new(
                                                        "media-reset-dir-btn",
                                                        t.default_badge,
                                                        fp,
                                                    )
                                                    .tone(ButtonTone::Ghost)
                                                    .scale(ButtonScale::Lg)
                                                    .on_click(cx.listener(|s, _, w, c| {
                                                        s.reset_local_media_dir(w, c);
                                                    })),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(Hsla {
                                                a: 0.78,
                                                ..rgb(fp.muted).into()
                                            })
                                            .child(t.set_custom_img_dir_desc),
                                    ),
                            )
                        })
                        .when(media.local_layout != LocalImageLayout::CustomDir, |d| {
                            let default_dir = if self.ephemeral {
                                "MarkVerse/images".to_owned()
                            } else {
                                crate::storage::display_path(
                                    &crate::media::default_local_media_dir(),
                                )
                            };
                            d.child(
                                div()
                                    .pt(px(2.))
                                    .pb(px(4.))
                                    .text_size(px(11.))
                                    .text_color(Hsla {
                                        a: 0.78,
                                        ..rgb(fp.muted).into()
                                    })
                                    .child(t.set_img_draft_library_hint(&default_dir)),
                            )
                        })
                        .child(section_heading(t.set_naming_rule, fp))
                        .child(make_naming_pills(cx))
                        .child(
                            div()
                                .mt(px(10.))
                                .px(px(13.))
                                .py(px(10.))
                                .rounded(px(9.))
                                .bg(rgb(base.rail))
                                .border_1()
                                .border_color(Hsla {
                                    a: 0.55,
                                    ..rgb(fp.edge).into()
                                })
                                .flex()
                                .flex_col()
                                .gap(px(5.))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .text_size(px(11.))
                                        .text_color(Hsla {
                                            a: 0.78,
                                            ..rgb(fp.muted).into()
                                        })
                                        .child(t.set_path_preview),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .text_ellipsis()
                                        .font_family(mono_font)
                                        .text_size(px(12.))
                                        .text_color(rgb(fp.ink))
                                        .child(preview_snippet),
                                ),
                        );
                } else {
                    // ── S3 Provider Preset Dropdown ──────────────────────────
                    let s3_preset_label = t.s3_preset_label(active_preset.id);
                    let s3_trigger = UiSelectTrigger::new(
                        "s3-preset-select",
                        s3_preset_label,
                        self.font_picker == Some(FontPickerTarget::S3Preset),
                        self.font_picker_anchors[FontPickerTarget::S3Preset.index()].clone(),
                        fp,
                    )
                    .width(248.)
                    .on_click(cx.listener(|s, _, w, c| {
                        s.toggle_font_picker(FontPickerTarget::S3Preset, w, c);
                    }));

                    body = body
                        .child(setting_row(
                            t.set_s3_provider,
                            t.set_s3_provider_desc,
                            fp,
                            s3_trigger,
                        ))
                        .child(
                            div()
                                .pt(px(10.))
                                .flex()
                                .flex_col()
                                .gap(px(10.))
                                .child(field_block(
                                    "Endpoint",
                                    Some(active_preset.endpoint_hint),
                                    UiTextField::new("s3-endpoint-field", &self.s3_endpoint, fp)
                                        .icon("link")
                                        .height(34.)
                                        .clearable()
                                        .recessed()
                                        .aria_label("S3 Endpoint"),
                                ))
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .items_start()
                                        .gap(px(10.))
                                        .child(field_block(
                                            "Bucket",
                                            None,
                                            UiTextField::new(
                                                "s3-bucket-field",
                                                &self.s3_bucket,
                                                fp,
                                            )
                                            .height(34.)
                                            .clearable()
                                            .recessed()
                                            .aria_label("S3 Bucket"),
                                        ))
                                        .child(field_block(
                                            "Region",
                                            None,
                                            UiTextField::new(
                                                "s3-region-field",
                                                &self.s3_region,
                                                fp,
                                            )
                                            .height(34.)
                                            .clearable()
                                            .recessed()
                                            .aria_label("S3 Region"),
                                        )),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .items_start()
                                        .gap(px(10.))
                                        .child(field_block(
                                            "Access Key ID",
                                            None,
                                            UiTextField::new(
                                                "s3-access-key-field",
                                                &self.s3_access_key,
                                                fp,
                                            )
                                            .height(34.)
                                            .clearable()
                                            .recessed()
                                            .aria_label("Access Key ID"),
                                        ))
                                        .child(field_block(
                                            "Secret Access Key",
                                            Some(t.ph_secret_keychain),
                                            UiTextField::new(
                                                "s3-secret-key-field",
                                                &self.s3_secret_key,
                                                fp,
                                            )
                                            .height(34.)
                                            .mask_toggle()
                                            .recessed()
                                            .aria_label("Secret Access Key"),
                                        )),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .items_start()
                                        .gap(px(10.))
                                        .child(field_block(
                                            t.set_s3_prefix,
                                            None,
                                            UiTextField::new(
                                                "s3-prefix-field",
                                                &self.s3_prefix,
                                                fp,
                                            )
                                            .height(34.)
                                            .clearable()
                                            .recessed()
                                            .aria_label(t.set_s3_prefix),
                                        ))
                                        .child(field_block(
                                            t.set_s3_public_domain,
                                            Some(t.ph_s3_public_domain),
                                            UiTextField::new(
                                                "s3-public-domain-field",
                                                &self.s3_public_domain,
                                                fp,
                                            )
                                            .height(34.)
                                            .clearable()
                                            .recessed()
                                            .aria_label(t.set_s3_public_domain),
                                        )),
                                ),
                        )
                        .child(section_heading(t.set_naming_rule, fp))
                        .child(make_naming_pills(cx))
                        .child(div().h(px(4.)))
                        .child(setting_row(
                            t.set_s3_path_style,
                            t.set_s3_path_style_desc,
                            fp,
                            UiSwitch::new(
                                "pref-s3-path-style",
                                media.s3.force_path_style,
                                t.set_s3_path_style,
                                fp,
                            )
                            .on_click(cx.listener(|s, _, _, c| s.toggle_s3_path_style(c))),
                        ))
                        .child(setting_row(
                            t.set_s3_fallback,
                            t.set_s3_fallback_desc,
                            fp,
                            UiSwitch::new(
                                "pref-s3-fallback",
                                media.s3.fallback_to_local,
                                t.set_s3_fallback,
                                fp,
                            )
                            .on_click(cx.listener(|s, _, _, c| s.toggle_s3_fallback(c))),
                        ))
                        .child(
                            div()
                                .pt(px(12.))
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .child(
                                    UiButton::new(
                                        "s3-probe-btn",
                                        if self.s3_probe_busy {
                                            t.set_s3_testing
                                        } else {
                                            t.set_s3_test_btn
                                        },
                                        fp,
                                    )
                                    .tone(ButtonTone::Primary)
                                    .scale(ButtonScale::Md)
                                    .icon("refresh")
                                    .disabled(self.s3_probe_busy)
                                    .on_click(
                                        cx.listener(|s, _, w, c| s.probe_s3_connection(w, c)),
                                    ),
                                )
                                .when_some(self.s3_probe_status.clone(), |d, (ok, msg)| {
                                    d.child(
                                        div().flex_1().min_w_0().child(
                                            UiInlineNotice::new(
                                                "s3-probe-notice",
                                                if ok {
                                                    FeedbackTone::Success
                                                } else {
                                                    FeedbackTone::Error
                                                },
                                                msg,
                                                fp,
                                            )
                                            .on_dismiss(cx.listener(|s, _, _, c| {
                                                s.s3_probe_status = None;
                                                c.notify();
                                            })),
                                        ),
                                    )
                                }),
                        );
                }
            }
            4 => {
                // ── Tab 4: AI 助手（多厂商模型预设 · 系统密钥链 · 连通性测试）───
                let ai = self.prefs.ai.clone();
                let active_preset = ai_preset(ai.preset);
                let effective_model = if ai.model.trim().is_empty() {
                    active_preset.default_model
                } else {
                    ai.model.trim()
                };
                let protocol_badge = match active_preset.protocol {
                    AiProtocol::OpenAiCompat => "OpenAI Chat SSE",
                    AiProtocol::Anthropic => "Anthropic Messages SSE",
                    AiProtocol::Gemini => "Gemini Stream SSE",
                };

                let field_block = |label: &str, hint: Option<&str>, input: AnyElement| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(fp.ink))
                                .child(label.to_owned()),
                        )
                        .child(input)
                        .when_some(hint, |d, h| {
                            d.child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(Hsla {
                                        a: 0.72,
                                        ..rgb(fp.muted).into()
                                    })
                                    .child(h.to_owned()),
                            )
                        })
                };

                body = body.child(setting_row(
                    t.set_ai_enable,
                    t.set_ai_enable_desc,
                    fp,
                    UiSwitch::new("pref-ai-enabled", ai.enabled, t.set_ai_enable, fp)
                        .on_click(cx.listener(|s, _, _, c| s.toggle_ai_enabled(c))),
                ));

                if ai.enabled {
                    let effective_fast = ai.fast_model.trim();
                    let provider_label = t.ai_preset_label(active_preset.id);
                    let fast_label: SharedString = if effective_fast.is_empty() {
                        t.set_ai_same_as_primary.into()
                    } else {
                        effective_fast.to_owned().into()
                    };

                    let provider_trigger = UiSelectTrigger::new(
                        "ai-provider-select",
                        provider_label,
                        self.font_picker == Some(FontPickerTarget::AiProvider),
                        self.font_picker_anchors[FontPickerTarget::AiProvider.index()].clone(),
                        fp,
                    )
                    .width(248.)
                    .on_click(cx.listener(|s, _, w, c| {
                        s.toggle_font_picker(FontPickerTarget::AiProvider, w, c);
                    }));

                    let primary_model_trigger = UiSelectTrigger::new(
                        "ai-primary-model-select",
                        effective_model.to_owned(),
                        self.font_picker == Some(FontPickerTarget::AiPrimaryModel),
                        self.font_picker_anchors[FontPickerTarget::AiPrimaryModel.index()].clone(),
                        fp,
                    )
                    .width(208.)
                    .on_click(cx.listener(|s, _, w, c| {
                        s.toggle_font_picker(FontPickerTarget::AiPrimaryModel, w, c);
                    }));

                    let fast_model_trigger = UiSelectTrigger::new(
                        "ai-fast-model-select",
                        fast_label,
                        self.font_picker == Some(FontPickerTarget::AiFastModel),
                        self.font_picker_anchors[FontPickerTarget::AiFastModel.index()].clone(),
                        fp,
                    )
                    .width(248.)
                    .on_click(cx.listener(|s, _, w, c| {
                        s.toggle_font_picker(FontPickerTarget::AiFastModel, w, c);
                    }));

                    let key_hint = if self.ai_key_has_saved {
                        t.set_ai_key_saved
                    } else {
                        t.ph_secret_keychain
                    };

                    let has_custom_url = !ai.base_url.trim().is_empty();
                    let temp_bucket: u16 = if ai.temperature_x100 <= 45 {
                        30
                    } else if ai.temperature_x100 >= 90 {
                        100
                    } else {
                        70
                    };

                    body = body
                        .child(setting_row(
                            t.set_ai_provider,
                            t.set_ai_protocol_hint(protocol_badge),
                            fp,
                            provider_trigger,
                        ))
                        .child(setting_row(
                            t.set_ai_primary_model,
                            t.set_ai_primary_model_desc,
                            fp,
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(primary_model_trigger)
                                .child(
                                    Button::new("ai-fetch-models-btn")
                                        .outline()
                                        .loading(self.ai_models_busy)
                                        .size(px(32.))
                                        .p(px(0.))
                                        .rounded(px(8.))
                                        .shadow_xs()
                                        .flex_shrink_0()
                                        .accessibility_label(t.set_ai_fetch_models)
                                        .tooltip(t.set_ai_fetch_models)
                                        .child(icon("refresh").with_size(px(14.)))
                                        .on_click(cx.listener(|s, _, _, c| {
                                            s.fetch_ai_models(c);
                                        })),
                                ),
                        ))
                        .when_some(self.ai_models_status.clone(), |d, (ok, msg)| {
                            d.child(
                                div().pt(px(8.)).pb(px(2.)).child(
                                    UiInlineNotice::new(
                                        "ai-models-notice",
                                        if ok {
                                            FeedbackTone::Success
                                        } else {
                                            FeedbackTone::Error
                                        },
                                        msg,
                                        fp,
                                    )
                                    .on_dismiss(cx.listener(
                                        |s, _, _, c| {
                                            s.ai_models_status = None;
                                            c.notify();
                                        },
                                    )),
                                ),
                            )
                        })
                        .child(setting_row(
                            t.set_ai_fast_model,
                            t.set_ai_fast_model_desc,
                            fp,
                            fast_model_trigger,
                        ))
                        .child(
                            div()
                                .w_full()
                                .py(px(10.))
                                .flex()
                                .flex_col()
                                .gap(px(12.))
                                .child(field_block(
                                    "API Key",
                                    Some(key_hint),
                                    UiTextField::new("ai-api-key-field", &self.ai_api_key, fp)
                                        .height(34.)
                                        .mask_toggle()
                                        .recessed()
                                        .aria_label("AI API Key")
                                        .into_any_element(),
                                ))
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .flex_col()
                                        .gap(px(5.))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .child(
                                                    div()
                                                        .text_size(px(12.))
                                                        .text_color(rgb(fp.ink))
                                                        .child(t.set_ai_base_url),
                                                )
                                                .when(has_custom_url, |d| {
                                                    d.child(
                                                        UiButton::new(
                                                            "ai-reset-url",
                                                            t.default_badge,
                                                            fp,
                                                        )
                                                        .scale(ButtonScale::Sm)
                                                        .tone(ButtonTone::Ghost)
                                                        .on_click(cx.listener(|s, _, w, c| {
                                                            s.reset_ai_base_url(w, c);
                                                        })),
                                                    )
                                                }),
                                        )
                                        .child(
                                            UiTextField::new(
                                                "ai-base-url-field",
                                                &self.ai_base_url,
                                                fp,
                                            )
                                            .height(34.)
                                            .clearable()
                                            .recessed()
                                            .aria_label(t.set_ai_base_url),
                                        ),
                                ),
                        )
                        .child(setting_row(
                            t.set_ai_temp,
                            t.set_ai_temp_desc,
                            fp,
                            UiSegmented::render(
                                "ai-temperature",
                                &[
                                    (t.set_ai_temp_precise, 30u16),
                                    (t.set_ai_temp_balanced, 70u16),
                                    (t.set_ai_temp_creative, 100u16),
                                ],
                                temp_bucket,
                                fp,
                                |s, t, _, c| s.set_ai_temperature(t, c),
                                window,
                                cx,
                            ),
                        ))
                        .child(
                            div().w_full().pt(px(10.)).pb(px(4.)).child(field_block(
                                t.set_ai_system_prompt,
                                Some(t.set_ai_system_prompt_desc),
                                UiTextArea::new(
                                    "ai-system-prompt-field",
                                    &self.ai_system_prompt,
                                    fp,
                                )
                                .height(96.)
                                .recessed()
                                .aria_label(t.set_ai_system_prompt)
                                .into_any_element(),
                            )),
                        )
                        .child(
                            div()
                                .pt(px(12.))
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .child(
                                    UiButton::new(
                                        "ai-probe-btn",
                                        if self.ai_probe_busy {
                                            t.stop
                                        } else {
                                            t.set_ai_test_btn
                                        },
                                        fp,
                                    )
                                    .tone(if self.ai_probe_busy {
                                        ButtonTone::Secondary
                                    } else {
                                        ButtonTone::Primary
                                    })
                                    .scale(ButtonScale::Md)
                                    .icon(if self.ai_probe_busy {
                                        "close"
                                    } else {
                                        "sparkles"
                                    })
                                    .on_click(cx.listener(
                                        |s, _, _, c| {
                                            s.probe_ai_connection(c);
                                        },
                                    )),
                                )
                                .when_some(self.ai_probe_status.clone(), |d, (ok, msg)| {
                                    d.child(
                                        div().flex_1().min_w_0().child(
                                            UiInlineNotice::new(
                                                "ai-probe-notice",
                                                if ok {
                                                    FeedbackTone::Success
                                                } else {
                                                    FeedbackTone::Error
                                                },
                                                msg,
                                                fp,
                                            )
                                            .on_dismiss(cx.listener(|s, _, _, c| {
                                                s.ai_probe_status = None;
                                                c.notify();
                                            })),
                                        ),
                                    )
                                }),
                        );
                }
            }
            5 => {
                // ── Tab 5: 快捷键（点击录制自定义组合键 · 冲突检测 · 立即生效）──
                let has_overrides = !self.prefs.shortcuts.is_empty();
                let top_bar = div()
                    .w_full()
                    .pt(px(6.))
                    .pb(px(8.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .text_color(rgb(fp.muted))
                            .child(t.sc_record_hint),
                    )
                    .when(has_overrides, |d| {
                        d.child(
                            UiButton::new("sc-reset-all", t.sc_reset_all, fp)
                                .scale(ButtonScale::Sm)
                                .tone(ButtonTone::Ghost)
                                .icon("refresh")
                                .on_click(cx.listener(|s, _, _, c| s.reset_all_shortcuts(c))),
                        )
                    });

                let mut sc_group = setting_group("set-grp-shortcuts-list", None);
                let specs = crate::preferences::CUSTOMIZABLE_SHORTCUTS;
                let total = specs.len();
                for (idx, spec) in specs.iter().enumerate() {
                    let id = spec.id;
                    let name = self.shortcut_label(id);
                    let effective = self.effective_shortcut(id);
                    let display = crate::preferences::format_shortcut_display(&effective);
                    let is_custom = self.prefs.shortcuts.contains_key(id);
                    let is_recording = self.recording_shortcut == Some(id);

                    let keycap_btn: AnyElement = if is_recording {
                        div()
                            .id(("sc-rec", idx))
                            .px(px(10.))
                            .py(px(4.))
                            .rounded(px(6.))
                            .bg(fp.accent_soft(if fp.dark { 0.28 } else { 0.16 }))
                            .border_1()
                            .border_color(rgb(fp.accent))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(fp.accent))
                            .cursor_pointer()
                            .on_click(cx.listener(|s, _, _, c| {
                                s.recording_shortcut = None;
                                s.shortcut_conflict = None;
                                c.notify();
                            }))
                            .child(t.sc_recording_prompt)
                            .into_any_element()
                    } else {
                        div()
                            .id(("sc-key", idx))
                            .px(px(4.))
                            .py(px(2.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .hover(move |s| {
                                s.bg(Hsla {
                                    a: if fp.dark { 0.12 } else { 0.06 },
                                    ..rgb(fp.ink).into()
                                })
                            })
                            .on_click(cx.listener(move |s, _, w, c| {
                                s.start_recording_shortcut(id, w, c);
                            }))
                            .child(UiKbd::new(display, fp).keycap())
                            .into_any_element()
                    };

                    let mut row = div()
                        .w_full()
                        .py(px(9.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(7.))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(rgb(fp.ink))
                                        .child(name),
                                )
                                .when(is_custom, |d| {
                                    d.child(div().size(px(6.)).rounded_full().bg(rgb(fp.accent)))
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .when(is_custom && !is_recording, |d| {
                                    d.child(
                                        UiButton::new(("sc-reset-one", idx), t.sc_reset_one, fp)
                                            .scale(ButtonScale::Sm)
                                            .tone(ButtonTone::Ghost)
                                            .on_click(cx.listener(move |s, _, _, c| {
                                                s.reset_shortcut(id, c);
                                            })),
                                    )
                                })
                                .child(keycap_btn),
                        );
                    if idx + 1 < total {
                        row = row.border_b_1().border_color(Hsla {
                            a: 0.45,
                            ..rgb(fp.edge).into()
                        });
                    }
                    sc_group = sc_group.child(row);
                }

                body = body.child(top_bar);
                if let Some(ref conflict) = self.shortcut_conflict {
                    body = body.child(
                        div().pb(px(8.)).child(
                            UiInlineNotice::new(
                                "sc-conflict-notice",
                                FeedbackTone::Error,
                                conflict.clone(),
                                fp,
                            )
                            .on_dismiss(cx.listener(|s, _, _, c| {
                                s.shortcut_conflict = None;
                                c.notify();
                            })),
                        ),
                    );
                }
                body = body.child(sc_group);
            }
            _ => {
                // ── Tab 7: 软件更新（更新源切换、下载校验与版本更新日志）────────
                let source = self.prefs.update_source;
                let current_ver = SemVer::current();
                let latest_update = find_latest_update(
                    &self.update.releases,
                    &current_ver,
                    self.prefs.update_include_prerelease,
                );
                let latest_tag = latest_update.map(|r| r.tag_name.clone());
                let is_downloading = matches!(
                    self.update.download,
                    UpdateDownloadState::Downloading { .. }
                );

                let status_note: AnyElement = if self.update.checking {
                    div().into_any_element()
                } else if let Some(ref tag) = latest_tag {
                    div()
                        .px(px(8.))
                        .py(px(2.))
                        .rounded_full()
                        .bg(fp.accent_soft(if fp.dark { 0.22 } else { 0.12 }))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(fp.accent))
                        .child(div().size(px(6.)).rounded_full().bg(rgb(fp.accent)))
                        .child(format!("{} {tag}", t.upd_new_available))
                        .into_any_element()
                } else if self.update.fetched_source.is_some() && self.update.error.is_none() {
                    let ok_rgb = if fp.dark { 0x4ade80 } else { 0x15803d };
                    div()
                        .px(px(8.))
                        .py(px(2.))
                        .rounded_full()
                        .bg(Hsla {
                            a: if fp.dark { 0.16 } else { 0.11 },
                            ..rgb(0x16a34a).into()
                        })
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(ok_rgb))
                        .child(div().size(px(6.)).rounded_full().bg(rgb(ok_rgb)))
                        .child(t.upd_up_to_date)
                        .into_any_element()
                } else {
                    div().into_any_element()
                };

                let check_btn: AnyElement = if self.update.checking {
                    Button::new("upd-check-btn")
                        .outline()
                        .h(px(28.))
                        .px(px(10.))
                        .rounded(px(7.))
                        .disabled(true)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .text_size(px(12.))
                                .text_color(rgb(fp.muted))
                                .child(Spinner::new().xsmall())
                                .child(t.upd_check_now),
                        )
                        .into_any_element()
                } else {
                    UiButton::new("upd-check-btn", t.upd_check_now, fp)
                        .scale(ButtonScale::Sm)
                        .tone(ButtonTone::Secondary)
                        .icon("refresh")
                        .disabled(is_downloading)
                        .on_click(cx.listener(|s, _, _, c| s.check_for_updates(c)))
                        .into_any_element()
                };

                let mut action_row = div().flex().items_center().gap(px(8.)).child(check_btn);

                match &self.update.download {
                    UpdateDownloadState::Ready { .. } => {
                        action_row = action_row.child(
                            UiButton::new("upd-install-btn", t.upd_restart_to_update, fp)
                                .scale(ButtonScale::Sm)
                                .tone(ButtonTone::Primary)
                                .on_click(cx.listener(|s, _, w, c| {
                                    s.show_panel(Panel::UpdateCenter, w, c);
                                })),
                        );
                    }
                    UpdateDownloadState::Downloading { .. } => {
                        action_row = action_row.child(
                            UiButton::new("upd-progress-btn", t.upd_center_title, fp)
                                .scale(ButtonScale::Sm)
                                .tone(ButtonTone::Primary)
                                .on_click(cx.listener(|s, _, w, c| {
                                    s.show_panel(Panel::UpdateCenter, w, c);
                                })),
                        );
                    }
                    UpdateDownloadState::Idle | UpdateDownloadState::Error(_)
                        if latest_update.is_some() =>
                    {
                        action_row = action_row.child(
                            UiButton::new("upd-download-btn", t.upd_download_install, fp)
                                .scale(ButtonScale::Sm)
                                .tone(ButtonTone::Primary)
                                .on_click(cx.listener(|s, _, w, c| {
                                    s.show_panel(Panel::UpdateCenter, w, c);
                                })),
                        );
                    }
                    _ => {}
                }

                let mut status_group = setting_group(
                    "set-grp-update-status",
                    Some(t.set_sec_update_status.into()),
                )
                .child(
                    div()
                        .w_full()
                        .py(px(10.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(fp.ink))
                                        .child(format!("MarkVerse v{CURRENT_VERSION}")),
                                )
                                .child(status_note),
                        )
                        .child(action_row),
                );

                if let UpdateDownloadState::Downloading {
                    tag,
                    downloaded,
                    total,
                } = &self.update.download
                {
                    let pct = if *total > 0 {
                        ((*downloaded as f64 / *total as f64) * 100.0).clamp(0.0, 100.0) as f32
                    } else {
                        0.0
                    };
                    let detail = if *total > 0 {
                        format!(
                            "{} {tag} — {} / {} ({:.0}%)",
                            t.upd_downloading,
                            format_bytes(*downloaded),
                            format_bytes(*total),
                            pct
                        )
                    } else {
                        format!(
                            "{} {tag} — {}",
                            t.upd_downloading,
                            format_bytes(*downloaded)
                        )
                    };
                    status_group = status_group.child(
                        div()
                            .w_full()
                            .pb(px(10.))
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(rgb(fp.muted))
                                    .child(detail),
                            )
                            .child(
                                Progress::new("upd-download-progress")
                                    .small()
                                    .value(pct)
                                    .loading(*total == 0),
                            ),
                    );
                }

                if let Some(err) = self.update.error.as_deref() {
                    status_group = status_group.child(div().pb(px(8.)).child(UiInlineNotice::new(
                        "upd-fetch-error",
                        FeedbackTone::Error,
                        err.to_owned(),
                        fp,
                    )));
                } else if let UpdateDownloadState::Error(ref err) = self.update.download {
                    status_group = status_group.child(div().pb(px(8.)).child(UiInlineNotice::new(
                        "upd-download-error",
                        FeedbackTone::Error,
                        err.clone(),
                        fp,
                    )));
                } else if let Some(rel) = latest_update
                    && rel.current_platform_asset().is_none()
                {
                    status_group = status_group.child(div().pb(px(8.)).child(UiInlineNotice::new(
                        "upd-no-asset-info",
                        FeedbackTone::Info,
                        t.upd_no_platform_asset,
                        fp,
                    )));
                }

                // ── Update Source & Channel ─────────────────────────────────
                let config_group = setting_group(
                    "set-grp-update-config",
                    Some(t.set_sec_update_config.into()),
                )
                .child(setting_row(
                    t.upd_auto_check_label,
                    t.upd_auto_check_desc,
                    fp,
                    UiSwitch::new(
                        "upd-auto-check-switch",
                        self.prefs.update_auto_check,
                        t.upd_auto_check_label,
                        fp,
                    )
                    .on_click(cx.listener(|s, _, _, c| {
                        let next = !s.prefs.update_auto_check;
                        s.set_update_auto_check(next, c);
                    })),
                ))
                .child(setting_row(
                    t.upd_source_label,
                    t.upd_source_desc,
                    fp,
                    UiSegmented::render(
                        "update-source",
                        &[
                            (t.upd_source_github, UpdateSource::GitHub),
                            (t.upd_source_cnb, UpdateSource::Cnb),
                        ],
                        source,
                        fp,
                        |s: &mut Self, src, _, c| s.set_update_source(src, c),
                        window,
                        cx,
                    ),
                ))
                .child(
                    setting_row(
                        t.upd_prerelease_label,
                        t.upd_prerelease_desc,
                        fp,
                        UiSwitch::new(
                            "upd-prerelease-switch",
                            self.prefs.update_include_prerelease,
                            t.upd_prerelease_label,
                            fp,
                        )
                        .on_click(cx.listener(|s, _, _, c| s.toggle_update_prerelease(c))),
                    )
                    .border_b_0(),
                );

                // ── Release Changelog List (follows selected UpdateSource) ──
                let web_url = source.releases_web_url();
                let changelog_header = div()
                    .w_full()
                    .pt(px(14.))
                    .pb(px(6.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(fp.muted))
                            .child(t.set_sec_changelog),
                    )
                    .child(
                        UiButton::new("upd-open-releases-web", t.upd_open_release_page, fp)
                            .scale(ButtonScale::Sm)
                            .tone(ButtonTone::Ghost)
                            .icon("link")
                            .on_click(cx.listener(move |_, _, _, c| {
                                c.open_url(web_url);
                            })),
                    );

                let mut changelog_group = setting_group("set-grp-update-changelog", None);
                if self.update.releases.is_empty() {
                    changelog_group = changelog_group.child(
                        div()
                            .w_full()
                            .py(px(18.))
                            .text_size(px(12.5))
                            .text_color(rgb(fp.muted))
                            .text_center()
                            .child(if self.update.checking {
                                t.upd_checking
                            } else {
                                t.upd_empty_releases
                            }),
                    );
                } else {
                    let visible_releases: Vec<_> = self
                        .update
                        .releases
                        .iter()
                        .filter(|r| self.prefs.update_include_prerelease || !r.prerelease)
                        .take(12)
                        .cloned()
                        .collect();
                    let rel_count = visible_releases.len();
                    let mut changelog_list = div()
                        .id("set-update-changelog-scroll")
                        .w_full()
                        .max_h(px(280.))
                        .overflow_y_scroll()
                        .track_scroll(&self.update_changelog_scroll)
                        .pr(px(6.))
                        .flex()
                        .flex_col();
                    for (idx, rel) in visible_releases.into_iter().enumerate() {
                        let is_open = self.update.expanded_tag.as_deref() == Some(&rel.tag_name);
                        let is_current = rel.version().is_some_and(|v| v == current_ver);
                        let is_latest = idx == 0;
                        let tag_toggle = rel.tag_name.clone();
                        let body_md = if rel.body.trim().is_empty() {
                            t.upd_no_notes.to_owned()
                        } else {
                            rel.body.clone()
                        };
                        let rendered_notes: AnyElement = if is_open {
                            let engine = crate::prose_engine::ProseEngine::from_markdown(&body_md);
                            let doc_node = engine.doc().clone();
                            div()
                                .w_full()
                                .pt(px(6.))
                                .pb(px(10.))
                                .px(px(6.))
                                .child(super::prose_view::render_markdown_preview_blocks(
                                    &doc_node, fp, 12.5, 1.56, cx,
                                ))
                                .into_any_element()
                        } else {
                            div().into_any_element()
                        };

                        let row_header = div()
                            .w_full()
                            .py(px(9.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .child(
                                div()
                                    .id(("upd-rel-toggle", idx))
                                    .flex_1()
                                    .min_w_0()
                                    .h(px(28.))
                                    .px(px(4.))
                                    .rounded(px(6.))
                                    .cursor_pointer()
                                    .hover(move |s| {
                                        s.bg(Hsla {
                                            a: if fp.dark { 0.08 } else { 0.04 },
                                            ..rgb(fp.ink).into()
                                        })
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_start()
                                    .gap(px(7.))
                                    .on_click(cx.listener(move |s, _, _, c| {
                                        if s.update.expanded_tag.as_deref() == Some(&tag_toggle) {
                                            s.update.expanded_tag = None;
                                        } else {
                                            s.update.expanded_tag = Some(tag_toggle.clone());
                                        }
                                        c.notify();
                                    }))
                                    .child(
                                        div().flex_shrink_0().text_color(rgb(fp.muted)).child(
                                            icon(if is_open { "chevron" } else { "chevron-right" })
                                                .with_size(px(13.)),
                                        ),
                                    )
                                    .child(
                                        div()
                                            .font_family(cx.theme().mono_font_family.clone())
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(fp.ink))
                                            .child(rel.tag_name.clone()),
                                    )
                                    .when(is_latest, |d| {
                                        d.child(
                                            div()
                                                .px(px(6.))
                                                .py(px(1.))
                                                .rounded_full()
                                                .bg(fp.accent_soft(if fp.dark {
                                                    0.22
                                                } else {
                                                    0.12
                                                }))
                                                .text_size(px(10.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(fp.accent))
                                                .child("NEW"),
                                        )
                                    })
                                    .when(is_current, |d| {
                                        d.child(
                                            div()
                                                .px(px(6.))
                                                .py(px(1.))
                                                .rounded_full()
                                                .bg(fp.accent_soft(if fp.dark {
                                                    0.24
                                                } else {
                                                    0.14
                                                }))
                                                .text_size(px(10.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(rgb(fp.accent))
                                                .child(t.upd_badge_current),
                                        )
                                    })
                                    .when(rel.prerelease, |d| {
                                        d.child(
                                            div()
                                                .px(px(6.))
                                                .py(px(1.))
                                                .rounded_full()
                                                .bg(rgb(fp.rail))
                                                .border_1()
                                                .border_color(rgb(fp.edge))
                                                .text_size(px(10.))
                                                .text_color(rgb(fp.muted))
                                                .child(t.upd_badge_beta),
                                        )
                                    }),
                            )
                            .when(!rel.short_date().is_empty(), |d| {
                                d.child(
                                    div()
                                        .pr(px(4.))
                                        .text_size(px(11.5))
                                        .text_color(rgb(fp.muted))
                                        .child(rel.short_date().to_owned()),
                                )
                            });

                        changelog_list = changelog_list.child(
                            div()
                                .w_full()
                                .when(idx + 1 < rel_count, |d| {
                                    d.border_b_1().border_color(Hsla {
                                        a: 0.45,
                                        ..rgb(fp.edge).into()
                                    })
                                })
                                .child(
                                    Collapsible::new()
                                        .w_full()
                                        .open(is_open)
                                        .motion_id(("upd-rel-collapse", idx))
                                        .child(row_header)
                                        .content(rendered_notes),
                                ),
                        );
                    }
                    changelog_group = changelog_group.child(
                        div()
                            .relative()
                            .w_full()
                            .child(changelog_list)
                            .vertical_scrollbar(&self.update_changelog_scroll),
                    );
                }

                body = body
                    .child(status_group)
                    .child(div().h(px(12.)))
                    .child(config_group)
                    .child(changelog_header)
                    .child(changelog_group);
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
            .rounded_tr(px(13.))
            .rounded_br(px(13.))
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
                                button("close-panel", "close", t.set_close_tooltip, fp, cx)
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
                        let leading = match &item.action {
                            FontOptionAction::Language(lang) => Some(language_leading(*lang)),
                            _ => None,
                        };
                        let on_hover = match &item.action {
                            FontOptionAction::Language(lang) => {
                                let lang = *lang;
                                let weak_hover = weak.clone();
                                Some(Rc::new(move |hovered: bool, w: &mut Window, c: &mut App| {
                                    if hovered {
                                        let _ = weak_hover.update(c, |s, c| {
                                            s.preview_language_hover(lang, w, c);
                                        });
                                    }
                                })
                                    as super::ui::select::SelectHoverCallback)
                            }
                            _ => None,
                        };
                        let action = item.action;
                        SelectEntry::Item {
                            label: item.label,
                            hint: item.hint,
                            leading,
                            preview_font: item.preview_font,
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
                                    FontOptionAction::S3Preset(preset) => {
                                        s.apply_s3_preset(*preset, w, c)
                                    }
                                    FontOptionAction::AiProvider(preset) => {
                                        s.select_ai_preset(*preset, w, c)
                                    }
                                    FontOptionAction::AiPrimaryModel(m) => {
                                        s.apply_ai_model_name(m.clone(), false, c)
                                    }
                                    FontOptionAction::AiFastModel(m) => {
                                        s.apply_ai_model_name(m.clone(), true, c)
                                    }
                                    FontOptionAction::Language(lang) => {
                                        s.font_picker = None;
                                        s.set_language(*lang, w, c);
                                    }
                                });
                            }),
                            on_hover,
                        }
                    }
                })
                .collect();
            let weak_dismiss = weak.clone();
            let empty_msg = match target {
                FontPickerTarget::Ui | FontPickerTarget::Prose | FontPickerTarget::Code => {
                    t.set_popover_no_fonts
                }
                FontPickerTarget::AiPrimaryModel | FontPickerTarget::AiFastModel => {
                    t.set_popover_no_models
                }
                _ => t.set_popover_no_options,
            };
            let popover = UiSelectPopover::new(
                "font-select-popover",
                anchor,
                fp,
                self.font_picker_scroll.clone(),
                self.font_picker_highlight,
                entries,
                empty_msg,
                move |w, c| {
                    let _ = weak_dismiss.update(c, |s, c| {
                        s.font_picker = None;
                        s.revert_language_preview(w, c);
                        w.focus(&s.panel_focus, c);
                        c.notify();
                    });
                },
            )
            .width(304.)
            .search(&self.font_search);
            if target == FontPickerTarget::Language {
                let weak_leave = weak.clone();
                popover.on_hover_leave(move |w, c| {
                    let _ = weak_leave.update(c, |s, c| {
                        s.revert_language_preview(w, c);
                    });
                })
            } else {
                popover
            }
        });

        div()
            .id("panel-layer")
            .occlude()
            .track_focus(&self.panel_focus)
            .key_context("MarkVerseModal")
            .on_action(cx.listener(|s, _: &super::Dismiss, w, c| s.dismiss(w, c)))
            .on_key_down(cx.listener(|s, event: &KeyDownEvent, w, c| {
                if s.recording_shortcut.is_some() {
                    s.record_shortcut_keystroke(&event.keystroke, c);
                    c.stop_propagation();
                    return;
                }
                if s.font_picker.is_none() {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "down" => {
                        s.step_font_picker(1, w, c);
                        c.stop_propagation();
                    }
                    "up" => {
                        s.step_font_picker(-1, w, c);
                        c.stop_propagation();
                    }
                    "enter" => {
                        s.confirm_highlighted_font(w, c);
                        c.stop_propagation();
                    }
                    "escape" => {
                        s.font_picker = None;
                        s.revert_language_preview(w, c);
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
                a: progress * if base.dark { 0.36 } else { 0.14 },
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

    fn theme_swatch_grid(&self, cx: &mut Context<Self>) -> Div {
        let t = crate::i18n::t(self.prefs.language);
        let mut grid = div().flex().flex_wrap().gap(px(10.)).pb(px(6.));
        for (index, family) in all_theme_families().iter().enumerate() {
            let theme = family.resolve(self.dark);
            let selected = self.palette == index;
            let hovered = self.hovered_theme == Some(index);
            let label = t.theme_name(family.id, family.name, family.name_en);
            grid = grid.child(
                Button::new(("theme", index))
                    .ghost()
                    .h(px(74.))
                    .w(px(126.))
                    .p(px(0.))
                    .rounded(px(10.))
                    .overflow_hidden()
                    .accessibility_label(label.clone())
                    .bg(rgb(theme.paper))
                    .text_color(rgb(theme.ink))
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
                                    .rounded_tl(px(if selected { 8. } else { 9. }))
                                    .rounded_bl(px(if selected { 8. } else { 9. }))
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

    /// Centered DBX-style Update Center modal opened from the titlebar Update pill.
    pub(super) fn update_center_modal(
        &self,
        progress: f32,
        interactive: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.p();
        let fp = p.floating();
        let t = crate::i18n::t(self.prefs.language);
        let viewport = window.viewport_size();
        let modal_w = (viewport.width - px(48.)).min(px(580.)).max(px(360.));
        let max_h = (viewport.height - px(72.)).max(px(360.));
        let shift = (1.0 - progress) * 12.0;

        let latest_update = self.available_update().cloned();
        let primary_release = latest_update
            .clone()
            .or_else(|| self.update.releases.first().cloned());
        let primary_tag = primary_release
            .as_ref()
            .map(|r| r.tag_name.clone())
            .unwrap_or_default();
        let history_releases: Vec<_> = self
            .update
            .releases
            .iter()
            .filter(|r| r.tag_name != primary_tag)
            .cloned()
            .collect();

        // Header status badge
        let header_badge: AnyElement = if latest_update.is_some() {
            div()
                .px(px(8.))
                .py(px(2.))
                .rounded_full()
                .bg(fp.accent_soft(if fp.dark { 0.22 } else { 0.12 }))
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(fp.accent))
                .child(div().size(px(6.)).rounded_full().bg(rgb(fp.accent)))
                .child(t.upd_one_available)
                .into_any_element()
        } else if self.update.checking {
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(px(11.5))
                .text_color(rgb(fp.muted))
                .child(Spinner::new().xsmall())
                .child(t.upd_checking)
                .into_any_element()
        } else {
            let ok_rgb = if fp.dark { 0x4ade80 } else { 0x15803d };
            div()
                .px(px(8.))
                .py(px(2.))
                .rounded_full()
                .bg(Hsla {
                    a: if fp.dark { 0.16 } else { 0.11 },
                    ..rgb(0x16a34a).into()
                })
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(ok_rgb))
                .child(div().size(px(6.)).rounded_full().bg(rgb(ok_rgb)))
                .child(t.upd_up_to_date)
                .into_any_element()
        };

        // Release notes scrollable box
        let notes_lines: Vec<AnyElement> = match primary_release.as_ref() {
            Some(rel) if !rel.body.trim().is_empty() => rel
                .body
                .lines()
                .take(80)
                .map(|raw| {
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        div().h(px(6.)).into_any_element()
                    } else if let Some(heading) = trimmed
                        .strip_prefix("### ")
                        .or_else(|| trimmed.strip_prefix("## "))
                        .or_else(|| trimmed.strip_prefix("# "))
                    {
                        div()
                            .pt(px(4.))
                            .pb(px(2.))
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(fp.ink))
                            .child(heading.to_owned())
                            .into_any_element()
                    } else if let Some(item) = trimmed
                        .strip_prefix("- ")
                        .or_else(|| trimmed.strip_prefix("* "))
                    {
                        div()
                            .flex()
                            .items_start()
                            .gap(px(6.))
                            .pl(px(4.))
                            .text_size(px(12.5))
                            .line_height(px(19.))
                            .text_color(rgb(fp.ink))
                            .child(div().text_color(rgb(fp.muted)).child("•"))
                            .child(div().flex_1().min_w_0().child(item.to_owned()))
                            .into_any_element()
                    } else {
                        div()
                            .text_size(px(12.5))
                            .line_height(px(19.))
                            .text_color(rgb(fp.ink))
                            .child(trimmed.to_owned())
                            .into_any_element()
                    }
                })
                .collect(),
            _ => vec![
                div()
                    .text_size(px(12.5))
                    .text_color(rgb(fp.muted))
                    .child(t.upd_no_notes)
                    .into_any_element(),
            ],
        };

        let notes_box = div()
            .id("uc-release-notes")
            .w_full()
            .min_h(px(140.))
            .max_h(px(260.))
            .overflow_y_scroll()
            .p(px(14.))
            .rounded(px(10.))
            .bg(rgb(fp.rail))
            .border_1()
            .border_color(Hsla {
                a: 0.6,
                ..rgb(fp.edge).into()
            })
            .flex()
            .flex_col()
            .gap(px(3.))
            .children(notes_lines);

        // Collapsible "Previous Versions" section
        let history_section = if !history_releases.is_empty() {
            let open = self.update.history_open;
            let mut list = div()
                .pt(px(6.))
                .max_h(px(140.))
                .id("uc-history-list")
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(6.));
            for rel in history_releases.iter().take(12) {
                let snippet = rel
                    .body
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .map(|l| l.trim().trim_start_matches('#').trim())
                    .unwrap_or(t.upd_no_notes)
                    .to_owned();
                list = list.child(
                    div()
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(8.))
                        .bg(rgb(fp.rail))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(fp.ink))
                                        .child(rel.tag_name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(fp.muted))
                                        .child(rel.short_date().to_owned()),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(fp.muted))
                                .child(snippet),
                        ),
                );
            }
            Some(
                div()
                    .pt(px(8.))
                    .border_t_1()
                    .border_color(Hsla {
                        a: 0.5,
                        ..rgb(fp.edge).into()
                    })
                    .child(
                        Collapsible::new()
                            .open(open)
                            .child(
                                div()
                                    .id("uc-history-toggle")
                                    .w_full()
                                    .py(px(4.))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_size(px(12.5))
                                    .text_color(rgb(fp.muted))
                                    .on_click(cx.listener(|s, _, _, c| {
                                        s.update.history_open = !s.update.history_open;
                                        c.notify();
                                    }))
                                    .child(t.upd_history_versions)
                                    .child(
                                        icon(if open { "chevron" } else { "chevron-right" })
                                            .with_size(px(13.)),
                                    ),
                            )
                            .content(list),
                    ),
            )
        } else {
            None
        };

        // Inline error notice (if any)
        let err_notice = self
            .update
            .error
            .as_ref()
            .or(match &self.update.download {
                UpdateDownloadState::Error(e) => Some(e),
                _ => None,
            })
            .map(|msg| {
                UiInlineNotice::new("uc-error-notice", FeedbackTone::Error, msg.clone(), fp)
            });

        // Footer: left = source switcher, right = open release page + cancel + primary action
        let source_seg = UiSegmented::render(
            "uc-source-seg",
            &[
                (t.upd_source_github, crate::updater::UpdateSource::GitHub),
                (t.upd_source_cnb, crate::updater::UpdateSource::Cnb),
            ],
            self.prefs.update_source,
            fp,
            |s: &mut Self, src, _, c| s.set_update_source(src, c),
            window,
            cx,
        );

        let release_page_url = primary_release
            .as_ref()
            .map(|r| r.html_url.clone())
            .unwrap_or_else(|| self.prefs.update_source.releases_web_url().to_owned());

        let ready_banner = match &self.update.download {
            UpdateDownloadState::Ready { tag, .. } => {
                let ok_rgb = if fp.dark { 0x4ade80 } else { 0x15803d };
                Some(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(fp.ink))
                        .child(div().size(px(7.)).rounded_full().bg(rgb(ok_rgb)))
                        .child(format!("MarkVerse {tag} {}", t.upd_ready_to_restart_hint)),
                )
            }
            _ => None,
        };

        let is_downloading = matches!(
            self.update.download,
            UpdateDownloadState::Downloading { .. }
        );
        let primary_btn: AnyElement = match &self.update.download {
            UpdateDownloadState::Downloading {
                downloaded, total, ..
            } => {
                let label = if let Some(pct) = downloaded.saturating_mul(100).checked_div(*total) {
                    format!("{} {}%", t.upd_downloading_short, pct.min(100))
                } else {
                    format!("{}…", t.upd_downloading_short)
                };
                Button::new("uc-downloading-btn")
                    .primary()
                    .disabled(true)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(Spinner::new().xsmall())
                            .child(label),
                    )
                    .into_any_element()
            }
            UpdateDownloadState::Ready { .. } => Button::new("uc-restart-update-btn")
                .primary()
                .label(t.upd_restart_to_update)
                .on_click(cx.listener(|s, _, w, c| s.install_downloaded_update(w, c)))
                .into_any_element(),
            UpdateDownloadState::Installing => Button::new("uc-installing-btn")
                .primary()
                .disabled(true)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(Spinner::new().xsmall())
                        .child(t.upd_installing),
                )
                .into_any_element(),
            _ if latest_update.is_some() => Button::new("uc-download-install-btn")
                .primary()
                .label(t.upd_download_install)
                .on_click(cx.listener(|s, _, w, c| s.download_latest_update(w, c)))
                .into_any_element(),
            _ => Button::new("uc-recheck-btn")
                .outline()
                .disabled(self.update.checking)
                .label(t.upd_check_now)
                .on_click(cx.listener(|s, _, _, c| s.check_for_updates(c)))
                .into_any_element(),
        };

        let summary_text = if let Some(ref rel) = primary_release {
            format!(
                "MarkVerse {}  ·  {} v{}",
                rel.tag_name,
                t.upd_current_version,
                crate::updater::CURRENT_VERSION
            )
        } else {
            format!("MarkVerse v{}", crate::updater::CURRENT_VERSION)
        };

        let modal = div()
            .id("update-center-modal")
            .w(modal_w)
            .max_h(max_h)
            .bg(rgb(fp.paper))
            .border_1()
            .border_color(rgb(fp.edge))
            .rounded(px(14.))
            .shadow_lg()
            .overflow_hidden()
            .flex()
            .flex_col()
            .opacity(progress)
            .relative()
            .top(px(shift))
            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
            .on_scroll(|_, _, c| c.stop_propagation())
            // Header
            .child(
                div()
                    .px(px(20.))
                    .pt(px(16.))
                    .pb(px(12.))
                    .border_b_1()
                    .border_color(Hsla {
                        a: 0.5,
                        ..rgb(fp.edge).into()
                    })
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                div()
                                    .text_size(px(15.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(fp.ink))
                                    .child(t.upd_center_title),
                            )
                            .child(header_badge),
                    )
                    .child(
                        button("close-update-center", "close", t.set_close_tooltip, fp, cx)
                            .compact()
                            .quiet()
                            .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
                    ),
            )
            // Body
            .child(
                div()
                    .px(px(20.))
                    .py(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(rgb(fp.ink))
                                    .child(summary_text),
                            )
                            .when(
                                primary_release.as_ref().is_some_and(|r| r.prerelease),
                                |d| {
                                    d.child(
                                        div()
                                            .px(px(6.))
                                            .py(px(1.))
                                            .rounded(px(4.))
                                            .bg(fp.accent_soft(if fp.dark { 0.2 } else { 0.12 }))
                                            .text_size(px(10.5))
                                            .text_color(rgb(fp.accent))
                                            .child(t.upd_badge_beta),
                                    )
                                },
                            ),
                    )
                    .child(notes_box)
                    .when_some(ready_banner, |d, b| d.child(b))
                    .when_some(history_section, |d, h| d.child(h))
                    .when_some(err_notice, |d, n| d.child(n)),
            )
            // Footer
            .child(
                div()
                    .px(px(20.))
                    .py(px(12.))
                    .border_t_1()
                    .border_color(Hsla {
                        a: 0.5,
                        ..rgb(fp.edge).into()
                    })
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(fp.muted))
                                    .child(t.upd_source_label),
                            )
                            .child(source_seg),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                UiButton::new("uc-open-page", t.upd_open_release_page, fp)
                                    .scale(ButtonScale::Sm)
                                    .tone(ButtonTone::Secondary)
                                    .icon("link")
                                    .on_click(cx.listener(move |_, _, _, c| {
                                        c.open_url(&release_page_url);
                                    })),
                            )
                            .when(is_downloading, |d| {
                                d.child(
                                    Button::new("uc-cancel-dl")
                                        .ghost()
                                        .label(t.upd_cancel_download)
                                        .on_click(cx.listener(|s, _, _, c| {
                                            s.cancel_update_download(c);
                                        })),
                                )
                            })
                            .child(primary_btn),
                    ),
            );

        let weak = cx.entity().downgrade();
        div()
            .id("update-center-backdrop")
            .absolute()
            .inset_0()
            .bg(Hsla {
                h: 0.,
                s: 0.,
                l: 0.,
                a: (if p.dark { 0.48 } else { 0.24 }) * progress,
            })
            .flex()
            .items_center()
            .justify_center()
            .when(interactive, |d| {
                d.on_mouse_down(MouseButton::Left, move |_, w, c| {
                    let _ = weak.update(c, |s, c| s.dismiss(w, c));
                })
            })
            .child(modal)
            .into_any_element()
    }
}
