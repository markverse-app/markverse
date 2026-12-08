#!/usr/bin/env swift
// Generates MarkVerse's high-DPI macOS DMG installer background images (1x & 2x)
// using native CoreGraphics/AppKit with zero third-party dependencies.
//
// Visual direction follows DESIGN.md (Paper Light palette):
// - Paper surface: #FFFFFF
// - Subtle rail/tile: #FAFAFB / #F7F7F8
// - Hairline edge: #E4E4E7
// - Primary ink: #18181B
// - Muted ink: #676770
// - Vermilion accent: #D16441 / #C25431

import AppKit
import CoreGraphics
import Foundation

struct Config {
    var out1x: String = ""
    var out2x: String = ""
    var previewOut: String? = nil
    var appIconPath: String? = nil
    var width: CGFloat = 660
    var height: CGFloat = 400
    var appCenterX: CGFloat = 180
    var appsCenterX: CGFloat = 480
    var iconCenterY: CGFloat = 194
    var iconSize: CGFloat = 128
}

func parseArgs() -> Config {
    var cfg = Config()
    let args = CommandLine.arguments
    var i = 1
    while i < args.count {
        let arg = args[i]
        func nextVal() -> String {
            i += 1
            guard i < args.count else {
                fputs("Missing value for \(arg)\n", stderr)
                exit(2)
            }
            return args[i]
        }
        switch arg {
        case "--out-1x": cfg.out1x = nextVal()
        case "--out-2x": cfg.out2x = nextVal()
        case "--preview-out": cfg.previewOut = nextVal()
        case "--app-icon": cfg.appIconPath = nextVal()
        case "--width": cfg.width = CGFloat(Double(nextVal()) ?? 660)
        case "--height": cfg.height = CGFloat(Double(nextVal()) ?? 400)
        case "--app-x": cfg.appCenterX = CGFloat(Double(nextVal()) ?? 180)
        case "--apps-x": cfg.appsCenterX = CGFloat(Double(nextVal()) ?? 480)
        case "--icon-y": cfg.iconCenterY = CGFloat(Double(nextVal()) ?? 194)
        case "--icon-size": cfg.iconSize = CGFloat(Double(nextVal()) ?? 128)
        default:
            fputs("Unknown option: \(arg)\n", stderr)
            exit(2)
        }
        i += 1
    }
    if cfg.out1x.isEmpty || cfg.out2x.isEmpty {
        fputs("Usage: generate-dmg-background.swift --out-1x <1x.png> --out-2x <2x.png> [--preview-out <preview.png> --app-icon <icon.png>]\n", stderr)
        exit(2)
    }
    return cfg
}

func rgba(_ hex: UInt32, _ alpha: CGFloat = 1.0) -> NSColor {
    let r = CGFloat((hex >> 16) & 0xFF) / 255.0
    let g = CGFloat((hex >> 8) & 0xFF) / 255.0
    let b = CGFloat(hex & 0xFF) / 255.0
    return NSColor(srgbRed: r, green: g, blue: b, alpha: alpha)
}

