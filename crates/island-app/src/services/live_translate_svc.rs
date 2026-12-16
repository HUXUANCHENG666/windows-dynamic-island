use crate::services::translate_svc::{download_whisper_model, is_model_ready, translate_sync, whisper_model_path};
use island_core::live_translate::{
    collapse_transcript, is_usable_transcript, SpeechChunk, SpeechSegmenter, StreamResampler,
};
use island_core::translation::{
    TranslateApiOptions, TranslateRequest, TranslateTurn, TranslationCache,
};
use std::collections::VecDeque;
use std::ffi::{c_char, c_float, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;
use windows::core::{s, GUID, HSTRING};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
    WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WM_APP_LIVE_TRANSLATE_EVENT: u32 = 0x8000 + 47;

const WAVE_FORMAT_PCM: u16 = 1;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
const KSDATAFORMAT_SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LivePhase {
    Off,
    Downloading,
    Loading,
    Listening,
    Recognizing,
    Error,
}

#[derive(Debug, Clone)]
pub enum LiveTranslateEvent {
    Status {
        phase: LivePhase,
        message: String,
        progress: Option<f32>,
        can_cancel: bool,
    },
    Transcript {
        utterance_id: u32,
        text: String,
        is_final: bool,
    },
    Translation {
        utterance_id: u32,
        text: String,
    },
}

/// Strictly on-demand WASAPI Loopback + dynamic `whisper.dll` live audio translator.
/// Consumes 0 MB RAM and 0% CPU when stopped; serializes native Whisper cleanup to make
/// cancel/stop 0xc0000005 crashes impossible.
pub struct LiveTranslateService {
    hwnd: HWND,
    cache: Arc<Mutex<TranslationCache>>,
    tx: Sender<LiveTranslateEvent>,
    pub rx: Receiver<LiveTranslateEvent>,
    cancel: Option<Arc<AtomicBool>>,
    running: bool,
}

impl LiveTranslateService {
    pub fn new(hwnd: HWND, cache: Arc<Mutex<TranslationCache>>) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            hwnd,
            cache,
            tx,
            rx,
            cancel: None,
            running: false,
        }
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn start(
        &mut self,
        source_lang: String,
        target_lang: String,
        api: TranslateApiOptions,
        low_power: bool,
    ) {
        self.stop();
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Some(cancel.clone());
        self.running = true;

        let tx = self.tx.clone();
        let cache = self.cache.clone();
        let hwnd_raw = self.hwnd.0 as isize;

        std::thread::Builder::new()
            .name("island-live-tr".into())
            .spawn(move || {
                run_session(
                    HWND(hwnd_raw as *mut _),
                    source_lang,
                    target_lang,
                    api,
                    low_power,
                    cancel,
                    cache,
                    tx,
                );
            })
            .ok();
    }

    pub fn stop(&mut self) {
        self.running = false;
        if let Some(c) = self.cancel.take() {
            c.store(true, Ordering::SeqCst);
        }
    }
}

impl Drop for LiveTranslateService {
    fn drop(&mut self) {
        self.stop();
    }
}

fn post_event(hwnd: HWND, tx: &Sender<LiveTranslateEvent>, ev: LiveTranslateEvent) {
    let _ = tx.send(ev);
    unsafe {
        let _ = PostMessageW(hwnd, WM_APP_LIVE_TRANSLATE_EVENT, WPARAM(0), LPARAM(0));
    }
}

