//! Per-client launch paths.
//!
//! Roblox (tested on 0.749) decides whether another client is already running
//! by a mutex named after its own executable path
//! (`C:_…_RobloxPlayerBeta.exe.mtx`). A second client started from the same
//! path hands its launch to the first one and exits; started on another
//! desktop, it crashes trying to message the first one's window.
//!
//! Each client therefore starts from its own path: `<data>/slots/NN`, an NTFS
//! directory junction pointing at the current Roblox version folder. Same
//! files, different path, so each client sees its own mutex name. Nothing in
//! Roblox's install or processes is modified. The old trick of holding
//! `ROBLOX_singletonMutex` / `ROBLOX_singletonEvent` no longer has any effect.

use crate::process::PLAYER_EXE;
use crate::{Error, Result};
use std::path::{Path, PathBuf};

pub fn slots_root(data_root: &Path) -> PathBuf {
    data_root.join("slots")
}

pub fn slot_dir(data_root: &Path, slot: u32) -> PathBuf {
    slots_root(data_root).join(format!("{slot:02}"))
}

/// Make `slot` point at `version_dir` and return the executable path to launch.
/// Only call this for a slot no running client uses: an outdated junction is
/// re-pointed in place.
#[cfg(windows)]
pub fn prepare(data_root: &Path, slot: u32, version_dir: &Path) -> Result<PathBuf> {
    let dir = slot_dir(data_root, slot);
    std::fs::create_dir_all(slots_root(data_root))?;
    let target = std::fs::canonicalize(version_dir)?;
    if dir.exists() || std::fs::symlink_metadata(&dir).is_ok() {
        let current = junction::get_target(&dir).ok().and_then(|t| std::fs::canonicalize(t).ok());
        if current.as_deref() == Some(target.as_path()) {
            return Ok(dir.join(PLAYER_EXE));
        }
        if junction::exists(&dir).unwrap_or(false) {
            junction::delete(&dir)?;
        }
        // An empty plain directory (or one left after delete) is removed; anything
        // else is left alone rather than deleted.
        std::fs::remove_dir(&dir).map_err(|e| {
            Error::invalid(format!("slot folder {} isn't a Mastermind junction ({e}); remove it and retry", dir.display()))
        })?;
    }
    junction::create(&target, &dir)?;
    let exe = dir.join(PLAYER_EXE);
    if !exe.is_file() {
        return Err(Error::NotFound(format!("{} through slot {slot}", PLAYER_EXE)));
    }
    Ok(exe)
}

#[cfg(not(windows))]
pub fn prepare(_data_root: &Path, _slot: u32, _version_dir: &Path) -> Result<PathBuf> {
    Err(Error::Unsupported("launch slots need NTFS junctions (Windows)"))
}

/// Lowest slot number not in `used`, starting at 1.
pub fn first_free(used: &[u32]) -> u32 {
    (1..).find(|n| !used.contains(n)).expect("unbounded range")
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn junction_slots_point_at_the_version_folder_and_follow_updates() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let v1 = dir.path().join("Versions").join("version-1");
        let v2 = dir.path().join("Versions").join("version-2");
        for v in [&v1, &v2] {
            std::fs::create_dir_all(v).unwrap();
            std::fs::write(v.join(PLAYER_EXE), v.file_name().unwrap().to_string_lossy().as_bytes()).unwrap();
        }
        let exe = prepare(&data, 1, &v1).unwrap();
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "version-1");
        assert!(exe.starts_with(slot_dir(&data, 1)));
        // Idempotent.
        assert_eq!(prepare(&data, 1, &v1).unwrap(), exe);
        // Roblox updated: the slot is re-pointed.
        let exe2 = prepare(&data, 1, &v2).unwrap();
        assert_eq!(std::fs::read_to_string(&exe2).unwrap(), "version-2");
        // The real version folder is untouched by slot management.
        assert!(v1.join(PLAYER_EXE).is_file());
    }

    #[test]
    fn refuses_to_clobber_a_real_folder() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let v = dir.path().join("version-1");
        std::fs::create_dir_all(&v).unwrap();
        std::fs::write(v.join(PLAYER_EXE), b"x").unwrap();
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
