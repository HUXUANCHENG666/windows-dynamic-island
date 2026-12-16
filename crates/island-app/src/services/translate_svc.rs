use island_core::live_translate::WhisperModelFile;
use island_core::translation::{
    build_chat_completions_body, normalize_openai_endpoint, parse_chat_completion,
    TranslateApiKind, TranslateApiOptions, TranslateRequest, TranslationCache,
};
use std::ffi::c_void;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
    WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS, WINHTTP_QUERY_CONTENT_LENGTH,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WM_APP_TRANSLATE_EVENT: u32 = 0x8000 + 46;

#[derive(Debug, Clone)]
pub struct TranslateResultEvent {
    pub request_id: u64,
    pub translated: Result<String, String>,
}

struct TranslateJob {
    request_id: u64,
    request: TranslateRequest,
    api: TranslateApiOptions,
}

/// On-demand, zero-idle-CPU WinHTTP translation service supporting all 5 providers + 256-entry LRU cache.
pub struct TranslateService {
    tx: Sender<TranslateJob>,
    pub rx: Receiver<TranslateResultEvent>,
    cache: Arc<Mutex<TranslationCache>>,
}

impl TranslateService {
    pub fn start(hwnd: HWND) -> Self {
        let (job_tx, job_rx) = mpsc::channel::<TranslateJob>();
        let (res_tx, res_rx) = mpsc::channel::<TranslateResultEvent>();
        let cache = Arc::new(Mutex::new(TranslationCache::default()));
        let cache_bg = cache.clone();
        let hwnd_raw = hwnd.0 as isize;

        std::thread::Builder::new()
            .name("island-translate".into())
            .spawn(move || {
                // Blocks infinitely on `recv()` when idle — 0 wakeups/sec, 0% CPU.
                while let Ok(job) = job_rx.recv() {
                    let result = translate_sync(&job.request, &job.api, Some(&cache_bg));
                    let _ = res_tx.send(TranslateResultEvent {
                        request_id: job.request_id,
                        translated: result,
                    });
                    unsafe {
                        let _ = PostMessageW(
                            HWND(hwnd_raw as *mut _),
                            WM_APP_TRANSLATE_EVENT,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                }
            })
            .ok();

        Self {
            tx: job_tx,
            rx: res_rx,
            cache,
        }
    }

    pub fn shared_cache(&self) -> Arc<Mutex<TranslationCache>> {
        self.cache.clone()
    }

    pub fn submit(&self, request_id: u64, request: TranslateRequest, api: TranslateApiOptions) {
        let _ = self.tx.send(TranslateJob {
            request_id,
            request,
            api,
        });
    }
}

/// Executes one synchronous translation request via native Windows WinHTTP (0 third-party TLS/HTTP crates).
pub fn translate_sync(
    req: &TranslateRequest,
    api: &TranslateApiOptions,
    cache: Option<&Arc<Mutex<TranslationCache>>>,
) -> Result<String, String> {
    api.validate().map_err(|e| e.to_string())?;

    let cache_key = format!(
        "{}|{}|{}|{}",
        api.kind.as_setting(),
        req.source,
        req.target,
        req.text
    );
    if req.history.is_empty() {
        if let Some(c) = cache {
            if let Ok(mut guard) = c.lock() {
                if let Some(hit) = guard.get(&cache_key) {
                    return Ok(hit);
                }
            }
        }
    }

    let source = if req.source.to_ascii_lowercase().starts_with("zh") {
        "zh"
    } else {
        req.source.as_str()
    };
    let target = if req.target.to_ascii_lowercase().starts_with("zh") {
        "zh"
    } else {
        req.target.as_str()
    };

    let (status, body) = match api.kind {
        TranslateApiKind::Default => {
            let url = format!(
                "https://api.mymemory.translated.net/get?q={}&langpair={}",
                url_encode(&req.text),
                url_encode(&format!("{}|{}", req.source, req.target))
            );
            winhttp_request("GET", &url, &[], None, 15_000)?
        }
        TranslateApiKind::Custom => {
            let url = normalize_openai_endpoint(api.base_url.as_deref().unwrap_or(""))
                .map_err(|e| e.to_string())?;
            let model = api.model.as_deref().unwrap_or("");
            let key = api.api_key.as_deref().unwrap_or("").trim();
            let deepseek = url.to_ascii_lowercase().contains("deepseek");
            let payload = build_chat_completions_body(model, &req.text, &req.target, deepseek, &req.history);
            let auth = format!("Authorization: Bearer {key}");
            winhttp_request(
                "POST",
                &url,
                &["Content-Type: application/json", &auth],
                Some(payload.as_bytes()),
                30_000,
            )?
        }
        TranslateApiKind::Libre => {
            let base = api.base_url.as_deref().unwrap_or("").trim().trim_end_matches('/');
            let url = if base.to_ascii_lowercase().ends_with("/translate") {
                base.to_string()
            } else {
                format!("{base}/translate")
            };
            let payload = serde_json::json!({
                "q": req.text,
                "source": if source == "autodetect" || source == "auto" { "auto" } else { source },
                "target": target,
                "format": "text",
                "api_key": api.api_key.as_deref().unwrap_or(""),
            })
            .to_string();
            winhttp_request(
                "POST",
                &url,
                &["Content-Type: application/json"],
                Some(payload.as_bytes()),
                20_000,
            )?
        }
        TranslateApiKind::Azure => {
            let to = if target == "zh" { "zh-Hans" } else { target };
            let from_part = if source == "autodetect" || source == "auto" {
                String::new()
            } else {
                format!("&from={}", url_encode(if source == "zh" { "zh-Hans" } else { source }))
            };
            let url = format!(
                "https://api.cognitive.microsofttranslator.com/translate?api-version=3.0&to={}{}",
                url_encode(to),
                from_part
            );
            let payload = serde_json::json!([{ "Text": req.text }]).to_string();
            let key_hdr = format!(
                "Ocp-Apim-Subscription-Key: {}",
                api.api_key.as_deref().unwrap_or("").trim()
            );
            let region = api.region.as_deref().map(str::trim).filter(|r| !r.is_empty() && !r.eq_ignore_ascii_case("global"));
            let reg_hdr = region.map(|r| format!("Ocp-Apim-Subscription-Region: {r}"));
            let mut hdrs: Vec<&str> = vec!["Content-Type: application/json", &key_hdr];
            if let Some(ref rh) = reg_hdr {
                hdrs.push(rh);
            }
            winhttp_request("POST", &url, &hdrs, Some(payload.as_bytes()), 20_000)?
        }
        TranslateApiKind::DeepL => {
            let key = api.api_key.as_deref().unwrap_or("").trim();
            let url = if key.ends_with(":fx") {
                "https://api-free.deepl.com/v2/translate"
            } else {
                "https://api.deepl.com/v2/translate"
            };
            let tgt = if target == "zh" {
                "ZH".to_string()
            } else {
                target.to_ascii_uppercase()
            };
            let payload = serde_json::json!({
                "text": [req.text],
                "target_lang": tgt,
            })
            .to_string();
            let auth = format!("Authorization: DeepL-Auth-Key {key}");
            winhttp_request(
                "POST",
                url,
                &["Content-Type: application/json", &auth],
                Some(payload.as_bytes()),
                20_000,
            )?
        }
    };

    if !(200..300).contains(&status) {
        return Err(format!("翻译接口返回 HTTP {status}"));
    }

    let translated = parse_provider_response(&body, api.kind)?;
    if translated.trim().is_empty() {
        return Err("翻译源返回空译文".to_string());
    }

    if let Some(c) = cache {
        if let Ok(mut guard) = c.lock() {
            guard.put(cache_key, translated.clone());
        }
    }
    Ok(translated)
}

fn parse_provider_response(body: &str, kind: TranslateApiKind) -> Result<String, String> {
    if kind == TranslateApiKind::Custom {
        return parse_chat_completion(body).ok_or_else(|| "接口响应缺少译文内容".to_string());
    }
    let v: serde_json::Value =
        serde_json::from_str(body).map_err(|_| "翻译接口返回了无法解析的数据".to_string())?;
    let text = match kind {
        TranslateApiKind::Libre => v
            .get("translatedText")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        TranslateApiKind::Azure => v
            .as_array()
            .and_then(|a| a.first())
            .and_then(|x| x.get("translations"))
            .and_then(|t| t.as_array())
            .and_then(|a| a.first())
            .and_then(|x| x.get("text"))
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .to_string(),
        TranslateApiKind::DeepL => v
            .get("translations")
            .and_then(|t| t.as_array())
            .and_then(|a| a.first())
            .and_then(|x| x.get("text"))
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .to_string(),
        TranslateApiKind::Default => {
            let status_ok = v.get("responseStatus").and_then(|x| x.as_i64()).unwrap_or(0) == 200;
            if !status_ok {
                return Err("MyMemory 额度已满或暂时不可用，可在菜单「翻译」页切换其他翻译源".into());
            }
            let raw = v
                .get("responseData")
                .and_then(|d| d.get("translatedText"))
                .and_then(|s| s.as_str())
                .unwrap_or("");
            if raw.to_ascii_uppercase().contains("MYMEMORY WARNING") {
                return Err("MyMemory 今日免费额度已用完，请切换翻译源".into());
            }
            decode_html_entities(raw)
        }
        TranslateApiKind::Custom => unreachable!(),
    };
    Ok(text.trim().to_string())
}

// ---- Whisper Model Local Store + Streaming WinHTTP Downloader ----

pub fn whisper_models_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("DynamicIsland").join("models")
}

pub fn whisper_model_path() -> PathBuf {
    whisper_models_dir().join(WhisperModelFile::FILE_NAME)
}

pub fn is_model_ready(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return false };
    let Ok(mut f) = std::fs::File::open(path) else { return false };
    let mut hdr = [0u8; 4];
    use std::io::Read;
    if f.read_exact(&mut hdr).is_err() {
        return false;
    }
    WhisperModelFile::looks_valid(meta.len(), &hdr)
}

