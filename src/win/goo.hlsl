// The goo, drawn on the graphics card: a port of swipely's goo shader (`res/raw/goo.agsl`), line by
// line, for the one shape oryx draws, the frame. Its functions, names and constants are swipely's; only
// what tells a frame from a dot differs, each marked "Frame:":
//  - The shape's distance is read from the frame's own distance field (fieldBuf), not worked out from
//    swipely's list of shapes, so there is no panel, no other accent, no ring, no hole and no soft
//    glow: the frame is one accent, the liquid's own (ow 1), drawn on its own (part 0).
//  - The liquid's grid reaches (reachCells.xy) radii each way, its cells reachCells.zw across and down,
//    as the shared engine's fluid has it for a shape of any size (swipely's dot: both its reach and
//    flowN). Its sparkles' grid is glint.xy cells of glint.z radii.
//  - The dome's middle [ce] (where gelLit leans its normal and Finger dim reads its side) is the
//    nearest point of the frame's spine, the rectangle its round ends are drawn round (spine): a dot's
//    is its centre. The surface pattern stays round the liquid's middle (flowK.xy), as on the dot.
// `main` draws one pixel a thread, into outTex as blue, green, red, alpha (not premultiplied).

cbuffer Goo : register(b0) {
    float4 fxAB;        // fxA.x (the skin's optical depth along the limb), fxA.y (edge bloom), fxB (finger dim), dotSoft (px)
    float4 fxFk;        // fxF.xy (the finger, px), k (how far shapes melt, px), fullness
    float4 lightCol;    // the lamp's colour, its alpha how bright
    float4 lamp;        // where it stands (xyz), the room's light (w)
    float4 emitCloud;   // emitCol.rgb, cloud
    float4 clrThk;      // clr, thk.x, thk.y, glowOver
    float4 lqG;
    float4 edgeGel;     // edgeN.xy, gelM.xy
    float4 skinSurfF;   // skinK.xy, surfF.xy
    float4 surf;
    float4 surfMAge;    // surfM.xyz, flowAge
    float4 surfKLiqK;   // surfK.xy, liqK.xy
    float4 surfD;
    float4 surfW;
    float4 flowK;       // the liquid's middle (px), its radius (px); w: whether the liquid's maps are bound
    float4 flowS;       // flowS.x (sparkles' brightness), flowS.y (their size); zw unused
    float4 reachCells;  // Frame: the liquid's reach each way (radii), and its cells across and down
    float4 glint;       // Frame: the sparkles' cells across and down, a cell's size (radii); w unused
    float4 flakeHgt;    // flake.xyz, unused
    float4 hgtSize;     // hgtK.xy, the picture's pixels across and down
    float4 accent;      // the frame's colour (rgb, alpha: how solid its water is)
    float4 skinA;       // sa (Skin glow), ia (its shell, px), the frame's half width (px: its rr and wl), pa
    float4 glowCol;     // ga: the skin glow's colour
    float4 spine;       // Frame: the rectangle its round ends are drawn round (left, top, right, bottom, px)
};

StructuredBuffer<float2> fieldBuf : register(t0);   // distance inside the edge, px, a pixel
Texture2D<float4> glintMap : register(t1);
Texture2D<float4> liqMap : register(t2);
Texture2D<float4> inkMap : register(t3);           // premultiplied, as Android's bitmaps are
Texture2D<float4> hgtMap : register(t4);
SamplerState linearClamp : register(s0);

RWTexture2D<unorm float4> outTex : register(u0);

#define fxA fxAB.xy
#define fxB fxAB.z
#define dotSoft fxAB.w
#define fxF fxFk.xy
#define k fxFk.z
#define fullness fxFk.w
#define emitCol emitCloud.rgb
#define cloud emitCloud.w
#define clr clrThk.x
#define thk clrThk.yz
#define glowOver clrThk.w
#define edgeN edgeGel.xy
#define gelM edgeGel.zw
#define skinK skinSurfF.xy
#define surfF skinSurfF.zw
#define surfM surfMAge.xyz
#define flowAge surfMAge.w
#define surfK surfKLiqK.xy
#define liqK surfKLiqK.zw
#define flake flakeHgt.xyz
#define hgtK hgtSize.xy

static const float AC_MIN = 0.001;
static const float DYE_SHARE = 0.99752125;
static const float EDGE = 0.08;
static const float GLOW_DYE = 1.0;
static const float LIQ_CATCH = 0.8;

// Frame: the maps, read as swipely's `.eval` reads them (in their own pixels, texel centres at .5).
float4 evalMap(Texture2D<float4> map, float2 g) {
    float w, h;
    map.GetDimensions(w, h);
    return map.SampleLevel(linearClamp, g / float2(w, h), 0.0);
}

// Frame: the liquid's cells across (x) and down (y), and its reach each way (radii).
float2 flowN2() { return reachCells.zw; }
float2 reach2() { return reachCells.xy; }

// Frame: a place in radii from the liquid's middle, as a place on its grid (swipely's
// (q + flowS.z) * (0.5 * flowN / flowS.z) + 1, a way at a time), held inside it.
float2 gridAt(float2 q) {
    float2 g = (q + reach2()) * (0.5 * flowN2() / reach2()) + 1.0;
    return clamp(g, 0.5, flowN2() + 1.5);
}

// Frame: a cell's size, radii (2 reach / flowN, the same both ways).
float cellR() { return 2.0 * reach2().x / max(flowN2().x, 1.0); }

// Frame: the frame's distance at p (negative inside), px, between its pixels.
float fieldAt(float2 p) {
    float2 sz = hgtSize.zw;
    float2 c = clamp(p - 0.5, 0.0, sz - 1.0);
    float2 f = floor(c);
    float2 t = c - f;
    uint w = (uint)sz.x;
    uint x0 = (uint)f.x;
    uint y0 = (uint)f.y;
    uint x1 = min(x0 + 1, w - 1);
    uint y1 = min(y0 + 1, (uint)sz.y - 1);
    float a = lerp(fieldBuf[y0 * w + x0].x, fieldBuf[y0 * w + x1].x, t.x);
    float b = lerp(fieldBuf[y1 * w + x0].x, fieldBuf[y1 * w + x1].x, t.x);
    return -lerp(a, b, t.y);
}

