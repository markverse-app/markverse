//! Cross-platform native window chrome, lifecycle, and shortcut conventions.
//!
//! Keeps macOS, Windows, and Linux feeling native without branching ad-hoc
//! magic numbers across views:
//! - **macOS**: Native left traffic lights (centered vertically in the 38 DIP
//!   titlebar, collapsing cleanly when entering native Full Screen), no right
//!   caption buttons, `⌘` / `⇧⌘` shortcut glyphs, `AXDocument` + window edited
//!   dot, and `QuitMode::Explicit` with Dock reopen.
//! - **Windows**: Native right `— □ ×` caption controls with Windows 11 Snap
//!   Layouts (`WindowControlArea`), hairline divider before caption buttons,
//!   `Ctrl+` shortcut labels, and `QuitMode::LastWindowClosed`.
//! - **Linux**: Dynamically respects server-side vs client-side decorations
//!   and the desktop environment's `WindowButtonLayout` (left or right).

use gpui_kit::{App, Window};
#[cfg(target_os = "linux")]
use gpui_kit::{Decorations, WindowButton, WindowButtonLayout};

/// Unified MarkVerse titlebar height in DIP across platforms.
pub const TITLEBAR_HEIGHT: f32 = 38.0;

/// Vertical and horizontal origin of macOS native traffic light buttons inside
/// the 38 DIP titlebar (`(38 - 14) / 2 = 12` DIP vertical centering; right edge
/// sits near `14 + 52 = 66` DIP, leaving a crisp 12 DIP gap before `78` DIP).
pub const MACOS_TRAFFIC_LIGHT_ORIGIN: (f32, f32) = (14.0, 12.0);

/// Horizontal clearance reserved on the left edge when macOS traffic lights
/// are visible in the titlebar.
pub const MACOS_TRAFFIC_LIGHT_CLEARANCE: f32 = 78.0;

/// Computes the left padding inside the titlebar's leading region (brand strip,
/// collapsed sidebar entry, or focus-mode spacer).
pub const fn titlebar_left_inset(
    is_macos: bool,
    is_fullscreen: bool,
    sidebar_open: bool,
    focus_mode: bool,
) -> f32 {
    if is_macos && !is_fullscreen {
        MACOS_TRAFFIC_LIGHT_CLEARANCE
    } else if sidebar_open {
        12.0
    } else if focus_mode {
        0.0
    } else {
        8.0
    }
}

