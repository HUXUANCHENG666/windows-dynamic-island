use serde::{Deserialize, Serialize};

/// User-selected performance tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PerformanceProfile {
    #[default]
    Auto,
    #[serde(alias = "powersave")]
    Eco,
    Balanced,
    Quality,
}

impl PerformanceProfile {
    pub fn from_setting(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "eco" | "powersave" => Self::Eco,
            "balanced" => Self::Balanced,
            "quality" => Self::Quality,
            _ => Self::Auto,
        }
    }

    pub fn to_setting(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Eco => "powersave",
            Self::Balanced => "balanced",
            Self::Quality => "quality",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectivePowerTier {
    /// Lowest power: 30fps cap, minimal/lazy desktop capture, no continuous idle glow wakes.
    Eco,
    /// Integrated GPU sweet spot: 60fps animations, 12Hz dirty-checked frosted backdrop.
    Balanced,
    /// Discrete GPU on AC: high refresh animations, 30Hz zero-copy liquid refraction.
    Quality,
}

/// Hardware + OS power telemetry sampled without allocation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PowerEnvironment {
    pub on_battery: bool,
    pub windows_power_saver: bool,
    pub integrated_gpu: bool,
    pub software_adapter: bool,
}

/// Concrete frame, capture, and polling budgets derived from `PowerGovernor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PowerBudget {
    pub tier: EffectivePowerTier,
    pub anim_interval_ms: u32,
    pub backdrop_interval_ms: u32,
    pub backdrop_max_dim: u32,
    pub allow_continuous_edge_glow: bool,
    pub sysmon_interval_ms: u32,
    pub disable_live_refraction_warp: bool,
}

/// Adaptive power governor designed specifically for low-end laptops, tablets, and battery endurance.
pub struct PowerGovernor;

impl PowerGovernor {
    /// Classifies DXGI adapter vendor + dedicated VRAM into iGPU / software renderer.
    pub fn classify_gpu(vendor_id: u32, dedicated_vram_mb: u64, is_software: bool) -> (bool, bool) {
        if is_software || vendor_id == 0x1414 {
            return (true, true);
        }
        // Intel iGPU (0x8086) or low-VRAM AMD/Qualcomm integrated graphics (< 1024 MB dedicated VRAM)
        let integrated = vendor_id == 0x8086
            || vendor_id == 0x5143
            || (vendor_id == 0x1002 && dedicated_vram_mb < 1024)
            || dedicated_vram_mb < 512;
        (integrated, false)
    }

    pub fn resolve(profile: PerformanceProfile, env: PowerEnvironment) -> PowerBudget {
        let tier = match profile {
            PerformanceProfile::Eco => EffectivePowerTier::Eco,
            PerformanceProfile::Balanced => EffectivePowerTier::Balanced,
            PerformanceProfile::Quality => EffectivePowerTier::Quality,
            PerformanceProfile::Auto => {
                if env.software_adapter || env.windows_power_saver || (env.on_battery && env.integrated_gpu) {
                    EffectivePowerTier::Eco
                } else if env.integrated_gpu || env.on_battery {
                    EffectivePowerTier::Balanced
                } else {
                    EffectivePowerTier::Quality
                }
            }
        };

        match tier {
            EffectivePowerTier::Eco => PowerBudget {
                tier,
                anim_interval_ms: 33, // 30 FPS cap
                backdrop_interval_ms: 250, // <= 4 Hz only when desktop dirty
                backdrop_max_dim: 224,
                allow_continuous_edge_glow: false, // zero wakeups when static
                sysmon_interval_ms: 2000,
                disable_live_refraction_warp: true,
            },
            EffectivePowerTier::Balanced => PowerBudget {
                tier,
                anim_interval_ms: 16, // 60 FPS smooth springs
                backdrop_interval_ms: 83, // ~12 Hz dirty-checked
                backdrop_max_dim: 320,
                allow_continuous_edge_glow: true,
                sysmon_interval_ms: 1000,
                disable_live_refraction_warp: false,
            },
            EffectivePowerTier::Quality => PowerBudget {
                tier,
                anim_interval_ms: 11, // ~90 FPS on high-refresh displays
                backdrop_interval_ms: 33, // 30 Hz GPU zero-copy
                backdrop_max_dim: 480,
                allow_continuous_edge_glow: true,
                sysmon_interval_ms: 1000,
                disable_live_refraction_warp: false,
            },
        }
    }

    /// Computes exact OS sleep duration (in milliseconds) for `MsgWaitForMultipleObjectsEx`.
    /// Returns `None` for INFINITE sleep (true 0.0% CPU, 0 timer wakeups/sec!).
    pub fn next_wake_ms(
        budget: PowerBudget,
        animating: bool,
        media_wave_active: bool,
        edge_glow_active: bool,
        translucent_visible: bool,
        clock_visible: bool,
        sysmon_visible: bool,
        timer_running: bool,
        next_director_deadline_ms: Option<u32>,
    ) -> Option<u32> {
        let mut wake: Option<u32> = next_director_deadline_ms;
        let mut clamp = |ms: u32| {
            wake = Some(match wake {
                Some(cur) => cur.min(ms),
                None => ms,
            });
        };

        if animating {
            clamp(budget.anim_interval_ms);
            return wake;
        }

        if media_wave_active {
            clamp(if budget.tier == EffectivePowerTier::Eco { 120 } else { 50 });
        }

        if edge_glow_active && budget.allow_continuous_edge_glow {
            clamp(if budget.tier == EffectivePowerTier::Balanced { 48 } else { 33 });
        }

        if translucent_visible {
            // In Eco mode, translucent backdrop refreshes lazily on 250ms cadence (skipped if unchanged).
            clamp(budget.backdrop_interval_ms);
        }

        if timer_running {
            clamp(100);
        }

        if sysmon_visible {
            clamp(budget.sysmon_interval_ms);
        } else if clock_visible {
            clamp(1000);
        }

        wake
    }
}
