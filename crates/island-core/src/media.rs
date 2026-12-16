#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RgbColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl RgbColor {
    pub const DEFAULT_ACCENT: Self = Self { r: 0x74, g: 0xC6, b: 0xFF };

    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub fn lerp(self, to: Self, t: f32) -> Self {
        let k = t.clamp(0.0, 1.0);
        let ch = |a: u8, b: u8| -> u8 {
            ((a as f32) + ((b as f32) - (a as f32)) * k).round().clamp(0.0, 255.0) as u8
        };
        Self::new(ch(self.r, to.r), ch(self.g, to.g), ch(self.b, to.b))
    }

    pub fn as_f32_rgba(self, alpha: f32) -> (f32, f32, f32, f32) {
        (
            self.r as f32 / 255.0,
            self.g as f32 / 255.0,
            self.b as f32 / 255.0,
            alpha,
        )
    }
}

/// Extracts vivid dominant hue from an album art BGRA buffer while skipping neutral/dark/washed pixels.
pub fn extract_dominant_accent(bgra: &[u8], width: usize, height: usize, stride: usize) -> RgbColor {
    if width == 0 || height == 0 || stride < width * 4 || bgra.len() < stride * height {
        return RgbColor::DEFAULT_ACCENT;
    }

    let step_x = (width / 20).max(1);
    let step_y = (height / 20).max(1);
    let mut sum_r = 0.0f64;
    let mut sum_g = 0.0f64;
    let mut sum_b = 0.0f64;
    let mut sum_w = 0.0f64;

    let mut y = 0;
    while y < height {
        let mut x = 0;
        while x < width {
            let idx = y * stride + x * 4;
            let b = bgra[idx] as f64 / 255.0;
            let g = bgra[idx + 1] as f64 / 255.0;
            let r = bgra[idx + 2] as f64 / 255.0;
            let a = bgra[idx + 3] as f64 / 255.0;
            if a > 0.5 {
                let max_c = r.max(g).max(b);
                let min_c = r.min(g).min(b);
                let chroma = max_c - min_c;
                let luma = 0.299 * r + 0.587 * g + 0.114 * b;
                if luma > 0.12 && luma < 0.90 && chroma > 0.14 {
                    let sat = chroma / max_c.max(0.001);
                    let w = (sat * sat * (1.0 - (luma - 0.55).abs())).max(0.05);
                    sum_r += r * w;
                    sum_g += g * w;
                    sum_b += b * w;
                    sum_w += w;
                }
            }
            x += step_x;
        }
        y += step_y;
    }

    if sum_w <= 0.001 {
        return RgbColor::DEFAULT_ACCENT;
    }

    // Lift brightness gently so accents stay luminous on dark glass.
    let mut r = (sum_r / sum_w) as f32;
    let mut g = (sum_g / sum_w) as f32;
    let mut b = (sum_b / sum_w) as f32;
    let max_c = r.max(g).max(b).max(0.001);
    if max_c < 0.72 {
        let boost = 0.78 / max_c;
        r = (r * boost).min(1.0);
        g = (g * boost).min(1.0);
        b = (b * boost).min(1.0);
    }

    RgbColor::new(
        (r * 255.0).round().clamp(0.0, 255.0) as u8,
        (g * 255.0).round().clamp(0.0, 255.0) as u8,
        (b * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

#[derive(Debug, Clone, Default)]
pub struct NowPlaying {
    pub is_open: bool,
    pub is_playing: bool,
    pub title: String,
    pub artist: String,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub updated_at_ms: u64,
    pub session_index: usize,
    pub session_count: usize,
    pub accent: Option<RgbColor>,
}

impl NowPlaying {
    pub fn estimated_position_secs(&self, now_ms: u64) -> f64 {
        let base = self.position_secs.max(0.0);
        if !self.is_playing || self.updated_at_ms == 0 || now_ms <= self.updated_at_ms {
            return base.min(self.duration_secs.max(base));
        }
        let dt = (now_ms - self.updated_at_ms) as f64 / 1000.0;
        let est = base + dt;
        if self.duration_secs > 0.0 {
            est.min(self.duration_secs)
        } else {
            est
        }
    }

    pub fn progress_ratio(&self, now_ms: u64) -> f32 {
        if self.duration_secs <= 0.1 {
            return 0.0;
        }
        (self.estimated_position_secs(now_ms) / self.duration_secs).clamp(0.0, 1.0) as f32
    }
}

pub fn format_media_time(secs: f64) -> String {
    let total = secs.max(0.0) as u64;
    let m = total / 60;
    let s = total % 60;
    format!("{m}:{s:02}")
}
