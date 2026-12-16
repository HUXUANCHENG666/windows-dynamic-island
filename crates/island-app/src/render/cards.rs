use crate::platform::monitors::MonitorDesc;
use crate::render::dcomp::Compositor;
use crate::services::audio::VolumeReading;
use crate::services::power_svc::PowerAnnouncement;
use island_core::clipboard::ClipboardEntry;
use island_core::geometry::{PointF, RectF};
use island_core::glow::EdgeGlowSample;
use island_core::layout::{DockAnchor, IslandMode, IslandOrientation};
use island_core::media::{format_media_time, NowPlaying, RgbColor};
use island_core::power::{EffectivePowerTier, PerformanceProfile, PowerBudget, PowerEnvironment};
use island_core::settings::{AppSettings, IdleCapsuleStyle, IdleToolKind, IslandSkin};
use island_core::shelf::{ShelfItem, ShelfStore};
use island_core::stats::{format_compact_capsule, format_detailed_bar, SystemSnapshot};
use island_core::timer::{IslandTimer, TimerMode};
use std::mem::ManuallyDrop;
use windows::core::Interface;
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1Geometry, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_ELLIPSE, D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::IDWriteTextFormat;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuTab {
    Appearance,
    Tools,
    Privacy,
    Power,
}

#[derive(Debug, Clone, PartialEq)]
pub enum UiAction {
    OpenMenu,
    CloseMenu,
    ExitApp,
    SwitchTab(MenuTab),
    SetSkin(IslandSkin),
    SetPerformance(PerformanceProfile),
    SetIdleCapsule(IdleCapsuleStyle),
    ToggleAmbientGlow,
    ToggleEdgeGlow,
    ToggleStartup,
    SelectMonitor(Option<String>),
    SetDock(DockAnchor),
    OpenTool(IdleToolKind),
    ToggleToolVisible(IdleToolKind),
    MoveTool(IdleToolKind, isize),
    ResetTools,
    ToggleNotifications,
    ToggleStealth,
    AddHideProcess(String),
    RemoveHideProcess(String),
    RefreshRunningApps,
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    MediaPrevSession,
    MediaNextSession,
    MediaSeekBar(RectF),
    TimerToggle,
    TimerReset,
    TimerMinus,
    TimerPlus,
    TimerSetMode(TimerMode),
    ShelfCopyAll,
    ShelfClear,
    ShelfClose,
    ShelfCopyOne(String),
    ShelfRemove(String),
    ClipboardClear,
    ClipboardClose,
    ClipboardCopy(u64),
    ClipboardRemove(u64),
}

#[derive(Debug, Clone)]
pub struct HitRegion {
    pub rect: RectF,
    pub action: UiAction,
}

pub struct RenderSnapshot<'a> {
    pub pill: RectF,
    pub radius: f32,
    pub mode: IslandMode,
    pub expanded: bool,
    pub show_as_dot: bool,
    pub orientation: IslandOrientation,
    pub expand_alpha: f32,
    pub collapse_alpha: f32,
    pub skin: IslandSkin,
    pub gpu_shaded: bool,
    pub ambient_color: RgbColor,
    pub ambient_alpha: f32,
    pub edge_glow: EdgeGlowSample,
    pub hover_pt: Option<PointF>,
    pub pressed_pt: Option<PointF>,
    pub now_ms: u64,
    pub now_unix_ms: i64,
    pub clock_hm: &'a str,
    pub clock_date: &'a str,
    pub stats: SystemSnapshot,
    pub media: &'a NowPlaying,
    pub art_bitmap: Option<&'a ID2D1Bitmap>,
    pub wave_phase: f32,
    pub audio_peak: f32,
    pub timer: &'a IslandTimer,
    pub volume: VolumeReading,
    pub battery: Option<&'a PowerAnnouncement>,
    pub toast_title: &'a str,
    pub toast_body: &'a str,
    pub shelf_items: &'a [ShelfItem],
    pub file_drag_hover: bool,
    pub clipboard_entries: &'a [ClipboardEntry],
    pub scroll_offset: f32,
    pub menu_tab: MenuTab,
    pub settings: &'a AppSettings,
    pub visible_tools: &'a [IdleToolKind],
    pub tool_slots: &'a [island_core::settings::IdleToolSlot],
    pub startup_enabled: bool,
    pub monitors: &'a [MonitorDesc],
    pub current_anchor: DockAnchor,
    pub running_apps: &'a [String],
    pub suggested_app: Option<&'a str>,
    pub power_env: PowerEnvironment,
    pub power_budget: PowerBudget,
    pub working_set_mb: f32,
    pub seeking_ratio: Option<f32>,
}

