package com.nightrust.player;

import android.annotation.SuppressLint;
import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.net.Uri;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.view.View;
import android.view.WindowInsets;
import android.webkit.*;
import android.widget.FrameLayout;
import java.io.ByteArrayInputStream;
import java.nio.charset.StandardCharsets;
import java.util.UUID;

/** The hidden page that plays the music. It is seen only while signing in. */
@SuppressLint({"SetJavaScriptEnabled", "ViewConstructor"})
final class Engine extends FrameLayout {
    interface Host { void changed(); }

    static final int NONE = -1, YOUTUBE_MUSIC = 0, SPOTIFY = 1;
    private static final String PAGE = "https://music.youtube.com/nightrust";
    private static final String SPOTIFY_PAGE = "https://open.spotify.com/";
    private static final String SIGN_IN = "https://accounts.google.com/ServiceLogin?ltmpl=music&service=youtube&uilel=3&passive=true&continue=https%3A%2F%2Fwww.youtube.com%2Fsignin%3Faction_handle_signin%3Dtrue%26app%3Ddesktop%26hl%3Den%26next%3Dhttps%253A%252F%252Fmusic.youtube.com%252F";
    private static final String SPOTIFY_SIGN_IN = "https://accounts.spotify.com/login?continue=https%3A%2F%2Fopen.spotify.com%2F";

    private final Handler main = new Handler(Looper.getMainLooper());
    private final Host host;
    /** Only our own scripts know it, so no other page can speak for them. */
    private final String key = UUID.randomUUID().toString();
    private Page web;
    private boolean kept;
    private int service = NONE;
    private boolean signing, cleaned;
    private int crashes;
    private long crashed;
    private int holeTop, holeBottom;
    private WindowInsets insets;

    /** YouTube's player pauses once its page is hidden, so a page in use isn't told that the app left the screen. */
    private static final class Page extends WebView {
        private boolean kept;
        private int window = GONE;

        Page(Context c) { super(c); }

        @Override protected void onWindowVisibilityChanged(int v) {
            window = v;
            super.onWindowVisibilityChanged(kept ? VISIBLE : v);
        }

        void keep(boolean on) {
            if (on == kept) return;
            kept = on;
            if (window != VISIBLE && isAttachedToWindow()) super.onWindowVisibilityChanged(on ? VISIBLE : window);
        }
    }

    /** Whether the page goes on while the app is away from the screen. */
    void keep(boolean on) {
        kept = on;
        if (web != null) web.keep(on);
    }

    Engine(Context c, Host host) {
        super(c);
        this.host = host;
        setBackgroundColor(Color.BLACK);
        ServiceWorkerController.getInstance().setServiceWorkerClient(new ServiceWorkerClient() {
            @Override public WebResourceResponse shouldInterceptRequest(WebResourceRequest r) { return ours(r); }
        });
    }

