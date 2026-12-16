use crate::layout::{AmbientKind, IslandMode};

const HOVER_EXPAND_DELAY_MS: u64 = 160;
const HOVER_COLLAPSE_DELAY_MS: u64 = 380;
const OCCLUDED_COLLAPSE_DELAY_MS: u64 = 220;
const QUEUE_MAX_AGE_MS: u64 = 3200;

/// Central deterministic state machine for what the Dynamic Island displays.
/// All timestamps are passed as monotonic milliseconds for zero-overhead deterministic testing.
#[derive(Debug, Clone)]
pub struct IslandDirector {
    pub ambient: AmbientKind,
    pub mode: IslandMode,
    pub expanded: bool,
    pub pointer_inside: bool,
    pub occluded: bool,
    pub shelf_open: bool,
    pub clipboard_open: bool,
    pub quick_menu_open: bool,
    pub translate_open: bool,
    pub live_translate_open: bool,
    pub camera_open: bool,
    pub touch_session: bool,
    pub prefer_idle_home: bool,
    pub file_drag_hover: bool,

    notice: Option<IslandMode>,
    notice_until_ms: u64,
    queued: Option<(IslandMode, u64, u64)>,
    expand_at_ms: Option<u64>,
    collapse_at_ms: Option<u64>,
}

impl Default for IslandDirector {
    fn default() -> Self {
        Self::new()
    }
}

impl IslandDirector {
    pub fn new() -> Self {
        Self {
            ambient: AmbientKind::Idle,
            mode: IslandMode::Idle,
            expanded: false,
            pointer_inside: false,
            occluded: false,
            shelf_open: false,
            clipboard_open: false,
            quick_menu_open: false,
            translate_open: false,
            live_translate_open: false,
            camera_open: false,
            touch_session: false,
            prefer_idle_home: false,
            file_drag_hover: false,
            notice: None,
            notice_until_ms: 0,
            queued: None,
            expand_at_ms: None,
            collapse_at_ms: None,
        }
    }

    pub fn show_as_dot(&self) -> bool {
        self.occluded && !self.expanded
    }

    pub fn can_toggle_home_view(&self) -> bool {
        self.expanded
            && self.notice.is_none()
            && self.ambient != AmbientKind::Idle
            && matches!(self.mode, IslandMode::Idle | IslandMode::Media | IslandMode::Timer)
    }

    pub fn map_ambient(kind: AmbientKind) -> IslandMode {
        match kind {
            AmbientKind::Media => IslandMode::Media,
            AmbientKind::Timer => IslandMode::Timer,
            AmbientKind::Idle => IslandMode::Idle,
        }
    }

    fn effective_ambient_mode(&self) -> IslandMode {
        if self.prefer_idle_home {
            IslandMode::Idle
        } else {
            Self::map_ambient(self.ambient)
        }
    }

    /// Returns milliseconds until the next scheduled state transition, or `None` if fully idle.
    pub fn next_deadline_ms(&self, now_ms: u64) -> Option<u32> {
        let mut best: Option<u64> = None;
        let mut consider = |t: u64| {
            let rem = t.saturating_sub(now_ms).max(1);
            best = Some(match best {
                Some(b) => b.min(rem),
                None => rem,
            });
        };
        if let Some(t) = self.expand_at_ms {
            consider(t);
        }
        if let Some(t) = self.collapse_at_ms {
            consider(t);
        }
        if self.notice.is_some() {
            consider(self.notice_until_ms);
        }
        best.map(|v| v.min(u32::MAX as u64) as u32)
    }

    pub fn has_sticky_panel(&self) -> bool {
        self.shelf_open
            || self.clipboard_open
            || self.quick_menu_open
            || self.translate_open
            || self.live_translate_open
            || self.camera_open
    }

    pub fn set_ambient(&mut self, ambient: AmbientKind) {
        let changed = self.ambient != ambient;
        self.ambient = ambient;
        if changed {
            self.prefer_idle_home = false;
        }
        if self.notice.is_none() && !self.has_sticky_panel() {
            self.mode = self.effective_ambient_mode();
        }
    }