pub fn render_island(comp: &Compositor, snap: &RenderSnapshot<'_>, hits: &mut Vec<HitRegion>) {
    hits.clear();
    let d2d = &comp.d2d_ctx;
    let rr = D2D1_ROUNDED_RECT {
        rect: to_d2d(snap.pill),
        radiusX: snap.radius,
        radiusY: snap.radius,
    };

    // 1. Pill background fill (Classic obsidian or fallback translucent frosted shell when DDA unavailable)
    if !snap.gpu_shaded {
        match snap.skin {
            IslandSkin::Default => {
                comp.set_rgba8(14, 17, 23, 248);
                unsafe { d2d.FillRoundedRectangle(&rr, &comp.brush) };
            }
            IslandSkin::Acrylic => {
                comp.set_rgba8(18, 24, 34, 214);
                unsafe { d2d.FillRoundedRectangle(&rr, &comp.brush) };
            }
            IslandSkin::Glass => {
                comp.set_rgba8(14, 20, 30, 176);
                unsafe { d2d.FillRoundedRectangle(&rr, &comp.brush) };
            }
        }
    }

    // 2. Subtle album-art ambient glow inside pill
    if snap.ambient_alpha > 0.01 && !snap.show_as_dot {
        let (r, g, b, a) = snap.ambient_color.as_f32_rgba(snap.ambient_alpha * 0.24);
        comp.set_color(r, g, b, a);
        unsafe { d2d.FillRoundedRectangle(&rr, &comp.brush) };
    }

    // 3. Outer crisp rim stroke
    let stroke_rr = D2D1_ROUNDED_RECT {
        rect: to_d2d(snap.pill.inset(0.7)),
        radiusX: (snap.radius - 0.7).max(1.0),
        radiusY: (snap.radius - 0.7).max(1.0),
    };
    if snap.skin.is_translucent() {
        comp.set_rgba8(235, 246, 255, 138);
    } else {
        comp.set_rgba8(255, 255, 255, 36);
    }
    unsafe { d2d.DrawRoundedRectangle(&stroke_rr, &comp.brush, 1.3, None) };

    // 4. Dynamic edge breathing glow stroke
    if snap.edge_glow.opacity > 0.02 && !snap.show_as_dot {
        let (r, g, b, a) = snap.edge_glow.color.as_f32_rgba(snap.edge_glow.opacity * 0.85);
        comp.set_color(r, g, b, a);
        unsafe { d2d.DrawRoundedRectangle(&stroke_rr, &comp.brush, 2.0, None) };
    }

    if snap.show_as_dot {
        // Subtle glowing center dot when occluded/stealth
        comp.set_rgba8(240, 246, 252, 210);
        let cx = snap.pill.x + snap.pill.w * 0.5;
        let cy = snap.pill.y + snap.pill.h * 0.5;
        unsafe {
            d2d.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: 2.5,
                    radiusY: 2.5,
                },
                &comp.brush,
            );
        }
        return;
    }

    // 5. Clip inner content strictly to the rounded pill geometry
    let clip_geom: Option<ID2D1Geometry> = unsafe {
        comp.d2d_factory
            .CreateRoundedRectangleGeometry(&rr)
            .ok()
            .and_then(|g| g.cast().ok())
    };
    let mut layer_pushed = false;
    if let Some(geom) = clip_geom {
        let params = D2D1_LAYER_PARAMETERS1 {
            contentBounds: to_d2d(snap.pill),
            geometricMask: ManuallyDrop::new(Some(geom)),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: 1.0,
            opacityBrush: ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
        };
        unsafe {
            d2d.PushLayer(&params, None);
            let _ = ManuallyDrop::into_inner(params.geometricMask);
        }
        layer_pushed = true;
    }

    let glass = snap.skin.is_translucent();
    if !snap.expanded && snap.collapse_alpha > 0.05 {
        match snap.mode {
            IslandMode::Idle => draw_compact_idle(comp, snap),
            IslandMode::Media => draw_compact_media(comp, snap),
            IslandMode::Timer => draw_compact_timer(comp, snap),
            _ => {}
        }
    } else if snap.expanded && snap.expand_alpha > 0.08 {
        match snap.mode {
            IslandMode::Idle => draw_expanded_idle(comp, snap, glass, hits),
            IslandMode::Media => draw_expanded_media(comp, snap, glass, hits),
            IslandMode::Timer => draw_expanded_timer(comp, snap, glass, hits),
            IslandMode::Volume => draw_volume_notice(comp, snap),
            IslandMode::Battery => draw_battery_notice(comp, snap),
            IslandMode::Toast => draw_toast_notice(comp, snap),
            IslandMode::Shelf => draw_shelf(comp, snap, glass, hits),
            IslandMode::ClipboardHistory => draw_clipboard(comp, snap, glass, hits),
            IslandMode::QuickMenu => draw_quick_menu(comp, snap, glass, hits),
        }
    }

    if layer_pushed {
        unsafe { d2d.PopLayer() };
    }
}

fn draw_compact_idle(comp: &Compositor, snap: &RenderSnapshot<'_>) {
    let style = snap.settings.idle_capsule();
    if style == IdleCapsuleStyle::Minimal {
        return;
    }
    let p = snap.pill;
    let alpha = snap.collapse_alpha;
    if snap.orientation == IslandOrientation::Vertical {
        let label = match style {
            IdleCapsuleStyle::Stats => format!("{}%", snap.stats.cpu_percent),
            _ => snap.clock_hm.replace(':', "\n"),
        };
        draw_text(comp, &label, p.inset(2.0), &comp.formats.clock_compact, (242, 246, 250, (240.0 * alpha) as u8));
        return;
    }

    match style {
        IdleCapsuleStyle::Clock => {
            draw_text(comp, snap.clock_hm, p, &comp.formats.clock_compact, (244, 248, 252, (245.0 * alpha) as u8));
        }
        IdleCapsuleStyle::Stats => {
            let dot_color = load_dot_color(snap.stats.cpu_percent);
            fill_circle(comp, p.x + 18.0, p.y + p.h * 0.5, 3.2, dot_color);
            let txt = format_compact_capsule(snap.stats);
            draw_text(
                comp,
                &txt,
                RectF::new(p.x + 26.0, p.y, p.w - 34.0, p.h),
                &comp.formats.small,
                (232, 238, 245, (238.0 * alpha) as u8),
            );
        }
        IdleCapsuleStyle::ClockAndStats => {
            draw_text(
                comp,
                snap.clock_hm,
                RectF::new(p.x + 14.0, p.y, 48.0, p.h),
                &comp.formats.clock_compact,
                (244, 248, 252, (245.0 * alpha) as u8),
            );
            let dot_color = load_dot_color(snap.stats.cpu_percent);
            fill_circle(comp, p.x + 70.0, p.y + p.h * 0.5, 3.0, dot_color);
            let txt = format_compact_capsule(snap.stats);
            draw_text(
                comp,
                &txt,
                RectF::new(p.x + 78.0, p.y, p.w - 90.0, p.h),
                &comp.formats.small,
                (224, 232, 240, (230.0 * alpha) as u8),
            );
        }
        IdleCapsuleStyle::Minimal => {}
    }
}

fn draw_compact_media(comp: &Compositor, snap: &RenderSnapshot<'_>) {
    let p = snap.pill;
    let vertical = snap.orientation == IslandOrientation::Vertical;
    let art_size = 26.0;
    let art_rect = if vertical {
        RectF::new(p.x + (p.w - art_size) * 0.5, p.y + 14.0, art_size, art_size)
    } else {
        RectF::new(p.x + 10.0, p.y + (p.h - art_size) * 0.5, art_size, art_size)
    };
    draw_album_art(comp, snap.art_bitmap, art_rect, 7.0);

    // 4-bar accent waveform
    let (ar, ag, ab, _) = snap.ambient_color.as_f32_rgba(1.0);
    comp.set_color(ar, ag, ab, 0.95);
    let base_x = if vertical { p.x + p.w * 0.5 - 11.0 } else { p.right() - 34.0 };
    let base_y = if vertical { p.bottom() - 28.0 } else { p.y + p.h * 0.5 };
    for i in 0..4 {
        let phase = snap.wave_phase * (4.2 + i as f32 * 0.9) + i as f32 * 1.1;
        let amp = if snap.media.is_playing {
            (0.28 + 0.72 * (0.5 + 0.5 * phase.sin())) * (0.55 + 0.45 * snap.audio_peak)
        } else {
            0.18
        };
        let bh = (amp * 16.0).clamp(3.0, 17.0);
        let bx = base_x + i as f32 * 6.0;
        let rr = D2D1_ROUNDED_RECT {
            rect: to_d2d(RectF::new(bx, base_y - bh * 0.5, 3.2, bh)),
            radiusX: 1.6,
            radiusY: 1.6,
        };
        unsafe { comp.d2d_ctx.FillRoundedRectangle(&rr, &comp.brush) };
    }
}

fn draw_compact_timer(comp: &Compositor, snap: &RenderSnapshot<'_>) {
    let p = snap.pill;
    fill_circle(comp, p.x + 18.0, p.y + p.h * 0.5, 4.0, (251, 146, 60, 240));
    let label = snap.timer.format_display(snap.now_unix_ms);
    draw_text(
        comp,
        &label,
        RectF::new(p.x + 26.0, p.y, p.w - 34.0, p.h),
        &comp.formats.clock_compact,
        (246, 248, 250, 245),
    );
}

