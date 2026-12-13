using DynamicIsland.Core.Settings;

namespace DynamicIsland.Shell;

/// <summary>
/// 托盘图标与右键菜单对灵动岛外壳所需的最小交互契约，避免服务与菜单直接依赖具体的 IslandWindow。
/// </summary>
internal interface IIslandShellActions
{
    AppSettings Settings { get; }
    void TrayClick();
    void OpenQuickMenu();
    void ToggleStealth();
    void SelectMonitor(string? deviceName);
    void OpenSettings();
    void ExitApp();
}
