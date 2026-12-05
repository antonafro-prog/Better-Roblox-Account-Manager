//! `ClientSettings/ClientAppSettings.json` manager.
//!
//! Only touches keys it wrote itself (tracked in a sidecar file), so any flags
//! the user or another tool set by hand survive apply/clear. Presets stick to
//! flags on Roblox's local-config allowlist; anything else is ignored by the
//! client anyway.

use crate::model::FFlagPreset;
use crate::{store, Error, Result};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const SETTINGS_DIR: &str = "ClientSettings";
const SETTINGS_FILE: &str = "ClientAppSettings.json";
const SIDECAR_FILE: &str = ".mastermind-managed.json";

pub fn settings_path(version_dir: &Path) -> PathBuf {
    version_dir.join(SETTINGS_DIR).join(SETTINGS_FILE)
}

fn sidecar_path(version_dir: &Path) -> PathBuf {
    version_dir.join(SETTINGS_DIR).join(SIDECAR_FILE)
}

pub fn preset_flags(preset: FFlagPreset, fps_cap: u32, prefer_d3d11: bool) -> BTreeMap<String, Value> {
    let mut m: BTreeMap<String, Value> = BTreeMap::new();
    let mut set = |k: &str, v: Value| {
        m.insert(k.to_string(), v);
    };
    match preset {
        FFlagPreset::None => {}
        FFlagPreset::Balanced => {
            set("FIntDebugForceMSAASamples", json!(1));
            set("FIntFRMMaxGrassDistance", json!(0));
            set("FIntFRMMinGrassDistance", json!(0));
        }
        FFlagPreset::Low => {
            set("DFIntDebugFRMQualityLevelOverride", json!(3));
            set("FIntDebugForceMSAASamples", json!(0));
            set("FIntFRMMaxGrassDistance", json!(0));
            set("FIntFRMMinGrassDistance", json!(0));
            set("DFFlagTextureQualityOverrideEnabled", json!(true));
            set("DFIntTextureQualityOverride", json!(1));
        }
        FFlagPreset::Potato | FFlagPreset::UltraPotato => {
            set("DFIntDebugFRMQualityLevelOverride", json!(1));
            set("FIntDebugForceMSAASamples", json!(0));
            set("FIntFRMMaxGrassDistance", json!(0));
            set("FIntFRMMinGrassDistance", json!(0));
            set("DFFlagTextureQualityOverrideEnabled", json!(true));
            set("DFIntTextureQualityOverride", json!(0));
            set("FFlagDebugSkyGray", json!(true));
            set("DFFlagDebugPauseVoxelizer", json!(true));
            set("DFIntCSGLevelOfDetailSwitchingDistance", json!(0));
            set("DFIntCSGLevelOfDetailSwitchingDistanceL12", json!(0));
            set("DFIntCSGLevelOfDetailSwitchingDistanceL23", json!(0));
            set("DFIntCSGLevelOfDetailSwitchingDistanceL34", json!(0));
        }
    }
    let fps = match (preset, fps_cap) {
        (_, cap) if cap > 0 => Some(cap),
        (FFlagPreset::Potato, _) => Some(30),
        (FFlagPreset::UltraPotato, _) => Some(15),
        _ => None,
    };
    if let Some(cap) = fps {
        set("DFIntTaskSchedulerTargetFps", json!(cap));
    }
    if prefer_d3d11 {
        set("FFlagDebugGraphicsPreferD3D11", json!(true));
    }
    m
}

fn flag_name_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(?:D|S)?F(Flag|Int|String|Log)[A-Za-z0-9_]{2,120}$").unwrap())
}

/// Check that custom flags are well-formed and typed the way their prefix says.
pub fn validate_custom(flags: &BTreeMap<String, Value>) -> Result<()> {
    for (k, v) in flags {
        let caps = flag_name_re()
            .captures(k)
            .ok_or_else(|| Error::invalid(format!("'{k}' isn't a valid FFlag name")))?;
        let ok = match &caps[1] {
            "Flag" => v.is_boolean() || v.as_str().map(|s| s == "True" || s == "False").unwrap_or(false),
            "Int" | "Log" => v.is_i64() || v.as_str().map(|s| s.parse::<i64>().is_ok()).unwrap_or(false),
            _ => v.is_string(),
        };
        if !ok {
            return Err(Error::invalid(format!("'{k}' has the wrong value type")));
        }
    }
    Ok(())
}

