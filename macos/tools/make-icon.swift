#!/usr/bin/env swift
// Draws the Lanterna app icon (the Windows lantern design) with Core Graphics and builds macos/Assets/Lanterna.icns.
// Usage: swift macos/tools/make-icon.swift <out-dir>
// Writes <out-dir>/Lanterna.iconset/*.png, <out-dir>/Lanterna-1024.png and <out-dir>/Lanterna.icns,
// and copies the icns to macos/Assets/Lanterna.icns (next to this script's parent folder).
import AppKit
import CoreGraphics
import Foundation

let cs = CGColorSpace(name: CGColorSpace.sRGB)!
func col(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat, _ a: CGFloat = 1) -> CGColor {
    CGColor(colorSpace: cs, components: [r, g, b, a])!
}

/// Draws the icon on a `size` x `size` canvas. Coordinates use a 1024 design grid, y pointing down.
func render(size: Int) -> CGImage {
    let ctx = CGContext(data: nil, width: size, height: size, bitsPerComponent: 8, bytesPerRow: 0, space: cs,
                        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    let k = CGFloat(size) / 1024
    ctx.scaleBy(x: k, y: k)
    ctx.translateBy(x: 0, y: 1024)
    ctx.scaleBy(x: 1, y: -1)
    ctx.interpolationQuality = .high

    // Apple grid: 824 px body centred in 1024, continuous (squircle-like) corners.
    let body = CGRect(x: 100, y: 100, width: 824, height: 824)
    let path = continuousRoundedRect(body, radius: 185)

    // Drop shadow.
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -12), blur: 28, color: col(0, 0, 0, 0.5))
    ctx.addPath(path); ctx.setFillColor(col(0.06, 0.055, 0.05)); ctx.fillPath()
    ctx.restoreGState()

    ctx.saveGState()
    ctx.addPath(path); ctx.clip()
    // Background: near-black with a slight warm tint, lighter at the top.
    let bg = CGGradient(colorsSpace: cs, colors: [col(0.12, 0.105, 0.095), col(0.05, 0.045, 0.042)] as CFArray, locations: [0, 1])!
    ctx.drawLinearGradient(bg, start: CGPoint(x: 512, y: 100), end: CGPoint(x: 512, y: 924), options: [])
    // Radial amber glow behind the lantern (WARM_GLOW).
    let glow = CGGradient(colorsSpace: cs, colors: [col(1, 0.62, 0.20, 0.75), col(1, 0.62, 0.20, 0.38), col(1, 0.62, 0.20, 0)] as CFArray, locations: [0, 0.45, 1])!
    ctx.drawRadialGradient(glow, startCenter: CGPoint(x: 512, y: 540), startRadius: 0, endCenter: CGPoint(x: 512, y: 540), endRadius: 430, options: [])
    ctx.restoreGState()

    // Lantern geometry, in body-relative fractions (taken from the Windows icon).
    let u = 824.0 as CGFloat
    func X(_ f: CGFloat) -> CGFloat { 100 + f * u }
    func Y(_ f: CGFloat) -> CGFloat { 100 + f * u }
    let small = size <= 64
    let thick: CGFloat = small ? 1.35 : 1.0   // chunkier handle/caps at tiny sizes
    let cx: CGFloat = 512
    let warm = col(1, 0.78, 0.38)
    let capH: CGFloat = 0.052 * u * (small ? 1.2 : 1.0)

    // Handle: thin arch.
    let hw = 0.205 * u, hTop = Y(0.165), hBot = Y(0.345)
    let handle = CGMutablePath()
    handle.move(to: CGPoint(x: cx - hw / 2, y: hBot))
    handle.addLine(to: CGPoint(x: cx - hw / 2, y: hTop + hw / 2))
    handle.addArc(center: CGPoint(x: cx, y: hTop + hw / 2), radius: hw / 2, startAngle: .pi, endAngle: 0, clockwise: false)
    handle.addLine(to: CGPoint(x: cx + hw / 2, y: hBot))
    ctx.saveGState()
    ctx.addPath(handle); ctx.setStrokeColor(col(1, 0.78, 0.38, 0.95)); ctx.setLineWidth(0.034 * u * thick); ctx.setLineCap(.round)
    ctx.strokePath(); ctx.restoreGState()

    // Top cap.
    let topW = 0.295 * u
    let topRect = CGRect(x: cx - topW / 2, y: Y(0.335), width: topW, height: capH)
    fillRR(ctx, topRect, 16, warm)

    // Body: trapezoid widening toward the bottom, vertical gradient light amber -> deep orange.
    let bt = topRect.maxY - 2, bb = Y(0.800)
    let tw = 0.255 * u, bw = 0.335 * u
    let bodyPath = CGMutablePath()
    bodyPath.move(to: CGPoint(x: cx - tw / 2, y: bt))
    bodyPath.addLine(to: CGPoint(x: cx + tw / 2, y: bt))
    bodyPath.addLine(to: CGPoint(x: cx + bw / 2, y: bb))
    bodyPath.addLine(to: CGPoint(x: cx - bw / 2, y: bb))
    bodyPath.closeSubpath()
    ctx.saveGState()
    ctx.addPath(bodyPath); ctx.clip()
    let g = CGGradient(colorsSpace: cs, colors: [col(1, 0.86, 0.52), col(1, 0.70, 0.26), col(0.93, 0.50, 0.14)] as CFArray, locations: [0, 0.5, 1])!
    ctx.drawLinearGradient(g, start: CGPoint(x: cx, y: bt), end: CGPoint(x: cx, y: bb), options: [])
    ctx.restoreGState()

    // Bottom cap.
    let botW = 0.375 * u
    let botRect = CGRect(x: cx - botW / 2, y: bb - 2, width: botW, height: capH)
    fillRR(ctx, botRect, 16, warm)

    // Flame: cream oval.
    let fw = 0.125 * u * (small ? 1.15 : 1.0), fh = 0.215 * u * (small ? 1.1 : 1.0)
    let fcy = (bt + bb) / 2 + 0.02 * u
    let flame = CGRect(x: cx - fw / 2, y: fcy - fh / 2, width: fw, height: fh)
    ctx.setFillColor(col(1, 0.95, 0.80, 0.95))
    ctx.fillEllipse(in: flame)

    return ctx.makeImage()!
}

