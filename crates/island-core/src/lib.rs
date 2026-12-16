pub mod clipboard;
pub mod director;
pub mod geometry;
pub mod glow;
pub mod layout;
pub mod live_translate;
pub mod media;
pub mod power;
pub mod settings;
pub mod shelf;
pub mod spring;
pub mod stats;
pub mod timer;
pub mod touch;
pub mod translation;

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
        IdleToolsPolicy::move_tool(&mut s, IdleToolKind::Clipboard, -5);

        let restored = AppSettings::from_json(&s.to_json());
        assert_eq!(restored.skin(), IslandSkin::Acrylic);
        assert_eq!(restored.idle_capsule(), IdleCapsuleStyle::ClockAndStats);

        let mut restored = restored;
        let vis = IdleToolsPolicy::visible_tools(&mut restored);
        assert_eq!(
            vis,
            vec![
                IdleToolKind::Clipboard,
                IdleToolKind::Stopwatch,
                IdleToolKind::Camera,
                IdleToolKind::Translate,
                IdleToolKind::Shelf,
            ]
        );

        // Preserves v2 typed & extra fields untouched across round-trip serialization
        let legacy_json = r#"{"islandSkin":"glass","translateApi":"custom","translateApiUrl":"https://api.deepseek.com","liveTranslateWidth":910,"customExtra":42}"#;
        let parsed = AppSettings::from_json(legacy_json);
        assert_eq!(parsed.translate_api, "custom");
        assert_eq!(parsed.live_translate_width, 910.0);
        let saved = parsed.to_json();
        assert!(saved.contains("\"translateApi\": \"custom\""));
        assert!(saved.contains("\"liveTranslateWidth\": 910"));
        assert!(saved.contains("\"customExtra\": 42"));
    }

    #[test]
    fn translation_and_live_translate_core_work() {
        use crate::live_translate::{
            collapse_transcript, is_usable_transcript, CaptionChain, SpeechSegmenter, StreamResampler,
            WhisperModelFile,
        };
        use crate::translation::{
            build_chat_completions_body, normalize_openai_endpoint, parse_chat_completion,
            TranslateDirection, TranslatePolicy, TranslationCache,
        };

        assert!(TranslatePolicy::should_invite("Hello world", None));
        assert!(!TranslatePolicy::should_invite("Hello world", Some("Hello world")));
        assert!(!TranslatePolicy::should_invite("12345", None));
        assert!(TranslatePolicy::looks_japanese("こんにちは世界"));
        assert!(TranslatePolicy::looks_chinese("你好世界"));
        let req = TranslatePolicy::build_request("Hello dynamic island", TranslateDirection::Auto).unwrap();
        assert_eq!(req.source, "en");
        assert_eq!(req.target, "zh-CN");

        assert_eq!(
            normalize_openai_endpoint("https://api.deepseek.com").unwrap(),
            "https://api.deepseek.com/v1/chat/completions"
        );
        assert!(normalize_openai_endpoint("http://example.com").is_err());
        assert!(normalize_openai_endpoint("http://127.0.0.1:11434").is_ok());

        let body = build_chat_completions_body("deepseek-flash", "Hello", "zh-CN", true, &[]);
        assert!(body.contains("\"thinking\":{\"type\":\"disabled\"}"));
        assert_eq!(
            parse_chat_completion(r#"{"choices":[{"message":{"content":"你好"}}]}"#).as_deref(),
            Some("你好")
        );

        let mut cache = TranslationCache::default();
        cache.put("k".into(), "v".into());
        assert_eq!(cache.get("k").as_deref(), Some("v"));

        assert!(WhisperModelFile::looks_valid(190_000_000, b"lmgg"));
        assert!(!WhisperModelFile::looks_valid(10_000, b"lmgg"));
        assert_eq!(collapse_transcript("  hello   world \n"), "hello world");
        assert!(!is_usable_transcript("[BLANK_AUDIO]"));
        assert!(is_usable_transcript("hello"));

        let mut resampler = StreamResampler::new(48_000, 2);
        let mut out = Vec::new();
        let stereo = vec![0.25f32; 4800 * 2];
        resampler.push_interleaved_f32(&stereo, &mut out);
        assert!((out.len() as i32 - 1600).abs() <= 2);

        let mut seg = SpeechSegmenter::new();
        let loud = vec![0.2f32; 320 * 15];
        let silence = vec![0.0f32; 320 * 35];
        let mut chunks = seg.push(&loud);
        chunks.extend(seg.push(&silence));
        assert!(chunks.iter().any(|c| c.is_final));

        let mut chain = CaptionChain::default();
        chain.upsert_source(1, "Hello".into(), true);
        chain.set_translation(1, "你好".into());
        chain.upsert_source(2, "World".into(), false);
        assert_eq!(chain.recent_context(2, 3).len(), 1);

        // Regression: exact v2 settings.json compatibility + Shelf -> QuickMenu -> Close -> Re-expand
        let v2_json = r#"{
            "islandSkin": "acrylic",
            "translateApi": "custom",
            "translateApiUrl": "https://api.deepseek.com",
            "translateApiModel": "deepseek-chat",
            "translateApiKey": "sk-test-1234",
            "liveTranslateWidth": 910,
            "liveTranslateHeight": 200,
            "idleToolOrder": ["stopwatch", "focus", "camera", "translate", "shelf", "clipboard"]
        }"#;
        let parsed: AppSettings = serde_json::from_str(v2_json).unwrap();
        let api = crate::translation::TranslateApiOptions::read_from(&parsed, None);
        assert_eq!(api.kind, crate::translation::TranslateApiKind::Custom);
        assert_eq!(api.model.as_deref(), Some("deepseek-chat"));
        assert!(api.validate().is_ok());
        assert_eq!(parsed.live_translate_width, 910.0);
        assert_eq!(parsed.live_translate_height, 200.0);
        assert_eq!(parsed.camera_width, 396.0);
        assert_eq!(parsed.camera_height, 256.0);

        let cam_frame = IslandMetrics::frame_for_custom(
            IslandMode::Camera,
            true,
            IslandOrientation::Horizontal,
            IdleCapsuleStyle::Clock,
            600.0,
            260.0,
            720.0,
            440.0,
        );
        assert_eq!(cam_frame.width, 720.0);
        assert_eq!(cam_frame.height, 440.0);
        let (chw, chh) = IslandMetrics::host_dip_for_camera(IslandOrientation::Vertical, 720.0, 440.0);
        assert!(chw >= 800.0 && chh >= 580.0);

        let mut dir = IslandDirector::new();
        dir.set_shelf(true);
        assert_eq!(dir.mode, IslandMode::Shelf);
        dir.set_quick_menu(true, false);
        assert_eq!(dir.mode, IslandMode::QuickMenu);
        dir.set_quick_menu(false, true);
        assert_eq!(dir.mode, IslandMode::Idle);
        assert!(!dir.expanded);
        dir.click();
        assert_eq!(dir.mode, IslandMode::Idle);
        assert!(dir.expanded);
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
