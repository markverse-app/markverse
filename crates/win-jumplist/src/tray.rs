//! Native system tray icon, taskbar-hide/restore, and OS-level global hotkey
//! support for MarkVerse.
//!
//! Currently implemented natively on Windows via Win32 `Shell_NotifyIconW`,
//! `ShowWindow(SW_HIDE / SW_SHOW)`, and `RegisterHotKey` on a dedicated
//! background message-loop thread. Non-Windows targets compile to clean no-ops
//! so desktop code stays platform-agnostic.

/// Events emitted by the system tray icon or global hotkey listener.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    /// Left-click on tray icon or "Show / Hide" menu entry.
    ToggleWindow,
    /// Global summon/hide hotkey pressed anywhere in the OS.
    GlobalHotkey,
    /// "New Document" clicked from tray context menu.
    NewDocument,
    /// "Quit" clicked from tray context menu.
    Quit,
}

/// Localized labels for the system tray tooltip and context menu.
#[derive(Clone, Debug)]
pub struct TrayLabels {
    pub tooltip: String,
    pub show_hide: String,
    pub new_document: String,
    pub quit: String,
}

impl Default for TrayLabels {
    fn default() -> Self {
        Self {
            tooltip: "MarkVerse".into(),
            show_hide: "Show / Hide MarkVerse".into(),
            new_document: "New Document".into(),
            quit: "Quit".into(),
        }
    }
}

/// Returns `true` on platforms where native system tray + global hotkey are implemented.
pub const fn is_supported() -> bool {
    cfg!(target_os = "windows")
}

/// Platform-independent parsed global hotkey specification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParsedHotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub vk: u32,
}

/// Parses a canonical GPUI-style shortcut string (e.g. `"ctrl-alt-m"`,
/// `"alt-shift-space"`, `"ctrl-alt-f12"`) into modifiers + Win32 virtual key.
pub fn parse_global_hotkey(binding: &str) -> Result<ParsedHotkey, String> {
    let trimmed = binding.trim();
    if trimmed.is_empty() {
        return Err("empty shortcut".into());
    }
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut win = false;
    let mut key_token: Option<String> = None;

    // Handle trailing `-` key (e.g. `"ctrl--"` or `"ctrl-alt--"`), matching
    // `preferences::format_shortcut_display`.
    let mod_source = if let Some(prefix) = trimmed.strip_suffix("--") {
        if prefix.is_empty() || prefix.ends_with('-') {
            return Err(format!("invalid shortcut '{binding}'"));
        }
        key_token = Some("-".to_owned());
        prefix
    } else if trimmed == "-" {
        key_token = Some("-".to_owned());
        ""
    } else {
        if trimmed.starts_with('-') || trimmed.ends_with('-') {
            return Err(format!("invalid shortcut '{binding}'"));
        }
        trimmed
    };

    if !mod_source.is_empty() {
        for raw in mod_source.split('-') {
            let tok = raw.trim().to_ascii_lowercase();
            if tok.is_empty() {
                return Err(format!("invalid shortcut '{binding}'"));
            }
            match tok.as_str() {
                "ctrl" | "control" => ctrl = true,
                "alt" | "option" => alt = true,
                "shift" => shift = true,
                "cmd" | "super" | "win" | "meta" => win = true,
                _ => {
                    if key_token.is_some() {
                        return Err(format!("multiple key tokens in '{binding}'"));
                    }
                    key_token = Some(tok);
                }
            }
        }
    }

    let key = key_token.ok_or_else(|| format!("missing key in '{binding}'"))?;
    let (vk, is_fn_key) = map_key_to_vk(&key).ok_or_else(|| format!("unsupported key '{key}'"))?;
    if !is_fn_key && !(ctrl || alt || shift || win) {
        return Err("global hotkey requires at least one modifier key".into());
    }
    Ok(ParsedHotkey {
        ctrl,
        alt,
        shift,
        win,
        vk,
    })
}

