#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SystemSnapshot {
    pub cpu_percent: u8,
    pub mem_percent: u8,
    pub mem_used_gb: f32,
    pub mem_total_gb: f32,
    pub down_bytes_per_sec: f64,
    pub up_bytes_per_sec: f64,
}

pub fn format_rate(bytes_per_sec: f64) -> String {
    if !bytes_per_sec.is_finite() || bytes_per_sec < 512.0 {
        return "0K".to_string();
    }
    let kb = bytes_per_sec / 1024.0;
    if kb < 100.0 {
        return format!("{kb:.1}K");
    }
    if kb < 1000.0 {
        return format!("{kb:.0}K");
    }
    let mb = kb / 1024.0;
    if mb < 100.0 {
        return format!("{mb:.1}M");
    }
    format!("{mb:.0}M")
}

pub fn format_compact_capsule(s: SystemSnapshot) -> String {
    format!("CPU {}% · ↓{}", s.cpu_percent, format_rate(s.down_bytes_per_sec))
}

pub fn format_detailed_bar(s: SystemSnapshot) -> String {
    format!(
        "CPU {}% · 内存 {}% ({:.1}G) · ↓{} ↑{}",
        s.cpu_percent,
        s.mem_percent,
        s.mem_used_gb,
        format_rate(s.down_bytes_per_sec),
        format_rate(s.up_bytes_per_sec)
    )
}
