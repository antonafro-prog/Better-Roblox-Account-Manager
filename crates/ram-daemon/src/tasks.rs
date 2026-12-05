//! Background loops: system sampling, cookie/moderation validation, economy
//! tracking and the cron scheduler.

use crate::engine;
use crate::state::{lock, read, write, AppState, NotifyKind};
use chrono::Utc;
use ram_core::model::*;
use ram_core::schedule;
use ram_core::store;
use ram_core::webhook::Tone;
use std::sync::Arc;
use std::time::Duration;

pub async fn sampler(state: Arc<AppState>) {
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    loop {
        tick.tick().await;
        let s = lock(&state.monitor).sample();
        *write(&state.stats) = s;
        close_left_tray_processes(&state);
    }
}

const TRIM_AFTER_JOIN: Duration = Duration::from_secs(45);
const TRIM_EVERY: Duration = Duration::from_secs(5 * 60);

/// Keeps each client's memory figure fresh and trims clients that have it
/// turned on. Measured on Roblox 0.749: a hidden client at 1.7 GB settled
/// around 0.4–0.5 GB after a trim and stayed there, so trimming once after
/// joining and then every few minutes is enough. The window you're using is
/// never trimmed.
pub async fn memory_loop(state: Arc<AppState>) {
    let mut tick = tokio::time::interval(Duration::from_secs(10));
    loop {
        tick.tick().await;
        let now = Utc::now();
        // Read live, so turning trimming on or off reaches running clients.
        let settings = state.settings();
        let accounts = read(&state.accounts).clone();
        let clients: Vec<(String, u32, bool)> = {
            let mut sessions = lock(&state.sessions);
            sessions
                .iter_mut()
                .filter_map(|(id, rt)| {
                    let pid = rt.session.pid.filter(|_| rt.session.state.is_active())?;
                    let account = accounts.iter().find(|a| &a.id == id)?;
                    let trim = settings.profile_for(account).map(|p| p.trim_memory).unwrap_or(settings.trim_memory);
                    rt.session.trim_memory = trim;
                    let settled = rt.session.state == SessionState::InGame
                        && (now - rt.session.state_since).to_std().map(|d| d >= TRIM_AFTER_JOIN).unwrap_or(false);
                    let due = rt.last_trim.map(|t| t.elapsed() >= TRIM_EVERY).unwrap_or(true);
                    Some((id.clone(), pid, trim && settled && due))
                })
                .collect()
        };
        if clients.is_empty() {
            continue;
        }
        let front = ram_core::process::foreground_pid();
        let mut trimmed = Vec::new();
        for (id, pid, due) in &clients {
            if *due && Some(*pid) != front {
                match ram_core::process::trim_working_set(*pid) {
                    Ok(()) => trimmed.push(id.clone()),
                    Err(e) => tracing::warn!("couldn't trim memory of pid {pid}: {e}"),
                }
            }
        }
        let memory: Vec<(String, Option<u32>)> = {
            let mut mon = lock(&state.monitor);
            let pids: Vec<u32> = clients.iter().map(|(_, pid, _)| *pid).collect();
            mon.refresh_memory_of(&pids);
            clients.iter().map(|(id, pid, _)| (id.clone(), mon.memory_mb(*pid).map(|m| m as u32))).collect()
        };
        let mut sessions = lock(&state.sessions);
        for (id, mb) in memory {
            if let Some(rt) = sessions.get_mut(&id) {
                rt.session.memory_mb = mb;
                if trimmed.contains(&id) {
                    rt.last_trim = Some(std::time::Instant::now());
                }
            }
        }
    }
}

/// A Roblox client that closes on its own starts a tray process on the way
/// out. Normally only one survives, but with several clients allowed they
/// pile up at ~150 MB each and can hold the lock multi-client launches need.
/// Close the ones our own clients left; anyone else's tray is left alone.
fn close_left_tray_processes(state: &Arc<AppState>) {
    let ours = state.spawned_pids();
    if ours.is_empty() {
        return;
    }
    let mut mon = lock(&state.monitor);
    let left: Vec<u32> = mon
        .tray_processes()
        .into_iter()
        .filter(|(_, parent)| parent.is_some_and(|p| ours.contains(&p)))
        .map(|(pid, _)| pid)
        .collect();
    for pid in left {
        if mon.kill(pid) {
            tracing::info!("closed Roblox tray process {pid} left by one of our clients");
        }
    }
}

