import Metal
#if os(iOS)
import CoreMotion
import UIKit
#else
import AppKit
#endif

protocol CanvasOwner: AnyObject {
    func tapped(_ what: Int, _ value: Float)
    /// The page shows between a header and a bar of these heights in pixels, and left of the column.
    func hole(_ top: Float, _ bottom: Float, _ beside: Float)
}

/// One shape, as the shader in Shaders.swift reads it.
private struct Item {
    var box = SIMD4<Float>(), a = SIMD4<Float>(), b = SIMD4<Float>(), uv = SIMD4<Float>(0, 0, 1, 1)
    var c0 = SIMD4<Float>(), c1 = SIMD4<Float>(), clip = SIMD4<Float>(), round = SIMD4<Float>(), kind = SIMD4<Float>()
}

private enum Step {
    case draw(from: Int, count: Int, picture: MTLTexture)
    /// Keep what is drawn so far, for the glass that follows.
    case behind
}

/// Replays the drawing recorded by painter.rs, and passes touches on.
#if os(iOS)
typealias CanvasBase = UIView
#else
typealias CanvasBase = NSView
#endif

final class Canvas: CanvasBase {
    #if os(iOS)
    override class var layerClass: AnyClass { CAMetalLayer.self }
    #else
    override func makeBackingLayer() -> CALayer { CAMetalLayer() }
    #endif
    private var metal: CAMetalLayer { layer as! CAMetalLayer }

    weak var owner: CanvasOwner?
    /// In the background nothing may be drawn.
    var awake = true { didSet { if awake { redraw(); lean(true) } else {
        #if os(iOS)
        link?.isPaused = true
        #else
        stopLink()
        #endif
        lean(false); forget() } } }

    private let device: MTLDevice, queue: MTLCommandQueue
    private let shapes, shrink, soften: MTLRenderPipelineState
    private let blank: MTLTexture
    private let masks: Masks
    private var pictures: [Int32: MTLTexture] = [:]
    private var texts: [String] = [], era: Int32 = 0
    #if os(iOS)
    private var link: CADisplayLink?
    #else
    private var link: Timer?
    #endif
    private var again: DispatchWorkItem?
    private var small: (MTLTexture, MTLTexture)?
    private var lastHole = SIMD3<Float>(repeating: -1)

    private var ops: [Int32] = [], at = 0
    private var items: [Item] = [], steps: [Step] = []
    private var runStart = 0, runPicture: MTLTexture?
    private var clips: [(box: SIMD4<Float>, round: SIMD4<Float>, radius: Float)] = []
    private var glassReady = false, glassShown = false

