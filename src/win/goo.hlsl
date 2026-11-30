// The goo, drawn on the graphics card: the same picture as `oryx_win::raster::goo` (which
// follows swipely's goo shader with the lamp off), a pixel a thread. `specks` first lays each
// flake's light into the speck maps; `main` then draws every pixel.

cbuffer Look : register(b0) {
    float3 emission;   // the skin's and the flakes' light, linear
    float skin;        // Skin glow
    float3 body;       // the body's own dye, linear
    float sh;          // skin thickness, a share of the half width
    float edge_focus;
    float liquid_glow;
    float flow_glow;
    float flow_clear;
    float clear_thin;
    float f0;          // Fresnel at the grazing edge
    float flakes;      // the flakes' brightness
    float glint;
    float half_px;     // the goo's half width, pixels
    float see;         // see-through where thin
    float inner;       // where up the dome the eye first meets the water
    float flake_count;
    float2 origin;     // the liquid's top left corner, pixels
    float2 cell;       // pixels a cell
    uint2 grid;        // the liquid's cells across and down
    uint2 size;        // the picture's pixels across and down
    float spot_r;      // a flake's spot: its radius, its reach, how dim a clamped one is
    float spot_rho;
    float spot_dim;
    float pad;
};

StructuredBuffer<float2> fieldBuf : register(t0);  // distance inside the edge, and the rounded one
StructuredBuffer<float4> cellBuf : register(t1);   // two a cell: dye rgb x amount, amount; depth, tilt x, tilt y, stir
StructuredBuffer<float4> flakeBuf : register(t2);  // x, y (cells), catch, unused

RWTexture2D<unorm float4> outTex : register(u0);   // b, g, r, a (not premultiplied)
RWTexture2D<uint> speckA : register(u1);           // the brightest flake's spot, as float bits
RWTexture2D<uint> speckB : register(u2);           // and its glint

static const float GOO_EDGE = 0.08;
static const float HGT_CLEAR = 0.35;
static const float SOLID = 0.999;
static const float DARK = 18.0;
static const float BODY_SOLID = 0.46;

[numthreads(64, 1, 1)]
void specks(uint3 id : SV_DispatchThreadID) {
    if (id.x >= (uint)flake_count) return;
    float4 f = flakeBuf[id.x];
    float px = origin.x + f.x * cell.x;
    float py = origin.y + f.y * cell.y;
    int reach = (int)ceil(spot_rho);
    int cx = (int)px;
    int cy = (int)py;
    for (int y = max(cy - reach, 0); y <= min(cy + reach, (int)size.y - 1); y++) {
        for (int x = max(cx - reach, 0); x <= min(cx + reach, (int)size.x - 1); x++) {
            float dx = x + 0.5 - px;
            float dy = y + 0.5 - py;
            float d2 = dx * dx + dy * dy;
            float fall = max(1.0 - d2 / (spot_rho * spot_rho), 0.0);
            if (fall <= 0.0) continue;
            float spot = exp(-2.0 * d2 / (spot_r * spot_r)) * fall * fall * spot_dim;
            uint old;
            InterlockedMax(speckA[uint2(x, y)], asuint(spot), old);
            InterlockedMax(speckB[uint2(x, y)], asuint(spot * f.z), old);
        }
    }
}

float shellAt(float cz) {
    float c = max(cz, 0.0001);
    float n = edge_focus;
    float x = sqrt(0.5 * sh) / (abs(n - 1.0) < 0.0001 ? c : pow(c, max(n, 0.0)));
    float s = min(x, 1.0);
    if (n > 1.0) {
        float xs = min(x, 16.0);
        s = s + (xs / pow(1.0 + xs * xs * xs * xs, 0.25) - s) * saturate(n - 1.0);
    }
    return s * skin;
}

float thinAt(float cz) {
    return clear_thin > 1.0 ? pow(0.03, 0.5 * min(clear_thin - 1.0, 2.0) * smoothstep(HGT_CLEAR, 1.0, cz)) : 1.0;
}