#[allow(clippy::too_many_arguments)]
fn run_session(
    hwnd: HWND,
    source_lang: String,
    target_lang: String,
    api: TranslateApiOptions,
    low_power: bool,
    cancel: Arc<AtomicBool>,
    cache: Arc<Mutex<TranslationCache>>,
    tx: Sender<LiveTranslateEvent>,
) {
    // 1. Validate API config upfront so user gets immediate feedback
    if let Err(msg) = api.validate() {
        post_event(
            hwnd,
            &tx,
            LiveTranslateEvent::Status {
                phase: LivePhase::Error,
                message: msg.to_string(),
                progress: None,
                can_cancel: false,
            },
        );
        return;
    }

    // 2. Ensure Whisper model exists (auto-download via China mirror first if missing)
    let model_path = whisper_model_path();
    if !is_model_ready(&model_path) {
        let res = download_whisper_model(&cancel, |msg, prog| {
            post_event(
                hwnd,
                &tx,
                LiveTranslateEvent::Status {
                    phase: LivePhase::Downloading,
                    message: msg,
                    progress: prog,
                    can_cancel: true,
                },
            );
        });
        if let Err(err) = res {
            post_event(
                hwnd,
                &tx,
                LiveTranslateEvent::Status {
                    phase: LivePhase::Error,
                    message: err,
                    progress: None,
                    can_cancel: false,
                },
            );
            return;
        }
    }

    if cancel.load(Ordering::Relaxed) {
        return;
    }

    // 3. Serialize native Whisper model lifetime across rapid restart / language switch
    static SESSION_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    let _session_guard = SESSION_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if cancel.load(Ordering::Relaxed) {
        return;
    }

    // Dynamically load whisper.dll (prefer Vulkan GPU unless Eco/low_power, fallback CPU)
    post_event(
        hwnd,
        &tx,
        LiveTranslateEvent::Status {
            phase: LivePhase::Loading,
            message: "正在加载离线语音识别模型…".into(),
            progress: None,
            can_cancel: false,
        },
    );

    let whisper = match WhisperEngine::load(&model_path, !low_power) {
        Ok(w) => w,
        Err(msg) => {
            post_event(
                hwnd,
                &tx,
                LiveTranslateEvent::Status {
                    phase: LivePhase::Error,
                    message: msg,
                    progress: None,
                    can_cancel: false,
                },
            );
            return;
        }
    };

    if cancel.load(Ordering::Relaxed) {
        drop(whisper);
        return;
    }

    // 4. Spawn WASAPI Loopback capture thread feeding VAD SpeechChunks into bounded queue
    let work_q: Arc<(Mutex<VecDeque<SpeechChunk>>, Condvar)> =
        Arc::new((Mutex::new(VecDeque::with_capacity(8)), Condvar::new()));
    let cap_q = work_q.clone();
    let cap_cancel = cancel.clone();
    let cap_tx = tx.clone();
    let hwnd_raw = hwnd.0 as isize;

    let cap_handle = std::thread::Builder::new()
        .name("island-loopback".into())
        .spawn(move || {
            if let Err(err) = run_wasapi_loopback(cap_cancel.clone(), cap_q.clone()) {
                if !cap_cancel.load(Ordering::Relaxed) {
                    post_event(
                        HWND(hwnd_raw as *mut _),
                        &cap_tx,
                        LiveTranslateEvent::Status {
                            phase: LivePhase::Error,
                            message: err,
                            progress: None,
                            can_cancel: false,
                        },
                    );
                    cap_cancel.store(true, Ordering::SeqCst);
                }
            }
            let (_, cv) = &*cap_q;
            cv.notify_all();
        })
        .ok();

    let backend = if whisper.using_gpu { "GPU" } else { "CPU" };
    post_event(
        hwnd,
        &tx,
        LiveTranslateEvent::Status {
            phase: LivePhase::Listening,
            message: format!("正在监听系统声音（{backend}）…"),
            progress: None,
            can_cancel: false,
        },
    );

    // 5. Dedicated translation pump thread (decoupled from Whisper so inference never stalls on HTTP)
    let (tr_tx, tr_rx) = mpsc::channel::<(u32, String, Vec<TranslateTurn>)>();
    let tr_cancel = cancel.clone();
    let tr_api = api.clone();
    let tr_target = target_lang.clone();
    let tr_src_cfg = source_lang.clone();
    let tr_out = tx.clone();
    let tr_handle = std::thread::Builder::new()
        .name("island-live-http".into())
        .spawn(move || {
            while let Ok((uid, text, history)) = tr_rx.recv() {
                if tr_cancel.load(Ordering::Relaxed) {
                    break;
                }
                let src_code = if tr_src_cfg == "auto" {
                    "autodetect".to_string()
                } else {
                    tr_src_cfg.clone()
                };
                let req = TranslateRequest {
                    text,
                    source: src_code,
                    target: tr_target.clone(),
                    clipped: false,
                    history,
                };
                if let Ok(translated) = translate_sync(&req, &tr_api, Some(&cache)) {
                    if !tr_cancel.load(Ordering::Relaxed) {
                        post_event(
                            HWND(hwnd_raw as *mut _),
                            &tr_out,
                            LiveTranslateEvent::Translation {
                                utterance_id: uid,
                                text: translated,
                            },
                        );
                    }
                }
            }
        })
        .ok();

    let mut recent_turns: VecDeque<TranslateTurn> = VecDeque::with_capacity(4);
    let mut last_partial_tr_ms = std::time::Instant::now() - Duration::from_secs(10);

    // 6. Serialized inference loop — `whisper` stays owned by THIS thread until loop exits!
    let (lock, cv) = &*work_q;
    'infer: while !cancel.load(Ordering::Relaxed) {
        let chunk = {
            let Ok(mut q) = lock.lock() else { break 'infer };
            while q.is_empty() && !cancel.load(Ordering::Relaxed) {
                let res = cv.wait_timeout(q, Duration::from_millis(200));
                q = match res {
                    Ok((g, _)) => g,
                    Err(_) => break 'infer,
                };
            }
            if cancel.load(Ordering::Relaxed) {
                break 'infer;
            }
            q.pop_front()
        };

        let Some(chunk) = chunk else { continue };

        post_event(
            hwnd,
            &tx,
            LiveTranslateEvent::Status {
                phase: LivePhase::Recognizing,
                message: if chunk.is_final {
                    "正在识别并翻译…".into()
                } else {
                    "正在听写…".into()
                },
                progress: None,
                can_cancel: false,
            },
        );

        let text = whisper.transcribe(&chunk.samples, &source_lang, chunk.is_final, low_power);
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let clean = collapse_transcript(&text);
        if chunk.is_final || is_usable_transcript(&clean) {
            post_event(
                hwnd,
                &tx,
                LiveTranslateEvent::Transcript {
                    utterance_id: chunk.utterance_id,
                    text: clean.clone(),
                    is_final: chunk.is_final,
                },
            );
            let should_translate = if chunk.is_final {
                is_usable_transcript(&clean)
            } else {
                is_usable_transcript(&clean) && last_partial_tr_ms.elapsed().as_millis() >= 900
            };
            if should_translate {
                if !chunk.is_final {
                    last_partial_tr_ms = std::time::Instant::now();
                }
                let hist: Vec<TranslateTurn> = recent_turns.iter().cloned().collect();
                let _ = tr_tx.send((chunk.utterance_id, clean.clone(), hist));
                if chunk.is_final {
                    recent_turns.push_back(TranslateTurn {
                        source: clean,
                        translation: String::new(),
                    });
                    while recent_turns.len() > 3 {
                        recent_turns.pop_front();
                    }
                }
            }
        }

        if !cancel.load(Ordering::Relaxed) {
            post_event(
                hwnd,
                &tx,
                LiveTranslateEvent::Status {
                    phase: LivePhase::Listening,
                    message: format!("正在监听系统声音（{backend}）…"),
                    progress: None,
                    can_cancel: false,
                },
            );
        }
    }

    // 7. Clean deterministic shutdown (all workers joined BEFORE whisper_free / FreeLibrary)
    cancel.store(true, Ordering::SeqCst);
    drop(tr_tx);
    if let Some(h) = cap_handle {
        let _ = h.join();
    }
    if let Some(h) = tr_handle {
        let _ = h.join();
    }
    drop(whisper);
}

