//! Launch queue, watchdog, kills and window tiling.

use crate::state::{lock, read, write, AppState, NotifyKind, QueueItem, SessionRt};
use anyhow::{anyhow, bail, Context};
use chrono::Utc;
use ram_core::backoff;
use ram_core::desktop;
use ram_core::fflags;
use ram_core::slots;
use ram_core::logs::{self, CodeAction, LogEvent};
use ram_core::model::*;
use ram_core::process;
use ram_core::roblox::launch;
use ram_core::tiling;
use ram_core::webhook::Tone;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

// ---------------------------------------------------------------- queue

pub struct EnqueueResult {
    pub queued: Vec<String>,
    pub skipped: Vec<(String, String)>,
}

/// Queue launches. Accounts that are flagged or already running are skipped.
pub fn enqueue(state: &Arc<AppState>, accounts: &[Account], target: &LaunchTarget) -> EnqueueResult {
    let mut res = EnqueueResult { queued: Vec::new(), skipped: Vec::new() };
    {
        let mut sessions = lock(&state.sessions);
        let mut queue = lock(&state.queue);
        for a in accounts {
            if !a.status.is_launchable() {
                res.skipped.push((a.id.clone(), format!("{} is {:?}", a.label(), a.status).to_lowercase()));
                continue;
            }
            if let Some(rt) = sessions.get(&a.id) {
                if rt.session.state.is_active() {
                    res.skipped.push((a.id.clone(), format!("{} is already running", a.label())));
                    continue;
                }
            }
            sessions.insert(a.id.clone(), SessionRt::queued(&a.id, target.clone()));
            queue.push_back(QueueItem { account_id: a.id.clone(), target: target.clone(), rejoin: false });
            res.queued.push(a.id.clone());
        }
    }
    for (id, why) in &res.skipped {
        state.event(EventLevel::Warn, Some(id), format!("Skipped: {why}"));
    }
    if !res.queued.is_empty() {
        state.event(
            EventLevel::Info,
            None,
            format!("Queued {} launch(es) → {}", res.queued.len(), target.describe()),
        );
        // Warm CSRF tokens in the background so the queue doesn't pay for them serially.
        let me = state.clone();
        let ids = res.queued.clone();
        tokio::spawn(async move {
            for id in ids {
                if let Some(c) = me.cookie(&id) {
                    let _ = me.roblox.prewarm_csrf(&c).await;
                }
            }
        });
        state.queue_notify.notify_one();
    }
    res
}

pub fn clear_queue(state: &AppState) -> usize {
    let drained: Vec<QueueItem> = lock(&state.queue).drain(..).collect();
    let mut sessions = lock(&state.sessions);
    for item in &drained {
        if let Some(rt) = sessions.get(&item.account_id) {
            if rt.session.state == SessionState::Queued {
                sessions.remove(&item.account_id);
            }
        }
    }
    drained.len()
}

fn remove_queued_for(state: &AppState, account_id: &str) {
    lock(&state.queue).retain(|q| q.account_id != account_id);
}

