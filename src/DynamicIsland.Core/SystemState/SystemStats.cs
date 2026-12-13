namespace DynamicIsland.Core.SystemState;

/// <summary>实时系统监控快照（CPU、内存、上下行网速），纯数值模型便于单测。</summary>
public readonly record struct SystemSnapshot(
    int CpuPercent,
    int MemoryPercent,
    double MemoryUsedGb,
    double MemoryTotalGb,
    double DownBytesPerSec,
    double UpBytesPerSec)
{
    public static SystemSnapshot Empty => new(0, 0, 0, 0, 0, 0);
}

public static class SystemStatsFormat
{
    public static string FormatRate(double bytesPerSec)
    {
        if (double.IsNaN(bytesPerSec) || double.IsInfinity(bytesPerSec) || bytesPerSec < 512)
            return "0K";
        double kb = bytesPerSec / 1024.0;
        if (kb < 100)
            return $"{kb:0.0}K";
        if (kb < 1000)
            return $"{kb:0}K";
        double mb = kb / 1024.0;
        if (mb < 100)
            return $"{mb:0.0}M";
        return $"{mb:0}M";
    }

    public static string CompactCapsule(SystemSnapshot s) =>
        $"CPU {s.CpuPercent}% · ↓{FormatRate(s.DownBytesPerSec)}";

    public static string DetailedBar(SystemSnapshot s) =>
        $"CPU {s.CpuPercent}%  ·  内存 {s.MemoryPercent}% ({s.MemoryUsedGb:0.0}G)  ·  ↓{FormatRate(s.DownBytesPerSec)} ↑{FormatRate(s.UpBytesPerSec)}";
}
