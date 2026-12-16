use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PowerReading {
    pub has_battery: bool,
    pub on_ac: bool,
    pub percent: Option<u8>,
    pub windows_power_saver: bool,
}

#[derive(Debug, Clone)]
pub struct PowerAnnouncement {
    pub title: String,
    pub detail: String,
    pub percent: u8,
    pub charging: bool,
}

pub struct PowerService {
    previous: Option<PowerReading>,
}

impl Default for PowerService {
    fn default() -> Self {
        Self::new()
    }
}

impl PowerService {
    pub fn new() -> Self {
        let initial = Self::query();
        Self {
            previous: Some(initial),
        }
    }

    pub fn query() -> PowerReading {
        let mut st = SYSTEM_POWER_STATUS::default();
        if unsafe { GetSystemPowerStatus(&mut st) }.is_err() {
            return PowerReading {
                has_battery: false,
                on_ac: true,
                percent: None,
                windows_power_saver: false,
            };
        }
        let no_battery = (st.BatteryFlag & 128) != 0 || st.BatteryLifePercent == 255;
        PowerReading {
            has_battery: !no_battery,
            on_ac: st.ACLineStatus != 0,
            percent: if no_battery || st.BatteryLifePercent > 100 {
                None
            } else {
                Some(st.BatteryLifePercent)
            },
            windows_power_saver: (st.SystemStatusFlag & 1) != 0,
        }
    }

    pub fn current(&self) -> PowerReading {
        self.previous.unwrap_or_else(Self::query)
    }

    /// Called on `WM_POWERBROADCAST` — 100% event-driven, zero polling.
    pub fn on_power_event(&mut self) -> (PowerReading, Option<PowerAnnouncement>) {
        let cur = Self::query();
        let prev = self.previous.replace(cur);
        let Some(prev) = prev else {
            return (cur, None);
        };
        if !cur.has_battery || !prev.has_battery {
            return (cur, None);
        }
        let Some(pct) = cur.percent else {
            return (cur, None);
        };

        if prev.on_ac != cur.on_ac {
            let ann = if cur.on_ac {
                PowerAnnouncement {
                    title: "正在充电".into(),
                    detail: format!("{pct}%"),
                    percent: pct,
                    charging: true,
                }
            } else {
                PowerAnnouncement {
                    title: "已断开电源".into(),
                    detail: format!("{pct}%"),
                    percent: pct,
                    charging: false,
                }
            };
            return (cur, Some(ann));
        }

        if !cur.on_ac {
            if let Some(prev_pct) = prev.percent {
                if pct < prev_pct && (pct == 20 || pct == 10 || pct == 5) {
                    return (
                        cur,
                        Some(PowerAnnouncement {
                            title: if pct <= 10 { "电量不足".into() } else { "电池".into() },
                            detail: format!("{pct}%"),
                            percent: pct,
                            charging: false,
                        }),
                    );
                }
            }
        }
        (cur, None)
    }
}