pub async fn queue_worker(state: Arc<AppState>) {
    loop {
        let item = loop {
            if let Some(it) = lock(&state.queue).pop_front() {
                break it;
            }
            state.queue_notify.notified().await;
        };

        // Resource governor: hold the queue while RAM is above the limit.
        loop {
            let pct = read(&state.stats).ram_used_pct;
            let limit = read(&state.settings).ram_threshold_pct as f32;
            if pct < limit || pct == 0.0 {
                break;
            }
            let reason = format!("RAM at {pct:.0}% (limit {limit:.0}%)");
            if read(&state.queue_paused).as_deref() != Some(reason.as_str()) {
                state.event(EventLevel::Warn, None, format!("Launch queue paused: {reason}"));
            }
            *write(&state.queue_paused) = Some(reason);
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        if write(&state.queue_paused).take().is_some() {
            state.event(EventLevel::Info, None, "Launch queue resumed");
        }

        // The user may have stopped this account while it waited.
        let still_wanted = lock(&state.sessions)
            .get(&item.account_id)
            .map(|rt| rt.session.state == SessionState::Queued)
            .unwrap_or(false);
        if !still_wanted {
            continue;
        }

        match launch_one(&state, &item).await {
            Ok(()) => {}
            Err(e) => {
                let rate_limited = e
                    .downcast_ref::<ram_core::Error>()
                    .and_then(|re| if let ram_core::Error::RateLimited(s) = re { Some(*s) } else { None });
                if let Some(wait) = rate_limited {
                    state.event(
                        EventLevel::Warn,
                        Some(&item.account_id),
                        format!("Roblox rate-limited the launch; retrying in {wait}s"),
                    );
                    lock(&state.queue).push_front(item.clone());
                    tokio::time::sleep(Duration::from_secs(wait.clamp(5, 120))).await;
                    continue;
                }
                let label = state.account_label(&item.account_id);
                state.event(EventLevel::Error, Some(&item.account_id), format!("Launch failed for {label}: {e:#}"));
                if let Some(rt) = lock(&state.sessions).get_mut(&item.account_id) {
                    rt.session.last_disconnect_reason = Some(format!("{e:#}"));
                    rt.set_state(SessionState::Disconnected);
                }
            }
        }

        if !lock(&state.queue).is_empty() {
            let s = read(&state.settings).clone();
            tokio::time::sleep(backoff::launch_jitter(s.launch_delay_min_ms, s.launch_delay_max_ms)).await;
        }
    }
}

async fn resolve_follow(state: &Arc<AppState>, leader_id: &str) -> anyhow::Result<LaunchTarget> {
    let leader = state.account(leader_id).ok_or_else(|| anyhow!("leader account no longer exists"))?;
    let cookie = state.cookie(leader_id).ok_or_else(|| anyhow!("leader has no stored session"))?;
    let presence = state.roblox.presence(&cookie, &[leader.user_id]).await?;
    let p = presence.into_iter().next().ok_or_else(|| anyhow!("no presence data for {}", leader.label()))?;
    match (p.user_presence_type, p.place_id, p.game_id) {
        (2, Some(place_id), Some(job_id)) if launch::is_job_id(&job_id) => Ok(LaunchTarget::Server { place_id, job_id }),
        (2, Some(place_id), _) => Ok(LaunchTarget::Place { place_id }),
        _ => bail!("{} isn't in a game right now", leader.label()),
    }
}

async fn launch_one(state: &Arc<AppState>, item: &QueueItem) -> anyhow::Result<()> {
    let account = state.account(&item.account_id).ok_or_else(|| anyhow!("account no longer exists"))?;
    if !account.status.is_launchable() {
        bail!("{} is {:?}; not launching", account.label(), account.status);
    }
    let cookie = state.cookie(&account.id).ok_or_else(|| anyhow!("no session cookie stored"))?;
    if let Some(rt) = lock(&state.sessions).get_mut(&account.id) {
        rt.set_state(SessionState::Launching);
    }

    let target = match &item.target {
        LaunchTarget::Follow { leader_account_id } => resolve_follow(state, leader_account_id).await?,
        t => t.clone(),
    };

    let install = state
        .refresh_install()
        .ok_or_else(|| anyhow!("Roblox isn't installed (RobloxPlayerBeta.exe not found)"))?;
    let settings = state.settings();
    let profile = settings.profile_for(&account).cloned();
    let use_hidden = profile.as_ref().map(|p| p.hidden_desktop).unwrap_or(settings.hidden_desktops);
    let trim_memory = profile.as_ref().map(|p| p.trim_memory).unwrap_or(settings.trim_memory);

    // Every client starts from its own slot folder. A different path means
    // Roblox treats it as the only one running (hidden desktops need that, or
    // the client crashes handing off to a window on another desktop), and the
    // slot's own ClientSettings folder gives each account its own FFlags.
    if settings.multi_instance || settings.any_hidden() {
        state.apply_multi_instance();
    }
    let version_dir = PathBuf::from(&install.version_dir);
    let mut used: Vec<u32> = lock(&state.sessions)
        .values()
        .filter(|rt| rt.session.account_id != account.id && rt.session.state.is_active())
        .filter_map(|rt| rt.session.slot)
        .collect();
    slots::release_outdated(&state.paths.root, &version_dir, &used);
    let mut picked = None;
    let mut last_err = None;
    // A slot can be busy with a client this service doesn't know about (one
    // left from before a restart); move on to the next.
    for _ in 0..8 {
        let n = slots::first_free(&used);
        match slots::prepare(&state.paths.root, n, &version_dir) {
            Ok(exe) => {
                picked = Some((n, exe));
                break;
            }
            Err(e) => {
                tracing::warn!("launch slot {n} unavailable: {e}");
                used.push(n);
                last_err = Some(e);
            }
        }
    }
    let (slot, exe) = match picked {
        Some(p) => p,
        None => return Err(anyhow!("couldn't prepare a launch slot: {}", last_err.map(|e| e.to_string()).unwrap_or_default())),
    };
    let flags = state.slot_fflags(profile.as_ref(), &version_dir);
    if let Err(e) = fflags::write_for_slot(&slots::slot_dir(&state.paths.root, slot), &flags) {
        state.event(EventLevel::Warn, Some(&account.id), format!("Couldn't write graphics flags for {}: {e}", account.label()));
    }
    let slot = Some(slot);
    let desktop_name = use_hidden.then(|| desktop::name_for_group(account.group.as_deref()));
    let hidden = match &desktop_name {
        Some(name) => Some(state.desktop(name).context("creating the hidden desktop")?),
        None => None,
    };

    let ticket = match state.roblox.auth_ticket(&cookie).await {
        Ok(t) => t,
        Err(ram_core::Error::InvalidCookie) => {
            state.update_account(&account.id, |a| {
                a.status = AccountStatus::Expired;
                a.moderation_note = Some("Session expired. Sign in again to refresh it.".into());
            })?;
            state.notify(
                NotifyKind::Expired,
                format!("expired:{}", account.id),
                "Session expired".into(),
                format!("**{}**'s cookie stopped working. Sign in again from Mastermind.", account.label()),
                Tone::Warn,
            );
            bail!("session expired");
        }
        Err(e) => return Err(e.into()),
    };

    let uri = launch::launch_uri(&ticket, &target, launch::new_browser_tracker_id(), Utc::now().timestamp_millis())?;
    let pid = match &hidden {
        Some(d) => {
            let cwd = exe.parent().map(Path::to_path_buf).unwrap_or_default();
            d.spawn(&exe, &uri, &cwd).context("starting Roblox on the hidden desktop")?
        }
        None => process::spawn_player(&exe, &uri).context("starting RobloxPlayerBeta.exe")?,
    };
    state.remember_spawned(pid);

    {
        let mut sessions = lock(&state.sessions);
        let rt = sessions
            .entry(account.id.clone())
            .or_insert_with(|| SessionRt::queued(&account.id, target.clone()));
        rt.session.pid = Some(pid);
        rt.session.started_at = Utc::now();
        rt.session.place_id = target.place_id();
        rt.session.job_id = match &target {
            LaunchTarget::Server { job_id, .. } => Some(job_id.clone()),
            _ => None,
        };
        if !item.rejoin {
            rt.session.target = item.target.clone();
        }
        rt.session.next_rejoin_at = None;
        rt.session.slot = slot;
        rt.session.desktop = desktop_name.clone();
        rt.session.profile = profile.as_ref().map(|p| p.name.clone());
        rt.session.trim_memory = trim_memory;
        rt.session.memory_mb = None;
        rt.last_trim = None;
        rt.tail = None;
        rt.session.log_file = None;
        rt.spawned_at = Some(SystemTime::now());
        rt.spawned_instant = Some(Instant::now());
        rt.seen_alive = false;
        rt.intentional_stop = false;
        rt.joining_since = None;
        rt.set_state(SessionState::Launching);
    }
    state.update_account(&account.id, |a| a.last_launched = Some(Utc::now()))?;
    let mut where_ = match &desktop_name {
        Some(d) => format!(" on hidden desktop {}", d.trim_start_matches(desktop::PREFIX)),
        None => String::new(),
    };
    if let Some(p) = &profile {
        where_.push_str(&format!(" with the {} profile", p.name));
    }
    state.event(
        EventLevel::Success,
        Some(&account.id),
        format!(
            "{} {} → {}{where_} (pid {pid})",
            if item.rejoin { "Rejoined" } else { "Launched" },
            account.label(),
            target.describe()
        ),
    );

    if settings.lower_priority {
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(3)).await;
            let _ = process::set_below_normal_priority(pid);
        });
    }
    if settings.tiling.enabled {
        let me = state.clone();
        tokio::spawn(async move {
            for _ in 0..60 {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let shown = match &hidden {
                    Some(d) => !d.windows_of(pid).is_empty(),
                    None => process::find_main_window(pid).is_some(),
                };
                if shown {
                    retile(&me);
                    break;
                }
            }
        });
    }
    Ok(())
}

