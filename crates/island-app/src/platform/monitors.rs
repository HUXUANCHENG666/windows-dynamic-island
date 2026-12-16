use island_core::geometry::PixelRect;
use std::mem::size_of;
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowRect, IsWindowVisible};
use windows::core::w;

#[derive(Debug, Clone)]
pub struct MonitorDesc {
    pub device_name: String,
    pub label: String,
    pub bounds: PixelRect,
    pub work: PixelRect,
    pub dpi_x: u32,
    pub is_primary: bool,
}

impl MonitorDesc {
    pub fn dpi_scale(&self) -> f32 {
        (self.dpi_x as f32 / 96.0).clamp(0.75, 4.0)
    }
}

pub fn enumerate_monitors() -> Vec<MonitorDesc> {
    let mut list: Vec<MonitorDesc> = Vec::new();
    let ptr = &mut list as *mut Vec<MonitorDesc>;
    unsafe {
        let _ = EnumDisplayMonitors(HDC::default(), None, Some(enum_cb), LPARAM(ptr as isize));
    }

    let bars = query_taskbars();
    for m in &mut list {
        m.work = exclude_taskbars(m.bounds, m.work, &bars);
    }

    // Sort primary first, then left-to-right.
    list.sort_by(|a, b| {
        b.is_primary
            .cmp(&a.is_primary)
            .then_with(|| a.bounds.x.cmp(&b.bounds.x))
            .then_with(|| a.bounds.y.cmp(&b.bounds.y))
    });

    for (idx, m) in list.iter_mut().enumerate() {
        let prefix = if m.is_primary {
            "主显示器".to_string()
        } else {
            format!("显示器 {}", idx + 1)
        };
        m.label = format!("{prefix} · {}×{}", m.bounds.w, m.bounds.h);
    }
    list
}

unsafe extern "system" fn enum_cb(
    hmon: HMONITOR,
    _hdc: HDC,
    _rc: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let list = &mut *(lparam.0 as *mut Vec<MonitorDesc>);
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if !GetMonitorInfoW(hmon, &mut info as *mut MONITORINFOEXW as *mut _).as_bool() {
        return BOOL(1);
    }

    let mut dpi_x = 96u32;
    let mut dpi_y = 96u32;
    let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
    if dpi_x == 0 {
        dpi_x = 96;
    }

    let rc = info.monitorInfo.rcMonitor;
    let wk = info.monitorInfo.rcWork;
    let end = info.szDevice.iter().position(|&c| c == 0).unwrap_or(info.szDevice.len());
    let device_name = String::from_utf16_lossy(&info.szDevice[..end]);
    let is_primary = (info.monitorInfo.dwFlags & 1) != 0;

    list.push(MonitorDesc {
        device_name,
        label: String::new(),
        bounds: PixelRect::new(rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top),
        work: PixelRect::new(wk.left, wk.top, wk.right - wk.left, wk.bottom - wk.top),
        dpi_x,
        is_primary,
    });
    BOOL(1)
}

pub fn resolve_monitor<'a>(monitors: &'a [MonitorDesc], device_name: Option<&str>) -> Option<&'a MonitorDesc> {
    if let Some(name) = device_name.filter(|s| !s.trim().is_empty()) {
        if let Some(m) = monitors.iter().find(|m| m.device_name.eq_ignore_ascii_case(name)) {
            return Some(m);
        }
    }
    monitors.iter().find(|m| m.is_primary).or_else(|| monitors.first())
}

pub fn monitor_at<'a>(monitors: &'a [MonitorDesc], x: i32, y: i32) -> Option<&'a MonitorDesc> {
    monitors
        .iter()
        .find(|m| m.bounds.contains(x, y))
        .or_else(|| monitors.iter().find(|m| m.is_primary))
        .or_else(|| monitors.first())
}

fn query_taskbars() -> Vec<PixelRect> {
    let mut bars = Vec::new();
    for cls in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
        let mut cur = HWND::default();
        loop {
            let found = unsafe { FindWindowExW(HWND::default(), cur, cls, None) };
            let Ok(hwnd) = found else { break };
            if hwnd.0.is_null() {
                break;
            }
            cur = hwnd;
            unsafe {
                if IsWindowVisible(hwnd).as_bool() {
                    let mut rc = RECT::default();
                    if GetWindowRect(hwnd, &mut rc).is_ok() {
                        let w = rc.right - rc.left;
                        let h = rc.bottom - rc.top;
                        if w > 0 && h > 0 {
                            bars.push(PixelRect::new(rc.left, rc.top, w, h));
                        }
                    }
                }
            }
        }
    }
    bars
}

fn exclude_taskbars(mon: PixelRect, mut work: PixelRect, bars: &[PixelRect]) -> PixelRect {
    for bar in bars {
        let ix0 = mon.x.max(bar.x);
        let iy0 = mon.y.max(bar.y);
        let ix1 = mon.right().min(bar.right());
        let iy1 = mon.bottom().min(bar.bottom());
        if ix1 <= ix0 || iy1 <= iy0 {
            continue;
        }
        let iw = ix1 - ix0;
        let ih = iy1 - iy0;
        if iw > ih {
            if iy0 <= mon.y + 4 {
                let top = iy1.max(work.y);
                let bottom = work.bottom();
                work = PixelRect::new(work.x, top, work.w, (bottom - top).max(120));
            } else if iy1 >= mon.bottom() - 4 {
                let bottom = iy0.min(work.bottom());
                work = PixelRect::new(work.x, work.y, work.w, (bottom - work.y).max(120));
            }
        } else if ix0 <= mon.x + 4 {
            let left = ix1.max(work.x);
            let right = work.right();
            work = PixelRect::new(left, work.y, (right - left).max(160), work.h);
        } else if ix1 >= mon.right() - 4 {
            let right = ix0.min(work.right());
            work = PixelRect::new(work.x, work.y, (right - work.x).max(160), work.h);
        }
    }
    work
}
