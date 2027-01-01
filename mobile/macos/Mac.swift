import AVFoundation
import AppKit
import MediaPlayer
import WebKit

// ---- shims for the drawing code shared with iOS ----

typealias UIEdgeInsets = NSEdgeInsets
extension NSEdgeInsets {
    static let zero = NSEdgeInsets(top: 0, left: 0, bottom: 0, right: 0)
}
extension NSRect {
    func inset(by i: NSEdgeInsets) -> NSRect {
        NSRect(x: origin.x + i.left, y: origin.y + i.top,
               width: width - i.left - i.right, height: height - i.top - i.bottom)
    }
}
// ---- a report for when something goes wrong, in Application Support ----

private var lines: [String] = []
private let stamp: DateFormatter = { let f = DateFormatter(); f.dateFormat = "HH:mm:ss"; return f }()
/// Call only from the main thread.
func note(_ s: String) {
    lines.append("\(stamp.string(from: Date())) \(s)")
    if lines.count > 400 { lines.removeFirst(100) }
    if let d = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first {
        try? lines.joined(separator: "\n").write(to: d.appendingPathComponent("report.txt"), atomically: true, encoding: .utf8)
    }
}

@main final class AppDelegate: NSObject, NSApplicationDelegate {
    private var window: NSWindow?

    func applicationDidFinishLaunching(_ n: Notification) {
        note("macOS \(ProcessInfo.processInfo.operatingSystemVersionString)")
        let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1100, height: 720),
                         styleMask: [.titled, .closable, .miniaturizable, .resizable],
                         backing: .buffered, defer: false)
        w.title = "Nightline"
        w.backgroundColor = .black
        w.minSize = NSSize(width: 420, height: 360)
        w.setFrameAutosaveName("Nightline")
        w.contentView = Main()
        w.center()
        w.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        window = w
    }
    func applicationShouldTerminateAfterLastWindowClosed(_ a: NSApplication) -> Bool { true }
    func applicationSupportsSecureRestorableState(_ a: NSApplication) -> Bool { true }
}

