package com.nightrust.player;

import android.content.ComponentName;
import android.content.Context;
import android.graphics.Bitmap;
import android.media.MediaMetadata;
import android.media.session.MediaController;
import android.media.session.MediaSessionManager;
import android.media.session.PlaybackState;
import android.os.SystemClock;

/** What Spotify's own app plays, for the player and the picture over other apps. */
final class Spotify {
    static final String APP = "com.spotify.music";
    /** Larger covers from the music app are scaled down before they go to Rust. */
    private static final int COVER = 800;
    /** The song Rust was last told about. */
    private static String shown = "";

    private Spotify() {}

    /** Throws SecurityException without notification access. */
    static MediaController find(Context c) {
        MediaController found = null;
        MediaSessionManager all = c.getSystemService(MediaSessionManager.class);
        for (MediaController m : all.getActiveSessions(new ComponentName(c, Listener.class))) {
            if (!m.getPackageName().equals(APP) || m.getMetadata() == null) continue;
            // The most recently used comes first, but one that is playing wins.
            if (found == null || playing(m.getPlaybackState()) && !playing(found.getPlaybackState())) found = m;
        }
        return found;
    }

    static boolean playing(PlaybackState s) {
        return s != null && s.getState() == PlaybackState.STATE_PLAYING;
    }

    static float position(PlaybackState s) {
        if (s == null) return 0;
        double t = s.getPosition();
        // The app reports its position now and then; in between it is worked out.
        if (playing(s)) t += (SystemClock.elapsedRealtime() - s.getLastPositionUpdateTime()) * (double) s.getPlaybackSpeed();
        return (float) (Math.max(0, t) / 1000);
    }

    /** Rust took another song in the meantime. */
    static void forget() { shown = ""; }

    /** Hands the song to Rust; false if it already has it. */
    static boolean tell(MediaMetadata m) {
        if (m == null) return false;
        String title = text(m, MediaMetadata.METADATA_KEY_TITLE), artist = text(m, MediaMetadata.METADATA_KEY_ARTIST);
        String album = text(m, MediaMetadata.METADATA_KEY_ALBUM);
        float length = Math.max(0, m.getLong(MediaMetadata.METADATA_KEY_DURATION)) / 1000f;
        Bitmap b = m.getBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART);
        if (b == null) b = m.getBitmap(MediaMetadata.METADATA_KEY_ART);
        String key = title + "\n" + artist + "\n" + length + "\n" + (b == null ? "" : b.getWidth() + "x" + b.getHeight());
        if (key.equals(shown)) return false;
        shown = key;
        int[] px = null;
        int w = 0;
        if (b != null) {
            float k = Math.min(1, COVER / (float) Math.max(b.getWidth(), b.getHeight()));
            w = Math.max(1, Math.round(b.getWidth() * k));
            int h = Math.max(1, Math.round(b.getHeight() * k));
            Bitmap small = Bitmap.createScaledBitmap(b, w, h, true).copy(Bitmap.Config.ARGB_8888, false);
            px = new int[w * h];
            small.getPixels(px, 0, w, 0, 0, w, h);
        }
        Native.track(title, artist, album, length, px, w);
        return true;
    }

    private static String text(MediaMetadata m, String key) {
        String s = m.getString(key);
        return s == null ? "" : s;
    }
}
