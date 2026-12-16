cbuffer BackdropParams : register(b0)
{
    float4 PillRect;       // x, y, w, h in swapchain pixels
    float4 ScreenOffset;   // winLeft - monLeft, winTop - monTop, 1/monW, 1/monH
    float4 Style;          // x=radiusPx, y=mode(1=acrylic,2=glass), z=dpi, w=scrimBoost
    float4 Optics;         // x=cornerN (2.0=capsule..4.5=squircle), y=lightX(-1..1), z=lightY(-1..1), w=interactive(0..1)
};

Texture2D DesktopTex : register(t0);
SamplerState LinearClamp : register(s0);

struct VSOut
{
    float4 pos : SV_Position;
    float2 uv  : TEXCOORD0;
};

VSOut VSMain(uint id : SV_VertexID)
{
    VSOut o;
    float2 uv = float2((id << 1) & 2, id & 2);
    o.uv = uv;
    o.pos = float4(uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
    return o;
}

// Smooth superellipse (Apple continuous squircle) SDF matching build_squircle.
// n = 2.0 -> exact circular capsule; n = 4.2..4.5 -> continuous iOS/macOS squircle.
float sdSquircle(float2 p, float2 halfSize, float r, float n)
{
    float rr = max(min(r, min(halfSize.x, halfSize.y)), 1.0);
    float2 inner = max(halfSize - rr, float2(0.0, 0.0));
    float2 q = abs(p) - inner;
    if (q.x <= 0.0 && q.y <= 0.0)
    {
        return max(q.x, q.y) - rr;
    }
    float2 mq = max(q, float2(0.0, 0.0));
    float pn = clamp(n, 2.0, 6.0);
    float2 norm = mq / rr;
    float lp = pow(pow(norm.x, pn) + pow(norm.y, pn), 1.0 / pn);
    float2 g = pow(max(norm, float2(1e-5, 1e-5)), pn - 1.0);
    float gLen = max(length(g), 1e-4);
    float scale = pow(max(lp, 1e-4), pn - 1.0) / gLen;
    return (lp - 1.0) * rr * clamp(scale, 0.65, 1.35);
}

float2 squircleNormal(float2 rel, float2 halfSize, float r, float n)
{
    float eps = 1.25;
    float dx = sdSquircle(rel + float2(eps, 0.0), halfSize, r, n) - sdSquircle(rel - float2(eps, 0.0), halfSize, r, n);
    float dy = sdSquircle(rel + float2(0.0, eps), halfSize, r, n) - sdSquircle(rel - float2(0.0, eps), halfSize, r, n);
    float2 g = float2(dx, dy);
    float len = length(g);
    return len > 1e-5 ? (g / len) : normalize(rel + float2(1e-5, 0.0));
}

float2 desktopUV(float2 swapPx)
{
    float2 monPx = swapPx + ScreenOffset.xy;
    return clamp(monPx * ScreenOffset.zw, float2(0.0005, 0.0005), float2(0.9995, 0.9995));
}

float3 sampleFrost13(float2 swapPx, float spreadPx)
{
    static const float2 taps[12] = {
        float2( 1.000,  0.000), float2(-1.000,  0.000),
        float2( 0.000,  1.000), float2( 0.000, -1.000),
        float2( 0.707,  0.707), float2(-0.707,  0.707),
        float2( 0.707, -0.707), float2(-0.707, -0.707),
        float2( 0.383,  0.924), float2(-0.924,  0.383),
        float2(-0.383, -0.924), float2( 0.924, -0.383)
    };
    float3 acc = DesktopTex.SampleLevel(LinearClamp, desktopUV(swapPx), 0).rgb * 0.22;
    [unroll]
    for (int i = 0; i < 8; i++)
    {
        acc += DesktopTex.SampleLevel(LinearClamp, desktopUV(swapPx + taps[i] * spreadPx * 0.52), 0).rgb * 0.055;
    }
    [unroll]
    for (int j = 0; j < 12; j++)
    {
        acc += DesktopTex.SampleLevel(LinearClamp, desktopUV(swapPx + taps[j] * spreadPx), 0).rgb * 0.02833;
    }
    return acc;
}

float3 boostVibrancy(float3 rgb, float amount)
{
    float luma = dot(rgb, float3(0.2126, 0.7152, 0.0722));
    return saturate(lerp(float3(luma, luma, luma), rgb, amount));
}

float4 PSMain(VSOut input) : SV_Target
{
    float2 px = input.pos.xy;
    float2 halfSize = PillRect.zw * 0.5;
    float2 center = PillRect.xy + halfSize;
    float2 rel = px - center;
    float radius = min(Style.x, min(halfSize.x, halfSize.y));
    float cornerN = max(Optics.x, 2.0);
    float sdf = sdSquircle(rel, halfSize, radius, cornerN);

    // Anti-aliased pill coverage: strictly 0 outside pill so corners never leak.
    float cov = saturate(0.5 - sdf);
    if (cov <= 0.002)
        discard;

    float dpi = max(Style.z, 0.75);
    float depth = max(-sdf, 0.0);
    float2 nrm = squircleNormal(rel, halfSize, radius, cornerN);
    float2 normPos = rel / max(halfSize, float2(1.0, 1.0));

    // Apple Liquid Glass studio lighting vectors:
    // Primary top-left overhead key light + opposing bottom-right caustic bounce.
    float2 keyDir = normalize(float2(-0.42, -0.91));
    float2 bounceDir = normalize(float2(0.45, 0.89));
    float keyAlign = saturate(dot(nrm, keyDir));
    float bounceAlign = saturate(dot(nrm, bounceDir));

    // Interactive cursor/motion light vector for dynamic Apple-style glass shimmer.
    float2 lightPos = Optics.yz;
    float interactive = saturate(Optics.w);
    float2 toLight = lightPos - normPos;
    float lightProx = exp(-dot(toLight, toLight) * 2.0) * interactive;
    float rimGlintDir = saturate(dot(nrm, normalize(toLight + float2(1e-4, 0.0))));

    float3 col;

    if (Style.y < 1.5)
    {
        // Mode 1: Creamy Frosted Acrylic (neutral Apple frost + crisp glass specular reflections)
        col = boostVibrancy(sampleFrost13(px, 11.5 * dpi), 1.15);
        float luma = dot(col, float3(0.299, 0.587, 0.114));
        float bright = saturate((luma - 0.30) / 0.56);
        float scrimAlpha = lerp(0.22, 0.48, bright) + Style.w * 0.16;
        // Pure neutral dark smoke tint (zero muddy teal cast)
        col = lerp(col, float3(0.055, 0.060, 0.072), saturate(scrimAlpha));

        // Curved upper frosted glass gloss band
        float topCurve = saturate(1.0 - (px.y - PillRect.y) / max(PillRect.w * 0.40, 1.0));
        float diagSweep = 0.72 + 0.28 * saturate(0.5 - normPos.x * 0.5);
        col += float3(1.0, 1.0, 1.0) * pow(topCurve, 2.3) * diagSweep * 0.12;

        // Luminous Apple glass edge reflection (top-left primary + bottom-right counter-bounce + hover glint)
        float outerRim = exp(-depth / max(2.4 * dpi, 1.0));
        float softRim = exp(-depth / max(6.5 * dpi, 1.0));
        float primarySpec = outerRim * (0.14 + 0.44 * pow(keyAlign, 1.6)) + softRim * 0.09 * pow(keyAlign, 2.0);
        float counterSpec = outerRim * (0.24 * pow(bounceAlign, 2.0));
        float hoverSpec = outerRim * lightProx * (0.20 + 0.32 * rimGlintDir);
        col += float3(0.98, 0.99, 1.0) * (primarySpec + counterSpec + hoverSpec);
    }
    else
    {
        // Mode 2: Apple Liquid Glass (1.18x dome lens + curved bevel refraction + prism edge + bright specular reflections)
        float rimW = min(10.5 * dpi, min(halfSize.x, halfSize.y) * 0.46);
        float rimFrac = saturate(1.0 - depth / max(rimW, 1.0));

        // 1.18x quadratic dome lensing tapering smoothly into rim
        float dome = max(0.0, (1.0 - normPos.x * normPos.x) * (1.0 - normPos.y * normPos.y));
        float contraction = (1.0 - 1.0 / 1.18) * dome * dome;
        float2 domePos = center + rel * (1.0 - contraction);

        // Thick curved glass bevel refraction pulling outer content inward along normal
        float rimBend = rimFrac * rimFrac * (12.0 * dpi);
        float2 rimPos = px - nrm * rimBend;

        float rimMix = rimFrac * rimFrac * (3.0 - 2.0 * rimFrac);
        float2 samplePos = lerp(domePos, rimPos, rimMix);

        if (rimMix > 0.08)
        {
            // Subtle optical RGB chromatic dispersion along the thick glass bevel
            float disp = (1.25 * dpi) * rimMix * rimFrac;
            float3 base = sampleFrost13(samplePos, (1.4 + Style.w * 2.0) * dpi);
            float rCh = DesktopTex.SampleLevel(LinearClamp, desktopUV(samplePos - nrm * disp), 0).r;
            float bCh = DesktopTex.SampleLevel(LinearClamp, desktopUV(samplePos + nrm * disp), 0).b;
            col = lerp(base, float3(rCh, base.g, bCh), 0.52 * rimFrac);
        }
        else
        {
            col = sampleFrost13(samplePos, (1.1 + Style.w * 3.0) * dpi);
        }

        col = boostVibrancy(col, 1.16);

        // Adaptive neutral readability scrim
        float luma = dot(col, float3(0.299, 0.587, 0.114));
        float bright = saturate((luma - 0.34) / 0.56);
        float scrimAlpha = lerp(0.07, 0.38, bright) + Style.w * 0.22;
        col = lerp(col, float3(0.05, 0.055, 0.068), saturate(scrimAlpha));

        // Subtle dark inner thickness line right behind the bright rim (gives physical 3D glass depth on white pages)
        float innerDepthBand = exp(-pow((depth - 3.8 * dpi) / max(2.6 * dpi, 1.0), 2.0));
        col *= 1.0 - innerDepthBand * lerp(0.06, 0.16, bright);

        // Curved upper glass dome Fresnel reflection band (Apple curved-lens overhead reflection)
        float domeY = saturate(1.0 - (px.y - PillRect.y) / max(PillRect.w * 0.38, 1.0));
        float domeSweep = pow(domeY, 2.0) * (0.70 + 0.30 * saturate(0.5 - normPos.x * 0.5));
        float innerMask = saturate(depth / max(3.2 * dpi, 1.0));
        col += float3(0.98, 0.99, 1.0) * domeSweep * innerMask * 0.17;

        // Sharp Apple Liquid Glass primary specular rim arc (top-left bright diamond reflection)
        float crispRim = exp(-depth / max(2.0 * dpi, 1.0));
        float softRim = exp(-depth / max(6.2 * dpi, 1.0));
        float primaryArc = crispRim * (0.24 + 0.68 * pow(keyAlign, 1.55)) + softRim * 0.15 * pow(keyAlign, 2.0);

        // Secondary opposing caustic bounce along bottom-right glass lip
        float causticArc = crispRim * (0.44 * pow(bounceAlign, 1.9)) + softRim * 0.10 * pow(bounceAlign, 2.0);

        // Interactive dynamic specular shimmer tracking pointer / drag velocity
        float dynamicRim = crispRim * lightProx * (0.30 + 0.52 * rimGlintDir);
        float dynamicDome = lightProx * 0.09 * dome;

        col += float3(0.99, 1.0, 1.0) * (primaryArc + dynamicRim + dynamicDome);
        col += float3(0.92, 0.96, 1.0) * causticArc;
    }

    col = saturate(col);
    // Premultiplied alpha output for DirectComposition flip-model swapchain.
    return float4(col * cov, cov);
}
