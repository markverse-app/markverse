//! Offline print-grade HTML & headless PDF export for MarkVerse desktop.
//!
//! Uses MarkVerse's pure-Rust Markdown -> HTML5 + MathML + syntect + Mermaid SVG
//! pipeline, then converts to vector PDF using the host OS browser engine:
//! - Windows: built-in Microsoft Edge (`msedge.exe`), Chrome, or Brave (headless, no window)
//! - macOS: Chrome/Edge/Brave if installed, otherwise built-in `WebKit` (`WKWebView.createPDF`)
//! - Linux: Chromium / Google Chrome / Microsoft Edge / Brave
use super::{highlight, mermaid_preview, theme::Palette};
use crate::{
    export::{
        ExportRenderHooks, ExportTheme, PdfColorMode, PdfExportConfig, path_to_file_url,
        to_html_with_options,
    },
    i18n,
    preferences::UiLanguage,
};
use std::{
    fs,
    io::{self, Read as _},
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

const PDF_BROWSER_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_STDERR_BYTES: u64 = 64 * 1024;

static PDF_JOB_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard(PathBuf);
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Build an enriched, offline-ready HTML document with syntax highlighting,
/// inline Mermaid vector SVGs, native MathML, and optional PDF `@page` rules.
pub(super) fn build_export_html(
    title: &str,
    source: &str,
    theme: ExportTheme,
    palette: Palette,
    base_dir: Option<&Path>,
    pdf: Option<PdfExportConfig>,
) -> String {
    let light_print = pdf.is_some_and(|cfg| cfg.color_mode == PdfColorMode::LightPrint);
    let effective_dark = if light_print { false } else { palette.dark };
    let mermaid_palette = if light_print {
        super::theme::THEME_FAMILIES[0].light
    } else {
        palette
    };

    let hl = |lang: &str, code: &str| highlight::highlight_html(lang, code, effective_dark);
    let mermaid = |code: &str| mermaid_preview::render_mermaid_export_svg(code, mermaid_palette);

    to_html_with_options(
        title,
        source,
        theme,
        ExportRenderHooks {
            base_dir,
            inline_local_images: true,
            ql_placeholders: false,
            highlight_code: Some(&hl),
            render_mermaid: Some(&mermaid),
            pdf,
        },
    )
}

const LONG_IMAGE_WIDTH_PX: u32 = 860;
const LONG_IMAGE_MIN_HEIGHT_PX: u32 = 320;
const LONG_IMAGE_MAX_HEIGHT_PX: u32 = 16_384;
const MAX_DOM_DUMP_BYTES: u64 = 4 * 1024 * 1024;

/// Build share-card HTML for full-height Retina PNG export, reusing the exact
/// Markdown -> HTML5 + MathML + syntect + Mermaid SVG pipeline.
pub(super) fn build_long_image_html(
    title: &str,
    source: &str,
    theme: ExportTheme,
    palette: Palette,
    base_dir: Option<&Path>,
) -> String {
    let mut html = build_export_html(title, source, theme, palette, base_dir, None);
    const MEASURE_SCRIPT: &str = "\n\
        (function(){\n\
          function report(){\n\
            var card = document.querySelector('.page');\n\
            var h = card ? Math.ceil(card.getBoundingClientRect().height + 56) : Math.ceil(document.documentElement.scrollHeight);\n\
            document.title = 'MVH:' + Math.max(h, 320);\n\
          }\n\
          document.addEventListener('DOMContentLoaded', report);\n\
          window.addEventListener('load', report);\n\
          report();\n\
        })();\n\
        ";
    let script_hash = crate::export::csp_script_sha256(MEASURE_SCRIPT);
    // Allow only our exact internal height-measurement script via SHA-256 CSP hash.
    html = crate::export::append_csp_script_hash(html, &script_hash);
    let shadow = if palette.dark {
        "0 10px 34px rgba(0, 0, 0, 0.36)"
    } else {
        "0 8px 30px rgba(15, 23, 42, 0.07)"
    };
    let card_css = format!(
        "\n<style>\n\
        html, body {{ margin: 0; padding: 0; background: var(--rail); overflow: hidden; }}\n\
        .toc {{ display: none !important; }}\n\
        .page {{\n\
          box-sizing: border-box;\n\
          width: 788px;\n\
          max-width: 788px;\n\
          margin: 28px auto;\n\
          padding: 38px 46px 46px;\n\
          background: var(--paper);\n\
          border: 1px solid var(--edge);\n\
          border-radius: 14px;\n\
          box-shadow: {shadow};\n\
        }}\n\
        .mermaid-card svg {{ max-width: 100%; height: auto; }}\n\
        .table-wrap, .code-card pre, .math-block {{ overflow: hidden; }}\n\
        </style>\n\
        <script>{MEASURE_SCRIPT}</script>\n"
    );
    if let Some(idx) = html.rfind("</head>") {
        html.insert_str(idx, &card_css);
    }
    html
}

/// Render share-card HTML into full-height high-DPI PNG bytes.
/// Runs on a background worker thread; never touches UI state.
pub(super) fn render_image_bytes(html: &str, lang: UiLanguage) -> io::Result<Vec<u8>> {
    let t = i18n::t(lang);
    let seq = PDF_JOB_SEQ.fetch_add(1, Ordering::Relaxed);
    let work_dir = std::env::temp_dir().join(format!("markverse-img-{}-{seq}", std::process::id()));
    fs::create_dir_all(&work_dir)?;
    let _guard = TempDirGuard(work_dir.clone());

    let html_path = work_dir.join("document.html");
    let png_path = work_dir.join("output.png");
    fs::write(&html_path, html.as_bytes())?;

    let browsers = find_chromium_binaries();
    let mut succeeded = false;
    #[cfg(not(target_os = "macos"))]
    let mut last_err: Option<io::Error> = None;
    for (idx, browser) in browsers.iter().enumerate() {
        let profile_dir = work_dir.join(format!("profile-{idx}"));
        match run_chromium_long_screenshot(browser, &html_path, &png_path, &profile_dir, lang) {
            Ok(()) => {
                succeeded = true;
                break;
            }
            Err(_err) => {
                #[cfg(not(target_os = "macos"))]
                {
                    last_err = Some(_err);
                }
            }
        }
    }
    if !succeeded {
        #[cfg(target_os = "macos")]
        {
            run_macos_webkit_png(&html_path, &png_path, lang)?;
        }
        #[cfg(not(target_os = "macos"))]
        {
            return Err(last_err
                .unwrap_or_else(|| io::Error::new(io::ErrorKind::NotFound, t.err_pdf_no_browser)));
        }
    }

    let bytes = fs::read(&png_path)?;
    const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 24 || !bytes.starts_with(PNG_MAGIC) {
        return Err(io::Error::other(t.err_image_failed));
    }
    Ok(bytes)
}

/// Atomically write pre-rendered PNG bytes to `dest`.
pub(super) fn write_png_bytes_to_path(
    bytes: &[u8],
    dest: &Path,
    lang: UiLanguage,
) -> io::Result<()> {
    let t = i18n::t(lang);
    let seq = PDF_JOB_SEQ.fetch_add(1, Ordering::Relaxed);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_dest = dest.with_extension(format!("png.tmp-{}-{seq}", std::process::id()));
    {
        use std::io::Write as _;
        let mut out = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_dest)?;
        out.write_all(bytes)?;
        out.sync_all()?;
    }
    if let Err(err) = fs::rename(&tmp_dest, dest) {
        let copy_res = fs::copy(&tmp_dest, dest);
        let _ = fs::remove_file(&tmp_dest);
        copy_res.map_err(|copy_err| {
            if copy_err.kind() == io::ErrorKind::PermissionDenied {
                io::Error::new(io::ErrorKind::PermissionDenied, t.err_pdf_file_in_use)
            } else {
                err
            }
        })?;
    }
    Ok(())
}

