package com.nightrust.player;

import android.graphics.Paint;
import android.graphics.Typeface;
import java.text.BreakIterator;

/** The Rust side. Call only from the main thread. */
final class Native {
    static { System.loadLibrary("nightrust"); }

    static native void start(String folder);
    static native void access(int access);
    static native void track(String title, String artist, String album, float duration, int[] pixels, int width);
    static native int[] frame(float w, float h, float t, boolean playing);
    /** Like `frame`, for the picture over other apps; `own` if the song is the built-in player's. */
    static native int[] over(float w, float h, float t, boolean playing, boolean own);
    /** Whether that picture is switched on. */
    static native boolean overApps();
    /** Seconds it stays after the music is paused. */
    static native float overStay();
    static native String text(int i);
    static native int[] picture(int id);
    static native float[] tap(float x, float y);
    static native float[] back();
    /** Plays the opening of the start screen. */
    static native void introduce();
    static native void edges(float top, float bottom);
    static native float[] hole();
    static native boolean through(float x, float y);
    static native void close();
    /** The page that plays YouTube Music. This one may be called on any thread. */
    static native String page(String key);
    static native String spotify(String key);
    static native void heard(String json);
    /** "reload", or JavaScript for the page, or nothing. */
    static native String script();
    /** Path of an update to install, or a line to show, or nothing. */
    static native String update();
    /** The update was not installed; without a reason if the user said no. */
    static native void refused(String why);
    static native void stopped();
    static native int wanted();
    static native boolean hasSong();
    static native boolean playing();
    static native boolean outside();
    static native void pause();
    /** 1 previous, 2 play or pause, 3 next. */
    static native void command(int what);
    /** Title, artist, length and position of the built-in player's song, one per line. */
    static native String now();
    static native void seek(float to);
    static native void clock(String time, String date);
    static native void full(boolean on);
    static native void search(String text);
    static native float[] field();
    /** Colours of the field: text, hint and ground. */
    static native int[] look();
    static native boolean signing();
    static native void setSigning(boolean on);
    /** True if the touch only stopped a moving list. */
    static native boolean press(float x, float y);
    static native boolean hold(float x, float y);
    static native boolean drag(float x, float y);
    /** What to do next, as from `tap`. NaN when Android took the touch away. */
    static native float[] release(float vx, float vy);

    /** In the order of `Face` in painter.rs. */
    static final Paint[] FACES = {
        face(Typeface.create("sans-serif", Typeface.BOLD)),
        face(Typeface.create("sans-serif", Typeface.BOLD)),
        face(Typeface.create("sans-serif", Typeface.NORMAL)),
        face(Typeface.MONOSPACE),
    };

    private static Paint face(Typeface t) {
        Paint p = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.SUBPIXEL_TEXT_FLAG);
        p.setTypeface(t);
        return p;
    }

    /** Called from Rust: the width at size 1, then the length and offset of each character. */
    static float[] measure(String s, int face) {
        Paint p = FACES[face];
        p.setTextSize(100);
        BreakIterator it = BreakIterator.getCharacterInstance();
        it.setText(s);
        int n = 0;
        while (it.next() != BreakIterator.DONE) n++;
        float[] out = new float[1 + 2 * n];
        out[0] = p.measureText(s) / 100;
        int from = it.first();
        for (int i = 0; i < n; i++) {
            int to = it.next();
            out[1 + 2 * i] = to - from;
            out[2 + 2 * i] = p.measureText(s, 0, from) / 100;
            from = to;
        }
        return out;
    }
}
