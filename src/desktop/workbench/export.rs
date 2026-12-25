//! Printing, copy-as-HTML, standalone HTML export, and PDF export orchestration.

use super::{Panel, Workbench, default_user_dir};
use crate::storage;
use gpui_kit::*;
use std::{path::PathBuf, sync::Arc};

impl Workbench {
    fn build_export_theme(&self, p: crate::desktop::theme::Palette) -> crate::export::ExportTheme {
        crate::export::ExportTheme {
            paper: p.paper,
            rail: p.rail,
            edge: p.edge,
            ink: p.ink,
            muted: p.muted,
            accent: p.accent,
            dark: p.dark,
            serif: self.serif,
            prose_font: self.prefs.prose_font,
            prose_font_family: self.prefs.prose_font_family.clone(),
            code_font_family: self.prefs.code_font_family.clone(),
            prose_size: self.prose.round() as u8,
            line_height_x100: self.prefs.line_height_x100,
            code_size: self.prefs.code_size,
            code_ligatures: self.prefs.code_ligatures,
            column: self.column.round() as u16,
            language: self.prefs.language,
        }
    }
    pub(in crate::desktop) fn print_document(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let p = self.p();
        self.flush_active_prose(c);
        let Some(tab) = self.active_tab() else {
            self.dismiss(w, c);
            return;
        };
        let title = tab.name.clone();
        let source = tab.writer.read(c).editor.document.source().to_owned();
        let base_dir = tab
            .path
            .as_ref()
            .and_then(|p| p.parent())
            .map(PathBuf::from)
            .or_else(|| self.folder.clone());
        let mut html = crate::desktop::pdf_export::build_export_html(
            &title,
            &source,
            self.build_export_theme(p),
            p,
            base_dir.as_deref(),
            None,
        );
        if let Some(dir) = base_dir.as_deref()
            && let Ok(base_url) = url::Url::from_directory_path(dir)
            && let Some(pos) = html.find("<head>")
        {
            let tag = format!("<head>\n<base href=\"{base_url}\">");
            html.replace_range(pos..pos + 6, &tag);
        }
        const PRINT_SCRIPT_BODY: &str = "window.addEventListener('load',function(){setTimeout(function(){window.print();},120);});";
        let script_hash = crate::export::csp_script_sha256(PRINT_SCRIPT_BODY);
        html = crate::export::append_csp_script_hash(html, &script_hash);
        let print_script = format!("<script>{PRINT_SCRIPT_BODY}</script></body>");
        if let Some(pos) = html.rfind("</body>") {
            html.replace_range(pos..pos + 7, &print_script);
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        cleanup_stale_print_files();
        let temp_path = std::env::temp_dir().join(format!("markverse-print-{stamp}.html"));
        let t = crate::i18n::t(self.prefs.language);
        match write_private_temp_file(&temp_path, &html) {
            Ok(()) => {
                if let Ok(url) = url::Url::from_file_path(&temp_path) {
                    c.open_url(url.as_str());
                    self.dismiss(w, c);
                    self.notice = Some(t.notice_print_opened.into());
                    c.notify();
                } else {
                    let _ = std::fs::remove_file(&temp_path);
                    self.show_panel(Panel::Error(t.err_print_url.into()), w, c);
                }
            }
            Err(error) => {
                self.show_panel(
                    Panel::Error(t.print_preview_failed(&error.to_string())),
                    w,
                    c,
                );
            }
        }
    }
    pub(in crate::desktop) fn copy_as_html(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(writer_ent) = self.active_writer() else {
            self.dismiss(w, c);
            return;
        };
        let html = {
            let writer = writer_ent.read(c);
            if writer.is_prose_mode() {
                if let Some(multi) = &writer.table_multi_select {
                    let indices: Vec<usize> = multi.indices.iter().copied().collect();
                    let is_row = multi.axis == crate::desktop::prose_view::TableDragAxis::Row;
                    writer
                        .prose
                        .table_multi_html(multi.table_pos, is_row, &indices)
                } else {
                    writer.prose.selected_html()
                }
            } else {
                let source = writer.editor.document.source().to_owned();
                crate::prose_engine::ProseEngine::from_markdown(&source).selected_html()
            }
        };
        c.write_to_clipboard(ClipboardItem::new_string(html));
        self.dismiss(w, c);
        self.notice = Some(
            crate::i18n::t(self.prefs.language)
                .notice_copied_html
                .into(),
        );
        c.notify();
    }
    pub(in crate::desktop) fn export_html(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let p = self.p();
        self.flush_active_prose(c);
        let Some(tab) = self.active_tab() else {
            self.dismiss(w, c);
            return;
        };
        let title = tab.name.clone();
        let source = tab.writer.read(c).editor.document.source().to_owned();
        let base_dir = tab
            .path
            .as_ref()
            .and_then(|p| p.parent())
            .map(PathBuf::from)
            .or_else(|| self.folder.clone());
        let html = crate::desktop::pdf_export::build_export_html(
            &title,
            &source,
            self.build_export_theme(p),
            p,
            base_dir.as_deref(),
            None,
        );
        if self.ephemeral {
            c.write_to_clipboard(ClipboardItem::new_string(html));
            self.notice = Some(
                crate::i18n::t(self.prefs.language)
                    .notice_preview_copied_html
                    .into(),
            );
            self.dismiss(w, c);
            return;
        }
        let default_name = format!("{}.html", crate::export::strip_markdown_extension(&title));
        let directory = tab
            .path
            .as_ref()
            .and_then(|p| p.parent())
            .map(PathBuf::from)
            .or_else(|| self.folder.clone())
            .unwrap_or_else(default_user_dir);
        self.dismiss(w, c);
        let receiver = c.prompt_for_new_path(&directory, Some(&default_name));
        c.spawn_in(w, async move |this, c| {
            if let Ok(Ok(Some(path))) = receiver.await {
                let worker = c
                    .background_executor()
                    .spawn(async move { storage::save_as(&path, Arc::from(html)) });
                let result = worker.await;
                let _ = this.update_in(c, |s, w, c| match result {
                    Ok(file) => {
                        let fname = file.path.file_name().unwrap_or_default().to_string_lossy();
                        s.notice = Some(crate::i18n::t(s.prefs.language).exported_html(&fname));
                        c.notify();
                    }
                    Err(error) => s.show_panel(
                        Panel::Error(
                            crate::i18n::t(s.prefs.language).export_html_failed(&error.to_string()),
                        ),
                        w,
                        c,
                    ),
                });
            }
        })
        .detach();
    }
    pub(in crate::desktop) fn export_image(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.open_export_image(w, c);
    }
    pub(in crate::desktop) fn open_export_image(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.flush_active_prose(c);
        let Some((title, dir)) = self.active_tab().map(|tab| {
            (
                tab.name.clone(),
                tab.path
                    .as_ref()
                    .and_then(|p| p.parent())
                    .map(PathBuf::from),
            )
        }) else {
            self.dismiss(w, c);
            return;
        };
        self.export_image_title = title;
        self.export_image_dir = dir;
        self.show_panel(Panel::ExportImage, w, c);
        self.render_export_image_preview(w, c);
    }
    pub(in crate::desktop) fn render_export_image_preview(
        &mut self,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.flush_active_prose(c);
        let Some(tab) = self.active_tab() else {
            return;
        };
        let p = if self.export_image_light_card {
            crate::desktop::theme::THEME_FAMILIES[0].light
        } else {
            self.p()
        };
        let title = tab.name.clone();
        let source = tab.writer.read(c).editor.document.source().to_owned();
        let base_dir = self.export_image_dir.clone();
        let export_theme = self.build_export_theme(p);
        let lang = self.prefs.language;
        self.export_image_gen = self.export_image_gen.wrapping_add(1);
        let generation = self.export_image_gen;
        self.export_image_state = Some(super::ExportImageState::Rendering);
        c.notify();

        let worker = c.background_executor().spawn(async move {
            let html = crate::desktop::pdf_export::build_long_image_html(
                &title,
                &source,
                export_theme,
                p,
                base_dir.as_deref(),
            );
            crate::desktop::pdf_export::render_image_bytes(&html, lang)
        });
        c.spawn_in(w, async move |this, c| {
            let result = worker.await;
            let _ = this.update_in(c, |s, _, c| {
                if s.export_image_gen != generation || !matches!(s.panel, Some(Panel::ExportImage))
                {
                    return;
                }
                match result {
                    Ok(png_bytes) => {
                        let (width, height) = if png_bytes.len() >= 24 {
                            let w = u32::from_be_bytes([
                                png_bytes[16],
                                png_bytes[17],
                                png_bytes[18],
                                png_bytes[19],
                            ]);
                            let h = u32::from_be_bytes([
                                png_bytes[20],
                                png_bytes[21],
                                png_bytes[22],
                                png_bytes[23],
                            ]);
                            (w.max(1), h.max(1))
                        } else {
                            (1720, 1200)
                        };
                        let image =
                            Arc::new(Image::from_bytes(ImageFormat::Png, png_bytes.clone()));
                        s.export_image_state = Some(super::ExportImageState::Ready {
                            bytes: Arc::new(png_bytes),
                            image,
                            width,
                            height,
                        });
                    }
                    Err(error) => {
                        s.export_image_state =
                            Some(super::ExportImageState::Error(error.to_string()));
                    }
                }
                c.notify();
            });
        })
        .detach();
    }
    pub(in crate::desktop) fn copy_export_image_to_clipboard(
        &mut self,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(super::ExportImageState::Ready { image, .. }) = self.export_image_state.as_ref()
        else {
            return;
        };
        c.write_to_clipboard(ClipboardItem::new_image(image));
        self.dismiss(w, c);
        self.notice = Some(
            crate::i18n::t(self.prefs.language)
                .notice_copied_long_image
                .into(),
        );
        c.notify();
    }
    pub(in crate::desktop) fn save_export_image_to_disk(
        &mut self,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.ephemeral {
            self.notice = Some(
                crate::i18n::t(self.prefs.language)
                    .notice_preview_pdf_disabled
                    .into(),
            );
            self.dismiss(w, c);
            return;
        }
        let Some(super::ExportImageState::Ready { bytes, .. }) = self.export_image_state.as_ref()
        else {
            return;
        };
        let bytes = bytes.clone();
        let lang = self.prefs.language;
        let default_name = format!(
            "{}.png",
            crate::export::strip_markdown_extension(&self.export_image_title)
        );
        let directory = self
            .export_image_dir
            .clone()
            .or_else(|| self.folder.clone())
            .unwrap_or_else(default_user_dir);
        self.dismiss(w, c);
        let receiver = c.prompt_for_new_path(&directory, Some(&default_name));
        c.spawn_in(w, async move |this, c| {
            if let Ok(Ok(Some(mut path))) = receiver.await {
                if path.extension().is_none() {
                    path.set_extension("png");
                }
                let dest = path.clone();
                let worker = c.background_executor().spawn(async move {
                    crate::desktop::pdf_export::write_png_bytes_to_path(&bytes, &dest, lang)
                });
                let result = worker.await;
                let _ = this.update_in(c, |s, w, c| match result {
                    Ok(()) => {
                        let fname = path.file_name().unwrap_or_default().to_string_lossy();
                        s.notice = Some(crate::i18n::t(s.prefs.language).exported_image(&fname));
                        c.notify();
                    }
                    Err(error) => {
                        s.show_panel(
                            Panel::Error(
                                crate::i18n::t(s.prefs.language)
                                    .export_image_failed(&error.to_string()),
                            ),
                            w,
                            c,
                        );
                    }
                });
            }
        })
        .detach();
    }
    pub(in crate::desktop) fn open_export_pdf(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.active_tab().is_none() {
            self.dismiss(w, c);
            return;
        }
        if self.ephemeral {
            self.notice = Some(
                crate::i18n::t(self.prefs.language)
                    .notice_preview_pdf_disabled
                    .into(),
            );
            self.dismiss(w, c);
            return;
        }
        self.show_panel(Panel::ExportPdf, w, c);
    }
    pub(in crate::desktop) fn run_export_pdf(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let p = self.p();
        self.flush_active_prose(c);
        let Some(tab) = self.active_tab() else {
            self.dismiss(w, c);
            return;
        };
        if self.ephemeral {
            self.notice = Some(
                crate::i18n::t(self.prefs.language)
                    .notice_preview_pdf_disabled
                    .into(),
            );
            self.dismiss(w, c);
            return;
        }
        let title = tab.name.clone();
        let source = tab.writer.read(c).editor.document.source().to_owned();
        let base_dir = tab
            .path
            .as_ref()
            .and_then(|p| p.parent())
            .map(PathBuf::from)
            .or_else(|| self.folder.clone());
        let export_theme = self.build_export_theme(p);
        let pdf_config = self.pdf_export_config;
        let stem = crate::export::strip_markdown_extension(&title);
        let default_name = format!("{stem}.pdf");
        let directory = base_dir
            .clone()
            .or_else(|| self.folder.clone())
            .unwrap_or_else(default_user_dir);
        self.dismiss(w, c);
        let receiver = c.prompt_for_new_path(&directory, Some(&default_name));
        c.spawn_in(w, async move |this, c| {
            if let Ok(Ok(Some(mut path))) = receiver.await {
                if path
                    .extension()
                    .is_none_or(|ext| !ext.eq_ignore_ascii_case("pdf"))
                {
                    path.set_extension("pdf");
                }
                let _ = this.update(c, |s, c| {
                    s.notice = Some(crate::i18n::t(s.prefs.language).pdf_exporting.into());
                    c.notify();
                });
                let dest = path.clone();
                let worker = c.background_executor().spawn(async move {
                    let export_lang = export_theme.language;
                    let html = crate::desktop::pdf_export::build_export_html(
                        &title,
                        &source,
                        export_theme,
                        p,
                        base_dir.as_deref(),
                        Some(pdf_config),
                    );
                    crate::desktop::pdf_export::export_pdf_to_path(&html, &dest, export_lang)
                        .map(|()| dest)
                });
                let result = worker.await;
                let _ = this.update_in(c, |s, w, c| match result {
                    Ok(saved_path) => {
                        let fname = saved_path.file_name().unwrap_or_default().to_string_lossy();
                        s.notice = Some(crate::i18n::t(s.prefs.language).exported_pdf(&fname));
                        c.notify();
                    }
                    Err(error) => {
                        s.notice = None;
                        s.show_panel(
                            Panel::Error(
                                crate::i18n::t(s.prefs.language)
                                    .export_pdf_failed(&error.to_string()),
                            ),
                            w,
                            c,
                        );
                    }
                });
            }
        })
        .detach();
    }

    pub(in crate::desktop) fn export_docx(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.flush_active_prose(c);
        let Some(tab) = self.active_tab() else {
            self.dismiss(w, c);
            return;
        };
        if self.ephemeral {
            self.notice = Some(
                crate::i18n::t(self.prefs.language)
                    .notice_preview_docx_disabled
                    .into(),
            );
            self.dismiss(w, c);
            return;
        }
        let title = tab.name.clone();
        let source = tab.writer.read(c).editor.document.source().to_owned();
        let base_dir = tab
            .path
            .as_ref()
            .and_then(|p| p.parent())
            .map(PathBuf::from)
            .or_else(|| self.folder.clone());
        let remote_cache = self.image_cache.clone();
        let export_lang = self.prefs.language;
        let stem = crate::export::strip_markdown_extension(&title);
        let default_name = format!("{stem}.docx");
        let directory = base_dir
            .clone()
            .or_else(|| self.folder.clone())
            .unwrap_or_else(default_user_dir);
        self.dismiss(w, c);
        let receiver = c.prompt_for_new_path(&directory, Some(&default_name));
        c.spawn_in(w, async move |this, c| {
            if let Ok(Ok(Some(mut path))) = receiver.await {
                if path
                    .extension()
                    .is_none_or(|ext| !ext.eq_ignore_ascii_case("docx"))
                {
                    path.set_extension("docx");
                }
                let _ = this.update(c, |s, c| {
                    s.notice = Some(crate::i18n::t(s.prefs.language).docx_exporting.into());
                    c.notify();
                });
                let dest = path.clone();
                let worker = c.background_executor().spawn(async move {
                    crate::desktop::docx_export::export_docx_to_path(
                        &title,
                        &source,
                        base_dir.as_deref(),
                        Some(&remote_cache),
                        &dest,
                        export_lang,
                    )
                });
                let result = worker.await;
                let _ = this.update_in(c, |s, w, c| match result {
                    Ok(saved_path) => {
                        let fname = saved_path.file_name().unwrap_or_default().to_string_lossy();
                        s.notice = Some(crate::i18n::t(s.prefs.language).exported_docx(&fname));
                        c.notify();
                    }
                    Err(error) => {
                        s.notice = None;
                        s.show_panel(
                            Panel::Error(
                                crate::i18n::t(s.prefs.language)
                                    .export_docx_failed(&error.to_string()),
                            ),
                            w,
                            c,
                        );
                    }
                });
            }
        })
        .detach();
    }
}

fn write_private_temp_file(path: &std::path::Path, contents: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(path)?;
    file.write_all(contents.as_bytes())
}

fn cleanup_stale_print_files() {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    let cutoff = std::time::Duration::from_secs(600);
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !name.starts_with("markverse-print-") || !name.ends_with(".html") {
            continue;
        }
        if let Ok(meta) = entry.metadata()
            && meta.is_file()
            && let Ok(mtime) = meta.modified()
            && now.duration_since(mtime).is_ok_and(|age| age >= cutoff)
        {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}
