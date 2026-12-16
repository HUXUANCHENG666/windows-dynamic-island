cbuffer BackdropParams : register(b0)
{
    float4 PillRect;       // x, y, w, h in swapchain pixels
    float4 ScreenOffset;   // winLeft - monLeft, winTop - monTop, 1/monW, 1/monH
    float4 Style;          // x=radiusPx, y=mode(1=acrylic,2=glass), z=dpi, w=scrimBoost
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

float sdRoundedBox(float2 p, float2 halfSize, float r)
{
    float2 q = abs(p) - (halfSize - r);
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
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
        acc += DesktopTex.SampleLevel(LinearClamp, desktopUV(swapPx + taps[i] * spreadPx * 0.55), 0).rgb * 0.055;
    }
    [unroll]
    for (int j = 0; j < 12; j++)
    {
        acc += DesktopTex.SampleLevel(LinearClamp, desktopUV(swapPx + taps[j] * spreadPx), 0).rgb * 0.02833;
    }
    return acc;
}

float4 PSMain(VSOut input) : SV_Target
{
    float2 px = input.pos.xy;
    float2 halfSize = PillRect.zw * 0.5;
    float2 center = PillRect.xy + halfSize;
    float2 rel = px - center;
    float radius = min(Style.x, min(halfSize.x, halfSize.y));
    float sdf = sdRoundedBox(rel, halfSize, radius);

    // Anti-aliased pill coverage: strictly 0 outside pill so corners never leak.
    float cov = saturate(0.5 - sdf);
    if (cov <= 0.002)
        discard;

    float dpi = max(Style.z, 0.75);
    float3 col;
    float scrimAlpha;

    if (Style.y < 1.5)
    {
        // Mode 1: Creamy Frosted Acrylic (wide 13-tap blur, zero distortion)
        col = sampleFrost13(px, 10.5 * dpi);
        float luma = dot(col, float3(0.299, 0.587, 0.114));
        float bright = saturate((luma - 0.32) / 0.58);
        scrimAlpha = lerp(0.32, 0.58, bright) + Style.w * 0.14;
        // Subtle creamy cool glass tint + soft top sheen
        float topSheen = saturate(1.0 - (px.y - PillRect.y) / max(PillRect.w, 1.0));
        col = lerp(col, float3(0.06, 0.09, 0.14), saturate(scrimAlpha));
        col += float3(0.11, 0.14, 0.18) * pow(topSheen, 3.0) * 0.35;
    }
    else
    {
        // Mode 2: Liquid Glass (1.18x quadratic dome lens + 9 DIP rim refraction band)
        float rimW = min(9.0 * dpi, min(halfSize.x, halfSize.y) * 0.45);
        float depth = -sdf;
        float2 grad = normalize(rel / max(halfSize, float2(1.0, 1.0)) + float2(1e-5, 0.0));

        float2 samplePos = px;
        if (depth < rimW)
        {
            // Edge refraction band pulls background softly inward along contour normal
            float rimT = 1.0 - saturate(depth / max(rimW, 1.0));
            samplePos = px - grad * (rimT * rimT * 11.0 * dpi);
            col = sampleFrost13(samplePos, 2.2 * dpi);
        }
        else
        {
            // 1.18x clear water lens magnification smoothly fading into rim
            float blend = saturate((depth - rimW) / max(rimW * 1.1, 1.0));
            float2 normRel = rel / max(halfSize, float2(1.0, 1.0));
            float r2 = saturate(dot(normRel, normRel));
            float mag = lerp(1.0, 1.0 / 1.16, blend * (1.0 - 0.45 * r2));
            samplePos = center + rel * mag;
            col = sampleFrost13(samplePos, (1.4 + Style.w * 4.0) * dpi);
        }

        float luma = dot(col, float3(0.299, 0.587, 0.114));
        float bright = saturate((luma - 0.34) / 0.56);
        scrimAlpha = lerp(0.10, 0.44, bright) + Style.w * 0.24;
        col = lerp(col, float3(0.05, 0.07, 0.12), saturate(scrimAlpha));

        // Specular top-left liquid rim highlight
        float edgeMask = exp(-max(depth, 0.0) / max(2.8 * dpi, 1.0));
        float lightDir = saturate(dot(-grad, normalize(float2(0.55, 0.84))));
        col += float3(0.85, 0.94, 1.0) * edgeMask * (0.14 + 0.30 * lightDir);
    }

    // Premultiplied alpha output for DirectComposition flip-model swapchain.
    return float4(col * cov, cov);
}
