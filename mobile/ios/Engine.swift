#if os(iOS)
import UIKit
typealias EngineBase = UIView
#else
import AppKit
typealias EngineBase = NSView
#endif
import WebKit

/// The hidden page that plays the music. It is seen only while signing in.
final class Engine: EngineBase, WKNavigationDelegate, WKUIDelegate, WKScriptMessageHandler {
    static let none: Int32 = -1, youTubeMusic: Int32 = 0, spotify: Int32 = 1

    private static let page = URL(string: "https://music.youtube.com/nightrust")!
    private static let spotifyPage = URL(string: "https://open.spotify.com/")!
    private static let signInPage = URL(string: "https://accounts.google.com/ServiceLogin?ltmpl=music&service=youtube&uilel=3&passive=true&continue=https%3A%2F%2Fwww.youtube.com%2Fsignin%3Faction_handle_signin%3Dtrue%26app%3Ddesktop%26hl%3Den%26next%3Dhttps%253A%252F%252Fmusic.youtube.com%252F")!
    private static let spotifySignInPage = URL(string: "https://accounts.spotify.com/login?continue=https%3A%2F%2Fopen.spotify.com%2F")!
    private static let safari = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.5 Mobile/15E148 Safari/604.1"

    /// The pages speak through `NightRustHost`, as on Android.
    private static let bridge = "window.NightRustHost = {say: (k, j) => webkit.messageHandlers.nightrust.postMessage([k, j])};"
    /// Pages that see themselves hidden pause their music.
    private static let awake = """
    for (const [k, v] of [['hidden', false], ['webkitHidden', false], ['visibilityState', 'visible'], ['webkitVisibilityState', 'visible']])
      try { Object.defineProperty(document, k, {get: () => v}); } catch {}
    for (const n of ['visibilitychange', 'webkitvisibilitychange']) for (const o of [window, document]) o.addEventListener(n, e => e.stopImmediatePropagation(), true);
    """
    /// iOS pauses every video when its app leaves the screen, but lets it play on when asked again. That has to
    /// happen at once and inside the frame with the video, before iOS puts the page to sleep. Only a pause that
    /// no script asked for, at the moment of leaving, is undone: a call or another app's music may still pause ours.
    private static let onward = """
    (() => {
      const media = HTMLMediaElement.prototype, {play, pause} = media;
      const hidden = Object.getOwnPropertyDescriptor(Document.prototype, 'hidden')?.get;
      if (!hidden) return;
      const known = new Map();
      let left = -1e9, tries = 0;
      const again = m => {
        const k = known.get(m), now = performance.now();
        if (!k?.meant || !m.paused || m.ended || !hidden.call(document) || now - left > 5000 || k.stopped < left - 2000 || tries >= 6) return;
        tries++;
        play.call(m).catch(() => {});
      };
      const know = m => {
        if (!known.has(m)) {
          known.set(m, {meant: true, stopped: 0});
          m.addEventListener('pause', () => { known.get(m).stopped = performance.now(); again(m); });
        }
        known.get(m).meant = true;
      };
      media.play = function () { know(this); return play.apply(this, arguments); };
      media.pause = function () { if (known.has(this)) known.get(this).meant = false; return pause.apply(this, arguments); };
      document.addEventListener('playing', e => { if (e.target instanceof HTMLMediaElement) know(e.target); }, true);
      window.addEventListener('visibilitychange', () => {
        if (!hidden.call(document)) return;
        [left, tries] = [performance.now(), 0];
        const all = () => known.forEach((_, m) => again(m));
        all();
        for (const t of [200, 1000, 2500]) setTimeout(all, t);
      }, true);
    })();
    """

    #if TEST
    private let trying = ProcessInfo.processInfo.environment["NR_TRIAL"] != nil
    #else
    private let trying = false
    #endif
    /// The page said something, or came or went.
    var changed: () -> Void = {}
    private(set) var signing = false
    /// Only our own scripts know it, so no other page can speak for them.
    private let key = UUID().uuidString
    private var web: WKWebView?
    private var service = Engine.none
    private var cleaned = false, crashes = 0, crashed = Date.distantPast
    private var hole = UIEdgeInsets.zero

    override init(frame: CGRect) {
        super.init(frame: frame)
        #if os(iOS)
        backgroundColor = .black
        #else
        wantsLayer = true
        layer?.backgroundColor = NSColor.black.cgColor
        #endif
    }
    required init?(coder: NSCoder) { fatalError("not used") }

