//! Internationalization (i18n) backed by GPUI Kit's `rust-i18n` workflow.
//!
//! All 5 locale catalogs live in `locales/{zh-CN,zh-TW,en,ja,ko}.yml` and are
//! compiled into the binary by `rust_i18n::i18n!("locales", fallback = "en")` in
//! `src/lib.rs`.
//!
//! Calling [`set_locale`] updates both the application's `rust-i18n` locale and
//! `gpui_kit::component::set_locale` so built-in GPUI Kit controls stay in sync.

use std::borrow::Cow;
use std::ops::Deref;
use std::sync::LazyLock;

use crate::preferences::{AiProviderPresetId, S3PresetId, UiLanguage};

/// Synchronize the active locale for both MarkVerse (`rust-i18n`) and GPUI Kit
/// components (`gpui_kit::component::set_locale`).
pub fn set_locale(lang: UiLanguage) {
    let code = lang.as_str();
    rust_i18n::set_locale(code);
    #[cfg(feature = "desktop")]
    gpui_kit::component::set_locale(code);
}

/// Look up a static translation key from the `rust-i18n` YAML catalog for `lang`.
#[inline]
pub fn tr(lang: UiLanguage, key: &'static str) -> &'static str {
    match crate::_rust_i18n_try_translate(lang.as_str(), key) {
        Some(Cow::Borrowed(s)) => s,
        _ => match crate::_rust_i18n_try_translate("en", key) {
            Some(Cow::Borrowed(s)) => s,
            _ => key,
        },
    }
}

/// Handle to the active locale's YAML-backed static strings and dynamic formatters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct I18n(pub UiLanguage);

/// Convenience constructor for [`I18n`].
#[inline]
pub const fn t(lang: UiLanguage) -> I18n {
    I18n(lang)
}

/// Active [`UiLanguage`] from `rust-i18n`'s thread-cached global locale.
#[inline]
pub fn current_lang() -> UiLanguage {
    UiLanguage::parse(&rust_i18n::locale()).unwrap_or(UiLanguage::ZhCn)
}

/// Handle to the active `rust-i18n` locale's YAML-backed strings and formatters.
#[inline]
pub fn current() -> I18n {
    I18n(current_lang())
}

macro_rules! define_strings {
    ($($field:ident),* $(,)?) => {
        /// Typed view over the `locales/*.yml` catalog loaded via `rust-i18n`.
        pub struct Strings {
            $(pub $field: &'static str,)*
        }

        impl Strings {
            fn load(lang: UiLanguage) -> Self {
                Self {
                    $($field: tr(lang, stringify!($field)),)*
                }
            }

            #[cfg(test)]
            const ALL_KEYS: &'static [&'static str] = &[$(stringify!($field),)*];
        }
    };
}

define_strings!(
    // Common actions & labels
    cancel,
    apply,
    close,
    close_esc,
    close_notice,
    close_toast,
    clear_input,
    copy,
    copied,
    create,
    delete,
    remove,
    retry,
    save,
    stop,
    send,
    active_badge,
    switch_hint,
    default_badge,
    custom_badge,
    // Native OS Menus, Dock & Jump List
    menu_settings,
    menu_quit,
    menu_file,
    menu_new_doc,
    menu_new_window,
    menu_new_window_desc,
    menu_open_doc,
    menu_open_folder,
    menu_save,
    menu_save_all,
    menu_save_as,
    menu_export,
    menu_export_html,
    menu_export_pdf,
    menu_export_docx,
    menu_export_image,
    export_fmt_pdf,
    export_fmt_docx,
    export_fmt_image,
    export_fmt_html,
    pdf_export_title,
    pdf_export_subtitle,
    pdf_page_size,
    pdf_margin,
    pdf_margin_compact,
    pdf_margin_normal,
    pdf_margin_wide,
    pdf_color_mode,
    pdf_color_light,
    pdf_color_theme,
    pdf_export_confirm,
    pdf_exporting,
    docx_exporting,
    notice_preview_pdf_disabled,
    notice_preview_docx_disabled,
    img_upload_failed_title,
    img_upload_failed_hint,
    img_upload_open_settings,
    img_upload_save_local,
    menu_close_doc,
    menu_edit,
    menu_undo,
    menu_redo,
    menu_cut,
    menu_copy,
    menu_paste,
    menu_select_all,
    menu_find_replace,
    menu_view,
    menu_toggle_sidebar,
    menu_ai_drawer,
    menu_toggle_source,
    menu_paragraph_focus,
    menu_typewriter,
    menu_command_palette,
    menu_format,
    menu_window,
    menu_help,
    menu_toggle_toolbar,
    menu_prev_tab,
    menu_next_tab,
    menu_zoom_in,
    menu_zoom_out,
    menu_zoom_reset,
    menu_shortcuts_help,
    jumplist_recent,
    // Titlebar, Tabs, Sidebar & Empty Workspace
    switch_to_write_mode,
    switch_to_preview_mode,
    switch_to_write_tooltip,
    switch_to_preview_tooltip,
    mode_write_short,
    mode_preview_short,
    collapse_sidebar,
    expand_sidebar,
    open_sidebar,
    new_document,
    ai_companion_chat,
    find_and_replace,
    appearance_light_click_dark,
    appearance_dark_click_system,
    appearance_system_click_light,
    settings,
    github_repo,
    close_unsaved_doc,
    close_doc,
    all_open_docs,
    expand_subdir,
    collapse_subdir,
    sidebar_opened,
    open_doc,
    sidebar_local_folder,
    new_note_here,
    refresh_folder,
    close_folder,
    close_folder_notice,
    loading_folder,
    folder_empty_md,
    folder_empty_hint,
    folder_tree_aria,
    folder_truncated_hint,
    sidebar_recent,
    change_folder,
    open_folder_ellipsis,
    recent_folders,
    recent_folders_tooltip,
    recent_folders_empty,
    browse_other_folder,
    clear_recent_folders,
    remove_recent_folder,
    collapse_toc,
    expand_toc,
    collapse_section,
    expand_section,
    empty_tagline,
    empty_start_writing,
    empty_open_file,
    empty_open_command_palette,
    empty_fulltext_search,
    recent_opened,
    // Format Toolbar & Status Bar
    fmt_bold,
    fmt_italic,
    fmt_strike,
    fmt_inline_code,
    fmt_highlight,
    fmt_h1,
    fmt_h2,
    fmt_h3,
    fmt_insert_block,
    fmt_edit_link,
    fmt_save_doc,
    status_no_open_doc,
    status_blank_doc,
    status_saving,
    status_conflict_save_copy,
    status_recovered_draft,
    status_draft_backed_up,
    status_unsaved,
    status_sample_memory,
    status_saved,
    status_new_doc,
    status_toggle_toc,
    status_toc_needs_heading,
    status_toc,
    status_preview_click_write,
    status_preview_badge,
    status_focus_tooltip,
    status_focus_short,
    status_typewriter_tooltip,
    status_typewriter_short,
    status_source_tooltip,
    status_source_short,
    // Search & Replace Panel
    search_prev_tooltip,
    search_next_tooltip,
    search_replace_btn,
    search_replace_all_btn,
    search_close_tooltip,
    search_case_tooltip,
    search_whole_word_label,
    search_whole_word_tooltip,
    search_regex_tooltip,
    search_in_selection_label,
    search_in_selection_tooltip,
    // Menus & Popovers (panels.rs)
    panel_view_and_file,
    mode_writing,
    mode_markdown_source,
    mode_preview,
    fullscreen_immersive,
    typewriter_center_mode,
    insert_block_ellipsis,
    export_themed_html,
    open_doc_ellipsis,
    save_as_ellipsis,
    recent_ellipsis,
    panel_insert_format,
    close_others,
    close_to_right,
    close_unmodified,
    panel_doc_actions,
    copy_full_path,
    save_this_doc,
    reload_from_disk,
    close_this_doc,
    close_other_tabs,
    close_right_tabs,
    close_all_unmodified_tabs,
    remove_recent_item,
    clear_recent_history,
    clear_recent_history_notice,
    recent_empty,
    recent_no_match,
    recent_search_aria,
    recent_clear,
    panel_edit_actions,
    edit_link_ellipsis,
    insert_table,
    insert_code_block,
    insert_hr,
    copy_as_html,
    folder_search_need_folder,
    folder_search_loading,
    folder_search_empty_query,
    folder_search_no_results,
    folder_search_title,
    folder_search_aria,
    kbd_select,
    kbd_open,
    kbd_run,
    palette_no_match,
    palette_aria,
    palette_hint_cmd,
    palette_hint_outline,
    palette_hint_doc,
    // Command Palette Categories & Titles
    cat_doc,
    cat_file,
    cat_recent,
    cat_outline,
    cat_command,
    cat_appearance,
    cat_theme,
    cmd_folder_search,
    cmd_disable_focus,
    cmd_enable_focus,
    cmd_disable_typewriter,
    cmd_enable_typewriter,
    cmd_insert_image,
    cmd_export_pdf,
    cmd_export_docx,
    cmd_export_image,
    cmd_print_browser,
    cmd_close_ai_drawer,
    cmd_open_ai_drawer,
    cmd_hide_toolbar,
    cmd_show_toolbar,
    cmd_toggle_source_wysiwyg,
    cmd_open_settings,
    cmd_appearance_light,
    cmd_appearance_dark,
    cmd_appearance_system,
    // Modal Dialogs
    dlg_reload_title,
    dlg_reload_body,
    dlg_continue_editing,
    dlg_reload_confirm,
    dlg_close_title,
    dlg_dont_save,
    dlg_error_title,
    dlg_retry_backup,
    dlg_back_to_edit,
    dlg_exit_title,
    dlg_exit_preview_body,
    dlg_exit_draft_body,
    dlg_exit_discard,
    dlg_exit_save_all,
    dlg_exit_keep_draft,
    dlg_link_title,
    dlg_link_text,
    dlg_link_url,
    dlg_link_remove,
    dlg_sidebar_file_title,
    dlg_new_folder_ellipsis,
    dlg_rename_ellipsis,
    dlg_reveal_in_explorer,
    dlg_copy_path,
    dlg_copy_file,
    dlg_delete_file_ellipsis,
    dlg_rename_title,
    dlg_rename_body,
    dlg_rename_label,
    dlg_rename_confirm,
    dlg_new_folder_title,
    dlg_new_folder_body,
    dlg_new_folder_label,
    dlg_new_folder_confirm,
    dlg_delete_title,
    dlg_delete_confirm,
    dlg_delete_unsaved_hint,
    dlg_new_file_title,
    dlg_new_file_body,
    dlg_new_file_label,
    dlg_code_lang_title,
    dlg_code_lang_body,
    dlg_copy_image_url,
    // Editor: ProseView, Writer, Slash, Bubble, Inline AI, Ghost Ink
    callout_note,
    callout_tip,
    callout_important,
    callout_warning,
    callout_caution,
    handle_ai_block,
    handle_insert_below,
    handle_insert_slash,
    handle_drag_reorder,
    task_mark_incomplete,
    task_mark_complete,
    ph_heading_1,
    ph_heading_2,
    ph_heading_3,
    ph_heading,
    ph_prose_empty,
    ph_code_empty,
    ph_legacy_empty,
    frontmatter_label,
    footnote_label,
    code_plain_text,
    code_set_language,
    code_continue_writing,
    table_ops_aria,
    table_row_above,
    table_row_below,
    table_row_delete,
    table_col_left,
    table_col_right,
    table_col_delete,
    table_delete,
    table_row_drag,
    table_col_drag,
    table_align_left,
    table_align_center,
    table_align_right,
    table_legacy_add_row,
    table_legacy_del_row,
    table_legacy_add_col,
    table_legacy_del_col,
    table_legacy_left,
    table_legacy_center,
    table_legacy_right,
    table_legacy_tab_hint,
    img_toolbar_aria,
    img_align_left,
    img_align_center,
    img_align_right,
    img_size_sm,
    img_size_sm_tip,
    img_size_md,
    img_size_md_tip,
    img_size_orig,
    img_size_orig_tip,
    img_zoom_tip,
    img_delete_tip,
    img_loading_remote,
    img_remote_disabled,
    img_load_this,
    img_retry_load,
    img_copy_link,
    img_unsupported_protocol,
    img_local_not_found,
    img_legacy_remote_disabled,
    img_legacy_local_not_found,
    img_default_alt,
    bubble_aria,
    bubble_magic_wand,
    slash_group_basic,
    slash_group_list,
    slash_group_insert,
    slash_no_match,
    slash_preview_h1,
    slash_preview_h2,
    slash_preview_h3,
    block_p_title,
    block_p_desc,
    block_h1_desc,
    block_h2_desc,
    block_h3_desc,
    block_ul_title,
    block_ul_desc,
    block_ol_title,
    block_ol_desc,
    block_quote_title,
    block_quote_desc,
    block_code_title,
    block_code_desc,
    block_task_title,
    block_task_desc,
    block_hr_title,
    block_hr_desc,
    block_table_title,
    block_table_desc,
    block_image_title,
    block_image_desc,
    block_ai_title,
    block_ai_desc,
    block_math_title,
    block_math_desc,
    block_mermaid_title,
    block_mermaid_desc,
    table_op_row_below,
    table_op_row_above,
    table_op_row_delete,
    table_op_col_right,
    table_op_col_left,
    table_op_col_delete,
    table_op_align_left,
    table_op_align_center,
    table_op_align_right,
    canvas_aria,
    hint_slash_insert,
    hint_command_palette,
    hint_focus,
    hint_typewriter,
    html_details_fallback,
    html_embed_video,
    html_embed_audio,
    html_embed_iframe,
    mermaid_click_edit,
    edit_source,
    copy_as_image,
    math_empty_placeholder,
    // Inline AI & Ghost Ink
    inline_ai_generate,
    inline_ai_optimize,
    inline_ai_input_aria,
    inline_ai_hint_enter,
    inline_ai_ph_draft,
    inline_ai_ph_edit,
    inline_ai_chip_draft,
    inline_ai_chip_draft_prompt,
    inline_ai_chip_outline,
    inline_ai_chip_outline_prompt,
    inline_ai_chip_table,
    inline_ai_chip_table_prompt,
    inline_ai_smart_tooltip,
    inline_ai_accept_tip,
    inline_ai_accept,
    inline_ai_append_tip,
    inline_ai_append,
    inline_ai_retry_variant,
    inline_ai_diff_tip,
    inline_ai_diff,
    inline_ai_refine,
    inline_ai_discard_tip,
    inline_ai_refine_aria,
    inline_ai_back,
    inline_ai_refine_hint,
    inline_ai_action_smart,
    inline_ai_action_polish,
    inline_ai_action_condense,
    inline_ai_action_expand,
    inline_ai_action_format,
    inline_ai_action_translate,
    inline_ai_action_fix_grammar,
    inline_ai_action_draft,
    inline_ai_chip_to_zh,
    inline_ai_chip_to_en,
    inline_ai_chip_condense_short,
    inline_ai_chip_fix_short,
    ghost_next_sentence,
    ghost_generating,
    ghost_accept_all,
    ghost_cancel,
    // AI Drawer
    ai_drawer_title,
    ai_drawer_config_tip,
    ai_drawer_new_chat,
    ai_drawer_close_tip,
    ai_drawer_welcome,
    ai_drawer_privacy_note,
    ai_starter_1_title,
    ai_starter_1_desc,
    ai_starter_1_prompt,
    ai_starter_2_title,
    ai_starter_2_desc,
    ai_starter_2_prompt,
    ai_starter_3_title,
    ai_starter_3_desc,
    ai_starter_3_prompt,
    ai_starter_4_title,
    ai_starter_4_desc,
    ai_starter_4_prompt,
    ai_reasoning_hide,
    ai_reasoning_show,
    ai_streaming_placeholder,
    ai_btn_insert,
    ai_btn_replace,
    ai_btn_new_note,
    ai_mode_edit,
    ai_mode_ask,
    ai_proposal_replace_doc,
    ai_proposal_replace_sel,
    ai_proposal_insert,
    ai_proposal_append,
    ai_proposal_generating,
    ai_proposal_apply,
    ai_proposal_applied,
    ai_proposal_reject,
    ai_proposal_rejected,
    ai_proposal_restore,
    ai_proposal_undo,
    ai_proposal_expand,
    ai_proposal_collapse,
    ai_proposal_diff,
    ai_diff_no_changes,
    ai_reasoning_thinking,
    notice_ai_replaced_doc,
    notice_ai_appended_doc,
    notice_ai_undone,
    notice_ai_rejected,
    ai_ctx_selection,
    ai_ctx_picker_title,
    ai_ctx_btn,
    ai_ctx_add_doc,
    ai_ctx_remove_aria,
    ai_chat_input_aria,
    ai_send_mode_enter_tip,
    ai_send_mode_mod_enter_tip,
    // Settings View
    set_tab_appearance,
    set_tab_appearance_sub,
    set_tab_typography,
    set_tab_typography_sub,
    set_tab_reading,
    set_tab_reading_sub,
    set_tab_writing,
    set_tab_writing_sub,
    set_tab_media,
    set_tab_media_sub,
    set_tab_ai,
    set_tab_ai_sub,
    set_tab_files,
    set_tab_files_sub,
    set_tab_updates,
    set_tab_updates_sub,
    set_sec_update_status,
    set_sec_update_config,
    set_sec_changelog,
    upd_current_version,
    upd_check_now,
    upd_checking,
    upd_up_to_date,
    upd_new_available,
    upd_download_install,
    upd_downloading,
    upd_ready_install,
    upd_open_folder,
    upd_open_release_page,
    upd_view_on_website,
    upd_source_label,
    upd_source_desc,
    upd_source_github,
    upd_source_cnb,
    upd_prerelease_label,
    upd_prerelease_desc,
    upd_badge_latest,
    upd_badge_current,
    upd_badge_beta,
    upd_empty_releases,
    upd_no_platform_asset,
    upd_no_notes,
    upd_center_title,
    upd_titlebar_pill,
    upd_one_available,
    upd_history_versions,
    upd_cancel_download,
    upd_downloading_short,
    upd_installing,
    upd_restart_to_update,
    upd_ready_to_restart_hint,
    upd_auto_check_label,
    upd_auto_check_desc,
    set_tab_general,
    set_tab_general_sub,
    set_tab_editor,
    set_tab_editor_sub,
    set_tab_shortcuts,
    set_tab_shortcuts_sub,
    set_sec_startup_window,
    set_sec_saving_files,
    set_sec_data_dirs,
    set_sec_editor_tabs,
    set_sec_editor_writing,
    set_sec_editor_reading_sidebar,
    set_startup_behavior,
    set_startup_behavior_desc,
    set_show_recent_docs,
    set_show_recent_docs_desc,
    set_startup_restore,
    set_startup_blank,
    set_close_behavior,
    set_close_behavior_desc,
    set_close_quit,
    set_close_minimize,
    set_global_hotkey,
    set_global_hotkey_desc,
    set_global_hotkey_conflict,
    set_global_hotkey_invalid,
    tray_show_hide,
    tray_new_document,
    tray_quit,
    set_autosave_blur,
    set_autosave_blur_desc,
    set_ext_change,
    set_ext_change_desc,
    set_ext_prompt,
    set_ext_auto_reload,
    set_open_config_dir,
    set_open_config_dir_desc,
    set_open_dir_btn,
    set_multi_tab,
    set_multi_tab_desc,
    sc_record_hint,
    sc_recording_prompt,
    sc_reset_one,
    sc_reset_all,
    sc_conflict_prefix,
    sc_occupied_badge,
    sc_quit_app,
    doc_info_created,
    doc_info_modified,
    doc_info_size,
    ctx_cut,
    ctx_copy,
    ctx_copy_plain,
    ctx_paste,
    ctx_paste_plain,
    ctx_select_all,
    ctx_insert_para_above,
    ctx_insert_para_below,
    ctx_insert_image,
    ctx_delete_block,
    ctx_ai_assist,
    set_reset_defaults,
    set_reset_tooltip,
    set_close_tooltip,
    set_appearance_mode,
    set_appearance_mode_desc,
    set_mode_light,
    set_mode_dark,
    set_mode_system,
    set_palette_light,
    set_palette_dark,
    set_custom_themes,
    set_custom_themes_desc,
    set_open_themes_dir,
    set_language,
    set_language_desc,
    set_sec_interface,
    set_ui_font,
    set_ui_font_desc,
    set_ui_scale,
    set_ui_scale_desc,
    set_dec_ui_size,
    set_inc_ui_size,
    set_sec_doc_fonts,
    set_prose_font,
    set_prose_font_desc,
    set_code_font,
    set_code_font_desc,
    set_preview_label,
    set_preview_sample,
    set_sec_size_rhythm,
    set_prose_size,
    set_prose_size_desc,
    set_dec_font_size,
    set_inc_font_size,
    set_line_height,
    set_line_height_desc,
    set_lh_compact,
    set_lh_comfortable,
    set_lh_relaxed,
    set_code_size,
    set_code_size_desc,
    set_dec_code_size,
    set_inc_code_size,
    set_code_ligatures,
    set_code_ligatures_desc,
    set_column_width,
    set_column_width_desc,
    set_col_narrow,
    set_col_standard,
    set_col_wide,
    set_col_full,
    set_table_col_width,
    set_table_col_width_desc,
    set_table_col_auto,
    set_table_col_equal,
    set_open_preview,
    set_open_preview_desc,
    set_reading_ribbon,
    set_reading_ribbon_desc,
    set_toc_auto,
    set_toc_auto_desc,
    set_toc_in_sidebar,
    set_toc_in_sidebar_desc,
    sidebar_tab_files,
    set_hide_md,
    set_hide_md_desc,
    set_prune_empty,
    set_prune_empty_desc,
    set_show_hidden,
    set_show_hidden_desc,
    set_auto_quiet,
    set_auto_quiet_desc,
    set_paragraph_focus,
    set_paragraph_focus_desc,
    set_typewriter,
    set_typewriter_desc,
    set_auto_pairs,
    set_auto_pairs_desc,
    set_tab_size,
    set_tab_size_desc,
    set_spaces_2,
    set_spaces_4,
    set_remote_images,
    set_remote_images_desc,
    set_img_storage,
    set_img_storage_desc,
    set_storage_local,
    set_storage_s3,
    set_storage_picgo,
    set_picgo_sec,
    set_picgo_url,
    set_picgo_url_hint,
    set_picgo_test_btn,
    set_naming_rule,
    set_naming_rule_desc,
    set_naming_ts_rand,
    set_naming_ts_orig,
    set_naming_orig,
    set_naming_uuid,
    set_naming_sha,
    set_local_layout,
    set_local_layout_desc,
    set_layout_adjacent,
    set_layout_same_dir,
    set_layout_date,
    set_layout_custom,
    set_img_preview_note,
    set_img_preview_file,
    set_custom_img_dir,
    set_custom_img_dir_desc,
    set_choose_folder,
    set_open_dir,
    set_path_preview,
    set_img_cache_title,
    set_img_cache_desc,
    set_open_cache,
    set_clear_cache,
    set_sec_s3,
    set_s3_provider,
    set_s3_provider_desc,
    set_s3_secret_saved,
    set_s3_prefix,
    set_s3_public_domain,
    set_s3_path_style,
    set_s3_path_style_desc,
    set_s3_fallback,
    set_s3_fallback_desc,
    set_s3_testing,
    set_s3_test_btn,
    set_ai_enable,
    set_ai_enable_desc,
    set_ai_disabled_notice,
    set_ai_sec_connection,
    set_ai_sec_models,
    set_ai_sec_writing,
    set_ai_provider,
    set_ai_provider_desc,
    set_ai_primary_model,
    set_ai_primary_model_desc,
    set_ai_fast_model,
    set_ai_fast_model_desc,
    set_ai_fetching,
    set_ai_fetch_models,
    set_ai_key_saved,
    set_ai_base_url,
    set_ai_base_url_desc,
    set_ai_reset_base_url,
    set_ai_temp,
    set_ai_temp_desc,
    set_ai_temp_precise,
    set_ai_temp_balanced,
    set_ai_temp_creative,
    set_ai_system_prompt,
    set_ai_system_prompt_desc,
    set_ai_testing,
    set_ai_test_btn,
    set_ai_sec_channels,
    set_ai_add_channel,
    set_ai_channel_name,
    set_ai_channel_name_ph,
    set_ai_channel_protocol,
    set_ai_channel_delete,
    set_ai_channel_enable,
    set_ai_channel_disabled_badge,
    set_ai_channel_primary_badge,
    set_ai_channel_fast_badge,
    set_ai_channel_models,
    set_ai_channel_models_empty,
    set_ai_add_model_ph,
    set_ai_add_model_btn,
    set_ai_filter_models_ph,
    set_ai_select_filtered,
    set_ai_clear_models,
    set_ai_quick_add_suggested,
    set_ai_key_unset,
    set_ai_no_channel_models,
    set_autosave,
    set_autosave_desc,
    set_line_ending,
    set_line_ending_desc,
    set_le_auto,
    set_file_assoc,
    set_file_assoc_desc,
    set_file_assoc_macos_desc,
    set_file_assoc_register,
    set_file_assoc_update,
    set_file_assoc_set_default,
    set_file_assoc_unregister,
    notice_file_assoc_registered,
    notice_file_assoc_unregistered,
    notice_preview_no_file_assoc,
    notice_macos_default_app_set,
    notice_macos_requires_app_bundle,
    set_sec_shortcuts,
    set_font_recommended,
    set_font_default_sans,
    set_font_editorial_serif,
    set_font_mono,
    set_ai_cloud_providers,
    set_ai_cli_providers,
    set_ai_local_custom,
    set_ai_cli_cmd,
    set_ai_cli_cmd_hint,
    set_ai_cli_detected,
    set_ai_cli_not_found,
    set_ai_cli_default_model,
    set_ai_same_as_primary,
    set_ai_recommended_models,
    set_popover_no_fonts,
    set_popover_no_models,
    set_popover_no_options,
    sc_command_palette,
    sc_folder_search,
    sc_new_doc,
    sc_open_doc,
    sc_save_doc,
    sc_find_replace,
    sc_toggle_sidebar,
    sc_ai_drawer,
    sc_inline_ai,
    sc_toggle_source,
    sc_export_html,
    sc_settings,
    sc_slash_menu,
    sc_paragraph_focus,
    sc_typewriter,
    // Input Placeholders
    ph_search,
    ph_replace,
    ph_entry_label,
    ph_entry_value,
    ph_folder_filter,
    ph_recent_filter,
    ph_command_query,
    ph_folder_search,
    ph_new_file_name,
    ph_font_search,
    ph_media_custom_dir,
    ph_s3_bucket,
    ph_s3_public_domain,
    ph_secret_keychain,
    ph_ai_system_prompt,
    ph_ai_chat_input,
    // Notices, Errors & Prompts
    notice_settings_reset,
    err_prefs_lock,
    err_prefs_not_loaded,
    notice_max_tabs,
    notice_saving_wait_close,
    notice_preview_in_memory,
    prompt_open_folder,
    prompt_open_markdown,
    notice_preview_no_disk_write,
    err_no_save_path,
    err_doc_changed_reopen,
    err_invalid_code_lang,
    err_invalid_link_label,
    err_invalid_link_url,
    err_invalid_folder_name,
    err_folder_exists,
    err_invalid_name,
    err_target_exists,
    notice_preview_no_themes_dir,
    notice_no_config_dir,
    err_invalid_file_name,
    notice_preview_no_pdf,
    notice_generating_pdf,
    notice_print_opened,
    err_print_url,
    notice_copied_html,
    notice_preview_copied_html,
    notice_copied_file_path,
    notice_copied_file,
    notice_copied_image,
    notice_save_before_copy_file,
    notice_copied_image_url,
    notice_copied_ai_reply,
    notice_ai_select_text_first,
    notice_ai_created_note,
    notice_ai_need_doc,
    notice_ai_preview_readonly,
    notice_ai_replaced_selection,
    notice_ai_inserted_caret,
    err_pdf_dest_exists,
    err_pdf_no_browser,
    err_pdf_temp_url,
    err_pdf_timeout,
    err_pdf_failed,
    err_image_timeout,
    err_image_failed,
    notice_exporting_image,
    notice_copied_long_image,
    // Knowledge Graph View
    graph_title,
    graph_search_placeholder,
    graph_loading,
    graph_empty_title,
    graph_empty_hint,
    graph_notes_unit,
    graph_links_unit,
    graph_scope_global,
    graph_scope_local,
    graph_show_tags,
    graph_show_orphans,
    graph_fit_view,
    graph_root_folder,
    graph_tag_label,
    graph_click_to_open,
    graph_need_folder,
    set_sec_experimental,
    set_tab_experimental_sub,
    set_exp_graph_view,
    set_exp_graph_view_desc,
    graph_expand,
    graph_dock,
    set_win_quicklook_title,
    set_win_quicklook_desc,
    set_win_quicklook_tray_warn,
    ql_conflict_keep,
    ql_conflict_quit_title,
    ql_conflict_quit_desc,
    ql_conflict_quit_confirm,
    ql_conflict_enable_title,
    ql_conflict_enable_desc,
    ql_conflict_enable_confirm,
    ql_open_in_editor,
    ql_hint_keys,
    err_pdf_file_in_use,
    err_recovery_no_dir,
    err_recovery_closing,
    err_recovery_secondary_window,
    notice_recovery_loading,
    prompt_choose_img_dir,
    notice_img_need_doc,
    notice_img_preview_readonly,
    prompt_choose_image,
    notice_img_unsupported_fmt,
    notice_img_importing,
    notice_img_saving_pasted,
    notice_probe_cancelled,
    err_nav_doc_edited,
    err_nav_edited_during_load,
    notice_preview_no_real_file,
    err_inline_ai_empty,
    // Export
    export_toc_title,
    ql_remote_image_hint,
    ql_local_image_hint,
    // Theme Family Names
    theme_paper,
    theme_warm,
    theme_mist,
    theme_sage,
    theme_graphite,
    theme_sakura,
    theme_lavender,
    theme_amber,
    // Read-only / Reading mode polish
    mode_readonly_badge,
    readonly_typing_hint,
    bubble_ask_ai,
    bubble_edit_mode,
    fmt_underline,
    fmt_inline_math,
    fmt_text_color,
    fmt_bg_color,
    reset,
    // AI Conversation History
    ai_history_tip,
    ai_history_title,
    ai_history_search_ph,
    ai_history_filter_all,
    ai_history_filter_doc,
    ai_history_group_pinned,
    ai_history_group_today,
    ai_history_group_yesterday,
    ai_history_group_week,
    ai_history_group_earlier,
    ai_history_empty,
    ai_history_empty_doc,
    ai_history_no_match,
    ai_history_untitled,
    ai_history_pin,
    ai_history_unpin,
    ai_history_rename,
    ai_history_rename_title,
    ai_history_rename_ph,
    ai_history_delete,
    ai_history_clear_all,
    ai_history_clear_confirm_title,
    ai_history_clear_confirm_body,
    ai_history_back,
    ai_history_switch_new,
    ai_history_switch_resume,
    ai_history_switch_stay,
    ai_history_doc_mismatch_warn,
    ai_history_deleted,
    ai_history_cleared,
    ai_history_renamed,
    set_ai_sec_history,
    set_ai_save_history,
    set_ai_save_history_desc,
    set_ai_history_storage,
    set_ai_clear_history,
    ai_history_disabled_notice,
    ai_history_open_settings,
);

static ZH_CN: LazyLock<Strings> = LazyLock::new(|| Strings::load(UiLanguage::ZhCn));
static ZH_TW: LazyLock<Strings> = LazyLock::new(|| Strings::load(UiLanguage::ZhTw));
static EN: LazyLock<Strings> = LazyLock::new(|| Strings::load(UiLanguage::En));
static JA: LazyLock<Strings> = LazyLock::new(|| Strings::load(UiLanguage::Ja));
static KO: LazyLock<Strings> = LazyLock::new(|| Strings::load(UiLanguage::Ko));

/// Direct lookup of the cached [`Strings`] table backed by `locales/*.yml`.
#[inline]
pub fn strings(lang: UiLanguage) -> &'static Strings {
    match lang {
        UiLanguage::ZhCn => &ZH_CN,
        UiLanguage::ZhTw => &ZH_TW,
        UiLanguage::En => &EN,
        UiLanguage::Ja => &JA,
        UiLanguage::Ko => &KO,
    }
}

