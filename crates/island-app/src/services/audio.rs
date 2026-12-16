use std::sync::mpsc::Sender;
use windows::core::{implement, Result};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
    IAudioMeterInformation,
};
use windows::Win32::Media::Audio::{
    eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator, AUDIO_VOLUME_NOTIFICATION_DATA,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WM_APP_VOLUME_CHANGED: u32 = 0x8000 + 42;

#[derive(Debug, Clone, Copy)]
pub struct VolumeReading {
    pub percent: u8,
    pub muted: bool,
}

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeCallback {
    hwnd: HWND,
    tx: Sender<VolumeReading>,
}

impl IAudioEndpointVolumeCallback_Impl for VolumeCallback_Impl {
    fn OnNotify(&self, pnotify: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        if pnotify.is_null() {
            return Ok(());
        }
        let data = unsafe { &*pnotify };
        let reading = VolumeReading {
            percent: (data.fMasterVolume.clamp(0.0, 1.0) * 100.0).round() as u8,
            muted: data.bMuted.as_bool(),
        };
        let _ = self.tx.send(reading);
        unsafe {
            let _ = PostMessageW(self.hwnd, WM_APP_VOLUME_CHANGED, WPARAM(0), LPARAM(0));
        }
        Ok(())
    }
}

/// Event-driven CoreAudio volume controller & on-demand peak meter (zero polling).
pub struct AudioService {
    endpoint: Option<IAudioEndpointVolume>,
    meter: Option<IAudioMeterInformation>,
    callback: Option<IAudioEndpointVolumeCallback>,
}

impl AudioService {
    pub fn start(hwnd: HWND, tx: Sender<VolumeReading>) -> Self {
        let mut svc = Self {
            endpoint: None,
            meter: None,
            callback: None,
        };
        unsafe {
            if let Ok(enumerator) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) {
                if let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) {
                    if let Ok(ep) = device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                        let cb: IAudioEndpointVolumeCallback = VolumeCallback { hwnd, tx }.into();
                        if ep.RegisterControlChangeNotify(&cb).is_ok() {
                            svc.callback = Some(cb);
                        }
                        svc.endpoint = Some(ep);
                    }
                    if let Ok(meter) = device.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None) {
                        svc.meter = Some(meter);
                    }
                }
            }
        }
        svc
    }

    pub fn step_volume(&self, steps: i32) {
        let Some(ref ep) = self.endpoint else { return };
        unsafe {
            if let Ok(cur) = ep.GetMasterVolumeLevelScalar() {
                let next = (cur + steps as f32 * 0.04).clamp(0.0, 1.0);
                let _ = ep.SetMasterVolumeLevelScalar(next, std::ptr::null());
                if steps > 0 {
                    let _ = ep.SetMute(false, std::ptr::null());
                }
            }
        }
    }

    pub fn read_peak(&self) -> f32 {
        let Some(ref meter) = self.meter else { return 0.55 };
        unsafe { meter.GetPeakValue().unwrap_or(0.55).clamp(0.0, 1.0) }
    }
}

impl Drop for AudioService {
    fn drop(&mut self) {
        if let (Some(ep), Some(cb)) = (&self.endpoint, &self.callback) {
            unsafe {
                let _ = ep.UnregisterControlChangeNotify(cb);
            }
        }
    }
}
