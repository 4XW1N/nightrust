package com.nightrust.player;

import android.graphics.*;
import android.os.Build;
import java.util.ArrayList;

/**
 * Panes of glass over what is drawn below them. All panes of a frame look at the same snapshot, so
 * none of them shows another pane. Blur needs Android 12 and bent light Android 13; before that
 * panes are nearly solid.
 */
class Glass {
    interface Scene { void draw(Canvas c); }

    /** Bends the light near the edge like a lens, adds colour and rounds the corners. */
    private static final String LENS =
        "uniform shader content;" +
        "uniform float2 size;" +
        "uniform float radius;" +
        "uniform float depth;" +
        "uniform float4 tint;" +
        "uniform float fade;" +
        "half4 main(float2 p) {" +
        "  float2 q = p - size * 0.5;" +
        "  float2 d = abs(q) - size * 0.5 + radius;" +
        "  float far = length(max(d, 0.0)) + min(max(d.x, d.y), 0.0) - radius;" +
        "  float2 n = (d.x > 0.0 && d.y > 0.0) ? normalize(d) : (d.x > d.y ? float2(1, 0) : float2(0, 1));" +
        "  n *= float2(q.x < 0.0 ? -1.0 : 1.0, q.y < 0.0 ? -1.0 : 1.0);" +
        "  float e = clamp(1.0 + far / depth, 0.0, 1.0);" +
        "  float bend = 1.0 - sqrt(max(1.0 - e * e, 0.0));" +
        "  float2 at = clamp(p - n * bend * depth * 1.6, float2(0.5), size - 0.5);" +
        "  float3 c = float3(content.eval(at).rgb);" +
        "  float grey = dot(c, float3(0.3, 0.59, 0.11));" +
        "  c = max(mix(float3(grey), c, 1.4), 0.0);" +
        "  c = mix(c, tint.rgb, tint.a);" +
        "  c = min(c + e * e * e * 0.05, 1.0);" +
        "  float cover = clamp(0.5 - far, 0.0, 1.0) * fade;" +
        "  return half4(half3(c * cover), half(cover));" +
        "}";

    /**
     * What the glass reflects: a bright rim towards the lamp, a glint that runs along it and a soft
     * sheen across. `lean` is how the phone is held. A bead is round, so it shines more.
     */
    private static final String SHINE =
        "uniform float2 size;" +
        "uniform float radius;" +
        "uniform float line;" +
        "uniform float fade;" +
        "uniform float2 lamp;" +
        "uniform float2 lean;" +
        "uniform float bead;" +
        "half4 main(float2 p) {" +
        "  float2 q = p - size * 0.5;" +
        "  float2 d = abs(q) - size * 0.5 + radius;" +
        "  float far = length(max(d, 0.0)) + min(max(d.x, d.y), 0.0) - radius;" +
        "  float2 n = (d.x > 0.0 && d.y > 0.0) ? normalize(d) : (d.x > d.y ? float2(1, 0) : float2(0, 1));" +
        "  n *= float2(q.x < 0.0 ? -1.0 : 1.0, q.y < 0.0 ? -1.0 : 1.0);" +
        "  float light = dot(n, lamp);" +
        "  float to = max(light, 0.0), off = max(-light, 0.0);" +
        "  float2 k = q / (size * 0.5);" +
        "  float g = k.x - lean.x * 1.8;" +
        "  float glint = exp(-5.0 * g * g) * abs(n.y);" +
        "  float rim = smoothstep(-2.0 * line, -0.5 * line, far) * (0.10 + 0.34 * to * to + 0.20 * off * off + 0.40 * glint);" +
        "  float s = k.x + k.y * 0.3 - lean.x * 2.2 - lean.y * 0.8;" +
        "  float sheen = exp(-7.0 * s * s) * mix(0.05, 0.16, bead);" +
        "  float e = clamp(1.0 + far / (min(size.x, size.y) * 0.5), 0.0, 1.0);" +
        "  float ball = bead * e * e * (0.10 + 0.55 * to * to * to + 0.28 * off * off * off);" +
        "  float a = clamp(rim + sheen + ball, 0.0, 1.0) * clamp(0.5 - far, 0.0, 1.0) * fade;" +
        "  return half4(half(a));" +
        "}";

    private static class Pane {
        final RenderNode node = new RenderNode("glass");
        RuntimeShader lens;
        /** What the effect was made for. */
        float[] made;
    }

    private final float dp;
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Path shape = new Path();
    private final RectF box = new RectF();
    private final ArrayList<Pane> panes = new ArrayList<>();
    private RenderNode below;
    private int next;
    private boolean ready;
    private RuntimeShader shine;
    private float leanX, leanY, lampX = -.5f, lampY = -.866f;
    /** Whether the last picture had glass in it. */
    boolean shown;

    /** How far the phone leans to the side and back, each about -1..1. The lamp stays in the room. */
    void lean(float x, float y) {
        leanX = x;
        leanY = y;
        double turn = Math.toRadians(-120 + 110 * x + 50 * y);
        lampX = (float) Math.cos(turn);
        lampY = (float) Math.sin(turn);
    }

    Glass(float dp) { this.dp = dp; }

    void begin() {
        next = 0;
        ready = false;
        shown = false;
    }

    /** Keeps the scene for the panes that follow. */
    void behind(Canvas c, int w, int h, Scene scene) {
        ready = Build.VERSION.SDK_INT >= 31 && c.isHardwareAccelerated();
        if (!ready) return;
        // The panes drawn so far still show the earlier snapshot.
        below = new RenderNode("below glass");
        below.setPosition(0, 0, w, h);
        Canvas b = below.beginRecording();
        try { scene.draw(b); } finally { below.endRecording(); }
    }