/// Convert rendered share-card HTML into a full-height high-DPI PNG at `dest`.
/// Runs on a background worker thread; never touches UI state.
#[cfg(test)]
pub(super) fn export_image_to_path(html: &str, dest: &Path, lang: UiLanguage) -> io::Result<()> {
    let bytes = render_image_bytes(html, lang)?;
    write_png_bytes_to_path(&bytes, dest, lang)
}

/// Convert rendered print HTML into a vector PDF at `dest`.
/// Runs on a background worker thread; never touches UI state.
pub(super) fn export_pdf_to_path(html: &str, dest: &Path, lang: UiLanguage) -> io::Result<()> {
    let t = i18n::t(lang);
    let seq = PDF_JOB_SEQ.fetch_add(1, Ordering::Relaxed);
    let work_dir = std::env::temp_dir().join(format!("markverse-pdf-{}-{seq}", std::process::id()));
    fs::create_dir_all(&work_dir)?;
    let _guard = TempDirGuard(work_dir.clone());

    let html_path = work_dir.join("document.html");
    let pdf_path = work_dir.join("output.pdf");
    fs::write(&html_path, html.as_bytes())?;

    let browsers = find_chromium_binaries();
    let mut succeeded = false;
    #[cfg(not(target_os = "macos"))]
    let mut last_err: Option<io::Error> = None;
    for (idx, browser) in browsers.iter().enumerate() {
        let profile_dir = work_dir.join(format!("profile-{idx}"));
        match run_chromium_print_to_pdf(browser, &html_path, &pdf_path, &profile_dir, lang) {
            Ok(()) => {
                succeeded = true;
                break;
            }
            Err(_err) => {
                #[cfg(not(target_os = "macos"))]
                {
                    last_err = Some(_err);
                }
            }
        }
    }
    if !succeeded {
        #[cfg(target_os = "macos")]
        {
            run_macos_webkit_pdf(&html_path, &pdf_path, lang)?;
        }
        #[cfg(not(target_os = "macos"))]
        {
            return Err(last_err
                .unwrap_or_else(|| io::Error::new(io::ErrorKind::NotFound, t.err_pdf_no_browser)));
        }
    }

    let bytes = fs::read(&pdf_path)?;
    if bytes.len() < 8 || !bytes.starts_with(b"%PDF-") {
        return Err(io::Error::other(t.err_pdf_failed));
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_dest = dest.with_extension(format!("pdf.tmp-{}-{seq}", std::process::id()));
    {
        use std::io::Write as _;
        let mut out = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_dest)?;
        out.write_all(&bytes)?;
        out.sync_all()?;
    }
    if let Err(err) = fs::rename(&tmp_dest, dest) {
        let copy_res = fs::copy(&tmp_dest, dest);
        let _ = fs::remove_file(&tmp_dest);
        copy_res.map_err(|copy_err| {
            if copy_err.kind() == io::ErrorKind::PermissionDenied {
                io::Error::new(io::ErrorKind::PermissionDenied, t.err_pdf_file_in_use)
            } else {
                err
            }
        })?;
    }
    Ok(())
}

