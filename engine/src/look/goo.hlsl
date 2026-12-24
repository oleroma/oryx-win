// Made by engine/shader/gen from engine/shader/goo.look (oleroma/modules): don't edit it, edit that
// and run the generator. The app splices it in where its own shader says "// @look".
// The goo's look: everything that lights and colours the goo, written once for both apps. Not the
// shapes: each app works out its own shapes' distances (swipely: its dot, panels, icons and rings;
// oryx-win: its frame) and hands them to [look], which does the rest.
//
// This file is the only copy. engine/shader/gen makes from it, and nothing else may change them:
//  - goo.agsl for Android (swipely splices it into its own goo.agsl at the "// @look" line),
//  - goo.hlsl for Windows (oryx-win splices it into its goo.hlsl the same way),
//  - goo.rs, the same functions in Rust, for drawing on the processor and for the golden-image tests.
// Run `cargo run --manifest-path engine/shader/gen/Cargo.toml` after a change (the full checks fail
// while they are out of date). See engine/spec/look/SPEC.md.
//
// It is written as AGSL is, in the part both languages share: float, float2..4, int, bool; no half
// (the app turns its result into one); every constructor of a vector from one number written out
// (float3(1.0), never 1.0 for a float3). What the app gives it is listed in the "@host" lines below:
// its uniforms (in AGSL and HLSL the app declares them under these names) and its functions.
//
// Developed from swipely's goo.agsl (2026-11-30), with oryx-win's port: the liquid's grid and the
// sparkles' grid of any size, and flow taps at a fixed distance (CELL_REF).

// @host uniform float4 lightCol   the lamp's colour, its alpha how bright (0 off)
// @host uniform float4 lamp       xyz the way to the lamp (x right, y down, z toward the eye); w the room's light
// @host uniform float3 emitCol    the sparkles' Emission colour
// @host uniform float cloud       how milky the gel is
// @host uniform float clr         Clear where thin
// @host uniform float2 thk        x: thickness's reach; y: Flow clearness (-1..1)
// @host uniform float4 lqG        Liquid glow: x strength, y the skin's thickness, w Glow from stirring
// @host uniform float4 glw        Liquid glow: x how little it follows the liquid's depth (1 - Glow from depth: 0 all of it), y Glow from speed, z the liquid's own dye's glow less 1, w the inks' glow less 1
// @host uniform float2 edgeN      the skin's shell: x its exponent
// @host uniform float2 gelM       the gel's gloss (x) and metal (y)
// @host uniform float2 skinK      Skin tightness: x on, y how tight
// @host uniform float4 surf       the surface pattern: x kind (0 none), y strength, z size, w time
// @host uniform float2 surfF      the finger's rings' centre, px
// @host uniform float3 surfM      the pattern's drift (xy) and noise warp (z)
// @host uniform float2 surfK      x the pattern's scale, y the rings' time
// @host uniform float4 surfD      the pattern's squash and swirl (two rows)
// @host uniform float4 surfW      the noise layers' offsets
// @host uniform float3 flowK      the liquid's middle (xy, px) and radius (z, px)
// @host uniform float3 flowS      the sparkles: x brightness, y size
// @host uniform float flowAge     how long since the liquid stepped (its steps)
// @host uniform float3 flake      the sparkles' flakes: x gloss, y metal, z glow
// @host uniform float2 liqK       x ink on, y silk streaks
// @host uniform float2 hgtK       the liquid's height: x its slope's strength, y see-through where thin
// @host uniform float fullness    how full the gel's dome is
// @host uniform float2 fxA        the skin glow: x its optical depth along the limb, y edge bloom
// @host uniform float fxB         Finger dim
// @host uniform float2 fxF        the finger, px
// @host uniform float glowOver    1: the skin's glow is drawn by another pass
// @host optional uniform float shoal       Shallows to the pixel: how high the floor under a shape stands (in the map's depth, 2 · thickness; the map's blue is the water's surface), its dip drawn at each pixel; 0 off (an app may leave it out)
// @host optional float shoalAt(float2 p)   Shallows' cover at p (px), 0..1, from the app's shapes, exact at every pixel; an app may leave it out (0)
// @host optional uniform float wdy       1: the dye map holds the water's liquids mixed (alpha: their dye, 0 clear water to 1 full ink; rgb: their colours times it, a straight blend) and the flow map's blue how much they glow for their dye, a quarter (the liquid on the graphics chip); 0: the map holds the dye itself (an app may leave it out)
// @host optional uniform float mapSmooth   1: the flow and height maps read smooth (liqSmooth, hgtSmooth), 0: straight; an app may leave it out (0)
// @host float2 flowN2()           the liquid's cells across (x) and down (y)
// @host float2 reach2()           the liquid's reach each way from its middle, radii
// @host float2 gridAt(float2 q)   a place q (radii from the liquid's middle) on the liquid's grid, held inside it
// @host float cellR()             a liquid cell's size, radii
// @host float2 glintN2()          the sparkles' cells across and down
// @host float glintCell()         a sparkles' cell's size, radii
// @host float4 liqAt(float2 g)    the flow map at grid place g (as AGSL's eval reads it: texel centres at .5)
// @host float4 hgtAt(float2 g)    the height map at g
// @host float4 inkAt(float2 g)    the dye map at g (premultiplied)
// @host float4 glintAt(float2 c)  the sparkles' map's cell c (whole numbers)
// @host float4 accentTaps(float2 p, float e, float r)  the shapes' field (as [da]: domeDepth) at p plus (e, 0), minus (e, 0), plus (0, e), minus (0, e)
// @host bool mapsOn()             whether the liquid's maps are bound

// The least of the goo dot's coverage its surface, sparkles, liquid and gel are worked out at (see main).
static const float AC_MIN = 0.001;
// What share of the light solid water (a dye's alpha of 1) stops through the dot's middle: 1 - e^-6
// (app.swipely.menu.FluidCore.SOLID_SHARE). A dye's amount is -ln(1 - alpha * DYE_SHARE).
static const float DYE_SHARE = 0.99752125;
// The bag's thickness at its very outline, against its thickness through the middle: the skin has a
// thickness of its own there (a pillow's edge, not a lens's), so the water is never nothing thick.
static const float EDGE = 0.08;
// How much the dye in front of them tints the light given off inside the water (the inner glow, the
// sparkles' own light and what they mirror; see dyeFilter): 1 as dye does, 0 not at all (ink then
// tints the body only). Nothing else to change to turn it off.
static const float GLOW_DYE = 1.0;
// The share of the liquid's light a milky skin catches that it gives on toward the eye (liquidLight):
// it scatters most of what it stops rather than swallowing it.
static const float LIQ_CATCH = 0.8;


// How much of a pixel at distance d from an edge is inside it: antialiased, or blurred over s px.
float cover(float d, float s) {
    if (s > 1.0) return 1.0 - smoothstep(-s * 0.5, s * 0.5, d);
    return clamp(0.5 - d, 0.0, 1.0);
}

float4 over(float4 dst, float4 c, float cov) {
    float a = c.a * cov;
    return float4(c.rgb * a, a) + dst * (1.0 - a);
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

// Caustics' light at q, 0..1: the bright net a wavy water surface throws on a pool's floor, as a
// few rounds of warped waves crossing; thin bright lines, mostly dark between them.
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

// The surface at u (in its sizes from the dot's middle), [kind] as surf.x, at time [tm] (its wave:
// swinging back and forth, wider and faster while stirred); [fv] the finger from p in the same units (far off:
// none). xy: its slope, a height field's gradient as a normal map holds it, sized alike for every
// kind; z: light it throws itself (caustics), else 0. Every kind moves with [tm].
float3 surfaceAt(float kind, float2 u, float tm, float2 fv) {
    float2 g = ((float2)(0.0));
    float shine = 0.0;
    if (kind < 1.5) {
        // Ripples: three slow waves crossing.
        float2 d1 = float2(0.8, 0.6);
        float2 d2 = float2(-0.5, 0.87);
        float2 d3 = float2(0.28, -0.96);
        g += d1 * (0.05 * 6.0) * cos(dot(u, d1) * 6.0 + tm * 1.7);
        g += d2 * (0.04 * 8.0) * cos(dot(u, d2) * 8.0 - tm * 2.1);
        g += d3 * (0.03 * 11.0) * cos(dot(u, d3) * 11.0 + tm * 2.6);
    } else if (kind < 2.5) {
        // Frosted: fine grain, two layers drifting across each other, so it glitters.
        float2 q = u * 16.0;
        float2 m1 = float2(tm * 0.9, tm * 0.4);
        float2 m2 = float2(-tm * 0.5, tm * 0.8);
        float h = vnoise(q + m1) * 0.6 + vnoise(q * 1.6 + m2) * 0.4;
        float hx = vnoise(q + m1 + float2(0.35, 0.0)) * 0.6 + vnoise((q + float2(0.35, 0.0)) * 1.6 + m2) * 0.4;
        float hy = vnoise(q + m1 + float2(0.0, 0.35)) * 0.6 + vnoise((q + float2(0.0, 0.35)) * 1.6 + m2) * 0.4;
        g = float2(hx - h, hy - h) * 1.6;
    } else if (kind < 4.5) {
        // Hammered: a bowl round each scattered point. Cells: raised walls where cells meet, as
        // foam. The points drift, so the dimples and walls slide and reshape.
        float2 q = u * (kind < 3.5 ? 3.2 : 2.6);
        float2 c = floor(q);
        float b1 = 1e5;
        float b2 = 1e5;
        float2 v1 = ((float2)(0.0));
        float2 v2 = ((float2)(0.0));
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
        // Caustics: light netting over it as at the bottom of a pool, and a faint ridge under each line.
        float2 q = u * 3.0 + 20.0;
        float t = tm * 0.5 + 23.0;
        float c = causticAt(q, t);
        float e = 0.04;
        g = float2(causticAt(q + float2(e, 0.0), t) - c, causticAt(q + float2(0.0, e), t) - c) / e * 0.012;
        shine = (c - 0.12) * 0.9;
    } else if (kind < 6.5) {
        // Flow: marbled bands of liquid drifting and curling.
        float2 q = u * 2.5;
        float e = 0.05;
        float h = flowAt(q, tm);
        g = float2(flowAt(q + float2(e, 0.0), tm) - h, flowAt(q + float2(0.0, e), tm) - h) / e * 0.1;
    } else {
        // Bubbles: round domes rising through it, each wobbling as it goes.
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
                    // A dome's slope, eased off at its rim so it doesn't spike.
                    g = -v / sqrt(h2 + rad * rad * 0.08) * 0.35;
                }
            }
        }
    }
    float l = length(fv);
    if (l > 0.001 && l < 50.0) {
        // Rings spreading from the finger, over any kind.
        float ph = l * 10.0 - surfK.y * 7.0;
        float env = exp(-l * 0.9);
        g += fv / l * (10.0 * cos(ph) - 0.9 * sin(ph)) * env * 0.05;
    }
    return float3(g, shine);
}