// ---------------------------------------------------------------- kill & tiling

pub fn kill_account(state: &Arc<AppState>, account_id: &str, reason: &str) -> bool {
    remove_queued_for(state, account_id);
    let (pid, snapshot) = {
        let mut sessions = lock(&state.sessions);
        let Some(rt) = sessions.get_mut(account_id) else { return false };
        rt.intentional_stop = true;
        rt.session.next_rejoin_at = None;
        rt.session.last_disconnect_reason = Some(reason.to_string());
        let was_active = rt.session.state.is_active();
        rt.set_state(SessionState::Stopped);
        if !was_active {
            return false;
        }
        (rt.session.pid, rt.session.clone())
    };
    if let Some(pid) = pid {
        lock(&state.monitor).kill(pid);
    }
    state.record_session_end(&snapshot, None, reason);
    state.event(EventLevel::Info, Some(account_id), format!("Stopped {} ({reason})", state.account_label(account_id)));
    true
}

/// Arrange client windows into the grid, separately for the normal desktop
/// and each hidden desktop (each has the full screen to itself).
pub fn retile(state: &Arc<AppState>) -> usize {
    let t = read(&state.settings).tiling.clone();
    let mut by_desktop: BTreeMap<Option<String>, Vec<(chrono::DateTime<Utc>, u32)>> = BTreeMap::new();
    for rt in lock(&state.sessions).values().filter(|rt| rt.session.state.is_active()) {
        if let Some(p) = rt.session.pid {
            by_desktop.entry(rt.session.desktop.clone()).or_default().push((rt.session.started_at, p));
        }
    }
    let mut areas = process::monitor_work_areas();
    if !t.all_monitors {
        areas.truncate(1);
    }
    let mut placed = 0;
    for (desk, mut pids) in by_desktop {
        pids.sort();
        match desk {
            None => {
                let windows: Vec<isize> = pids.iter().filter_map(|(_, pid)| process::find_main_window(*pid)).collect();
                let cells = tiling::grid_slots(&areas, t.width as i32, t.height as i32, windows.len());
                placed += windows.iter().zip(cells).filter(|(h, r)| process::place_window(**h, *r).is_ok()).count();
            }
            Some(name) => {
                let Ok(d) = state.desktop(&name) else { continue };
                let windows: Vec<isize> = pids.iter().filter_map(|(_, pid)| d.windows_of(*pid).into_iter().next()).collect();
                let cells = tiling::grid_slots(&areas, t.width as i32, t.height as i32, windows.len());
                placed += d.place_windows(windows.into_iter().zip(cells).collect()).unwrap_or(0);
            }
        }
    }
    placed
}

