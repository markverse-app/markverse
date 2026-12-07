//! AI assistant settings actions for [`Workbench`]: per-preset OS Keyring API key sync,
//! preset switching, temperature & model controls, and cancellable live connectivity probing.

use super::{workbench::Workbench, writer::Writer};
use crate::{
    ai::{AbortHandle, AiError, AiManager, ChatMessage, StreamEvent, ai_preset},
    preferences::AiProviderPresetId,
    secrets::{MemorySecretStore, SecretStore, ai_api_key_secret_name},
};
use gpui_kit::*;
use std::sync::{Arc, mpsc};

/// Payload for dispatching an in-editor Inline AI rewrite or Ghost Ink stream.
pub(super) struct WriterAiJob {
    pub writer: Entity<Writer>,
    pub generation: u64,
    pub extra_system: String,
    pub messages: Vec<ChatMessage>,
    pub temperature_cap: Option<f32>,
    pub abort: AbortHandle,
    pub ghost_mode: bool,
}

impl Workbench {
    /// Load the active AI provider preset's API key from the OS Keyring on a background worker.
    /// Uses a monotonic generation guard so rapid preset switching never writes a stale key.
    pub(super) fn load_ai_api_key(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.ai_key_generation = self.ai_key_generation.wrapping_add(1);
        let generation = self.ai_key_generation;
        let preset_id = self.prefs.ai.preset;
        let secret_name = ai_api_key_secret_name(preset_id.as_str());

        if self.ephemeral {
            let val = self
                .secrets
                .get(&secret_name)
                .ok()
                .flatten()
                .unwrap_or_default();
            self.ai_key_has_saved = !val.trim().is_empty();
            self.ai_api_key.update(c, |input, c| {
                input.set_value(val, w, c);
            });
            return;
        }

        let secrets = self.secrets.clone();
        let worker = c
            .background_executor()
            .spawn(async move { secrets.get(&secret_name) });
        c.spawn_in(w, async move |this, c| {
            let result = worker.await;
            let _ = this.update_in(c, |s, w, c| {
                if s.ai_key_generation != generation {
                    return;
                }
                let val = result.ok().flatten().unwrap_or_default();
                s.ai_key_has_saved = !val.trim().is_empty();
                s.ai_api_key.update(c, |input, c| {
                    input.set_value(val, w, c);
                });
                c.notify();
            });
        })
        .detach();
    }

    /// Persist the current AI API key input for the active provider preset into the OS Keyring.
    /// Never writes credentials into `appearance.conf`.
    pub(super) fn persist_ai_api_key(&mut self, c: &mut Context<Self>) {
        let preset_id = self.prefs.ai.preset;
        let secret_name = ai_api_key_secret_name(preset_id.as_str());
        let val = self.ai_api_key.read(c).value().trim().to_owned();
        self.ai_key_has_saved = !val.is_empty();

        if self.ephemeral {
            if val.is_empty() {
                let _ = self.secrets.delete(&secret_name);
            } else {
                let _ = self.secrets.set(&secret_name, &val);
            }
            c.notify();
            return;
        }

        let secrets = self.secrets.clone();
        let worker = c.background_executor().spawn(async move {
            if val.is_empty() {
                secrets.delete(&secret_name)
            } else {
                secrets.set(&secret_name, &val)
            }
        });
        c.spawn(async move |this, c| {
            let res = worker.await;
            let _ = this.update(c, |s, c| {
                if let Err(err) = res {
                    s.notice = Some(
                        crate::i18n::t(s.prefs.language).keychain_write_failed(&err.to_string()),
                    );
                }
                c.notify();
            });
        })
        .detach();
    }

    /// Build a live [`SecretStore`] snapshot reflecting any just-typed API key for the active preset.
    pub(super) fn effective_ai_secret_store(&self, cx: &App) -> Arc<dyn SecretStore> {
        let typed = self.ai_api_key.read(cx).value().trim().to_owned();
        if !typed.is_empty() {
            let key_name = ai_api_key_secret_name(self.prefs.ai.preset.as_str());
            let mem = MemorySecretStore::new();
            let _ = mem.set(&key_name, &typed);
            Arc::new(mem)
        } else {
            self.secrets.clone()
        }
    }

    /// Sync AI Settings `InputState` controls from `self.prefs.ai` and reload the preset's Keyring key.
    pub(super) fn sync_ai_inputs_from_prefs(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let ai = self.prefs.ai.clone();
        let preset = ai_preset(ai.preset);
        let display_url = if ai.base_url.trim().is_empty() {
            preset.default_base_url.to_owned()
        } else {
            ai.base_url.clone()
        };
        self.ai_base_url
            .update(c, |i, c| i.set_value(display_url, w, c));
        self.ai_system_prompt
            .update(c, |i, c| i.set_value(ai.system_prompt, w, c));
        self.load_ai_api_key(w, c);
    }

