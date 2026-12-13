using System.Windows.Threading;
using DynamicIsland.Core.Island;
using DynamicIsland.Core.Settings;
using DynamicIsland.Services;

namespace DynamicIsland.Hosting;

/// <summary>
/// 统一持有并管理应用级运行时服务的启动与释放生命周期，消除窗口类中的分散实例化与不对称释放。
/// </summary>
internal sealed class IslandServices : IAsyncDisposable
{
    int _disposed;

    public AppSettings Settings { get; }
    public MediaService Media { get; }
    public VolumeService Volume { get; }
    public PowerService Power { get; }
    public NotificationCenterService Notifications { get; }
    public Translator Translator { get; }
    public CameraSession Camera { get; }
    public LiveTranslateService LiveTranslate { get; }
    public FullscreenWatcher FullscreenWatcher { get; }
    public SystemMonitorService SystemMonitor { get; }
    public bool ServicesStarted { get; private set; }

    public IslandServices(AppSettings settings, Dispatcher dispatcher)
    {
        settings.Timer ??= new();
        settings.HideProcesses ??= new();
        settings.Docks ??= new();
        AppearancePolicy.Sanitize(settings);

        Settings = settings;
        Media = new MediaService(dispatcher);
        Volume = new VolumeService(dispatcher);
        Power = new PowerService(dispatcher);
        Notifications = new NotificationCenterService(dispatcher);
        Translator = new Translator();
        Camera = new CameraSession(dispatcher);
        LiveTranslate = new LiveTranslateService(dispatcher);
        FullscreenWatcher = new FullscreenWatcher();
        SystemMonitor = new SystemMonitorService(dispatcher);
    }

    public async Task StartCoreAsync()
    {
        ServicesStarted = true;
        try { await Media.StartAsync(); }
        catch (Exception ex) { Log.Error("media", ex); }

        try { Volume.Start(); }
        catch (Exception ex) { Log.Error("volume", ex); }

        try { Power.Start(); }
        catch (Exception ex) { Log.Error("power", ex); }

        try { SystemMonitor.Start(); }
        catch (Exception ex) { Log.Error("sysmon", ex); }
    }

    public async ValueTask DisposeAsync()
    {
        if (Interlocked.Exchange(ref _disposed, 1) != 0)
            return;

        try { Camera.Release(); }
        catch (Exception ex) { Log.Error("camera-dispose", ex); }

        try { Media.Dispose(); }
        catch (Exception ex) { Log.Error("media-dispose", ex); }

        try { Volume.Dispose(); }
        catch (Exception ex) { Log.Error("volume-dispose", ex); }

        try { Power.Dispose(); }
        catch (Exception ex) { Log.Error("power-dispose", ex); }

        try { Notifications.Dispose(); }
        catch (Exception ex) { Log.Error("notifications-dispose", ex); }

        try { await LiveTranslate.DisposeAsync().ConfigureAwait(false); }
        catch (Exception ex) { Log.Info($"live-translate dispose fault type={ex.GetType().Name}"); }

        try { FullscreenWatcher.Dispose(); }
        catch (Exception ex) { Log.Error("watcher-dispose", ex); }

        try { SystemMonitor.Dispose(); }
        catch (Exception ex) { Log.Error("sysmon-dispose", ex); }

        try { Translator.Dispose(); }
        catch (Exception ex) { Log.Error("translator-dispose", ex); }
    }
}
