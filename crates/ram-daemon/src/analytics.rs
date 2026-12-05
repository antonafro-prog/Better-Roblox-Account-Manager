use crate::state::{read, AppState};
use chrono::{Duration, Utc};
use ram_core::logs::describe_code;
use ram_core::model::*;
use ram_core::store;
use std::collections::{BTreeMap, HashMap};

pub fn summary(state: &AppState) -> AnalyticsSummary {
    let sessions: Vec<SessionRecord> = store::read_jsonl(&state.paths.sessions_history_file()).unwrap_or_default();
    let economy: Vec<EconomyRecord> = store::read_jsonl(&state.paths.economy_history_file()).unwrap_or_default();
    let mut totals: Vec<RobuxPoint> =
        store::read_jsonl(&state.paths.analytics_dir().join("robux_totals.jsonl")).unwrap_or_default();
    if totals.len() > 500 {
        totals.drain(..totals.len() - 500);
    }

    let week_ago = Utc::now() - Duration::days(7);
    let accounts = read(&state.accounts).clone();

    let mut per: HashMap<String, AccountAnalytics> = accounts
        .iter()
        .map(|a| {
            (
                a.id.clone(),
                AccountAnalytics {
                    account_id: a.id.clone(),
                    robux: a.robux,
                    robux_change_7d: 0,
                    sessions: 0,
                    total_uptime_secs: 0,
                    avg_uptime_secs: 0,
                    disconnects: 0,
                },
            )
        })
        .collect();

    let mut codes: BTreeMap<Option<u32>, u32> = BTreeMap::new();
    let mut total_uptime = 0u64;
    for s in &sessions {
        let secs = (s.ended_at - s.started_at).num_seconds().max(0) as u64;
        total_uptime += secs;
        if let Some(a) = per.get_mut(&s.account_id) {
            a.sessions += 1;
            a.total_uptime_secs += secs;
            if s.disconnect_code.is_some() || s.reason.contains("crash") {
                a.disconnects += 1;
            }
        }
        if s.disconnect_code.is_some() || s.reason.to_ascii_lowercase().contains("crash") {
            *codes.entry(s.disconnect_code).or_default() += 1;
        }
    }
    for e in economy.iter().filter(|e| e.at >= week_ago) {
        if let Some(a) = per.get_mut(&e.account_id) {
            a.robux_change_7d += e.delta;
        }
    }
    let mut list: Vec<AccountAnalytics> = per
        .into_values()
        .map(|mut a| {
            a.avg_uptime_secs = if a.sessions > 0 { a.total_uptime_secs / a.sessions as u64 } else { 0 };
            a
        })
        .collect();
    list.sort_by(|a, b| b.total_uptime_secs.cmp(&a.total_uptime_secs));

    let mut code_list: Vec<CodeCount> = codes
        .into_iter()
        .map(|(code, count)| CodeCount {
            code,
            label: code.map(describe_code).unwrap_or("Client closed or crashed").to_string(),
            count,
        })
        .collect();
    code_list.sort_by(|a, b| b.count.cmp(&a.count));

    AnalyticsSummary {
        accounts: list,
        disconnect_codes: code_list,
        robux_history: totals,
        total_uptime_secs: total_uptime,
        total_sessions: sessions.len() as u32,
    }
}
