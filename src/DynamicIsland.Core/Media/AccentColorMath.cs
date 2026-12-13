namespace DynamicIsland.Core.Media;

public readonly record struct RgbColor(byte R, byte G, byte B);

/// <summary>
/// 从专辑封面 BGRA32 像素缓冲提取鲜活柔和的主题主色：
/// 采样网格 → 过滤过暗/过灰/刺眼纯白 → 12 色相桶加权聚类 → 输出适合深色/玻璃胶囊的氛围主色。
/// </summary>
public static class AccentColorMath
{
    public static readonly RgbColor DefaultAccent = new(0x74, 0xC6, 0xFF);

    public static RgbColor ExtractDominant(ReadOnlySpan<byte> bgra, int width, int height, int stride)
    {
        if (width < 2 || height < 2 || stride < width * 4 || bgra.Length < stride * height)
            return DefaultAccent;

        const int buckets = 12;
        Span<double> weight = stackalloc double[buckets];
        Span<double> sumR = stackalloc double[buckets];
        Span<double> sumG = stackalloc double[buckets];
        Span<double> sumB = stackalloc double[buckets];

        int stepX = Math.Max(1, width / 20);
        int stepY = Math.Max(1, height / 20);

        for (int y = 0; y < height; y += stepY)
        {
            int row = y * stride;
            for (int x = 0; x < width; x += stepX)
            {
                int idx = row + x * 4;
                byte b = bgra[idx];
                byte g = bgra[idx + 1];
                byte r = bgra[idx + 2];
                byte a = bgra[idx + 3];
                if (a < 128)
                    continue;

                RgbToHsl(r, g, b, out double h, out double s, out double l);
                if (s < 0.16 || l < 0.14 || l > 0.88)
                    continue;

                // 偏好饱和度高、亮度适中（0.48 附近）的色块，避免黑灰封面或死白高光主导。
                double lumComfort = 1.0 - Math.Abs(l - 0.50) * 1.6;
                double w = s * s * Math.Max(0.15, lumComfort);
                int bucket = Math.Clamp((int)(h * buckets) % buckets, 0, buckets - 1);
                weight[bucket] += w;
                sumR[bucket] += r * w;
                sumG[bucket] += g * w;
                sumB[bucket] += b * w;
            }
        }

        int best = -1;
        double bestWeight = 0;
        for (int i = 0; i < buckets; i++)
        {
            if (weight[i] > bestWeight)
            {
                bestWeight = weight[i];
                best = i;
            }
        }

        if (best < 0 || bestWeight <= 1e-6)
            return DefaultAccent;

        byte rr = (byte)Math.Clamp(Math.Round(sumR[best] / bestWeight), 0, 255);
        byte gg = (byte)Math.Clamp(Math.Round(sumG[best] / bestWeight), 0, 255);
        byte bb = (byte)Math.Clamp(Math.Round(sumB[best] / bestWeight), 0, 255);

        // 适度提亮保可读性，确保在黑胶囊和磨砂玻璃上波形/进度条清晰不发暗。
        RgbToHsl(rr, gg, bb, out double bh, out double bs, out double bl);
        bl = Math.Clamp(bl, 0.52, 0.74);
        bs = Math.Clamp(bs, 0.42, 0.88);
        return HslToRgb(bh, bs, bl);
    }

    public static RgbColor Lerp(RgbColor from, RgbColor to, double t)
    {
        t = Math.Clamp(t, 0, 1);
        return new RgbColor(
            (byte)Math.Round(from.R + (to.R - from.R) * t),
            (byte)Math.Round(from.G + (to.G - from.G) * t),
            (byte)Math.Round(from.B + (to.B - from.B) * t));
    }

    static void RgbToHsl(byte r, byte g, byte b, out double h, out double s, out double l)
    {
        double rd = r / 255.0, gd = g / 255.0, bd = b / 255.0;
        double max = Math.Max(rd, Math.Max(gd, bd));
        double min = Math.Min(rd, Math.Min(gd, bd));
        l = (max + min) * 0.5;
        double d = max - min;
        if (d < 1e-6)
        {
            h = 0;
            s = 0;
            return;
        }
        s = l > 0.5 ? d / (2.0 - max - min) : d / (max + min);
        if (max == rd)
            h = ((gd - bd) / d + (gd < bd ? 6 : 0)) / 6.0;
        else if (max == gd)
            h = ((bd - rd) / d + 2) / 6.0;
        else
            h = ((rd - gd) / d + 4) / 6.0;
    }

    static RgbColor HslToRgb(double h, double s, double l)
    {
        if (s <= 1e-6)
        {
            byte v = (byte)Math.Round(l * 255);
            return new RgbColor(v, v, v);
        }
        double q = l < 0.5 ? l * (1 + s) : l + s - l * s;
        double p = 2 * l - q;
        return new RgbColor(
            (byte)Math.Round(Hue2Rgb(p, q, h + 1.0 / 3.0) * 255),
            (byte)Math.Round(Hue2Rgb(p, q, h) * 255),
            (byte)Math.Round(Hue2Rgb(p, q, h - 1.0 / 3.0) * 255));
    }

    static double Hue2Rgb(double p, double q, double t)
    {
        if (t < 0) t += 1;
        if (t > 1) t -= 1;
        if (t < 1.0 / 6.0) return p + (q - p) * 6 * t;
        if (t < 0.5) return q;
        if (t < 2.0 / 3.0) return p + (q - p) * (2.0 / 3.0 - t) * 6;
        return p;
    }
}
