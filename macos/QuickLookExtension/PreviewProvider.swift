import Foundation
import Quartz
import UniformTypeIdentifiers

/// Data-based macOS Quick Look preview extension for Markdown files.
/// Delegates Markdown -> HTML5 (+ syntect + MathML + Mermaid SVG) rendering to
/// MarkVerse's static Rust library (`libmarkverse_macos_quicklook.a`).
@objc(PreviewProvider)
final class PreviewProvider: QLPreviewProvider, QLPreviewingController {
    private static let maxPreviewBytes = 2 * 1024 * 1024

    func providePreview(for request: QLFilePreviewRequest) async throws -> QLPreviewReply {
        let fileURL = request.fileURL
        let rawData = try Self.readBoundedData(from: fileURL)
        let markdown = String(data: rawData, encoding: .utf8)
            ?? String(decoding: rawData, as: UTF8.self)
        let title = fileURL.deletingPathExtension().lastPathComponent
        let baseDir = fileURL.deletingLastPathComponent().path
        let isDark: UInt8 = Self.isSystemDarkMode() ? 1 : 0
        let preferredLang = Locale.preferredLanguages.first ?? "en"

        let htmlData = Self.renderHTML(
            title: title,
            markdown: markdown,
            baseDir: baseDir,
            lang: preferredLang,
            dark: isDark
        )

        let reply = QLPreviewReply(
            dataOfContentType: .html,
            contentSize: CGSize(width: 860, height: 980)
        ) { _ in
            htmlData
        }
        reply.stringEncoding = .utf8
        reply.title = fileURL.lastPathComponent
        return reply
    }

    private static func readBoundedData(from url: URL) throws -> Data {
        let handle = try FileHandle(forReadingFrom: url)
        defer { try? handle.close() }
        return try handle.read(upToCount: maxPreviewBytes) ?? Data()
    }

    private static func isSystemDarkMode() -> Bool {
        if let style = UserDefaults.standard.string(forKey: "AppleInterfaceStyle") {
            return style.caseInsensitiveCompare("Dark") == .orderedSame
        }
        return false
    }

    private static func renderHTML(
        title: String,
        markdown: String,
        baseDir: String,
        lang: String,
        dark: UInt8
    ) -> Data {
        let titleBytes = Array(title.utf8)
        let mdBytes = Array(markdown.utf8)
        let baseDirBytes = Array(baseDir.utf8)
        let langBytes = Array(lang.utf8)

        var outPtr: UnsafeMutablePointer<UInt8>?
        var outLen: Int = 0

        let rc: Int32 = titleBytes.withUnsafeBufferPointer { titleBuf in
            mdBytes.withUnsafeBufferPointer { mdBuf in
                baseDirBytes.withUnsafeBufferPointer { dirBuf in
                    langBytes.withUnsafeBufferPointer { langBuf in
                        markverse_ql_render_html_localized(
                            titleBuf.baseAddress,
                            titleBuf.count,
                            mdBuf.baseAddress,
                            mdBuf.count,
                            dirBuf.baseAddress,
                            dirBuf.count,
                            langBuf.baseAddress,
                            langBuf.count,
                            dark,
                            &outPtr,
                            &outLen
                        )
                    }
                }
            }
        }

        guard rc == 0, let ptr = outPtr, outLen > 0 else {
            return Data("<!doctype html><meta charset=\"utf-8\"><pre>Preview unavailable</pre>".utf8)
        }
        defer { markverse_ql_free_buffer(ptr, outLen) }
        return Data(bytes: ptr, count: outLen)
    }
}
