use crate::platform::monitors::MonitorDesc;
use crate::render::dcomp::Compositor;
use crate::services::audio::VolumeReading;
use crate::services::camera_svc::CameraDeviceInfo;
use crate::services::live_translate_svc::LivePhase;
use crate::services::power_svc::PowerAnnouncement;
use island_core::clipboard::ClipboardEntry;
use island_core::geometry::{PointF, RectF};
use island_core::glow::EdgeGlowSample;
use island_core::layout::{DockAnchor, IslandMode, IslandOrientation};
use island_core::live_translate::CaptionEntry;
use island_core::media::{format_media_time, NowPlaying, RgbColor};
use island_core::power::{EffectivePowerTier, PerformanceProfile, PowerBudget, PowerEnvironment};
use island_core::settings::{AppSettings, IdleCapsuleStyle, IdleToolKind, IslandSkin};
use island_core::shelf::{ShelfItem, ShelfStore};
use island_core::stats::{format_compact_capsule, format_detailed_bar, SystemSnapshot};
use island_core::timer::{IslandTimer, TimerMode};
use island_core::translation::{TranslateApiKind, TranslateApiOptions, TranslateDirection};
use std::mem::ManuallyDrop;
use windows::core::Interface;
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1Geometry, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_ELLIPSE, D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::IDWriteTextFormat;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuTab {
    Appearance,
    Tools,
    Translate,
    Privacy,
    Power,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditField {
    ApiUrl,
    ApiModel,
    ApiKey,
    ApiRegion,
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
    ClipboardTranslate(u64),
    ClipboardRemove(u64),
    // Translation & Live Translate
    TranslateConfirm,
    TranslateCopyResult,
    TranslateCycleDirection,
    TranslateClose,
    TranslateCurrentClipboard,
    LiveToggle,
    LiveStopOrCancel,
    LiveClearCaptions,
    LiveSetSourceLang(String),
    LiveSetTargetLang(String),
    LiveResizeGrip,
    SetTranslateDirection(TranslateDirection),
    SelectTranslateApi(TranslateApiKind),
    FocusEditField(EditField),
    PasteEditField(EditField),
    SaveTranslateApi,
    // Camera PiP
    CameraSwitchNext,
    CameraToggleMirror,
    CameraResizeGrip,
    CameraClose,
}

#[derive(Debug, Clone)]
pub struct HitRegion {
    pub rect: RectF,
    pub action: UiAction,
}

pub struct RenderSnapshot<'a> {
    pub pill: RectF,
    pub radius: f32,
    pub corner_n: f32,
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
    // Clipboard Translation state
    pub tr_source: &'a str,
    pub tr_result: Option<&'a str>,
    pub tr_error: Option<&'a str>,
    pub tr_busy: bool,
    pub tr_invited: bool,
    pub tr_direction: TranslateDirection,
    // Live Audio Translate state
    pub live_phase: LivePhase,
    pub live_status: &'a str,
    pub live_progress: Option<f32>,
    pub live_can_cancel: bool,
    pub live_captions: &'a [CaptionEntry],
    // Inline Translate API config editor
    pub api_draft: &'a TranslateApiOptions,
    pub api_edit_field: Option<EditField>,
    pub api_feedback: Option<&'a str>,
    // Camera PiP state
    pub camera_bitmap: Option<&'a ID2D1Bitmap>,
    pub camera_status: &'a str,
    pub camera_mirrored: bool,
    pub camera_devices: &'a [CameraDeviceInfo],
    pub camera_active_index: usize,
}