    private Page make() {
        Page w = new Page(getContext());
        w.keep(kept);
        w.setBackgroundColor(Color.BLACK);
        WebSettings s = w.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setMediaPlaybackRequiresUserGesture(false);
        s.setAllowFileAccess(false);
        s.setAllowContentAccess(false);
        CookieManager.getInstance().setAcceptThirdPartyCookies(w, true);
        w.addJavascriptInterface(new Object() {
            @JavascriptInterface public void say(String token, String json) {
                if (!key.equals(token)) return;
                main.post(() -> {
                    if (web != w || signing) return;
                    Native.heard(json);
                    pump();
                    host.changed();
                });
            }
        }, "NightRustHost");
        w.setWebChromeClient(new WebChromeClient() {
            @Override public void onPermissionRequest(PermissionRequest r) {
                boolean spotify = "open.spotify.com".equals(r.getOrigin().getHost());
                for (String what : r.getResources())
                    if (spotify && what.equals(PermissionRequest.RESOURCE_PROTECTED_MEDIA_ID)) {
                        r.grant(new String[] {what});
                        return;
                    }
                r.deny();
            }
        });
        w.setWebViewClient(new WebViewClient() {
            @Override public WebResourceResponse shouldInterceptRequest(WebView v, WebResourceRequest r) { return ours(r); }

            @Override public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest r) {
                if (!r.isForMainFrame()) return false;
                if (signing && home(r.getUrl())) {
                    signedIn();
                    return true;
                }
                return !"https".equals(r.getUrl().getScheme());
            }

            @Override public void onPageStarted(WebView v, String url, Bitmap icon) {
                // Not every redirect is offered to the method above.
                if (signing && home(Uri.parse(url))) main.post(Engine.this::signedIn); else script(url);
            }

            @Override public void onPageFinished(WebView v, String url) {
                if (signing) return;
                script(url);
                if (service == YOUTUBE_MUSIC) check();
            }

            @Override public void onReceivedError(WebView v, WebResourceRequest r, WebResourceError e) {
                if (!r.isForMainFrame() || signing) return;
                Native.heard("{\"type\":\"offline\"}");
                host.changed();
            }

            @Override public boolean onRenderProcessGone(WebView v, RenderProcessGoneDetail d) {
                if (v != web) return true;
                removeView(v);
                v.destroy();
                web = null;
                signing = false;
                Native.setSigning(false);
                Native.stopped();
                // A page that keeps crashing is left alone until it is asked for again.
                long now = android.os.SystemClock.elapsedRealtime();
                if (now - crashed > 600000) crashes = 0;
                crashed = now;
                if (++crashes <= 3) main.postDelayed(() -> { if (web == null && service != NONE) load(); }, 1000);
                else service = NONE;
                host.changed();
                return true;
            }
        });
        return w;
    }

    /** Our page has the address of YouTube Music, because its player works only there. May be called on any thread. */
    private WebResourceResponse ours(WebResourceRequest r) {
        if (!PAGE.equals(r.getUrl().toString())) return null;
        return new WebResourceResponse("text/html", "utf-8", new ByteArrayInputStream(Native.page(key).getBytes(StandardCharsets.UTF_8)));
    }

    private void script(String url) {
        if (!signing && service == SPOTIFY && web != null && "open.spotify.com".equals(Uri.parse(url).getHost()))
            web.evaluateJavascript(Native.spotify(key), null);
    }

    /** The site's service worker can answer in place of our page; then it is removed, once. */
    private void check() {
        WebView w = web;
        w.evaluateJavascript("!!window.__nr", found -> {
            if ("true".equals(found) || cleaned || w != web || signing) return;
            cleaned = true;
            w.evaluateJavascript("navigator.serviceWorker&&navigator.serviceWorker.getRegistrations().then(a=>a.forEach(r=>r.unregister()))", null);
            main.postDelayed(() -> { if (w == web && !signing) load(); }, 500);
        });
    }

    private boolean home(Uri u) {
        String h = u.getHost(), path = u.getPath();
        if (h == null) return false;
        if (service == SPOTIFY) return h.equals("open.spotify.com");
        return h.equals("music.youtube.com") || h.equals("www.youtube.com") && (path == null || path.isEmpty() || path.equals("/"));
    }

    void open(int wanted) {
        if (wanted == NONE || wanted == service && web != null) return;
        service = wanted;
        crashes = 0;
        cleaned = false;
        load();
    }

    private void load() {
        if (web == null) {
            web = make();
            addView(web, new LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT));
        }
        signing = false;
        Native.setSigning(false);
        Native.stopped();
        web.loadUrl(service == SPOTIFY ? SPOTIFY_PAGE : PAGE);
    }

    /** Hands on what the Rust side wants to tell the page. */
    void pump() {
        if (web == null || signing) return;
        String js = Native.script();
        if (js.equals("reload")) load(); else if (!js.isEmpty()) web.evaluateJavascript(js, null);
    }

    void signIn() {
        if (web == null) return;
        signing = true;
        Native.setSigning(true);
        web.loadUrl(service == SPOTIFY ? SPOTIFY_SIGN_IN : SIGN_IN);
        web.requestFocus();
        host.changed();
    }

    private void signedIn() {
        if (!signing) return;
        CookieManager.getInstance().flush();
        load();
        host.changed();
    }

    /** One page back while signing in; from the first page, back to the music. */
    void back() {
        if (!signing) return;
        if (web != null && web.canGoBack() && !ourPage(web)) web.goBack(); else cancel();
    }

    private static boolean ourPage(WebView w) {
        WebBackForwardList l = w.copyBackForwardList();
        int i = l.getCurrentIndex();
        if (i < 1) return true;
        String before = l.getItemAtIndex(i - 1).getUrl();
        return before.startsWith(PAGE) || before.startsWith(SPOTIFY_PAGE);
    }

    void cancel() {
        if (signing) signedIn();
    }

    boolean signing() { return signing; }

    void hole(int top, int bottom) {
        holeTop = top;
        holeBottom = bottom;
        pad();
    }

    @SuppressWarnings("deprecation") // The replacement needs Android 11.
    private void pad() {
        int l = 0, t = 0, r = 0, b = 0;
        if (insets != null && Build.VERSION.SDK_INT >= 30) {
            android.graphics.Insets i = insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.ime() | WindowInsets.Type.displayCutout());
            l = i.left; t = i.top; r = i.right; b = i.bottom;
        } else if (insets != null) {
            l = insets.getSystemWindowInsetLeft(); t = insets.getSystemWindowInsetTop();
            r = insets.getSystemWindowInsetRight(); b = insets.getSystemWindowInsetBottom();
        }
        setPadding(l, Math.max(t, holeTop), r, Math.max(b, holeBottom));
    }

    @Override public WindowInsets onApplyWindowInsets(WindowInsets i) {
        insets = i;
        pad();
        return i;
    }

    void close() {
        main.removeCallbacksAndMessages(null);
        if (web == null) return;
        WebView w = web;
        web = null;
        removeView(w);
        w.destroy();
    }
}
