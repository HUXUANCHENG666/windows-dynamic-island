use crate::platform::drag_throw::{DragFinish, DragThrowController};
use crate::platform::drop_target::{DropEvent, DropRegistration};
use crate::platform::monitors::{enumerate_monitors, monitor_at, resolve_monitor, MonitorDesc};
use crate::platform::occlusion::{
    clear_occlude_pending, evaluate_occlusion, running_window_processes, OcclusionWatcher,
};
use crate::platform::startup::{is_startup_enabled, load_settings, save_settings, set_startup_enabled};
use crate::platform::window::{update_hit_cache, HitTestCache};
use crate::render::cards::{render_island, EditField, HitRegion, MenuTab, RenderSnapshot, UiAction};
use crate::render::dcomp::Compositor;
use crate::services::audio::{AudioService, VolumeReading};
use crate::services::camera_svc::{CameraDeviceInfo, CameraEvent, CameraService};
use crate::services::clipboard_svc::{copy_files_to_clipboard, read_clipboard_text, set_clipboard_text};
use crate::services::live_translate_svc::{LivePhase, LiveTranslateEvent, LiveTranslateService};
use crate::services::media::{MediaCommand, MediaService};
use crate::services::notifications::NotificationService;
use crate::services::power_svc::{PowerAnnouncement, PowerService};
use crate::services::sysmon::SystemMonitorService;
use crate::services::translate_svc::TranslateService;
use island_core::clipboard::ClipboardHistoryStore;
use island_core::director::IslandDirector;
use island_core::geometry::{build_squircle, hit_pill, safe_radius, snap_dip, PixelRect, PointF, RectF};
use island_core::glow::{EdgeGlowKind, GlowPolicy};
use island_core::layout::{
    pill_offset, place_window, recall_dock, remember_dock, AmbientKind, DockAnchor, IslandMetrics,
    IslandMode,
};
use island_core::live_translate::CaptionChain;
use island_core::media::{NowPlaying, RgbColor};
use island_core::power::{EffectivePowerTier, PowerBudget, PowerEnvironment, PowerGovernor};
use island_core::settings::{
    normalize_process_name, AppSettings, IdleCapsuleStyle, IdleToolKind, IdleToolSlot,
    IdleToolsPolicy,
};
use island_core::shelf::ShelfStore;
use island_core::spring::{collapse_fade, expand_fade, LiquidBounce, Spring, SpringConfig};
use island_core::timer::{IslandTimer, TimerMode};
use island_core::touch::{PointerKind, TouchPolicy, TouchSwipeAction};
use island_core::translation::{
    TranslateApiKind, TranslateApiOptions, TranslateDirection, TranslatePolicy,
};
use std::mem::size_of;
use std::sync::mpsc::{self, Receiver};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{HWND, POINT, SYSTEMTIME};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::Graphics::Gdi::{CreatePolygonRgn, DeleteObject, SetWindowRgn, ALTERNATE};
use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    VK_BACK, VK_CONTROL, VK_ESCAPE, VK_LBUTTON, VK_RETURN, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, SetForegroundWindow, SetWindowLongPtrW,
    SetWindowPos, GWL_EXSTYLE, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOREDRAW, SWP_SHOWWINDOW,
    WS_EX_NOACTIVATE,
};

pub struct AppState {
    pub hwnd: HWND,
    pub start_instant: Instant,
    pub settings: AppSettings,
    pub startup_enabled: bool,
    pub monitors: Vec<MonitorDesc>,
    pub current_monitor: MonitorDesc,
    pub anchor: DockAnchor,

    pub director: IslandDirector,
    pub drag: DragThrowController,
    pub compositor: Compositor,

    sp_w: Spring,
    sp_h: Spring,
    sp_r: Spring,
    sp_n: Spring,
    sp_expand: Spring,
    sp_ambient: Spring,
    bounce: LiquidBounce,
    ambient_rgb: [f32; 3],
    light_rel: (f32, f32),
    interactive_gain: f32,
    wave_phase: f32,
    glow_phase: f32,

    audio: AudioService,
    vol_rx: Receiver<VolumeReading>,
    volume: VolumeReading,
    power_svc: PowerService,
    power_env: PowerEnvironment,
    power_budget: PowerBudget,
    battery_ann: Option<PowerAnnouncement>,
    charging_pulse_until_ms: u64,
    sysmon: SystemMonitorService,
    media_svc: MediaService,
    media: NowPlaying,
    art_bitmap: Option<ID2D1Bitmap>,
    audio_peak: f32,
    notify_svc: NotificationService,
    translate_svc: TranslateService,
    live_svc: LiveTranslateService,
    camera_svc: CameraService,
    drop_rx: Receiver<DropEvent>,
    _drop_reg: DropRegistration,
    _occlusion: OcclusionWatcher,

    timer: IslandTimer,
    shelf: ShelfStore,
    clipboard: ClipboardHistoryStore,
    toast_title: String,
    toast_body: String,

    // Clipboard Translation UI state
    tr_req_id: u64,
    tr_source: String,
    tr_result: Option<String>,
    tr_error: Option<String>,
    tr_busy: bool,
    tr_invited: bool,
    last_invite_text: Option<String>,

    // Live Audio Translate UI state
    live_phase: LivePhase,
    live_status: String,
    live_progress: Option<f32>,
    live_can_cancel: bool,
    captions: CaptionChain,
    resizing_live: Option<(POINT, f32, f32)>,

    // Inline API config editor state
    api_draft: TranslateApiOptions,
    api_edit_field: Option<EditField>,
    api_feedback: Option<String>,
    saved_foreground_hwnd: HWND,

    // Camera PiP UI state
    camera_bitmap: Option<ID2D1Bitmap>,
    camera_status: String,
    camera_devices: Vec<CameraDeviceInfo>,
    camera_active_index: usize,
    resizing_camera: Option<(POINT, f32, f32)>,

    menu_tab: MenuTab,
    scroll_offset: f32,
    hits: Vec<HitRegion>,
    hover_pt: Option<PointF>,
    pressed_pt: Option<PointF>,
    pressed_action: Option<UiAction>,
    seeking_bar: Option<RectF>,
    seeking_ratio: Option<f32>,
    last_blank_click_ms: u64,
    last_blank_click_pt: PointF,
    tracking_mouse_leave: bool,
    ext_lbutton_was_down: bool,
    ext_esc_was_down: bool,

    visible_tools: Vec<IdleToolKind>,
    tool_slots: Vec<IdleToolSlot>,
    running_apps: Vec<String>,
    suggested_app: Option<String>,
    working_set_mb: f32,
    last_mem_sample_ms: u64,

    clock_hm: String,
    clock_date: String,
    last_clock_key: (u16, u16, u16),
    win_origin_px: (i32, i32),
    host_w_dip: f32,
    host_h_dip: f32,
    last_rgn_key: Option<(i32, i32, i32, i32, i32)>,

    last_tick: Instant,
    pub dirty: bool,
    pub should_exit: bool,
}

impl AppState {
    pub fn new(hwnd: HWND) -> windows::core::Result<Self> {
        let start_instant = Instant::now();
        let mut settings = load_settings();
        let startup_enabled = is_startup_enabled();
        let monitors = enumerate_monitors();
        let current_monitor = resolve_monitor(&monitors, settings.monitor_device_name.as_deref())
            .cloned()
            .unwrap_or_else(|| MonitorDesc {
                device_name: "DISPLAY1".into(),
                label: "主显示器".into(),
                bounds: island_core::geometry::PixelRect::new(0, 0, 1920, 1080),
                work: island_core::geometry::PixelRect::new(0, 0, 1920, 1040),
                dpi_x: 96,
                is_primary: true,
            });
        let anchor = recall_dock(&settings.docks, &current_monitor.device_name);
        let orientation = anchor.orientation();
        let (host_w_dip, host_h_dip) = IslandMetrics::host_dip(orientation);
        let dpi_scale = current_monitor.dpi_scale();
        let win_w_px = (host_w_dip * dpi_scale).round() as i32;
        let win_h_px = (host_h_dip * dpi_scale).round() as i32;
        let placed = place_window(anchor, current_monitor.work, win_w_px, win_h_px);

        unsafe {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                placed.x,
                placed.y,
                placed.w,
                placed.h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }

        let compositor = Compositor::new(
            hwnd,
            placed.w.max(16) as u32,
            placed.h.max(16) as u32,
            dpi_scale,
            current_monitor.bounds,
        )?;

        let power_svc = PowerService::new();
        let pwr = power_svc.current();
        let power_env = PowerEnvironment {
            on_battery: pwr.has_battery && !pwr.on_ac,
            windows_power_saver: pwr.windows_power_saver,
            integrated_gpu: compositor.integrated_gpu,
            software_adapter: compositor.software_adapter,
        };
        let power_budget = PowerGovernor::resolve(settings.performance(), power_env);

        let (vol_tx, vol_rx) = mpsc::channel();
        let audio = AudioService::start(hwnd, vol_tx);
        let media_svc = MediaService::start(hwnd, start_instant);
        let notify_svc = NotificationService::start(hwnd, settings.notification_center);
        let translate_svc = TranslateService::start(hwnd);
        let live_svc = LiveTranslateService::new(hwnd, translate_svc.shared_cache());
        let camera_svc = CameraService::new(hwnd);
        let (drop_tx, drop_rx) = mpsc::channel();
        let drop_reg = DropRegistration::register(hwnd, drop_tx);
        let occlusion = OcclusionWatcher::start(hwnd);

        let mut timer = IslandTimer::new();
        let now_unix = now_unix_ms();
        timer.import(&settings.timer, now_unix);

        let mut director = IslandDirector::new();
        if settings.stealth {
            director.set_occluded(true);
        }
        if timer.pinned {
            director.set_ambient(AmbientKind::Timer);
        }

        let init_frame = if director.show_as_dot() {
            IslandMetrics::STEALTH_DOT
        } else {
            IslandMetrics::frame_for_custom(
                director.mode,
                director.expanded,
                orientation,
                settings.idle_capsule(),
                settings.live_translate_width,
                settings.live_translate_height,
                settings.camera_width,
                settings.camera_height,
            )
        };

        let tool_slots = IdleToolsPolicy::normalize(&mut settings);
        let visible_tools = tool_slots.iter().filter(|s| s.visible).map(|s| s.kind).collect();
        let api_draft = TranslateApiOptions::read_from(&settings, None);

        let mut state = Self {
            hwnd,
            start_instant,
            settings,
            startup_enabled,
            monitors,
            current_monitor,
            anchor,
            director,
            drag: DragThrowController::new(),
            compositor,
            sp_w: Spring::new(SpringConfig::ISLAND, init_frame.width),
            sp_h: Spring::new(SpringConfig::ISLAND, init_frame.height),
            sp_r: Spring::new(SpringConfig::ISLAND, init_frame.radius),
            sp_n: Spring::new(SpringConfig::ISLAND, init_frame.corner_n),
            sp_expand: Spring::new(SpringConfig::PRESENCE, 0.0),
            sp_ambient: Spring::new(SpringConfig::APPEAR, 0.0),
            bounce: LiquidBounce::new(),
            ambient_rgb: [
                RgbColor::DEFAULT_ACCENT.r as f32 / 255.0,
                RgbColor::DEFAULT_ACCENT.g as f32 / 255.0,
                RgbColor::DEFAULT_ACCENT.b as f32 / 255.0,
            ],
            light_rel: (-0.4, -0.8),
            interactive_gain: 0.0,
            wave_phase: 0.0,
            glow_phase: 0.0,
            audio,
            vol_rx,
            volume: VolumeReading { percent: 50, muted: false },
            power_svc,
            power_env,
            power_budget,
            battery_ann: None,
            charging_pulse_until_ms: 0,
            sysmon: SystemMonitorService::new(),
            media_svc,
            media: NowPlaying::default(),
            art_bitmap: None,
            audio_peak: 0.5,
            notify_svc,
            translate_svc,
            live_svc,
            camera_svc,
            drop_rx,
            _drop_reg: drop_reg,
            _occlusion: occlusion,
            timer,
            shelf: ShelfStore::default(),
            clipboard: ClipboardHistoryStore::default(),
            toast_title: String::new(),
            toast_body: String::new(),
            tr_req_id: 0,
            tr_source: String::new(),
            tr_result: None,
            tr_error: None,
            tr_busy: false,
            tr_invited: false,
            last_invite_text: None,
            live_phase: LivePhase::Off,
            live_status: "实时翻译未开启".into(),
            live_progress: None,
            live_can_cancel: false,
            captions: CaptionChain::default(),
            resizing_live: None,
            api_draft,
            api_edit_field: None,
            api_feedback: None,
            saved_foreground_hwnd: HWND::default(),
            camera_bitmap: None,
            camera_status: String::new(),
            camera_devices: Vec::new(),
            camera_active_index: 0,
            resizing_camera: None,
            menu_tab: MenuTab::Appearance,
            scroll_offset: 0.0,
            hits: Vec::with_capacity(64),
            hover_pt: None,
            pressed_pt: None,
            pressed_action: None,
            seeking_bar: None,
            seeking_ratio: None,
            last_blank_click_ms: 0,
            last_blank_click_pt: PointF::default(),
            tracking_mouse_leave: false,
            ext_lbutton_was_down: false,
            ext_esc_was_down: false,
            visible_tools,
            tool_slots,
            running_apps: Vec::new(),
            suggested_app: None,
            working_set_mb: read_working_set_mb(),
            last_mem_sample_ms: 0,
            clock_hm: String::new(),
            clock_date: String::new(),
            last_clock_key: (0, 0, 0),
            win_origin_px: (placed.x, placed.y),
            host_w_dip,
            host_h_dip,
            last_rgn_key: None,
            last_tick: Instant::now(),
            dirty: true,
            should_exit: false,
        };

        state.refresh_clock();
        state.recheck_occlusion();
        let init_pill = state.current_pill_rect();
        let init_rad = safe_radius(init_pill.w, init_pill.h, state.sp_r.value);
        state.sync_window_region(init_pill, init_rad, state.sp_n.value);
        state.sync_hit_cache();
        Ok(state)
    }