pub fn render_island(comp: &Compositor, snap: &RenderSnapshot<'_>, hits: &mut Vec<HitRegion>) {
    hits.clear();
    let d2d = &comp.d2d_ctx;
    let p = snap.pill;

    // Build exact Apple continuous superellipse (`Squircle`) matching v2 & HLSL `sdSquircle`.
    let outer_path = comp.create_squircle_geometry(p, snap.radius, snap.corner_n).ok();
    let stroke_pill = p.inset(0.75);
    let stroke_path = comp
        .create_squircle_geometry(stroke_pill, (snap.radius - 0.75).max(1.0), snap.corner_n)
        .ok();

    // 1. Pill background fill:
    //    - Classic Black: exact v2 3-stop obsidian vertical gradient (#181818 -> #080808 -> #000000)
    //    - Translucent fallback (only if DXGI DDA unavailable): frosted gradient glass shell
    if !snap.gpu_shaded {
        if let Some(ref geom) = outer_path {
            match snap.skin {
                IslandSkin::Default => {
                    if let Ok(grad) = comp.create_linear_gradient(
                        (p.x, p.y),
                        (p.x, p.bottom()),
                        &[
                            (0.0, (24, 24, 24, 255)),
                            (0.42, (8, 8, 8, 255)),
                            (1.0, (0, 0, 0, 255)),
                        ],
                    ) {
                        unsafe { d2d.FillGeometry(geom, &grad, None) };
                    } else {
                        comp.set_rgba8(10, 10, 12, 255);
                        unsafe { d2d.FillGeometry(geom, &comp.brush, None) };
                    }
                }
                IslandSkin::Acrylic => {
                    if let Ok(grad) = comp.create_linear_gradient(
                        (p.x, p.y),
                        (p.x, p.bottom()),
                        &[
                            (0.0, (32, 42, 56, 206)),
                            (0.45, (18, 24, 34, 214)),
                            (1.0, (12, 16, 24, 224)),
                        ],
                    ) {
                        unsafe { d2d.FillGeometry(geom, &grad, None) };
                    }
                }
                IslandSkin::Glass => {
                    if let Ok(grad) = comp.create_linear_gradient(
                        (p.x, p.y),
                        (p.x, p.bottom()),
                        &[
                            (0.0, (44, 60, 82, 168)),
                            (0.5, (16, 24, 36, 174)),
                            (1.0, (26, 38, 54, 184)),
                        ],
                    ) {
                        unsafe { d2d.FillGeometry(geom, &grad, None) };
                    }
                }
            }
        }
    }

    // 2. Subtle album-art ambient glow inside squircle
    if snap.ambient_alpha > 0.01 && !snap.show_as_dot {
        if let Some(ref geom) = outer_path {
            let (r, g, b, a) = snap.ambient_color.as_f32_rgba(snap.ambient_alpha * 0.24);
            comp.set_color(r, g, b, a);
            unsafe { d2d.FillGeometry(geom, &comp.brush, None) };
        }
    }

    // 3. Apple Liquid Glass specular gradient rim / Classic obsidian hairline bevel
    if let Some(ref sgeom) = stroke_path {
        if snap.skin == IslandSkin::Glass {
            // Dual-layer Apple Liquid Glass diagonal specular rim:
            // Bright diamond top-left highlight -> sheer crystal mid -> crisp bottom-right counter-reflection.
            if let Ok(rim) = comp.create_linear_gradient(
                (p.x + p.w * 0.04, p.y),
                (p.x + p.w * 0.96, p.bottom()),
                &[
                    (0.0, (255, 255, 255, 245)),
                    (0.20, (242, 250, 255, 178)),
                    (0.50, (220, 236, 250, 78)),
                    (0.80, (238, 248, 255, 152)),
                    (1.0, (255, 255, 255, 218)),
                ],
            ) {
                unsafe { d2d.DrawGeometry(sgeom, &rim, 1.55, None) };
            }
            // Delicate inner specular reflection lip (1.9px inset)
            if !snap.show_as_dot {
                let inner_r = p.inset(2.1);
                if let Ok(igeom) =
                    comp.create_squircle_geometry(inner_r, (snap.radius - 2.1).max(1.0), snap.corner_n)
                {
                    if let Ok(lip) = comp.create_linear_gradient(
                        (p.x, p.y),
                        (p.x, p.bottom()),
                        &[
                            (0.0, (255, 255, 255, 118)),
                            (0.26, (255, 255, 255, 22)),
                            (0.76, (255, 255, 255, 0)),
                            (1.0, (232, 244, 255, 72)),
                        ],
                    ) {
                        unsafe { d2d.DrawGeometry(&igeom, &lip, 1.0, None) };
                    }
                }
            }
        } else if snap.skin == IslandSkin::Acrylic {
            if let Ok(rim) = comp.create_linear_gradient(
                (p.x + p.w * 0.05, p.y),
                (p.x + p.w * 0.95, p.bottom()),
                &[
                    (0.0, (255, 255, 255, 224)),
                    (0.32, (246, 251, 255, 134)),
                    (0.66, (220, 232, 244, 88)),
                    (1.0, (252, 254, 255, 172)),
                ],
            ) {
                unsafe { d2d.DrawGeometry(sgeom, &rim, 1.4, None) };
            }
            if !snap.show_as_dot {
                let inner_r = p.inset(2.0);
                if let Ok(igeom) =
                    comp.create_squircle_geometry(inner_r, (snap.radius - 2.0).max(1.0), snap.corner_n)
                {
                    if let Ok(lip) = comp.create_linear_gradient(
                        (p.x, p.y),
                        (p.x, p.bottom()),
                        &[
                            (0.0, (255, 255, 255, 76)),
                            (0.28, (255, 255, 255, 10)),
                            (0.78, (255, 255, 255, 0)),
                            (1.0, (235, 245, 255, 44)),
                        ],
                    ) {
                        unsafe { d2d.DrawGeometry(&igeom, &lip, 0.9, None) };
                    }
                }
            }
        } else {
            // Classic Black hardware top-bevel hairline matching v2 Palette
            if let Ok(rim) = comp.create_linear_gradient(
                (p.x, p.y),
                (p.x, p.bottom()),
                &[
                    (0.0, (255, 255, 255, 58)),
                    (0.35, (255, 255, 255, 28)),
                    (1.0, (255, 255, 255, 16)),
                ],
            ) {
                unsafe { d2d.DrawGeometry(sgeom, &rim, 1.35, None) };
            }
        }

        // 4. Dynamic edge breathing glow stroke
        if snap.edge_glow.opacity > 0.02 && !snap.show_as_dot {
            let (r, g, b, a) = snap.edge_glow.color.as_f32_rgba(snap.edge_glow.opacity * 0.85);
            comp.set_color(r, g, b, a);
            unsafe { d2d.DrawGeometry(sgeom, &comp.brush, 2.0, None) };
        }
    }

    if snap.show_as_dot {
        comp.set_rgba8(244, 248, 252, 225);
        let cx = p.x + p.w * 0.5;
        let cy = p.y + p.h * 0.5;
        unsafe {
            d2d.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: 2.2,
                    radiusY: 2.2,
                },
                &comp.brush,
            );
        }
        return;
    }

    // 5. Clip inner content strictly to the squircle geometry
    let mut layer_pushed = false;
    if let Some(geom) = outer_path.and_then(|g| g.cast::<ID2D1Geometry>().ok()) {
        let params = D2D1_LAYER_PARAMETERS1 {
            contentBounds: to_d2d(p),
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
    } else if snap.expanded && snap.expand_alpha > 0.08 && p.w >= 48.0 && p.h >= 36.0 {
        match snap.mode {
            IslandMode::Idle => draw_expanded_idle(comp, snap, glass, hits),
            IslandMode::Media => draw_expanded_media(comp, snap, glass, hits),
            IslandMode::Timer => draw_expanded_timer(comp, snap, glass, hits),
            IslandMode::Volume => draw_volume_notice(comp, snap),
            IslandMode::Battery => draw_battery_notice(comp, snap),
            IslandMode::Toast => draw_toast_notice(comp, snap),
            IslandMode::Translate => draw_translate_card(comp, snap, glass, hits),
            IslandMode::LiveTranslate => draw_live_translate_card(comp, snap, glass, hits),
            IslandMode::Camera => draw_camera_card(comp, snap, glass, hits),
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
        draw_text(
            comp,
            &label,
            p.inset(2.0),
            &comp.formats.clock_compact,
            (248, 250, 252, (245.0 * alpha) as u8),
        );
        return;
    }

    match style {
        IdleCapsuleStyle::Clock => {
            draw_text(
                comp,
                snap.clock_hm,
                p,
                &comp.formats.clock_compact,
                (252, 253, 255, (248.0 * alpha) as u8),
            );
        }
        IdleCapsuleStyle::Stats => {
            let dot_color = load_dot_color(snap.stats.cpu_percent);
            fill_circle(comp, p.x + 18.0, p.y + p.h * 0.5, 3.0, dot_color);
            let txt = format_compact_capsule(snap.stats);
            draw_text(
                comp,
                &txt,
                RectF::new(p.x + 26.0, p.y, p.w - 38.0, p.h),
                &comp.formats.small,
                (240, 245, 252, (240.0 * alpha) as u8),
            );
        }
        IdleCapsuleStyle::ClockAndStats => {
            draw_text(
                comp,
                snap.clock_hm,
                RectF::new(p.x + 14.0, p.y, 46.0, p.h),
                &comp.formats.clock_compact,
                (252, 253, 255, (248.0 * alpha) as u8),
            );
            let dot_color = load_dot_color(snap.stats.cpu_percent);
            fill_circle(comp, p.x + 70.0, p.y + p.h * 0.5, 3.0, dot_color);
            let txt = format_compact_capsule(snap.stats);
            draw_text(
                comp,
                &txt,
                RectF::new(p.x + 78.0, p.y, p.w - 92.0, p.h),
                &comp.formats.small,
                (232, 238, 246, (235.0 * alpha) as u8),
            );
        }
        IdleCapsuleStyle::Minimal => {}
    }
}

fn draw_compact_media(comp: &Compositor, snap: &RenderSnapshot<'_>) {
    let p = snap.pill;
    let vertical = snap.orientation == IslandOrientation::Vertical;
    let art_size = 28.0;
    let art_rect = if vertical {
        RectF::new(p.x + (p.w - art_size) * 0.5, p.y + 14.0, art_size, art_size)
    } else {
        RectF::new(p.x + 10.0, p.y + (p.h - art_size) * 0.5, art_size, art_size)
    };
    draw_album_art(comp, snap.art_bitmap, art_rect, 8.0);

    let (ar, ag, ab, _) = snap.ambient_color.as_f32_rgba(1.0);
    comp.set_color(ar, ag, ab, 0.96);
    let base_x = if vertical { p.x + p.w * 0.5 - 11.0 } else { p.right() - 36.0 };
    let base_y = if vertical { p.bottom() - 28.0 } else { p.y + p.h * 0.5 };
    for i in 0..4 {
        let phase = snap.wave_phase * (4.2 + i as f32 * 0.9) + i as f32 * 1.1;
        let amp = if snap.media.is_playing {
            (0.28 + 0.72 * (0.5 + 0.5 * phase.sin())) * (0.55 + 0.45 * snap.audio_peak)
        } else {
            0.18
        };
        let bh = (amp * 17.0).clamp(3.0, 18.0);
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
    fill_circle(comp, p.x + 18.0, p.y + p.h * 0.5, 4.0, (251, 146, 60, 245));
    let label = snap.timer.format_display(snap.now_unix_ms);
    draw_text(
        comp,
        &label,
        RectF::new(p.x + 26.0, p.y, p.w - 34.0, p.h),
        &comp.formats.clock_compact,
        (252, 253, 255, 248),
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

    // Top-right circular `···` menu button (nested concentrically inside squircle corner with crisp vector dots)
    let menu_btn = RectF::new(p.right() - 48.0, p.y + 13.0, 34.0, 34.0);
    let m_hov = snap.hover_pt.map(|pt| menu_btn.contains(pt.x, pt.y)).unwrap_or(false);
    let m_prs = snap.pressed_pt.map(|pt| menu_btn.contains(pt.x, pt.y)).unwrap_or(false);
    let m_draw = if m_prs { menu_btn.inset(0.8) } else { menu_btn };
    draw_button_shell(comp, m_draw, 17.0, false, m_hov, m_prs, glass);
    let mcx = m_draw.x + m_draw.w * 0.5;
    let mcy = m_draw.y + m_draw.h * 0.5;
    for dx in [-5.2f32, 0.0, 5.2] {
        fill_circle(comp, mcx + dx, mcy, 1.65, (248, 251, 255, 242));
    }
    hits.push(HitRegion {
        rect: menu_btn,
        action: UiAction::OpenMenu,
    });

    // Compact auto-fitted centered system stats capsule badge (matches v2 screenshot!)
    let stats_text = if vertical {
        format_compact_capsule(snap.stats)
    } else {
        format_detailed_bar(snap.stats)
    };
    let est_w = estimate_text_width(&stats_text, 6.2, 11.5) + 24.0;
    let max_badge = if vertical {
        (p.w - 64.0).max(20.0)
    } else {
        (p.w - 110.0).max(20.0)
    };
    let min_badge = if vertical {
        108.0_f32.min(max_badge)
    } else {
        190.0_f32.min(max_badge)
    };
    let badge_w = est_w.clamp(min_badge, max_badge);
    let badge_x = if vertical { p.x + 12.0 } else { p.x + (p.w - badge_w) * 0.5 };
    let badge_rect = RectF::new(badge_x, p.y + 16.0, badge_w, 23.0);
    fill_pill(comp, badge_rect, 11.5, glass, false);
    draw_text(
        comp,
        &stats_text,
        badge_rect,
        &comp.formats.small_center,
        (238, 244, 252, 242),
    );

    // Crisp Apple Display Clock + Date
    draw_text(
        comp,
        snap.clock_hm,
        RectF::new(p.x + 12.0, p.y + 44.0, p.w - 24.0, 48.0),
        &comp.formats.clock_big,
        (255, 255, 255, 255),
    );
    draw_text(
        comp,
        snap.clock_date,
        RectF::new(p.x + 12.0, p.y + 94.0, p.w - 24.0, 22.0),
        &comp.formats.body_center,
        (216, 226, 238, 230),
    );

    // Customizable quick tools row: exact v2 full-pill chips (height 34, radius 17) with crisp vector icons!
    let tools = snap.visible_tools;
    if tools.is_empty() {
        return;
    }

    let btn_h = 34.0;
    let gap = 8.0;
    if vertical {
        let cols = 2;
        let total_w = p.w - 28.0;
        let btn_w = (total_w - gap) * 0.5;
        let start_x = p.x + 14.0;
        let start_y = p.y + 132.0;
        for (i, &kind) in tools.iter().enumerate() {
            let row = i / cols;
            let col = i % cols;
            let bx = start_x + col as f32 * (btn_w + gap);
            let by = start_y + row as f32 * (btn_h + gap);
            let label = tool_chip_label(kind, snap);
            draw_tool_pill(comp, snap, RectF::new(bx, by, btn_w, btn_h), kind, &label, glass, hits);
        }
    } else {
        // Horizontal centered pill row snugly fitting up to 6 visible tools on one crisp row (matching v2!)
        let gap = if tools.len() >= 5 { 5.5 } else { 8.0 };
        let pad_extra = if tools.len() >= 5 { 30.0 } else { 38.0 };
        let mut items: Vec<(IdleToolKind, String, f32)> = tools
            .iter()
            .map(|&kind| {
                let lbl = tool_chip_label(kind, snap);
                let w = (estimate_text_width(&lbl, 6.8, 12.2) + pad_extra).clamp(58.0, 108.0);
                (kind, lbl, w)
            })
            .collect();
        let avail = (p.w - 26.0).max(20.0);
        let sum_w: f32 = items.iter().map(|(_, _, w)| *w).sum();
        let gaps_w = gap * (items.len().saturating_sub(1) as f32);
        if sum_w + gaps_w > avail && sum_w > 1.0 {
            let scale = ((avail - gaps_w) / sum_w).clamp(0.5, 1.0);
            for item in &mut items {
                item.2 *= scale;
            }
        }
        let total_w: f32 = items.iter().map(|(_, _, w)| *w).sum::<f32>() + gaps_w;
        let mut x = p.x + (p.w - total_w) * 0.5;
        let y = p.y + 134.0;
        for (kind, lbl, w) in items {
            draw_tool_pill(comp, snap, RectF::new(x, y, w, btn_h), kind, &lbl, glass, hits);
            x += w + gap;
        }
    }
}

fn tool_chip_label(kind: IdleToolKind, snap: &RenderSnapshot<'_>) -> String {
    match kind {
        IdleToolKind::Shelf if !snap.shelf_items.is_empty() => format!("暂存 {}", snap.shelf_items.len()),
        IdleToolKind::Clipboard if !snap.clipboard_entries.is_empty() => {
            format!("剪贴板 {}", snap.clipboard_entries.len())
        }
        _ => kind.label().to_string(),
    }
}

fn draw_tool_pill(
    comp: &Compositor,
    snap: &RenderSnapshot<'_>,
    rect: RectF,
    kind: IdleToolKind,
    label: &str,
    glass: bool,
    hits: &mut Vec<HitRegion>,
) {
    let hovered = snap.hover_pt.map(|pt| rect.contains(pt.x, pt.y)).unwrap_or(false);
    let pressed = snap.pressed_pt.map(|pt| rect.contains(pt.x, pt.y)).unwrap_or(false);
    let draw_rect = if pressed { rect.inset(0.8) } else { rect };
    let radius = draw_rect.h * 0.5;
    draw_button_shell(comp, draw_rect, radius, false, hovered, pressed, glass);

    // Draw crisp small vector icon + text centered inside the pill
    let compact_icon = draw_rect.w < 72.0;
    let icon_cx = draw_rect.x + if compact_icon { 14.0 } else { 17.5 };
    let icon_cy = draw_rect.y + draw_rect.h * 0.5;
    draw_tool_icon(comp, kind, icon_cx, icon_cy);

    let text_x = draw_rect.x + if compact_icon { 23.0 } else { 27.0 };
    let text_rect = RectF::new(text_x, draw_rect.y, (draw_rect.right() - text_x - 6.0).max(16.0), draw_rect.h);
    let fmt = if compact_icon { &comp.formats.small_center } else { &comp.formats.body_center };
    draw_text(comp, label, text_rect, fmt, (248, 251, 255, 250));
    hits.push(HitRegion {
        rect,
        action: UiAction::OpenTool(kind),
    });
}

fn draw_tool_icon(comp: &Compositor, kind: IdleToolKind, cx: f32, cy: f32) {
    let d2d = &comp.d2d_ctx;
    comp.set_rgba8(236, 244, 255, 232);
    unsafe {
        match kind {
            IdleToolKind::Stopwatch => {
                d2d.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: cx, y: cy + 0.8 },
                        radiusX: 5.0,
                        radiusY: 5.0,
                    },
                    &comp.brush,
                    1.3,
                    None,
                );
                d2d.DrawLine(
                    D2D_POINT_2F { x: cx, y: cy + 0.8 },
                    D2D_POINT_2F { x: cx, y: cy - 2.2 },
                    &comp.brush,
                    1.3,
                    None,
                );
                d2d.DrawLine(
                    D2D_POINT_2F { x: cx, y: cy + 0.8 },
                    D2D_POINT_2F { x: cx + 2.4, y: cy + 1.8 },
                    &comp.brush,
                    1.3,
                    None,
                );
                d2d.DrawLine(
                    D2D_POINT_2F { x: cx - 2.0, y: cy - 5.6 },
                    D2D_POINT_2F { x: cx + 2.0, y: cy - 5.6 },
                    &comp.brush,
                    1.3,
                    None,
                );
            }
            IdleToolKind::Focus => {
                d2d.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: cx, y: cy },
                        radiusX: 5.2,
                        radiusY: 5.2,
                    },
                    &comp.brush,
                    1.3,
                    None,
                );
                d2d.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: cx, y: cy },
                        radiusX: 2.0,
                        radiusY: 2.0,
                    },
                    &comp.brush,
                );
            }
            IdleToolKind::Camera => {
                let body = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 5.6,
                        top: cy - 3.4,
                        right: cx + 5.6,
                        bottom: cy + 4.4,
                    },
                    radiusX: 1.8,
                    radiusY: 1.8,
                };
                d2d.DrawRoundedRectangle(&body, &comp.brush, 1.3, None);
                d2d.DrawLine(
                    D2D_POINT_2F { x: cx - 2.2, y: cy - 4.8 },
                    D2D_POINT_2F { x: cx + 2.2, y: cy - 4.8 },
                    &comp.brush,
                    1.5,
                    None,
                );
                d2d.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: cx, y: cy + 0.5 },
                        radiusX: 2.2,
                        radiusY: 2.2,
                    },
                    &comp.brush,
                    1.2,
                    None,
                );
            }
            IdleToolKind::Translate => {
                let box_r = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 5.4,
                        top: cy - 4.4,
                        right: cx + 5.4,
                        bottom: cy + 4.4,
                    },
                    radiusX: 1.8,
                    radiusY: 1.8,
                };
                d2d.DrawRoundedRectangle(&box_r, &comp.brush, 1.3, None);
                d2d.DrawLine(
                    D2D_POINT_2F { x: cx - 3.0, y: cy - 1.2 },
                    D2D_POINT_2F { x: cx + 3.0, y: cy - 1.2 },
                    &comp.brush,
                    1.2,
                    None,
                );
                d2d.DrawLine(
                    D2D_POINT_2F { x: cx, y: cy - 2.8 },
                    D2D_POINT_2F { x: cx, y: cy + 2.4 },
                    &comp.brush,
                    1.2,
                    None,
                );
                d2d.DrawLine(
                    D2D_POINT_2F { x: cx - 2.4, y: cy + 2.2 },
                    D2D_POINT_2F { x: cx + 2.4, y: cy - 1.0 },
                    &comp.brush,
                    1.1,
                    None,
                );
            }
            IdleToolKind::Shelf => {
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 5.5,
                        top: cy - 3.8,
                        right: cx + 5.5,
                        bottom: cy + 4.4,
                    },
                    radiusX: 1.8,
                    radiusY: 1.8,
                };
                d2d.DrawRoundedRectangle(&rr, &comp.brush, 1.3, None);
                d2d.DrawLine(
                    D2D_POINT_2F { x: cx - 5.5, y: cy - 1.2 },
                    D2D_POINT_2F { x: cx + 5.5, y: cy - 1.2 },
                    &comp.brush,
                    1.1,
                    None,
                );
            }
            IdleToolKind::Clipboard => {
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 4.4,
                        top: cy - 4.6,
                        right: cx + 4.4,
                        bottom: cy + 5.2,
                    },
                    radiusX: 1.6,
                    radiusY: 1.6,
                };
                d2d.DrawRoundedRectangle(&rr, &comp.brush, 1.3, None);
                d2d.DrawLine(
                    D2D_POINT_2F { x: cx - 2.2, y: cy - 4.8 },
                    D2D_POINT_2F { x: cx + 2.2, y: cy - 4.8 },
                    &comp.brush,
                    1.8,
                    None,
                );
                d2d.DrawLine(
                    D2D_POINT_2F { x: cx - 2.0, y: cy + 0.2 },
                    D2D_POINT_2F { x: cx + 2.0, y: cy + 0.2 },
                    &comp.brush,
                    1.1,
                    None,
                );
            }
        }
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
        let ar = RectF::new(p.x + (p.w - art_s) * 0.5, p.y + 22.0, art_s, art_s);
        (ar, p.x + 16.0, p.y + 144.0, p.w - 32.0, p.bottom() - 70.0)
    } else {
        let art_s = 92.0;
        let ar = RectF::new(p.x + 20.0, p.y + 18.0, art_s, art_s);
        (ar, p.x + 126.0, p.y + 20.0, p.w - 146.0, p.bottom() - 62.0)
    };

    draw_album_art(comp, snap.art_bitmap, art_rect, 22.0);

    if snap.media.session_count > 1 {
        let prev_s = RectF::new(art_rect.x + 4.0, art_rect.y + art_rect.h * 0.5 - 14.0, 26.0, 28.0);
        let next_s = RectF::new(art_rect.right() - 30.0, art_rect.y + art_rect.h * 0.5 - 14.0, 26.0, 28.0);
        draw_button(comp, snap, prev_s, 13.0, "‹", false, true, UiAction::MediaPrevSession, hits);
        draw_button(comp, snap, next_s, 13.0, "›", false, true, UiAction::MediaNextSession, hits);
    }

    let title_fmt = if vertical { &comp.formats.title_center } else { &comp.formats.title };
    let artist_fmt = if vertical { &comp.formats.body_center } else { &comp.formats.body };
    draw_text(comp, &snap.media.title, RectF::new(meta_x, meta_y, meta_w, 24.0), title_fmt, (252, 253, 255, 255));
    draw_text(comp, &snap.media.artist, RectF::new(meta_x, meta_y + 26.0, meta_w, 20.0), artist_fmt, (206, 218, 232, 232));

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

        draw_text(comp, &elapsed_str, RectF::new(meta_x, bar_y, 34.0, 26.0), &comp.formats.micro, (238, 244, 252, 240));
        draw_text(comp, &total_str, RectF::new(track_rect.right() + 4.0, bar_y, 34.0, 26.0), &comp.formats.micro, (226, 234, 246, 232));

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

    let cx = p.x + p.w * 0.5;
    let prev_r = RectF::new(cx - 88.0, ctrl_y + 3.0, 42.0, 42.0);
    let play_r = RectF::new(cx - 24.0, ctrl_y, 48.0, 48.0);
    let next_r = RectF::new(cx + 46.0, ctrl_y + 3.0, 42.0, 42.0);

    draw_media_ctrl_button(comp, snap, prev_r, MediaGlyph::Prev, false, glass, UiAction::MediaPrev, hits);
    draw_media_ctrl_button(
        comp,
        snap,
        play_r,
        if snap.media.is_playing { MediaGlyph::Pause } else { MediaGlyph::Play },
        true,
        glass,
        UiAction::MediaPlayPause,
        hits,
    );
    draw_media_ctrl_button(comp, snap, next_r, MediaGlyph::Next, false, glass, UiAction::MediaNext, hits);
}

