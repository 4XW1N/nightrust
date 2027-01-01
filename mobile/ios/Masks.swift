import Accelerate
import CoreText
import Metal
#if os(iOS)
import UIKit
#else
import AppKit
#endif

/// The system font's spacing depends on its size, so every text is measured and drawn at one size and scaled.
private let faces: [(font: CTFont, size: CGFloat)] = {
    #if os(iOS)
    return [
        (UIFont.systemFont(ofSize: 40, weight: .bold) as CTFont, 40),
        (UIFont.systemFont(ofSize: 17, weight: .bold) as CTFont, 17),
        (UIFont.systemFont(ofSize: 17, weight: .regular) as CTFont, 17),
        (UIFont.monospacedSystemFont(ofSize: 17, weight: .regular) as CTFont, 17),
    ]
    #else
    return [
        (NSFont.systemFont(ofSize: 40, weight: .bold) as CTFont, 40),
        (NSFont.systemFont(ofSize: 17, weight: .bold) as CTFont, 17),
        (NSFont.systemFont(ofSize: 17, weight: .regular) as CTFont, 17),
        (NSFont.monospacedSystemFont(ofSize: 17, weight: .regular) as CTFont, 17),
    ]
    #endif
}()

private func line(_ s: String, _ face: Int) -> CTLine {
    CTLineCreateWithAttributedString(NSAttributedString(string: s, attributes: [
        NSAttributedString.Key(kCTFontAttributeName as String): faces[face].font,
        NSAttributedString.Key(kCTForegroundColorFromContextAttributeName as String): true,
    ]))
}

/// For Rust: the width at size 1, then the UTF-16 length and offset of each character.
func measure(_ text: UnsafePointer<UInt8>, _ bytes: Int, _ face: Int32, _ out: UnsafeMutablePointer<Float>, _ room: Int) -> Int {
    let s = String(decoding: UnsafeBufferPointer(start: text, count: bytes), as: UTF8.self)
    let l = line(s, Int(face)), size = faces[Int(face)].size
    out[0] = Float(CGFloat(CTLineGetTypographicBounds(l, nil, nil, nil)) / size)
    var n = 1, at = 0
    for c in s where n + 1 < room {
        let long = c.utf16.count
        out[n] = Float(long)
        out[n + 1] = Float(CTLineGetOffsetForStringIndex(l, at, nil) / size)
        n += 2
        at += long
    }
    return n
}

final class Mask {
    let picture: MTLTexture
    /// Where its corner lies, seen from the text's or the icon's own place.
    let x, y: Float
    /// It has colours of its own.
    let coloured: Bool
    var used = 0
    init(_ picture: MTLTexture, _ x: Float, _ y: Float, _ coloured: Bool) {
        (self.picture, self.x, self.y, self.coloured) = (picture, x, y, coloured)
    }
    var bytes: Int { max(16384, picture.width * picture.height * (coloured ? 4 : 1)) }
}

/// Texts, single characters and icons as pictures, kept for as long as there is room.
final class Masks {
    private static let lineHeight: CGFloat = 1.35, baseline: CGFloat = 1.02, pad: CGFloat = 0.25, blurMax: CGFloat = 0.16, steps: CGFloat = 10
    private static let room = 48 << 20

    private let device: MTLDevice
    private var kept: [String: Mask] = [:]
    private var bytes = 0
    private var frame = 0

    init(_ device: MTLDevice) { self.device = device }

    func forget() { kept = [:]; bytes = 0 }

    /// Call once for every picture that is drawn.
    func begin() {
        frame += 1
        guard bytes > Self.room else { return }
        for (key, m) in kept.sorted(by: { $0.value.used < $1.value.used }) {
            if bytes < Self.room * 3 / 4 || m.used >= frame - 1 { break }
            kept[key] = nil
            bytes -= m.bytes
        }
    }

    private func get(_ key: String, _ make: () -> Mask?) -> Mask? {
        if let m = kept[key] { m.used = frame; return m }
        guard let m = make() else { return nil }
        m.used = frame
        kept[key] = m
        bytes += m.bytes
        return m
    }

