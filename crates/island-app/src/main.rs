#![windows_subsystem = "windows"]

mod app_state;
mod platform;
mod render;
mod services;

use crate::app_state::AppState;
use crate::platform::window::{
    clear_state, create_host_window, destroy_host_window, drain_deferred, set_state, with_state,
    COPYDATA_CLI_TAG, HOST_CLASS_NAME,
};
use std::time::Duration;
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::Threading::{CreateMutexW, INFINITE};
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, FindWindowW, MsgWaitForMultipleObjectsEx, PeekMessageW, SendMessageW,
    TranslateMessage, MSG, MWMO_INPUTAVAILABLE, PM_REMOVE, QS_ALLINPUT, WM_COPYDATA, WM_QUIT,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cli_payload = parse_cli_payload(&args);

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    // Single-instance guard + CLI forwarding to running island.
    let mutex = unsafe { CreateMutexW(None, false, w!("Local\\DynamicIsland_SingleInstance")) };
    let already_running = unsafe { GetLastError() == ERROR_ALREADY_EXISTS };
    if already_running {
        let payload = cli_payload.unwrap_or_else(|| "activate".to_string());
        forward_to_running_instance(&payload);
        if let Ok(h) = mutex {
            unsafe {
                let _ = CloseHandle(h);
            }
        }
        return;
    }

    if args.iter().any(|a| a.eq_ignore_ascii_case("--delayed-start")) {
        std::thread::sleep(Duration::from_secs(4));
    }

    unsafe {
        let _ = OleInitialize(None);
    }

    let hwnd = match create_host_window() {
        Ok(h) => h,
        Err(_) => {
            cleanup_resources(mutex.ok());
            return;
        }
    };

    match AppState::new(hwnd) {
        Ok(mut state) => {
            if let Some(payload) = cli_payload {
                state.handle_cli_payload(&payload);
            }
            set_state(state);
        }
        Err(_) => {
            destroy_host_window(hwnd);
            cleanup_resources(mutex.ok());
            return;
        }
    }

    // Event-driven zero-idle-CPU message & render loop.
    let mut msg = MSG::default();
    'main_loop: loop {
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    break 'main_loop;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        drain_deferred();

        let mut should_exit = false;
        let mut wake_ms = None;
        with_state(|state| {
            state.tick_and_render();
            should_exit = state.should_exit;
            wake_ms = state.next_wake_ms();
        });
        drain_deferred();

        if should_exit {
            break;
        }

        let timeout = wake_ms.unwrap_or(INFINITE);
        unsafe {
            let _ = MsgWaitForMultipleObjectsEx(None, timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }

    clear_state();
    destroy_host_window(hwnd);
    cleanup_resources(mutex.ok());
}

fn cleanup_resources(mutex: Option<HANDLE>) {
    unsafe {
        OleUninitialize();
        if let Some(h) = mutex {
            let _ = CloseHandle(h);
        }
    }
}

fn parse_cli_payload(args: &[String]) -> Option<String> {
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a.eq_ignore_ascii_case("--toast") {
            let title = args.get(i + 1).map(|s| s.as_str()).unwrap_or("灵动岛");
            let body = args.get(i + 2).map(|s| s.as_str()).unwrap_or("");
            return Some(format!("toast\u{1f}{title}\u{1f}{body}"));
        }
        if a.eq_ignore_ascii_case("--timer") {
            let arg = args.get(i + 1).map(|s| s.as_str()).unwrap_or("stopwatch");
            if arg.eq_ignore_ascii_case("stopwatch") {
                return Some("timer_stopwatch".to_string());
            }
            if let Ok(mins) = arg.parse::<f64>() {
                return Some(format!("timer_countdown\u{1f}{mins}"));
            }
        }
        i += 1;
    }
    None
}

fn forward_to_running_instance(payload: &str) {
    unsafe {
        if let Ok(target) = FindWindowW(HOST_CLASS_NAME, None) {
            if !target.0.is_null() {
                let cds = COPYDATASTRUCT {
                    dwData: COPYDATA_CLI_TAG,
                    cbData: payload.len() as u32,
                    lpData: payload.as_ptr() as *mut _,
                };
                let _ = SendMessageW(
                    target,
                    WM_COPYDATA,
                    WPARAM(0),
                    LPARAM(&cds as *const COPYDATASTRUCT as isize),
                );
            }
        }
    }
}