fn push_unique_browser(
    out: &mut Vec<PathBuf>,
    seen: &mut std::collections::HashSet<String>,
    candidate: PathBuf,
) {
    if !candidate.is_file() {
        return;
    }
    let key = if cfg!(target_os = "windows") {
        crate::storage::display_path(&candidate).to_ascii_lowercase()
    } else {
        candidate.to_string_lossy().into_owned()
    };
    if seen.insert(key) {
        out.push(candidate);
    }
}

fn find_chromium_binaries() -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut seen = std::collections::HashSet::new();

    #[cfg(target_os = "windows")]
    {
        for env_key in ["PROGRAMFILES(X86)", "PROGRAMFILES", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(env_key).map(PathBuf::from) {
                for rel in [
                    r"Microsoft\Edge\Application\msedge.exe",
                    r"Google\Chrome\Application\chrome.exe",
                    r"BraveSoftware\Brave-Browser\Application\brave.exe",
                    r"Microsoft\Edge Beta\Application\msedge.exe",
                    r"Microsoft\Edge Dev\Application\msedge.exe",
                    r"Microsoft\Edge SxS\Application\msedge.exe",
                    r"Google\Chrome Beta\Application\chrome.exe",
                    r"Google\Chrome SxS\Application\chrome.exe",
                    r"Vivaldi\Application\vivaldi.exe",
                    r"Chromium\Application\chrome.exe",
                ] {
                    push_unique_browser(&mut found, &mut seen, base.join(rel));
                }
            }
        }
        // Also query Windows Registry `App Paths` so browsers installed to D:\ or
        // other custom paths are discovered automatically.
        for path in markverse_win_jumplist::find_registry_app_paths(&[
            "msedge.exe",
            "chrome.exe",
            "brave.exe",
            "vivaldi.exe",
            "chromium.exe",
        ]) {
            push_unique_browser(&mut found, &mut seen, path);
        }
        for name in [
            "msedge.exe",
            "chrome.exe",
            "chromium.exe",
            "brave.exe",
            "vivaldi.exe",
        ] {
            if let Some(path) = find_in_path(name) {
                push_unique_browser(&mut found, &mut seen, path);
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        let candidates = [
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
            "/Applications/Vivaldi.app/Contents/MacOS/Vivaldi",
        ];
        for path in candidates {
            push_unique_browser(&mut found, &mut seen, PathBuf::from(path));
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for name in [
            "chromium",
            "chromium-browser",
            "google-chrome",
            "google-chrome-stable",
            "microsoft-edge",
            "microsoft-edge-stable",
            "brave-browser",
            "vivaldi",
        ] {
            if let Some(path) = find_in_path(name) {
                push_unique_browser(&mut found, &mut seen, path);
            }
        }
    }

    found
}

#[cfg(test)]
fn find_chromium_binary() -> Option<PathBuf> {
    find_chromium_binaries().into_iter().next()
}

#[cfg(not(target_os = "macos"))]
fn find_in_path(binary: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

struct TimedOutput {
    status: ExitStatus,
    stdout: String,
    stderr: String,
}

fn run_command_with_timeout(
    cmd: &mut Command,
    timeout: Duration,
    timeout_msg: &str,
) -> io::Result<TimedOutput> {
    run_command_with_timeout_inner(cmd, timeout, timeout_msg, false)
}

fn run_command_with_timeout_inner(
    cmd: &mut Command,
    timeout: Duration,
    timeout_msg: &str,
    capture_stdout: bool,
) -> io::Result<TimedOutput> {
    cmd.stdin(Stdio::null())
        .stdout(if capture_stdout {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stderr(Stdio::piped());
    let mut child = cmd.spawn()?;
    let stdout_handle = if capture_stdout {
        child.stdout.take().map(|stdout| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = stdout.take(MAX_DOM_DUMP_BYTES).read_to_end(&mut buf);
                String::from_utf8_lossy(&buf).into_owned()
            })
        })
    } else {
        None
    };
    let stderr_handle = child.stderr.take().map(|stderr| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = stderr.take(MAX_STDERR_BYTES).read_to_end(&mut buf);
            String::from_utf8_lossy(&buf).trim().to_owned()
        })
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait()? {
            Some(status) => break status,
            None => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    // Detach reader handles rather than joining so grandchild processes
                    // holding inherited pipes (e.g. Chromium helpers on Windows)
                    // cannot block returning the timeout error.
                    drop(stdout_handle);
                    drop(stderr_handle);
                    return Err(io::Error::new(io::ErrorKind::TimedOut, timeout_msg));
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                std::thread::sleep(remaining.min(Duration::from_millis(50)));
            }
        }
    };
    let stdout = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let stderr = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    Ok(TimedOutput {
        status,
        stdout,
        stderr,
    })
}

