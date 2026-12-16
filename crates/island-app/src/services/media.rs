use island_core::media::{extract_dominant_accent, NowPlaying};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WM_APP_MEDIA_CHANGED: u32 = 0x8000 + 43;

#[derive(Debug, Clone)]
pub struct AlbumArtBgra {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct MediaUpdate {
    pub now_playing: NowPlaying,
    pub art: Option<AlbumArtBgra>,
    pub art_changed: bool,
}

#[derive(Debug, Clone, Copy)]
pub enum MediaCommand {
    Toggle,
    Next,
    Previous,
    SeekSecs(f64),
    SelectRelative(isize),
    Refresh,
    Stop,
}

/// Background event-driven WinRT SMTC service (zero UI-thread blocking, zero busy-wait).
pub struct MediaService {
    cmd_tx: Sender<MediaCommand>,
    pub rx: Receiver<MediaUpdate>,
}

impl MediaService {
    pub fn start(hwnd: HWND, start_instant: Instant) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<MediaCommand>();
        let (upd_tx, upd_rx) = mpsc::channel::<MediaUpdate>();
        let hwnd_raw = hwnd.0 as isize;
        let cmd_tx_events = cmd_tx.clone();

        std::thread::Builder::new()
            .name("island-smtc".into())
            .spawn(move || {
                unsafe {
                    let _ = RoInitialize(RO_INIT_MULTITHREADED);
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                run_smtc_loop(HWND(hwnd_raw as *mut _), start_instant, cmd_rx, cmd_tx_events, upd_tx);
                unsafe {
                    CoUninitialize();
                    RoUninitialize();
                }
            })
            .ok();

        Self { cmd_tx, rx: upd_rx }
    }

    pub fn send(&self, cmd: MediaCommand) {
        let _ = self.cmd_tx.send(cmd);
    }
}

impl Drop for MediaService {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(MediaCommand::Stop);
    }
}

fn run_smtc_loop(
    hwnd: HWND,
    start_instant: Instant,
    cmd_rx: Receiver<MediaCommand>,
    wake_tx: Sender<MediaCommand>,
    upd_tx: Sender<MediaUpdate>,
) {
    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return;
    };
    let Ok(manager) = op.get() else {
        return;
    };

    let tx1 = wake_tx.clone();
    let _ = manager.SessionsChanged(&TypedEventHandler::new(move |_, _| {
        let _ = tx1.send(MediaCommand::Refresh);
        Ok(())
    }));
    let tx2 = wake_tx.clone();
    let _ = manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
        let _ = tx2.send(MediaCommand::Refresh);
        Ok(())
    }));

    let mut pinned_offset: isize = 0;
    let mut last_art_key = String::new();
    let mut last_art: Option<AlbumArtBgra> = None;
    let mut subscribed_session: Option<GlobalSystemMediaTransportControlsSession> = None;
    let mut sub_tokens: Vec<windows::Foundation::EventRegistrationToken> = Vec::new();

    // Initial snapshot.
    let (mut session_open, mut is_playing) = emit_snapshot(
        &manager,
        pinned_offset,
        &mut last_art_key,
        &mut last_art,
        &mut subscribed_session,
        &mut sub_tokens,
        &wake_tx,
        start_instant,
        hwnd,
        &upd_tx,
    );

    loop {
        // Pure event-driven sleep when idle (0 wakeups/sec!); gentle 4s timeline sync only while playing.
        let cmd = if !session_open {
            match cmd_rx.recv() {
                Ok(c) => c,
                Err(_) => break,
            }
        } else {
            let wait = if is_playing {
                Duration::from_secs(4)
            } else {
                Duration::from_secs(15)
            };
            match cmd_rx.recv_timeout(wait) {
                Ok(c) => c,
                Err(mpsc::RecvTimeoutError::Timeout) => MediaCommand::Refresh,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        };

        match cmd {
            MediaCommand::Stop => break,
            MediaCommand::SelectRelative(delta) => {
                pinned_offset += delta;
            }
            MediaCommand::Toggle => {
                if let Some(s) = choose_session(&manager, pinned_offset).0 {
                    if let Ok(op) = s.TryTogglePlayPauseAsync() {
                        let _ = op.get();
                    }
                }
            }
            MediaCommand::Next => {
                if let Some(s) = choose_session(&manager, pinned_offset).0 {
                    if let Ok(op) = s.TrySkipNextAsync() {
                        let _ = op.get();
                    }
                }
            }
            MediaCommand::Previous => {
                if let Some(s) = choose_session(&manager, pinned_offset).0 {
                    if let Ok(op) = s.TrySkipPreviousAsync() {
                        let _ = op.get();
                    }
                }
            }
            MediaCommand::SeekSecs(secs) => {
                if let Some(s) = choose_session(&manager, pinned_offset).0 {
                    let ticks = (secs.max(0.0) * 10_000_000.0).round() as i64;
                    if let Ok(op) = s.TryChangePlaybackPositionAsync(ticks) {
                        let _ = op.get();
                    }
                }
            }
            MediaCommand::Refresh => {}
        }

        (session_open, is_playing) = emit_snapshot(
            &manager,
            pinned_offset,
            &mut last_art_key,
            &mut last_art,
            &mut subscribed_session,
            &mut sub_tokens,
            &wake_tx,
            start_instant,
            hwnd,
            &upd_tx,
        );
    }
    detach_session_events(&mut subscribed_session, &mut sub_tokens);
}

