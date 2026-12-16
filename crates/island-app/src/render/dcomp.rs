use crate::render::backdrop::GpuBackdropEngine;
use island_core::geometry::{build_squircle, PixelRect, RectF};
use island_core::power::PowerGovernor;
use island_core::settings::IslandSkin;
use windows::core::{w, Interface, Result};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
    D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext, ID2D1Factory1,
    ID2D1LinearGradientBrush, ID2D1PathGeometry, ID2D1RenderTarget, ID2D1SolidColorBrush,
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_OPTIONS_TARGET,
    D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11RenderTargetView, ID3D11Texture2D,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter, IDXGIAdapter1, IDXGIDevice, IDXGIFactory1, IDXGIFactory2,
    IDXGISurface, IDXGISwapChain1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_PRESENT,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOREDRAW, SWP_NOSIZE,
};

pub struct TextFormats {
    pub micro: IDWriteTextFormat,
    pub small: IDWriteTextFormat,
    pub small_center: IDWriteTextFormat,
    pub body: IDWriteTextFormat,
    pub body_center: IDWriteTextFormat,
    pub body_wrap: IDWriteTextFormat,
    pub title: IDWriteTextFormat,
    pub title_center: IDWriteTextFormat,
    pub clock_big: IDWriteTextFormat,
    pub clock_compact: IDWriteTextFormat,
}

/// Hardware-accelerated, zero-readback DirectComposition + Direct2D + D3D11 compositor.
pub struct Compositor {
    pub d3d_device: ID3D11Device,
    pub d3d_ctx: ID3D11DeviceContext,
    pub d2d_factory: ID2D1Factory1,
    _d2d_device: ID2D1Device,
    pub d2d_ctx: ID2D1DeviceContext,
    _dwrite: IDWriteFactory,
    pub formats: TextFormats,
    pub dcomp: IDCompositionDevice,
    _dcomp_target: IDCompositionTarget,
    _dcomp_visual: IDCompositionVisual,
    pub swapchain: IDXGISwapChain1,
    rtv: Option<ID3D11RenderTargetView>,
    d2d_target: Option<ID2D1Bitmap1>,
    pub brush: ID2D1SolidColorBrush,
    pub backdrop: Option<GpuBackdropEngine>,
    pub swap_w: u32,
    pub swap_h: u32,
    pub dpi_scale: f32,
    pub integrated_gpu: bool,
    pub software_adapter: bool,
}

