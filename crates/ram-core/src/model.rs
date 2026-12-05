//! The typed contract shared by the daemon API, the CLI and the React UI.
//! `cargo test -p ram-core` regenerates `src/bindings/*.ts` from these types.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use ts_rs::TS;

// ---------------------------------------------------------------- accounts

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum AccountStatus {
    #[default]
    Unknown,
    Valid,
    Expired,
    Warned,
    Banned,
}

impl AccountStatus {
    pub fn is_launchable(self) -> bool {
        matches!(self, AccountStatus::Unknown | AccountStatus::Valid)
    }
    pub fn is_flagged(self) -> bool {
        matches!(self, AccountStatus::Warned | AccountStatus::Banned)
    }
}

/// Account metadata. Secrets (cookie, 2FA seed) never live here; they are in
/// the encrypted secret store keyed by `id`.
#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct Account {
    pub id: String,
    #[ts(type = "number")]
    pub user_id: u64,
    pub username: String,
    pub display_name: String,
    pub alias: Option<String>,
    pub group: Option<String>,
    pub tags: Vec<String>,
    pub notes: String,
    pub status: AccountStatus,
    pub moderation_note: Option<String>,
    pub has_totp: bool,
    #[ts(type = "number | null")]
    pub robux: Option<i64>,
    pub last_validated: Option<DateTime<Utc>>,
    pub last_launched: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    /// Set while a `.ramshare` launch pass or import marks the account as in use elsewhere.
    pub shared_in_use: bool,
    /// Launch profile id. `None` uses the group's profile, or the global
    /// settings if the group has none.
    pub profile: Option<String>,
}

impl Default for Account {
    fn default() -> Self {
        Self {
            id: String::new(),
            user_id: 0,
            username: String::new(),
            display_name: String::new(),
            alias: None,
            group: None,
            tags: Vec::new(),
            notes: String::new(),
            status: AccountStatus::Unknown,
            moderation_note: None,
            has_totp: false,
            robux: None,
            last_validated: None,
            last_launched: None,
            created_at: Utc::now(),
            shared_in_use: false,
            profile: None,
        }
    }
}