func fillRR(_ ctx: CGContext, _ r: CGRect, _ rad: CGFloat, _ c: CGColor) {
    ctx.addPath(CGPath(roundedRect: r, cornerWidth: rad, cornerHeight: rad, transform: nil))
    ctx.setFillColor(c); ctx.fillPath()
}

/// Rounded rectangle with continuous corners (superellipse-style blend), close to Apple's icon shape.
func continuousRoundedRect(_ r: CGRect, radius: CGFloat) -> CGPath {
    let p = CGMutablePath()
    let c = radius * 1.0          // corner extent along each edge
    let (minX, minY, maxX, maxY) = (r.minX, r.minY, r.maxX, r.maxY)
    p.move(to: CGPoint(x: minX + c, y: minY))
    p.addLine(to: CGPoint(x: maxX - c, y: minY))
    p.addCurve(to: CGPoint(x: maxX, y: minY + c), control1: CGPoint(x: maxX - c * 0.28, y: minY), control2: CGPoint(x: maxX, y: minY + c * 0.28))
    p.addLine(to: CGPoint(x: maxX, y: maxY - c))
    p.addCurve(to: CGPoint(x: maxX - c, y: maxY), control1: CGPoint(x: maxX, y: maxY - c * 0.28), control2: CGPoint(x: maxX - c * 0.28, y: maxY))
    p.addLine(to: CGPoint(x: minX + c, y: maxY))
    p.addCurve(to: CGPoint(x: minX, y: maxY - c), control1: CGPoint(x: minX + c * 0.28, y: maxY), control2: CGPoint(x: minX, y: maxY - c * 0.28))
    p.addLine(to: CGPoint(x: minX, y: minY + c))
    p.addCurve(to: CGPoint(x: minX + c, y: minY), control1: CGPoint(x: minX, y: minY + c * 0.28), control2: CGPoint(x: minX + c * 0.28, y: minY))
    p.closeSubpath()
    return p
}

func writePNG(_ img: CGImage, to url: URL) {
    let rep = NSBitmapImageRep(cgImage: img)
    try! rep.representation(using: .png, properties: [:])!.write(to: url)
}

guard CommandLine.arguments.count == 2 else {
    FileHandle.standardError.write("usage: make-icon.swift <out-dir>\n".data(using: .utf8)!)
    exit(2)
}
let out = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
let iconset = out.appendingPathComponent("Lanterna.iconset", isDirectory: true)
let fm = FileManager.default
try? fm.removeItem(at: iconset)
try! fm.createDirectory(at: iconset, withIntermediateDirectories: true)

writePNG(render(size: 1024), to: out.appendingPathComponent("Lanterna-1024.png"))
for base in [16, 32, 128, 256, 512] {
    writePNG(render(size: base), to: iconset.appendingPathComponent("icon_\(base)x\(base).png"))
    writePNG(render(size: base * 2), to: iconset.appendingPathComponent("icon_\(base)x\(base)@2x.png"))
}

let icns = out.appendingPathComponent("Lanterna.icns")
let p = Process()
p.executableURL = URL(fileURLWithPath: "/usr/bin/iconutil")
p.arguments = ["-c", "icns", iconset.path, "-o", icns.path]
try! p.run(); p.waitUntilExit()
guard p.terminationStatus == 0 else { exit(1) }

let scriptURL = URL(fileURLWithPath: CommandLine.arguments[0])
let assets = scriptURL.deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("Assets", isDirectory: true)
try! fm.createDirectory(at: assets, withIntermediateDirectories: true)
let dest = assets.appendingPathComponent("Lanterna.icns")
try? fm.removeItem(at: dest)
try! fm.copyItem(at: icns, to: dest)
print("Wrote \(dest.path)")