pub fn download_whisper_model(
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(String, Option<f32>),
) -> Result<PathBuf, String> {
    let dir = whisper_models_dir();
    let _ = std::fs::create_dir_all(&dir);
    let dest = whisper_model_path();
    if is_model_ready(&dest) {
        return Ok(dest);
    }

    let partial = dest.with_extension("bin.partial");
    let mut last_err = "识别模型下载失败，请检查网络后重试。".to_string();

    for (idx, url) in WhisperModelFile::SOURCES.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            let _ = std::fs::remove_file(&partial);
            return Err("已取消下载。".into());
        }
        on_progress(
            if idx == 0 {
                "正在连接镜像下载识别模型…".into()
            } else {
                "正在切换备用下载源…".into()
            },
            Some(0.0),
        );
        let _ = std::fs::remove_file(&partial);
        match download_file_winhttp(url, &partial, cancel, &mut on_progress) {
            Ok(()) => {
                if is_model_ready(&partial) {
                    let _ = std::fs::remove_file(&dest);
                    if std::fs::rename(&partial, &dest).is_ok() && is_model_ready(&dest) {
                        let _ = std::fs::remove_file(dir.join(WhisperModelFile::LEGACY_FILE_NAME));
                        return Ok(dest);
                    }
                }
                let _ = std::fs::remove_file(&partial);
                last_err = "下载的模型校验不完整，正在尝试下一源…".into();
            }
            Err(e) => {
                let _ = std::fs::remove_file(&partial);
                if cancel.load(Ordering::Relaxed) {
                    return Err("已取消下载。".into());
                }
                last_err = e;
            }
        }
    }
    Err(last_err)
}

