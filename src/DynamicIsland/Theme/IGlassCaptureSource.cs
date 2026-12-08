namespace DynamicIsland.Visuals;

/// <summary>
/// 桌面背景垫边捕获源契约，将 DDA/GDI 捕获实现与折射缓冲调度解耦。
/// </summary>
internal interface IGlassCaptureSource : IDisposable
{
    CapturedPad? Capture(
        int left,
        int top,
        int width,
        int height,
        double radius,
        double dpi,
        int visualLeft,
        int visualTop,
        int visualWidth,
        int visualHeight,
        bool allowLiveInterior = false);
}