// ---------------------------------------------------------------- validation

pub async fn validate_account(state: &Arc<AppState>, account_id: &str) -> anyhow::Result<Account> {
    let cookie = state.cookie(account_id).ok_or_else(|| anyhow::anyhow!("no session cookie stored"))?;
    let before = state.account(account_id).ok_or_else(|| anyhow::anyhow!("account not found"))?;
    let v = state.roblox.validate(&cookie).await?;
    let updated = state.update_account(account_id, |a| {
        a.status = v.status;
        a.moderation_note = v.note.clone();
        a.last_validated = Some(Utc::now());
        if let Some(u) = &v.user {
            a.user_id = u.id;
            a.username = u.name.clone();
            a.display_name = u.display_name.clone();
        }
    })?;
    let label = updated.label().to_string();
    if updated.status.is_flagged() && !before.status.is_flagged() {
        engine::quarantine(state, account_id);
        state.event(
            EventLevel::Error,
            Some(account_id),
            format!("{label} has a moderation action: {}", updated.moderation_note.clone().unwrap_or_default()),
        );
        state.notify(
            NotifyKind::Moderation,
            format!("mod:{account_id}"),
            "Moderation detected".into(),
            format!(
                "**{label}** — {}. Removed from the launch and rejoin queues.",
                updated.moderation_note.clone().unwrap_or_else(|| "moderation hold".into())
            ),
            Tone::Bad,
        );
    } else if updated.status == AccountStatus::Expired && before.status != AccountStatus::Expired {
        engine::quarantine(state, account_id);
        state.event(EventLevel::Warn, Some(account_id), format!("{label}'s session expired"));
        state.notify(
            NotifyKind::Expired,
            format!("expired:{account_id}"),
            "Session expired".into(),
            format!("**{label}**'s cookie stopped working. Sign in again from Mastermind."),
            Tone::Warn,
        );
    }
    Ok(updated)
}

