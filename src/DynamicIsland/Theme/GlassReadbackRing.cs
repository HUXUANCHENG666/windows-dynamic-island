using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;
using DynamicIsland.Core.Motion;
using SharpGen.Runtime;
using Vortice.Direct3D11;
using Vortice.DXGI;
using Vortice.Mathematics;
using MapFlags = Vortice.Direct3D11.MapFlags;

namespace DynamicIsland.Visuals;

/// <summary>
/// 三槽非阻塞 D3D11 Staging 回读环与高精度探测定时器，避免在工作线程上同步卡死 GPU。
/// </summary>
internal sealed class GlassReadbackRing : IDisposable
{
    sealed class Slot
    {
        public ID3D11Texture2D? Texture;
        public bool Pending;
        public int Width, Height;
        public long Sequence, Started;
        public GlassFrameGeometry Geometry;
        public bool HasLiveInterior;
    }

    readonly Slot[] _slots = { new(), new(), new() };
    long _sequence;
    GlassPixels? _latest;
    SafeWaitHandle? _pollTimer;
    bool _timerAttempted;

    public int Dropped { get; private set; }
    public void ResetFrameCounters() => Dropped = 0;

    public GlassPixels? TakeFrame()
    {
        var frame = _latest;
        _latest = null;
        return frame;
    }

    public void Allocate(ID3D11Device device, Texture2DDescription template)
    {
        ReleaseTextures();
        template.Usage = ResourceUsage.Staging;
        template.BindFlags = BindFlags.None;
        template.CPUAccessFlags = CpuAccessFlags.Read;
        foreach (var slot in _slots)
            slot.Texture = device.CreateTexture2D(template);
    }

    public bool TryEnqueueCopy(
        ID3D11DeviceContext context,
        ID3D11Texture2D renderTarget,
        int outW,
        int outH,
        long started,
        GlassFrameGeometry geometry,
        bool hasLiveInterior)
    {
        Slot? slot = null;
        foreach (var candidate in _slots)
        {
            if (!candidate.Pending)
            {
                slot = candidate;
                break;
            }
        }
        if (slot?.Texture == null)
            return false;

        context.CopySubresourceRegion(slot.Texture, 0, 0, 0, 0, renderTarget, 0, new Box(0, 0, 0, outW, outH, 1));
        slot.Pending = true;
        slot.Width = outW;
        slot.Height = outH;
        slot.Sequence = ++_sequence;
        slot.Started = started;
        slot.Geometry = geometry;
        slot.HasLiveInterior = hasLiveInterior;
        return true;
    }

    public void TryReadback(ID3D11DeviceContext context)
    {
        Slot? newest = null;
        MappedSubresource mapped = default;
        long below = long.MaxValue;
        for (int attempt = 0; attempt < _slots.Length; attempt++)
        {
            Slot? candidate = null;
            foreach (var slot in _slots)
            {
                if (slot.Pending && slot.Sequence < below && (candidate == null || slot.Sequence > candidate.Sequence))
                    candidate = slot;
            }
            if (candidate?.Texture == null)
                break;
            below = candidate.Sequence;
            Result status = context.Map(candidate.Texture, 0, MapMode.Read, MapFlags.DoNotWait, out mapped);
            if (status.Code == unchecked((int)0x887A000A))
                continue;
            status.CheckError();
            newest = candidate;
            break;
        }
        if (newest?.Texture == null)
            return;

        foreach (var slot in _slots)
        {
            if (slot.Pending && slot.Sequence < newest.Sequence)
            {
                slot.Pending = false;
                Dropped++;
            }
        }

        var frame = new GlassPixels(newest.Width, newest.Height, true, newest.Started) { Geometry = newest.Geometry };
        try
        {
            unsafe
            {
                fixed (int* dest = frame.Pixels)
                {
                    for (int y = 0; y < newest.Height; y++)
                        Buffer.MemoryCopy(
                            (void*)(mapped.DataPointer + y * (int)mapped.RowPitch),
                            dest + y * newest.Width,
                            newest.Width * 4,
                            newest.Width * 4);
                }
            }
            frame.HasLiveInterior = newest.HasLiveInterior
                && GlassUnderlay.OutputHasOpaqueCenter(frame.Pixels, newest.Width, newest.Height);
            _latest?.Dispose();
            _latest = frame;
        }
        catch
        {
            frame.Dispose();
            throw;
        }
        finally
        {
            context.Unmap(newest.Texture, 0);
            newest.Pending = false;
        }
    }

    public bool WaitForReadbackProbe()
    {
        if (!_timerAttempted)
        {
            _timerAttempted = true;
            _pollTimer = CreateWaitableTimerEx(IntPtr.Zero, null, 2, 0x00100002);
        }
        if (_pollTimer == null || _pollTimer.IsInvalid)
            return false;
        long due = -5_000;
        return SetWaitableTimer(_pollTimer, ref due, 0, IntPtr.Zero, IntPtr.Zero, false)
            && WaitForSingleObject(_pollTimer, 6) == 0;
    }

    public void ReleaseTextures()
    {
        foreach (var slot in _slots)
        {
            if (slot.Pending)
                Dropped++;
            slot.Texture?.Dispose();
            slot.Texture = null;
            slot.Pending = false;
        }
    }

    public void Dispose()
    {
        _pollTimer?.Dispose();
        _pollTimer = null;
        _latest?.Dispose();
        _latest = null;
        ReleaseTextures();
    }

    [DllImport("kernel32.dll", EntryPoint = "CreateWaitableTimerExW", CharSet = CharSet.Unicode)]
    static extern SafeWaitHandle CreateWaitableTimerEx(IntPtr attributes, string? name, uint flags, uint access);

    [DllImport("kernel32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    static extern bool SetWaitableTimer(SafeWaitHandle timer, ref long due, int period, IntPtr callback, IntPtr arg, [MarshalAs(UnmanagedType.Bool)] bool resume);

    [DllImport("kernel32.dll")]
    static extern uint WaitForSingleObject(SafeWaitHandle handle, uint milliseconds);
}