// What a face flat to the screen mirrors of the sky (gelLit's mirrored sky, at its level halfway up).
static const float SKY_FLAT = 0.2925;

// The particles at q (dot radii), [size] big (1 normal): little round flakes, each where the liquid
// carried it, as the one nearest the eye here shows. x: its spot, 1 at its middle and fading to
// nothing at [rho], within the cells looked at (a flake sits at most half a cell outside the cell
// that holds it), so no pixel ever sees one cut off at a cell's edge; never under 1.5 px wide (as
// much dimmer: the same light), so it doesn't shimmer as it moves by less than a pixel. y: what it
// mirrors there. A flake is a tiny flat mirror that the liquid tumbles (glintMap's blue is the angle
// between its face and the one that would mirror the lamp to the eye, FluidCore.bin): it shows the lamp's own mirror
// image, the same lobe as the skin's (skinSpec) as wide as the flake is rough ([a2]), a full flash
// as it turns through that face and nothing of the lamp away from it, and all the time the sky
// (as much as a face flat to the screen mirrors of it: the skin's sky).
float2 particleGlints(float2 q, float size, float a2) {
    float cs = glintCell();
    float2 c0 = floor((q + reach2()) / cs);
    float r0 = 0.035 * size;
    float r = max(r0, 1.5 / max(flowK.z, 1.0));
    float dim = (r0 * r0) / (r * r);
    // As many cells around as a glint reaches.
    float n = clamp(ceil(1.7 * r / cs + 0.5), 1.0, 3.0);
    float rho = min(1.7 * r, (n - 0.5) * cs);
    float2 best = ((float2)(0.0));
    for (int j = -3; j <= 3; j++) {
        if (abs(float(j)) > n) continue;
        for (int i = -3; i <= 3; i++) {
            if (abs(float(i)) > n) continue;
            float2 c = c0 + float2(float(i), float(j));
            if (c.x < 0.0 || c.y < 0.0 || c.x > glintN2().x - 1.0 || c.y > glintN2().y - 1.0) continue;
            float4 t = glintAt(c);
            if (t.b <= 0.0) continue;
            float2 dv = q - ((c + t.rg * 2.0 - 0.5) * cs - reach2());
            float d2 = dot(dv, dv);
            float w = max(1.0 - d2 / (rho * rho), 0.0);
            // A bright core: a speck, not a smudge.
            float spot = exp(-2.0 * d2 / (r * r)) * w * w;
            if (spot <= best.x) continue;
            float nh = cos((1.0 - (t.b * 255.0 - 1.0) / 254.0) * 3.14159265);
            float qq = nh * nh * (a2 - 1.0) + 1.0;
            float lobe = nh > 0.0 ? a2 / max(qq, 0.0001) : 0.0;
            best = float2(spot, lobe * lobe + SKY_FLAT);
        }
    }
    // Each stays a speck however they crowd: a spot shows the one flake brightest there, never a wider glint.
    return float2(dim * best.x, best.y);
}

// Reading the flow and height maps smooth: a cubic B-spline through the cells instead of straight lines
// between them, so the liquid's slopes (and the light on them) bend across a cell's edge without a crease
// and the grid never shows, however big its cells are on the screen. Four straight (linear) reads, each
// placed between two cells so its own blend gives the B-spline's weights (Sigg and Hadwiger's trick).
// mapSmooth 0 (an app that doesn't give it) reads them straight, as before.
// For a place g (texel centres at .5): xy the first read's place, zw the second's, and the shares
// the first takes each way (smoothShare).
float4 smoothTaps(float2 g) {
    float2 t = g - 0.5;
    float2 i = floor(t);
    float2 f = t - i;
    float2 f2 = f * f;
    float2 f3 = f2 * f;
    float2 w0 = (1.0 - 3.0 * f + 3.0 * f2 - f3) / 6.0;
    float2 w1 = (4.0 - 6.0 * f2 + 3.0 * f3) / 6.0;
    float2 w2 = (1.0 + 3.0 * f + 3.0 * f2 - 3.0 * f3) / 6.0;
    float2 w3 = f3 / 6.0;
    float2 a = i - 0.5 + w1 / (w0 + w1);
    float2 b = i + 1.5 + w3 / (w2 + w3);
    return float4(a, b);
}
float2 smoothShare(float2 g) {
    float2 f = (g - 0.5) - floor(g - 0.5);
    float2 f2 = f * f;
    float2 f3 = f2 * f;
    return (1.0 - 3.0 * f + 3.0 * f2 - f3) / 6.0 + (4.0 - 6.0 * f2 + 3.0 * f3) / 6.0;
}
// The flow map at g, smooth where mapSmooth asks.
float4 liqSmooth(float2 g) {
    // One return, after both ways (HLSL warns of an early one as maybe uninitialized).
    float4 v = ((float4)(0.0));
    if (mapSmooth < 0.5) {
        v = liqAt(g);
    } else {
        float4 t = smoothTaps(g);
        float2 s = smoothShare(g);
        float4 top = lerp(liqAt(float2(t.z, t.y)), liqAt(t.xy), s.x);
        float4 bot = lerp(liqAt(t.zw), liqAt(float2(t.x, t.w)), s.x);
        v = lerp(bot, top, s.y);
    }
    return v;
}
// The height map at g, smooth where mapSmooth asks.
float4 hgtSmooth(float2 g) {
    // One return, after both ways (HLSL warns of an early one as maybe uninitialized).
    float4 v = ((float4)(0.0));
    if (mapSmooth < 0.5) {
        v = hgtAt(g);
    } else {
        float4 t = smoothTaps(g);
        float2 s = smoothShare(g);
        float4 top = lerp(hgtAt(float2(t.z, t.y)), hgtAt(t.xy), s.x);
        float4 bot = lerp(hgtAt(t.zw), hgtAt(float2(t.x, t.w)), s.x);
        v = lerp(bot, top, s.y);
    }
    return v;
}

// One cell of the dye map (its texel centre [c]), held to the liquid's cells.
float4 inkTap(float2 c) {
    return inkAt(clamp(c, ((float2)(0.5)), flowN2() + 1.5));
}
// The dye map at g, smooth where mapSmooth asks.
float4 inkSmooth(float2 g) {
    // One return, after both ways (HLSL warns of an early one as maybe uninitialized).
    float4 v = ((float4)(0.0));
    if (mapSmooth < 0.5) {
        float2 b = floor(g - 0.5) + 0.5;
        float2 f = g - b;
        v = lerp(lerp(inkTap(b), inkTap(b + float2(1.0, 0.0)), f.x),
            lerp(inkTap(b + float2(0.0, 1.0)), inkTap(b + float2(1.0, 1.0)), f.x), f.y);
    } else {
        float4 t = smoothTaps(g);
        float2 s = smoothShare(g);
        float4 top = lerp(inkTap(float2(t.z, t.y)), inkTap(t.xy), s.x);
        float4 bot = lerp(inkTap(t.zw), inkTap(float2(t.x, t.w)), s.x);
        v = lerp(bot, top, s.y);
    }
    return v;
}

// One cell of the dye map (its texel centre [c]) as dye: w how much there is (its optical depth
// through the dot's middle), xyz that times its absorbance in red, green and blue (-ln of its colour).
float4 dyeTap(float2 c) {
    float4 dm = inkAt(clamp(c, ((float2)(0.5)), flowN2() + 1.5));
    float a = clamp(dm.a, 0.0, 1.0);
    if (a < 0.003) return ((float4)(0.0));
    float q = -log(1.0 - a * DYE_SHARE);
    return float4(-log(clamp(dm.rgb / a, 0.004, 1.0)) * q, q);
}

// The water's dye at g (the dye map's cells), as a body colour: its colour, and in alpha how solid
// water that dyed is through the dot's middle; [none] is its colour where there is no dye. Between
// cells the dye itself is what is blended, as water mixing would: the amounts add and so do the
// absorbances in each colour (Beer and Lambert, a colour at a time), not the colours. Even dye
// comes back as it is in the map.
float4 dyeAt(float2 g, float3 none) {
    float2 b = floor(g - 0.5) + 0.5;
    float2 f = g - b;
    float4 d = lerp(lerp(dyeTap(b), dyeTap(b + float2(1.0, 0.0)), f.x),
        lerp(dyeTap(b + float2(0.0, 1.0)), dyeTap(b + float2(1.0, 1.0)), f.x), f.y);
    if (d.w < 0.0005) return float4(none, 0.0);
    return float4(exp(-d.xyz / d.w), clamp((1.0 - exp(-d.w)) / DYE_SHARE, 0.0, 1.0));
}

// How much of the dye at [g] is the inks', not the liquid's own (Liquid's and Ink's glow): its
// share of all the light the dye swallows, past what the liquid's own colour [c0] alone, [a0]
// solid, swallows (dyeTap's absorbances, summed over the three colours).
float inkShareAt(float2 g, float3 c0, float a0) {
    float2 b = floor(g - 0.5) + 0.5;
    float2 f = g - b;
    float4 d = lerp(lerp(dyeTap(b), dyeTap(b + float2(1.0, 0.0)), f.x),
        lerp(dyeTap(b + float2(0.0, 1.0)), dyeTap(b + float2(1.0, 1.0)), f.x), f.y);
    float q0 = -log(max(1.0 - clamp(a0, 0.0, 1.0) * DYE_SHARE, 1e-4));
    float3 k0 = -log(clamp(c0, 0.004, 1.0)) * q0;
    float all = d.x + d.y + d.z + d.w;
    float mine = k0.x + k0.y + k0.z + q0;
    return all > mine ? 1.0 - mine / all : 0.0;
}