// ---------------------------------------------------------------- watchdog

enum Action {
    Disconnect { account_id: String, code: Option<u32>, reason: String },
    Rejoin { account_id: String },
    Trigger { account_id: String, trigger: RegexTrigger, line: String },
}

pub async fn watchdog(state: Arc<AppState>) {
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    loop {
        tick.tick().await;
        let actions = scan(&state);
        for a in actions {
            handle(&state, a);
        }
    }
}

fn scan(state: &Arc<AppState>) -> Vec<Action> {
    let logs_dir = logs::roblox_logs_dir();
    let triggers = read(&state.triggers).clone();
    let mon = lock(&state.monitor);
    let mut sessions = lock(&state.sessions);
    let mut claimed: HashSet<PathBuf> = sessions.values().filter_map(|rt| rt.tail.as_ref().map(|t| t.path.clone())).collect();
    let mut order: Vec<(chrono::DateTime<Utc>, String)> =
        sessions.iter().map(|(id, rt)| (rt.session.started_at, id.clone())).collect();
    order.sort();
    let now = Utc::now();
    let mut actions = Vec::new();

    for (_, id) in order {
        let Some(rt) = sessions.get_mut(&id) else { continue };
        match rt.session.state {
            SessionState::Launching | SessionState::Joining | SessionState::InGame => {}
            SessionState::Rejoining => {
                if rt.session.next_rejoin_at.map(|t| t <= now).unwrap_or(true) {
                    actions.push(Action::Rejoin { account_id: id.clone() });
                }
                continue;
            }
            _ => continue,
        }
        let Some(pid) = rt.session.pid else { continue };

        // Pair the client with its log file.
        if rt.tail.is_none() {
            if let (Some(dir), Some(spawned)) = (&logs_dir, rt.spawned_at) {
                let since = spawned.checked_sub(Duration::from_secs(2)).unwrap_or(spawned);
                if let Some(p) = logs::find_new_player_logs(dir, since, &claimed).into_iter().next() {
                    claimed.insert(p.clone());
                    rt.session.log_file = Some(p.display().to_string());
                    rt.tail = Some(logs::LogTail::new(p));
                }
            }
        }

        // Tail the log.
        let mut disconnected = false;
        if let Some(tail) = rt.tail.as_mut() {
            if let Ok(lines) = tail.poll() {
                for line in lines {
                    for (trig, re) in &triggers {
                        if re.is_match(&line) {
                            actions.push(Action::Trigger { account_id: id.clone(), trigger: trig.clone(), line: line.clone() });
                        }
                    }
                    if disconnected {
                        continue;
                    }
                    match logs::parse_line(&line) {
                        Some(LogEvent::Joining { place_id, job_id }) => {
                            rt.session.place_id = Some(place_id);
                            rt.session.job_id = Some(job_id);
                            rt.joining_since = Some(Instant::now());
                            rt.set_state(SessionState::Joining);
                        }
                        Some(LogEvent::Joined) => {
                            rt.set_state(SessionState::InGame);
                            rt.session.rejoin_attempts = 0;
                        }
                        Some(LogEvent::Disconnected { code, reason }) => {
                            disconnected = true;
                            actions.push(Action::Disconnect { account_id: id.clone(), code, reason });
                        }
                        None => {}
                    }
                }
            }
        }
        if disconnected {
            continue;
        }

        // Some builds don't log a join marker; treat a quiet, live join as in-game.
        if rt.session.state == SessionState::Joining {
            if rt.joining_since.map(|t| t.elapsed() > Duration::from_secs(25)).unwrap_or(false) {
                rt.set_state(SessionState::InGame);
                rt.session.rejoin_attempts = 0;
            }
        }

        // Process liveness. Freshly spawned PIDs may not be in the table yet.
        let alive = mon.is_roblox_alive(pid);
        if alive {
            rt.seen_alive = true;
        }
        let age = rt.spawned_instant.map(|t| t.elapsed()).unwrap_or_default();
        let dead = (rt.seen_alive && !alive) || (!rt.seen_alive && age > Duration::from_secs(20));
        if dead && !rt.intentional_stop {
            actions.push(Action::Disconnect {
                account_id: id.clone(),
                code: None,
                reason: "Client closed or crashed".into(),
            });
        }
    }
    actions
}

