using System.Globalization;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;
using DynamicIsland.Hosting;
using DynamicIsland.Services;

namespace DynamicIsland;

public partial class App : Application
{
    readonly IslandAppHost _host = new();

    public App()
    {
        // 必须在创建窗口之前请求硬件渲染，否则透明岛容易掉进软件光栅。
        RenderOptions.ProcessRenderMode = RenderMode.Default;
        try
        {
            SetProcessDpiAwarenessContext(new IntPtr(-4));
        }
        catch
        {
            // The manifest already requests PerMonitorV2. This is only a second attempt.
        }
    }

    protected override void OnStartup(StartupEventArgs e)
    {
        base.OnStartup(e);
        var chinese = CultureInfo.GetCultureInfo("zh-CN");
        CultureInfo.DefaultThreadCurrentCulture = chinese;
        CultureInfo.DefaultThreadCurrentUICulture = chinese;
        Thread.CurrentThread.CurrentCulture = chinese;
        Thread.CurrentThread.CurrentUICulture = chinese;

        DispatcherUnhandledException += (_, args) =>
        {
            Log.Error("ui", args.Exception);
            args.Handled = true;
        };
        AppDomain.CurrentDomain.UnhandledException += (_, args) =>
        {
            if (args.ExceptionObject is Exception ex)
                Log.Error("fatal", ex);
        };

        if (!_host.TryStart(e.Args))
            Shutdown();
    }

    [DllImport("user32.dll")]
    static extern bool SetProcessDpiAwarenessContext(IntPtr value);
}