    init?(owner: CanvasOwner) {
        guard let d = MTLCreateSystemDefaultDevice(), let q = d.makeCommandQueue() else { return nil }
        do {
            let lib = try d.makeLibrary(source: shaders, options: nil)
            func pipeline(_ v: String, _ f: String, blend: Bool) throws -> MTLRenderPipelineState {
                let p = MTLRenderPipelineDescriptor()
                p.vertexFunction = lib.makeFunction(name: v)
                p.fragmentFunction = lib.makeFunction(name: f)
                let c = p.colorAttachments[0]!
                c.pixelFormat = .bgra8Unorm
                if blend {
                    c.isBlendingEnabled = true
                    c.sourceRGBBlendFactor = .one
                    c.sourceAlphaBlendFactor = .one
                    c.destinationRGBBlendFactor = .oneMinusSourceAlpha
                    c.destinationAlphaBlendFactor = .oneMinusSourceAlpha
                }
                return try d.makeRenderPipelineState(descriptor: p)
            }
            shapes = try pipeline("corner", "colour", blend: true)
            shrink = try pipeline("whole", "shrink", blend: false)
            soften = try pipeline("whole", "soften", blend: false)
        } catch {
            note("Drawing can't start: \(error)")
            return nil
        }
        guard let one = d.makeTexture(descriptor: .texture2DDescriptor(pixelFormat: .bgra8Unorm, width: 1, height: 1, mipmapped: false)) else { return nil }
        (device, queue, blank, masks) = (d, q, one, Masks(d))
        super.init(frame: .zero)
        self.owner = owner
        metal.device = d
        metal.pixelFormat = .bgra8Unorm
        #if os(iOS)
        metal.colorspace = CGColorSpace(name: CGColorSpace.sRGB)
        #endif
        // The glass looks at what is already drawn.
        metal.framebufferOnly = false
        #if os(iOS)
        backgroundColor = .clear
        isOpaque = false
        isMultipleTouchEnabled = false
        let l = CADisplayLink(target: self, selector: #selector(tick))
        l.preferredFramesPerSecond = 60
        l.add(to: .main, forMode: .common)
        link = l
        #else
        wantsLayer = true
        #endif
    }
    required init?(coder: NSCoder) { fatalError("not used") }

    #if os(iOS)
    var scale: CGFloat { window?.screen.scale ?? traitCollection.displayScale }
    override func layoutSubviews() {
        super.layoutSubviews()
        contentScaleFactor = scale
        metal.contentsScale = scale
        let size = CGSize(width: (bounds.width * scale).rounded(), height: (bounds.height * scale).rounded())
        if size != metal.drawableSize, size.width > 0, size.height > 0 {
            metal.drawableSize = size
            small = nil
        }
        redraw()
    }
    #else
    var scale: CGFloat { window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 1 }
    override func layout() {
        super.layout()
        let size = CGSize(width: (bounds.width * scale).rounded(), height: (bounds.height * scale).rounded())
        if size != metal.drawableSize, size.width > 0, size.height > 0 {
            metal.drawableSize = size
            small = nil
        }
        redraw()
    }
    #endif

    func redraw() {
        guard awake else { return }
        #if os(iOS)
        link?.isPaused = false
        #else
        if link == nil {
            let t = Timer(timeInterval: 1 / 60, repeats: true) { [weak self] _ in self?.tick() }
            RunLoop.main.add(t, forMode: .common)
            link = t
        }
        #endif
    }

    /// Lets go of everything that can be made again, for when nobody is looking.
    private func forget() {
        masks.forget()
        pictures = [:]
        small = nil
    }

    @objc private func tick() {
        again?.cancel()
        again = nil
        if draw() { return }
        // At rest only new lyrics or covers can change the picture.
        #if os(iOS)
        link?.isPaused = true
        #else
        stopLink()
        #endif
        let w = DispatchWorkItem { [weak self] in self?.redraw() }
        again = w
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.25, execute: w)
    }
    #if os(macOS)
    private func stopLink() { link?.invalidate(); link = nil }
    #endif

    // ---- reading the drawing ----

    private func int() -> Int32 { defer { at += 1 }; return ops[at] }
    private func f() -> Float { Float(bitPattern: UInt32(bitPattern: int())) }
    /// Left, top, right, bottom.
    private func area() -> SIMD4<Float> { let x = f(), y = f(), w = f(), h = f(); return SIMD4(x, y, x + w, y + h) }
    private func straight(_ v: Int32) -> SIMD4<Float> {
        let u = UInt32(bitPattern: v)
        return SIMD4(Float((u >> 16) & 255), Float((u >> 8) & 255), Float(u & 255), Float(u >> 24)) / 255
    }
    private func colour(_ v: Int32) -> SIMD4<Float> {
        let c = straight(v)
        return SIMD4(c.x * c.w, c.y * c.w, c.z * c.w, c.w)
    }
    private func radius(_ r: Float, _ q: SIMD4<Float>) -> Float { max(0, min(r, min(q.z - q.x, q.w - q.y) / 2)) }

