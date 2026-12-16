pub mod clipboard;
pub mod director;
pub mod geometry;
pub mod glow;
pub mod layout;
pub mod media;
pub mod power;
pub mod settings;
pub mod shelf;
pub mod spring;
pub mod stats;
pub mod timer;
pub mod touch;

#[cfg(test)]
mod tests {
    use crate::clipboard::ClipboardHistoryStore;
    use crate::director::IslandDirector;
    use crate::geometry::{build_squircle, hit_pill, safe_radius, RectF};
    use crate::glow::{EdgeGlowKind, GlowPolicy};
    use crate::layout::{nearest_anchor, AmbientKind, DockAnchor, IslandMetrics, IslandMode, IslandOrientation};
    use crate::media::{extract_dominant_accent, RgbColor};
    use crate::power::{EffectivePowerTier, PerformanceProfile, PowerEnvironment, PowerGovernor};
    use crate::settings::{AppSettings, IdleCapsuleStyle, IdleToolKind, IdleToolsPolicy, IslandSkin};
    use crate::shelf::{ShelfItem, ShelfStore};
    use crate::spring::{Spring, SpringConfig};
    use crate::stats::{format_compact_capsule, format_detailed_bar, format_rate, SystemSnapshot};
    use crate::timer::{IslandTimer, TimerMode};
    use crate::touch::{PointerKind, TouchPolicy, TouchSwipeAction};

    #[test]
    fn spring_settles_with_gentle_overshoot() {
        let mut s = Spring::new(SpringConfig::ISLAND, 0.0);
        s.target = 100.0;
        let mut peak = 0.0f32;
        for _ in 0..120 {
            s.step(1.0 / 60.0);
            peak = peak.max(s.value);
        }
        assert!(peak > 102.0 && peak < 109.0, "unexpected overshoot peak: {peak}");
        assert!(s.is_settled(0.2, 0.5));
    }

    #[test]
    fn power_governor_achieves_zero_cpu_sleep_and_battery_downgrade() {
        let eco = PowerGovernor::resolve(
            PerformanceProfile::Auto,
            PowerEnvironment {
                on_battery: true,
                windows_power_saver: false,
                integrated_gpu: true,
                software_adapter: false,
            },
        );
        assert_eq!(eco.tier, EffectivePowerTier::Eco);
        assert_eq!(eco.anim_interval_ms, 33);
        assert!(!eco.allow_continuous_edge_glow);

        // Minimal settled opaque pill -> INFINITE sleep (0% CPU, 0 wakeups/sec!)
        let wake = PowerGovernor::next_wake_ms(eco, false, false, false, false, false, false, false, None);
        assert_eq!(wake, None);

        // Animating -> 33ms on Eco
        let anim_wake = PowerGovernor::next_wake_ms(eco, true, false, false, false, false, false, false, None);
        assert_eq!(anim_wake, Some(33));

        // Discrete GPU on AC -> Quality
        let quality = PowerGovernor::resolve(
            PerformanceProfile::Auto,
            PowerEnvironment {
                on_battery: false,
                windows_power_saver: false,
                integrated_gpu: false,
                software_adapter: false,
            },
        );
        assert_eq!(quality.tier, EffectivePowerTier::Quality);
    }

    #[test]
    fn director_home_toggle_remembers_across_collapse_and_resets_on_playback_change() {
        let mut d = IslandDirector::new();
        d.set_ambient(AmbientKind::Media);
        d.click();
        assert_eq!(d.mode, IslandMode::Media);
        assert!(d.can_toggle_home_view());

        assert!(d.toggle_home_view());
        assert_eq!(d.mode, IslandMode::Idle);
        assert!(d.prefer_idle_home);

        // Collapse & re-expand remembers Idle home
        d.collapse_now();
        assert_eq!(d.mode, IslandMode::Idle);
        d.click();
        assert_eq!(d.mode, IslandMode::Idle);

        // Playback change restores Media
        d.notify_playback_changed();
        assert!(!d.prefer_idle_home);
        assert_eq!(d.mode, IslandMode::Media);
    }

    #[test]
    fn director_quick_menu_opens_even_in_stealth() {
        let mut d = IslandDirector::new();
        d.set_occluded(true);
        assert!(d.show_as_dot());
        d.toggle_quick_menu(true);
        assert!(d.quick_menu_open);
        assert_eq!(d.mode, IslandMode::QuickMenu);
        assert!(!d.show_as_dot());
        d.toggle_quick_menu(true);
        assert!(!d.quick_menu_open);
        assert!(d.show_as_dot());
    }

    #[test]
    fn touch_policy_classifies_input_swipes_and_double_clicks() {
        assert_eq!(TouchPolicy::classify_extra_info(0), PointerKind::Mouse);
        assert_eq!(TouchPolicy::classify_extra_info(0xFF51_5780), PointerKind::Touch);
        assert_eq!(TouchPolicy::classify_extra_info(0xFF51_5701), PointerKind::Pen);

        assert_eq!(
            TouchPolicy::classify_expanded_swipe(DockAnchor::TopCenter, IslandMode::Idle, 2.0, -40.0, 0.16),
            TouchSwipeAction::Collapse
        );
        assert_eq!(
            TouchPolicy::classify_expanded_swipe(DockAnchor::RightCenter, IslandMode::Media, 45.0, -2.0, 0.18),
            TouchSwipeAction::Collapse
        );
        assert_eq!(
            TouchPolicy::classify_expanded_swipe(DockAnchor::TopCenter, IslandMode::Media, -56.0, 3.0, 0.18),
            TouchSwipeAction::MediaNext
        );
        assert!(TouchPolicy::is_double_click(1000, 50.0, 50.0, 1250, 56.0, 55.0, 1.0));
        assert!(!TouchPolicy::is_double_click(1000, 50.0, 50.0, 1500, 50.0, 50.0, 1.0));
    }

