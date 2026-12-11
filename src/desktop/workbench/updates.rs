//! Auto-update source selection, release checking, download progress, and install staging.

use super::{UpdateDownloadState, Workbench};
use gpui_kit::*;

impl Workbench {
    /// Switch update source (`GitHub` <-> `Cnb`), persist, and immediately refresh
    /// release metadata and changelogs from the newly selected source.
    pub(in crate::desktop) fn set_update_source(
        &mut self,
        source: crate::updater::UpdateSource,
        cx: &mut Context<Self>,
    ) {
        if self.prefs.update_source == source && self.update.fetched_source == Some(source) {
            return;
        }
        self.prefs.update_source = source;
        self.persist_preferences(cx);
        self.update.generation = self.update.generation.wrapping_add(1);
        self.update.releases.clear();
        self.update.expanded_tag = None;
        self.update.error = None;
        self.update.fetched_source = None;
        self.update.download = UpdateDownloadState::Idle;
        self.check_for_updates(cx);
    }

    pub(in crate::desktop) fn toggle_update_prerelease(&mut self, cx: &mut Context<Self>) {
        self.prefs.update_include_prerelease = !self.prefs.update_include_prerelease;
        self.persist_preferences(cx);
        cx.notify();
    }

    /// Return the latest available release strictly newer than `CURRENT_VERSION`
    /// under the user's prerelease preference, if any.
    pub(in crate::desktop) fn available_update(&self) -> Option<&crate::updater::ReleaseInfo> {
        let current = crate::updater::SemVer::current();
        crate::updater::find_latest_update(
            &self.update.releases,
            &current,
            self.prefs.update_include_prerelease,
        )
    }

