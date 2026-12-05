//! AI assistant settings actions for [`Workbench`]: per-preset OS Keyring API key sync,
//! preset switching, temperature & model controls, and cancellable live connectivity probing.

use super::workbench::Workbench;
use crate::{
    ai::{AbortHandle, AiError, AiManager, ai_preset},
    preferences::AiProviderPresetId,
    secrets::{MemorySecretStore, SecretStore, ai_api_key_secret_name},
};
use gpui_kit::*;
use std::sync::Arc;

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
                    s.notice = Some(format!("写入系统密钥链失败：{err}"));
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
        let display_model = if ai.model.trim().is_empty() {
            preset.default_model.to_owned()
        } else {
            ai.model.clone()
        };
        self.ai_base_url
            .update(c, |i, c| i.set_value(display_url, w, c));
        self.ai_model
            .update(c, |i, c| i.set_value(display_model, w, c));
        self.ai_fast_model
            .update(c, |i, c| i.set_value(ai.fast_model, w, c));
        self.ai_system_prompt
            .update(c, |i, c| i.set_value(ai.system_prompt, w, c));
        self.load_ai_api_key(w, c);
    }

    pub(super) fn toggle_ai_enabled(&mut self, c: &mut Context<Self>) {
        self.prefs.ai.enabled = !self.prefs.ai.enabled;
        if !self.prefs.ai.enabled {
            self.cancel_ai_probe(c);
        }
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
        self.ai_model_pick_fast = false;

        let preset = ai_preset(preset_id);
        self.prefs.ai.preset = preset_id;
        // Reset base URL and primary model to the newly selected provider's curated defaults.
        self.prefs.ai.base_url.clear();
        self.prefs.ai.model.clear();
        self.prefs.ai.fast_model.clear();

        self.ai_base_url
            .update(c, |i, c| i.set_value(preset.default_base_url, w, c));
        self.ai_model
            .update(c, |i, c| i.set_value(preset.default_model, w, c));
        self.ai_fast_model.update(c, |i, c| i.set_value("", w, c));
        self.ai_api_key.update(c, |i, c| i.set_value("", w, c));
        self.ai_key_has_saved = false;

        self.load_ai_api_key(w, c);
        c.notify();
        self.persist_preferences(c);
    }

    pub(super) fn apply_ai_model_name(
        &mut self,
        model: String,
        fast: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if fast {
            self.prefs.ai.fast_model = model.clone();
            self.ai_fast_model
                .update(c, |i, c| i.set_value(model, w, c));
        } else {
            let preset = ai_preset(self.prefs.ai.preset);
            self.prefs.ai.model = if model == preset.default_model {
                String::new()
            } else {
                model.clone()
            };
            self.ai_model.update(c, |i, c| i.set_value(model, w, c));
            self.ai_probe_status = None;
        }
        c.notify();
        self.persist_preferences(c);
    }

    pub(super) fn set_ai_model_pick_fast(&mut self, fast: bool, c: &mut Context<Self>) {
        self.ai_model_pick_fast = fast;
        c.notify();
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
                        s.ai_models_status = Some((true, format!("已获取 {count} 个可用模型")));
                        s.ai_models_scroll.set_offset(point(px(0.), px(0.)));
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
            self.ai_probe_status = Some((false, "已取消连接测试".into()));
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
                s.ai_probe_status = Some(match result {
                    Ok(info) => {
                        let reply = if info.reply_preview.is_empty() {
                            String::new()
                        } else {
                            format!(" · 响应「{}」", info.reply_preview)
                        };
                        (
                            true,
                            format!("连接正常 · {}ms · {}{}", info.latency_ms, info.model, reply),
                        )
                    }
                    Err(AiError::Cancelled) => (false, "已取消连接测试".into()),
                    Err(err) => (false, err.to_string()),
                });
                c.notify();
            });
        })
        .detach();
    }
}