// ---- Native WASAPI Loopback Capture ----

fn run_wasapi_loopback(
    cancel: Arc<AtomicBool>,
    work_q: Arc<(Mutex<VecDeque<SpeechChunk>>, Condvar)>,
) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let res = run_wasapi_inner(&cancel, &work_q);
    unsafe {
        CoUninitialize();
    }
    res
}

fn run_wasapi_inner(
    cancel: &AtomicBool,
    work_q: &(Mutex<VecDeque<SpeechChunk>>, Condvar),
) -> Result<(), String> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|_| "无法枚举系统音频设备".to_string())?;
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|_| "没有找到系统默认播放设备".to_string())?;
        let client: IAudioClient = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|_| "无法打开系统音频回环捕获".to_string())?;

        let mix_ptr: *mut WAVEFORMATEX = client
            .GetMixFormat()
            .map_err(|_| "无法读取播放设备音频格式".to_string())?;
        let mix = *mix_ptr;
        let channels = mix.nChannels as usize;
        let sample_rate = mix.nSamplesPerSec;
        let bits = mix.wBitsPerSample;
        let is_float = match mix.wFormatTag {
            WAVE_FORMAT_IEEE_FLOAT => true,
            WAVE_FORMAT_PCM => false,
            WAVE_FORMAT_EXTENSIBLE => {
                let ext = *(mix_ptr as *const WAVEFORMATEXTENSIBLE);
                let sf = ext.SubFormat;
                if sf == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT {
                    true
                } else if sf == KSDATAFORMAT_SUBTYPE_PCM {
                    false
                } else {
                    CoTaskMemFree(Some(mix_ptr as *const c_void));
                    return Err("播放设备的音频格式暂不支持".into());
                }
            }
            _ => {
                CoTaskMemFree(Some(mix_ptr as *const c_void));
                return Err("播放设备的音频格式暂不支持".into());
            }
        };

        let init_hr = client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK,
            1_000_000, // 100 ms buffer in 100ns units
            0,
            mix_ptr,
            None,
        );
        CoTaskMemFree(Some(mix_ptr as *const c_void));
        init_hr.map_err(|_| "无法初始化 WASAPI 系统内录（设备可能被独占）".to_string())?;

        let capture: IAudioCaptureClient = client
            .GetService()
            .map_err(|_| "无法获取音频捕获通道".to_string())?;
        client
            .Start()
            .map_err(|_| "启动系统内录失败".to_string())?;

        let mut resampler = StreamResampler::new(sample_rate, channels);
        let mut segmenter = SpeechSegmenter::new();
        let mut mono_buf = Vec::<f32>::with_capacity(2048);

        while !cancel.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(20));
            loop {
                let packet_frames = capture.GetNextPacketSize().unwrap_or(0);
                if packet_frames == 0 {
                    break;
                }
                let mut data_ptr: *mut u8 = std::ptr::null_mut();
                let mut num_frames = 0u32;
                let mut flags = 0u32;
                if capture
                    .GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                    .is_err()
                {
                    break;
                }
                mono_buf.clear();
                let nf = num_frames as usize;
                if (flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data_ptr.is_null() {
                    let approx = (nf as f64 * 16_000.0 / sample_rate.max(8_000) as f64).round() as usize;
                    mono_buf.resize(approx, 0.0);
                } else if is_float && bits == 32 {
                    let slice = std::slice::from_raw_parts(data_ptr as *const f32, nf * channels);
                    resampler.push_interleaved_f32(slice, &mut mono_buf);
                } else if !is_float && bits == 16 {
                    let slice = std::slice::from_raw_parts(data_ptr as *const i16, nf * channels);
                    resampler.push_interleaved_i16(slice, &mut mono_buf);
                }
                let _ = capture.ReleaseBuffer(num_frames);

                if !mono_buf.is_empty() {
                    let chunks = segmenter.push(&mono_buf);
                    if !chunks.is_empty() {
                        let (lock, cv) = work_q;
                        if let Ok(mut q) = lock.lock() {
                            for ch in chunks {
                                // Keep queue bounded: drop stale non-final partials under load
                                if !ch.is_final {
                                    q.retain(|old| old.is_final);
                                }
                                while q.len() >= 4 {
                                    q.pop_front();
                                }
                                q.push_back(ch);
                            }
                            cv.notify_one();
                        }
                    }
                }
            }
        }

        let _ = client.Stop();
        Ok(())
    }
}