    /// WebKit keeps its handler, which would keep this view.
    private final class Ear: NSObject, WKScriptMessageHandler {
        weak var to: Engine?
        func userContentController(_ c: WKUserContentController, didReceive m: WKScriptMessage) { to?.userContentController(c, didReceive: m) }
    }

    private func make() -> WKWebView {
        let c = WKWebViewConfiguration()
        #if os(iOS)
        c.allowsInlineMediaPlayback = true
        #endif
        c.mediaTypesRequiringUserActionForPlayback = []
        c.allowsAirPlayForMediaPlayback = true
        // Before `awake`, which keeps the news of leaving from everyone after it.
        var first = Self.onward
        #if TEST
        if ProcessInfo.processInfo.environment["NR_OLD"] != nil { first = "" }
        #endif
        c.userContentController.addUserScript(WKUserScript(source: first, injectionTime: .atDocumentStart, forMainFrameOnly: false))
        c.userContentController.addUserScript(WKUserScript(source: Self.awake, injectionTime: .atDocumentStart, forMainFrameOnly: false))
        c.userContentController.addUserScript(WKUserScript(source: Self.bridge, injectionTime: .atDocumentStart, forMainFrameOnly: true))
        let ear = Ear()
        ear.to = self
        c.userContentController.add(ear, name: "nightrust")
        let w = WKWebView(frame: bounds, configuration: c)
        w.customUserAgent = Self.safari
        w.navigationDelegate = self
        w.uiDelegate = self
        #if os(iOS)
        w.isOpaque = false
        #endif
        #if os(iOS)
        w.backgroundColor = .black
        w.scrollView.backgroundColor = .black
        #else
        w.wantsLayer = true
        w.layer?.backgroundColor = NSColor.black.cgColor
        #endif
        #if TEST
        if #available(iOS 16.4, *) { w.isInspectable = true }
        #endif
        return w
    }

    func open(_ wanted: Int32) {
        if wanted == Self.none || wanted == service && web != nil { return }
        (service, crashes, cleaned) = (wanted, 0, false)
        note("Opening \(wanted == Self.spotify ? "Spotify" : "YouTube Music")")
        load()
    }

    #if TEST
    /// A page of our own in place of a service, to try the sound without one.
    func trial(_ u: URL) {
        let w = make()
        web = w
        addSubview(w)
        needLayout()
        w.load(URLRequest(url: u))
    }
    #endif

    private func load() {
        let w = web ?? make()
        if web == nil {
            web = w
            addSubview(w)
            needLayout()
        }
        signing = false
        nr_set_signing(false)
        nr_stopped()
        if service == Self.spotify {
            w.load(URLRequest(url: Self.spotifyPage))
        } else {
            // Our page has the address of YouTube Music, because its player works only there.
            w.loadSimulatedRequest(URLRequest(url: Self.page), responseHTML: String(cString: nr_page(key)))
        }
    }

    /// Hands on what the Rust side wants to tell the page.
    func pump() {
        guard let web, !signing else { return }
        let js = String(cString: nr_script())
        if js == "reload" { load() } else if !js.isEmpty { web.evaluateJavaScript(js + ";0") { _, e in if let e { note("The page did not answer: \(e.localizedDescription)") } } }
    }

    func userContentController(_ c: WKUserContentController, didReceive m: WKScriptMessage) {
        #if TEST
        if let b = m.body as? [String], b.count == 2, b[0] == "trial" { note("Trial: \(b[1])"); return }
        #endif
        guard m.webView === web, !signing, m.frameInfo.isMainFrame, let b = m.body as? [String], b.count == 2, b[0] == key else { return }
        #if TEST
        if !b[1].contains("\"type\":\"state\"") { note("Page: \(b[1].prefix(160))") }
        #endif
        if b[1].contains("\"type\":\"error\"") || b[1].contains("\"type\":\"failed\"") { note("Page: \(b[1].prefix(300))") }
        nr_heard(b[1])
        pump()
        changed()
    }

    private func script(_ w: WKWebView) {
        if !signing, service == Self.spotify, w === web, w.url?.host == "open.spotify.com" {
            w.evaluateJavaScript(String(cString: nr_spotify(key)) + "\n;0") { _, e in if let e { note("Spotify's page refused the script: \(e.localizedDescription)") } }
        }
    }