    /// Shapes the HWND Win32 region to the EXACT expanded/collapsed Squircle polygon (+ 5 DIP AA halo)
    /// so expanded `n=4.25–4.5` corners are NEVER chopped while collapsed states pass 100% of outside
    /// clicks cleanly through to underlying apps across all processes.
    fn sync_window_region(&mut self, pill: RectF, radius: f32, corner_n: f32) {
        let s = self.compositor.dpi_scale.max(0.5);
        let pad_dip = if self.director.show_as_dot() { 10.0 } else { 5.0 };
        let inflated = RectF::new(
            (pill.x - pad_dip).max(0.0),
            (pill.y - pad_dip).max(0.0),
            (pill.w + pad_dip * 2.0).min(self.host_w_dip),
            (pill.h + pad_dip * 2.0).min(self.host_h_dip),
        );
        let key = (
            (inflated.x * s).round() as i32,
            (inflated.y * s).round() as i32,
            (inflated.w * s).round() as i32,
            (inflated.h * s).round() as i32,
            ((radius + pad_dip) * 10.0).round() as i32 + ((corner_n * 10.0).round() as i32) * 10000,
        );
        if self.last_rgn_key == Some(key) {
            return;
        }
        let sq = build_squircle(inflated, radius + pad_dip, corner_n, 14);
        let max_x = self.compositor.swap_w as i32;
        let max_y = self.compositor.swap_h as i32;
        let pts: Vec<POINT> = sq
            .into_iter()
            .map(|pt| POINT {
                x: (pt.x * s).round().clamp(0.0, max_x as f32) as i32,
                y: (pt.y * s).round().clamp(0.0, max_y as f32) as i32,
            })
            .collect();
        if pts.len() < 3 {
            return;
        }
        unsafe {
            let hrgn = CreatePolygonRgn(&pts, ALTERNATE);
            if !hrgn.is_invalid() {
                if SetWindowRgn(self.hwnd, hrgn, false) != 0 {
                    // System now owns `hrgn` — do NOT call DeleteObject.
                    self.last_rgn_key = Some(key);
                } else {
                    let _ = DeleteObject(hrgn);
                }
            }
        }
    }

    fn sync_hit_cache(&self) {
        let pill = self.current_pill_rect();
        let radius = safe_radius(pill.w, pill.h, self.sp_r.value);
        update_hit_cache(HitTestCache {
            pill,
            radius,
            win_x: self.win_origin_px.0,
            win_y: self.win_origin_px.1,
            dpi_scale: self.compositor.dpi_scale,
            show_as_dot: self.director.show_as_dot(),
        });
    }

    pub fn now_ms(&self) -> u64 {
        self.start_instant.elapsed().as_millis() as u64
    }

    pub fn current_pill_rect(&self) -> RectF {
        let w = (self.sp_w.value * self.bounce.scale_x()).max(10.0);
        let h = (self.sp_h.value * self.bounce.scale_y()).max(10.0);
        let (x, y) = pill_offset(self.anchor, self.host_w_dip, self.host_h_dip, w, h);
        RectF::new(
            snap_dip(x, self.compositor.dpi_scale),
            snap_dip(y, self.compositor.dpi_scale),
            snap_dip(w, self.compositor.dpi_scale),
            snap_dip(h, self.compositor.dpi_scale),
        )
    }

    pub fn current_radius(&self) -> f32 {
        let pill = self.current_pill_rect();
        safe_radius(pill.w, pill.h, self.sp_r.value)
    }

    pub fn hit_test_screen(&self, screen_x: i32, screen_y: i32) -> bool {
        let dip = self.screen_to_dip(screen_x, screen_y);
        let pill = self.current_pill_rect();
        let rad = self.current_radius();
        let slop = if self.director.show_as_dot() {
            18.0
        } else {
            IslandMetrics::HIT_SLOP
        };
        hit_pill(dip.x, dip.y, pill, rad, slop)
    }

    fn screen_to_dip(&self, sx: i32, sy: i32) -> PointF {
        let scale = self.compositor.dpi_scale.max(0.5);
        PointF::new(
            (sx - self.win_origin_px.0) as f32 / scale,
            (sy - self.win_origin_px.1) as f32 / scale,
        )
    }

    fn client_px_to_dip(&self, cx: i32, cy: i32) -> PointF {
        let scale = self.compositor.dpi_scale.max(0.5);
        PointF::new(cx as f32 / scale, cy as f32 / scale)
    }

    fn update_ambient(&mut self) {
        let ambient = if self.media.is_open {
            AmbientKind::Media
        } else if self.timer.pinned {
            AmbientKind::Timer
        } else {
            AmbientKind::Idle
        };
        self.director.set_ambient(ambient);
    }

    fn current_edge_glow_kind(&self, now_ms: u64) -> EdgeGlowKind {
        if !self.settings.show_edge_glow || self.director.show_as_dot() {
            return EdgeGlowKind::None;
        }
        let pwr = self.power_svc.current();
        let low_batt = pwr.has_battery && !pwr.on_ac && pwr.percent.map(|p| p <= 15).unwrap_or(false);
        let focus_running = self.timer.mode == TimerMode::Countdown && self.timer.is_running();
        GlowPolicy::choose(
            self.director.file_drag_hover,
            now_ms < self.charging_pulse_until_ms,
            low_batt,
            focus_running,
            self.media.is_open && self.media.is_playing,
        )
    }

    fn is_stats_visible(&self) -> bool {
        if self.director.show_as_dot() {
            return false;
        }
        if self.director.mode == IslandMode::Idle {
            if self.director.expanded {
                return true;
            }
            return matches!(
                self.settings.idle_capsule(),
                IdleCapsuleStyle::Stats | IdleCapsuleStyle::ClockAndStats
            );
        }
        false
    }

    fn is_clock_visible(&self) -> bool {
        if self.director.show_as_dot() {
            return false;
        }
        if self.director.mode == IslandMode::Idle {
            if self.director.expanded {
                return true;
            }
            return matches!(
                self.settings.idle_capsule(),
                IdleCapsuleStyle::Clock | IdleCapsuleStyle::ClockAndStats
            );
        }
        false
    }

    fn refresh_clock(&mut self) -> bool {
        let st = local_time();
        let key = (st.wMonth, st.wDay, st.wHour * 60 + st.wMinute);
        if key == self.last_clock_key {
            return false;
        }
        self.last_clock_key = key;
        self.clock_hm = format!("{:02}:{:02}", st.wHour, st.wMinute);
        const WEEKDAYS: [&str; 7] = [
            "星期日", "星期一", "星期二", "星期三", "星期四", "星期五", "星期六",
        ];
        let wd = WEEKDAYS[(st.wDayOfWeek as usize) % 7];
        self.clock_date = format!("{}月{}日 {}", st.wMonth, st.wDay, wd);
        true
    }

    pub fn recheck_occlusion(&mut self) {
        clear_occlude_pending();
        if self.settings.stealth {
            self.director.set_occluded(true);
            self.stop_camera();
            self.dirty = true;
            return;
        }
        let chk = evaluate_occlusion(self.hwnd, self.current_monitor.bounds, &self.settings.hide_processes);
        if let Some(proc_name) = chk.foreign_process {
            if !self.settings.hide_processes.iter().any(|p| normalize_process_name(p) == proc_name) {
                self.suggested_app = Some(proc_name);
            }
        }
        let prev = self.director.occluded;
        self.director.set_occluded(chk.occluded);
        if self.director.occluded {
            self.stop_camera();
        }
        if prev != self.director.occluded {
            self.dirty = true;
        }
    }

