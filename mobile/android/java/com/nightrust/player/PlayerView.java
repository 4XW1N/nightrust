package com.nightrust.player;

import android.content.Context;
import android.graphics.*;
import android.hardware.Sensor;
import android.hardware.SensorEvent;
import android.hardware.SensorEventListener;
import android.hardware.SensorManager;
import android.os.Build;
import android.util.LruCache;
import android.view.MotionEvent;
import android.view.Surface;
import android.view.VelocityTracker;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.WindowInsets;
import java.util.ArrayList;
import java.util.HashMap;

/** Replays the drawing recorded by painter.rs. */
class PlayerView extends View implements SensorEventListener {
    interface Song {
        float position();
        boolean playing();
        void tapped(int what, float value);
        /** The page shows between a header and a bar of these heights. */
        void hole(int top, int bottom);
    }

    private static final float LINE_H = 1.35f, BASELINE = 1.02f, PAD = 0.25f, BLUR_MAX = 0.16f, BLUR_STEPS = 10;
    /** Brightness becomes opacity, so any emoji can be tinted with one colour. */
    private static final ColorMatrixColorFilter TINTABLE = new ColorMatrixColorFilter(new float[] {
        0, 0, 0, 0, 255, 0, 0, 0, 0, 255, 0, 0, 0, 0, 255, .35f, .40f, .15f, .25f, 0});

    /** Steps in which the edge light fades. */
    private static final int FALL = 9;

    private static class Mask {
        Bitmap picture;
        float x, y;
    }

    private final Song song;
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
    private final Paint emoji = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint fade = new Paint();
    private final RectF box = new RectF();
    private final Rect crop = new Rect();
    private final Path path = new Path();
    private final ArrayList<String> texts = new ArrayList<>();
    private final HashMap<Integer, Bitmap> pictures = new HashMap<>();
    private final LruCache<String, Mask> masks = new LruCache<String, Mask>(20 << 20) {
        @Override protected int sizeOf(String key, Mask m) { return m.picture.getByteCount() + 200; }
    };
    private final Glass glass;
    private int era;
    private int[] ops;
    private int at;
    private int holeTop = -1, holeBottom = -1;

    /** Without a song there is only a picture: nothing to touch, no page and no lean. */
    PlayerView(Context c, Song song) {
        super(c);
        this.song = song;
        glass = new Glass(c.getResources().getDisplayMetrics().density);
        emoji.setColorFilter(TINTABLE);
        fade.setXfermode(new PorterDuffXfermode(PorterDuff.Mode.DST_IN));
    }

    /** What to draw now, see `Native.frame`. */
    int[] frame() { return Native.frame(getWidth(), getHeight(), song.position(), song.playing()); }

    private float f() { return Float.intBitsToFloat(ops[at++]); }

    private RectF area() {
        float x = f(), y = f();
        box.set(x, y, x + f(), y + f());
        return box;
    }

    @Override protected void onDraw(Canvas c) {
        if (getWidth() == 0 || getHeight() == 0) return;
        ops = frame();
        boolean moving = ops[0] != 0;
        float[] hole = song == null ? new float[] {-1, -1} : Native.hole();
        int top = Math.round(hole[0]), bottom = Math.round(hole[1]);
        if (top != holeTop || bottom != holeBottom) {
            holeTop = top;
            holeBottom = bottom;
            // Not while drawing, as it moves the page.
            post(() -> song.hole(top, bottom));
        }
        if (ops[1] != era) {
            era = ops[1];
            texts.clear();
        }
        while (texts.size() < ops[2]) texts.add(Native.text(texts.size()));
        ArrayList<Integer> used = new ArrayList<>();
        at = 3;
        glass.begin();
        replay(c, ops.length, used, false);
        pictures.keySet().retainAll(used);
        // When paused only new lyrics or covers can change the picture.
        // Only one redraw may wait, or every touch and tilt would add another one for good.
        removeCallbacks(again);
        next(moving);
    }

    void next(boolean moving) {
        if (moving) postInvalidateOnAnimation(); else postDelayed(again, 250);
    }

    final Runnable again = this::invalidate;

    /** Lets go of everything that can be made again, for when nobody is looking. */
    void forget() {
        masks.evictAll();
        pictures.clear();
    }

    // ---- the lean of the phone, for the reflections ----

