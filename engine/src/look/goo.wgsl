// Made by engine/shader/gen from engine/shader/goo.look (oleroma/modules): don't edit it, edit that
// and run the generator. The app splices it in where its own shader says "// @look".
struct Goo {
    lightCol: vec4f, // float4
    lamp: vec4f, // float4
    emitCol: vec4f, // float3
    cloud: vec4f, // float
    clr: vec4f, // float
    thk: vec4f, // float2
    lqG: vec4f, // float4
    glw: vec4f, // float4
    edgeN: vec4f, // float2
    gelM: vec4f, // float2
    skinK: vec4f, // float2
    surf: vec4f, // float4
    surfF: vec4f, // float2
    surfM: vec4f, // float3
    surfK: vec4f, // float2
    surfD: vec4f, // float4
    surfW: vec4f, // float4
    flowK: vec4f, // float3
    flowS: vec4f, // float3
    flowAge: vec4f, // float
    flake: vec4f, // float3
    liqK: vec4f, // float2
    hgtK: vec4f, // float2
    fullness: vec4f, // float
    fxA: vec4f, // float2
    fxB: vec4f, // float
    fxF: vec4f, // float2
    glowOver: vec4f, // float
    shoal: vec4f, // float
    wdy: vec4f, // float
    mapSmooth: vec4f, // float
};
@group(0) @binding(0) var<uniform> U: Goo;

const AC_MIN: f32 = 0.001;
const DYE_SHARE: f32 = 0.99752125;
const EDGE: f32 = 0.08;
const GLOW_DYE: f32 = 1.0;
const LIQ_CATCH: f32 = 0.8;

fn cover(d_in: f32, s_in: f32) -> f32 {
    var d = d_in;
    var s = s_in;
    if (s > 1.0) {
        return 1.0 - smoothstep(-s * 0.5, s * 0.5, d);
    }
    return clamp(0.5 - d, 0.0, 1.0);
}

fn over(dst_in: vec4f, c_in: vec4f, cov_in: f32) -> vec4f {
    var dst = dst_in;
    var c = c_in;
    var cov = cov_in;
    var a: f32 = c.a * cov;
    return vec4f(c.rgb * a, a) + dst * (1.0 - a);
}

fn hash21(p_in: vec2f) -> f32 {
    var p = p_in;
    var q: vec3f = fract(vec3f(p.x, p.y, p.x) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn vnoise(p_in: vec2f) -> f32 {
    var p = p_in;
    var i: vec2f = floor(p);
    var f: vec2f = fract(p);
    var w: vec2f = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash21(i), hash21(i + vec2f(1.0, 0.0)), w.x), mix(hash21(i + vec2f(0.0, 1.0)), hash21(i + vec2f(1.0, 1.0)), w.x), w.y);
}

fn cellPoint(c_in: vec2f, tm_in: f32) -> vec2f {
    var c = c_in;
    var tm = tm_in;
    var a: f32 = hash21(c);
    var b: f32 = hash21(c + 17.3);
    return c + 0.5 + 0.3 * vec2f(sin(tm * (0.6 + 0.5 * a) + 6.283 * b), cos(tm * (0.5 + 0.5 * b) + 6.283 * a));
}

fn causticAt(q_in: vec2f, tm_in: f32) -> f32 {
    var q = q_in;
    var tm = tm_in;
    var i: vec2f = q;
    var c: f32 = 0.0;
    for (var n: i32 = 0; n < 4; n++) {
        var t: f32 = tm * (1.0 - 3.5 / f32(n + 1));
        i = q + vec2f(cos(t - i.x) + sin(t + i.y), sin(t - i.y) + cos(t + i.x));
        c += 1.0 / length(vec2f(q.x / (sin(i.x + t) / 0.005), q.y / (cos(i.y + t) / 0.005)));
    }
    c = 1.17 - pow(abs(c / 4.0), 1.4);
    return clamp(pow(abs(c), 8.0), 0.0, 1.0);
}

fn flowAt(q_in: vec2f, tm_in: f32) -> f32 {
    var q = q_in;
    var tm = tm_in;
    var w: vec2f = vec2f(vnoise(q * 0.9 + vec2f(tm * 0.35, 0.0)), vnoise(q * 0.9 + vec2f(5.2, -tm * 0.3)));
    return sin((q.x * 0.7 + q.y * 0.4 + 3.0 * (w.x + w.y)) * 2.2 + tm * 0.8);
}