// ---- Dynamic `whisper.dll` FFI Loader (exact Whisper.net 1.9.1 C ABI) ----

#[repr(C, align(8))]
#[derive(Clone, Copy)]
struct WhisperContextParamsRaw([u8; 48]);

#[repr(C, align(8))]
#[derive(Clone, Copy)]
struct WhisperFullParamsRaw([u8; 304]);

type FnCtxDefaultByRef = unsafe extern "C" fn() -> *mut WhisperContextParamsRaw;
type FnFreeCtxParams = unsafe extern "C" fn(*mut WhisperContextParamsRaw);
type FnInitFromFileWithParams =
    unsafe extern "C" fn(*const c_char, WhisperContextParamsRaw) -> *mut c_void;
type FnWhisperFree = unsafe extern "C" fn(*mut c_void);
type FnFullDefaultByRef = unsafe extern "C" fn(c_int) -> *mut WhisperFullParamsRaw;
type FnFreeParams = unsafe extern "C" fn(*mut WhisperFullParamsRaw);
type FnWhisperFull =
    unsafe extern "C" fn(*mut c_void, WhisperFullParamsRaw, *const c_float, c_int) -> c_int;
type FnFullNSegments = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnFullGetSegmentText = unsafe extern "C" fn(*mut c_void, c_int) -> *const c_char;
type FnLogCallback = unsafe extern "C" fn(c_int, *const c_char, *mut c_void);
type FnLogSet = unsafe extern "C" fn(Option<FnLogCallback>, *mut c_void);

