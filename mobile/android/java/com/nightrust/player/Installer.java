package com.nightrust.player;

import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInstaller;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;

/** Hands a downloaded update to Android, which asks the user before installing it. */
public class Installer extends BroadcastReceiver {
    static MainActivity owner;

    static void install(Context c, String path) {
        Context app = c.getApplicationContext();
        new Thread(() -> {
            PackageInstaller all = app.getPackageManager().getPackageInstaller();
            int id = -1;
            try {
                File file = new File(path);
                PackageInstaller.SessionParams how = new PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL);
                // Anything but a newer NightRust is refused.
                how.setAppPackageName(app.getPackageName());
                how.setSize(file.length());
                id = all.createSession(how);
                try (PackageInstaller.Session s = all.openSession(id)) {
                    try (InputStream from = new FileInputStream(file); OutputStream to = s.openWrite("nightrust", 0, file.length())) {
                        byte[] part = new byte[1 << 16];
                        for (int n; (n = from.read(part)) > 0; ) to.write(part, 0, n);
                        s.fsync(to);
                    }
                    int flags = PendingIntent.FLAG_UPDATE_CURRENT | (Build.VERSION.SDK_INT >= 31 ? PendingIntent.FLAG_MUTABLE : 0);
                    s.commit(PendingIntent.getBroadcast(app, id, new Intent(app, Installer.class), flags).getIntentSender());
                }
            } catch (IOException | RuntimeException e) {
                try { if (id >= 0) all.abandonSession(id); } catch (RuntimeException gone) { /* Nothing left to clear. */ }
                new Handler(Looper.getMainLooper()).post(() -> { if (owner != null) owner.answered(null, "The update could not be installed"); });
            }
        }).start();
    }

    @SuppressWarnings("deprecation") // The replacement needs Android 13.
    @Override public void onReceive(Context c, Intent i) {
        if (owner == null) return;
        switch (i.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            case PackageInstaller.STATUS_PENDING_USER_ACTION: owner.answered(i.getParcelableExtra(Intent.EXTRA_INTENT), ""); break;
            case PackageInstaller.STATUS_SUCCESS: break;
            case PackageInstaller.STATUS_FAILURE_ABORTED: owner.answered(null, ""); break;
            case PackageInstaller.STATUS_FAILURE_STORAGE: owner.answered(null, "Not enough room for the update"); break;
            default: owner.answered(null, "The update could not be installed");
        }
    }
}
