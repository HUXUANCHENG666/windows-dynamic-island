/// 2D point in DIPs.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PointF {
    pub x: f32,
    pub y: f32,
}

impl PointF {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// Axis-aligned rectangle in DIPs.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.right() && py >= self.y && py <= self.bottom()
    }

    pub fn inset(self, pad: f32) -> Self {
        Self::new(
            self.x + pad,
            self.y + pad,
            (self.w - pad * 2.0).max(0.0),
            (self.h - pad * 2.0).max(0.0),
        )
    }
}

/// Physical pixel rectangle on desktop.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PixelRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl PixelRect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub const fn right(self) -> i32 {
        self.x + self.w
    }

    pub const fn bottom(self) -> i32 {
        self.y + self.h
    }

    pub const fn contains(self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }
}

/// Clamps corner radius so it never exceeds half the shorter edge.
pub fn safe_radius(w: f32, h: f32, r: f32) -> f32 {
    let max_r = 0.5 * w.min(h).max(0.0);
    r.clamp(0.0, max_r)
}

/// Snaps a DIP coordinate to the physical pixel grid for crisp edges.
pub fn snap_dip(value: f32, dpi_scale: f32) -> f32 {
    let scale = dpi_scale.max(0.5);
    (value * scale).round() / scale
}

/// O(1) signed distance to a rounded rectangle centered at `(rect.x + rect.w/2, rect.y + rect.h/2)`.
/// Negative = inside, 0 = on border, positive = outside.
pub fn rounded_rect_sdf(px: f32, py: f32, rect: RectF, radius: f32) -> f32 {
    let r = safe_radius(rect.w, rect.h, radius);
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    let bx = (rect.w * 0.5 - r).max(0.0);
    let by = (rect.h * 0.5 - r).max(0.0);
    let qx = (px - cx).abs() - bx;
    let qy = (py - cy).abs() - by;
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    outside + inside - r
}

/// O(1) hit-test against the pill including optional touch/hover hit slop.
pub fn hit_pill(px: f32, py: f32, pill: RectF, radius: f32, slop: f32) -> bool {
    rounded_rect_sdf(px, py, pill, radius) <= slop
}

/// Builds an Apple-style continuous superellipse (squircle) polygon inside `rect`.
/// `corner_n = 2.0` produces an exact circular capsule; `corner_n ≈ 4.2–4.5` produces
/// iOS/macOS continuous corners that morph smoothly from the compact capsule.
pub fn build_squircle(rect: RectF, radius: f32, corner_n: f32, steps: usize) -> Vec<PointF> {
    let w = rect.w.max(1.0);
    let h = rect.h.max(1.0);
    let n = corner_n.clamp(1.2, 8.0);
    let r = safe_radius(w, h, radius);
    if r < 0.75 || steps == 0 {
        return vec![
            PointF::new(rect.x, rect.y),
            PointF::new(rect.x + w, rect.y),
            PointF::new(rect.x + w, rect.y + h),
            PointF::new(rect.x, rect.y + h),
        ];
    }

    let exp = 2.0 / n;
    let mut pts = Vec::with_capacity(steps * 4 + 4);
    let push_pt = |pts: &mut Vec<PointF>, x: f32, y: f32| {
        if let Some(last) = pts.last() {
            let dx = last.x - x;
            let dy = last.y - y;
            if dx * dx + dy * dy < 0.04 {
                return;
            }
        }
        pts.push(PointF::new(x, y));
    };

    let corners = [
        (rect.x + w - r, rect.y + r, 0u8),         // top-right
        (rect.x + w - r, rect.y + h - r, 1u8),     // bottom-right
        (rect.x + r, rect.y + h - r, 2u8),         // bottom-left
        (rect.x + r, rect.y + r, 3u8),             // top-left
    ];

    for (cx, cy, q) in corners {
        for i in 0..=steps {
            let t = std::f32::consts::FRAC_PI_2 * (i as f32 / steps as f32);
            let u = t.cos().max(0.0).powf(exp);
            let v = t.sin().max(0.0).powf(exp);
            let (x, y) = match q {
                0 => (cx + r * v, cy - r * u),
                1 => (cx + r * u, cy + r * v),
                2 => (cx - r * v, cy + r * u),
                _ => (cx - r * u, cy - r * v),
            };
            push_pt(&mut pts, x, y);
        }
    }
    pts
}