fn surfaceAt(kind_in: f32, u_in: vec2f, tm_in: f32, fv_in: vec2f) -> vec3f {
    var kind = kind_in;
    var u = u_in;
    var tm = tm_in;
    var fv = fv_in;
    var g: vec2f = vec2f(0.0);
    var shine: f32 = 0.0;
    if (kind < 1.5) {
        var d1: vec2f = vec2f(0.8, 0.6);
        var d2: vec2f = vec2f(-0.5, 0.87);
        var d3: vec2f = vec2f(0.28, -0.96);
        g += d1 * (0.05 * 6.0) * cos(dot(u, d1) * 6.0 + tm * 1.7);
        g += d2 * (0.04 * 8.0) * cos(dot(u, d2) * 8.0 - tm * 2.1);
        g += d3 * (0.03 * 11.0) * cos(dot(u, d3) * 11.0 + tm * 2.6);
    } else if (kind < 2.5) {
        var q: vec2f = u * 16.0;
        var m1: vec2f = vec2f(tm * 0.9, tm * 0.4);
        var m2: vec2f = vec2f(-tm * 0.5, tm * 0.8);
        var h: f32 = vnoise(q + m1) * 0.6 + vnoise(q * 1.6 + m2) * 0.4;
        var hx: f32 = vnoise(q + m1 + vec2f(0.35, 0.0)) * 0.6 + vnoise((q + vec2f(0.35, 0.0)) * 1.6 + m2) * 0.4;
        var hy: f32 = vnoise(q + m1 + vec2f(0.0, 0.35)) * 0.6 + vnoise((q + vec2f(0.0, 0.35)) * 1.6 + m2) * 0.4;
        g = vec2f(hx - h, hy - h) * 1.6;
    } else if (kind < 4.5) {
        var q: vec2f = u * select(2.6, 3.2, kind < 3.5);
        var c: vec2f = floor(q);
        var b1: f32 = 1e5;
        var b2: f32 = 1e5;
        var v1: vec2f = vec2f(0.0);
        var v2: vec2f = vec2f(0.0);
        for (var j: i32 = -1; j <= 1; j++) {
            for (var i: i32 = -1; i <= 1; i++) {
                var v: vec2f = q - cellPoint(c + vec2f(f32(i), f32(j)), tm);
                var dd: f32 = dot(v, v);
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
            var l1: f32 = sqrt(b1);
            var l2: f32 = sqrt(b2);
            var wall: f32 = exp(-(l2 - l1) * 7.0);
            g = -7.0 * wall * (v2 / max(l2, 0.001) - v1 / max(l1, 0.001)) * 0.06;
        }
    } else if (kind < 5.5) {
        var q: vec2f = u * 3.0 + 20.0;
        var t: f32 = tm * 0.5 + 23.0;
        var c: f32 = causticAt(q, t);
        var e: f32 = 0.04;
        g = vec2f(causticAt(q + vec2f(e, 0.0), t) - c, causticAt(q + vec2f(0.0, e), t) - c) / e * 0.012;
        shine = (c - 0.12) * 0.9;
    } else if (kind < 6.5) {
        var q: vec2f = u * 2.5;
        var e: f32 = 0.05;
        var h: f32 = flowAt(q, tm);
        g = vec2f(flowAt(q + vec2f(e, 0.0), tm) - h, flowAt(q + vec2f(0.0, e), tm) - h) / e * 0.1;
    } else {
        var q: vec2f = u * 4.0 + vec2f(0.0, tm * 0.7);
        var c: vec2f = floor(q);
        var best: f32 = 0.0;
        for (var j: i32 = -1; j <= 1; j++) {
            for (var i: i32 = -1; i <= 1; i++) {
                var cell: vec2f = c + vec2f(f32(i), f32(j));
                var a: f32 = hash21(cell);
                var b: f32 = hash21(cell + 31.7);
                if (b < 0.35) {
                    continue;
                }
                var rad: f32 = 0.16 + 0.22 * a;
                var pt: vec2f = cell + 0.5 + vec2f(0.25 * (a - 0.5) + 0.08 * sin(tm * 2.3 + 6.283 * b), 0.2 * (b - 0.5));
                var v: vec2f = q - pt;
                var h2: f32 = rad * rad - dot(v, v);
                if (h2 > best) {
                    best = h2;
                    g = -v / sqrt(h2 + rad * rad * 0.08) * 0.35;
                }
            }
        }
    }
    var l: f32 = length(fv);
    if (l > 0.001 && l < 50.0) {
        var ph: f32 = l * 10.0 - U.surfK.xy.y * 7.0;
        var env: f32 = exp(-l * 0.9);
        g += fv / l * (10.0 * cos(ph) - 0.9 * sin(ph)) * env * 0.05;
    }
    return vec3f(g, shine);
}
const SKY_FLAT: f32 = 0.2925;

fn particleGlints(q_in: vec2f, size_in: f32, a2_in: f32) -> vec2f {
    var q = q_in;
    var size = size_in;
    var a2 = a2_in;
    var cs: f32 = glintCell();
    var c0: vec2f = floor((q + reach2()) / cs);
    var r0: f32 = 0.035 * size;
    var r: f32 = max(r0, 1.5 / max(U.flowK.xyz.z, 1.0));
    var dim: f32 = r0 * r0 / (r * r);
    var n: f32 = clamp(ceil(1.7 * r / cs + 0.5), 1.0, 3.0);
    var rho: f32 = min(1.7 * r, (n - 0.5) * cs);
    var best: vec2f = vec2f(0.0);
    for (var j: i32 = -3; j <= 3; j++) {
        if (abs(f32(j)) > n) {
            continue;
        }
        for (var i: i32 = -3; i <= 3; i++) {
            if (abs(f32(i)) > n) {
                continue;
            }
            var c: vec2f = c0 + vec2f(f32(i), f32(j));
            if (((c.x < 0.0 || c.y < 0.0) || c.x > glintN2().x - 1.0) || c.y > glintN2().y - 1.0) {
                continue;
            }
            var t: vec4f = glintAt(c);
            if (t.b <= 0.0) {
                continue;
            }
            var dv: vec2f = q - ((c + t.rg * 2.0 - 0.5) * cs - reach2());
            var d2: f32 = dot(dv, dv);
            var w: f32 = max(1.0 - d2 / (rho * rho), 0.0);
            var spot: f32 = exp(-2.0 * d2 / (r * r)) * w * w;
            if (spot <= best.x) {
                continue;
            }
            var nh: f32 = cos((1.0 - (t.b * 255.0 - 1.0) / 254.0) * 3.14159265);
            var qq: f32 = nh * nh * (a2 - 1.0) + 1.0;
            var lobe: f32 = select(0.0, a2 / max(qq, 0.0001), nh > 0.0);
            best = vec2f(spot, lobe * lobe + SKY_FLAT);
        }
    }
    return vec2f(dim * best.x, best.y);
}

fn smoothTaps(g_in: vec2f) -> vec4f {
    var g = g_in;
    var t: vec2f = g - 0.5;
    var i: vec2f = floor(t);
    var f: vec2f = t - i;
    var f2: vec2f = f * f;
    var f3: vec2f = f2 * f;
    var w0: vec2f = (1.0 - 3.0 * f + 3.0 * f2 - f3) / 6.0;
    var w1: vec2f = (4.0 - 6.0 * f2 + 3.0 * f3) / 6.0;
    var w2: vec2f = (1.0 + 3.0 * f + 3.0 * f2 - 3.0 * f3) / 6.0;
    var w3: vec2f = f3 / 6.0;
    var a: vec2f = i - 0.5 + w1 / (w0 + w1);
    var b: vec2f = i + 1.5 + w3 / (w2 + w3);
    return vec4f(a, b);
}

fn smoothShare(g_in: vec2f) -> vec2f {
    var g = g_in;
    var f: vec2f = g - 0.5 - floor(g - 0.5);
    var f2: vec2f = f * f;
    var f3: vec2f = f2 * f;
    return (1.0 - 3.0 * f + 3.0 * f2 - f3) / 6.0 + (4.0 - 6.0 * f2 + 3.0 * f3) / 6.0;
}

fn liqSmooth(g_in: vec2f) -> vec4f {
    var g = g_in;
    var v: vec4f = vec4f(0.0);
    if (U.mapSmooth.x < 0.5) {
        v = liqAt(g);
    } else {
        var t: vec4f = smoothTaps(g);
        var s: vec2f = smoothShare(g);
        var top: vec4f = mix(liqAt(vec2f(t.z, t.y)), liqAt(t.xy), vec4f(s.x));
        var bot: vec4f = mix(liqAt(t.zw), liqAt(vec2f(t.x, t.w)), vec4f(s.x));
        v = mix(bot, top, vec4f(s.y));
    }
    return v;
}

fn hgtSmooth(g_in: vec2f) -> vec4f {
    var g = g_in;
    var v: vec4f = vec4f(0.0);
    if (U.mapSmooth.x < 0.5) {
        v = hgtAt(g);
    } else {
        var t: vec4f = smoothTaps(g);
        var s: vec2f = smoothShare(g);
        var top: vec4f = mix(hgtAt(vec2f(t.z, t.y)), hgtAt(t.xy), vec4f(s.x));
        var bot: vec4f = mix(hgtAt(t.zw), hgtAt(vec2f(t.x, t.w)), vec4f(s.x));
        v = mix(bot, top, vec4f(s.y));
    }
    return v;
}

fn inkTap(c_in: vec2f) -> vec4f {
    var c = c_in;
    return inkAt(clamp(c, vec2f(0.5), flowN2() + 1.5));
}

fn inkSmooth(g_in: vec2f) -> vec4f {
    var g = g_in;
    var v: vec4f = vec4f(0.0);
    if (U.mapSmooth.x < 0.5) {
        var b: vec2f = floor(g - 0.5) + 0.5;
        var f: vec2f = g - b;
        v = mix(mix(inkTap(b), inkTap(b + vec2f(1.0, 0.0)), vec4f(f.x)), mix(inkTap(b + vec2f(0.0, 1.0)), inkTap(b + vec2f(1.0, 1.0)), vec4f(f.x)), vec4f(f.y));
    } else {
        var t: vec4f = smoothTaps(g);
        var s: vec2f = smoothShare(g);
        var top: vec4f = mix(inkTap(vec2f(t.z, t.y)), inkTap(t.xy), vec4f(s.x));
        var bot: vec4f = mix(inkTap(t.zw), inkTap(vec2f(t.x, t.w)), vec4f(s.x));
        v = mix(bot, top, vec4f(s.y));
    }
    return v;
}

fn dyeTap(c_in: vec2f) -> vec4f {
    var c = c_in;
    var dm: vec4f = inkAt(clamp(c, vec2f(0.5), flowN2() + 1.5));
    var a: f32 = clamp(dm.a, 0.0, 1.0);
    if (a < 0.003) {
        return vec4f(0.0);
    }
    var q: f32 = -log(1.0 - a * DYE_SHARE);
    return vec4f(-log(clamp(dm.rgb / a, vec3f(0.004), vec3f(1.0))) * q, q);
}

fn dyeAt(g_in: vec2f, none_in: vec3f) -> vec4f {
    var g = g_in;
    var none = none_in;
    var b: vec2f = floor(g - 0.5) + 0.5;
    var f: vec2f = g - b;
    var d: vec4f = mix(mix(dyeTap(b), dyeTap(b + vec2f(1.0, 0.0)), vec4f(f.x)), mix(dyeTap(b + vec2f(0.0, 1.0)), dyeTap(b + vec2f(1.0, 1.0)), vec4f(f.x)), vec4f(f.y));
    if (d.w < 0.0005) {
        return vec4f(none, 0.0);
    }
    return vec4f(exp(-d.xyz / d.w), clamp((1.0 - exp(-d.w)) / DYE_SHARE, 0.0, 1.0));
}

fn inkShareAt(g_in: vec2f, c0_in: vec3f, a0_in: f32) -> f32 {
    var g = g_in;
    var c0 = c0_in;
    var a0 = a0_in;
    var b: vec2f = floor(g - 0.5) + 0.5;
    var f: vec2f = g - b;
    var d: vec4f = mix(mix(dyeTap(b), dyeTap(b + vec2f(1.0, 0.0)), vec4f(f.x)), mix(dyeTap(b + vec2f(0.0, 1.0)), dyeTap(b + vec2f(1.0, 1.0)), vec4f(f.x)), vec4f(f.y));
    var q0: f32 = -log(max(1.0 - clamp(a0, 0.0, 1.0) * DYE_SHARE, 1e-4));
    var k0: vec3f = -log(clamp(c0, vec3f(0.004), vec3f(1.0))) * q0;
    var all: f32 = d.x + d.y + d.z + d.w;
    var mine: f32 = k0.x + k0.y + k0.z + q0;
    return select(0.0, 1.0 - mine / all, all > mine);
}

fn ownDye(c0_in: vec3f, a0_in: f32) -> vec4f {
    var c0 = c0_in;
    var a0 = a0_in;
    var q0: f32 = -log(max(1.0 - clamp(a0, 0.0, 1.0) * DYE_SHARE, 1e-4));
    return vec4f(-log(clamp(c0, vec3f(0.004), vec3f(1.0))) * q0, q0);
}

fn liquidsAt(g_in: vec2f, none_in: vec3f) -> vec4f {
    var g = g_in;
    var none = none_in;
    var d: vec4f = inkSmooth(g);
    if (d.a < 0.002) {
        return vec4f(none, 0.0);
    }
    return vec4f(clamp(d.rgb / d.a, vec3f(0.0), vec3f(1.0)), clamp(d.a, 0.0, 1.0));
}
const LAMP_Z0: f32 = 0.66063;
const LAMP_FLAT: f32 = 0.75071;

fn halfV() -> vec3f {
    return normalize(U.lamp.xyz + vec3f(0.0, 0.0, 1.0));
}

fn lampFlat(wr_in: f32) -> f32 {
    var wr = wr_in;
    return (max(U.lamp.z, LAMP_Z0) + wr) / (1.0 + wr);
}

fn lampShare(wr_in: f32) -> f32 {
    var wr = wr_in;
    var lt: f32 = clamp(U.lightCol.a, 0.0, 1.0);
    var lf: f32 = lampFlat(wr);
    return lt * (0.08 + lf) / (0.08 + lt * lf);
}

fn surfaceLight(sf_in: vec3f, str_in: f32, l_in: vec3f) -> f32 {
    var sf = sf_in;
    var str = str_in;
    var l = l_in;
    var nd3: vec3f = normalize(vec3f(-sf.xy * str * 1.4, 1.0));
    return str * ((dot(nd3, l) - l.z) * 1.6 + sf.z);
}

fn toLin(c_in: vec3f) -> vec3f {
    var c = c_in;
    return pow(max(c, vec3f(0.0)), vec3f(2.2));
}

fn toSrgb(c_in: vec3f) -> vec3f {
    var c = c_in;
    return pow(max(c, vec3f(0.0)), vec3f(0.4545455));
}

fn lampLight(n_in: vec3f, wr_in: f32) -> f32 {
    var n = n_in;
    var wr = wr_in;
    return clamp(U.lightCol.a, 0.0, 1.0) * max((dot(n, U.lamp.xyz) + wr) / (1.0 + wr), 0.0);
}

fn roomLight(n_in: vec3f) -> f32 {
    var n = n_in;
    return 0.08 * U.lamp.w - 0.05 * n.y * clamp(U.lightCol.a, 0.0, 1.0);
}

fn skinLight(n_in: vec3f, wr_in: f32) -> f32 {
    var n = n_in;
    var wr = wr_in;
    var level: f32 = 0.08 + clamp(U.lightCol.a, 0.0, 1.0) * lampFlat(wr);
    return max(roomLight(n) + lampLight(n, wr), 0.0) / level;
}

fn skinSpec(n_in: vec3f, a2_in: f32) -> f32 {
    var n = n_in;
    var a2 = a2_in;
    var nh: f32 = max(dot(n, halfV()), 0.0);
    var q: f32 = nh * nh * (a2 - 1.0) + 1.0;
    var s: f32 = a2 / max(q, 0.0001);
    return s * s;
}
const DOME_CELLS: f32 = 40.0;
const DOME_LOW: f32 = 0.25;

fn domeHeight(t_in: vec4f) -> f32 {
    var t = t_in;
    return (t.r * 256.0 + t.g) * (255.0 / 65535.0) * (1.0 + DOME_LOW) - DOME_LOW;
}

fn domeDepth(d_in: f32, h_in: f32, wl_in: f32) -> f32 {
    var d = d_in;
    var h = h_in;
    var wl = wl_in;
    return select(d, wl * (sqrt(clamp(1.0 - h, 0.0, 1.0)) - 1.0), d < 0.0);
}

fn domeAt(d_in: f32, wl_in: f32) -> f32 {
    var d = d_in;
    var wl = wl_in;
    var t: f32 = clamp(1.0 + d / max(wl, 1.0), 0.0, 1.0);
    return sqrt(max(1.0 - t * t, 0.0));
}

fn thickAt(hgt_in: f32, dep_in: vec2f) -> f32 {
    var hgt = hgt_in;
    var dep = dep_in;
    var up: f32 = (1.0 - EDGE) * U.fullness.x;
    var dd: f32 = select(dep.x, max(2.0 - dep.x, 0.04), U.thk.xy.x > 0.5);
    if (dep.y != 1.0) {
        dd = clamp(dd * dep.y, 0.04, 2.0);
    }
    return (EDGE + up * hgt) / (EDGE + up) * dd;
}

fn passAt(a_in: f32, th_in: f32) -> f32 {
    var a = a_in;
    var th = th_in;
    var t: f32 = 1.0 - a;
    if (t < 0.001) {
        return 0.0;
    }
    return exp(th * log(t));
}
const HGT_CLEAR: f32 = 0.35;

fn waterPass(a_in: f32, th_in: f32, hgt_in: f32, fc_in: f32) -> f32 {
    var a = a_in;
    var th = th_in;
    var hgt = hgt_in;
    var fc = fc_in;
    if (fc < 1.0) {
        a = min(a, 0.9 + 0.1 * fc);
    }
    if (U.clr.x <= 0.0) {
        return passAt(a, th);
    }
    var g: f32 = smoothstep(HGT_CLEAR, 1.0, hgt);
    var w: f32 = min(U.clr.x, 1.0) * g;
    var s: f32 = min(0.5 * th, 1.0);
    var tc: f32 = th * mix(1.0, s * s / max(hgt, HGT_CLEAR), w);
    if (U.clr.x > 1.0) {
        tc *= pow(0.03, 0.5 * min(U.clr.x - 1.0, 2.0) * g);
    }
    return passAt(min(a, 1.0 - 0.1 * w), tc);
}

fn waterFilter(c_in: vec4f, pa_in: f32, s_in: f32, hgt_in: f32, dep_in: vec2f) -> vec3f {
    var c = c_in;
    var pa = pa_in;
    var s = s_in;
    var hgt = hgt_in;
    var dep = dep_in;
    var top: f32 = max(pa, c.a);
    var ab: f32 = clamp(c.a / max(top, 0.0001), 0.0, 1.0);
    var th: f32 = thickAt(hgt, dep) * s;
    var b: vec3f = clamp(toLin(c.rgb), vec3f(0.0), vec3f(1.0));
    return vec3f(waterPass(ab * (1.0 - b.r), th, hgt, dep.y), waterPass(ab * (1.0 - b.g), th, hgt, dep.y), waterPass(ab * (1.0 - b.b), th, hgt, dep.y));
}

fn dyeFilter(c_in: vec4f, b_in: vec4f, pa_in: f32, s_in: f32, hgt_in: f32, dep_in: vec2f) -> vec3f {
    var c = c_in;
    var b = b_in;
    var pa = pa_in;
    var s = s_in;
    var hgt = hgt_in;
    var dep = dep_in;
    var top: f32 = max(pa, max(c.a, b.a));
    var ac: f32 = clamp(c.a / max(top, 0.0001), 0.0, 1.0);
    var ab: f32 = clamp(b.a / max(top, 0.0001), 0.0, 1.0);
    var th: f32 = thickAt(hgt, dep) * s;
    var fc: vec3f = max(mix(vec3f(1.0), toLin(c.rgb), vec3f(1.0 - waterPass(ac, th, hgt, dep.y))), vec3f(0.0001));
    var fb: vec3f = max(mix(vec3f(1.0), toLin(b.rgb), vec3f(1.0 - waterPass(ab, th, hgt, dep.y))), vec3f(0.0001));
    return mix(vec3f(1.0), clamp(fc / fb, vec3f(0.0), vec3f(1.0)), vec3f(GLOW_DYE));
}

fn gelLit(c_in: vec4f, p_in: vec2f, d_in: f32, rr_in: f32, wl_in: f32, ce_in: vec2f, r_in: f32, sf_in: vec3f, ss_in: f32, kr_in: vec2f, sp_in: f32, lq_in: vec4f, pa_in: f32, fk_in: vec3f, dep_in: vec2f) -> vec4f {
    var c = c_in;
    var p = p_in;
    var d = d_in;
    var rr = rr_in;
    var wl = wl_in;
    var ce = ce_in;
    var r = r_in;
    var sf = sf_in;
    var ss = ss_in;
    var kr = kr_in;
    var sp = sp_in;
    var lq = lq_in;
    var pa = pa_in;
    var fk = fk_in;
    var dep = dep_in;
    var e: f32 = clamp(rr * 0.2, 1.5, 14.0);
    var g: vec2f = vec2f(0.0);
    if (U.fullness.x > 0.0 || ss > 0.0) {
        var tp: vec4f = accentTaps(p, e, r);
        g = vec2f(tp.x - tp.y, tp.z - tp.w);
    }
    var gl: f32 = length(g);
    var nd: vec2f = select(vec2f(0.0), g / gl, gl > 0.0001);
    var at: vec2f = p - ce;
    var la: f32 = length(at);
    if (la > 0.5) {
        var m: vec2f = nd + at / la * 0.5;
        var lm: f32 = length(m);
        nd = select(nd, m / lm, lm > 0.0001);
    }
    nd *= min(gl / (2.0 * e) * 1.5, 1.0);
    var t: f32 = clamp(1.0 + d / max(wl, 1.0), 0.0, 1.0);
    var hgt: f32 = sqrt(max(1.0 - t * t, 0.0));
    var n0: vec3f = normalize(vec3f(nd * (t * U.fullness.x), max(hgt, 0.001)));
    var n: vec3f = n0;
    if (ss > 0.0) {
        n = normalize(vec3f(n0.xy - sf.xy * ss * 1.4, n0.z));
    }
    var tight: f32 = clamp(U.skinK.xy.x, 0.0, 1.0);
    var nk: vec3f = n;
    if (tight > 0.0 && ss > 0.0) {
        nk = normalize(vec3f(n0.xy - kr * ss * 1.4, n0.z));
    }
    var gloss: f32 = clamp(U.gelM.xy.x, 0.0, 1.0);
    var mt: f32 = clamp(U.gelM.xy.y, 0.0, 1.0);
    mt = mt * mt;
    var wr: f32 = mix(0.45, 0.25, gloss);
    var cl: f32 = U.cloud.x * U.fullness.x;
    if (cl > 0.0) {
        wr += cl * (1.6 - wr);
    }
    var ro: f32 = 1.0 - gloss;
    var al: f32 = mix(0.08, 0.7, ro * ro);
    var a2: f32 = al * al;
    var lt: f32 = clamp(U.lightCol.a, 0.0, 1.0);
    var lcol: vec3f = toLin(U.lightCol.rgb);
    var e0: f32 = skinLight(n0, wr);
    var f2: f32 = U.fullness.x * U.fullness.x;
    var lw: f32 = lampShare(wr);
    var shade: f32 = e0 / (1.0 - lw * f2 / (3.0 * (1.0 + f2)));
    var ll: f32 = lampLight(n0, wr);
    var tintL: vec3f = mix(vec3f(1.0), lcol, vec3f(ll / max(ll + max(roomLight(n0), 0.0), 0.0001)));
    var s0: f32 = skinSpec(n0, a2);
    var sF: f32 = skinSpec(vec3f(0.0, 0.0, 1.0), a2);
    var s1: f32 = s0;
    var f0: f32 = 0.02 + 0.9 * mt;
    var om: f32 = 1.0 - clamp(nk.z, 0.0, 1.0);
    var om2: f32 = om * om;
    var fr: f32 = f0 + (1.0 - f0) * om2 * om2 * om;
    var tr: f32 = 1.0;
    if (tight > 0.0) {
        tr = 1.0 - tight * fr;
    }
    if (ss > 0.0) {
        if (tight > 0.0) {
            var dk: f32 = (skinLight(nk, wr) - e0) * 3.5;
            var dg: f32 = (skinLight(n, wr) - e0) * 3.5 + sf.z * 2.0 * lt;
            shade += ss * (dk + (dg - dk) * (1.0 - 0.7 * tight));
            var ai: f32 = mix(al, 0.7, 0.3 * tight);
            var a2i: f32 = ai * ai;
            s1 = skinSpec(nk, a2) * (1.0 + 0.5 * tight) + max(skinSpec(n, a2i) - skinSpec(nk, a2i), 0.0) * (1.0 - 0.4 * tight) * tr;
        } else {
            shade += ss * ((skinLight(n, wr) - e0) * 3.5 + sf.z * 2.0 * lt);
            s1 = skinSpec(n, a2);
        }
    }
    shade = max(shade, 0.0);
    var hl: f32 = lt * clamp((gloss * gloss * 0.9 + 0.05) * (s1 - sF), 0.0, 1.0);
    var up: f32 = clamp(0.5 - 0.5 * nk.y, 0.0, 1.0);
    var rf: f32 = lt * clamp(fr * (0.08 + 0.85 * up * up) - f0 * SKY_FLAT, 0.0, 1.0);
    var top: f32 = max(pa, c.a);
    var ab: f32 = clamp(c.a / max(top, 0.0001), 0.0, 1.0);
    var cv: f32 = 1.0 - waterPass(ab, thickAt(hgt, dep), hgt, dep.y);
    var sc: f32 = select(0.0, cl * (1.0 - exp(-2.0 * hgt * dep.x)), cl > 0.0);
    if (sc > 0.0) {
        cv = 1.0 - (1.0 - cv) * (1.0 - 0.8 * sc);
    }
    var base: vec3f = toLin(c.rgb);
    var hue: vec3f = base / max(max(base.r, max(base.g, base.b)), 0.05);
    var mc: vec3f = lcol * mix(vec3f(1.0), hue, vec3f(mt));
    var dc: vec3f = lcol * mix(vec3f(1.0), hue, vec3f(0.3 * ab * hgt * U.fullness.x));
    var fm: f32 = clamp(U.flake.xyz.y, 0.0, 1.0);
    var fkm: f32 = max(max(fk.r, max(fk.g, fk.b)), 0.0001);
    var fc: vec3f = dc * mix(vec3f(1.0), hue, vec3f(fm * fm)) * (fk / fkm);
    var rgb: vec3f = min(base * tintL * shade + mc * (hl + rf), vec3f(1.0));
    if (sc > 0.0) {
        var scol: vec3f = mix(vec3f(1.0), lcol, vec3f(lw)) * pow(hue, vec3f(0.5 + 1.5 * hgt * max(ab, 0.3))) * clamp(0.3 * min(lt + U.lamp.w, 1.0) + 0.7 * e0, 0.0, 1.0);
        rgb = mix(rgb, min(scol, vec3f(1.0)), vec3f(0.6 * sc));
    }
    var pm: f32 = 1.0 + 0.45 * lq.z;
    rgb = clamp(rgb * pm * pm + dc * (max(lq.z, 0.0) * 0.12), vec3f(0.0), vec3f(1.0));
    var ps: f32 = clamp(max(lq.z, 0.0) * 1.5, 0.0, 1.0);
    var thin: f32 = U.fullness.x * (1.0 - hgt);
    var far: f32 = smoothstep(-0.2, 0.6, dot(nd, -U.lamp.xy));
    var thru: f32 = 0.4 * thin * sqrt(thin) * far;
    var kc: vec3f = lcol * mix(vec3f(1.0), hue, vec3f(0.35 * ab));
    if (cl > 0.0) {
        thru = mix(thru, 0.5 * exp(-(1.5 + 3.0 * ab) * hgt) * mix(far, 1.0, 0.5), cl);
        kc = lcol * mix(vec3f(1.0), pow(hue, vec3f(1.0 + hgt)), vec3f(min((0.35 + 0.5 * U.cloud.x) * ab, 1.0)));
    }
    var rk: f32 = lt * clamp(thru * (1.0 - mt), 0.0, 1.0);
    rgb = mix(rgb, kc, vec3f(rk));
    var sk: f32 = clamp(sp, 0.0, 1.0) * fkm * lt;
    if (tight > 0.0) {
        sk *= tr;
    }
    rgb = min(rgb + fc * sk, vec3f(1.0));
    var tk: f32 = ps + hl + rf + rk + sk;
    var lc: vec3f = vec3f(1.0);
    if (tk > 0.0001) {
        lc = (dc * ps + fc * sk + mc * (hl + rf) + kc * rk) / tk;
    }
    var ls: f32 = 1.0 - (1.0 - ps) * (1.0 - hl) * (1.0 - rf) * (1.0 - rk) * (1.0 - sk);
    var ba: f32 = top * cv;
    var lo: f32 = (top - ba) * ls;
    var oa: f32 = ba + lo;
    if (oa <= 0.0001) {
        return vec4f(toSrgb(rgb), 0.0);
    }
    return vec4f(toSrgb((rgb * ba + lc * lo) / oa), oa);
}

fn shellGlow(cz_in: f32, h_in: f32, kk_in: f32, n_in: f32) -> vec2f {
    var cz = cz_in;
    var h = h_in;
    var kk = kk_in;
    var n = n_in;
    var c: f32 = max(cz, 0.0001);
    var x: f32 = sqrt(0.5 * h) / select(pow(c, max(n, 0.0)), c, abs(n - 1.0) < 0.0001);
    var s: f32 = min(x, 1.0);
    if (n > 1.0) {
        var xs: f32 = min(x, 16.0);
        s = mix(s, xs / pow(1.0 + xs * xs * xs * xs, 0.25), clamp(n - 1.0, 0.0, 1.0));
    }
    if (kk < 0.001) {
        return vec2f(s, 0.0);
    }
    var a: f32 = 1.0 - exp(-kk * s);
    return vec2f(a / (1.0 - exp(-kk)), a);
}

fn liquidLight(c_in: vec4f, pa_in: f32, hgt_in: f32, dep_in: vec2f, cl_in: f32) -> vec3f {
    var c = c_in;
    var pa = pa_in;
    var hgt = hgt_in;
    var dep = dep_in;
    var cl = cl_in;
    var top: f32 = max(pa, c.a);
    var ab: f32 = clamp(c.a / max(top, 0.0001), 0.0, 1.0);
    var b: vec3f = clamp(toLin(c.rgb), vec3f(0.0), vec3f(1.0));
    var th: f32 = thickAt(hgt, dep);
    var tm: f32 = thickAt(1.0, dep);
    var v: vec3f = vec3f(0.0);
    var vm: vec3f = vec3f(0.0);
    for (var i: i32 = 0; i < 3; i++) {
        var ai: f32 = ab * (1.0 - b[i]);
        var t: f32 = waterPass(ai, th, hgt, dep.y);
        var tt: f32 = waterPass(ai, tm, 1.0, dep.y);
        var q: f32 = -log(max(t, 1e-6));
        var qm: f32 = -log(max(tt, 1e-6));
        var e: f32 = ab * b[i];
        v[i] = e * select(th * (1.0 - t) / q, th, q < 1e-4);
        vm[i] = e * select(tm * (1.0 - tt) / qm, tm, qm < 1e-4);
    }
    v = mix(v, vm, vec3f(0.6 * cl));
    var sc: f32 = shellGlow(hgt, U.lqG.y, U.lqG.z, U.edgeN.xy.y).y;
    return v * (1.0 - sc) + vm * (LIQ_CATCH * sc);
}
const FLOW_FAST: f32 = 3.0;
const FLOW_SHEAR: f32 = 20.0;
const FLOW_TAP: f32 = 1.0;
const CELL_REF: f32 = 0.13;
const FLOW_TAPS: i32 = 6;
const STIR_MOST: f32 = 80.0;

fn flowStirAt(g_in: vec2f) -> f32 {
    var g = g_in;
    var g0: vec2f = vec2f(0.5);
    var g1: vec2f = flowN2() + 1.5;
    var tap: f32 = FLOW_TAP * CELL_REF / cellR();
    var spd: f32 = 0.0;
    var dx: vec2f = vec2f(0.0);
    var dy: vec2f = vec2f(0.0);
    for (var i: i32 = 0; i < FLOW_TAPS; i++) {
        var an: f32 = 0.2618 + 6.2832 * f32(i) / f32(FLOW_TAPS);
        var d: vec2f = vec2f(cos(an), sin(an));
        var v: vec2f = (liqSmooth(clamp(g + d * tap, g0, g1)).rg * 255.0 - 128.0) / 127.0 * 6.0;
        spd += length(v);
        dx += v * d.x;
        dy += v * d.y;
    }
    var r: f32 = FLOW_TAP * CELL_REF;
    var sc: f32 = 2.0 / (f32(FLOW_TAPS) * r);
    dx *= sc;
    dy *= sc;
    var slide: f32 = dx.y + dy.x;
    var shear: f32 = sqrt(2.0 * (dx.x * dx.x + dy.y * dy.y) + slide * slide);
    var kept: f32 = liqSmooth(clamp(g, g0, g1)).a * 255.0;
    if (kept < 254.5) {
        var m: f32 = kept / 254.0;
        shear = STIR_MOST * m * m;
    }
    var s: f32 = 0.75 * shear / FLOW_SHEAR + 0.25 * spd / (f32(FLOW_TAPS) * FLOW_FAST);
    return s;
}

fn flowSpeedAt(g_in: vec2f) -> f32 {
    var g = g_in;
    var v: vec2f = (liqSmooth(clamp(g, vec2f(0.5), flowN2() + 1.5)).rg * 255.0 - 128.0) / 127.0 * 6.0;
    return length(v) / FLOW_FAST;
}
const FLOW_CLEAR_MIN: f32 = 0.04;
const FLOW_CLEAR_FULL: f32 = 0.8;

fn flowClearAt(s_in: f32) -> f32 {
    var s = s_in;
    var u: f32 = smoothstep(0.0, FLOW_CLEAR_FULL, s / sqrt(1.0 + s * s));
    return pow(FLOW_CLEAR_MIN, abs(U.thk.xy.y) * select(1.0 - u, u, U.thk.xy.y > 0.0));
}

fn burn(v_in: vec3f) -> vec3f {
    var v = v_in;
    var ex: vec3f = max(v - 1.0, vec3f(0.0));
    var c: vec3f = min(v, vec3f(1.0));
    return c + (1.0 - c) * (1.0 - exp(-1.5 * (ex.r + ex.g + ex.b)));
}

fn glowOn(dst_in: vec4f, e_in: vec3f, t_in: f32) -> vec4f {
    var dst = dst_in;
    var e = e_in;
    var t = t_in;
    var rgb: vec3f = min(dst.rgb * (1.0 - t) + e, vec3f(1.0));
    var a: f32 = dst.a * (1.0 - t) + t;
    return vec4f(rgb, min(max(a, max(rgb.r, max(rgb.g, rgb.b))), 1.0));
}

fn look(p_in: vec2f, o_in: vec4f, da_in: f32, ca_in: vec4f, pa_in: f32, ow_in: f32, ia_in: f32, sa_in: f32, ga_in: vec4f, ce_in: vec2f, rr_in: f32, wl_in: f32, hk_in: f32, ac_in: f32, r_in: f32, pc_in: vec2f, glowOnly_in: bool) -> vec4f {
    var p = p_in;
    var o = o_in;
    var da = da_in;
    var ca = ca_in;
    var pa = pa_in;
    var ow = ow_in;
    var ia = ia_in;
    var sa = sa_in;
    var ga = ga_in;
    var ce = ce_in;
    var rr = rr_in;
    var wl = wl_in;
    var hk = hk_in;
    var ac = ac_in;
    var r = r_in;
    var pc = pc_in;
    var glowOnly = glowOnly_in;
    var sf: vec3f = vec3f(0.0);
    var kr: vec2f = vec2f(0.0);
    var ss: f32 = select(0.0, U.surf.y, U.surf.x > 0.5);
    var sp: f32 = 0.0;
    var sp0: f32 = 0.0;
    var lq: vec4f = vec4f(0.0);
    var cf: vec4f = ca;
    var shed: f32 = 0.0;
    var dep: f32 = 1.0;
    var gdep: f32 = 1.0;
    var fgl: f32 = 1.0;
    var inkShare: f32 = 0.0;
    var mixGlow: f32 = -1.0;
    var fcl: f32 = 1.0;
    var maps: bool = mapsOn();
    var liq: bool = maps && U.liqK.xy.x + U.liqK.xy.y > 0.0;
    var fls: bool = maps && U.flowS.xyz.x > 0.0;
    var hgts: bool = maps && (((U.hgtK.xy.x > 0.0 || U.hgtK.xy.y > 0.0) || U.lqG.x > 0.0) || U.thk.xy.y != 0.0);
    if (((((U.surf.x > 0.5 || fls) || liq) || hgts) && da < 1e4) && ac > AC_MIN) {
        var sz: f32 = max(rr * U.surf.z, 1.0);
        var x0: vec2f = (p - pc) / sz;
        var u: vec2f = vec2f(dot(U.surfD.xy, x0), dot(U.surfD.zw, x0)) * U.surfK.xy.x - U.surfM.xyz.xy;
        if (U.surfM.xyz.z > 0.0) {
            var wa: vec2f = u * 1.7 + U.surfW.xy;
            var wb: vec2f = u * 3.9 + U.surfW.zw;
            var wv: vec2f = vec2f(vnoise(wa), vnoise(wa + vec2f(7.3, 3.1))) - 0.5;
            var wv2: vec2f = vec2f(vnoise(wb), vnoise(wb + vec2f(3.1, 1.7))) - 0.5;
            u += (wv * 1.2 + wv2 * 0.5) * U.surfM.xyz.z;
        }
        if (U.surf.x > 0.5) {
            sf = surfaceAt(U.surf.x, u, U.surf.w, (p - U.surfF.xy) / sz);
            if (U.skinK.xy.x > 0.0) {
                var kq: f32 = U.skinK.xy.y * 6.2832 * U.surfK.xy.x / max(U.surf.z, 0.05);
                kr = sf.xy / (1.0 + kq * kq);
            }
        }
        var q: vec2f = (p - U.flowK.xyz.xy) / max(U.flowK.xyz.z, 1.0);
        var g: vec2f = gridAt(q);
        if (fls) {
            var lm: vec4f = liqSmooth(g);
            shed = select(lm.b, 0.0, U.wdy.x > 0.5);
            var qp: vec2f = q;
            if (U.flowAge.x > 0.0) {
                qp -= (lm.rg * 255.0 - 128.0) / 127.0 * 6.0 * U.flowAge.x;
            }
            var fg: f32 = clamp(U.flake.xyz.x, 0.0, 1.0);
            var fmt: f32 = clamp(U.flake.xyz.y, 0.0, 1.0);
            var fal: f32 = mix(0.08, 0.7, (1.0 - fg) * (1.0 - fg));
            var pg: vec2f = particleGlints(qp, U.flowS.xyz.y, fal * fal);
            sp0 = U.flowS.xyz.x * pg.x;
            sp += sp0 * pg.y * (0.55 + 1.3 * fg) / 1.005 * (1.0 + 0.8 * fmt * fmt) / 1.008;
        }
        if (liq) {
            var inside: f32 = ow;
            var lm: vec4f = liqSmooth(g);
            var vel: vec2f = (lm.rg * 255.0 - 128.0) / 127.0 * 6.0;
            var spd: f32 = length(vel);
            if (U.liqK.xy.x > 0.0 && ow > 0.0) {
                var dy: vec4f = vec4f(0.0);
                if (U.wdy.x > 0.5) {
                    dy = liquidsAt(g, ca.rgb);
                    mixGlow = lm.b * 4.0;
                } else {
                    dy = dyeAt(g, ca.rgb);
                    if (U.glw.z != U.glw.w) {
                        inkShare = ow * inkShareAt(g, ca.rgb, ca.a);
                    }
                }
                var wet: f32 = clamp(1.0 - U.shoal.x * shoalAt(p), 0.0, 1.0);
                ca = mix(ca, vec4f(dy.rgb, dy.a * pa), vec4f(ow * wet));
            }
            if (U.liqK.xy.y > 0.0) {
                var align: f32 = smoothstep(0.03, 0.9, spd);
                var dir: vec2f = select(vec2f(1.0, 0.0), vel / spd, spd > 0.0001);
                var face: f32 = cos(2.0 * atan2(dir.y, dir.x) - 1.8);
                var silk: f32 = vnoise(vec2f(dot(q, dir) * 2.5, dot(q, vec2f(-dir.y, dir.x)) * 16.0));
                lq.z = U.liqK.xy.y * align * face * (0.45 + 0.9 * silk) * inside;
            }
        }
        if (hgts) {
            var hm: vec4f = hgtSmooth(g);
            var b: f32 = hm.b;
            var inside: f32 = ow * step(0.1, b);
            var bd: f32 = 2.0 * clamp((b * 255.0 - 64.0) / 191.0, 0.0, 1.0);
            if (U.shoal.x > 0.0) {
                bd = bd - U.shoal.x * shoalAt(p) * inside;
            }
            if (U.hgtK.xy.x > 0.0) {
                var hs: vec2f = (hm.rg * 255.0 - 128.0) / 127.0 * 2.0 * inside;
                var s0: f32 = ss;
                ss = max(s0, U.hgtK.xy.x);
                sf = vec3f((sf.xy * s0 + hs * U.hgtK.xy.x) / ss, sf.z * s0 / ss);
                if (U.skinK.xy.x > 0.0) {
                    var oc: f32 = min(U.skinK.xy.y, 0.3) / cellR();
                    var g0: vec2f = vec2f(0.5);
                    var g1: vec2f = flowN2() + 1.5;
                    var h1: vec4f = hgtAt(clamp(g + vec2f(oc, 0.0), g0, g1));
                    var h2: vec4f = hgtAt(clamp(g - vec2f(oc, 0.0), g0, g1));
                    var h3: vec4f = hgtAt(clamp(g + vec2f(0.0, oc), g0, g1));
                    var h4: vec4f = hgtAt(clamp(g - vec2f(0.0, oc), g0, g1));
                    var i1: f32 = inside;
                    var i2: f32 = inside;
                    var i3: f32 = inside;
                    var i4: f32 = inside;
                    var ha: vec2f = h1.rg * i1 + h2.rg * i2 + h3.rg * i3 + h4.rg * i4;
                    var hq: vec2f = (hs + (ha * 255.0 - 128.0 * (i1 + i2 + i3 + i4)) / 127.0 * 2.0) * 0.2;
                    var kh: f32 = U.skinK.xy.y * 3.1416;
                    kr = (kr * s0 + hq * U.hgtK.xy.x / (1.0 + kh * kh)) / ss;
                }
            }
            if (U.hgtK.xy.y > 0.0 && inside > 0.0) {
                var w: f32 = U.hgtK.xy.y * inside;
                dep = mix(1.0, max(bd, 0.04), w);
                ca = vec4f(ca.rgb, ca.a * (1.0 - 0.2 * w));
                cf = vec4f(cf.rgb, cf.a * (1.0 - 0.2 * w));
            }
            if (U.lqG.x > 0.0) {
                gdep = mix(1.0, max(bd, 0.04), inside * (1.0 - clamp(U.glw.x, 0.0, 1.0)));
            }
            var fGlow: bool = U.lqG.x > 0.0 && (U.lqG.w > 0.0 || U.glw.y > 0.0);
            if ((fGlow || U.thk.xy.y != 0.0) && ow > 0.0) {
                var stir: f32 = flowStirAt(g);
                if (fGlow) {
                    var fast: f32 = select(0.0, flowSpeedAt(g), U.glw.y > 0.0);
                    fgl = mix(1.0, 1.0 + U.lqG.w * stir / sqrt(1.0 + stir * stir) + U.glw.y * fast / sqrt(1.0 + fast * fast), ow);
                }
                if (U.thk.xy.y != 0.0) {
                    fcl = mix(1.0, flowClearAt(stir), ow);
                }
            }
        }
    }
    var tdp: vec2f = vec2f(dep, 1.0);
    var tgd: vec2f = vec2f(gdep, 1.0);
    if (fcl != 1.0) {
        var fw: f32 = mix(1.0, fcl, smoothstep(HGT_CLEAR, 1.0, domeAt(da, wl)));
        tdp.y = fw;
        tgd.y = fw;
    }
    var fe: f32 = select(0.0, min(U.flake.xyz.z, 1.0) * (0.6 * min(sp0 * sp0, 1.0) + 0.5 * U.flowS.xyz.x * shed * (1.0 - exp(-2.0 * U.cloud.x * U.fullness.x))), U.flake.xyz.z > 0.0);
    var gS: vec3f = vec3f(0.0);
    var gT: f32 = 0.0;
    var gF: vec3f = vec3f(0.0);
    if (ia > 0.0 && (ac > 0.0 || U.fxA.xy.y > 0.0)) {
        var cz: f32 = domeAt(da, wl);
        var sh: f32 = clamp(ia / max(wl, 1.0), 0.001, 1.0);
        var sg: vec2f = shellGlow(cz, sh, U.fxA.xy.x, U.edgeN.xy.x);
        var kk: f32 = sa;
        if (U.fxB.x > 0.0) {
            var at: vec2f = p - ce;
            var la: f32 = length(at);
            var to: vec2f = U.fxF.xy - ce;
            var lt: f32 = length(to);
            var facing: f32 = select(0.5, 0.5 + 0.5 * dot(to / lt, at / la), lt > 0.5 && la > 0.5);
            kk *= mix(1.0, 0.15 + 1.7 * (1.0 - facing) * (1.0 - facing), U.fxB.x);
        }
        if (ss > 0.0) {
            var gd: vec3f = normalize(mix(vec3f(0.0, 0.0, 1.0), U.lamp.xyz, vec3f(clamp(U.lightCol.a, 0.0, 1.0))));
            if (U.skinK.xy.x > 0.0) {
                kk *= max(1.0 + surfaceLight(vec3f(kr, sf.z), ss, gd), 0.0);
            } else {
                kk *= max(1.0 + surfaceLight(sf, ss, gd), 0.0);
            }
        }
        var eg: f32 = sg.x * max(kk, 0.0);
        var fg: vec3f = vec3f(1.0);
        if (GLOW_DYE > 0.0) {
            var ci: f32 = sqrt(sh * (2.0 - sh));
            var fw: vec3f = mix(dyeFilter(ca, cf, pa, 1.0, cz, tdp), waterFilter(ca, pa, 1.0, cz, tdp), vec3f(smoothstep(ci, min(ci + 0.3, 1.0), cz)));
            fg = 0.5 + 0.5 * fw;
        }
        var gl: vec3f = toSrgb(toLin(ga.rgb) * fg) * eg;
        var cl: f32 = U.cloud.x * U.fullness.x;
        if (cl > 0.0) {
            var x: f32 = clamp(-da / max(wl, 1.0), 0.0, 1.0);
            var es: f32 = max(kk, 0.0) * min(U.lqG.y / 0.01, 1.0) * 0.5 * (1.0 - exp(-2.0 * cl)) * exp(-2.0 * x * (1.0 + 2.0 * cl));
            var dx: f32 = min(2.0 * x, 1.0);
            var wt: vec3f = toLin(cf.rgb);
            wt = wt / max(max(wt.r, max(wt.g, wt.b)), 0.05);
            var wa: f32 = clamp(cf.a / max(max(pa, cf.a), 0.0001), 0.0, 1.0);
            var st: vec3f = toLin(ga.rgb) * mix(vec3f(1.0), wt, vec3f(wa * dx));
            if (GLOW_DYE > 0.0) {
                st *= dyeFilter(ca, cf, pa, dx, cz, tdp);
            }
            gl += toSrgb(st) * es;
        }
        gS = burn(gl) * ac;
        var mt: f32 = clamp(U.gelM.xy.y, 0.0, 1.0);
        var f0: f32 = 0.02 + 0.9 * mt * mt;
        var czm: f32 = max(cz, 0.001);
        var om: f32 = 1.0 - czm / sqrt(czm * czm + U.fullness.x * U.fullness.x * (1.0 - czm * czm));
        var om2: f32 = om * om;
        gT = ac * (1.0 - (1.0 - sg.y) * (1.0 - (1.0 - f0) * om2 * om2 * om));
        if (U.fxA.xy.y > 0.0 && da > 0.0) {
            gS += ga.rgb * ((1.0 - ac) * U.fxA.xy.y * 0.6 * min(sa, 1.5) * exp(-da / max(rr * 0.21, 1.0)) * hk);
        }
    }
    if (fe > 0.0 && ac > 0.0) {
        var ff: vec3f = select(vec3f(1.0), dyeFilter(ca, cf, pa, 0.5, domeAt(da, wl), tdp), GLOW_DYE > 0.0);
        gF = toSrgb(toLin(U.emitCol.xyz) * ff) * (fe * ac);
    }
    if (glowOnly) {
        return vec4f(gS, max(gT, max(gS.r, max(gS.g, gS.b))));
    }
    var lk: f32 = clamp(U.lightCol.a, 0.0, 1.0);
    lq = vec4f(lq.xy, lq.zw * lk);
    var cs: vec4f = ca;
    if (((((((U.fullness.x > 0.0 || ss > 0.0) || sp > 0.0) || liq) || U.hgtK.xy.y > 0.0) || U.clr.x > 0.0) || fcl != 1.0) && ac > AC_MIN) {
        var fk: vec3f = vec3f(1.0);
        if (GLOW_DYE > 0.0 && sp > 0.0) {
            fk = dyeFilter(ca, cf, pa, 0.5, domeAt(da, wl), tdp);
        }
        cs = gelLit(ca, p, da, rr, wl, ce, r, sf, ss, kr, sp, lq, pa, fk, tdp);
    }
    o = over(o, cs, ac);
    if (U.glowOver.x < 0.5 && (gT > 0.0 || gS.r + gS.g + gS.b > 0.0)) {
        o = glowOn(o, gS, gT);
    }
    if (gF.r + gF.g + gF.b > 0.0) {
        o = glowOn(o, gF, 0.0);
    }
    if (U.lqG.x > 0.0 && ac > AC_MIN) {
        var own: f32 = select(mix(1.0 + U.glw.z, 1.0 + U.glw.w, inkShare), mixGlow, mixGlow >= 0.0);
        var lv: vec3f = burn(toSrgb(toLin(o.rgb) + liquidLight(ca, pa, domeAt(da, wl), tgd, U.cloud.x * U.fullness.x) * (U.lqG.x * fgl * ac * own)));
        o = vec4f(lv, min(max(o.a, max(lv.r, max(lv.g, lv.b))), 1.0));
    }
    return o;
}
