use crate::geometry::PixelRect;
use crate::settings::{IdleCapsuleStyle, MonitorDock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IslandMode {
    Idle,
    Media,
    Volume,
    Battery,
    Timer,
    Toast,
    Translate,
    LiveTranslate,
    Camera,
    Shelf,
    ClipboardHistory,
    QuickMenu,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AmbientKind {
    #[default]
    Idle,
    Media,
    Timer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DockAnchor {
    TopLeft,
    #[default]
    TopCenter,
    TopRight,
    LeftCenter,
    RightCenter,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl DockAnchor {
    pub const ALL: [Self; 8] = [
        Self::TopLeft,
        Self::TopCenter,
        Self::TopRight,
        Self::LeftCenter,
        Self::RightCenter,
        Self::BottomLeft,
        Self::BottomCenter,
        Self::BottomRight,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "左上",
            Self::TopCenter => "顶部",
            Self::TopRight => "右上",
            Self::LeftCenter => "左侧",
            Self::RightCenter => "右侧",
            Self::BottomLeft => "左下",
            Self::BottomCenter => "底部",
            Self::BottomRight => "右下",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::TopLeft => "TopLeft",
            Self::TopCenter => "TopCenter",
            Self::TopRight => "TopRight",
            Self::LeftCenter => "LeftCenter",
            Self::RightCenter => "RightCenter",
            Self::BottomLeft => "BottomLeft",
            Self::BottomCenter => "BottomCenter",
            Self::BottomRight => "BottomRight",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim() {
            "TopLeft" => Self::TopLeft,
            "TopRight" => Self::TopRight,
            "LeftCenter" => Self::LeftCenter,
            "RightCenter" => Self::RightCenter,
            "BottomLeft" => Self::BottomLeft,
            "BottomCenter" => Self::BottomCenter,
            "BottomRight" => Self::BottomRight,
            _ => Self::TopCenter,
        }
    }

    pub fn orientation(self) -> IslandOrientation {
        match self {
            Self::LeftCenter | Self::RightCenter => IslandOrientation::Vertical,
            _ => IslandOrientation::Horizontal,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandOrientation {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IslandFrame {
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    pub corner_n: f32,
}

pub struct IslandMetrics;

impl IslandMetrics {
    pub const WINDOW_W: f32 = 600.0;
    pub const WINDOW_H: f32 = 420.0;
    pub const V_WINDOW_W: f32 = 400.0;
    pub const V_WINDOW_H: f32 = 580.0;
    pub const EDGE_MARGIN: f32 = 8.0;
    pub const HIT_SLOP: f32 = 14.0;

    pub const STEALTH_DOT: IslandFrame = IslandFrame {
        width: 12.0,
        height: 12.0,
        radius: 6.0,
        corner_n: 2.0,
    };

    pub fn host_dip(orientation: IslandOrientation) -> (f32, f32) {
        Self::host_dip_for(orientation, 600.0, 260.0)
    }

    pub fn host_dip_for(orientation: IslandOrientation, live_w: f32, live_h: f32) -> (f32, f32) {
        let lw = live_w.clamp(380.0, 1120.0);
        let lh = live_h.clamp(150.0, 560.0);
        match orientation {
            IslandOrientation::Horizontal => (Self::WINDOW_W.max(lw + 80.0), Self::WINDOW_H.max(lh + 64.0)),
            IslandOrientation::Vertical => (Self::V_WINDOW_W, Self::V_WINDOW_H.max(lh + 180.0)),
        }
    }

    pub fn host_dip_for_camera(orientation: IslandOrientation, cam_w: f32, cam_h: f32) -> (f32, f32) {
        let cw = cam_w.clamp(220.0, 960.0);
        let ch = cam_h.clamp(160.0, 640.0);
        match orientation {
            IslandOrientation::Horizontal => (Self::WINDOW_W.max(cw + 80.0), Self::WINDOW_H.max(ch + 64.0)),
            IslandOrientation::Vertical => (Self::V_WINDOW_W.max(cw + 80.0), Self::V_WINDOW_H.max(ch + 80.0)),
        }
    }

    pub fn frame_for(
        mode: IslandMode,
        expanded: bool,
        orientation: IslandOrientation,
        idle_style: IdleCapsuleStyle,
    ) -> IslandFrame {
        Self::frame_for_custom(mode, expanded, orientation, idle_style, 600.0, 260.0, 396.0, 256.0)
    }

    pub fn frame_for_live(
        mode: IslandMode,
        expanded: bool,
        orientation: IslandOrientation,
        idle_style: IdleCapsuleStyle,
        live_w: f32,
        live_h: f32,
    ) -> IslandFrame {
        Self::frame_for_custom(mode, expanded, orientation, idle_style, live_w, live_h, 396.0, 256.0)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn frame_for_custom(
        mode: IslandMode,
        expanded: bool,
        orientation: IslandOrientation,
        idle_style: IdleCapsuleStyle,
        live_w: f32,
        live_h: f32,
        cam_w: f32,
        cam_h: f32,
    ) -> IslandFrame {
        match orientation {
            IslandOrientation::Horizontal => Self::horizontal(mode, expanded, idle_style, live_w, live_h, cam_w, cam_h),
            IslandOrientation::Vertical => Self::vertical(mode, expanded, live_h, cam_w, cam_h),
        }
    }

    fn horizontal(
        mode: IslandMode,
        expanded: bool,
        idle_style: IdleCapsuleStyle,
        live_w: f32,
        live_h: f32,
        cam_w: f32,
        cam_h: f32,
    ) -> IslandFrame {
        match mode {
            IslandMode::Idle => {
                if expanded {
                    Self::card(468.0, 198.0, 46.0, 4.25)
                } else {
                    let w = match idle_style {
                        IdleCapsuleStyle::Minimal => 130.0,
                        IdleCapsuleStyle::Clock => 160.0,
                        IdleCapsuleStyle::Stats => 220.0,
                        IdleCapsuleStyle::ClockAndStats => 258.0,
                    };
                    Self::pill(w, 37.0)
                }
            }
            IslandMode::Media => {
                if expanded {
                    Self::card(428.0, 184.0, 52.0, 4.5)
                } else {
                    Self::pill(188.0, 44.0)
                }
            }
            IslandMode::Timer => {
                if expanded {
                    Self::card(340.0, 172.0, 50.0, 4.4)
                } else {
                    Self::pill(168.0, 44.0)
                }
            }
            IslandMode::Volume | IslandMode::Battery => Self::pill(316.0, 76.0),
            IslandMode::Toast => Self::card(400.0, 120.0, 40.0, 3.3),
            IslandMode::Translate => Self::card(416.0, 184.0, 42.0, 4.1),
            IslandMode::Camera => Self::card(
                cam_w.clamp(220.0, 960.0),
                cam_h.clamp(160.0, 640.0),
                42.0,
                4.3,
            ),
            IslandMode::LiveTranslate => Self::card(
                live_w.clamp(380.0, 1120.0),
                live_h.clamp(150.0, 560.0),
                38.0,
                4.1,
            ),
            IslandMode::Shelf => Self::card(448.0, 246.0, 42.0, 4.1),
            IslandMode::ClipboardHistory => Self::card(440.0, 258.0, 42.0, 4.1),
            IslandMode::QuickMenu => Self::card(548.0, 388.0, 38.0, 4.2),
        }
    }

    fn vertical(mode: IslandMode, expanded: bool, live_h: f32, cam_w: f32, cam_h: f32) -> IslandFrame {
        match mode {
            IslandMode::Idle => {
                if expanded {
                    Self::card(222.0, 312.0, 40.0, 4.25)
                } else {
                    Self::pill(37.0, 130.0)
                }
            }
            IslandMode::Media => {
                if expanded {
                    Self::card(248.0, 436.0, 44.0, 4.5)
                } else {
                    Self::pill(56.0, 188.0)
                }
            }
            IslandMode::Timer => {
                if expanded {
                    Self::card(230.0, 382.0, 42.0, 4.4)
                } else {
                    Self::pill(56.0, 156.0)
                }
            }
            IslandMode::Volume | IslandMode::Battery => Self::pill(176.0, 196.0),
            IslandMode::Toast => Self::card(220.0, 268.0, 36.0, 3.3),
            IslandMode::Translate => Self::card(244.0, 340.0, 40.0, 4.1),
            IslandMode::Camera => Self::card(
                cam_w.clamp(220.0, 960.0),
                cam_h.clamp(160.0, 640.0),
                40.0,
                4.3,
            ),
            IslandMode::LiveTranslate => Self::card(260.0, (live_h + 140.0).clamp(320.0, 620.0), 38.0, 4.1),
            IslandMode::Shelf => Self::card(248.0, 390.0, 40.0, 4.1),
            IslandMode::ClipboardHistory => Self::card(248.0, 408.0, 40.0, 4.1),
            IslandMode::QuickMenu => Self::card(348.0, 520.0, 38.0, 4.2),
        }
    }

    const fn pill(w: f32, h: f32) -> IslandFrame {
        let r = if w < h { w * 0.5 } else { h * 0.5 };
        IslandFrame {
            width: w,
            height: h,
            radius: r,
            corner_n: 2.0,
        }
    }

    const fn card(w: f32, h: f32, r: f32, corner_n: f32) -> IslandFrame {
        let max_r = if w < h { w * 0.5 } else { h * 0.5 };
        IslandFrame {
            width: w,
            height: h,
            radius: if r < max_r { r } else { max_r },
            corner_n,
        }
    }
}

/// Computes the pill's top-left offset inside the host window for the given dock anchor.
pub fn pill_offset(anchor: DockAnchor, host_w: f32, host_h: f32, pill_w: f32, pill_h: f32) -> (f32, f32) {
    let m = IslandMetrics::EDGE_MARGIN;
    let x = match anchor {
        DockAnchor::TopLeft | DockAnchor::LeftCenter | DockAnchor::BottomLeft => m,
        DockAnchor::TopRight | DockAnchor::RightCenter | DockAnchor::BottomRight => (host_w - pill_w - m).max(m),
        DockAnchor::TopCenter | DockAnchor::BottomCenter => ((host_w - pill_w) * 0.5).max(0.0),
    };
    let y = match anchor {
        DockAnchor::TopLeft | DockAnchor::TopCenter | DockAnchor::TopRight => m,
        DockAnchor::BottomLeft | DockAnchor::BottomCenter | DockAnchor::BottomRight => (host_h - pill_h - m).max(m),
        DockAnchor::LeftCenter | DockAnchor::RightCenter => ((host_h - pill_h) * 0.5).max(0.0),
    };
    (x, y)
}

/// Places the host window onto a monitor work area for the given dock anchor.
pub fn place_window(anchor: DockAnchor, work: PixelRect, win_w: i32, win_h: i32) -> PixelRect {
    let x = match anchor {
        DockAnchor::TopLeft | DockAnchor::LeftCenter | DockAnchor::BottomLeft => work.x,
        DockAnchor::TopRight | DockAnchor::RightCenter | DockAnchor::BottomRight => work.right() - win_w,
        DockAnchor::TopCenter | DockAnchor::BottomCenter => work.x + (work.w - win_w) / 2,
    };
    let y = match anchor {
        DockAnchor::TopLeft | DockAnchor::TopCenter | DockAnchor::TopRight => work.y,
        DockAnchor::BottomLeft | DockAnchor::BottomCenter | DockAnchor::BottomRight => work.bottom() - win_h,
        DockAnchor::LeftCenter | DockAnchor::RightCenter => work.y + (work.h - win_h) / 2,
    };
    PixelRect::new(x, y, win_w, win_h)
}

/// Finds the nearest 8-way dock anchor to point `(cx, cy)` inside `work`.
pub fn nearest_anchor(cx: i32, cy: i32, work: PixelRect, inset: i32) -> DockAnchor {
    let targets = [
        (DockAnchor::TopLeft, work.x + inset, work.y + inset),
        (DockAnchor::TopCenter, work.x + work.w / 2, work.y + inset),
        (DockAnchor::TopRight, work.right() - inset, work.y + inset),
        (DockAnchor::LeftCenter, work.x + inset, work.y + work.h / 2),
        (DockAnchor::RightCenter, work.right() - inset, work.y + work.h / 2),
        (DockAnchor::BottomLeft, work.x + inset, work.bottom() - inset),
        (DockAnchor::BottomCenter, work.x + work.w / 2, work.bottom() - inset),
        (DockAnchor::BottomRight, work.right() - inset, work.bottom() - inset),
    ];
    let mut best = DockAnchor::TopCenter;
    let mut best_d2 = i64::MAX;
    for (anchor, tx, ty) in targets {
        let dx = (cx - tx) as i64;
        let dy = (cy - ty) as i64;
        let d2 = dx * dx + dy * dy;
        if d2 < best_d2 {
            best_d2 = d2;
            best = anchor;
        }
    }
    best
}

pub fn remember_dock(docks: &mut Vec<MonitorDock>, device_name: &str, anchor: DockAnchor) {
    if let Some(existing) = docks.iter_mut().find(|d| d.device_name.eq_ignore_ascii_case(device_name)) {
        existing.anchor = anchor.as_str().to_string();
    } else {
        docks.push(MonitorDock {
            device_name: device_name.to_string(),
            anchor: anchor.as_str().to_string(),
        });
    }
}

pub fn recall_dock(docks: &[MonitorDock], device_name: &str) -> DockAnchor {
    docks
        .iter()
        .find(|d| d.device_name.eq_ignore_ascii_case(device_name))
        .map(|d| DockAnchor::parse(&d.anchor))
        .unwrap_or(DockAnchor::TopCenter)
}

/// Throw physics body for inertial fling & bounce off monitor work-area edges.
#[derive(Debug, Clone, Copy, Default)]
pub struct ThrowBody {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
}

impl ThrowBody {
    pub fn should_launch(vx: f32, vy: f32) -> bool {
        (vx * vx + vy * vy).sqrt() >= 520.0
    }

    pub fn step(&mut self, dt: f32, work: PixelRect, half_w: f32, half_h: f32) {
        let h = dt.clamp(0.001, 0.05);
        let drag = (-5.2 * h).exp();
        self.x += self.vx * h;
        self.y += self.vy * h;
        self.vx *= drag;
        self.vy *= drag;

        let min_x = work.x as f32 + half_w;
        let max_x = (work.right() as f32 - half_w).max(min_x);
        let min_y = work.y as f32 + half_h;
        let max_y = (work.bottom() as f32 - half_h).max(min_y);

        if self.x < min_x {
            self.x = min_x;
            self.vx = self.vx.abs() * 0.45;
        } else if self.x > max_x {
            self.x = max_x;
            self.vx = -self.vx.abs() * 0.45;
        }

        if self.y < min_y {
            self.y = min_y;
            self.vy = self.vy.abs() * 0.45;
        } else if self.y > max_y {
            self.y = max_y;
            self.vy = -self.vy.abs() * 0.45;
        }
    }

    pub fn is_settled(&self) -> bool {
        (self.vx * self.vx + self.vy * self.vy).sqrt() < 95.0
    }
}
