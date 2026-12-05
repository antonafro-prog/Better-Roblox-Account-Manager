//! Where Mastermind keeps its data.
//!
//! Installed mode uses `%APPDATA%\Mastermind` (or the platform equivalent).
//! Portable mode is switched on by a `portable.flag` file next to the
//! executable and keeps everything in `./data` beside it, with no registry or
//! credential-manager writes.

use std::path::{Path, PathBuf};

pub const DATA_DIR_NAME: &str = "Mastermind";
pub const PORTABLE_FLAG: &str = "portable.flag";

#[derive(Clone, Debug)]
pub struct AppPaths {
    pub root: PathBuf,
    pub portable: bool,
}

impl AppPaths {
    /// Resolve the data directory. `RAM_DATA_DIR` overrides everything, which
    /// is what the tests and multi-profile setups use.
    pub fn detect() -> Self {
        if let Ok(dir) = std::env::var("RAM_DATA_DIR") {
            if !dir.trim().is_empty() {
                return Self { root: PathBuf::from(dir), portable: false };
            }
        }
        if let Some(exe_dir) = exe_dir() {
            if exe_dir.join(PORTABLE_FLAG).exists() {
                return Self { root: exe_dir.join("data"), portable: true };
            }
        }
        let base = dirs::data_dir().unwrap_or_else(|| PathBuf::from("."));
        Self { root: base.join(DATA_DIR_NAME), portable: false }
    }

    pub fn at(root: impl Into<PathBuf>, portable: bool) -> Self {
        Self { root: root.into(), portable }
    }

    pub fn ensure(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.root)?;
        std::fs::create_dir_all(self.logs_dir())?;
        std::fs::create_dir_all(self.analytics_dir())?;
        std::fs::create_dir_all(self.backups_dir())?;
        Ok(())
    }

    pub fn accounts_file(&self) -> PathBuf {
        self.root.join("accounts.json")
    }
    pub fn secrets_file(&self) -> PathBuf {
        self.root.join("secrets.bin")
    }
    pub fn portable_key_file(&self) -> PathBuf {
        self.root.join("master.key.dpapi")
    }
    pub fn settings_file(&self) -> PathBuf {
        self.root.join("settings.json")
    }
    pub fn schedules_file(&self) -> PathBuf {
        self.root.join("schedules.json")
    }
    pub fn daemon_file(&self) -> PathBuf {
        self.root.join("daemon.json")
    }
    pub fn logs_dir(&self) -> PathBuf {
        self.root.join("logs")
    }
    pub fn analytics_dir(&self) -> PathBuf {
        self.root.join("analytics")
    }
    pub fn backups_dir(&self) -> PathBuf {
        self.root.join("backups")
    }
    pub fn sessions_history_file(&self) -> PathBuf {
        self.analytics_dir().join("sessions.jsonl")
    }
    pub fn economy_history_file(&self) -> PathBuf {
        self.analytics_dir().join("economy.jsonl")
    }
}

pub fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf))
}

/// `%LOCALAPPDATA%` on Windows, the platform cache/data dir elsewhere.
pub fn local_app_data() -> Option<PathBuf> {
    dirs::data_local_dir()
}