fn draw_expanded_idle(
    comp: &Compositor,
    snap: &RenderSnapshot<'_>,
    glass: bool,
    hits: &mut Vec<HitRegion>,
) {
    let p = snap.pill;
    let vertical = snap.orientation == IslandOrientation::Vertical;

    // Top-right `···` menu button
    let menu_btn = RectF::new(p.right() - 46.0, p.y + 11.0, 34.0, 34.0);
    draw_button(comp, snap, menu_btn, 17.0, "···", false, glass, UiAction::OpenMenu, hits);

    // System stats pill
    let stats_text = if vertical {
        format_compact_capsule(snap.stats)
    } else {
        format_detailed_bar(snap.stats)
    };
    let badge_w = if vertical { (p.w - 64.0).max(120.0) } else { 316.0 };
    let badge_x = if vertical { p.x + 12.0 } else { p.x + (p.w - badge_w) * 0.5 };
    let badge_rect = RectF::new(badge_x, p.y + 14.0, badge_w, 24.0);
    fill_pill(comp, badge_rect, 12.0, glass, false);
    draw_text(comp, &stats_text, badge_rect, &comp.formats.small, (230, 238, 246, 240));

    // Clock + Date
    draw_text(
        comp,
        snap.clock_hm,
        RectF::new(p.x + 12.0, p.y + 44.0, p.w - 24.0, 48.0),
        &comp.formats.clock_big,
        (250, 252, 255, 255),
    );
    draw_text(
        comp,
        snap.clock_date,
        RectF::new(p.x + 12.0, p.y + 92.0, p.w - 24.0, 22.0),
        &comp.formats.body_center,
        (206, 216, 228, 232),
    );

    // Customizable quick tools row / grid
    let tools = snap.visible_tools;
    if tools.is_empty() {
        return;
    }

    let cols = if vertical { 2 } else { tools.len().min(4) };
    let gap = 8.0;
    let btn_h = 36.0;
    let total_w = p.w - 32.0;
    let btn_w = ((total_w - gap * (cols.saturating_sub(1) as f32)) / cols.max(1) as f32).min(104.0);
    let row_w = btn_w * cols as f32 + gap * (cols.saturating_sub(1) as f32);
    let start_x = p.x + (p.w - row_w) * 0.5;
    let start_y = p.y + 128.0;

    for (i, &kind) in tools.iter().enumerate() {
        let row = i / cols;
        let col = i % cols;
        let bx = start_x + col as f32 * (btn_w + gap);
        let by = start_y + row as f32 * (btn_h + gap);
        let label = match kind {
            IdleToolKind::Shelf if !snap.shelf_items.is_empty() => format!("暂存 {}", snap.shelf_items.len()),
            IdleToolKind::Clipboard if !snap.clipboard_entries.is_empty() => format!("剪贴板 {}", snap.clipboard_entries.len()),
            _ => kind.label().to_string(),
        };
        draw_button(
            comp,
            snap,
            RectF::new(bx, by, btn_w, btn_h),
            16.0,
            &label,
            false,
            glass,
            UiAction::OpenTool(kind),
            hits,
        );
    }
}

fn draw_expanded_media(
    comp: &Compositor,
    snap: &RenderSnapshot<'_>,
    glass: bool,
    hits: &mut Vec<HitRegion>,
) {
    let p = snap.pill;
    let vertical = snap.orientation == IslandOrientation::Vertical;

    let (art_rect, meta_x, meta_y, meta_w, ctrl_y) = if vertical {
        let art_s = 108.0;
        let ar = RectF::new(p.x + (p.w - art_s) * 0.5, p.y + 20.0, art_s, art_s);
        (ar, p.x + 16.0, p.y + 140.0, p.w - 32.0, p.bottom() - 68.0)
    } else {
        let art_s = 92.0;
        let ar = RectF::new(p.x + 18.0, p.y + 16.0, art_s, art_s);
        (ar, p.x + 124.0, p.y + 18.0, p.w - 142.0, p.bottom() - 62.0)
    };

    draw_album_art(comp, snap.art_bitmap, art_rect, 20.0);

    // Multi-session switcher arrows
    if snap.media.session_count > 1 {
        let prev_s = RectF::new(art_rect.x + 4.0, art_rect.y + art_rect.h * 0.5 - 14.0, 26.0, 28.0);
        let next_s = RectF::new(art_rect.right() - 30.0, art_rect.y + art_rect.h * 0.5 - 14.0, 26.0, 28.0);
        draw_button(comp, snap, prev_s, 13.0, "‹", false, true, UiAction::MediaPrevSession, hits);
        draw_button(comp, snap, next_s, 13.0, "›", false, true, UiAction::MediaNextSession, hits);
    }

    // Title & Artist
    let title_fmt = if vertical { &comp.formats.title_center } else { &comp.formats.title };
    let artist_fmt = if vertical { &comp.formats.body_center } else { &comp.formats.body };
    draw_text(comp, &snap.media.title, RectF::new(meta_x, meta_y, meta_w, 24.0), title_fmt, (248, 251, 255, 255));
    draw_text(comp, &snap.media.artist, RectF::new(meta_x, meta_y + 26.0, meta_w, 20.0), artist_fmt, (198, 210, 224, 232));

    // Interactive 26px touch seek bar
    if snap.media.duration_secs > 0.5 {
        let bar_y = meta_y + 56.0;
        let track_rect = RectF::new(meta_x + 38.0, bar_y, (meta_w - 76.0).max(40.0), 26.0);
        let ratio = snap.seeking_ratio.unwrap_or_else(|| snap.media.progress_ratio(snap.now_ms));
        let cur_secs = if let Some(r) = snap.seeking_ratio {
            r as f64 * snap.media.duration_secs
        } else {
            snap.media.estimated_position_secs(snap.now_ms)
        };
        let elapsed_str = format_media_time(cur_secs);
        let total_str = format_media_time(snap.media.duration_secs);

        draw_text(comp, &elapsed_str, RectF::new(meta_x, bar_y, 34.0, 26.0), &comp.formats.micro, (196, 208, 222, 220));
        draw_text(comp, &total_str, RectF::new(track_rect.right() + 4.0, bar_y, 34.0, 26.0), &comp.formats.micro, (176, 188, 204, 200));

        let line_h = if snap.seeking_ratio.is_some() { 6.0 } else { 4.5 };
        let line_y = bar_y + (26.0 - line_h) * 0.5;
        comp.set_rgba8(255, 255, 255, 55);
        unsafe {
            comp.d2d_ctx.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: to_d2d(RectF::new(track_rect.x, line_y, track_rect.w, line_h)),
                    radiusX: line_h * 0.5,
                    radiusY: line_h * 0.5,
                },
                &comp.brush,
            );
        }
        let fill_w = (track_rect.w * ratio.clamp(0.0, 1.0)).max(line_h);
        let (ar, ag, ab, _) = snap.ambient_color.as_f32_rgba(1.0);
        comp.set_color(ar, ag, ab, 0.96);
        unsafe {
            comp.d2d_ctx.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: to_d2d(RectF::new(track_rect.x, line_y, fill_w, line_h)),
                    radiusX: line_h * 0.5,
                    radiusY: line_h * 0.5,
                },
                &comp.brush,
            );
        }
        if snap.seeking_ratio.is_some() {
            fill_circle(comp, track_rect.x + fill_w, bar_y + 13.0, 6.0, (255, 255, 255, 250));
        }
        hits.push(HitRegion {
            rect: track_rect,
            action: UiAction::MediaSeekBar(track_rect),
        });
    }

    // Playback buttons
    let cx = p.x + p.w * 0.5;
    let prev_r = RectF::new(cx - 88.0, ctrl_y + 3.0, 42.0, 42.0);
    let play_r = RectF::new(cx - 24.0, ctrl_y, 48.0, 48.0);
    let next_r = RectF::new(cx + 46.0, ctrl_y + 3.0, 42.0, 42.0);

    draw_button(comp, snap, prev_r, 21.0, "⏮", false, glass, UiAction::MediaPrev, hits);
    let play_glyph = if snap.media.is_playing { "⏸" } else { "▶" };
    draw_button(comp, snap, play_r, 24.0, play_glyph, true, glass, UiAction::MediaPlayPause, hits);
    draw_button(comp, snap, next_r, 21.0, "⏭", false, glass, UiAction::MediaNext, hits);
}