impl Compositor {
    pub fn new(
        hwnd: HWND,
        width_px: u32,
        height_px: u32,
        dpi_scale: f32,
        target_monitor: PixelRect,
    ) -> Result<Self> {
        let (d3d_device, d3d_ctx, software_fallback) = create_d3d11_device(target_monitor)?;
        let dxgi_device: IDXGIDevice = d3d_device.cast()?;
        let adapter: IDXGIAdapter1 = unsafe { dxgi_device.GetAdapter()?.cast()? };
        let desc = unsafe { adapter.GetDesc1()? };
        let is_sw = software_fallback || (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0;
        let vram_mb = (desc.DedicatedVideoMemory as u64) / (1024 * 1024);
        let (integrated_gpu, software_adapter) =
            PowerGovernor::classify_gpu(desc.VendorId, vram_mb, is_sw);

        let factory: IDXGIFactory2 = unsafe { adapter.GetParent()? };
        let sc_desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width_px.max(16),
            Height: height_px.max(16),
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            ..Default::default()
        };
        let swapchain = unsafe { factory.CreateSwapChainForComposition(&d3d_device, &sc_desc, None)? };

        let dcomp: IDCompositionDevice = unsafe { DCompositionCreateDevice(&dxgi_device)? };
        let dcomp_target = unsafe { dcomp.CreateTargetForHwnd(hwnd, true)? };
        let dcomp_visual = unsafe { dcomp.CreateVisual()? };
        unsafe {
            dcomp_visual.SetContent(&swapchain)?;
            dcomp_target.SetRoot(&dcomp_visual)?;
            dcomp.Commit()?;
        }

        let d2d_factory: ID2D1Factory1 =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let d2d_device = unsafe { d2d_factory.CreateDevice(&dxgi_device)? };
        let d2d_ctx = unsafe { d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)? };
        unsafe {
            d2d_ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        }

        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let formats = create_text_formats(&dwrite)?;
        let brush = unsafe {
            d2d_ctx.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }, None)?
        };

        let mut me = Self {
            d3d_device,
            d3d_ctx,
            d2d_factory,
            _d2d_device: d2d_device,
            d2d_ctx,
            _dwrite: dwrite,
            formats,
            dcomp,
            _dcomp_target: dcomp_target,
            _dcomp_visual: dcomp_visual,
            swapchain,
            rtv: None,
            d2d_target: None,
            brush,
            backdrop: None,
            swap_w: width_px.max(16),
            swap_h: height_px.max(16),
            dpi_scale: dpi_scale.max(0.75),
            integrated_gpu,
            software_adapter,
        };
        me.bind_backbuffer()?;
        Ok(me)
    }

    pub fn resize(&mut self, width_px: u32, height_px: u32, dpi_scale: f32) -> Result<()> {
        let w = width_px.max(16);
        let h = height_px.max(16);
        self.dpi_scale = dpi_scale.max(0.75);
        if w == self.swap_w && h == self.swap_h && self.d2d_target.is_some() {
            unsafe { self.d2d_ctx.SetDpi(96.0 * self.dpi_scale, 96.0 * self.dpi_scale) };
            return Ok(());
        }
        unsafe {
            self.d2d_ctx.SetTarget(None);
            self.d3d_ctx.OMSetRenderTargets(None, None);
        }
        self.d2d_target = None;
        self.rtv = None;
        unsafe {
            self.swapchain
                .ResizeBuffers(2, w, h, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SWAP_CHAIN_FLAG(0))?;
        }
        self.swap_w = w;
        self.swap_h = h;
        self.bind_backbuffer()
    }

    fn bind_backbuffer(&mut self) -> Result<()> {
        let backbuf: ID3D11Texture2D = unsafe { self.swapchain.GetBuffer(0)? };
        let mut rtv = None;
        unsafe { self.d3d_device.CreateRenderTargetView(&backbuf, None, Some(&mut rtv))? };
        let surface: IDXGISurface = backbuf.cast()?;
        let dpi = 96.0 * self.dpi_scale;
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: dpi,
            dpiY: dpi,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            ..Default::default()
        };
        let bitmap = unsafe { self.d2d_ctx.CreateBitmapFromDxgiSurface(&surface, Some(&props))? };
        unsafe {
            self.d2d_ctx.SetTarget(&bitmap);
            self.d2d_ctx.SetDpi(dpi, dpi);
        }
        self.rtv = rtv;
        self.d2d_target = Some(bitmap);
        Ok(())
    }

    /// Clears backbuffer to transparent and runs the zero-readback GPU glass shader if active.
    #[allow(clippy::too_many_arguments)]
    pub fn begin_frame(
        &self,
        win_origin_px: (i32, i32),
        pill_dip: RectF,
        radius_dip: f32,
        corner_n: f32,
        skin: IslandSkin,
        scrim_boost: f32,
        light_rel: (f32, f32),
        interactive_gain: f32,
    ) -> bool {
        let Some(ref rtv) = self.rtv else { return false };
        unsafe {
            self.d3d_ctx.ClearRenderTargetView(rtv, &[0.0, 0.0, 0.0, 0.0]);
        }
        let mut gpu_shaded = false;
        if skin.is_translucent() {
            if let Some(ref bg) = self.backdrop {
                if bg.has_live_backdrop() {
                    let s = self.dpi_scale;
                    let pill_px = RectF::new(
                        pill_dip.x * s,
                        pill_dip.y * s,
                        pill_dip.w * s,
                        pill_dip.h * s,
                    );
                    gpu_shaded = bg.render_into(
                        rtv,
                        self.swap_w,
                        self.swap_h,
                        win_origin_px,
                        pill_px,
                        radius_dip * s,
                        corner_n,
                        s,
                        skin,
                        scrim_boost,
                        light_rel,
                        interactive_gain,
                    );
                }
            }
        }
        unsafe {
            self.d2d_ctx.BeginDraw();
            self.d2d_ctx
                .SetTransform(&windows::Foundation::Numerics::Matrix3x2::identity());
        }
        gpu_shaded
    }

    /// Finishes Direct2D drawing, flips swapchain without stalling, atomically updates HWND
    /// position if moving, and commits DirectComposition in one synchronized DWM frame (zero flicker!).
    pub fn present_and_commit(&self, move_hwnd: Option<(HWND, i32, i32)>) {
        unsafe {
            let _ = self.d2d_ctx.EndDraw(None, None);
            let _ = self.swapchain.Present(0, DXGI_PRESENT(0));
            if let Some((hwnd, x, y)) = move_hwnd {
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    x,
                    y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOREDRAW,
                );
            }
            let _ = self.dcomp.Commit();
        }
    }

    pub fn poll_backdrop(
        &mut self,
        hwnd: HWND,
        skin: IslandSkin,
        mon: PixelRect,
        pill_screen: PixelRect,
        now_ms: u64,
        interval_ms: u32,
    ) -> bool {
        let translucent = skin.is_translucent();
        if translucent && self.backdrop.is_none() {
            self.backdrop = GpuBackdropEngine::new(self.d3d_device.clone(), self.d3d_ctx.clone()).ok();
        }
        let Some(ref mut bg) = self.backdrop else {
            return false;
        };
        bg.sync_affinity(hwnd, translucent);
        if !translucent {
            return false;
        }
        bg.poll_desktop(mon, pill_screen, now_ms, interval_ms)
    }

    pub fn set_color(&self, r: f32, g: f32, b: f32, a: f32) {
        unsafe {
            self.brush.SetColor(&D2D1_COLOR_F { r, g, b, a });
        }
    }

    pub fn set_rgba8(&self, r: u8, g: u8, b: u8, a: u8) {
        self.set_color(
            r as f32 / 255.0,
            g as f32 / 255.0,
            b as f32 / 255.0,
            a as f32 / 255.0,
        );
    }

    /// Builds an exact Apple continuous superellipse (`Squircle`) Direct2D path geometry.
    pub fn create_squircle_geometry(
        &self,
        rect: RectF,
        radius: f32,
        corner_n: f32,
    ) -> Result<ID2D1PathGeometry> {
        let pts = build_squircle(rect, radius, corner_n, 20);
        let path = unsafe { self.d2d_factory.CreatePathGeometry()? };
        let sink = unsafe { path.Open()? };
        unsafe {
            if let Some(first) = pts.first() {
                sink.BeginFigure(D2D_POINT_2F { x: first.x, y: first.y }, D2D1_FIGURE_BEGIN_FILLED);
                if pts.len() > 1 {
                    let d2d_pts: Vec<D2D_POINT_2F> =
                        pts[1..].iter().map(|p| D2D_POINT_2F { x: p.x, y: p.y }).collect();
                    sink.AddLines(&d2d_pts);
                }
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            }
            sink.Close()?;
        }
        Ok(path.into())
    }

    pub fn create_linear_gradient(
        &self,
        start: (f32, f32),
        end: (f32, f32),
        stops: &[(f32, (u8, u8, u8, u8))],
    ) -> Result<ID2D1LinearGradientBrush> {
        let d2d_stops: Vec<D2D1_GRADIENT_STOP> = stops
            .iter()
            .map(|&(pos, (r, g, b, a))| D2D1_GRADIENT_STOP {
                position: pos,
                color: D2D1_COLOR_F {
                    r: r as f32 / 255.0,
                    g: g as f32 / 255.0,
                    b: b as f32 / 255.0,
                    a: a as f32 / 255.0,
                },
            })
            .collect();
        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F { x: start.0, y: start.1 },
            endPoint: D2D_POINT_2F { x: end.0, y: end.1 },
        };
        let rt: ID2D1RenderTarget = self.d2d_ctx.cast()?;
        unsafe {
            let collection =
                rt.CreateGradientStopCollection(&d2d_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
            self.d2d_ctx.CreateLinearGradientBrush(&props, None, &collection)
        }
    }

    pub fn create_bitmap_bgra(&self, width: u32, height: u32, bgra: &[u8]) -> Result<ID2D1Bitmap> {
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
            ..Default::default()
        };
        let bmp1 = unsafe {
            self.d2d_ctx.CreateBitmap(
                D2D_SIZE_U { width, height },
                Some(bgra.as_ptr() as *const _),
                width * 4,
                &props,
            )?
        };
        bmp1.cast()
    }

    /// Reuses an existing GPU `ID2D1Bitmap` via `CopyFromMemory` when dimensions match
    /// (zero per-frame GPU allocation for live camera preview).
    pub fn upload_bitmap_bgra(
        &self,
        slot: &mut Option<ID2D1Bitmap>,
        width: u32,
        height: u32,
        bgra: &[u8],
    ) {
        if width == 0 || height == 0 || bgra.len() < (width * height * 4) as usize {
            return;
        }
        if let Some(ref bmp) = slot {
            let sz = unsafe { bmp.GetPixelSize() };
            if sz.width == width && sz.height == height {
                let hr = unsafe { bmp.CopyFromMemory(None, bgra.as_ptr() as *const _, width * 4) };
                if hr.is_ok() {
                    return;
                }
            }
        }
        *slot = self.create_bitmap_bgra(width, height, bgra).ok();
    }
}