fn choose_session(
    manager: &GlobalSystemMediaTransportControlsSessionManager,
    pinned_offset: isize,
) -> (Option<GlobalSystemMediaTransportControlsSession>, usize, usize) {
    let Ok(sessions) = manager.GetSessions() else {
        return (manager.GetCurrentSession().ok(), 1, 1);
    };
    let count = sessions.Size().unwrap_or(0) as usize;
    if count == 0 {
        return (None, 0, 0);
    }
    let mut list = Vec::with_capacity(count);
    for i in 0..count {
        if let Ok(s) = sessions.GetAt(i as u32) {
            list.push(s);
        }
    }
    if list.is_empty() {
        return (None, 0, 0);
    }

    // Prefer first actively playing session as base index.
    let base = list
        .iter()
        .position(|s| {
            s.GetPlaybackInfo()
                .and_then(|p| p.PlaybackStatus())
                .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
                .unwrap_or(false)
        })
        .unwrap_or(0);

    let len = list.len() as isize;
    let idx = ((base as isize + pinned_offset).rem_euclid(len)) as usize;
    (Some(list.swap_remove(idx)), idx + 1, count)
}

fn detach_session_events(
    subscribed: &mut Option<GlobalSystemMediaTransportControlsSession>,
    tokens: &mut Vec<windows::Foundation::EventRegistrationToken>,
) {
    if let Some(prev) = subscribed.take() {
        if let Some(&t) = tokens.first() {
            let _ = prev.RemovePlaybackInfoChanged(t);
        }
        if let Some(&t) = tokens.get(1) {
            let _ = prev.RemoveMediaPropertiesChanged(t);
        }
        if let Some(&t) = tokens.get(2) {
            let _ = prev.RemoveTimelinePropertiesChanged(t);
        }
    }
    tokens.clear();
}

fn ensure_session_events(
    session: &GlobalSystemMediaTransportControlsSession,
    subscribed: &mut Option<GlobalSystemMediaTransportControlsSession>,
    tokens: &mut Vec<windows::Foundation::EventRegistrationToken>,
    wake_tx: &Sender<MediaCommand>,
) {
    if let Some(ref cur) = subscribed {
        if cur == session {
            return;
        }
    }
    detach_session_events(subscribed, tokens);

    let tx1 = wake_tx.clone();
    if let Ok(t) = session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
        let _ = tx1.send(MediaCommand::Refresh);
        Ok(())
    })) {
        tokens.push(t);
    }
    let tx2 = wake_tx.clone();
    if let Ok(t) = session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
        let _ = tx2.send(MediaCommand::Refresh);
        Ok(())
    })) {
        tokens.push(t);
    }
    let tx3 = wake_tx.clone();
    if let Ok(t) = session.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
        let _ = tx3.send(MediaCommand::Refresh);
        Ok(())
    })) {
        tokens.push(t);
    }
    *subscribed = Some(session.clone());
}

