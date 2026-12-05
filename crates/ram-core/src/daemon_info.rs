//! Discovery file the daemon writes so the UI and CLI can find and
//! authenticate to it: `<data dir>/daemon.json`.

use crate::paths::AppPaths;
use crate::{store, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DaemonInfo {
    pub port: u16,
    pub token: String,
    pub pid: u32,
    pub version: String,
    pub started_at: DateTime<Utc>,
}

impl DaemonInfo {
    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn read(paths: &AppPaths) -> Option<Self> {
        let bytes = std::fs::read(paths.daemon_file()).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    pub fn write(&self, paths: &AppPaths) -> Result<()> {
        store::write_json_atomic(&paths.daemon_file(), self)
    }

    pub fn remove(paths: &AppPaths) {
        let _ = std::fs::remove_file(paths.daemon_file());
    }
}
