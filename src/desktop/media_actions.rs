//! Media asset actions for [`Workbench`]: image insertion (clipboard, drop, file picker),
//! background Local/S3 storage dispatch, OS Keyring secret sync, and S3 connectivity probing.

use super::workbench::{Panel, Workbench};
use crate::{
    media::{ImagePayload, MediaManager, PastedImage, StoreContext, s3_preset},
    preferences::{ImageNamingRule, ImageStorageMode, LocalImageLayout, S3PresetId},
    secrets::{MemorySecretStore, S3_SECRET_ACCESS_KEY, SecretStore},
};
use gpui_kit::*;
use std::{path::PathBuf, sync::Arc};

impl Workbench {
    /// Load saved S3 Secret Access Key from the OS Keyring on a background worker.
    pub(super) fn load_s3_secret(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.ephemeral {
            self.s3_secret_loaded = true;
            return;
        }
        let secrets = self.secrets.clone();
        let worker = c
            .background_executor()
            .spawn(async move { secrets.get(S3_SECRET_ACCESS_KEY) });
        c.spawn_in(w, async move |this, c| {
            let result = worker.await;
            let _ = this.update_in(c, |s, w, c| {
                s.s3_secret_loaded = true;
                if let Ok(Some(secret)) = result
                    && s.s3_secret_key.read(c).value().is_empty()
                {
                    s.s3_secret_key.update(c, |input, c| {
                        input.set_value(secret, w, c);
                    });
                }
                c.notify();
            });
        })
        .detach();
    }

    /// Persist the current S3 Secret Access Key input to the OS Keyring (never to `appearance.conf`).
    pub(super) fn persist_s3_secret(&mut self, c: &mut Context<Self>) {
        if self.ephemeral {
            let val = self.s3_secret_key.read(c).value().trim().to_owned();
            if val.is_empty() {
                let _ = self.secrets.delete(S3_SECRET_ACCESS_KEY);
            } else {
                let _ = self.secrets.set(S3_SECRET_ACCESS_KEY, &val);
            }
            return;
        }
        let val = self.s3_secret_key.read(c).value().trim().to_owned();
        let secrets = self.secrets.clone();
        let worker = c.background_executor().spawn(async move {
            if val.is_empty() {
                secrets.delete(S3_SECRET_ACCESS_KEY)
            } else {
                secrets.set(S3_SECRET_ACCESS_KEY, &val)
            }
        });
        c.spawn(async move |this, c| {
            let res = worker.await;
            let _ = this.update(c, |s, c| {
                if let Err(err) = res {
                    s.notice = Some(
                        crate::i18n::t(s.prefs.language).keychain_write_failed(&err.to_string()),
                    );
                    c.notify();
                }
            });
        })
        .detach();
    }

    /// Build a live snapshot of [`SecretStore`] incorporating any just-typed Secret Key
    /// so immediate uploads / connection tests always reflect the current UI input.
    fn effective_secret_store(&self, cx: &App) -> Arc<dyn SecretStore> {
        let typed = self.s3_secret_key.read(cx).value().trim().to_owned();
        if !typed.is_empty() {
            let mem = MemorySecretStore::new();
            let _ = mem.set(S3_SECRET_ACCESS_KEY, &typed);
            Arc::new(mem)
        } else {
            self.secrets.clone()
        }
    }

    /// Sync the media Settings `InputState` controls from `self.prefs.media`.
    pub(super) fn sync_media_inputs_from_prefs(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let media = self.prefs.media.clone();
        let display_custom_dir = if !media.local_custom_dir.trim().is_empty() {
            media.local_custom_dir.clone()
        } else if self.ephemeral {
            "MarkVerse/images".into()
        } else {
            crate::storage::display_path(&crate::media::default_local_media_dir())
        };
        self.media_custom_dir
            .update(c, |i, c| i.set_value(display_custom_dir, w, c));
        self.s3_endpoint
            .update(c, |i, c| i.set_value(media.s3.endpoint, w, c));
        self.s3_region
            .update(c, |i, c| i.set_value(media.s3.region, w, c));
        self.s3_bucket
            .update(c, |i, c| i.set_value(media.s3.bucket, w, c));
        self.s3_prefix
            .update(c, |i, c| i.set_value(media.s3.path_prefix, w, c));
        self.s3_public_domain
            .update(c, |i, c| i.set_value(media.s3.public_domain, w, c));
        self.s3_access_key
            .update(c, |i, c| i.set_value(media.s3.access_key_id, w, c));
        self.picgo_server_url
            .update(c, |i, c| i.set_value(media.picgo_server_url, w, c));
    }