fn parse_measured_height(dom: &str) -> Option<u32> {
    let idx = dom.find("MVH:")?;
    let rest = &dom[idx + 4..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits
        .parse::<u32>()
        .ok()
        .map(|h| h.clamp(LONG_IMAGE_MIN_HEIGHT_PX, LONG_IMAGE_MAX_HEIGHT_PX))
}

fn run_chromium_long_screenshot(
    browser: &Path,
    html_path: &Path,
    png_path: &Path,
    profile_dir: &Path,
    lang: UiLanguage,
) -> io::Result<()> {
    let t = i18n::t(lang);
    let html_url = path_to_file_url(html_path);
    let png_arg = format!("--screenshot={}", crate::storage::display_path(png_path));
    let profile_arg = format!(
        "--user-data-dir={}",
        crate::storage::display_path(profile_dir)
    );

    #[cfg(all(unix, not(target_os = "macos")))]
    const SANDBOX_MODES: &[bool] = &[false, true];
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    const SANDBOX_MODES: &[bool] = &[false];

    // Pass 1: measure exact rendered height via `--dump-dom`.
    let mut measured_height: u32 = 1200;
    let measure_win = format!("--window-size={LONG_IMAGE_WIDTH_PX},600");
    'measure: for headless_flag in ["--headless=new", "--headless"] {
        for &no_sandbox in SANDBOX_MODES {
            let mut cmd = Command::new(browser);
            cmd.arg(headless_flag);
            if no_sandbox {
                cmd.arg("--no-sandbox");
            }
            cmd.args([
                "--disable-gpu",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-extensions",
                "--virtual-time-budget=1500",
                "--dump-dom",
                &measure_win,
                &profile_arg,
                &html_url,
            ]);
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                cmd.creation_flags(CREATE_NO_WINDOW);
            }
            let out = run_command_with_timeout_inner(
                &mut cmd,
                PDF_BROWSER_TIMEOUT,
                t.err_image_timeout,
                true,
            )?;
            if let Some(h) = parse_measured_height(&out.stdout) {
                measured_height = h;
                break 'measure;
            }
        }
    }

    // Pass 2: render crisp full-height screenshot (2x Retina up to 8192 CSS px).
    let scale = if measured_height <= 8192 { 2 } else { 1 };
    let scale_arg = format!("--force-device-scale-factor={scale}");
    let win_arg = format!("--window-size={LONG_IMAGE_WIDTH_PX},{measured_height}");
    let mut last_stderr = String::new();
    for headless_flag in ["--headless=new", "--headless"] {
        for &no_sandbox in SANDBOX_MODES {
            let _ = fs::remove_file(png_path);
            let mut cmd = Command::new(browser);
            cmd.arg(headless_flag);
            if no_sandbox {
                cmd.arg("--no-sandbox");
            }
            cmd.args([
                "--disable-gpu",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-extensions",
                "--hide-scrollbars",
                "--virtual-time-budget=1500",
                &scale_arg,
                &win_arg,
                &profile_arg,
                &png_arg,
                &html_url,
            ]);
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                cmd.creation_flags(CREATE_NO_WINDOW);
            }
            let output =
                run_command_with_timeout(&mut cmd, PDF_BROWSER_TIMEOUT, t.err_image_timeout)?;
            if png_path.is_file() && fs::metadata(png_path).is_ok_and(|m| m.len() >= 24) {
                return Ok(());
            }
            let _ = output.status;
            last_stderr = output.stderr;
            if !no_sandbox
                && !last_stderr.contains("No usable sandbox")
                && !last_stderr.contains("SUID sandbox")
                && !last_stderr.contains("user namespaces")
            {
                break;
            }
        }
    }
    Err(io::Error::other(if last_stderr.is_empty() {
        t.err_image_failed.to_owned()
    } else {
        last_stderr
    }))
}

