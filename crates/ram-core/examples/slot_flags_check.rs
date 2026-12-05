//! End-to-end check that each launch slot gives its client its own FFlags,
//! against the real Roblox install. Starts two signed-out Roblox clients on a
//! hidden desktop: one from a slot with an FPS cap of 23, one from a slot with
//! no Mastermind flags (an excluded account). Reads what each client says it
//! loaded (`LoadClientSettingsFromLocal` in its log), then closes both and
//! removes the slots.
//!
//! `cargo run -p ram-core --example slot_flags_check`

use ram_core::desktop::HiddenDesktop;
use ram_core::governor::SystemMonitor;
use ram_core::{fflags, logs, process, slots};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

fn loaded_settings(log: &Path) -> Option<String> {
    let text = std::fs::read_to_string(log).ok()?;
    let start = text.find("LoadClientSettingsFromLocal:")?;
    let rest = &text[start..];
    let end = rest.find("}\"").map(|i| i + 2).unwrap_or(rest.len().min(400));
    Some(rest[..end].replace('\n', " "))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let install = process::resolve_player(None).ok_or("Roblox isn't installed")?;
    println!("Roblox {} ({})", install.version, install.source);
    let version = PathBuf::from(&install.version_dir);
    let install_file_before = std::fs::read(fflags::settings_path(&version)).ok();
    let root = std::env::temp_dir().join("mastermind-slot-flags-check");

    // Whoever owns Roblox's lock (this or a running Mastermind service), the
    // two clients below won't close each other.
    let hold = process::hold_singleton_mutex()?;
    std::thread::sleep(Duration::from_secs(1));
    println!("singleton mutex owned here: {} (otherwise the Mastermind service holds it)", hold.is_owned());

    let exe_capped = slots::prepare(&root, 1, &version)?;
    let exe_plain = slots::prepare(&root, 2, &version)?;
    let mut capped: BTreeMap<String, serde_json::Value> = fflags::own_flags(&version);
    capped.insert("DFIntTaskSchedulerTargetFps".into(), json!(23));
    let plain = fflags::own_flags(&version);
    fflags::write_for_slot(&slots::slot_dir(&root, 1), &capped)?;
    fflags::write_for_slot(&slots::slot_dir(&root, 2), &plain)?;
    println!("slot 1 flags: {}", serde_json::to_string(&capped)?);
    println!("slot 2 flags: {}", serde_json::to_string(&plain)?);

    let started = SystemTime::now();
    let desk = HiddenDesktop::open_or_create("Mastermind-FlagCheck")?;
    let a = desk.spawn(&exe_capped, "", exe_capped.parent().unwrap())?;
    std::thread::sleep(Duration::from_secs(6));
    let b = desk.spawn(&exe_plain, "", exe_plain.parent().unwrap())?;
    std::thread::sleep(Duration::from_secs(14));

    let mut mon = SystemMonitor::new();
    mon.sample();
    let (alive_a, alive_b) = (mon.is_roblox_alive(a), mon.is_roblox_alive(b));
    println!("slot 1 pid {a} alive={alive_a}; slot 2 pid {b} alive={alive_b}");

    let dir = logs::roblox_logs_dir().ok_or("no Roblox log folder")?;
    let mut new_logs = logs::find_new_player_logs(&dir, started, &Default::default());
    new_logs.sort();
    let mut saw_capped = false;
    let mut saw_plain = false;
    for log in &new_logs {
        let text = std::fs::read_to_string(log).unwrap_or_default();
        let from = if text.contains("slots\\01") {
            "slot 1"
        } else if text.contains("slots\\02") {
            "slot 2"
        } else {
            continue;
        };
        let loaded = loaded_settings(log).unwrap_or_else(|| "(no LoadClientSettingsFromLocal line)".into());
        println!("{from} log {}:\n  {loaded}", log.file_name().unwrap().to_string_lossy());
        let has_cap = loaded.contains("\"DFIntTaskSchedulerTargetFps\": 23");
        match from {
            "slot 1" => saw_capped |= has_cap,
            _ => saw_plain |= loaded.contains("LoadClientSettingsFromLocal") && !has_cap,
        }
    }

    for p in [a, b] {
        mon.kill(p);
    }
    std::thread::sleep(Duration::from_secs(2));
    for n in [1, 2] {
        if let Err(e) = slots::remove(&root, n) {
            println!("couldn't remove slot {n}: {e}");
        }
    }
    let install_untouched = std::fs::read(fflags::settings_path(&version)).ok() == install_file_before;
    println!("Roblox's own ClientAppSettings.json unchanged: {install_untouched}");

    let ok = alive_a && alive_b && saw_capped && saw_plain && install_untouched;
    println!(
        "{}",
        if ok { "PASS: each slot's client loaded its own flags; the excluded one got none" } else { "FAIL" }
    );
    Ok(())
}