float flowClearAt(float stir) {
    float u = smoothstep(0.0, 0.8, stir);
    return pow(0.04, abs(flow_clear) * (flow_clear > 0.0 ? u : 1.0 - u));
}

float passLog(float a) { return a < SOLID ? log(1.0 - a) : -DARK * 64.0; }

float passOf(float lg, float th) {
    float p = -th * lg;
    return p < DARK ? exp(-p) : 0.0;
}

float3 srgb(float3 c) { return pow(max(c, 0.0), 1.0 / 2.2); }

float3 burn(float3 v) {
    float spill = max(v.r - 1.0, 0.0) + max(v.g - 1.0, 0.0) + max(v.b - 1.0, 0.0);
    if (spill <= 0.0) return v;
    float white = 1.0 - exp(-1.5 * spill);
    float3 c = min(v, 1.0);
    return c + (1.0 - c) * white;
}

float4 glowOn(float4 o, float3 e, float t) {
    float3 rgb = min(o.rgb * (1.0 - t) + e, 1.0);
    float a = min(max(max(o.a * (1.0 - t) + t, rgb.r), max(rgb.g, rgb.b)), 1.0);
    return float4(rgb, a);
}

// A quadratic spline's shares of the three cells round a spot f from the middle one's centre.
float3 shares(float f) { return float3(0.5 * (0.5 - f) * (0.5 - f), 0.75 - f * f, 0.5 * (0.5 + f) * (0.5 + f)); }

// The liquid at a pixel, blended between its cells: over the three nearest each way, by a smooth
// bump, so its slope never steps at a cell's edge and a peak a cell wide shows round, not as a star.
void liquidAt(float2 p, out float4 a, out float4 b) {
    float x = clamp((p.x - origin.x) / cell.x - 0.5, 0.0, grid.x - 1.0);
    float y = clamp((p.y - origin.y) / cell.y - 0.5, 0.0, grid.y - 1.0);
    float rx = floor(x + 0.5);
    float ry = floor(y + 0.5);
    float3 sx = shares(x - rx);
    float3 sy = shares(y - ry);
    int gx = (int)rx;
    int gy = (int)ry;
    a = float4(0.0, 0.0, 0.0, 0.0);
    b = float4(0.0, 0.0, 0.0, 0.0);
    for (int j = 0; j < 3; j++) {
        int cy = clamp(gy + j - 1, 0, (int)grid.y - 1);
        for (int i = 0; i < 3; i++) {
            int cx = clamp(gx + i - 1, 0, (int)grid.x - 1);
            uint at = (uint)(cy * (int)grid.x + cx) * 2;
            float share = sx[i] * sy[j];
            a += cellBuf[at] * share;
            b += cellBuf[at + 1] * share;
        }
    }
}

float counted(float th, float cz, float w, float thin) {
    if (clear_thin <= 0.0) return th;
    float s = min(0.5 * th, 1.0);
    return th * (1.0 + (s * s / max(cz, HGT_CLEAR) - 1.0) * w) * thin;
}