    private func add(_ kind: Float, _ box: SIMD4<Float>, _ a: SIMD4<Float>, _ b: SIMD4<Float> = .zero, _ c0: SIMD4<Float> = .zero, _ c1: SIMD4<Float>? = nil,
                     uv: SIMD4<Float> = SIMD4(0, 0, 1, 1), picture: MTLTexture? = nil, soft: Bool = true) {
        let clip = clips.last!
        let grown = soft ? box + SIMD4(-1, -1, 1, 1) : box
        guard clip.box.x < clip.box.z, clip.box.y < clip.box.w, grown.x < clip.box.z, grown.z > clip.box.x, grown.y < clip.box.w, grown.w > clip.box.y else { return }
        if let picture, picture !== runPicture {
            // Shapes before it need no picture, so they can share it.
            if runPicture != nil { flush() }
            runPicture = picture
        }
        items.append(Item(box: grown, a: a, b: b, uv: uv, c0: c0, c1: c1 ?? c0, clip: clip.box, round: clip.round, kind: SIMD4(kind, clip.radius, 0, 0)))
    }
    private func flush() {
        if items.count > runStart { steps.append(.draw(from: runStart, count: items.count - runStart, picture: runPicture ?? blank)) }
        runStart = items.count
        runPicture = nil
    }

    private func place(_ m: Mask, _ x: Float, _ y: Float, _ k: Float, _ c: Int32) {
        let r = SIMD4(x, y, x + Float(m.picture.width) * k, y + Float(m.picture.height) * k)
        if m.coloured {
            add(8, r, r, SIMD4(0, straight(c).w, 0, 0), picture: m.picture, soft: false)
        } else {
            add(6, r, r, .zero, colour(c), picture: m.picture, soft: false)
        }
    }

