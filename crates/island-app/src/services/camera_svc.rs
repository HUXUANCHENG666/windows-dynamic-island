use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Media::MediaFoundation::{
    IMFActivate, IMFAttributes, IMFMediaSource, IMFSourceReader, MFCreateAttributes,
    MFCreateMediaType, MFCreateSourceReaderFromMediaSource, MFEnumDeviceSources, MFShutdown,
    MFStartup, MFMediaType_Video, MFVideoFormat_RGB32, MFSTARTUP_NOSOCKET,
    MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, MF_MT_DEFAULT_STRIDE,
    MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READERF_ENDOFSTREAM, MF_VERSION,
};
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WM_APP_CAMERA_FRAME: u32 = 0x8000 + 48;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraDeviceInfo {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub enum CameraEvent {
    Devices {
        devices: Vec<CameraDeviceInfo>,
        active_index: usize,
    },
    Frame {
        width: u32,
        height: u32,
        bgra: Vec<u8>,
    },
    Error(String),
}

/// Strictly on-demand native Media Foundation webcam PiP service.
/// - Zero RAM, zero threads, zero hardware access when closed.
/// - Immediately shuts down `IMFMediaSource` & releases webcam hardware on stop / stealth / fullscreen / exit.
pub struct CameraService {
    hwnd: HWND,
    tx: Sender<CameraEvent>,
    pub rx: Receiver<CameraEvent>,
    stop_flag: Option<Arc<AtomicBool>>,
    mirror_flag: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
    running: bool,
}

impl CameraService {
    pub fn new(hwnd: HWND) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            hwnd,
            tx,
            rx,
            stop_flag: None,
            mirror_flag: Arc::new(AtomicBool::new(true)),
            worker: None,
            running: false,
        }
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn is_mirrored(&self) -> bool {
        self.mirror_flag.load(Ordering::Relaxed)
    }

    pub fn toggle_mirror(&self) -> bool {
        let next = !self.mirror_flag.load(Ordering::Relaxed);
        self.mirror_flag.store(next, Ordering::Relaxed);
        next
    }

    pub fn start(&mut self, frame_interval_ms: u32, device_id: Option<String>, prefer_hd: bool) {
        self.stop();
        let stop = Arc::new(AtomicBool::new(false));
        self.stop_flag = Some(stop.clone());
        self.running = true;

        let mirror = self.mirror_flag.clone();
        let tx = self.tx.clone();
        let hwnd_raw = self.hwnd.0 as isize;
        let interval = Duration::from_millis(frame_interval_ms.clamp(33, 120) as u64);

        self.worker = std::thread::Builder::new()
            .name("island-camera".into())
            .spawn(move || {
                if let Err(err) = run_camera_loop(
                    HWND(hwnd_raw as *mut _),
                    stop.clone(),
                    mirror,
                    interval,
                    device_id.as_deref(),
                    prefer_hd,
                    &tx,
                ) {
                    if !stop.load(Ordering::Relaxed) {
                        let _ = tx.send(CameraEvent::Error(err));
                        unsafe {
                            let _ = PostMessageW(HWND(hwnd_raw as *mut _), WM_APP_CAMERA_FRAME, WPARAM(0), LPARAM(0));
                        }
                    }
                }
            })
            .ok();
    }

    pub fn stop(&mut self) {
        self.running = false;
        if let Some(s) = self.stop_flag.take() {
            s.store(true, Ordering::SeqCst);
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for CameraService {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_camera_loop(
    hwnd: HWND,
    stop: Arc<AtomicBool>,
    mirror: Arc<AtomicBool>,
    min_interval: Duration,
    preferred_id: Option<&str>,
    prefer_hd: bool,
    tx: &Sender<CameraEvent>,
) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).map_err(|_| "无法初始化 Media Foundation 摄像头子系统".to_string())?;
    }
    let res = run_camera_inner(hwnd, &stop, &mirror, min_interval, preferred_id, prefer_hd, tx);
    unsafe {
        let _ = MFShutdown();
        CoUninitialize();
    }
    res
}

unsafe fn read_mf_string(activate: &IMFActivate, key: &windows::core::GUID) -> Option<String> {
    let len = activate.GetStringLength(key).ok()? as usize;
    if len == 0 {
        return None;
    }
    let mut buf = vec![0u16; len + 1];
    let mut written = 0u32;
    activate.GetString(key, &mut buf, Some(&mut written)).ok()?;
    let end = (written as usize).min(buf.len());
    let s = String::from_utf16_lossy(&buf[..end]).trim_end_matches('\0').trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

fn run_camera_inner(
    hwnd: HWND,
    stop: &AtomicBool,
    mirror: &AtomicBool,
    min_interval: Duration,
    preferred_id: Option<&str>,
    prefer_hd: bool,
    tx: &Sender<CameraEvent>,
) -> Result<(), String> {
    unsafe {
        let mut attrs: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attrs, 1).map_err(|_| "无法创建摄像头枚举属性".to_string())?;
        let attrs = attrs.unwrap();
        attrs
            .SetGUID(
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
            )
            .map_err(|_| "设置视频采集设备类型失败".to_string())?;

        let mut devices_ptr: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut count = 0u32;
        MFEnumDeviceSources(&attrs, &mut devices_ptr, &mut count)
            .map_err(|_| "无法枚举系统摄像头".to_string())?;
        if count == 0 || devices_ptr.is_null() {
            if !devices_ptr.is_null() {
                CoTaskMemFree(Some(devices_ptr as *const _));
            }
            let _ = tx.send(CameraEvent::Devices {
                devices: Vec::new(),
                active_index: 0,
            });
            let _ = PostMessageW(hwnd, WM_APP_CAMERA_FRAME, WPARAM(0), LPARAM(0));
            return Err("没有找到可用摄像头".into());
        }

        let devices_slice = std::slice::from_raw_parts_mut(devices_ptr, count as usize);
        let mut infos = Vec::with_capacity(count as usize);
        let mut activates: Vec<Option<IMFActivate>> = Vec::with_capacity(count as usize);
        for (i, slot) in devices_slice.iter_mut().enumerate() {
            if let Some(act) = slot.take() {
                let name = read_mf_string(&act, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)
                    .unwrap_or_else(|| format!("摄像头 {}", i + 1));
                let id = read_mf_string(&act, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK)
                    .unwrap_or_else(|| format!("cam-{i}"));
                infos.push(CameraDeviceInfo { id, name });
                activates.push(Some(act));
            }
        }
        CoTaskMemFree(Some(devices_ptr as *const _));

        if infos.is_empty() {
            return Err("没有找到可用摄像头".into());
        }

        let active_index = preferred_id
            .and_then(|pref| infos.iter().position(|d| d.id.eq_ignore_ascii_case(pref)))
            .unwrap_or(0);

        let _ = tx.send(CameraEvent::Devices {
            devices: infos.clone(),
            active_index,
        });
        let _ = PostMessageW(hwnd, WM_APP_CAMERA_FRAME, WPARAM(0), LPARAM(0));

        let Some(activate) = activates[active_index].take() else {
            return Err("没有找到可用摄像头".into());
        };
        drop(activates);

        let cam_name = infos[active_index].name.clone();
        let source: IMFMediaSource = activate
            .ActivateObject()
            .map_err(|_| format!("无法打开「{cam_name}」（可能被占用或缺少权限）"))?;

        let mut r_attrs: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut r_attrs, 1).map_err(|_| "创建摄像头读取器属性失败".to_string())?;
        let r_attrs = r_attrs.unwrap();
        let _ = r_attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);

        let reader: IMFSourceReader = MFCreateSourceReaderFromMediaSource(&source, &r_attrs)
            .map_err(|_| format!("无法创建「{cam_name}」视频流读取器"))?;

        let stream_idx = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

        // Pick a crisp yet low-power resolution: <= 640x480 on Eco, up to 1280x720 when larger / non-Eco.
        let (max_w, max_h, target_px) = if prefer_hd {
            (1280u32, 720u32, 960 * 540)
        } else {
            (640u32, 480u32, 640 * 360)
        };
        let mut best_score = u64::MAX;
        let mut best_mt = None;
        let mut idx = 0u32;
        while let Ok(mt) = reader.GetNativeMediaType(stream_idx, idx) {
            idx += 1;
            if let Ok(packed) = mt.GetUINT64(&MF_MT_FRAME_SIZE) {
                let w = (packed >> 32) as u32;
                let h = (packed & 0xFFFF_FFFF) as u32;
                if w >= 320 && h >= 180 && w <= max_w && h <= max_h {
                    let px = (w as u64) * (h as u64);
                    let score = px.abs_diff(target_px as u64);
                    if score < best_score {
                        best_score = score;
                        best_mt = Some(mt);
                    }
                }
            }
        }
        if let Some(mt) = best_mt {
            let _ = reader.SetCurrentMediaType(stream_idx, None, &mt);
        }

        let out_mt = MFCreateMediaType().map_err(|_| "创建 RGB32 输出格式失败".to_string())?;
        let _ = out_mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
        let _ = out_mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32);
        reader
            .SetCurrentMediaType(stream_idx, None, &out_mt)
            .map_err(|_| "摄像头不支持 RGB32 视频转换".to_string())?;

        let cur_mt = reader
            .GetCurrentMediaType(stream_idx)
            .map_err(|_| "无法读取摄像头帧尺寸".to_string())?;
        let packed = cur_mt
            .GetUINT64(&MF_MT_FRAME_SIZE)
            .map_err(|_| "摄像头未返回有效分辨率".to_string())?;
        let width = (packed >> 32) as u32;
        let height = (packed & 0xFFFF_FFFF) as u32;
        if width == 0 || height == 0 {
            let _ = source.Shutdown();
            return Err("摄像头分辨率无效".into());
        }
        let default_stride = cur_mt
            .GetUINT32(&MF_MT_DEFAULT_STRIDE)
            .map(|v| v as i32)
            .unwrap_or((width * 4) as i32);

        let mut last_emit = Instant::now() - min_interval;

        while !stop.load(Ordering::Relaxed) {
            let mut flags = 0u32;
            let mut sample = None;
            let hr = reader.ReadSample(
                stream_idx,
                0,
                None,
                Some(&mut flags),
                None,
                Some(&mut sample),
            );
            if hr.is_err() || (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                break;
            }
            if last_emit.elapsed() < min_interval {
                continue;
            }
            let Some(sample) = sample else { continue };
            let Ok(buf) = sample.ConvertToContiguousBuffer() else { continue };
            let mut data_ptr = std::ptr::null_mut();
            let mut cur_len = 0u32;
            if buf.Lock(&mut data_ptr, None, Some(&mut cur_len)).is_err() {
                continue;
            }
            let w = width as usize;
            let h = height as usize;
            let stride = default_stride.unsigned_abs() as usize;
            let bottom_up = default_stride < 0;
            let do_mirror = mirror.load(Ordering::Relaxed);
            if !data_ptr.is_null() && stride >= w * 4 && (cur_len as usize) >= stride * h {
                let src = std::slice::from_raw_parts(data_ptr, cur_len as usize);
                let mut bgra = vec![0u8; w * h * 4];
                for y in 0..h {
                    let sy = if bottom_up { h - 1 - y } else { y };
                    let src_row = &src[sy * stride..sy * stride + w * 4];
                    let dst_row = &mut bgra[y * w * 4..(y + 1) * w * 4];
                    if do_mirror {
                        for x in 0..w {
                            let sx = (w - 1 - x) * 4;
                            let dx = x * 4;
                            dst_row[dx] = src_row[sx];
                            dst_row[dx + 1] = src_row[sx + 1];
                            dst_row[dx + 2] = src_row[sx + 2];
                            dst_row[dx + 3] = 255;
                        }
                    } else {
                        dst_row.copy_from_slice(src_row);
                        for x in 0..w {
                            dst_row[x * 4 + 3] = 255;
                        }
                    }
                }
                let _ = buf.Unlock();
                last_emit = Instant::now();
                let _ = tx.send(CameraEvent::Frame { width, height, bgra });
                let _ = PostMessageW(hwnd, WM_APP_CAMERA_FRAME, WPARAM(0), LPARAM(0));
            } else {
                let _ = buf.Unlock();
            }
        }

        // Release reader first, then explicitly shut down hardware media source so webcam LED turns off immediately!
        drop(reader);
        let _ = source.Shutdown();
        Ok(())
    }
}
