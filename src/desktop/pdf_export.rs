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
    let mermaid = |code: &str| {
        mermaid_preview::render_mermaid_svg(code, mermaid_palette).map(|(svg, _, _)| svg)
    };

    to_html_with_options(
        title,
        source,
        theme,
        ExportRenderHooks {
            base_dir,
            inline_local_images: false,
            highlight_code: Some(&hl),
            render_mermaid: Some(&mermaid),
            pdf,
        },
    )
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
    let profile_dir = work_dir.join("profile");
    fs::write(&html_path, html.as_bytes())?;

    if let Some(browser) = find_chromium_binary() {
        run_chromium_print_to_pdf(&browser, &html_path, &pdf_path, &profile_dir, lang)?;
    } else {
        #[cfg(target_os = "macos")]
        {
            run_macos_webkit_pdf(&html_path, &pdf_path, lang)?;
        }
        #[cfg(not(target_os = "macos"))]
        {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                t.err_pdf_no_browser,
            ));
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

fn find_chromium_binary() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let mut candidates: Vec<PathBuf> = Vec::new();
        for env_key in ["PROGRAMFILES(X86)", "PROGRAMFILES", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(env_key).map(PathBuf::from) {
                candidates.push(base.join(r"Microsoft\Edge\Application\msedge.exe"));
                candidates.push(base.join(r"Google\Chrome\Application\chrome.exe"));
                candidates.push(base.join(r"BraveSoftware\Brave-Browser\Application\brave.exe"));
            }
        }
        if let Some(found) = candidates.into_iter().find(|p| p.is_file()) {
            return Some(found);
        }
        for name in ["msedge.exe", "chrome.exe", "chromium.exe", "brave.exe"] {
            if let Some(found) = find_in_path(name) {
                return Some(found);
            }
        }
        None
    }

    #[cfg(target_os = "macos")]
    {
        let candidates = [
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
        ];
        candidates.iter().map(PathBuf::from).find(|p| p.is_file())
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
        ] {
            if let Some(found) = find_in_path(name) {
                return Some(found);
            }
        }
        None
    }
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
    stderr: String,
}

fn run_command_with_timeout(
    cmd: &mut Command,
    timeout: Duration,
    timeout_msg: &str,
) -> io::Result<TimedOutput> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn()?;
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
                    // Detach `stderr_handle` rather than joining so grandchild processes
                    // holding an inherited stderr pipe (e.g. Chromium helpers on Windows)
                    // cannot block returning the timeout error.
                    drop(stderr_handle);
                    return Err(io::Error::new(io::ErrorKind::TimedOut, timeout_msg));
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                std::thread::sleep(remaining.min(Duration::from_millis(50)));
            }
        }
    };
    let stderr = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    Ok(TimedOutput { status, stderr })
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
                "--allow-file-access-from-files",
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