final class Main: NSView, CanvasOwner, NSTextFieldDelegate {
    private let engine = Engine(frame: .zero)
    private var canvas: Canvas?
    private var typing: NSTextField?
    /// The start screen was asked for, although there is a song.
    private var home = true
    private var onSong = false, played = false
    /// What the media keys were told: song and state, position, and when.
    private var told: (what: String, at: Double, when: Date)?

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.backgroundColor = NSColor.black.cgColor
        let files = FileManager.default
        if let d = files.urls(for: .applicationSupportDirectory, in: .userDomainMask).first {
            try? files.createDirectory(at: d, withIntermediateDirectories: true)
            nr_start(d.path, measure)
        }
        if !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion { nr_introduce() }
        // The page stays underneath, because a hidden one stops playing.
        addSubview(engine)
        guard let c = Canvas(owner: self) else {
            say("This Mac can't draw Nightline")
            return
        }
        canvas = c
        addSubview(c)
        engine.changed = { [weak self] in self?.look(); self?.canvas?.redraw() }
        buttons()
        engine.open(nr_wanted())
        let t = Timer(timeInterval: 0.5, repeats: true) { [weak self] _ in self?.watch() }
        RunLoop.main.add(t, forMode: .common)
        watch()
    }
    required init?(coder: NSCoder) { fatalError("not used") }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { window?.makeFirstResponder(self) }
    }

    override func layout() {
        super.layout()
        engine.frame = bounds
        let k = window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 1
        nr_edges(0, 0)
        // A wide window has the settings standing beside the songs, as on a computer.
        nr_column(bounds.width >= 700 ? Float(350 * k) : 0)
        canvas?.frame = bounds
        stopTyping()
    }

    override func keyDown(with e: NSEvent) {
        if e.keyCode == 53 { // Escape
            if typing != nil { stopTyping(); return }
            act(Int(nr_back().a))
            engine.pump()
            canvas?.redraw()
        } else {
            super.keyDown(with: e)
        }
    }

    // ---- what goes on ----

    /// Twice a second while Nightline is on screen or plays.
    private func watch() {
        clock()
        engine.pump()
        look()
        keep()
    }

    private func clock() {
        let f = DateFormatter()
        f.setLocalizedDateFormatFromTemplate("j:mm")
        // Without "AM" and "PM", as on the lock screen.
        f.dateFormat = f.dateFormat.contains("H") ? "HH:mm" : "h:mm"
        let time = f.string(from: Date())
        f.dateFormat = "EEE MMM d"
        nr_clock(time, f.string(from: Date()))
    }

    private func look() {
        let now = !home && nr_has_song(), plays = now && nr_playing()
        guard now != onSong || plays != played else { return }
        (onSong, played) = (now, plays)
        nr_access(now ? 3 : 1)
        canvas?.redraw()
    }

    private func showSong() {
        home = false
        look()
        if !onSong {
            home = true
            say("Nothing is playing yet")
        }
        canvas?.redraw()
    }

    func hole(_ top: Float, _ bottom: Float, _ beside: Float) {
        let k = Float(canvas?.scale ?? 1)
        engine.hole(UIEdgeInsets(top: CGFloat(top / k), left: 0, bottom: CGFloat(bottom / k), right: CGFloat(beside / k)))
    }

    func tapped(_ what: Int, _ value: Float) {
        act(what)
        // Leaving the sign-in page by the name at the top ends it.
        if engine.signing, !nr_signing() { engine.cancel() }
        engine.pump()
        look()
    }

    /// The numbers are those of `Tap::code` in player.rs.
    private func act(_ what: Int) {
        switch what {
        case 6, 14:
            // Starting the page takes a moment, which would show in the movement.
            let wait = onSong ? 0 : 0.45
            home = true
            look()
            DispatchQueue.main.asyncAfter(deadline: .now() + wait) { self.engine.open(what == 14 ? Engine.spotify : Engine.youTubeMusic) }
        case 10: home = true; look()
        case 11: engine.back()
        case 12: showSong()
        case 16:
            showSong()
            nr_full(onSong)
        case 17: nr_full(false)
        case 13: type()
        case 15: engine.signIn()
        default: break
        }
    }

    private func say(_ s: String) {
        note(s)
        let l = NSTextField(labelWithString: s)
        l.font = .systemFont(ofSize: 15, weight: .medium)
        l.textColor = .white
        l.alignment = .center
        l.backgroundColor = NSColor(white: 0.16, alpha: 0.96)
        l.wantsLayer = true
        l.layer?.cornerRadius = 20
        let w = l.intrinsicContentSize.width + 40
        l.frame = NSRect(x: (bounds.width - w) / 2, y: bounds.height - 110, width: w, height: 40)
        addSubview(l)
        DispatchQueue.main.asyncAfter(deadline: .now() + 2.3) { l.removeFromSuperview() }
    }

    // ---- typing ----

    /// A real text field lies over the drawn one while typing.
    private func type() {
        guard typing == nil, let k = canvas?.scale else { return }
        let r = nr_field()
        let colour = { (i: Int32) -> NSColor in
            let v = UInt32(bitPattern: nr_look(i))
            return NSColor(red: CGFloat((v >> 16) & 255) / 255, green: CGFloat((v >> 8) & 255) / 255,
                           blue: CGFloat(v & 255) / 255, alpha: CGFloat(v >> 24) / 255)
        }
        let t = NSTextField(frame: NSRect(x: CGFloat(r.a) / k, y: CGFloat(r.b) / k,
                                          width: CGFloat(r.c) / k, height: CGFloat(r.d) / k))
        guard t.frame.width > 1 else { return }
        typing = t
        t.placeholderString = "Search"
        t.textColor = colour(0)
        t.backgroundColor = colour(2)
        t.font = NSFont.systemFont(ofSize: 16)
        t.wantsLayer = true
        t.layer?.cornerRadius = t.frame.height / 2
        t.isBezeled = false
        t.isBordered = false
        t.focusRingType = NSFocusRingType.none
        t.delegate = self
        addSubview(t)
        window?.makeFirstResponder(t)
    }
    func controlTextDidEndEditing(_ obj: Notification) {
        guard let t = obj.object as? NSTextField else { return }
        let s = t.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        let code = (obj.userInfo?["NSTextMovement"] as? Int) ?? 0
        stopTyping()
        if code == NSReturnTextMovement, !s.isEmpty { search(s) }
    }
    private func stopTyping() {
        guard let t = typing else { return }
        typing = nil
        if window?.firstResponder === t { window?.makeFirstResponder(self) }
        t.removeFromSuperview()
    }
    private func search(_ s: String) {
        nr_search(s)
        engine.pump()
        canvas?.redraw()
    }

    // ---- the media keys ----

    private func buttons() {
        let c = MPRemoteCommandCenter.shared()
        let press = { [weak self] (what: Int32) -> MPRemoteCommandHandlerStatus in
            guard nr_has_song() else { return .noActionableNowPlayingItem }
            nr_command(what)
            self?.engine.pump()
            self?.look()
            self?.keep()
            return .success
        }
        c.previousTrackCommand.addTarget { _ in press(1) }
        c.nextTrackCommand.addTarget { _ in press(3) }
        c.playCommand.addTarget { _ in press(4) }
        c.pauseCommand.addTarget { _ in press(5) }
        c.togglePlayPauseCommand.addTarget { _ in press(nr_playing() ? 5 : 4) }
        c.changePlaybackPositionCommand.addTarget { [weak self] e in
            guard let e = e as? MPChangePlaybackPositionCommandEvent, nr_has_song() else { return .commandFailed }
            nr_seek(Float(e.positionTime))
            self?.engine.pump()
            self?.told = nil
            self?.keep()
            return .success
        }
    }

    private func keep() {
        let center = MPNowPlayingInfoCenter.default()
        let n = String(cString: nr_now()).components(separatedBy: "\n")
        guard nr_has_song(), n.count >= 4 else {
            if told != nil { center.nowPlayingInfo = nil; told = nil }
            return
        }
        let plays = nr_playing(), long = Double(n[2]) ?? 0, at = Double(n[3]) ?? 0
        let what = n[0...2].joined(separator: "\n") + "\(plays)"
        if let t = told, t.what == what, abs(t.at + (plays ? Date().timeIntervalSince(t.when) : 0) - at) < 2 { return }
        if told?.what != what { note("\(plays ? "Playing" : "Not playing") \(n[0]), \(Int(at)) of \(Int(long)) s") }
        told = (what, at, Date())
        center.nowPlayingInfo = [
            MPMediaItemPropertyTitle: n[0], MPMediaItemPropertyArtist: n[1],
            MPMediaItemPropertyPlaybackDuration: long,
            MPNowPlayingInfoPropertyElapsedPlaybackTime: at,
            MPNowPlayingInfoPropertyPlaybackRate: plays ? 1.0 : 0.0,
        ]
    }
}
