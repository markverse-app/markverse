//! Native Windows Explorer / Desktop Spacebar Quick Look listener.
//!
//! When enabled by the user, a lightweight background thread installs a
//! `WH_KEYBOARD_LL` hook that watches for bare `Space` presses while Windows
//! Explorer (including Windows 11 multi-tab windows) or the Desktop is focused
//! and no text-input control holds focus. The hook callback itself performs
//! zero COM or disk I/O (returning in microseconds) and posts to a dedicated
//! STA COM worker thread that resolves the selected file via `IShellWindows`.
//! If a single Markdown file is selected, [`QuickLookEvent::Preview`] is sent
//! to MarkVerse's GPUI runtime so it can open a centered read-only preview.
//!
//! On non-Windows targets this module compiles to clean no-ops.

use crate::file_assoc::MARKDOWN_EXTENSIONS;
use std::path::{Path, PathBuf};

/// Events emitted by the Windows Spacebar Quick Look background listener.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuickLookEvent {
    /// User pressed bare Space while a single Markdown file was selected in
    /// Explorer or on the Desktop. `source_hwnd` is the originating Explorer
    /// window handle so focus can be restored when the preview closes.
    Preview { path: PathBuf, source_hwnd: isize },
}

/// Returns `true` on platforms where Windows Explorer Spacebar Quick Look is supported.
pub const fn is_supported() -> bool {
    cfg!(target_os = "windows")
}

/// Returns `true` if `path` has a recognized Markdown file extension.
pub fn is_markdown_path(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let lower = ext.to_ascii_lowercase();
    let dotted = format!(".{lower}");
    MARKDOWN_EXTENSIONS.contains(&dotted.as_str()) || lower == "mdx"
}

/// Returns `true` if `class_name` is a known Windows text-input / editable control
/// where Space must never trigger Quick Look (file rename, address bar, search box).
#[cfg(any(target_os = "windows", test))]
pub(crate) fn is_text_input_class(class_name: &str) -> bool {
    let lower = class_name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "edit"
            | "richedit"
            | "richedit20w"
            | "richedit50w"
            | "richeditd2dpt"
            | "combobox"
            | "comboboxex32"
            | "autosuggestbox"
            | "textbox"
            | "windows.ui.core.corewindow"
    ) || lower.contains("searchbox")
        || lower.contains("richedit")
}

/// Returns `true` if `class_name` is a Windows Explorer window or the Desktop.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn is_explorer_or_desktop_class(class_name: &str) -> bool {
    matches!(
        class_name,
        "CabinetWClass" | "ExploreWClass" | "Progman" | "WorkerW"
    )
}

/// Handle to the running Quick Look listener. Supports toggling enabled state
/// at runtime (mounting / unmounting the low-level keyboard hook on demand)
/// and clean shutdown on application quit.
#[derive(Clone)]
pub struct QuickLookHandle {
    #[cfg(target_os = "windows")]
    inner: imp::QuickLookHandleInner,
}

impl QuickLookHandle {
    /// Enable or disable the Explorer Spacebar hook at runtime.
    pub fn set_enabled(&self, _enabled: bool) {
        #[cfg(target_os = "windows")]
        self.inner.set_enabled(_enabled);
    }

    /// Cleanly unhook and stop the background threads.
    pub fn shutdown(&self) {
        #[cfg(target_os = "windows")]
        self.inner.shutdown();
    }
}

/// Starts the Quick Look controller in the given initial enabled state.
///
/// On non-Windows targets, returns a no-op handle and an idle receiver.
#[cfg(not(target_os = "windows"))]
pub fn start(
    _initially_enabled: bool,
) -> Result<(QuickLookHandle, std::sync::mpsc::Receiver<QuickLookEvent>), String> {
    let (_tx, rx) = std::sync::mpsc::channel();
    Ok((QuickLookHandle {}, rx))
}

#[cfg(target_os = "windows")]
pub fn start(
    initially_enabled: bool,
) -> Result<(QuickLookHandle, std::sync::mpsc::Receiver<QuickLookEvent>), String> {
    let (inner, rx) = imp::start(initially_enabled)?;
    Ok((QuickLookHandle { inner }, rx))
}

/// Restores OS foreground focus to the Explorer window that triggered Quick Look.
#[cfg(not(target_os = "windows"))]
pub fn restore_foreground_window(_hwnd: isize) {}

#[cfg(target_os = "windows")]
pub fn restore_foreground_window(hwnd: isize) {
    imp::restore_foreground_window(hwnd);
}

