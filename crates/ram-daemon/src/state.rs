//! Shared daemon state and the small helpers every subsystem uses.

use chrono::{DateTime, Utc};
use ram_core::fflags;
use ram_core::governor::SystemMonitor;
use ram_core::logs::LogTail;
use ram_core::model::*;
use ram_core::paths::AppPaths;
use ram_core::desktop::{self, HiddenDesktop};
use ram_core::process;
use ram_core::roblox::RobloxClient;
use ram_core::vault::{self, SecretStore};
use ram_core::webhook::{Notifier, Tone};
use ram_core::{crypto, store};
use regex::Regex;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Instant, SystemTime};
use tokio::sync::Notify;
use zeroize::Zeroizing;

/// Poison-tolerant lock helpers: a panic in one task must not wedge the daemon.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
pub fn read<T>(m: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    m.read().unwrap_or_else(|e| e.into_inner())
}
pub fn write<T>(m: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    m.write().unwrap_or_else(|e| e.into_inner())
}

pub struct SessionRt {
    pub session: Session,
    pub tail: Option<LogTail>,
    pub spawned_at: Option<SystemTime>,
    pub spawned_instant: Option<Instant>,
    pub seen_alive: bool,
    pub intentional_stop: bool,
    pub joining_since: Option<Instant>,
    pub last_trim: Option<Instant>,
}

impl SessionRt {
    pub fn queued(account_id: &str, target: LaunchTarget) -> Self {
        let now = Utc::now();
        Self {
            session: Session {
                account_id: account_id.to_string(),
                pid: None,
                state: SessionState::Queued,
                place_id: target.place_id(),
                target,
                job_id: None,
                started_at: now,
                state_since: now,
                last_disconnect_code: None,
                last_disconnect_reason: None,
                rejoin_attempts: 0,
                next_rejoin_at: None,
                log_file: None,
                slot: None,
                desktop: None,
                profile: None,
                trim_memory: false,
                memory_mb: None,
            },
            tail: None,
            spawned_at: None,
            spawned_instant: None,
            seen_alive: false,
            intentional_stop: false,
            joining_since: None,
            last_trim: None,
        }
    }

    pub fn set_state(&mut self, s: SessionState) {
        if self.session.state != s {
            self.session.state = s;
            self.session.state_since = Utc::now();
        }
    }
}

#[derive(Clone, Debug)]
pub struct QueueItem {
    pub account_id: String,
    pub target: LaunchTarget,
    pub rejoin: bool,
}

#[derive(Clone, Copy)]
pub enum NotifyKind {
    Disconnect,
    Moderation,
    Expired,
    Robux,
    CrashLoop,
    Trigger,
}

pub struct AppState {
    pub paths: AppPaths,
    pub token: String,
    pub started_at: DateTime<Utc>,
    pub accounts: RwLock<Vec<Account>>,
    pub vault: Mutex<SecretStore>,
    pub settings: RwLock<Settings>,
    pub triggers: RwLock<Vec<(RegexTrigger, Regex)>>,
    pub schedules: RwLock<Vec<Schedule>>,
    pub schedule_next: Mutex<HashMap<String, DateTime<Utc>>>,
    pub sessions: Mutex<HashMap<String, SessionRt>>,
    pub queue: Mutex<VecDeque<QueueItem>>,
    pub queue_notify: Notify,
    pub queue_paused: RwLock<Option<String>>,
    pub roblox: RobloxClient,
    pub notifier: Notifier,
    events: Mutex<VecDeque<EventEntry>>,
    next_event_id: AtomicU64,
    pub stats: RwLock<SystemStats>,
    pub monitor: Mutex<SystemMonitor>,
    singleton: Mutex<Option<process::MutexHold>>,
    desktops: Mutex<HashMap<String, Arc<HiddenDesktop>>>,
    /// Recent client PIDs this service started, to recognise the tray
    /// processes they leave behind.
    spawned: Mutex<VecDeque<u32>>,
    pub install: RwLock<Option<RobloxInstall>>,
    pub shutdown: Notify,
    pub vault_backend: &'static str,
}

const MAX_EVENTS: usize = 500;

