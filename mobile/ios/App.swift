import AVFoundation
import MediaPlayer
import UIKit

// ---- a report for when something goes wrong, in the Files app ----

private var lines: [String] = []
private let stamp: DateFormatter = { let f = DateFormatter(); f.dateFormat = "HH:mm:ss"; return f }()
/// Call only from the main thread.
func note(_ s: String) {
    let away = UIApplication.shared.applicationState == .background
    lines.append("\(stamp.string(from: Date())) \(away ? "[background] " : "")\(s)")
    if lines.count > 400 { lines.removeFirst(100) }
    if let d = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first {
        try? lines.joined(separator: "\n").write(to: d.appendingPathComponent("report.txt"), atomically: true, encoding: .utf8)
    }
}

@main final class AppDelegate: UIResponder, UIApplicationDelegate {
    func application(_ a: UIApplication, didFinishLaunchingWithOptions o: [UIApplication.LaunchOptionsKey: Any]?) -> Bool {
        note("iOS \(UIDevice.current.systemVersion), \(UIDevice.current.model)")
        return true
    }
    func application(_ a: UIApplication, configurationForConnecting s: UISceneSession, options: UIScene.ConnectionOptions) -> UISceneConfiguration {
        let c = UISceneConfiguration(name: nil, sessionRole: s.role)
        c.delegateClass = SceneDelegate.self
        return c
    }
}

final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private var main: Main? { window?.rootViewController as? Main }

    func scene(_ s: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let s = s as? UIWindowScene else { return }
        let w = UIWindow(windowScene: s)
        w.rootViewController = Main()
        w.backgroundColor = .black
        w.makeKeyAndVisible()
        window = w
    }
    func sceneDidEnterBackground(_ s: UIScene) { main?.left() }
    func sceneWillEnterForeground(_ s: UIScene) { main?.returned() }
}

final class Main: UIViewController, CanvasOwner, UITextFieldDelegate {
    /// Keeps the page and the drawing clear of a phone's cutout when it lies on its side.
    private let stage = UIView()
    private let engine = Engine(frame: .zero)
    private var canvas: Canvas?
    private var typing: UITextField?
    /// The start screen was asked for, although there is a song.
    private var home = true
    private var onSong = false, played = false, away = false, turned = false
    private var timer: Timer?
    private var quiet: AVAudioPlayer?
    /// Someone pressed pause on the lock screen or a headset.
    private var paused = false
    private var pad: Bool { UIDevice.current.userInterfaceIdiom == .pad }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black
        let files = FileManager.default
        if let d = files.urls(for: .applicationSupportDirectory, in: .userDomainMask).first {
            try? files.createDirectory(at: d, withIntermediateDirectories: true)
            nr_start(d.path, measure)
        }
        if !UIAccessibility.isReduceMotionEnabled { nr_introduce() }
        view.addSubview(stage)
        // The page stays underneath, because a hidden one stops playing.
        stage.addSubview(engine)
        guard let c = Canvas(owner: self) else {
            say("This device can't draw Nightline")
            return
        }
        canvas = c
        stage.addSubview(c)
        engine.changed = { [weak self] in self?.look(); self?.canvas?.redraw() }

