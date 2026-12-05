//! System sampling for the resource governor, plus process lookups/kills.

use crate::model::SystemStats;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

pub struct SystemMonitor {
    sys: System,
}

impl Default for SystemMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemMonitor {
    pub fn new() -> Self {
        let mut sys = System::new();
        sys.refresh_memory();
        sys.refresh_cpu_usage();
        Self { sys }
    }

    fn refresh_processes(&mut self) {
        self.sys
            .refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    }

    /// Call on a steady interval (CPU usage is measured between calls).
    pub fn sample(&mut self) -> SystemStats {
        self.sys.refresh_memory();
        self.sys.refresh_cpu_usage();
        self.refresh_processes();
        let total = self.sys.total_memory();
        let used = self.sys.used_memory();
        SystemStats {
            ram_used_pct: if total > 0 { (used as f64 / total as f64 * 100.0) as f32 } else { 0.0 },
            ram_used_mb: used / 1_048_576,
            ram_total_mb: total / 1_048_576,
            cpu_pct: self.sys.global_cpu_usage(),
            roblox_processes: self.roblox_pids().len() as u32,
        }
    }

    pub fn roblox_pids(&self) -> Vec<u32> {
        self.sys
            .processes()
            .iter()
            .filter(|(_, p)| p.name().eq_ignore_ascii_case(crate::process::PLAYER_EXE))
            .map(|(pid, _)| pid.as_u32())
            .collect()
    }

    /// Alive *and* still a Roblox player (guards against PID reuse).
    pub fn is_roblox_alive(&self, pid: u32) -> bool {
        self.sys
            .process(Pid::from_u32(pid))
            .map(|p| p.name().eq_ignore_ascii_case(crate::process::PLAYER_EXE))
            .unwrap_or(false)
    }

    pub fn kill(&mut self, pid: u32) -> bool {
        self.sys.refresh_processes(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), true);
        match self.sys.process(Pid::from_u32(pid)) {
            Some(p) if p.name().eq_ignore_ascii_case(crate::process::PLAYER_EXE) => p.kill(),
            _ => false,
        }
    }
}