pub fn read_current(version_dir: &Path) -> Result<BTreeMap<String, Value>> {
    let path = settings_path(version_dir);
    match std::fs::read(&path) {
        Ok(b) => {
            let v: Value = serde_json::from_slice(&b).unwrap_or(Value::Object(Map::new()));
            Ok(v.as_object().map(|o| o.clone().into_iter().collect()).unwrap_or_default())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(e.into()),
    }
}

pub fn managed_keys(version_dir: &Path) -> Vec<String> {
    store::read_json_or_default(&sidecar_path(version_dir)).unwrap_or_default()
}

/// Replace the flags Mastermind manages with `flags`, leaving others intact.
pub fn apply(version_dir: &Path, flags: &BTreeMap<String, Value>) -> Result<()> {
    if !version_dir.is_dir() {
        return Err(Error::NotFound(format!("Roblox version folder {}", version_dir.display())));
    }
    let path = settings_path(version_dir);
    let mut current = match std::fs::read(&path) {
        Ok(b) => match serde_json::from_slice::<Value>(&b) {
            Ok(Value::Object(o)) => o,
            _ => {
                // Corrupt file: keep a copy instead of silently discarding it.
                let backup = path.with_extension("json.corrupt");
                let _ = std::fs::copy(&path, backup);
                Map::new()
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Map::new(),
        Err(e) => return Err(e.into()),
    };
    for k in managed_keys(version_dir) {
        current.remove(&k);
    }
    for (k, v) in flags {
        current.insert(k.clone(), v.clone());
    }
    store::write_json_atomic(&path, &Value::Object(current))?;
    let keys: Vec<&String> = flags.keys().collect();
    store::write_json_atomic(&sidecar_path(version_dir), &keys)?;
    Ok(())
}

pub fn clear(version_dir: &Path) -> Result<()> {
    apply(version_dir, &BTreeMap::new())
}

/// Flags in the install's file that Mastermind didn't write: the user's own,
/// carried into every launch slot.
pub fn own_flags(version_dir: &Path) -> BTreeMap<String, Value> {
    let mut flags = read_current(version_dir).unwrap_or_default();
    for k in managed_keys(version_dir) {
        flags.remove(&k);
    }
    flags
}

/// The settings file for one client launched from a slot folder
/// (see [`crate::slots`]). Replaces the whole file: the slot is Mastermind's.
pub fn write_for_slot(slot_dir: &Path, flags: &BTreeMap<String, Value>) -> Result<()> {
    let map: Map<String, Value> = flags.clone().into_iter().collect();
    store::write_json_atomic(&settings_path(slot_dir), &Value::Object(map))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_get_the_users_own_flags_plus_theirs() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("install");
        let slot = dir.path().join("slot");
        std::fs::create_dir_all(&install).unwrap();
        std::fs::create_dir_all(settings_path(&install).parent().unwrap()).unwrap();
        std::fs::write(settings_path(&install), br#"{"FFlagMine":true}"#).unwrap();
        apply(&install, &preset_flags(FFlagPreset::Potato, 0, false)).unwrap();
        let own = own_flags(&install);
        assert_eq!(own.len(), 1);
        assert_eq!(own["FFlagMine"], json!(true));

        let mut flags = own.clone();
        flags.insert("DFIntTaskSchedulerTargetFps".into(), json!(20));
        write_for_slot(&slot, &flags).unwrap();
        let written = read_current(&slot).unwrap();
        assert_eq!(written, flags);
        // An excluded account gets only the user's own flags.
        write_for_slot(&slot, &own).unwrap();
        assert_eq!(read_current(&slot).unwrap(), own);
    }

    #[test]
    fn apply_preserves_foreign_flags_and_clear_removes_ours() {
        let dir = tempfile::tempdir().unwrap();
        let v = dir.path();
        std::fs::create_dir_all(v.join(SETTINGS_DIR)).unwrap();
        std::fs::write(settings_path(v), r#"{"FFlagUserOwned": true}"#).unwrap();

        apply(v, &preset_flags(FFlagPreset::Potato, 0, false)).unwrap();
        let cur = read_current(v).unwrap();
        assert_eq!(cur["FFlagUserOwned"], json!(true));
        assert_eq!(cur["DFIntTaskSchedulerTargetFps"], json!(30));

        // Switching presets drops keys the new preset doesn't set.
        apply(v, &preset_flags(FFlagPreset::Balanced, 60, false)).unwrap();
        let cur = read_current(v).unwrap();
        assert!(!cur.contains_key("FFlagDebugSkyGray"));
        assert_eq!(cur["DFIntTaskSchedulerTargetFps"], json!(60));

        clear(v).unwrap();
        let cur = read_current(v).unwrap();
        assert_eq!(cur.len(), 1);
        assert!(cur.contains_key("FFlagUserOwned"));
    }

    #[test]
    fn corrupt_file_is_backed_up() {
        let dir = tempfile::tempdir().unwrap();
        let v = dir.path();
        std::fs::create_dir_all(v.join(SETTINGS_DIR)).unwrap();
        std::fs::write(settings_path(v), "{not json").unwrap();
        apply(v, &preset_flags(FFlagPreset::Low, 0, true)).unwrap();
        assert!(settings_path(v).with_extension("json.corrupt").exists());
        assert_eq!(read_current(v).unwrap()["FFlagDebugGraphicsPreferD3D11"], json!(true));
    }

    #[test]
    fn custom_validation() {
        let mut ok = BTreeMap::new();
        ok.insert("FFlagFoo".to_string(), json!(true));
        ok.insert("DFIntBar".to_string(), json!(5));
        ok.insert("FStringBaz".to_string(), json!("x"));
        assert!(validate_custom(&ok).is_ok());
        let mut bad = BTreeMap::new();
        bad.insert("FIntFoo".to_string(), json!("not a number"));
        assert!(validate_custom(&bad).is_err());
        let mut bad_name = BTreeMap::new();
        bad_name.insert("../../evil".to_string(), json!(1));
        assert!(validate_custom(&bad_name).is_err());
    }
}