#[derive(Clone, Copy)]
enum MediaGlyph {
    Prev,
    Play,
    Pause,
    Next,
}

fn draw_media_ctrl_button(
    comp: &Compositor,
    snap: &RenderSnapshot<'_>,
    rect: RectF,
    glyph: MediaGlyph,
    primary: bool,
    glass: bool,
    action: UiAction,
    hits: &mut Vec<HitRegion>,
) {
    let hovered = snap.hover_pt.map(|pt| rect.contains(pt.x, pt.y)).unwrap_or(false);
    let pressed = snap.pressed_pt.map(|pt| rect.contains(pt.x, pt.y)).unwrap_or(false);
    let draw_rect = if pressed { rect.inset(1.0) } else { rect };
    let r = draw_rect.w * 0.5;
    let rr = D2D1_ROUNDED_RECT {
        rect: to_d2d(draw_rect),
        radiusX: r,
        radiusY: r,
    };

    let icon_col = if primary {
        // Apple Dynamic Island luminous pearl-white primary Play/Pause button
        let fill = if pressed {
            (218, 224, 232, 242)
        } else if hovered {
            (255, 255, 255, 250)
        } else if glass {
            (248, 251, 255, 232)
        } else {
            (246, 248, 252, 255)
        };
        comp.set_rgba8(fill.0, fill.1, fill.2, fill.3);
        unsafe { comp.d2d_ctx.FillRoundedRectangle(&rr, &comp.brush) };
        if glass {
            if let Ok(rim) = comp.create_linear_gradient(
                (draw_rect.x, draw_rect.y),
                (draw_rect.right(), draw_rect.bottom()),
                &[(0.0, (255, 255, 255, 255)), (1.0, (220, 234, 248, 190))],
            ) {
                unsafe { comp.d2d_ctx.DrawRoundedRectangle(&rr, &rim, 1.1, None) };
            }
        }
        (16, 20, 28, 255)
    } else {
        draw_button_shell(comp, draw_rect, r, false, hovered, pressed, glass);
        (248, 251, 255, 248)
    };

    let cx = draw_rect.x + draw_rect.w * 0.5;
    let cy = draw_rect.y + draw_rect.h * 0.5;
    comp.set_rgba8(icon_col.0, icon_col.1, icon_col.2, icon_col.3);

    match glyph {
        MediaGlyph::Play => {
            fill_triangle(comp, (cx - 4.8, cy - 7.8), (cx - 4.8, cy + 7.8), (cx + 8.0, cy));
        }
        MediaGlyph::Pause => {
            let left = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: cx - 5.6, top: cy - 7.4, right: cx - 1.8, bottom: cy + 7.4 },
                radiusX: 1.7,
                radiusY: 1.7,
            };
            let right = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: cx + 1.8, top: cy - 7.4, right: cx + 5.6, bottom: cy + 7.4 },
                radiusX: 1.7,
                radiusY: 1.7,
            };
            unsafe {
                comp.d2d_ctx.FillRoundedRectangle(&left, &comp.brush);
                comp.d2d_ctx.FillRoundedRectangle(&right, &comp.brush);
            }
        }
        MediaGlyph::Prev => {
            let bar = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: cx - 7.6, top: cy - 5.8, right: cx - 5.2, bottom: cy + 5.8 },
                radiusX: 1.1,
                radiusY: 1.1,
            };
            unsafe { comp.d2d_ctx.FillRoundedRectangle(&bar, &comp.brush) };
            fill_triangle(comp, (cx + 6.4, cy - 6.0), (cx + 6.4, cy + 6.0), (cx - 4.0, cy));
        }
        MediaGlyph::Next => {
            fill_triangle(comp, (cx - 6.4, cy - 6.0), (cx - 6.4, cy + 6.0), (cx + 4.0, cy));
            let bar = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: cx + 5.2, top: cy - 5.8, right: cx + 7.6, bottom: cy + 5.8 },
                radiusX: 1.1,
                radiusY: 1.1,
            };
            unsafe { comp.d2d_ctx.FillRoundedRectangle(&bar, &comp.brush) };
        }
    }

    hits.push(HitRegion { rect, action });
}

