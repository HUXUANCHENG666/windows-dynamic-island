use island_core::geometry::{PixelRect, RectF};
use island_core::settings::IslandSkin;
use std::mem::size_of;
use windows::core::{Interface, PCSTR};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader, ID3D11RenderTargetView,
    ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_BUFFER_DESC,
    D3D11_COMPARISON_NEVER, D3D11_CPU_ACCESS_WRITE, D3D11_FILTER_MIN_MAG_MIP_LINEAR,
    D3D11_MAP_WRITE_DISCARD, D3D11_SAMPLER_DESC, D3D11_TEXTURE2D_DESC, D3D11_TEXTURE_ADDRESS_CLAMP,
    D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC, D3D11_VIEWPORT,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIOutput1, IDXGIOutputDuplication, DXGI_ERROR_ACCESS_LOST,
    DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO, DXGI_OUTDUPL_MOVE_RECT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
};

const SHADER_SRC: &str = include_str!("shaders.hlsl");
const BLUR_PAD_PX: i32 = 28;

#[repr(C)]
#[derive(Clone, Copy)]
struct BackdropConstants {
    pill_rect: [f32; 4],
    screen_offset: [f32; 4],
    style: [f32; 4],
}

/// Zero-readback, region-cropped, dirty-rect-aware GPU backdrop engine.
/// - Allocates only a tiny host-sized texture (~1 MB instead of 16-32 MB full monitor).
/// - Skips cursor-only updates (`LastPresentTime == 0`) and off-pill dirty rects (0 copies, 0 redraws!).
pub struct GpuBackdropEngine {
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    cbuf: ID3D11Buffer,
    sampler: ID3D11SamplerState,

    duplication: Option<IDXGIOutputDuplication>,
    dupl_output_rect: PixelRect,
    crop_rect: PixelRect,
    desktop_tex: Option<ID3D11Texture2D>,
    desktop_srv: Option<ID3D11ShaderResourceView>,
    dirty_buf: Vec<RECT>,
    move_buf: Vec<DXGI_OUTDUPL_MOVE_RECT>,
    has_frame: bool,
    last_capture_ms: u64,
    last_retry_ms: u64,
    affinity_excluded: bool,
}

impl GpuBackdropEngine {
    pub fn new(device: ID3D11Device, ctx: ID3D11DeviceContext) -> windows::core::Result<Self> {
        let vs_blob = compile_shader("VSMain\0", "vs_5_0\0")?;
        let ps_blob = compile_shader("PSMain\0", "ps_5_0\0")?;
        let mut vs = None;
        let mut ps = None;
        unsafe {
            device.CreateVertexShader(
                std::slice::from_raw_parts(vs_blob.GetBufferPointer() as *const u8, vs_blob.GetBufferSize()),
                None,
                Some(&mut vs),
            )?;
            device.CreatePixelShader(
                std::slice::from_raw_parts(ps_blob.GetBufferPointer() as *const u8, ps_blob.GetBufferSize()),
                None,
                Some(&mut ps),
            )?;
        }

        let cb_desc = D3D11_BUFFER_DESC {
            ByteWidth: ((size_of::<BackdropConstants>() + 15) & !15) as u32,
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            ..Default::default()
        };
        let mut cbuf = None;
        unsafe { device.CreateBuffer(&cb_desc, None, Some(&mut cbuf))? };

        let samp_desc = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            MaxLOD: f32::MAX,
            ..Default::default()
        };
        let mut sampler = None;
        unsafe { device.CreateSamplerState(&samp_desc, Some(&mut sampler))? };

