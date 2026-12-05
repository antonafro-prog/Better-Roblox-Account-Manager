//! End-to-end check of launch slots and hidden desktops against the real
//! Roblox install, using the same ram-core functions the service uses.
//! Starts three signed-out Roblox clients (two on the normal desktop, one on
//! a hidden desktop), confirms they all keep running, then closes them.
//!
//! `cargo run -p ram-core --example slot_check`            launch check only
//! `cargo run -p ram-core --example slot_check -- --view`  also shows the hidden
//!   desktop for ~10 s and confirms the screen comes back on its own

use ram_core::desktop::{self, HiddenDesktop};
use ram_core::governor::SystemMonitor;
use ram_core::tiling::Rect;
use ram_core::{process, slots};
use std::path::Path;
use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let view = std::env::args().any(|a| a == "--view");
    let install = process::resolve_player(None).ok_or("Roblox isn't installed")?;
    println!("Roblox {} ({})", install.version, install.source);
    let root = std::env::temp_dir().join("mastermind-slot-check");
    let version = Path::new(&install.version_dir);

    let hold = process::hold_singleton_mutex()?;
    for _ in 0..50 {
        if hold.is_owned() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    println!("singleton mutex owned: {}", hold.is_owned());

    let exe1 = slots::prepare(&root, 1, version)?;
    let exe2 = slots::prepare(&root, 2, version)?;
    let exe3 = slots::prepare(&root, 3, version)?;
    println!("slots ready under {}", slots::slots_root(&root).display());

    let a = std::process::Command::new(&exe1).current_dir(exe1.parent().unwrap()).spawn()?.id();
    std::thread::sleep(Duration::from_secs(10));
    let b = std::process::Command::new(&exe2).current_dir(exe2.parent().unwrap()).spawn()?.id();
    std::thread::sleep(Duration::from_secs(10));
    let d = HiddenDesktop::open_or_create("Mastermind-SlotCheck")?;
    let c = d.spawn(&exe3, "", exe3.parent().unwrap())?;
    std::thread::sleep(Duration::from_secs(35));

    let mut mon = SystemMonitor::new();
    mon.sample();
    let alive = |p: u32, m: &SystemMonitor| m.is_roblox_alive(p);
    println!("normal desktop: slot1 pid {a} alive={}, slot2 pid {b} alive={}", alive(a, &mon), alive(b, &mon));
    let hidden_windows = d.windows_of(c);
    println!("hidden desktop: slot3 pid {c} alive={}, windows found={}", alive(c, &mon), hidden_windows.len());
    if let Some(h) = hidden_windows.first() {
        let placed = d.place_windows(vec![(*h, Rect { x: 0, y: 0, w: 800, h: 600 })])?;
        println!("  resized hidden window to 800x600: {}", placed == 1);
    }
    let ok = alive(a, &mon) && alive(b, &mon) && alive(c, &mon);

    if view {
        println!("screen now: {:?}", desktop::input_desktop_name());
        desktop::view(&d, "SlotCheck", Duration::from_secs(10))?;
        std::thread::sleep(Duration::from_millis(1500));
        println!("while viewing: {:?} (viewing={})", desktop::input_desktop_name(), desktop::is_viewing());
        std::thread::sleep(Duration::from_secs(12));
        println!("after auto-return: {:?} (viewing={})", desktop::input_desktop_name(), desktop::is_viewing());
    }

    for p in [a, b, c] {
        mon.kill(p);
    }
    println!("{}", if ok { "PASS: three clients ran side by side, one on a hidden desktop" } else { "FAIL" });
    Ok(())
}