pub fn compile_triggers(triggers: &[RegexTrigger]) -> Vec<(RegexTrigger, Regex)> {
    triggers
        .iter()
        .filter(|t| t.enabled)
        .filter_map(|t| {
            regex::RegexBuilder::new(&t.pattern)
                .size_limit(1 << 20)
                .build()
                .ok()
                .map(|re| (t.clone(), re))
        })
        .collect()
}

impl AppState {
    pub fn load(paths: AppPaths) -> anyhow::Result<Arc<Self>> {
        paths.ensure()?;
        let provider = vault::provider_for(&paths);
        let vault = SecretStore::open(&paths.secrets_file(), provider.as_ref())?;
        let backend = vault.backend;
        let accounts: Vec<Account> = store::read_json_or_default(&paths.accounts_file())?;
        let mut settings: Settings = store::read_json_or_default::<Settings>(&paths.settings_file())?.sanitized();
        settings.webhook.has_url = vault.contains(vault::WEBHOOK_KEY);
        let schedules: Vec<Schedule> = store::read_json_or_default(&paths.schedules_file())?;
        let install = process::resolve_player(settings.roblox_path_override.as_deref());
        let triggers = compile_triggers(&settings.triggers);

        Ok(Arc::new(Self {
            token: crypto::random_token_hex(32),
            started_at: Utc::now(),
            accounts: RwLock::new(accounts),
            vault: Mutex::new(vault),
            settings: RwLock::new(settings),
            triggers: RwLock::new(triggers),
            schedules: RwLock::new(schedules),
            schedule_next: Mutex::new(HashMap::new()),
            sessions: Mutex::new(HashMap::new()),
            queue: Mutex::new(VecDeque::new()),
            queue_notify: Notify::new(),
            queue_paused: RwLock::new(None),
            roblox: RobloxClient::new()?,
            notifier: Notifier::new()?,
            events: Mutex::new(VecDeque::new()),
            next_event_id: AtomicU64::new(1),
            stats: RwLock::new(SystemStats::default()),
            monitor: Mutex::new(SystemMonitor::new()),
            singleton: Mutex::new(None),
            desktops: Mutex::new(HashMap::new()),
            spawned: Mutex::new(VecDeque::new()),
            install: RwLock::new(install),
            shutdown: Notify::new(),
            vault_backend: backend,
            paths,
        }))
    }

    // ------------------------------------------------------------ events

    pub fn event(&self, level: EventLevel, account_id: Option<&str>, message: impl Into<String>) {
        let message = message.into();
        match level {
            EventLevel::Error => tracing::error!(account = account_id, "{message}"),
            EventLevel::Warn => tracing::warn!(account = account_id, "{message}"),
            _ => tracing::info!(account = account_id, "{message}"),
        }
        let entry = EventEntry {
            id: self.next_event_id.fetch_add(1, Ordering::Relaxed),
            at: Utc::now(),
            level,
            account_id: account_id.map(str::to_string),
            message,
        };
        let mut ev = lock(&self.events);
        if ev.len() == MAX_EVENTS {
            ev.pop_front();
        }
        ev.push_back(entry);
    }

    pub fn events_after(&self, after: u64, limit: usize) -> Vec<EventEntry> {
        let ev = lock(&self.events);
        let mut out: Vec<EventEntry> = ev.iter().filter(|e| e.id > after).cloned().collect();
        if out.len() > limit {
            out.drain(..out.len() - limit);
        }
        out
    }

    // ------------------------------------------------------------ accounts

    pub fn account(&self, id: &str) -> Option<Account> {
        read(&self.accounts).iter().find(|a| a.id == id).cloned()
    }

    pub fn account_label(&self, id: &str) -> String {
        self.account(id).map(|a| a.label().to_string()).unwrap_or_else(|| id.chars().take(8).collect())
    }

    pub fn save_accounts(&self) -> anyhow::Result<()> {
        let snapshot = read(&self.accounts).clone();
        store::write_json_atomic(&self.paths.accounts_file(), &snapshot)?;
        Ok(())
    }

    pub fn update_account<F: FnOnce(&mut Account)>(&self, id: &str, f: F) -> anyhow::Result<Account> {
        let updated = {
            let mut accts = write(&self.accounts);
            let a = accts
                .iter_mut()
                .find(|a| a.id == id)
                .ok_or_else(|| anyhow::anyhow!(ram_core::Error::NotFound(format!("account {id}"))))?;
            f(a);
            a.clone()
        };
        self.save_accounts()?;
        Ok(updated)
    }

