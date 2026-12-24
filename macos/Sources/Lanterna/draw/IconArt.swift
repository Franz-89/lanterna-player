import AppKit

/// The Material Symbols Rounded icons (`MaterialIcon`, generated from `shared/icons/material`) as images, the
/// same glyphs Windows draws. A glyph fills the whole `size` square (the SVG box), rotated about its centre
/// when asked.
enum IconArt {
    nonisolated(unsafe) private static var images: [String: NSImage] = [:]

    /// A template image (tinted by the view showing it) when `color` is `nil`, else a coloured one.
    static func image(_ icon: MaterialIcon, size: CGFloat, rotation: CGFloat = 0, color: NSColor? = nil) -> NSImage {
        let key = "\(icon.rawValue)@\(size)/\(rotation)/\(color.map { "\($0.hashValue)" } ?? "")"
        if let cached = images[key] { return cached }
        let image = NSImage(size: CGSize(width: size, height: size), flipped: true) { rect in
            guard let ctx = NSGraphicsContext.current?.cgContext else { return false }
            draw(icon, in: ctx, rect: rect, rotation: rotation, color: color ?? .black)
            return true
        }
        image.isTemplate = color == nil
        images[key] = image
        return image
    }

    /// Fills `icon` into the square `rect` of a context whose y axis runs downwards.
    static func draw(_ icon: MaterialIcon, in ctx: CGContext, rect: CGRect, rotation: CGFloat = 0, color: NSColor) {
        ctx.saveGState()
        ctx.translateBy(x: rect.midX, y: rect.midY)
        if rotation != 0 { ctx.rotate(by: rotation) }
        let k = rect.width / 24
        ctx.scaleBy(x: k, y: k)
        ctx.translateBy(x: -12, y: -12)
        ctx.setFillColor(color.cgColor)
        ctx.addPath(icon.path)
        ctx.fillPath()
        ctx.restoreGState()
    }
}