    private float leanX, leanY, drawnX, drawnY;
    private boolean leaning;

    @Override protected void onWindowVisibilityChanged(int visibility) {
        super.onWindowVisibilityChanged(visibility);
        SensorManager m = (SensorManager) getContext().getSystemService(Context.SENSOR_SERVICE);
        if (m == null) return;
        m.unregisterListener(this);
        // Those who turned animations off get still reflections.
        if (song == null || visibility != VISIBLE || !android.animation.ValueAnimator.areAnimatorsEnabled()) return;
        Sensor s = m.getDefaultSensor(Sensor.TYPE_GRAVITY);
        if (s == null) s = m.getDefaultSensor(Sensor.TYPE_ACCELEROMETER);
        leaning = false;
        if (s != null) m.registerListener(this, s, SensorManager.SENSOR_DELAY_GAME);
    }

    @Override protected void onDetachedFromWindow() {
        SensorManager m = (SensorManager) getContext().getSystemService(Context.SENSOR_SERVICE);
        if (m != null) m.unregisterListener(this);
        super.onDetachedFromWindow();
    }

    @Override public void onAccuracyChanged(Sensor s, int accuracy) {}

    @Override public void onSensorChanged(SensorEvent e) {
        float x = e.values[0], y = e.values[1];
        // The sensor doesn't turn with the screen.
        switch (getDisplay() == null ? Surface.ROTATION_0 : getDisplay().getRotation()) {
            case Surface.ROTATION_90: { float t = x; x = -y; y = t; break; }
            case Surface.ROTATION_180: x = -x; y = -y; break;
            case Surface.ROTATION_270: { float t = x; x = y; y = -t; break; }
        }
        // 0 is a phone held upright and leaning back a little.
        x = Math.max(-1, Math.min(1, x / SensorManager.GRAVITY_EARTH));
        y = Math.max(-1, Math.min(1, y / SensorManager.GRAVITY_EARTH)) - .6f;
        float k = leaning ? .22f : 1;
        leaning = true;
        leanX += (x - leanX) * k;
        leanY += (y - leanY) * k;
        // A hand is never still; less than this can't be seen.
        if (Math.hypot(leanX - drawnX, leanY - drawnY) < .006) return;
        drawnX = leanX;
        drawnY = leanY;
        glass.lean(leanX, leanY);
        if (glass.shown) invalidate();
    }