// The water's own dye [c0] ([a0] solid through the dot's middle) as dye (dyeTap's): its absorbances
// and amount.
float4 ownDye(float3 c0, float a0) {
    float q0 = -log(max(1.0 - clamp(a0, 0.0, 1.0) * DYE_SHARE, 1e-4));
    return float4(-log(clamp(c0, 0.004, 1.0)) * q0, q0);
}

// The water's liquids at [g] (the dye map's cells), mixed (wdy): their colour and how much dye
// they hold (0 clear water, 1 full ink), blended between cells as the liquids are, straight by
// how much dye each brings (premultiplied in the map), as a body colour (dyeAt's).
float4 liquidsAt(float2 g, float3 none) {
    float4 d = inkSmooth(g);
    if (d.a < 0.002) return float4(none, 0.0);
    return float4(clamp(d.rgb / d.a, 0.0, 1.0), clamp(d.a, 0.0, 1.0));
}

// Where the lamp stands is [lamp].xyz, for everything lit: the gel's dome, its surface, the skin's glow.
// How high the usual lamp stands (up and to the left, toward the eye: (-0.45043, -0.60057, 0.66063)),
// and how long its way is along the screen.
static const float LAMP_Z0 = 0.66063;
static const float LAMP_FLAT = 0.75071;


// Halfway between the lamp and the eye (straight out of the screen): a face tilted to it mirrors the lamp.
float3 halfV() {
    return normalize(lamp.xyz + float3(0.0, 0.0, 1.0));
}

// The lamp's light on a face flat to the screen, wrapped [wr] round, at full brightness. A lamp
// lower than the usual one counts as that one: the body colour is what a flat face shows under the
// usual lamp or a higher one, and a low lamp leaves the flat face as dim as it lights it.
float lampFlat(float wr) {
    return (max(lamp.z, LAMP_Z0) + wr) / (1.0 + wr);
}

// The lamp's share of the light on a flat face: 1 with the lamp on full, 0 with it off.
float lampShare(float wr) {
    float lt = clamp(lightCol.a, 0.0, 1.0);
    float lf = lampFlat(wr);
    return lt * (0.08 + lf) / (0.08 + lt * lf);
}

// How much brighter (or darker) the surface [sf] (as [surfaceAt] gives it) lights a flat face
// lit from [l], [str] strong: for the inner glow, lit as the gel under it is.
float surfaceLight(float3 sf, float str, float3 l) {
    float3 nd3 = normalize(float3(-sf.xy * str * 1.4, 1.0));
    return str * ((dot(nd3, l) - l.z) * 1.6 + sf.z);
}

// Colours are worked out in linear light and turned back at the end (a 2.2 power each way).
float3 toLin(float3 c) {
    return pow(max(c, ((float3)(0.0))), ((float3)(2.2)));
}

float3 toSrgb(float3 c) {
    return pow(max(c, ((float3)(0.0))), ((float3)(0.4545455)));
}

// The lamp's light on a face of the skin tilted to [n] (a unit normal), as bright as the lamp is
// and wrapped [wr] round the dome as light scattering inside gel is.
float lampLight(float3 n, float wr) {
    return clamp(lightCol.a, 0.0, 1.0) * max((dot(n, lamp.xyz) + wr) / (1.0 + wr), 0.0);
}

// The room's light on that face: even (Ambient, lamp.w), and with the lamp on what its light
// bounces back from above, so a little lighter there.
float roomLight(float3 n) {
    return 0.08 * lamp.w - 0.05 * n.y * clamp(lightCol.a, 0.0, 1.0);
}

// The light falling on a face of the skin tilted to [n]: the room's and the lamp's, exposed so
// that it is 1 on a face flat to the screen under the usual room and a lamp of any brightness (the
// body colour is what a flat face shows). With the lamp off it is the room's alone, the same on
// every face: Ambient itself, 1 as usual and 0 dark.
float skinLight(float3 n, float wr) {
    float level = 0.08 + clamp(lightCol.a, 0.0, 1.0) * lampFlat(wr);
    return max(roomLight(n) + lampLight(n, wr), 0.0) / level;
}

// The light's mirror image on a face tilted to [n]: a GGX lobe of roughness squared [a2], 1 at its
// brightest (the face tilted halfway between the light and the eye).
float skinSpec(float3 n, float a2) {
    float nh = max(dot(n, halfV()), 0.0);
    float q = nh * nh * (a2 - 1.0) + 1.0;
    float s = a2 / max(q, 0.0001);
    return s * s;
}

// The skin's dome over any shape: a membrane held at the shape's outline and pushed up evenly from
// below (engine::look::dome), smooth everywhere. A distance to the nearest edge folds along the
// lines as far from two edges (a square's diagonals), and a dome drawn from it shows them as a
// faint cross (Olex 2026-12-24, Swipely's small goo). So the app reads the shape's dome map (the
// engine makes it once for a shape), and hands [look] and gives back from [accentTaps] the depth
// domeDepth makes of it, in place of its distance; only the coverage [ac] is the distance's.
// A circle's distance is its dome's already, and needs no map.
// The cells of a box's map across half its smaller side, and how far below the outline a map goes.
static const float DOME_CELLS = 40.0;
static const float DOME_LOW = 0.25;
// The membrane's height as a map holds it, 16 bits over red and green: 1 at its top, 0 on the
// outline, less past it.
float domeHeight(float4 t) {
    return (t.r * 256.0 + t.g) * (255.0 / 65535.0) * (1.0 + DOME_LOW) - DOME_LOW;
}
// How deep under the outline a round drop [wl] wide stands as high as that ([h], domeHeight), as
// domeAt takes it; past the outline, the distance [d] itself.
float domeDepth(float d, float h, float wl) {
    return d < 0.0 ? wl * (sqrt(clamp(1.0 - h, 0.0, 1.0)) - 1.0) : d;
}

// How high the skin's dome stands at a point [d] from the edge (negative inside) of a part
// [wl] wide (its half width there): 0 on the edge, 1 along its middle, round as a drop between.
float domeAt(float d, float wl) {
    float t = clamp(1.0 + d / max(wl, 1.0), 0.0, 1.0);
    return sqrt(max(1.0 - t * t, 0.0));
}

// How thick the water is where the skin's dome stands [hgt] high (domeAt) and the liquid is [dep]
// deep (1 even: a sealed liquid's, everywhere), 1 through the dot's middle: the film's own
// thickness (EDGE, the skin's edge) and the dome over it, [fullness] high, against what they come
// to through the middle (a flat film is the same all over), times the liquid's depth. The one
// thickness everything that reads one takes.
// In Clear when Thick (thk) it is the dye's thickness: the depth mirrored about the even fill (2 - depth, down to the
// same 0.04 as See-through's thinnest), so the dye per area is what was there and the deep parts hold the least of it.
// [dep].y is Flow clearness's share of the dye's thickness here (flowClearAt, already faded out toward the limb), 1 none:
// the dye's depth (the liquid's, or its mirror) is taken that much thicker or thinner, kept within the same 0.04 to 2.
float thickAt(float hgt, float2 dep) {
    float up = (1.0 - EDGE) * fullness;
    float dd = thk.x > 0.5 ? max(2.0 - dep.x, 0.04) : dep.x;
    if (dep.y != 1.0) dd = clamp(dd * dep.y, 0.04, 2.0);
    return (EDGE + up * hgt) / (EDGE + up) * dd;
}

// What gets through water [th] thick (thickAt) whose dye is [a] solid through the dot's middle:
// Beer and Lambert, e^(-q th) with the dye's amount q = -ln(1 - a), so (1 - a)^th. The one law of
// how much the water covers: an alpha of 1 is dye without end, solid however thin the water (it is
// never nothing thick); anything less is clearer where thin and more solid where thick or deep.
// (Past 0.999 it is solid: the dye map's 8 bits hold nothing between that and 1.)
float passAt(float a, float th) {
    float t = 1.0 - a;
    if (t < 0.001) return 0.0;
    return exp(th * log(t));
}

// What gets through water [th] thick (thickAt) whose dye is [a] solid through the dot's middle, where
// the dome stands [hgt] high (domeAt: 1 face on, 0 on the limb, as the skin's glow reads it): passAt,
// and Clear where thin [clr]. Clear water's way through is its thickness over the cosine of the angle
// the eye sees it at (Beer and Lambert), th / hgt, and it is clearer the thinner it is, the share
// (th / 2)^2 of its dye left in the way: water twice as deep as the even fill keeps all of its colour,
// the even fill face on a quarter, a film hardly any. How much of that clear water there is falls
// off as the dome turns from the eye, [clr] face on to none from HGT_CLEAR down, so the limb, where
// the skin's glow is brightest, is never changed, and the flat faces are changed most. Dye without end
// (an alpha of 1) is a tenth short of it there, so a solid colour clears too. Past 1 (up to 3, Clear
// where thin's 300 %) the water there is clearer still: what is left of its dye's depth is scaled down
// by 0.03^x (x 0 at 1, 1 at 3, falling off toward the limb as above), so a solid body's face-on middle
// goes nearly clear while deep water keeps more colour than thin and the limb is as it was.
// [fc] is Flow clearness's share of the dye's thickness (thickAt's dep.y, 1 none): where it thins the dye, dye without end
// (an alpha of 1) is up to a tenth short of it, as it is for Clear where thin, so a solid colour thins too.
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