    /// Accounts named explicitly plus every account in `group`, de-duplicated.
    pub fn select_accounts(&self, ids: &[String], group: Option<&str>) -> Vec<Account> {
        let accts = read(&self.accounts);
        let mut out: Vec<Account> = Vec::new();
        for a in accts.iter() {
            let by_id = ids.iter().any(|i| i == &a.id);
            let by_group = group
                .filter(|g| !g.is_empty())
                .map(|g| a.group.as_deref().map(|ag| ag.eq_ignore_ascii_case(g)).unwrap_or(false))
                .unwrap_or(false);
            if by_id || by_group {
                out.push(a.clone());
            }
        }
        out
    }

    pub fn cookie(&self, account_id: &str) -> Option<Zeroizing<String>> {
        lock(&self.vault).get(&vault::cookie_key(account_id)).map(|c| Zeroizing::new(c.to_string()))
    }

    pub fn totp_secret(&self, account_id: &str) -> Option<Zeroizing<String>> {
        lock(&self.vault).get(&vault::totp_key(account_id)).map(|c| Zeroizing::new(c.to_string()))
    }

    /// A cookie from any account in good standing, for read-only API calls.
    pub fn any_valid_cookie(&self) -> Option<Zeroizing<String>> {
        let ids: Vec<String> = read(&self.accounts)
            .iter()
            .filter(|a| a.status == AccountStatus::Valid)
            .map(|a| a.id.clone())
            .collect();
        ids.iter().find_map(|id| self.cookie(id))
    }

    // ------------------------------------------------------------ settings & schedules

    pub fn settings(&self) -> Settings {
        read(&self.settings).clone()
    }

    pub fn save_settings(&self, mut s: Settings) -> anyhow::Result<Settings> {
        s = s.sanitized();
        s.webhook.has_url = lock(&self.vault).contains(vault::WEBHOOK_KEY);
        store::write_json_atomic(&self.paths.settings_file(), &s)?;
        *write(&self.triggers) = compile_triggers(&s.triggers);
        *write(&self.settings) = s.clone();
        self.apply_multi_instance();
        Ok(s)
    }

    pub fn save_schedules(&self) -> anyhow::Result<()> {
        let snapshot = read(&self.schedules).clone();
        store::write_json_atomic(&self.paths.schedules_file(), &snapshot)?;
        Ok(())
    }

    // ------------------------------------------------------------ roblox install & multi-instance

    pub fn refresh_install(&self) -> Option<RobloxInstall> {
        let over = read(&self.settings).roblox_path_override.clone();
        let found = process::resolve_player(over.as_deref());
        *write(&self.install) = found.clone();
        found
    }

    /// Hold Roblox's singleton mutex while multiple clients (or hidden
    /// desktops) are on, so running clients don't close when another starts.
    pub fn apply_multi_instance(&self) {
        let wanted = {
            let s = read(&self.settings);
            s.multi_instance || s.any_hidden()
        };
        let mut hold = lock(&self.singleton);
        match (wanted, hold.is_some()) {
            (true, false) => match process::hold_singleton_mutex() {
                Ok(h) => *hold = Some(h),
                Err(e) => tracing::warn!("couldn't hold the Roblox singleton mutex: {e}"),
            },
            (false, true) => *hold = None,
            _ => {}
        }
    }

    /// `(wanted, owned)`: owned is false while another program still holds it.
    pub fn multi_instance_state(&self) -> (bool, bool) {
        let hold = lock(&self.singleton);
        (hold.is_some(), hold.as_ref().map(|h| h.is_owned()).unwrap_or(false))
    }

    /// The hidden desktop with this name, created on first use and kept open
    /// for the life of the service.
    pub fn desktop(&self, name: &str) -> anyhow::Result<Arc<HiddenDesktop>> {
        let mut map = lock(&self.desktops);
        if let Some(d) = map.get(name) {
            return Ok(d.clone());
        }
        let d = Arc::new(HiddenDesktop::open_or_create(name)?);
        map.insert(name.to_string(), d.clone());
        Ok(d)
    }