    /** Draws up to `end`. The scene `below` glass has no glass of its own. */
    private void replay(Canvas c, int end, ArrayList<Integer> used, boolean below) {
        while (at < end) {
            paint.setShader(null);
            paint.setStyle(Paint.Style.FILL);
            switch (ops[at++]) {
                case 1: glyph(c); break;
                case 2: {
                    RectF r = area();
                    float radius = f();
                    paint.setColor(ops[at++]);
                    if (radius > 0) c.drawRoundRect(r, radius, radius, paint); else c.drawRect(r, paint);
                    break;
                }
                case 3: {
                    float x0 = f(), y0 = f(), x1 = f(), y1 = f();
                    paint.setStrokeWidth(f());
                    paint.setStrokeCap(Paint.Cap.ROUND);
                    paint.setColor(ops[at++]);
                    c.drawLine(x0, y0, x1, y1, paint);
                    break;
                }
                case 4: {
                    String s = texts.get(ops[at++]);
                    Paint p = Native.FACES[ops[at++]];
                    p.setColor(ops[at++]);
                    float x = f(), y = f(), size = f();
                    p.setTextSize(size);
                    c.drawText(s, x, y + size * BASELINE, p);
                    break;
                }
                case 5: used.add(cover(c)); break;
                case 6: {
                    RectF r = area();
                    paint.setColor(Color.BLACK);
                    paint.setShader(new LinearGradient(0, r.top, 0, r.bottom, ops[at++], ops[at++], Shader.TileMode.CLAMP));
                    c.drawRect(r, paint);
                    break;
                }
                case 7: icon(c); break;
                case 8: c.save(); c.clipRect(area()); break;
                case 9: c.restore(); break;
                case 10: used.add(rounded(c)); break;
                case 11: {
                    float x = f(), y = f(), r = f();
                    paint.setStyle(Paint.Style.STROKE);
                    paint.setStrokeWidth(f());
                    paint.setColor(ops[at++]);
                    c.drawCircle(x, y, r, paint);
                    break;
                }
                case 12: glow(c); break;
                case 13: {
                    RectF r = area();
                    float radius = f();
                    int tint = ops[at++];
                    float a = f();
                    if (!below) glass.pane(c, r, radius, tint, a);
                    break;
                }
                case 14: {
                    if (below) break;
                    int here = at;
                    glass.behind(c, getWidth(), getHeight(), b -> {
                        at = 3;
                        replay(b, here, used, true);
                    });
                    at = here;
                    break;
                }
                case 15: {
                    RectF r = area();
                    float radius = f(), a = f();
                    if (!below) glass.bead(c, r, radius, a);
                    break;
                }
                case 16: {
                    RectF r = area();
                    float radius = f(), x = f(), y = f(), spread = f();
                    paint.setColor(ops[at++]);
                    c.save();
                    path.reset();
                    path.addRoundRect(r, radius, radius, Path.Direction.CW);
                    c.clipPath(path);
                    c.drawCircle(x, y, spread, paint);
                    c.restore();
                    break;
                }
                case 17: {
                    float x = f(), y = f(), r = f(), n1 = f(), d1 = f(), n2 = f(), d2 = f(), turn = f();
                    paint.setColor(ops[at++]);
                    path.reset();
                    for (int i = 0; i < 120; i++) {
                        double t = i * Math.PI / 60;
                        double q = r * (1 + d1 * Math.cos(n1 * t) + d2 * Math.cos(n2 * t));
                        float px = x + (float) (q * Math.cos(t + turn)), py = y + (float) (q * Math.sin(t + turn));
                        if (i == 0) path.moveTo(px, py); else path.lineTo(px, py);
                    }
                    path.close();
                    c.drawPath(path, paint);
                    break;
                }
                case 18: {
                    float x0 = f(), x1 = f(), y = f(), high = f(), length = f(), phase = f();
                    paint.setStyle(Paint.Style.STROKE);
                    paint.setStrokeWidth(f());
                    paint.setStrokeCap(Paint.Cap.ROUND);
                    paint.setStrokeJoin(Paint.Join.ROUND);
                    paint.setColor(ops[at++]);
                    path.reset();
                    float step = Math.max(2, length / 16);
                    for (float x = x0; ; x = Math.min(x + step, x1)) {
                        // Flat at both ends, so that it meets the handle in the middle.
                        float near = Math.min(1, Math.min(x - x0, x1 - x) / (length / 2));
                        float py = y + high * near * (float) Math.sin(2 * Math.PI * ((x - x0) / length - phase));
                        if (x == x0) path.moveTo(x, py); else path.lineTo(x, py);
                        if (x >= x1) break;
                    }
                    c.drawPath(path, paint);
                    break;
                }
                case 19: {
                    RectF r = area();
                    float radius = f();
                    c.save();
                    path.reset();
                    path.addRoundRect(r, radius, radius, Path.Direction.CW);
                    c.clipPath(path);
                    break;
                }
                case 20: {
                    RectF r = area();
                    float radius = f();
                    int across = ops[at++], down = ops[at++];
                    Bitmap b = Bitmap.createBitmap(ops, at, across, across, down, Bitmap.Config.ARGB_8888);
                    at += across * down;
                    BitmapShader s = new BitmapShader(b, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP);
                    Matrix m = new Matrix();
                    m.setScale(r.width() / across, r.height() / down);
                    m.postTranslate(r.left, r.top);
                    s.setLocalMatrix(m);
                    paint.setColor(Color.BLACK);
                    paint.setShader(s);
                    c.drawRoundRect(r, radius, radius, paint);
                    paint.setShader(null);
                    break;
                }
                default: throw new IllegalStateException("unknown drawing " + ops[at - 1]);
            }
        }
    }