impl Deref for I18n {
    type Target = Strings;

    #[inline]
    fn deref(&self) -> &Self::Target {
        strings(self.0)
    }
}

impl I18n {
    /// Localized theme display name for built-in theme family IDs.
    pub fn theme_name(self, id: &str, fallback_zh: &str, fallback_en: &str) -> String {
        match id {
            "paper" => self.theme_paper.to_owned(),
            "warm" => self.theme_warm.to_owned(),
            "mist" => self.theme_mist.to_owned(),
            "sage" => self.theme_sage.to_owned(),
            "graphite" => self.theme_graphite.to_owned(),
            "sakura" => self.theme_sakura.to_owned(),
            "lavender" => self.theme_lavender.to_owned(),
            "amber" => self.theme_amber.to_owned(),
            _ => match self.0 {
                UiLanguage::ZhCn | UiLanguage::ZhTw => fallback_zh.to_owned(),
                UiLanguage::En | UiLanguage::Ja | UiLanguage::Ko => {
                    if fallback_en.is_empty() {
                        fallback_zh.to_owned()
                    } else {
                        fallback_en.to_owned()
                    }
                }
            },
        }
    }

    /// Localized AI provider preset display name.
    pub fn ai_preset_label(self, id: AiProviderPresetId) -> &'static str {
        match (id, self.0) {
            (AiProviderPresetId::DeepSeek, _) => "DeepSeek",
            (AiProviderPresetId::OpenAi, _) => "OpenAI",
            (AiProviderPresetId::Anthropic, _) => "Claude",
            (AiProviderPresetId::Gemini, _) => "Gemini",
            (AiProviderPresetId::Qwen, UiLanguage::ZhCn) => "通义千问",
            (AiProviderPresetId::Qwen, UiLanguage::ZhTw) => "通義千問 (Qwen)",
            (AiProviderPresetId::Qwen, _) => "Qwen",
            (AiProviderPresetId::Moonshot, _) => "Kimi",
            (AiProviderPresetId::OpenRouter, _) => "OpenRouter",
            (AiProviderPresetId::Ollama, UiLanguage::ZhCn) => "Ollama 本地",
            (AiProviderPresetId::Ollama, UiLanguage::ZhTw) => "Ollama 本機",
            (AiProviderPresetId::Ollama, UiLanguage::En) => "Ollama Local",
            (AiProviderPresetId::Ollama, UiLanguage::Ja) => "Ollama ローカル",
            (AiProviderPresetId::Ollama, UiLanguage::Ko) => "Ollama 로컬",
            (AiProviderPresetId::ClaudeCli, _) => "Claude Code CLI",
            (AiProviderPresetId::CodexCli, _) => "Codex CLI",
            (AiProviderPresetId::GeminiCli, _) => "Gemini CLI",
            (AiProviderPresetId::AntigravityCli, _) => "Antigravity CLI",
            (AiProviderPresetId::OpenCodeCli, _) => "OpenCode CLI",
            (AiProviderPresetId::Custom, UiLanguage::ZhCn) => "自定义兼容",
            (AiProviderPresetId::Custom, UiLanguage::ZhTw) => "自訂相容",
            (AiProviderPresetId::Custom, UiLanguage::En) => "Custom OpenAI",
            (AiProviderPresetId::Custom, UiLanguage::Ja) => "カスタム (OpenAI互換)",
            (AiProviderPresetId::Custom, UiLanguage::Ko) => "사용자 지정 (OpenAI 호환)",
        }
    }

    /// Localized S3 provider preset display name.
    pub fn s3_preset_label(self, id: S3PresetId) -> &'static str {
        match (id, self.0) {
            (S3PresetId::CloudflareR2, _) => "Cloudflare R2",
            (S3PresetId::AliyunOss, UiLanguage::ZhCn) => "阿里云 OSS",
            (S3PresetId::AliyunOss, UiLanguage::ZhTw) => "阿里雲 OSS",
            (S3PresetId::AliyunOss, _) => "Aliyun OSS",
            (S3PresetId::TencentCos, UiLanguage::ZhCn) => "腾讯云 COS",
            (S3PresetId::TencentCos, UiLanguage::ZhTw) => "騰訊雲 COS",
            (S3PresetId::TencentCos, _) => "Tencent COS",
            (S3PresetId::AwsS3, _) => "AWS S3",
            (S3PresetId::MinioCustom, UiLanguage::ZhCn) => "MinIO / 自定义",
            (S3PresetId::MinioCustom, UiLanguage::ZhTw) => "MinIO / 自訂",
            (S3PresetId::MinioCustom, UiLanguage::En) => "MinIO / Custom",
            (S3PresetId::MinioCustom, UiLanguage::Ja) => "MinIO / カスタム",
            (S3PresetId::MinioCustom, UiLanguage::Ko) => "MinIO / 사용자 지정",
        }
    }

    pub fn untitled_md(self, id: usize) -> String {
        match self.0 {
            UiLanguage::ZhCn | UiLanguage::ZhTw => format!("未命名 {id}.md"),
            UiLanguage::En => format!("Untitled {id}.md"),
            UiLanguage::Ja => format!("無題 {id}.md"),
            UiLanguage::Ko => format!("제목 없음 {id}.md"),
        }
    }

    pub fn recovered_draft_name(self, name: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("{name} (恢复草稿)"),
            UiLanguage::ZhTw => format!("{name} (復原草稿)"),
            UiLanguage::En => format!("{name} (Recovered)"),
            UiLanguage::Ja => format!("{name} (復元下書き)"),
            UiLanguage::Ko => format!("{name} (복구된 초안)"),
        }
    }

    pub fn main_menu_tooltip(self, shortcut: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("主菜单与视图 ({shortcut} 命令面板)"),
            UiLanguage::ZhTw => format!("主選單與檢視 ({shortcut} 命令面板)"),
            UiLanguage::En => format!("Menu & View ({shortcut} Command Palette)"),
            UiLanguage::Ja => format!("メニューと表示 ({shortcut} コマンドパレット)"),
            UiLanguage::Ko => format!("메뉴 및 보기 ({shortcut} 명령 팔레트)"),
        }
    }

    pub fn opened_docs_title(self, count: usize) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("已打开文档 · {count}"),
            UiLanguage::ZhTw => format!("已開啟文件 · {count}"),
            UiLanguage::En => format!("Open Documents · {count}"),
            UiLanguage::Ja => format!("開いているドキュメント · {count}"),
            UiLanguage::Ko => format!("열린 문서 · {count}"),
        }
    }

    pub fn words_count(self, words: usize, latin_dominant: bool) -> String {
        match self.0 {
            UiLanguage::ZhCn => {
                if latin_dominant {
                    format!("{words} 词")
                } else {
                    format!("{words} 字")
                }
            }
            UiLanguage::ZhTw => {
                if latin_dominant {
                    format!("{words} 詞")
                } else {
                    format!("{words} 字")
                }
            }
            UiLanguage::En => {
                if words == 1 {
                    "1 word".into()
                } else {
                    format!("{words} words")
                }
            }
            UiLanguage::Ja => format!("{words} 文字"),
            UiLanguage::Ko => format!("{words} 단어"),
        }
    }

    pub fn word_stats_tooltip(
        self,
        words: usize,
        cjk: usize,
        latin: usize,
        chars_no_space: usize,
        read_minutes: usize,
    ) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!(
                "字数：{words}（中文 {cjk} · 英文词 {latin}）· 非空字符 {chars_no_space} · 预计阅读 {read_minutes} 分钟"
            ),
            UiLanguage::ZhTw => format!(
                "字數：{words}（中文 {cjk} · 英文詞 {latin}）· 非空字元 {chars_no_space} · 預計閱讀 {read_minutes} 分鐘"
            ),
            UiLanguage::En => format!(
                "Words: {words} (CJK {cjk} · Latin {latin}) · Characters: {chars_no_space} · Est. {read_minutes} min read"
            ),
            UiLanguage::Ja => format!(
                "合計: {words}（日本語/CJK {cjk} · 英単語 {latin}）· 空白除く {chars_no_space} 文字 · 読了目安 約{read_minutes}分"
            ),
            UiLanguage::Ko => format!(
                "단어/글자: {words} (CJK {cjk} · 영문 {latin}) · 공백 제외 {chars_no_space}자 · 예상 읽기 {read_minutes}분"
            ),
        }
    }

    pub fn read_minutes_short(self, mins: usize) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("约 {mins} 分钟"),
            UiLanguage::ZhTw => format!("約 {mins} 分鐘"),
            UiLanguage::En => format!("~{mins} min"),
            UiLanguage::Ja => format!("約 {mins} 分"),
            UiLanguage::Ko => format!("약 {mins}분"),
        }
    }

    pub fn line_number(self, line: usize) -> String {
        match self.0 {
            UiLanguage::ZhCn | UiLanguage::ZhTw => format!("第 {line} 行"),
            UiLanguage::En => format!("Ln {line}"),
            UiLanguage::Ja => format!("{line} 行目"),
            UiLanguage::Ko => format!("{line}행"),
        }
    }

    pub fn close_unsaved_body(self, name: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("“{name}”有尚未保存的修改。关闭后，这些修改将丢失。"),
            UiLanguage::ZhTw => format!("「{name}」有尚未儲存的變更。關閉後，這些變更將會遺失。"),
            UiLanguage::En => {
                format!("\"{name}\" has unsaved changes that will be lost if closed.")
            }
            UiLanguage::Ja => {
                format!("「{name}」には未保存の変更があります。閉じると変更は失われます。")
            }
            UiLanguage::Ko => format!(
                "\"{name}\"에 저장되지 않은 변경 사항이 있습니다. 닫으면 변경 사항이 손실됩니다."
            ),
        }
    }

    pub fn delete_confirm_body(self, name: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => {
                if cfg!(target_os = "macos") {
                    format!("确定要将「{name}」移到废纸篓吗？你可以随时在废纸篓中还原。")
                } else {
                    format!("确定要将「{name}」移到回收站吗？你可以随时在回收站中还原。")
                }
            }
            UiLanguage::ZhTw => {
                if cfg!(target_os = "macos") {
                    format!("確定要將「{name}」移至垃圾桶嗎？你可以隨時從垃圾桶還原。")
                } else {
                    format!("確定要將「{name}」移至資源回收筒嗎？你可以隨時從資源回收筒還原。")
                }
            }
            UiLanguage::En => {
                if cfg!(target_os = "macos") {
                    format!("Move \"{name}\" to Trash? You can restore it later from Trash.")
                } else {
                    format!(
                        "Move \"{name}\" to the Recycle Bin? You can restore it later if needed."
                    )
                }
            }
            UiLanguage::Ja => {
                format!("「{name}」をゴミ箱に移動しますか？後から復元できます。")
            }
            UiLanguage::Ko => {
                format!("\"{name}\"을(를) 휴지통으로 이동하시겠습니까? 나중에 복원할 수 있습니다.")
            }
        }
    }

    pub fn switch_theme_cmd(self, name: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("切换配色主题：{name}"),
            UiLanguage::ZhTw => format!("切換配色主題：{name}"),
            UiLanguage::En => format!("Switch theme: {name}"),
            UiLanguage::Ja => format!("テーマを切り替え：{name}"),
            UiLanguage::Ko => format!("테마 전환: {name}"),
        }
    }

    pub fn kept_dirty_tabs(self, count: usize, others_closed: bool) -> String {
        match (self.0, others_closed) {
            (UiLanguage::ZhCn, false) => format!("已保留 {count} 个有未保存修改的文档"),
            (UiLanguage::ZhCn, true) => format!("已保留 {count} 个未保存文档，其余已关闭"),
            (UiLanguage::ZhTw, false) => format!("已保留 {count} 個有未儲存變更的文件"),
            (UiLanguage::ZhTw, true) => format!("已保留 {count} 個未儲存文件，其餘已關閉"),
            (UiLanguage::En, false) => format!("Kept {count} unsaved document(s)"),
            (UiLanguage::En, true) => format!("Kept {count} unsaved document(s); closed others"),
            (UiLanguage::Ja, false) => format!("未保存のドキュメント {count} 件を保持しました"),
            (UiLanguage::Ja, true) => format!("未保存の {count} 件を残し、他を閉じました"),
            (UiLanguage::Ko, false) => format!("저장되지 않은 문서 {count}개를 유지했습니다"),
            (UiLanguage::Ko, true) => {
                format!("저장되지 않은 문서 {count}개를 남기고 나머지를 닫았습니다")
            }
        }
    }

    pub fn save_all_notice(self, saved: usize, untitled: usize) -> String {
        match (self.0, saved > 0, untitled > 0) {
            (UiLanguage::ZhCn, true, true) => {
                format!("已保存 {saved} 个文档，另有 {untitled} 个未命名草稿需手动另存为")
            }
            (UiLanguage::ZhCn, false, true) => {
                format!("有 {untitled} 个未命名草稿需手动另存为")
            }
            (UiLanguage::ZhCn, true, false) => format!("已保存全部 {saved} 个文档"),
            (UiLanguage::ZhTw, true, true) => {
                format!("已儲存 {saved} 個文件，另有 {untitled} 個未命名草稿需手動另存新檔")
            }
            (UiLanguage::ZhTw, false, true) => {
                format!("有 {untitled} 個未命名草稿需手動另存新檔")
            }
            (UiLanguage::ZhTw, true, false) => format!("已儲存全部 {saved} 個文件"),
            (UiLanguage::En, true, true) => {
                format!("Saved {saved} file(s); {untitled} untitled draft(s) require Save As")
            }
            (UiLanguage::En, false, true) => {
                format!("{untitled} untitled draft(s) require Save As")
            }
            (UiLanguage::En, true, false) => format!("Saved all {saved} file(s)"),
            (UiLanguage::Ja, true, true) => {
                format!(
                    "{saved} 件保存しました（無題 {untitled} 件は名前を付けて保存してください）"
                )
            }
            (UiLanguage::Ja, false, true) => {
                format!("無題のドキュメント {untitled} 件は名前を付けて保存してください")
            }
            (UiLanguage::Ja, true, false) => format!("{saved} 件すべて保存しました"),
            (UiLanguage::Ko, true, true) => {
                format!("{saved}개 저장됨 (제목 없는 초안 {untitled}개는 직접 저장 필요)")
            }
            (UiLanguage::Ko, false, true) => {
                format!("제목 없는 초안 {untitled}개는 직접 저장해야 합니다")
            }
            (UiLanguage::Ko, true, false) => format!("{saved}개 문서를 모두 저장했습니다"),
            (_, false, false) => String::new(),
        }
    }

    pub fn recent_relative_time(self, viewed_at_unix: i64, now_unix: i64) -> String {
        let diff = now_unix.saturating_sub(viewed_at_unix).max(0);
        if diff < 60 {
            return match self.0 {
                UiLanguage::ZhCn => "刚刚".into(),
                UiLanguage::ZhTw => "剛剛".into(),
                UiLanguage::En => "now".into(),
                UiLanguage::Ja => "たった今".into(),
                UiLanguage::Ko => "방금".into(),
            };
        }
        if diff < 3_600 {
            let mins = diff / 60;
            return match self.0 {
                UiLanguage::ZhCn | UiLanguage::ZhTw | UiLanguage::Ja => format!("{mins}分前"),
                UiLanguage::En => format!("{mins}m"),
                UiLanguage::Ko => format!("{mins}분 전"),
            };
        }
        if diff < 86_400 {
            let hours = diff / 3_600;
            return match self.0 {
                UiLanguage::ZhCn => format!("{hours}小时前"),
                UiLanguage::ZhTw => format!("{hours}小時前"),
                UiLanguage::En => format!("{hours}h"),
                UiLanguage::Ja => format!("{hours}時間前"),
                UiLanguage::Ko => format!("{hours}시간 전"),
            };
        }

        use chrono::{Datelike, Local};
        let viewed_local =
            chrono::DateTime::from_timestamp(viewed_at_unix, 0).map(|dt| dt.with_timezone(&Local));
        let now_local =
            chrono::DateTime::from_timestamp(now_unix, 0).map(|dt| dt.with_timezone(&Local));

        if let (Some(viewed), Some(now)) = (viewed_local, now_local) {
            let day_diff = (now.date_naive() - viewed.date_naive()).num_days();
            if day_diff <= 1 {
                return match self.0 {
                    UiLanguage::ZhCn | UiLanguage::ZhTw => "昨天".into(),
                    UiLanguage::En => "1d".into(),
                    UiLanguage::Ja => "昨日".into(),
                    UiLanguage::Ko => "어제".into(),
                };
            }
            if day_diff < 7 {
                return match self.0 {
                    UiLanguage::ZhCn | UiLanguage::ZhTw => format!("{day_diff}天前"),
                    UiLanguage::En => format!("{day_diff}d"),
                    UiLanguage::Ja => format!("{day_diff}日前"),
                    UiLanguage::Ko => format!("{day_diff}일 전"),
                };
            }
            if viewed.year() == now.year() {
                return viewed.format("%m/%d").to_string();
            }
            return viewed.format("%y/%m/%d").to_string();
        }

        let days = diff / 86_400;
        match self.0 {
            UiLanguage::ZhCn | UiLanguage::ZhTw => format!("{days}天前"),
            UiLanguage::En => format!("{days}d"),
            UiLanguage::Ja => format!("{days}日前"),
            UiLanguage::Ko => format!("{days}일 전"),
        }
    }

    pub fn recent_viewed_tooltip(self, display_path: &str, viewed_at_unix: Option<i64>) -> String {
        let Some(ts) = viewed_at_unix.and_then(std::num::NonZeroI64::new) else {
            return display_path.to_owned();
        };
        let formatted = crate::storage::format_timestamp(ts);
        if formatted.is_empty() {
            return display_path.to_owned();
        }
        match self.0 {
            UiLanguage::ZhCn => format!("{display_path}\n上次浏览：{formatted}"),
            UiLanguage::ZhTw => format!("{display_path}\n上次瀏覽：{formatted}"),
            UiLanguage::En => format!("{display_path}\nLast viewed: {formatted}"),
            UiLanguage::Ja => format!("{display_path}\n最終閲覧：{formatted}"),
            UiLanguage::Ko => format!("{display_path}\n최근 열람: {formatted}"),
        }
    }

    pub fn notice_recent_missing(self, name: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("「{name}」已不存在，已从最近浏览中移除"),
            UiLanguage::ZhTw => format!("「{name}」已不存在，已從最近瀏覽中移除"),
            UiLanguage::En => format!("\"{name}\" no longer exists and was removed from Recents"),
            UiLanguage::Ja => format!("「{name}」は見つからないため、最近の項目から削除しました"),
            UiLanguage::Ko => format!("'{name}' 파일이 없어 최근 목록에서 제거했습니다"),
        }
    }

    pub fn notice_recent_folder_missing(self, name: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("文件夹「{name}」已不存在，已从历史记录中移除"),
            UiLanguage::ZhTw => format!("資料夾「{name}」已不存在，已從歷史記錄中移除"),
            UiLanguage::En => {
                format!("Folder \"{name}\" no longer exists and was removed from history")
            }
            UiLanguage::Ja => {
                format!("フォルダ「{name}」は見つからないため、履歴から削除しました")
            }
            UiLanguage::Ko => format!("폴더 '{name}'이(가) 없어 기록에서 제거했습니다"),
        }
    }

    pub fn prefs_load_error(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("未加载外观设置：{err}"),
            UiLanguage::ZhTw => format!("未載入外觀設定：{err}"),
            UiLanguage::En => format!("Failed to load preferences: {err}"),
            UiLanguage::Ja => format!("設定を読み込めませんでした：{err}"),
            UiLanguage::Ko => format!("설정을 불러오지 못했습니다: {err}"),
        }
    }

    pub fn prefs_save_error(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("外观已应用，但未能保存设置：{err}"),
            UiLanguage::ZhTw => format!("外觀已套用，但未能儲存設定：{err}"),
            UiLanguage::En => format!("Changes applied, but failed to save settings: {err}"),
            UiLanguage::Ja => format!("変更は適用されましたが、設定の保存に失敗しました：{err}"),
            UiLanguage::Ko => format!("변경 사항이 적용되었으나 설정 저장에 실패했습니다: {err}"),
        }
    }

    pub fn open_doc_error(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("无法打开文档：{err}"),
            UiLanguage::ZhTw => format!("無法開啟文件：{err}"),
            UiLanguage::En => format!("Could not open document: {err}"),
            UiLanguage::Ja => format!("ドキュメントを開けませんでした：{err}"),
            UiLanguage::Ko => format!("문서를 열 수 없습니다: {err}"),
        }
    }

    pub fn read_folder_error(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("无法读取文件夹：{err}"),
            UiLanguage::ZhTw => format!("無法讀取資料夾：{err}"),
            UiLanguage::En => format!("Could not read folder: {err}"),
            UiLanguage::Ja => format!("フォルダを読み込めませんでした：{err}"),
            UiLanguage::Ko => format!("폴더를 읽을 수 없습니다: {err}"),
        }
    }

    pub fn save_failed_error(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => {
                format!("保存没有完成：{err}\n\n修改仍在编辑器中。可返回继续编辑，或另存为新文件。")
            }
            UiLanguage::ZhTw => {
                format!("儲存未完成：{err}\n\n變更仍在編輯器中。可返回繼續編輯，或另存為新檔案。")
            }
            UiLanguage::En => format!(
                "Save failed: {err}\n\nYour edits are still in the editor. Return to keep editing or use Save As."
            ),
            UiLanguage::Ja => format!(
                "保存を完了できませんでした：{err}\n\n編集内容はエディタに残っています。編集を続けるか「名前を付けて保存」をお試しください。"
            ),
            UiLanguage::Ko => format!(
                "저장을 완료하지 못했습니다: {err}\n\n편집 내용은 에디터에 그대로 남아 있습니다. 계속 편집하거나 다른 이름으로 저장하세요."
            ),
        }
    }

    pub fn visual_parse_fallback(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("当前文档暂不支持可视化解析，已保持源码模式（{err}）"),
            UiLanguage::ZhTw => format!("目前文件暫不支援視覺化解析，已維持原始碼模式（{err}）"),
            UiLanguage::En => {
                format!("Visual view unavailable for this document; stayed in Source mode ({err})")
            }
            UiLanguage::Ja => format!(
                "このドキュメントはビジュアル表示に対応していないため、ソースモードを維持しました（{err}）"
            ),
            UiLanguage::Ko => {
                format!("이 문서는 비주얼 보기를 지원하지 않아 소스 모드를 유지합니다 ({err})")
            }
        }
    }

    pub fn folder_created(self, name: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("已创建文件夹：{name}"),
            UiLanguage::ZhTw => format!("已建立資料夾：{name}"),
            UiLanguage::En => format!("Created folder: {name}"),
            UiLanguage::Ja => format!("フォルダを作成しました：{name}"),
            UiLanguage::Ko => format!("폴더를 만들었습니다: {name}"),
        }
    }

    pub fn folder_create_failed(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("创建文件夹失败：{err}"),
            UiLanguage::ZhTw => format!("建立資料夾失敗：{err}"),
            UiLanguage::En => format!("Failed to create folder: {err}"),
            UiLanguage::Ja => format!("フォルダの作成に失敗しました：{err}"),
            UiLanguage::Ko => format!("폴더 생성 실패: {err}"),
        }
    }

    pub fn renamed_to(self, name: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("已重命名为：{name}"),
            UiLanguage::ZhTw => format!("已重新命名為：{name}"),
            UiLanguage::En => format!("Renamed to: {name}"),
            UiLanguage::Ja => format!("名前を変更しました：{name}"),
            UiLanguage::Ko => format!("이름을 변경했습니다: {name}"),
        }
    }

    pub fn move_failed(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("移动失败：{err}"),
            UiLanguage::ZhTw => format!("移動失敗：{err}"),
            UiLanguage::En => format!("Move failed: {err}"),
            UiLanguage::Ja => format!("移動に失敗しました：{err}"),
            UiLanguage::Ko => format!("이동 실패: {err}"),
        }
    }

    pub fn rename_failed(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("重命名失败：{err}"),
            UiLanguage::ZhTw => format!("重新命名失敗：{err}"),
            UiLanguage::En => format!("Rename failed: {err}"),
            UiLanguage::Ja => format!("名前の変更に失敗しました：{err}"),
            UiLanguage::Ko => format!("이름 변경 실패: {err}"),
        }
    }

    pub fn create_themes_dir_failed(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("无法创建主题目录：{err}"),
            UiLanguage::ZhTw => format!("無法建立主題資料夾：{err}"),
            UiLanguage::En => format!("Could not create themes folder: {err}"),
            UiLanguage::Ja => format!("テーマフォルダを作成できませんでした：{err}"),
            UiLanguage::Ko => format!("테마 폴더를 만들 수 없습니다: {err}"),
        }
    }

    pub fn deleted_file(self, name: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("已删除：{name}"),
            UiLanguage::ZhTw => format!("已刪除：{name}"),
            UiLanguage::En => format!("Deleted: {name}"),
            UiLanguage::Ja => format!("削除しました：{name}"),
            UiLanguage::Ko => format!("삭제됨: {name}"),
        }
    }

    pub fn deleted_file_kept_draft(self, name: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("已将 {name} 移至回收站（未保存修改已保留为草稿）"),
            UiLanguage::ZhTw => format!("已將 {name} 移至垃圾桶（未儲存修改已保留為草稿）"),
            UiLanguage::En => format!("Moved {name} to Trash (unsaved edits kept as draft)"),
            UiLanguage::Ja => {
                format!("{name} をゴミ箱へ移動しました（未保存の変更は下書きとして保持）")
            }
            UiLanguage::Ko => {
                format!(
                    "{name}을(를) 휴지통으로 이동했습니다(저장되지 않은 변경 사항은 초안으로 유지)"
                )
            }
        }
    }

    pub fn delete_file_failed(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("删除文件失败：{err}"),
            UiLanguage::ZhTw => format!("刪除檔案失敗：{err}"),
            UiLanguage::En => format!("Failed to delete file: {err}"),
            UiLanguage::Ja => format!("ファイルの削除に失敗しました：{err}"),
            UiLanguage::Ko => format!("파일 삭제 실패: {err}"),
        }
    }

    pub fn create_file_failed(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("无法创建文件：{err}"),
            UiLanguage::ZhTw => format!("無法建立檔案：{err}"),
            UiLanguage::En => format!("Could not create file: {err}"),
            UiLanguage::Ja => format!("ファイルを作成できませんでした：{err}"),
            UiLanguage::Ko => format!("파일을 만들 수 없습니다: {err}"),
        }
    }

    pub fn footnote_not_found(self, id: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("未找到脚注定义 [^{id}]"),
            UiLanguage::ZhTw => format!("找不到註腳定義 [^{id}]"),
            UiLanguage::En => format!("Footnote definition [^{id}] not found"),
            UiLanguage::Ja => format!("脚注定義 [^{id}] が見つかりません"),
            UiLanguage::Ko => format!("각주 정의 [^{id}]을(를) 찾을 수 없습니다"),
        }
    }

    pub fn heading_not_found(self, query: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("当前文档未找到标题「{query}」"),
            UiLanguage::ZhTw => format!("目前文件找不到標題「{query}」"),
            UiLanguage::En => format!("Heading \"{query}\" not found in this document"),
            UiLanguage::Ja => format!("現在のドキュメントに見出し「{query}」が見つかりません"),
            UiLanguage::Ko => format!("현재 문서에서 제목 \"{query}\"을(를) 찾을 수 없습니다"),
        }
    }

    pub fn target_doc_not_found(self, name: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("未找到目标文档：{name}"),
            UiLanguage::ZhTw => format!("找不到目標文件：{name}"),
            UiLanguage::En => format!("Target document not found: {name}"),
            UiLanguage::Ja => format!("対象ドキュメントが見つかりません：{name}"),
            UiLanguage::Ko => format!("대상 문서를 찾을 수 없습니다: {name}"),
        }
    }

    pub fn exported_pdf(self, name: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("已导出 PDF：{name}"),
            UiLanguage::ZhTw => format!("已匯出 PDF：{name}"),
            UiLanguage::En => format!("Exported PDF: {name}"),
            UiLanguage::Ja => format!("PDF を書き出しました：{name}"),
            UiLanguage::Ko => format!("PDF 내보내기 완료: {name}"),
        }
    }

    pub fn export_pdf_failed(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("导出 PDF 失败：{err}"),
            UiLanguage::ZhTw => format!("匯出 PDF 失敗：{err}"),
            UiLanguage::En => format!("Failed to export PDF: {err}"),
            UiLanguage::Ja => format!("PDF の書き出しに失敗しました：{err}"),
            UiLanguage::Ko => format!("PDF 내보내기 실패: {err}"),
        }
    }

    pub fn exported_docx(self, name: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("已导出 Word：{name}"),
            UiLanguage::ZhTw => format!("已匯出 Word：{name}"),
            UiLanguage::En => format!("Exported Word: {name}"),
            UiLanguage::Ja => format!("Word を書き出しました：{name}"),
            UiLanguage::Ko => format!("Word 내보내기 완료: {name}"),
        }
    }

    pub fn export_docx_failed(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("导出 Word 失败：{err}"),
            UiLanguage::ZhTw => format!("匯出 Word 失敗：{err}"),
            UiLanguage::En => format!("Failed to export Word: {err}"),
            UiLanguage::Ja => format!("Word の書き出しに失敗しました：{err}"),
            UiLanguage::Ko => format!("Word 내보내기 실패: {err}"),
        }
    }

    pub fn print_preview_failed(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("生成打印预览失败：{err}"),
            UiLanguage::ZhTw => format!("產生列印預覽失敗：{err}"),
            UiLanguage::En => format!("Failed to create print preview: {err}"),
            UiLanguage::Ja => format!("印刷プレビューの生成に失敗しました：{err}"),
            UiLanguage::Ko => format!("인쇄 미리보기 생성 실패: {err}"),
        }
    }

    pub fn exported_html(self, name: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("已导出 HTML：{name}"),
            UiLanguage::ZhTw => format!("已匯出 HTML：{name}"),
            UiLanguage::En => format!("Exported HTML: {name}"),
            UiLanguage::Ja => format!("HTML を書き出しました：{name}"),
            UiLanguage::Ko => format!("HTML 내보내기 완료: {name}"),
        }
    }

    pub fn export_html_failed(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("导出 HTML 失败：{err}"),
            UiLanguage::ZhTw => format!("匯出 HTML 失敗：{err}"),
            UiLanguage::En => format!("Failed to export HTML: {err}"),
            UiLanguage::Ja => format!("HTML の書き出しに失敗しました：{err}"),
            UiLanguage::Ko => format!("HTML 내보내기 실패: {err}"),
        }
    }

    pub fn exported_image(self, name: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("已导出长图：{name}"),
            UiLanguage::ZhTw => format!("已匯出長圖：{name}"),
            UiLanguage::En => format!("Exported image: {name}"),
            UiLanguage::Ja => format!("画像を書き出しました：{name}"),
            UiLanguage::Ko => format!("이미지 내보내기 완료: {name}"),
        }
    }

    pub fn export_image_failed(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("导出长图失败：{err}"),
            UiLanguage::ZhTw => format!("匯出長圖失敗：{err}"),
            UiLanguage::En => format!("Failed to export image: {err}"),
            UiLanguage::Ja => format!("画像の書き出しに失敗しました：{err}"),
            UiLanguage::Ko => format!("이미지 내보내기 실패: {err}"),
        }
    }

    pub fn external_synced(self, name: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("已自动同步外部修改：{name}"),
            UiLanguage::ZhTw => format!("已自動同步外部變更：{name}"),
            UiLanguage::En => format!("Reloaded external changes: {name}"),
            UiLanguage::Ja => format!("外部変更を自動同期しました：{name}"),
            UiLanguage::Ko => format!("외부 변경 사항을 자동으로 동기화했습니다: {name}"),
        }
    }

    pub fn external_modified_notice(self, name: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("「{name}」已在外部修改，可点击顶部横幅重新载入"),
            UiLanguage::ZhTw => format!("「{name}」已在外部修改，可點擊頂部橫幅重新載入"),
            UiLanguage::En => {
                format!("\"{name}\" changed on disk. Click Reload in the banner to update.")
            }
            UiLanguage::Ja => {
                format!("「{name}」が外部で変更されました。上部のバナーから再読み込みできます。")
            }
            UiLanguage::Ko => format!(
                "\"{name}\"이(가) 외부에서 변경되었습니다. 상단 배너에서 다시 불러올 수 있습니다."
            ),
        }
    }

    pub fn external_banner_message(self, name: &str, dirty: bool) -> String {
        if dirty {
            match self.0 {
                UiLanguage::ZhCn => {
                    format!("「{name}」已在外部修改，当前标签有未保存改动")
                }
                UiLanguage::ZhTw => {
                    format!("「{name}」已在外部修改，目前分頁有未儲存變更")
                }
                UiLanguage::En => {
                    format!("\"{name}\" changed on disk while this tab has unsaved edits")
                }
                UiLanguage::Ja => {
                    format!("「{name}」が外部で変更されました（このタブに未保存の変更があります）")
                }
                UiLanguage::Ko => {
                    format!(
                        "\"{name}\"이(가) 외부에서 변경되었으며 이 탭에 저장되지 않은 수정이 있습니다"
                    )
                }
            }
        } else {
            match self.0 {
                UiLanguage::ZhCn => format!("「{name}」已在外部修改"),
                UiLanguage::ZhTw => format!("「{name}」已在外部修改"),
                UiLanguage::En => format!("\"{name}\" was modified outside MarkVerse"),
                UiLanguage::Ja => format!("「{name}」が外部で変更されました"),
                UiLanguage::Ko => format!("\"{name}\"이(가) 외부에서 변경되었습니다"),
            }
        }
    }

    pub fn external_banner_reload(self) -> &'static str {
        match self.0 {
            UiLanguage::ZhCn => "重新载入",
            UiLanguage::ZhTw => "重新載入",
            UiLanguage::En => "Reload",
            UiLanguage::Ja => "再読み込み",
            UiLanguage::Ko => "다시 불러오기",
        }
    }

    pub fn external_banner_save_copy(self) -> &'static str {
        match self.0 {
            UiLanguage::ZhCn => "另存副本",
            UiLanguage::ZhTw => "另存副本",
            UiLanguage::En => "Save Copy",
            UiLanguage::Ja => "コピーを保存",
            UiLanguage::Ko => "사본 저장",
        }
    }

    pub fn external_banner_keep_current(self) -> &'static str {
        match self.0 {
            UiLanguage::ZhCn => "保留当前",
            UiLanguage::ZhTw => "保留目前",
            UiLanguage::En => "Keep Current",
            UiLanguage::Ja => "現在の内容を保持",
            UiLanguage::Ko => "현재 내용 유지",
        }
    }

    pub fn set_ai_speech_enabled(self) -> &'static str {
        match self.0 {
            UiLanguage::ZhCn => "语音输入",
            UiLanguage::ZhTw => "語音輸入",
            UiLanguage::En => "Voice input",
            UiLanguage::Ja => "音声入力",
            UiLanguage::Ko => "음성 입력",
        }
    }

    pub fn set_ai_speech_enabled_desc(self) -> &'static str {
        match self.0 {
            UiLanguage::ZhCn => "在 AI 助手与行内魔法棒输入框中启用系统原生语音听写",
            UiLanguage::ZhTw => "在 AI 助手與行內魔法棒輸入框中啟用系統原生語音聽寫",
            UiLanguage::En => {
                "Enable native OS voice dictation in AI Assistant and Inline Magic Wand"
            }
            UiLanguage::Ja => {
                "AI アシスタントとインライン魔法の杖で OS ネイティブ音声入力を有効にします"
            }
            UiLanguage::Ko => "AI 어시스턴트 및 인라인 매직 완드에서 OS 기본 음성 받아쓰기 사용",
        }
    }

    pub fn set_win_shell_sec(self) -> &'static str {
        match self.0 {
            UiLanguage::ZhCn => "系统集成",
            UiLanguage::ZhTw => "系統整合",
            UiLanguage::En => "System integration",
            UiLanguage::Ja => "システム統合",
            UiLanguage::Ko => "시스템 통합",
        }
    }

    pub fn set_win_folder_menu_title(self) -> &'static str {
        match self.0 {
            UiLanguage::ZhCn => "添加到文件夹右键菜单",
            UiLanguage::ZhTw => "加入資料夾右鍵選單",
            UiLanguage::En => "Add to folder context menu",
            UiLanguage::Ja => "フォルダの右クリックメニューに追加",
            UiLanguage::Ko => "폴더 우클릭 메뉴에 추가",
        }
    }

    pub fn set_win_folder_menu_desc(self) -> &'static str {
        match self.0 {
            UiLanguage::ZhCn => {
                "在资源管理器右键文件夹或空白处时显示「使用 MarkVerse 打开」（Win11 位于「显示更多选项」中）"
            }
            UiLanguage::ZhTw => {
                "在檔案總管右鍵資料夾或空白處時顯示「使用 MarkVerse 開啟」（Win11 位於「顯示更多選項」中）"
            }
            UiLanguage::En => {
                "Show \"Open with MarkVerse\" when right-clicking a folder or folder background (under \"Show more options\" on Windows 11)"
            }
            UiLanguage::Ja => {
                "エクスプローラーでフォルダや背景を右クリックした際に「MarkVerse で開く」を表示（Win11 は「その他のオプションを表示」内）"
            }
            UiLanguage::Ko => {
                "탐색기에서 폴더 또는 배경을 우클릭할 때 \"MarkVerse로 열기\" 표시 (Win11은 \"추가 옵션 표시\" 내)"
            }
        }
    }

    pub fn win_folder_menu_label(self) -> &'static str {
        match self.0 {
            UiLanguage::ZhCn => "使用 MarkVerse 打开",
            UiLanguage::ZhTw => "使用 MarkVerse 開啟",
            UiLanguage::En => "Open with MarkVerse",
            UiLanguage::Ja => "MarkVerse で開く",
            UiLanguage::Ko => "MarkVerse로 열기",
        }
    }

    pub fn win_folder_menu_enabled_notice(self) -> &'static str {
        match self.0 {
            UiLanguage::ZhCn => "已添加到文件夹右键菜单",
            UiLanguage::ZhTw => "已加入資料夾右鍵選單",
            UiLanguage::En => "Added to folder context menu",
            UiLanguage::Ja => "フォルダの右クリックメニューに追加しました",
            UiLanguage::Ko => "폴더 우클릭 메뉴에 추가되었습니다",
        }
    }

    pub fn win_folder_menu_disabled_notice(self) -> &'static str {
        match self.0 {
            UiLanguage::ZhCn => "已从文件夹右键菜单移除",
            UiLanguage::ZhTw => "已從資料夾右鍵選單移除",
            UiLanguage::En => "Removed from folder context menu",
            UiLanguage::Ja => "フォルダの右クリックメニューから削除しました",
            UiLanguage::Ko => "폴더 우클릭 메뉴에서 제거되었습니다",
        }
    }

    pub fn recovery_skipped_missing_files(self, count: usize) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("上次打开的 {count} 个文件已不存在，已跳过恢复"),
            UiLanguage::ZhTw => format!("上次開啟的 {count} 個檔案已不存在，已略過復原"),
            UiLanguage::En => {
                if count == 1 {
                    "Skipped 1 previously open file that no longer exists on disk".into()
                } else {
                    format!("Skipped {count} previously open files that no longer exist on disk")
                }
            }
            UiLanguage::Ja => {
                format!(
                    "前回開いていた {count} 件のファイルが見つからないため復元をスキップしました"
                )
            }
            UiLanguage::Ko => {
                format!("이전에 열려 있던 {count}개 파일이 없어 복원을 건너뛰었습니다")
            }
        }
    }

    pub fn keychain_write_failed(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("写入系统密钥链失败：{err}"),
            UiLanguage::ZhTw => format!("寫入系統鑰匙圈失敗：{err}"),
            UiLanguage::En => format!("Failed to save to system keychain: {err}"),
            UiLanguage::Ja => format!("システムキーチェーンへの保存に失敗しました：{err}"),
            UiLanguage::Ko => format!("시스템 키체인 저장 실패: {err}"),
        }
    }

    pub fn notice_copy_file_failed(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("复制文件失败：{err}"),
            UiLanguage::ZhTw => format!("複製檔案失敗：{err}"),
            UiLanguage::En => format!("Failed to copy file: {err}"),
            UiLanguage::Ja => format!("ファイルのコピーに失敗しました：{err}"),
            UiLanguage::Ko => format!("파일 복사 실패: {err}"),
        }
    }

    pub fn img_uploading_to(self, provider: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("正在上传图片至 {provider}…"),
            UiLanguage::ZhTw => format!("正在上傳圖片至 {provider}…"),
            UiLanguage::En => format!("Uploading image to {provider}…"),
            UiLanguage::Ja => format!("{provider} へ画像をアップロード中…"),
            UiLanguage::Ko => format!("{provider}(으)로 이미지 업로드 중…"),
        }
    }

    pub fn img_saved_to(self, path: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("已保存图片到 {path}"),
            UiLanguage::ZhTw => format!("已儲存圖片至 {path}"),
            UiLanguage::En => format!("Saved image to {path}"),
            UiLanguage::Ja => format!("画像を保存しました：{path}"),
            UiLanguage::Ko => format!("이미지를 저장했습니다: {path}"),
        }
    }

    pub fn img_uploaded_to(self, backend: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("已上传至 {backend}"),
            UiLanguage::ZhTw => format!("已上傳至 {backend}"),
            UiLanguage::En => format!("Uploaded to {backend}"),
            UiLanguage::Ja => format!("{backend} へアップロードしました"),
            UiLanguage::Ko => format!("{backend}(으)로 업로드 완료"),
        }
    }

    pub fn img_insert_failed(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("图片插入失败：{err}"),
            UiLanguage::ZhTw => format!("圖片插入失敗：{err}"),
            UiLanguage::En => format!("Failed to insert image: {err}"),
            UiLanguage::Ja => format!("画像の挿入に失敗しました：{err}"),
            UiLanguage::Ko => format!("이미지 삽입 실패: {err}"),
        }
    }

    pub fn ai_models_fetched(self, count: usize) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("已获取 {count} 个可用模型"),
            UiLanguage::ZhTw => format!("已取得 {count} 個可用模型"),
            UiLanguage::En => format!("Fetched {count} available model(s)"),
            UiLanguage::Ja => format!("{count} 件のモデルを取得しました"),
            UiLanguage::Ko => format!("사용 가능한 모델 {count}개를 가져왔습니다"),
        }
    }

    pub fn ai_probe_ok(self, latency_ms: u64, model: &str, preview: &str) -> String {
        let reply = if preview.is_empty() {
            String::new()
        } else {
            match self.0 {
                UiLanguage::ZhCn => format!(" · 响应「{preview}」"),
                UiLanguage::ZhTw => format!(" · 回應「{preview}」"),
                UiLanguage::En => format!(" · Reply \"{preview}\""),
                UiLanguage::Ja => format!(" · 応答「{preview}」"),
                UiLanguage::Ko => format!(" · 응답 \"{preview}\""),
            }
        };
        match self.0 {
            UiLanguage::ZhCn => format!("连接正常 · {latency_ms}ms · {model}{reply}"),
            UiLanguage::ZhTw => format!("連線正常 · {latency_ms}ms · {model}{reply}"),
            UiLanguage::En => format!("Connected · {latency_ms}ms · {model}{reply}"),
            UiLanguage::Ja => format!("接続成功 · {latency_ms}ms · {model}{reply}"),
            UiLanguage::Ko => format!("연결 정상 · {latency_ms}ms · {model}{reply}"),
        }
    }

    pub fn ai_ctx_doc_label(self, name: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("当前文档 · {name}"),
            UiLanguage::ZhTw => format!("目前文件 · {name}"),
            UiLanguage::En => format!("Active Doc · {name}"),
            UiLanguage::Ja => format!("現在のドキュメント · {name}"),
            UiLanguage::Ko => format!("현재 문서 · {name}"),
        }
    }

    pub fn ai_ctx_read_failed(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("读取上下文文件失败：{err}"),
            UiLanguage::ZhTw => format!("讀取上下文檔案失敗：{err}"),
            UiLanguage::En => format!("Failed to read context file: {err}"),
            UiLanguage::Ja => format!("コンテキストファイルの読み込みに失敗しました：{err}"),
            UiLanguage::Ko => format!("컨텍스트 파일 읽기 실패: {err}"),
        }
    }

    pub fn ai_ctx_chars_badge(self, label: &str, count: usize) -> String {
        match self.0 {
            UiLanguage::ZhCn | UiLanguage::ZhTw => format!("{label} ({count}字)"),
            UiLanguage::En => format!("{label} ({count} chars)"),
            UiLanguage::Ja => format!("{label} ({count}文字)"),
            UiLanguage::Ko => format!("{label} ({count}자)"),
        }
    }

    pub fn ai_proposal_lines_badge(self, lines: usize) -> String {
        match self.0 {
            UiLanguage::ZhCn | UiLanguage::ZhTw => format!("{lines} 行"),
            UiLanguage::En => format!("{lines} lines"),
            UiLanguage::Ja => format!("{lines} 行"),
            UiLanguage::Ko => format!("{lines}줄"),
        }
    }

    pub fn ai_diff_hidden_lines(self, lines: usize) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("··· 隐藏 {lines} 行未改动内容 ···"),
            UiLanguage::ZhTw => format!("··· 隱藏 {lines} 行未改動內容 ···"),
            UiLanguage::En => format!("··· {lines} unchanged lines hidden ···"),
            UiLanguage::Ja => format!("··· 変更なしの {lines} 行を非表示 ···"),
            UiLanguage::Ko => format!("··· 변경되지 않은 {lines}줄 숨김 ···"),
        }
    }

    pub fn reload_failed_error(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("未能重新载入，原文仍在编辑器中：{err}"),
            UiLanguage::ZhTw => format!("未能重新載入，原文仍在編輯器中：{err}"),
            UiLanguage::En => {
                format!("Could not reload; your document remains in the editor: {err}")
            }
            UiLanguage::Ja => {
                format!("再読み込みできませんでした。元の内容はエディタに残っています：{err}")
            }
            UiLanguage::Ko => {
                format!("다시 불러오지 못했습니다. 기존 내용이 에디터에 유지됩니다: {err}")
            }
        }
    }

    pub fn recovery_not_loaded(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("恢复文件未载入，已保留原文件：{err}"),
            UiLanguage::ZhTw => format!("復原檔案未載入，已保留原檔案：{err}"),
            UiLanguage::En => format!("Recovery file not loaded; original kept: {err}"),
            UiLanguage::Ja => {
                format!("復元ファイルを読み込めませんでした（元ファイルは保持）：{err}")
            }
            UiLanguage::Ko => format!("복구 파일을 불러오지 못했습니다(원본 유지): {err}"),
        }
    }

    pub fn recovery_not_backed_up(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("草稿未备份：{err}"),
            UiLanguage::ZhTw => format!("草稿未備份：{err}"),
            UiLanguage::En => format!("Draft not backed up: {err}"),
            UiLanguage::Ja => format!("下書きがバックアップされていません：{err}"),
            UiLanguage::Ko => format!("초안이 백업되지 않았습니다: {err}"),
        }
    }

    pub fn set_ai_use_custom_model(self, model: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("使用自定义模型：{model}"),
            UiLanguage::ZhTw => format!("使用自訂模型：{model}"),
            UiLanguage::En => format!("Use custom model: {model}"),
            UiLanguage::Ja => format!("カスタムモデルを使用：{model}"),
            UiLanguage::Ko => format!("사용자 지정 모델 사용: {model}"),
        }
    }

    pub fn set_ai_select_model_ph(self) -> &'static str {
        match self.0 {
            UiLanguage::ZhCn => "请选择或输入模型",
            UiLanguage::ZhTw => "請選擇或輸入模型",
            UiLanguage::En => "Select or enter model",
            UiLanguage::Ja => "モデルを選択または入力",
            UiLanguage::Ko => "모델 선택 또는 입력",
        }
    }

    pub fn set_ai_no_enabled_channels(self) -> &'static str {
        match self.0 {
            UiLanguage::ZhCn => "请先在上方开启至少一个模型渠道",
            UiLanguage::ZhTw => "請先在上方開啟至少一個模型渠道",
            UiLanguage::En => "Enable at least one model channel above first",
            UiLanguage::Ja => "先に上のモデルチャネルを 1 つ以上有効にしてください",
            UiLanguage::Ko => "먼저 위의 모델 채널을 하나 이상 활성화하세요",
        }
    }

    pub fn set_macos_quicklook_sec(self) -> &'static str {
        match self.0 {
            UiLanguage::ZhCn => "macOS 系统集成",
            UiLanguage::ZhTw => "macOS 系統整合",
            UiLanguage::En => "macOS Integration",
            UiLanguage::Ja => "macOS システム連携",
            UiLanguage::Ko => "macOS 시스템 통합",
        }
    }

    pub fn set_macos_quicklook_title(self) -> &'static str {
        match self.0 {
            UiLanguage::ZhCn => "访达空格快速预览（Quick Look）",
            UiLanguage::ZhTw => "Finder 空白鍵快速預覽（Quick Look）",
            UiLanguage::En => "Finder Spacebar Preview (Quick Look)",
            UiLanguage::Ja => "Finder スペースキーでクイックルック",
            UiLanguage::Ko => "Finder 스페이스바 빠른 보기 (Quick Look)",
        }
    }

    pub fn set_macos_quicklook_desc(self) -> &'static str {
        match self.0 {
            UiLanguage::ZhCn => {
                "在访达中选中 .md 文件按空格直接以 MarkVerse 排版预览；可在系统设置中随时开启或关闭"
            }
            UiLanguage::ZhTw => {
                "在 Finder 中選取 .md 檔案按空白鍵直接以 MarkVerse 排版預覽；可在系統設定中隨時開啟或關閉"
            }
            UiLanguage::En => {
                "Press Space on .md files in Finder to preview with MarkVerse styling; toggle anytime in System Settings"
            }
            UiLanguage::Ja => {
                "Finder で .md ファイルを選択してスペースを押すと MarkVerse のスタイルでプレビューできます（システム設定でいつでも切替可）"
            }
            UiLanguage::Ko => {
                "Finder에서 .md 파일을 선택하고 스페이스바를 눌러 MarkVerse 스타일로 미리 볼 수 있습니다 (시스템 설정에서 언제든 전환 가능)"
            }
        }
    }

    pub fn set_macos_quicklook_btn(self) -> &'static str {
        match self.0 {
            UiLanguage::ZhCn => "打开系统设置",
            UiLanguage::ZhTw => "開啟系統設定",
            UiLanguage::En => "System Settings",
            UiLanguage::Ja => "システム設定を開く",
            UiLanguage::Ko => "시스템 설정 열기",
        }
    }

    pub fn sc_sheet_title(self) -> &'static str {
        match self.0 {
            UiLanguage::ZhCn => "快捷键速查",
            UiLanguage::ZhTw => "快速鍵速查",
            UiLanguage::En => "Keyboard Shortcuts",
            UiLanguage::Ja => "キーボードショートカット",
            UiLanguage::Ko => "단축키 빠른 보기",
        }
    }

    pub fn sc_sheet_customize_btn(self) -> &'static str {
        match self.0 {
            UiLanguage::ZhCn => "自定义快捷键",
            UiLanguage::ZhTw => "自訂快速鍵",
            UiLanguage::En => "Customize",
            UiLanguage::Ja => "カスタマイズ",
            UiLanguage::Ko => "사용자 지정",
        }
    }

    pub fn sc_sheet_grp_workspace(self) -> &'static str {
        match self.0 {
            UiLanguage::ZhCn => "文件与窗口",
            UiLanguage::ZhTw => "檔案與視窗",
            UiLanguage::En => "Files & Window",
            UiLanguage::Ja => "ファイルとウィンドウ",
            UiLanguage::Ko => "파일 및 창",
        }
    }

    pub fn sc_sheet_grp_ai_view(self) -> &'static str {
        match self.0 {
            UiLanguage::ZhCn => "AI 伴写与视图",
            UiLanguage::ZhTw => "AI 伴寫與檢視",
            UiLanguage::En => "AI & View",
            UiLanguage::Ja => "AI と表示",
            UiLanguage::Ko => "AI 및 보기",
        }
    }

    pub fn sc_sheet_grp_format(self) -> &'static str {
        match self.0 {
            UiLanguage::ZhCn => "排版与格式",
            UiLanguage::ZhTw => "排版與格式",
            UiLanguage::En => "Formatting & Blocks",
            UiLanguage::Ja => "書式とブロック",
            UiLanguage::Ko => "서식 및 블록",
        }
    }

    pub fn sc_sheet_grp_edit(self) -> &'static str {
        match self.0 {
            UiLanguage::ZhCn => "编辑、块操作与导航",
            UiLanguage::ZhTw => "編輯、區塊操作與導覽",
            UiLanguage::En => "Editing & Navigation",
            UiLanguage::Ja => "編集とナビゲーション",
            UiLanguage::Ko => "편집 및 탐색",
        }
    }

    pub fn recovery_write_failed_dialog(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!(
                "草稿恢复文件写入失败，应用保持打开。\n\n{err}\n\n请先将未完成的文档另存为文件。"
            ),
            UiLanguage::ZhTw => format!(
                "草稿復原檔案寫入失敗，應用程式將保持開啟。\n\n{err}\n\n請先將未完成的文件另存為檔案。"
            ),
            UiLanguage::En => format!(
                "Failed to write recovery draft; keeping the app open.\n\n{err}\n\nPlease save your unfinished documents first."
            ),
            UiLanguage::Ja => format!(
                "復元用下書きの書き込みに失敗したため、アプリを開いたままにします。\n\n{err}\n\n未保存のドキュメントを先にファイルへ保存してください。"
            ),
            UiLanguage::Ko => format!(
                "복구 초안 저장에 실패하여 앱을 닫지 않았습니다.\n\n{err}\n\n완료되지 않은 문서를 먼저 파일로 저장하세요."
            ),
        }
    }

    pub fn recovery_cannot_exit_draft(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("尚不能退出并保留草稿：{err}\n请先保存文档。"),
            UiLanguage::ZhTw => format!("尚無法結束並保留草稿：{err}\n請先儲存文件。"),
            UiLanguage::En => format!(
                "Cannot exit while keeping drafts: {err}\nPlease save your documents first."
            ),
            UiLanguage::Ja => format!(
                "下書きを保持したまま終了できません：{err}\n先にドキュメントを保存してください。"
            ),
            UiLanguage::Ko => {
                format!("초안을 유지한 채 종료할 수 없습니다: {err}\n먼저 문서를 저장하세요.")
            }
        }
    }

    pub fn set_use_custom_model(self, query: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("使用自定义模型「{query}」"),
            UiLanguage::ZhTw => format!("使用自訂模型「{query}」"),
            UiLanguage::En => format!("Use custom model \"{query}\""),
            UiLanguage::Ja => format!("カスタムモデル「{query}」を使用"),
            UiLanguage::Ko => format!("사용자 지정 모델 \"{query}\" 사용"),
        }
    }

    pub fn set_fetched_models_section(self, count: usize) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("从服务商拉取的模型（{count}）"),
            UiLanguage::ZhTw => format!("從服務商拉取的模型（{count}）"),
            UiLanguage::En => format!("Fetched from Provider ({count})"),
            UiLanguage::Ja => format!("プロバイダから取得したモデル（{count}）"),
            UiLanguage::Ko => format!("공급자에서 가져온 모델 ({count})"),
        }
    }

    pub fn set_filter_models_hint(self, total: usize) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("在上方输入关键词可筛选全部 {total} 个模型…"),
            UiLanguage::ZhTw => format!("在上方輸入關鍵字可篩選全部 {total} 個模型…"),
            UiLanguage::En => format!("Type above to filter all {total} models…"),
            UiLanguage::Ja => format!("上にキーワードを入力して全 {total} 件のモデルを絞り込み…"),
            UiLanguage::Ko => format!("위에 키워드를 입력하여 전체 {total}개 모델 필터링…"),
        }
    }

    pub fn set_all_system_fonts(self, count: usize) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("全部系统字体（本机共 {count} 款）"),
            UiLanguage::ZhTw => format!("全部系統字型（本機共 {count} 款）"),
            UiLanguage::En => format!("All System Fonts ({count})"),
            UiLanguage::Ja => format!("すべてのシステムフォント（{count} 件）"),
            UiLanguage::Ko => format!("모든 시스템 글꼴 ({count}개)"),
        }
    }

    pub fn set_filter_fonts_hint(self, count: usize) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("在上方输入关键词可筛选本机全部 {count} 款字体…"),
            UiLanguage::ZhTw => format!("在上方輸入關鍵字可篩選本機全部 {count} 款字型…"),
            UiLanguage::En => format!("Type above to filter all {count} installed fonts…"),
            UiLanguage::Ja => format!("上にキーワードを入力して全 {count} 件のフォントを絞り込み…"),
            UiLanguage::Ko => format!("위에 키워드를 입력하여 설치된 {count}개 글꼴 필터링…"),
        }
    }

    pub fn set_font_default_resolved(self, resolved: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("默认（{resolved}）"),
            UiLanguage::ZhTw => format!("預設（{resolved}）"),
            UiLanguage::En => format!("Default ({resolved})"),
            UiLanguage::Ja => format!("デフォルト（{resolved}）"),
            UiLanguage::Ko => format!("기본값 ({resolved})"),
        }
    }

    pub fn set_font_serif_resolved(self, resolved: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("衬线阅读（{resolved}）"),
            UiLanguage::ZhTw => format!("襯線閱讀（{resolved}）"),
            UiLanguage::En => format!("Editorial Serif ({resolved})"),
            UiLanguage::Ja => format!("明朝 / セリフ（{resolved}）"),
            UiLanguage::Ko => format!("명조 / 세리프 ({resolved})"),
        }
    }

    pub fn set_font_mono_resolved(self, resolved: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("等宽字体（{resolved}）"),
            UiLanguage::ZhTw => format!("等寬字型（{resolved}）"),
            UiLanguage::En => format!("Monospace ({resolved})"),
            UiLanguage::Ja => format!("等幅フォント（{resolved}）"),
            UiLanguage::Ko => format!("고정폭 글꼴 ({resolved})"),
        }
    }

    pub fn set_img_draft_library_hint(self, default_dir: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!(
                "已保存文档按上方规则存在文档同级；未保存的新建草稿自动存入默认图库：{default_dir}"
            ),
            UiLanguage::ZhTw => format!(
                "已儲存文件依上方規則存於文件同層；未儲存的新建草稿自動存入預設圖庫：{default_dir}"
            ),
            UiLanguage::En => format!(
                "Saved documents store images beside the .md file; unsaved drafts use the default library: {default_dir}"
            ),
            UiLanguage::Ja => format!(
                "保存済みドキュメントは上記ルールで保存され、未保存の下書きは既定ライブラリに保存されます：{default_dir}"
            ),
            UiLanguage::Ko => format!(
                "저장된 문서는 위 규칙에 따라 저장되며, 저장되지 않은 초안은 기본 라이브러리에 저장됩니다: {default_dir}"
            ),
        }
    }

    pub fn set_ai_protocol_hint(self, protocol_badge: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("协议：{protocol_badge} · 各服务商密钥独立隔离保存"),
            UiLanguage::ZhTw => format!("協定：{protocol_badge} · 各服務商金鑰獨立隔離儲存"),
            UiLanguage::En => format!("Protocol: {protocol_badge} · Keys isolated per provider"),
            UiLanguage::Ja => {
                format!("プロトコル：{protocol_badge} · API キーはプロバイダごとに独立保存")
            }
            UiLanguage::Ko => format!("프로토콜: {protocol_badge} · 공급자별 키 분리 저장"),
        }
    }

    pub fn set_ai_channel_count(self, count: usize) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("{count} 个渠道"),
            UiLanguage::ZhTw => format!("{count} 個渠道"),
            UiLanguage::En => {
                if count == 1 {
                    "1 channel".into()
                } else {
                    format!("{count} channels")
                }
            }
            UiLanguage::Ja => format!("{count} チャネル"),
            UiLanguage::Ko => format!("채널 {count}개"),
        }
    }

    pub fn set_ai_channel_model_count(self, count: usize) -> String {
        match self.0 {
            UiLanguage::ZhCn => {
                if count == 0 {
                    "未选模型".into()
                } else {
                    format!("已选 {count} 个模型")
                }
            }
            UiLanguage::ZhTw => {
                if count == 0 {
                    "未選模型".into()
                } else {
                    format!("已選 {count} 個模型")
                }
            }
            UiLanguage::En => match count {
                0 => "No models".into(),
                1 => "1 model".into(),
                n => format!("{n} models"),
            },
            UiLanguage::Ja => {
                if count == 0 {
                    "モデル未選択".into()
                } else {
                    format!("{count} モデル選択中")
                }
            }
            UiLanguage::Ko => {
                if count == 0 {
                    "선택된 모델 없음".into()
                } else {
                    format!("모델 {count}개 선택됨")
                }
            }
        }
    }

    pub fn set_ai_fetched_checklist_header(self, matched: usize, total: usize) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("从接口获取的模型，勾选启用（{matched}/{total}）"),
            UiLanguage::ZhTw => format!("從介面取得的模型，勾選啟用（{matched}/{total}）"),
            UiLanguage::En => format!("Fetched models — check to enable ({matched}/{total})"),
            UiLanguage::Ja => format!("取得したモデル（チェックして有効化：{matched}/{total}）"),
            UiLanguage::Ko => format!("가져온 모델 — 체크하여 활성화 ({matched}/{total})"),
        }
    }

    pub fn inline_ai_thinking(self, tail: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn | UiLanguage::ZhTw => format!("思考 · {tail}"),
            UiLanguage::En => format!("Thinking · {tail}"),
            UiLanguage::Ja => format!("思考中 · {tail}"),
            UiLanguage::Ko => format!("생각 중 · {tail}"),
        }
    }

    pub fn inline_ai_reading(self, label: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("通读语境 · {label}"),
            UiLanguage::ZhTw => format!("通讀語境 · {label}"),
            UiLanguage::En => format!("Reading context · {label}"),
            UiLanguage::Ja => format!("文脈を確認中 · {label}"),
            UiLanguage::Ko => format!("문맥 읽는 중 · {label}"),
        }
    }

    pub fn inline_ai_crafting(self, label: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("推敲措辞 · {label}"),
            UiLanguage::ZhTw => format!("推敲措辭 · {label}"),
            UiLanguage::En => format!("Refining phrasing · {label}"),
            UiLanguage::Ja => format!("表現を検討中 · {label}"),
            UiLanguage::Ko => format!("표현 다듬는 중 · {label}"),
        }
    }

    pub fn inline_ai_running(self, label: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn | UiLanguage::ZhTw => format!("正在{label}…"),
            UiLanguage::En => format!("{label}…"),
            UiLanguage::Ja => format!("{label}中…"),
            UiLanguage::Ko => format!("{label} 중…"),
        }
    }

    pub fn inline_ai_writing(self, label: &str, chars: usize) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("正在落笔 · {label} · {chars} 字"),
            UiLanguage::ZhTw => format!("正在撰寫 · {label} · {chars} 字"),
            UiLanguage::En => format!("Writing · {label} · {chars} chars"),
            UiLanguage::Ja => format!("執筆中 · {label} · {chars} 文字"),
            UiLanguage::Ko => format!("작성 중 · {label} · {chars}자"),
        }
    }

    pub fn inline_ai_diagnosed(self, note: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("已自动诊断：{note}"),
            UiLanguage::ZhTw => format!("已自動診斷：{note}"),
            UiLanguage::En => format!("Auto-diagnosed: {note}"),
            UiLanguage::Ja => format!("自動診断：{note}"),
            UiLanguage::Ko => format!("자동 진단: {note}"),
        }
    }

    pub fn ai_history_turns_badge(self, turns: usize) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("{turns} 轮"),
            UiLanguage::ZhTw => format!("{turns} 輪"),
            UiLanguage::En => {
                if turns == 1 {
                    "1 turn".into()
                } else {
                    format!("{turns} turns")
                }
            }
            UiLanguage::Ja => format!("{turns} 往復"),
            UiLanguage::Ko => format!("{turns}턴"),
        }
    }

    pub fn ai_history_doc_switch_notice(self, bound_doc: &str, current_doc: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("当前对话关联「{bound_doc}」，已切换至「{current_doc}」"),
            UiLanguage::ZhTw => format!("目前對話關聯「{bound_doc}」，已切換至「{current_doc}」"),
            UiLanguage::En => {
                format!("This chat is bound to \"{bound_doc}\"; switched to \"{current_doc}\"")
            }
            UiLanguage::Ja => {
                format!("この会話は「{bound_doc}」に紐づいています（「{current_doc}」へ切替）")
            }
            UiLanguage::Ko => format!(
                "현재 대화는 \"{bound_doc}\"에 연결되어 있습니다 (\"{current_doc}\"(으)로 전환됨)"
            ),
        }
    }

    pub fn ai_history_switch_resume_doc(self, doc_name: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("切到「{doc_name}」上次对话"),
            UiLanguage::ZhTw => format!("切到「{doc_name}」上次對話"),
            UiLanguage::En => format!("Resume \"{doc_name}\""),
            UiLanguage::Ja => format!("「{doc_name}」の前回を再開"),
            UiLanguage::Ko => format!("\"{doc_name}\" 이전 대화"),
        }
    }

    pub fn ai_history_switch_new_doc(self, doc_name: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("为「{doc_name}」新建对话"),
            UiLanguage::ZhTw => format!("為「{doc_name}」新增對話"),
            UiLanguage::En => format!("New chat for \"{doc_name}\""),
            UiLanguage::Ja => format!("「{doc_name}」で新規会話"),
            UiLanguage::Ko => format!("\"{doc_name}\" 새 대화"),
        }
    }

    pub fn ai_history_load_failed(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("读取 AI 会话历史失败：{err}"),
            UiLanguage::ZhTw => format!("讀取 AI 歷史對話失敗：{err}"),
            UiLanguage::En => format!("Failed to load AI history: {err}"),
            UiLanguage::Ja => format!("AI 会話履歴の読み込みに失敗しました：{err}"),
            UiLanguage::Ko => format!("AI 대화 기록을 불러오지 못했습니다: {err}"),
        }
    }

    pub fn ai_history_save_failed(self, err: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("保存 AI 会话历史失败：{err}"),
            UiLanguage::ZhTw => format!("儲存 AI 歷史對話失敗：{err}"),
            UiLanguage::En => format!("Failed to save AI history: {err}"),
            UiLanguage::Ja => format!("AI 会話履歴の保存に失敗しました：{err}"),
            UiLanguage::Ko => format!("AI 대화 기록을 저장하지 못했습니다: {err}"),
        }
    }

    pub fn ai_history_delete_confirm_body(self, title: &str) -> String {
        match self.0 {
            UiLanguage::ZhCn => format!("确定要删除会话「{title}」吗？此操作不可撤销。"),
            UiLanguage::ZhTw => format!("確定要刪除對話「{title}」嗎？此操作無法復原。"),
            UiLanguage::En => format!("Delete conversation \"{title}\"? This cannot be undone."),
            UiLanguage::Ja => format!("会話「{title}」を削除しますか？この操作は元に戻せません。"),
            UiLanguage::Ko => {
                format!("대화 \"{title}\"을(를) 삭제하시겠습니까? 이 작업은 되돌릴 수 없습니다.")
            }
        }
    }

    pub fn set_ai_history_count_desc(self, count: usize) -> String {
        match self.0 {
            UiLanguage::ZhCn => {
                if count == 0 {
                    "当前本机暂无已保存的会话记录".into()
                } else {
                    format!("当前本机已保存 {count} 条会话记录，清空不影响你的 Markdown 文档")
                }
            }
            UiLanguage::ZhTw => {
                if count == 0 {
                    "目前本機尚無已儲存的對話紀錄".into()
                } else {
                    format!("目前本機已儲存 {count} 筆對話紀錄，清空不影響您的 Markdown 文件")
                }
            }
            UiLanguage::En => {
                if count == 0 {
                    "No locally saved conversations yet".into()
                } else if count == 1 {
                    "1 conversation saved locally; clearing does not affect your Markdown files"
                        .into()
                } else {
                    format!(
                        "{count} conversations saved locally; clearing does not affect your Markdown files"
                    )
                }
            }
            UiLanguage::Ja => {
                if count == 0 {
                    "ローカルに保存された会話履歴はありません".into()
                } else {
                    format!(
                        "現在 {count} 件の会話履歴を保存しています（削除しても文書には影響しません）"
                    )
                }
            }
            UiLanguage::Ko => {
                if count == 0 {
                    "로컬에 저장된 대화 기록이 없습니다".into()
                } else {
                    format!(
                        "현재 로컬에 {count}개의 대화 기록이 저장되어 있습니다 (삭제해도 문서는 유지됩니다)"
                    )
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_five_yaml_locales_define_every_key() {
        for lang in UiLanguage::ALL {
            let code = lang.as_str();
            for &key in Strings::ALL_KEYS {
                let translated = crate::_rust_i18n_try_translate(code, key)
                    .unwrap_or_else(|| panic!("missing key `{key}` in locales/{code}.yml"));
                assert!(
                    !translated.trim().is_empty(),
                    "empty translation for `{key}` in locales/{code}.yml"
                );
            }
            let h = t(lang);
            assert!(h.untitled_md(1).ends_with(".md"));
            assert!(h.words_count(42, false).contains("42"));
            assert!(h.line_number(7).contains('7'));
            assert!(!h.close_unsaved_body("demo.md").is_empty());
        }
    }
}