        Ok(Self {
            device,
            ctx,
            vs: vs.unwrap(),
            ps: ps.unwrap(),
            cbuf: cbuf.unwrap(),
            sampler: sampler.unwrap(),
            duplication: None,
            dupl_output_rect: PixelRect::default(),
            crop_rect: PixelRect::default(),
            desktop_tex: None,
            desktop_srv: None,
            dirty_buf: Vec::new(),
            move_buf: Vec::new(),
            has_frame: false,
            last_capture_ms: 0,
            last_retry_ms: 0,
            affinity_excluded: false,
        })
    }

    pub fn sync_affinity(&mut self, hwnd: HWND, translucent: bool) {
        if self.affinity_excluded == translucent {
            return;
        }
        unsafe {
            let flag = if translucent { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
            if SetWindowDisplayAffinity(hwnd, flag).is_ok() {
                self.affinity_excluded = translucent;
            }
        }
        if !translucent {
            self.release_duplication();
        }
    }

    pub fn release_duplication(&mut self) {
        self.duplication = None;
        self.desktop_tex = None;
        self.desktop_srv = None;
        self.crop_rect = PixelRect::default();
        self.has_frame = false;
    }

    /// Attempts a zero-wait GPU desktop acquire if due.
    /// Returns `true` ONLY if pixels actually overlapping `pill_screen` changed (or crop moved).
    pub fn poll_desktop(
        &mut self,
        monitor_rect: PixelRect,
        win_screen: PixelRect,
        pill_screen: PixelRect,
        now_ms: u64,
        interval_ms: u32,
    ) -> bool {
        let desired_crop = clamp_crop(win_screen, monitor_rect, BLUR_PAD_PX);
        let crop_moved = self.has_frame && desired_crop != self.crop_rect;

        if self.has_frame && !crop_moved && now_ms.saturating_sub(self.last_capture_ms) < interval_ms as u64 {
            return false;
        }

        if self.duplication.is_none() || self.dupl_output_rect != monitor_rect {
            if now_ms.saturating_sub(self.last_retry_ms) < 2500 {
                return false;
            }
            self.last_retry_ms = now_ms;
            self.setup_duplication(monitor_rect);
        }

        let Some(dupl) = self.duplication.clone() else {
            return false;
        };

        let mut frame_info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;
        let hr = unsafe { dupl.AcquireNextFrame(0, &mut frame_info, &mut resource) };
        match hr {
            Ok(()) => {
                self.last_capture_ms = now_ms;
                let mut copied = false;
                // Skip pure mouse-pointer updates (`LastPresentTime == 0`) when we already have a frame.
                let desktop_presented = frame_info.LastPresentTime != 0;
                let need_copy = if !self.has_frame || crop_moved {
                    true
                } else if !desktop_presented {
                    false
                } else {
                    self.frame_touches_pill(&dupl, &frame_info, pill_screen)
                };

                if need_copy {
                    if let Some(res) = resource {
                        if let Ok(src_tex) = res.cast::<ID3D11Texture2D>() {
                            let crop = clamp_crop(win_screen, self.dupl_output_rect, BLUR_PAD_PX);
                            copied = self.copy_crop_gpu(&src_tex, crop);
                        }
                    }
                }
                unsafe {
                    let _ = dupl.ReleaseFrame();
                }
                if copied {
                    self.has_frame = true;
                }
                copied
            }
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                self.last_capture_ms = now_ms;
                false
            }
            Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => {
                self.release_duplication();
                false
            }
            Err(_) => {
                self.release_duplication();
                false
            }
        }
    }

    fn frame_touches_pill(
        &mut self,
        dupl: &IDXGIOutputDuplication,
        info: &DXGI_OUTDUPL_FRAME_INFO,
        pill_screen: PixelRect,
    ) -> bool {
        if info.TotalMetadataBufferSize == 0 {
            return true;
        }
        let target = PixelRect::new(
            pill_screen.x - BLUR_PAD_PX - self.dupl_output_rect.x,
            pill_screen.y - BLUR_PAD_PX - self.dupl_output_rect.y,
            pill_screen.w + BLUR_PAD_PX * 2,
            pill_screen.h + BLUR_PAD_PX * 2,
        );

        let max_rects = (info.TotalMetadataBufferSize as usize / size_of::<RECT>()).max(1);
        if self.dirty_buf.len() < max_rects {
            self.dirty_buf.resize(max_rects, RECT::default());
        }
        let mut dirty_bytes = 0u32;
        if unsafe {
            dupl.GetFrameDirtyRects(
                (self.dirty_buf.len() * size_of::<RECT>()) as u32,
                self.dirty_buf.as_mut_ptr(),
                &mut dirty_bytes,
            )
        }
        .is_ok()
        {
            let count = (dirty_bytes as usize) / size_of::<RECT>();
            for rc in &self.dirty_buf[..count] {
                if rects_overlap(target, *rc) {
                    return true;
                }
            }
            // Also check moved rects (e.g. scrolling window underneath island).
            let max_moves = (info.TotalMetadataBufferSize as usize / size_of::<DXGI_OUTDUPL_MOVE_RECT>()).max(1);
            if self.move_buf.len() < max_moves {
                self.move_buf.resize(max_moves, DXGI_OUTDUPL_MOVE_RECT::default());
            }
            let mut move_bytes = 0u32;
            if unsafe {
                dupl.GetFrameMoveRects(
                    (self.move_buf.len() * size_of::<DXGI_OUTDUPL_MOVE_RECT>()) as u32,
                    self.move_buf.as_mut_ptr(),
                    &mut move_bytes,
                )
            }
            .is_ok()
            {
                let mcount = (move_bytes as usize) / size_of::<DXGI_OUTDUPL_MOVE_RECT>();
                for mv in &self.move_buf[..mcount] {
                    if rects_overlap(target, mv.DestinationRect) {
                        return true;
                    }
                }
            }
            return false;
        }
        true
    }

    pub fn has_live_backdrop(&self) -> bool {
        self.has_frame && self.desktop_srv.is_some()
    }

    /// Renders Acrylic or Liquid Glass directly into `rtv` (zero CPU readback).
    pub fn render_into(
        &self,
        rtv: &ID3D11RenderTargetView,
        swap_w: u32,
        swap_h: u32,
        win_origin_px: (i32, i32),
        pill_px: RectF,
        radius_px: f32,
        dpi_scale: f32,
        skin: IslandSkin,
        scrim_boost: f32,
    ) -> bool {
        let Some(ref srv) = self.desktop_srv else {
            return false;
        };
        if !self.has_frame || self.crop_rect.w <= 0 || self.crop_rect.h <= 0 {
            return false;
        }

        let mode = match skin {
            IslandSkin::Acrylic => 1.0,
            IslandSkin::Glass => 2.0,
            IslandSkin::Default => return false,
        };

        let constants = BackdropConstants {
            pill_rect: [pill_px.x, pill_px.y, pill_px.w, pill_px.h],
            screen_offset: [
                (win_origin_px.0 - self.crop_rect.x) as f32,
                (win_origin_px.1 - self.crop_rect.y) as f32,
                1.0 / (self.crop_rect.w as f32),
                1.0 / (self.crop_rect.h as f32),
            ],
            style: [radius_px, mode, dpi_scale, scrim_boost],
        };

        unsafe {
            let mut mapped = Default::default();
            if self
                .ctx
                .Map(&self.cbuf, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))
                .is_err()
            {
                return false;
            }
            std::ptr::copy_nonoverlapping(
                &constants as *const BackdropConstants as *const u8,
                mapped.pData as *mut u8,
                size_of::<BackdropConstants>(),
            );
            self.ctx.Unmap(&self.cbuf, 0);

            let vp = D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: swap_w as f32,
                Height: swap_h as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            self.ctx.RSSetViewports(Some(&[vp]));
            self.ctx.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
            self.ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.ctx.IASetInputLayout(None);
            self.ctx.VSSetShader(&self.vs, None);
            self.ctx.PSSetShader(&self.ps, None);
            self.ctx.PSSetConstantBuffers(0, Some(&[Some(self.cbuf.clone())]));
            self.ctx.PSSetShaderResources(0, Some(&[Some(srv.clone())]));
            self.ctx.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            self.ctx.Draw(3, 0);

            self.ctx.PSSetShaderResources(0, Some(&[None]));
            self.ctx.OMSetRenderTargets(None, None);
        }
        true
    }

    fn setup_duplication(&mut self, target_monitor: PixelRect) {
        self.release_duplication();
        let Ok(dxgi_dev) = self.device.cast::<IDXGIDevice>() else {
            return;
        };
        let Ok(adapter) = (unsafe { dxgi_dev.GetAdapter() }) else {
            return;
        };

        let mut idx = 0;
        while let Ok(output) = unsafe { adapter.EnumOutputs(idx) } {
            idx += 1;
            let Ok(desc) = (unsafe { output.GetDesc() }) else {
                continue;
            };
            let rc = desc.DesktopCoordinates;
            let out_rect = PixelRect::new(rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top);
            let cx = target_monitor.x + target_monitor.w / 2;
            let cy = target_monitor.y + target_monitor.h / 2;
            if !out_rect.contains(cx, cy) {
                continue;
            }
            if let Ok(output1) = output.cast::<IDXGIOutput1>() {
                if let Ok(dupl) = unsafe { output1.DuplicateOutput(&self.device) } {
                    self.duplication = Some(dupl);
                    self.dupl_output_rect = out_rect;
                    return;
                }
            }
        }
    }

    fn copy_crop_gpu(&mut self, src: &ID3D11Texture2D, crop: PixelRect) -> bool {
        if crop.w <= 0 || crop.h <= 0 {
            return false;
        }
        let mut src_desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { src.GetDesc(&mut src_desc) };

        let cw = crop.w as u32;
        let ch = crop.h as u32;
        let need_new = match &self.desktop_tex {
            Some(existing) => {
                let mut cur = D3D11_TEXTURE2D_DESC::default();
                unsafe { existing.GetDesc(&mut cur) };
                cur.Width != cw || cur.Height != ch || cur.Format != src_desc.Format
            }
            None => true,
        };

        if need_new {
            let tex_desc = D3D11_TEXTURE2D_DESC {
                Width: cw,
                Height: ch,
                MipLevels: 1,
                ArraySize: 1,
                Format: src_desc.Format,
                SampleDesc: src_desc.SampleDesc,
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut tex = None;
            if unsafe { self.device.CreateTexture2D(&tex_desc, None, Some(&mut tex)) }.is_err() {
                return false;
            }
            let tex = tex.unwrap();
            let mut srv = None;
            if unsafe { self.device.CreateShaderResourceView(&tex, None, Some(&mut srv)) }.is_err() {
                return false;
            }
            self.desktop_tex = Some(tex);
            self.desktop_srv = srv;
        }

        let rel_left = (crop.x - self.dupl_output_rect.x).max(0) as u32;
        let rel_top = (crop.y - self.dupl_output_rect.y).max(0) as u32;
        let rel_right = (rel_left + cw).min(src_desc.Width);
        let rel_bottom = (rel_top + ch).min(src_desc.Height);
        if rel_right <= rel_left || rel_bottom <= rel_top {
            return false;
        }

        let src_box = D3D11_BOX {
            left: rel_left,
            top: rel_top,
            front: 0,
            right: rel_right,
            bottom: rel_bottom,
            back: 1,
        };

        if let Some(ref dst) = self.desktop_tex {
            unsafe {
                self.ctx.CopySubresourceRegion(dst, 0, 0, 0, 0, src, 0, Some(&src_box));
            }
            self.crop_rect = PixelRect::new(
                self.dupl_output_rect.x + rel_left as i32,
                self.dupl_output_rect.y + rel_top as i32,
                (rel_right - rel_left) as i32,
                (rel_bottom - rel_top) as i32,
            );
            true
        } else {
            false
        }
    }
}

