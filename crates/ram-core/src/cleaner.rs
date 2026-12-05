//! One-click Roblox cache cleaner. Only ever deletes inside known Roblox
//! cache/log folders, never follows symlinks or junctions, and skips files a
//! running client still has open.

use crate::model::CleanReport;
use std::path::{Path, PathBuf};

pub fn cache_locations() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(local) = crate::paths::local_app_data() {
        v.push(local.join("Roblox").join("logs"));
        v.push(local.join("Roblox").join("Downloads"));
        v.push(local.join("Temp").join("Roblox"));
    }
    v
}

pub fn clean(locations: &[PathBuf]) -> CleanReport {
    let mut report = CleanReport::default();
    for loc in locations {
        if !loc.is_dir() {
            continue;
        }
        report.locations.push(loc.display().to_string());
        clean_dir_contents(loc, &mut report);
    }
    report
}

fn clean_dir_contents(dir: &Path, report: &mut CleanReport) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        if meta.file_type().is_symlink() || is_reparse_point(&meta) {
            continue;
        }
        if meta.is_dir() {
            clean_dir_contents(&path, report);
            let _ = std::fs::remove_dir(&path);
        } else {
            let size = meta.len();
            match std::fs::remove_file(&path) {
                Ok(()) => {
                    report.files_removed += 1;
                    report.bytes_freed += size;
                }
                Err(_) => report.skipped_in_use += 1,
            }
        }
    }
}

#[cfg(windows)]
fn is_reparse_point(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_meta: &std::fs::Metadata) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_contents_but_keeps_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("logs");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("a.log"), b"12345").unwrap();
        std::fs::write(root.join("sub").join("b.log"), b"123").unwrap();
        let r = clean(&[root.clone(), dir.path().join("missing")]);
        assert_eq!(r.files_removed, 2);
        assert_eq!(r.bytes_freed, 8);
        assert_eq!(r.locations.len(), 1);
        assert!(root.is_dir());
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
    }
}
