use crate::layout::{DockAnchor, IslandMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PointerKind {
    #[default]
    Mouse,
    Touch,
    Pen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchSwipeAction {
    None,
    Collapse,
    MediaPrevious,
    MediaNext,
}

/// Pure touch input classification & gesture policy.
pub struct TouchPolicy;

impl TouchPolicy {
    const PEN_OR_TOUCH_MASK: u64 = 0xFFFF_FF00;
    const PEN_OR_TOUCH_SIG: u64 = 0xFF51_5700;
    const TOUCH_FLAG: u64 = 0x80;

    pub const LONG_PRESS_MS: u64 = 420;
    pub const DOUBLE_CLICK_MS: u64 = 380;
    pub const TOUCH_DOUBLE_TAP_WAIT_MS: u64 = 240;

    pub fn classify_extra_info(extra_info: usize) -> PointerKind {
        let v = (extra_info as u64) & 0xFFFF_FFFF;
        if (v & Self::PEN_OR_TOUCH_MASK) != Self::PEN_OR_TOUCH_SIG {
            return PointerKind::Mouse;
        }
        if (v & Self::TOUCH_FLAG) != 0 {
            PointerKind::Touch
        } else {
            PointerKind::Pen
        }
    }

    pub fn drag_threshold_pixels(kind: PointerKind, dpi_scale: f32) -> f32 {
        let scale = dpi_scale.max(0.75);
        let dip = match kind {
            PointerKind::Touch => 15.0,
            PointerKind::Pen => 9.0,
            PointerKind::Mouse => 6.0,
        };
        dip * scale
    }

    pub fn is_double_click(
        prev_ms: u64,
        prev_x: f32,
        prev_y: f32,
        now_ms: u64,
        x: f32,
        y: f32,
        dpi_scale: f32,
    ) -> bool {
        if prev_ms == 0 || now_ms < prev_ms || now_ms - prev_ms > Self::DOUBLE_CLICK_MS {
            return false;
        }
        let max_dist = 14.0 * dpi_scale.max(0.75);
        let dx = x - prev_x;
        let dy = y - prev_y;
        dx * dx + dy * dy <= max_dist * max_dist
    }

    pub fn classify_expanded_swipe(
        anchor: DockAnchor,
        mode: IslandMode,
        dx_dip: f32,
        dy_dip: f32,
        elapsed_secs: f32,
    ) -> TouchSwipeAction {
        if elapsed_secs <= 0.0 || elapsed_secs > 0.42 {
            return TouchSwipeAction::None;
        }
        let ax = dx_dip.abs();
        let ay = dy_dip.abs();

        let toward_edge = match anchor {
            DockAnchor::TopLeft | DockAnchor::TopCenter | DockAnchor::TopRight => {
                dy_dip <= -34.0 && ay > ax * 1.25
            }
            DockAnchor::BottomLeft | DockAnchor::BottomCenter | DockAnchor::BottomRight => {
                dy_dip >= 34.0 && ay > ax * 1.25
            }
            DockAnchor::LeftCenter => dx_dip <= -34.0 && ax > ay * 1.25,
            DockAnchor::RightCenter => dx_dip >= 34.0 && ax > ay * 1.25,
        };
        if toward_edge {
            return TouchSwipeAction::Collapse;
        }

        if mode == IslandMode::Media && ax >= 44.0 && ax > ay * 1.6 {
            return if dx_dip < 0.0 {
                TouchSwipeAction::MediaNext
            } else {
                TouchSwipeAction::MediaPrevious
            };
        }

        TouchSwipeAction::None
    }
}