fn fill_triangle(comp: &Compositor, a: (f32, f32), b: (f32, f32), c: (f32, f32)) {
    let Ok(path) = (unsafe { comp.d2d_factory.CreatePathGeometry() }) else { return };
    let Ok(sink) = (unsafe { path.Open() }) else { return };
    unsafe {
        sink.BeginFigure(D2D_POINT_2F { x: a.0, y: a.1 }, D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLines(&[
            D2D_POINT_2F { x: b.0, y: b.1 },
            D2D_POINT_2F { x: c.0, y: c.1 },
        ]);
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        if sink.Close().is_ok() {
            comp.d2d_ctx.FillGeometry(&path, &comp.brush, None);
        }
    }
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

    draw_text(comp, &time_str, RectF::new(p.x + 12.0, p.y + 14.0, p.w - 24.0, 48.0), &comp.formats.clock_big, (252, 254, 255, 255));
    draw_text(comp, caption, RectF::new(p.x + 12.0, p.y + 62.0, p.w - 24.0, 20.0), &comp.formats.small_center, (206, 218, 232, 232));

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
    draw_text(comp, label, RectF::new(p.x + 24.0, p.y + 15.0, 90.0, 22.0), &comp.formats.title, (250, 252, 255, 250));
    draw_text(comp, &pct_str, RectF::new(p.right() - 76.0, p.y + 15.0, 52.0, 22.0), &comp.formats.title_center, (250, 252, 255, 250));

    let bar = RectF::new(p.x + 24.0, p.y + 48.0, p.w - 48.0, 8.0);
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
    draw_text(comp, title, RectF::new(p.x + 24.0, p.y + 15.0, 140.0, 22.0), &comp.formats.title, (250, 252, 255, 250));
    draw_text(comp, detail, RectF::new(p.right() - 76.0, p.y + 15.0, 54.0, 22.0), &comp.formats.title_center, (250, 252, 255, 250));

    let bar = RectF::new(p.x + 24.0, p.y + 48.0, p.w - 48.0, 8.0);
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
    fill_circle(comp, p.x + 24.0, p.y + 28.0, 4.5, (56, 189, 248, 245));
    draw_text(comp, snap.toast_title, RectF::new(p.x + 36.0, p.y + 16.0, p.w - 56.0, 24.0), &comp.formats.title, (250, 253, 255, 255));
    draw_text(comp, snap.toast_body, RectF::new(p.x + 22.0, p.y + 46.0, p.w - 44.0, p.h - 58.0), &comp.formats.body_wrap, (218, 228, 240, 238));
}

fn draw_translate_card(comp: &Compositor, snap: &RenderSnapshot<'_>, glass: bool, hits: &mut Vec<HitRegion>) {
    let p = snap.pill;
    fill_circle(comp, p.x + 24.0, p.y + 28.0, 4.2, (56, 189, 248, 245));
    let header_title = if snap.tr_invited { "检测到可翻译文本" } else { "剪贴板翻译" };
    draw_text(comp, header_title, RectF::new(p.x + 35.0, p.y + 15.0, 150.0, 26.0), &comp.formats.title, (252, 254, 255, 255));

    let close_r = RectF::new(p.right() - 68.0, p.y + 13.0, 52.0, 30.0);
    draw_button(comp, snap, close_r, 15.0, "关闭", false, glass, UiAction::TranslateClose, hits);
    let dir_r = RectF::new(close_r.x - 74.0, p.y + 13.0, 68.0, 30.0);
    draw_button(comp, snap, dir_r, 15.0, snap.tr_direction.label(), false, glass, UiAction::TranslateCycleDirection, hits);

    let body = RectF::new(p.x + 18.0, p.y + 52.0, (p.w - 36.0).max(0.0), (p.h - 102.0).max(0.0));
    if body.w > 4.0 && body.h > 4.0 {
        fill_pill(comp, body, 16.0, glass, false);
        unsafe {
            comp.d2d_ctx.PushAxisAlignedClip(&to_d2d(body), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        if snap.tr_invited {
            draw_text(comp, snap.tr_source, body.inset(10.0), &comp.formats.body_wrap, (236, 244, 252, 244));
        } else if snap.tr_busy {
            draw_text(comp, "正在连接翻译接口…", body.inset(10.0), &comp.formats.body_center, (216, 232, 248, 236));
        } else if let Some(err) = snap.tr_error {
            draw_text(comp, err, body.inset(10.0), &comp.formats.body_wrap, (254, 198, 198, 245));
        } else if let Some(res) = snap.tr_result {
            draw_text(comp, snap.tr_source, RectF::new(body.x + 10.0, body.y + 6.0, (body.w - 20.0).max(1.0), 18.0), &comp.formats.micro, (186, 200, 218, 215));
            draw_text(comp, res, RectF::new(body.x + 10.0, body.y + 24.0, (body.w - 20.0).max(1.0), (body.h - 30.0).max(20.0)), &comp.formats.body_wrap, (252, 254, 255, 255));
        } else {
            draw_text(comp, "请先复制文字，或点击下方「翻译剪贴板」", body.inset(10.0), &comp.formats.body_center, (210, 224, 238, 225));
        }
        unsafe {
            comp.d2d_ctx.PopAxisAlignedClip();
        }
    }

    let btn_y = p.bottom() - 42.0;
    if snap.tr_invited {
        draw_button(comp, snap, RectF::new(p.x + 18.0, btn_y, 118.0, 30.0), 15.0, "立即翻译", true, glass, UiAction::TranslateConfirm, hits);
        draw_button(comp, snap, RectF::new(p.x + 144.0, btn_y, 108.0, 30.0), 15.0, "开启实时字幕", false, glass, UiAction::LiveToggle, hits);
    } else {
        if snap.tr_result.is_some() {
            draw_button(comp, snap, RectF::new(p.x + 18.0, btn_y, 92.0, 30.0), 15.0, "复制译文", true, glass, UiAction::TranslateCopyResult, hits);
        }
        let next_x = if snap.tr_result.is_some() { p.x + 118.0 } else { p.x + 18.0 };
        draw_button(comp, snap, RectF::new(next_x, btn_y, 98.0, 30.0), 15.0, "翻译剪贴板", false, glass, UiAction::TranslateCurrentClipboard, hits);
        draw_button(comp, snap, RectF::new(p.right() - 118.0, btn_y, 100.0, 30.0), 15.0, "实时字幕", false, glass, UiAction::LiveToggle, hits);
    }
}

fn draw_live_translate_card(comp: &Compositor, snap: &RenderSnapshot<'_>, glass: bool, hits: &mut Vec<HitRegion>) {
    let p = snap.pill;
    let dot_col = match snap.live_phase {
        LivePhase::Listening => (52, 211, 153, 250),
        LivePhase::Recognizing => (56, 189, 248, 250),
        LivePhase::Downloading | LivePhase::Loading => (251, 191, 36, 250),
        LivePhase::Error => (248, 113, 113, 250),
        LivePhase::Off => (148, 163, 184, 210),
    };
    fill_circle(comp, p.x + 22.0, p.y + 27.0, 4.2, dot_col);

    // Header right buttons: [停止/取消] [清空] [语言]
    let stop_lbl = if snap.live_can_cancel { "取消下载" } else { "关闭" };
    let stop_w = if snap.live_can_cancel { 74.0 } else { 52.0 };
    let stop_r = RectF::new(p.right() - 16.0 - stop_w, p.y + 12.0, stop_w, 30.0);
    draw_danger_button(comp, snap, stop_r, stop_lbl, UiAction::LiveStopOrCancel, hits);

    let mut rx = stop_r.x - 6.0;
    if !snap.live_captions.is_empty() {
        let clr = RectF::new(rx - 48.0, p.y + 12.0, 48.0, 30.0);
        draw_button(comp, snap, clr, 15.0, "清空", false, glass, UiAction::LiveClearCaptions, hits);
        rx = clr.x - 6.0;
    }
    let next_src = match snap.settings.live_source_language.as_str() {
        "auto" => ("en", "源:自动"),
        "en" => ("ja", "源:英"),
        "ja" => ("ko", "源:日"),
        "ko" => ("zh", "源:韩"),
        _ => ("auto", "源:中"),
    };
    let lang_r = RectF::new(rx - 64.0, p.y + 12.0, 64.0, 30.0);
    draw_button(comp, snap, lang_r, 15.0, next_src.1, false, glass, UiAction::LiveSetSourceLang(next_src.0.into()), hits);

    let status_w = (lang_r.x - (p.x + 34.0) - 8.0).max(80.0);
    draw_text(comp, snap.live_status, RectF::new(p.x + 34.0, p.y + 14.0, status_w, 26.0), &comp.formats.small, (238, 246, 255, 245));

    let mut body_top = p.y + 50.0;
    if let Some(prog) = snap.live_progress {
        let bar = RectF::new(p.x + 18.0, body_top, p.w - 36.0, 6.0);
        comp.set_rgba8(255, 255, 255, 48);
        unsafe {
            comp.d2d_ctx.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: to_d2d(bar), radiusX: 3.0, radiusY: 3.0 },
                &comp.brush,
            );
        }
        comp.set_rgba8(56, 189, 248, 245);
        unsafe {
            comp.d2d_ctx.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: to_d2d(RectF::new(bar.x, bar.y, (bar.w * prog.clamp(0.02, 1.0)).max(6.0), bar.h)),
                    radiusX: 3.0,
                    radiusY: 3.0,
                },
                &comp.brush,
            );
        }
        body_top += 14.0;
    }

    let body = RectF::new(p.x + 16.0, body_top, (p.w - 32.0).max(0.0), (p.bottom() - body_top - 16.0).max(0.0));
    if body.w > 4.0 && body.h > 4.0 {
        fill_pill(comp, body, 16.0, glass, false);

        unsafe {
            comp.d2d_ctx.PushAxisAlignedClip(&to_d2d(body), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        if snap.live_captions.is_empty() {
            let hint = match snap.live_phase {
                LivePhase::Error => snap.live_status,
                LivePhase::Downloading => "首次使用会自动下载约 181 MB 离线语音模型（优先国内镜像）",
                LivePhase::Loading => "正在初始化离线识别引擎，请稍候…",
                _ => "播放任意视频 / 会议 / 播客声音即可实时出字并翻译\n拖动右下角抓手可自由调整字幕窗口大小",
            };
            draw_text(comp, hint, body.inset(12.0), &comp.formats.body_center, (216, 228, 242, 232));
        } else {
            // Render captions bottom-aligned by default (auto-stick to newest), offset by scroll_offset
            let row_h = 46.0;
            let gap = 6.0;
            let total_h = snap.live_captions.len() as f32 * (row_h + gap);
            let base_scroll = (total_h - body.h + 12.0).max(0.0);
            let eff_scroll = (base_scroll - snap.scroll_offset).clamp(0.0, base_scroll);
            for (i, cap) in snap.live_captions.iter().enumerate() {
                let y = body.y + 8.0 + i as f32 * (row_h + gap) - eff_scroll;
                if y + row_h < body.y || y > body.bottom() {
                    continue;
                }
                draw_text(
                    comp,
                    &cap.source,
                    RectF::new(body.x + 12.0, y, (body.w - 24.0).max(1.0), 18.0),
                    &comp.formats.small,
                    (196, 210, 226, 220),
                );
                let tr_txt = cap.translation.as_deref().unwrap_or(if cap.is_final { "翻译中…" } else { "…" });
                let tr_col = if cap.translation.is_some() { (254, 255, 255, 255) } else { (176, 198, 224, 200) };
                draw_text(
                    comp,
                    tr_txt,
                    RectF::new(body.x + 12.0, y + 18.0, (body.w - 24.0).max(1.0), 24.0),
                    &comp.formats.title,
                    tr_col,
                );
            }
        }
        unsafe {
            comp.d2d_ctx.PopAxisAlignedClip();
        }
    }

    // Bottom-right 32x32 touch-friendly drag-resize grip (matches v2 manual resize handle!)
    let grip = RectF::new(p.right() - 34.0, p.bottom() - 34.0, 32.0, 32.0);
    let grip_hov = snap.hover_pt.map(|pt| grip.contains(pt.x, pt.y)).unwrap_or(false);
    comp.set_rgba8(245, 250, 255, if grip_hov { 235 } else { 135 });
    for k in 0..3 {
        let off = k as f32 * 5.0;
        unsafe {
            comp.d2d_ctx.DrawLine(
                D2D_POINT_2F { x: p.right() - 18.0 + off, y: p.bottom() - 8.0 },
                D2D_POINT_2F { x: p.right() - 8.0, y: p.bottom() - 18.0 + off },
                &comp.brush,
                1.5,
                None,
            );
        }
    }
    hits.push(HitRegion {
        rect: grip,
        action: UiAction::LiveResizeGrip,
    });
}

fn draw_camera_card(comp: &Compositor, snap: &RenderSnapshot<'_>, glass: bool, hits: &mut Vec<HitRegion>) {
    let p = snap.pill;
    let frame_r = p.inset(6.0);
    if frame_r.w <= 4.0 || frame_r.h <= 4.0 {
        return;
    }
    let rr = D2D1_ROUNDED_RECT {
        rect: to_d2d(frame_r),
        radiusX: (snap.radius - 6.0).max(16.0),
        radiusY: (snap.radius - 6.0).max(16.0),
    };

    if let Some(bmp) = snap.camera_bitmap {
        let sz = unsafe { bmp.GetPixelSize() };
        if sz.width > 0 && sz.height > 0 {
            let bw = sz.width as f32;
            let bh = sz.height as f32;
            let src_aspect = bw / bh;
            let dst_aspect = frame_r.w / frame_r.h.max(1.0);
            // Aspect-preserving center crop (never stretches webcam image!)
            let src_rect = if src_aspect > dst_aspect {
                let crop_w = bh * dst_aspect;
                let sx = (bw - crop_w) * 0.5;
                D2D_RECT_F { left: sx, top: 0.0, right: sx + crop_w, bottom: bh }
            } else {
                let crop_h = bw / dst_aspect;
                let sy = (bh - crop_h) * 0.5;
                D2D_RECT_F { left: 0.0, top: sy, right: bw, bottom: sy + crop_h }
            };

            if let Some(geom) = unsafe {
                comp.d2d_factory
                    .CreateRoundedRectangleGeometry(&rr)
                    .ok()
                    .and_then(|g| g.cast::<ID2D1Geometry>().ok())
            } {
                let params = D2D1_LAYER_PARAMETERS1 {
                    contentBounds: to_d2d(frame_r),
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
                        Some(&to_d2d(frame_r)),
                        1.0,
                        windows::Win32::Graphics::Direct2D::D2D1_INTERPOLATION_MODE_LINEAR,
                        Some(&src_rect),
                        None,
                    );
                    comp.d2d_ctx.PopLayer();
                }
            }
        }
    } else {
        fill_pill(comp, frame_r, (snap.radius - 6.0).max(16.0), glass, false);
        draw_text(comp, snap.camera_status, frame_r.inset(16.0), &comp.formats.body_center, (226, 236, 248, 240));
    }

    // Floating Apple glass controls (top edge normally; bottom edge when docked at screen bottom so top resize grip is unobstructed)
    let bottom_docked = matches!(
        snap.current_anchor,
        DockAnchor::BottomLeft | DockAnchor::BottomCenter | DockAnchor::BottomRight
    );
    let ctrl_y = if bottom_docked { p.bottom() - 40.0 } else { p.y + 12.0 };
    let compact = p.w < 305.0;

    let close_w = if compact { 32.0 } else { 46.0 };
    let close_lbl = if compact { "×" } else { "关闭" };
    let mirror_w = if compact { 44.0 } else { 62.0 };
    let mirror_lbl = if compact {
        if snap.camera_mirrored { "镜像" } else { "正向" }
    } else if snap.camera_mirrored {
        "镜像:开"
    } else {
        "镜像:关"
    };

    let mut rx = p.right() - 12.0;
    let close_r = RectF::new(rx - close_w, ctrl_y, close_w, 28.0);
    draw_button(comp, snap, close_r, 14.0, close_lbl, false, true, UiAction::CameraClose, hits);
    rx = close_r.x - 5.0;

    let mirror_r = RectF::new(rx - mirror_w, ctrl_y, mirror_w, 28.0);
    draw_button(comp, snap, mirror_r, 14.0, mirror_lbl, false, true, UiAction::CameraToggleMirror, hits);
    rx = mirror_r.x - 5.0;

    let cam_count = snap.camera_devices.len();
    if cam_count > 1 || p.w >= 260.0 {
        let switch_lbl = if cam_count > 1 {
            if compact {
                format!("{}/{}", (snap.camera_active_index + 1).min(cam_count), cam_count)
            } else {
                format!("镜头 {}/{}", (snap.camera_active_index + 1).min(cam_count), cam_count)
            }
        } else {
            "切镜头".to_string()
        };
        let switch_w = if cam_count > 1 {
            if compact { 40.0 } else { 68.0 }
        } else {
            54.0
        };
        if rx - switch_w >= p.x + 28.0 {
            let switch_r = RectF::new(rx - switch_w, ctrl_y, switch_w, 28.0);
            draw_button(
                comp,
                snap,
                switch_r,
                14.0,
                &switch_lbl,
                cam_count > 1,
                true,
                UiAction::CameraSwitchNext,
                hits,
            );
            rx = switch_r.x - 6.0;
        }
    }

    // Active camera LIVE badge + friendly name on left side of control bar
    let badge_max_w = rx - (p.x + 12.0);
    if badge_max_w >= 24.0 {
        let active_name = snap
            .camera_devices
            .get(snap.camera_active_index)
            .map(|d| d.name.as_str())
            .unwrap_or("摄像头");
        if badge_max_w >= 64.0 {
            let est = estimate_text_width(active_name, 6.2, 11.2) + 28.0;
            let bw = est.clamp(60.0_f32.min(badge_max_w), badge_max_w);
            let badge = RectF::new(p.x + 12.0, ctrl_y + 1.0, bw, 26.0);
            fill_pill(comp, badge, 13.0, true, false);
            fill_circle(comp, badge.x + 11.0, badge.y + 13.0, 3.8, (52, 211, 153, 250));
            draw_text(
                comp,
                active_name,
                RectF::new(badge.x + 20.0, badge.y, (badge.w - 26.0).max(1.0), badge.h),
                &comp.formats.micro,
                (246, 250, 255, 245),
            );
        } else {
            fill_circle(comp, p.x + 22.0, ctrl_y + 14.0, 4.2, (52, 211, 153, 250));
        }
    }

    // Touch-friendly 32x32 drag-resize grip placed on the free corner away from the docked screen edge
    let grip = match snap.current_anchor {
        DockAnchor::TopRight | DockAnchor::RightCenter => RectF::new(p.x + 4.0, p.bottom() - 36.0, 32.0, 32.0),
        DockAnchor::BottomRight => RectF::new(p.x + 4.0, p.y + 4.0, 32.0, 32.0),
        DockAnchor::BottomLeft | DockAnchor::BottomCenter => RectF::new(p.right() - 36.0, p.y + 4.0, 32.0, 32.0),
        _ => RectF::new(p.right() - 36.0, p.bottom() - 36.0, 32.0, 32.0),
    };
    let grip_hov = snap.hover_pt.map(|pt| grip.contains(pt.x, pt.y)).unwrap_or(false);
    // Subtle dark pill backing so resize grip stays crisp over bright camera footage
    let g_pill = grip.inset(4.0);
    comp.set_rgba8(10, 14, 22, if grip_hov { 196 } else { 132 });
    unsafe {
        comp.d2d_ctx.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: to_d2d(g_pill),
                radiusX: 10.0,
                radiusY: 10.0,
            },
            &comp.brush,
        );
    }
    comp.set_rgba8(248, 252, 255, if grip_hov { 250 } else { 195 });
    for k in 0..3 {
        let off = k as f32 * 4.5;
        let (p0, p1) = match snap.current_anchor {
            DockAnchor::TopRight | DockAnchor::RightCenter => (
                D2D_POINT_2F { x: g_pill.x + 5.0, y: g_pill.bottom() - 15.0 + off },
                D2D_POINT_2F { x: g_pill.x + 15.0 - off, y: g_pill.bottom() - 5.0 },
            ),
            DockAnchor::BottomRight => (
                D2D_POINT_2F { x: g_pill.x + 5.0, y: g_pill.y + 15.0 - off },
                D2D_POINT_2F { x: g_pill.x + 15.0 - off, y: g_pill.y + 5.0 },
            ),
            DockAnchor::BottomLeft | DockAnchor::BottomCenter => (
                D2D_POINT_2F { x: g_pill.right() - 15.0 + off, y: g_pill.y + 5.0 },
                D2D_POINT_2F { x: g_pill.right() - 5.0, y: g_pill.y + 15.0 - off },
            ),
            _ => (
                D2D_POINT_2F { x: g_pill.right() - 15.0 + off, y: g_pill.bottom() - 5.0 },
                D2D_POINT_2F { x: g_pill.right() - 5.0, y: g_pill.bottom() - 15.0 + off },
            ),
        };
        unsafe {
            comp.d2d_ctx.DrawLine(p0, p1, &comp.brush, 1.5, None);
        }
    }
    hits.push(HitRegion {
        rect: grip,
        action: UiAction::CameraResizeGrip,
    });
}