    pub fn on_volume_event(&mut self) {
        let mut latest = None;
        while let Ok(v) = self.vol_rx.try_recv() {
            latest = Some(v);
        }
        if let Some(v) = latest {
            self.volume = v;
            let now = self.now_ms();
            self.director.push_notice(IslandMode::Volume, now, None);
            self.dirty = true;
        }
    }

    pub fn on_media_event(&mut self) {
        let mut latest = None;
        let mut new_art = None;
        let mut art_changed = false;
        while let Ok(upd) = self.media_svc.rx.try_recv() {
            if upd.art_changed {
                art_changed = true;
                new_art = upd.art;
            }
            latest = Some(upd.now_playing);
        }
        if art_changed {
            self.art_bitmap = new_art.and_then(|a| {
                self.compositor
                    .create_bitmap_bgra(a.width, a.height, &a.bgra)
                    .ok()
            });
            self.dirty = true;
        }
        if let Some(np) = latest {
            let playback_switched =
                np.is_open != self.media.is_open || np.is_playing != self.media.is_playing || np.title != self.media.title;
            self.media = np;
            self.update_ambient();
            if playback_switched && self.media.is_open && self.media.is_playing {
                self.director.notify_playback_changed();
            }
            self.dirty = true;
        }
    }

    pub fn on_drop_event(&mut self) {
        let now = self.now_ms();
        while let Ok(ev) = self.drop_rx.try_recv() {
            match ev {
                DropEvent::Hover(h) => {
                    self.director.set_file_drag_hover(h, now);
                    self.dirty = true;
                }
                DropEvent::Dropped(items) => {
                    self.director.set_file_drag_hover(false, now);
                    if !items.is_empty() {
                        self.shelf.add_range(items);
                        self.director.set_shelf(true);
                        self.scroll_offset = 0.0;
                    }
                    self.dirty = true;
                }
            }
        }
    }

    pub fn on_notification_event(&mut self) {
        let mut latest = None;
        while let Ok(n) = self.notify_svc.rx.try_recv() {
            latest = Some(n);
        }
        if let Some(n) = latest {
            self.toast_title = if n.title.is_empty() {
                n.app
            } else {
                format!("{} · {}", n.app, n.title)
            };
            self.toast_body = n.body;
            let now = self.now_ms();
            self.director.push_notice(IslandMode::Toast, now, Some(3800));
            self.dirty = true;
        }
    }

    pub fn on_clipboard_update(&mut self) {
        if let Some(text) = read_clipboard_text(self.hwnd) {
            self.refresh_clock();
            let recorded = self.clipboard.record(&text, self.clock_hm.clone());
            if recorded {
                if TranslatePolicy::should_invite(&text, self.last_invite_text.as_deref())
                    && !self.director.occluded
                    && !self.director.has_sticky_panel()
                {
                    self.last_invite_text = Some(text.clone());
                    self.tr_source = text;
                    self.tr_result = None;
                    self.tr_error = None;
                    self.tr_busy = false;
                    self.tr_invited = true;
                    let now = self.now_ms();
                    self.director.push_notice(IslandMode::Translate, now, Some(5200));
                }
                self.dirty = true;
            }
        }
    }

    pub fn on_translate_event(&mut self) {
        let mut updated = false;
        while let Ok(ev) = self.translate_svc.rx.try_recv() {
            if ev.request_id != self.tr_req_id {
                continue;
            }
            self.tr_busy = false;
            self.tr_invited = false;
            match ev.translated {
                Ok(text) => {
                    self.tr_result = Some(text);
                    self.tr_error = None;
                }
                Err(err) => {
                    self.tr_result = None;
                    self.tr_error = Some(err);
                }
            }
            updated = true;
        }
        if updated {
            self.dirty = true;
        }
    }

    pub fn on_live_translate_event(&mut self) {
        let mut updated = false;
        while let Ok(ev) = self.live_svc.rx.try_recv() {
            if !self.live_svc.is_running() {
                continue;
            }
            match ev {
                LiveTranslateEvent::Status {
                    phase,
                    message,
                    progress,
                    can_cancel,
                } => {
                    self.live_phase = phase;
                    self.live_status = message;
                    self.live_progress = progress;
                    self.live_can_cancel = can_cancel;
                    updated = true;
                }
                LiveTranslateEvent::Transcript {
                    utterance_id,
                    text,
                    is_final,
                } => {
                    self.captions.upsert_source(utterance_id, text, is_final);
                    updated = true;
                }
                LiveTranslateEvent::Translation { utterance_id, text } => {
                    self.captions.set_translation(utterance_id, text);
                    updated = true;
                }
            }
        }
        if updated {
            self.dirty = true;
        }
    }

    pub fn on_camera_event(&mut self) {
        let mut latest_frame: Option<(u32, u32, Vec<u8>)> = None;
        let mut latest_err: Option<String> = None;
        let mut devices_upd: Option<(Vec<CameraDeviceInfo>, usize)> = None;
        while let Ok(ev) = self.camera_svc.rx.try_recv() {
            match ev {
                CameraEvent::Devices {
                    devices,
                    active_index,
                } => {
                    devices_upd = Some((devices, active_index));
                }
                CameraEvent::Frame { width, height, bgra } => {
                    latest_frame = Some((width, height, bgra));
                    latest_err = None;
                }
                CameraEvent::Error(e) => {
                    latest_err = Some(e);
                }
            }
        }
        if !self.camera_svc.is_running() || !self.director.camera_open {
            return;
        }
        if let Some((devices, active_idx)) = devices_upd {
            self.camera_devices = devices;
            self.camera_active_index = active_idx;
            if let Some(dev) = self.camera_devices.get(active_idx) {
                if self.settings.camera_device_id.as_deref() != Some(dev.id.as_str()) {
                    self.settings.camera_device_id = Some(dev.id.clone());
                    save_settings(&self.settings);
                }
            }
            self.dirty = true;
        }
        if let Some((w, h, bgra)) = latest_frame {
            self.compositor
                .upload_bitmap_bgra(&mut self.camera_bitmap, w, h, &bgra);
            self.camera_status.clear();
            self.dirty = true;
        } else if let Some(err) = latest_err {
            self.camera_bitmap = None;
            self.camera_status = err;
            self.dirty = true;
        }
    }

    pub fn on_char_input(&mut self, ch: char) {
        let Some(field) = self.api_edit_field else {
            return;
        };
        if ch < ' ' || ch == '\u{7f}' {
            return;
        }
        let target = self.api_draft_field_mut(field);
        if target.chars().count() < 512 {
            target.push(ch);
            self.api_feedback = None;
            self.dirty = true;
        }
    }

    pub fn on_key_down(&mut self, vk: u16) {
        let Some(field) = self.api_edit_field else {
            return;
        };
        if vk == VK_BACK.0 {
            self.api_draft_field_mut(field).pop();
            self.api_feedback = None;
            self.dirty = true;
        } else if vk == VK_RETURN.0 {
            self.save_api_draft();
            self.end_text_edit(true);
            self.dirty = true;
        } else if vk == VK_ESCAPE.0 {
            self.end_text_edit(true);
            self.dirty = true;
        } else if vk == VK_V.0 {
            let ctrl = unsafe { (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 };
            if ctrl {
                self.paste_into_edit_field(field);
                self.dirty = true;
            }
        }
    }

    pub fn on_power_broadcast(&mut self) {
        let (reading, ann) = self.power_svc.on_power_event();
        self.power_env.on_battery = reading.has_battery && !reading.on_ac;
        self.power_env.windows_power_saver = reading.windows_power_saver;
        self.power_budget = PowerGovernor::resolve(self.settings.performance(), self.power_env);

        if let Some(a) = ann {
            let now = self.now_ms();
            if a.charging {
                self.charging_pulse_until_ms = now + 4500;
            }
            self.battery_ann = Some(a);
            self.director.push_notice(IslandMode::Battery, now, None);
        }
        self.dirty = true;
    }

    pub fn on_display_or_dpi_change(&mut self) {
        self.monitors = enumerate_monitors();
        if let Some(m) = resolve_monitor(&self.monitors, self.settings.monitor_device_name.as_deref()).cloned() {
            self.current_monitor = m;
        }
        self.anchor = recall_dock(&self.settings.docks, &self.current_monitor.device_name);
        self.apply_host_placement(false);
        self.dirty = true;
    }

    pub fn handle_cli_payload(&mut self, raw: &str) {
        let parts: Vec<&str> = raw.split('\u{1f}').collect();
        if parts.is_empty() {
            return;
        }
        let now = self.now_ms();
        match parts[0] {
            "activate" => {
                if self.director.show_as_dot() {
                    self.open_menu_tab(MenuTab::Appearance, false);
                } else {
                    self.director.click();
                }
                self.dirty = true;
            }
            "toast" => {
                self.toast_title = parts.get(1).copied().unwrap_or("灵动岛").to_string();
                self.toast_body = parts.get(2).copied().unwrap_or("").to_string();
                self.director.push_notice(IslandMode::Toast, now, Some(3600));
                self.dirty = true;
            }
            "timer_stopwatch" => {
                let unix = now_unix_ms();
                self.timer.set_mode(TimerMode::Stopwatch, unix);
                self.timer.start(unix);
                self.save_timer();
                self.update_ambient();
                self.director.click();
                self.dirty = true;
            }
            "timer_countdown" => {
                let mins = parts.get(1).and_then(|s| s.parse::<f64>().ok()).unwrap_or(25.0);
                let unix = now_unix_ms();
                self.timer.set_countdown_minutes(mins);
                self.timer.start(unix);
                self.save_timer();
                self.update_ambient();
                self.director.click();
                self.dirty = true;
            }
            _ => {}
        }
    }

    // ---- Pointer & Gesture Input ----

    pub fn on_mouse_move(&mut self, cx_px: i32, cy_px: i32, extra_info: usize) {
        let kind = TouchPolicy::classify_extra_info(extra_info);
        if !self.tracking_mouse_leave && kind == PointerKind::Mouse {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut tme);
            }
            self.tracking_mouse_leave = true;
        }