// What the water lets through, a colour at a time, of light from behind it ([s] the share of its
// thickness in front of it; [hgt], [dep] as thickAt takes them): Beer and Lambert in each channel, the
// dye [c] stopping what its colour lacks of it, as solid as its alpha in a channel the colour has none
// of (so as the body covers: waterPass) and nothing in one it has all of. A deep, dark colour lets
// hardly anything through; clean water (alpha 0) all of it, untinted.
float3 waterFilter(float4 c, float pa, float s, float hgt, float2 dep) {
    float top = max(pa, c.a);
    float ab = clamp(c.a / max(top, 0.0001), 0.0, 1.0);
    float th = thickAt(hgt, dep) * s;
    float3 b = clamp(toLin(c.rgb), 0.0, 1.0);
    return float3(waterPass(ab * (1.0 - b.r), th, hgt, dep.y), waterPass(ab * (1.0 - b.g), th, hgt, dep.y), waterPass(ab * (1.0 - b.b), th, hgt, dep.y));
}

// What the dye lets through of light given off inside the water, on its way to the eye, a colour at
// a time: [c] the water's dye here (the body colour's and the items' ink, as gelLit takes it), [b]
// the body colour's own dye alone, [pa] the accent's opacity, [s] the share of the water's
// thickness in front of the light (0 at the skin, 1 under all of it), [hgt] the dome's height here
// and [dep] the liquid's depth (thickAt).
// The water in front covers the light as much as that share of its thickness says (passAt, the
// body's own cover in gelLit), and what it covers it lets through in the dye's
// colour. The Emission colour is the light as it shows through the body's own water, so only what
// the dye stops beyond that is taken out: nothing over clean water, nothing where the dye is the
// body colour's alone (all 1, exactly), and over a clear body colour all that the ink stops.
float3 dyeFilter(float4 c, float4 b, float pa, float s, float hgt, float2 dep) {
    float top = max(pa, max(c.a, b.a));
    float ac = clamp(c.a / max(top, 0.0001), 0.0, 1.0);
    float ab = clamp(b.a / max(top, 0.0001), 0.0, 1.0);
    float th = thickAt(hgt, dep) * s;
    float3 fc = max(lerp(((float3)(1.0)), toLin(c.rgb), 1.0 - waterPass(ac, th, hgt, dep.y)), ((float3)(0.0001)));
    float3 fb = max(lerp(((float3)(1.0)), toLin(b.rgb), 1.0 - waterPass(ab, th, hgt, dep.y)), ((float3)(0.0001)));
    return lerp(((float3)(1.0)), clamp(fc / fb, 0.0, 1.0), GLOW_DYE);
}

// [c] (the water's dye here: its colour, its alpha how solid the body is) as water inside a clear gel skin, at p:
// its field [d] there, [rr] its radius, [wl] its half width there (the dot's, the tail's, the
// drop's where it is), [ce] its middle and [dep] the liquid's depth there (1 even). One model, its dome [fullness] high (0: a flat film, which is a flat fill):
//  - Height: a dome over the melted shape, round across each part's own width (domeAt).
//  - One normal for every light: the dome's (its direction from the field's slope, four taps; its
//    steepness the dome's own), tilted by the skin's relief [sf], [ss] strong (the surface pattern
//    and the liquid's own surface).
//  - The lamp (lamp.xyz) and the room's even light: diffuse wrapped round the dome
//    (skinLight), in the lamp's colour as far as the light on a face is the lamp's, the light's mirror image as a GGX lobe as wide as the skin is rough (gelM.x; the
//    relief breaks it into glints), and the sky mirrored by Fresnel's law (Schlick): hardly in the
//    middle, fully where the skin curves away, more all over as it turns to metal (gelM.y).
//  - Absorption (Beer and Lambert, passAt): the body colour is the water's dye, and it covers as
//    much as the water is thick (thickAt: the dome's height times the liquid's depth),
//    1 - (1 - alpha) ^ thickness, so alpha is how solid the middle is, the edge and thin parts are
//    clearer and deep parts more solid. The one law for every dye (the body colour's, the items'
//    ink) and nothing besides it: no other tint or opacity goes with the thickness.
//  - Light inside: the light that went through the water gathers in a crescent on the far side,
//    brightest where the water is thin, tinted by it.
//  - Skin tightness (skinK.x more than 0): the skin is a membrane over the gel, with its own
//    smoother relief [kr] (as [sf], at the same strength [ss]). The light's mirror image and the
//    mirrored sky are the membrane's: one clean sheen as it tightens. The gel's own relief is the
//    layer under it: its shading shows through, a little softened, and its glints are an inner
//    layer's, wider and dimmer, only where the membrane doesn't glint already; they and the
//    sparkles are dimmed by what the film mirrors away (Fresnel), most at its grazing edge.
//  - Contents: pearl [lq].z, sparkles [sp] (flakes of the skin: what they mirror of the light, in
//    its colour, in the body's as they turn to metal, flake.y), tinted by
//    the water over them. [fk] is what the dye in front of the sparkles lets through of the light
//    they mirror (dyeFilter; all 1: nothing taken out).
// All of that light is the lamp's, in its colour (lightCol; white is the old look), and its alpha
// how bright the lamp is: the mirror image, the mirrored sky, the surface's glints, the crescent,
// the gradient of the diffuse shading and what the relief adds to it, and, scaled before they come
// here, sparkles [sp] and pearl [lq]. With the lamp off none of it is there: the body is its
// colour under the room's even light (Ambient), flat, and the skin's own glow over it (main).
// What comes back is the body and its light together: the lit body as solid as the water covers,
// and over what that leaves clear, up to the accent's own opacity [pa], the light alone (mirrored
// light and sky, the crescent, glints, pearl and sparkles, each as strong
// as it is there). A clear body shows no body colour and no darkening, only the light.
float4 gelLit(float4 c, float2 p, float d, float rr, float wl, float2 ce, float r, float3 sf, float ss, float2 kr, float sp, float4 lq, float pa, float3 fk, float2 dep) {
    // The slope over a fifth of its radius each way, not a pixel, so where shapes melt together no
    // seam of their fields is lit as a line. Leaned toward its middle's outward way too, as a round drop's is.
    float e = clamp(rr * 0.2, 1.5, 14.0);
    // Only the dome's shading and its surface read the slope: sparkles and pearl alone
    // skip its four extra looks at the whole shape.
    float2 g = ((float2)(0.0));
    if (fullness > 0.0 || ss > 0.0) {
        float4 tp = accentTaps(p, e, r);
        g = float2(tp.x - tp.y, tp.z - tp.w);
    }
    float gl = length(g);
    float2 nd = gl > 0.0001 ? g / gl : ((float2)(0.0));
    float2 at = p - ce;
    float la = length(at);
    if (la > 0.5) {
        float2 m = nd + at / la * 0.5;
        float lm = length(m);
        nd = lm > 0.0001 ? m / lm : nd;
    }
    // Where the taps reach across the middle of something thinner than they are apart (the tail, the
    // drop's neck), the slope they measure passes through nothing there instead of flipping from one
    // side's to the other's: the tilt follows it, so a thin part is rounded across its width, with no
    // crease down its middle. On the dot itself the slope is whole, and nothing changes.
    nd *= min(gl / (2.0 * e) * 1.5, 1.0);
    // 0 along its middle, 1 at its edge; the round drop's height there, and the normal of the dome
    // that stands [fullness] of it high: its slope is that much of the drop's (flat at 0).
    float t = clamp(1.0 + d / max(wl, 1.0), 0.0, 1.0);
    float hgt = sqrt(max(1.0 - t * t, 0.0));
    float3 n0 = normalize(float3(nd * (t * fullness), max(hgt, 0.001)));
    // The skin's relief tilts it, as a normal map does: the one normal every light below reads.
    float3 n = n0;
    if (ss > 0.0) n = normalize(float3(n0.xy - sf.xy * ss * 1.4, n0.z));
    // Skin tightness: the membrane's own normal, tilted only by what the gel's relief still raises
    // on it; with no membrane it is the gel's.
    float tight = clamp(skinK.x, 0.0, 1.0);
    float3 nk = n;
    if (tight > 0.0 && ss > 0.0) nk = normalize(float3(n0.xy - kr * ss * 1.4, n0.z));

    // The skin: gloss to roughness, reflection to how much of a metal it is.
    float gloss = clamp(gelM.x, 0.0, 1.0);
    float mt = clamp(gelM.y, 0.0, 1.0);
    mt = mt * mt;
    float wr = lerp(0.45, 0.25, gloss);
    // Cloudiness: light scattered inside the gel reaches further round the dome, so its dark side softens.
    float cl = cloud * fullness;
    if (cl > 0.0) wr += cl * (1.6 - wr);
    float ro = 1.0 - gloss;
    float al = lerp(0.08, 0.7, ro * ro);
    float a2 = al * al;
    // The light: its colour in linear light, and how strong it is.
    float lt = clamp(lightCol.a, 0.0, 1.0);
    float3 lcol = toLin(lightCol.rgb);

    // Diffuse: the dome's own light, and what the relief adds to it or takes away (with the light it
    // throws itself, caustics), [ss] strong. The body colour is what a flat face shows; a dome's
    // sides turn from the lamp, so it is exposed to keep its light as a whole the flat face's (a
    // round drop's is 5/6 of it, a flat film's all of it).
    float e0 = skinLight(n0, wr);
    float f2 = fullness * fullness;
    // (Only the lamp's light falls off round the dome: the room's needs no such exposure.)
    float lw = lampShare(wr);
    float shade = e0 / (1.0 - lw * f2 / (3.0 * (1.0 + f2)));
    // The lamp's colour tints the body as far as the light on this face is the lamp's.
    float ll = lampLight(n0, wr);
    float3 tintL = lerp(((float3)(1.0)), lcol, ll / max(ll + max(roomLight(n0), 0.0), 0.0001));
    float s0 = skinSpec(n0, a2);
    // What a flat face mirrors of the lamp and the sky is in the body colour already: only what a
    // face shows more than that is light added to it. So a flat film is its colour, exactly.
    float sF = skinSpec(float3(0.0, 0.0, 1.0), a2);
    float s1 = s0;
    // The sky mirrored (Schlick's Fresnel): from water's few percent face on to all of it at a grazing edge.
    float f0 = 0.02 + 0.9 * mt;
    float om = 1.0 - clamp(nk.z, 0.0, 1.0);
    float om2 = om * om;
    float fr = f0 + (1.0 - f0) * om2 * om2 * om;
    // What the film lets through of the light of what lies under it (1 with no membrane).
    float tr = 1.0;
    if (tight > 0.0) tr = 1.0 - tight * fr;
    if (ss > 0.0) {
        if (tight > 0.0) {
            // The membrane's own relief shades it; what the gel's adds to that shows through the film, softened.
            float dk = (skinLight(nk, wr) - e0) * 3.5;
            float dg = (skinLight(n, wr) - e0) * 3.5 + sf.z * 2.0 * lt;
            shade += ss * (dk + (dg - dk) * (1.0 - 0.7 * tight));
            // The light's mirror image is the membrane's: one clean sheen, up to half again as bright
            // as a film drawn taut is smoother than the gel's own face. The gel's glints are an inner
            // layer's, on a wider lobe and dimmer, only where the membrane doesn't glint itself.
            float ai = lerp(al, 0.7, 0.3 * tight);
            float a2i = ai * ai;
            s1 = skinSpec(nk, a2) * (1.0 + 0.5 * tight) + max(skinSpec(n, a2i) - skinSpec(nk, a2i), 0.0) * (1.0 - 0.4 * tight) * tr;
        } else {
            shade += ss * ((skinLight(n, wr) - e0) * 3.5 + sf.z * 2.0 * lt);
            s1 = skinSpec(n, a2);
        }
    }
    shade = max(shade, 0.0);
    // The light's mirror image on the dome and its relief (more than a flat face's).
    float hl = lt * clamp((gloss * gloss * 0.9 + 0.05) * (s1 - sF), 0.0, 1.0);
    // The sky is mirrored by the same face as the light: the membrane's (the gel's own with none).
    float up = clamp(0.5 - 0.5 * nk.y, 0.0, 1.0);
    float rf = lt * clamp(fr * (0.08 + 0.85 * up * up) - f0 * SKY_FLAT, 0.0, 1.0);

    // The water: how solid the body is against the most it could be, and how much it covers here.
    float top = max(pa, c.a);
    float ab = clamp(c.a / max(top, 0.0001), 0.0, 1.0);
    float cv = 1.0 - waterPass(ab, thickAt(hgt, dep), hgt, dep.y);
    // Cloudiness: what the gel scatters on the way through it, more where it is thick; it covers as dye does.
    float sc = cl > 0.0 ? cl * (1.0 - exp(-2.0 * hgt * dep.x)) : 0.0;
    if (sc > 0.0) cv = 1.0 - (1.0 - cv) * (1.0 - 0.8 * sc);
    // Its colour in linear light.
    float3 base = toLin(c.rgb);
    // The body colour's hue at full brightness: what the water tints light passing through it.
    float3 hue = base / max(max(base.r, max(base.g, base.b)), 0.05);
    // A metal's mirror takes its colour; water's is the light's own.
    float3 mc = lcol * lerp(((float3)(1.0)), hue, mt);
    // What lies in the water (pearl, sparkles) shines in the light's colour, tinted by the water over it.
    float3 dc = lcol * lerp(((float3)(1.0)), hue, 0.3 * ab * hgt * fullness);
    // A flake mirrors the light as the skin does: in the light's colour, in the body's as it turns to metal.
    float fm = clamp(flake.y, 0.0, 1.0);
    // What the dye in front lets through: its colour tints the glint, and what it stops dims it.
    float fkm = max(max(fk.r, max(fk.g, fk.b)), 0.0001);
    float3 fc = dc * lerp(((float3)(1.0)), hue, fm * fm) * (fk / fkm);

    float3 rgb = min(base * tintL * shade + mc * (hl + rf), ((float3)(1.0)));
    if (sc > 0.0) {
        // The scattered light is the lamp's and the room's, in the dye's colour, paler where the way through the gel
        // is short and deepening with it; lit as softly as the wrapped light falls there (none with no light at all).
        float3 scol = lerp(((float3)(1.0)), lcol, lw) * pow(hue, ((float3)(0.5 + 1.5 * hgt * max(ab, 0.3)))) * clamp(0.3 * min(lt + lamp.w, 1.0) + 0.7 * e0, 0.0, 1.0);
        rgb = lerp(rgb, min(scol, ((float3)(1.0))), 0.6 * sc);
    }
    // Pearl shimmer: brighter, a little silvery, where the flakes face the light; darker across it.
    float pm = 1.0 + 0.45 * lq.z;
    rgb = clamp(rgb * pm * pm + dc * (max(lq.z, 0.0) * 0.12), 0.0, 1.0);
    float ps = clamp(max(lq.z, 0.0) * 1.5, 0.0, 1.0);
    // Light inside: what went through the water gathers in a crescent on the side away from the
    // light, brightest where the water is thinner than through the middle (nowhere in a flat film); none through a metal.
    // In cloudy gel it is light scattered on through the thin parts all round, e^(-sigma thickness),
    // more of it stopped the more dye there is and deeper in its colour; the crescent is what is
    // left of that in clear gel.
    float thin = fullness * (1.0 - hgt);
    float far = smoothstep(-0.2, 0.6, dot(nd, -lamp.xy));
    float thru = 0.4 * thin * sqrt(thin) * far;
    float3 kc = lcol * lerp(((float3)(1.0)), hue, 0.35 * ab);
    if (cl > 0.0) {
        thru = lerp(thru, 0.5 * exp(-(1.5 + 3.0 * ab) * hgt) * lerp(far, 1.0, 0.5), cl);
        kc = lcol * lerp(((float3)(1.0)), pow(hue, ((float3)(1.0 + hgt))), min((0.35 + 0.5 * cloud) * ab, 1.0));
    }
    float rk = lt * clamp(thru * (1.0 - mt), 0.0, 1.0);
    rgb = lerp(rgb, kc, rk);
    // Sparkles glint over any colour: tiny mirrors in the water, so their light is added to the
    // water's and never paints over it, and only their bright cores count (a speck, not a smudge).
    // (The lamp's brightness dims them as it does every mirrored light: in proportion.)
    float sk = clamp(sp, 0.0, 1.0) * fkm * lt;
    // Under a membrane they lie in the gel: seen through the film.
    if (tight > 0.0) sk *= tr;
    rgb = min(rgb + fc * sk, ((float3)(1.0)));
    // The light alone, for what the body leaves clear: each in its own colour, as strong as it is there.
    float tk = ps + hl + rf + rk + sk;
    float3 lc = ((float3)(1.0));
    if (tk > 0.0001) lc = (dc * ps + fc * sk + mc * (hl + rf) + kc * rk) / tk;
    float ls = 1.0 - (1.0 - ps) * (1.0 - hl) * (1.0 - rf) * (1.0 - rk) * (1.0 - sk);
    float ba = top * cv;
    float lo = (top - ba) * ls;
    float oa = ba + lo;
    if (oa <= 0.0001) return float4(toSrgb(rgb), 0.0);
    return float4(toSrgb((rgb * ba + lc * lo) / oa), oa);
}

