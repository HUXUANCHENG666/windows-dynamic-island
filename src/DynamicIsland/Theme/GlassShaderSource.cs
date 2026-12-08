using System.Runtime.InteropServices;

namespace DynamicIsland.Visuals;

[StructLayout(LayoutKind.Sequential)]
internal struct GlassGpuConstants
{
    public float IslandW, IslandH, Radius, Pad;
    public float SrcW, SrcH, SrcPadW, SrcPadH;
    public float FieldCols, FieldRows, HasPad, HasField;
    public float RimWidth, Chromatic, HeightWarp, SlopeWarp;
    public float Dpi, SrcRadius, ShiftX, ShiftY;
    public float ScaleX, ScaleY, LagX, LagY;
    public float LagScaleX, LagScaleY, InteriorGain, InteriorWarp;
    public float InteriorLive, LensMagnification, LensBlendStart, LensBlendEnd;
    public float InnerAlpha, StaticInterior;
    public float FrostSpread;
}

internal static class GlassShaderSource
{
    public const string Hlsl = """
cbuffer Params : register(b0)
{
    float IslandW;
    float IslandH;
    float Radius;
    float Pad;
    float SrcW;
    float SrcH;
    float SrcPadW;
    float SrcPadH;
    float FieldCols;
    float FieldRows;
    float HasPad;
    float HasField;
    float RimWidth;
    float Chromatic;
    float HeightWarp;
    float SlopeWarp;
    float Dpi;
    float SrcRadius;
    float ShiftX;
    float ShiftY;
    float ScaleX;
    float ScaleY;
    float LagX;
    float LagY;
    float LagScaleX;
    float LagScaleY;
    float InteriorGain;
    float InteriorWarp;
    float InteriorLive;
    float LensMagnification;
    float LensBlendStart;
    float LensBlendEnd;
    float InnerAlpha;
    float StaticInterior;
    float FrostSpread;
};

Texture2D PadTex : register(t0);
Texture2D FieldTex : register(t1);
SamplerState LinearClamp : register(s0);

struct VSOut
{
    float4 pos : SV_Position;
    float2 uv : TEXCOORD0;
};

VSOut VSMain(uint id : SV_VertexID)
{
    VSOut o;
    o.uv = float2((id << 1) & 2, id & 2);
    o.pos = float4(o.uv * float2(2, -2) + float2(-1, 1), 0, 1);
    return o;
}

float Smootherstep(float e0, float e1, float x)
{
    if (e1 <= e0)
        return x >= e1 ? 1 : 0;
    float t = saturate((x - e0) / (e1 - e0));
    return t * t * t * (t * (t * 6 - 15) + 10);
}

float SafeRadius(float w, float h, float r)
{
    return clamp(r, 0, min(w, h) * 0.5);
}

float SignedDistance(float2 p, float w, float h, float r)
{
    w = max(1, w);
    h = max(1, h);
    float2 halfSize = float2(w, h) * 0.5;
    r = SafeRadius(w, h, r);
    float2 b = max(0, halfSize - r);
    float2 q = abs(p - halfSize) - b;
    return length(max(q, 0)) + min(max(q.x, q.y), 0) - r;
}

float RimBand(float w, float h) { return min(RimWidth * Dpi, min(w, h) * 0.20); }
float Along(float2 p, float w, float h, float r)
{
    return Smootherstep(0, 1, 1 + SignedDistance(p, w, h, r) / RimBand(w, h));
}
float2 NormalOf(float2 p, float w, float h, float r)
{
    float2 halfSize = float2(w, h) * 0.5;
    r = SafeRadius(w, h, r);
    float2 q = abs(p - halfSize) - (halfSize - r);
    float2 o = max(q, 0);
    float len = length(o);
    float2 direction = float2(p.x < halfSize.x ? -1 : 1, p.y < halfSize.y ? -1 : 1);
    if (len > 1e-9) return o / len * direction;
    return q.x > q.y ? float2(direction.x, 0) : float2(0, direction.y);
}
float FieldAt(float2 uv)
{
    float2 size = float2(FieldCols, FieldRows);
    return FieldTex.SampleLevel(LinearClamp, (saturate(uv) * (size - 1) + 0.5) / size, 0).r;
}

float SampleField(float2 uv, out float slopeX, out float slopeY)
{
    slopeX = 0;
    slopeY = 0;
    if (HasField < 0.5)
        return 0;
    float h = FieldAt(uv);
    float e = FieldCols <= 1 ? 0.08 : 1.0 / max(1, FieldCols - 1);
    float n = FieldRows <= 1 ? 0.08 : 1.0 / max(1, FieldRows - 1);
    slopeX = (FieldAt(uv + float2(e, 0)) - FieldAt(uv - float2(e, 0))) / (2 * e);
    slopeY = (FieldAt(uv + float2(0, n)) - FieldAt(uv - float2(0, n))) / (2 * n);
    return h;
}

float4 ShadeColor(float2 p, float surface)
{
    float d = SignedDistance(p, IslandW, IslandH, Radius);
    if (d >= 0.5)
        return 0;
    float along = Along(p, IslandW, IslandH, Radius);
    if (along <= 0)
        return 0;
    float2 n = NormalOf(p, IslandW, IslandH, Radius);
    float light = max(0, n.x * -0.28 + n.y * -0.96);
    // The crescent fades away from the light: no white line on the shadow side.
    float meniscus = along * (0.12 + 0.38 * light);
    float specular = along * along * light;
    float caustic = along * clamp(surface, -1, 1);
    float alpha = saturate(meniscus * 0.42 + specular * 0.90 + max(0, caustic) * 0.36);
    alpha = min(alpha, 0.70);
    if (alpha <= 1.0 / 255.0)
        return 0;
    return float4(alpha, alpha, alpha, alpha);
}

float2 SafeRoundedPoint(float2 p, float2 size, float radius)
{
    float2 local = p - Pad;
    float d = SignedDistance(local, size.x, size.y, radius);
    float guard = 3 * Dpi;
    if (d < guard) p += NormalOf(local, size.x, size.y, radius) * (guard - d);
    return clamp(p, 1, size + 2 * Pad - 2);
}
// Capture clears invalid pixels and marks valid RGB with alpha=1; hardware bilinear filters both.
float4 PadTap(float2 p)
{
    float2 size = float2(SrcPadW, SrcPadH);
    // Clamp each tap to actual captured content, not the larger reusable texture bucket.
    p = clamp(p, 0, float2(SrcW, SrcH) + 2 * Pad - 1);
    return PadTex.SampleLevel(LinearClamp, (p + 0.5) / size, 0);
}

float4 SamplePad(float2 uv)
{
    float2 p = Pad + (uv - Pad) * float2(ScaleX, ScaleY) + float2(ShiftX, ShiftY);
    if (any(p < 0) || any(p > float2(SrcW, SrcH) + 2 * Pad - 1)) return 0;
    // FrostSpread > 1 widens the sample radius, which blurs what is behind the glass.
    float tap = 0.65 * FrostSpread;
    float4 c = PadTap(p) + PadTap(p + float2(tap, 0)) + PadTap(p - float2(tap, 0))
        + PadTap(p + float2(0, tap)) + PadTap(p - float2(0, tap));
    float taps = 5;
    if (FrostSpread > 1.5)
    {
        // A wider cross leaves gaps between taps, so add the four diagonals.
        float d = tap * 0.70710678;
        c += PadTap(p + float2(d, d)) + PadTap(p + float2(-d, d))
           + PadTap(p + float2(d, -d)) + PadTap(p + float2(-d, -d));
        taps = 9;
    }
    return c.a > 1e-6 ? float4(c.rgb / c.a, saturate(c.a / taps)) : 0;
}

bool TryMap(float2 p, float2 slope, float surface, out float2 u, out float2 ru, out float2 bu, out float alpha)
{
    u = ru = bu = 0;
    alpha = 0;
    if (IslandW < 2 || IslandH < 2 || Pad < 4)
        return false;
    float r = SafeRadius(IslandW, IslandH, Radius);
    float d = SignedDistance(p, IslandW, IslandH, r);
    if (d >= 0.5)
        return false;
    // Gate the center by distance. Along() clamps negatives to 0, so testing along<=0
    // would also drop the inner rim and leave a gap between rim and interior.
    float rimBand = RimBand(IslandW, IslandH);
    if (d < -rimBand)
        return false;
    float along = Along(p, IslandW, IslandH, r);
    float2 nrm = NormalOf(p, IslandW, IslandH, r);
    float depth = (4 + 3.5 * along + clamp(surface, -1, 1) * HeightWarp) * Dpi;
    float2 warped = Pad + p + nrm * (depth - d) + slope / (1 + abs(slope)) * SlopeWarp * Dpi;
    u = SafeRoundedPoint(warped, float2(IslandW, IslandH), r);
    ru = bu = u; // RGB shares the exact same spatial footprint: no artificial dispersion.
    // The inner edge lands on InnerAlpha so rim, lens blend and interior share one ramp.
    alpha = (InnerAlpha + (1 - InnerAlpha) * Smootherstep(0.04, 0.86, along))
        * (1 - 0.10 * Smootherstep(0.86, 1, along));
    return alpha > 0.01;
}

bool TryMapInterior(float2 p, float2 slope, float surface, out float2 u, out float alpha)
{
    u = 0;
    alpha = 0;
    if (IslandW < 2 || IslandH < 2 || Pad < 4)
        return false;
    float r = SafeRadius(IslandW, IslandH, Radius);
    float d = SignedDistance(p, IslandW, IslandH, r);
    float band = RimBand(IslandW, IslandH);
    if (d >= -band)
        return false;
    // Keep a static base strength at rest: strong near the rim, faint at the center.
    float falloff = Smootherstep(-4.0 * band, -band, d);
    float strength = max(InteriorGain, StaticInterior * (0.22 + 0.78 * falloff));
    if (strength <= 0.01)
        return false;
    float2 center = float2(IslandW, IslandH) * 0.5;
    float2 lagScale = clamp(float2(LagScaleX, LagScaleY), 0.25, 4);
    float2 strain = (p - center) * (1.0 / lagScale - 1);
    float maxStrain = 56 * Dpi; // LiquidOptics.MaxSizeLagDip
    strain = clamp(strain, -maxStrain, maxStrain);
    float2 sample = p - float2(LagX, LagY) + strain
        + slope / (1 + abs(slope)) * InteriorWarp * Dpi;
    // In-island UVs are allowed: live underlay texels have alpha, punched holes stay 0 in SamplePad.
    u = Pad + sample;
    bool sampleInside = SignedDistance(sample, IslandW, IslandH, r) < 0.5;
    if (sampleInside && InteriorLive < 0.5)
        return false;
    float cap = sampleInside ? 0.92 : 0.50;
    float near = Smootherstep(-band - 4 * Dpi, -band + 2 * Dpi, d);
    alpha = saturate(strength * (0.42 + 0.28 * saturate(abs(surface))) * (1 - 0.35 * near) * (cap / 0.50));
    alpha = min(alpha, cap);
    return alpha > 0.01;
}

float4 WaterColor(float2 p, float distance, float2 slope, float surface)
{
    float2 center = float2(IslandW, IslandH) * 0.5;
    float2 n = (p - center) / center;
    float dome = max(0, (1 - n.x * n.x) * (1 - n.y * n.y));
    float contraction = (1 - 1 / max(1.0, LensMagnification)) * dome * dome;
    float2 lagScale = clamp(float2(LagScaleX, LagScaleY), 0.25, 4);
    float2 strain = clamp((p - center) * (1 / lagScale - 1), -56 * Dpi, 56 * Dpi);
    float2 displacement = -float2(LagX, LagY) + strain + slope / (1 + abs(slope)) * InteriorWarp * Dpi;
    float band = RimBand(IslandW, IslandH);
    float blend = Smootherstep(-LensBlendStart * band, -LensBlendEnd * band, distance);
    float2 b = p - (p - center) * contraction + displacement * 0.18 * (1 - blend);
    float along = Smootherstep(0, 1, 1 + distance / band);
    float depth = (4 + 3.5 * along + clamp(surface, -1, 1) * HeightWarp) * Dpi;
    float2 edge = p + NormalOf(p, IslandW, IslandH, Radius) * (depth - distance) + slope / (1 + abs(slope)) * SlopeWarp * Dpi;
    float4 c = SamplePad(Pad + lerp(b, edge, blend));
    // Blend must not reach zero at the inner rim: keep the same landing value as the rim
    // refraction start, otherwise a gap is left between the lens and the rim band.
    float a = (0.96 * (1 - blend) + InnerAlpha * blend) * c.a;
    float4 shade = ShadeColor(p, surface);
    return float4(c.rgb, 1) * a + shade * (1 - a);
}

float4 SampleFrostedAcrylic(float2 uv)
{
    float2 p = Pad + (uv - Pad) * float2(ScaleX, ScaleY) + float2(ShiftX, ShiftY);
    if (any(p < 0) || any(p > float2(SrcW, SrcH) + 2 * Pad - 1)) return 0;
    // 13-tap two-ring disk blur: combined with 320px downscale + Fant upscale, produces a creamy ~22px frosted blur.
    float r1 = 2.6 * Dpi;
    float r2 = 5.4 * Dpi;
    float d2 = r2 * 0.70710678;
    float4 c = PadTap(p) * 1.4
        + PadTap(p + float2(r1, 0)) + PadTap(p - float2(r1, 0))
        + PadTap(p + float2(0, r1)) + PadTap(p - float2(0, r1))
        + PadTap(p + float2(r2, 0)) + PadTap(p - float2(r2, 0))
        + PadTap(p + float2(0, r2)) + PadTap(p - float2(0, r2))
        + PadTap(p + float2(d2, d2)) + PadTap(p + float2(-d2, d2))
        + PadTap(p + float2(d2, -d2)) + PadTap(p + float2(-d2, -d2));
    if (c.a <= 1e-6) return 0;
    float3 rgb = c.rgb / c.a;
    // macOS-style vibrancy: gently boost saturation so background colors glow softly through the frost.
    float luma = dot(rgb, float3(0.2126, 0.7152, 0.0722));
    rgb = saturate(lerp(float3(luma, luma, luma), rgb, 1.18));
    // Soft frosted tint lift + subtle top glass sheen.
    float a = saturate(c.a / 13.4);
    return float4(rgb, a);
}

float4 PSMain(VSOut i) : SV_Target
{
    // Quantize to the same integer-pixel centers the CPU renderer uses, avoiding
    // float UV/SDF ties on the 0.5 silhouette (e.g. 150% DPI, r=52.5).
    float2 p = floor(i.uv * float2(IslandW, IslandH)) + 0.5;
    float2 uv = p / float2(IslandW, IslandH);
    float distance = SignedDistance(p, IslandW, IslandH, Radius);
    if (distance >= 0.5) return 0;
    // FrostSpread >= 4.5 activates pure creamy frosted glass mode (no water lens or rim warp).
    if (FrostSpread >= 4.5)
    {
        float4 frosted = HasPad > 0.5 ? SampleFrostedAcrylic(Pad + p) : float4(0.10, 0.12, 0.16, 0.78);
        float rimMask = Smootherstep(-6.0 * Dpi, 0.0, distance);
        float2 nrm = NormalOf(p, IslandW, IslandH, Radius);
        float topSheen = rimMask * max(0, -nrm.y * 0.85 - nrm.x * 0.25) * 0.24;
        float alpha = saturate(frosted.a * 0.94);
        float3 col = frosted.rgb * alpha + float3(topSheen, topSheen, topSheen);
        return float4(saturate(col), saturate(alpha + topSheen));
    }
    float slopeX, slopeY;
    float surface = SampleField(uv, slopeX, slopeY);
    if (HasPad > 0.5 && InteriorLive > 0.5 && distance <= -RimBand(IslandW, IslandH))
        return WaterColor(p, distance, float2(slopeX, slopeY), surface);
    if (distance <= -RimBand(IslandW, IslandH))
    {
        // TryMapInterior keeps its own static base strength; do not gate on InteriorGain here.
        if (HasPad < 0.5) return 0;
        float2 iu; float ialpha;
        if (!TryMapInterior(p, float2(slopeX, slopeY), surface, iu, ialpha)) return 0;
        float4 inside = SamplePad(iu);
        if (dot(inside, 1) <= 0 || inside.a <= 0) return 0;
        float ia = saturate(ialpha * inside.a);
        return float4(inside.rgb, 1) * ia;
    }
    float4 shade = ShadeColor(p, surface);
    float4 color = shade;
    if (HasPad > 0.5)
    {
        float2 u, ru, bu;
        float alpha;
        if (TryMap(p, float2(slopeX, slopeY), surface, u, ru, bu, alpha))
        {
            float4 green = SamplePad(u);
            if (dot(green, 1) > 0)
            {
                float a = saturate(alpha * green.a);
                float4 refr = float4(green.rgb, 1) * a;
                color = refr + color * (1 - a);
            }
        }
    }
    return color;
}
""";
}