        let pt = self.client_px_to_dip(cx_px, cy_px);
        if let Some((orig, start_w, start_h)) = self.resizing_camera {
            let mut cur = POINT::default();
            if unsafe { GetCursorPos(&mut cur).is_ok() } {
                let scale = self.compositor.dpi_scale.max(0.5);
                let dx = (cur.x - orig.x) as f32 / scale;
                let dy = (cur.y - orig.y) as f32 / scale;
                let (w_mult, h_mult) = match self.anchor {
                    DockAnchor::TopCenter => (2.0, 1.0),
                    DockAnchor::TopRight | DockAnchor::RightCenter => (-1.0, 1.0),
                    DockAnchor::BottomCenter => (2.0, -1.0),
                    DockAnchor::BottomLeft => (1.0, -1.0),
                    DockAnchor::BottomRight => (-1.0, -1.0),
                    _ => (1.0, 1.0),
                };
                let new_w = (start_w + dx * w_mult).clamp(220.0, 960.0);
                let new_h = (start_h + dy * h_mult).clamp(160.0, 640.0);
                self.settings.camera_width = new_w;
                self.settings.camera_height = new_h;
                self.sp_w.value = new_w;
                self.sp_w.target = new_w;
                self.sp_w.velocity = 0.0;
                self.sp_h.value = new_h;
                self.sp_h.target = new_h;
                self.sp_h.velocity = 0.0;
                if new_w + 48.0 > self.host_w_dip || new_h + 40.0 > self.host_h_dip {
                    self.ensure_host_size_with_headroom(160.0, 100.0);
                }
                self.dirty = true;
            }
            return;
        }
        if let Some((orig, start_w, start_h)) = self.resizing_live {
            let mut cur = POINT::default();
            if unsafe { GetCursorPos(&mut cur).is_ok() } {
                let scale = self.compositor.dpi_scale.max(0.5);
                let dx = (cur.x - orig.x) as f32 / scale;
                let dy = (cur.y - orig.y) as f32 / scale;
                let w_mult = match self.anchor {
                    DockAnchor::TopCenter | DockAnchor::BottomCenter => 2.0,
                    _ => 1.0,
                };
                let new_w = (start_w + dx * w_mult).clamp(380.0, 1120.0);
                let new_h = (start_h + dy).clamp(150.0, 560.0);
                self.settings.live_translate_width = new_w;
                self.settings.live_translate_height = new_h;
                self.sp_w.value = new_w;
                self.sp_w.target = new_w;
                self.sp_w.velocity = 0.0;
                self.sp_h.value = new_h;
                self.sp_h.target = new_h;
                self.sp_h.velocity = 0.0;
                if new_w + 48.0 > self.host_w_dip || new_h + 40.0 > self.host_h_dip {
                    self.ensure_host_size_with_headroom(160.0, 96.0);
                }
                self.dirty = true;
            }
            return;
        }
        if let Some(bar) = self.seeking_bar {
            let ratio = ((pt.x - bar.x) / bar.w.max(1.0)).clamp(0.0, 1.0);
            self.seeking_ratio = Some(ratio);
            self.dirty = true;
            return;
        }

        if self.drag.is_armed() {
            self.drag.on_move(self.anchor, self.director.mode, self.compositor.dpi_scale);
            if self.drag.is_dragging() {
                self.pressed_action = None;
                self.pressed_pt = None;
                self.dirty = true;
            }
            return;
        }

        if kind == PointerKind::Mouse && !self.director.pointer_inside {
            let now = self.now_ms();
            self.director.pointer_entered(now);
            self.dirty = true;
        }