    /// Hidden desktops that currently have clients, with a readable label.
    pub fn desktop_summary(&self) -> Vec<DesktopInfo> {
        let mut counts: BTreeMap<String, u32> = BTreeMap::new();
        for rt in lock(&self.sessions).values() {
            if let (Some(d), true) = (&rt.session.desktop, rt.session.state.is_active()) {
                *counts.entry(d.clone()).or_default() += 1;
            }
        }
        for name in lock(&self.desktops).keys() {
            counts.entry(name.clone()).or_default();
        }
        counts
            .into_iter()
            .map(|(name, clients)| DesktopInfo {
                label: name.strip_prefix(desktop::PREFIX).unwrap_or(&name).replace('-', " "),
                name,
                clients,
            })
            .collect()
    }

    pub fn desired_fflags(&self) -> BTreeMap<String, serde_json::Value> {
        let f = read(&self.settings).fflags.clone();
        let mut flags = fflags::preset_flags(f.preset, f.fps_cap, f.prefer_d3d11);
        flags.extend(f.custom);
        flags
    }

    /// The settings file one client gets in its launch slot: the user's own
    /// flags from the install, plus Mastermind's from the account's launch
    /// profile, or the global settings if it has none.
    pub fn slot_fflags(&self, profile: Option<&LaunchProfile>, version_dir: &std::path::Path) -> BTreeMap<String, serde_json::Value> {
        let mut flags = fflags::own_flags(version_dir);
        let f = read(&self.settings).fflags.clone();
        match profile {
            Some(p) if p.normal_graphics() => {}
            Some(p) => {
                flags.extend(fflags::preset_flags(p.preset, p.fps_cap, f.prefer_d3d11));
                flags.extend(f.custom);
            }
            None if f.apply_on_launch => flags.extend(self.desired_fflags()),
            None => {}
        }
        flags
    }

    /// Keep Roblox's own install in line with the "clients opened outside
    /// Mastermind" option: write Mastermind's flags there, or take them out.
    /// Returns true if the file changed.
    pub fn sync_install_fflags(&self) -> anyhow::Result<bool> {
        let Some(install) = read(&self.install).clone() else { return Ok(false) };
        let dir = std::path::PathBuf::from(&install.version_dir);
        if read(&self.settings).fflags.outside_clients {
            fflags::apply(&dir, &self.desired_fflags())?;
            Ok(true)
        } else if !fflags::managed_keys(&dir).is_empty() {
            fflags::clear(&dir)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn remember_spawned(&self, pid: u32) {
        let mut s = lock(&self.spawned);
        if s.len() == 256 {
            s.pop_front();
        }
        s.push_back(pid);
    }

    pub fn spawned_pids(&self) -> std::collections::HashSet<u32> {
        lock(&self.spawned).iter().copied().collect()
    }

    // ------------------------------------------------------------ notifications

    pub fn notify(self: &Arc<Self>, kind: NotifyKind, topic: String, title: String, body: String, tone: Tone) {
        let s = read(&self.settings).webhook.clone();
        let wanted = s.enabled
            && match kind {
                NotifyKind::Disconnect => s.notify_disconnects,
                NotifyKind::Moderation => s.notify_moderation,
                NotifyKind::Expired => s.notify_expired,
                NotifyKind::Robux => s.notify_robux_changes,
                NotifyKind::CrashLoop => s.notify_crash_loop,
                NotifyKind::Trigger => s.notify_triggers,
            };
        if !wanted {
            return;
        }
        let Some(url) = lock(&self.vault).get(vault::WEBHOOK_KEY).map(str::to_string) else { return };
        let me = self.clone();
        tokio::spawn(async move {
            if let Err(e) = me.notifier.send(&url, &topic, &title, &body, tone).await {
                tracing::warn!("webhook delivery failed: {e}");
            }
        });
    }

    // ------------------------------------------------------------ history

    pub fn record_session_end(&self, s: &Session, code: Option<u32>, reason: &str) {
        if s.pid.is_none() {
            return;
        }
        let rec = SessionRecord {
            account_id: s.account_id.clone(),
            place_id: s.place_id,
            started_at: s.started_at,
            ended_at: Utc::now(),
            disconnect_code: code,
            reason: reason.to_string(),
        };
        if let Err(e) = store::append_jsonl(&self.paths.sessions_history_file(), &rec) {
            tracing::warn!("couldn't write session history: {e}");
        }
    }
}