    pub(super) fn toggle_ai_enabled(&mut self, c: &mut Context<Self>) {
        self.prefs.ai.enabled = !self.prefs.ai.enabled;
        if !self.prefs.ai.enabled {
            self.cancel_ai_probe(c);
        }
        self.sync_writers_preferences(c);
        c.notify();
        self.persist_preferences(c);
    }

    pub(super) fn select_ai_preset(
        &mut self,
        preset_id: AiProviderPresetId,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.prefs.ai.preset == preset_id {
            return;
        }
        // Flush any unsaved key input for the outgoing preset before switching.
        self.persist_ai_api_key(c);
        self.cancel_ai_probe(c);
        self.ai_probe_status = None;
        self.ai_models_generation = self.ai_models_generation.wrapping_add(1);
        self.ai_models_busy = false;
        self.ai_models_fetched.clear();
        self.ai_models_status = None;

        let preset = ai_preset(preset_id);
        self.prefs.ai.preset = preset_id;
        // Reset base URL and primary model to the newly selected provider's curated defaults.
        self.prefs.ai.base_url.clear();
        self.prefs.ai.model.clear();
        self.prefs.ai.fast_model.clear();

        self.ai_base_url
            .update(c, |i, c| i.set_value(preset.default_base_url, w, c));
        self.ai_api_key.update(c, |i, c| i.set_value("", w, c));
        self.ai_key_has_saved = false;
        self.font_picker = None;

        self.load_ai_api_key(w, c);
        c.notify();
        self.persist_preferences(c);
    }

    pub(super) fn apply_ai_model_name(&mut self, model: String, fast: bool, c: &mut Context<Self>) {
        let trimmed = model.trim().to_owned();
        if fast {
            self.prefs.ai.fast_model = trimmed;
        } else {
            let preset = ai_preset(self.prefs.ai.preset);
            self.prefs.ai.model = if trimmed == preset.default_model {
                String::new()
            } else {
                trimmed
            };
            self.ai_probe_status = None;
        }
        self.font_picker = None;
        c.notify();
        self.persist_preferences(c);
    }

    /// Actively fetch the provider's live `/models` list on a background worker.
    pub(super) fn fetch_ai_models(&mut self, c: &mut Context<Self>) {
        if self.ai_models_busy {
            return;
        }
        self.persist_ai_api_key(c);
        self.ai_models_generation = self.ai_models_generation.wrapping_add(1);
        let generation = self.ai_models_generation;
        self.ai_models_busy = true;
        self.ai_models_status = None;
        c.notify();

        let ai_prefs = self.prefs.ai.clone();
        let secrets = self.effective_ai_secret_store(c);
        let abort = AbortHandle::new();
        let worker = c.background_executor().spawn(async move {
            let mgr = AiManager::new(ai_prefs, secrets);
            mgr.list_models(&abort)
        });

        c.spawn(async move |this, c| {
            let result = worker.await;
            let _ = this.update(c, |s, c| {
                if s.ai_models_generation != generation {
                    return;
                }
                s.ai_models_busy = false;
                match result {
                    Ok(models) => {
                        let count = models.len();
                        s.ai_models_fetched = models;
                        s.ai_models_status = Some((
                            true,
                            crate::i18n::t(s.prefs.language).ai_models_fetched(count),
                        ));
                    }
                    Err(err) => {
                        s.ai_models_status = Some((false, err.to_string()));
                    }
                }
                c.notify();
            });
        })
        .detach();
    }

    pub(super) fn reset_ai_base_url(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let def = ai_preset(self.prefs.ai.preset).default_base_url;
        self.prefs.ai.base_url.clear();
        self.ai_base_url.update(c, |i, c| i.set_value(def, w, c));
        self.ai_probe_status = None;
        c.notify();
        self.persist_preferences(c);
    }

    pub(super) fn set_ai_temperature(&mut self, temp_x100: u16, c: &mut Context<Self>) {
        self.prefs.ai.temperature_x100 = temp_x100.min(200);
        c.notify();
        self.persist_preferences(c);
    }

    pub(super) fn cancel_ai_probe(&mut self, c: &mut Context<Self>) {
        if let Some(handle) = self.ai_probe_abort.take() {
            handle.abort();
        }
        if self.ai_probe_busy {
            self.ai_probe_busy = false;
            self.ai_probe_status = Some((
                false,
                crate::i18n::t(self.prefs.language)
                    .notice_probe_cancelled
                    .into(),
            ));
            c.notify();
        }
    }