fn run_chromium_print_to_pdf(
    browser: &Path,
    html_path: &Path,
    pdf_path: &Path,
    profile_dir: &Path,
    lang: UiLanguage,
) -> io::Result<()> {
    let t = i18n::t(lang);
    let html_url = path_to_file_url(html_path);
    let pdf_arg = format!("--print-to-pdf={}", crate::storage::display_path(pdf_path));
    let profile_arg = format!(
        "--user-data-dir={}",
        crate::storage::display_path(profile_dir)
    );

    #[cfg(all(unix, not(target_os = "macos")))]
    const SANDBOX_MODES: &[bool] = &[false, true];
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    const SANDBOX_MODES: &[bool] = &[false];

    let mut last_stderr = String::new();
    for headless_flag in ["--headless=new", "--headless"] {
        for &no_sandbox in SANDBOX_MODES {
            let _ = fs::remove_file(pdf_path);
            let mut cmd = Command::new(browser);
            cmd.arg(headless_flag);
            if no_sandbox {
                cmd.arg("--no-sandbox");
            }
            cmd.args([
                "--disable-gpu",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-extensions",
                "--no-pdf-header-footer",
                "--generate-pdf-document-outline",
                &profile_arg,
                &pdf_arg,
                &html_url,
            ]);
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                cmd.creation_flags(CREATE_NO_WINDOW);
            }
            let output =
                run_command_with_timeout(&mut cmd, PDF_BROWSER_TIMEOUT, t.err_pdf_timeout)?;
            if pdf_path.is_file() && fs::metadata(pdf_path).is_ok_and(|m| m.len() >= 8) {
                return Ok(());
            }
            let _ = output.status;
            last_stderr = output.stderr;
            if !no_sandbox
                && !last_stderr.contains("No usable sandbox")
                && !last_stderr.contains("SUID sandbox")
                && !last_stderr.contains("user namespaces")
            {
                break;
            }
        }
    }
    Err(io::Error::other(if last_stderr.is_empty() {
        t.err_pdf_failed.to_owned()
    } else {
        last_stderr
    }))
}

