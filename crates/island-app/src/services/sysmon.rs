use island_core::stats::SystemSnapshot;
use std::mem::size_of;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2,
};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

/// Ultra-lightweight, strictly lazy system monitor.
/// Never runs a background thread — sampled ONLY when CPU/network stats are visible on screen.
pub struct SystemMonitorService {
    prev_idle: u64,
    prev_kernel: u64,
    prev_user: u64,
    prev_rx: u64,
    prev_tx: u64,
    last_sample_ms: u64,
    pub current: SystemSnapshot,
}

impl Default for SystemMonitorService {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemMonitorService {
    pub fn new() -> Self {
        Self {
            prev_idle: 0,
            prev_kernel: 0,
            prev_user: 0,
            prev_rx: 0,
            prev_tx: 0,
            last_sample_ms: 0,
            current: SystemSnapshot::default(),
        }
    }

    pub fn sample_if_due(&mut self, now_ms: u64, interval_ms: u32) -> bool {
        if self.last_sample_ms != 0 && now_ms.saturating_sub(self.last_sample_ms) < interval_ms as u64 {
            return false;
        }
        let dt_secs = if self.last_sample_ms == 0 {
            0.0
        } else {
            (now_ms.saturating_sub(self.last_sample_ms) as f64) / 1000.0
        };
        self.last_sample_ms = now_ms;

        let cpu = self.read_cpu();
        let (mem_pct, used_gb, total_gb) = Self::read_memory();
        let (down_bps, up_bps) = self.read_network(dt_secs);

        let next = SystemSnapshot {
            cpu_percent: cpu,
            mem_percent: mem_pct,
            mem_used_gb: used_gb,
            mem_total_gb: total_gb,
            down_bytes_per_sec: down_bps,
            up_bytes_per_sec: up_bps,
        };
        let changed = next != self.current;
        self.current = next;
        changed
    }

    fn read_cpu(&mut self) -> u8 {
        let mut idle = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        if unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.is_err() {
            return self.current.cpu_percent;
        }
        let i = ft_u64(idle);
        let k = ft_u64(kernel);
        let u = ft_u64(user);
        let pct = if self.prev_kernel != 0 {
            let di = i.saturating_sub(self.prev_idle);
            let dk = k.saturating_sub(self.prev_kernel);
            let du = u.saturating_sub(self.prev_user);
            let total = dk.saturating_add(du);
            if total > 0 {
                let busy = total.saturating_sub(di);
                ((busy as f64 / total as f64) * 100.0).round().clamp(0.0, 100.0) as u8
            } else {
                0
            }
        } else {
            0
        };
        self.prev_idle = i;
        self.prev_kernel = k;
        self.prev_user = u;
        pct
    }

    fn read_memory() -> (u8, f32, f32) {
        let mut mem = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if unsafe { GlobalMemoryStatusEx(&mut mem) }.is_err() {
            return (0, 0.0, 0.0);
        }
        let total = mem.ullTotalPhys as f64 / (1024.0 * 1024.0 * 1024.0);
        let avail = mem.ullAvailPhys as f64 / (1024.0 * 1024.0 * 1024.0);
        let used = (total - avail).max(0.0);
        (mem.dwMemoryLoad.min(100) as u8, used as f32, total as f32)
    }

    fn read_network(&mut self, dt_secs: f64) -> (f64, f64) {
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if unsafe { GetIfTable2(&mut table) }.is_err() || table.is_null() {
            return (0.0, 0.0);
        }
        let mut rx = 0u64;
        let mut tx = 0u64;
        unsafe {
            let count = (*table).NumEntries as usize;
            let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), count);
            for row in rows {
                if is_active_physical_nic(row) {
                    rx = rx.saturating_add(row.InOctets);
                    tx = tx.saturating_add(row.OutOctets);
                }
            }
            FreeMibTable(table as *const _);
        }
        let (down, up) = if dt_secs > 0.1 && (self.prev_rx != 0 || self.prev_tx != 0) {
            (
                rx.saturating_sub(self.prev_rx) as f64 / dt_secs,
                tx.saturating_sub(self.prev_tx) as f64 / dt_secs,
            )
        } else {
            (0.0, 0.0)
        };
        self.prev_rx = rx;
        self.prev_tx = tx;
        (down, up)
    }
}

fn is_active_physical_nic(row: &MIB_IF_ROW2) -> bool {
    // Skip software loopback (24) and disconnected interfaces (OperStatus != Up (1))
    row.OperStatus.0 == 1 && row.Type != 24 && (row.InOctets > 0 || row.OutOctets > 0)
}

fn ft_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}