fn map_key_to_vk(key: &str) -> Option<(u32, bool)> {
    let bytes = key.as_bytes();
    if bytes.len() == 1 {
        let b = bytes[0];
        if b.is_ascii_lowercase() {
            return Some((u32::from(b.to_ascii_uppercase()), false));
        }
        if b.is_ascii_digit() {
            return Some((u32::from(b), false));
        }
        return match b {
            b'-' => Some((0xBD, false)),  // VK_OEM_MINUS
            b'=' => Some((0xBB, false)),  // VK_OEM_PLUS
            b'[' => Some((0xDB, false)),  // VK_OEM_4
            b']' => Some((0xDD, false)),  // VK_OEM_6
            b'\\' => Some((0xDC, false)), // VK_OEM_5
            b';' => Some((0xBA, false)),  // VK_OEM_1
            b'\'' => Some((0xDE, false)), // VK_OEM_7
            b',' => Some((0xBC, false)),  // VK_OEM_COMMA
            b'.' => Some((0xBE, false)),  // VK_OEM_PERIOD
            b'/' => Some((0xBF, false)),  // VK_OEM_2
            b'`' => Some((0xC0, false)),  // VK_OEM_3
            _ => None,
        };
    }
    match key {
        "space" => Some((0x20, false)),
        "tab" => Some((0x09, false)),
        "enter" | "return" => Some((0x0D, false)),
        "escape" | "esc" => Some((0x1B, false)),
        "backspace" => Some((0x08, false)),
        "delete" => Some((0x2E, false)),
        "insert" => Some((0x2D, false)),
        "home" => Some((0x24, false)),
        "end" => Some((0x23, false)),
        "pageup" => Some((0x21, false)),
        "pagedown" => Some((0x22, false)),
        "left" => Some((0x25, false)),
        "up" => Some((0x26, false)),
        "right" => Some((0x27, false)),
        "down" => Some((0x28, false)),
        "f1" => Some((0x70, true)),
        "f2" => Some((0x71, true)),
        "f3" => Some((0x72, true)),
        "f4" => Some((0x73, true)),
        "f5" => Some((0x74, true)),
        "f6" => Some((0x75, true)),
        "f7" => Some((0x76, true)),
        "f8" => Some((0x77, true)),
        "f9" => Some((0x78, true)),
        "f10" => Some((0x79, true)),
        "f11" => Some((0x7A, true)),
        "f12" => Some((0x7B, true)),
        _ => None,
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::{TrayEvent, TrayLabels};
    use std::sync::mpsc;

    #[derive(Clone, Default)]
    pub struct TrayHandle;

    pub fn start(_labels: TrayLabels) -> Result<(TrayHandle, mpsc::Receiver<TrayEvent>), String> {
        let (_tx, rx) = mpsc::channel();
        Ok((TrayHandle, rx))
    }

    impl TrayHandle {
        pub fn set_visible(&self, _visible: bool) {}
        pub fn update_labels(&self, _labels: TrayLabels) {}
        pub fn set_global_hotkey(&self, _binding: Option<&str>) -> Result<(), String> {
            Ok(())
        }
        pub fn hide_app_windows(&self) -> bool {
            false
        }
        pub fn show_app_windows(&self) -> bool {
            false
        }
        pub fn is_app_foreground(&self) -> bool {
            false
        }
        pub fn has_hidden_windows(&self) -> bool {
            false
        }
        pub fn shutdown(&self) {}
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use super::{ParsedHotkey, TrayEvent, TrayLabels, parse_global_hotkey};
    use std::{
        sync::{
            Arc, Mutex, OnceLock,
            atomic::{AtomicBool, AtomicIsize, Ordering},
            mpsc,
        },
        thread,
    };
    use windows::{
        Win32::{
            Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM},
            System::{
                LibraryLoader::GetModuleHandleW,
                Threading::{AttachThreadInput, GetCurrentProcessId, GetCurrentThreadId},
            },
            UI::{
                Input::KeyboardAndMouse::{
                    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
                    RegisterHotKey, SetFocus, UnregisterHotKey,
                },
                Shell::{
                    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
                    NOTIFYICONDATAW, Shell_NotifyIconW,
                },
                WindowsAndMessaging::{
                    AppendMenuW, BringWindowToTop, CreatePopupMenu, CreateWindowExW,
                    DefWindowProcW, DestroyMenu, DestroyWindow, DispatchMessageW, EnumWindows,
                    GW_OWNER, GetCursorPos, GetForegroundWindow, GetMessageW, GetWindow,
                    GetWindowThreadProcessId, HICON, IDI_APPLICATION, IMAGE_ICON, IsIconic,
                    IsWindow, IsWindowVisible, LR_DEFAULTSIZE, LR_SHARED, LoadIconW, LoadImageW,
                    MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
                    RegisterWindowMessageW, SW_HIDE, SW_RESTORE, SW_SHOW, SetForegroundWindow,
                    ShowWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON, TrackPopupMenu,
                    TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_COMMAND,
                    WM_CONTEXTMENU, WM_DESTROY, WM_HOTKEY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL,
                    WM_RBUTTONUP, WNDCLASSW,
                },
            },
        },
        core::{BOOL, HSTRING, PCWSTR, w},
    };

    const WM_TRAY_CALLBACK: u32 = WM_APP + 1;
    const WM_APP_SYNC_VISIBLE: u32 = WM_APP + 2;
    const WM_APP_SYNC_LABELS: u32 = WM_APP + 3;
    const WM_APP_SYNC_HOTKEY: u32 = WM_APP + 4;

    const TRAY_ICON_ID: u32 = 1;
    const GLOBAL_HOTKEY_ID: i32 = 1;

    const CMD_SHOW_HIDE: usize = 1001;
    const CMD_NEW_DOC: usize = 1002;
    const CMD_QUIT: usize = 1003;

    type PendingHotkeyReq = (Option<ParsedHotkey>, mpsc::SyncSender<Result<(), String>>);

    struct SharedState {
        labels: Mutex<TrayLabels>,
        visible: AtomicBool,
        icon_added: AtomicBool,
        hotkey_registered: AtomicBool,
        pending_hotkey: Mutex<Option<PendingHotkeyReq>>,
        hidden_hwnds: Mutex<Vec<isize>>,
        tx: mpsc::Sender<TrayEvent>,
        tray_hwnd: AtomicIsize,
        taskbar_created_msg: Mutex<u32>,
    }

    static GLOBAL_STATE: OnceLock<Arc<SharedState>> = OnceLock::new();

    #[derive(Clone)]
    pub struct TrayHandle {
        state: Arc<SharedState>,
    }

    pub fn start(labels: TrayLabels) -> Result<(TrayHandle, mpsc::Receiver<TrayEvent>), String> {
        let (tx, rx) = mpsc::channel();
        let state = Arc::new(SharedState {
            labels: Mutex::new(labels),
            visible: AtomicBool::new(false),
            icon_added: AtomicBool::new(false),
            hotkey_registered: AtomicBool::new(false),
            pending_hotkey: Mutex::new(None),
            hidden_hwnds: Mutex::new(Vec::new()),
            tx,
            tray_hwnd: AtomicIsize::new(0),
            taskbar_created_msg: Mutex::new(0),
        });

        let _ = GLOBAL_STATE.set(Arc::clone(&state));

        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
        let thread_state = Arc::clone(&state);
        thread::Builder::new()
            .name("markverse-tray".into())
            .spawn(move || run_tray_loop(thread_state, ready_tx))
            .map_err(|e| format!("failed to spawn tray thread: {e}"))?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok((TrayHandle { state }, rx)),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("tray thread exited before initialization".into()),
        }
    }

    impl TrayHandle {
        fn hwnd(&self) -> Option<HWND> {
            let raw = self.state.tray_hwnd.load(Ordering::Acquire);
            if raw == 0 {
                None
            } else {
                Some(HWND(raw as *mut std::ffi::c_void))
            }
        }

        pub fn set_visible(&self, visible: bool) {
            self.state.visible.store(visible, Ordering::Release);
            if let Some(hwnd) = self.hwnd() {
                // SAFETY: Posting an application-defined message to our own hidden tray window.
                let _ =
                    unsafe { PostMessageW(Some(hwnd), WM_APP_SYNC_VISIBLE, WPARAM(0), LPARAM(0)) };
            }
        }

        pub fn update_labels(&self, labels: TrayLabels) {
            if let Ok(mut guard) = self.state.labels.lock() {
                *guard = labels;
            }
            if let Some(hwnd) = self.hwnd() {
                // SAFETY: Posting an application-defined message to our own hidden tray window.
                let _ =
                    unsafe { PostMessageW(Some(hwnd), WM_APP_SYNC_LABELS, WPARAM(0), LPARAM(0)) };
            }
        }

        pub fn set_global_hotkey(&self, binding: Option<&str>) -> Result<(), String> {
            let parsed = match binding {
                Some(raw) if !raw.trim().is_empty() => Some(parse_global_hotkey(raw)?),
                _ => None,
            };
            let Some(hwnd) = self.hwnd() else {
                return Err("tray host window not running".into());
            };
            let (res_tx, res_rx) = mpsc::sync_channel(1);
            if let Ok(mut slot) = self.state.pending_hotkey.lock() {
                *slot = Some((parsed, res_tx));
            }
            // SAFETY: Posting an application-defined message to our own hidden tray window.
            let _ = unsafe { PostMessageW(Some(hwnd), WM_APP_SYNC_HOTKEY, WPARAM(0), LPARAM(0)) };
            res_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap_or_else(|_| Err("timed out updating global hotkey".into()))
        }

        pub fn hide_app_windows(&self) -> bool {
            let tray_raw = self.state.tray_hwnd.load(Ordering::Acquire);
            let windows = enumerate_own_top_windows(tray_raw, true);
            if windows.is_empty() {
                return false;
            }
            if let Ok(mut hidden) = self.state.hidden_hwnds.lock() {
                for &raw in &windows {
                    if !hidden.contains(&raw) {
                        hidden.push(raw);
                    }
                    let hwnd = HWND(raw as *mut std::ffi::c_void);
                    // SAFETY: `hwnd` is a verified top-level window owned by the current process.
                    let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
                }
            }
            true
        }

        pub fn show_app_windows(&self) -> bool {
            let tray_raw = self.state.tray_hwnd.load(Ordering::Acquire);
            let mut to_show = Vec::new();
            if let Ok(mut hidden) = self.state.hidden_hwnds.lock() {
                to_show.append(&mut *hidden);
            }
            // Also include any visible (possibly minimized) top-level windows of this process.
            for raw in enumerate_own_top_windows(tray_raw, false) {
                if !to_show.contains(&raw) {
                    to_show.push(raw);
                }
            }
            let mut restored_any = false;
            let mut last_hwnd = None;
            for raw in to_show {
                let hwnd = HWND(raw as *mut std::ffi::c_void);
                // SAFETY: Verify HWND is still valid before showing/restoring.
                unsafe {
                    if !IsWindow(Some(hwnd)).as_bool() {
                        continue;
                    }
                    let _ = ShowWindow(hwnd, SW_SHOW);
                    if IsIconic(hwnd).as_bool() {
                        let _ = ShowWindow(hwnd, SW_RESTORE);
                    }
                    restored_any = true;
                    last_hwnd = Some(hwnd);
                }
            }
            if let Some(hwnd) = last_hwnd {
                force_foreground_window(hwnd);
            }
            restored_any
        }

        pub fn is_app_foreground(&self) -> bool {
            let tray_raw = self.state.tray_hwnd.load(Ordering::Acquire);
            // SAFETY: Read-only Win32 queries on the current foreground window.
            unsafe {
                let fg = GetForegroundWindow();
                if fg.0.is_null() || fg.0 as isize == tray_raw {
                    return false;
                }
                let mut pid = 0u32;
                let _ = GetWindowThreadProcessId(fg, Some(&mut pid));
                pid == GetCurrentProcessId()
                    && IsWindowVisible(fg).as_bool()
                    && !IsIconic(fg).as_bool()
            }
        }

        pub fn has_hidden_windows(&self) -> bool {
            self.state
                .hidden_hwnds
                .lock()
                .map(|v| !v.is_empty())
                .unwrap_or(false)
        }

        pub fn shutdown(&self) {
            // Restore any hidden windows just in case before tearing down tray.
            if let Some(hwnd) = self.hwnd() {
                // SAFETY: Sending WM_CLOSE to our own hidden tray window to tear down cleanly.
                let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
        }
    }

    fn force_foreground_window(hwnd: HWND) {
        // SAFETY: Standard Win32 foreground activation with `AttachThreadInput` fallback
        // so summoning from a global hotkey reliably transfers keyboard focus.
        unsafe {
            let fg = GetForegroundWindow();
            let cur_tid = GetCurrentThreadId();
            let fg_tid = if !fg.0.is_null() {
                GetWindowThreadProcessId(fg, None)
            } else {
                0
            };
            let target_tid = GetWindowThreadProcessId(hwnd, None);
            let attached_fg = fg_tid != 0
                && fg_tid != cur_tid
                && AttachThreadInput(cur_tid, fg_tid, true).as_bool();
            let attached_target = target_tid != 0
                && target_tid != cur_tid
                && AttachThreadInput(cur_tid, target_tid, true).as_bool();

            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));

            if attached_target {
                let _ = AttachThreadInput(cur_tid, target_tid, false);
            }
            if attached_fg {
                let _ = AttachThreadInput(cur_tid, fg_tid, false);
            }
        }
    }

    fn enumerate_own_top_windows(exclude_raw: isize, only_visible: bool) -> Vec<isize> {
        struct EnumCtx {
            pid: u32,
            exclude: isize,
            only_visible: bool,
            found: Vec<isize>,
        }
        unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
            // SAFETY: `lparam` points to `EnumCtx` alive for the duration of `EnumWindows`.
            unsafe {
                let ctx = &mut *(lparam.0 as *mut EnumCtx);
                let raw = hwnd.0 as isize;
                if raw == ctx.exclude {
                    return BOOL(1);
                }
                let mut pid = 0u32;
                let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if pid != ctx.pid {
                    return BOOL(1);
                }
                // Skip owned helper windows (tooltips, popups) and invisible windows when hiding.
                if GetWindow(hwnd, GW_OWNER)
                    .map(|h| !h.0.is_null())
                    .unwrap_or(false)
                {
                    return BOOL(1);
                }
                if ctx.only_visible && !IsWindowVisible(hwnd).as_bool() {
                    return BOOL(1);
                }
                if !ctx.only_visible && !IsWindowVisible(hwnd).as_bool() {
                    return BOOL(1);
                }
                ctx.found.push(raw);
                BOOL(1)
            }
        }

        // SAFETY: `GetCurrentProcessId` and `EnumWindows` with stack-pinned `EnumCtx`.
        let mut ctx = EnumCtx {
            pid: unsafe { GetCurrentProcessId() },
            exclude: exclude_raw,
            only_visible,
            found: Vec::new(),
        };
        let _ = unsafe { EnumWindows(Some(callback), LPARAM((&mut ctx as *mut EnumCtx) as isize)) };
        ctx.found
    }

    fn load_tray_icon(hinstance: HINSTANCE) -> HICON {
        // SAFETY: Load MarkVerse's embedded icon resource #1 (from build.rs), falling back
        // to the standard system application icon in dev/test binaries without resources.
        unsafe {
            if let Ok(handle) = LoadImageW(
                Some(hinstance),
                PCWSTR(std::ptr::without_provenance::<u16>(1)),
                IMAGE_ICON,
                0,
                0,
                LR_DEFAULTSIZE | LR_SHARED,
            ) && !handle.0.is_null()
            {
                return HICON(handle.0);
            }
            LoadIconW(None, IDI_APPLICATION).unwrap_or_default()
        }
    }

    fn build_notify_icon_data(hwnd: HWND, hinstance: HINSTANCE, tooltip: &str) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ICON_ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY_CALLBACK,
            hIcon: load_tray_icon(hinstance),
            ..Default::default()
        };
        let wide: Vec<u16> = tooltip.encode_utf16().take(nid.szTip.len() - 1).collect();
        nid.szTip[..wide.len()].copy_from_slice(&wide);
        nid
    }

    fn sync_tray_icon(hwnd: HWND, state: &SharedState) {
        let want_visible = state.visible.load(Ordering::Acquire);
        let is_added = state.icon_added.load(Ordering::Acquire);
        let tooltip = state
            .labels
            .lock()
            .map(|l| l.tooltip.clone())
            .unwrap_or_else(|_| "MarkVerse".into());
        // SAFETY: Standard Shell_NotifyIconW add/modify/delete on our own window handle.
        unsafe {
            let hinstance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            let nid = build_notify_icon_data(hwnd, hinstance, &tooltip);
            if want_visible {
                if is_added {
                    let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
                } else if Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
                    state.icon_added.store(true, Ordering::Release);
                }
            } else if is_added {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                state.icon_added.store(false, Ordering::Release);
            }
        }
    }

    fn apply_pending_hotkey(hwnd: HWND, state: &SharedState) {
        let pending = state.pending_hotkey.lock().ok().and_then(|mut g| g.take());
        let Some((spec, reply)) = pending else {
            return;
        };
        // SAFETY: Register/UnregisterHotKey on the owning tray message-loop thread.
        let result = unsafe {
            if state.hotkey_registered.swap(false, Ordering::AcqRel) {
                let _ = UnregisterHotKey(Some(hwnd), GLOBAL_HOTKEY_ID);
            }
            if let Some(hk) = spec {
                let mut mods = MOD_NOREPEAT;
                if hk.ctrl {
                    mods |= MOD_CONTROL;
                }
                if hk.alt {
                    mods |= MOD_ALT;
                }
                if hk.shift {
                    mods |= MOD_SHIFT;
                }
                if hk.win {
                    mods |= MOD_WIN;
                }
                match RegisterHotKey(
                    Some(hwnd),
                    GLOBAL_HOTKEY_ID,
                    HOT_KEY_MODIFIERS(mods.0),
                    hk.vk,
                ) {
                    Ok(()) => {
                        state.hotkey_registered.store(true, Ordering::Release);
                        Ok(())
                    }
                    Err(e) => Err(format!("hotkey registration conflict: {e}")),
                }
            } else {
                Ok(())
            }
        };
        let _ = reply.send(result);
    }

    fn show_context_menu(hwnd: HWND, state: &SharedState) {
        let labels = state.labels.lock().map(|l| l.clone()).unwrap_or_default();
        // SAFETY: Standard Win32 tray popup menu creation and tracking.
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                CMD_SHOW_HIDE,
                &HSTRING::from(&labels.show_hide),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                CMD_NEW_DOC,
                &HSTRING::from(&labels.new_document),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT, &HSTRING::from(&labels.quit));

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(hwnd);
            let _ = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                Some(0),
                hwnd,
                None,
            );
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);
        }
    }

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let Some(state) = GLOBAL_STATE.get() else {
            // SAFETY: Default window procedure fallback.
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        };

        let taskbar_msg = state.taskbar_created_msg.lock().map(|m| *m).unwrap_or(0);
        if taskbar_msg != 0 && msg == taskbar_msg {
            // Explorer restarted: re-add tray icon if it should be visible.
            state.icon_added.store(false, Ordering::Release);
            sync_tray_icon(hwnd, state);
            return LRESULT(0);
        }

        match msg {
            WM_APP_SYNC_VISIBLE | WM_APP_SYNC_LABELS => {
                sync_tray_icon(hwnd, state);
                LRESULT(0)
            }
            WM_APP_SYNC_HOTKEY => {
                apply_pending_hotkey(hwnd, state);
                LRESULT(0)
            }
            WM_HOTKEY => {
                if wparam.0 as i32 == GLOBAL_HOTKEY_ID {
                    let _ = state.tx.send(TrayEvent::GlobalHotkey);
                }
                LRESULT(0)
            }
            WM_TRAY_CALLBACK => {
                let ev = (lparam.0 as u32) & 0xFFFF;
                match ev {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                        let _ = state.tx.send(TrayEvent::ToggleWindow);
                    }
                    WM_RBUTTONUP | WM_CONTEXTMENU => {
                        show_context_menu(hwnd, state);
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_COMMAND => {
                let cmd = wparam.0 & 0xFFFF;
                match cmd {
                    CMD_SHOW_HIDE => {
                        let _ = state.tx.send(TrayEvent::ToggleWindow);
                    }
                    CMD_NEW_DOC => {
                        let _ = state.tx.send(TrayEvent::NewDocument);
                    }
                    CMD_QUIT => {
                        let _ = state.tx.send(TrayEvent::Quit);
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                // SAFETY: Clean up hotkey and tray icon before destroying window.
                unsafe {
                    if state.hotkey_registered.swap(false, Ordering::AcqRel) {
                        let _ = UnregisterHotKey(Some(hwnd), GLOBAL_HOTKEY_ID);
                    }
                    if state.icon_added.swap(false, Ordering::AcqRel) {
                        let hinstance: HINSTANCE =
                            GetModuleHandleW(None).unwrap_or_default().into();
                        let nid = build_notify_icon_data(hwnd, hinstance, "");
                        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                    }
                    let _ = DestroyWindow(hwnd);
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                state.tray_hwnd.store(0, Ordering::Release);
                // SAFETY: Exit this dedicated tray thread's Win32 message loop.
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            // SAFETY: Default handling for all other Win32 messages.
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn run_tray_loop(state: Arc<SharedState>, ready_tx: mpsc::SyncSender<Result<(), String>>) {
        // SAFETY: Dedicated Win32 message-loop thread creating a hidden top-level
        // host window for tray notifications and global hotkey messages.
        unsafe {
            let hinstance: HINSTANCE = match GetModuleHandleW(None) {
                Ok(h) => h.into(),
                Err(e) => {
                    let _ = ready_tx.send(Err(format!("GetModuleHandleW failed: {e}")));
                    return;
                }
            };
            let class_name = w!("MarkVerseTrayHostClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(tray_wnd_proc),
                hInstance: hinstance,
                lpszClassName: class_name,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            let taskbar_msg = RegisterWindowMessageW(w!("TaskbarCreated"));
            if let Ok(mut guard) = state.taskbar_created_msg.lock() {
                *guard = taskbar_msg;
            }

            let hwnd = match CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class_name,
                w!("MarkVerseTrayHost"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                None,
                None,
                Some(hinstance),
                None,
            ) {
                Ok(h) => h,
                Err(e) => {
                    let _ = ready_tx.send(Err(format!("CreateWindowExW failed: {e}")));
                    return;
                }
            };

            state.tray_hwnd.store(hwnd.0 as isize, Ordering::Release);
            let _ = ready_tx.send(Ok(()));

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

pub use imp::{TrayHandle, start};

/// Probes which canonical shortcut bindings (e.g. `"ctrl-shift-f"`, `"ctrl-alt-s"`)
/// are currently occupied by another program's OS-level global hotkey (Windows)
/// or reserved by the OS (macOS).
///
/// `ignore_own_hotkey` is skipped so MarkVerse's own registered global summon
/// shortcut is never flagged as an external conflict.
pub fn probe_occupied_hotkeys(
    bindings: &[String],
    ignore_own_hotkey: Option<&str>,
) -> std::collections::HashSet<String> {
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (bindings, ignore_own_hotkey);
        std::collections::HashSet::new()
    }

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        let mut occupied = std::collections::HashSet::new();
        let ignore_parsed = ignore_own_hotkey.and_then(|s| parse_global_hotkey(s).ok());

        #[cfg(target_os = "windows")]
        {
            use windows::Win32::UI::Input::KeyboardAndMouse::{
                HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
                RegisterHotKey, UnregisterHotKey,
            };
            const PROBE_ID: i32 = 0x7F00;
            for raw in bindings {
                let Ok(hk) = parse_global_hotkey(raw) else {
                    continue;
                };
                if ignore_parsed == Some(hk) {
                    continue;
                }
                let mut mods = MOD_NOREPEAT;
                if hk.ctrl {
                    mods |= MOD_CONTROL;
                }
                if hk.alt {
                    mods |= MOD_ALT;
                }
                if hk.shift {
                    mods |= MOD_SHIFT;
                }
                if hk.win {
                    mods |= MOD_WIN;
                }
                // SAFETY: Thread-scoped transient hotkey probe, immediately unregistered on success.
                let free = unsafe {
                    match RegisterHotKey(None, PROBE_ID, HOT_KEY_MODIFIERS(mods.0), hk.vk) {
                        Ok(()) => {
                            let _ = UnregisterHotKey(None, PROBE_ID);
                            true
                        }
                        Err(_) => false,
                    }
                };
                if !free {
                    occupied.insert(raw.trim().to_ascii_lowercase());
                }
            }
        }

        #[cfg(target_os = "macos")]
        {
            const MAC_RESERVED: &[&str] = &[
                "cmd-space",
                "ctrl-space",
                "cmd-tab",
                "cmd-shift-3",
                "cmd-shift-4",
                "cmd-shift-5",
                "cmd-ctrl-q",
            ];
            for raw in bindings {
                let norm = raw.trim().to_ascii_lowercase();
                if ignore_parsed.is_some() && parse_global_hotkey(&norm).ok() == ignore_parsed {
                    continue;
                }
                if MAC_RESERVED.contains(&norm.as_str()) {
                    occupied.insert(norm);
                }
            }
        }

        occupied
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_global_hotkey_accepts_standard_combinations() {
        let hk = parse_global_hotkey("ctrl-alt-m").unwrap();
        assert!(hk.ctrl && hk.alt && !hk.shift && !hk.win);
        assert_eq!(hk.vk, u32::from(b'M'));

        let hk2 = parse_global_hotkey("alt-shift-space").unwrap();
        assert!(!hk2.ctrl && hk2.alt && hk2.shift && !hk2.win);
        assert_eq!(hk2.vk, 0x20);

        let hk3 = parse_global_hotkey("f9").unwrap();
        assert!(!hk3.ctrl && !hk3.alt && !hk3.shift && !hk3.win);
        assert_eq!(hk3.vk, 0x78);

        let hk_minus = parse_global_hotkey("ctrl-alt--").unwrap();
        assert!(hk_minus.ctrl && hk_minus.alt && !hk_minus.shift && !hk_minus.win);
        assert_eq!(hk_minus.vk, 0xBD);

        let hk_ctrl_minus = parse_global_hotkey("ctrl--").unwrap();
        assert!(
            hk_ctrl_minus.ctrl && !hk_ctrl_minus.alt && !hk_ctrl_minus.shift && !hk_ctrl_minus.win
        );
        assert_eq!(hk_ctrl_minus.vk, 0xBD);
    }

    #[test]
    fn parse_global_hotkey_rejects_unmodified_typing_keys_and_invalid() {
        assert!(parse_global_hotkey("").is_err());
        assert!(parse_global_hotkey("m").is_err());
        assert!(parse_global_hotkey("-").is_err());
        assert!(parse_global_hotkey("--").is_err());
        assert!(parse_global_hotkey("ctrl-").is_err());
        assert!(parse_global_hotkey("ctrl---").is_err());
        assert!(parse_global_hotkey("ctrl--m").is_err());
        assert!(parse_global_hotkey("ctrl-a--").is_err());
        assert!(parse_global_hotkey("ctrl-alt").is_err());
        assert!(parse_global_hotkey("ctrl-alt-unknownkey").is_err());
    }
}
