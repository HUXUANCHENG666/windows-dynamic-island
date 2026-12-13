using System.Windows.Threading;
using DynamicIsland.Core.SystemState;
using DynamicIsland.Native;

namespace DynamicIsland.Services;

sealed class VolumeService : IDisposable
{
    readonly Dispatcher _dispatcher;
    readonly AudioEndpoint _endpoint = new();
    VolumeReading? _last;

    public VolumeService(Dispatcher dispatcher) => _dispatcher = dispatcher;

    public event EventHandler<VolumeReading>? Changed;
    public bool Available { get; private set; }

    public void Start()
    {
        _endpoint.VolumeChanged += (_, volume) => _dispatcher.BeginInvoke(() => Deliver(new VolumeReading(volume.Level, volume.Muted)));
        _endpoint.DeviceChanged += (_, _) => _dispatcher.BeginInvoke(Rebind);
        _endpoint.Start();
        Available = true;
        if (_endpoint.TryRead(out var current))
            _last = new VolumeReading(current.Level, current.Muted);
    }

    public float? ReadPeak() => _endpoint.ReadPeak();

    /// <summary>悬停岛身滚轮快速调音量：每格约 ±4%，自动触发系统音量回调弹出音量条。</summary>
    public void StepVolume(int wheelNotches)
    {
        if (wheelNotches == 0 || !Available)
            return;
        try
        {
            if (_endpoint.TryStepVolume(wheelNotches * 0.04f, out var updated))
                Deliver(new VolumeReading(updated.Level, updated.Muted));
        }
        catch (Exception ex)
        {
            Log.Error("volume-step", ex);
        }
    }

    void Rebind()
    {
        try
        {
            _endpoint.BindDefault();
            if (_endpoint.TryRead(out var current))
                Deliver(new VolumeReading(current.Level, current.Muted));
        }
        catch (Exception ex)
        {
            Log.Error("volume-rebind", ex);
        }
    }

    void Deliver(VolumeReading reading)
    {
        if (!VolumeLogic.ShouldAnnounce(_last, reading))
        {
            _last = reading;
            return;
        }

        _last = reading;
        Changed?.Invoke(this, reading);
    }

    public void Dispose() => _endpoint.Dispose();
}