#[allow(clippy::too_many_arguments)]
fn emit_snapshot(
    manager: &GlobalSystemMediaTransportControlsSessionManager,
    pinned_offset: isize,
    last_art_key: &mut String,
    last_art: &mut Option<AlbumArtBgra>,
    subscribed: &mut Option<GlobalSystemMediaTransportControlsSession>,
    sub_tokens: &mut Vec<windows::Foundation::EventRegistrationToken>,
    wake_tx: &Sender<MediaCommand>,
    start_instant: Instant,
    hwnd: HWND,
    upd_tx: &Sender<MediaUpdate>,
) -> (bool, bool) {
    let (session, idx, count) = choose_session(manager, pinned_offset);
    let Some(s) = session else {
        detach_session_events(subscribed, sub_tokens);
        let had_art = last_art.is_some();
        last_art_key.clear();
        *last_art = None;
        let _ = upd_tx.send(MediaUpdate {
            now_playing: NowPlaying::default(),
            art: None,
            art_changed: had_art,
        });
        unsafe {
            let _ = PostMessageW(hwnd, WM_APP_MEDIA_CHANGED, WPARAM(0), LPARAM(0));
        }
        return (false, false);
    };

    ensure_session_events(&s, subscribed, sub_tokens, wake_tx);

    let is_playing = s
        .GetPlaybackInfo()
        .and_then(|p| p.PlaybackStatus())
        .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
        .unwrap_or(false);

    let (title, artist, thumb) = s
        .TryGetMediaPropertiesAsync()
        .ok()
        .and_then(|op| op.get().ok())
        .map(|props| {
            let t = props.Title().map(|h| h.to_string_lossy()).unwrap_or_default();
            let a = props.Artist().map(|h| h.to_string_lossy()).unwrap_or_default();
            let th = props.Thumbnail().ok();
            (t, a, th)
        })
        .unwrap_or_default();

    let (pos_secs, dur_secs) = s
        .GetTimelineProperties()
        .ok()
        .map(|tl| {
            let start = tl.StartTime().map(|t| t.Duration).unwrap_or(0);
            let end = tl.EndTime().map(|t| t.Duration).unwrap_or(0);
            let pos = tl.Position().map(|t| t.Duration).unwrap_or(0);
            let dur = ((end - start).max(0) as f64) / 10_000_000.0;
            let cur = ((pos - start).max(0) as f64) / 10_000_000.0;
            (cur, dur)
        })
        .unwrap_or((0.0, 0.0));

    let art_key = format!("{title}|{artist}");
    let mut art_changed = false;
    if art_key != *last_art_key {
        *last_art_key = art_key;
        *last_art = thumb.as_ref().and_then(decode_thumbnail_bgra);
        art_changed = true;
    }

    let accent = last_art
        .as_ref()
        .map(|a| extract_dominant_accent(&a.bgra, a.width as usize, a.height as usize, (a.width * 4) as usize));

    let now_playing = NowPlaying {
        is_open: true,
        is_playing,
        title: if title.trim().is_empty() { "正在播放".into() } else { title },
        artist,
        position_secs: pos_secs,
        duration_secs: dur_secs,
        updated_at_ms: start_instant.elapsed().as_millis() as u64,
        session_index: idx,
        session_count: count,
        accent,
    };

    let _ = upd_tx.send(MediaUpdate {
        now_playing,
        art: if art_changed { last_art.clone() } else { None },
        art_changed,
    });
    unsafe {
        let _ = PostMessageW(hwnd, WM_APP_MEDIA_CHANGED, WPARAM(0), LPARAM(0));
    }
    (true, is_playing)
}

fn decode_thumbnail_bgra(thumb_ref: &IRandomAccessStreamReference) -> Option<AlbumArtBgra> {
    let stream = thumb_ref.OpenReadAsync().ok()?.get().ok()?;
    let size = stream.Size().ok()?.min(4 * 1024 * 1024) as u32;
    if size == 0 {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0).ok()?).ok()?;
    let loaded = reader.LoadAsync(size).ok()?.get().ok()? as usize;
    if loaded == 0 {
        return None;
    }
    let mut bytes = vec![0u8; loaded];
    reader.ReadBytes(&mut bytes).ok()?;

    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let wic_stream = factory.CreateStream().ok()?;
        wic_stream.InitializeFromMemory(&bytes).ok()?;
        let decoder = factory
            .CreateDecoderFromStream(&wic_stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let scaler = factory.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(&frame, 96, 96, WICBitmapInterpolationModeFant)
            .ok()?;
        let conv = factory.CreateFormatConverter().ok()?;
        conv.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
        .ok()?;
        let mut bgra = vec![0u8; 96 * 96 * 4];
        conv.CopyPixels(std::ptr::null(), 96 * 4, &mut bgra).ok()?;
        Some(AlbumArtBgra {
            width: 96,
            height: 96,
            bgra,
        })
    }
}
