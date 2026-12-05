//! System sampling for the resource governor, plus process lookups/kills.

use crate::model::SystemStats;
use sysinfo::{Pid, Process, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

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
            .refresh_processes_specifics(
                ProcessesToUpdate::All,
                true,
                ProcessRefreshKind::nothing().with_cmd(UpdateKind::OnlyIfNotSet).with_memory(),
            );
    }

    /// Re-read memory for a few processes now, without a full sample.
    pub fn refresh_memory_of(&mut self, pids: &[u32]) {
        let pids: Vec<Pid> = pids.iter().map(|p| Pid::from_u32(*p)).collect();
        self.sys.refresh_processes_specifics(ProcessesToUpdate::Some(&pids), true, ProcessRefreshKind::nothing().with_memory());
    }

    /// Memory in use by a process (its working set), as of the last refresh.
    pub fn memory_mb(&self, pid: u32) -> Option<u64> {
        self.sys.process(Pid::from_u32(pid)).map(|p| p.memory() / 1_048_576)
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

    fn players(&self) -> impl Iterator<Item = (u32, &Process)> {
        self.sys
            .processes()
            .iter()
            .filter(|(_, p)| p.name().eq_ignore_ascii_case(crate::process::PLAYER_EXE))
            .map(|(pid, p)| (pid.as_u32(), p))
    }

    /// Roblox clients, not counting Roblox's background tray process.
    pub fn roblox_pids(&self) -> Vec<u32> {
        self.players().filter(|(_, p)| !is_tray(p)).map(|(pid, _)| pid).collect()
    }

    /// Roblox's tray processes, with the process that started each one. A
    /// client that closes on its own starts one on the way out.
    pub fn tray_processes(&self) -> Vec<(u32, Option<u32>)> {
        self.players().filter(|(_, p)| is_tray(p)).map(|(pid, p)| (pid, p.parent().map(|x| x.as_u32()))).collect()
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

/// `RobloxPlayerBeta.exe --launch-to-tray`: no window and no game. Roblox
/// keeps it around for notifications and quick starts.
fn is_tray(p: &Process) -> bool {
    p.cmd().iter().any(|a| a.to_string_lossy().eq_ignore_ascii_case("--launch-to-tray"))
}