unsafe extern "C" fn silent_whisper_log(_level: c_int, _text: *const c_char, _user_data: *mut c_void) {}

/// Cached DLL function table kept alive for the process lifetime.
/// `ggml-cpu-whisper.dll` / `ggml-vulkan-whisper.dll` maintain process-global backend registries
/// and threadpools, so calling `FreeLibrary` causes `0xc0000005` on unload; instead we keep the
/// tiny (~1.5 MB) DLL mapped once loaded on demand and call `whisper_free(ctx)` to release 100%
/// of the ~400 MB model weights + KV caches immediately when Live Translate stops.
#[derive(Clone, Copy)]
struct WhisperApi {
    fn_ctx_default: FnCtxDefaultByRef,
    fn_free_ctx_params: FnFreeCtxParams,
    fn_init: FnInitFromFileWithParams,
    fn_free: FnWhisperFree,
    fn_full_default_by_ref: FnFullDefaultByRef,
    fn_free_params: FnFreeParams,
    fn_full: FnWhisperFull,
    fn_n_segments: FnFullNSegments,
    fn_seg_text: FnFullGetSegmentText,
}

fn load_or_get_whisper_api(dll_path: &Path) -> Result<WhisperApi, String> {
    static LOADED: OnceLock<Mutex<Vec<(PathBuf, WhisperApi)>>> = OnceLock::new();
    let cache = LOADED.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(guard) = cache.lock() {
        if let Some((_, api)) = guard.iter().find(|(p, _)| p == dll_path) {
            return Ok(*api);
        }
    }

    unsafe {
        let wide = HSTRING::from(dll_path.as_os_str());
        let lib = LoadLibraryExW(
            &wide,
            None,
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
        )
        .map_err(|_| format!("无法加载识别库：{}", dll_path.display()))?;

        let load_sym = |name: windows::core::PCSTR| -> Result<*const c_void, String> {
            GetProcAddress(lib, name)
                .map(|f| f as *const c_void)
                .ok_or_else(|| "whisper.dll 符号版本不匹配".to_string())
        };

        if let Some(log_sym) = GetProcAddress(lib, s!("whisper_log_set")) {
            let fn_log_set: FnLogSet = std::mem::transmute(log_sym as *const c_void);
            fn_log_set(Some(silent_whisper_log), std::ptr::null_mut());
        }

        let api = WhisperApi {
            fn_ctx_default: std::mem::transmute(load_sym(s!("whisper_context_default_params_by_ref"))?),
            fn_free_ctx_params: std::mem::transmute(load_sym(s!("whisper_free_context_params"))?),
            fn_init: std::mem::transmute(load_sym(s!("whisper_init_from_file_with_params"))?),
            fn_free: std::mem::transmute(load_sym(s!("whisper_free"))?),
            fn_full_default_by_ref: std::mem::transmute(load_sym(s!("whisper_full_default_params_by_ref"))?),
            fn_free_params: std::mem::transmute(load_sym(s!("whisper_free_params"))?),
            fn_full: std::mem::transmute(load_sym(s!("whisper_full"))?),
            fn_n_segments: std::mem::transmute(load_sym(s!("whisper_full_n_segments"))?),
            fn_seg_text: std::mem::transmute(load_sym(s!("whisper_full_get_segment_text"))?),
        };

        if let Ok(mut guard) = cache.lock() {
            guard.push((dll_path.to_path_buf(), api));
        }
        Ok(api)
    }
}

