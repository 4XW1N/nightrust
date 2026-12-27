package com.nightrust.player;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.graphics.drawable.Icon;
import android.media.MediaMetadata;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import android.os.Build;
import android.os.IBinder;
import android.os.PowerManager;
import android.os.SystemClock;

/** Keeps NightRust running while its own player plays, with buttons in the notifications and on the lock screen. */
public class PlayService extends Service {
    /** What the buttons do; the activity owns the player. */
    interface Buttons {
        /** 1 previous, 2 play or pause, 3 next. */
        void press(int what);
        void seek(float to);
    }

    static Buttons buttons;
    private static PlayService running;
    private static String title = "", artist = "";
    private static float length, position;
    private static boolean playing;
    private static long told;

    private MediaSession session;
    private PowerManager.WakeLock awake;

    static boolean on() { return running != null; }

    /** Tells Android about the song. Starts the service only for one that plays. */
    static void show(Context c, String now, boolean plays) {
        String[] s = now.split("\n", -1);
        if (s.length < 4) return;
        float at = Float.parseFloat(s[3]), long_ = Float.parseFloat(s[2]);
        long time = SystemClock.elapsedRealtime();
        float expected = position + (playing ? (time - told) / 1000f : 0);
        boolean same = s[0].equals(title) && s[1].equals(artist) && long_ == length && plays == playing && Math.abs(at - expected) < 2;
        if (same && (on() || !plays)) return;
        title = s[0];
        artist = s[1];
        length = long_;
        position = at;
        playing = plays;
        told = time;
        if (on()) running.update();
        else if (plays) {
            try {
                c.startForegroundService(new Intent(c, PlayService.class));
            } catch (IllegalStateException e) {
                // Android refuses this when the app is not on screen; the next look tries again.
                told = 0;
            }
        }
    }

    static void stop(Context c) {
        if (on()) c.stopService(new Intent(c, PlayService.class));
    }

    @Override public void onCreate() {
        super.onCreate();
        running = this;
        getSystemService(NotificationManager.class).createNotificationChannel(
            new NotificationChannel("playing", "Now playing", NotificationManager.IMPORTANCE_LOW));
        awake = getSystemService(PowerManager.class).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "nightrust:playing");
        awake.setReferenceCounted(false);
        session = new MediaSession(this, "NightRust");
        session.setCallback(new MediaSession.Callback() {
            @Override public void onPlay() { if (!playing) press(2); }
            @Override public void onPause() { if (playing) press(2); }
            @Override public void onStop() { if (playing) press(2); }
            @Override public void onSkipToPrevious() { press(1); }
            @Override public void onSkipToNext() { press(3); }
            @Override public void onSeekTo(long to) { if (buttons != null) buttons.seek(to / 1000f); }
        });
        session.setActive(true);
        update();
    }

    @Override public int onStartCommand(Intent i, int flags, int id) {
        String what = i == null ? null : i.getAction();
        if (what != null) press(Integer.parseInt(what));
        // Without the activity there is no player to go on with.
        return START_NOT_STICKY;
    }

    @Override public void onTaskRemoved(Intent i) { stopSelf(); }

    @Override public void onDestroy() {
        running = null;
        awake.release();
        session.release();
        super.onDestroy();
    }

    @Override public IBinder onBind(Intent i) { return null; }

    private static void press(int what) { if (buttons != null) buttons.press(what); }

    private Notification.Action action(int icon, String name, int what) {
        Intent i = new Intent(this, PlayService.class).setAction("" + what);
        return new Notification.Action.Builder(Icon.createWithResource(this, icon), name,
            PendingIntent.getService(this, what, i, PendingIntent.FLAG_IMMUTABLE)).build();
    }

    private void update() {
        session.setMetadata(new MediaMetadata.Builder()
            .putString(MediaMetadata.METADATA_KEY_TITLE, title)
            .putString(MediaMetadata.METADATA_KEY_ARTIST, artist)
            .putLong(MediaMetadata.METADATA_KEY_DURATION, (long) (length * 1000)).build());
        session.setPlaybackState(new PlaybackState.Builder()
            .setActions(PlaybackState.ACTION_PLAY | PlaybackState.ACTION_PAUSE | PlaybackState.ACTION_PLAY_PAUSE
                | PlaybackState.ACTION_SKIP_TO_PREVIOUS | PlaybackState.ACTION_SKIP_TO_NEXT | PlaybackState.ACTION_SEEK_TO)
            .setState(playing ? PlaybackState.STATE_PLAYING : PlaybackState.STATE_PAUSED, (long) (position * 1000), playing ? 1 : 0).build());
        Intent open = new Intent(this, MainActivity.class).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP);
        Notification n = new Notification.Builder(this, "playing")
            .setSmallIcon(getResources().getIdentifier("moon", "drawable", getPackageName()))
            .setContentTitle(title)
            .setContentText(artist)
            .setContentIntent(PendingIntent.getActivity(this, 0, open, PendingIntent.FLAG_IMMUTABLE))
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setShowWhen(false)
            .addAction(action(android.R.drawable.ic_media_previous, "Previous", 1))
            .addAction(playing ? action(android.R.drawable.ic_media_pause, "Pause", 2) : action(android.R.drawable.ic_media_play, "Play", 2))
            .addAction(action(android.R.drawable.ic_media_next, "Next", 3))
            .setStyle(new Notification.MediaStyle().setMediaSession(session.getSessionToken()).setShowActionsInCompactView(0, 1, 2))
            .build();
        if (Build.VERSION.SDK_INT >= 29) startForeground(1, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
        else startForeground(1, n);
        if (playing) awake.acquire(); else awake.release();
    }
}