    pub fn toggle_home_view(&mut self) -> bool {
        if !self.can_toggle_home_view() {
            return false;
        }
        if matches!(self.mode, IslandMode::Media | IslandMode::Timer) {
            self.prefer_idle_home = true;
            self.mode = IslandMode::Idle;
        } else if self.mode == IslandMode::Idle && self.prefer_idle_home {
            self.prefer_idle_home = false;
            self.mode = Self::map_ambient(self.ambient);
        } else {
            return false;
        }
        self.expanded = true;
        self.expand_at_ms = None;
        self.collapse_at_ms = None;
        true
    }

    pub fn clear_home_preference(&mut self) {
        if !self.prefer_idle_home {
            return;
        }
        self.prefer_idle_home = false;
        if self.notice.is_none() && self.mode == IslandMode::Idle && !self.has_sticky_panel() {
            self.mode = Self::map_ambient(self.ambient);
        }
    }

    pub fn notify_playback_changed(&mut self) {
        if self.ambient == AmbientKind::Media {
            self.clear_home_preference();
        }
    }

    pub fn set_occluded(&mut self, occluded: bool) {
        if self.occluded == occluded {
            return;
        }
        self.occluded = occluded;
        if !occluded || self.notice.is_some() || self.file_drag_hover || self.quick_menu_open {
            return;
        }
        self.shelf_open = false;
        self.clipboard_open = false;
        self.translate_open = false;
        self.camera_open = false;
        self.touch_session = false;
        if self.live_translate_open {
            // Keep live translate state active unless explicitly closed, but collapse pill when occluded.
            self.mode = IslandMode::LiveTranslate;
        } else {
            self.mode = self.effective_ambient_mode();
        }
        self.expanded = false;
        self.expand_at_ms = None;
        self.collapse_at_ms = None;
    }

    fn clear_panels(&mut self) {
        self.shelf_open = false;
        self.clipboard_open = false;
        self.quick_menu_open = false;
        self.translate_open = false;
        self.live_translate_open = false;
        self.camera_open = false;
    }

    pub fn set_translate(&mut self, open: bool) {
        if open {
            self.clear_panels();
            self.translate_open = true;
            self.notice = None;
            self.mode = IslandMode::Translate;
            self.expanded = true;
            self.expand_at_ms = None;
            self.collapse_at_ms = None;
            return;
        }
        self.translate_open = false;
        if self.mode != IslandMode::Translate {
            return;
        }
        self.mode = self.effective_ambient_mode();
        self.expand_at_ms = None;
        if self.occluded || !self.pointer_inside || self.touch_session {
            self.touch_session = false;
            self.expanded = false;
            self.collapse_at_ms = None;
        }
    }

    pub fn set_live_translate(&mut self, open: bool) {
        if open {
            self.clear_panels();
            self.live_translate_open = true;
            self.notice = None;
            self.mode = IslandMode::LiveTranslate;
            self.expanded = true;
            self.expand_at_ms = None;
            self.collapse_at_ms = None;
            return;
        }
        self.live_translate_open = false;
        if self.mode != IslandMode::LiveTranslate {
            return;
        }
        self.mode = self.effective_ambient_mode();
        self.expand_at_ms = None;
        if self.occluded || !self.pointer_inside || self.touch_session {
            self.touch_session = false;
            self.expanded = false;
            self.collapse_at_ms = None;
        }
    }

    pub fn set_camera(&mut self, open: bool) {
        if open {
            self.clear_panels();
            self.camera_open = true;
            self.notice = None;
            self.mode = IslandMode::Camera;
            self.expanded = true;
            self.expand_at_ms = None;
            self.collapse_at_ms = None;
            return;
        }
        self.camera_open = false;
        if self.mode != IslandMode::Camera {
            return;
        }
        self.mode = self.effective_ambient_mode();
        self.expand_at_ms = None;
        if self.occluded || !self.pointer_inside || self.touch_session {
            self.touch_session = false;
            self.expanded = false;
            self.collapse_at_ms = None;
        }
    }

