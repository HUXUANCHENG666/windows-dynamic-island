using System.Net.NetworkInformation;
using System.Runtime.InteropServices;
using System.Windows.Threading;
using DynamicIsland.Core.SystemState;

namespace DynamicIsland.Services;

/// <summary>
/// 轻量系统监控服务（每秒采样一次）：
/// 使用 Win32 GetSystemTimes + GlobalMemoryStatusEx + NetworkInterface 差分统计，
/// 避免 PerformanceCounter / WMI 冷启动卡顿，CPU 占用可忽略不计。
/// </summary>
internal sealed class SystemMonitorService : IDisposable
{
    readonly DispatcherTimer _timer;
    ulong _lastIdle, _lastKernel, _lastUser;
    long _lastRx, _lastTx;
    long _lastNetTick;
    bool _hasCpuBaseline;
    bool _hasNetBaseline;
    bool _disposed;

    public SystemSnapshot Current { get; private set; } = SystemSnapshot.Empty;
    public event EventHandler<SystemSnapshot>? Updated;

    public SystemMonitorService(Dispatcher dispatcher)
    {
        _timer = new DispatcherTimer(DispatcherPriority.Background, dispatcher)
        {
            Interval = TimeSpan.FromSeconds(1)
        };
        _timer.Tick += (_, _) => Sample();
    }

    public void Start()
    {
        if (_disposed)
            return;
        Sample();
        _timer.Start();
    }

    void Sample()
    {
        if (_disposed)
            return;
        try
        {
            int cpu = ReadCpuPercent();
            var (memPct, memUsedGb, memTotalGb) = ReadMemory();
            var (downBps, upBps) = ReadNetRates();
            Current = new SystemSnapshot(cpu, memPct, memUsedGb, memTotalGb, downBps, upBps);
            Updated?.Invoke(this, Current);
        }
        catch (Exception ex)
        {
            Log.Error("sysmon", ex);
        }
    }

    int ReadCpuPercent()
    {
        if (!GetSystemTimes(out var idleFt, out var kernelFt, out var userFt))
            return Current.CpuPercent;

        ulong idle = ToUInt64(idleFt);
        ulong kernel = ToUInt64(kernelFt);
        ulong user = ToUInt64(userFt);
        if (!_hasCpuBaseline)
        {
            _lastIdle = idle;
            _lastKernel = kernel;
            _lastUser = user;
            _hasCpuBaseline = true;
            return 0;
        }

        ulong dIdle = idle >= _lastIdle ? idle - _lastIdle : 0;
        ulong dKernel = kernel >= _lastKernel ? kernel - _lastKernel : 0;
        ulong dUser = user >= _lastUser ? user - _lastUser : 0;
        _lastIdle = idle;
        _lastKernel = kernel;
        _lastUser = user;

        ulong total = dKernel + dUser;
        if (total == 0)
            return 0;
        double busy = total > dIdle ? (double)(total - dIdle) / total : 0;
        return Math.Clamp((int)Math.Round(busy * 100), 0, 100);
    }

    static (int Percent, double UsedGb, double TotalGb) ReadMemory()
    {
        var status = new MemoryStatusEx { dwLength = (uint)Marshal.SizeOf<MemoryStatusEx>() };
        if (!GlobalMemoryStatusEx(ref status) || status.ullTotalPhys == 0)
            return (0, 0, 0);
        double totalGb = status.ullTotalPhys / (1024.0 * 1024.0 * 1024.0);
        double usedGb = (status.ullTotalPhys - status.ullAvailPhys) / (1024.0 * 1024.0 * 1024.0);
        int pct = Math.Clamp((int)status.dwMemoryLoad, 0, 100);
        return (pct, usedGb, totalGb);
    }

    (double Down, double Up) ReadNetRates()
    {
        long rx = 0, tx = 0;
        try
        {
            foreach (var ni in NetworkInterface.GetAllNetworkInterfaces())
            {
                if (ni.OperationalStatus != OperationalStatus.Up)
                    continue;
                if (ni.NetworkInterfaceType is NetworkInterfaceType.Loopback or NetworkInterfaceType.Tunnel)
                    continue;
                var stats = ni.GetIPv4Statistics();
                rx += stats.BytesReceived;
                tx += stats.BytesSent;
            }
        }
        catch
        {
            return (0, 0);
        }

        long now = Environment.TickCount64;
        if (!_hasNetBaseline)
        {
            _lastRx = rx;
            _lastTx = tx;
            _lastNetTick = now;
            _hasNetBaseline = true;
            return (0, 0);
        }

        double seconds = Math.Max(0.2, (now - _lastNetTick) / 1000.0);
        double down = rx >= _lastRx ? (rx - _lastRx) / seconds : 0;
        double up = tx >= _lastTx ? (tx - _lastTx) / seconds : 0;
        _lastRx = rx;
        _lastTx = tx;
        _lastNetTick = now;
        return (down, up);
    }

    static ulong ToUInt64(FileTime ft) => ((ulong)ft.dwHighDateTime << 32) | ft.dwLowDateTime;

    public void Dispose()
    {
        _disposed = true;
        _timer.Stop();
    }

    [StructLayout(LayoutKind.Sequential)]
    struct FileTime
    {
        public uint dwLowDateTime;
        public uint dwHighDateTime;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct MemoryStatusEx
    {
        public uint dwLength;
        public uint dwMemoryLoad;
        public ulong ullTotalPhys;
        public ulong ullAvailPhys;
        public ulong ullTotalPageFile;
        public ulong ullAvailPageFile;
        public ulong ullTotalVirtual;
        public ulong ullAvailVirtual;
        public ulong ullAvailExtendedVirtual;
    }

    [DllImport("kernel32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    static extern bool GetSystemTimes(out FileTime lpIdleTime, out FileTime lpKernelTime, out FileTime lpUserTime);

    [DllImport("kernel32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    static extern bool GlobalMemoryStatusEx(ref MemoryStatusEx lpBuffer);
}