        let back = UIScreenEdgePanGestureRecognizer(target: self, action: #selector(swiped))
        back.edges = .left
        view.addGestureRecognizer(back)

        UIApplication.shared.isIdleTimerDisabled = true
        UIDevice.current.beginGeneratingDeviceOrientationNotifications()
        do {
            try AVAudioSession.sharedInstance().setCategory(.playback)
            try AVAudioSession.sharedInstance().setActive(true)
        } catch { note("Sound: \(error.localizedDescription)") }
        buttons()
        NotificationCenter.default.addObserver(forName: AVAudioSession.interruptionNotification, object: nil, queue: .main) { n in
            note("iOS interrupted the sound: \(n.userInfo?[AVAudioSessionInterruptionTypeKey] ?? "?")")
        }
        #if TEST
        if let u = ProcessInfo.processInfo.environment["NR_TRIAL"].flatMap(URL.init) { engine.trial(u) }
        #endif
        engine.open(nr_wanted())
        let t = Timer(timeInterval: 0.5, repeats: true) { [weak self] _ in self?.watch() }
        RunLoop.main.add(t, forMode: .common)
        timer = t
        watch()
        #if TEST
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) { self.follow(ProcessInfo.processInfo.environment["NR_TEST"]?.components(separatedBy: ";") ?? []) }
        #endif
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        let s = view.safeAreaInsets, k = view.window?.screen.scale ?? traitCollection.displayScale
        stage.frame = view.bounds.inset(by: UIEdgeInsets(top: 0, left: s.left, bottom: 0, right: s.right))
        engine.frame = stage.bounds
        nr_edges(Float(s.top * k), Float(s.bottom * k))
        // A wide window has the settings standing beside the songs, as on a computer.
        nr_column(pad && stage.bounds.width >= 700 ? Float(350 * k) : 0)
        canvas?.frame = stage.bounds
        canvas?.setNeedsLayout()
        stopTyping()
    }
    override func viewSafeAreaInsetsDidChange() {
        super.viewSafeAreaInsetsDidChange()
        view.setNeedsLayout()
    }

    // The player fills the screen; elsewhere the clock stays.
    override var prefersStatusBarHidden: Bool { onSong }
    override var prefersHomeIndicatorAutoHidden: Bool { onSong }
    override var preferredStatusBarStyle: UIStatusBarStyle { .lightContent }
    override var supportedInterfaceOrientations: UIInterfaceOrientationMask { pad ? .all : turned ? .landscape : .allButUpsideDown }

    /// The full-screen player lies on its side on a phone. An iPad stays as it is held.
    private func turn(_ on: Bool) {
        guard !pad, on != turned else { return }
        turned = on
        setNeedsUpdateOfSupportedInterfaceOrientations()
        let held = UIDevice.current.orientation
        if !on, held.isLandscape { return }
        view.window?.windowScene?.requestGeometryUpdate(.iOS(interfaceOrientations: on ? .landscape : .portrait)) { note("Turning: \($0.localizedDescription)") }
    }

    // ---- what goes on ----

    /// Twice a second while NightRust is on screen or plays.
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
        let first = now != onSong
        (onSong, played) = (now, plays)
        nr_access(now ? 3 : 1)
        if first {
            if !now { turn(false) }
            setNeedsStatusBarAppearanceUpdate()
            setNeedsUpdateOfHomeIndicatorAutoHidden()
        }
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
            if onSong { turn(true) }
        case 17: turn(false)
        case 13: type()
        case 15: engine.signIn()
        default: break
        }
    }

    /// iOS has no back button; a swipe from the left edge does the same.
    @objc private func swiped(_ g: UIScreenEdgePanGestureRecognizer) {
        guard g.state == .ended, g.translation(in: view).x > 50 || g.velocity(in: view).x > 400 else { return }
        if typing != nil { stopTyping(); return }
        act(Int(nr_back().a))
        engine.pump()
        canvas?.redraw()
    }

    private func say(_ s: String) {
        note(s)
        let l = UILabel()
        l.text = s
        l.font = .systemFont(ofSize: 15, weight: .medium)
        l.textColor = .white
        l.textAlignment = .center
        l.backgroundColor = UIColor(white: 0.16, alpha: 0.96)
        l.layer.cornerRadius = 20
        l.clipsToBounds = true
        let w = l.intrinsicContentSize.width + 40
        l.frame = CGRect(x: (view.bounds.width - w) / 2, y: view.bounds.height - view.safeAreaInsets.bottom - 110, width: w, height: 40)
        view.addSubview(l)
        UIView.animate(withDuration: 0.3, delay: 2, options: [], animations: { l.alpha = 0 }) { _ in l.removeFromSuperview() }
    }

    // ---- typing ----

    /// A real text field lies over the drawn one while typing.
    private func type() {
        guard typing == nil, let k = canvas?.scale else { return }
        let r = nr_field()
        let colour = { (i: Int32) -> UIColor in
            let v = UInt32(bitPattern: nr_look(i))
            return UIColor(red: CGFloat((v >> 16) & 255) / 255, green: CGFloat((v >> 8) & 255) / 255, blue: CGFloat(v & 255) / 255, alpha: CGFloat(v >> 24) / 255)
        }
        let t = UITextField(frame: CGRect(x: CGFloat(r.a) / k, y: CGFloat(r.b) / k, width: CGFloat(r.c) / k, height: CGFloat(r.d) / k))
        guard t.frame.width > 1 else { return }
        typing = t
        t.attributedPlaceholder = NSAttributedString(string: "Search", attributes: [.foregroundColor: colour(1)])
        t.textColor = colour(0)
        t.tintColor = colour(0)
        t.backgroundColor = colour(2)
        t.font = .systemFont(ofSize: 16)
        t.layer.cornerRadius = t.frame.height / 2
        for side in [\UITextField.leftView, \UITextField.rightView] { t[keyPath: side] = UIView(frame: CGRect(x: 0, y: 0, width: t.frame.height * 0.4, height: 1)) }
        t.leftViewMode = .always
        t.rightViewMode = .always
        t.returnKeyType = .search
        t.autocorrectionType = .no
        t.keyboardAppearance = .dark
        t.delegate = self
        stage.addSubview(t)
        t.becomeFirstResponder()
    }
    func textFieldShouldReturn(_ t: UITextField) -> Bool {
        let s = (t.text ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        stopTyping()
        if !s.isEmpty { search(s) }
        return true
    }
    func textFieldDidEndEditing(_ t: UITextField) { stopTyping() }
    private func stopTyping() {
        guard let t = typing else { return }
        typing = nil
        t.resignFirstResponder()
        t.removeFromSuperview()
    }
    private func search(_ s: String) {
        nr_search(s)
        engine.pump()
        canvas?.redraw()
    }

    // ---- the lock screen and headsets ----

    private func buttons() {
        let c = MPRemoteCommandCenter.shared()
        let press = { [weak self] (what: Int32) -> MPRemoteCommandHandlerStatus in
            guard nr_has_song() else { return .noActionableNowPlayingItem }
            self?.paused = what == 5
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

    /// What the lock screen was told: song and state, position, and when.
    private var told: (what: String, at: Double, when: Date)?

    private func keep() {
        let center = MPNowPlayingInfoCenter.default()
        let n = String(cString: nr_now()).components(separatedBy: "\n")
        guard nr_has_song(), n.count >= 4 else {
            if told != nil { center.nowPlayingInfo = nil; center.playbackState = .stopped; told = nil }
            return
        }
        let plays = nr_playing(), long = Double(n[2]) ?? 0, at = Double(n[3]) ?? 0
        let what = n[0...2].joined(separator: "\n") + "\(plays)"
        if let t = told, t.what == what, abs(t.at + (plays ? Date().timeIntervalSince(t.when) : 0) - at) < 2 { return }
        if told?.what != what { note("\(plays ? "Playing" : "Not playing") \(n[0]), \(Int(at)) of \(Int(long)) s") }
        told = (what, at, Date())
        center.nowPlayingInfo = [
            MPMediaItemPropertyTitle: n[0], MPMediaItemPropertyArtist: n[1], MPMediaItemPropertyPlaybackDuration: long,
            MPNowPlayingInfoPropertyElapsedPlaybackTime: at, MPNowPlayingInfoPropertyPlaybackRate: plays ? 1.0 : 0.0,
        ]
        center.playbackState = plays ? .playing : .paused
    }

    // ---- in the background ----

    func left() {
        // iOS may have paused the page by now, so what counts is whether it is to play.
        var playing = nr_meant()
        #if TEST
        if ProcessInfo.processInfo.environment["NR_TRIAL"] != nil { playing = true }
        #endif
        (away, paused) = (true, false)
        canvas?.awake = false
        stopTyping()
        note("Left, music was \(playing ? nr_playing() ? "playing" : "held up" : "not playing")")
        guard playing else { return }
        // Between two songs iOS would put an app without sound to sleep.
        silence(true)
        if rest == .invalid { rest = UIApplication.shared.beginBackgroundTask { [weak self] in self?.rested() } }
        for wait in [0.5, 2, 5] {
            DispatchQueue.main.asyncAfter(deadline: .now() + wait) {
                guard self.away, !nr_playing(), nr_meant(), !self.paused else { return }
                note("The music had stopped, asking it to play again")
                nr_command(4)
                self.engine.pump()
            }
        }
    }
    func returned() {
        away = false
        silence(false)
        rested()
        canvas?.awake = true
        note("Opened again, music is \(nr_playing() ? "playing" : "not playing")")
        watch()
    }

    /// Time that iOS gives for finishing up, in which the music gets going again.
    private var rest = UIBackgroundTaskIdentifier.invalid
    private func rested() {
        guard rest != .invalid else { return }
        UIApplication.shared.endBackgroundTask(rest)
        rest = .invalid
    }

    private func silence(_ on: Bool) {
        guard on else { quiet?.stop(); quiet = nil; return }
        let n: UInt32 = 8000 * 2
        var d = Data()
        func put<T: FixedWidthInteger>(_ v: T) { withUnsafeBytes(of: v.littleEndian) { d.append(contentsOf: $0) } }
        d.append(contentsOf: "RIFF".utf8); put(36 + n); d.append(contentsOf: "WAVEfmt ".utf8)
        put(UInt32(16)); put(UInt16(1)); put(UInt16(1)); put(UInt32(8000)); put(UInt32(16000)); put(UInt16(2)); put(UInt16(16))
        d.append(contentsOf: "data".utf8); put(n); d.append(Data(count: Int(n)))
        do {
            quiet = try AVAudioPlayer(data: d)
            quiet?.numberOfLoops = -1
            if quiet?.play() != true { note("The silent sound did not start") }
        } catch { note("Silent sound: \(error.localizedDescription)") }
    }

    #if TEST
    /// Steps such as "wait 3", "tap .5 .2", "search laufey", one after another.
    private func follow(_ steps: [String]) {
        guard let s = steps.first else { return }
        let rest = Array(steps.dropFirst()), w = s.split(separator: " ").map(String.init)
        var wait = 0.2
        switch w.first {
        case "wait": wait = Double(w[1]) ?? 1
        case "tap": canvas?.touch(CGFloat(Double(w[1]) ?? 0), CGFloat(Double(w[2]) ?? 0))
        case "search": search(w.dropFirst().joined(separator: " "))
        case "back": act(Int(nr_back().a)); engine.pump(); canvas?.redraw()
        default: break
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + wait) { self.follow(rest) }
    }
    #endif
}