    pub fn set_shelf(&mut self, open: bool) {
        if open {
            self.clear_panels();
            self.shelf_open = true;
            self.notice = None;
            self.mode = IslandMode::Shelf;
            self.expanded = true;
            self.expand_at_ms = None;
            self.collapse_at_ms = None;
            return;
        }
        self.shelf_open = false;
        self.file_drag_hover = false;
        if self.mode != IslandMode::Shelf {
            return;
        }
        self.mode = self.effective_ambient_mode();
        self.expand_at_ms = None;
        if self.occluded || !self.pointer_inside || self.touch_session {
            self.touch_session = false;
            self.expanded = false;
            self.collapse_at_ms = None;
        }
    }

    pub fn set_file_drag_hover(&mut self, hovering: bool, now_ms: u64) {
        self.file_drag_hover = hovering;
        if hovering {
            self.set_shelf(true);
            return;
        }
        if self.shelf_open && !self.pointer_inside {
            self.collapse_at_ms = Some(now_ms + self.leave_delay_ms());
        }
    }

    pub fn set_clipboard_history(&mut self, open: bool) {
        if open {
            self.clear_panels();
            self.clipboard_open = true;
            self.notice = None;
            self.mode = IslandMode::ClipboardHistory;
            self.expanded = true;
            self.expand_at_ms = None;
            self.collapse_at_ms = None;
            return;
        }
        self.clipboard_open = false;
        if self.mode != IslandMode::ClipboardHistory {
            return;
        }
        self.mode = self.effective_ambient_mode();
        self.expand_at_ms = None;
        if self.occluded || !self.pointer_inside || self.touch_session {
            self.touch_session = false;
            self.expanded = false;
            self.collapse_at_ms = None;
        }
    }

    pub fn set_quick_menu(&mut self, open: bool, collapse: bool) {
        if open {
            self.clear_panels();
            self.quick_menu_open = true;
            self.notice = None;
            self.mode = IslandMode::QuickMenu;
            self.expanded = true;
            self.expand_at_ms = None;
            self.collapse_at_ms = None;
            return;
        }
        self.quick_menu_open = false;
        if self.mode != IslandMode::QuickMenu {
            return;
        }
        self.mode = self.effective_ambient_mode();
        self.expand_at_ms = None;
        if collapse || self.occluded || !self.pointer_inside || self.touch_session {
            self.touch_session = false;
            self.expanded = false;
            self.collapse_at_ms = None;
        }
    }

    pub fn toggle_quick_menu(&mut self, from_touch: bool) {
        if self.quick_menu_open && self.mode == IslandMode::QuickMenu {
            self.set_quick_menu(false, true);
            return;
        }
        if from_touch {
            self.touch_session = true;
        }
        self.set_quick_menu(true, false);
    }

    pub fn pointer_entered(&mut self, now_ms: u64) {
        self.touch_session = false;
        self.pointer_inside = true;
        if self.occluded && !self.expanded {
            return;
        }
        self.collapse_at_ms = None;
        if self.occluded {
            return;
        }
        if !self.expanded && self.expand_at_ms.is_none() {
            self.expand_at_ms = Some(now_ms + HOVER_EXPAND_DELAY_MS);
        }
    }

    pub fn pointer_exited(&mut self, now_ms: u64) {
        self.pointer_inside = false;
        self.expand_at_ms = None;
        if self.quick_menu_open
            || self.shelf_open
            || self.translate_open
            || self.live_translate_open
            || self.camera_open
            || self.file_drag_hover
            || !self.expanded
        {
            self.collapse_at_ms = None;
            return;
        }
        self.collapse_at_ms = Some(now_ms + self.leave_delay_ms());
    }

    pub fn click(&mut self) {
        if self.occluded && !self.expanded {
            self.set_quick_menu(true, false);
            return;
        }
        self.pointer_inside = true;
        self.expand_at_ms = None;
        self.collapse_at_ms = None;
        self.expanded = true;
    }

    pub fn tap(&mut self) {
        if self.occluded && !self.expanded {
            self.touch_session = true;
            self.set_quick_menu(true, false);
            return;
        }
        self.expand_at_ms = None;
        self.collapse_at_ms = None;
        if !self.expanded {
            self.touch_session = true;
            self.expanded = true;
            return;
        }
        if self.mode == IslandMode::QuickMenu {
            self.set_quick_menu(false, true);
        } else if matches!(self.mode, IslandMode::Idle | IslandMode::Media | IslandMode::Timer) {
            self.collapse_now();
        }
    }