// ---- Low-level RAII WinHTTP helpers ----

struct WinHttpHandle(*mut c_void);

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

struct ParsedUrl {
    https: bool,
    host: String,
    port: u16,
    path: String,
}

fn parse_url(raw: &str) -> Result<ParsedUrl, String> {
    let trimmed = raw.trim();
    let (https, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r)
    } else {
        return Err("无效的 URL 协议".into());
    };
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let (host, port) = if let Some(colon) = authority.rfind(':') {
        if let Ok(p) = authority[colon + 1..].parse::<u16>() {
            (&authority[..colon], p)
        } else {
            (authority, if https { 443 } else { 80 })
        }
    } else {
        (authority, if https { 443 } else { 80 })
    };
    if host.is_empty() {
        return Err("URL 缺少主机名".into());
    }
    Ok(ParsedUrl {
        https,
        host: host.to_string(),
        port,
        path: path.to_string(),
    })
}

fn winhttp_request(
    method: &str,
    url: &str,
    headers: &[&str],
    body: Option<&[u8]>,
    timeout_ms: i32,
) -> Result<(u32, String), String> {
    let parsed = parse_url(url)?;
    unsafe {
        let agent = HSTRING::from("DynamicIsland/3.0");
        let hsession = WinHttpOpen(
            &agent,
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if hsession.is_null() {
            return Err("无法初始化 WinHTTP 会话".into());
        }
        let _sess = WinHttpHandle(hsession);
        let _ = WinHttpSetTimeouts(hsession, 10_000, 10_000, timeout_ms, timeout_ms);

        let host_w = HSTRING::from(&parsed.host);
        let hconn = WinHttpConnect(hsession, &host_w, parsed.port, 0);
        if hconn.is_null() {
            return Err("无法连接到翻译服务器".into());
        }
        let _conn = WinHttpHandle(hconn);

        let method_w = HSTRING::from(method);
        let path_w = HSTRING::from(&parsed.path);
        let flags = if parsed.https {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let hreq = WinHttpOpenRequest(
            hconn,
            &method_w,
            &path_w,
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if hreq.is_null() {
            return Err("无法创建 HTTP 请求".into());
        }
        let _req = WinHttpHandle(hreq);

        let hdr_str = headers.join("\r\n");
        let hdr_slice: Vec<u16> = hdr_str.encode_utf16().collect();
        let hdr_opt = if hdr_slice.is_empty() {
            None
        } else {
            Some(hdr_slice.as_slice())
        };
        let (ptr, len) = match body {
            Some(b) => (Some(b.as_ptr() as *const c_void), b.len() as u32),
            None => (None, 0),
        };

        WinHttpSendRequest(hreq, hdr_opt, ptr, len, len, 0)
            .map_err(|_| "网络请求发送失败，请检查网络连接".to_string())?;
        WinHttpReceiveResponse(hreq, std::ptr::null_mut())
            .map_err(|_| "等待翻译服务器响应超时".to_string())?;

        let mut status = 0u32;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        let _ = WinHttpQueryHeaders(
            hreq,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut c_void),
            &mut status_len,
            std::ptr::null_mut(),
        );

        let mut out = Vec::<u8>::with_capacity(4096);
        let mut buf = [0u8; 8192];
        loop {
            let mut read = 0u32;
            if WinHttpReadData(hreq, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, &mut read).is_err() {
                break;
            }
            if read == 0 {
                break;
            }
            out.extend_from_slice(&buf[..read as usize]);
            if out.len() > 2 * 1024 * 1024 {
                break;
            }
        }
        Ok((status, String::from_utf8_lossy(&out).into_owned()))
    }
}

fn download_file_winhttp(
    url: &str,
    dest: &Path,
    cancel: &AtomicBool,
    on_progress: &mut impl FnMut(String, Option<f32>),
) -> Result<(), String> {
    let parsed = parse_url(url)?;
    unsafe {
        let agent = HSTRING::from("DynamicIsland/3.0");
        let hsession = WinHttpOpen(
            &agent,
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if hsession.is_null() {
            return Err("无法初始化下载会话".into());
        }
        let _sess = WinHttpHandle(hsession);
        let _ = WinHttpSetTimeouts(hsession, 10_000, 12_000, 20_000, 20_000);

        let host_w = HSTRING::from(&parsed.host);
        let hconn = WinHttpConnect(hsession, &host_w, parsed.port, 0);
        if hconn.is_null() {
            return Err("连接下载源失败".into());
        }
        let _conn = WinHttpHandle(hconn);

        let method_w = HSTRING::from("GET");
        let path_w = HSTRING::from(&parsed.path);
        let flags = if parsed.https {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let hreq = WinHttpOpenRequest(
            hconn,
            &method_w,
            &path_w,
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if hreq.is_null() {
            return Err("创建下载请求失败".into());
        }
        let _req = WinHttpHandle(hreq);

        let redir = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
        let _ = WinHttpSetOption(
            Some(hreq),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&redir.to_ne_bytes()),
        );

        WinHttpSendRequest(hreq, None, None, 0, 0, 0).map_err(|_| "下载源不可达".to_string())?;
        WinHttpReceiveResponse(hreq, std::ptr::null_mut()).map_err(|_| "下载源响应超时".to_string())?;

        let mut status = 0u32;
        let mut slen = std::mem::size_of::<u32>() as u32;
        let _ = WinHttpQueryHeaders(
            hreq,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut c_void),
            &mut slen,
            std::ptr::null_mut(),
        );
        if !(200..300).contains(&status) {
            return Err(format!("下载源返回 HTTP {status}"));
        }

        let mut cl_buf = [0u16; 32];
        let mut cl_bytes = (cl_buf.len() * 2) as u32;
        let total: Option<u64> = if WinHttpQueryHeaders(
            hreq,
            WINHTTP_QUERY_CONTENT_LENGTH,
            PCWSTR::null(),
            Some(cl_buf.as_mut_ptr() as *mut c_void),
            &mut cl_bytes,
            std::ptr::null_mut(),
        )
        .is_ok()
        {
            let chars = (cl_bytes as usize) / 2;
            String::from_utf16_lossy(&cl_buf[..chars]).trim().parse::<u64>().ok()
        } else {
            None
        };

        let mut file = std::fs::File::create(dest).map_err(|_| "无法写入本地模型文件".to_string())?;
        let mut buf = vec![0u8; 65_536];
        let mut received = 0u64;
        let mut last_report = std::time::Instant::now();

        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("已取消下载。".into());
            }
            let mut read = 0u32;
            WinHttpReadData(hreq, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, &mut read)
                .map_err(|_| "下载中断或超时".to_string())?;
            if read == 0 {
                break;
            }
            file.write_all(&buf[..read as usize])
                .map_err(|_| "写入模型文件失败".to_string())?;
            received += read as u64;
            if last_report.elapsed().as_millis() >= 250 {
                last_report = std::time::Instant::now();
                let frac = total.filter(|&t| t > 0).map(|t| (received as f32 / t as f32).clamp(0.0, 1.0));
                let msg = if let Some(p) = frac {
                    format!("正在下载识别模型 {}% ({:.1} MB)", (p * 100.0).round() as u32, received as f64 / 1_048_576.0)
                } else {
                    format!("正在下载识别模型 {:.1} MB", received as f64 / 1_048_576.0)
                };
                on_progress(msg, frac);
            }
        }
        let _ = file.flush();
    }
    Ok(())
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(*b as char),
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn decode_html_entities(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}
