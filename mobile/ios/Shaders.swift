/// Compiled when the app starts. All positions are pixels from the top left, all colours are premultiplied.
let shaders = """
#include <metal_stdlib>
using namespace metal;

struct Item { float4 box, a, b, uv, c0, c1, clip, round, kind; };
struct Frame { float4 view, lamp; };   // width, height, one point; lamp, lean
struct Spot { float4 at [[position]]; uint id [[flat]]; };

vertex Spot corner(uint v [[vertex_id]], uint i [[instance_id]], const device Item *items [[buffer(0)]], constant Frame &f [[buffer(1)]]) {
  const device Item &m = items[i];
  float2 p = clamp(mix(m.box.xy, m.box.zw, float2(v & 1, v >> 1)), m.clip.xy, m.clip.zw);
  float2 q = p / f.view.xy * 2.0 - 1.0;
  return {float4(q.x, -q.y, 0, 1), i};
}

// How far p lies outside the rounded box r.
static float outside(float2 p, float4 r, float radius) {
  float2 d = abs(p - (r.xy + r.zw) * 0.5) - (r.zw - r.xy) * 0.5 + radius;
  return length(max(d, 0.0)) + min(max(d.x, d.y), 0.0) - radius;
}
static float inside(float far) { return clamp(0.5 - far, 0.0, 1.0); }

static float dissolve(float t) {
  if (t < 0.45) return 1.0;
  if (t < 0.72) return mix(1.0, 0.5, (t - 0.45) / 0.27);
  if (t < 0.9) return mix(0.5, 0.08, (t - 0.72) / 0.18);
  return mix(0.08, 0.0, min((t - 0.9) / 0.1, 1.0));
}

// a: from, to, middle, height; b: length, phase
static float swell(float x, float4 a, float4 b) {
  // Flat at both ends, so that it meets the handle in the middle.
  float near = clamp(min(x - a.x, a.y - x) / (b.x * 0.5), 0.0, 1.0);
  return a.z + a.w * near * sin(2.0 * M_PI_F * ((x - a.x) / b.x - b.y));
}

fragment float4 colour(Spot s [[stage_in]], const device Item *items [[buffer(0)]], constant Frame &f [[buffer(1)]], texture2d<float> tex [[texture(0)]]) {
  constexpr sampler smooth(filter::linear, mip_filter::linear, address::clamp_to_edge);
  const device Item &m = items[s.id];
  float2 p = s.at.xy;
  float4 a = m.a, b = m.b;
  float4 out = 0;
  int kind = int(m.kind.x);
  // Read outside the branches, because the level of detail needs its neighbours.
  float2 size = max(a.zw - a.xy, 0.001);
  float2 part = (p - a.xy) / size;
  float4 seen = tex.sample(smooth, mix(m.uv.xy, m.uv.zw, part));
  switch (kind) {
  case 0:   // rounded box, from one colour down to another
    out = mix(m.c0, m.c1, clamp(part.y, 0.0, 1.0)) * inside(outside(p, a, b.x));
    break;
  case 1: { // line with round ends
    float2 d = a.zw - a.xy, q = p - a.xy;
    float t = clamp(dot(q, d) / max(dot(d, d), 1e-6), 0.0, 1.0);
    out = m.c0 * inside(length(q - d * t) - b.x);
    break;
  }
  case 2:   // ring
    out = m.c0 * inside(abs(length(p - a.xy) - a.z) - a.w);
    break;
  case 3:   // circle spreading in a rounded box
    out = m.c0 * inside(outside(p, a, b.x)) * inside(length(p - b.yz) - b.w);
    break;
  case 4: { // blob
    float2 q = p - a.xy;
    float far = max(length(q), 1e-3), t = atan2(q.y, q.x) - a.w;
    float r = a.z * (1.0 + b.y * cos(b.x * t) + b.w * cos(b.z * t));
    float slope = a.z * (b.x * b.y * sin(b.x * t) + b.z * b.w * sin(b.z * t)) / far;
    out = m.c0 * inside((far - r) / sqrt(1.0 + slope * slope));
    break;
  }
  case 5: { // wave
    float x = clamp(p.x, a.x, a.y), y = swell(x, a, b);
    float slope = (swell(x + 0.5, a, b) - swell(x - 0.5, a, b));
    float far = p.x == x ? abs(p.y - y) / sqrt(1.0 + slope * slope) : length(p - float2(x, y));
    out = m.c0 * inside(far - b.z);
    break;
  }
  case 6:   // opacity from a picture
    out = m.c0 * seen.r;
    break;
  case 7: { // picture with straight colours
    float k = b.y * inside(outside(p, a, b.x)) * seen.a;
    if (b.z > 0.5) k *= dissolve(b.z < 1.5 ? part.y : part.x);
    out = float4(seen.rgb * k, k);
    break;
  }
  case 8:   // premultiplied picture
    out = seen * b.y;
    break;
  case 9: { // light along an edge
    float t = b.y < 0.5 ? part.y : b.y < 1.5 ? 1.0 - part.x : b.y < 2.5 ? 1.0 - part.y : part.x;
    float along = (b.y < 0.5 || (b.y > 1.5 && b.y < 2.5)) ? p.x : p.y;
    float d = clamp((t - b.x) / max(1.0 - b.x, 1e-3), 0.0, 1.0);
    float k = t < b.x ? 1.0 : 0.62 * exp(-5.0 * d) * (1.0 - d);
    out = mix(m.c0, m.c1, clamp((along - b.z) / max(b.w - b.z, 1e-3), 0.0, 1.0)) * k;
    break;
  }
  case 10:    // glass: bends the light near its edge like a lens
  case 11: {  // what glass reflects
    float2 q = p - (a.xy + a.zw) * 0.5;
    float2 d = abs(q) - size * 0.5 + b.x;
    float far = length(max(d, 0.0)) + min(max(d.x, d.y), 0.0) - b.x;
    float2 n = (d.x > 0.0 && d.y > 0.0) ? normalize(d) : (d.x > d.y ? float2(1, 0) : float2(0, 1));
    n *= float2(q.x < 0.0 ? -1.0 : 1.0, q.y < 0.0 ? -1.0 : 1.0);
    if (kind == 10) {
      float e = clamp(1.0 + far / b.y, 0.0, 1.0);
      float bend = 1.0 - sqrt(max(1.0 - e * e, 0.0));
      float2 at = clamp(p - n * bend * b.y * 1.6, a.xy + 0.5, a.zw - 0.5);
      float3 c = tex.sample(smooth, at / f.view.xy, level(0)).rgb;
      c = max(mix(float3(dot(c, float3(0.3, 0.59, 0.11))), c, 1.4), 0.0);
      c = mix(c, m.c0.rgb, m.c0.a);
      c = min(c + e * e * e * 0.05, 1.0);
      float k = inside(far) * b.z;
      out = float4(c * k, k);
    } else {
      float2 lamp = f.lamp.xy, lean = f.lamp.zw;
      float line = f.view.z, bead = b.w;
      float light = dot(n, lamp), to = max(light, 0.0), off = max(-light, 0.0);
      float2 k = q / (size * 0.5);
      float g = k.x - lean.x * 1.8;
      float glint = exp(-5.0 * g * g) * abs(n.y);
      float rim = smoothstep(-2.0 * line, -0.5 * line, far) * (0.10 + 0.34 * to * to + 0.20 * off * off + 0.40 * glint);
      float h = k.x + k.y * 0.3 - lean.x * 2.2 - lean.y * 0.8;
      float sheen = exp(-7.0 * h * h) * mix(0.05, 0.16, bead);
      float e = clamp(1.0 + far / (min(size.x, size.y) * 0.5), 0.0, 1.0);
      float ball = bead * e * e * (0.10 + 0.55 * to * to * to + 0.28 * off * off * off);
      out = float4(clamp(rim + sheen + ball, 0.0, 1.0) * inside(far) * b.z);
    }
    break;
  }
  }
  if (m.kind.y >= 0.0) out *= inside(outside(p, m.round, m.kind.y));
  return out;
}

// ---- the blurred copy behind the glass, a quarter as wide ----

struct Flat { float4 at [[position]]; float2 uv; };
vertex Flat whole(uint v [[vertex_id]]) {
  float2 p = float2((v << 1) & 2, v & 2);
  return {float4(p * 2.0 - 1.0, 0, 1), float2(p.x, 1.0 - p.y)};
}
fragment float4 shrink(Flat s [[stage_in]], texture2d<float> tex [[texture(0)]]) {
  constexpr sampler smooth(filter::linear, address::clamp_to_edge);
  float2 d = 1.0 / float2(tex.get_width(), tex.get_height());
  return 0.25 * (tex.sample(smooth, s.uv + d) + tex.sample(smooth, s.uv - d) + tex.sample(smooth, s.uv + float2(d.x, -d.y)) + tex.sample(smooth, s.uv + float2(-d.x, d.y)));
}
fragment float4 soften(Flat s [[stage_in]], constant float4 &way [[buffer(0)]], texture2d<float> tex [[texture(0)]]) {
  constexpr sampler smooth(filter::linear, address::clamp_to_edge);
  int reach = int(ceil(way.z * 2.5));
  float4 sum = 0;
  float all = 0;
  for (int i = -reach; i <= reach; i++) {
    float k = exp(-0.5 * float(i * i) / (way.z * way.z));
    sum += k * tex.sample(smooth, s.uv + way.xy * float(i));
    all += k;
  }
  return sum / all;
}
"""
