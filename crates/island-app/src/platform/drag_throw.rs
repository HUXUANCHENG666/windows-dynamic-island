use crate::platform::monitors::{monitor_at, MonitorDesc};
use island_core::geometry::PixelRect;
use island_core::layout::{nearest_anchor, place_window, DockAnchor, IslandMode, ThrowBody};
use island_core::touch::{PointerKind, TouchPolicy, TouchSwipeAction};
use std::time::Instant;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetWindowRect};

#[derive(Debug, Clone, Copy)]
struct DragSample {
    x: i32,
    y: i32,
    t: f32,
}

pub enum DragFinish {
    None,
    Click,
    Swipe(TouchSwipeAction),
    Snapped {
        anchor: DockAnchor,
        monitor_device: Option<String>,
    },
}

/// Zero-flicker drag/throw/glide controller:
/// Never invokes `SetWindowPos` asynchronously inside `WM_MOUSEMOVE`; instead computes target
/// coordinates and lets `AppState::tick_and_render` render the matching glass frame + move HWND +
/// commit DirectComposition atomically in one vblank.
pub struct DragThrowController {
    armed: bool,
    dragging: bool,
    pointer_kind: PointerKind,
    long_press_eligible: bool,
    touch_swipe_mode: bool,
    pending_swipe: TouchSwipeAction,
    press_cursor: POINT,
    press_win_x: i32,
    press_win_y: i32,
    press_at: Instant,
    samples: Vec<DragSample>,
    pending_win_pos: Option<(i32, i32)>,

    throwing: bool,
    throw_body: ThrowBody,
    throw_work: PixelRect,
    throw_half_w: f32,
    throw_half_h: f32,
    throw_offset_x: f32,
    throw_offset_y: f32,

    gliding: bool,
    glide_from_x: f32,
    glide_from_y: f32,
    glide_to_x: f32,
    glide_to_y: f32,
    glide_elapsed: f32,
}

impl Default for DragThrowController {
    fn default() -> Self {
        Self::new()
    }
}

impl DragThrowController {
    pub fn new() -> Self {
        Self {
            armed: false,
            dragging: false,
            pointer_kind: PointerKind::Mouse,
            long_press_eligible: false,
            touch_swipe_mode: false,
            pending_swipe: TouchSwipeAction::None,
            press_cursor: POINT::default(),
            press_win_x: 0,
            press_win_y: 0,
            press_at: Instant::now(),
            samples: Vec::with_capacity(16),
            pending_win_pos: None,
            throwing: false,
            throw_body: ThrowBody::default(),
            throw_work: PixelRect::default(),
            throw_half_w: 0.0,
            throw_half_h: 0.0,
            throw_offset_x: 0.0,
            throw_offset_y: 0.0,
            gliding: false,
            glide_from_x: 0.0,
            glide_from_y: 0.0,
            glide_to_x: 0.0,
            glide_to_y: 0.0,
            glide_elapsed: 0.0,
        }
    }

    pub fn is_armed(&self) -> bool {
        self.armed
    }

    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    pub fn is_moving(&self) -> bool {
        self.dragging || self.throwing || self.gliding
    }

    pub fn take_pending_pos(&mut self) -> Option<(i32, i32)> {
        self.pending_win_pos.take()
    }

    pub fn velocity_dip(&self, dpi_scale: f32) -> (f32, f32) {
        let dpi = dpi_scale.max(0.5);
        if self.dragging {
            let (vx, vy) = self.drag_velocity();
            return (vx / dpi, vy / dpi);
        }
        if self.throwing {
            return (self.throw_body.vx / dpi, self.throw_body.vy / dpi);
        }
        if self.gliding && self.glide_elapsed < 0.26 {
            return (
                (self.glide_to_x - self.glide_from_x) / (0.26 * dpi),
                (self.glide_to_y - self.glide_from_y) / (0.26 * dpi),
            );
        }
        (0.0, 0.0)
    }

    pub fn arm(
        &mut self,
        hwnd: HWND,
        kind: PointerKind,
        allow_long_press: bool,
        expanded: bool,
        mode: IslandMode,
    ) {
        let mut cursor = POINT::default();
        let mut rc = RECT::default();
        unsafe {
            if GetCursorPos(&mut cursor).is_err() || GetWindowRect(hwnd, &mut rc).is_err() {
                return;
            }
            SetCapture(hwnd);
        }
        self.armed = true;
        self.dragging = false;
        self.throwing = false;
        self.gliding = false;
        self.pending_win_pos = None;
        self.pointer_kind = kind;
        self.long_press_eligible = allow_long_press;
        self.pending_swipe = TouchSwipeAction::None;
        self.touch_swipe_mode = kind == PointerKind::Touch && expanded;
        let _ = mode;
        self.press_cursor = cursor;
        self.press_win_x = rc.left;
        self.press_win_y = rc.top;
        self.press_at = Instant::now();
        self.samples.clear();
        self.samples.push(DragSample { x: cursor.x, y: cursor.y, t: 0.0 });
    }