#[cfg(target_os = "macos")]
fn has_macos_swift_toolchain() -> bool {
    Command::new("xcode-select")
        .arg("-p")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .is_ok_and(|out| {
            out.status.success() && {
                let dir = String::from_utf8_lossy(&out.stdout);
                let trimmed = dir.trim();
                !trimmed.is_empty() && Path::new(trimmed).is_dir()
            }
        })
}

#[cfg(target_os = "macos")]
fn run_macos_webkit_pdf(html_path: &Path, pdf_path: &Path, lang: UiLanguage) -> io::Result<()> {
    let t = i18n::t(lang);
    if !has_macos_swift_toolchain() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            t.err_pdf_no_browser,
        ));
    }
    let swift_src = r#"
import Foundation
import AppKit
import WebKit

let args = CommandLine.arguments
guard args.count >= 3 else { exit(2) }
let htmlURL = URL(fileURLWithPath: args[1])
let pdfURL = URL(fileURLWithPath: args[2])

final class Exporter: NSObject, WKNavigationDelegate {
    let webView: WKWebView
    let pdfURL: URL
    init(pdfURL: URL) {
        let config = WKWebViewConfiguration()
        self.webView = WKWebView(frame: NSRect(x: 0, y: 0, width: 794, height: 1123), configuration: config)
        self.pdfURL = pdfURL
        super.init()
        self.webView.navigationDelegate = self
    }
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        let cfg = WKPDFConfiguration()
        webView.createPDF(configuration: cfg) { result in
            switch result {
            case .success(let data):
                do {
                    try data.write(to: self.pdfURL)
                    exit(0)
                } catch {
                    fputs("write failed: \(error)\n", stderr)
                    exit(1)
                }
            case .failure(let error):
                fputs("createPDF failed: \(error)\n", stderr)
                exit(1)
            }
        }
    }
    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        fputs("navigation failed: \(error)\n", stderr)
        exit(1)
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)
let exporter = Exporter(pdfURL: pdfURL)
exporter.webView.loadFileURL(htmlURL, allowingReadAccessTo: URL(fileURLWithPath: "/"))
RunLoop.main.run(until: Date(timeIntervalSinceNow: 20))
fputs("timed out\n", stderr)
exit(1)
"#;
    let script_path = html_path
        .parent()
        .unwrap_or_else(|| Path::new("/tmp"))
        .join("export_pdf.swift");
    fs::write(&script_path, swift_src)?;
    let mut cmd = Command::new("swift");
    cmd.arg(&script_path).arg(html_path).arg(pdf_path);
    let output = run_command_with_timeout(&mut cmd, PDF_BROWSER_TIMEOUT, t.err_pdf_timeout)?;
    if output.status.success() && pdf_path.is_file() {
        return Ok(());
    }
    Err(io::Error::other(if output.stderr.is_empty() {
        t.err_pdf_failed.to_owned()
    } else {
        output.stderr
    }))
}