    pub(super) fn set_image_storage_mode(&mut self, mode: ImageStorageMode, c: &mut Context<Self>) {
        self.prefs.media.storage = mode;
        self.s3_probe_status = None;
        self.font_picker = None;
        c.notify();
        self.persist_preferences(c);
    }

    pub(super) fn set_local_image_layout(
        &mut self,
        layout: LocalImageLayout,
        c: &mut Context<Self>,
    ) {
        self.prefs.media.local_layout = layout;
        c.notify();
        self.persist_preferences(c);
    }

    pub(super) fn set_image_naming_rule(&mut self, naming: ImageNamingRule, c: &mut Context<Self>) {
        self.prefs.media.naming = naming;
        c.notify();
        self.persist_preferences(c);
    }

    /// Reset custom local image directory back to the platform-standard default library.
    pub(super) fn reset_local_media_dir(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.prefs.media.local_custom_dir.clear();
        let display = if self.ephemeral {
            "MarkVerse/images".into()
        } else {
            crate::storage::display_path(&crate::media::default_local_media_dir())
        };
        self.media_custom_dir
            .update(c, |input, c| input.set_value(display, w, c));
        self.persist_preferences(c);
        c.notify();
    }

    /// Open native OS folder chooser to select a custom local image storage directory.
    pub(super) fn pick_local_media_dir(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let receiver = c.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(
                crate::i18n::t(self.prefs.language)
                    .prompt_choose_img_dir
                    .into(),
            ),
        });
        c.spawn_in(w, async move |this, c| {
            if let Ok(Ok(Some(paths))) = receiver.await
                && let Some(dir) = paths.into_iter().next()
            {
                let display = crate::storage::display_path(&dir);
                let _ = this.update_in(c, |s, w, c| {
                    s.prefs.media.local_layout = LocalImageLayout::CustomDir;
                    s.prefs.media.local_custom_dir = display.clone();
                    s.media_custom_dir
                        .update(c, |input, c| input.set_value(display, w, c));
                    s.persist_preferences(c);
                    c.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn toggle_load_remote_images(&mut self, c: &mut Context<Self>) {
        self.prefs.media.load_remote_images = !self.prefs.media.load_remote_images;
        self.sync_writers_preferences(c);
        c.notify();
        self.persist_preferences(c);
    }

    pub(super) fn apply_s3_preset(
        &mut self,
        preset_id: S3PresetId,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let prev_default = s3_preset(self.prefs.media.s3.preset).default_region;
        let next = s3_preset(preset_id);
        self.prefs.media.s3.preset = preset_id;
        self.prefs.media.s3.force_path_style = next.default_path_style;
        let cur_region = self.prefs.media.s3.region.trim().to_owned();
        if cur_region.is_empty() || cur_region == prev_default {
            self.prefs.media.s3.region = next.default_region.to_owned();
            self.s3_region
                .update(c, |i, c| i.set_value(next.default_region, w, c));
        }
        self.s3_probe_status = None;
        self.font_picker = None;
        c.notify();
        self.persist_preferences(c);
    }

    pub(super) fn toggle_s3_path_style(&mut self, c: &mut Context<Self>) {
        self.prefs.media.s3.force_path_style = !self.prefs.media.s3.force_path_style;
        self.s3_probe_status = None;
        self.font_picker = None;
        c.notify();
        self.persist_preferences(c);
    }

    /// Test S3 connectivity on a background worker thread and show live latency / diagnostics.
    pub(super) fn probe_s3_connection(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.s3_probe_busy {
            return;
        }
        crate::media::set_media_language(self.prefs.language);
        self.persist_s3_secret(c);
        self.s3_probe_busy = true;
        self.s3_probe_status = None;
        self.font_picker = None;
        c.notify();

        let prefs = self.prefs.media.clone();
        let secrets = self.effective_secret_store(c);
        let worker = c
            .background_executor()
            .spawn(async move { MediaManager::probe_s3(&prefs, &secrets) });
        c.spawn_in(w, async move |this, c| {
            let result = worker.await;
            let _ = this.update(c, |s, c| {
                s.s3_probe_busy = false;
                s.s3_probe_status = Some(match result {
                    Ok(probe) => (true, probe.message),
                    Err(err) => (false, err),
                });
                c.notify();
            });
        })
        .detach();
    }

    /// Test PicGo / PicList local HTTP server reachability with zero side effects.
    pub(super) fn probe_picgo_connection(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.picgo_probe_busy {
            return;
        }
        crate::media::set_media_language(self.prefs.language);
        self.picgo_probe_busy = true;
        self.picgo_probe_status = None;
        self.font_picker = None;
        c.notify();

        let prefs = self.prefs.media.clone();
        let worker = c
            .background_executor()
            .spawn(async move { MediaManager::probe_picgo(&prefs) });
        c.spawn_in(w, async move |this, c| {
            let result = worker.await;
            let _ = this.update(c, |s, c| {
                s.picgo_probe_busy = false;
                s.picgo_probe_status = Some(match result {
                    Ok(probe) => (true, probe.message),
                    Err(err) => (false, err),
                });
                c.notify();
            });
        })
        .detach();
    }

    /// Open native file picker to insert one or more local images through the active storage backend.
    pub(super) fn prompt_insert_image(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let t = crate::i18n::t(self.prefs.language);
        let Some(writer) = self.active_writer() else {
            self.notice = Some(t.notice_img_need_doc.into());
            c.notify();
            return;
        };
        if writer.read(c).read_only {
            self.notice = Some(t.notice_img_preview_readonly.into());
            c.notify();
            return;
        }
        self.cancel_input(w, c);
        let receiver = c.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t.prompt_choose_image.into()),
        });
        c.spawn_in(w, async move |this, c| match receiver.await {
            Ok(Ok(Some(paths))) => {
                let _ = this.update_in(c, |s, w, c| {
                    for path in paths {
                        if crate::media::is_image_path(&path) {
                            s.insert_image_file(path, w, c);
                        } else {
                            s.notice = Some(
                                crate::i18n::t(s.prefs.language)
                                    .notice_img_unsupported_fmt
                                    .into(),
                            );
                            c.notify();
                        }
                    }
                });
            }
            Ok(Err(error)) => {
                let _ = this.update_in(c, |s, w, c| {
                    s.show_panel(Panel::Error(error.to_string()), w, c)
                });
            }
            _ => {
                let _ = this.update_in(c, |s, w, c| {
                    s.focus_writer(w, c);
                    c.notify();
                });
            }
        })
        .detach();
    }

    /// Read a local image file on a background worker and store/insert it via [`MediaManager`].
    pub(super) fn insert_image_file(
        &mut self,
        path: PathBuf,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        if tab.writer.read(c).read_only {
            return;
        }
        let tab_id = tab.id;
        let ctx = StoreContext {
            doc_path: tab.path.clone(),
            workspace_dir: self.folder.clone(),
            ephemeral: self.ephemeral,
        };
        let prefs = self.prefs.media.clone();
        let secrets = self.effective_secret_store(c);

        let t = crate::i18n::t(self.prefs.language);
        self.media_uploading = true;
        self.notice = Some(match prefs.storage {
            ImageStorageMode::S3 => t.img_uploading_to(t.s3_preset_label(prefs.s3.preset)),
            ImageStorageMode::PicGo => t.img_uploading_to("PicGo"),
            ImageStorageMode::Local => t.notice_img_importing.into(),
        });
        c.notify();

        let is_remote = prefs.storage != ImageStorageMode::Local;
        let worker = c.background_executor().spawn(async move {
            let payload = match ImagePayload::from_file(&path) {
                Ok(p) => p,
                Err(e) => return (Err(e), None),
            };
            let res = MediaManager::store_image(&prefs, &secrets, &payload, &ctx);
            let keep = res.is_err().then_some(payload);
            (res, keep)
        });
        self.finish_image_store_task(tab_id, is_remote, worker, w, c);
    }

    /// Prepare and store a pasted screenshot on a background worker and insert it.
    pub(super) fn insert_image_payload(
        &mut self,
        image: PastedImage,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        if tab.writer.read(c).read_only {
            return;
        }
        let tab_id = tab.id;
        let ctx = StoreContext {
            doc_path: tab.path.clone(),
            workspace_dir: self.folder.clone(),
            ephemeral: self.ephemeral,
        };
        let prefs = self.prefs.media.clone();
        let secrets = self.effective_secret_store(c);

        let t = crate::i18n::t(self.prefs.language);
        self.media_uploading = true;
        self.notice = Some(match prefs.storage {
            ImageStorageMode::S3 => t.img_uploading_to(t.s3_preset_label(prefs.s3.preset)),
            ImageStorageMode::PicGo => t.img_uploading_to("PicGo"),
            ImageStorageMode::Local => t.notice_img_saving_pasted.into(),
        });
        c.notify();

        let is_remote = prefs.storage != ImageStorageMode::Local;
        let worker = c.background_executor().spawn(async move {
            let payload = match image.into_payload() {
                Ok(payload) => payload,
                Err(error) => return (Err(error), None),
            };
            let res = MediaManager::store_image(&prefs, &secrets, &payload, &ctx);
            let keep = res.is_err().then_some(payload);
            (res, keep)
        });
        self.finish_image_store_task(tab_id, is_remote, worker, w, c);
    }

    /// Switch image storage mode to Local (persisted) and save the previously failed image locally.
    pub(super) fn save_failed_image_locally(
        &mut self,
        tab_id: usize,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.prefs.media.storage = ImageStorageMode::Local;
        self.persist_preferences(c);

        let Some(payload) = self.pending_failed_image.take() else {
            self.dismiss(w, c);
            return;
        };
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id) else {
            self.dismiss(w, c);
            return;
        };
        let ctx = StoreContext {
            doc_path: tab.path.clone(),
            workspace_dir: self.folder.clone(),
            ephemeral: self.ephemeral,
        };
        let prefs = self.prefs.media.clone();
        let secrets = self.effective_secret_store(c);
        self.dismiss(w, c);
        self.media_uploading = true;
        self.notice = Some(
            crate::i18n::t(self.prefs.language)
                .notice_img_saving_pasted
                .into(),
        );
        c.notify();

        let worker = c.background_executor().spawn(async move {
            let res = MediaManager::store_image(&prefs, &secrets, &payload, &ctx);
            (res, None)
        });
        self.finish_image_store_task(tab_id, false, worker, w, c);
    }

    /// Open Settings directly on the Media & Image Hosting tab.
    pub(super) fn open_media_settings(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.pending_failed_image = None;
        self.settings_tab = 3;
        self.show_panel(Panel::Appearance, w, c);
    }

    fn finish_image_store_task(
        &mut self,
        tab_id: usize,
        is_s3: bool,
        worker: Task<(
            Result<crate::media::StoredImage, String>,
            Option<ImagePayload>,
        )>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        c.spawn_in(w, async move |this, c| {
            let (result, failed_payload) = worker.await;
            let _ = this.update_in(c, |s, w, c| {
                s.media_uploading = false;
                let Some(tab_idx) = s.tabs.iter().position(|t| t.id == tab_id) else {
                    s.notice = None;
                    c.notify();
                    return;
                };
                match result {
                    Ok(stored) => {
                        let snippet = format!("![{}]({})\n", stored.alt, stored.markdown_url);
                        let is_active = tab_idx == s.active;
                        s.tabs[tab_idx].writer.update(c, |writer, c| {
                            if !writer.read_only {
                                if writer.is_prose_mode() {
                                    if writer.prose.insert_image(&stored.markdown_url, &stored.alt)
                                    {
                                        writer.after_prose_edit(w, c);
                                    }
                                } else {
                                    let _ = writer.editor.insert(&snippet);
                                    writer.changed(w, c);
                                }
                            }
                            if is_active {
                                writer.focus(w, c);
                            }
                        });
                        let t = crate::i18n::t(s.prefs.language);
                        s.notice = if let Some(warning) = stored.warning {
                            Some(warning)
                        } else if stored.backend_label == "本地存储" {
                            Some(t.img_saved_to(&stored.markdown_url))
                        } else {
                            Some(t.img_uploaded_to(stored.backend_label))
                        };
                    }
                    Err(err) => {
                        if is_s3 && let Some(payload) = failed_payload {
                            s.notice = None;
                            s.pending_failed_image = Some(payload);
                            s.show_panel(Panel::ImageUploadFailed { error: err, tab_id }, w, c);
                            return;
                        }
                        s.notice = Some(crate::i18n::t(s.prefs.language).img_insert_failed(&err));
                    }
                }
                c.notify();
            });
        })
        .detach();
    }
}
