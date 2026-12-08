using System.Runtime.InteropServices;
using SharpGen.Runtime;
using Vortice.D3DCompiler;
using Vortice.Direct3D;
using Vortice.Direct3D11;
using Vortice.DXGI;

namespace DynamicIsland.Visuals;

/// <summary>
/// 封装 D3D11 硬件/WARP 设备创建与 HLSL 着色器编译，便于渲染器专注于纹理与回读调度。
/// </summary>
internal static class GlassD3D11Host
{
    public static bool TryCreateDevice(out ID3D11Device? device, out ID3D11DeviceContext? context, bool warp = false) =>
        TryCreateDevice(out device, out context, out _, warp);

    public static bool TryCreateDevice(out ID3D11Device? device, out ID3D11DeviceContext? context, out bool isIntegratedGpu, bool warp = false)
    {
        device = null;
        context = null;
        isIntegratedGpu = false;
        FeatureLevel[] levels =
        {
            FeatureLevel.Level_11_1,
            FeatureLevel.Level_11_0,
            FeatureLevel.Level_10_1,
            FeatureLevel.Level_10_0
        };
        var flags = DeviceCreationFlags.BgraSupport;
        var result = D3D11.D3D11CreateDevice(
            IntPtr.Zero,
            warp ? DriverType.Warp : DriverType.Hardware,
            flags,
            levels,
            out device,
            out context);
        if (result.Success && device != null && context != null)
        {
            isIntegratedGpu = !warp && DetectIntegratedGpu(device);
            return true;
        }

        device?.Dispose();
        context?.Dispose();
        device = null;
        context = null;

        if (warp)
            return false;

        IDXGIFactory1? factory;
        try { factory = DXGI.CreateDXGIFactory1<IDXGIFactory1>(); }
        catch { return false; }

        using (factory)
        {
            for (uint i = 0; factory.EnumAdapters1(i, out IDXGIAdapter1 adapter).Success; i++)
            {
                using (adapter)
                {
                    AdapterDescription1 desc = adapter.Description1;
                    if ((desc.Flags & AdapterFlags.Software) != 0)
                        continue;
                    result = D3D11.D3D11CreateDevice(adapter, DriverType.Unknown, flags, levels, out device, out context);
                    if (result.Success && device != null && context != null)
                    {
                        isIntegratedGpu = ClassifyIntegratedAdapter(desc.VendorId, desc.DedicatedVideoMemory);
                        return true;
                    }
                    device?.Dispose();
                    context?.Dispose();
                    device = null;
                    context = null;
                }
            }
        }

        return false;
    }

    static bool DetectIntegratedGpu(ID3D11Device device)
    {
        try
        {
            using var dxgiDevice = device.QueryInterface<IDXGIDevice>();
            using var adapter = dxgiDevice.GetAdapter();
            var desc = adapter.Description;
            return ClassifyIntegratedAdapter(desc.VendorId, desc.DedicatedVideoMemory);
        }
        catch
        {
            return false;
        }
    }

    /// <summary>核显通常独享显存低于 512MB（Intel 核显可能报告至 1GB 共享预留，独立 Arc 卡一般 >= 6GB）。</summary>
    internal static bool ClassifyIntegratedAdapter(uint vendorId, nuint dedicatedVideoMemory)
    {
        ulong vram = dedicatedVideoMemory;
        if (vram < 512UL * 1024 * 1024)
            return true;
        if (vendorId == 0x8086 && vram < 2UL * 1024 * 1024 * 1024)
            return true;
        return false;
    }

    public static bool TryCompileShader(string entry, string profile, out Blob? blob)
    {
        blob = null;
        Result result = Compiler.Compile(
            GlassShaderSource.Hlsl, Array.Empty<ShaderMacro>(), null!, entry, "GlassGpu.hlsl", profile,
            ShaderFlags.OptimizationLevel3, EffectFlags.None, out blob, out Blob? errors);
        if (!result.Success && errors != null)
        {
            int size = (int)errors.BufferSize.Value;
            if (size > 0)
            {
                var bytes = new byte[size];
                Marshal.Copy(errors.BufferPointer, bytes, 0, size);
                Console.Error.WriteLine(System.Text.Encoding.UTF8.GetString(bytes));
            }
        }
        errors?.Dispose();
        return result.Success && blob != null;
    }
}