    /** Light along one edge of the screen: its colours run along the edge, and it fades inwards. */
    private void glow(Canvas c) {
        int edge = ops[at++];
        RectF r = area();
        float core = f();
        int[] colours = new int[ops[at++]];
        for (int i = 0; i < colours.length; i++) colours[i] = ops[at++];
        // Older versions can't combine two gradients.
        if (Build.VERSION.SDK_INT < 28) return;
        boolean level = edge == 0 || edge == 2;
        Shader along = new LinearGradient(r.left, r.top, level ? r.right : r.left, level ? r.top : r.bottom, colours, null, Shader.TileMode.CLAMP);
        int[] depth = new int[2 + FALL];
        float[] stops = new float[2 + FALL];
        depth[0] = depth[1] = Color.WHITE;
        stops[1] = core;
        for (int i = 0; i < FALL; i++) {
            float d = i / (FALL - 1f);
            depth[2 + i] = Math.round(255 * .62f * (float) Math.exp(-5 * d) * (1 - d)) << 24 | 0xFFFFFF;
            stops[2 + i] = core + (1 - core) * d;
        }
        float x0 = edge == 1 ? r.right : r.left, y0 = edge == 2 ? r.bottom : r.top;
        float x1 = edge == 1 ? r.left : edge == 3 ? r.right : x0, y1 = edge == 2 ? r.top : edge == 0 ? r.bottom : y0;
        Shader inwards = new LinearGradient(x0, y0, x1, y1, depth, stops, Shader.TileMode.CLAMP);
        paint.setColor(Color.BLACK);
        paint.setShader(new ComposeShader(along, inwards, PorterDuff.Mode.DST_IN));
        // The last pixels inwards can show up as a thin line, and are empty anyway.
        if (edge == 0) r.bottom -= 2; else if (edge == 1) r.left += 2; else if (edge == 2) r.top += 2; else r.right -= 2;
        c.drawRect(r, paint);
    }

    private void glyph(Canvas c) {
        String s = texts.get(ops[at++]);
        boolean icon = ops[at++] != 0;
        int px = ops[at++], level = ops[at++], color = ops[at++];
        float x = f(), y = f(), k = f();
        String key = px + "/" + level + (icon ? "e" : "/") + s;
        Mask m = masks.get(key);
        if (m == null) {
            m = mask(s, icon, px, level);
            masks.put(key, m);
        }
        x += m.x * k;
        y += m.y * k;
        box.set(x, y, x + m.picture.getWidth() * k, y + m.picture.getHeight() * k);
        paint.setColor(color);
        c.drawBitmap(m.picture, null, box, paint);
    }

    /** The opacity of one character, blurred. */
    private Mask mask(String s, boolean icon, int px, int level) {
        Paint p = icon ? emoji : Native.FACES[0];
        p.setTextSize(px);
        if (!icon) p.setColor(Color.WHITE);
        int pad = Math.round(PAD * px);
        int w = (int) Math.ceil(p.measureText(s)) + 2 * pad, h = (int) Math.ceil(LINE_H * px) + 2 * pad;
        Bitmap sharp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
        new Canvas(sharp).drawText(s, pad, pad + px * BASELINE, p);
        Paint soft = new Paint();
        float sigma = level / BLUR_STEPS * BLUR_MAX * px;
        // Android turns a radius into sigma = 0.577 r + 0.5.
        float radius = (sigma - 0.5f) / 0.57735f;
        if (radius > 0.1f) soft.setMaskFilter(new BlurMaskFilter(radius, BlurMaskFilter.Blur.NORMAL));
        int[] move = new int[2];
        Mask m = new Mask();
        m.picture = sharp.extractAlpha(soft, move);
        sharp.recycle();
        m.x = move[0] - pad;
        m.y = move[1] - pad;
        return m;
    }

    private Bitmap bitmap(int id) {
        Bitmap b = pictures.get(id);
        if (b != null) return b;
        int[] px = Native.picture(id);
        if (px.length < 2) return null;
        b = Bitmap.createBitmap(px, 1, px[0], px[0], (px.length - 1) / px[0], Bitmap.Config.ARGB_8888);
        pictures.put(id, b);
        return b;
    }

    /** Sets `crop` to the middle of the picture, in the shape of `r`. */
    private void fill(Bitmap b, RectF r) {
        float k = Math.max(r.width() / b.getWidth(), r.height() / b.getHeight());
        int w = Math.min(b.getWidth(), Math.round(r.width() / k)), h = Math.min(b.getHeight(), Math.round(r.height() / k));
        int x = (b.getWidth() - w) / 2, y = (b.getHeight() - h) / 2;
        crop.set(x, y, x + w, y + h);
    }

    private final Matrix place = new Matrix();