impl Account {
    pub fn label(&self) -> &str {
        self.alias.as_deref().filter(|a| !a.is_empty()).unwrap_or(&self.username)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AddAccountRequest {
    pub cookie: String,
    pub alias: Option<String>,
    pub group: Option<String>,
    pub totp_secret: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct UpdateAccountRequest {
    pub alias: Option<String>,
    /// `Some("")` clears the group.
    pub group: Option<String>,
    pub tags: Option<Vec<String>>,
    pub notes: Option<String>,
    /// `Some("")` removes the 2FA secret.
    pub totp_secret: Option<String>,
    pub cookie: Option<String>,
    /// Launch profile id; `Some("")` goes back to the group's profile.
    #[ts(optional)]
    pub profile: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TotpCode {
    pub code: String,
    pub remaining_secs: u32,
    pub period: u32,
}

// ---------------------------------------------------------------- launching

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export)]
pub enum LaunchTarget {
    /// Open the Roblox app signed in, without joining a game.
    Home,
    #[serde(rename_all = "camelCase")]
    Place {
        #[ts(type = "number")]
        place_id: u64,
    },
    #[serde(rename_all = "camelCase")]
    Server {
        #[ts(type = "number")]
        place_id: u64,
        job_id: String,
    },
    #[serde(rename_all = "camelCase")]
    Private {
        #[ts(type = "number")]
        place_id: u64,
        link_code: Option<String>,
        access_code: Option<String>,
    },
    /// Resolve the leader's current server through the Presence API at launch time.
    #[serde(rename_all = "camelCase")]
    Follow { leader_account_id: String },
}

impl LaunchTarget {
    pub fn place_id(&self) -> Option<u64> {
        match self {
            LaunchTarget::Place { place_id }
            | LaunchTarget::Server { place_id, .. }
            | LaunchTarget::Private { place_id, .. } => Some(*place_id),
            _ => None,
        }
    }
    pub fn describe(&self) -> String {
        match self {
            LaunchTarget::Home => "Roblox home".into(),
            LaunchTarget::Place { place_id } => format!("place {place_id}"),
            LaunchTarget::Server { place_id, job_id } => {
                format!("place {place_id} server {}", &job_id[..job_id.len().min(8)])
            }
            LaunchTarget::Private { place_id, .. } => format!("private server in place {place_id}"),
            LaunchTarget::Follow { .. } => "leader's server".into(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LaunchRequest {
    #[serde(default)]
    pub account_ids: Vec<String>,
    /// Launch every launchable account in this group (in addition to `accountIds`).
    #[serde(default)]
    pub group: Option<String>,
    /// Either a structured target or `link` (free text: place ID, game URL, VIP link, share link).
    #[serde(default)]
    pub target: Option<LaunchTarget>,
    #[serde(default)]
    pub link: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct KillRequest {
    pub account_ids: Vec<String>,
    pub group: Option<String>,
    pub all: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FollowRequest {
    pub leader_account_id: String,
    pub follower_account_ids: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ParsedLinkView {
    pub target: Option<LaunchTarget>,
    pub share_code: Option<String>,
    pub description: String,
}

// ---------------------------------------------------------------- sessions

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SessionState {
    Queued,
    Launching,
    Joining,
    InGame,
    Rejoining,
    Disconnected,
    Stopped,
}

impl SessionState {
    pub fn is_active(self) -> bool {
        matches!(
            self,
            SessionState::Queued
                | SessionState::Launching
                | SessionState::Joining
                | SessionState::InGame
                | SessionState::Rejoining
        )
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Session {
    pub account_id: String,
    pub pid: Option<u32>,
    pub state: SessionState,
    pub target: LaunchTarget,
    #[ts(type = "number | null")]
    pub place_id: Option<u64>,
    pub job_id: Option<String>,
    pub started_at: DateTime<Utc>,
    pub state_since: DateTime<Utc>,
    pub last_disconnect_code: Option<u32>,
    pub last_disconnect_reason: Option<String>,
    pub rejoin_attempts: u32,
    pub next_rejoin_at: Option<DateTime<Utc>>,
    pub log_file: Option<String>,
    /// Launch slot (its own path to the Roblox folder) the client started from.
    pub slot: Option<u32>,
    /// Hidden desktop the client runs on; `None` means the normal desktop.
    pub desktop: Option<String>,
    /// Name of the launch profile it started with.
    pub profile: Option<String>,
    /// Whether its memory is trimmed while it's not in front.
    pub trim_memory: bool,
    /// Memory in use, refreshed every few seconds.
    pub memory_mb: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DesktopInfo {
    pub name: String,
    /// The group it belongs to, as shown to the user.
    pub label: String,
    pub clients: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ViewRequest {
    pub name: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionLog {
    pub account_id: String,
    pub log_file: Option<String>,
    pub lines: Vec<String>,
}

// ---------------------------------------------------------------- events & fleet

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum EventLevel {
    Info,
    Success,
    Warn,
    Error,
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EventEntry {
    #[ts(type = "number")]
    pub id: u64,
    pub at: DateTime<Utc>,
    pub level: EventLevel,
    pub account_id: Option<String>,
    pub message: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SystemStats {
    pub ram_used_pct: f32,
    #[ts(type = "number")]
    pub ram_used_mb: u64,
    #[ts(type = "number")]
    pub ram_total_mb: u64,
    pub cpu_pct: f32,
    pub roblox_processes: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FleetSummary {
    pub version: String,
    pub daemon_started_at: DateTime<Utc>,
    pub data_dir: String,
    pub portable: bool,
    pub total_accounts: u32,
    pub valid_accounts: u32,
    pub flagged_accounts: u32,
    pub expired_accounts: u32,
    pub active_sessions: u32,
    pub in_game: u32,
    pub rejoining: u32,
    pub queued: u32,
    #[ts(type = "number")]
    pub total_robux: i64,
    pub stats: SystemStats,
    pub queue_paused_reason: Option<String>,
    pub multi_instance_active: bool,
    /// Another program holds Roblox's single-instance lock: a Roblox client
    /// opened outside Mastermind, or another account manager. Clients may
    /// close each other until it's closed.
    pub multi_instance_waiting: bool,
    /// Roblox clients running that Mastermind didn't start. When the lock is
    /// taken and this is above zero, the holder is almost always one of them.
    pub outside_clients: u32,
    /// Roblox's background tray processes (no window, no game). One of these
    /// can hold the lock too.
    pub tray_processes: u32,
    pub hidden_desktops: bool,
    pub viewing_desktop: bool,
    pub roblox: Option<RobloxInstall>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RobloxInstall {
    pub exe: String,
    pub version_dir: String,
    pub version: String,
    pub source: String,
}

// ---------------------------------------------------------------- servers

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ServerInfo {
    pub id: String,
    pub playing: u32,
    pub max_players: u32,
    pub ping: Option<u32>,
    pub fps: Option<f32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ServerPage {
    pub servers: Vec<ServerInfo>,
    pub next_cursor: Option<String>,
}

// ---------------------------------------------------------------- settings

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum FFlagPreset {
    #[default]
    None,
    Balanced,
    Low,
    Potato,
    UltraPotato,
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct FFlagSettings {
    pub preset: FFlagPreset,
    /// 0 = leave Roblox's own cap alone.
    pub fps_cap: u32,
    pub prefer_d3d11: bool,
    pub custom: BTreeMap<String, serde_json::Value>,
    pub apply_on_launch: bool,
    /// Also write the flags into Roblox's own install, so clients opened from
    /// the website get them too. Off: only Mastermind's launches use them.
    pub outside_clients: bool,
}

impl Default for FFlagSettings {
    fn default() -> Self {
        Self {
            preset: FFlagPreset::None,
            fps_cap: 0,
            prefer_d3d11: false,
            custom: BTreeMap::new(),
            apply_on_launch: true,
            outside_clients: false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct TilingSettings {
    pub enabled: bool,
    pub width: u32,
    pub height: u32,
    pub all_monitors: bool,
}

impl Default for TilingSettings {
    fn default() -> Self {
        Self { enabled: false, width: 800, height: 600, all_monitors: true }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct WebhookSettings {
    pub enabled: bool,
    /// Never serialized back from the daemon with the URL; the URL lives in the vault.
    pub has_url: bool,
    pub notify_disconnects: bool,
    pub notify_moderation: bool,
    pub notify_expired: bool,
    pub notify_robux_changes: bool,
    pub notify_crash_loop: bool,
    pub notify_triggers: bool,
}

impl Default for WebhookSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            has_url: false,
            notify_disconnects: true,
            notify_moderation: true,
            notify_expired: true,
            notify_robux_changes: true,
            notify_crash_loop: true,
            notify_triggers: true,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TriggerAction {
    Alert,
    Rejoin,
    Kill,
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RegexTrigger {
    pub id: String,
    pub name: String,
    pub pattern: String,
    pub action: TriggerAction,
    pub enabled: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct Settings {
    /// Start each client from its own launch slot so several can run at once.
    pub multi_instance: bool,
    /// Put each group's clients on its own hidden Windows desktop.
    pub hidden_desktops: bool,
    /// How long "View" shows a hidden desktop before switching back on its own.
    pub view_minutes: u32,
    pub roblox_path_override: Option<String>,
    pub launch_delay_min_ms: u32,
    pub launch_delay_max_ms: u32,
    pub ram_threshold_pct: u32,
    pub lower_priority: bool,
    pub auto_rejoin: bool,
    pub rejoin_server_hop: bool,
    pub rejoin_base_delay_secs: u32,
    pub rejoin_max_delay_secs: u32,
    pub max_rejoin_attempts: u32,
    /// Disconnect codes that end the session without rejoining.
    pub stop_codes: Vec<u32>,
    /// Disconnect codes that also flag the account for review.
    pub flag_codes: Vec<u32>,
    pub validate_interval_mins: u32,
    pub economy_interval_mins: u32,
    pub fflags: FFlagSettings,
    pub tiling: TilingSettings,
    pub webhook: WebhookSettings,
    pub triggers: Vec<RegexTrigger>,
    /// Trim memory of clients that aren't in front, for accounts without a
    /// launch profile.
    pub trim_memory: bool,
    pub profiles: Vec<LaunchProfile>,
    /// Group name → profile id, for accounts that don't pick their own.
    pub group_profiles: BTreeMap<String, String>,
}

/// A saved launch recipe. Accounts without one (directly or through their
/// group) use the global settings.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct LaunchProfile {
    pub id: String,
    pub name: String,
    /// `None` with no frame cap means Roblox's normal graphics: none of
    /// Mastermind's flags. Anything else also gets the global extra flags.
    pub preset: FFlagPreset,
    /// 0 = the preset's own cap, or none.
    pub fps_cap: u32,
    pub hidden_desktop: bool,
    pub trim_memory: bool,
}

impl Default for LaunchProfile {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            preset: FFlagPreset::None,
            fps_cap: 0,
            hidden_desktop: false,
            trim_memory: false,
        }
    }
}

impl LaunchProfile {
    pub fn normal_graphics(&self) -> bool {
        self.preset == FFlagPreset::None && self.fps_cap == 0
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            multi_instance: true,
            hidden_desktops: false,
            view_minutes: 2,
            roblox_path_override: None,
            launch_delay_min_ms: 3_000,
            launch_delay_max_ms: 8_000,
            ram_threshold_pct: 85,
            lower_priority: true,
            auto_rejoin: true,
            rejoin_server_hop: false,
            rejoin_base_delay_secs: 5,
            rejoin_max_delay_secs: 300,
            max_rejoin_attempts: 8,
            stop_codes: vec![264, 273, 600],
            flag_codes: vec![268],
            validate_interval_mins: 30,
            economy_interval_mins: 15,
            fflags: FFlagSettings::default(),
            tiling: TilingSettings::default(),
            webhook: WebhookSettings::default(),
            triggers: Vec::new(),
            trim_memory: false,
            profiles: Vec::new(),
            group_profiles: BTreeMap::new(),
        }
    }
}

impl Settings {
    /// Clamp values that would make the daemon misbehave.
    pub fn sanitized(mut self) -> Self {
        self.launch_delay_min_ms = self.launch_delay_min_ms.clamp(1_000, 120_000);
        self.launch_delay_max_ms = self.launch_delay_max_ms.clamp(self.launch_delay_min_ms, 300_000);
        self.ram_threshold_pct = self.ram_threshold_pct.clamp(30, 99);
        self.rejoin_base_delay_secs = self.rejoin_base_delay_secs.clamp(1, 600);
        self.rejoin_max_delay_secs = self.rejoin_max_delay_secs.clamp(self.rejoin_base_delay_secs, 3_600);
        self.max_rejoin_attempts = self.max_rejoin_attempts.clamp(1, 100);
        self.validate_interval_mins = self.validate_interval_mins.clamp(5, 1_440);
        self.economy_interval_mins = self.economy_interval_mins.clamp(5, 1_440);
        self.view_minutes = self.view_minutes.clamp(1, 60);
        self.tiling.width = self.tiling.width.clamp(320, 3_840);
        self.tiling.height = self.tiling.height.clamp(240, 2_160);
        self.fflags.fps_cap = self.fflags.fps_cap.min(360);
        // Profiles need an id and a name; ids must be unique.
        let mut seen = std::collections::HashSet::new();
        self.profiles.retain(|p| !p.id.trim().is_empty() && seen.insert(p.id.clone()));
        for p in &mut self.profiles {
            p.name = p.name.trim().chars().take(40).collect();
            if p.name.is_empty() {
                p.name = "Untitled profile".into();
            }
            p.fps_cap = p.fps_cap.min(360);
        }
        let ids: std::collections::HashSet<&String> = self.profiles.iter().map(|p| &p.id).collect();
        self.group_profiles.retain(|g, id| !g.trim().is_empty() && ids.contains(id));
        self
    }

    pub fn profile(&self, id: &str) -> Option<&LaunchProfile> {
        self.profiles.iter().find(|p| p.id == id)
    }

    /// The profile an account launches with: its own, else its group's.
    pub fn profile_for(&self, account: &Account) -> Option<&LaunchProfile> {
        account
            .profile
            .as_deref()
            .and_then(|id| self.profile(id))
            .or_else(|| account.group.as_ref().and_then(|g| self.group_profiles.get(g)).and_then(|id| self.profile(id)))
    }

    /// Whether any launch can end up on a hidden desktop.
    pub fn any_hidden(&self) -> bool {
        self.hidden_desktops || self.profiles.iter().any(|p| p.hidden_desktop)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WebhookUpdate {
    /// `Some("")` removes the stored URL.
    pub url: Option<String>,
}

// ---------------------------------------------------------------- scheduler

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export)]
pub enum ScheduleAction {
    #[serde(rename_all = "camelCase")]
    LaunchGroup { group: String, target: LaunchTarget },
    #[serde(rename_all = "camelCase")]
    KillGroup { group: String },
    KillAll,
    ValidateAll,
    RefreshEconomy,
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Schedule {
    pub id: String,
    pub name: String,
    /// Standard 5-field cron in local time, e.g. `0 23 * * *`.
    pub cron: String,
    pub action: ScheduleAction,
    pub enabled: bool,
    pub last_run: Option<DateTime<Utc>>,
    #[serde(default)]
    pub next_run: Option<DateTime<Utc>>,
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ScheduleInput {
    pub name: String,
    pub cron: String,
    pub action: ScheduleAction,
    pub enabled: bool,
}

// ---------------------------------------------------------------- optimizer & maintenance

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FFlagState {
    pub install: Option<RobloxInstall>,
    pub file: Option<String>,
    pub current: BTreeMap<String, serde_json::Value>,
    pub managed_keys: Vec<String>,
    pub preview: BTreeMap<String, serde_json::Value>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CleanReport {
    #[ts(type = "number")]
    pub files_removed: u64,
    #[ts(type = "number")]
    pub bytes_freed: u64,
    #[ts(type = "number")]
    pub skipped_in_use: u64,
    pub locations: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ProtocolStatus {
    pub command: Option<String>,
    pub points_to_existing_file: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FileRequest {
    pub path: String,
    pub passphrase: String,
    /// `.ramshare` only: hours until the packet refuses to import. 0 = never.
    #[serde(default)]
    pub expires_in_hours: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImportReport {
    pub added: u32,
    pub updated: u32,
}

// ---------------------------------------------------------------- analytics

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionRecord {
    pub account_id: String,
    #[ts(type = "number | null")]
    pub place_id: Option<u64>,
    pub started_at: DateTime<Utc>,
    pub ended_at: DateTime<Utc>,
    pub disconnect_code: Option<u32>,
    pub reason: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EconomyRecord {
    pub at: DateTime<Utc>,
    pub account_id: String,
    #[ts(type = "number")]
    pub robux: i64,
    #[ts(type = "number")]
    pub delta: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AccountAnalytics {
    pub account_id: String,
    #[ts(type = "number | null")]
    pub robux: Option<i64>,
    #[ts(type = "number")]
    pub robux_change_7d: i64,
    pub sessions: u32,
    #[ts(type = "number")]
    pub total_uptime_secs: u64,
    #[ts(type = "number")]
    pub avg_uptime_secs: u64,
    pub disconnects: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CodeCount {
    pub code: Option<u32>,
    pub label: String,
    pub count: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RobuxPoint {
    pub at: DateTime<Utc>,
    #[ts(type = "number")]
    pub total: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AnalyticsSummary {
    pub accounts: Vec<AccountAnalytics>,
    pub disconnect_codes: Vec<CodeCount>,
    pub robux_history: Vec<RobuxPoint>,
    #[ts(type = "number")]
    pub total_uptime_secs: u64,
    pub total_sessions: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(id: &str, name: &str) -> LaunchProfile {
        LaunchProfile { id: id.into(), name: name.into(), ..Default::default() }
    }

    #[test]
    fn accounts_use_their_own_profile_then_their_groups() {
        let mut s = Settings::default();
        s.profiles = vec![profile("farm", "Farm"), profile("main", "Main")];
        s.group_profiles.insert("Alts".into(), "farm".into());
        let mut a = Account { group: Some("Alts".into()), ..Default::default() };
        assert_eq!(s.profile_for(&a).map(|p| p.name.as_str()), Some("Farm"));
        a.profile = Some("main".into());
        assert_eq!(s.profile_for(&a).map(|p| p.name.as_str()), Some("Main"));
        // A deleted profile falls back to the group's.
        a.profile = Some("gone".into());
        assert_eq!(s.profile_for(&a).map(|p| p.name.as_str()), Some("Farm"));
        let loner = Account::default();
        assert!(s.profile_for(&loner).is_none());
    }

    #[test]
    fn sanitizing_drops_broken_profiles_and_dangling_group_links() {
        let mut s = Settings::default();
        s.profiles = vec![profile("a", "  "), profile("a", "Dup"), profile("", "No id"), profile("b", "B")];
        s.profiles[3].fps_cap = 9_999;
        s.group_profiles.insert("G1".into(), "a".into());
        s.group_profiles.insert("G2".into(), "missing".into());
        let s = s.sanitized();
        assert_eq!(s.profiles.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(s.profiles[0].name, "Untitled profile");
        assert_eq!(s.profiles[1].fps_cap, 360);
        assert_eq!(s.group_profiles.len(), 1);
    }

    #[test]
    fn normal_graphics_means_no_preset_and_no_cap() {
        let mut p = profile("x", "X");
        assert!(p.normal_graphics());
        p.fps_cap = 60;
        assert!(!p.normal_graphics());
    }
}