fn draw_expanded_timer(
    comp: &Compositor,
    snap: &RenderSnapshot<'_>,
    glass: bool,
    hits: &mut Vec<HitRegion>,
) {
    let p = snap.pill;
    let time_str = snap.timer.format_display(snap.now_unix_ms);
    let caption = if snap.timer.completed {
        "时间到"
    } else if snap.timer.mode == TimerMode::Countdown {
        "专注倒计时"
    } else {
        "秒表"
    };

    draw_text(comp, &time_str, RectF::new(p.x + 12.0, p.y + 14.0, p.w - 24.0, 48.0), &comp.formats.clock_big, (250, 252, 255, 255));
    draw_text(comp, caption, RectF::new(p.x + 12.0, p.y + 62.0, p.w - 24.0, 20.0), &comp.formats.small, (206, 216, 228, 230));

    let cx = p.x + p.w * 0.5;
    let row_y = p.y + 90.0;
    let toggle_label = if snap.timer.is_running() { "暂停" } else { "开始" };
    if snap.timer.mode == TimerMode::Countdown {
        draw_button(comp, snap, RectF::new(cx - 122.0, row_y, 38.0, 38.0), 19.0, "−", false, glass, UiAction::TimerMinus, hits);
        draw_button(comp, snap, RectF::new(cx - 76.0, row_y, 72.0, 38.0), 19.0, toggle_label, true, glass, UiAction::TimerToggle, hits);
        draw_button(comp, snap, RectF::new(cx + 4.0, row_y, 72.0, 38.0), 19.0, "重置", false, glass, UiAction::TimerReset, hits);
        draw_button(comp, snap, RectF::new(cx + 84.0, row_y, 38.0, 38.0), 19.0, "+", false, glass, UiAction::TimerPlus, hits);
    } else {
        draw_button(comp, snap, RectF::new(cx - 78.0, row_y, 74.0, 38.0), 19.0, toggle_label, true, glass, UiAction::TimerToggle, hits);
        draw_button(comp, snap, RectF::new(cx + 4.0, row_y, 74.0, 38.0), 19.0, "重置", false, glass, UiAction::TimerReset, hits);
    }

    let mode_y = row_y + 46.0;
    draw_button(comp, snap, RectF::new(cx - 80.0, mode_y, 76.0, 28.0), 14.0, "秒表", snap.timer.mode == TimerMode::Stopwatch, glass, UiAction::TimerSetMode(TimerMode::Stopwatch), hits);
    draw_button(comp, snap, RectF::new(cx + 4.0, mode_y, 76.0, 28.0), 14.0, "倒计时", snap.timer.mode == TimerMode::Countdown, glass, UiAction::TimerSetMode(TimerMode::Countdown), hits);
}

fn draw_volume_notice(comp: &Compositor, snap: &RenderSnapshot<'_>) {
    let p = snap.pill;
    let label = if snap.volume.muted { "已静音" } else { "音量" };
    let pct_str = format!("{}%", snap.volume.percent);
    draw_text(comp, label, RectF::new(p.x + 20.0, p.y + 14.0, 90.0, 22.0), &comp.formats.title, (246, 250, 255, 250));
    draw_text(comp, &pct_str, RectF::new(p.right() - 72.0, p.y + 14.0, 52.0, 22.0), &comp.formats.title_center, (246, 250, 255, 250));

    let bar = RectF::new(p.x + 20.0, p.y + 46.0, p.w - 40.0, 8.0);
    comp.set_rgba8(255, 255, 255, 50);
    unsafe {
        comp.d2d_ctx.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT { rect: to_d2d(bar), radiusX: 4.0, radiusY: 4.0 },
            &comp.brush,
        );
    }
    let ratio = if snap.volume.muted { 0.0 } else { snap.volume.percent as f32 / 100.0 };
    if ratio > 0.01 {
        comp.set_rgba8(116, 198, 255, 245);
        unsafe {
            comp.d2d_ctx.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: to_d2d(RectF::new(bar.x, bar.y, (bar.w * ratio).max(8.0), bar.h)),
                    radiusX: 4.0,
                    radiusY: 4.0,
                },
                &comp.brush,
            );
        }
    }
}

fn draw_battery_notice(comp: &Compositor, snap: &RenderSnapshot<'_>) {
    let p = snap.pill;
    let (title, detail, pct, charging) = match snap.battery {
        Some(b) => (b.title.as_str(), b.detail.as_str(), b.percent, b.charging),
        None => ("电池", "--%", 100, false),
    };
    draw_text(comp, title, RectF::new(p.x + 20.0, p.y + 14.0, 140.0, 22.0), &comp.formats.title, (246, 250, 255, 250));
    draw_text(comp, detail, RectF::new(p.right() - 74.0, p.y + 14.0, 54.0, 22.0), &comp.formats.title_center, (246, 250, 255, 250));

    let bar = RectF::new(p.x + 20.0, p.y + 46.0, p.w - 40.0, 8.0);
    comp.set_rgba8(255, 255, 255, 50);
    unsafe {
        comp.d2d_ctx.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT { rect: to_d2d(bar), radiusX: 4.0, radiusY: 4.0 },
            &comp.brush,
        );
    }
    if charging {
        comp.set_rgba8(52, 211, 153, 245);
    } else if pct <= 15 {
        comp.set_rgba8(245, 158, 11, 245);
    } else {
        comp.set_rgba8(226, 234, 242, 235);
    }
    let ratio = (pct as f32 / 100.0).clamp(0.04, 1.0);
    unsafe {
        comp.d2d_ctx.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: to_d2d(RectF::new(bar.x, bar.y, bar.w * ratio, bar.h)),
                radiusX: 4.0,
                radiusY: 4.0,
            },
            &comp.brush,
        );
    }
}