    pub fn collapse_now(&mut self) {
        self.touch_session = false;
        self.pointer_inside = false;
        self.expand_at_ms = None;
        self.collapse_at_ms = None;
        self.clear_panels();
        self.file_drag_hover = false;
        self.notice = None;
        self.mode = self.effective_ambient_mode();
        self.expanded = false;
    }

    pub fn push_notice(&mut self, mode: IslandMode, now_ms: u64, hold_ms: Option<u64>) {
        let hold = hold_ms.unwrap_or_else(|| match mode {
            IslandMode::Volume => 1700,
            IslandMode::Battery => 2600,
            _ => 3400,
        });

        if self.notice == Some(mode) {
            self.notice_until_ms = now_ms + hold;
            return;
        }

        let interacting = !self.occluded
            && self.pointer_inside
            && self.expanded
            && self.notice.is_none()
            && matches!(self.mode, IslandMode::Media | IslandMode::Timer | IslandMode::Idle);
        if interacting {
            self.queued = Some((mode, now_ms, hold));
            return;
        }
        self.present_notice(mode, now_ms, hold);
    }

    pub fn tick(&mut self, now_ms: u64) {
        if let Some(t) = self.expand_at_ms {
            if now_ms >= t {
                self.expand_at_ms = None;
                if self.pointer_inside {
                    self.expanded = true;
                }
            }
        }

        if self.notice.is_some() && now_ms >= self.notice_until_ms {
            self.end_notice(now_ms);
        }

        if self.shelf_open
            || self.quick_menu_open
            || self.translate_open
            || self.live_translate_open
            || self.camera_open
            || self.file_drag_hover
        {
            self.collapse_at_ms = None;
        }

        if let Some(t) = self.collapse_at_ms {
            if now_ms >= t && !self.pointer_inside {
                self.collapse_at_ms = None;
                if self.notice.is_some() {
                    self.end_notice(now_ms);
                    return;
                }
                self.clipboard_open = false;
                self.quick_menu_open = false;
                self.touch_session = false;
                self.mode = self.effective_ambient_mode();
                self.expanded = false;
                self.promote_queue(now_ms);
            }
        }
    }

    fn present_notice(&mut self, mode: IslandMode, now_ms: u64, hold_ms: u64) {
        self.notice = Some(mode);
        self.notice_until_ms = now_ms + hold_ms;
        self.mode = mode;
        self.expanded = true;
        self.expand_at_ms = None;
        self.collapse_at_ms = None;
    }

    fn end_notice(&mut self, now_ms: u64) {
        self.notice = None;
        if self.quick_menu_open {
            self.mode = IslandMode::QuickMenu;
            self.expanded = true;
            return;
        }
        if self.live_translate_open {
            self.mode = IslandMode::LiveTranslate;
            self.expanded = true;
            return;
        }
        if self.camera_open {
            self.mode = IslandMode::Camera;
            self.expanded = true;
            return;
        }
        if self.translate_open {
            self.mode = IslandMode::Translate;
            self.expanded = true;
            return;
        }
        if self.shelf_open {
            self.mode = IslandMode::Shelf;
            self.expanded = true;
            return;
        }
        if self.clipboard_open && !self.occluded && self.pointer_inside {
            self.mode = IslandMode::ClipboardHistory;
            self.expanded = true;
            return;
        }
        self.clipboard_open = false;
        self.mode = self.effective_ambient_mode();
        if self.occluded || !self.pointer_inside {
            self.expanded = false;
            self.collapse_at_ms = None;
            self.promote_queue(now_ms);
        } else {
            self.expanded = true;
        }
    }

    fn promote_queue(&mut self, now_ms: u64) {
        if let Some((mode, queued_at, hold)) = self.queued.take() {
            if now_ms.saturating_sub(queued_at) <= QUEUE_MAX_AGE_MS {
                self.present_notice(mode, now_ms, hold);
            }
        }
    }

    fn leave_delay_ms(&self) -> u64 {
        if self.occluded {
            OCCLUDED_COLLAPSE_DELAY_MS
        } else {
            HOVER_COLLAPSE_DELAY_MS
        }
    }
}