// How much of a pixel at distance d from an edge is inside it: antialiased, or blurred over s px.
float cover(float d, float s) {
    if (s > 1.0) return 1.0 - smoothstep(-s * 0.5, s * 0.5, d);
    return clamp(0.5 - d, 0.0, 1.0);
}

float4 over(float4 dst, float4 c, float cov) {
    float a = c.a * cov;
    return float4(c.rgb * a, a) + dst * (1.0 - a);
}

// Frame: [accentTaps], the frame's field at the four points [e] right, left, below and above p.
float4 accentTaps(float2 p, float e, float r) {
    return float4(fieldAt(p + float2(e, 0.0)), fieldAt(p - float2(e, 0.0)), fieldAt(p + float2(0.0, e)), fieldAt(p - float2(0.0, e)));
}

// A hash of a cell, 0..1 (no sine: steady on half floats).
float hash21(float2 p) {
    float3 q = frac(float3(p.x, p.y, p.x) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return frac((q.x + q.y) * q.z);
}

// Smooth value noise, 0..1.
float vnoise(float2 p) {
    float2 i = floor(p);
    float2 f = frac(p);
    float2 w = f * f * (3.0 - 2.0 * f);
    return lerp(lerp(hash21(i), hash21(i + float2(1.0, 0.0)), w.x),
        lerp(hash21(i + float2(0.0, 1.0)), hash21(i + float2(1.0, 1.0)), w.x), w.y);
}

// The scattered point of cell [c], drifting round the cell's middle over time [tm].
float2 cellPoint(float2 c, float tm) {
    float a = hash21(c);
    float b = hash21(c + 17.3);
    return c + 0.5 + 0.3 * float2(sin(tm * (0.6 + 0.5 * a) + 6.283 * b), cos(tm * (0.5 + 0.5 * b) + 6.283 * a));
}

// Caustics' light at q, 0..1.
float causticAt(float2 q, float tm) {
    float2 i = q;
    float c = 0.0;
    for (int n = 0; n < 4; n++) {
        float t = tm * (1.0 - 3.5 / float(n + 1));
        i = q + float2(cos(t - i.x) + sin(t + i.y), sin(t - i.y) + cos(t + i.x));
        c += 1.0 / length(float2(q.x / (sin(i.x + t) / 0.005), q.y / (cos(i.y + t) / 0.005)));
    }
    c = 1.17 - pow(abs(c / 4.0), 1.4);
    return clamp(pow(abs(c), 8.0), 0.0, 1.0);
}

// Flow's height at q: bands of marbled liquid, warped by slow noise, drifting.
float flowAt(float2 q, float tm) {
    float2 w = float2(vnoise(q * 0.9 + float2(tm * 0.35, 0.0)), vnoise(q * 0.9 + float2(5.2, -tm * 0.3)));
    return sin((q.x * 0.7 + q.y * 0.4 + 3.0 * (w.x + w.y)) * 2.2 + tm * 0.8);
}

// The surface at u, [kind] as surf.x, at time [tm]; [fv] the finger from p in the same units.
// xy: its slope; z: light it throws itself (caustics), else 0.
float3 surfaceAt(float kind, float2 u, float tm, float2 fv) {
    float2 g = 0.0;
    float shine = 0.0;
    if (kind < 1.5) {
        float2 d1 = float2(0.8, 0.6);
        float2 d2 = float2(-0.5, 0.87);
        float2 d3 = float2(0.28, -0.96);
        g += d1 * (0.05 * 6.0) * cos(dot(u, d1) * 6.0 + tm * 1.7);
        g += d2 * (0.04 * 8.0) * cos(dot(u, d2) * 8.0 - tm * 2.1);
        g += d3 * (0.03 * 11.0) * cos(dot(u, d3) * 11.0 + tm * 2.6);
    } else if (kind < 2.5) {
        float2 q = u * 16.0;
        float2 m1 = float2(tm * 0.9, tm * 0.4);
        float2 m2 = float2(-tm * 0.5, tm * 0.8);
        float h = vnoise(q + m1) * 0.6 + vnoise(q * 1.6 + m2) * 0.4;
        float hx = vnoise(q + m1 + float2(0.35, 0.0)) * 0.6 + vnoise((q + float2(0.35, 0.0)) * 1.6 + m2) * 0.4;
        float hy = vnoise(q + m1 + float2(0.0, 0.35)) * 0.6 + vnoise((q + float2(0.0, 0.35)) * 1.6 + m2) * 0.4;
        g = float2(hx - h, hy - h) * 1.6;
    } else if (kind < 4.5) {
        float2 q = u * (kind < 3.5 ? 3.2 : 2.6);
        float2 c = floor(q);
        float b1 = 1e5;
        float b2 = 1e5;
        float2 v1 = 0.0;
        float2 v2 = 0.0;
        for (int j = -1; j <= 1; j++) {
            for (int i = -1; i <= 1; i++) {
                float2 v = q - cellPoint(c + float2(float(i), float(j)), tm);
                float dd = dot(v, v);
                if (dd < b1) {
                    b2 = b1;
                    v2 = v1;
                    b1 = dd;
                    v1 = v;
                } else if (dd < b2) {
                    b2 = dd;
                    v2 = v;
                }
            }
        }
        if (kind < 3.5) {
            g = v1 * 0.9;
        } else {
            float l1 = sqrt(b1);
            float l2 = sqrt(b2);
            float wall = exp(-(l2 - l1) * 7.0);
            g = -7.0 * wall * (v2 / max(l2, 0.001) - v1 / max(l1, 0.001)) * 0.06;
        }
    } else if (kind < 5.5) {
        float2 q = u * 3.0 + 20.0;
        float t = tm * 0.5 + 23.0;
        float c = causticAt(q, t);
        float e = 0.04;
        g = float2(causticAt(q + float2(e, 0.0), t) - c, causticAt(q + float2(0.0, e), t) - c) / e * 0.012;
        shine = (c - 0.12) * 0.9;
    } else if (kind < 6.5) {
        float2 q = u * 2.5;
        float e = 0.05;
        float h = flowAt(q, tm);
        g = float2(flowAt(q + float2(e, 0.0), tm) - h, flowAt(q + float2(0.0, e), tm) - h) / e * 0.1;
    } else {
        float2 q = u * 4.0 + float2(0.0, tm * 0.7);
        float2 c = floor(q);
        float best = 0.0;
        for (int j = -1; j <= 1; j++) {
            for (int i = -1; i <= 1; i++) {
                float2 cell = c + float2(float(i), float(j));
                float a = hash21(cell);
                float b = hash21(cell + 31.7);
                if (b < 0.35) continue;
                float rad = 0.16 + 0.22 * a;
                float2 pt = cell + 0.5 + float2(0.25 * (a - 0.5) + 0.08 * sin(tm * 2.3 + 6.283 * b), 0.2 * (b - 0.5));
                float2 v = q - pt;
                float h2 = rad * rad - dot(v, v);
                if (h2 > best) {
                    best = h2;
                    g = -v / sqrt(h2 + rad * rad * 0.08) * 0.35;
                }
            }
        }
    }
    float l = length(fv);
    if (l > 0.001 && l < 50.0) {
        float ph = l * 10.0 - surfK.y * 7.0;
        float env = exp(-l * 0.9);
        g += fv / l * (10.0 * cos(ph) - 0.9 * sin(ph)) * env * 0.05;
    }
    return float3(g, shine);
}

static const float SKY_FLAT = 0.2925;

// The particles at q (radii from the liquid's middle), [size] big: see swipely's particleGlints.
// Frame: its grid is glint.xy cells of glint.z radii, from the liquid's reach each way.
float2 particleGlints(float2 q, float size, float a2) {
    float cs = glint.z;
    float2 c0 = floor((q + reach2()) / cs);
    float r0 = 0.035 * size;
    float r = max(r0, 1.5 / max(flowK.z, 1.0));
    float dim = (r0 * r0) / (r * r);
    float n = clamp(ceil(1.7 * r / cs + 0.5), 1.0, 3.0);
    float rho = min(1.7 * r, (n - 0.5) * cs);
    float2 best = 0.0;
    for (int j = -3; j <= 3; j++) {
        if (abs(float(j)) > n) continue;
        for (int i = -3; i <= 3; i++) {
            if (abs(float(i)) > n) continue;
            float2 c = c0 + float2(float(i), float(j));
            if (c.x < 0.0 || c.y < 0.0 || c.x > glint.x - 1.0 || c.y > glint.y - 1.0) continue;
            float4 t = glintMap.Load(int3((int)c.x, (int)c.y, 0));
            if (t.b <= 0.0) continue;
            float2 dv = q - ((c + t.rg * 2.0 - 0.5) * cs - reach2());
            float d2 = dot(dv, dv);
            float w = max(1.0 - d2 / (rho * rho), 0.0);
            float spot = exp(-2.0 * d2 / (r * r)) * w * w;
            if (spot <= best.x) continue;
            float nh = cos((1.0 - (t.b * 255.0 - 1.0) / 254.0) * 3.14159265);
            float qq = nh * nh * (a2 - 1.0) + 1.0;
            float lobe = nh > 0.0 ? a2 / max(qq, 0.0001) : 0.0;
            best = float2(spot, lobe * lobe + SKY_FLAT);
        }
    }
    return float2(dim * best.x, best.y);
}

// One cell of the dye map (its texel centre [c]) as dye.
float4 dyeTap(float2 c) {
    float4 dm = evalMap(inkMap, clamp(c, 0.5, flowN2() + 1.5));
    float a = clamp(dm.a, 0.0, 1.0);
    if (a < 0.003) return 0.0;
    float q = -log(1.0 - a * DYE_SHARE);
    return float4(-log(clamp(dm.rgb / a, 0.004, 1.0)) * q, q);
}

// The water's dye at g (the dye map's cells), as a body colour.
float4 dyeAt(float2 g, float3 none) {
    float2 b = floor(g - 0.5) + 0.5;
    float2 f = g - b;
    float4 d = lerp(lerp(dyeTap(b), dyeTap(b + float2(1.0, 0.0)), f.x),
        lerp(dyeTap(b + float2(0.0, 1.0)), dyeTap(b + float2(1.0, 1.0)), f.x), f.y);
    if (d.w < 0.0005) return float4(none, 0.0);
    return float4(exp(-d.xyz / d.w), clamp((1.0 - exp(-d.w)) / DYE_SHARE, 0.0, 1.0));
}

static const float LAMP_Z0 = 0.66063;
static const float LAMP_FLAT = 0.75071;

float3 halfV() {
    return normalize(lamp.xyz + float3(0.0, 0.0, 1.0));
}

float lampFlat(float wr) {
    return (max(lamp.z, LAMP_Z0) + wr) / (1.0 + wr);
}

float lampShare(float wr) {
    float lt = clamp(lightCol.a, 0.0, 1.0);
    float lf = lampFlat(wr);
    return lt * (0.08 + lf) / (0.08 + lt * lf);
}

float surfaceLight(float3 sf, float str, float3 l) {
    float3 nd3 = normalize(float3(-sf.xy * str * 1.4, 1.0));
    return str * ((dot(nd3, l) - l.z) * 1.6 + sf.z);
}

float3 toLin(float3 c) {
    return pow(max(c, 0.0), 2.2);
}

float3 toSrgb(float3 c) {
    return pow(max(c, 0.0), 0.4545455);
}

float lampLight(float3 n, float wr) {
    return clamp(lightCol.a, 0.0, 1.0) * max((dot(n, lamp.xyz) + wr) / (1.0 + wr), 0.0);
}

float roomLight(float3 n) {
    return 0.08 * lamp.w - 0.05 * n.y * clamp(lightCol.a, 0.0, 1.0);
}

float skinLight(float3 n, float wr) {
    float level = 0.08 + clamp(lightCol.a, 0.0, 1.0) * lampFlat(wr);
    return max(roomLight(n) + lampLight(n, wr), 0.0) / level;
}

float skinSpec(float3 n, float a2) {
    float nh = max(dot(n, halfV()), 0.0);
    float q = nh * nh * (a2 - 1.0) + 1.0;
    float s = a2 / max(q, 0.0001);
    return s * s;
}

float domeAt(float d, float wl) {
    float t = clamp(1.0 + d / max(wl, 1.0), 0.0, 1.0);
    return sqrt(max(1.0 - t * t, 0.0));
}

float thickAt(float hgt, float2 dep) {
    float up = (1.0 - EDGE) * fullness;
    float dd = thk.x > 0.5 ? max(2.0 - dep.x, 0.04) : dep.x;
    if (dep.y != 1.0) dd = clamp(dd * dep.y, 0.04, 2.0);
    return (EDGE + up * hgt) / (EDGE + up) * dd;
}

float passAt(float a, float th) {
    float t = 1.0 - a;
    if (t < 0.001) return 0.0;
    return exp(th * log(t));
}

static const float HGT_CLEAR = 0.35;
float waterPass(float a, float th, float hgt, float fc) {
    if (fc < 1.0) a = min(a, 0.9 + 0.1 * fc);
    if (clr <= 0.0) return passAt(a, th);
    float g = smoothstep(HGT_CLEAR, 1.0, hgt);
    float w = min(clr, 1.0) * g;
    float s = min(0.5 * th, 1.0);
    float tc = th * lerp(1.0, s * s / max(hgt, HGT_CLEAR), w);
    if (clr > 1.0) tc *= pow(0.03, 0.5 * min(clr - 1.0, 2.0) * g);
    return passAt(min(a, 1.0 - 0.1 * w), tc);
}

float3 waterFilter(float4 c, float pa, float s, float hgt, float2 dep) {
    float top = max(pa, c.a);
    float ab = clamp(c.a / max(top, 0.0001), 0.0, 1.0);
    float th = thickAt(hgt, dep) * s;
    float3 b = clamp(toLin(c.rgb), 0.0, 1.0);
    return float3(waterPass(ab * (1.0 - b.r), th, hgt, dep.y), waterPass(ab * (1.0 - b.g), th, hgt, dep.y), waterPass(ab * (1.0 - b.b), th, hgt, dep.y));
}

float3 dyeFilter(float4 c, float4 b, float pa, float s, float hgt, float2 dep) {
    float top = max(pa, max(c.a, b.a));
    float ac = clamp(c.a / max(top, 0.0001), 0.0, 1.0);
    float ab = clamp(b.a / max(top, 0.0001), 0.0, 1.0);
    float th = thickAt(hgt, dep) * s;
    float3 fc = max(lerp((float3)1.0, toLin(c.rgb), 1.0 - waterPass(ac, th, hgt, dep.y)), 0.0001);
    float3 fb = max(lerp((float3)1.0, toLin(b.rgb), 1.0 - waterPass(ab, th, hgt, dep.y)), 0.0001);
    return lerp((float3)1.0, clamp(fc / fb, 0.0, 1.0), GLOW_DYE);
}

// [c] as water inside a clear gel skin, at p: see swipely's gelLit.
float4 gelLit(float4 c, float2 p, float d, float rr, float wl, float2 ce, float r, float3 sf, float ss, float2 kr, float sp, float4 lq, float pa, float3 fk, float2 dep) {
    float e = clamp(rr * 0.2, 1.5, 14.0);
    float2 g = 0.0;
    if (fullness > 0.0 || ss > 0.0) {
        float4 tp = accentTaps(p, e, r);
        g = float2(tp.x - tp.y, tp.z - tp.w);
    }
    float gl = length(g);
    float2 nd = gl > 0.0001 ? g / gl : 0.0;
    float2 at = p - ce;
    float la = length(at);
    if (la > 0.5) {
        float2 m = nd + at / la * 0.5;
        float lm = length(m);
        nd = lm > 0.0001 ? m / lm : nd;
    }
    nd *= min(gl / (2.0 * e) * 1.5, 1.0);
    float t = clamp(1.0 + d / max(wl, 1.0), 0.0, 1.0);
    float hgt = sqrt(max(1.0 - t * t, 0.0));
    float3 n0 = normalize(float3(nd * (t * fullness), max(hgt, 0.001)));
    float3 n = n0;
    if (ss > 0.0) n = normalize(float3(n0.xy - sf.xy * ss * 1.4, n0.z));
    float tight = clamp(skinK.x, 0.0, 1.0);
    float3 nk = n;
    if (tight > 0.0 && ss > 0.0) nk = normalize(float3(n0.xy - kr * ss * 1.4, n0.z));

    float gloss = clamp(gelM.x, 0.0, 1.0);
    float mt = clamp(gelM.y, 0.0, 1.0);
    mt = mt * mt;
    float wr = lerp(0.45, 0.25, gloss);
    float cl = cloud * fullness;
    if (cl > 0.0) wr += cl * (1.6 - wr);
    float ro = 1.0 - gloss;
    float al = lerp(0.08, 0.7, ro * ro);
    float a2 = al * al;
    float lt = clamp(lightCol.a, 0.0, 1.0);
    float3 lcol = toLin(lightCol.rgb);

    float e0 = skinLight(n0, wr);
    float f2 = fullness * fullness;
    float lw = lampShare(wr);
    float shade = e0 / (1.0 - lw * f2 / (3.0 * (1.0 + f2)));
    float ll = lampLight(n0, wr);
    float3 tintL = lerp((float3)1.0, lcol, ll / max(ll + max(roomLight(n0), 0.0), 0.0001));
    float s0 = skinSpec(n0, a2);
    float sF = skinSpec(float3(0.0, 0.0, 1.0), a2);
    float s1 = s0;
    float f0 = 0.02 + 0.9 * mt;
    float om = 1.0 - clamp(nk.z, 0.0, 1.0);
    float om2 = om * om;
    float fr = f0 + (1.0 - f0) * om2 * om2 * om;
    float tr = 1.0;
    if (tight > 0.0) tr = 1.0 - tight * fr;
    if (ss > 0.0) {
        if (tight > 0.0) {
            float dk = (skinLight(nk, wr) - e0) * 3.5;
            float dg = (skinLight(n, wr) - e0) * 3.5 + sf.z * 2.0 * lt;
            shade += ss * (dk + (dg - dk) * (1.0 - 0.7 * tight));
            float ai = lerp(al, 0.7, 0.3 * tight);
            float a2i = ai * ai;
            s1 = skinSpec(nk, a2) * (1.0 + 0.5 * tight) + max(skinSpec(n, a2i) - skinSpec(nk, a2i), 0.0) * (1.0 - 0.4 * tight) * tr;
        } else {
            shade += ss * ((skinLight(n, wr) - e0) * 3.5 + sf.z * 2.0 * lt);
            s1 = skinSpec(n, a2);
        }
    }
    shade = max(shade, 0.0);
    float hl = lt * clamp((gloss * gloss * 0.9 + 0.05) * (s1 - sF), 0.0, 1.0);
    float up = clamp(0.5 - 0.5 * nk.y, 0.0, 1.0);
    float rf = lt * clamp(fr * (0.08 + 0.85 * up * up) - f0 * SKY_FLAT, 0.0, 1.0);

    float top = max(pa, c.a);
    float ab = clamp(c.a / max(top, 0.0001), 0.0, 1.0);
    float cv = 1.0 - waterPass(ab, thickAt(hgt, dep), hgt, dep.y);
    float sc = cl > 0.0 ? cl * (1.0 - exp(-2.0 * hgt * dep.x)) : 0.0;
    if (sc > 0.0) cv = 1.0 - (1.0 - cv) * (1.0 - 0.8 * sc);
    float3 base = toLin(c.rgb);
    float3 hue = base / max(max(base.r, max(base.g, base.b)), 0.05);
    float3 mc = lcol * lerp((float3)1.0, hue, mt);
    float3 dc = lcol * lerp((float3)1.0, hue, 0.3 * ab * hgt * fullness);
    float fm = clamp(flake.y, 0.0, 1.0);
    float fkm = max(max(fk.r, max(fk.g, fk.b)), 0.0001);
    float3 fc = dc * lerp((float3)1.0, hue, fm * fm) * (fk / fkm);

    float3 rgb = min(base * tintL * shade + mc * (hl + rf), 1.0);
    if (sc > 0.0) {
        float3 scol = lerp((float3)1.0, lcol, lw) * pow(hue, (0.5 + 1.5 * hgt * max(ab, 0.3)).xxx) * clamp(0.3 * min(lt + lamp.w, 1.0) + 0.7 * e0, 0.0, 1.0);
        rgb = lerp(rgb, min(scol, 1.0), 0.6 * sc);
    }
    float pm = 1.0 + 0.45 * lq.z;
    rgb = clamp(rgb * pm * pm + dc * (max(lq.z, 0.0) * 0.12), 0.0, 1.0);
    float ps = clamp(max(lq.z, 0.0) * 1.5, 0.0, 1.0);
    float thin = fullness * (1.0 - hgt);
    float far = smoothstep(-0.2, 0.6, dot(nd, -lamp.xy));
    float thru = 0.4 * thin * sqrt(thin) * far;
    float3 kc = lcol * lerp((float3)1.0, hue, 0.35 * ab);
    if (cl > 0.0) {
        thru = lerp(thru, 0.5 * exp(-(1.5 + 3.0 * ab) * hgt) * lerp(far, 1.0, 0.5), cl);
        kc = lcol * lerp((float3)1.0, pow(hue, (1.0 + hgt).xxx), min((0.35 + 0.5 * cloud) * ab, 1.0));
    }
    float rk = lt * clamp(thru * (1.0 - mt), 0.0, 1.0);
    rgb = lerp(rgb, kc, rk);
    float sk = clamp(sp, 0.0, 1.0) * fkm * lt;
    if (tight > 0.0) sk *= tr;
    rgb = min(rgb + fc * sk, 1.0);
    float tk = ps + hl + rf + rk + sk;
    float3 lc = 1.0;
    if (tk > 0.0001) lc = (dc * ps + fc * sk + mc * (hl + rf) + kc * rk) / tk;
    float ls = 1.0 - (1.0 - ps) * (1.0 - hl) * (1.0 - rf) * (1.0 - rk) * (1.0 - sk);
    float ba = top * cv;
    float lo = (top - ba) * ls;
    float oa = ba + lo;
    if (oa <= 0.0001) return float4(toSrgb(rgb), 0.0);
    return float4(toSrgb((rgb * ba + lc * lo) / oa), oa);
}

// The skin as a thin shell that glows all through: see swipely's shellGlow.
float2 shellGlow(float cz, float h, float kk, float n) {
    float c = max(cz, 0.0001);
    float x = sqrt(0.5 * h) / (abs(n - 1.0) < 0.0001 ? c : pow(c, max(n, 0.0)));
    float s = min(x, 1.0);
    if (n > 1.0) {
        float xs = min(x, 16.0);
        s = lerp(s, xs / pow(1.0 + xs * xs * xs * xs, 0.25), clamp(n - 1.0, 0.0, 1.0));
    }
    if (kk < 0.001) return float2(s, 0.0);
    float a = 1.0 - exp(-kk * s);
    return float2(a / (1.0 - exp(-kk)), a);
}

// The light the liquid's dye gives off all through it: see swipely's liquidLight.
float3 liquidLight(float4 c, float pa, float hgt, float2 dep, float cl) {
    float top = max(pa, c.a);
    float ab = clamp(c.a / max(top, 0.0001), 0.0, 1.0);
    float3 b = clamp(toLin(c.rgb), 0.0, 1.0);
    float th = thickAt(hgt, dep);
    float tm = thickAt(1.0, dep);
    float3 v = 0.0;
    float3 vm = 0.0;
    [unroll] for (int i = 0; i < 3; i++) {
        float ai = ab * (1.0 - b[i]);
        float t = waterPass(ai, th, hgt, dep.y);
        float tt = waterPass(ai, tm, 1.0, dep.y);
        float q = -log(max(t, 1e-6));
        float qm = -log(max(tt, 1e-6));
        float e = ab * b[i];
        v[i] = e * (q < 1e-4 ? th : th * (1.0 - t) / q);
        vm[i] = e * (qm < 1e-4 ? tm : tm * (1.0 - tt) / qm);
    }
    v = lerp(v, vm, 0.6 * cl);
    float sc = shellGlow(hgt, lqG.y, lqG.z, edgeN.y).y;
    return v * (1.0 - sc) + vm * (LIQ_CATCH * sc);
}

static const float FLOW_FAST = 3.0;
static const float FLOW_SHEAR = 20.0;
static const float FLOW_TAP = 1.0;
// The taps are FLOW_TAP of the dot's own cells apart (its 40 across 2·2.6 radii) whatever the
// shape's grid is, so the flow's glow and clearness look alike on a finer or coarser grid.
static const float CELL_REF = 0.13;
float flowTap() { return FLOW_TAP * CELL_REF / cellR(); }
static const int FLOW_TAPS = 6;
float flowStirAt(float2 g) {
    float2 g0 = 0.5;
    float2 g1 = flowN2() + 1.5;
    float spd = 0.0;
    float2 dx = 0.0;
    float2 dy = 0.0;
    for (int i = 0; i < FLOW_TAPS; i++) {
        float an = 0.2618 + 6.2832 * float(i) / float(FLOW_TAPS);
        float2 d = float2(cos(an), sin(an));
        float2 v = (evalMap(liqMap, clamp(g + d * flowTap(), g0, g1)).rg * 255.0 - 128.0) / 127.0 * 6.0;
        spd += length(v);
        dx += v * d.x;
        dy += v * d.y;
    }
    float r = FLOW_TAP * CELL_REF;
    float sc = 2.0 / (float(FLOW_TAPS) * r);
    dx *= sc;
    dy *= sc;
    return 0.75 * sqrt(dot(dx, dx) + dot(dy, dy)) / FLOW_SHEAR + 0.25 * spd / (float(FLOW_TAPS) * FLOW_FAST);
}

static const float FLOW_CLEAR_MIN = 0.04;
static const float FLOW_CLEAR_FULL = 0.8;
float flowClearAt(float s) {
    float u = smoothstep(0.0, FLOW_CLEAR_FULL, s / sqrt(1.0 + s * s));
    return pow(FLOW_CLEAR_MIN, abs(thk.y) * (thk.y > 0.0 ? u : 1.0 - u));
}

float3 burn(float3 v) {
    float3 ex = max(v - 1.0, 0.0);
    float3 c = min(v, 1.0);
    return c + (1.0 - c) * (1.0 - exp(-1.5 * (ex.r + ex.g + ex.b)));
}

float4 glowOn(float4 dst, float3 e, float t) {
    float3 rgb = min(dst.rgb * (1.0 - t) + e, 1.0);
    float a = dst.a * (1.0 - t) + t;
    return float4(rgb, min(max(a, max(rgb.r, max(rgb.g, rgb.b))), 1.0));
}

// swipely's main, for the frame alone: one accent, the liquid's own, drawn whole (part 0).
float4 shade(float2 p) {
    float r = max(k, 0.001);
    // Frame: the one accent's field, colour and skin.
    float da = fieldAt(p);
    float4 ca = accent;
    float pa = skinA.w;
    float ow = 1.0;
    float ia = skinA.y;
    float sa = skinA.x;
    float4 ga = glowCol;
    float2 ce = clamp(p, spine.xy, spine.zw);
    float rr = skinA.z;
    float wl = skinA.z;
    float4 o = 0.0;
    float hk = 1.0;
    float ac = cover(da, dotSoft) * hk;
    float3 sf = 0.0;
    float2 kr = 0.0;
    float ss = surf.x > 0.5 ? surf.y : 0.0;
    float sp = 0.0;
    float sp0 = 0.0;
    float4 lq = 0.0;
    float4 cf = ca;
    float shed = 0.0;
    float dep = 1.0;
    float gdep = 1.0;
    float fgl = 1.0;
    float fcl = 1.0;
    bool maps = flowK.w > 0.5;
    bool liq = maps && liqK.x + liqK.y > 0.0;
    bool fls = maps && flowS.x > 0.0;
    bool hgts = maps && (hgtK.x > 0.0 || hgtK.y > 0.0 || lqG.x > 0.0 || thk.y != 0.0);
    if ((surf.x > 0.5 || fls || liq || hgts) && ac > AC_MIN) {
        float sz = max(rr * surf.z, 1.0);
        // Frame: the pattern round the liquid's middle, as on the dot.
        float2 x0 = (p - flowK.xy) / sz;
        float2 u = float2(dot(surfD.xy, x0), dot(surfD.zw, x0)) * surfK.x - surfM.xy;
        if (surfM.z > 0.0) {
            float2 wa = u * 1.7 + surfW.xy;
            float2 wb = u * 3.9 + surfW.zw;
            float2 wv = float2(vnoise(wa), vnoise(wa + float2(7.3, 3.1))) - 0.5;
            float2 wv2 = float2(vnoise(wb), vnoise(wb + float2(3.1, 1.7))) - 0.5;
            u += (wv * 1.2 + wv2 * 0.5) * surfM.z;
        }
        if (surf.x > 0.5) {
            sf = surfaceAt(surf.x, u, surf.w, (p - surfF) / sz);
            if (skinK.x > 0.0) {
                float kq = skinK.y * 6.2832 * surfK.x / max(surf.z, 0.05);
                kr = sf.xy / (1.0 + kq * kq);
            }
        }
        float2 q = (p - flowK.xy) / max(flowK.z, 1.0);
        float2 g = gridAt(q);
        if (fls) {
            float4 lm = evalMap(liqMap, g);
            shed = lm.b;
            float2 qp = q;
            if (flowAge > 0.0) qp -= (lm.rg * 255.0 - 128.0) / 127.0 * 6.0 * flowAge;
            float fg = clamp(flake.x, 0.0, 1.0);
            float fmt = clamp(flake.y, 0.0, 1.0);
            float fal = lerp(0.08, 0.7, (1.0 - fg) * (1.0 - fg));
            float2 pg = particleGlints(qp, flowS.y, fal * fal);
            sp0 = flowS.x * pg.x;
            sp += sp0 * pg.y * (0.55 + 1.3 * fg) / 1.005 * (1.0 + 0.8 * fmt * fmt) / 1.008;
        }
        if (liq) {
            float inside = ow;
            float4 lm = evalMap(liqMap, g);
            float2 vel = (lm.rg * 255.0 - 128.0) / 127.0 * 6.0;
            float spd = length(vel);
            if (liqK.x > 0.0 && ow > 0.0) {
                float4 dy = dyeAt(g, ca.rgb);
                ca = lerp(ca, float4(dy.rgb, dy.a * pa), ow);
            }
            if (liqK.y > 0.0) {
                float align = smoothstep(0.03, 0.9, spd);
                float2 dir = spd > 0.0001 ? vel / spd : float2(1.0, 0.0);
                float face = cos(2.0 * atan2(dir.y, dir.x) - 1.8);
                float silk = vnoise(float2(dot(q, dir) * 2.5, dot(q, float2(-dir.y, dir.x)) * 16.0));
                lq.z = liqK.y * align * face * (0.45 + 0.9 * silk) * inside;
            }
        }
        if (hgts) {
            float4 hm = evalMap(hgtMap, g);
            float b = hm.b;
            float inside = ow * step(0.1, b);
            if (hgtK.x > 0.0) {
                float2 hs = (hm.rg * 255.0 - 128.0) / 127.0 * 2.0 * inside;
                float s0 = ss;
                ss = max(s0, hgtK.x);
                sf = float3((sf.xy * s0 + hs * hgtK.x) / ss, sf.z * s0 / ss);
                if (skinK.x > 0.0) {
                    // Frame: 0.3 radii at most, in cells (swipely's 0.5 flowN / flowS.z is a cell's share of a radius).
                    float oc = min(skinK.y, 0.3) / cellR();
                    float2 g0 = 0.5;
                    float2 g1 = flowN2() + 1.5;
                    float4 h1 = evalMap(hgtMap, clamp(g + float2(oc, 0.0), g0, g1));
                    float4 h2 = evalMap(hgtMap, clamp(g - float2(oc, 0.0), g0, g1));
                    float4 h3 = evalMap(hgtMap, clamp(g + float2(0.0, oc), g0, g1));
                    float4 h4 = evalMap(hgtMap, clamp(g - float2(0.0, oc), g0, g1));
                    float i1 = inside;
                    float i2 = inside;
                    float i3 = inside;
                    float i4 = inside;
                    float2 ha = h1.rg * i1 + h2.rg * i2 + h3.rg * i3 + h4.rg * i4;
                    float2 hq = (hs + (ha * 255.0 - 128.0 * (i1 + i2 + i3 + i4)) / 127.0 * 2.0) * 0.2;
                    float kh = skinK.y * 3.1416;
                    kr = (kr * s0 + hq * hgtK.x / (1.0 + kh * kh)) / ss;
                }
            }
            if (hgtK.y > 0.0 && inside > 0.0) {
                float w = hgtK.y * inside;
                dep = lerp(1.0, max(2.0 * clamp((b * 255.0 - 64.0) / 191.0, 0.0, 1.0), 0.04), w);
                ca = float4(ca.rgb, ca.a * (1.0 - 0.2 * w));
                cf = float4(cf.rgb, cf.a * (1.0 - 0.2 * w));
            }
            if (lqG.x > 0.0) gdep = lerp(1.0, max(2.0 * clamp((b * 255.0 - 64.0) / 191.0, 0.0, 1.0), 0.04), inside);
            bool fGlow = lqG.x > 0.0 && lqG.w > 0.0;
            if ((fGlow || thk.y != 0.0) && ow > 0.0) {
                float stir = flowStirAt(g);
                if (fGlow) fgl = lerp(1.0, 1.0 + lqG.w * stir / sqrt(1.0 + stir * stir), ow);
                if (thk.y != 0.0) fcl = lerp(1.0, flowClearAt(stir), ow);
            }
        }
    }
    float2 tdp = float2(dep, 1.0);
    float2 tgd = float2(gdep, 1.0);
    if (fcl != 1.0) {
        float fw = lerp(1.0, fcl, smoothstep(HGT_CLEAR, 1.0, domeAt(da, wl)));
        tdp.y = fw;
        tgd.y = fw;
    }
    float fe = flake.z > 0.0 ? min(flake.z, 1.0) * (0.6 * min(sp0 * sp0, 1.0) + 0.5 * flowS.x * shed * (1.0 - exp(-2.0 * cloud * fullness))) : 0.0;
    float3 gS = 0.0;
    float gT = 0.0;
    float3 gF = 0.0;
    if (ia > 0.0 && (ac > 0.0 || fxA.y > 0.0)) {
        float cz = domeAt(da, wl);
        float sh = clamp(ia / max(wl, 1.0), 0.001, 1.0);
        float2 sg = shellGlow(cz, sh, fxA.x, edgeN.x);
        float kk = sa;
        if (fxB > 0.0) {
            float2 at = p - ce;
            float la = length(at);
            float2 to = fxF - ce;
            float lt = length(to);
            float facing = (lt > 0.5 && la > 0.5) ? 0.5 + 0.5 * dot(to / lt, at / la) : 0.5;
            kk *= lerp(1.0, 0.15 + 1.7 * (1.0 - facing) * (1.0 - facing), fxB);
        }
        if (ss > 0.0) {
            float3 gd = normalize(lerp(float3(0.0, 0.0, 1.0), lamp.xyz, clamp(lightCol.a, 0.0, 1.0)));
            if (skinK.x > 0.0) kk *= max(1.0 + surfaceLight(float3(kr, sf.z), ss, gd), 0.0);
            else kk *= max(1.0 + surfaceLight(sf, ss, gd), 0.0);
        }
        float eg = sg.x * max(kk, 0.0);
        float3 fg = 1.0;
        if (GLOW_DYE > 0.0) {
            float ci = sqrt(sh * (2.0 - sh));
            float3 fw = lerp(dyeFilter(ca, cf, pa, 1.0, cz, tdp), waterFilter(ca, pa, 1.0, cz, tdp), smoothstep(ci, min(ci + 0.3, 1.0), cz));
            fg = 0.5 + 0.5 * fw;
        }
        float3 gl = toSrgb(toLin(ga.rgb) * fg) * eg;
        float cl = cloud * fullness;
        if (cl > 0.0) {
            float x = clamp(-da / max(wl, 1.0), 0.0, 1.0);
            float es = max(kk, 0.0) * min(lqG.y / 0.01, 1.0) * 0.5 * (1.0 - exp(-2.0 * cl)) * exp(-2.0 * x * (1.0 + 2.0 * cl));
            float dx = min(2.0 * x, 1.0);
            float3 wt = toLin(cf.rgb);
            wt = wt / max(max(wt.r, max(wt.g, wt.b)), 0.05);
            float wa = clamp(cf.a / max(max(pa, cf.a), 0.0001), 0.0, 1.0);
            float3 st = toLin(ga.rgb) * lerp((float3)1.0, wt, wa * dx);
            if (GLOW_DYE > 0.0) st *= dyeFilter(ca, cf, pa, dx, cz, tdp);
            gl += toSrgb(st) * es;
        }
        gS = burn(gl) * ac;
        float mt = clamp(gelM.y, 0.0, 1.0);
        float f0 = 0.02 + 0.9 * mt * mt;
        float czm = max(cz, 0.001);
        float om = 1.0 - czm / sqrt(czm * czm + fullness * fullness * (1.0 - czm * czm));
        float om2 = om * om;
        gT = ac * (1.0 - (1.0 - sg.y) * (1.0 - (1.0 - f0) * om2 * om2 * om));
        if (fxA.y > 0.0 && da > 0.0) {
            gS += ga.rgb * ((1.0 - ac) * fxA.y * 0.6 * min(sa, 1.5) * exp(-da / max(rr * 0.21, 1.0)) * hk);
        }
    }
    if (fe > 0.0 && ac > 0.0) {
        float3 ff = GLOW_DYE > 0.0 ? dyeFilter(ca, cf, pa, 0.5, domeAt(da, wl), tdp) : (float3)1.0;
        gF = toSrgb(toLin(emitCol) * ff) * (fe * ac);
    }
    float lk = clamp(lightCol.a, 0.0, 1.0);
    lq = float4(lq.xy, lq.zw * lk);
    float4 cs = ca;
    if ((fullness > 0.0 || ss > 0.0 || sp > 0.0 || liq || hgtK.y > 0.0 || clr > 0.0 || fcl != 1.0) && ac > AC_MIN) {
        float3 fk = 1.0;
        if (GLOW_DYE > 0.0 && sp > 0.0) fk = dyeFilter(ca, cf, pa, 0.5, domeAt(da, wl), tdp);
        cs = gelLit(ca, p, da, rr, wl, ce, r, sf, ss, kr, sp, lq, pa, fk, tdp);
    }
    o = over(o, cs, ac);
    if (glowOver < 0.5 && (gT > 0.0 || gS.r + gS.g + gS.b > 0.0)) o = glowOn(o, gS, gT);
    if (gF.r + gF.g + gF.b > 0.0) o = glowOn(o, gF, 0.0);
    if (lqG.x > 0.0 && ac > AC_MIN) {
        float3 lv = burn(toSrgb(toLin(o.rgb) + liquidLight(ca, pa, domeAt(da, wl), tgd, cloud * fullness) * (lqG.x * fgl * ac)));
        o = float4(lv, min(max(o.a, max(lv.r, max(lv.g, lv.b))), 1.0));
    }
    return o;
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x >= (uint)hgtSize.z || id.y >= (uint)hgtSize.w) return;
    float4 o = shade(float2(id.x + 0.5, id.y + 0.5));
    // Premultiplied, as swipely's shader gives it; the picture is straight.
    if (o.a <= 0.0) {
        outTex[id.xy] = 0.0;
        return;
    }
    float3 c = saturate(o.rgb / o.a);
    outTex[id.xy] = float4(c.b, c.g, c.r, saturate(o.a));
}