#[cfg(target_os = "macos")]
fn run_macos_webkit_png(html_path: &Path, png_path: &Path, lang: UiLanguage) -> io::Result<()> {
    let t = i18n::t(lang);
    if !has_macos_swift_toolchain() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            t.err_pdf_no_browser,
        ));
    }
    let swift_src = r#"
import Foundation
import AppKit
import WebKit

let args = CommandLine.arguments
guard args.count >= 3 else { exit(2) }
let htmlURL = URL(fileURLWithPath: args[1])
let pngURL = URL(fileURLWithPath: args[2])

final class Exporter: NSObject, WKNavigationDelegate {
    let webView: WKWebView
    let pngURL: URL
    init(pngURL: URL) {
        let config = WKWebViewConfiguration()
        self.webView = WKWebView(frame: NSRect(x: 0, y: 0, width: 860, height: 600), configuration: config)
        self.pngURL = pngURL
        super.init()
        self.webView.navigationDelegate = self
    }
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        let js = "(function(){var c=document.querySelector('.page');return c?Math.ceil(c.getBoundingClientRect().height+56):Math.ceil(document.documentElement.scrollHeight);})()"
        webView.evaluateJavaScript(js) { val, _ in
            let rawH = (val as? NSNumber)?.doubleValue ?? 1200.0
            let h = min(max(rawH, 320.0), 16384.0)
            webView.frame = NSRect(x: 0, y: 0, width: 860, height: h)
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.12) {
                let cfg = WKSnapshotConfiguration()
                cfg.rect = CGRect(x: 0, y: 0, width: 860, height: h)
                cfg.snapshotWidth = NSNumber(value: h <= 8192.0 ? 1720 : 860)
                webView.takeSnapshot(with: cfg) { image, error in
                    guard let image = image,
                          let tiff = image.tiffRepresentation,
                          let rep = NSBitmapImageRep(data: tiff),
                          let png = rep.representation(using: .png, properties: [:]) else {
                        fputs("takeSnapshot failed: \(String(describing: error))\n", stderr)
                        exit(1)
                    }
                    do {
                        try png.write(to: self.pngURL)
                        exit(0)
                    } catch {
                        fputs("write failed: \(error)\n", stderr)
                        exit(1)
                    }
                }
            }
        }
    }
    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        fputs("navigation failed: \(error)\n", stderr)
        exit(1)
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)
let exporter = Exporter(pngURL: pngURL)
exporter.webView.loadFileURL(htmlURL, allowingReadAccessTo: URL(fileURLWithPath: "/"))
RunLoop.main.run(until: Date(timeIntervalSinceNow: 20))
fputs("timed out\n", stderr)
exit(1)
"#;
    let script_path = html_path
        .parent()
        .unwrap_or_else(|| Path::new("/tmp"))
        .join("export_png.swift");
    fs::write(&script_path, swift_src)?;
    let mut cmd = Command::new("swift");
    cmd.arg(&script_path).arg(html_path).arg(png_path);
    let output = run_command_with_timeout(&mut cmd, PDF_BROWSER_TIMEOUT, t.err_image_timeout)?;
    if output.status.success() && png_path.is_file() {
        return Ok(());
    }
    Err(io::Error::other(if output.stderr.is_empty() {
        t.err_image_failed.to_owned()
    } else {
        output.stderr
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_export_html_embeds_mermaid_svg_syntax_highlight_and_mathml() {
        let md = "# MarkVerse PDF 导出测试\n\n## 代码块\n\n```rust\nfn main() { println!(\"hello\"); }\n```\n\n## 数学公式\n\n$$E = mc^2 + \\frac{\\alpha}{\\sqrt{\\beta}}$$\n\n## Mermaid 图表\n\n```mermaid\ngraph LR\nA[开始] --> B[导出 PDF]\n```\n";
        let palette = super::super::theme::THEME_FAMILIES[0].light;
        let html = build_export_html(
            "test.md",
            md,
            ExportTheme::default(),
            palette,
            None,
            Some(PdfExportConfig::default()),
        );
        assert!(html.contains("<span style=\"color:#"));
        assert!(html.contains("<div class=\"mermaid-card\"><svg"));
        assert!(html.contains("<mfrac>"));
        assert!(html.contains("<msqrt>"));
    }

    #[test]
    fn headless_pdf_export_generates_valid_pdf_when_browser_available() {
        if find_chromium_binary().is_none() && !cfg!(target_os = "macos") {
            return;
        }
        let md = "# MarkVerse PDF 实测\n\n一段中文与 English 混排正文。\n\n```rust\nlet x = 42;\n```\n\n```mermaid\ngraph LR\nA[写作] --> B[导出 PDF]\n```\n";
        let palette = super::super::theme::THEME_FAMILIES[0].light;
        let html = build_export_html(
            "smoke.md",
            md,
            ExportTheme::default(),
            palette,
            None,
            Some(PdfExportConfig::default()),
        );
        let out =
            std::env::temp_dir().join(format!("markverse-pdf-smoke-{}.pdf", std::process::id()));
        let _ = fs::remove_file(&out);
        export_pdf_to_path(&html, &out, UiLanguage::En).expect("PDF export should succeed");
        let bytes = fs::read(&out).expect("read generated PDF");
        let _ = fs::remove_file(&out);
        assert!(bytes.starts_with(b"%PDF-"), "missing PDF magic header");
        assert!(
            bytes.len() > 2_048,
            "PDF unexpectedly small: {} bytes",
            bytes.len()
        );
    }

    #[test]
    fn headless_long_image_export_generates_valid_png_when_browser_available() {
        if find_chromium_binary().is_none() {
            return;
        }
        let md = "# MarkVerse 长图导出测试\n\n支持 **加粗**、$E=mc^2$ 与流程图：\n\n```mermaid\ngraph LR\nA[编写] --> B[导出长图]\n```\n";
        let palette = super::super::theme::THEME_FAMILIES[0].light;
        let html = build_long_image_html("demo.md", md, ExportTheme::default(), palette, None);
        let dir = std::env::temp_dir().join(format!("markverse-img-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let png = dir.join("out.png");
        let _ = fs::remove_file(&png);
        let res = export_image_to_path(&html, &png, UiLanguage::ZhCn);
        let bytes = fs::read(&png).unwrap_or_default();
        let _ = fs::remove_dir_all(&dir);
        assert!(res.is_ok(), "long image export failed: {res:?}");
        assert!(
            bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            "missing PNG magic header"
        );
        assert!(
            bytes.len() > 4_096,
            "PNG unexpectedly small: {} bytes",
            bytes.len()
        );
    }

    #[test]
    fn command_timeout_kills_hung_subprocess() {
        #[cfg(unix)]
        let mut cmd = {
            let mut c = Command::new("sleep");
            c.arg("10");
            c
        };
        #[cfg(windows)]
        let mut cmd = {
            let mut c = Command::new("ping");
            c.args(["-n", "10", "127.0.0.1"]);
            c
        };

        let start = Instant::now();
        let err = run_command_with_timeout(&mut cmd, Duration::from_millis(200), "timed out")
            .err()
            .expect("hung subprocess must time out");
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert_eq!(err.to_string(), "timed out");
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "timeout kill took too long: {:?}",
            start.elapsed()
        );
    }
}