fn draw_shelf(comp: &Compositor, snap: &RenderSnapshot<'_>, glass: bool, hits: &mut Vec<HitRegion>) {
    let p = snap.pill;
    fill_circle(comp, p.x + 24.0, p.y + 28.0, 4.0, (99, 210, 255, 245));
    let title = if snap.shelf_items.is_empty() {
        "文件暂存".to_string()
    } else {
        format!("文件暂存 · {} 项", snap.shelf_items.len())
    };
    draw_text(comp, &title, RectF::new(p.x + 34.0, p.y + 15.0, 180.0, 26.0), &comp.formats.title, (250, 253, 255, 255));

    let mut rx = p.right() - 16.0;
    let close_r = RectF::new(rx - 52.0, p.y + 13.0, 52.0, 30.0);
    draw_button(comp, snap, close_r, 15.0, "关闭", false, glass, UiAction::ShelfClose, hits);
    rx -= 58.0;
    if !snap.shelf_items.is_empty() {
        let clear_r = RectF::new(rx - 52.0, p.y + 13.0, 52.0, 30.0);
        draw_button(comp, snap, clear_r, 15.0, "清空", false, glass, UiAction::ShelfClear, hits);
        rx -= 58.0;
        let copy_r = RectF::new(rx - 74.0, p.y + 13.0, 74.0, 30.0);
        draw_button(comp, snap, copy_r, 15.0, "复制全部", true, glass, UiAction::ShelfCopyAll, hits);
    }

    let body = RectF::new(p.x + 16.0, p.y + 52.0, (p.w - 32.0).max(0.0), (p.h - 66.0).max(0.0));
    if body.w <= 4.0 || body.h <= 4.0 {
        return;
    }
    if snap.shelf_items.is_empty() {
        fill_pill(comp, body, 18.0, glass, snap.file_drag_hover);
        let msg = if snap.file_drag_hover {
            "松手即可放入灵动岛暂存"
        } else {
            "将任意文件或文件夹拖到这里暂存\n之后可随时一键复制到剪贴板"
        };
        draw_text(comp, msg, body.inset(12.0), &comp.formats.body_center, (224, 234, 246, 235));
        return;
    }

    unsafe {
        comp.d2d_ctx
            .PushAxisAlignedClip(&to_d2d(body), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    }
    let row_h = 44.0;
    let gap = 6.0;
    for (i, item) in snap.shelf_items.iter().enumerate() {
        let y = body.y + i as f32 * (row_h + gap) - snap.scroll_offset;
        if y + row_h < body.y || y > body.bottom() {
            continue;
        }
        let row = RectF::new(body.x, y, body.w, row_h);
        fill_pill(comp, row, 14.0, glass, false);
        draw_text(comp, &item.name, RectF::new(row.x + 14.0, row.y + 4.0, row.w - 114.0, 20.0), &comp.formats.body, (248, 251, 255, 250));
        let sub = ShelfStore::format_size(item.size_bytes, item.is_dir);
        draw_text(comp, &sub, RectF::new(row.x + 14.0, row.y + 23.0, row.w - 114.0, 16.0), &comp.formats.micro, (186, 200, 216, 215));
        draw_button(comp, snap, RectF::new(row.right() - 88.0, row.y + 7.0, 48.0, 30.0), 15.0, "复制", false, glass, UiAction::ShelfCopyOne(item.full_path.clone()), hits);
        draw_button(comp, snap, RectF::new(row.right() - 36.0, row.y + 7.0, 30.0, 30.0), 15.0, "×", false, glass, UiAction::ShelfRemove(item.full_path.clone()), hits);
    }
    unsafe {
        comp.d2d_ctx.PopAxisAlignedClip();
    }
}

fn draw_clipboard(comp: &Compositor, snap: &RenderSnapshot<'_>, glass: bool, hits: &mut Vec<HitRegion>) {
    let p = snap.pill;
    fill_circle(comp, p.x + 24.0, p.y + 28.0, 4.0, (167, 139, 250, 245));
    let title = if snap.clipboard_entries.is_empty() {
        "剪贴板历史".to_string()
    } else {
        format!("剪贴板历史 · {} 条", snap.clipboard_entries.len())
    };
    draw_text(comp, &title, RectF::new(p.x + 34.0, p.y + 15.0, 190.0, 26.0), &comp.formats.title, (250, 253, 255, 255));

    draw_button(comp, snap, RectF::new(p.right() - 68.0, p.y + 13.0, 52.0, 30.0), 15.0, "关闭", false, glass, UiAction::ClipboardClose, hits);
    if !snap.clipboard_entries.is_empty() {
        draw_button(comp, snap, RectF::new(p.right() - 126.0, p.y + 13.0, 52.0, 30.0), 15.0, "清空", false, glass, UiAction::ClipboardClear, hits);
    }

    let body = RectF::new(p.x + 16.0, p.y + 52.0, (p.w - 32.0).max(0.0), (p.h - 66.0).max(0.0));
    if body.w <= 4.0 || body.h <= 4.0 {
        return;
    }
    if snap.clipboard_entries.is_empty() {
        fill_pill(comp, body, 18.0, glass, false);
        draw_text(comp, "暂无剪贴板记录\nCtrl+C 复制文字后会纯内存暂存在这里（绝不写日志）", body.inset(12.0), &comp.formats.body_center, (220, 232, 244, 230));
        return;
    }

    unsafe {
        comp.d2d_ctx
            .PushAxisAlignedClip(&to_d2d(body), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    }
    let row_h = 44.0;
    let gap = 6.0;
    for (i, entry) in snap.clipboard_entries.iter().enumerate() {
        let y = body.y + i as f32 * (row_h + gap) - snap.scroll_offset;
        if y + row_h < body.y || y > body.bottom() {
            continue;
        }
        let row = RectF::new(body.x, y, body.w, row_h);
        fill_pill(comp, row, 14.0, glass, false);
        draw_text(comp, &entry.preview, RectF::new(row.x + 14.0, row.y + 4.0, row.w - 150.0, 20.0), &comp.formats.body, (248, 251, 255, 250));
        let sub = format!("{} · {} 字", entry.time_label, entry.char_count);
        draw_text(comp, &sub, RectF::new(row.x + 14.0, row.y + 23.0, row.w - 150.0, 16.0), &comp.formats.micro, (186, 200, 216, 215));
        draw_button(comp, snap, RectF::new(row.right() - 126.0, row.y + 7.0, 34.0, 30.0), 15.0, "译", false, glass, UiAction::ClipboardTranslate(entry.id), hits);
        draw_button(comp, snap, RectF::new(row.right() - 88.0, row.y + 7.0, 48.0, 30.0), 15.0, "复制", false, glass, UiAction::ClipboardCopy(entry.id), hits);
        draw_button(comp, snap, RectF::new(row.right() - 36.0, row.y + 7.0, 30.0, 30.0), 15.0, "×", false, glass, UiAction::ClipboardRemove(entry.id), hits);
    }
    unsafe {
        comp.d2d_ctx.PopAxisAlignedClip();
    }
}

fn draw_quick_menu(comp: &Compositor, snap: &RenderSnapshot<'_>, glass: bool, hits: &mut Vec<HitRegion>) {
    let p = snap.pill;

    // Header: Title + `完全关闭` + circular `×`
    fill_circle(comp, p.x + 24.0, p.y + 29.0, 4.0, (52, 211, 153, 245));
    draw_text(comp, "菜单设置", RectF::new(p.x + 35.0, p.y + 16.0, 140.0, 26.0), &comp.formats.title, (252, 254, 255, 255));
    draw_danger_button(comp, snap, RectF::new(p.right() - 134.0, p.y + 13.0, 76.0, 32.0), "完全关闭", UiAction::ExitApp, hits);
    draw_button(comp, snap, RectF::new(p.right() - 50.0, p.y + 13.0, 32.0, 32.0), 16.0, "×", false, glass, UiAction::CloseMenu, hits);

    // Full-pill 5-tab segmented control
    let tab_bar = RectF::new(p.x + 16.0, p.y + 52.0, p.w - 32.0, 36.0);
    fill_pill(comp, tab_bar, 18.0, glass, false);
    let tabs = [
        (MenuTab::Appearance, "外观"),
        (MenuTab::Tools, "工具"),
        (MenuTab::Translate, "翻译"),
        (MenuTab::Privacy, "隐私"),
        (MenuTab::Power, "功耗"),
    ];
    let tw = (tab_bar.w - 12.0) / 5.0;
    for (i, (tab, label)) in tabs.iter().enumerate() {
        let r = RectF::new(tab_bar.x + 3.0 + i as f32 * (tw + 1.5), tab_bar.y + 3.0, tw, 30.0);
        draw_button(comp, snap, r, 15.0, label, snap.menu_tab == *tab, glass, UiAction::SwitchTab(*tab), hits);
    }

    let body = RectF::new(p.x + 16.0, p.y + 96.0, (p.w - 32.0).max(0.0), (p.h - 110.0).max(0.0));
    if body.w <= 4.0 || body.h <= 4.0 {
        return;
    }
    let mut y = body.y - snap.scroll_offset;
    unsafe {
        comp.d2d_ctx
            .PushAxisAlignedClip(&to_d2d(body), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    }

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
                    (194, 208, 224, 212),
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
                    (212, 222, 236, 232),
                );
                draw_button(comp, snap, RectF::new(body.right() - 78.0, y, 78.0, 26.0), 13.0, "恢复默认", false, glass, UiAction::ResetTools, hits);
            }
            y += 32.0;

            let slots = snap.tool_slots;
            for (i, slot) in slots.iter().enumerate() {
                let row = RectF::new(body.x, y, body.w, 40.0);
                if row.bottom() >= body.y && row.y <= body.bottom() {
                    fill_pill(comp, row, 15.0, glass, false);
                    let vis_lbl = if slot.visible { "● 显示" } else { "○ 隐藏" };
                    draw_button(
                        comp,
                        snap,
                        RectF::new(row.x + 6.0, row.y + 5.0, 68.0, 30.0),
                        15.0,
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
                        RectF::new(row.x + 84.0, row.y, row.w - 208.0, row.h),
                        &comp.formats.body,
                        if slot.visible { (250, 252, 255, 255) } else { (172, 186, 202, 195) },
                    );
                    draw_button(comp, snap, RectF::new(row.right() - 122.0, row.y + 5.0, 48.0, 30.0), 15.0, "打开", false, glass, UiAction::OpenTool(slot.kind), hits);
                    if i > 0 {
                        draw_button(comp, snap, RectF::new(row.right() - 68.0, row.y + 5.0, 30.0, 30.0), 15.0, "↑", false, glass, UiAction::MoveTool(slot.kind, -1), hits);
                    }
                    if i + 1 < slots.len() {
                        draw_button(comp, snap, RectF::new(row.right() - 34.0, row.y + 5.0, 30.0, 30.0), 15.0, "↓", false, glass, UiAction::MoveTool(slot.kind, 1), hits);
                    }
                }
                y += 46.0;
            }
        }
        MenuTab::Translate => {
            let live_on = !matches!(snap.live_phase, LivePhase::Off | LivePhase::Error);
            y = draw_section_label(comp, "实时系统音频翻译 & 剪贴板翻译", body, y);
            y = draw_chip_row(comp, snap, body, y, glass, &[
                (if live_on { "● 关闭实时字幕" } else { "▶ 开启实时字幕" }, live_on, UiAction::LiveToggle),
                ("翻译当前剪贴板", false, UiAction::TranslateCurrentClipboard),
            ], hits);

            y = draw_section_label(comp, "实时翻译音源 / 目标语言", body, y);
            let src = snap.settings.live_source_language.as_str();
            let tgt = snap.settings.live_target_language.as_str();
            y = draw_chip_row(comp, snap, body, y, glass, &[
                ("自动", src == "auto", UiAction::LiveSetSourceLang("auto".into())),
                ("英文", src == "en", UiAction::LiveSetSourceLang("en".into())),
                ("日文", src == "ja", UiAction::LiveSetSourceLang("ja".into())),
                ("韩文", src == "ko", UiAction::LiveSetSourceLang("ko".into())),
                ("中文", src == "zh", UiAction::LiveSetSourceLang("zh".into())),
                ("→ 简体中文", tgt != "en", UiAction::LiveSetTargetLang("zh-CN".into())),
                ("→ English", tgt == "en", UiAction::LiveSetTargetLang("en".into())),
            ], hits);

            y = draw_section_label(comp, "剪贴板翻译方向", body, y);
            let dir = TranslateDirection::parse(&snap.settings.translate_direction);
            y = draw_chip_row(comp, snap, body, y, glass, &[
                ("自动", dir == TranslateDirection::Auto, UiAction::SetTranslateDirection(TranslateDirection::Auto)),
                ("英→中", dir == TranslateDirection::EnglishToChinese, UiAction::SetTranslateDirection(TranslateDirection::EnglishToChinese)),
                ("日→中", dir == TranslateDirection::JapaneseToChinese, UiAction::SetTranslateDirection(TranslateDirection::JapaneseToChinese)),
                ("中→英", dir == TranslateDirection::ChineseToEnglish, UiAction::SetTranslateDirection(TranslateDirection::ChineseToEnglish)),
            ], hits);

            y = draw_section_label(comp, "翻译接口源", body, y);
            let api_kind = snap.api_draft.kind;
            let api_chips: Vec<(&str, bool, UiAction)> = TranslateApiKind::ALL
                .iter()
                .map(|&k| (k.label(), k == api_kind, UiAction::SelectTranslateApi(k)))
                .collect();
            y = draw_chip_row(comp, snap, body, y, glass, &api_chips, hits);

            if api_kind != TranslateApiKind::Default {
                if matches!(api_kind, TranslateApiKind::Custom | TranslateApiKind::Libre) {
                    y = draw_edit_row(
                        comp,
                        snap,
                        body,
                        y,
                        glass,
                        "接口地址",
                        snap.api_draft.base_url.as_deref().unwrap_or(""),
                        false,
                        EditField::ApiUrl,
                        hits,
                    );
                }
                if api_kind == TranslateApiKind::Custom {
                    y = draw_edit_row(
                        comp,
                        snap,
                        body,
                        y,
                        glass,
                        "模型名称",
                        snap.api_draft.model.as_deref().unwrap_or(""),
                        false,
                        EditField::ApiModel,
                        hits,
                    );
                }
                y = draw_edit_row(
                    comp,
                    snap,
                    body,
                    y,
                    glass,
                    "API 密钥",
                    snap.api_draft.api_key.as_deref().unwrap_or(""),
                    true,
                    EditField::ApiKey,
                    hits,
                );
                if api_kind == TranslateApiKind::Azure {
                    y = draw_edit_row(
                        comp,
                        snap,
                        body,
                        y,
                        glass,
                        "资源区域",
                        snap.api_draft.region.as_deref().unwrap_or("global"),
                        false,
                        EditField::ApiRegion,
                        hits,
                    );
                }
                let save_r = RectF::new(body.x, y, 108.0, 32.0);
                if save_r.bottom() >= body.y && save_r.y <= body.bottom() {
                    draw_button(comp, snap, save_r, 16.0, "保存接口配置", true, glass, UiAction::SaveTranslateApi, hits);
                    if let Some(fb) = snap.api_feedback {
                        draw_text(comp, fb, RectF::new(save_r.right() + 10.0, y, body.w - 118.0, 32.0), &comp.formats.small, (168, 240, 214, 245));
                    }
                }
            } else if y < body.bottom() {
                draw_text(
                    comp,
                    "MyMemory 免密钥默认接口（匿名约 5000 字符/日）；如需高频实时翻译可切至 OpenAI 兼容 / DeepL / Azure。",
                    RectF::new(body.x + 2.0, y, body.w - 4.0, 40.0),
                    &comp.formats.body_wrap,
                    (196, 210, 226, 224),
                );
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
                    draw_text(comp, "尚未添加隐身应用", RectF::new(body.x + 4.0, y, body.w, 22.0), &comp.formats.micro, (182, 196, 212, 208));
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
                EffectivePowerTier::Balanced => "均衡核显 (60fps · 脏矩形零冗余)",
                EffectivePowerTier::Quality => "独显高画质 (90fps · 零回读玻璃)",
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

            let card = RectF::new(body.x, y, body.w, 64.0);
            fill_pill(comp, card, 16.0, glass, false);
            let line1 = format!("当前档位：{tier_name}");
            let line2 = format!("硬件：{gpu_name} · {pwr_name} · 进程内存：{:.1} MB", snap.working_set_mb);
            draw_text(comp, &line1, RectF::new(card.x + 14.0, card.y + 9.0, card.w - 28.0, 22.0), &comp.formats.body, (168, 240, 214, 250));
            draw_text(comp, &line2, RectF::new(card.x + 14.0, card.y + 34.0, card.w - 28.0, 20.0), &comp.formats.small, (220, 232, 244, 232));
            y += 74.0;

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
                    "Rust 原生 DirectComposition 架构：静置态进入操作系统深度休眠（0.00% CPU），系统监控仅在可见时懒采样，电池或省电模式自动降功耗。",
                    RectF::new(body.x + 2.0, y + 4.0, body.w - 4.0, 54.0),
                    &comp.formats.body_wrap,
                    (198, 212, 228, 224),
                );
            }
        }
    }
    unsafe {
        comp.d2d_ctx.PopAxisAlignedClip();
    }
}

