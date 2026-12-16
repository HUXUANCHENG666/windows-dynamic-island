use std::collections::HashSet;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus,
};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WM_APP_NOTIFICATION: u32 = 0x8000 + 45;

#[derive(Debug, Clone)]
pub struct IncomingNotification {
    pub app: String,
    pub title: String,
    pub body: String,
}

#[derive(Default)]
struct NotifyControl {
    enabled: bool,
    dirty: bool,
    stop: bool,
}

/// Pure event-driven opt-in Windows Notification Center reader.
/// Parks indefinitely on a Condvar when disabled OR when enabled with no new notifications
/// (0 polling, 0 wakeups/sec, 0.0% idle CPU!).
pub struct NotificationService {
    ctrl: Arc<(Mutex<NotifyControl>, Condvar)>,
    pub rx: Receiver<IncomingNotification>,
}

impl NotificationService {
    pub fn start(hwnd: HWND, initially_enabled: bool) -> Self {
        let ctrl = Arc::new((
            Mutex::new(NotifyControl {
                enabled: initially_enabled,
                dirty: initially_enabled,
                stop: false,
            }),
            Condvar::new(),
        ));
        let (tx, rx) = mpsc::channel();
        let shared = ctrl.clone();
        let hwnd_raw = hwnd.0 as isize;

        std::thread::Builder::new()
            .name("island-notify".into())
            .spawn(move || {
                unsafe {
                    let _ = RoInitialize(RO_INIT_MULTITHREADED);
                }
                run_loop(HWND(hwnd_raw as *mut _), shared, tx);
                unsafe {
                    RoUninitialize();
                }
            })
            .ok();

        Self { ctrl, rx }
    }

    pub fn set_enabled(&self, on: bool) {
        let (lock, cv) = &*self.ctrl;
        if let Ok(mut guard) = lock.lock() {
            if guard.enabled != on {
                guard.enabled = on;
                guard.dirty = on;
                cv.notify_all();
            }
        }
    }
}

impl Drop for NotificationService {
    fn drop(&mut self) {
        let (lock, cv) = &*self.ctrl;
        if let Ok(mut guard) = lock.lock() {
            guard.stop = true;
            cv.notify_all();
        }
    }
}

fn run_loop(
    hwnd: HWND,
    ctrl: Arc<(Mutex<NotifyControl>, Condvar)>,
    tx: Sender<IncomingNotification>,
) {
    let mut seen = HashSet::<u32>::new();
    let mut baseline_loaded = false;
    let mut active_listener: Option<(UserNotificationListener, Option<windows::Foundation::EventRegistrationToken>)> = None;
    let (lock, cv) = &*ctrl;

    loop {
        // Wait indefinitely until enabled + dirty (or stop).
        {
            let Ok(mut guard) = lock.lock() else { return };
            while !guard.stop && (!guard.enabled || !guard.dirty) {
                if !guard.enabled {
                    if let Some((listener, token)) = active_listener.take() {
                        if let Some(t) = token {
                            let _ = listener.RemoveNotificationChanged(t);
                        }
                    }
                    baseline_loaded = false;
                    seen.clear();
                }
                guard = match cv.wait(guard) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
            if guard.stop {
                if let Some((listener, token)) = active_listener.take() {
                    if let Some(t) = token {
                        let _ = listener.RemoveNotificationChanged(t);
                    }
                }
                return;
            }
            guard.dirty = false;
        }

        // Request access & attach WinRT NotificationChanged event ONCE when enabled.
        if active_listener.is_none() {
            if let Ok(listener) = UserNotificationListener::Current() {
                let status = listener
                    .RequestAccessAsync()
                    .ok()
                    .and_then(|op| op.get().ok())
                    .unwrap_or(UserNotificationListenerAccessStatus::Unspecified);
                if status == UserNotificationListenerAccessStatus::Allowed {
                    let wake_ctrl = ctrl.clone();
                    let token = listener
                        .NotificationChanged(&TypedEventHandler::new(move |_, _| {
                            let (lk, cvar) = &*wake_ctrl;
                            if let Ok(mut g) = lk.lock() {
                                g.dirty = true;
                                cvar.notify_all();
                            }
                            Ok(())
                        }))
                        .ok();
                    active_listener = Some((listener, token));
                }
            }
        }

        if let Some((ref listener, _)) = active_listener {
            if let Ok(op) = listener.GetNotificationsAsync(NotificationKinds::Toast) {
                if let Ok(list) = op.get() {
                    let n = list.Size().unwrap_or(0);
                    for i in 0..n {
                        let Ok(item) = list.GetAt(i) else { continue };
                        let id = item.Id().unwrap_or(0);
                        if !seen.insert(id) || !baseline_loaded {
                            continue;
                        }
                        let app = item
                            .AppInfo()
                            .and_then(|a| a.DisplayInfo())
                            .and_then(|d| d.DisplayName())
                            .map(|s| s.to_string_lossy())
                            .unwrap_or_else(|_| "通知".into());
                        let (title, body) = extract_toast_text(&item);
                        if !title.is_empty() || !body.is_empty() {
                            let _ = tx.send(IncomingNotification { app, title, body });
                            unsafe {
                                let _ = PostMessageW(hwnd, WM_APP_NOTIFICATION, WPARAM(0), LPARAM(0));
                            }
                        }
                    }
                    baseline_loaded = true;
                }
            }
        }
    }
}

fn extract_toast_text(item: &windows::UI::Notifications::UserNotification) -> (String, String) {
    let Ok(notif) = item.Notification() else { return (String::new(), String::new()) };
    let Ok(visual) = notif.Visual() else { return (String::new(), String::new()) };
    let Ok(generic) = KnownNotificationBindings::ToastGeneric() else { return (String::new(), String::new()) };
    let Ok(binding) = visual.GetBinding(&generic) else { return (String::new(), String::new()) };
    let Ok(texts) = binding.GetTextElements() else { return (String::new(), String::new()) };
    let count = texts.Size().unwrap_or(0);
    let mut title = String::new();
    let mut body = String::new();
    for i in 0..count {
        let Ok(el) = texts.GetAt(i) else { continue };
        let t = el.Text().map(|h| h.to_string_lossy()).unwrap_or_default();
        let trimmed = t.trim();
        if trimmed.is_empty() {
            continue;
        }
        if title.is_empty() {
            title = trimmed.to_string();
        } else if body.is_empty() {
            body = trimmed.to_string();
        }
    }
    (title, body)
}