fn pick_preferred_adapter(target_monitor: PixelRect) -> Option<IDXGIAdapter1> {
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1().ok()? };
    let cx = target_monitor.x + target_monitor.w / 2;
    let cy = target_monitor.y + target_monitor.h / 2;

    let mut best_igpu_owning: Option<IDXGIAdapter1> = None;
    let mut best_any_owning: Option<IDXGIAdapter1> = None;
    let mut best_igpu: Option<IDXGIAdapter1> = None;

    let mut i = 0;
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(i) } {
        i += 1;
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        let is_sw = (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0;
        if is_sw {
            continue;
        }
        let vram_mb = (desc.DedicatedVideoMemory as u64) / (1024 * 1024);
        let (is_igpu, _) = PowerGovernor::classify_gpu(desc.VendorId, vram_mb, false);

        let mut owns_target = false;
        let mut o = 0;
        while let Ok(output) = unsafe { adapter.EnumOutputs(o) } {
            o += 1;
            if let Ok(od) = unsafe { output.GetDesc() } {
                let rc = od.DesktopCoordinates;
                let r = PixelRect::new(rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top);
                if r.contains(cx, cy) {
                    owns_target = true;
                    break;
                }
            }
        }

        if owns_target && is_igpu && best_igpu_owning.is_none() {
            best_igpu_owning = Some(adapter);
        } else if owns_target && best_any_owning.is_none() {
            best_any_owning = Some(adapter);
        } else if is_igpu && best_igpu.is_none() {
            best_igpu = Some(adapter);
        }
    }

    best_igpu_owning.or(best_any_owning).or(best_igpu)
}