fn draw_section_label(comp: &Compositor, text: &str, body: RectF, y: f32) -> f32 {
    if y + 20.0 >= body.y && y <= body.bottom() {
        draw_text(comp, text, RectF::new(body.x + 2.0, y, body.w - 4.0, 20.0), &comp.formats.small, (204, 216, 232, 235));
    }
    y + 24.0
}

#[allow(clippy::too_many_arguments)]
fn draw_edit_row(
    comp: &Compositor,
    snap: &RenderSnapshot<'_>,
    body: RectF,
    y: f32,
    glass: bool,
    label: &str,
    value: &str,
    is_secret: bool,
    field: EditField,
    hits: &mut Vec<HitRegion>,
) -> f32 {
    let h = 34.0;
    let row = RectF::new(body.x, y, body.w, h);
    if row.bottom() >= body.y && row.y <= body.bottom() {
        let label_w = 64.0;
        let paste_w = 48.0;
        let gap = 6.0;
        draw_text(
            comp,
            label,
            RectF::new(row.x + 2.0, row.y, label_w, h),
            &comp.formats.small,
            (210, 224, 238, 236),
        );

        let box_x = row.x + label_w + 4.0;
        let box_w = (row.w - label_w - paste_w - gap - 4.0).max(80.0);
        let box_r = RectF::new(box_x, row.y, box_w, h);
        let focused = snap.api_edit_field == Some(field);
        fill_pill(comp, box_r, 14.0, glass, focused);

        let (display, col) = if focused {
            let shown = tail_chars(value, 36);
            (format!("{shown}|"), (252, 254, 255, 255))
        } else if value.is_empty() {
            ("点击输入或点右侧粘贴".to_string(), (168, 184, 204, 180))
        } else if is_secret {
            (mask_secret(value), (232, 240, 250, 238))
        } else {
            (value.to_string(), (242, 248, 255, 245))
        };
        draw_text(
            comp,
            &display,
            RectF::new(box_r.x + 10.0, box_r.y, (box_r.w - 20.0).max(10.0), box_r.h),
            &comp.formats.small,
            col,
        );
        hits.push(HitRegion {
            rect: box_r,
            action: UiAction::FocusEditField(field),
        });

        let paste_r = RectF::new(box_r.right() + gap, row.y + 1.0, paste_w, h - 2.0);
        draw_button(
            comp,
            snap,
            paste_r,
            15.0,
            "粘贴",
            false,
            glass,
            UiAction::PasteEditField(field),
            hits,
        );
    }
    y + h + 8.0
}