    void pane(Canvas c, RectF r, float radius, int tint, float fade) {
        if (fade <= 0 || r.width() < 2 || r.height() < 2) return;
        box.set(Math.round(r.left), Math.round(r.top), Math.round(r.right), Math.round(r.bottom));
        radius = Math.min(radius, Math.min(box.width(), box.height()) / 2);
        shown = true;
        if (!ready) {
            solid(c, radius, tint, fade);
            return;
        }
        if (next == panes.size()) panes.add(new Pane());
        Pane p = panes.get(next++);
        int w = (int) box.width(), h = (int) box.height();
        p.node.setPosition(0, 0, w, h);
        float[] want = {w, h, radius, tint, fade};
        if (!java.util.Arrays.equals(want, p.made)) {
            p.made = want;
            p.node.setRenderEffect(effect(p, w, h, radius, tint, fade));
        }
        Canvas n = p.node.beginRecording();
        try {
            n.translate(-box.left, -box.top);
            n.drawRenderNode(below);
        } finally { p.node.endRecording(); }
        c.save();
        c.translate(box.left, box.top);
        if (Build.VERSION.SDK_INT >= 33) {
            c.drawRenderNode(p.node);
        } else {
            p.node.setAlpha(fade);
            shape.rewind();
            shape.addRoundRect(0, 0, w, h, radius, radius, Path.Direction.CW);
            c.clipPath(shape);
            c.drawRenderNode(p.node);
        }
        c.restore();
        if (Build.VERSION.SDK_INT < 33) {
            paint.setStyle(Paint.Style.FILL);
            paint.setColor(tint);
            paint.setAlpha(Math.round(Color.alpha(tint) * fade));
            c.drawRoundRect(box, radius, radius, paint);
        }
        shine(c, radius, fade, false);
    }

    /** A small clear drop, such as the knob of a slider. What lies below it is drawn by the caller. */
    void bead(Canvas c, RectF r, float radius, float fade) {
        if (fade <= 0 || r.width() < 2 || r.height() < 2) return;
        box.set(r);
        shown = true;
        shine(c, Math.min(radius, Math.min(r.width(), r.height()) / 2), fade, true);
    }

    private void shine(Canvas c, float radius, float fade, boolean bead) {
        if (Build.VERSION.SDK_INT < 33 || !c.isHardwareAccelerated()) {
            rim(c, radius, fade);
            return;
        }
        if (shine == null) shine = new RuntimeShader(SHINE);
        shine.setFloatUniform("size", box.width(), box.height());
        shine.setFloatUniform("radius", radius);
        shine.setFloatUniform("line", dp);
        shine.setFloatUniform("fade", fade);
        shine.setFloatUniform("lamp", lampX, lampY);
        shine.setFloatUniform("lean", leanX, leanY);
        shine.setFloatUniform("bead", bead ? 1 : 0);
        paint.setStyle(Paint.Style.FILL);
        paint.setColor(Color.BLACK);
        paint.setShader(shine);
        c.save();
        c.translate(box.left, box.top);
        c.drawRect(0, 0, box.width(), box.height(), paint);
        c.restore();
        paint.setShader(null);
    }

    private RenderEffect effect(Pane p, int w, int h, float radius, int tint, float fade) {
        RenderEffect blur = RenderEffect.createBlurEffect(9 * dp, 9 * dp, Shader.TileMode.MIRROR);
        if (Build.VERSION.SDK_INT < 33) return blur;
        if (p.lens == null) p.lens = new RuntimeShader(LENS);
        p.lens.setFloatUniform("size", w, h);
        p.lens.setFloatUniform("radius", radius);
        p.lens.setFloatUniform("depth", Math.max(1, Math.min(16 * dp, Math.min(w, h) * .5f)));
        p.lens.setFloatUniform("tint", Color.red(tint) / 255f, Color.green(tint) / 255f, Color.blue(tint) / 255f, Color.alpha(tint) / 255f);
        p.lens.setFloatUniform("fade", fade);
        return RenderEffect.createChainEffect(RenderEffect.createRuntimeShaderEffect(p.lens, "content"), blur);
    }

    /** Without blur, whatever is below must not disturb the text on the pane. */
    private void solid(Canvas c, float radius, int tint, float fade) {
        paint.setStyle(Paint.Style.FILL);
        paint.setColor(tint);
        paint.setAlpha(Math.round(Math.max(235, Color.alpha(tint)) * fade));
        c.drawRoundRect(box, radius, radius, paint);
        shine(c, radius, fade, false);
    }

    /** The rim alone, for versions without shaders of our own. */
    private void rim(Canvas c, float radius, float fade) {
        paint.setStyle(Paint.Style.STROKE);
        paint.setStrokeWidth(dp);
        paint.setColor(Color.BLACK);
        paint.setAlpha(Math.round(255 * fade));
        float x = lampX * box.width() / 2, y = lampY * box.height() / 2;
        paint.setShader(new LinearGradient(box.centerX() + x, box.centerY() + y, box.centerX() - x, box.centerY() - y,
            new int[] {0x70FFFFFF, 0x1CFFFFFF, 0x48FFFFFF}, null, Shader.TileMode.CLAMP));
        box.inset(dp / 2, dp / 2);
        c.drawRoundRect(box, radius, radius, paint);
        paint.setShader(null);
    }
}