pub async fn validate_all(state: Arc<AppState>) {
    let ids: Vec<String> = read(&state.accounts).iter().map(|a| a.id.clone()).collect();
    if ids.is_empty() {
        return;
    }
    state.event(EventLevel::Info, None, format!("Checking {} account session(s)", ids.len()));
    let mut ok = 0;
    for id in ids {
        loop {
            match validate_account(&state, &id).await {
                Ok(_) => {
                    ok += 1;
                    break;
                }
                Err(e) => {
                    if let Some(ram_core::Error::RateLimited(wait)) = e.downcast_ref::<ram_core::Error>() {
                        tokio::time::sleep(Duration::from_secs((*wait).clamp(5, 120))).await;
                        continue;
                    }
                    state.event(EventLevel::Warn, Some(&id), format!("Validation failed: {e:#}"));
                    break;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(1500)).await;
    }
    state.event(EventLevel::Info, None, format!("Session check finished ({ok} checked)"));
}

pub async fn validator_loop(state: Arc<AppState>) {
    tokio::time::sleep(Duration::from_secs(20)).await;
    loop {
        validate_all(state.clone()).await;
        let mins = read(&state.settings).validate_interval_mins.max(5) as u64;
        tokio::time::sleep(Duration::from_secs(mins * 60)).await;
    }
}

// ---------------------------------------------------------------- economy

pub async fn refresh_economy(state: Arc<AppState>) {
    let accounts: Vec<Account> = read(&state.accounts)
        .iter()
        .filter(|a| a.status == AccountStatus::Valid && a.user_id > 0)
        .cloned()
        .collect();
    let mut total: i64 = 0;
    let mut any = false;
    for a in accounts {
        let Some(cookie) = state.cookie(&a.id) else { continue };
        match state.roblox.robux(&cookie, a.user_id).await {
            Ok(robux) => {
                any = true;
                total += robux;
                if a.robux != Some(robux) {
                    let delta = robux - a.robux.unwrap_or(robux);
                    let _ = store::append_jsonl(
                        &state.paths.economy_history_file(),
                        &EconomyRecord { at: Utc::now(), account_id: a.id.clone(), robux, delta },
                    );
                    let _ = state.update_account(&a.id, |acc| acc.robux = Some(robux));
                    if delta < 0 && a.robux.is_some() {
                        state.event(EventLevel::Warn, Some(&a.id), format!("{} Robux dropped by {}", a.label(), -delta));
                        state.notify(
                            NotifyKind::Robux,
                            format!("robux:{}", a.id),
                            "Robux decreased".into(),
                            format!("**{}** went from {} to {} R$ ({delta}).", a.label(), robux - delta, robux),
                            Tone::Warn,
                        );
                    }
                }
            }
            Err(ram_core::Error::RateLimited(wait)) => {
                tokio::time::sleep(Duration::from_secs(wait.clamp(5, 120))).await;
            }
            Err(e) => tracing::debug!("robux fetch failed for {}: {e}", a.label()),
        }
        tokio::time::sleep(Duration::from_millis(800)).await;
    }
    if any {
        let _ = store::append_jsonl(&state.paths.analytics_dir().join("robux_totals.jsonl"), &RobuxPoint { at: Utc::now(), total });
    }
}

pub async fn economy_loop(state: Arc<AppState>) {
    tokio::time::sleep(Duration::from_secs(60)).await;
    loop {
        refresh_economy(state.clone()).await;
        let mins = read(&state.settings).economy_interval_mins.max(5) as u64;
        tokio::time::sleep(Duration::from_secs(mins * 60)).await;
    }
}

// ---------------------------------------------------------------- scheduler

pub fn next_runs(state: &AppState) -> Vec<Schedule> {
    let next = lock(&state.schedule_next);
    read(&state.schedules)
        .iter()
        .cloned()
        .map(|mut s| {
            s.next_run = if s.enabled {
                next.get(&s.id).cloned().or_else(|| schedule::next_after(&s.cron, Utc::now()).ok())
            } else {
                None
            };
            s
        })
        .collect()
}

pub fn run_action(state: &Arc<AppState>, action: &ScheduleAction) {
    match action {
        ScheduleAction::LaunchGroup { group, target } => {
            let accts = state.select_accounts(&[], Some(group));
            if accts.is_empty() {
                state.event(EventLevel::Warn, None, format!("Schedule: group '{group}' has no accounts"));
            }
            engine::enqueue(state, &accts, target);
        }
        ScheduleAction::KillGroup { group } => {
            for a in state.select_accounts(&[], Some(group)) {
                engine::kill_account(state, &a.id, "scheduled stop");
            }
        }
        ScheduleAction::KillAll => {
            let ids: Vec<String> = lock(&state.sessions).keys().cloned().collect();
            for id in ids {
                engine::kill_account(state, &id, "scheduled stop");
            }
        }
        ScheduleAction::ValidateAll => {
            tokio::spawn(validate_all(state.clone()));
        }
        ScheduleAction::RefreshEconomy => {
            tokio::spawn(refresh_economy(state.clone()));
        }
    }
}

pub async fn scheduler_loop(state: Arc<AppState>) {
    let mut tick = tokio::time::interval(Duration::from_secs(15));
    loop {
        tick.tick().await;
        let now = Utc::now();
        let due: Vec<Schedule> = {
            let schedules = read(&state.schedules).clone();
            let mut next = lock(&state.schedule_next);
            next.retain(|id, _| schedules.iter().any(|s| &s.id == id && s.enabled));
            let mut due = Vec::new();
            for s in schedules.iter().filter(|s| s.enabled) {
                let anchor = s.last_run.unwrap_or(state.started_at).max(state.started_at);
                let entry = match next.get(&s.id) {
                    Some(t) => *t,
                    None => match schedule::next_after(&s.cron, anchor) {
                        Ok(t) => {
                            next.insert(s.id.clone(), t);
                            t
                        }
                        Err(_) => continue,
                    },
                };
                if now >= entry {
                    due.push(s.clone());
                    if let Ok(t) = schedule::next_after(&s.cron, now) {
                        next.insert(s.id.clone(), t);
                    }
                }
            }
            due
        };
        if due.is_empty() {
            continue;
        }
        for s in &due {
            state.event(EventLevel::Info, None, format!("Running schedule '{}'", s.name));
            run_action(&state, &s.action);
        }
        {
            let mut schedules = write(&state.schedules);
            for s in schedules.iter_mut() {
                if due.iter().any(|d| d.id == s.id) {
                    s.last_run = Some(now);
                }
            }
        }
        let _ = state.save_schedules();
    }
}