    private int rounded(Canvas c) {
        int id = ops[at++];
        RectF r = area();
        float radius = f(), alpha = f();
        Bitmap b = bitmap(id);
        if (b == null) return id;
        fill(b, r);
        // A shader keeps the corners smooth, which clipping would not.
        BitmapShader s = new BitmapShader(b, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP);
        place.setTranslate(-crop.left, -crop.top);
        place.postScale(r.width() / crop.width(), r.height() / crop.height());
        place.postTranslate(r.left, r.top);
        s.setLocalMatrix(place);
        paint.setColor(Color.BLACK);
        paint.setAlpha(Math.round(alpha * 255));
        paint.setShader(s);
        c.drawRoundRect(r, radius, radius, paint);
        paint.setShader(null);
        return id;
    }

    private int cover(Canvas c) {
        int id = ops[at++], dissolve = ops[at++];
        RectF r = area();
        int alpha = Math.round(f() * 255);
        Bitmap b = bitmap(id);
        if (b == null) return id;
        fill(b, r);
        paint.setColor(Color.BLACK);
        paint.setAlpha(alpha);
        if (dissolve == 0) {
            c.drawBitmap(b, crop, r, paint);
            return id;
        }
        int layer = c.saveLayer(r, null);
        c.drawBitmap(b, crop, r, paint);
        boolean down = dissolve == 1;
        fade.setShader(new LinearGradient(0, 0, down ? 0 : 1, down ? 1 : 0,
            new int[] {Color.BLACK, Color.BLACK, 0x80000000, 0x14000000, 0}, new float[] {0, .45f, .72f, .9f, 1}, Shader.TileMode.CLAMP));
        Matrix m = new Matrix();
        m.setScale(r.width(), r.height());
        m.postTranslate(r.left, r.top);
        fade.getShader().setLocalMatrix(m);
        c.drawRect(r, fade);
        c.restoreToCount(layer);
        return id;
    }

    private void icon(Canvas c) {
        int kind = ops[at++];
        paint.setColor(ops[at++]);
        float x = f(), y = f(), r = f();
        path.rewind();
        if (kind == 5 || kind == 6) {
            logo(c, kind == 6, x, y, r);
            return;
        }
        if (kind == 4) {
            path.addCircle(x, y, r, Path.Direction.CW);
            bite.rewind();
            bite.addCircle(x + .41f * r, y - .38f * r, .84f * r, Path.Direction.CW);
            path.op(bite, Path.Op.DIFFERENCE);
            c.drawPath(path, paint);
            return;
        }
        if (kind == 2) {
            path.addRoundRect(x - .75f * r, y - r, x - .2f * r, y + r, .12f * r, .12f * r, Path.Direction.CW);
            path.addRoundRect(x + .2f * r, y - r, x + .75f * r, y + r, .12f * r, .12f * r, Path.Direction.CW);
        } else if (kind == 1) {
            // Moved right a little: a triangle looks off centre otherwise.
            path.moveTo(x - .65f * r, y - r);
            path.lineTo(x + 1.05f * r, y);
            path.lineTo(x - .65f * r, y + r);
            path.close();
        } else {
            float d = kind == 3 ? 1 : -1;
            path.moveTo(x - d * .85f * r, y - .8f * r);
            path.lineTo(x + d * .5f * r, y);
            path.lineTo(x - d * .85f * r, y + .8f * r);
            path.close();
            float bar = x + d * .7f * r;
            path.addRect(bar - .15f * r, y - .8f * r, bar + .15f * r, y + .8f * r, Path.Direction.CW);
        }
        c.drawPath(path, paint);
    }

    private final Path bite = new Path();

    /** The services' own marks, in their own colours. */
    private void logo(Canvas c, boolean spotify, float x, float y, float r) {
        paint.setColor(spotify ? 0xFF1ED760 : 0xFFFF0000);
        c.drawCircle(x, y, r, paint);
        paint.setStyle(Paint.Style.STROKE);
        if (spotify) {
            paint.setColor(Color.BLACK);
            paint.setStrokeCap(Paint.Cap.ROUND);
            float[][] waves = {{-.58f, -.27f, .06f, -.48f, .6f, -.15f, .16f}, {-.5f, .06f, .06f, -.11f, .49f, .17f, .13f}, {-.43f, .36f, .06f, .22f, .39f, .45f, .1f}};
            for (float[] v : waves) {
                path.rewind();
                path.moveTo(x + v[0] * r, y + v[1] * r);
                path.quadTo(x + v[2] * r, y + v[3] * r, x + v[4] * r, y + v[5] * r);
                paint.setStrokeWidth(v[6] * r);
                c.drawPath(path, paint);
            }
        } else {
            paint.setColor(Color.WHITE);
            paint.setStrokeWidth(.07f * r);
            c.drawCircle(x, y, .56f * r, paint);
            paint.setStyle(Paint.Style.FILL);
            path.moveTo(x - .2f * r, y - .32f * r);
            path.lineTo(x + .34f * r, y);
            path.lineTo(x - .2f * r, y + .32f * r);
            path.close();
            c.drawPath(path, paint);
        }
        paint.setStyle(Paint.Style.FILL);
    }

