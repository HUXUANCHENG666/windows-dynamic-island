use crate::app_state::AppState;
use crate::platform::drop_target::WM_APP_DROP_EVENT;
use crate::platform::occlusion::WM_APP_CHECK_OCCLUDE;
use crate::services::audio::WM_APP_VOLUME_CHANGED;
use crate::services::camera_svc::WM_APP_CAMERA_FRAME;
use crate::services::live_translate_svc::WM_APP_LIVE_TRANSLATE_EVENT;
use crate::services::media::WM_APP_MEDIA_CHANGED;
use crate::services::notifications::WM_APP_NOTIFICATION;
use crate::services::translate_svc::WM_APP_TRANSLATE_EVENT;
use island_core::geometry::{hit_pill, RectF};
use island_core::layout::IslandMetrics;
use std::cell::{Cell, RefCell};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::ValidateRect;
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, RemoveClipboardFormatListener, COPYDATASTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetMessageExtraInfo, LoadCursorW,
    PostQuitMessage, RegisterClassExW, CS_DBLCLKS, HTCLIENT, HTTRANSPARENT, IDC_ARROW,
    WM_CAPTURECHANGED, WM_CHAR, WM_CLIPBOARDUPDATE, WM_COPYDATA, WM_DESTROY, WM_DISPLAYCHANGE,
    WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST, WM_PAINT, WM_POWERBROADCAST, WM_RBUTTONUP,
    WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};

const WM_MOUSELEAVE: u32 = 0x02A3;
pub const HOST_CLASS_NAME: PCWSTR = w!("DynamicIslandHostV3");
pub const COPYDATA_CLI_TAG: usize = 0x4449_5633; // "DIV3"

#[derive(Clone, Copy, Default)]
pub struct HitTestCache {
    pub pill: RectF,
    pub radius: f32,
    pub win_x: i32,
    pub win_y: i32,
    pub dpi_scale: f32,
    pub show_as_dot: bool,
}

enum DeferredMsg {
    CaptureChanged,
    DisplayOrDpi,
    PowerBroadcast,
    ClipboardUpdate,
    CliPayload(String),
    CheckOcclude,
    VolumeChanged,
    MediaChanged,
    DropEvent,
    Notification,
    TranslateEvent,
    LiveTranslateEvent,
    CameraFrame,
}

thread_local! {
    static APP_STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
    static HIT_CACHE: Cell<HitTestCache> = Cell::new(HitTestCache::default());
    static DEFERRED: RefCell<Vec<DeferredMsg>> = const { RefCell::new(Vec::new()) };
}

pub fn update_hit_cache(cache: HitTestCache) {
    HIT_CACHE.with(|c| c.set(cache));
}

pub fn with_state<R>(f: impl FnOnce(&mut AppState) -> R) -> Option<R> {
    APP_STATE.with(|cell| {
        if let Ok(mut borrow) = cell.try_borrow_mut() {
            borrow.as_mut().map(f)
        } else {
            None
        }
    })
}

pub fn drain_deferred() {
    let pending: Vec<DeferredMsg> = DEFERRED.with(|q| std::mem::take(&mut *q.borrow_mut()));
    if pending.is_empty() {
        return;
    }
    with_state(|s| {
        for msg in pending {
            match msg {
                DeferredMsg::CaptureChanged => s.on_capture_changed(),
                DeferredMsg::DisplayOrDpi => s.on_display_or_dpi_change(),
                DeferredMsg::PowerBroadcast => s.on_power_broadcast(),
                DeferredMsg::ClipboardUpdate => s.on_clipboard_update(),
                DeferredMsg::CliPayload(p) => s.handle_cli_payload(&p),
                DeferredMsg::CheckOcclude => s.recheck_occlusion(),
                DeferredMsg::VolumeChanged => s.on_volume_event(),
                DeferredMsg::MediaChanged => s.on_media_event(),
                DeferredMsg::DropEvent => s.on_drop_event(),
                DeferredMsg::Notification => s.on_notification_event(),
                DeferredMsg::TranslateEvent => s.on_translate_event(),
                DeferredMsg::LiveTranslateEvent => s.on_live_translate_event(),
                DeferredMsg::CameraFrame => s.on_camera_event(),
            }
        }
    });
}

fn dispatch_or_defer(immediate: impl FnOnce(&mut AppState), fallback: impl FnOnce() -> DeferredMsg) {
    let handled = APP_STATE.with(|cell| {
        if let Ok(mut borrow) = cell.try_borrow_mut() {
            if let Some(state) = borrow.as_mut() {
                immediate(state);
            }
            true
        } else {
            false
        }
    });
    if !handled {
        DEFERRED.with(|q| q.borrow_mut().push(fallback()));
    }
}

pub fn set_state(state: AppState) {
    APP_STATE.with(|cell| {
        *cell.borrow_mut() = Some(state);
    });
}

pub fn clear_state() {
    APP_STATE.with(|cell| {
        *cell.borrow_mut() = None;
    });
}

pub fn create_host_window() -> windows::core::Result<HWND> {
    let hinstance = unsafe { GetModuleHandleW(None)? };
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() };
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_DBLCLKS,
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance.into(),
        hCursor: cursor,
        lpszClassName: HOST_CLASS_NAME,
        ..Default::default()
    };
    unsafe {
        let _ = RegisterClassExW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            HOST_CLASS_NAME,
            w!("Dynamic Island"),
            WS_POPUP,
            0,
            0,
            600,
            420,
            None,
            None,
            hinstance,
            None,
        )?;
        let _ = AddClipboardFormatListener(hwnd);
        Ok(hwnd)
    }
}

