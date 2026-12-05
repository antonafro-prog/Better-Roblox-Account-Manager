//! Measures what trimming a Roblox client's working set saves, and how fast
//! it grows back. Starts one signed-out client on a hidden desktop (it sits on
//! Roblox's home screen and keeps rendering), trims it a few times, prints its
//! memory over time, then closes it and removes the slot.
//!
//! `cargo run -p ram-core --example trim_check`

use ram_core::desktop::HiddenDesktop;
use ram_core::governor::SystemMonitor;
use ram_core::{process, slots};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let install = process::resolve_player(None).ok_or("Roblox isn't installed")?;
    let version = PathBuf::from(&install.version_dir);
    let root = std::env::temp_dir().join("mastermind-trim-check");
    let exe = slots::prepare(&root, 1, &version)?;
    let desk = HiddenDesktop::open_or_create("Mastermind-TrimCheck")?;
    let pid = desk.spawn(&exe, "", exe.parent().unwrap())?;
    let t0 = Instant::now();
    let mut mon = SystemMonitor::new();
    let mem = |mon: &mut SystemMonitor| {
        mon.refresh_memory_of(&[pid]);
        mon.memory_mb(pid).unwrap_or(0)
    };

    std::thread::sleep(Duration::from_secs(40));
    println!("t={:>3}s settled: {} MB", t0.elapsed().as_secs(), mem(&mut mon));
    for round in 1..=3 {
        let before = mem(&mut mon);
        let res = process::trim_working_set(pid);
        std::thread::sleep(Duration::from_millis(500));
        println!("t={:>3}s trim {round}: {before} MB -> {} MB ({res:?})", t0.elapsed().as_secs(), mem(&mut mon));
        for wait in [10u64, 30, 60] {
            std::thread::sleep(Duration::from_secs(if wait == 10 { 10 } else { wait - if wait == 30 { 10 } else { 30 } }));
            println!("t={:>3}s   {wait:>2}s after trim {round}: {} MB", t0.elapsed().as_secs(), mem(&mut mon));
        }
    }
    let alive = { mon.sample(); mon.is_roblox_alive(pid) };
    println!("client still running after trims: {alive}");
    mon.kill(pid);
    std::thread::sleep(Duration::from_secs(2));
    slots::remove(&root, 1)?;
    let _ = std::fs::remove_dir(slots::slots_root(&root));
    let _ = std::fs::remove_dir(&root);
    Ok(())
}
