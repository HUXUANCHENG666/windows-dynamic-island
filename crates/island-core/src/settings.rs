use crate::power::PerformanceProfile;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IslandSkin {
    #[default]
    Default,
    Acrylic,
    Glass,
}

impl IslandSkin {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "acrylic" => Self::Acrylic,
            "glass" => Self::Glass,
            _ => Self::Default,
        }
    }

    pub fn as_setting(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Acrylic => "acrylic",
            Self::Glass => "glass",
        }
    }

    pub fn is_translucent(self) -> bool {
        matches!(self, Self::Acrylic | Self::Glass)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IdleCapsuleStyle {
    Minimal,
    #[default]
    Clock,
    Stats,
    ClockAndStats,
}

impl IdleCapsuleStyle {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "minimal" => Self::Minimal,
            "stats" => Self::Stats,
            "both" | "clockandstats" => Self::ClockAndStats,
            _ => Self::Clock,
        }
    }

    pub fn as_setting(self) -> &'static str {
        match self {
            Self::Minimal => "minimal",
            Self::Clock => "clock",
            Self::Stats => "stats",
            Self::ClockAndStats => "both",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IdleToolKind {
    Stopwatch,
    Focus,
    Shelf,
    Clipboard,
}

impl IdleToolKind {
    pub const DEFAULT_ORDER: [Self; 4] = [
        Self::Stopwatch,
        Self::Focus,
        Self::Shelf,
        Self::Clipboard,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Stopwatch => "stopwatch",
            Self::Focus => "focus",
            Self::Shelf => "shelf",
            Self::Clipboard => "clipboard",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Stopwatch => "秒表",
            Self::Focus => "专注",
            Self::Shelf => "暂存",
            Self::Clipboard => "剪贴板",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "stopwatch" => Some(Self::Stopwatch),
            "focus" => Some(Self::Focus),
            "shelf" => Some(Self::Shelf),
            "clipboard" => Some(Self::Clipboard),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdleToolSlot {
    pub kind: IdleToolKind,
    pub visible: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct TimerState {
    pub mode: String,
    pub countdown_minutes: f64,
    pub accumulated_seconds: f64,
    pub running_since_unix_ms: Option<i64>,
    pub completed: bool,
    pub pinned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MonitorDock {
    pub device_name: String,
    pub anchor: String,
}

fn default_true() -> bool {
    true
}
fn default_skin() -> String {
    "default".to_string()
}
fn default_perf() -> String {
    "auto".to_string()
}
fn default_idle_capsule() -> String {
    "clock".to_string()
}

/// JSON schema compatible with existing `%AppData%\DynamicIsland\settings.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub monitor_device_name: Option<String>,
    pub timer: TimerState,
    pub stealth: bool,
    pub hide_processes: Vec<String>,
    pub docks: Vec<MonitorDock>,
    #[serde(default = "default_skin")]
    pub island_skin: String,
    #[serde(default = "default_perf")]
    pub performance_mode: String,
    #[serde(default = "default_idle_capsule")]
    pub idle_capsule_style: String,
    #[serde(default = "default_true")]
    pub show_ambient_glow: bool,
    #[serde(default = "default_true")]
    pub show_edge_glow: bool,
    pub idle_tool_order: Option<Vec<String>>,
    pub hidden_idle_tools: Option<Vec<String>>,
    pub notification_center: bool,
    /// Preserves unknown fields from C# v2 settings.json (e.g. translation configs) untouched.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            monitor_device_name: None,
            timer: TimerState {
                mode: "stopwatch".to_string(),
                countdown_minutes: 25.0,
                ..Default::default()
            },
            stealth: false,
            hide_processes: Vec::new(),
            docks: Vec::new(),
            island_skin: default_skin(),
            performance_mode: default_perf(),
            idle_capsule_style: default_idle_capsule(),
            show_ambient_glow: true,
            show_edge_glow: true,
            idle_tool_order: None,
            hidden_idle_tools: None,
            notification_center: false,
            extra: BTreeMap::new(),
        }
    }
}

impl AppSettings {
    pub fn skin(&self) -> IslandSkin {
        IslandSkin::parse(&self.island_skin)
    }

    pub fn set_skin(&mut self, skin: IslandSkin) {
        self.island_skin = skin.as_setting().to_string();
    }

    pub fn performance(&self) -> PerformanceProfile {
        PerformanceProfile::from_setting(&self.performance_mode)
    }

    pub fn set_performance(&mut self, profile: PerformanceProfile) {
        self.performance_mode = profile.to_setting().to_string();
    }

    pub fn idle_capsule(&self) -> IdleCapsuleStyle {
        IdleCapsuleStyle::parse(&self.idle_capsule_style)
    }

    pub fn set_idle_capsule(&mut self, style: IdleCapsuleStyle) {
        self.idle_capsule_style = style.as_setting().to_string();
    }

    pub fn from_json(json: &str) -> Self {
        let mut s: Self = serde_json::from_str(json).unwrap_or_default();
        s.sanitize();
        s
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".to_string())
    }

    pub fn sanitize(&mut self) {
        self.island_skin = self.skin().as_setting().to_string();
        self.performance_mode = self.performance().to_setting().to_string();
        self.idle_capsule_style = self.idle_capsule().as_setting().to_string();
        IdleToolsPolicy::normalize(self);
    }
}

pub struct IdleToolsPolicy;

impl IdleToolsPolicy {
    pub fn normalize(settings: &mut AppSettings) -> Vec<IdleToolSlot> {
        let mut order = Vec::with_capacity(IdleToolKind::DEFAULT_ORDER.len());
        if let Some(saved) = &settings.idle_tool_order {
            for raw in saved {
                if let Some(kind) = IdleToolKind::parse(raw) {
                    if !order.contains(&kind) {
                        order.push(kind);
                    }
                }
            }
        }
        for kind in IdleToolKind::DEFAULT_ORDER {
            if !order.contains(&kind) {
                order.push(kind);
            }
        }

        let mut hidden = Vec::new();
        if let Some(saved_hidden) = &settings.hidden_idle_tools {
            for raw in saved_hidden {
                if let Some(kind) = IdleToolKind::parse(raw) {
                    if !hidden.contains(&kind) {
                        hidden.push(kind);
                    }
                }
            }
        }

        settings.idle_tool_order = Some(order.iter().map(|k| k.id().to_string()).collect());
        settings.hidden_idle_tools = Some(hidden.iter().map(|k| k.id().to_string()).collect());

        order
            .into_iter()
            .map(|kind| IdleToolSlot {
                kind,
                visible: !hidden.contains(&kind),
            })
            .collect()
    }

    pub fn visible_tools(settings: &mut AppSettings) -> Vec<IdleToolKind> {
        Self::normalize(settings)
            .into_iter()
            .filter(|s| s.visible)
            .map(|s| s.kind)
            .collect()
    }

    pub fn set_visible(settings: &mut AppSettings, kind: IdleToolKind, visible: bool) -> Vec<IdleToolSlot> {
        let slots = Self::normalize(settings);
        let mut hidden: Vec<IdleToolKind> = slots.iter().filter(|s| !s.visible).map(|s| s.kind).collect();
        if visible {
            hidden.retain(|k| *k != kind);
        } else if !hidden.contains(&kind) {
            hidden.push(kind);
        }
        settings.hidden_idle_tools = Some(hidden.iter().map(|k| k.id().to_string()).collect());
        Self::normalize(settings)
    }

    pub fn move_tool(settings: &mut AppSettings, kind: IdleToolKind, delta: isize) -> Vec<IdleToolSlot> {
        let slots = Self::normalize(settings);
        let mut order: Vec<IdleToolKind> = slots.iter().map(|s| s.kind).collect();
        if let Some(idx) = order.iter().position(|k| *k == kind) {
            let next = (idx as isize + delta).clamp(0, (order.len() - 1) as isize) as usize;
            if next != idx {
                let item = order.remove(idx);
                order.insert(next, item);
                settings.idle_tool_order = Some(order.iter().map(|k| k.id().to_string()).collect());
            }
        }
        Self::normalize(settings)
    }

    pub fn reset(settings: &mut AppSettings) -> Vec<IdleToolSlot> {
        settings.idle_tool_order = Some(IdleToolKind::DEFAULT_ORDER.iter().map(|k| k.id().to_string()).collect());
        settings.hidden_idle_tools = Some(Vec::new());
        Self::normalize(settings)
    }
}

pub fn normalize_process_name(raw: &str) -> String {
    let trimmed = raw.trim();
    let file = trimmed
        .rsplit(|c| c == '\\' || c == '/')
        .next()
        .unwrap_or(trimmed)
        .trim();
    let no_ext = file
        .strip_suffix(".exe")
        .or_else(|| file.strip_suffix(".EXE"))
        .unwrap_or(file);
    no_ext.trim().to_ascii_lowercase()
}

pub fn can_list_hide_process(normalized: &str) -> bool {
    !normalized.is_empty() && normalized != "dynamicisland" && normalized != "explorer"
}