#[cfg(target_os = "windows")]
mod imp {
    use super::{
        QuickLookEvent, is_explorer_or_desktop_class, is_markdown_path, is_text_input_class,
    };
    use std::{
        ffi::OsString,
        os::windows::ffi::OsStringExt,
        path::PathBuf,
        sync::{
            Arc,
            atomic::{AtomicBool, AtomicU32, Ordering},
            mpsc,
        },
        thread,
        time::{Duration, Instant},
    };
    use windows::{
        Win32::{
            Foundation::{HWND, LPARAM, LRESULT, WPARAM},
            System::{
                Com::{
                    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                    CoTaskMemFree, CoUninitialize, IDispatch, IServiceProvider,
                },
                LibraryLoader::GetModuleHandleW,
                Threading::GetCurrentThreadId,
                Variant::VARIANT,
            },
            UI::{
                Input::KeyboardAndMouse::{
                    GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VK_SPACE,
                },
                Shell::{
                    CSIDL_DESKTOP, IFolderView, IShellBrowser, IShellItemArray, IShellWindows,
                    IWebBrowserApp, SID_STopLevelBrowser, SIGDN_FILESYSPATH, SVGIO_SELECTION,
                    SWC_DESKTOP, SWFO_NEEDDISPATCH, ShellWindows,
                },
                WindowsAndMessaging::{
                    CallNextHookEx, FindWindowExW, GUITHREADINFO, GetClassNameW,
                    GetForegroundWindow, GetGUIThreadInfo, GetMessageW, GetWindowThreadProcessId,
                    HHOOK, KBDLLHOOKSTRUCT, MSG, PostThreadMessageW, SetForegroundWindow,
                    SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_APP, WM_KEYDOWN,
                    WM_KEYUP, WM_QUIT,
                },
            },
        },
        core::{Interface, w},
    };

    const WM_APP_SET_ENABLED: u32 = WM_APP + 41;

    static SPACE_HELD: AtomicBool = AtomicBool::new(false);
    static WORKER_TX: std::sync::OnceLock<mpsc::Sender<isize>> = std::sync::OnceLock::new();

    #[derive(Clone)]
    pub struct QuickLookHandleInner {
        hook_tid: Arc<AtomicU32>,
    }

    impl QuickLookHandleInner {
        pub fn set_enabled(&self, enabled: bool) {
            let tid = self.hook_tid.load(Ordering::Acquire);
            if tid != 0 {
                // SAFETY: `PostThreadMessageW` with a private `WM_APP` constant is safe.
                unsafe {
                    let _ = PostThreadMessageW(
                        tid,
                        WM_APP_SET_ENABLED,
                        WPARAM(usize::from(enabled)),
                        LPARAM(0),
                    );
                }
            }
        }

        pub fn shutdown(&self) {
            let tid = self.hook_tid.load(Ordering::Acquire);
            if tid != 0 {
                // SAFETY: Posting `WM_QUIT` terminates the hook thread's message loop cleanly.
                unsafe {
                    let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
                }
            }
        }
    }

    pub fn restore_foreground_window(hwnd: isize) {
        if hwnd == 0 {
            return;
        }
        // SAFETY: `SetForegroundWindow` safely ignores invalid or closed HWNDs.
        unsafe {
            let _ = SetForegroundWindow(HWND(hwnd as *mut core::ffi::c_void));
        }
    }