fn create_d3d11_device(target_monitor: PixelRect) -> Result<(ID3D11Device, ID3D11DeviceContext, bool)> {
    let levels = [D3D_FEATURE_LEVEL_11_0];
    let mut dev = None;
    let mut ctx = None;

    if let Some(preferred) = pick_preferred_adapter(target_monitor) {
        if let Ok(base_adapter) = preferred.cast::<IDXGIAdapter>() {
            if unsafe {
                D3D11CreateDevice(
                    &base_adapter,
                    D3D_DRIVER_TYPE_UNKNOWN,
                    None,
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&levels),
                    D3D11_SDK_VERSION,
                    Some(&mut dev),
                    None,
                    Some(&mut ctx),
                )
            }
            .is_ok()
            {
                return Ok((dev.unwrap(), ctx.unwrap(), false));
            }
        }
    }

    if unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            None,
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut dev),
            None,
            Some(&mut ctx),
        )
    }
    .is_ok()
    {
        return Ok((dev.unwrap(), ctx.unwrap(), false));
    }

    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_WARP,
            None,
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut dev),
            None,
            Some(&mut ctx),
        )?;
    }
    Ok((dev.unwrap(), ctx.unwrap(), true))
}

fn create_text_formats(dwrite: &IDWriteFactory) -> Result<TextFormats> {
    let make = |family, size: f32, weight, center: bool, wrap: bool| -> Result<IDWriteTextFormat> {
        let fmt = unsafe {
            dwrite.CreateTextFormat(
                family,
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("zh-CN"),
            )?
        };
        unsafe {
            fmt.SetTextAlignment(if center {
                DWRITE_TEXT_ALIGNMENT_CENTER
            } else {
                DWRITE_TEXT_ALIGNMENT_LEADING
            })?;
            fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            fmt.SetWordWrapping(if wrap {
                DWRITE_WORD_WRAPPING_WRAP
            } else {
                DWRITE_WORD_WRAPPING_NO_WRAP
            })?;
        }
        Ok(fmt)
    };

    let ui = w!("Segoe UI Variable Text");
    let display = w!("Segoe UI Variable Display");

    Ok(TextFormats {
        micro: make(ui, 10.5, DWRITE_FONT_WEIGHT_NORMAL, false, false)?,
        small: make(ui, 11.2, DWRITE_FONT_WEIGHT_MEDIUM, false, false)?,
        small_center: make(ui, 11.2, DWRITE_FONT_WEIGHT_MEDIUM, true, false)?,
        body: make(ui, 12.5, DWRITE_FONT_WEIGHT_MEDIUM, false, false)?,
        body_center: make(ui, 12.5, DWRITE_FONT_WEIGHT_MEDIUM, true, false)?,
        body_wrap: make(ui, 12.0, DWRITE_FONT_WEIGHT_NORMAL, false, true)?,
        title: make(ui, 15.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, false, false)?,
        title_center: make(ui, 15.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, true, false)?,
        clock_big: make(display, 36.0, DWRITE_FONT_WEIGHT_BOLD, true, false)?,
        clock_compact: make(display, 13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, true, false)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Direct2D::Common::D2D1_GRADIENT_STOP;

    #[test]
    fn d2d_gradient_rim_and_squircle_succeed_on_warp() {
        let levels = [D3D_FEATURE_LEVEL_11_0];
        let mut dev = None;
        let mut ctx = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                Some(&mut ctx),
            )
            .expect("WARP D3D11");
            let dxgi: IDXGIDevice = dev.unwrap().cast().unwrap();
            let d2d_factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).unwrap();
            let d2d_dev = d2d_factory.CreateDevice(&dxgi).unwrap();
            let d2d_ctx = d2d_dev.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE).unwrap();
            let rt: ID2D1RenderTarget = d2d_ctx.cast().unwrap();
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.95 } },
                D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.65 } },
            ];
            let col = rt
                .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                .expect("CreateGradientStopCollection must succeed");
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: 0.0, y: 0.0 },
                endPoint: D2D_POINT_2F { x: 400.0, y: 200.0 },
            };
            let brush = d2d_ctx.CreateLinearGradientBrush(&props, None, &col);
            assert!(brush.is_ok(), "LinearGradientBrush must succeed: {:?}", brush.err());
        }
    }
}
