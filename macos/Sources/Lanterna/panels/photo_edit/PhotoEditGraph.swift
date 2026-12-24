import AppKit
import LanternaCore

/// The graph of the curves: the histogram behind, the grid, every curve with the one being changed on top, and the
/// points of that one.
enum PhotoEditGraph {
    private static let pointR: CGFloat = 5

    static func color(of channel: EditorChannel) -> NSColor {
        switch channel {
        case .all: Theme.text
        case .red: NSColor(srgbRed: 1, green: 0.42, blue: 0.40, alpha: 1)
        case .green: NSColor(srgbRed: 0.42, green: 0.86, blue: 0.48, alpha: 1)
        case .blue: NSColor(srgbRed: 0.45, green: 0.66, blue: 1, alpha: 1)
        }
    }

    static func dot(_ ctx: CGContext, _ center: CGPoint, radius: CGFloat, _ color: NSColor) {
        ctx.setFillColor(color.cgColor)
        ctx.fillEllipse(in: CGRect(x: center.x - radius, y: center.y - radius, width: 2 * radius, height: 2 * radius))
    }

    private static func line(_ ctx: CGContext, _ points: [CGPoint], width: CGFloat, _ color: NSColor) {
        guard points.count > 1 else { return }
        ctx.setStrokeColor(color.cgColor)
        ctx.setLineWidth(width)
        ctx.setLineJoin(.round)
        ctx.setLineCap(.butt)
        ctx.beginPath()
        ctx.addLines(between: points)
        ctx.strokePath()
    }

    static func draw(_ ctx: CGContext, _ graph: EditorGraph, in rect: CGRect, radius: CGFloat, hairline: CGFloat) {
        let plot = CGRect(graph.plot)
        // The values go up, the view goes down.
        func at(_ x: Double, _ y: Double) -> CGPoint {
            CGPoint(x: plot.minX + plot.width * CGFloat(x), y: plot.maxY - plot.height * CGFloat(y))
        }
        let channel = graph.curves.last?.channel ?? .all
        PanelPaint.fill(ctx, rect, radius: radius, NSColor.black.withAlphaComponent(0.28))
        PanelPaint.stroke(ctx, rect, radius: radius, width: hairline, Theme.buttonBorder)
        if graph.histogram.count > 1 {
            let last = Double(graph.histogram.count - 1)
            var hill = [at(0, 0)]
            for (i, height) in graph.histogram.enumerated() { hill.append(at(Double(i) / last, height)) }
            hill.append(at(1, 0))
            ctx.setFillColor(color(of: channel).withAlphaComponent(0.22).cgColor)
            ctx.beginPath()
            ctx.addLines(between: hill)
            ctx.closePath()
            ctx.fillPath()
        }
        let grid = NSColor.white.withAlphaComponent(0.12)
        for k in [0.25, 0.5, 0.75] {
            line(ctx, [at(k, 0), at(k, 1)], width: hairline, grid)
            line(ctx, [at(0, k), at(1, k)], width: hairline, grid)
        }
        PanelPaint.stroke(ctx, plot, radius: 0, width: hairline, grid)
        line(ctx, [at(0, 0), at(1, 1)], width: hairline, NSColor.white.withAlphaComponent(0.22))
        for (i, curve) in graph.curves.enumerated() {
            let points = curve.line.map { at($0.x, $0.y) }
            let shade = color(of: curve.channel)
            if i == graph.curves.count - 1 {
                line(ctx, points, width: 4, NSColor.black.withAlphaComponent(0.35))
                line(ctx, points, width: 2, shade)
            } else {
                line(ctx, points, width: 1.5, shade.withAlphaComponent(0.5))
            }
        }
        for (i, point) in graph.points.enumerated() {
            let center = at(point.x, point.y)
            let selected = graph.selected.map { Int($0) } == i
            let size = selected ? pointR + 1.5 : pointR
            dot(ctx, center, radius: size + 1.5, NSColor.black.withAlphaComponent(0.6))
            dot(ctx, center, radius: size, selected ? Theme.warm : color(of: channel))
        }
    }
}
