package com.nightrust.player;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.graphics.Color;
import android.media.session.MediaController;
import android.media.session.PlaybackState;
import android.net.Uri;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.provider.Settings;
import android.text.format.DateFormat;
import android.view.View;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.text.InputType;
import android.view.WindowManager;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.Toast;
import java.util.Date;

public class MainActivity extends Activity implements PlayerView.Song {
    private static final int DENIED = 0, NOTHING = 1, ON_SPOTIFY = 2, ON_OWN = 3;
    /** For the picture over other apps: whether this screen exists, is seen, and follows Spotify's app. */
    static boolean alive, seen, following;

    private final Handler later = new Handler(Looper.getMainLooper());
    private PlayerView view;
    private Engine engine;
    private FrameLayout all;
    private EditText typing;
    /** The song shown is the built-in player's, not the Spotify app's. */
    private boolean own = true;
    /** The start screen was asked for, although there is a song. */
    private boolean home = true;
    private MediaController music;
    private PlaybackState state;
    private int access = -1;
    private boolean played;
    private boolean visible;
    /** When the built-in player was last seen playing. */
    private long heard;
    /** Paused this long away from the screen, NightRust stops running in the background. */
    private static final long FORGET = 10 * 60_000;

    @Override protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        alive = true;
        Native.start(getFilesDir().getPath());
        if (saved == null && android.animation.ValueAnimator.areAnimatorsEnabled()) Native.introduce();
        view = new PlayerView(this, this);
        engine = new Engine(this, () -> { look(); view.invalidate(); });
        all = new FrameLayout(this);
        // The page stays underneath, because a hidden one stops playing.
        all.addView(engine);
        all.addView(view);
        setContentView(all);
        getWindow().setStatusBarColor(Color.TRANSPARENT);
        getWindow().setNavigationBarColor(Color.TRANSPARENT);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        PlayService.buttons = new PlayService.Buttons() {
            @Override public void press(int what) { Native.command(what); done(); }
            @Override public void seek(float to) { Native.seek(to); done(); }
            private void done() { engine.pump(); look(); keep(); }
        };
        Installer.owner = this;
        engine.open(Native.wanted());
    }

    @Override protected void onStart() {
        super.onStart();
        visible = seen = true;
        Overlay.refresh();
        later.removeCallbacks(watch);
        watch.run();
    }

    @Override protected void onStop() {
        visible = seen = false;
        Overlay.refresh();
        // While its own player is in use, NightRust goes on in the background.
        if (!PlayService.on()) later.removeCallbacks(watch);
        if (view != null) view.forget();
        super.onStop();
    }

    @Override protected void onDestroy() {
        alive = following = false;
        later.removeCallbacksAndMessages(null);
        PlayService.buttons = null;
        if (Installer.owner == this) Installer.owner = null;
        PlayService.stop(this);
        engine.close();
        super.onDestroy();
    }

    private boolean onSong() { return access == ON_OWN || access == ON_SPOTIFY; }

    private void showSong() {
        home = false;
        own = !Native.outside();
        look();
        if (!onSong()) {
            home = true;
            Toast.makeText(this, "Nothing is playing yet", Toast.LENGTH_SHORT).show();
        }
        view.invalidate();
    }

    @Override public void hole(int top, int bottom) { engine.hole(top, bottom); }

    @SuppressWarnings("deprecation") // The replacement needs Android 13.
    @Override public void onBackPressed() {
        if (typing != null) {
            stopTyping();
            return;
        }
        switch ((int) Native.back()[0]) {
            // Leaving keeps the page, so its song and queue are still there on return.
            case 9: moveTaskToBack(true); break;
            case 10: home = true; look(); break;
            case 11: engine.back(); break;
            case 17: turn(false); break;
        }
        engine.pump();
        view.invalidate();
    }

    @Override public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        if (focused) bars();
    }

    /** The player fills the screen; elsewhere the clock and the navigation buttons stay. */
    @SuppressWarnings("deprecation") // The replacement needs Android 11.
    private void bars() {
        int under = View.SYSTEM_UI_FLAG_LAYOUT_STABLE | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION;
        int hide = View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY | View.SYSTEM_UI_FLAG_FULLSCREEN | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION;
        getWindow().getDecorView().setSystemUiVisibility(onSong() ? under | hide : under);
    }

    /** The full-screen player lies on its side. */
    private void turn(boolean on) {
        setRequestedOrientation(on ? ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE : ActivityInfo.SCREEN_ORIENTATION_FULL_USER);
    }

    private void clock() {
        Date now = new Date();
        Native.clock(DateFormat.format(DateFormat.is24HourFormat(this) ? "HH:mm" : "h:mm", now).toString(),
            DateFormat.format("EEE MMM d", now).toString());
    }

    /** Keeps the background service in step with the built-in player. */
    private void keep() {
        long now = SystemClock.elapsedRealtime();
        boolean plays = Native.playing();
        if (plays) heard = now;
        if (Native.hasSong() && (plays || visible || now - heard < FORGET)) {
            PlayService.show(this, Native.now(), plays);
            engine.keep(plays || PlayService.on());
        } else {
            PlayService.stop(this);
            engine.keep(false);
            if (!visible) later.removeCallbacks(watch);
        }
    }

    /** Looks at Spotify and the page twice a second while NightRust is on screen or plays. */
    private final Runnable watch = new Runnable() {
        @Override public void run() {
            later.postDelayed(this, 500);
            clock();
            if (visible) update();
            engine.pump();
            look();
            keep();
        }
    };

    private void update() {
        String s = Native.update();
        if (s.startsWith("/")) Installer.install(this, s);
        else if (!s.isEmpty()) Toast.makeText(this, s, Toast.LENGTH_LONG).show();
    }

    /** Android answers about the update: its question for the user, or why it was not installed. */
    void answered(Intent ask, String why) {
        if (ask != null) go(ask); else Native.refused(why);
        view.invalidate();
    }

    private void look() {
        MediaController found = null;
        int now = NOTHING;
        try {
            found = Spotify.find(this);
        } catch (SecurityException e) {
            now = DENIED;
        }
        music = found;
        PlaybackState before = state;
        state = found == null ? null : found.getPlaybackState();
        // Spotify starting to play brings its song up by itself.
        // Its app also reports what the built-in player plays on the same account; that is no new song.
        if (Spotify.playing(state) && !Spotify.playing(before) && !Native.playing()) {
            home = false;
            own = false;
        }
        if (!home && own && Native.hasSong()) {
            now = ON_OWN;
            Spotify.forget();
        } else if (!home && found != null) {
            now = ON_SPOTIFY;
            if (Spotify.tell(found.getMetadata())) view.invalidate();
        }
        following = now == ON_SPOTIFY;
        boolean plays = now == ON_OWN ? Native.playing() : Spotify.playing(state);
        if (now != access || plays != played) {
            access = now;
            played = plays;
            Native.access(now);
            if (!onSong()) turn(false);
            bars();
            view.invalidate();
        }
    }

    @Override public boolean playing() { return access == ON_OWN ? Native.playing() : access == ON_SPOTIFY && Spotify.playing(state); }

    @Override public float position() {
        // The built-in player's position is known on the Rust side.
        if (access == ON_OWN) return 0;
        return Spotify.position(state);
    }

    @Override public void tapped(int what, float value) {
        act(what, value);
        // Leaving the sign-in page by the name at the top ends it.
        if (engine.signing() && !Native.signing()) engine.cancel();
        engine.pump();
        look();
    }

    /** A real text field lies over the drawn one while typing. */
    private void type() {
        if (typing != null) return;
        float[] r = Native.field();
        EditText e = new EditText(this);
        typing = e;
        e.setSingleLine();
        e.setHint("Search");
        int[] look = Native.look();
        e.setTextColor(look[0]);
        e.setHintTextColor(look[1]);
        e.setTextSize(16);
        int side = Math.round(r[3] * .4f);
        e.setPadding(side, 0, side, 0);
        android.graphics.drawable.GradientDrawable back = new android.graphics.drawable.GradientDrawable();
        back.setColor(look[2]);
        back.setCornerRadius(r[3] / 2);
        e.setBackground(back);
        e.setInputType(InputType.TYPE_CLASS_TEXT);
        e.setImeOptions(EditorInfo.IME_ACTION_SEARCH | EditorInfo.IME_FLAG_NO_EXTRACT_UI);
        e.setOnEditorActionListener((v, action, event) -> {
            String s = v.getText().toString().trim();
            stopTyping();
            if (!s.isEmpty()) {
                Native.search(s);
                engine.pump();
            }
            view.invalidate();
            return true;
        });
        FrameLayout.LayoutParams at = new FrameLayout.LayoutParams(Math.round(r[2]), Math.round(r[3]));
        at.leftMargin = Math.round(r[0]);
        at.topMargin = Math.round(r[1]);
        all.addView(e, at);
        e.requestFocus();
        e.post(() -> getSystemService(InputMethodManager.class).showSoftInput(e, 0));
        e.setOnFocusChangeListener((v, focused) -> { if (!focused) v.post(this::stopTyping); });
    }

    private void stopTyping() {
        EditText e = typing;
        if (e == null) return;
        typing = null;
        getSystemService(InputMethodManager.class).hideSoftInputFromWindow(e.getWindowToken(), 0);
        all.removeView(e);
    }

    private void act(int what, float value) {
        switch (what) {
            case 5: home = false; own = false; Native.pause(); engine.pump(); PlayService.stop(this); open(Spotify.APP, "Spotify"); return;
            case 6:
            case 14:
                boolean moving = !onSong();
                home = true;
                look();
                // Starting the page takes a moment, which would show in the movement.
                later.postDelayed(() -> engine.open(what == 14 ? Engine.SPOTIFY : Engine.YOUTUBE_MUSIC), moving ? 450 : 0);
                return;
            case 10: home = true; look(); return;
            case 12: showSong(); return;
            case 16:
                showSong();
                if (onSong()) { Native.full(true); turn(true); } else Native.full(false);
                return;
            case 17: turn(false); return;
            case 13: type(); return;
            case 15: engine.signIn(); return;
            case 18:
                if (Overlay.on()) return;
                Toast.makeText(this, "Turn on Nightline in the list of installed apps or services", Toast.LENGTH_LONG).show();
                go(new Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS));
                return;
            case 7: go(new Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS)); return;
            case 8: go(new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:" + getPackageName()))); return;
        }
        if (what == 0 || access == ON_OWN || music == null) return;
        MediaController.TransportControls c = music.getTransportControls();
        switch (what) {
            case 1: c.skipToPrevious(); break;
            case 2: if (playing()) c.pause(); else c.play(); break;
            case 3: c.skipToNext(); break;
            case 4: c.seekTo((long) (value * 1000)); break;
        }
        // Show the result sooner than the next regular look.
        later.postDelayed(this::look, 120);
    }

    private void open(String app, String name) {
        Intent i = getPackageManager().getLaunchIntentForPackage(app);
        if (i != null) go(i); else Toast.makeText(this, name + " is not installed", Toast.LENGTH_SHORT).show();
    }

    private void go(Intent i) {
        try {
            startActivity(i);
        } catch (ActivityNotFoundException e) {
            Toast.makeText(this, "This phone has no such screen", Toast.LENGTH_SHORT).show();
        }
    }
}
