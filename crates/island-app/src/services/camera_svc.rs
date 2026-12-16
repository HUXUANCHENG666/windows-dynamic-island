use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Media::MediaFoundation::{
    IMFActivate, IMFAttributes, IMFMediaSource, IMFSourceReader, MFCreateAttributes,
    MFCreateMediaType, MFCreateSourceReaderFromMediaSource, MFEnumDeviceSources, MFShutdown,
    MFStartup, MFMediaType_Video, MFVideoFormat_RGB32, MFSTARTUP_NOSOCKET,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
    MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_VERSION,
};
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WM_APP_CAMERA_FRAME: u32 = 0x8000 + 48;

#[derive(Debug, Clone)]
pub enum CameraEvent {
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

    pub fn start(&mut self, frame_interval_ms: u32) {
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
                if let Err(err) = run_camera_loop(HWND(hwnd_raw as *mut _), stop.clone(), mirror, interval, &tx) {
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
    tx: &Sender<CameraEvent>,
) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).map_err(|_| "无法初始化 Media Foundation 摄像头子系统".to_string())?;
    }
    let res = run_camera_inner(hwnd, &stop, &mirror, min_interval, tx);
    unsafe {
        let _ = MFShutdown();
        CoUninitialize();
    }
    res
}

fn run_camera_inner(
    hwnd: HWND,
    stop: &AtomicBool,
    mirror: &AtomicBool,
    min_interval: Duration,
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
            return Err("没有找到可用摄像头".into());
        }

        let devices_slice = std::slice::from_raw_parts_mut(devices_ptr, count as usize);
        let first = devices_slice[0].take();
        for d in devices_slice.iter_mut() {
            let _ = d.take();
        }
        CoTaskMemFree(Some(devices_ptr as *const _));

        let Some(activate) = first else {
            return Err("没有找到可用摄像头".into());
        };
        let source: IMFMediaSource = activate
            .ActivateObject()
            .map_err(|_| "无法打开摄像头（可能被其他应用占用或缺少权限）".to_string())?;

        let mut r_attrs: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut r_attrs, 1).map_err(|_| "创建摄像头读取器属性失败".to_string())?;
        let r_attrs = r_attrs.unwrap();
        let _ = r_attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);

        let reader: IMFSourceReader = MFCreateSourceReaderFromMediaSource(&source, &r_attrs)
            .map_err(|_| "无法创建摄像头视频流读取器".to_string())?;

        let stream_idx = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

        // Pick a modest low-power resolution (<= 640x480) if supported before switching output to RGB32.
        let mut best_pixels = u32::MAX;
        let mut best_mt = None;
        let mut idx = 0u32;
        while let Ok(mt) = reader.GetNativeMediaType(stream_idx, idx) {
            idx += 1;
            if let Ok(packed) = mt.GetUINT64(&MF_MT_FRAME_SIZE) {
                let w = (packed >> 32) as u32;
                let h = (packed & 0xFFFF_FFFF) as u32;
                if w >= 320 && h >= 180 && w <= 640 && h <= 480 {
                    let px = w * h;
                    if px < best_pixels {
                        best_pixels = px;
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