    pub fn cancel_arm(&mut self) {
        if self.armed && !self.dragging {
            self.armed = false;
            self.long_press_eligible = false;
            self.touch_swipe_mode = false;
            self.pending_swipe = TouchSwipeAction::None;
            self.pending_win_pos = None;
            unsafe {
                let _ = ReleaseCapture();
            }
        }
    }

    pub fn check_long_press(&mut self, dpi_scale: f32) -> bool {
        if !self.armed || self.dragging || !self.long_press_eligible || self.pending_swipe != TouchSwipeAction::None {
            return false;
        }
        if (self.press_at.elapsed().as_millis() as u64) < TouchPolicy::LONG_PRESS_MS {
            return false;
        }
        let mut cursor = POINT::default();
        if unsafe { GetCursorPos(&mut cursor).is_ok() } {
            let threshold = TouchPolicy::drag_threshold_pixels(self.pointer_kind, dpi_scale);
            let dx = (cursor.x - self.press_cursor.x) as f32;
            let dy = (cursor.y - self.press_cursor.y) as f32;
            if dx * dx + dy * dy >= threshold * threshold {
                return false;
            }
        }
        self.armed = false;
        self.dragging = false;
        self.long_press_eligible = false;
        self.touch_swipe_mode = false;
        unsafe {
            let _ = ReleaseCapture();
        }
        true
    }

    /// Updates drag target position without calling `SetWindowPos` out-of-band.
    pub fn on_move(&mut self, anchor: DockAnchor, mode: IslandMode, dpi_scale: f32) {
        if !self.armed {
            return;
        }
        let mut cursor = POINT::default();
        if unsafe { GetCursorPos(&mut cursor).is_err() } {
            return;
        }
        let dx = cursor.x - self.press_cursor.x;
        let dy = cursor.y - self.press_cursor.y;
        let dpi = dpi_scale.max(0.5);
        let threshold = TouchPolicy::drag_threshold_pixels(self.pointer_kind, dpi);
        let elapsed = self.press_at.elapsed().as_secs_f32();

        if !self.dragging {
            if self.touch_swipe_mode {
                let dx_dip = dx as f32 / dpi;
                let dy_dip = dy as f32 / dpi;
                let swipe = TouchPolicy::classify_expanded_swipe(anchor, mode, dx_dip, dy_dip, elapsed);
                if swipe != TouchSwipeAction::None {
                    self.pending_swipe = swipe;
                    self.long_press_eligible = false;
                    return;
                }
                if self.pending_swipe != TouchSwipeAction::None {
                    return;
                }
                if elapsed < 0.36 && is_potential_swipe_dir(anchor, mode, dx_dip, dy_dip) {
                    return;
                }
            }
            if ((dx * dx + dy * dy) as f32) < threshold * threshold {
                return;
            }
            self.long_press_eligible = false;
            self.dragging = true;
        }

        self.pending_win_pos = Some((self.press_win_x + dx, self.press_win_y + dy));
        self.samples.push(DragSample { x: cursor.x, y: cursor.y, t: elapsed });
        while self.samples.len() > 2 && elapsed - self.samples[0].t > 0.30 {
            self.samples.remove(0);
        }
    }

    pub fn finish(
        &mut self,
        cur_win_origin: (i32, i32),
        win_size_px: (i32, i32),
        pill_center_offset_px: (f32, f32),
        pill_half_px: (f32, f32),
        monitors: &[MonitorDesc],
    ) -> DragFinish {
        if !self.armed {
            return DragFinish::None;
        }
        let dragged = self.dragging;
        let swipe = self.pending_swipe;
        let latest_origin = self.pending_win_pos.take().unwrap_or(cur_win_origin);
        self.armed = false;
        self.dragging = false;
        self.long_press_eligible = false;
        self.touch_swipe_mode = false;
        self.pending_swipe = TouchSwipeAction::None;
        unsafe {
            let _ = ReleaseCapture();
        }

        if swipe != TouchSwipeAction::None {
            return DragFinish::Swipe(swipe);
        }
        if !dragged {
            return DragFinish::Click;
        }

        let (vx, vy) = self.drag_velocity();
        if ThrowBody::should_launch(vx, vy)
            && self.begin_throw(latest_origin, vx, vy, pill_center_offset_px, pill_half_px, monitors)
        {
            return DragFinish::None;
        }
        self.snap_from_origin(latest_origin, win_size_px, pill_center_offset_px, monitors)
    }