func drawBackground(in ctx: CGContext, cfg: Config, includeMockIcons: Bool) {
    let w = cfg.width
    let h = cfg.height

    func rectTop(_ x: CGFloat, _ topY: CGFloat, _ rw: CGFloat, _ rh: CGFloat) -> CGRect {
        CGRect(x: x, y: h - topY - rh, width: rw, height: rh)
    }
    func pointTop(_ x: CGFloat, _ topY: CGFloat) -> CGPoint {
        CGPoint(x: x, y: h - topY)
    }

    // 1. Paper canvas (#FFFFFF) — pure, calm, high contrast for Finder icon labels
    ctx.setFillColor(rgba(0xFFFFFF).cgColor)
    ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))

    // 2. Subtle top editorial strip (#FAFAFB) with 1pt hairline divider (#EDEDF0)
    let headerH: CGFloat = 86
    ctx.setFillColor(rgba(0xFAFAFB).cgColor)
    ctx.fill(rectTop(0, 0, w, headerH))
    ctx.setFillColor(rgba(0xEDEDF0).cgColor)
    ctx.fill(rectTop(0, headerH, w, 1))

    // 3. Wordmark ("MarkVerse" + vermilion vertical caret pill matching app icon motif)
    let titleFont = NSFont.systemFont(ofSize: 20, weight: .semibold)
    let titleAttrs: [NSAttributedString.Key: Any] = [
        .font: titleFont,
        .foregroundColor: rgba(0x18181B),
        .kern: -0.3
    ]
    let titleStr = NSAttributedString(string: "MarkVerse", attributes: titleAttrs)
    let titleSize = titleStr.size()

    let pillW: CGFloat = 3.5
    let pillH: CGFloat = 15.0
    let pillGap: CGFloat = 7.0
    let wordmarkTotalW = titleSize.width + pillGap + pillW
    let titleX = (w - wordmarkTotalW) / 2.0
    let titleTopY: CGFloat = 22.0

    titleStr.draw(at: NSPoint(x: titleX, y: h - titleTopY - titleSize.height))

    // Signature vermilion pill bar (#D16441)
    let pillX = titleX + titleSize.width + pillGap
    let pillTopY = titleTopY + (titleSize.height - pillH) / 2.0 + 1.0
    let pillPath = CGPath(
        roundedRect: rectTop(pillX, pillTopY, pillW, pillH),
        cornerWidth: pillW / 2.0,
        cornerHeight: pillW / 2.0,
        transform: nil
    )
    ctx.setFillColor(rgba(0xD16441).cgColor)
    ctx.addPath(pillPath)
    ctx.fillPath()

    // Subtitle in muted ink (#676770)
    let subtitleFont = NSFont.systemFont(ofSize: 12, weight: .regular)
    let subtitleAttrs: [NSAttributedString.Key: Any] = [
        .font: subtitleFont,
        .foregroundColor: rgba(0x676770)
    ]
    let subtitleStr = NSAttributedString(
        string: "Write like poetry. Save as plain text.",
        attributes: subtitleAttrs
    )
    let subtitleSize = subtitleStr.size()
    subtitleStr.draw(at: NSPoint(x: (w - subtitleSize.width) / 2.0, y: h - 54.0 - subtitleSize.height))

    // 4. Right drop-target frame around Applications icon (subtle paper surface + dashed border)
    // Keep bottom of frame comfortably above Finder's icon label band.
    let slotSize: CGFloat = 142
    let slotHalf = slotSize / 2.0
    let slotRect = rectTop(
        cfg.appsCenterX - slotHalf,
        cfg.iconCenterY - slotHalf,
        slotSize,
        slotSize
    )
    let slotPath = CGPath(roundedRect: slotRect, cornerWidth: 24, cornerHeight: 24, transform: nil)
    ctx.setFillColor(rgba(0xFAFAFB).cgColor)
    ctx.addPath(slotPath)
    ctx.fillPath()

    ctx.saveGState()
    ctx.setStrokeColor(rgba(0xD16441, 0.36).cgColor)
    ctx.setLineWidth(1.5)
    ctx.setLineDash(phase: 0, lengths: [6.0, 5.0])
    ctx.addPath(slotPath)
    ctx.strokePath()
    ctx.restoreGState()

    // Quiet matching subtle backdrop ring behind left MarkVerse.app icon for optical balance
    let srcRect = rectTop(
        cfg.appCenterX - slotHalf,
        cfg.iconCenterY - slotHalf,
        slotSize,
        slotSize
    )
    let srcPath = CGPath(roundedRect: srcRect, cornerWidth: 24, cornerHeight: 24, transform: nil)
    ctx.setFillColor(rgba(0xFAFAFB).cgColor)
    ctx.addPath(srcPath)
    ctx.fillPath()
    ctx.setStrokeColor(rgba(0xEDEDF0).cgColor)
    ctx.setLineWidth(1.0)
    ctx.addPath(srcPath)
    ctx.strokePath()

    // 5. Crisp vermilion drag-to-Applications arrow optically centered between the two icons
    let midX = (cfg.appCenterX + cfg.appsCenterX) / 2.0
    let arrowY = cfg.iconCenterY
    let stemStartX = midX - 18.0
    let stemEndX = midX + 38.0

    // Leading motion dots (graduated opacity in vermilion)
    let dotRadii: [(CGFloat, CGFloat)] = [
        (midX - 38.0, 0.25),
        (midX - 28.0, 0.50),
    ]
    for (dx, alpha) in dotRadii {
        let r: CGFloat = 2.0
        ctx.setFillColor(rgba(0xD16441, alpha).cgColor)
        ctx.fillEllipse(in: rectTop(dx - r, arrowY - r, r * 2, r * 2))
    }

    // Main horizontal shaft + open rounded chevron (matching MarkVerse 24-unit vector icon grammar)
    ctx.saveGState()
    ctx.setStrokeColor(rgba(0xC25431).cgColor)
    ctx.setLineWidth(2.4)
    ctx.setLineCap(.round)
    ctx.setLineJoin(.round)

    ctx.move(to: pointTop(stemStartX, arrowY))
    ctx.addLine(to: pointTop(stemEndX, arrowY))
    ctx.strokePath()

    let headLen: CGFloat = 10.5
    let headHalfH: CGFloat = 9.0
    ctx.move(to: pointTop(stemEndX - headLen, arrowY - headHalfH))
    ctx.addLine(to: pointTop(stemEndX, arrowY))
    ctx.addLine(to: pointTop(stemEndX - headLen, arrowY + headHalfH))
    ctx.strokePath()
    ctx.restoreGState()

    // 6. Concise bilingual installation guidance below icon label band
    // Finder icon bottom is ~264, Finder label band is ~270..294.
    // Place hairline rule at y=318 and copy at y=334 & y=356 for clean separation.
    ctx.setFillColor(rgba(0xF0F0F2).cgColor)
    ctx.fill(rectTop(120, 318, w - 240, 1))

    let guideEnFont = NSFont.systemFont(ofSize: 13, weight: .medium)
    let guideEnAttrs: [NSAttributedString.Key: Any] = [
        .font: guideEnFont,
        .foregroundColor: rgba(0x18181B)
    ]
    let guideEn = NSAttributedString(
        string: "Drag MarkVerse to Applications to install",
        attributes: guideEnAttrs
    )
    let guideEnSize = guideEn.size()
    guideEn.draw(at: NSPoint(x: (w - guideEnSize.width) / 2.0, y: h - 332.0 - guideEnSize.height))

    let guideZhFont = NSFont.systemFont(ofSize: 12, weight: .regular)
    let guideZhAttrs: [NSAttributedString.Key: Any] = [
        .font: guideZhFont,
        .foregroundColor: rgba(0x676770)
    ]
    let guideZh = NSAttributedString(
        string: "将 MarkVerse 拖入「应用程序」即可完成安装",
        attributes: guideZhAttrs
    )
    let guideZhSize = guideZh.size()
    guideZh.draw(at: NSPoint(x: (w - guideZhSize.width) / 2.0, y: h - 355.0 - guideZhSize.height))

    // Optional preview overlay (for visual QA only — never included in actual DMG background)
    if includeMockIcons {
        let halfIcon = cfg.iconSize / 2.0
        // Left: real MarkVerse app icon if provided
        if let iconPath = cfg.appIconPath, let img = NSImage(contentsOfFile: iconPath) {
            img.draw(in: rectTop(cfg.appCenterX - halfIcon, cfg.iconCenterY - halfIcon, cfg.iconSize, cfg.iconSize))
        }
        // Right: native macOS /Applications folder icon from NSWorkspace
        let appsIcon = NSWorkspace.shared.icon(forFile: "/Applications")
        appsIcon.draw(in: rectTop(cfg.appsCenterX - halfIcon, cfg.iconCenterY - halfIcon, cfg.iconSize, cfg.iconSize))

        // Simulated Finder icon labels
        let labelFont = NSFont.systemFont(ofSize: 13, weight: .regular)
        let labelAttrs: [NSAttributedString.Key: Any] = [
            .font: labelFont,
            .foregroundColor: rgba(0x18181B)
        ]
        for (text, cx) in [("MarkVerse.app", cfg.appCenterX), ("Applications", cfg.appsCenterX)] {
            let s = NSAttributedString(string: text, attributes: labelAttrs)
            let sz = s.size()
            s.draw(at: NSPoint(x: cx - sz.width / 2.0, y: h - (cfg.iconCenterY + halfIcon + 10.0) - sz.height))
        }
    }
}

