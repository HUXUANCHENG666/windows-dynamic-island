using System.Windows.Threading;
using DynamicIsland.Core.Ipc;
using DynamicIsland.Core.Island;
using DynamicIsland.Services;
using DynamicIsland.Shell;

namespace DynamicIsland.Hosting;

/// <summary>
/// 应用组合根：负责单实例 IPC 排队、开机延迟启动、构建服务容器与外壳窗口，以及托盘接线。
/// </summary>
internal sealed class IslandAppHost
{
    readonly object _gate = new();
    readonly List<ClientCommand> _pending = new();
    IslandWindow? _window;

    public bool TryStart(string[] args)
    {
        var command = ClientCommand.ParseArgs(args);
        if (!SingleInstance.TryBecomePrimary())
        {
            SingleInstance.Forward(command);
            return false;
        }

        bool delay = StartupDelay.RequestsDelay(args);
        Log.Info(delay ? "start delayed" : "start");
        SingleInstance.StartServer(Deliver);
        if (!delay)
        {
            Boot();
            return true;
        }

        var timer = new DispatcherTimer { Interval = StartupDelay.LogonWait };
        timer.Tick += (_, _) =>
        {
            timer.Stop();
            Boot();
        };
        timer.Start();
        return true;
    }

    void Deliver(ClientCommand command)
    {
        IslandWindow? window;
        lock (_gate)
        {
            if (_window == null)
            {
                _pending.Add(command);
                return;
            }

            window = _window;
        }

        window.Dispatcher.BeginInvoke(() => window.HandleCommand(command), DispatcherPriority.Normal);
    }

    void Boot()
    {
        if (_window != null)
            return;

        var settings = SettingsStore.Load();
        var services = new IslandServices(settings, Dispatcher.CurrentDispatcher);
        var window = new IslandWindow(services);
        var tray = new TrayController(window);
        window.AttachTray(tray);
        window.Show();

        List<ClientCommand> queued;
        lock (_gate)
        {
            _window = window;
            queued = new List<ClientCommand>(_pending);
            _pending.Clear();
        }

        foreach (var command in queued)
            window.HandleCommand(command);

        _ = window.StartServicesAsync();
        try
        {
            StartupRegistration.EnsureDelayedLogon();
        }
        catch (Exception ex)
        {
            Log.Error("startup", ex);
        }
    }
}