        if self.hover_pt != Some(pt) {
            self.hover_pt = Some(pt);
            if self.director.expanded || self.settings.skin().is_translucent() {
                self.dirty = true;
            }
        }
    }

    pub fn on_mouse_leave(&mut self) {
        self.tracking_mouse_leave = false;
        self.hover_pt = None;
        if self.drag.is_armed()
            || self.seeking_bar.is_some()
            || self.resizing_live.is_some()
            || self.resizing_camera.is_some()
        {
            return;
        }
        let now = self.now_ms();
        self.director.pointer_exited(now);
        self.dirty = true;
    }

    pub fn on_lbutton_down(&mut self, cx_px: i32, cy_px: i32, extra_info: usize) {
        let pt = self.client_px_to_dip(cx_px, cy_px);
        let kind = TouchPolicy::classify_extra_info(extra_info);
        self.pressed_pt = Some(pt);

        if let Some(hit) = self.find_hit(pt) {
            if hit.action == UiAction::CameraResizeGrip {
                let mut cur = POINT::default();
                let _ = unsafe { GetCursorPos(&mut cur) };
                self.resizing_camera = Some((
                    cur,
                    self.settings.camera_width,
                    self.settings.camera_height,
                ));
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.dirty = true;
                return;
            }
            if hit.action == UiAction::LiveResizeGrip {
                let mut cur = POINT::default();
                let _ = unsafe { GetCursorPos(&mut cur) };
                self.resizing_live = Some((
                    cur,
                    self.settings.live_translate_width,
                    self.settings.live_translate_height,
                ));
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.dirty = true;
                return;
            }
            if let UiAction::MediaSeekBar(bar) = hit.action {
                let ratio = ((pt.x - bar.x) / bar.w.max(1.0)).clamp(0.0, 1.0);
                self.seeking_bar = Some(bar);
                self.seeking_ratio = Some(ratio);
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.dirty = true;
                return;
            }
            if !matches!(
                hit.action,
                UiAction::FocusEditField(_) | UiAction::PasteEditField(_) | UiAction::SaveTranslateApi
            ) {
                self.end_text_edit(false);
            }
            self.pressed_action = Some(hit.action);
            self.dirty = true;
            return;
        }
        self.end_text_edit(false);

        self.pressed_action = None;
        let allow_long_press = !self.director.quick_menu_open;
        self.drag.arm(
            self.hwnd,
            kind,
            allow_long_press,
            self.director.expanded,
            self.director.mode,
        );
        self.dirty = true;
    }

    pub fn on_lbutton_up(&mut self, cx_px: i32, cy_px: i32, extra_info: usize) {
        let pt = self.client_px_to_dip(cx_px, cy_px);
        let kind = TouchPolicy::classify_extra_info(extra_info);
        self.pressed_pt = None;

        if self.resizing_camera.take().is_some() {
            unsafe {
                let _ = ReleaseCapture();
            }
            save_settings(&self.settings);
            self.ensure_host_size();
            self.dirty = true;
            return;
        }

        if self.resizing_live.take().is_some() {
            unsafe {
                let _ = ReleaseCapture();
            }
            save_settings(&self.settings);
            self.ensure_host_size();
            self.dirty = true;
            return;
        }

        if let Some(bar) = self.seeking_bar.take() {
            unsafe {
                let _ = ReleaseCapture();
            }
            let ratio = ((pt.x - bar.x) / bar.w.max(1.0)).clamp(0.0, 1.0);
            self.seeking_ratio = None;
            if self.media.duration_secs > 0.5 {
                let target_secs = ratio as f64 * self.media.duration_secs;
                self.media.position_secs = target_secs;
                self.media.updated_at_ms = self.now_ms();
                self.media_svc.send(MediaCommand::SeekSecs(target_secs));
            }
            self.dirty = true;
            return;
        }

        if let Some(act) = self.pressed_action.take() {
            if let Some(hit) = self.find_hit(pt) {
                if hit.action == act {
                    self.dispatch_action(act);
                }
            }
            self.dirty = true;
            return;
        }

        if self.drag.is_armed() {
            let pill = self.current_pill_rect();
            let s = self.compositor.dpi_scale;
            let center_off = ((pill.x + pill.w * 0.5) * s, (pill.y + pill.h * 0.5) * s);
            let half_px = (pill.w * 0.5 * s, pill.h * 0.5 * s);
            let win_size = (self.compositor.swap_w as i32, self.compositor.swap_h as i32);
            let finish = self.drag.finish(self.win_origin_px, win_size, center_off, half_px, &self.monitors);
            match finish {
                DragFinish::Click => {
                    let now = self.now_ms();
                    if self.director.can_toggle_home_view()
                        && TouchPolicy::is_double_click(
                            self.last_blank_click_ms,
                            self.last_blank_click_pt.x,
                            self.last_blank_click_pt.y,
                            now,
                            pt.x,
                            pt.y,
                            1.0,
                        )
                    {
                        self.last_blank_click_ms = 0;
                        self.director.toggle_home_view();
                    } else {
                        self.last_blank_click_ms = now;
                        self.last_blank_click_pt = pt;
                        if kind == PointerKind::Touch {
                            self.director.tap();
                        } else {
                            self.director.click();
                        }
                    }
                }
                DragFinish::Swipe(action) => match action {
                    TouchSwipeAction::Collapse => self.director.collapse_now(),
                    TouchSwipeAction::MediaNext => self.media_svc.send(MediaCommand::Next),
                    TouchSwipeAction::MediaPrevious => self.media_svc.send(MediaCommand::Previous),
                    TouchSwipeAction::None => {}
                },
                DragFinish::Snapped { anchor, monitor_device } => {
                    self.apply_snap_result(anchor, monitor_device);
                }
                DragFinish::None => {}
            }
            self.dirty = true;
        }
    }

    pub fn on_lbutton_dblclk(&mut self, cx_px: i32, cy_px: i32) {
        let pt = self.client_px_to_dip(cx_px, cy_px);
        if self.find_hit(pt).is_some() {
            return;
        }
        if self.director.toggle_home_view() {
            self.drag.cancel_arm();
            self.last_blank_click_ms = 0;
            self.dirty = true;
        }
    }

    pub fn on_rbutton_up(&mut self) {
        self.drag.cancel_arm();
        self.end_text_edit(true);
        if self.director.quick_menu_open {
            if self.live_svc.is_running() {
                self.director.set_live_translate(true);
                self.ensure_host_size();
            } else {
                self.director.set_quick_menu(false, true);
            }
        } else {
            self.open_menu_tab(MenuTab::Appearance, false);
        }
        self.dirty = true;
    }

    pub fn on_capture_changed(&mut self) {
        self.drag.cancel_arm();
        self.resizing_live = None;
        self.resizing_camera = None;
        self.seeking_bar = None;
        self.seeking_ratio = None;
        self.pressed_pt = None;
        self.pressed_action = None;
        self.dirty = true;
    }

    pub fn on_mouse_wheel(&mut self, delta: i16) {
        if delta == 0 {
            return;
        }
        match self.director.mode {
            IslandMode::QuickMenu | IslandMode::Shelf | IslandMode::ClipboardHistory => {
                let step = if delta > 0 { -34.0 } else { 34.0 };
                let max_scroll = self.max_scroll_for_mode();
                self.scroll_offset = (self.scroll_offset + step).clamp(0.0, max_scroll);
                self.dirty = true;
            }
            IslandMode::LiveTranslate => {
                // LiveTranslate pins newest at bottom (scroll_offset = 0); scroll up looks back.
                let step = if delta > 0 { 38.0 } else { -38.0 };
                let max_scroll = self.max_scroll_for_mode();
                self.scroll_offset = (self.scroll_offset + step).clamp(0.0, max_scroll);
                self.dirty = true;
            }
            _ => {
                let steps = if delta > 0 { 1 } else { -1 };
                self.audio.step_volume(steps);
            }
        }
    }

    fn max_scroll_for_mode(&self) -> f32 {
        match self.director.mode {
            IslandMode::Shelf => {
                let content = self.shelf.len() as f32 * 50.0;
                (content - 170.0).max(0.0)
            }
            IslandMode::ClipboardHistory => {
                let content = self.clipboard.len() as f32 * 50.0;
                (content - 175.0).max(0.0)
            }
            IslandMode::LiveTranslate => {
                let content = self.captions.entries().len() as f32 * 52.0;
                let viewport = (self.settings.live_translate_height - 90.0).max(60.0);
                (content - viewport).max(0.0)
            }
            IslandMode::QuickMenu => match self.menu_tab {
                MenuTab::Appearance => 130.0,
                MenuTab::Tools => 110.0,
                MenuTab::Translate => 260.0,
                MenuTab::Privacy => 240.0,
                MenuTab::Power => 40.0,
            },
            _ => 0.0,
        }
    }

    fn find_hit(&self, pt: PointF) -> Option<HitRegion> {
        self.hits
            .iter()
            .rev()
            .find(|h| h.rect.contains(pt.x, pt.y))
            .cloned()
    }

    fn open_menu_tab(&mut self, tab: MenuTab, from_touch: bool) {
        self.stop_camera();
        self.end_text_edit(false);
        self.menu_tab = tab;
        self.scroll_offset = 0.0;
        if tab == MenuTab::Translate {
            self.api_draft = TranslateApiOptions::read_from(&self.settings, None);
            self.api_feedback = None;
        }
        if tab == MenuTab::Privacy {
            self.running_apps = running_window_processes(&self.settings.hide_processes);
        }
        if tab == MenuTab::Power {
            self.working_set_mb = read_working_set_mb();
        }
        if from_touch {
            self.director.touch_session = true;
        }
        self.director.set_quick_menu(true, false);
        self.ensure_host_size();
        self.ext_lbutton_was_down = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
        self.ext_esc_was_down = false;
    }

    fn dispatch_action(&mut self, action: UiAction) {
        let unix = now_unix_ms();
        match action {
            UiAction::OpenMenu => self.open_menu_tab(MenuTab::Appearance, self.director.touch_session),
            UiAction::CloseMenu => {
                self.end_text_edit(true);
                if self.live_svc.is_running() {
                    self.director.set_live_translate(true);
                    self.ensure_host_size();
                } else {
                    self.director.set_quick_menu(false, false);
                }
            }
            UiAction::ExitApp => {
                self.end_text_edit(false);
                self.stop_camera();
                self.live_svc.stop();
                self.save_timer();
                save_settings(&self.settings);
                self.should_exit = true;
            }
            UiAction::SwitchTab(tab) => {
                self.end_text_edit(false);
                self.menu_tab = tab;
                self.scroll_offset = 0.0;
                if tab == MenuTab::Translate {
                    self.api_draft = TranslateApiOptions::read_from(&self.settings, None);
                    self.api_feedback = None;
                } else if tab == MenuTab::Privacy {
                    self.running_apps = running_window_processes(&self.settings.hide_processes);
                } else if tab == MenuTab::Power {
                    self.working_set_mb = read_working_set_mb();
                }
            }
            UiAction::SetSkin(skin) => {
                self.settings.set_skin(skin);
                save_settings(&self.settings);
            }
            UiAction::SetPerformance(prof) => {
                self.settings.set_performance(prof);
                self.power_budget = PowerGovernor::resolve(prof, self.power_env);
                save_settings(&self.settings);
            }
            UiAction::SetIdleCapsule(style) => {
                self.settings.set_idle_capsule(style);
                save_settings(&self.settings);
            }
            UiAction::ToggleAmbientGlow => {
                self.settings.show_ambient_glow = !self.settings.show_ambient_glow;
                save_settings(&self.settings);
            }
            UiAction::ToggleEdgeGlow => {
                self.settings.show_edge_glow = !self.settings.show_edge_glow;
                save_settings(&self.settings);
            }
            UiAction::ToggleStartup => {
                self.startup_enabled = !self.startup_enabled;
                set_startup_enabled(self.startup_enabled);
            }
            UiAction::SelectMonitor(dev) => {
                self.settings.monitor_device_name = dev;
                save_settings(&self.settings);
                self.on_display_or_dpi_change();
            }
            UiAction::SetDock(anchor) => {
                self.anchor = anchor;
                remember_dock(&mut self.settings.docks, &self.current_monitor.device_name, anchor);
                save_settings(&self.settings);
                self.apply_host_placement(true);
            }
            UiAction::OpenTool(kind) => {
                self.end_text_edit(false);
                self.director.set_quick_menu(false, false);
                match kind {
                    IdleToolKind::Stopwatch => {
                        self.stop_camera();
                        self.timer.set_mode(TimerMode::Stopwatch, unix);
                        self.timer.pinned = true;
                        self.save_timer();
                        self.update_ambient();
                        self.director.clear_home_preference();
                        self.director.mode = IslandMode::Timer;
                        self.director.expanded = true;
                    }
                    IdleToolKind::Focus => {
                        self.stop_camera();
                        self.timer.set_mode(TimerMode::Countdown, unix);
                        self.timer.pinned = true;
                        self.save_timer();
                        self.update_ambient();
                        self.director.clear_home_preference();
                        self.director.mode = IslandMode::Timer;
                        self.director.expanded = true;
                    }
                    IdleToolKind::Camera => {
                        self.start_camera();
                    }
                    IdleToolKind::Translate => {
                        self.stop_camera();
                        if self.live_svc.is_running() {
                            self.director.set_live_translate(true);
                            self.ensure_host_size();
                        } else {
                            self.start_live_translate();
                        }
                    }
                    IdleToolKind::Shelf => {
                        self.stop_camera();
                        self.scroll_offset = 0.0;
                        self.director.set_shelf(true);
                    }
                    IdleToolKind::Clipboard => {
                        self.stop_camera();
                        self.scroll_offset = 0.0;
                        self.director.set_clipboard_history(true);
                    }
                }
            }
            UiAction::ToggleToolVisible(kind) => {
                let cur_vis = self.tool_slots.iter().find(|s| s.kind == kind).map(|s| s.visible).unwrap_or(true);
                self.tool_slots = IdleToolsPolicy::set_visible(&mut self.settings, kind, !cur_vis);
                self.visible_tools = self.tool_slots.iter().filter(|s| s.visible).map(|s| s.kind).collect();
                save_settings(&self.settings);
            }
            UiAction::MoveTool(kind, delta) => {
                self.tool_slots = IdleToolsPolicy::move_tool(&mut self.settings, kind, delta);
                self.visible_tools = self.tool_slots.iter().filter(|s| s.visible).map(|s| s.kind).collect();
                save_settings(&self.settings);
            }
            UiAction::ResetTools => {
                self.tool_slots = IdleToolsPolicy::reset(&mut self.settings);
                self.visible_tools = self.tool_slots.iter().filter(|s| s.visible).map(|s| s.kind).collect();
                save_settings(&self.settings);
            }
            UiAction::ToggleNotifications => {
                self.settings.notification_center = !self.settings.notification_center;
                self.notify_svc.set_enabled(self.settings.notification_center);
                save_settings(&self.settings);
            }
            UiAction::ToggleStealth => {
                self.settings.stealth = !self.settings.stealth;
                save_settings(&self.settings);
                if self.settings.stealth {
                    self.end_text_edit(false);
                    self.stop_camera();
                    self.director.set_quick_menu(false, true);
                    self.director.set_occluded(true);
                } else {
                    self.director.set_occluded(false);
                    self.recheck_occlusion();
                }
            }
            UiAction::AddHideProcess(p) => {
                let norm = normalize_process_name(&p);
                if !norm.is_empty() && !self.settings.hide_processes.iter().any(|x| normalize_process_name(x) == norm) {
                    self.settings.hide_processes.push(norm);
                    save_settings(&self.settings);
                    self.running_apps = running_window_processes(&self.settings.hide_processes);
                    if self.suggested_app.as_deref() == Some(p.as_str()) {
                        self.suggested_app = None;
                    }
                }
            }
            UiAction::RemoveHideProcess(p) => {
                let norm = normalize_process_name(&p);
                self.settings.hide_processes.retain(|x| normalize_process_name(x) != norm);
                save_settings(&self.settings);
                self.running_apps = running_window_processes(&self.settings.hide_processes);
            }
            UiAction::RefreshRunningApps => {
                self.running_apps = running_window_processes(&self.settings.hide_processes);
            }
            UiAction::MediaPrev => self.media_svc.send(MediaCommand::Previous),
            UiAction::MediaPlayPause => self.media_svc.send(MediaCommand::Toggle),
            UiAction::MediaNext => self.media_svc.send(MediaCommand::Next),
            UiAction::MediaPrevSession => self.media_svc.send(MediaCommand::SelectRelative(-1)),
            UiAction::MediaNextSession => self.media_svc.send(MediaCommand::SelectRelative(1)),
            UiAction::MediaSeekBar(_) => {}
            UiAction::TimerToggle => {
                self.timer.toggle(unix);
                self.save_timer();
                self.update_ambient();
            }
            UiAction::TimerReset => {
                self.timer.reset();
                self.save_timer();
                self.update_ambient();
            }
            UiAction::TimerMinus => {
                self.timer.add_minutes(-5.0);
                self.save_timer();
            }
            UiAction::TimerPlus => {
                self.timer.add_minutes(5.0);
                self.save_timer();
            }
            UiAction::TimerSetMode(m) => {
                self.timer.set_mode(m, unix);
                self.timer.pinned = true;
                self.save_timer();
                self.update_ambient();
            }
            UiAction::ShelfCopyAll => {
                let paths: Vec<String> = self.shelf.items().iter().map(|i| i.full_path.clone()).collect();
                if copy_files_to_clipboard(self.hwnd, &paths) {
                    self.push_toast("文件暂存", format!("已复制 {} 个文件到剪贴板", paths.len()));
                }
            }
            UiAction::ShelfClear => {
                self.shelf.clear();
                self.scroll_offset = 0.0;
            }
            UiAction::ShelfClose => self.director.set_shelf(false),
            UiAction::ShelfCopyOne(path) => {
                if copy_files_to_clipboard(self.hwnd, std::slice::from_ref(&path)) {
                    let name = std::path::Path::new(&path)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or(path);
                    self.push_toast("文件暂存", format!("已复制：{name}"));
                }
            }
            UiAction::ShelfRemove(path) => {
                self.shelf.remove(&path);
            }
            UiAction::ClipboardClear => {
                self.clipboard.clear();
                self.scroll_offset = 0.0;
            }
            UiAction::ClipboardClose => self.director.set_clipboard_history(false),
            UiAction::ClipboardCopy(id) => {
                if let Some(entry) = self.clipboard.entries().iter().find(|e| e.id == id).cloned() {
                    self.clipboard.suppress_next(entry.text.clone());
                    if set_clipboard_text(self.hwnd, &entry.text) {
                        self.push_toast("剪贴板", "已重新复制到系统剪贴板");
                    }
                }
            }
            UiAction::ClipboardTranslate(id) => {
                if let Some(entry) = self.clipboard.entries().iter().find(|e| e.id == id).cloned() {
                    self.begin_translate_text(entry.text);
                }
            }
            UiAction::ClipboardRemove(id) => {
                self.clipboard.remove(id);
            }
            UiAction::TranslateConfirm => {
                let src = self.tr_source.clone();
                if !src.trim().is_empty() {
                    self.begin_translate_text(src);
                }
            }
            UiAction::TranslateCopyResult => {
                if let Some(res) = self.tr_result.clone() {
                    self.clipboard.suppress_next(res.clone());
                    if set_clipboard_text(self.hwnd, &res) {
                        self.push_toast("剪贴板翻译", "译文已复制到剪贴板");
                    }
                }
            }
            UiAction::TranslateCycleDirection => {
                let next = TranslateDirection::parse(&self.settings.translate_direction).next();
                self.settings.translate_direction = next.as_setting().to_string();
                save_settings(&self.settings);
                if !self.tr_invited && !self.tr_source.trim().is_empty() {
                    let src = self.tr_source.clone();
                    self.begin_translate_text(src);
                }
            }
            UiAction::TranslateClose => {
                self.tr_invited = false;
                self.tr_busy = false;
                self.director.set_translate(false);
            }
            UiAction::TranslateCurrentClipboard => {
                self.end_text_edit(false);
                if let Some(text) = read_clipboard_text(self.hwnd) {
                    if !text.trim().is_empty() {
                        self.begin_translate_text(text);
                    } else {
                        self.open_empty_translate();
                    }
                } else {
                    self.open_empty_translate();
                }
            }
            UiAction::LiveToggle => {
                if self.live_svc.is_running() {
                    self.stop_live_translate();
                } else {
                    self.start_live_translate();
                }
            }
            UiAction::LiveStopOrCancel => {
                self.stop_live_translate();
            }
            UiAction::LiveClearCaptions => {
                self.captions.clear();
                self.scroll_offset = 0.0;
            }
            UiAction::LiveSetSourceLang(lang) => {
                self.settings.live_source_language = lang;
                save_settings(&self.settings);
                if self.live_svc.is_running() {
                    self.start_live_translate();
                }
            }
            UiAction::LiveSetTargetLang(lang) => {
                self.settings.live_target_language = lang;
                save_settings(&self.settings);
                if self.live_svc.is_running() {
                    self.start_live_translate();
                }
            }
            UiAction::LiveResizeGrip => {}
            UiAction::SetTranslateDirection(dir) => {
                self.settings.translate_direction = dir.as_setting().to_string();
                save_settings(&self.settings);
            }
            UiAction::SelectTranslateApi(kind) => {
                self.end_text_edit(false);
                self.api_draft = TranslateApiOptions::read_from(&self.settings, Some(kind));
                self.api_feedback = None;
                if kind == TranslateApiKind::Default {
                    self.api_draft.save_to(&mut self.settings);
                    save_settings(&self.settings);
                    self.api_feedback = Some("已切换至 MyMemory 默认接口".into());
                }
            }
            UiAction::FocusEditField(field) => {
                self.begin_text_edit(field);
            }
            UiAction::PasteEditField(field) => {
                self.paste_into_edit_field(field);
            }
            UiAction::SaveTranslateApi => {
                self.end_text_edit(false);
                self.save_api_draft();
            }
            UiAction::CameraSwitchNext => {
                if self.camera_devices.len() > 1 {
                    let next_idx = (self.camera_active_index + 1) % self.camera_devices.len();
                    let next = self.camera_devices[next_idx].clone();
                    self.camera_active_index = next_idx;
                    self.settings.camera_device_id = Some(next.id.clone());
                    save_settings(&self.settings);
                    self.camera_bitmap = None;
                    self.camera_status = format!("正在切换至「{}」…", next.name);
                    self.restart_camera_stream();
                } else {
                    self.camera_bitmap = None;
                    self.camera_status = "正在扫描可用摄像头…".into();
                    self.restart_camera_stream();
                }
            }
            UiAction::CameraToggleMirror => {
                self.camera_svc.toggle_mirror();
            }
            UiAction::CameraResizeGrip => {}
            UiAction::CameraClose => {
                self.stop_camera();
                self.director.set_camera(false);
                self.ensure_host_size();
            }
        }
    }

    fn open_empty_translate(&mut self) {
        self.tr_source.clear();
        self.tr_result = None;
        self.tr_error = None;
        self.tr_busy = false;
        self.tr_invited = false;
        self.director.set_translate(true);
    }

    fn begin_translate_text(&mut self, text: String) {
        self.stop_camera();
        let dir = TranslateDirection::parse(&self.settings.translate_direction);
        let Some(req) = TranslatePolicy::build_request(&text, dir) else {
            self.open_empty_translate();
            return;
        };
        let api = TranslateApiOptions::read_from(&self.settings, None);
        self.tr_req_id = self.tr_req_id.wrapping_add(1).max(1);
        self.tr_source = text;
        self.tr_result = None;
        self.tr_error = None;
        self.tr_invited = false;
        self.tr_busy = true;
        self.director.set_translate(true);
        self.translate_svc.submit(self.tr_req_id, req, api);
    }

    fn start_live_translate(&mut self) {
        self.stop_camera();
        self.end_text_edit(false);
        let api = TranslateApiOptions::read_from(&self.settings, None);
        let low_power = self.power_budget.tier != EffectivePowerTier::Quality;
        self.live_phase = LivePhase::Loading;
        self.live_status = "正在启动实时音频翻译…".into();
        self.live_progress = None;
        self.live_can_cancel = true;
        self.scroll_offset = 0.0;
        self.director.set_live_translate(true);
        self.ensure_host_size();
        self.live_svc.start(
            self.settings.live_source_language.clone(),
            self.settings.live_target_language.clone(),
            api,
            low_power,
        );
    }

    fn stop_live_translate(&mut self) {
        self.live_svc.stop();
        self.live_phase = LivePhase::Off;
        self.live_status = "实时翻译已关闭".into();
        self.live_progress = None;
        self.live_can_cancel = false;
        self.director.set_live_translate(false);
        self.ensure_host_size();
    }

    fn start_camera(&mut self) {
        self.end_text_edit(false);
        self.camera_bitmap = None;
        self.camera_status = "正在开启摄像头…".into();
        self.director.set_camera(true);
        self.ensure_host_size();
        self.restart_camera_stream();
    }

    fn restart_camera_stream(&mut self) {
        let interval_ms = match self.power_budget.tier {
            EffectivePowerTier::Eco => 66,
            EffectivePowerTier::Balanced => 40,
            EffectivePowerTier::Quality => 33,
        };
        let prefer_hd = self.power_budget.tier != EffectivePowerTier::Eco || self.settings.camera_width > 520.0;
        self.camera_svc
            .start(interval_ms, self.settings.camera_device_id.clone(), prefer_hd);
    }

    fn stop_camera(&mut self) {
        if self.camera_svc.is_running() {
            self.camera_svc.stop();
        }
        self.camera_bitmap = None;
        self.camera_status.clear();
    }

    fn api_draft_field_mut(&mut self, field: EditField) -> &mut String {
        match field {
            EditField::ApiUrl => self.api_draft.base_url.get_or_insert_with(String::new),
            EditField::ApiModel => self.api_draft.model.get_or_insert_with(String::new),
            EditField::ApiKey => self.api_draft.api_key.get_or_insert_with(String::new),
            EditField::ApiRegion => self.api_draft.region.get_or_insert_with(String::new),
        }
    }

    fn paste_into_edit_field(&mut self, field: EditField) {
        if let Some(raw) = read_clipboard_text(self.hwnd) {
            let cleaned = raw
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .chars()
                .take(512)
                .collect::<String>();
            if !cleaned.is_empty() {
                *self.api_draft_field_mut(field) = cleaned;
                self.api_feedback = Some("已粘贴，请点击「保存接口配置」".into());
            }
        }
    }

    fn save_api_draft(&mut self) {
        match self.api_draft.validate() {
            Ok(()) => {
                self.api_draft.save_to(&mut self.settings);
                save_settings(&self.settings);
                self.api_feedback = Some("接口配置已保存 ✓".into());
                if self.live_svc.is_running() {
                    self.start_live_translate();
                }
            }
            Err(msg) => {
                self.api_feedback = Some(msg.to_string());
            }
        }
    }

    fn begin_text_edit(&mut self, field: EditField) {
        if self.api_edit_field.is_none() {
            unsafe {
                let fg = GetForegroundWindow();
                if fg != self.hwnd {
                    self.saved_foreground_hwnd = fg;
                }
                let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex & !(WS_EX_NOACTIVATE.0 as isize));
                let _ = SetForegroundWindow(self.hwnd);
            }
        }
        self.api_edit_field = Some(field);
        self.api_feedback = None;
    }

    fn end_text_edit(&mut self, restore_fg: bool) {
        if self.api_edit_field.take().is_some() {
            unsafe {
                let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex | (WS_EX_NOACTIVATE.0 as isize));
                if restore_fg
                    && !self.saved_foreground_hwnd.0.is_null()
                    && self.saved_foreground_hwnd != self.hwnd
                {
                    let _ = SetForegroundWindow(self.saved_foreground_hwnd);
                }
            }
            self.saved_foreground_hwnd = HWND::default();
        }
    }

    fn push_toast(&mut self, title: impl Into<String>, body: impl Into<String>) {
        self.toast_title = title.into();
        self.toast_body = body.into();
        let now = self.now_ms();
        self.director.push_notice(IslandMode::Toast, now, Some(2200));
    }

    fn save_timer(&mut self) {
        self.settings.timer = self.timer.export();
        save_settings(&self.settings);
    }

    fn apply_snap_result(&mut self, anchor: DockAnchor, monitor_device: Option<String>) {
        let old_anchor = self.anchor;
        let old_orient = old_anchor.orientation();
        let old_pill = self.current_pill_rect();
        let dpi = self.compositor.dpi_scale;

        self.anchor = anchor;
        self.settings.monitor_device_name = monitor_device.clone();
        if let Some(m) = resolve_monitor(&self.monitors, monitor_device.as_deref()).cloned() {
            self.current_monitor = m;
        }
        remember_dock(&mut self.settings.docks, &self.current_monitor.device_name, anchor);
        save_settings(&self.settings);

        if old_orient != anchor.orientation() {
            self.apply_host_placement(false);
        } else if old_anchor != anchor {
            // Keep the pill at the exact same screen pixel when anchor offset changes inside the host window.
            let (new_ox, new_oy) = pill_offset(anchor, self.host_w_dip, self.host_h_dip, old_pill.w, old_pill.h);
            let adj_x = self.win_origin_px.0 + ((old_pill.x - new_ox) * dpi).round() as i32;
            let adj_y = self.win_origin_px.1 + ((old_pill.y - new_oy) * dpi).round() as i32;
            let target = place_window(
                anchor,
                self.current_monitor.work,
                self.compositor.swap_w as i32,
                self.compositor.swap_h as i32,
            );
            self.win_origin_px = (adj_x, adj_y);
            self.drag.begin_glide(adj_x, adj_y, target.x, target.y);
            self.last_rgn_key = None;
        }
    }

    fn desired_host_dip(&self, extra_w: f32, extra_h: f32) -> (f32, f32) {
        let orient = self.anchor.orientation();
        let max_w = (self.current_monitor.work.w as f32 / self.current_monitor.dpi_scale().max(0.5)).max(600.0);
        let max_h = (self.current_monitor.work.h as f32 / self.current_monitor.dpi_scale().max(0.5)).max(420.0);
        if self.director.live_translate_open || self.director.mode == IslandMode::LiveTranslate {
            let (w, h) = IslandMetrics::host_dip_for(
                orient,
                self.settings.live_translate_width + extra_w,
                self.settings.live_translate_height + extra_h,
            );
            (w.min(max_w), h.min(max_h))
        } else if self.director.camera_open || self.director.mode == IslandMode::Camera {
            let (w, h) = IslandMetrics::host_dip_for_camera(
                orient,
                self.settings.camera_width + extra_w,
                self.settings.camera_height + extra_h,
            );
            (w.min(max_w), h.min(max_h))
        } else {
            IslandMetrics::host_dip(orient)
        }
    }

    fn ensure_host_size(&mut self) {
        self.ensure_host_size_with_headroom(0.0, 0.0);
    }

    fn ensure_host_size_with_headroom(&mut self, extra_w: f32, extra_h: f32) {
        let (host_w, host_h) = self.desired_host_dip(extra_w, extra_h);
        let dpi = self.current_monitor.dpi_scale();
        let w_px = (host_w * dpi).round() as u32;
        let h_px = (host_h * dpi).round() as u32;
        if w_px != self.compositor.swap_w || h_px != self.compositor.swap_h {
            self.host_w_dip = host_w;
            self.host_h_dip = host_h;
            let target = place_window(self.anchor, self.current_monitor.work, w_px as i32, h_px as i32);
            let _ = self.compositor.resize(w_px.max(16), h_px.max(16), dpi);
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    target.x,
                    target.y,
                    target.w,
                    target.h,
                    SWP_NOACTIVATE | SWP_NOREDRAW,
                );
            }
            self.win_origin_px = (target.x, target.y);
            self.last_rgn_key = None;
            self.dirty = true;
        }
    }

    fn apply_host_placement(&mut self, animate_glide: bool) {
        let (host_w, host_h) = self.desired_host_dip(0.0, 0.0);
        self.host_w_dip = host_w;
        self.host_h_dip = host_h;
        let dpi = self.current_monitor.dpi_scale();
        let w_px = (host_w * dpi).round() as i32;
        let h_px = (host_h * dpi).round() as i32;
        let target = place_window(self.anchor, self.current_monitor.work, w_px, h_px);

        let cur_x = self.win_origin_px.0;
        let cur_y = self.win_origin_px.1;
        let same_size = w_px as u32 == self.compositor.swap_w && h_px as u32 == self.compositor.swap_h;

        let _ = self.compositor.resize(w_px.max(16) as u32, h_px.max(16) as u32, dpi);
        if animate_glide && same_size {
            self.drag.begin_glide(cur_x, cur_y, target.x, target.y);
        } else {
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    target.x,
                    target.y,
                    target.w,
                    target.h,
                    SWP_NOACTIVATE | SWP_NOREDRAW,
                );
            }
            self.win_origin_px = (target.x, target.y);
            self.last_rgn_key = None;
        }
    }

    // ---- Main Event-Driven Step & Render ----

    pub fn tick_and_render(&mut self) {
        let now_inst = Instant::now();
        let dt = now_inst.duration_since(self.last_tick).as_secs_f32().clamp(0.001, 0.08);
        self.last_tick = now_inst;
        let now_ms = self.now_ms();
        let unix_ms = now_unix_ms();

        // 1. Check long-press (420ms) while armed
        if self.drag.check_long_press(self.compositor.dpi_scale) {
            self.open_menu_tab(MenuTab::Appearance, true);
            self.dirty = true;
        }

        // 2. Gather atomic drag / inertial throw / magnetic glide position (rendered BEFORE moving HWND!)
        let mut pending_move = self.drag.take_pending_pos();
        if self.drag.is_moving() && pending_move.is_none() {
            let pill = self.current_pill_rect();
            let s = self.compositor.dpi_scale;
            let center_off = ((pill.x + pill.w * 0.5) * s, (pill.y + pill.h * 0.5) * s);
            let win_size = (self.compositor.swap_w as i32, self.compositor.swap_h as i32);
            let (next_pos, snapped) = self.drag.step_motion(dt, win_size, center_off, &self.monitors);
            if let Some(pos) = next_pos {
                pending_move = Some(pos);
            }
            if let Some((anchor, mon_dev)) = snapped {
                self.apply_snap_result(anchor, mon_dev);
            }
        }
        if let Some((nx, ny)) = pending_move {
            if (nx, ny) != self.win_origin_px {
                self.win_origin_px = (nx, ny);
                let pill = self.current_pill_rect();
                let s = self.compositor.dpi_scale;
                let cx = nx + ((pill.x + pill.w * 0.5) * s).round() as i32;
                let cy = ny + ((pill.y + pill.h * 0.5) * s).round() as i32;
                if let Some(mon) = monitor_at(&self.monitors, cx, cy).cloned() {
                    if mon.device_name != self.current_monitor.device_name {
                        self.current_monitor = mon;
                    }
                }
                self.dirty = true;
            } else {
                pending_move = None;
            }
        }

        // 3. Outside click / Escape dismissal while QuickMenu or TouchSession is open
        if self.director.quick_menu_open || self.director.touch_session {
            self.poll_external_dismiss();
        }

        // 4. Advance director deadlines, timer completion & hardware release guard
        let prev_mode = self.director.mode;
        let prev_exp = self.director.expanded;
        self.director.tick(now_ms);
        if self.camera_svc.is_running() && !self.director.camera_open {
            self.stop_camera();
        }
        if self.timer.tick(unix_ms) && self.timer.consume_completion() {
            self.save_timer();
            self.push_toast("专注完成", "倒计时已结束，休息一下吧");
        }
        if prev_mode != self.director.mode || prev_exp != self.director.expanded {
            if matches!(prev_mode, IslandMode::LiveTranslate | IslandMode::Camera)
                && self.director.mode != prev_mode
            {
                self.ensure_host_size();
            }
            self.dirty = true;
        }

        // 5. Lazy clock / system monitor / process memory updates
        if self.refresh_clock() && self.is_clock_visible() {
            self.dirty = true;
        }
        if self.is_stats_visible() && self.sysmon.sample_if_due(now_ms, self.power_budget.sysmon_interval_ms) {
            self.dirty = true;
        }
        if self.director.quick_menu_open
            && self.menu_tab == MenuTab::Power
            && now_ms.saturating_sub(self.last_mem_sample_ms) >= 1500
        {
            self.last_mem_sample_ms = now_ms;
            self.working_set_mb = read_working_set_mb();
            self.dirty = true;
        }

        // 6. Step springs & liquid deformation
        let orientation = self.anchor.orientation();
        let target_frame = if self.director.show_as_dot() {
            IslandMetrics::STEALTH_DOT
        } else {
            IslandMetrics::frame_for_custom(
                self.director.mode,
                self.director.expanded,
                orientation,
                self.settings.idle_capsule(),
                self.settings.live_translate_width,
                self.settings.live_translate_height,
                self.settings.camera_width,
                self.settings.camera_height,
            )
        };
        self.sp_w.target = target_frame.width;
        self.sp_h.target = target_frame.height;
        self.sp_r.target = target_frame.radius;
        self.sp_n.target = target_frame.corner_n;
        self.sp_expand.target = if self.director.expanded { 1.0 } else { 0.0 };
        self.sp_ambient.target = if self.settings.show_ambient_glow && self.media.is_open && !self.director.show_as_dot() {
            1.0
        } else {
            0.0
        };

        let mut anim_changed = false;
        for sp in [
            &mut self.sp_w,
            &mut self.sp_h,
            &mut self.sp_r,
            &mut self.sp_n,
            &mut self.sp_expand,
            &mut self.sp_ambient,
        ] {
            let before = sp.value;
            if !sp.is_settled(0.002, 0.01) {
                sp.step(dt);
                if (sp.value - before).abs() > 0.0005 {
                    anim_changed = true;
                }
            }
        }
        let (vx, vy) = self.drag.velocity_dip(self.compositor.dpi_scale);
        if self.drag.is_moving() || !self.bounce.is_settled() {
            self.bounce.step(dt, self.drag.is_moving(), vx, vy);
            anim_changed = true;
        }

        // Smooth interactive Apple Liquid Glass specular highlight tracking cursor / drag motion
        let pill_for_light = self.current_pill_rect();
        let (tgt_lx, tgt_ly, tgt_gain) = if self.drag.is_moving() {
            let speed = (vx * vx + vy * vy).sqrt();
            if speed > 20.0 {
                ((-vx / speed).clamp(-1.0, 1.0), (-vy / speed).clamp(-1.0, 1.0), (speed / 900.0).clamp(0.35, 1.0))
            } else {
                (-0.4, -0.8, 0.45)
            }
        } else if let Some(pt) = self.hover_pt {
            let nx = ((pt.x - (pill_for_light.x + pill_for_light.w * 0.5)) / (pill_for_light.w * 0.5).max(1.0)).clamp(-1.0, 1.0);
            let ny = ((pt.y - (pill_for_light.y + pill_for_light.h * 0.5)) / (pill_for_light.h * 0.5).max(1.0)).clamp(-1.0, 1.0);
            (nx, ny, 0.85)
        } else {
            (-0.4, -0.8, 0.0)
        };
        let l_blend = (1.0 - (-10.0 * dt).exp()).clamp(0.0, 1.0);
        let dlx = tgt_lx - self.light_rel.0;
        let dly = tgt_ly - self.light_rel.1;
        let dg = tgt_gain - self.interactive_gain;
        if dlx.abs() > 0.006 || dly.abs() > 0.006 || dg.abs() > 0.006 {
            self.light_rel.0 += dlx * l_blend;
            self.light_rel.1 += dly * l_blend;
            self.interactive_gain += dg * l_blend;
            if self.settings.skin().is_translucent() {
                anim_changed = true;
            }
        } else {
            self.light_rel = (tgt_lx, tgt_ly);
            self.interactive_gain = tgt_gain;
        }

        // Smooth ambient RGB lerp
        let accent = self.media.accent.unwrap_or(RgbColor::DEFAULT_ACCENT);
        let tgt_rgb = [accent.r as f32 / 255.0, accent.g as f32 / 255.0, accent.b as f32 / 255.0];
        let blend = (1.0 - (-6.0 * dt).exp()).clamp(0.0, 1.0);
        for i in 0..3 {
            let diff = tgt_rgb[i] - self.ambient_rgb[i];
            if diff.abs() > 0.004 {
                self.ambient_rgb[i] += diff * blend;
                anim_changed = true;
            } else {
                self.ambient_rgb[i] = tgt_rgb[i];
            }
        }

        // Media wave & edge glow phases
        let media_wave_active =
            self.director.mode == IslandMode::Media && !self.director.expanded && !self.director.show_as_dot() && self.media.is_playing;
        if media_wave_active {
            self.wave_phase = (self.wave_phase + dt) % 628.0;
            self.audio_peak = self.audio.read_peak();
            anim_changed = true;
        }
        if self.director.mode == IslandMode::Media && self.director.expanded && self.media.is_playing && self.media.duration_secs > 0.5 {
            anim_changed = true;
        }
        if self.timer.is_running() && self.director.mode == IslandMode::Timer && !self.director.show_as_dot() {
            anim_changed = true;
        }

        let glow_kind = self.current_edge_glow_kind(now_ms);
        if glow_kind != EdgeGlowKind::None && self.power_budget.allow_continuous_edge_glow {
            self.glow_phase = (self.glow_phase + dt) % 628.0;
            anim_changed = true;
        }

        // 7. Zero-readback full-monitor dirty-rect-aware GPU backdrop polling
        let skin = self.settings.skin();
        let active_skin = if self.director.show_as_dot() {
            island_core::settings::IslandSkin::Default
        } else {
            skin
        };
        let pill_now = self.current_pill_rect();
        let dpi_s = self.compositor.dpi_scale;
        let pill_screen = PixelRect::new(
            self.win_origin_px.0 + (pill_now.x * dpi_s).floor() as i32,
            self.win_origin_px.1 + (pill_now.y * dpi_s).floor() as i32,
            (pill_now.w * dpi_s).ceil() as i32,
            (pill_now.h * dpi_s).ceil() as i32,
        );
        let backdrop_interval = if self.drag.is_moving() || self.director.expanded {
            self.power_budget.backdrop_interval_ms
        } else {
            self.power_budget.backdrop_interval_ms.saturating_mul(3).clamp(100, 400)
        };
        if self.compositor.poll_backdrop(
            self.hwnd,
            active_skin,
            self.current_monitor.bounds,
            pill_screen,
            now_ms,
            backdrop_interval,
        ) {
            self.dirty = true;
        }

        if anim_changed {
            self.dirty = true;
        }
        if !self.dirty {
            return;
        }
        self.dirty = false;

        // 8. Sync cross-process click-through squircle polygon region & lock-free hit cache
        let pill = self.current_pill_rect();
        let radius = safe_radius(pill.w, pill.h, self.sp_r.value);
        let corner_n = self.sp_n.value.clamp(2.0, 5.0);
        self.sync_window_region(pill, radius, corner_n);
        self.sync_hit_cache();

        // 9. Render frame via DirectComposition + Direct2D + Apple Liquid Glass HLSL shader
        let scrim_boost = match self.director.mode {
            IslandMode::QuickMenu
            | IslandMode::Shelf
            | IslandMode::ClipboardHistory
            | IslandMode::Translate
            | IslandMode::LiveTranslate => 0.14,
            _ if self.director.expanded => 0.08,
            _ => 0.0,
        };
        let gpu_shaded = self.compositor.begin_frame(
            self.win_origin_px,
            pill,
            radius,
            corner_n,
            active_skin,
            scrim_boost,
            self.light_rel,
            self.interactive_gain,
        );

        let ambient_color = RgbColor::new(
            (self.ambient_rgb[0] * 255.0).round() as u8,
            (self.ambient_rgb[1] * 255.0).round() as u8,
            (self.ambient_rgb[2] * 255.0).round() as u8,
        );
        let edge_glow = GlowPolicy::sample(glow_kind, self.glow_phase, ambient_color);
        let snap = RenderSnapshot {
            pill,
            radius,
            corner_n,
            mode: self.director.mode,
            expanded: self.director.expanded,
            show_as_dot: self.director.show_as_dot(),
            orientation,
            expand_alpha: expand_fade(self.sp_expand.value),
            collapse_alpha: collapse_fade(self.sp_expand.value),
            skin: active_skin,
            gpu_shaded,
            ambient_color,
            ambient_alpha: self.sp_ambient.value,
            edge_glow,
            hover_pt: self.hover_pt,
            pressed_pt: self.pressed_pt,
            now_ms,
            now_unix_ms: unix_ms,
            clock_hm: &self.clock_hm,
            clock_date: &self.clock_date,
            stats: self.sysmon.current,
            media: &self.media,
            art_bitmap: self.art_bitmap.as_ref(),
            wave_phase: self.wave_phase,
            audio_peak: self.audio_peak,
            timer: &self.timer,
            volume: self.volume,
            battery: self.battery_ann.as_ref(),
            toast_title: &self.toast_title,
            toast_body: &self.toast_body,
            shelf_items: self.shelf.items(),
            file_drag_hover: self.director.file_drag_hover,
            clipboard_entries: self.clipboard.entries(),
            scroll_offset: self.scroll_offset,
            menu_tab: self.menu_tab,
            settings: &self.settings,
            visible_tools: &self.visible_tools,
            tool_slots: &self.tool_slots,
            startup_enabled: self.startup_enabled,
            monitors: &self.monitors,
            current_anchor: self.anchor,
            running_apps: &self.running_apps,
            suggested_app: self.suggested_app.as_deref(),
            power_env: self.power_env,
            power_budget: self.power_budget,
            working_set_mb: self.working_set_mb,
            seeking_ratio: self.seeking_ratio,
            tr_source: &self.tr_source,
            tr_result: self.tr_result.as_deref(),
            tr_error: self.tr_error.as_deref(),
            tr_busy: self.tr_busy,
            tr_invited: self.tr_invited,
            tr_direction: TranslateDirection::parse(&self.settings.translate_direction),
            live_phase: self.live_phase,
            live_status: &self.live_status,
            live_progress: self.live_progress,
            live_can_cancel: self.live_can_cancel,
            live_captions: self.captions.entries(),
            api_draft: &self.api_draft,
            api_edit_field: self.api_edit_field,
            api_feedback: self.api_feedback.as_deref(),
            camera_bitmap: self.camera_bitmap.as_ref(),
            camera_status: &self.camera_status,
            camera_mirrored: self.camera_svc.is_mirrored(),
            camera_devices: &self.camera_devices,
            camera_active_index: self.camera_active_index,
        };

        render_island(&self.compositor, &snap, &mut self.hits);
        self.compositor
            .present_and_commit(pending_move.map(|(x, y)| (self.hwnd, x, y)));
    }

    fn poll_external_dismiss(&mut self) {
        let esc_down = unsafe { (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 };
        if esc_down && !self.ext_esc_was_down && self.api_edit_field.is_none() {
            if self.director.quick_menu_open {
                if self.live_svc.is_running() {
                    self.director.set_live_translate(true);
                    self.ensure_host_size();
                } else {
                    self.director.set_quick_menu(false, true);
                }
            } else {
                self.director.collapse_now();
            }
            self.dirty = true;
        }
        self.ext_esc_was_down = esc_down;

        let lbtn_down = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
        if lbtn_down && !self.ext_lbutton_was_down && !self.drag.is_armed() {
            let mut cur = POINT::default();
            if unsafe { GetCursorPos(&mut cur).is_ok() } && !self.hit_test_screen(cur.x, cur.y) {
                self.end_text_edit(false);
                if self.director.quick_menu_open {
                    if self.live_svc.is_running() {
                        self.director.set_live_translate(true);
                        self.ensure_host_size();
                    } else {
                        self.director.set_quick_menu(false, true);
                    }
                } else if self.director.touch_session {
                    self.director.collapse_now();
                }
                self.dirty = true;
            }
        }
        self.ext_lbutton_was_down = lbtn_down;
    }

    /// Computes exact OS sleep duration (or `None` for INFINITE zero-CPU sleep!).
    pub fn next_wake_ms(&self) -> Option<u32> {
        if self.dirty {
            return Some(0);
        }
        let now_ms = self.now_ms();
        let springs_moving = !self.sp_w.is_settled(0.002, 0.01)
            || !self.sp_h.is_settled(0.002, 0.01)
            || !self.sp_r.is_settled(0.002, 0.01)
            || !self.sp_n.is_settled(0.002, 0.01)
            || !self.sp_expand.is_settled(0.002, 0.01)
            || !self.sp_ambient.is_settled(0.002, 0.01)
            || !self.bounce.is_settled()
            || (self.settings.skin().is_translucent() && self.hover_pt.is_none() && self.interactive_gain > 0.006);

        let animating = springs_moving || self.drag.is_moving() || self.drag.is_armed();
        let media_wave_active =
            self.director.mode == IslandMode::Media && !self.director.expanded && !self.director.show_as_dot() && self.media.is_playing;
        let edge_glow_active = self.current_edge_glow_kind(now_ms) != EdgeGlowKind::None;
        let translucent_visible = self.settings.skin().is_translucent() && !self.director.show_as_dot();
        let stats_visible = self.is_stats_visible();
        let clock_visible = self.is_clock_visible();
        let timer_running = self.timer.is_running() && self.director.mode == IslandMode::Timer && !self.director.show_as_dot();

        // Pass `clock_visible = false` to PowerGovernor and add exact minute-boundary sleep below
        // so Clock-only idle wakes ONCE per minute instead of every 1 second!
        let mut eff_budget = self.power_budget;
        if !animating && !self.director.expanded {
            eff_budget.backdrop_interval_ms = eff_budget.backdrop_interval_ms.saturating_mul(3).clamp(100, 400);
        }
        let mut wake = PowerGovernor::next_wake_ms(
            eff_budget,
            animating,
            media_wave_active,
            edge_glow_active,
            translucent_visible,
            false,
            stats_visible,
            timer_running,
            self.director.next_deadline_ms(now_ms),
        );

        let mut clamp = |ms: u32| {
            wake = Some(match wake {
                Some(cur) => cur.min(ms),
                None => ms,
            });
        };

        if clock_visible {
            clamp(ms_until_next_minute());
        }
        if self.director.mode == IslandMode::Media && self.director.expanded && self.media.is_playing && self.media.duration_secs > 0.5 {
            clamp(if self.power_budget.tier == EffectivePowerTier::Eco { 1000 } else { 500 });
        }
        if self.director.quick_menu_open || self.director.touch_session {
            clamp(60);
        }
        wake
    }
}

fn local_time() -> SYSTEMTIME {
    unsafe { GetLocalTime() }
}

fn ms_until_next_minute() -> u32 {
    let st = local_time();
    let rem_secs = 60u32.saturating_sub(st.wSecond as u32);
    rem_secs.saturating_mul(1000).saturating_sub(st.wMilliseconds as u32).max(250)
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn read_working_set_mb() -> f32 {
    let mut pmc = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    unsafe {
        if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, size_of::<PROCESS_MEMORY_COUNTERS>() as u32).as_bool() {
            return pmc.WorkingSetSize as f32 / (1024.0 * 1024.0);
        }
    }
    0.0
}