func renderPNG(cfg: Config, scale: CGFloat, outPath: String, includeMockIcons: Bool) throws {
    let pixelW = Int(cfg.width * scale)
    let pixelH = Int(cfg.height * scale)

    guard let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil,
        pixelsWide: pixelW,
        pixelsHigh: pixelH,
        bitsPerSample: 8,
        samplesPerPixel: 4,
        hasAlpha: true,
        isPlanar: false,
        colorSpaceName: .calibratedRGB,
        bytesPerRow: 0,
        bitsPerPixel: 0
    ) else {
        throw NSError(domain: "MarkVerseDMG", code: 1, userInfo: [NSLocalizedDescriptionKey: "Failed allocating bitmap rep"])
    }
    // Setting logical point size embeds 72 DPI for 1x and 144 DPI for 2x so tiffutil -cathidpicheck pairs them properly.
    rep.size = NSSize(width: cfg.width, height: cfg.height)

    guard let nsCtx = NSGraphicsContext(bitmapImageRep: rep) else {
        throw NSError(domain: "MarkVerseDMG", code: 2, userInfo: [NSLocalizedDescriptionKey: "Failed creating NSGraphicsContext"])
    }

    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = nsCtx
    nsCtx.imageInterpolation = .high
    let ctx = nsCtx.cgContext
    ctx.setAllowsAntialiasing(true)
    ctx.setShouldAntialias(true)
    ctx.setAllowsFontSmoothing(true)
    ctx.setShouldSmoothFonts(true)

    drawBackground(in: ctx, cfg: cfg, includeMockIcons: includeMockIcons)

    NSGraphicsContext.restoreGraphicsState()

    guard let pngData = rep.representation(using: .png, properties: [:]) else {
        throw NSError(domain: "MarkVerseDMG", code: 3, userInfo: [NSLocalizedDescriptionKey: "Failed encoding PNG"])
    }
    try pngData.write(to: URL(fileURLWithPath: outPath), options: .atomic)
}

let cfg = parseArgs()
do {
    try renderPNG(cfg: cfg, scale: 1.0, outPath: cfg.out1x, includeMockIcons: false)
    try renderPNG(cfg: cfg, scale: 2.0, outPath: cfg.out2x, includeMockIcons: false)
    if let previewOut = cfg.previewOut {
        try renderPNG(cfg: cfg, scale: 2.0, outPath: previewOut, includeMockIcons: true)
    }
} catch {
    fputs("Error generating DMG background: \(error)\n", stderr)
    exit(1)
}