    fn window_class_name(hwnd: HWND) -> String {
        if hwnd.0.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 128];
        // SAFETY: `buf` is a valid stack buffer of length 128.
        let len = unsafe { GetClassNameW(hwnd, &mut buf) };
        if len <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..len as usize])
    }

    fn modifier_keys_down() -> bool {
        // SAFETY: `GetAsyncKeyState` is a thread-safe query.
        unsafe {
            let down = |vk: u16| (GetAsyncKeyState(i32::from(vk)) as u16 & 0x8000) != 0;
            down(VK_CONTROL.0)
                || down(VK_MENU.0)
                || down(VK_SHIFT.0)
                || down(VK_LWIN.0)
                || down(VK_RWIN.0)
        }
    }

    fn focus_is_editable(fg_hwnd: HWND) -> bool {
        // SAFETY: `GetWindowThreadProcessId` and `GetGUIThreadInfo` operate on
        // initialized stack structures.
        unsafe {
            let tid = GetWindowThreadProcessId(fg_hwnd, None);
            if tid == 0 {
                return true;
            }
            let mut info = GUITHREADINFO {
                cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            if GetGUIThreadInfo(tid, &mut info).is_err() {
                return false;
            }
            // Any active text caret inside Explorer means the user is typing
            // (inline rename, search bar, or address bar).
            if !info.hwndCaret.0.is_null() {
                return true;
            }
            let focus_class = window_class_name(info.hwndFocus);
            is_text_input_class(&focus_class)
        }
    }

    unsafe extern "system" fn keyboard_hook_proc(
        code: i32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if code >= 0 {
            let msg = wparam.0 as u32;
            // SAFETY: When `code >= 0`, `lparam` points to a valid `KBDLLHOOKSTRUCT`.
            let kb = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
            if kb.vkCode == u32::from(VK_SPACE.0) {
                if msg == WM_KEYUP {
                    SPACE_HELD.store(false, Ordering::Relaxed);
                } else if msg == WM_KEYDOWN {
                    let was_held = SPACE_HELD.swap(true, Ordering::Relaxed);
                    if !was_held && !modifier_keys_down() {
                        // SAFETY: `GetForegroundWindow` is safe to call from a hook.
                        let fg = unsafe { GetForegroundWindow() };
                        if !fg.0.is_null() {
                            let class_name = window_class_name(fg);
                            if is_explorer_or_desktop_class(&class_name)
                                && !focus_is_editable(fg)
                                && let Some(tx) = WORKER_TX.get()
                            {
                                let _ = tx.send(fg.0 as isize);
                            }
                        }
                    }
                }
            }
        }
        // SAFETY: Always chain to the next hook immediately (< 0.1ms).
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }

    /// Reads the single selected file path from the active Windows Explorer tab
    /// or the Windows Desktop via `IShellWindows`.
    fn resolve_selected_path(fg_hwnd: HWND) -> Option<PathBuf> {
        let class_name = window_class_name(fg_hwnd);
        let is_desktop = matches!(class_name.as_str(), "Progman" | "WorkerW");

        // SAFETY: Called exclusively on our STA COM worker thread.
        unsafe {
            let shell_windows: IShellWindows =
                CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).ok()?;

            if is_desktop {
                let mut desk_hwnd = 0i32;
                let loc = VARIANT::from(CSIDL_DESKTOP as i32);
                let empty = VARIANT::default();
                let disp: IDispatch = shell_windows
                    .FindWindowSW(&loc, &empty, SWC_DESKTOP, &mut desk_hwnd, SWFO_NEEDDISPATCH)
                    .ok()?;
                return selected_path_from_dispatch(&disp);
            }

            // On Windows 11 tabbed File Explorer, the active tab's `ShellTabWindowClass`
            // is the first matching child of `fg_hwnd`.
            let active_tab_hwnd =
                FindWindowExW(Some(fg_hwnd), None, w!("ShellTabWindowClass"), None).ok();

            let count = shell_windows.Count().ok()?;
            let mut fallback: Option<PathBuf> = None;

            for idx in 0..count {
                let Ok(disp) = shell_windows.Item(&VARIANT::from(idx)) else {
                    continue;
                };
                let Ok(wb) = disp.cast::<IWebBrowserApp>() else {
                    continue;
                };
                let Ok(wb_hwnd) = wb.HWND() else {
                    continue;
                };
                if wb_hwnd.0 != fg_hwnd.0 as isize {
                    continue;
                }

                // Prefer the exact active tab when Windows 11 tabs are present.
                if let Some(tab_hwnd) = active_tab_hwnd
                    && !tab_hwnd.0.is_null()
                    && let Ok(sp) = disp.cast::<IServiceProvider>()
                    && let Ok(browser) = sp.QueryService::<IShellBrowser>(&SID_STopLevelBrowser)
                    && let Ok(browser_hwnd) = browser.GetWindow()
                {
                    if browser_hwnd == tab_hwnd {
                        return selected_path_from_browser(&browser);
                    }
                    if fallback.is_none() {
                        fallback = selected_path_from_browser(&browser);
                    }
                    continue;
                }

                if let Some(path) = selected_path_from_dispatch(&disp) {
                    return Some(path);
                }
            }
            fallback
        }
    }

    unsafe fn selected_path_from_dispatch(disp: &IDispatch) -> Option<PathBuf> {
        let sp: IServiceProvider = disp.cast().ok()?;
        let browser: IShellBrowser = unsafe { sp.QueryService(&SID_STopLevelBrowser) }.ok()?;
        unsafe { selected_path_from_browser(&browser) }
    }

    unsafe fn selected_path_from_browser(browser: &IShellBrowser) -> Option<PathBuf> {
        let view = unsafe { browser.QueryActiveShellView() }.ok()?;
        let folder_view: IFolderView = view.cast().ok()?;
        let items: IShellItemArray = unsafe { folder_view.Items(SVGIO_SELECTION) }.ok()?;
        let count = unsafe { items.GetCount() }.ok()?;
        if count != 1 {
            return None;
        }
        let item = unsafe { items.GetItemAt(0) }.ok()?;
        let raw_name = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.ok()?;
        if raw_name.0.is_null() {
            return None;
        }
        let path_str = unsafe {
            let mut len = 0usize;
            while *raw_name.0.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(raw_name.0, len);
            let s = OsString::from_wide(slice);
            CoTaskMemFree(Some(raw_name.0 as *const core::ffi::c_void));
            s
        };
        Some(PathBuf::from(path_str))
    }

    pub fn start(
        initially_enabled: bool,
    ) -> Result<(QuickLookHandleInner, mpsc::Receiver<QuickLookEvent>), String> {
        let (event_tx, event_rx) = mpsc::channel::<QuickLookEvent>();
        let (work_tx, work_rx) = mpsc::channel::<isize>();
        let _ = WORKER_TX.set(work_tx);

        // STA COM worker thread: resolves Explorer selection off the keyboard hook thread.
        thread::Builder::new()
            .name("markverse-win-quicklook-com".into())
            .spawn(move || {
                // SAFETY: Initialize single-threaded apartment COM for `IShellWindows`.
                let com_ok = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
                let mut last_fire: Option<Instant> = None;

                while let Ok(raw_hwnd) = work_rx.recv() {
                    // Debounce rapid bounces (< 180ms).
                    if last_fire.is_some_and(|t| t.elapsed() < Duration::from_millis(180)) {
                        continue;
                    }
                    let fg = HWND(raw_hwnd as *mut core::ffi::c_void);
                    if let Some(path) = resolve_selected_path(fg)
                        && is_markdown_path(&path)
                        && path.is_file()
                    {
                        last_fire = Some(Instant::now());
                        if event_tx
                            .send(QuickLookEvent::Preview {
                                path,
                                source_hwnd: raw_hwnd,
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                }

                if com_ok {
                    // SAFETY: Balanced with `CoInitializeEx` above.
                    unsafe { CoUninitialize() };
                }
            })
            .map_err(|e| format!("failed to spawn quicklook COM worker: {e}"))?;

        let hook_tid = Arc::new(AtomicU32::new(0));
        let tid_ready = hook_tid.clone();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<()>(1);

        // Dedicated message-loop thread for `WH_KEYBOARD_LL`.
        thread::Builder::new()
            .name("markverse-win-quicklook-hook".into())
            .spawn(move || {
                // SAFETY: `GetCurrentThreadId` is always safe.
                let tid = unsafe { GetCurrentThreadId() };
                tid_ready.store(tid, Ordering::Release);
                let _ = ready_tx.send(());

                let mut hook: Option<HHOOK> = None;
                let install = |slot: &mut Option<HHOOK>| {
                    if slot.is_some() {
                        return;
                    }
                    // SAFETY: `keyboard_hook_proc` is a valid low-level keyboard hook callback.
                    unsafe {
                        let hmod = GetModuleHandleW(None).ok().map(Into::into);
                        if let Ok(h) =
                            SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook_proc), hmod, 0)
                        {
                            *slot = Some(h);
                        }
                    }
                };
                let uninstall = |slot: &mut Option<HHOOK>| {
                    if let Some(h) = slot.take() {
                        // SAFETY: `h` was returned by `SetWindowsHookExW`.
                        unsafe {
                            let _ = UnhookWindowsHookEx(h);
                        }
                    }
                    SPACE_HELD.store(false, Ordering::Relaxed);
                };

                if initially_enabled {
                    install(&mut hook);
                }

                let mut msg = MSG::default();
                // SAFETY: Standard Win32 thread message loop.
                while unsafe { GetMessageW(&mut msg, None, 0, 0).as_bool() } {
                    if msg.message == WM_APP_SET_ENABLED {
                        if msg.wParam.0 != 0 {
                            install(&mut hook);
                        } else {
                            uninstall(&mut hook);
                        }
                    }
                }

                uninstall(&mut hook);
            })
            .map_err(|e| format!("failed to spawn quicklook hook thread: {e}"))?;

        let _ = ready_rx.recv();
        Ok((QuickLookHandleInner { hook_tid }, event_rx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_markdown_extensions_case_insensitively() {
        assert!(is_markdown_path(Path::new("README.md")));
        assert!(is_markdown_path(Path::new("notes.MARKDOWN")));
        assert!(is_markdown_path(Path::new("post.mdx")));
        assert!(is_markdown_path(Path::new("doc.mkd")));
        assert!(!is_markdown_path(Path::new("image.png")));
        assert!(!is_markdown_path(Path::new("archive.zip")));
        assert!(!is_markdown_path(Path::new("Makefile")));
    }

    #[test]
    fn identifies_editable_controls_and_explorer_classes() {
        assert!(is_text_input_class("Edit"));
        assert!(is_text_input_class("RichEditD2DPT"));
        assert!(is_text_input_class("DirectSearchBox"));
        assert!(!is_text_input_class("DirectUIHWND"));
        assert!(!is_text_input_class("SysListView32"));

        assert!(is_explorer_or_desktop_class("CabinetWClass"));
        assert!(is_explorer_or_desktop_class("ExploreWClass"));
        assert!(is_explorer_or_desktop_class("Progman"));
        assert!(is_explorer_or_desktop_class("WorkerW"));
        assert!(!is_explorer_or_desktop_class("Notepad"));
    }
}