    /// The site's service worker can answer in place of our page; then it is removed, once.
    private func check(_ w: WKWebView) {
        w.evaluateJavaScript("!!window.__nr") { [weak self] found, _ in
            guard let self, found as? Bool != true, !self.cleaned, w === self.web, !self.signing else { return }
            self.cleaned = true
            note("The player page is missing, trying once more")
            w.evaluateJavaScript("navigator.serviceWorker&&navigator.serviceWorker.getRegistrations().then(a=>a.forEach(r=>r.unregister()));0")
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { if w === self.web, !self.signing { self.load() } }
        }
    }

    // ---- signing in ----

    private func home(_ u: URL) -> Bool {
        if service == Self.spotify { return u.host == "open.spotify.com" }
        return u.host == "music.youtube.com" || u.host == "www.youtube.com" && ["", "/"].contains(u.path)
    }

    func signIn() {
        guard let web else { return }
        note("Signing in")
        signing = true
        nr_set_signing(true)
        web.load(URLRequest(url: service == Self.spotify ? Self.spotifySignInPage : Self.signInPage))
        changed()
    }
    private func signedIn() {
        guard signing else { return }
        note("Back from signing in")
        load()
        changed()
    }
    func cancel() { signedIn() }

    /// One page back while signing in; from the first page, back to the music.
    func back() {
        guard signing else { return }
        if let web, let before = web.backForwardList.backItem?.url, before != Self.page, before.host != Self.spotifyPage.host { web.goBack() } else { cancel() }
    }

    // ---- what the page does ----

    func webView(_ w: WKWebView, decidePolicyFor a: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        guard let u = a.request.url, a.targetFrame?.isMainFrame ?? true else { decisionHandler(.allow); return }
        if signing, home(u) {
            decisionHandler(.cancel)
            DispatchQueue.main.async { self.signedIn() }
            return
        }
        // Only web pages: a link into another app would leave NightRust.
        decisionHandler(["https", "about"].contains(u.scheme ?? "") || trying ? .allow : .cancel)
    }
    func webView(_ w: WKWebView, didCommit n: WKNavigation!) {
        // Not every redirect is offered to the method above.
        if signing, let u = w.url, home(u) { signedIn() } else { script(w) }
    }
    func webView(_ w: WKWebView, didFinish n: WKNavigation!) {
        guard !signing, w === web else { return }
        script(w)
        if service == Self.youTubeMusic { check(w) }
    }
    private func failed(_ e: Error) {
        let e = e as NSError
        // Stopped by a newer page, or by us.
        if e.code == NSURLErrorCancelled || e.domain == "WebKitErrorDomain" && e.code == 102 || signing { return }
        note("The page can't be reached: \(e.localizedDescription)")
        nr_heard("{\"type\":\"offline\"}")
        changed()
    }
    func webView(_ w: WKWebView, didFailProvisionalNavigation n: WKNavigation!, withError e: Error) { failed(e) }
    func webView(_ w: WKWebView, didFail n: WKNavigation!, withError e: Error) { failed(e) }

    func webViewWebContentProcessDidTerminate(_ w: WKWebView) {
        guard w === web else { return }
        note("The browser closed the page")
        w.removeFromSuperview()
        web = nil
        signing = false
        nr_set_signing(false)
        nr_stopped()
        // A page that keeps crashing is left alone until it is asked for again.
        if Date().timeIntervalSince(crashed) > 600 { crashes = 0 }
        crashed = Date()
        crashes += 1
        if crashes <= 3 {
            DispatchQueue.main.asyncAfter(deadline: .now() + 1) { if self.web == nil, self.service != Self.none { self.load() } }
        } else {
            service = Self.none
        }
        changed()
    }
    /// Pages that want a window of their own get this one.
    func webView(_ w: WKWebView, createWebViewWith c: WKWebViewConfiguration, for a: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
        w.load(a.request)
        return nil
    }

    // ---- where it shows ----

    func hole(_ i: UIEdgeInsets) {
        hole = i
        needLayout()
    }
    #if os(iOS)
    override func layoutSubviews() { super.layoutSubviews(); relayout() }
    #else
    override func layout() { super.layout(); relayout() }
    #endif
    private func needLayout() {
        #if os(iOS)
        setNeedsLayout()
        #else
        needsLayout = true
        #endif
    }
    private func relayout() {
        #if os(iOS)
        let s = safeAreaInsets
        #else
        let s = UIEdgeInsets.zero
        #endif
        let q = bounds.inset(by: UIEdgeInsets(top: max(s.top, hole.top), left: 0, bottom: max(s.bottom, hole.bottom), right: hole.right))
        // A page without any size would stop.
        web?.frame = q.width > 40 && q.height > 40 ? q : bounds
    }
}