fn handle(state: &Arc<AppState>, action: Action) {
    match action {
        Action::Disconnect { account_id, code, reason } => on_disconnect(state, &account_id, code, &reason),
        Action::Rejoin { account_id } => {
            let item = {
                let mut sessions = lock(&state.sessions);
                let Some(rt) = sessions.get_mut(&account_id) else { return };
                let hop = read(&state.settings).rejoin_server_hop;
                let target = match (&rt.session.target, rt.session.place_id, rt.session.job_id.clone()) {
                    (LaunchTarget::Private { .. } | LaunchTarget::Follow { .. } | LaunchTarget::Home, _, _) => {
                        rt.session.target.clone()
                    }
                    (_, Some(place_id), _) if hop => LaunchTarget::Place { place_id },
                    (_, Some(place_id), Some(job_id)) => LaunchTarget::Server { place_id, job_id },
                    (t, _, _) => t.clone(),
                };
                rt.session.next_rejoin_at = None;
                rt.set_state(SessionState::Queued);
                QueueItem { account_id: account_id.clone(), target, rejoin: true }
            };
            lock(&state.queue).push_front(item);
            state.queue_notify.notify_one();
        }
        Action::Trigger { account_id, trigger, line } => {
            let label = state.account_label(&account_id);
            state.event(EventLevel::Warn, Some(&account_id), format!("Trigger '{}' matched for {label}", trigger.name));
            state.notify(
                NotifyKind::Trigger,
                format!("trigger:{}:{account_id}", trigger.id),
                format!("Trigger: {}", trigger.name),
                format!("**{label}**\n```{}```", line.chars().take(500).collect::<String>()),
                Tone::Info,
            );
            match trigger.action {
                TriggerAction::Alert => {}
                TriggerAction::Kill => {
                    kill_account(state, &account_id, &format!("trigger '{}'", trigger.name));
                }
                TriggerAction::Rejoin => on_disconnect(state, &account_id, None, &format!("Trigger '{}'", trigger.name)),
            }
        }
    }
}