fn draw_toast_notice(comp: &Compositor, snap: &RenderSnapshot<'_>) {
    let p = snap.pill;
    fill_circle(comp, p.x + 22.0, p.y + 26.0, 4.5, (56, 189, 248, 245));
    draw_text(comp, snap.toast_title, RectF::new(p.x + 34.0, p.y + 14.0, p.w - 50.0, 24.0), &comp.formats.title, (248, 251, 255, 255));
    draw_text(comp, snap.toast_body, RectF::new(p.x + 20.0, p.y + 44.0, p.w - 40.0, p.h - 56.0), &comp.formats.body_wrap, (212, 222, 234, 235));
}

fn draw_shelf(comp: &Compositor, snap: &RenderSnapshot<'_>, glass: bool, hits: &mut Vec<HitRegion>) {
    let p = snap.pill;
    fill_circle(comp, p.x + 22.0, p.y + 27.0, 4.0, (99, 210, 255, 245));
    let title = if snap.shelf_items.is_empty() {
        "文件暂存".to_string()
    } else {
        format!("文件暂存 · {} 项", snap.shelf_items.len())
    };
    draw_text(comp, &title, RectF::new(p.x + 32.0, p.y + 14.0, 180.0, 26.0), &comp.formats.title, (248, 251, 255, 255));

    let mut rx = p.right() - 14.0;
    let close_r = RectF::new(rx - 52.0, p.y + 12.0, 52.0, 30.0);
    draw_button(comp, snap, close_r, 12.0, "关闭", false, glass, UiAction::ShelfClose, hits);
    rx -= 58.0;
    if !snap.shelf_items.is_empty() {
        let clear_r = RectF::new(rx - 52.0, p.y + 12.0, 52.0, 30.0);
        draw_button(comp, snap, clear_r, 12.0, "清空", false, glass, UiAction::ShelfClear, hits);
        rx -= 58.0;
        let copy_r = RectF::new(rx - 72.0, p.y + 12.0, 72.0, 30.0);
        draw_button(comp, snap, copy_r, 12.0, "复制全部", true, glass, UiAction::ShelfCopyAll, hits);
    }

    let body = RectF::new(p.x + 14.0, p.y + 50.0, p.w - 28.0, p.h - 62.0);
    if snap.shelf_items.is_empty() {
        fill_pill(comp, body, 14.0, glass, snap.file_drag_hover);
        let msg = if snap.file_drag_hover {
            "松手即可放入灵动岛暂存"
        } else {
            "将任意文件或文件夹拖到这里暂存\n之后可随时一键复制到剪贴板"
        };
        draw_text(comp, msg, body.inset(12.0), &comp.formats.body_center, (220, 232, 244, 235));
        return;
    }

    let row_h = 44.0;
    let gap = 6.0;
    for (i, item) in snap.shelf_items.iter().enumerate() {
        let y = body.y + i as f32 * (row_h + gap) - snap.scroll_offset;
        if y + row_h < body.y || y > body.bottom() {
            continue;
        }
        let row = RectF::new(body.x, y, body.w, row_h);
        fill_pill(comp, row, 12.0, glass, false);
        draw_text(comp, &item.name, RectF::new(row.x + 12.0, row.y + 4.0, row.w - 110.0, 20.0), &comp.formats.body, (246, 250, 255, 250));
        let sub = ShelfStore::format_size(item.size_bytes, item.is_dir);
        draw_text(comp, &sub, RectF::new(row.x + 12.0, row.y + 23.0, row.w - 110.0, 16.0), &comp.formats.micro, (180, 194, 210, 215));
        draw_button(comp, snap, RectF::new(row.right() - 88.0, row.y + 7.0, 48.0, 30.0), 10.0, "复制", false, glass, UiAction::ShelfCopyOne(item.full_path.clone()), hits);
        draw_button(comp, snap, RectF::new(row.right() - 36.0, row.y + 7.0, 30.0, 30.0), 15.0, "×", false, glass, UiAction::ShelfRemove(item.full_path.clone()), hits);
    }
}

fn draw_clipboard(comp: &Compositor, snap: &RenderSnapshot<'_>, glass: bool, hits: &mut Vec<HitRegion>) {
    let p = snap.pill;
    fill_circle(comp, p.x + 22.0, p.y + 27.0, 4.0, (167, 139, 250, 245));
    let title = if snap.clipboard_entries.is_empty() {
        "剪贴板历史".to_string()
    } else {
        format!("剪贴板历史 · {} 条", snap.clipboard_entries.len())
    };
    draw_text(comp, &title, RectF::new(p.x + 32.0, p.y + 14.0, 190.0, 26.0), &comp.formats.title, (248, 251, 255, 255));

    draw_button(comp, snap, RectF::new(p.right() - 66.0, p.y + 12.0, 52.0, 30.0), 12.0, "关闭", false, glass, UiAction::ClipboardClose, hits);
    if !snap.clipboard_entries.is_empty() {
        draw_button(comp, snap, RectF::new(p.right() - 124.0, p.y + 12.0, 52.0, 30.0), 12.0, "清空", false, glass, UiAction::ClipboardClear, hits);
    }

    let body = RectF::new(p.x + 14.0, p.y + 50.0, p.w - 28.0, p.h - 62.0);
    if snap.clipboard_entries.is_empty() {
        fill_pill(comp, body, 14.0, glass, false);
        draw_text(comp, "暂无剪贴板记录\nCtrl+C 复制文字后会纯内存暂存在这里（绝不写日志）", body.inset(12.0), &comp.formats.body_center, (216, 228, 240, 230));
        return;
    }

    let row_h = 44.0;
    let gap = 6.0;
    for (i, entry) in snap.clipboard_entries.iter().enumerate() {
        let y = body.y + i as f32 * (row_h + gap) - snap.scroll_offset;
        if y + row_h < body.y || y > body.bottom() {
            continue;
        }
        let row = RectF::new(body.x, y, body.w, row_h);
        fill_pill(comp, row, 12.0, glass, false);
        draw_text(comp, &entry.preview, RectF::new(row.x + 12.0, row.y + 4.0, row.w - 110.0, 20.0), &comp.formats.body, (246, 250, 255, 250));
        let sub = format!("{} · {} 字", entry.time_label, entry.char_count);
        draw_text(comp, &sub, RectF::new(row.x + 12.0, row.y + 23.0, row.w - 110.0, 16.0), &comp.formats.micro, (180, 194, 210, 215));
        draw_button(comp, snap, RectF::new(row.right() - 88.0, row.y + 7.0, 48.0, 30.0), 10.0, "复制", false, glass, UiAction::ClipboardCopy(entry.id), hits);
        draw_button(comp, snap, RectF::new(row.right() - 36.0, row.y + 7.0, 30.0, 30.0), 15.0, "×", false, glass, UiAction::ClipboardRemove(entry.id), hits);
    }
}