// The skin as a thin shell that glows all through and swallows some of its own light, seen where
// the dome's normal is [cz] to the eye (1 face on, 0 on the limb): [h] its thickness in the part's
// half widths, [kk] its optical depth along the limb (0 clear). The eye looks through h / cz of it,
// at most the longest way through a shell that thick on a round drop, sqrt(2 h) (the limb's chord:
// it stays finite at the outline). x: the light it shows, 1 on the limb whatever [kk] (so Skin glow
// is what the limb shows): the path's share of the limb's for a clear skin, saturating as it
// swallows its own light, (1 - e^(-kk s)) / (1 - e^(-kk)). y: what it covers of what is behind it,
// 1 - e^(-kk s). [n] is Edge focus (edgeN): the way through is h / cz^n, 1 the real shell's. More
// than 1 keeps the light to where the dome turns sideways: face on (cz 1) it is as it was, and the
// sides reach the limb's brightness further in. There the chord's cap is eased in (a soft minimum,
// more of it the further past 1), so the band it fills has no crease at its inner edge; at 1 it is
// the plain cap, exactly. It never shows more than the limb does. Less than 1 spreads it over the
// face. (app.swipely.menu.InnerFx.shellLight is the same, for the flat marker and the tests.)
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

// The light the liquid's dye gives off all through it (Liquid glow, lqG.x: the dye is fluorescent), as
// the eye sees it where the dome stands [hgt] high (domeAt) over liquid [dep] deep, a colour at a time
// in linear light: [c] the water's dye there (the Liquid colour's and the items' ink, as they are mixed
// there) and [pa] the accent's opacity, [ls] the skin's share of the part's half width (lqG.y) and [cl]
// Cloudiness's share (cloud times fullness). Each bit of water gives off as much light as it holds dye,
// in the dye's own colour (clean water gives off none: a clear liquid with inks glows only where the
// inks are, each in its colour), and the same dye and the water's thickness swallow it on its way out
// (Beer and Lambert, waterPass): through a column [th] thick whose dye lets T of the light through,
// th (1 - T) / (-ln T) of what a bit gives off: as thick as the water is where the dye swallows none
// of that colour, levelling off at what the dye lets out where it is dense, so a dye glows in its own
// colour, deeper where thick, and never past what it lets through. It follows the liquid's depth as
// it sloshes, and Clear where thin as all the water does. A cloudy
// gel scatters it round, from the thick middle out to the thin edge. The skin catches it (shellGlow,
// its optical depth lqG.z along the limb): a milky skin covers that much of it, most at the limb,
// and gives it on toward the eye as the light round it inside is (the middle's, all the liquid's
// way across), a soft rim lit from within; a clear skin lets it straight through. It comes back in
// linear light, for lqG.x of it (main adds it to the body in linear light). The Emission colour is the
// skin's alone: it is no part of this.
float3 liquidLight(float4 c, float pa, float hgt, float2 dep, float cl) {
    float top = max(pa, c.a);
    float ab = clamp(c.a / max(top, 0.0001), 0.0, 1.0);
    float3 b = clamp(toLin(c.rgb), 0.0, 1.0);
    float th = thickAt(hgt, dep);
    float tm = thickAt(1.0, dep);
    float3 v = ((float3)(0.0));
    float3 vm = ((float3)(0.0));
    for (int i = 0; i < 3; i++) {
        float ai = ab * (1.0 - b[i]);
        float t = waterPass(ai, th, hgt, dep.y);
        float tt = waterPass(ai, tm, 1.0, dep.y);
        float q = -log(max(t, 1e-6));
        float qm = -log(max(tt, 1e-6));
        // What a bit of water gives off of this colour: as much as it holds dye, as much as the dye has of it.
        float e = ab * b[i];
        v[i] = e * (q < 1e-4 ? th : th * (1.0 - t) / q);
        vm[i] = e * (qm < 1e-4 ? tm : tm * (1.0 - tt) / qm);
    }
    v = lerp(v, vm, 0.6 * cl);
    float sc = shellGlow(hgt, lqG.y, lqG.z, edgeN.y).y;
    return v * (1.0 - sc) + vm * (LIQ_CATCH * sc);
}