fn on_disconnect(state: &Arc<AppState>, account_id: &str, code: Option<u32>, reason: &str) {
    let settings = state.settings();
    let label = state.account_label(account_id);
    let action = logs::code_action(code, &settings.stop_codes, &settings.flag_codes);
    let code_txt = code.map(|c| format!("error {c}: ")).unwrap_or_default();

    let (pid, snapshot, attempts) = {
        let mut sessions = lock(&state.sessions);
        let Some(rt) = sessions.get_mut(account_id) else { return };
        if !rt.session.state.is_active() || rt.session.state == SessionState::Rejoining {
            return;
        }
        rt.session.last_disconnect_code = code;
        rt.session.last_disconnect_reason = Some(reason.to_string());
        rt.intentional_stop = true;
        (rt.session.pid, rt.session.clone(), rt.session.rejoin_attempts)
    };
    // The client sits on an error dialog after a disconnect; close it.
    if let Some(pid) = pid {
        lock(&state.monitor).kill(pid);
    }
    state.record_session_end(&snapshot, code, reason);

    let launchable = state.account(account_id).map(|a| a.status.is_launchable()).unwrap_or(false);
    let set_state = |s: SessionState, next: Option<chrono::DateTime<Utc>>, attempts: u32| {
        if let Some(rt) = lock(&state.sessions).get_mut(account_id) {
            rt.session.next_rejoin_at = next;
            rt.session.rejoin_attempts = attempts;
            rt.set_state(s);
        }
    };

    match action {
        CodeAction::Flag => {
            let note = format!("Flagged after {code_txt}{reason}. Check the account, then Validate to clear.");
            let _ = state.update_account(account_id, |a| {
                a.status = AccountStatus::Warned;
                a.moderation_note = Some(note.clone());
            });
            remove_queued_for(state, account_id);
            set_state(SessionState::Stopped, None, attempts);
            state.event(EventLevel::Error, Some(account_id), format!("{label} flagged: {code_txt}{reason}"));
            state.notify(
                NotifyKind::Moderation,
                format!("flag:{account_id}"),
                "Account flagged".into(),
                format!("**{label}** — {code_txt}{reason}. Removed from the launch queue."),
                Tone::Bad,
            );
        }
        CodeAction::Stop => {
            set_state(SessionState::Disconnected, None, attempts);
            state.event(EventLevel::Warn, Some(account_id), format!("{label} disconnected ({code_txt}{reason}); not rejoining"));
            state.notify(
                NotifyKind::Disconnect,
                format!("dc:{account_id}"),
                "Disconnected".into(),
                format!("**{label}** — {code_txt}{reason}. Not rejoining for this code."),
                Tone::Warn,
            );
        }
        CodeAction::Rejoin if !settings.auto_rejoin || !launchable => {
            set_state(SessionState::Disconnected, None, attempts);
            state.event(EventLevel::Warn, Some(account_id), format!("{label} disconnected ({code_txt}{reason})"));
            state.notify(
                NotifyKind::Disconnect,
                format!("dc:{account_id}"),
                "Disconnected".into(),
                format!("**{label}** — {code_txt}{reason}. Auto-rejoin is off."),
                Tone::Warn,
            );
        }
        CodeAction::Rejoin if attempts >= settings.max_rejoin_attempts => {
            set_state(SessionState::Disconnected, None, attempts);
            state.event(
                EventLevel::Error,
                Some(account_id),
                format!("{label} keeps disconnecting ({attempts} rejoins); giving up"),
            );
            state.notify(
                NotifyKind::CrashLoop,
                format!("loop:{account_id}"),
                "Rejoin loop stopped".into(),
                format!("**{label}** disconnected {attempts} times in a row (last: {code_txt}{reason}). Stopped retrying."),
                Tone::Bad,
            );
        }
        CodeAction::Rejoin => {
            let next_attempt = attempts + 1;
            let delay = backoff::rejoin_delay(next_attempt, settings.rejoin_base_delay_secs, settings.rejoin_max_delay_secs);
            let at = Utc::now() + chrono::Duration::from_std(delay).unwrap_or_default();
            set_state(SessionState::Rejoining, Some(at), next_attempt);
            state.event(
                EventLevel::Warn,
                Some(account_id),
                format!("{label} disconnected ({code_txt}{reason}); rejoining in {}s", delay.as_secs()),
            );
            state.notify(
                NotifyKind::Disconnect,
                format!("dc:{account_id}"),
                "Disconnected — rejoining".into(),
                format!("**{label}** — {code_txt}{reason}. Rejoin attempt {next_attempt} in {}s.", delay.as_secs()),
                Tone::Warn,
            );
        }
    }
}

/// Mark an account flagged/expired and pull it out of the queue and rejoin loop.
pub fn quarantine(state: &Arc<AppState>, account_id: &str) {
    remove_queued_for(state, account_id);
    if let Some(rt) = lock(&state.sessions).get_mut(account_id) {
        if matches!(rt.session.state, SessionState::Queued | SessionState::Rejoining) {
            rt.session.next_rejoin_at = None;
            rt.set_state(SessionState::Stopped);
        }
    }
}
