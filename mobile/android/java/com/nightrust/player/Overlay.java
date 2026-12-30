package com.nightrust.player;

import android.accessibilityservice.AccessibilityService;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.res.Configuration;
import android.graphics.PixelFormat;
import android.graphics.Point;
import android.media.session.MediaController;
import android.media.session.PlaybackState;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.os.PowerManager;
import android.os.SystemClock;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.WindowManager;
import android.view.accessibility.AccessibilityEvent;

/** Shows the edge light and lyrics over other apps while music plays. It only draws. */
public class Overlay extends AccessibilityService {
    private static Overlay running;

    /** Whether Android allows it. */
    static boolean on() { return running != null; }

    /** Looks again at once: NightRust came to the screen or left it. */
    static void refresh() { if (running != null) running.watch.run(); }

    private final Handler later = new Handler(Looper.getMainLooper());
    private Picture picture;
    private PlaybackState state;
    private boolean own;
    /** Whether the picture is on its way out. */
    private boolean leaving;
    /** When the music was last heard. */
    private long heard;
    /** Where the song stood when Spotify's app went away, or less than 0. */
    private float still = -1;

    private final BroadcastReceiver screen = new BroadcastReceiver() {
        @Override public void onReceive(Context c, Intent i) { watch.run(); }
    };

    /** Twice a second, but only while it is switched on and the screen is lit. */
    private final Runnable watch = new Runnable() {
        @Override public void run() {
            later.removeCallbacks(this);
            boolean lit = getSystemService(PowerManager.class).isInteractive();
            boolean wanted = Native.overApps() && !MainActivity.seen && lit;
            if (wanted) later.postDelayed(this, 500);
            if (!lit) hide();
            else if (!wanted) fade(250);
            else if (plays()) show();
            else if (SystemClock.elapsedRealtime() - heard >= Native.overStay() * 1000) fade(900);
        }
    };

    @Override protected void onServiceConnected() {
        Native.start(getFilesDir().getPath());
        running = this;
        IntentFilter f = new IntentFilter(Intent.ACTION_SCREEN_ON);
        f.addAction(Intent.ACTION_SCREEN_OFF);
        registerReceiver(screen, f);
        watch.run();
    }

    @Override public boolean onUnbind(Intent i) {
        end();
        return super.onUnbind(i);
    }

    @Override public void onDestroy() {
        end();
        super.onDestroy();
    }

    private void end() {
        if (running != this) return;
        running = null;
        later.removeCallbacksAndMessages(null);
        unregisterReceiver(screen);
        hide();
    }

    @Override public void onAccessibilityEvent(AccessibilityEvent e) {}
    @Override public void onInterrupt() {}

    private boolean plays() {
        MediaController found = null;
        try {
            found = Spotify.find(this);
        } catch (SecurityException e) {
            // Without notification access only NightRust's own songs are known.
        }
        PlaybackState now = found == null ? null : found.getPlaybackState();
        boolean there = Spotify.playing(now);
        // Spotify's app also reports what the built-in player plays on the same account.
        boolean here = MainActivity.alive && Native.playing() && !(MainActivity.following && there);
        if (here || there) {
            own = here;
            heard = SystemClock.elapsedRealtime();
        }
        // A paused song stays the one shown until the picture has gone.
        if (own) {
            Spotify.forget();
        } else if (now != null) {
            state = now;
            still = -1;
            if (there || picture != null) Spotify.tell(found.getMetadata());
        } else if (still < 0) {
            still = Spotify.position(state);
        }
        return here || there;
    }

    private void show() {
        if (picture != null) {
            if (leaving) appear();
            return;
        }
        Picture p = new Picture();
        p.setAlpha(0);
        try {
            getSystemService(WindowManager.class).addView(p, place());
            picture = p;
            appear();
        } catch (WindowManager.BadTokenException e) {
            // Android is just taking the permission away.
        }
    }

    private void appear() {
        leaving = false;
        picture.animate().cancel();
        picture.animate().alpha(1).setDuration(500);
    }

    /** Lyrics and light go together, then the window does. */
    private void fade(long time) {
        if (picture == null || leaving) return;
        leaving = true;
        Picture p = picture;
        p.animate().cancel();
        p.animate().alpha(0).setDuration(time).withEndAction(() -> { if (picture == p && leaving) hide(); });
    }

    private void hide() {
        if (picture == null) return;
        leaving = false;
        picture.animate().cancel();
        getSystemService(WindowManager.class).removeView(picture);
        picture = null;
    }

    @SuppressWarnings("deprecation") // The replacement needs Android 11.
    private WindowManager.LayoutParams place() {
        Point size = new Point();
        getSystemService(WindowManager.class).getDefaultDisplay().getRealSize(size);
        WindowManager.LayoutParams p = new WindowManager.LayoutParams(size.x, size.y,
            WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE | WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE
                | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS
                | WindowManager.LayoutParams.FLAG_HARDWARE_ACCELERATED,
            PixelFormat.TRANSLUCENT);
        p.gravity = Gravity.TOP | Gravity.LEFT;
        p.setTitle("NightRust over other apps");
        if (Build.VERSION.SDK_INT >= 30) {
            p.setFitInsetsTypes(0);
            p.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS;
        } else if (Build.VERSION.SDK_INT >= 28) {
            p.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
        }
        return p;
    }

    @Override public void onConfigurationChanged(Configuration c) {
        super.onConfigurationChanged(c);
        if (picture != null) getSystemService(WindowManager.class).updateViewLayout(picture, place());
    }

    private final class Picture extends PlayerView {
        Picture() {
            super(Overlay.this, null);
            setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
        }

        @Override int[] frame() {
            return Native.over(getWidth(), getHeight(), still < 0 ? Spotify.position(state) : still,
                still < 0 && Spotify.playing(state), own);
        }

        // 60 pictures a second are enough next to a game or a video.
        @Override void next(boolean moving) { postDelayed(again, moving ? 15 : 250); }

        @Override public android.view.WindowInsets onApplyWindowInsets(android.view.WindowInsets i) { return i; }
        @Override public boolean onTouchEvent(MotionEvent e) { return false; }
    }
}