fn draw_quick_menu(comp: &Compositor, snap: &RenderSnapshot<'_>, glass: bool, hits: &mut Vec<HitRegion>) {
    let p = snap.pill;

    // Header: Title + `完全关闭` + `×`
    fill_circle(comp, p.x + 22.0, p.y + 27.0, 4.0, (52, 211, 153, 245));
    draw_text(comp, "菜单设置", RectF::new(p.x + 32.0, p.y + 14.0, 140.0, 26.0), &comp.formats.title, (250, 252, 255, 255));
    draw_danger_button(comp, snap, RectF::new(p.right() - 128.0, p.y + 11.0, 74.0, 32.0), "完全关闭", UiAction::ExitApp, hits);
    draw_button(comp, snap, RectF::new(p.right() - 46.0, p.y + 11.0, 32.0, 32.0), 16.0, "×", false, glass, UiAction::CloseMenu, hits);

    // 4-tab bar
    let tab_bar = RectF::new(p.x + 14.0, p.y + 50.0, p.w - 28.0, 36.0);
    fill_pill(comp, tab_bar, 12.0, glass, false);
    let tabs = [
        (MenuTab::Appearance, "外观"),
        (MenuTab::Tools, "工具"),
        (MenuTab::Privacy, "隐私"),
        (MenuTab::Power, "功耗"),
    ];
    let tw = (tab_bar.w - 10.0) / 4.0;
    for (i, (tab, label)) in tabs.iter().enumerate() {
        let r = RectF::new(tab_bar.x + 3.0 + i as f32 * (tw + 1.3), tab_bar.y + 3.0, tw, 30.0);
        draw_button(comp, snap, r, 9.5, label, snap.menu_tab == *tab, glass, UiAction::SwitchTab(*tab), hits);
    }

    let body = RectF::new(p.x + 14.0, p.y + 94.0, p.w - 28.0, p.h - 106.0);
    let mut y = body.y - snap.scroll_offset;

    match snap.menu_tab {
        MenuTab::Appearance => {
            y = draw_section_label(comp, "主题皮肤", body, y);
            let skin = snap.settings.skin();
            y = draw_chip_row(comp, snap, body, y, glass, &[
                ("近黑 · 经典", skin == IslandSkin::Default, UiAction::SetSkin(IslandSkin::Default)),
                ("磨砂毛玻璃", skin == IslandSkin::Acrylic, UiAction::SetSkin(IslandSkin::Acrylic)),
                ("液态玻璃", skin == IslandSkin::Glass, UiAction::SetSkin(IslandSkin::Glass)),
            ], hits);

            y = draw_section_label(comp, "空闲胶囊表现", body, y);
            let idle = snap.settings.idle_capsule();
            y = draw_chip_row(comp, snap, body, y, glass, &[
                ("纯胶囊", idle == IdleCapsuleStyle::Minimal, UiAction::SetIdleCapsule(IdleCapsuleStyle::Minimal)),
                ("精简时钟", idle == IdleCapsuleStyle::Clock, UiAction::SetIdleCapsule(IdleCapsuleStyle::Clock)),
                ("系统监控", idle == IdleCapsuleStyle::Stats, UiAction::SetIdleCapsule(IdleCapsuleStyle::Stats)),
                ("时钟+监控", idle == IdleCapsuleStyle::ClockAndStats, UiAction::SetIdleCapsule(IdleCapsuleStyle::ClockAndStats)),
            ], hits);

            y = draw_section_label(comp, "光效与开机启动", body, y);
            y = draw_chip_row(comp, snap, body, y, glass, &[
                ("专辑氛围光", snap.settings.show_ambient_glow, UiAction::ToggleAmbientGlow),
                ("边缘呼吸流光", snap.settings.show_edge_glow, UiAction::ToggleEdgeGlow),
                ("开机启动", snap.startup_enabled, UiAction::ToggleStartup),
            ], hits);

            if snap.monitors.len() > 1 {
                y = draw_section_label(comp, "显示屏幕", body, y);
                let mut mon_chips = Vec::new();
                for m in snap.monitors {
                    let selected = match &snap.settings.monitor_device_name {
                        None => m.is_primary,
                        Some(name) => name.eq_ignore_ascii_case(&m.device_name),
                    };
                    let target = if m.is_primary { None } else { Some(m.device_name.clone()) };
                    mon_chips.push((m.label.as_str(), selected, UiAction::SelectMonitor(target)));
                }
                y = draw_chip_row(comp, snap, body, y, glass, &mon_chips, hits);
            }

            y = draw_section_label(comp, "停靠位置（也可拖动岛体甩出吸附）", body, y);
            let dock_items: Vec<(&str, bool, UiAction)> = DockAnchor::ALL
                .iter()
                .map(|&a| (a.label(), a == snap.current_anchor, UiAction::SetDock(a)))
                .collect();
            y = draw_chip_row(comp, snap, body, y, glass, &dock_items, hits);

            if y < body.bottom() && y + 20.0 > body.y {
                draw_text(
                    comp,
                    "提示：播放或计时展开时，双击空白区可与原主界面互切。",
                    RectF::new(body.x + 2.0, y + 2.0, body.w - 4.0, 20.0),
                    &comp.formats.micro,
                    (190, 204, 220, 210),
                );
            }
        }
        MenuTab::Tools => {
            if y >= body.y - 24.0 && y <= body.bottom() {
                draw_text(
                    comp,
                    "展开待机卡快捷工具（开关显隐 · 上下调位）",
                    RectF::new(body.x + 2.0, y, body.w - 86.0, 26.0),
                    &comp.formats.small,
                    (206, 218, 232, 230),
                );
                draw_button(comp, snap, RectF::new(body.right() - 78.0, y, 78.0, 26.0), 10.0, "恢复默认", false, glass, UiAction::ResetTools, hits);
            }
            y += 32.0;

            let slots = snap.tool_slots;
            for (i, slot) in slots.iter().enumerate() {
                let row = RectF::new(body.x, y, body.w, 40.0);
                if row.bottom() >= body.y && row.y <= body.bottom() {
                    fill_pill(comp, row, 11.0, glass, false);
                    let vis_lbl = if slot.visible { "● 显示" } else { "○ 隐藏" };
                    draw_button(
                        comp,
                        snap,
                        RectF::new(row.x + 6.0, row.y + 5.0, 66.0, 30.0),
                        10.0,
                        vis_lbl,
                        slot.visible,
                        glass,
                        UiAction::ToggleToolVisible(slot.kind),
                        hits,
                    );
                    let name = format!("{}. {}", i + 1, slot.kind.label());
                    draw_text(
                        comp,
                        &name,
                        RectF::new(row.x + 80.0, row.y, row.w - 204.0, row.h),
                        &comp.formats.body,
                        if slot.visible { (248, 251, 255, 255) } else { (170, 184, 200, 195) },
                    );
                    draw_button(comp, snap, RectF::new(row.right() - 120.0, row.y + 5.0, 46.0, 30.0), 10.0, "打开", false, glass, UiAction::OpenTool(slot.kind), hits);
                    if i > 0 {
                        draw_button(comp, snap, RectF::new(row.right() - 68.0, row.y + 5.0, 30.0, 30.0), 10.0, "↑", false, glass, UiAction::MoveTool(slot.kind, -1), hits);
                    }
                    if i + 1 < slots.len() {
                        draw_button(comp, snap, RectF::new(row.right() - 34.0, row.y + 5.0, 30.0, 30.0), 10.0, "↓", false, glass, UiAction::MoveTool(slot.kind, 1), hits);
                    }
                }
                y += 46.0;
            }
        }
        MenuTab::Privacy => {
            y = draw_section_label(comp, "通知与隐身", body, y);
            y = draw_chip_row(comp, snap, body, y, glass, &[
                ("系统通知送达灵动岛", snap.settings.notification_center, UiAction::ToggleNotifications),
                ("临时隐身（收成小点）", snap.settings.stealth, UiAction::ToggleStealth),
            ], hits);

            y = draw_section_label(comp, "已加入隐身名单（点击移除）", body, y);
            if snap.settings.hide_processes.is_empty() {
                if y + 20.0 >= body.y && y <= body.bottom() {
                    draw_text(comp, "尚未添加隐身应用", RectF::new(body.x + 4.0, y, body.w, 22.0), &comp.formats.micro, (175, 190, 206, 205));
                }
                y += 28.0;
            } else {
                let items: Vec<(String, bool, UiAction)> = snap
                    .settings
                    .hide_processes
                    .iter()
                    .map(|p| (format!("{p} ×"), true, UiAction::RemoveHideProcess(p.clone())))
                    .collect();
                let refs: Vec<(&str, bool, UiAction)> = items.iter().map(|(s, a, act)| (s.as_str(), *a, act.clone())).collect();
                y = draw_chip_row(comp, snap, body, y, glass, &refs, hits);
            }

            let mut hdr_chips: Vec<(&str, bool, UiAction)> = vec![("刷新运行列表", false, UiAction::RefreshRunningApps)];
            let sug_label = snap.suggested_app.map(|s| format!("添加先前: {s}"));
            if let (Some(sug), Some(lbl)) = (snap.suggested_app, sug_label.as_deref()) {
                hdr_chips.insert(0, (lbl, false, UiAction::AddHideProcess(sug.to_string())));
            }
            y = draw_section_label(comp, "正在运行（点击加入隐身名单）", body, y);
            y = draw_chip_row(comp, snap, body, y, glass, &hdr_chips, hits);
            let run_refs: Vec<(&str, bool, UiAction)> = snap
                .running_apps
                .iter()
                .map(|p| (p.as_str(), false, UiAction::AddHideProcess(p.clone())))
                .collect();
            let _ = draw_chip_row(comp, snap, body, y, glass, &run_refs, hits);
        }
        MenuTab::Power => {
            let tier_name = match snap.power_budget.tier {
                EffectivePowerTier::Eco => "极省电 Eco (≤30fps · 静置0Hz休眠)",
                EffectivePowerTier::Balanced => "均衡核显 (60fps · 12Hz脏检查)",
                EffectivePowerTier::Quality => "独显高画质 (90fps · 30Hz零回读)",
            };
            let gpu_name = if snap.power_env.software_adapter {
                "软件渲染"
            } else if snap.power_env.integrated_gpu {
                "集成核显"
            } else {
                "独立显卡"
            };
            let pwr_name = if snap.power_env.windows_power_saver {
                "电池 · 省电模式"
            } else if snap.power_env.on_battery {
                "电池供电"
            } else {
                "交流电源"
            };

            let card = RectF::new(body.x, y, body.w, 62.0);
            fill_pill(comp, card, 12.0, glass, false);
            let line1 = format!("当前档位：{tier_name}");
            let line2 = format!("硬件：{gpu_name} · {pwr_name} · 进程内存：{:.1} MB", snap.working_set_mb);
            draw_text(comp, &line1, RectF::new(card.x + 12.0, card.y + 8.0, card.w - 24.0, 22.0), &comp.formats.body, (168, 240, 214, 250));
            draw_text(comp, &line2, RectF::new(card.x + 12.0, card.y + 32.0, card.w - 24.0, 20.0), &comp.formats.small, (216, 228, 240, 230));
            y += 72.0;

            y = draw_section_label(comp, "性能与功耗策略", body, y);
            let prof = snap.settings.performance();
            y = draw_chip_row(comp, snap, body, y, glass, &[
                ("自动适配（推荐）", prof == PerformanceProfile::Auto, UiAction::SetPerformance(PerformanceProfile::Auto)),
                ("极省电 Eco", prof == PerformanceProfile::Eco, UiAction::SetPerformance(PerformanceProfile::Eco)),
                ("核显均衡", prof == PerformanceProfile::Balanced, UiAction::SetPerformance(PerformanceProfile::Balanced)),
                ("高画质", prof == PerformanceProfile::Quality, UiAction::SetPerformance(PerformanceProfile::Quality)),
            ], hits);

            if y < body.bottom() {
                draw_text(
                    comp,
                    "Rust 原生 DirectComposition 架构：静置态进入操作系统深度休眠（0 轮询），系统监控仅在可见时懒采样，切电池或开启系统省电模式自动降功耗。",
                    RectF::new(body.x + 2.0, y + 4.0, body.w - 4.0, 54.0),
                    &comp.formats.body_wrap,
                    (194, 208, 224, 220),
                );
            }
        }
    }
}

