//! Per-client launch folders.
//!
//! Roblox (tested on 0.749) decides whether another client is already running
//! by a mutex named after its own executable path
//! (`C:_…_RobloxPlayerBeta.exe.mtx`). A second client started from the same
//! path hands its launch to the first one and exits; started on another
//! desktop, it crashes trying to message the first one's window.
//!
//! Each client therefore starts from its own folder, `<data>/slots/NN`, that
//! mirrors the current Roblox version folder, so a slot takes almost no disk
//! space:
//! - top-level files are hard links (copies if the data folder is on another
//!   drive);
//! - top-level folders are real folders whose entries are links: junctions
//!   for sub-folders, hard links for files. Roblox refuses to start if
//!   `content` itself is a junction ("is not a directory"), but follows
//!   junctions further down;
//! - `ClientSettings` is the slot's own, which gives every client its own
//!   `ClientAppSettings.json` and so its own FFlags.
//!
//! Nothing in Roblox's install is changed. Cleanup only removes the entries
//! listed in the slot's marker file and never recurses into a junction, so
//! the version folder can't be harmed.

use crate::process::PLAYER_EXE;
use crate::{store, Error, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MARKER: &str = ".mastermind-slot.json";
/// Per-slot folder that is never linked to the install.
pub const OWN_DIR: &str = "ClientSettings";

pub fn slots_root(data_root: &Path) -> PathBuf {
    data_root.join("slots")
}

pub fn slot_dir(data_root: &Path, slot: u32) -> PathBuf {
    slots_root(data_root).join(format!("{slot:02}"))
}

#[derive(Serialize, Deserialize)]
struct Marker {
    version_dir: PathBuf,
    /// Paths (relative to the slot) linked to the version folder.
    links: Vec<String>,
    /// Top-level folders made to hold links; removed once empty.
    #[serde(default)]
    dirs: Vec<String>,
}

fn read_marker(dir: &Path) -> Option<Marker> {
    let bytes = std::fs::read(dir.join(MARKER)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// A symlink or junction (both are name-surrogate reparse points).
fn is_link(p: &Path) -> bool {
    std::fs::symlink_metadata(p).map(|m| m.file_type().is_symlink()).unwrap_or(false)
}

/// Remove a link itself, never what it points to.
fn remove_link(p: &Path) -> std::io::Result<()> {
    std::fs::remove_dir(p).or_else(|_| std::fs::remove_file(p))
}

fn link_or_copy(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::hard_link(src, dst).or_else(|_| std::fs::copy(src, dst).map(|_| ()))
}

/// Remove the links a slot made, keeping `ClientSettings` and anything Roblox
/// wrote there itself. Fails if a client still runs from the slot.
fn clear_links(dir: &Path, marker: &Marker) -> Result<()> {
    for name in &marker.links {
        let p = dir.join(name);
        if std::fs::symlink_metadata(&p).is_err() {
            continue;
        }
        let res = if is_link(&p) {
            remove_link(&p)
        } else if p.is_file() {
            std::fs::remove_file(&p)
        } else {
            // A real folder we didn't make: leave it.
            Ok(())
        };
        res.map_err(|e| Error::invalid(format!("slot {} is still in use ({name}: {e})", dir.display())))?;
    }
    for d in &marker.dirs {
        let p = dir.join(d);
        if !is_link(&p) {
            // Only succeeds once empty; anything Roblox wrote there is kept.
            let _ = std::fs::remove_dir(&p);
        }
    }
    let _ = std::fs::remove_file(dir.join(MARKER));
    Ok(())
}

/// Make `slot` mirror `version_dir` and return the executable to launch.
/// Only call this for a slot no running client uses; an outdated slot is
/// rebuilt in place.
#[cfg(windows)]
pub fn prepare(data_root: &Path, slot: u32, version_dir: &Path) -> Result<PathBuf> {
    let dir = slot_dir(data_root, slot);
    std::fs::create_dir_all(slots_root(data_root))?;
    let target = std::fs::canonicalize(version_dir)?;

    // Earlier versions made each slot a single junction to the version folder.
    if is_link(&dir) {
        remove_link(&dir)?;
    }
    if dir.is_dir() {
        match read_marker(&dir) {
            Some(m) if m.version_dir == target && m.links.iter().all(|n| std::fs::symlink_metadata(dir.join(n)).is_ok()) => {
                std::fs::create_dir_all(dir.join(OWN_DIR))?;
                return Ok(dir.join(PLAYER_EXE));
            }
            Some(m) => clear_links(&dir, &m)?,
            None => {
                let empty = std::fs::read_dir(&dir)?.next().is_none();
                if !empty {
                    return Err(Error::invalid(format!(
                        "slot folder {} wasn't made by Mastermind; remove it and retry",
                        dir.display()
                    )));
                }
            }
        }
    } else {
        std::fs::create_dir_all(&dir)?;
    }

    let mut links: Vec<String> = Vec::new();
    let mut dirs: Vec<String> = Vec::new();
    for entry in std::fs::read_dir(&target)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == OWN_DIR || name == MARKER {
            continue;
        }
        if entry.path().is_dir() {
            for child in std::fs::read_dir(entry.path())? {
                links.push(format!("{name}\\{}", child?.file_name().to_string_lossy()));
            }
            dirs.push(name);
        } else {
            links.push(name);
        }
    }
    links.sort();
    dirs.sort();
    // Record what we're about to create first, so a half-built slot can still
    // be cleaned up next time.
    store::write_json_atomic(
        &dir.join(MARKER),
        &Marker { version_dir: target.clone(), links: links.clone(), dirs: dirs.clone() },
    )?;
    for d in &dirs {
        std::fs::create_dir_all(dir.join(d))?;
    }
    for rel in &links {
        let (src, dst) = (target.join(rel), dir.join(rel));
        if std::fs::symlink_metadata(&dst).is_ok() {
            return Err(Error::invalid(format!("{rel} already exists in slot {slot}")));
        }
        if src.is_dir() {
            junction::create(&src, &dst)?;
        } else {
            link_or_copy(&src, &dst)?;
        }
    }
    std::fs::create_dir_all(dir.join(OWN_DIR))?;
    let exe = dir.join(PLAYER_EXE);
    if !exe.is_file() {
        return Err(Error::NotFound(format!("{PLAYER_EXE} through slot {slot}")));
    }
    Ok(exe)
}

#[cfg(not(windows))]
pub fn prepare(_data_root: &Path, _slot: u32, _version_dir: &Path) -> Result<PathBuf> {
    Err(Error::Unsupported("launch slots need NTFS junctions (Windows)"))
}

/// Unlink idle slots that still point at an older Roblox version, so their
/// hard links don't keep the old files on disk. Slots in `in_use` are skipped,
/// and a slot that turns out to be busy is left for next time.
pub fn release_outdated(data_root: &Path, version_dir: &Path, in_use: &[u32]) -> usize {
    let Ok(target) = std::fs::canonicalize(version_dir) else { return 0 };
    let Ok(entries) = std::fs::read_dir(slots_root(data_root)) else { return 0 };
    let mut released = 0;
    for entry in entries.flatten() {
        let Some(n) = entry.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
        if in_use.contains(&n) {
            continue;
        }
        let dir = entry.path();
        if let Some(m) = read_marker(&dir) {
            if m.version_dir != target && clear_links(&dir, &m).is_ok() {
                released += 1;
            }
        }
    }
    released
}

/// Delete a slot: its links (never what they point to), its own
/// ClientSettings folder, and the slot folder if nothing else is left in it.
pub fn remove(data_root: &Path, slot: u32) -> Result<()> {
    let dir = slot_dir(data_root, slot);
    if is_link(&dir) {
        return Ok(remove_link(&dir)?);
    }
    if !dir.is_dir() {
        return Ok(());
    }
    if let Some(m) = read_marker(&dir) {
        clear_links(&dir, &m)?;
    }
    let own = dir.join(OWN_DIR);
    if own.is_dir() && !is_link(&own) {
        std::fs::remove_dir_all(&own)?;
    }
    std::fs::remove_dir(&dir)
        .map_err(|e| Error::invalid(format!("slot {} has files Mastermind didn't make ({e})", dir.display())))
}

/// Lowest slot number not in `used`, starting at 1.
pub fn first_free(used: &[u32]) -> u32 {
    (1..).find(|n| !used.contains(n)).expect("unbounded range")
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn fake_version(root: &Path, name: &str) -> PathBuf {
        let v = root.join("Versions").join(name);
        std::fs::create_dir_all(v.join("content").join("fonts")).unwrap();
        std::fs::create_dir_all(v.join(OWN_DIR)).unwrap();
        std::fs::write(v.join(PLAYER_EXE), name.as_bytes()).unwrap();
        std::fs::write(v.join("RobloxPlayerBeta.dll"), b"dll").unwrap();
        std::fs::write(v.join("content").join("fonts").join("a.ttf"), b"font").unwrap();
        std::fs::create_dir_all(v.join("shaders")).unwrap();
        std::fs::write(v.join("shaders").join("s.bin"), b"shader").unwrap();
        std::fs::write(v.join(OWN_DIR).join("ClientAppSettings.json"), br#"{"FFlagShared":true}"#).unwrap();
        v
    }

    #[test]
    fn slots_mirror_the_version_folder_with_their_own_client_settings() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let v1 = fake_version(dir.path(), "version-1");
        let exe = prepare(&data, 1, &v1).unwrap();
        let slot = slot_dir(&data, 1);
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "version-1");
        assert!(exe.starts_with(&slot));
        // Top-level folders are real (Roblox rejects a junction there); what's
        // inside them is linked.
        assert!(slot.join("content").is_dir() && !is_link(&slot.join("content")));
        assert!(is_link(&slot.join("content").join("fonts")));
        assert_eq!(std::fs::read(slot.join("content").join("fonts").join("a.ttf")).unwrap(), b"font");
        assert_eq!(std::fs::read(slot.join("shaders").join("s.bin")).unwrap(), b"shader");
        assert_eq!(std::fs::read(slot.join("RobloxPlayerBeta.dll")).unwrap(), b"dll");
        // ClientSettings is the slot's own, not the install's.
        assert!(!is_link(&slot.join(OWN_DIR)));
        assert!(!slot.join(OWN_DIR).join("ClientAppSettings.json").exists());
        std::fs::write(slot.join(OWN_DIR).join("ClientAppSettings.json"), b"{}").unwrap();
        assert_eq!(
            std::fs::read_to_string(v1.join(OWN_DIR).join("ClientAppSettings.json")).unwrap(),
            r#"{"FFlagShared":true}"#
        );
        // Idempotent.
        assert_eq!(prepare(&data, 1, &v1).unwrap(), exe);
    }

    #[test]
    fn slots_follow_roblox_updates_without_touching_the_old_install() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let v1 = fake_version(dir.path(), "version-1");
        let v2 = fake_version(dir.path(), "version-2");
        prepare(&data, 1, &v1).unwrap();
        let exe = prepare(&data, 1, &v2).unwrap();
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "version-2");
        // Removing the old links left the old version intact.
        assert_eq!(std::fs::read_to_string(v1.join(PLAYER_EXE)).unwrap(), "version-1");
        assert!(v1.join("content").join("fonts").join("a.ttf").is_file());
    }

    #[test]
    fn upgrades_a_junction_slot_from_older_versions() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let v1 = fake_version(dir.path(), "version-1");
        std::fs::create_dir_all(slots_root(&data)).unwrap();
        junction::create(&v1, slot_dir(&data, 2)).unwrap();
        prepare(&data, 2, &v1).unwrap();
        assert!(!is_link(&slot_dir(&data, 2)));
        // The install behind the old junction is untouched.
        assert!(v1.join(OWN_DIR).join("ClientAppSettings.json").is_file());
        assert!(v1.join(PLAYER_EXE).is_file());
    }

    #[test]
    fn releases_outdated_idle_slots_only() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let v1 = fake_version(dir.path(), "version-1");
        let v2 = fake_version(dir.path(), "version-2");
        prepare(&data, 1, &v1).unwrap();
        prepare(&data, 2, &v1).unwrap();
        prepare(&data, 3, &v2).unwrap();
        assert_eq!(release_outdated(&data, &v2, &[2]), 1);
        assert!(!slot_dir(&data, 1).join(PLAYER_EXE).exists());
        assert!(slot_dir(&data, 2).join(PLAYER_EXE).exists());
        assert!(slot_dir(&data, 3).join(PLAYER_EXE).exists());
        assert!(v1.join(PLAYER_EXE).is_file());
    }

    #[test]
    fn removing_a_slot_leaves_the_install_alone() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let v = fake_version(dir.path(), "version-1");
        prepare(&data, 1, &v).unwrap();
        std::fs::write(slot_dir(&data, 1).join(OWN_DIR).join("ClientAppSettings.json"), b"{}").unwrap();
        remove(&data, 1).unwrap();
        assert!(!slot_dir(&data, 1).exists());
        assert!(v.join("content").join("fonts").join("a.ttf").is_file());
        assert!(v.join(OWN_DIR).join("ClientAppSettings.json").is_file());
        assert!(v.join(PLAYER_EXE).is_file());
    }

    #[test]
    fn refuses_to_clobber_a_real_folder() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let v = fake_version(dir.path(), "version-1");
        let slot = slot_dir(&data, 3);
        std::fs::create_dir_all(&slot).unwrap();
        std::fs::write(slot.join("keep.txt"), b"mine").unwrap();
        assert!(prepare(&data, 3, &v).is_err());
        assert!(slot.join("keep.txt").is_file());
    }

    #[test]
    fn first_free_slot() {
        assert_eq!(first_free(&[]), 1);
        assert_eq!(first_free(&[1, 2, 4]), 3);
    }
}
