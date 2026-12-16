use crate::media::RgbColor;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeGlowKind {
    None,
    FileDrop,
    Charging,
    LowBattery,
    FocusTimer,
    MediaAccent,
}

#[derive(Debug, Clone, Copy)]
pub struct EdgeGlowSample {
    pub kind: EdgeGlowKind,
    pub color: RgbColor,
    pub opacity: f32,
    pub sweep_angle_deg: f32,
}

pub struct GlowPolicy;

impl GlowPolicy {
    pub const FILE_DROP: RgbColor = RgbColor::new(0x63, 0xD2, 0xFF);
    pub const CHARGING: RgbColor = RgbColor::new(0x34, 0xD3, 0x99);
    pub const LOW_BATTERY: RgbColor = RgbColor::new(0xF5, 0x9E, 0x0B);
    pub const FOCUS_TIMER: RgbColor = RgbColor::new(0xFB, 0x92, 0x3C);

    pub fn choose(
        file_drag_hover: bool,
        charging_pulse: bool,
        low_battery: bool,
        focus_timer_running: bool,
        media_playing: bool,
    ) -> EdgeGlowKind {
        if file_drag_hover {
            EdgeGlowKind::FileDrop
        } else if charging_pulse {
            EdgeGlowKind::Charging
        } else if low_battery {
            EdgeGlowKind::LowBattery
        } else if focus_timer_running {
            EdgeGlowKind::FocusTimer
        } else if media_playing {
            EdgeGlowKind::MediaAccent
        } else {
            EdgeGlowKind::None
        }
    }

    pub fn sample(kind: EdgeGlowKind, phase_secs: f32, media_accent: RgbColor) -> EdgeGlowSample {
        if kind == EdgeGlowKind::None {
            return EdgeGlowSample {
                kind,
                color: RgbColor::DEFAULT_ACCENT,
                opacity: 0.0,
                sweep_angle_deg: 0.0,
            };
        }
        let speed = match kind {
            EdgeGlowKind::FileDrop => 5.2,
            EdgeGlowKind::LowBattery => 3.8,
            EdgeGlowKind::Charging => 3.2,
            EdgeGlowKind::FocusTimer => 1.8,
            _ => 1.4,
        };
        let wave = 0.5 + 0.5 * (phase_secs * speed).sin();
        let opacity = match kind {
            EdgeGlowKind::FileDrop => 0.65 + 0.30 * wave,
            EdgeGlowKind::Charging => 0.42 + 0.36 * wave,
            EdgeGlowKind::LowBattery => 0.40 + 0.38 * wave,
            EdgeGlowKind::FocusTimer => 0.28 + 0.26 * wave,
            EdgeGlowKind::MediaAccent => 0.22 + 0.18 * wave,
            EdgeGlowKind::None => 0.0,
        };
        let color = match kind {
            EdgeGlowKind::FileDrop => Self::FILE_DROP,
            EdgeGlowKind::Charging => Self::CHARGING,
            EdgeGlowKind::LowBattery => Self::LOW_BATTERY,
            EdgeGlowKind::FocusTimer => Self::FOCUS_TIMER,
            EdgeGlowKind::MediaAccent => media_accent,
            EdgeGlowKind::None => RgbColor::DEFAULT_ACCENT,
        };
        let sweep_angle_deg = (phase_secs * if kind == EdgeGlowKind::FileDrop { 130.0 } else { 48.0 }) % 360.0;
        EdgeGlowSample {
            kind,
            color,
            opacity,
            sweep_angle_deg,
        }
    }
}