fn draw_section_label(comp: &Compositor, text: &str, body: RectF, y: f32) -> f32 {
    if y + 20.0 >= body.y && y <= body.bottom() {
        draw_text(comp, text, RectF::new(body.x + 2.0, y, body.w - 4.0, 20.0), &comp.formats.small, (198, 212, 226, 232));
    }
    y + 24.0
}

fn draw_chip_row(
    comp: &Compositor,
    snap: &RenderSnapshot<'_>,
    body: RectF,
    mut y: f32,
    glass: bool,
    items: &[(&str, bool, UiAction)],
    hits: &mut Vec<HitRegion>,
) -> f32 {
    let mut x = body.x;
    let h = 32.0;
    let gap = 6.0;
    for (label, active, action) in items {
        let char_w: f32 = label.chars().map(|c| if c.is_ascii() { 7.5 } else { 13.0 }).sum();
        let w = (char_w + 24.0).clamp(52.0, body.w);
        if x > body.x && x + w > body.right() + 0.5 {
            x = body.x;
            y += h + gap;
        }
        let r = RectF::new(x, y, w, h);
        if r.bottom() >= body.y && r.y <= body.bottom() {
            draw_button(comp, snap, r, 11.0, label, *active, glass, action.clone(), hits);
        }
        x += w + gap;
    }
    y + h + 10.0
}