fn tail_chars(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars {
        s.to_string()
    } else {
        let start = chars.len() - max_chars;
        format!("…{}", chars[start..].iter().collect::<String>())
    }
}

fn mask_secret(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= 8 {
        "••••••••".to_string()
    } else {
        let head: String = chars[..3].iter().collect();
        let tail: String = chars[chars.len() - 4..].iter().collect();
        format!("{head}••••••{tail}")
    }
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
    let max_w = body.w.max(24.0);
    let min_w = 52.0_f32.min(max_w);
    for (label, active, action) in items {
        let w = (estimate_text_width(label, 7.2, 13.0) + 24.0).clamp(min_w, max_w);
        if x > body.x && x + w > body.right() + 0.5 {
            x = body.x;
            y += h + gap;
        }
        let r = RectF::new(x, y, w, h);
        if r.bottom() >= body.y && r.y <= body.bottom() {
            draw_button(comp, snap, r, 16.0, label, *active, glass, action.clone(), hits);
        }
        x += w + gap;
    }
    y + h + 10.0
}

fn draw_button_shell(
    comp: &Compositor,
    draw_rect: RectF,
    radius: f32,
    active: bool,
    hovered: bool,
    pressed: bool,
    glass: bool,
) -> (u8, u8, u8, u8) {
    if draw_rect.w <= 1.0 || draw_rect.h <= 1.0 {
        return (248, 251, 255, 250);
    }
    let (fill, text_col) = if glass {
        if active {
            (
                if pressed { (42, 118, 96, 232) } else if hovered { (58, 152, 124, 224) } else { (48, 132, 108, 206) },
                (252, 254, 255, 255),
            )
        } else {
            (
                if pressed { (26, 40, 58, 198) } else if hovered { (18, 28, 42, 158) } else { (10, 16, 26, 112) },
                (248, 251, 255, 250),
            )
        }
    } else if active {
        (
            if pressed { (215, 224, 234, 255) } else { (245, 248, 252, 255) },
            (12, 16, 22, 255),
        )
    } else {
        (
            if pressed { (56, 62, 74, 240) } else if hovered { (42, 46, 54, 235) } else { (28, 30, 36, 225) },
            (246, 249, 253, 250),
        )
    };

    let rr = D2D1_ROUNDED_RECT {
        rect: to_d2d(draw_rect),
        radiusX: radius,
        radiusY: radius,
    };
    comp.set_rgba8(fill.0, fill.1, fill.2, fill.3);
    unsafe { comp.d2d_ctx.FillRoundedRectangle(&rr, &comp.brush) };

    if glass {
        // Subtle Apple glass top-left specular border on chips & buttons
        let stops = if active {
            [
                (0.0, (214, 252, 236, 210)),
                (0.5, (148, 232, 204, 130)),
                (1.0, (190, 246, 224, 175)),
            ]
        } else {
            [
                (0.0, (255, 255, 255, 162)),
                (0.5, (226, 242, 255, 68)),
                (1.0, (244, 251, 255, 128)),
            ]
        };
        if let Ok(rim) = comp.create_linear_gradient(
            (draw_rect.x, draw_rect.y),
            (draw_rect.right(), draw_rect.bottom()),
            &stops,
        ) {
            unsafe { comp.d2d_ctx.DrawRoundedRectangle(&rr, &rim, 1.0, None) };
        }
    } else if !active {
        comp.set_rgba8(255, 255, 255, 30);
        unsafe { comp.d2d_ctx.DrawRoundedRectangle(&rr, &comp.brush, 1.0, None) };
    }

    text_col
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
    let draw_rect = if pressed { rect.inset(0.8) } else { rect };
    let text_col = draw_button_shell(comp, draw_rect, radius, active, hovered, pressed, glass);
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
    let draw_rect = if pressed { rect.inset(0.8) } else { rect };
    let fill = if pressed {
        (220, 38, 38, 236)
    } else if hovered {
        (195, 32, 32, 224)
    } else {
        (165, 28, 28, 198)
    };
    let rr = D2D1_ROUNDED_RECT {
        rect: to_d2d(draw_rect),
        radiusX: 16.0,
        radiusY: 16.0,
    };
    comp.set_rgba8(fill.0, fill.1, fill.2, fill.3);
    unsafe { comp.d2d_ctx.FillRoundedRectangle(&rr, &comp.brush) };
    comp.set_rgba8(254, 182, 182, 175);
    unsafe { comp.d2d_ctx.DrawRoundedRectangle(&rr, &comp.brush, 1.0, None) };
    draw_text(comp, label, draw_rect, &comp.formats.body_center, (255, 232, 232, 255));
    hits.push(HitRegion { rect, action });
}

