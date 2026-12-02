// The goo, drawn on the graphics card, for the one shape oryx draws, the frame. How the goo is lit
// and coloured (the look) is the engine's: the one source swipely's phone draws with too
// (oleroma/modules engine/shader/goo.look), made into HLSL there (engine::look::HLSL) and put in at
// the "// @look" line below when the shader is compiled (gpu_goo.rs). This file holds only what is
// the frame's own, each marked "Frame:":
//  - The shape's distance is read from the frame's own distance field (fieldBuf), not worked out from
//    swipely's list of shapes, so there is no panel, no other accent, no ring, no hole and no soft
//    glow: the frame is one accent, the liquid's own (ow 1), drawn on its own (part 0).
//  - The liquid's grid reaches (reachCells.xy) radii each way, its cells reachCells.zw across and down,
//    as the shared engine's fluid has it for a shape of any size (swipely's dot: both its reach and
//    flowN). Its sparkles' grid is glint.xy cells of glint.z radii.
//  - The dome's middle [ce] (where the look leans its normal and Finger dim reads its side) is the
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
    float4 flowS;       // flowS.x (sparkles' brightness), flowS.y (their size); z shoal (Shallows to the pixel), w mapSmooth
    float4 reachCells;  // Frame: the liquid's reach each way (radii), and its cells across and down
    float4 glint;       // Frame: the sparkles' cells across and down, a cell's size (radii); w unused
    float4 flakeHgt;    // flake.xyz, unused
    float4 hgtSize;     // hgtK.xy, the picture's pixels across and down
    float4 accent;      // the frame's colour (rgb, alpha: how solid its water is)
    float4 skinA;       // sa (Skin glow), ia (its shell, px), the frame's half width (px: its rr and wl), pa
    float4 glowCol;     // ga: the skin glow's colour
    float4 spine;       // Frame: the rectangle its round ends are drawn round (left, top, right, bottom, px)
};

StructuredBuffer<float2> fieldBuf : register(t0);   // distance inside the edge, px, and Shallows' cover (0..1), a pixel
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
#define mapSmooth flowS.w
#define shoal flowS.z
#define hgtK hgtSize.xy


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

// Frame: Shallows' cover at p (0..1), from the letters' and icon's shapes, between its pixels.
float shoalAt(float2 p) {
    float2 sz = hgtSize.zw;
    float2 c = clamp(p - 0.5, 0.0, sz - 1.0);
    float2 f = floor(c);
    float2 t = c - f;
    uint w = (uint)sz.x;
    uint x0 = (uint)f.x;
    uint y0 = (uint)f.y;
    uint x1 = min(x0 + 1, w - 1);
    uint y1 = min(y0 + 1, (uint)sz.y - 1);
    float a = lerp(fieldBuf[y0 * w + x0].y, fieldBuf[y0 * w + x1].y, t.x);
    float b = lerp(fieldBuf[y1 * w + x0].y, fieldBuf[y1 * w + x1].y, t.x);
    return lerp(a, b, t.y);
}

// Frame: [accentTaps], the frame's field at the four points [e] right, left, below and above p.
float4 accentTaps(float2 p, float e, float r) {
    return float4(fieldAt(p + float2(e, 0.0)), fieldAt(p - float2(e, 0.0)), fieldAt(p + float2(0.0, e)), fieldAt(p - float2(0.0, e)));
}

// Frame: what the look reads of the maps and the grids.
float4 liqAt(float2 g) { return evalMap(liqMap, g); }
float4 hgtAt(float2 g) { return evalMap(hgtMap, g); }
float4 inkAt(float2 g) { return evalMap(inkMap, g); }
float4 glintAt(float2 c) { return glintMap.Load(int3((int)c.x, (int)c.y, 0)); }
float2 glintN2() { return glint.xy; }
float glintCell() { return glint.z; }
bool mapsOn() { return flowK.w > 0.5; }

// @look

// swipely's main, for the frame alone: one accent, the liquid's own, drawn whole (part 0).
float4 shade(float2 p) {
    float da = fieldAt(p);
    float2 ce = clamp(p, spine.xy, spine.zw);
    float ac = cover(da, dotSoft);
    return look(p, (float4)0.0, da, accent, skinA.w, 1.0, skinA.y, skinA.x, glowCol, ce, skinA.z, skinA.z, 1.0, ac, max(k, 0.001), flowK.xy, false);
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
