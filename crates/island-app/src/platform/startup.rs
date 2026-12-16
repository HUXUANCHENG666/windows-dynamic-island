use island_core::settings::AppSettings;
use std::path::PathBuf;
use windows::core::{w, HSTRING};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
};

pub fn app_data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("DynamicIsland")
}

pub fn settings_path() -> PathBuf {
    app_data_dir().join("settings.json")
}

pub fn load_settings() -> AppSettings {
    let path = settings_path();
    match std::fs::read_to_string(&path) {
        Ok(text) => AppSettings::from_json(&text),
        Err(_) => {
            let mut s = AppSettings::default();
            s.sanitize();
            s
        }
    }
}

pub fn save_settings(settings: &AppSettings) {
    let dir = app_data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("settings.json");
    let tmp = dir.join("settings.json.tmp");
    if std::fs::write(&tmp, settings.to_json()).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

pub fn is_startup_enabled() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        let sub = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub, 0, KEY_READ, &mut hkey).is_err() {
            return false;
        }
        let exists = RegQueryValueExW(hkey, w!("DynamicIsland"), None, None, None, None).is_ok();
        let _ = RegCloseKey(hkey);
        exists
    }
}

pub fn set_startup_enabled(enabled: bool) {
    unsafe {
        let mut hkey = HKEY::default();
        let sub = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub, 0, KEY_WRITE, &mut hkey).is_err() {
            return;
        }
        if enabled {
            if let Ok(exe) = std::env::current_exe() {
                let cmd = format!("\"{}\" --delayed-start", exe.display());
                let wide: Vec<u16> = HSTRING::from(cmd).as_wide().iter().copied().chain(Some(0)).collect();
                let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
                let _ = RegSetValueExW(hkey, w!("DynamicIsland"), 0, REG_SZ, Some(bytes));
            }
        } else {
            let _ = RegDeleteValueW(hkey, w!("DynamicIsland"));
        }
        let _ = RegCloseKey(hkey);
    }
}