    #[test]
    fn settings_and_idle_tools_roundtrip_and_reorder() {
        let mut s = AppSettings::default();
        s.set_skin(IslandSkin::Acrylic);
        s.set_idle_capsule(IdleCapsuleStyle::ClockAndStats);
        IdleToolsPolicy::set_visible(&mut s, IdleToolKind::Focus, false);
        IdleToolsPolicy::move_tool(&mut s, IdleToolKind::Clipboard, -3);

        let restored = AppSettings::from_json(&s.to_json());
        assert_eq!(restored.skin(), IslandSkin::Acrylic);
        assert_eq!(restored.idle_capsule(), IdleCapsuleStyle::ClockAndStats);

        let mut restored = restored;
        let vis = IdleToolsPolicy::visible_tools(&mut restored);
        assert_eq!(vis, vec![IdleToolKind::Clipboard, IdleToolKind::Stopwatch, IdleToolKind::Shelf]);

        // Preserves unknown v2 fields untouched across round-trip serialization
        let legacy_json = r#"{"islandSkin":"glass","translateApi":"custom","liveTranslateWidth":910}"#;
        let parsed = AppSettings::from_json(legacy_json);
        let saved = parsed.to_json();
        assert!(saved.contains("\"translateApi\": \"custom\""));
        assert!(saved.contains("\"liveTranslateWidth\": 910"));
    }

    #[test]
    fn shelf_clipboard_stats_accent_timer_and_glow_work() {
        let mut shelf = ShelfStore::default();
        shelf.add_range([
            ShelfItem { full_path: r"C:\a.png".into(), name: "a.png".into(), size_bytes: 1536, is_dir: false },
            ShelfItem { full_path: r"c:\A.PNG".into(), name: "a.png".into(), size_bytes: 1536, is_dir: false },
        ]);
        assert_eq!(shelf.len(), 1);
        assert_eq!(ShelfStore::format_size(1536, false), "1.5 KB");

        let mut clip = ClipboardHistoryStore::default();
        assert!(clip.record("hello\n  world", "12:00:00".into()));
        assert_eq!(clip.entries()[0].preview, "hello world");
        clip.suppress_next("hello\n  world");
        assert!(!clip.record("hello\n  world", "12:00:01".into()));

        assert_eq!(format_rate(100.0), "0K");
        assert_eq!(format_rate(10240.0), "10.0K");
        assert_eq!(format_rate(2.5 * 1024.0 * 1024.0), "2.5M");
        let snap = SystemSnapshot { cpu_percent: 12, mem_percent: 42, mem_used_gb: 6.7, mem_total_gb: 16.0, down_bytes_per_sec: 0.0, up_bytes_per_sec: 0.0 };
        assert!(format_compact_capsule(snap).contains("CPU 12%"));
        assert!(format_detailed_bar(snap).contains("内存 42%"));

        // Vivid blue/teal accent test
        let mut buf = vec![0u8; 16 * 16 * 4];
        for i in 0..(16 * 16) {
            buf[i * 4] = 240; // B
            buf[i * 4 + 1] = 180; // G
            buf[i * 4 + 2] = 20; // R
            buf[i * 4 + 3] = 255; // A
        }
        let accent = extract_dominant_accent(&buf, 16, 16, 64);
        assert!(accent.b > accent.r + 40);

        let mut timer = IslandTimer::new();
        timer.set_countdown_minutes(1.0);
        timer.start(1000);
        assert_eq!(timer.mode, TimerMode::Countdown);
        assert!(timer.tick(62_000));
        assert!(timer.completed);

        assert_eq!(GlowPolicy::choose(true, true, true, true, true), EdgeGlowKind::FileDrop);
        let sample = GlowPolicy::sample(EdgeGlowKind::Charging, 0.5, RgbColor::DEFAULT_ACCENT);
        assert!(sample.opacity > 0.3);

        let pill = RectF::new(10.0, 10.0, 156.0, 36.0);
        assert!(hit_pill(80.0, 28.0, pill, 18.0, 0.0));
        assert!(!hit_pill(250.0, 200.0, pill, 18.0, IslandMetrics::HIT_SLOP));
        assert_eq!(
            nearest_anchor(1900, 500, crate::geometry::PixelRect::new(0, 0, 1920, 1080), 48),
            DockAnchor::RightCenter
        );
        let qm = IslandMetrics::frame_for(IslandMode::QuickMenu, true, IslandOrientation::Horizontal, IdleCapsuleStyle::Clock);
        assert!(qm.width > 400.0 && qm.height > 300.0 && qm.corner_n > 3.5);

        // Verify compact capsule keeps full half-height radius and builds closed squircle points
        let idle = IslandMetrics::frame_for(IslandMode::Idle, false, IslandOrientation::Horizontal, IdleCapsuleStyle::Clock);
        assert!((safe_radius(idle.width, idle.height, idle.radius) - idle.height * 0.5).abs() < 0.01);
        let sq = build_squircle(RectF::new(0.0, 0.0, idle.width, idle.height), idle.radius, idle.corner_n, 12);
        assert!(sq.len() >= 40);
    }
}