float3 dyeFilter(float3 colour, float dye, float bodyPass) {
    float3 fc = max(1.0 + (colour - 1.0) * (1.0 - dye), 0.0001);
    float3 fb = max(1.0 + (body - 1.0) * (1.0 - bodyPass), 0.0001);
    return saturate(fc / fb);
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x >= size.x || id.y >= size.y) return;
    float2 fd = fieldBuf[id.y * size.x + id.x];
    float ac = saturate(fd.x + 0.5);
    if (ac <= 0.0) {
        outTex[id.xy] = float4(0.0, 0.0, 0.0, 0.0);
        return;
    }
    float2 p = float2(id.x + 0.5, id.y + 0.5);
    // The dome: 0 at the rim, round to 1 face on.
    float t = saturate(1.0 - max(fd.y, 0.0) / half_px);
    float cz = sqrt(max(1.0 - t * t, 0.0));
    float4 la, lb;
    liquidAt(p, la, lb);
    float amount = la.a;
    float3 colour = amount > 1e-5 ? saturate(la.rgb / amount) : body;
    float depth = 1.0 + (max(2.0 * saturate(0.5 + (lb.x - 1.0) * 0.8), 0.04) - 1.0) * see;
    float solid = amount * (1.0 - 0.2 * see);
    float stir = lb.w / sqrt(1.0 + lb.w * lb.w);
    float face = smoothstep(HGT_CLEAR, 1.0, cz);
    float clr = flow_clear != 0.0 ? 1.0 + (flowClearAt(stir) - 1.0) * face : 1.0;
    float dd = clr != 1.0 ? clamp(depth * clr, 0.04, 2.0) : depth;
    float th = (GOO_EDGE + (1.0 - GOO_EDGE) * cz) * dd;
    float w = clear_thin > 0.0 ? min(clear_thin, 1.0) * face : 0.0;
    float thin = thinAt(cz);
    float tc = counted(th, cz, w, thin);
    float most = min(clr < 1.0 ? 0.9 + 0.1 * clr : 1.0, 1.0 - 0.1 * w);
    float dyeLog = passLog(min(solid, most));
    float bodyLog = passLog(min(BODY_SOLID, most));
    float3 logs = float3(passLog(min(solid * (1.0 - colour.r), most)), passLog(min(solid * (1.0 - colour.g), most)),
                         passLog(min(solid * (1.0 - colour.b), most)));
    float3 through = float3(passOf(logs.r, tc), passOf(logs.g, tc), passOf(logs.b, tc));
    // The body: with no light on it, it's dark, as solid as its water covers.
    float passed = passOf(dyeLog, tc);
    float4 o = float4(0.0, 0.0, 0.0, (1.0 - passed) * ac);
    // The skin's own light, dimmer where the liquid's surface tilts the skin over it.
    float tilt = 1.4 * 1.4 * (lb.y * lb.y + lb.z * lb.z);
    float relief = max(1.0 + 1.6 * (1.0 / sqrt(1.0 + tilt) - 1.0), 0.0);
    float eg = shellAt(cz) * relief;
    float3 df = dyeFilter(colour, passed, passOf(bodyLog, tc));
    float k = smoothstep(inner, min(inner + 0.3, 1.0), cz);
    float3 fg = 0.5 + 0.5 * (df + (through - df) * k);
    float3 gs = burn(srgb(emission * fg) * eg) * ac;
    float om = 1.0 - max(cz, 0.001);
    float gt = ac * (1.0 - f0) * om * om * om * om * om;
    o = glowOn(o, gs, gt);
    // The flakes, in the water's middle: half its dye in front of them.
    float spot = asfloat(speckA[id.xy]);
    float gl = asfloat(speckB[id.xy]);
    float fe = 0.6 * min(pow(flakes * spot, 2.0), 1.0);
    if (fe > 0.0) {
        float halfTh = counted(th * 0.5, cz, w, thin);
        float3 ff = dyeFilter(colour, passOf(dyeLog, halfTh), passOf(bodyLog, halfTh));
        o = glowOn(o, srgb(emission * ff) * (fe * ac), 0.0);
        float gg = min(glint * gl, 1.0) * ac;
        if (gg > 0.0) o = glowOn(o, srgb(ff) * gg, 0.0);
    }
    // The dye's own light all through the water, brighter where it's stirred.
    float glow = liquid_glow * (1.0 + flow_glow * stir) * ac * solid * th;
    float3 q = min(-tc * logs, 13.8);
    float3 share = float3(q.r < 1e-4 ? 1.0 : (1.0 - through.r) / q.r, q.g < 1e-4 ? 1.0 : (1.0 - through.g) / q.g,
                          q.b < 1e-4 ? 1.0 : (1.0 - through.b) / q.b);
    float3 lit = pow(max(o.rgb, 0.0), 2.2) + glow * colour * share;
    float3 lv = burn(srgb(lit));
    float alpha = min(max(o.a, max(lv.r, max(lv.g, lv.b))), 1.0);
    if (alpha <= 0.0) {
        outTex[id.xy] = float4(0.0, 0.0, 0.0, 0.0);
        return;
    }
    float3 c = saturate(lv / alpha);
    outTex[id.xy] = float4(c.b, c.g, c.r, alpha);
}