fn clamp_crop(win: PixelRect, mon: PixelRect, pad: i32) -> PixelRect {
    let x0 = (win.x - pad).max(mon.x);
    let y0 = (win.y - pad).max(mon.y);
    let x1 = (win.right() + pad).min(mon.right());
    let y1 = (win.bottom() + pad).min(mon.bottom());
    PixelRect::new(x0, y0, (x1 - x0).max(16), (y1 - y0).max(16))
}

fn rects_overlap(a: PixelRect, b: RECT) -> bool {
    a.x < b.right && a.right() > b.left && a.y < b.bottom && a.bottom() > b.top
}

fn compile_shader(entry: &str, target: &str) -> windows::core::Result<windows::Win32::Graphics::Direct3D::ID3DBlob> {
    let mut code = None;
    let mut err = None;
    let hr = unsafe {
        D3DCompile(
            SHADER_SRC.as_ptr() as *const _,
            SHADER_SRC.len(),
            None,
            None,
            None,
            PCSTR(entry.as_ptr()),
            PCSTR(target.as_ptr()),
            0,
            0,
            &mut code,
            Some(&mut err),
        )
    };
    if let Err(e) = hr {
        if let Some(err_blob) = err {
            let msg = unsafe {
                let slice = std::slice::from_raw_parts(
                    err_blob.GetBufferPointer() as *const u8,
                    err_blob.GetBufferSize(),
                );
                String::from_utf8_lossy(slice).into_owned()
            };
            eprintln!("HLSL compile error ({entry}): {msg}");
        }
        return Err(e);
    }
    Ok(code.unwrap())
}