// How hard the liquid is stirred at [g] (a place on the liquid's grid, as liqMap is read), s (1 a fast stream); both
// readers ease it into a soft ceiling, s / sqrt(1 + s s), 0..1. Read by Flow glow (lqG.w: the liquid's dye lights up
// where it is stirred, as living light does, bioluminescent plankton flashing where the water shears past itself; the
// light Liquid glow gives off is multiplied by 1 + lqG.w times the eased s, so 100 % lights the busiest eddies about
// three quarters brighter and nothing burns out) and by Flow clearness (thk.y, flowClearAt). How hard it is stirred:
// mostly its shear (how fast the flow slides past or stretches itself, per radius: the edges of eddies and the wakes
// behind them; never its turning, so the middle of a swirl, which only spins and stirs nothing, stays as calm water),
// against FLOW_SHEAR, and a quarter its speed against FLOW_FAST (the sloshing liquid's usual fast flow and shear, so 1 each is a fast stream). It reads the
// flow alone, with no clock of its own, so it dies away just as the flow settles. Smooth: the flow is
// read at FLOW_TAPS places round [g], FLOW_TAP of swipely's own cells off (CELL_REF radii, whatever the grid) and turned off the grid's axes (each
// bilinear, so neither the grid's cells nor their seams show), its speed their mean and its change
// across their least squares fit; the map holds the nearest liquid's flow past its wall, so nothing
// changes at the goo's edge.
static const float FLOW_FAST = 3.0;
static const float FLOW_SHEAR = 20.0;
static const float FLOW_TAP = 1.0;
// swipely's own cell: its 40 across 2 x 2.6 radii. The taps keep that distance on any grid, so the
// flow's glow and clearness look alike on a finer or coarser grid.
static const float CELL_REF = 0.13;
static const int FLOW_TAPS = 6;
// The shear the liquid remembers (liqMap's alpha, from the liquid on the graphics chip): how hard the
// water has been stretched lately as it travelled, the shear along its path eased over a moment
// (engine::gpu::liquid's STIR_MEMORY), square-rooted against STIR_MOST. Ink shows how much it has been
// stretched on its way, not the shear at one instant: a swirl's water flows on through the spots where
// its own shear and a neighbour's cancel, and those spots no longer read as still water. 255 (the
// liquid on the processor, which keeps no memory): the shear read here, now.
static const float STIR_MOST = 80.0;
float flowStirAt(float2 g) {
    float2 g0 = ((float2)(0.5));
    float2 g1 = flowN2() + 1.5;
    float tap = FLOW_TAP * CELL_REF / cellR();
    float spd = 0.0;
    float2 dx = ((float2)(0.0));
    float2 dy = ((float2)(0.0));
    for (int i = 0; i < FLOW_TAPS; i++) {
        float an = 0.2618 + 6.2832 * float(i) / float(FLOW_TAPS);
        float2 d = float2(cos(an), sin(an));
        float2 v = (liqSmooth(clamp(g + d * tap, g0, g1)).rg * 255.0 - 128.0) / 127.0 * 6.0;
        spd += length(v);
        dx += v * d.x;
        dy += v * d.y;
    }
    // Round a circle of taps r off, the sum of d d is FLOW_TAPS r r / 2 each way; r in radii.
    float r = FLOW_TAP * CELL_REF;
    float sc = 2.0 / (float(FLOW_TAPS) * r);
    dx *= sc;
    dy *= sc;
    // The shear alone: the flow's change less its plain turning. dx is how the flow changes to the right and dy
    // downward; (dx.x, dy.y) is its stretching and dx.y + dy.x its sliding. A flow that slides past itself counts
    // as its whole change, and one that only turns as nothing.
    float slide = dx.y + dy.x;
    float shear = sqrt(2.0 * (dx.x * dx.x + dy.y * dy.y) + slide * slide);
    float kept = liqSmooth(clamp(g, g0, g1)).a * 255.0;
    if (kept < 254.5) {
        float m = kept / 254.0;
        shear = STIR_MOST * m * m;
    }
    float s = 0.75 * shear / FLOW_SHEAR + 0.25 * spd / (float(FLOW_TAPS) * FLOW_FAST);
    return s;
}
// How fast the liquid moves at [g], in FLOW_FAST's (Glow from speed: glw.y).
float flowSpeedAt(float2 g) {
    float2 v = (liqSmooth(clamp(g, ((float2)(0.5)), flowN2() + 1.5)).rg * 255.0 - 128.0) / 127.0 * 6.0;
    return length(v) / FLOW_FAST;
}

// Flow clearness (thk.y, -1..1): what the dye's thickness is multiplied by where the liquid is stirred [s] hard
// (flowStirAt, eased into its soft ceiling as Flow glow eases it), by the one absorption law (thickAt, passAt). Plus: shear stretches the dye into thin streaks and mixes it
// out, so stirred water is clearer, FLOW_CLEAR_MIN of its thickness at 100 % where it is stirred hardest, and calm water
// as it was. Minus: stirred water clouds up, so the calm water is the clear part, FLOW_CLEAR_MIN of its thickness at
// -100 % where it is still, thickening back to all of it as it is stirred. How stirred is eased in over
// FLOW_CLEAR_FULL (about the sloshing liquid's busiest, which counts as all of it), and the thickness moves between the
// two in proportion (FLOW_CLEAR_MIN to the power of the share), so equal steps of the slider look like equal steps.
// It reads the flow alone, live, with no clock of its own: it follows the flow as it settles, and nothing lingers.
static const float FLOW_CLEAR_MIN = 0.04;
static const float FLOW_CLEAR_FULL = 0.8;
float flowClearAt(float s) {
    float u = smoothstep(0.0, FLOW_CLEAR_FULL, s / sqrt(1.0 + s * s));
    return pow(FLOW_CLEAR_MIN, abs(thk.y) * (thk.y > 0.0 ? u : 1.0 - u));
}

// A light [v] (display colour times its strength) as the screen can show it: what a channel has
// past its brightest spills into the others, so too much light burns toward white. The hot edge.
float3 burn(float3 v) {
    float3 ex = max(v - 1.0, ((float3)(0.0)));
    float3 c = min(v, ((float3)(1.0)));
    return c + (1.0 - c) * (1.0 - exp(-1.5 * (ex.r + ex.g + ex.b)));
}

// The skin's light [e] (as burn gives it, times its coverage) onto dst, which it covers by [t]:
// light is added, and what the skin swallows or mirrors away of what is behind it is taken out.
float4 glowOn(float4 dst, float3 e, float t) {
    float3 rgb = min(dst.rgb * (1.0 - t) + e, ((float3)(1.0)));
    float a = dst.a * (1.0 - t) + t;
    return float4(rgb, min(max(a, max(rgb.r, max(rgb.g, rgb.b))), 1.0));
}