    /// Silent background update check triggered shortly after app startup.
    /// Never surfaces errors or interrupts writing when offline or rate-limited;
    /// only reveals the subtle titlebar Update pill when a newer release exists.
    pub(in crate::desktop) fn check_for_updates_silent(&mut self, cx: &mut Context<Self>) {
        if self.ephemeral
            || !self.prefs.update_auto_check
            || self.update.checking
            || self.update.fetched_source.is_some()
        {
            return;
        }
        let source = self.prefs.update_source;
        self.update.generation = self.update.generation.wrapping_add(1);
        let generation = self.update.generation;
        self.update.checking = true;

        let worker = cx
            .background_executor()
            .spawn(async move { crate::updater::fetch_releases_blocking(source) });
        cx.spawn(async move |this, cx| {
            let res = worker.await;
            let _ = this.update(cx, |s, cx| {
                if s.update.generation != generation {
                    return;
                }
                s.update.checking = false;
                if let Ok(releases) = res {
                    s.update.fetched_source = Some(source);
                    s.update.expanded_tag = None;
                    s.update.releases = releases;
                    s.update.error = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Cancel an in-flight update download cleanly and remove its partial file.
    pub(in crate::desktop) fn cancel_update_download(&mut self, cx: &mut Context<Self>) {
        if let Some(flag) = self.update.download_cancel.take() {
            flag.store(true, std::sync::atomic::Ordering::Release);
        }
        self.update.download = UpdateDownloadState::Idle;
        cx.notify();
    }

    /// Fetch the release list and changelogs from the currently configured update
    /// source on a background worker thread.
    pub(in crate::desktop) fn check_for_updates(&mut self, cx: &mut Context<Self>) {
        let source = self.prefs.update_source;
        self.update.generation = self.update.generation.wrapping_add(1);
        let generation = self.update.generation;
        self.update.checking = true;
        self.update.error = None;
        cx.notify();

        let worker = cx
            .background_executor()
            .spawn(async move { crate::updater::fetch_releases_blocking(source) });
        cx.spawn(async move |this, cx| {
            let res = worker.await;
            let _ = this.update(cx, |s, cx| {
                if s.update.generation != generation {
                    return;
                }
                s.update.checking = false;
                s.update.fetched_source = Some(source);
                match res {
                    Ok(releases) => {
                        s.update.expanded_tag = None;
                        s.update.releases = releases;
                        s.update.error = None;
                    }
                    Err(err) => {
                        s.update.error = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Download the platform installer/archive for the latest available update
    /// with live progress polling, SHA-256 verification, and automatic silent
    /// install + relaunch upon completion.
    pub(in crate::desktop) fn download_latest_update(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = crate::updater::SemVer::current();
        let Some(latest) = crate::updater::find_latest_update(
            &self.update.releases,
            &current,
            self.prefs.update_include_prerelease,
        ) else {
            return;
        };
        let Some(asset) = latest.current_platform_asset().cloned() else {
            let url = latest.html_url.clone();
            cx.open_url(&url);
            return;
        };
        let tag = latest.tag_name.clone();
        let sha_url = latest.sha256sums_asset().map(|a| a.download_url.clone());
        let generation = self.update.generation;

        if let Some(prev) = self.update.download_cancel.take() {
            prev.store(true, std::sync::atomic::Ordering::Release);
        }
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.update.download_cancel = Some(cancel.clone());
        self.update.download = UpdateDownloadState::Downloading {
            tag: tag.clone(),
            downloaded: 0,
            total: asset.size,
        };
        cx.notify();

        let progress = std::sync::Arc::new((
            std::sync::atomic::AtomicU64::new(0),
            std::sync::atomic::AtomicU64::new(asset.size),
        ));
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let prog_w = progress.clone();
        let done_w = done.clone();
        let cancel_w = cancel.clone();
        let tag_w = tag.clone();

        let worker = cx.background_executor().spawn(async move {
            let res = crate::updater::download_release_asset_blocking(
                &tag_w,
                &asset,
                sha_url.as_deref(),
                &cancel_w,
                |got, tot| {
                    prog_w.0.store(got, std::sync::atomic::Ordering::Relaxed);
                    prog_w.1.store(tot, std::sync::atomic::Ordering::Relaxed);
                },
            );
            done_w.store(true, std::sync::atomic::Ordering::Release);
            res
        });

        // Poll progress atomics every 120ms on the UI executor for smooth Progress bar updates.
        let prog_ui = progress.clone();
        let done_ui = done.clone();
        let tag_ui = tag.clone();
        cx.spawn(async move |this, cx| {
            while !done_ui.load(std::sync::atomic::Ordering::Acquire) {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(120))
                    .await;
                let got = prog_ui.0.load(std::sync::atomic::Ordering::Relaxed);
                let tot = prog_ui.1.load(std::sync::atomic::Ordering::Relaxed);
                let keep_going = this
                    .update(cx, |s, cx| {
                        if s.update.generation != generation {
                            return false;
                        }
                        if matches!(s.update.download, UpdateDownloadState::Downloading { .. }) {
                            s.update.download = UpdateDownloadState::Downloading {
                                tag: tag_ui.clone(),
                                downloaded: got,
                                total: tot,
                            };
                            cx.notify();
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();

        let tag_done = tag.clone();
        cx.spawn(async move |this, cx| {
            let res = worker.await;
            let _ = this.update(cx, |s, cx| {
                if s.update.generation != generation {
                    return;
                }
                s.update.download_cancel = None;
                match res {
                    Ok(path) => {
                        // Stay non-intrusive: mark ready and let the user choose when to restart.
                        s.update.download = UpdateDownloadState::Ready {
                            tag: tag_done,
                            path,
                        };
                        cx.notify();
                    }
                    Err(err) if err == "cancelled" => {
                        s.update.download = UpdateDownloadState::Idle;
                        cx.notify();
                    }
                    Err(err) => {
                        s.update.download = UpdateDownloadState::Error(err);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// Seamlessly apply the verified downloaded update when the user clicks
    /// "Restart & Update": flushes session recovery checkpoints FIRST, and only
    /// once the session is safely persisted spawns the platform installer/replacer
    /// and quits the entire process so the new version installs cleanly and
    /// relaunches automatically.
    pub(in crate::desktop) fn install_downloaded_update(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let UpdateDownloadState::Ready { ref tag, ref path } = self.update.download else {
            return;
        };
        let tag = tag.clone();
        let path = path.clone();
        self.pending_update_install = Some((tag, path));
        self.update.download = UpdateDownloadState::Installing;
        cx.notify();
        self.keep_and_quit(window, cx);
    }

    pub(in crate::desktop) fn cancel_pending_update_install(&mut self) {
        if let Some((tag, path)) = self.pending_update_install.take() {
            self.update.download = UpdateDownloadState::Ready { tag, path };
        }
    }

    pub(in crate::desktop) fn launch_pending_update_and_quit(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((_tag, path)) = self.pending_update_install.take() else {
            return false;
        };
        self.exit_after_checkpoint = false;
        let path_bg = path.clone();
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move { crate::updater::apply_downloaded_update(&path_bg) })
                .await;
            let _ = this.update(cx, |s, cx| match outcome {
                Ok(crate::updater::InstallOutcome::Restarting) => {
                    cx.quit();
                }
                Ok(crate::updater::InstallOutcome::HandedOff) => {
                    s.reveal_in_file_manager(&path);
                    s.update.download = UpdateDownloadState::Idle;
                    cx.notify();
                }
                Err(err) => {
                    s.update.download = UpdateDownloadState::Error(err);
                    cx.notify();
                }
            });
        })
        .detach();
        true
    }
}