    @SuppressWarnings("deprecation") // The replacement needs Android 11.
    @Override public WindowInsets onApplyWindowInsets(WindowInsets i) {
        if (Build.VERSION.SDK_INT >= 30) {
            android.graphics.Insets s = i.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
            Native.edges(s.top, s.bottom);
        } else {
            Native.edges(i.getSystemWindowInsetTop(), i.getStableInsetBottom());
        }
        invalidate();
        return i;
    }

    @Override public boolean onTouchEvent(MotionEvent e) {
        // The page lies below this view and gets the touches this one refuses.
        if (e.getAction() == MotionEvent.ACTION_DOWN && Native.through(e.getX(), e.getY())) return false;
        switch (e.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                downX = e.getX();
                downY = e.getY();
                moved = false;
                held = false;
                stopped = Native.press(downX, downY);
                removeCallbacks(hold);
                if (!stopped) postDelayed(hold, ViewConfiguration.getLongPressTimeout());
                if (speed != null) speed.recycle();
                speed = VelocityTracker.obtain();
                speed.addMovement(e);
                break;
            case MotionEvent.ACTION_MOVE:
                if (held) break;
                if (speed != null) speed.addMovement(e);
                if (!moved) moved = Math.hypot(e.getX() - downX, e.getY() - downY) > ViewConfiguration.get(getContext()).getScaledTouchSlop();
                if (moved) removeCallbacks(hold);
                if (moved && Native.drag(e.getX(), e.getY())) dragged = true;
                break;
            case MotionEvent.ACTION_UP: {
                // This finger opened a menu and chooses nothing in it.
                if (held) {
                    rest();
                    break;
                }
                float vx = 0, vy = 0;
                // A quick swipe can end far from the last movement that was reported.
                if (!moved) moved = Math.hypot(e.getX() - downX, e.getY() - downY) > ViewConfiguration.get(getContext()).getScaledTouchSlop();
                if (moved && Native.drag(e.getX(), e.getY())) dragged = true;
                if (speed != null) {
                    speed.addMovement(e);
                    speed.computeCurrentVelocity(1000);
                    vx = speed.getXVelocity();
                    vy = speed.getYVelocity();
                }
                float[] then = Native.release(dragged ? vx : 0, dragged ? vy : 0);
                if (dragged) song.tapped((int) then[0], then[1]);
                // A swipe from the edge is Android's, not a touch on a button.
                float far = (float) Math.hypot(e.getX() - downX, e.getY() - downY);
                if (!dragged && !stopped && far < 24 * getResources().getDisplayMetrics().density) {
                    float[] r = Native.tap(e.getX(), e.getY());
                    song.tapped((int) r[0], r[1]);
                    performClick();
                }
                rest();
                break;
            }
            case MotionEvent.ACTION_CANCEL:
                Native.release(Float.NaN, Float.NaN);
                rest();
                break;
        }
        invalidate();
        return true;
    }

    /// The finger stayed in one place: on a song that opens its menu.
    private void rested() {
        if (moved || !Native.hold(downX, downY)) return;
        held = true;
        Native.release(Float.NaN, Float.NaN);
        performHapticFeedback(android.view.HapticFeedbackConstants.LONG_PRESS);
        invalidate();
    }
    private final Runnable hold = this::rested;

    private void rest() {
        removeCallbacks(hold);
        dragged = false;
        if (speed != null) speed.recycle();
        speed = null;
    }

    private VelocityTracker speed;
    private boolean moved, dragged, stopped, held;
    private float downX, downY;

    @Override public boolean performClick() { return super.performClick(); }
}