fn draw_button(
    comp: &Compositor,
    snap: &RenderSnapshot<'_>,
    rect: RectF,
    radius: f32,
    label: &str,
    active: bool,
    glass: bool,
    action: UiAction,
    hits: &mut Vec<HitRegion>,
) {
    let hovered = snap.hover_pt.map(|pt| rect.contains(pt.x, pt.y)).unwrap_or(false);
    let pressed = snap.pressed_pt.map(|pt| rect.contains(pt.x, pt.y)).unwrap_or(false);
    let draw_rect = if pressed { rect.inset(1.0) } else { rect };

    let (fill, stroke, text_col) = if glass {
        if active {
            (
                if pressed { (42, 118, 96, 232) } else if hovered { (58, 152, 124, 226) } else { (48, 132, 108, 210) },
                (168, 240, 214, 190),
                (250, 253, 255, 255),
            )
        } else {
            (
                if pressed { (28, 42, 60, 200) } else if hovered { (20, 30, 44, 165) } else { (12, 18, 28, 126) },
                (244, 251, 255, 118),
                (245, 249, 253, 250),
            )
        }
    } else if active {
        (
            if pressed { (215, 224, 234, 255) } else { (242, 246, 250, 255) },
            (255, 255, 255, 0),
            (16, 20, 26, 255),
        )
    } else {
        (
            if pressed { (62, 72, 86, 235) } else if hovered { (48, 56, 68, 235) } else { (32, 38, 48, 228) },
            (255, 255, 255, 28),
            (242, 246, 252, 248),
        )
    };

    let rr = D2D1_ROUNDED_RECT {
        rect: to_d2d(draw_rect),
        radiusX: radius,
        radiusY: radius,
    };
    comp.set_rgba8(fill.0, fill.1, fill.2, fill.3);
    unsafe { comp.d2d_ctx.FillRoundedRectangle(&rr, &comp.brush) };
    if stroke.3 > 0 {
        comp.set_rgba8(stroke.0, stroke.1, stroke.2, stroke.3);
        unsafe { comp.d2d_ctx.DrawRoundedRectangle(&rr, &comp.brush, 1.0, None) };
    }
    draw_text(comp, label, draw_rect, &comp.formats.body_center, text_col);
    hits.push(HitRegion { rect, action });
}

fn draw_danger_button(
    comp: &Compositor,
    snap: &RenderSnapshot<'_>,
    rect: RectF,
    label: &str,
    action: UiAction,
    hits: &mut Vec<HitRegion>,
) {
    let hovered = snap.hover_pt.map(|pt| rect.contains(pt.x, pt.y)).unwrap_or(false);
    let pressed = snap.pressed_pt.map(|pt| rect.contains(pt.x, pt.y)).unwrap_or(false);
    let draw_rect = if pressed { rect.inset(1.0) } else { rect };
    let fill = if pressed {
        (220, 38, 38, 236)
    } else if hovered {
        (185, 28, 28, 224)
    } else {
        (153, 27, 27, 196)
    };
    let rr = D2D1_ROUNDED_RECT {
        rect: to_d2d(draw_rect),
        radiusX: 12.0,
        radiusY: 12.0,
    };
    comp.set_rgba8(fill.0, fill.1, fill.2, fill.3);
    unsafe { comp.d2d_ctx.FillRoundedRectangle(&rr, &comp.brush) };
    comp.set_rgba8(252, 165, 165, 170);
    unsafe { comp.d2d_ctx.DrawRoundedRectangle(&rr, &comp.brush, 1.0, None) };
    draw_text(comp, label, draw_rect, &comp.formats.body_center, (254, 226, 226, 255));
    hits.push(HitRegion { rect, action });
}

fn fill_pill(comp: &Compositor, rect: RectF, radius: f32, glass: bool, highlight: bool) {
    let rr = D2D1_ROUNDED_RECT {
        rect: to_d2d(rect),
        radiusX: radius,
        radiusY: radius,
    };
    if highlight {
        comp.set_rgba8(56, 189, 248, 72);
    } else if glass {
        comp.set_rgba8(11, 17, 27, 128);
    } else {
        comp.set_rgba8(28, 34, 44, 218);
    }
    unsafe { comp.d2d_ctx.FillRoundedRectangle(&rr, &comp.brush) };
    if highlight {
        comp.set_rgba8(99, 210, 255, 180);
    } else if glass {
        comp.set_rgba8(244, 251, 255, 92);
    } else {
        comp.set_rgba8(255, 255, 255, 26);
    }
    unsafe { comp.d2d_ctx.DrawRoundedRectangle(&rr, &comp.brush, 1.0, None) };
}

fn draw_album_art(comp: &Compositor, bitmap: Option<&ID2D1Bitmap>, rect: RectF, radius: f32) {
    let rr = D2D1_ROUNDED_RECT {
        rect: to_d2d(rect),
        radiusX: radius,
        radiusY: radius,
    };
    if let Some(bmp) = bitmap {
        if let Some(geom) = unsafe {
            comp.d2d_factory
                .CreateRoundedRectangleGeometry(&rr)
                .ok()
                .and_then(|g| g.cast::<ID2D1Geometry>().ok())
        } {
            let params = D2D1_LAYER_PARAMETERS1 {
                contentBounds: to_d2d(rect),
                geometricMask: ManuallyDrop::new(Some(geom)),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            unsafe {
                comp.d2d_ctx.PushLayer(&params, None);
                let _ = ManuallyDrop::into_inner(params.geometricMask);
                comp.d2d_ctx.DrawBitmap(
                    bmp,
                    Some(&to_d2d(rect)),
                    1.0,
                    windows::Win32::Graphics::Direct2D::D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                    None,
                    None,
                );
                comp.d2d_ctx.PopLayer();
            }
            return;
        }
    }
    comp.set_rgba8(38, 46, 58, 220);
    unsafe { comp.d2d_ctx.FillRoundedRectangle(&rr, &comp.brush) };
    draw_text(comp, "♫", rect, &comp.formats.title_center, (180, 196, 214, 210));
}

fn fill_circle(comp: &Compositor, cx: f32, cy: f32, r: f32, rgba: (u8, u8, u8, u8)) {
    comp.set_rgba8(rgba.0, rgba.1, rgba.2, rgba.3);
    unsafe {
        comp.d2d_ctx.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: r,
                radiusY: r,
            },
            &comp.brush,
        );
    }
}

fn draw_text(
    comp: &Compositor,
    text: &str,
    rect: RectF,
    format: &IDWriteTextFormat,
    rgba: (u8, u8, u8, u8),
) {
    if text.is_empty() || rect.w <= 1.0 || rect.h <= 1.0 {
        return;
    }
    let wide: Vec<u16> = text.encode_utf16().collect();
    comp.set_rgba8(rgba.0, rgba.1, rgba.2, rgba.3);
    unsafe {
        comp.d2d_ctx.DrawText(
            &wide,
            format,
            &to_d2d(rect),
            &comp.brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

fn load_dot_color(cpu: u8) -> (u8, u8, u8, u8) {
    if cpu >= 75 {
        (251, 146, 60, 245)
    } else if cpu >= 40 {
        (56, 189, 248, 245)
    } else {
        (52, 211, 153, 245)
    }
}

fn to_d2d(r: RectF) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.right(),
        bottom: r.bottom(),
    }
}