pub fn destroy_host_window(hwnd: HWND) {
    unsafe {
        let _ = RemoveClipboardFormatListener(hwnd);
        let _ = DestroyWindow(hwnd);
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let _ = ValidateRect(hwnd, None);
            return LRESULT(0);
        }
        WM_NCHITTEST => {
            let sx = loword_i16(lparam.0) as i32;
            let sy = hiword_i16(lparam.0) as i32;
            let cache = HIT_CACHE.with(|c| c.get());
            let scale = cache.dpi_scale.max(0.5);
            let dx = (sx - cache.win_x) as f32 / scale;
            let dy = (sy - cache.win_y) as f32 / scale;
            let slop = if cache.show_as_dot { 18.0 } else { IslandMetrics::HIT_SLOP };
            let hit = cache.pill.w > 0.0 && hit_pill(dx, dy, cache.pill, cache.radius, slop);
            return LRESULT(if hit { HTCLIENT as isize } else { HTTRANSPARENT as isize });
        }
        WM_MOUSEMOVE => {
            let x = loword_i16(lparam.0) as i32;
            let y = hiword_i16(lparam.0) as i32;
            let extra = GetMessageExtraInfo().0 as usize;
            with_state(|s| s.on_mouse_move(x, y, extra));
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with_state(|s| s.on_mouse_leave());
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let x = loword_i16(lparam.0) as i32;
            let y = hiword_i16(lparam.0) as i32;
            let extra = GetMessageExtraInfo().0 as usize;
            with_state(|s| s.on_lbutton_down(x, y, extra));
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let x = loword_i16(lparam.0) as i32;
            let y = hiword_i16(lparam.0) as i32;
            let extra = GetMessageExtraInfo().0 as usize;
            with_state(|s| s.on_lbutton_up(x, y, extra));
            return LRESULT(0);
        }
        WM_LBUTTONDBLCLK => {
            let x = loword_i16(lparam.0) as i32;
            let y = hiword_i16(lparam.0) as i32;
            with_state(|s| s.on_lbutton_dblclk(x, y));
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            with_state(|s| s.on_rbutton_up());
            return LRESULT(0);
        }
        WM_CAPTURECHANGED => {
            dispatch_or_defer(|s| s.on_capture_changed(), || DeferredMsg::CaptureChanged);
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = hiword_i16(wparam.0 as isize);
            with_state(|s| s.on_mouse_wheel(delta));
            return LRESULT(0);
        }
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wparam.0 as u32) {
                with_state(|s| s.on_char_input(ch));
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            with_state(|s| s.on_key_down(wparam.0 as u16));
            return LRESULT(0);
        }
        WM_CLIPBOARDUPDATE => {
            dispatch_or_defer(|s| s.on_clipboard_update(), || DeferredMsg::ClipboardUpdate);
            return LRESULT(0);
        }
        WM_POWERBROADCAST => {
            dispatch_or_defer(|s| s.on_power_broadcast(), || DeferredMsg::PowerBroadcast);
            return LRESULT(1);
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            dispatch_or_defer(|s| s.on_display_or_dpi_change(), || DeferredMsg::DisplayOrDpi);
            return LRESULT(0);
        }
        WM_COPYDATA => {
            let cds = lparam.0 as *const COPYDATASTRUCT;
            if !cds.is_null() {
                let data = &*cds;
                if data.dwData == COPYDATA_CLI_TAG && !data.lpData.is_null() && data.cbData > 0 {
                    let bytes = std::slice::from_raw_parts(data.lpData as *const u8, data.cbData as usize);
                    if let Ok(text) = std::str::from_utf8(bytes) {
                        let owned = text.to_string();
                        dispatch_or_defer(
                            |s| s.handle_cli_payload(&owned),
                            || DeferredMsg::CliPayload(owned.clone()),
                        );
                    }
                }
            }
            return LRESULT(1);
        }
        WM_APP_CHECK_OCCLUDE => {
            dispatch_or_defer(|s| s.recheck_occlusion(), || DeferredMsg::CheckOcclude);
            return LRESULT(0);
        }
        WM_APP_VOLUME_CHANGED => {
            dispatch_or_defer(|s| s.on_volume_event(), || DeferredMsg::VolumeChanged);
            return LRESULT(0);
        }
        WM_APP_MEDIA_CHANGED => {
            dispatch_or_defer(|s| s.on_media_event(), || DeferredMsg::MediaChanged);
            return LRESULT(0);
        }
        WM_APP_DROP_EVENT => {
            dispatch_or_defer(|s| s.on_drop_event(), || DeferredMsg::DropEvent);
            return LRESULT(0);
        }
        WM_APP_NOTIFICATION => {
            dispatch_or_defer(|s| s.on_notification_event(), || DeferredMsg::Notification);
            return LRESULT(0);
        }
        WM_APP_TRANSLATE_EVENT => {
            dispatch_or_defer(|s| s.on_translate_event(), || DeferredMsg::TranslateEvent);
            return LRESULT(0);
        }
        WM_APP_LIVE_TRANSLATE_EVENT => {
            dispatch_or_defer(|s| s.on_live_translate_event(), || DeferredMsg::LiveTranslateEvent);
            return LRESULT(0);
        }
        WM_APP_CAMERA_FRAME => {
            dispatch_or_defer(|s| s.on_camera_event(), || DeferredMsg::CameraFrame);
            return LRESULT(0);
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn loword_i16(v: isize) -> i16 {
    (v as u32 & 0xFFFF) as i16
}

fn hiword_i16(v: isize) -> i16 {
    ((v as u32 >> 16) & 0xFFFF) as i16
}