/// Whether `gpui_kit::TitleBar` draws window control buttons on the right edge
/// of the titlebar for the current platform and window state.
pub fn has_right_window_controls(window: &Window, cx: &App) -> bool {
    if cfg!(target_os = "macos") || cfg!(target_family = "wasm") {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        if !matches!(window.window_decorations(), Decorations::Client { .. }) {
            return false;
        }
        let layout = cx
            .button_layout()
            .unwrap_or_else(WindowButtonLayout::linux_default);
        let supported = window.window_controls();
        layout.right.into_iter().flatten().any(|btn| match btn {
            WindowButton::Minimize => supported.minimize,
            WindowButton::Maximize => supported.maximize,
            WindowButton::Close => true,
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (window, cx);
        true
    }
}

/// Right-edge breathing room for the titlebar action cluster.
/// macOS (or Linux without right window controls) gets a wider edge inset so
/// the rightmost icon never crowds the window frame.
pub const fn titlebar_right_padding(has_right_controls: bool) -> f32 {
    if has_right_controls { 4.0 } else { 10.0 }
}

/// Formats a primary-modifier shortcut for the given OS (`⌘S` vs `Ctrl+S`).
pub fn format_shortcut(is_macos: bool, key: &str) -> String {
    if is_macos {
        format!("⌘{key}")
    } else {
        format!("Ctrl+{key}")
    }
}

/// Formats a Shift + primary-modifier shortcut (`⇧⌘M` vs `Ctrl+Shift+M`).
pub fn format_shift_shortcut(is_macos: bool, key: &str) -> String {
    if is_macos {
        format!("⇧⌘{key}")
    } else {
        format!("Ctrl+Shift+{key}")
    }
}

/// Primary-modifier shortcut for the current build target.
pub fn shortcut(key: &str) -> String {
    format_shortcut(cfg!(target_os = "macos"), key)
}

/// Shift + primary-modifier shortcut for the current build target.
pub fn shift_shortcut(key: &str) -> String {
    format_shift_shortcut(cfg!(target_os = "macos"), key)
}

/// Tooltip label with a trailing primary-modifier shortcut, e.g. `"保存文档 (⌘S)"`
/// on macOS or `"保存文档 (Ctrl+S)"` on Windows/Linux.
pub fn labeled_shortcut(label: &str, key: &str) -> String {
    format!("{label} ({})", shortcut(key))
}

/// Tooltip label with a trailing Shift + primary-modifier shortcut.
pub fn labeled_shift_shortcut(label: &str, key: &str) -> String {
    format!("{label} ({})", shift_shortcut(key))
}

/// Resolves the enclosing `*.app` bundle directory from an executable path
/// inside `<App>.app/Contents/MacOS/<bin>`.
#[cfg(any(target_os = "macos", test))]
pub fn macos_app_bundle_for_exe(exe: &std::path::Path) -> Option<std::path::PathBuf> {
    let macos_dir = exe.parent()?;
    if macos_dir.file_name().and_then(|n| n.to_str()) != Some("MacOS") {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name().and_then(|n| n.to_str()) != Some("Contents") {
        return None;
    }
    let bundle = contents_dir.parent()?;
    if bundle.extension().and_then(|e| e.to_str()) == Some("app") {
        Some(bundle.to_path_buf())
    } else {
        None
    }
}

/// Registers the running `MarkVerse.app` bundle with macOS Launch Services and
/// sets `dev.markverse.app` as the default handler for `net.daringfireball.markdown`.
#[cfg(target_os = "macos")]
pub fn set_macos_default_markdown_app() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
    let Some(bundle) = macos_app_bundle_for_exe(&exe) else {
        return Err("NOT_APP_BUNDLE".into());
    };

    // Refresh Launch Services so "Open With" immediately recognizes this bundle.
    let lsregister = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";
    let _ = std::process::Command::new(lsregister)
        .arg("-f")
        .arg(&bundle)
        .output();

    // Set MarkVerse as default editor/viewer for `net.daringfireball.markdown`
    // via built-in macOS JXA + CoreServices ObjC bridge (zero unsafe Rust).
    let script = r#"
ObjC.import('CoreServices');
var role = 0x00000006; // kLSRolesEditor | kLSRolesViewer
var rc = $.LSSetDefaultRoleHandlerForContentType(
    $('net.daringfireball.markdown'),
    role,
    $('dev.markverse.app')
);
if (rc !== 0) {
    throw new Error('LSSetDefaultRoleHandlerForContentType returned ' + rc);
}
"#;
    let out = std::process::Command::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-e", script])
        .output()
        .map_err(|e| format!("osascript failed: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            format!("osascript exited with {}", out.status)
        } else {
            stderr
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_traffic_light_clearance_collapses_in_fullscreen() {
        // Windowed macOS always reserves traffic-light clearance
        assert_eq!(
            titlebar_left_inset(true, false, true, false),
            MACOS_TRAFFIC_LIGHT_CLEARANCE
        );
        assert_eq!(
            titlebar_left_inset(true, false, false, false),
            MACOS_TRAFFIC_LIGHT_CLEARANCE
        );
        assert_eq!(
            titlebar_left_inset(true, false, false, true),
            MACOS_TRAFFIC_LIGHT_CLEARANCE
        );
        // Fullscreen macOS hides traffic lights, so inset collapses cleanly
        assert_eq!(titlebar_left_inset(true, true, true, false), 12.0);
        assert_eq!(titlebar_left_inset(true, true, false, false), 8.0);
        assert_eq!(titlebar_left_inset(true, true, false, true), 0.0);
    }

    #[test]
    fn windows_and_linux_titlebar_insets_stay_flush() {
        assert_eq!(titlebar_left_inset(false, false, true, false), 12.0);
        assert_eq!(titlebar_left_inset(false, false, false, false), 8.0);
        assert_eq!(titlebar_left_inset(false, false, false, true), 0.0);
        assert_eq!(titlebar_right_padding(true), 4.0);
        assert_eq!(titlebar_right_padding(false), 10.0);
    }

    #[test]
    fn shortcut_labels_follow_platform_conventions() {
        assert_eq!(format_shortcut(true, "S"), "⌘S");
        assert_eq!(format_shortcut(false, "S"), "Ctrl+S");
        assert_eq!(format_shift_shortcut(true, "M"), "⇧⌘M");
        assert_eq!(format_shift_shortcut(false, "M"), "Ctrl+Shift+M");
    }

    #[test]
    fn recent_paths_strip_verbatim_prefix_and_deduplicate() {
        let input = vec![
            r"\\?\D:\Notes\2024总结.md".to_owned(),
            r"D:\Notes\2024总结.md".to_owned(),
            r"d:/Notes/2024总结.md".to_owned(),
            r"\\?\D:\Notes\基础设施.md".to_owned(),
            String::new(),
            r"D:\Notes\基础设施.md".to_owned(),
        ];
        let deduped = super::super::dedup_recent_paths(input, 10);
        if cfg!(target_os = "windows") {
            assert_eq!(
                deduped,
                vec![
                    r"D:\Notes\2024总结.md".to_owned(),
                    r"D:\Notes\基础设施.md".to_owned(),
                ]
            );
        } else {
            assert!(deduped.len() <= 3);
        }
    }

    #[test]
    fn resolves_macos_app_bundle_from_executable_path() {
        let bundled = std::path::Path::new("/Applications/MarkVerse.app/Contents/MacOS/markverse");
        assert_eq!(
            macos_app_bundle_for_exe(bundled),
            Some(std::path::PathBuf::from("/Applications/MarkVerse.app"))
        );
        let bare = std::path::Path::new("/Users/dev/markverse/target/release/markverse");
        assert_eq!(macos_app_bundle_for_exe(bare), None);
    }
}