    /// Steps glide/throw physics and returns `(next_window_origin, optional_snap_result)`.
    pub fn step_motion(
        &mut self,
        dt: f32,
        win_size_px: (i32, i32),
        pill_center_offset_px: (f32, f32),
        monitors: &[MonitorDesc],
    ) -> (Option<(i32, i32)>, Option<(DockAnchor, Option<String>)>) {
        if self.gliding {
            self.glide_elapsed += dt;
            let t = (self.glide_elapsed / 0.24).clamp(0.0, 1.0);
            let eased = 1.0 - (1.0 - t).powi(3);
            let x = (self.glide_from_x + (self.glide_to_x - self.glide_from_x) * eased).round() as i32;
            let y = (self.glide_from_y + (self.glide_to_y - self.glide_from_y) * eased).round() as i32;
            if t >= 1.0 {
                self.gliding = false;
            }
            return (Some((x, y)), None);
        }

        if self.throwing {
            self.throw_body.step(dt, self.throw_work, self.throw_half_w, self.throw_half_h);
            let x = (self.throw_body.x - self.throw_offset_x).round() as i32;
            let y = (self.throw_body.y - self.throw_offset_y).round() as i32;
            if self.throw_body.is_settled() {
                self.throwing = false;
                if let DragFinish::Snapped { anchor, monitor_device } =
                    self.snap_from_origin((x, y), win_size_px, pill_center_offset_px, monitors)
                {
                    return (Some((x, y)), Some((anchor, monitor_device)));
                }
            }
            return (Some((x, y)), None);
        }
        (None, None)
    }

    pub fn begin_glide(&mut self, from_x: i32, from_y: i32, to_x: i32, to_y: i32) {
        if from_x == to_x && from_y == to_y {
            return;
        }
        self.gliding = true;
        self.glide_from_x = from_x as f32;
        self.glide_from_y = from_y as f32;
        self.glide_to_x = to_x as f32;
        self.glide_to_y = to_y as f32;
        self.glide_elapsed = 0.0;
    }

    fn begin_throw(
        &mut self,
        origin: (i32, i32),
        vx: f32,
        vy: f32,
        pill_center_offset_px: (f32, f32),
        pill_half_px: (f32, f32),
        monitors: &[MonitorDesc],
    ) -> bool {
        let cx = origin.0 as f32 + pill_center_offset_px.0;
        let cy = origin.1 as f32 + pill_center_offset_px.1;
        let Some(mon) = monitor_at(monitors, cx as i32, cy as i32) else {
            return false;
        };
        self.throw_work = mon.work;
        self.throw_half_w = pill_half_px.0.max(8.0);
        self.throw_half_h = pill_half_px.1.max(8.0);
        self.throw_offset_x = pill_center_offset_px.0;
        self.throw_offset_y = pill_center_offset_px.1;
        self.throw_body = ThrowBody { x: cx, y: cy, vx, vy };
        self.throwing = true;
        true
    }

    fn snap_from_origin(
        &mut self,
        origin: (i32, i32),
        win_size_px: (i32, i32),
        pill_center_offset_px: (f32, f32),
        monitors: &[MonitorDesc],
    ) -> DragFinish {
        let cx = (origin.0 as f32 + pill_center_offset_px.0).round() as i32;
        let cy = (origin.1 as f32 + pill_center_offset_px.1).round() as i32;
        let Some(mon) = monitor_at(monitors, cx, cy) else {
            return DragFinish::None;
        };
        let inset = (52.0 * mon.dpi_scale()).round() as i32;
        let anchor = nearest_anchor(cx, cy, mon.work, inset);
        let target_rect = place_window(anchor, mon.work, win_size_px.0, win_size_px.1);
        self.begin_glide(origin.0, origin.1, target_rect.x, target_rect.y);
        DragFinish::Snapped {
            anchor,
            monitor_device: if mon.is_primary {
                None
            } else {
                Some(mon.device_name.clone())
            },
        }
    }

    fn drag_velocity(&self) -> (f32, f32) {
        if self.samples.len() < 2 {
            return (0.0, 0.0);
        }
        let first = self.samples[0];
        let last = *self.samples.last().unwrap();
        let dt = (last.t - first.t).max(0.016);
        ((last.x - first.x) as f32 / dt, (last.y - first.y) as f32 / dt)
    }
}

fn is_potential_swipe_dir(anchor: DockAnchor, mode: IslandMode, dx: f32, dy: f32) -> bool {
    if dx * dx + dy * dy > 72.0 * 72.0 {
        return false;
    }
    let toward = match anchor {
        DockAnchor::TopLeft | DockAnchor::TopCenter | DockAnchor::TopRight => dy < -6.0 && dy.abs() > dx.abs(),
        DockAnchor::BottomLeft | DockAnchor::BottomCenter | DockAnchor::BottomRight => dy > 6.0 && dy.abs() > dx.abs(),
        DockAnchor::LeftCenter => dx < -6.0 && dx.abs() > dy.abs(),
        DockAnchor::RightCenter => dx > 6.0 && dx.abs() > dy.abs(),
    };
    toward || (mode == IslandMode::Media && dx.abs() > 8.0 && dx.abs() > dy.abs() * 1.4)
}
