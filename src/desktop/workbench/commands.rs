//! Command Palette item indexing, filtering, and action dispatch.

use super::{Panel, Workbench};
use crate::desktop::theme::all_theme_families;
use crate::preferences::AppearanceMode;
use gpui_kit::*;
use std::path::PathBuf;

impl Workbench {
    pub(in crate::desktop) fn open_command_palette(
        &mut self,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.cancel_input(w, c);
        self.command_query
            .update(c, |input, c| input.set_value("", w, c));
        self.panel_highlight = Some(0);
        self.command_scroll.set_offset(point(px(0.), px(0.)));
        self.panel = Some(Panel::CommandPalette);
        w.focus(&self.command_query.focus_handle(c), c);
        c.notify();
    }
    pub(in crate::desktop) fn command_items(&self, cx: &App) -> Vec<CommandItem> {
        let query = self.command_query.read(cx).value().trim().to_lowercase();
        let mut items = Vec::new();
        let mut seen_paths = std::collections::HashSet::new();

        // 1. Open tabs
        let t = crate::i18n::t(self.prefs.language);
        for (idx, tab) in self.tabs.iter().enumerate() {
            if let Some(path) = &tab.path {
                seen_paths.insert(crate::desktop::recent_path_key(&path.to_string_lossy()));
            }
            items.push(CommandItem {
                icon: "file",
                category: t.cat_doc,
                scope: CommandScope::Document,
                title: tab.name.clone(),
                hint: if idx == self.active {
                    t.active_badge
                } else {
                    t.switch_hint
                }
                .into(),
                is_shortcut: false,
                action: CommandAction::ActivateTab(idx),
            });
        }

        // 1b. Folder files (Quick Open)
        for entry in &self.files {
            if entry.directory {
                continue;
            }
            let key = crate::desktop::recent_path_key(&entry.path.to_string_lossy());
            if !seen_paths.insert(key) {
                continue;
            }
            let rel_parent = self
                .folder
                .as_ref()
                .and_then(|root| entry.path.strip_prefix(root).ok())
                .and_then(|rel| rel.parent())
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            items.push(CommandItem {
                icon: "file",
                category: t.cat_file,
                scope: CommandScope::Document,
                title: entry.name.clone(),
                hint: rel_parent,
                is_shortcut: false,
                action: CommandAction::OpenFile(entry.path.clone()),
            });
        }

        // 1c. Recent files (deduplicated)
        for recent in &self.recent {
            let key = crate::desktop::recent_path_key(recent);
            if !seen_paths.insert(key) {
                continue;
            }
            let path = PathBuf::from(recent);
            let title = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            if title.is_empty() {
                continue;
            }
            items.push(CommandItem {
                icon: "file",
                category: t.cat_recent,
                scope: CommandScope::Document,
                title,
                hint: recent.clone(),
                is_shortcut: false,
                action: CommandAction::OpenFile(path),
            });
        }

        // 2. Active document outline headings
        let is_preview = if let Some(writer) = self.active_writer() {
            let writer_ref = writer.read(cx);
            if writer_ref.uses_prose_canvas() {
                for (pos, level, text) in writer_ref.prose.headings() {
                    let text = text.trim().to_owned();
                    if !text.is_empty() {
                        items.push(CommandItem {
                            icon: match level {
                                1 => "h1",
                                2 => "h2",
                                _ => "h3",
                            },
                            category: t.cat_outline,
                            scope: CommandScope::Outline,
                            title: text,
                            hint: format!("H{level}"),
                            is_shortcut: false,
                            action: CommandAction::JumpHeading(pos),
                        });
                    }
                }
            } else {
                let source = writer_ref.editor.document.source();
                for line in writer_ref
                    .editor
                    .projection()
                    .lines()
                    .iter()
                    .filter(|l| l.heading > 0)
                {
                    let text = source
                        .get(line.content.clone())
                        .unwrap_or_default()
                        .trim()
                        .to_owned();
                    if !text.is_empty() {
                        items.push(CommandItem {
                            icon: match line.heading {
                                1 => "h1",
                                2 => "h2",
                                _ => "h3",
                            },
                            category: t.cat_outline,
                            scope: CommandScope::Outline,
                            title: text,
                            hint: format!("H{}", line.heading),
                            is_shortcut: false,
                            action: CommandAction::JumpHeading(line.content.start),
                        });
                    }
                }
            }
            writer_ref.read_only
        } else {
            false
        };

        // 3. Core product commands
        let mac = cfg!(target_os = "macos");
        let commands = [
            (
                if is_preview { "edit" } else { "read" },
                if is_preview {
                    t.switch_to_write_mode
                } else {
                    t.switch_to_preview_mode
                },
                "",
                CommandAction::TogglePreview,
            ),
            (
                "plus",
                t.new_document,
                if mac { "⌘N" } else { "Ctrl+N" },
                CommandAction::NewDoc,
            ),
            (
                "folder",
                t.open_folder_ellipsis,
                if mac { "⇧⌘O" } else { "Ctrl+Shift+O" },
                CommandAction::OpenFolder,
            ),
            (
                "search",
                t.cmd_folder_search,
                if mac { "⇧⌘F" } else { "Ctrl+Shift+F" },
                CommandAction::OpenFolderSearch,
            ),
            (
                "focus",
                if self.paragraph_focus {
                    t.cmd_disable_focus
                } else {
                    t.cmd_enable_focus
                },
                "F8",
                CommandAction::ToggleParagraphFocus,
            ),
            (
                "edit",
                if self.typewriter {
                    t.cmd_disable_typewriter
                } else {
                    t.cmd_enable_typewriter
                },
                "F9",
                CommandAction::ToggleTypewriter,
            ),
            (
                "image",
                t.cmd_insert_image,
                "/image",
                CommandAction::InsertImage,
            ),
            (
                "table",
                t.insert_table,
                "/table",
                CommandAction::InsertBlock(10),
            ),
            (
                "code",
                t.insert_code_block,
                "```",
                CommandAction::InsertBlock(7),
            ),
            ("divider", t.insert_hr, "---", CommandAction::InsertBlock(9)),
            ("file", t.dlg_copy_file, "", CommandAction::CopyFile),
            ("copy", t.copy_as_html, "", CommandAction::CopyAsHtml),
            ("export-pdf", t.cmd_export_pdf, "", CommandAction::ExportPdf),
            (
                "export-word",
                t.cmd_export_docx,
                "",
                CommandAction::ExportDocx,
            ),
            ("image", t.cmd_export_image, "", CommandAction::ExportImage),
            (
                "read",
                t.cmd_print_browser,
                "",
                CommandAction::PrintDocument,
            ),
            (
                "export-html",
                t.export_themed_html,
                if mac { "⇧⌘E" } else { "Ctrl+Shift+E" },
                CommandAction::ExportHtml,
            ),
            (
                "sidebar",
                if self.sidebar {
                    t.collapse_sidebar
                } else {
                    t.expand_sidebar
                },
                if mac { "⌘\\" } else { "Ctrl+\\" },
                CommandAction::ToggleSidebar,
            ),
            (
                "sparkles",
                if self.ai_drawer_open {
                    t.cmd_close_ai_drawer
                } else {
                    t.cmd_open_ai_drawer
                },
                if mac { "⌘J" } else { "Ctrl+J" },
                CommandAction::ToggleAiDrawer,
            ),
            (
                "format",
                if self.show_toolbar {
                    t.cmd_hide_toolbar
                } else {
                    t.cmd_show_toolbar
                },
                "",
                CommandAction::ToggleToolbar,
            ),
            (
                "code",
                t.cmd_toggle_source_wysiwyg,
                if mac { "⇧⌘M" } else { "Ctrl+Shift+M" },
                CommandAction::ToggleSource,
            ),
            (
                "appearance",
                t.cmd_open_settings,
                if mac { "⌘," } else { "Ctrl+," },
                CommandAction::OpenAppearance,
            ),
            (
                "list",
                t.sc_sheet_title(),
                if mac { "⌘/" } else { "Ctrl+/" },
                CommandAction::OpenShortcutsHelp,
            ),
        ];
        for (ic, title, hint, action) in commands {
            items.push(CommandItem {
                icon: ic,
                category: t.cat_command,
                scope: CommandScope::Command,
                title: title.into(),
                hint: hint.into(),
                is_shortcut: !hint.is_empty(),
                action,
            });
        }
        if self.prefs.experimental_graph_view {
            items.push(CommandItem {
                icon: "graph",
                category: t.set_sec_experimental,
                scope: CommandScope::Command,
                title: t.set_exp_graph_view.into(),
                hint: String::new(),
                is_shortcut: false,
                action: CommandAction::ToggleGraphView,
            });
        }
        if self
            .active_tab()
            .is_some_and(|tab| tab.path.is_some() && !tab.saving)
        {
            items.push(CommandItem {
                icon: "edit",
                category: t.cat_command,
                scope: CommandScope::Command,
                title: t.dlg_rename_title.into(),
                hint: String::new(),
                is_shortcut: false,
                action: CommandAction::RenameCurrentFile,
            });
        }

        // 4. Appearance modes + 8 paired theme families
        for (title, mode) in [
            (t.cmd_appearance_light, AppearanceMode::Light),
            (t.cmd_appearance_dark, AppearanceMode::Dark),
            (t.cmd_appearance_system, AppearanceMode::System),
        ] {
            items.push(CommandItem {
                icon: "appearance",
                category: t.cat_appearance,
                scope: CommandScope::Command,
                title: title.into(),
                hint: if self.prefs.appearance == mode {
                    t.active_badge
                } else {
                    mode.as_str()
                }
                .into(),
                is_shortcut: false,
                action: CommandAction::SetAppearance(mode),
            });
        }
        for (idx, family) in all_theme_families().iter().enumerate() {
            let localized_name = t.theme_name(family.id, family.name, family.name_en);
            items.push(CommandItem {
                icon: "appearance",
                category: t.cat_theme,
                scope: CommandScope::Command,
                title: t.switch_theme_cmd(&localized_name),
                hint: if idx == self.palette {
                    t.active_badge
                } else {
                    family.id
                }
                .into(),
                is_shortcut: false,
                action: CommandAction::SetPalette(idx),
            });
        }

        // Support Raycast/VS Code style prefix scopes: `>` commands, `#` headings, `@` documents.
        let (scope, rest) = if let Some(r) = query.strip_prefix('>') {
            (Some(CommandScope::Command), r.trim())
        } else if let Some(r) = query.strip_prefix('#') {
            (Some(CommandScope::Outline), r.trim())
        } else if let Some(r) = query.strip_prefix('@') {
            (Some(CommandScope::Document), r.trim())
        } else {
            (None, query.as_str())
        };
        let scoped: Vec<CommandItem> = match scope {
            Some(want) => items.into_iter().filter(|i| i.scope == want).collect(),
            None => items,
        };
        if rest.is_empty() {
            scoped
        } else {
            let tokens: Vec<&str> = rest.split_whitespace().collect();
            scoped
                .into_iter()
                .filter(|item| {
                    let hay = format!(
                        "{} {} {}",
                        item.title.to_lowercase(),
                        item.category.to_lowercase(),
                        item.hint.to_lowercase()
                    );
                    tokens.iter().all(|tok| hay.contains(tok))
                })
                .collect()
        }
    }
    pub(in crate::desktop) fn run_highlighted_command(
        &mut self,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let items = self.command_items(c);
        let idx = self
            .panel_highlight
            .unwrap_or(0)
            .min(items.len().saturating_sub(1));
        if let Some(item) = items.into_iter().nth(idx) {
            self.run_command(item.action, w, c);
        }
    }
    pub(in crate::desktop) fn run_command(
        &mut self,
        action: CommandAction,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.panel = None;
        match action {
            CommandAction::ActivateTab(idx) => self.activate(idx, w, c),
            CommandAction::OpenFile(path) => self.open_path(path, w, c),
            CommandAction::OpenFolderSearch => self.open_folder_search(w, c),
            CommandAction::JumpHeading(offset) => {
                if let Some(writer) = self.active_writer() {
                    writer.update(c, |writer, c| writer.jump_to_heading(offset, w, c));
                    self.reveal_toc_heading(offset, c);
                    self.focus_writer(w, c);
                    c.notify();
                }
            }
            CommandAction::TogglePreview => {
                if let Some(writer) = self.active_writer() {
                    let next_preview = !writer.read(c).read_only;
                    self.set_mode(false, next_preview, w, c);
                }
            }
            CommandAction::NewDoc => self.new_document(w, c),
            CommandAction::RenameCurrentFile => {
                if let Some(path) = self
                    .active_tab()
                    .filter(|tab| !tab.saving)
                    .and_then(|tab| tab.path.clone())
                {
                    self.open_rename_file(path, w, c);
                }
            }
            CommandAction::OpenFolder => self.prompt_open(true, w, c),
            CommandAction::ToggleParagraphFocus => {
                self.toggle_paragraph_focus(c);
                self.focus_writer(w, c);
            }
            CommandAction::ToggleTypewriter => {
                self.toggle_typewriter(w, c);
                self.focus_writer(w, c);
            }
            CommandAction::InsertImage => self.prompt_insert_image(w, c),
            CommandAction::InsertBlock(idx) => {
                if let Some(writer) = self.active_writer() {
                    writer.update(c, |writer, c| writer.block(idx, w, c));
                    self.focus_writer(w, c);
                }
            }
            CommandAction::CopyFile => self.copy_active_file_to_clipboard(c),
            CommandAction::CopyAsHtml => self.copy_as_html(w, c),
            CommandAction::ExportPdf => self.open_export_pdf(w, c),
            CommandAction::ExportDocx => self.export_docx(w, c),
            CommandAction::ExportImage => self.export_image(w, c),
            CommandAction::PrintDocument => self.print_document(w, c),
            CommandAction::ExportHtml => self.export_html(w, c),
            CommandAction::ToggleSidebar => {
                self.sidebar = !self.sidebar;
                self.focus_writer(w, c);
                c.notify();
            }
            CommandAction::ToggleAiDrawer => self.toggle_ai_drawer(w, c),
            CommandAction::ToggleToolbar => {
                self.show_toolbar = !self.show_toolbar;
                self.focus_writer(w, c);
                c.notify();
            }
            CommandAction::ToggleSource => {
                if let Some(writer) = self.active_writer() {
                    let next = !writer.read(c).editor.source_mode();
                    self.set_mode(next, false, w, c);
                }
            }
            CommandAction::ToggleGraphView => {
                self.toggle_graph_view(w, c);
            }
            CommandAction::OpenAppearance => {
                self.settings_tab = 0;
                self.show_panel(Panel::Appearance, w, c);
            }
            CommandAction::OpenShortcutsHelp => {
                self.show_panel(Panel::ShortcutsHelp, w, c);
            }
            CommandAction::SetPalette(idx) => {
                self.set_palette(idx, w, c);
                self.focus_writer(w, c);
            }
            CommandAction::SetAppearance(mode) => {
                self.set_appearance(mode, w, c);
                self.focus_writer(w, c);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::desktop) enum CommandScope {
    Command,
    Outline,
    Document,
}

#[derive(Clone)]
pub(in crate::desktop) struct CommandItem {
    pub icon: &'static str,
    pub category: &'static str,
    pub scope: CommandScope,
    pub title: String,
    pub hint: String,
    pub is_shortcut: bool,
    pub action: CommandAction,
}

#[derive(Clone)]
pub(in crate::desktop) enum CommandAction {
    ActivateTab(usize),
    OpenFile(PathBuf),
    OpenFolderSearch,
    JumpHeading(usize),
    TogglePreview,
    ToggleGraphView,
    NewDoc,
    RenameCurrentFile,
    OpenFolder,
    ToggleParagraphFocus,
    ToggleTypewriter,
    InsertImage,
    InsertBlock(usize),
    CopyFile,
    CopyAsHtml,
    ExportPdf,
    ExportDocx,
    ExportImage,
    PrintDocument,
    ExportHtml,
    ToggleSidebar,
    ToggleAiDrawer,
    ToggleToolbar,
    ToggleSource,
    OpenAppearance,
    OpenShortcutsHelp,
    SetPalette(usize),
    SetAppearance(AppearanceMode),
}