fn fill_pill(comp: &Compositor, rect: RectF, radius: f32, glass: bool, highlight: bool) {
    if rect.w <= 1.0 || rect.h <= 1.0 {
        return;
    }
    let rr = D2D1_ROUNDED_RECT {
        rect: to_d2d(rect),
        radiusX: radius,
        radiusY: radius,
    };
    if highlight {
        comp.set_rgba8(56, 189, 248, 72);
    } else if glass {
        comp.set_rgba8(10, 16, 26, 114);
    } else {
        comp.set_rgba8(26, 28, 34, 220);
    }
    unsafe { comp.d2d_ctx.FillRoundedRectangle(&rr, &comp.brush) };
    if highlight {
        comp.set_rgba8(99, 210, 255, 190);
        unsafe { comp.d2d_ctx.DrawRoundedRectangle(&rr, &comp.brush, 1.0, None) };
    } else if glass {
        if let Ok(rim) = comp.create_linear_gradient(
            (rect.x, rect.y),
            (rect.right(), rect.bottom()),
            &[
                (0.0, (255, 255, 255, 138)),
                (0.5, (230, 244, 255, 58)),
                (1.0, (244, 251, 255, 108)),
            ],
        ) {
            unsafe { comp.d2d_ctx.DrawRoundedRectangle(&rr, &rim, 1.0, None) };
        }
    } else {
        comp.set_rgba8(255, 255, 255, 28);
        unsafe { comp.d2d_ctx.DrawRoundedRectangle(&rr, &comp.brush, 1.0, None) };
    }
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
    comp.set_rgba8(32, 36, 44, 224);
    unsafe { comp.d2d_ctx.FillRoundedRectangle(&rr, &comp.brush) };
    draw_text(comp, "♫", rect, &comp.formats.title_center, (186, 202, 220, 215));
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

fn estimate_text_width(text: &str, ascii_w: f32, cjk_w: f32) -> f32 {
    text.chars()
        .map(|c| if c.is_ascii() { ascii_w } else { cjk_w })
        .sum()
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::window::{create_host_window, destroy_host_window};
    use island_core::geometry::PixelRect;
    use island_core::settings::IdleToolsPolicy;

    #[test]
    fn render_all_modes_across_spring_transition_sizes_never_panics() {
        let hwnd = match create_host_window() {
            Ok(h) => h,
            Err(_) => return,
        };
        let Ok(comp) = Compositor::new(hwnd, 600, 420, 1.0, PixelRect::new(0, 0, 1920, 1080)) else {
            // Headless Windows CI runners (Session 0) lack DWM DirectComposition; skip cleanly.
            destroy_host_window(hwnd);
            return;
        };

        let mut settings = AppSettings::default();
        let tool_slots = IdleToolsPolicy::normalize(&mut settings);
        let visible_tools: Vec<IdleToolKind> = tool_slots.iter().map(|s| s.kind).collect();
        let api_draft = TranslateApiOptions::read_from(&settings, Some(TranslateApiKind::Custom));
        let media = NowPlaying::default();
        let timer = IslandTimer::new();
        let captions = [CaptionEntry {
            utterance_id: 1,
            source: "Hello world".into(),
            translation: Some("你好世界".into()),
            is_final: true,
        }];

        let modes = [
            IslandMode::Idle,
            IslandMode::Media,
            IslandMode::Timer,
            IslandMode::Volume,
            IslandMode::Battery,
            IslandMode::Toast,
            IslandMode::Translate,
            IslandMode::LiveTranslate,
            IslandMode::Camera,
            IslandMode::Shelf,
            IslandMode::ClipboardHistory,
            IslandMode::QuickMenu,
        ];
        let tabs = [
            MenuTab::Appearance,
            MenuTab::Tools,
            MenuTab::Translate,
            MenuTab::Privacy,
            MenuTab::Power,
        ];
        // Includes tiny intermediate spring sizes (12x12, 60x36, 130x37, 220x37, 258x80, 299x120)
        // that previously triggered `f32::clamp(190.0, p.w - 110.0)` panic on re-expand!
        let sizes = [
            (12.0, 12.0),
            (60.0, 36.0),
            (130.0, 37.0),
            (220.0, 37.0),
            (258.0, 80.0),
            (299.0, 120.0),
            (468.0, 198.0),
            (548.0, 388.0),
        ];

        let mut hits = Vec::new();
        for orient in [IslandOrientation::Horizontal, IslandOrientation::Vertical] {
            for &(w, h) in &sizes {
                for &mode in &modes {
                    let tab_list: &[MenuTab] = if mode == IslandMode::QuickMenu { &tabs } else { &[MenuTab::Appearance] };
                    for &tab in tab_list {
                        let _ = comp.begin_frame((0, 0), RectF::new(10.0, 10.0, w, h), 18.0, 4.2, IslandSkin::Glass, 0.1, (-0.4, -0.8), 0.5);
                        let snap = RenderSnapshot {
                            pill: RectF::new(10.0, 10.0, w, h),
                            radius: island_core::geometry::safe_radius(w, h, 42.0),
                            corner_n: 4.2,
                            mode,
                            expanded: true,
                            show_as_dot: false,
                            orientation: orient,
                            expand_alpha: 1.0,
                            collapse_alpha: 0.0,
                            skin: IslandSkin::Glass,
                            gpu_shaded: false,
                            ambient_color: RgbColor::DEFAULT_ACCENT,
                            ambient_alpha: 0.5,
                            edge_glow: island_core::glow::GlowPolicy::sample(
                                island_core::glow::EdgeGlowKind::None,
                                0.0,
                                RgbColor::DEFAULT_ACCENT,
                            ),
                            hover_pt: None,
                            pressed_pt: None,
                            now_ms: 1000,
                            now_unix_ms: 1000,
                            clock_hm: "12:18",
                            clock_date: "12月16日 星期三",
                            stats: SystemSnapshot::default(),
                            media: &media,
                            art_bitmap: None,
                            wave_phase: 0.0,
                            audio_peak: 0.5,
                            timer: &timer,
                            volume: VolumeReading { percent: 50, muted: false },
                            battery: None,
                            toast_title: "提示",
                            toast_body: "测试正文",
                            shelf_items: &[],
                            file_drag_hover: false,
                            clipboard_entries: &[],
                            scroll_offset: 0.0,
                            menu_tab: tab,
                            settings: &settings,
                            visible_tools: &visible_tools,
                            tool_slots: &tool_slots,
                            startup_enabled: false,
                            monitors: &[],
                            current_anchor: DockAnchor::TopCenter,
                            running_apps: &[],
                            suggested_app: None,
                            power_env: PowerEnvironment::default(),
                            power_budget: island_core::power::PowerGovernor::resolve(
                                PerformanceProfile::Auto,
                                PowerEnvironment::default(),
                            ),
                            working_set_mb: 35.0,
                            seeking_ratio: None,
                            tr_source: "Hello",
                            tr_result: Some("你好"),
                            tr_error: None,
                            tr_busy: false,
                            tr_invited: false,
                            tr_direction: TranslateDirection::Auto,
                            live_phase: LivePhase::Listening,
                            live_status: "正在监听系统声音…",
                            live_progress: Some(0.5),
                            live_can_cancel: false,
                            live_captions: &captions,
                            api_draft: &api_draft,
                            api_edit_field: Some(EditField::ApiKey),
                            api_feedback: Some("已保存"),
                            camera_bitmap: None,
                            camera_status: "正在开启摄像头…",
                            camera_mirrored: true,
                            camera_devices: &[
                                CameraDeviceInfo { id: "cam-0".into(), name: "Integrated Webcam".into() },
                                CameraDeviceInfo { id: "cam-1".into(), name: "OBS Virtual Camera".into() },
                            ],
                            camera_active_index: 1,
                        };
                        render_island(&comp, &snap, &mut hits);
                        unsafe {
                            let _ = comp.d2d_ctx.EndDraw(None, None);
                        }
                    }
                }
            }
        }
        destroy_host_window(hwnd);
    }
}