    private func upload(_ data: UnsafeRawPointer, _ w: Int, _ h: Int, _ row: Int, coloured: Bool) -> MTLTexture? {
        let d = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: coloured ? .bgra8Unorm : .r8Unorm, width: w, height: h, mipmapped: false)
        guard let t = device.makeTexture(descriptor: d) else { return nil }
        t.replace(region: MTLRegionMake2D(0, 0, w, h), mipmapLevel: 0, withBytes: data, bytesPerRow: row)
        return t
    }

    private func grey(_ w: Int, _ h: Int) -> CGContext? {
        let c = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)
        c?.setFillColor(gray: 1, alpha: 1)
        return c
    }
    private func colours(_ w: Int, _ h: Int) -> CGContext? {
        CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                  bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)
    }

    private func write(_ c: CGContext, _ l: CTLine, _ face: Int, _ px: CGFloat, _ x: CGFloat, _ fromTop: CGFloat) {
        let k = px / faces[face].size
        c.scaleBy(x: k, y: k)
        c.textMatrix = .identity
        c.textPosition = CGPoint(x: x / k, y: (CGFloat(c.height) - fromTop) / k)
        CTLineDraw(l, c)
    }

    private static func hasEmoji(_ s: String) -> Bool {
        s.unicodeScalars.contains { $0.value > 0xFF && ($0.properties.isEmojiPresentation || $0.value == 0xFE0F) }
    }

    /// A whole text in a size in pixels. Emoji in it keep their colours, so then the text has its own too.
    func text(_ s: String, _ face: Int, _ px: Float, _ argb: Int32) -> Mask? {
        let coloured = Self.hasEmoji(s)
        let rgb = argb & 0xFFFFFF
        return get("t\(face)/\(px)/\(coloured ? String(rgb) : "")/\(s)") {
            let size = CGFloat(px), l = line(s, face)
            let edge = (size * 0.3).rounded(.up)
            let wide = CGFloat(CTLineGetTypographicBounds(l, nil, nil, nil)) * size / faces[face].size
            let w = Int(min(8192, wide.rounded(.up) + 2 * edge)), h = Int((size * 1.4).rounded(.up) + 2 * edge)
            // The line under the letters lies on a whole pixel.
            let base = edge + (size * Self.baseline).rounded()
            guard w > 0, h > 0, let c = coloured ? colours(w, h) : grey(w, h) else { return nil }
            if coloured {
                let part = { (n: Int32) in CGFloat((rgb >> n) & 255) / 255 }
                c.setFillColor(red: part(16), green: part(8), blue: part(0), alpha: 1)
            }
            write(c, l, face, size, edge, base)
            guard let data = c.data, let t = upload(data, w, h, c.bytesPerRow, coloured: coloured) else { return nil }
            return Mask(t, Float(-edge), Float((size * Self.baseline).rounded() - base), coloured)
        }
    }

    /// The opacity of one character of the lyrics, blurred.
    func glyph(_ s: String, icon: Bool, px: Int, level: Int) -> Mask? {
        get("g\(px)/\(level)\(icon ? "e" : "/")\(s)") {
            let size = CGFloat(px), l = line(s, 0)
            let sigma = CGFloat(level) / Self.steps * Self.blurMax * size
            let edge = (size * Self.pad + 3 * sigma).rounded(.up)
            let wide = CGFloat(CTLineGetTypographicBounds(l, nil, nil, nil)) * size / faces[0].size
            let w = Int(wide.rounded(.up) + 2 * edge), h = Int((size * Self.lineHeight).rounded(.up) + 2 * edge)
            guard px > 0, let c = icon ? colours(w, h) : grey(w, h) else { return nil }
            write(c, l, 0, size, edge, edge + size * Self.baseline)
            guard let data = c.data else { return nil }
            var mask = [UInt8](repeating: 0, count: w * h)
            let from = data.assumingMemoryBound(to: UInt8.self), row = c.bytesPerRow
            for y in 0..<h {
                for x in 0..<w {
                    if icon {
                        // Brightness becomes opacity, so any emoji can be tinted with one colour.
                        let p = from + y * row + x * 4
                        let v = 0.15 * Float(p[0]) + 0.40 * Float(p[1]) + 0.35 * Float(p[2]) + 0.25 * Float(p[3])
                        mask[y * w + x] = UInt8(min(255, v))
                    } else {
                        mask[y * w + x] = from[y * row + x]
                    }
                }
            }
            soften(&mask, w, h, Double(sigma))
            guard let t = upload(mask, w, h, w, coloured: false) else { return nil }
            return Mask(t, Float(-edge), Float(-edge), false)
        }
    }

    /// Three box blurs come close to a gaussian one.
    private func soften(_ mask: inout [UInt8], _ w: Int, _ h: Int, _ sigma: Double) {
        guard sigma > 0.4 else { return }
        var small = Int((4 * sigma * sigma + 1).squareRoot())
        if small % 2 == 0 { small -= 1 }
        let s = Double(small)
        let count = Int(((12 * sigma * sigma - 3 * s * s - 12 * s - 9) / (-4 * s - 4)).rounded())
        var other = [UInt8](repeating: 0, count: w * h)
        for i in 0..<3 {
            let wide = UInt32(i < count ? small : small + 2)
            mask.withUnsafeMutableBytes { a in
                other.withUnsafeMutableBytes { b in
                    var from = vImage_Buffer(data: a.baseAddress, height: vImagePixelCount(h), width: vImagePixelCount(w), rowBytes: w)
                    var to = vImage_Buffer(data: b.baseAddress, height: vImagePixelCount(h), width: vImagePixelCount(w), rowBytes: w)
                    _ = vImageBoxConvolve_Planar8(&from, &to, nil, 0, 0, wide, wide, 0, vImage_Flags(kvImageEdgeExtend))
                }
            }
            swap(&mask, &other)
        }
    }

    /// 0 previous, 1 play, 2 pause, 3 next, 4 moon, 5 YouTube Music, 6 Spotify, for a radius in whole pixels.
    func icon(_ kind: Int, _ radius: Int) -> Mask? {
        get("i\(kind)/\(radius)") {
            let r = CGFloat(radius), half = (r * 1.15).rounded(.up) + 2, side = Int(half * 2), mark = kind >= 5
            guard radius > 0, let c = mark ? colours(side, side) : grey(side, side) else { return nil }
            // From here y goes down and the icon's middle is the origin.
            c.translateBy(x: half, y: half)
            c.scaleBy(x: r, y: -r)
            let circle = { (x: CGFloat, y: CGFloat, r: CGFloat) in CGRect(x: x - r, y: y - r, width: 2 * r, height: 2 * r) }
            let shape = { (points: [(CGFloat, CGFloat)]) in
                c.addLines(between: points.map { CGPoint(x: $0.0, y: $0.1) })
                c.closePath()
                c.fillPath()
            }
            switch kind {
            case 5:
                c.setFillColor(red: 1, green: 0, blue: 0, alpha: 1)
                c.fillEllipse(in: circle(0, 0, 1))
                c.setStrokeColor(red: 1, green: 1, blue: 1, alpha: 1)
                c.setLineWidth(0.07)
                c.strokeEllipse(in: circle(0, 0, 0.56))
                c.setFillColor(red: 1, green: 1, blue: 1, alpha: 1)
                shape([(-0.2, -0.32), (0.34, 0), (-0.2, 0.32)])
            case 6:
                c.setFillColor(red: 0x1E / 255, green: 0xD7 / 255, blue: 0x60 / 255, alpha: 1)
                c.fillEllipse(in: circle(0, 0, 1))
                c.setStrokeColor(red: 0, green: 0, blue: 0, alpha: 1)
                c.setLineCap(.round)
                let waves: [[CGFloat]] = [[-0.58, -0.27, 0.06, -0.48, 0.6, -0.15, 0.16], [-0.5, 0.06, 0.06, -0.11, 0.49, 0.17, 0.13], [-0.43, 0.36, 0.06, 0.22, 0.39, 0.45, 0.1]]
                for v in waves {
                    c.move(to: CGPoint(x: v[0], y: v[1]))
                    c.addQuadCurve(to: CGPoint(x: v[4], y: v[5]), control: CGPoint(x: v[2], y: v[3]))
                    c.setLineWidth(v[6])
                    c.strokePath()
                }
            case 4:
                c.fillEllipse(in: circle(0, 0, 1))
                c.setFillColor(gray: 0, alpha: 1)
                c.fillEllipse(in: circle(0.41, -0.38, 0.84))
            case 2:
                for x in [-0.75, 0.2] as [CGFloat] {
                    c.addPath(CGPath(roundedRect: CGRect(x: x, y: -1, width: 0.55, height: 2), cornerWidth: 0.12, cornerHeight: 0.12, transform: nil))
                }
                c.fillPath()
            case 1:
                // Moved right a little: a triangle looks off centre otherwise.
                shape([(-0.65, -1), (1.05, 0), (-0.65, 1)])
            default:
                let d: CGFloat = kind == 3 ? 1 : -1
                shape([(-d * 0.85, -0.8), (d * 0.5, 0), (-d * 0.85, 0.8)])
                c.fill(CGRect(x: d * 0.7 - 0.15, y: -0.8, width: 0.3, height: 1.6))
            }
            guard let data = c.data, let t = upload(data, side, side, c.bytesPerRow, coloured: mark) else { return nil }
            return Mask(t, Float(-half), Float(-half), mark)
        }
    }
}