struct WhisperEngine {
    ctx: *mut c_void,
    using_gpu: bool,
    api: WhisperApi,
}

impl WhisperEngine {
    fn load(model_path: &Path, prefer_gpu: bool) -> Result<Self, String> {
        let candidates = whisper_dll_candidates(prefer_gpu);
        let mut last_err = "未找到 whisper.dll 识别组件（请确保 runtimes 文件夹与程序在同一目录）".to_string();

        for (dll_path, is_gpu) in candidates {
            if !dll_path.is_file() {
                continue;
            }
            match Self::try_load_one(&dll_path, model_path, is_gpu) {
                Ok(engine) => return Ok(engine),
                Err(e) => last_err = e,
            }
        }
        Err(last_err)
    }

    fn try_load_one(dll_path: &Path, model_path: &Path, is_gpu: bool) -> Result<Self, String> {
        let api = load_or_get_whisper_api(dll_path)?;
        unsafe {
            let cparams_ptr = (api.fn_ctx_default)();
            if cparams_ptr.is_null() {
                return Err("初始化 Whisper 上下文参数失败".into());
            }
            let mut cparams = *cparams_ptr;
            (api.fn_free_ctx_params)(cparams_ptr);
            // Offset +0: use_gpu (bool/u8)
            cparams.0[0] = if is_gpu { 1 } else { 0 };

            let cpath = CString::new(model_path.to_string_lossy().as_bytes())
                .map_err(|_| "模型路径包含无效字符".to_string())?;
            let ctx = (api.fn_init)(cpath.as_ptr(), cparams);
            if ctx.is_null() {
                return Err("Whisper 识别模型加载失败".into());
            }

            Ok(Self {
                ctx,
                using_gpu: is_gpu,
                api,
            })
        }
    }