// The goo at pixel p (px), over [o] (what the app drew under it, premultiplied), from the shape the
// app worked out there; it gives back the goo drawn over [o], premultiplied. The shape:
//  da  its depth at p (px, negative inside: domeDepth; a circle's distance)       ca  its colour, the water's dye (unpremultiplied)
//  pa  its level's opacity                           ow  1 where it is the liquid's own shape, else 0
//  ia  its skin glow's shell (px), sa how strong     ga  the skin glow's colour
//  ce  its middle (where the dome leans its normal)  rr  its radius, wl its half width here (px)
//  hk  1, or less where a hole leaves it out         ac  how much of the pixel it covers
//  r   the radius shapes melt over (px)              pc  where the surface pattern is centred (px)
//  glowOnly  only the skin's glow, for a pass that draws it alone: its light, and in alpha what it covers.
float4 look(float2 p, float4 o, float da, float4 ca, float pa, float ow, float ia, float sa, float4 ga, float2 ce, float rr, float wl, float hk, float ac, float r, float2 pc, bool glowOnly) {
    // The goo dot's surface here, once, for the gel and the glow alike.
    float3 sf = ((float3)(0.0));
    // Skin tightness: the same relief as the membrane over the gel takes it up (skinK), smoother; read only with a membrane.
    float2 kr = ((float2)(0.0));
    // How strongly that surface tilts the light: the pattern's strength, or the liquid's own where stronger.
    float ss = surf.x > 0.5 ? surf.y : 0.0;
    float sp = 0.0;
    // The sparkles as their flakes lie there, before anything lights them.
    float sp0 = 0.0;
    float4 lq = ((float4)(0.0));
    // The body colour's own dye, whatever ink the water holds: the water the Emission colour is seen through (dyeFilter).
    float4 cf = ca;
    // The light glowing sparkles shed into a cloudy gel round them (liqMap's blue), 0..1.
    float shed = 0.0;
    // The liquid's depth here against its even depth (hgtMap's blue): 1 in a sealed liquid, everywhere.
    float dep = 1.0;
    // The liquid's own depth for its glow (Liquid glow): 1 even.
    float gdep = 1.0;
    // Flow glow's share of the liquid's light here (flowStirAt): 1 none.
    float fgl = 1.0;
    // How much of the water's dye here is the inks', not the liquid's own (Ink's glow, glw.w).
    float inkShare = 0.0;
    // How much the water's dye glows here, as the liquids mixed say (wdy: the flow map's blue);
    // below 0, by glw instead.
    float mixGlow = -1.0;
    // Flow clearness's share of the dye's thickness here (flowClearAt): 1 none.
    float fcl = 1.0;
    bool maps = mapsOn();
    bool liq = maps && liqK.x + liqK.y > 0.0;
    bool fls = maps && flowS.x > 0.0;
    bool hgts = maps && (hgtK.x > 0.0 || hgtK.y > 0.0 || lqG.x > 0.0 || thk.y != 0.0);
    // The dot's surface, sparkles, liquid and gel are read only through its coverage [ac] (its
    // colour over the rest, its glow ac times its light): where it covers nothing they are skipped,
    // and where it covers less than AC_MIN (a melted dot's share fades out across the whole strip,
    // never quite to nothing) they could change no colour by a quarter of an 8 bit step.
    if ((surf.x > 0.5 || fls || liq || hgts) && da < 1e4 && ac > AC_MIN) {
        float sz = max(rr * surf.z, 1.0);
        // Squashed, swirled and broken finer round the dot's middle, then carried by the flow
        // (app.swipely.menu.Slosh), and warped by two noise layers sliding against it.
        float2 x0 = (p - pc) / sz;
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
                // The pattern's features are about one of its sizes across (finer while stirred): that wavelength's share.
                float kq = skinK.y * 6.2832 * surfK.x / max(surf.z, 0.05);
                kr = sf.xy / (1.0 + kq * kq);
            }
        }
        // Where p is on the liquid's grid.
        float2 q = (p - flowK.xy) / max(flowK.z, 1.0);
        float2 g = gridAt(q);
        if (fls) {
            // The liquid's flow here.
            float4 lm = liqSmooth(g);
            // (With wdy the blue is the liquids' glow, not light shed.)
            shed = wdy > 0.5 ? 0.0 : lm.b;
            // Little round dots: real particles the liquid carries, held in by the goo's own edge;
            // each where the flow has carried it since the liquid last stepped.
            float2 qp = q;
            if (flowAge > 0.0) qp -= (lm.rg * 255.0 - 128.0) / 127.0 * 6.0 * flowAge;
            // Flakes of the skin: as rough as it (or as their own gloss says), so the lamp's image on a
            // glossy flake is a brief sharp flash and on a matt one a long soft one; brighter the glossier
            // they are and brighter still as metal.
            float fg = clamp(flake.x, 0.0, 1.0);
            float fmt = clamp(flake.y, 0.0, 1.0);
            float fal = lerp(0.08, 0.7, (1.0 - fg) * (1.0 - fg));
            float2 pg = particleGlints(qp, flowS.y, fal * fal);
            // What they give off themselves reads them as they lie, whichever way they face.
            sp0 = flowS.x * pg.x;
            sp += sp0 * pg.y * (0.55 + 1.3 * fg) / 1.005 * (1.0 + 0.8 * fmt * fmt) / 1.008;
        }
        if (liq) {
            // The liquid's own looks, read from its flow where it is.
            // What is the liquid's and what isn't is told by the shapes themselves ([ow]), exact to the
            // pixel, never by the grid: its maps hold the nearest liquid's values past the wall.
            float inside = ow;
            float4 lm = liqSmooth(g);
            float2 vel = (lm.rg * 255.0 - 128.0) / 127.0 * 6.0;
            float spd = length(vel);
            if (liqK.x > 0.0 && ow > 0.0) {
                // The water's dye (the body colour's own and the items' inks, one field): its colour,
                // and how solid water that dyed is. It takes the flat colour's place as the body's
                // dye over all of the liquid's own shapes, to their very edge and past the liquid's
                // wall (the map holds the nearest liquid's dye there); nothing below tells the two apart.
                float4 dy = ((float4)(0.0));
                if (wdy > 0.5) {
                    dy = liquidsAt(g, ca.rgb);
                    mixGlow = lm.b * 4.0;
                } else {
                    dy = dyeAt(g, ca.rgb);
                    if (glw.z != glw.w) inkShare = ow * inkShareAt(g, ca.rgb, ca.a);
                }
                // The flat colour is the liquid's own dye alone: what the dye holds past it is ink.
                // Over the app's shallows only as much water stands as their depth leaves ([shoal]),
                // and the ink shows as much as the water it is in: none where they leave none, so ink
                // held in cells there never shows as the grid's squares (Olex 2026-12-17, Goo lab).
                float wet = clamp(1.0 - shoal * shoalAt(p), 0.0, 1.0);
                ca = lerp(ca, float4(dy.rgb, dy.a * pa), ow * wet);
            }
            if (liqK.y > 0.0) {
                // Flakes line up with the flow: they catch the light along one way, in silky streaks.
                float align = smoothstep(0.03, 0.9, spd);
                float2 dir = spd > 0.0001 ? vel / spd : float2(1.0, 0.0);
                float face = cos(2.0 * atan2(dir.y, dir.x) - 1.8);
                float silk = vnoise(float2(dot(q, dir) * 2.5, dot(q, float2(-dir.y, dir.x)) * 16.0));
                lq.z = liqK.y * align * face * (0.45 + 0.9 * silk) * inside;
            }
        }
        if (hgts) {
            float4 hm = hgtSmooth(g);
            float b = hm.b;
            // The liquid's own shapes ([ow], exact to the pixel), wherever there is any liquid at all (the
            // map holds the nearest liquid's surface past the wall, so nothing here steps with the grid's cells).
            float inside = ow * step(0.1, b);
            // The liquid's own depth, 1 even (the map's blue: the water's surface). With Shallows to
            // the pixel ([shoal]) the app's dip (Swipely's icons, Oryx's text: one rule) is drawn at
            // this very pixel from its zone ([shoalAt]), never from the grid's cells, so its edge
            // is as sharp or as soft as the zone (Olex 2026-12-17: "it must work like swipely").
            float bd = 2.0 * clamp((b * 255.0 - 64.0) / 191.0, 0.0, 1.0);
            if (shoal > 0.0) {
                bd = bd - shoal * shoalAt(p) * inside;
            }
            if (hgtK.x > 0.0) {
                // The liquid's own surface joins the pattern's: one slope, one strength, for every light.
                float2 hs = (hm.rg * 255.0 - 128.0) / 127.0 * 2.0 * inside;
                float s0 = ss;
                ss = max(s0, hgtK.x);
                sf = float3((sf.xy * s0 + hs * hgtK.x) / ss, sf.z * s0 / ss);
                if (skinK.x > 0.0) {
                    // The membrane over the liquid's own surface: its slope averaged over the
                    // screening length (four looks round this one, at most 0.3 radii off), then
                    // the share its widest swell (two radii long) keeps.
                    float oc = min(skinK.y, 0.3) / cellR();
                    float2 g0 = ((float2)(0.5));
                    float2 g1 = flowN2() + 1.5;
                    float4 h1 = hgtAt(clamp(g + float2(oc, 0.0), g0, g1));
                    float4 h2 = hgtAt(clamp(g - float2(oc, 0.0), g0, g1));
                    float4 h3 = hgtAt(clamp(g + float2(0.0, oc), g0, g1));
                    float4 h4 = hgtAt(clamp(g - float2(0.0, oc), g0, g1));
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
                // See-through where thin: that share of the water's thickness is the liquid's own depth, as the
                // map holds it: 1 even, down to a film where it has run thin and up to twice where it piles up.
                // The water covers as that thickness says (thickAt, passAt), and everything that reads a
                // thickness reads this one. Its dye is thinned with it (to four fifths of the body's at most),
                // so a solid colour is water with a depth too. Only the dye: the skin's light is the lamp's, whatever is under it.
                float w = hgtK.y * inside;
                dep = lerp(1.0, max(bd, 0.04), w);
                ca = float4(ca.rgb, ca.a * (1.0 - 0.2 * w));
                cf = float4(cf.rgb, cf.a * (1.0 - 0.2 * w));
            }
            // The liquid's glow comes from all the dye along the way, so it follows the liquid's own depth
            // always (brighter where Compressibility piles it up), whatever See-through where thin says of the body's cover.
            if (lqG.x > 0.0) gdep = lerp(1.0, max(bd, 0.04), inside * (1.0 - clamp(glw.x, 0.0, 1.0)));
            // Only the liquid's own shapes ([ow]) take its flow's light and clearness; any other dot's liquid is as it is.
            // How hard it is stirred is read once for both.
            bool fGlow = lqG.x > 0.0 && (lqG.w > 0.0 || glw.y > 0.0);
            if ((fGlow || thk.y != 0.0) && ow > 0.0) {
                float stir = flowStirAt(g);
                if (fGlow) {
                    float fast = glw.y > 0.0 ? flowSpeedAt(g) : 0.0;
                    fgl = lerp(1.0, 1.0 + lqG.w * stir / sqrt(1.0 + stir * stir) + glw.y * fast / sqrt(1.0 + fast * fast), ow);
                }
                if (thk.y != 0.0) fcl = lerp(1.0, flowClearAt(stir), ow);
            }
        }
    }
    // The dye's depth as everything that reads its thickness takes it (thickAt): the liquid's depth, and Flow clearness's
    // share of it, faded out as the dome turns from the eye as Clear where thin is (from HGT_CLEAR down none), so the
    // limb and the edge cover as they did and nothing steps at the outline.
    float2 tdp = float2(dep, 1.0);
    float2 tgd = float2(gdep, 1.0);
    if (fcl != 1.0) {
        float fw = lerp(1.0, fcl, smoothstep(HGT_CLEAR, 1.0, domeAt(da, wl)));
        tdp.y = fw;
        tgd.y = fw;
    }
    // The skin glow is the light the gel skin itself gives off, in the Emission colour ([ga]; the
    // lamp is no part of it). The skin is a thin
    // shell over the dome that glows all through and swallows some of its own light (shellGlow): seen
    // through more of it where the dome turns away (the same dome gelLit lights, domeAt), so it is
    // brightest and milkiest along the limb of whatever shape the skin has (the rim's lobes, the tail,
    // the drop) and dimmer and clearer face on. [sa] is how much it gives off (Skin glow: what a clear
    // skin's limb shows), [ia] how thick the shell is (px; each part's own share of its half width, so a
    // thin tail has a thin skin), fxA.x how much of its own light it swallows along the limb (its
    // optical depth there; 0 a clear skin, light only). What it swallows it also covers of the body
    // behind it, and at a grazing angle the skin mirrors instead of letting the body through (Fresnel,
    // as gelLit's mirrored sky). Where it gives off more than the colour can show,
    // the overflow spills into the other channels: the edge burns toward white (burn), nothing added.
    // fxA.y is the light scattered just outside. On its way to the eye the far skin's light passes
    // through the water and its dye, which dim and tint it (waterFilter); the near skin's doesn't.
    // The sparkles are flakes of the same skin and give off the same light where they lie ([sp0],
    // flake.z), at its plain strength at most, so they never pile up into burnt patches.
    // In a clear gel a flake's light shows at the flake alone: sparkles never light, tint or shade
    // the liquid or the body. A cloudy gel (cloud) scatters what glowing flakes give off on its way to
    // the skin: a soft, wide glow there, as strong as there are flakes under it ([shed], a smooth field
    // levelling off in a crowd, never a flake's or a cell's shape), tinted by the dye it came through.
    // Flakes that only mirror the lamp (flake.z 0) light nothing.
    // It is all added over the body as light is: nothing of a sparkle ever covers the body's colour or darkens it.
    float fe = flake.z > 0.0 ? min(flake.z, 1.0) * (0.6 * min(sp0 * sp0, 1.0) + 0.5 * flowS.x * shed * (1.0 - exp(-2.0 * cloud * fullness))) : 0.0;
    // The skin's light here (display colour, already times its coverage), what the skin covers of
    // what is behind it, and the flakes' light.
    float3 gS = ((float3)(0.0));
    float gT = 0.0;
    float3 gF = ((float3)(0.0));
    if (ia > 0.0 && (ac > 0.0 || fxA.y > 0.0)) {
        float cz = domeAt(da, wl);
        float sh = clamp(ia / max(wl, 1.0), 0.001, 1.0);
        float2 sg = shellGlow(cz, sh, fxA.x, edgeN.x);
        float kk = sa;
        if (fxB > 0.0) {
            // Finger dim: brighter on the side away from the finger, fading off toward it.
            float2 at = p - ce;
            float la = length(at);
            float2 to = fxF - ce;
            float lt = length(to);
            float facing = (lt > 0.5 && la > 0.5) ? 0.5 + 0.5 * dot(to / lt, at / la) : 0.5;
            kk *= lerp(1.0, 0.15 + 1.7 * (1.0 - facing) * (1.0 - facing), fxB);
        }
        if (ss > 0.0) {
            // The surface lights the glow as it does the gel under it, so the two move as one.
            // (It is the skin's light: with a membrane, by the membrane's own relief.) As the lamp
            // dims, the relief's tilt counts for less: with it off only its height does.
            float3 gd = normalize(lerp(float3(0.0, 0.0, 1.0), lamp.xyz, clamp(lightCol.a, 0.0, 1.0)));
            if (skinK.x > 0.0) kk *= max(1.0 + surfaceLight(float3(kr, sf.z), ss, gd), 0.0);
            else kk *= max(1.0 + surfaceLight(sf, ss, gd), 0.0);
        }
        float eg = sg.x * max(kk, 0.0);
        // Half of it comes from the near skin, in front of everything, and is added as light is. The
        // other half comes from the far skin, through all the water here: it reaches the eye only as
        // far as the water lets it through (waterFilter), dimmed by its thickness and tinted by its
        // dye, so it never lifts a deep colour, and shows through thin, clear water. Along the limb the
        // eye's way runs through the shell alone and misses the water inside it (a sphere [sh] thinner
        // is cut only where the dome stands above sqrt(sh (2 - sh)) high): there all of it is the
        // skin's, as bright as ever, tinted only by what ink the items poured (dyeFilter).
        float3 fg = ((float3)(1.0));
        if (GLOW_DYE > 0.0) {
            float ci = sqrt(sh * (2.0 - sh));
            float3 fw = lerp(dyeFilter(ca, cf, pa, 1.0, cz, tdp), waterFilter(ca, pa, 1.0, cz, tdp), smoothstep(ci, min(ci + 0.3, 1.0), cz));
            fg = 0.5 + 0.5 * fw;
        }
        float3 gl = toSrgb(toLin(ga.rgb) * fg) * eg;
        float cl = cloud * fullness;
        if (cl > 0.0) {
            // Cloudiness: the skin's light scattered inward by the gel, fading with the depth it has come
            // through (sooner the cloudier), in the water's tint and its dye's, deeper the further in.
            // A skin thinner than 1 % of the radius (lqG.y, Skin glow thickness) holds that much less light to
            // scatter, so a hairline skin's bright edge (a high Skin glow) doesn't flood the middle.
            float x = clamp(-da / max(wl, 1.0), 0.0, 1.0);
            float es = max(kk, 0.0) * min(lqG.y / 0.01, 1.0) * 0.5 * (1.0 - exp(-2.0 * cl)) * exp(-2.0 * x * (1.0 + 2.0 * cl));
            float dx = min(2.0 * x, 1.0);
            float3 wt = toLin(cf.rgb);
            wt = wt / max(max(wt.r, max(wt.g, wt.b)), 0.05);
            float wa = clamp(cf.a / max(max(pa, cf.a), 0.0001), 0.0, 1.0);
            float3 st = toLin(ga.rgb) * lerp(((float3)(1.0)), wt, wa * dx);
            if (GLOW_DYE > 0.0) st *= dyeFilter(ca, cf, pa, dx, cz, tdp);
            gl += toSrgb(st) * es;
        }
        gS = burn(gl) * ac;
        // What the body behind shows through: less what the skin swallows, less what it mirrors at a grazing angle.
        float mt = clamp(gelM.y, 0.0, 1.0);
        float f0 = 0.02 + 0.9 * mt * mt;
        // (The body's own face: the dome [fullness] high, as gelLit's mirrored sky, and as there only what it mirrors more than a flat face.)
        float czm = max(cz, 0.001);
        float om = 1.0 - czm / sqrt(czm * czm + fullness * fullness * (1.0 - czm * czm));
        float om2 = om * om;
        gT = ac * (1.0 - (1.0 - sg.y) * (1.0 - (1.0 - f0) * om2 * om2 * om));
        if (fxA.y > 0.0 && da > 0.0) {
            // An edge bloom: light scattered just past the crisp edge.
            gS += ga.rgb * ((1.0 - ac) * fxA.y * 0.6 * min(sa, 1.5) * exp(-da / max(rr * 0.21, 1.0)) * hk);
        }
    }
    if (fe > 0.0 && ac > 0.0) {
        // The flakes lie in the water's middle: half its thickness and dye is in front of them.
        float3 ff = GLOW_DYE > 0.0 ? dyeFilter(ca, cf, pa, 0.5, domeAt(da, wl), tdp) : ((float3)(1.0));
        gF = toSrgb(toLin(emitCol) * ff) * (fe * ac);
    }
    if (glowOnly) return float4(gS, max(gT, max(gS.r, max(gS.g, gS.b))));
    // What the sparkles mirror, and pearl, are the lamp's light: as strong as the lamp is bright.
    // (What the sparkles give off themselves is glow, above: the lamp's brightness is no part of it.)
    float lk = clamp(lightCol.a, 0.0, 1.0);
    lq = float4(lq.xy, lq.zw * lk);
    float4 cs = ca;
    if ((fullness > 0.0 || ss > 0.0 || sp > 0.0 || liq || hgtK.y > 0.0 || clr > 0.0 || fcl != 1.0) && ac > AC_MIN) {
        // The body is water in a gel skin (gelLit): it covers as its dye's amount (the alpha) and
        // its thickness say; over what that leaves clear, its light shows at the accent's own
        // opacity as strongly as it is there, and nothing of the body. [ca] is all the dye there
        // is, the body colour's and the items' ink alike, and this is the only place it is drawn:
        // one thickness, one shading, one skin, one light. (With none of those on, gelLit would
        // give back [ca] itself, a flat fill, so it is skipped.)
        // The sparkles lie in the water's middle: half its thickness is in front of what they mirror.
        float3 fk = ((float3)(1.0));
        if (GLOW_DYE > 0.0 && sp > 0.0) fk = dyeFilter(ca, cf, pa, 0.5, domeAt(da, wl), tdp);
        cs = gelLit(ca, p, da, rr, wl, ce, r, sf, ss, kr, sp, lq, pa, fk, tdp);
    }
    o = over(o, cs, ac);
    // The skin over it: what it covers of all that, then its own light and the flakes', added.
    if (glowOver < 0.5 && (gT > 0.0 || gS.r + gS.g + gS.b > 0.0)) o = glowOn(o, gS, gT);
    if (gF.r + gF.g + gF.b > 0.0) o = glowOn(o, gF, 0.0);
    // The liquid's own light (Liquid glow), through its water and its skin: added as light is, in
    // linear light (so a dark body takes no more of it than it lets out), over the body and the skin's
    // own glow, burning toward white past what the colour can show, and as solid as it is bright where the body is clear.
    if (lqG.x > 0.0 && ac > AC_MIN) {
        // The liquid's own dye glows by Liquid's glow and the inks by Ink's glow, each by its share of the dye.
        float own = mixGlow >= 0.0 ? mixGlow : lerp(1.0 + glw.z, 1.0 + glw.w, inkShare);
        float3 lv = burn(toSrgb(toLin(o.rgb) + liquidLight(ca, pa, domeAt(da, wl), tgd, cloud * fullness) * (lqG.x * fgl * ac * own)));
        o = float4(lv, min(max(o.a, max(lv.r, max(lv.g, lv.b))), 1.0));
    }
    return o;
}
