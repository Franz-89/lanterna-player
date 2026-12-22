import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

/// The pixels of a screenshot the app drew itself: 8-bit RGBA, rows from the top.
struct StillPicture {
    let width: Int
    let height: Int
    var pixels: Data

    /// Turns the picture upside down: OpenGL reads a framebuffer from its bottom row.
    mutating func flip() {
        let row = width * 4
        pixels.withUnsafeMutableBytes { bytes in
            guard let base = bytes.baseAddress else { return }
            var spare = [UInt8](repeating: 0, count: row)
            for y in 0..<height / 2 {
                let top = base + y * row, bottom = base + (height - 1 - y) * row
                memcpy(&spare, top, row)
                memcpy(top, bottom, row)
                memcpy(bottom, &spare, row)
            }
        }
    }

    /// Writes the picture as a PNG without alpha (a video has none).
    func write(to path: String) -> Bool {
        guard let space = CGColorSpace(name: CGColorSpace.sRGB), let provider = CGDataProvider(data: pixels as CFData),
            let image = CGImage(
                width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: width * 4, space: space,
                bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue), provider: provider, decode: nil,
                shouldInterpolate: false, intent: .defaultIntent),
            let file = CGImageDestinationCreateWithURL(URL(fileURLWithPath: path) as CFURL, UTType.png.identifier as CFString, 1, nil)
        else { return false }
        CGImageDestinationAddImage(file, image, nil)
        return CGImageDestinationFinalize(file)
    }
}