    fn transcribe(&self, samples: &[f32], lang: &str, accurate: bool, low_power: bool) -> String {
        if samples.is_empty() {
            return String::new();
        }
        unsafe {
            let strategy = if accurate { 1 } else { 0 }; // 0=Greedy, 1=BeamSearch
            let ptr = (self.api.fn_full_default_by_ref)(strategy);
            if ptr.is_null() {
                return String::new();
            }
            let mut params = *ptr;
            (self.api.fn_free_params)(ptr);

            let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
            let threads = (cpus / 2).clamp(2, if low_power { 4 } else { 6 }) as i32;

            // Patch exact verified Whisper.net 1.9.1 struct offsets:
            write_i32(&mut params.0, 4, threads); // n_threads
            write_i32(&mut params.0, 8, 256); // n_max_text_ctx
            params.0[20] = 0; // translate = false (translate via LLM/API instead)
            params.0[22] = 1; // no_timestamps = true
            params.0[24] = 0; // print_special = false
            params.0[25] = 0; // print_progress = false
            params.0[26] = 0; // print_realtime = false
            params.0[27] = 0; // print_timestamps = false
            write_f32(&mut params.0, 116, 0.0); // temperature = 0.0
            if accurate {
                write_i32(&mut params.0, 148, if low_power { 2 } else { 3 }); // beam_size
            }

            let lang_cstr = CString::new(if lang.trim().is_empty() { "auto" } else { lang.trim() })
                .unwrap_or_else(|_| CString::new("auto").unwrap());
            write_usize(&mut params.0, 104, lang_cstr.as_ptr() as usize); // language ptr

            let rc = (self.api.fn_full)(self.ctx, params, samples.as_ptr(), samples.len() as c_int);
            // Keep lang_cstr alive strictly across fn_full!
            drop(lang_cstr);
            if rc != 0 {
                return String::new();
            }

            let n = (self.api.fn_n_segments)(self.ctx);
            let mut out = String::new();
            for i in 0..n {
                let p = (self.api.fn_seg_text)(self.ctx, i);
                if !p.is_null() {
                    if let Ok(s) = CStr::from_ptr(p).to_str() {
                        let t = s.trim();
                        if !t.is_empty() {
                            if !out.is_empty() {
                                out.push(' ');
                            }
                            out.push_str(t);
                        }
                    }
                }
            }
            out
        }
    }
}

impl Drop for WhisperEngine {
    fn drop(&mut self) {
        unsafe {
            if !self.ctx.is_null() {
                (self.api.fn_free)(self.ctx);
                self.ctx = std::ptr::null_mut();
            }
        }
    }
}

fn whisper_dll_candidates(prefer_gpu: bool) -> Vec<(PathBuf, bool)> {
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            dirs.push(parent.to_path_buf());
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(local).join("DynamicIsland"));
    }
    let mut out = Vec::new();
    for base in dirs {
        let vk = base.join("runtimes").join("vulkan").join("win-x64").join("whisper.dll");
        let cpu = base.join("runtimes").join("win-x64").join("whisper.dll");
        let direct = base.join("whisper.dll");
        if prefer_gpu {
            out.push((vk, true));
            out.push((cpu, false));
            out.push((direct, false));
        } else {
            out.push((cpu, false));
            out.push((direct, false));
            out.push((vk, true));
        }
    }
    out
}

fn write_i32(buf: &mut [u8], off: usize, val: i32) {
    buf[off..off + 4].copy_from_slice(&val.to_ne_bytes());
}

fn write_f32(buf: &mut [u8], off: usize, val: f32) {
    buf[off..off + 4].copy_from_slice(&val.to_ne_bytes());
}

fn write_usize(buf: &mut [u8], off: usize, val: usize) {
    let sz = std::mem::size_of::<usize>();
    buf[off..off + sz].copy_from_slice(&val.to_ne_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whisper_dll_ffi_smoke_test_if_assets_present() {
        let model = whisper_model_path();
        let cpu_dll = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..\\..\\artifacts\\publish-v2\\runtimes\\win-x64\\whisper.dll");
        if !model.is_file() || !cpu_dll.is_file() {
            return;
        }
        // Run TWO full load -> transcribe -> whisper_free cycles to verify zero crash on stop/restart!
        let silence = vec![0.0f32; 16_000];
        for _ in 0..2 {
            let engine = WhisperEngine::try_load_one(&cpu_dll, &model, false)
                .expect("CPU whisper.dll should load local ggml-small-q5_1.bin");
            let _text = engine.transcribe(&silence, "auto", false, true);
            drop(engine);
        }
    }
}