    /// Run a live streaming connectivity test against the active AI provider on a background worker.
    pub(super) fn probe_ai_connection(&mut self, c: &mut Context<Self>) {
        if self.ai_probe_busy {
            self.cancel_ai_probe(c);
            return;
        }
        self.persist_ai_api_key(c);

        let abort = AbortHandle::new();
        self.ai_probe_busy = true;
        self.ai_probe_abort = Some(abort.clone());
        self.ai_probe_status = None;
        c.notify();

        let ai_prefs = self.prefs.ai.clone();
        let secrets = self.effective_ai_secret_store(c);
        let worker = c.background_executor().spawn(async move {
            let mgr = AiManager::new(ai_prefs, secrets);
            mgr.probe(&abort)
        });

        c.spawn(async move |this, c| {
            let result = worker.await;
            let _ = this.update(c, |s, c| {
                s.ai_probe_busy = false;
                s.ai_probe_abort = None;
                let t = crate::i18n::t(s.prefs.language);
                s.ai_probe_status = Some(match result {
                    Ok(info) => (
                        true,
                        t.ai_probe_ok(info.latency_ms, &info.model, &info.reply_preview),
                    ),
                    Err(AiError::Cancelled) => (false, t.notice_probe_cancelled.into()),
                    Err(err) => (false, err.to_string()),
                });
                c.notify();
            });
        })
        .detach();
    }

    /// Stream an in-editor Inline AI rewrite or Ghost Ink continuation on a background
    /// thread and coalesce token deltas back to the target `Writer` at ~40fps.
    pub(super) fn dispatch_writer_ai_stream(&mut self, job: WriterAiJob, c: &mut Context<Self>) {
        let WriterAiJob {
            writer,
            generation,
            extra_system,
            messages,
            temperature_cap,
            abort,
            ghost_mode,
        } = job;
        enum Chunk {
            Delta(String),
            Reasoning(String),
            Done(Option<String>),
        }
        let (tx, rx) = mpsc::channel::<Chunk>();
        let ai_prefs = self.prefs.ai.clone();
        let secrets = self.effective_ai_secret_store(c);
        let worker_abort = abort.clone();
        let max_tokens = if ghost_mode { Some(180) } else { None };

        c.background_executor()
            .spawn(async move {
                let mgr = AiManager::new(ai_prefs, secrets);
                let res = mgr.stream(
                    messages,
                    Some(&extra_system),
                    ghost_mode,
                    max_tokens,
                    temperature_cap,
                    &worker_abort,
                    &mut |ev| match ev {
                        StreamEvent::Delta(s) => {
                            let _ = tx.send(Chunk::Delta(s));
                        }
                        StreamEvent::ReasoningDelta(s) => {
                            let _ = tx.send(Chunk::Reasoning(s));
                        }
                        StreamEvent::Done(_) => {}
                    },
                );
                let err_msg = match res {
                    Ok(_) => None,
                    Err(AiError::Cancelled) => Some(String::new()),
                    Err(e) => Some(e.to_string()),
                };
                let _ = tx.send(Chunk::Done(err_msg));
            })
            .detach();

        let weak_writer = writer.downgrade();
        c.spawn(async move |this, cx| {
            let mut finished = false;
            while !finished {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(24))
                    .await;
                let mut delta_buf = String::new();
                let mut reason_buf = String::new();
                let mut done_err: Option<Option<String>> = None;
                loop {
                    match rx.try_recv() {
                        Ok(Chunk::Delta(s)) => delta_buf.push_str(&s),
                        Ok(Chunk::Reasoning(s)) => reason_buf.push_str(&s),
                        Ok(Chunk::Done(err)) => {
                            done_err = Some(err);
                            finished = true;
                            break;
                        }
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => {
                            done_err = Some(None);
                            finished = true;
                            break;
                        }
                    }
                }
                if !delta_buf.is_empty() || !reason_buf.is_empty() {
                    let _ = weak_writer.update(cx, |w, cx| {
                        if ghost_mode {
                            if !delta_buf.is_empty() {
                                w.on_ghost_ink_delta(generation, &delta_buf, cx);
                            }
                        } else {
                            if !reason_buf.is_empty() {
                                w.on_inline_ai_delta(generation, &reason_buf, true, cx);
                            }
                            if !delta_buf.is_empty() {
                                w.on_inline_ai_delta(generation, &delta_buf, false, cx);
                            }
                        }
                    });
                }
                if let Some(err) = done_err {
                    // Empty string sentinel means user cancelled cleanly; don't show error banner.
                    let clean_err = err.filter(|m| !m.is_empty());
                    let _ = weak_writer.update(cx, |w, cx| {
                        if ghost_mode {
                            w.on_ghost_ink_finish(generation, clean_err.clone(), cx);
                        } else {
                            w.on_inline_ai_finish(generation, clean_err.clone(), cx);
                        }
                    });
                    if ghost_mode && let Some(msg) = clean_err {
                        let _ = this.update(cx, |s, cx| {
                            s.notice = Some(msg);
                            cx.notify();
                        });
                    }
                }
            }
        })
        .detach();
    }
}