    private func picture(_ id: Int32) -> MTLTexture? {
        if let t = pictures[id] { return t }
        var across: Int32 = 0, count = 0
        let px = nr_picture(id, &across, &count)
        guard across > 0, count >= Int(across) else { return nil }
        let w = Int(across), h = count / w
        let d = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: w, height: h, mipmapped: w > 1 && h > 1)
        guard let t = device.makeTexture(descriptor: d) else { return nil }
        t.replace(region: MTLRegionMake2D(0, 0, w, h), mipmapLevel: 0, withBytes: px, bytesPerRow: w * 4)
        if t.mipmapLevelCount > 1, let b = queue.makeCommandBuffer(), let e = b.makeBlitCommandEncoder() {
            e.generateMipmaps(for: t)
            e.endEncoding()
            b.commit()
        }
        pictures[id] = t
        return t
    }
    /// The middle of the picture, in the shape of `r`.
    private func crop(_ t: MTLTexture, _ r: SIMD4<Float>) -> SIMD4<Float> {
        let w = Float(t.width), h = Float(t.height), k = max((r.z - r.x) / w, (r.w - r.y) / h)
        guard k > 0 else { return SIMD4(0, 0, 1, 1) }
        let x = min(1, (r.z - r.x) / k / w) / 2, y = min(1, (r.w - r.y) / k / h) / 2
        return SIMD4(0.5 - x, 0.5 - y, 0.5 + x, 0.5 + y)
    }

    private func shine(_ r: SIMD4<Float>, _ corner: Float, _ fade: Float, bead: Bool) {
        glassShown = true
        add(11, r, r, SIMD4(radius(corner, r), 0, fade, bead ? 1 : 0))
    }

    private func replay(_ size: SIMD2<Float>, _ dp: Float) -> Set<Int32> {
        var used = Set<Int32>()
        items.removeAll(keepingCapacity: true)
        steps.removeAll(keepingCapacity: true)
        (runStart, runPicture, glassReady, glassShown) = (0, nil, false, false)
        clips = [(SIMD4(0, 0, size.x, size.y), .zero, -1)]
        at = 3
        while at < ops.count {
            let op = int()
            switch op {
            case 1:
                let s = texts[Int(int())], icon = int() != 0, px = Int(int()), level = Int(int()), c = int()
                let x = f(), y = f(), k = f()
                if let m = masks.glyph(s, icon: icon, px: px, level: level) { place(m, x + m.x * k, y + m.y * k, k, c) }
            case 2:
                let r = area(), corner = f()
                add(0, r, r, SIMD4(radius(corner, r), 0, 0, 0), colour(int()))
            case 3:
                let a = SIMD4(f(), f(), f(), f()), half = f() / 2
                add(1, SIMD4(min(a.x, a.z) - half, min(a.y, a.w) - half, max(a.x, a.z) + half, max(a.y, a.w) + half), a, SIMD4(half, 0, 0, 0), colour(int()))
            case 4:
                let s = texts[Int(int())], face = Int(int()), c = int(), x = f(), y = f(), size = f()
                let px = max(1, (size * 2).rounded() / 2), k = size / px
                if !s.isEmpty, let m = masks.text(s, face, px, c) {
                    // Letters are sharpest on whole pixels.
                    place(m, (x + m.x * k).rounded(), (y + m.y * k).rounded(), k, c)
                }
            case 5:
                let id = int(), dissolve = int(), r = area(), a = f()
                used.insert(id)
                if let t = picture(id) { add(7, r, r, SIMD4(0, a, Float(dissolve), 0), uv: crop(t, r), picture: t) }
            case 6:
                let r = area(), from = colour(int()), to = colour(int())
                add(0, r, r, .zero, from, to)
            case 7:
                let kind = Int(int()), c = int(), x = f(), y = f(), r = f()
                let whole = max(1, Int(r.rounded(.up)))
                if let m = masks.icon(kind, whole) {
                    let k = r / Float(whole)
                    place(m, x + m.x * k, y + m.y * k, k, m.coloured ? -1 : c)
                }
            case 8:
                let r = area(), now = clips.last!
                clips.append((SIMD4(max(now.box.x, r.x.rounded()), max(now.box.y, r.y.rounded()), min(now.box.z, r.z.rounded()), min(now.box.w, r.w.rounded())), now.round, now.radius))
            case 9:
                if clips.count > 1 { clips.removeLast() }
            case 10:
                let id = int(), r = area(), corner = f(), a = f()
                used.insert(id)
                if let t = picture(id) { add(7, r, r, SIMD4(radius(corner, r), a, 0, 0), uv: crop(t, r), picture: t) }
            case 11:
                let x = f(), y = f(), r = f(), half = f() / 2, far = r + half
                add(2, SIMD4(x - far, y - far, x + far, y + far), SIMD4(x, y, r, half), .zero, colour(int()))
            case 12: glow()
            case 13:
                let r = area(), corner = f(), tint = int(), a = f()
                let q = SIMD4(r.x.rounded(), r.y.rounded(), r.z.rounded(), r.w.rounded())
                guard a > 0, q.z - q.x >= 2, q.w - q.y >= 2 else { break }
                let round = radius(corner, q)
                if glassReady, let blurred = small?.0 {
                    let depth = max(1, min(16 * dp, min(q.z - q.x, q.w - q.y) / 2))
                    add(10, q, q, SIMD4(round, depth, a, 0), straight(tint), picture: blurred)
                } else {
                    // Without blur, whatever is below must not disturb the text on the pane.
                    var c = straight(tint)
                    let k = max(235 / 255, c.w) * a
                    c = SIMD4(c.x * k, c.y * k, c.z * k, k)
                    add(0, q, q, SIMD4(round, 0, 0, 0), c)
                }
                shine(q, round, a, bead: false)
            case 14:
                flush()
                if quarter(size) { steps.append(.behind); glassReady = true }
            case 15:
                let r = area(), corner = f(), a = f()
                if a > 0, r.z - r.x >= 2, r.w - r.y >= 2 { shine(r, corner, a, bead: true) }
            case 16:
                let r = area(), corner = f(), x = f(), y = f(), spread = f()
                add(3, r, r, SIMD4(radius(corner, r), x, y, spread), colour(int()))
            case 17:
                let x = f(), y = f(), r = f(), n1 = f(), d1 = f(), n2 = f(), d2 = f(), turn = f()
                let far = r * (1 + abs(d1) + abs(d2))
                add(4, SIMD4(x - far, y - far, x + far, y + far), SIMD4(x, y, r, turn), SIMD4(n1, d1, n2, d2), colour(int()))
            case 18:
                let x0 = f(), x1 = f(), y = f(), high = f(), long = f(), phase = f(), half = f() / 2, far = abs(high) + half
                add(5, SIMD4(x0 - half, y - far, x1 + half, y + far), SIMD4(x0, x1, y, high), SIMD4(max(long, 0.001), phase, half, 0), colour(int()))
            case 19:
                let r = area(), corner = f(), now = clips.last!
                clips.append((SIMD4(max(now.box.x, r.x), max(now.box.y, r.y), min(now.box.z, r.z), min(now.box.w, r.w)), r, radius(corner, r)))
            case 20:
                let r = area(), corner = f(), across = Int(int()), down = Int(int())
                let d = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: across, height: down, mipmapped: false)
                if let t = device.makeTexture(descriptor: d) {
                    ops.withUnsafeBufferPointer { t.replace(region: MTLRegionMake2D(0, 0, across, down), mipmapLevel: 0, withBytes: $0.baseAddress! + at, bytesPerRow: across * 4) }
                    add(7, r, r, SIMD4(radius(corner, r), 1, 0, 0), picture: t)
                }
                at += across * down
            default:
                note("Unknown drawing \(op)")
                at = ops.count
            }
        }
        flush()
        return used
    }

    /// Light along one edge of the screen: its colours run along the edge, and it fades inwards.
    private func glow() {
        let edge = int(), r = area(), core = f(), n = Int(int())
        let c = (0..<n).map { _ in colour(int()) }
        guard n > 0 else { return }
        let level = edge == 0 || edge == 2
        let from = level ? r.x : r.y, to = level ? r.z : r.w
        let parts = max(1, n - 1)
        for i in 0..<parts {
            let p = from + (to - from) * Float(i) / Float(parts), q = from + (to - from) * Float(i + 1) / Float(parts)
            let box = level ? SIMD4(p, r.y, q, r.w) : SIMD4(r.x, p, r.z, q)
            add(9, box, r, SIMD4(core, Float(edge), p, q), c[i], c[min(i + 1, n - 1)], soft: false)
        }
    }

    // ---- drawing ----

    /// Two pictures for the blur, a quarter as wide and high.
    private func quarter(_ size: SIMD2<Float>) -> Bool {
        if small != nil { return true }
        let d = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: max(1, Int(size.x) / 4), height: max(1, Int(size.y) / 4), mipmapped: false)
        d.usage = [.renderTarget, .shaderRead]
        d.storageMode = .private
        guard let a = device.makeTexture(descriptor: d), let b = device.makeTexture(descriptor: d) else { return false }
        small = (a, b)
        return true
    }

    private func pass(_ to: MTLTexture, _ load: MTLLoadAction) -> MTLRenderPassDescriptor {
        let p = MTLRenderPassDescriptor()
        p.colorAttachments[0].texture = to
        p.colorAttachments[0].loadAction = load
        p.colorAttachments[0].storeAction = .store
        p.colorAttachments[0].clearColor = MTLClearColorMake(0, 0, 0, 0)
        return p
    }

    private func blur(_ b: MTLCommandBuffer, _ from: MTLTexture, _ dp: Float) {
        guard let (one, two) = small else { return }
        let sigma = max(0.8, (0.57735 * 9 * dp + 0.5) / 4)
        let way = [SIMD4<Float>(), SIMD4(1 / Float(one.width), 0, sigma, 0), SIMD4(0, 1 / Float(one.height), sigma, 0)]
        for (i, (from, to)) in [(from, one), (one, two), (two, one)].enumerated() {
            guard let e = b.makeRenderCommandEncoder(descriptor: pass(to, .dontCare)) else { return }
            e.setRenderPipelineState(i == 0 ? shrink : soften)
            e.setFragmentTexture(from, index: 0)
            var w = way[i]
            e.setFragmentBytes(&w, length: 16, index: 0)
            e.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
            e.endEncoding()
        }
    }

    /// Draws once, and says whether something is moving.
    private func draw() -> Bool {
        let size = SIMD2(Float(metal.drawableSize.width), Float(metal.drawableSize.height)), dp = Float(scale)
        guard awake, size.x > 1, size.y > 1 else { return false }
        var count = 0
        let p = nr_frame(size.x, size.y, &count)
        // The next picture that is asked for overwrites the list.
        ops = Array(UnsafeBufferPointer(start: p, count: count))
        let moving = ops[0] != 0
        let h = nr_hole(), hole = SIMD3(h.a.rounded(), h.b.rounded(), nr_beside().rounded())
        if hole != lastHole {
            lastHole = hole
            DispatchQueue.main.async { [weak self] in self?.owner?.hole(hole.x, hole.y, hole.z) }
        }
        if ops[1] != era { era = ops[1]; texts = [] }
        while texts.count < Int(ops[2]) { texts.append(String(cString: nr_text(Int32(texts.count)))) }
        masks.begin()
        let used = replay(size, dp)
        pictures = pictures.filter { used.contains($0.key) }

        guard let screen = metal.nextDrawable(), let b = queue.makeCommandBuffer() else { return true }
        let turn = Double(-120 + 110 * leanX + 50 * leanY) * .pi / 180
        var frame = (SIMD4(size.x, size.y, dp, 0), SIMD4(Float(cos(turn)), Float(sin(turn)), leanX, leanY))
        let stride = MemoryLayout<Item>.stride
        let data = items.isEmpty ? nil : device.makeBuffer(bytes: items, length: items.count * stride)
        var e = b.makeRenderCommandEncoder(descriptor: pass(screen.texture, .clear))
        for s in steps {
            switch s {
            case .behind:
                e?.endEncoding()
                blur(b, screen.texture, dp)
                e = b.makeRenderCommandEncoder(descriptor: pass(screen.texture, .load))
            case let .draw(from, count, picture):
                guard let data, let e else { break }
                e.setRenderPipelineState(shapes)
                e.setVertexBuffer(data, offset: from * stride, index: 0)
                e.setFragmentBuffer(data, offset: from * stride, index: 0)
                e.setVertexBytes(&frame, length: 32, index: 1)
                e.setFragmentBytes(&frame, length: 32, index: 1)
                e.setFragmentTexture(picture, index: 0)
                e.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: count)
            }
        }
        e?.endEncoding()
        b.present(screen)
        b.commit()
        return moving
    }

    // ---- the lean of the device, for the reflections ----

    #if os(iOS)
    private let motion = CMMotionManager()
    #endif
    private var leanX: Float = 0, leanY: Float = 0, drawnX: Float = 0, drawnY: Float = 0, leaning = false

    #if os(iOS)
    override func didMoveToWindow() {
        super.didMoveToWindow()
        lean(window != nil && awake)
    }

    private func lean(_ on: Bool) {
        motion.stopDeviceMotionUpdates()
        // Those who turned animations off get still reflections.
        guard on, motion.isDeviceMotionAvailable, !UIAccessibility.isReduceMotionEnabled else { return }
        leaning = false
        motion.deviceMotionUpdateInterval = 1 / 50
        motion.startDeviceMotionUpdates(to: .main) { [weak self] m, _ in
            guard let self, let g = m?.gravity else { return }
            var x = Float(-g.x), y = Float(-g.y)
            // The sensor doesn't turn with the screen.
            switch self.window?.windowScene?.interfaceOrientation {
            case .landscapeRight: (x, y) = (-y, x)
            case .landscapeLeft: (x, y) = (y, -x)
            case .portraitUpsideDown: (x, y) = (-x, -y)
            default: break
            }
            // 0 is held upright and leaning back a little.
            x = max(-1, min(1, x))
            y = max(-1, min(1, y)) - 0.6
            let k: Float = self.leaning ? 0.22 : 1
            self.leaning = true
            self.leanX += (x - self.leanX) * k
            self.leanY += (y - self.leanY) * k
            // A hand is never still; less than this can't be seen.
            if hypot(self.leanX - self.drawnX, self.leanY - self.drawnY) < 0.006 { return }
            (self.drawnX, self.drawnY) = (self.leanX, self.leanY)
            if self.glassShown { self.redraw() }
        }
    }
    #else
    override func viewDidMoveToWindow() { super.viewDidMoveToWindow() }
    private func lean(_ on: Bool) {}
    #endif

    // ---- touches ----

    private var down = CGPoint.zero, moved = false, dragged = false, stopped = false, held = false
    private var trail: [(CGPoint, TimeInterval)] = []
    private var hold: DispatchWorkItem?

    private func pixels(_ p: CGPoint) -> (Float, Float) { (Float(p.x * scale), Float(p.y * scale)) }

    #if os(iOS)
    /// The page lies below this view and gets the touches this one refuses.
    override func point(inside p: CGPoint, with event: UIEvent?) -> Bool {
        let (x, y) = pixels(p)
        return bounds.contains(p) && !nr_through(x, y)
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let t = touches.first else { return }
        begin(t.location(in: self), t.timestamp)
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let t = touches.first, !held else { return }
        move(t.location(in: self), t.timestamp)
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let t = touches.first else { return }
        end(t.location(in: self), t.timestamp)
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) { cancel() }
    #else
    override var isFlipped: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    /// The page lies below this view and gets the clicks this one refuses.
    override func hitTest(_ p: NSPoint) -> NSView? {
        let (x, y) = pixels(p)
        return bounds.contains(p) && !nr_through(x, y) ? self : nil
    }
    override func mouseDown(with e: NSEvent) { begin(convert(e.locationInWindow, from: nil), e.timestamp) }
    override func mouseDragged(with e: NSEvent) { guard !held else { return }; move(convert(e.locationInWindow, from: nil), e.timestamp) }
    override func mouseUp(with e: NSEvent) { end(convert(e.locationInWindow, from: nil), e.timestamp) }
    #endif

    private func far(_ p: CGPoint) -> CGFloat { hypot(p.x - down.x, p.y - down.y) }
    private func follow(_ p: CGPoint, _ time: TimeInterval) {
        trail.append((p, time))
        trail.removeAll { time - $0.1 > 0.1 }
        if !moved { moved = far(p) > 8 }
        if moved {
            hold?.cancel()
            let (x, y) = pixels(p)
            if nr_drag(x, y) { dragged = true }
        }
    }

    private func begin(_ p: CGPoint, _ time: TimeInterval) {
        down = p
        (moved, dragged, held) = (false, false, false)
        trail = [(down, time)]
        let (x, y) = pixels(down)
        stopped = nr_press(x, y)
        hold?.cancel()
        if !stopped {
            let w = DispatchWorkItem { [weak self] in self?.rested() }
            hold = w
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.4, execute: w)
        }
        redraw()
    }

    private func move(_ p: CGPoint, _ time: TimeInterval) {
        follow(p, time)
        redraw()
    }

    private func end(_ p: CGPoint, _ time: TimeInterval) {
        hold?.cancel()
        // This finger opened a menu and chooses nothing in it.
        if held { return }
        follow(p, time)
        var vx: Float = 0, vy: Float = 0
        if dragged, let a = trail.first, time - a.1 > 0.005 {
            let k = scale / CGFloat(time - a.1)
            (vx, vy) = (Float((p.x - a.0.x) * k), Float((p.y - a.0.y) * k))
        }
        let then = nr_release(vx, vy)
        if dragged {
            owner?.tapped(Int(then.a), then.b)
        } else if !stopped, far(p) < 24 {
            let (x, y) = pixels(p), r = nr_tap(x, y)
            owner?.tapped(Int(r.a), r.b)
        }
        redraw()
    }

    private func cancel() {
        hold?.cancel()
        if !held { _ = nr_release(.nan, .nan) }
        redraw()
    }

    /// The finger stayed in one place: on a song that opens its menu.
    private func rested() {
        let (x, y) = pixels(down)
        guard !moved, nr_hold(x, y) else { return }
        held = true
        _ = nr_release(.nan, .nan)
        #if os(iOS)
        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        #endif
        redraw()
    }

    #if TEST
    /// A touch at a part of the width and height.
    func touch(_ x: CGFloat, _ y: CGFloat) {
        let (px, py) = pixels(CGPoint(x: bounds.width * x, y: bounds.height * y))
        _ = nr_press(px, py)
        _ = nr_release(0, 0)
        let r = nr_tap(px, py)
        note("Touch at \(x), \(y): \(Int(r.a))")
        owner?.tapped(Int(r.a), r.b)
        redraw()
    }
    #endif
}
