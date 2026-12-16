use island_core::geometry::PixelRect;
use island_core::settings::{can_list_hide_process, normalize_process_name};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetAncestor, GetClassNameW, GetForegroundWindow, GetWindowLongPtrW,
    GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible, PostMessageW,
    EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND,
    EVENT_SYSTEM_MOVESIZEEND, GA_ROOT, GWL_STYLE, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
    WS_CAPTION,
};

pub const WM_APP_CHECK_OCCLUDE: u32 = 0x8000 + 41;

static TARGET_HWND: AtomicIsize = AtomicIsize::new(0);
static OCCLUDE_PENDING: AtomicBool = AtomicBool::new(false);

pub fn clear_occlude_pending() {
    OCCLUDE_PENDING.store(false, Ordering::Release);
}

/// Zero-polling WinEventHook watcher for foreground / fullscreen / hide-process changes.
pub struct OcclusionWatcher {
    hooks: Vec<HWINEVENTHOOK>,
}

impl OcclusionWatcher {
    pub fn start(target_hwnd: HWND) -> Self {
        TARGET_HWND.store(target_hwnd.0 as isize, Ordering::SeqCst);
        let mut hooks = Vec::new();
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        for (min_ev, max_ev) in [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
            (EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
        ] {
            let h = unsafe { SetWinEventHook(min_ev, max_ev, None, Some(win_event_cb), 0, 0, flags) };
            if !h.is_invalid() {
                hooks.push(h);
            }
        }
        Self { hooks }
    }
}

impl Drop for OcclusionWatcher {
    fn drop(&mut self) {
        TARGET_HWND.store(0, Ordering::SeqCst);
        for h in self.hooks.drain(..) {
            unsafe {
                let _ = UnhookWinEvent(h);
            }
        }
    }
}

unsafe extern "system" fn win_event_cb(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if id_object != 0 || hwnd.0.is_null() {
        return;
    }
    // Avoid waking up on background/child window movement storms; only track foreground location changes.
    if event == EVENT_OBJECT_LOCATIONCHANGE && hwnd != GetForegroundWindow() {
        return;
    }
    if OCCLUDE_PENDING.swap(true, Ordering::AcqRel) {
        return;
    }
    let raw = TARGET_HWND.load(Ordering::Relaxed);
    if raw != 0 {
        let _ = PostMessageW(HWND(raw as *mut _), WM_APP_CHECK_OCCLUDE, WPARAM(0), LPARAM(0));
    } else {
        OCCLUDE_PENDING.store(false, Ordering::Release);
    }
}

#[derive(Debug, Clone, Default)]
pub struct OcclusionCheck {
    pub occluded: bool,
    pub foreign_process: Option<String>,
}

pub fn evaluate_occlusion(
    my_hwnd: HWND,
    monitor: PixelRect,
    hide_processes: &[String],
) -> OcclusionCheck {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() || fg == my_hwnd {
            return OcclusionCheck::default();
        }
        let root = GetAncestor(fg, GA_ROOT);
        let win = if root.0.is_null() { fg } else { root };
        if win == my_hwnd || !IsWindowVisible(win).as_bool() || IsIconic(win).as_bool() {
            return OcclusionCheck::default();
        }
        if is_cloaked(win) || is_desktop_shell(win) {
            return OcclusionCheck::default();
        }

        let mut rc = RECT::default();
        if GetWindowRect(win, &mut rc).is_err() {
            return OcclusionCheck::default();
        }
        let cx = (rc.left + rc.right) / 2;
        let cy = (rc.top + rc.bottom) / 2;
        if !monitor.contains(cx, cy) {
            return OcclusionCheck::default();
        }

        let proc_name = process_name_of(win);
        if let Some(ref p) = proc_name {
            if hide_processes.iter().any(|h| normalize_process_name(h) == *p) {
                return OcclusionCheck {
                    occluded: true,
                    foreign_process: Some(p.clone()),
                };
            }
        }

        // Fullscreen coverage check (exclusive or borderless fullscreen player).
        let covers_w = (rc.right - rc.left) >= monitor.w - 4;
        let covers_h = (rc.bottom - rc.top) >= monitor.h - 4;
        let style = GetWindowLongPtrW(win, GWL_STYLE) as u32;
        let has_caption = (style & WS_CAPTION.0) == WS_CAPTION.0;
        let covers_borderless = covers_w && ((rc.bottom - rc.top) >= monitor.h - 48) && !has_caption;
        let occluded = (covers_w && covers_h) || covers_borderless;

        OcclusionCheck {
            occluded,
            foreign_process: proc_name.filter(|p| can_list_hide_process(p)),
        }
    }
}

pub fn running_window_processes(exclude: &[String]) -> Vec<String> {
    let mut set = BTreeSet::<String>::new();
    let ptr = &mut set as *mut BTreeSet<String>;
    unsafe {
        let _ = EnumWindows(Some(enum_win_cb), LPARAM(ptr as isize));
    }
    let excluded: BTreeSet<String> = exclude.iter().map(|s| normalize_process_name(s)).collect();
    set.into_iter()
        .filter(|name| can_list_hide_process(name) && !excluded.contains(name))
        .take(18)
        .collect()
}

unsafe extern "system" fn enum_win_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if !IsWindowVisible(hwnd).as_bool() || is_cloaked(hwnd) || is_desktop_shell(hwnd) {
        return BOOL(1);
    }
    if let Some(name) = process_name_of(hwnd) {
        if can_list_hide_process(&name) {
            let set = &mut *(lparam.0 as *mut BTreeSet<String>);
            set.insert(name);
        }
    }
    BOOL(1)
}

unsafe fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0i32;
    DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED,
        &mut cloaked as *mut i32 as *mut _,
        std::mem::size_of::<i32>() as u32,
    )
    .is_ok()
        && cloaked != 0
}

unsafe fn is_desktop_shell(hwnd: HWND) -> bool {
    let mut buf = [0u16; 64];
    let len = GetClassNameW(hwnd, &mut buf) as usize;
    if len == 0 {
        return false;
    }
    let cls = String::from_utf16_lossy(&buf[..len]);
    matches!(
        cls.as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Windows.UI.Core.CoreWindow"
    )
}

unsafe fn process_name_of(hwnd: HWND) -> Option<String> {
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 {
        return None;
    }
    let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let mut buf = [0u16; 260];
    let mut len = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
    let _ = CloseHandle(handle);
    if !ok || len == 0 {
        return None;
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    Some(normalize_process_name(&path))
}
