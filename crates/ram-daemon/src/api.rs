//! Loopback-only REST API. Every request needs the 256-bit bearer token from
//! `daemon.json`, and the Host header must be a loopback name so a web page
//! can't reach the daemon through DNS rebinding.

use crate::state::{lock, read, write, AppState};
use crate::{analytics, engine, tasks};
use axum::extract::{Path, Query, Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post, put};
use axum::{Json, Router};
use chrono::Utc;
use ram_core::backup;
use ram_core::crypto::{self, KdfParams};
use ram_core::desktop;
use ram_core::fflags;
use ram_core::model::*;
use ram_core::process;
use ram_core::roblox::links::{self, ParsedLink};
use ram_core::roblox::normalize_cookie;
use ram_core::totp;
use ram_core::vault;
use ram_core::webhook::{self, Tone};
use ram_core::{cleaner, schedule};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

type St = State<Arc<AppState>>;
type ApiResult<T> = Result<Json<T>, ApiError>;

pub struct ApiError(StatusCode, String);

impl ApiError {
    fn bad(msg: impl Into<String>) -> Self {
        ApiError(StatusCode::BAD_REQUEST, msg.into())
    }
    fn not_found(msg: impl Into<String>) -> Self {
        ApiError(StatusCode::NOT_FOUND, msg.into())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

impl From<ram_core::Error> for ApiError {
    fn from(e: ram_core::Error) -> Self {
        use ram_core::Error as E;
        let code = match &e {
            E::Invalid(_) | E::Crypto(_) => StatusCode::BAD_REQUEST,
            E::NotFound(_) => StatusCode::NOT_FOUND,
            E::InvalidCookie => StatusCode::UNPROCESSABLE_ENTITY,
            E::RateLimited(_) => StatusCode::TOO_MANY_REQUESTS,
            E::Roblox { .. } | E::Http(_) => StatusCode::BAD_GATEWAY,
            E::Unsupported(_) => StatusCode::NOT_IMPLEMENTED,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        ApiError(code, e.to_string())
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        match e.downcast::<ram_core::Error>() {
            Ok(re) => re.into(),
            Err(e) => ApiError(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")),
        }
    }
}

async fn auth(State(state): St, req: Request, next: Next) -> Response {
    let host_ok = req
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .map(|h| h.starts_with("127.0.0.1:") || h.starts_with("localhost:") || h == "127.0.0.1" || h == "localhost")
        .unwrap_or(false);
    if !host_ok {
        return ApiError(StatusCode::FORBIDDEN, "loopback only".into()).into_response();
    }
    let token_ok = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "))
        .map(|t| crypto::ct_eq(t.trim().as_bytes(), state.token.as_bytes()))
        .unwrap_or(false);
    if !token_ok {
        return ApiError(StatusCode::UNAUTHORIZED, "missing or wrong API token".into()).into_response();
    }
    next.run(req).await
}

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/v1/status", get(status))
        .route("/v1/events", get(events))
        .route("/v1/accounts", get(list_accounts).post(add_account))
        .route("/v1/accounts/validate-all", post(validate_all))
        .route("/v1/accounts/{id}", patch(update_account).delete(delete_account))
        .route("/v1/accounts/{id}/validate", post(validate_one))
        .route("/v1/accounts/{id}/totp", get(totp_code))
        .route("/v1/accounts/{id}/share", post(export_share))
        .route("/v1/share/import", post(import_share))
        .route("/v1/sessions", get(list_sessions))
        .route("/v1/sessions/{id}/log", get(session_log))
        .route("/v1/launch", post(launch))
        .route("/v1/kill", post(kill))
        .route("/v1/follow", post(follow))
        .route("/v1/retile", post(retile))
        .route("/v1/desktops", get(list_desktops))
        .route("/v1/desktops/view", post(view_desktop))
        .route("/v1/desktops/return", post(return_desktop))
        .route("/v1/queue/clear", post(clear_queue))
        .route("/v1/links/parse", post(parse_link))
        .route("/v1/servers/{place_id}", get(servers))
        .route("/v1/settings", get(get_settings).put(put_settings))
        .route("/v1/settings/webhook", put(put_webhook))
        .route("/v1/webhook/test", post(test_webhook))
        .route("/v1/schedules", get(list_schedules).post(create_schedule))
        .route("/v1/schedules/{id}", put(update_schedule).delete(delete_schedule))
        .route("/v1/schedules/{id}/run", post(run_schedule))
        .route("/v1/fflags", get(fflag_state))
        .route("/v1/fflags/apply", post(fflags_apply))
        .route("/v1/fflags/clear", post(fflags_clear))
        .route("/v1/maintenance/clean-cache", post(clean_cache))
        .route("/v1/maintenance/protocol", get(protocol_status).post(repair_protocol))
        .route("/v1/maintenance/refresh-install", post(refresh_install))
        .route("/v1/maintenance/close-tray", post(close_tray))
        .route("/v1/vault/export", post(vault_export))
        .route("/v1/vault/import", post(vault_import))
        .route("/v1/analytics", get(analytics_summary))
        .route("/v1/shutdown", post(shutdown))
        .layer(middleware::from_fn_with_state(state.clone(), auth))
        .with_state(state)
}

// ---------------------------------------------------------------- status & events

async fn status(State(s): St) -> Json<FleetSummary> {
    let accounts = read(&s.accounts).clone();
    // Take the monitor before (not while) holding `sessions`: the log scanner
    // locks monitor → sessions, so nesting the other way deadlocks.
    let (roblox_pids, trays) = {
        let mon = lock(&s.monitor);
        (mon.roblox_pids(), mon.tray_processes().len() as u32)
    };
    let sessions = lock(&s.sessions);
    let count = |st: SessionState| sessions.values().filter(|r| r.session.state == st).count() as u32;
    Json(FleetSummary {
        version: ram_core::VERSION.to_string(),
        daemon_started_at: s.started_at,
        data_dir: s.paths.root.display().to_string(),
        portable: s.paths.portable,
        total_accounts: accounts.len() as u32,
        valid_accounts: accounts.iter().filter(|a| a.status == AccountStatus::Valid).count() as u32,
        flagged_accounts: accounts.iter().filter(|a| a.status.is_flagged()).count() as u32,
        expired_accounts: accounts.iter().filter(|a| a.status == AccountStatus::Expired).count() as u32,
        active_sessions: sessions.values().filter(|r| r.session.state.is_active()).count() as u32,
        in_game: count(SessionState::InGame),
        rejoining: count(SessionState::Rejoining),
        queued: count(SessionState::Queued),
        total_robux: accounts.iter().filter_map(|a| a.robux).sum(),
        stats: read(&s.stats).clone(),
        queue_paused_reason: read(&s.queue_paused).clone(),
        multi_instance_active: s.multi_instance_state().1,
        multi_instance_waiting: {
            let (wanted, owned) = s.multi_instance_state();
            wanted && !owned
        },
        outside_clients: {
            let ours: std::collections::HashSet<u32> = sessions.values().filter_map(|r| r.session.pid).collect();
            roblox_pids.iter().filter(|p| !ours.contains(p)).count() as u32
        },
        tray_processes: trays,
        hidden_desktops: read(&s.settings).hidden_desktops,
        viewing_desktop: desktop::is_viewing(),
        roblox: read(&s.install).clone(),
    })
}

#[derive(Deserialize)]
struct EventsQuery {
    after: Option<u64>,
}

async fn events(State(s): St, Query(q): Query<EventsQuery>) -> Json<Vec<EventEntry>> {
    Json(s.events_after(q.after.unwrap_or(0), 200))
}

// ---------------------------------------------------------------- accounts

async fn list_accounts(State(s): St) -> Json<Vec<Account>> {
    Json(read(&s.accounts).clone())
}

async fn add_account(State(s): St, Json(req): Json<AddAccountRequest>) -> ApiResult<Account> {
    let cookie = normalize_cookie(&req.cookie)?;
    let totp_secret = match req.totp_secret.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => Some(totp::normalize_secret(t)?),
        None => None,
    };
    let v = s.roblox.validate(&cookie).await?;
    let user = v.user.ok_or_else(|| ApiError::bad("that cookie is invalid or expired"))?;

    let existing = read(&s.accounts).iter().find(|a| a.user_id == user.id).map(|a| a.id.clone());
    let id = existing.clone().unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    {
        let mut vault = lock(&s.vault);
        vault.set(&vault::cookie_key(&id), &cookie)?;
        if let Some(t) = &totp_secret {
            vault.set(&vault::totp_key(&id), t)?;
        }
    }
    let account = if existing.is_some() {
        s.update_account(&id, |a| {
            a.username = user.name.clone();
            a.display_name = user.display_name.clone();
            a.status = v.status;
            a.moderation_note = v.note.clone();
            a.last_validated = Some(Utc::now());
            if totp_secret.is_some() {
                a.has_totp = true;
            }
            if let Some(al) = req.alias.clone().filter(|x| !x.trim().is_empty()) {
                a.alias = Some(al);
            }
            if let Some(g) = req.group.clone().filter(|x| !x.trim().is_empty()) {
                a.group = Some(g);
            }
        })?
    } else {
        let a = Account {
            id: id.clone(),
            user_id: user.id,
            username: user.name,
            display_name: user.display_name,
            alias: req.alias.filter(|x| !x.trim().is_empty()),
            group: req.group.filter(|x| !x.trim().is_empty()),
            status: v.status,
            moderation_note: v.note,
            has_totp: totp_secret.is_some(),
            last_validated: Some(Utc::now()),
            created_at: Utc::now(),
            ..Default::default()
        };
        write(&s.accounts).push(a.clone());
        s.save_accounts()?;
        a
    };
    s.event(
        EventLevel::Success,
        Some(&account.id),
        format!("{} {}", if existing.is_some() { "Refreshed session for" } else { "Added" }, account.label()),
    );
    Ok(Json(account))
}

async fn update_account(State(s): St, Path(id): Path<String>, Json(req): Json<UpdateAccountRequest>) -> ApiResult<Account> {
    if s.account(&id).is_none() {
        return Err(ApiError::not_found("account not found"));
    }
    if let Some(p) = req.profile.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        if read(&s.settings).profile(p).is_none() {
            return Err(ApiError::bad("that launch profile doesn't exist"));
        }
    }
    let mut totp_change: Option<Option<String>> = None;
    if let Some(t) = req.totp_secret.as_deref() {
        totp_change = Some(if t.trim().is_empty() { None } else { Some(totp::normalize_secret(t)?) });
    }
    let new_cookie = match req.cookie.as_deref().filter(|c| !c.trim().is_empty()) {
        Some(c) => {
            let c = normalize_cookie(c)?;
            let v = s.roblox.validate(&c).await?;
            let user = v.user.ok_or_else(|| ApiError::bad("that cookie is invalid or expired"))?;
            let expected = s.account(&id).map(|a| a.user_id).unwrap_or(0);
            if expected != 0 && user.id != expected {
                return Err(ApiError::bad(format!("that cookie belongs to {} — a different account", user.name)));
            }
            Some((c, v.status, v.note))
        }
        None => None,
    };
    {
        let mut vault = lock(&s.vault);
        match &totp_change {
            Some(Some(t)) => vault.set(&vault::totp_key(&id), t)?,
            Some(None) => vault.remove(&vault::totp_key(&id))?,
            None => {}
        }
        if let Some((c, _, _)) = &new_cookie {
            vault.set(&vault::cookie_key(&id), c)?;
        }
    }
    let updated = s.update_account(&id, |a| {
        if let Some(al) = req.alias {
            a.alias = Some(al.trim().to_string()).filter(|x| !x.is_empty());
        }
        if let Some(g) = req.group {
            a.group = Some(g.trim().to_string()).filter(|x| !x.is_empty());
        }
        if let Some(t) = req.tags {
            a.tags = t.into_iter().map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
        }
        if let Some(n) = req.notes {
            a.notes = n;
        }
        if let Some(p) = &req.profile {
            a.profile = Some(p.trim().to_string()).filter(|x| !x.is_empty());
        }
        if let Some(change) = &totp_change {
            a.has_totp = change.is_some();
        }
        if let Some((_, status, note)) = &new_cookie {
            a.status = *status;
            a.moderation_note = note.clone();
            a.last_validated = Some(Utc::now());
        }
    })?;
    Ok(Json(updated))
}

async fn delete_account(State(s): St, Path(id): Path<String>) -> ApiResult<Value> {
    let label = s.account_label(&id);
    engine::kill_account(&s, &id, "account removed");
    lock(&s.sessions).remove(&id);
    let removed = {
        let mut accts = write(&s.accounts);
        let before = accts.len();
        accts.retain(|a| a.id != id);
        accts.len() != before
    };
    if !removed {
        return Err(ApiError::not_found("account not found"));
    }
    s.save_accounts()?;
    lock(&s.vault).remove_account(&id)?;
    s.event(EventLevel::Info, None, format!("Removed {label}"));
    Ok(Json(json!({ "removed": true })))
}

async fn validate_one(State(s): St, Path(id): Path<String>) -> ApiResult<Account> {
    Ok(Json(tasks::validate_account(&s, &id).await?))
}

async fn validate_all(State(s): St) -> ApiResult<Value> {
    tokio::spawn(tasks::validate_all(s.clone()));
    Ok(Json(json!({ "started": true })))
}

async fn totp_code(State(s): St, Path(id): Path<String>) -> ApiResult<TotpCode> {
    let secret = s.totp_secret(&id).ok_or_else(|| ApiError::not_found("no 2FA secret stored for this account"))?;
    Ok(Json(totp::generate(&secret, totp::now_unix())?))
}

fn checked_path(p: &str, ext: &str) -> Result<PathBuf, ApiError> {
    let path = PathBuf::from(p.trim());
    if !path.is_absolute() {
        return Err(ApiError::bad("use a full file path"));
    }
    let ok_ext = path.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case(ext)).unwrap_or(false);
    if !ok_ext {
        return Err(ApiError::bad(format!("file must end in .{ext}")));
    }
    Ok(path)
}

async fn export_share(State(s): St, Path(id): Path<String>, Json(req): Json<FileRequest>) -> ApiResult<Value> {
    let path = checked_path(&req.path, "ramshare")?;
    let account = s.account(&id).ok_or_else(|| ApiError::not_found("account not found"))?;
    let cookie = s.cookie(&id).ok_or_else(|| ApiError::bad("no cookie stored for this account"))?;
    let totp = s.totp_secret(&id).map(|t| t.to_string());
    let expires = req
        .expires_in_hours
        .filter(|h| *h > 0)
        .map(|h| Utc::now() + chrono::Duration::hours(h as i64));
    let passphrase = req.passphrase.clone();
    let label = account.label().to_string();
    let sealed = tokio::task::spawn_blocking(move || {
        backup::seal_share(account, cookie.to_string(), totp, expires, &passphrase, KdfParams::DEFAULT)
    })
    .await
    .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;
    ram_core::store::write_bytes_atomic(&path, &sealed)?;
    s.event(EventLevel::Info, Some(&id), format!("Exported {label} to {}", path.display()));
    Ok(Json(json!({ "path": path.display().to_string() })))
}

fn merge_imported(s: &AppState, mut incoming: Account, cookie: Option<String>, totp: Option<String>) -> anyhow::Result<bool> {
    let existing = read(&s.accounts).iter().find(|a| a.user_id == incoming.user_id && a.user_id != 0).map(|a| a.id.clone());
    let id = match &existing {
        Some(id) => id.clone(),
        None => {
            if read(&s.accounts).iter().any(|a| a.id == incoming.id) || incoming.id.is_empty() {
                incoming.id = uuid::Uuid::new_v4().to_string();
            }
            incoming.id.clone()
        }
    };
    {
        let mut vault = lock(&s.vault);
        if let Some(c) = &cookie {
            vault.set(&vault::cookie_key(&id), c)?;
        }
        if let Some(t) = &totp {
            vault.set(&vault::totp_key(&id), t)?;
        }
    }
    if existing.is_some() {
        s.update_account(&id, |a| {
            if a.alias.is_none() {
                a.alias = incoming.alias.clone();
            }
            if a.group.is_none() {
                a.group = incoming.group.clone();
            }
            if totp.is_some() {
                a.has_totp = true;
            }
            a.status = AccountStatus::Unknown;
        })?;
        Ok(false)
    } else {
        incoming.has_totp = totp.is_some();
        incoming.status = AccountStatus::Unknown;
        incoming.shared_in_use = false;
        write(&s.accounts).push(incoming);
        s.save_accounts()?;
        Ok(true)
    }
}

async fn import_share(State(s): St, Json(req): Json<FileRequest>) -> ApiResult<ImportReport> {
    let path = checked_path(&req.path, "ramshare")?;
    let data = std::fs::read(&path).map_err(|e| ApiError::bad(format!("couldn't read file: {e}")))?;
    let pass = req.passphrase.clone();
    let payload = tokio::task::spawn_blocking(move || backup::open_share(&data, &pass, Utc::now()))
        .await
        .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;
    let added = merge_imported(&s, payload.account.clone(), Some(payload.cookie.clone()), payload.totp_secret.clone())?;
    s.event(EventLevel::Success, None, format!("Imported {} from .ramshare", payload.account.label()));
    tokio::spawn(tasks::validate_all(s.clone()));
    Ok(Json(ImportReport { added: added as u32, updated: (!added) as u32 }))
}

// ---------------------------------------------------------------- sessions & launching

async fn list_sessions(State(s): St) -> Json<Vec<Session>> {
    Json(lock(&s.sessions).values().map(|r| r.session.clone()).collect())
}

async fn session_log(State(s): St, Path(id): Path<String>) -> ApiResult<SessionLog> {
    let sessions = lock(&s.sessions);
    let rt = sessions.get(&id).ok_or_else(|| ApiError::not_found("no session for this account"))?;
    Ok(Json(SessionLog {
        account_id: id.clone(),
        log_file: rt.session.log_file.clone(),
        lines: rt.tail.as_ref().map(|t| t.recent(300)).unwrap_or_default(),
    }))
}

async fn resolve_link(s: &Arc<AppState>, link: &str, preferred: &[String]) -> Result<LaunchTarget, ApiError> {
    match links::parse_link(link)? {
        ParsedLink::Target(t) => Ok(t),
        ParsedLink::ShareCode(code) => {
            let cookie = preferred
                .iter()
                .find_map(|id| s.cookie(id))
                .or_else(|| s.any_valid_cookie())
                .ok_or_else(|| ApiError::bad("add a valid account first; share links need one to resolve"))?;
            let (place_id, link_code) = s.roblox.resolve_share_link(&cookie, &code).await?;
            Ok(LaunchTarget::Private { place_id, link_code: Some(link_code), access_code: None })
        }
    }
}

async fn launch(State(s): St, Json(req): Json<LaunchRequest>) -> ApiResult<Value> {
    let accounts = s.select_accounts(&req.account_ids, req.group.as_deref());
    if accounts.is_empty() {
        return Err(ApiError::bad("no matching accounts"));
    }
    let target = match (req.target, req.link.as_deref().map(str::trim).filter(|l| !l.is_empty())) {
        (Some(t), _) => t,
        (None, Some(link)) => resolve_link(&s, link, &req.account_ids).await?,
        (None, None) => LaunchTarget::Home,
    };
    if let LaunchTarget::Follow { leader_account_id } = &target {
        if s.account(leader_account_id).is_none() {
            return Err(ApiError::bad("leader account not found"));
        }
    }
    let res = engine::enqueue(&s, &accounts, &target);
    Ok(Json(json!({
        "queued": res.queued,
        "skipped": res.skipped.iter().map(|(id, why)| json!({"accountId": id, "reason": why})).collect::<Vec<_>>(),
        "target": target,
    })))
}

async fn kill(State(s): St, Json(req): Json<KillRequest>) -> ApiResult<Value> {
    let ids: Vec<String> = if req.all {
        lock(&s.sessions).keys().cloned().collect()
    } else {
        s.select_accounts(&req.account_ids, req.group.as_deref()).into_iter().map(|a| a.id).collect()
    };
    let stopped = ids.iter().filter(|id| engine::kill_account(&s, id, "stopped by user")).count();
    Ok(Json(json!({ "stopped": stopped })))
}

async fn follow(State(s): St, Json(req): Json<FollowRequest>) -> ApiResult<Value> {
    if s.account(&req.leader_account_id).is_none() {
        return Err(ApiError::bad("leader account not found"));
    }
    let followers: Vec<Account> = s
        .select_accounts(&req.follower_account_ids, None)
        .into_iter()
        .filter(|a| a.id != req.leader_account_id)
        .collect();
    let target = LaunchTarget::Follow { leader_account_id: req.leader_account_id };
    let res = engine::enqueue(&s, &followers, &target);
    Ok(Json(json!({ "queued": res.queued.len(), "skipped": res.skipped.len() })))
}

async fn retile(State(s): St) -> Json<Value> {
    Json(json!({ "placed": engine::retile(&s) }))
}

async fn list_desktops(State(s): St) -> Json<Vec<DesktopInfo>> {
    Json(s.desktop_summary())
}

async fn view_desktop(State(s): St, Json(req): Json<ViewRequest>) -> ApiResult<Value> {
    if !desktop::is_ours(&req.name) {
        return Err(ApiError::bad("that isn't one of Mastermind's desktops"));
    }
    let d = s.desktop(&req.name)?;
    let label = req.name.trim_start_matches(desktop::PREFIX).replace('-', " ");
    let minutes = read(&s.settings).view_minutes;
    desktop::view(&d, &label, std::time::Duration::from_secs(minutes as u64 * 60))?;
    s.event(EventLevel::Info, None, format!("Showing hidden desktop {label} (back in {minutes} min, or press Esc)"));
    Ok(Json(json!({ "viewing": req.name, "returnsInMinutes": minutes })))
}

async fn return_desktop(State(_s): St) -> ApiResult<Value> {
    desktop::end_view();
    desktop::switch_to_default()?;
    Ok(Json(json!({ "returned": true })))
}

async fn clear_queue(State(s): St) -> Json<Value> {
    Json(json!({ "removed": engine::clear_queue(&s) }))
}

#[derive(Deserialize)]
struct LinkBody {
    link: String,
}

async fn parse_link(State(_s): St, Json(b): Json<LinkBody>) -> ApiResult<ParsedLinkView> {
    Ok(Json(match links::parse_link(&b.link)? {
        ParsedLink::Target(t) => ParsedLinkView { description: t.describe(), target: Some(t), share_code: None },
        ParsedLink::ShareCode(c) => ParsedLinkView {
            description: "private server share link (resolved at launch)".into(),
            target: None,
            share_code: Some(c),
        },
    }))
}

#[derive(Deserialize)]
struct ServersQuery {
    cursor: Option<String>,
    order: Option<String>,
}

async fn servers(State(s): St, Path(place_id): Path<u64>, Query(q): Query<ServersQuery>) -> ApiResult<ServerPage> {
    let cookie = s.any_valid_cookie();
    let desc = q.order.as_deref().map(|o| o.eq_ignore_ascii_case("desc")).unwrap_or(false);
    Ok(Json(s.roblox.public_servers(cookie.as_deref().map(|c| c.as_str()), place_id, q.cursor.as_deref(), desc).await?))
}

// ---------------------------------------------------------------- settings & webhook

async fn get_settings(State(s): St) -> Json<Settings> {
    Json(s.settings())
}

async fn put_settings(State(s): St, Json(new): Json<Settings>) -> ApiResult<Settings> {
    fflags::validate_custom(&new.fflags.custom)?;
    for t in &new.triggers {
        regex::RegexBuilder::new(&t.pattern)
            .size_limit(1 << 20)
            .build()
            .map_err(|e| ApiError::bad(format!("trigger '{}': {e}", t.name)))?;
    }
    let saved = s.save_settings(new)?;
    s.refresh_install();
    if let Err(e) = s.sync_install_fflags() {
        s.event(EventLevel::Warn, None, format!("Couldn't update Roblox's own flag file: {e}"));
    }
    Ok(Json(saved))
}

async fn put_webhook(State(s): St, Json(req): Json<WebhookUpdate>) -> ApiResult<Settings> {
    match req.url.as_deref().map(str::trim) {
        Some("") | None => lock(&s.vault).remove(vault::WEBHOOK_KEY)?,
        Some(url) => {
            webhook::validate_url(url)?;
            lock(&s.vault).set(vault::WEBHOOK_KEY, url)?;
        }
    }
    let saved = s.save_settings(s.settings())?;
    Ok(Json(saved))
}

async fn test_webhook(State(s): St) -> ApiResult<Value> {
    let url = lock(&s.vault)
        .get(vault::WEBHOOK_KEY)
        .map(str::to_string)
        .ok_or_else(|| ApiError::bad("no webhook URL saved"))?;
    let topic = format!("test:{}", uuid::Uuid::new_v4());
    s.notifier
        .send(&url, &topic, "Mastermind test", "Webhook alerts are working.", Tone::Good)
        .await?;
    Ok(Json(json!({ "sent": true })))
}

// ---------------------------------------------------------------- schedules

async fn list_schedules(State(s): St) -> Json<Vec<Schedule>> {
    Json(tasks::next_runs(&s))
}

fn validate_schedule(input: &ScheduleInput) -> Result<(), ApiError> {
    if input.name.trim().is_empty() {
        return Err(ApiError::bad("give the schedule a name"));
    }
    schedule::parse(&input.cron)?;
    Ok(())
}

async fn create_schedule(State(s): St, Json(input): Json<ScheduleInput>) -> ApiResult<Schedule> {
    validate_schedule(&input)?;
    let sched = Schedule {
        id: uuid::Uuid::new_v4().to_string(),
        name: input.name.trim().to_string(),
        cron: input.cron.trim().to_string(),
        action: input.action,
        enabled: input.enabled,
        last_run: None,
        next_run: None,
    };
    write(&s.schedules).push(sched.clone());
    s.save_schedules()?;
    Ok(Json(sched))
}

async fn update_schedule(State(s): St, Path(id): Path<String>, Json(input): Json<ScheduleInput>) -> ApiResult<Schedule> {
    validate_schedule(&input)?;
    let updated = {
        let mut list = write(&s.schedules);
        let sched = list.iter_mut().find(|x| x.id == id).ok_or_else(|| ApiError::not_found("schedule not found"))?;
        sched.name = input.name.trim().to_string();
        sched.cron = input.cron.trim().to_string();
        sched.action = input.action;
        sched.enabled = input.enabled;
        sched.clone()
    };
    lock(&s.schedule_next).remove(&id);
    s.save_schedules()?;
    Ok(Json(updated))
}

async fn delete_schedule(State(s): St, Path(id): Path<String>) -> ApiResult<Value> {
    write(&s.schedules).retain(|x| x.id != id);
    lock(&s.schedule_next).remove(&id);
    s.save_schedules()?;
    Ok(Json(json!({ "removed": true })))
}

async fn run_schedule(State(s): St, Path(id): Path<String>) -> ApiResult<Value> {
    let sched = read(&s.schedules).iter().find(|x| x.id == id).cloned().ok_or_else(|| ApiError::not_found("schedule not found"))?;
    s.event(EventLevel::Info, None, format!("Running schedule '{}' now", sched.name));
    tasks::run_action(&s, &sched.action);
    Ok(Json(json!({ "ran": true })))
}

// ---------------------------------------------------------------- fflags & maintenance

async fn fflag_state(State(s): St) -> Json<FFlagState> {
    let install = read(&s.install).clone();
    let (file, current, managed) = match &install {
        Some(i) => {
            let dir = PathBuf::from(&i.version_dir);
            (
                Some(fflags::settings_path(&dir).display().to_string()),
                fflags::read_current(&dir).unwrap_or_default(),
                fflags::managed_keys(&dir),
            )
        }
        None => (None, Default::default(), Vec::new()),
    };
    Json(FFlagState { install, file, current, managed_keys: managed, preview: s.desired_fflags() })
}

/// Launches always write each client's own flags; this only brings Roblox's
/// install in line with the "outside Mastermind" option.
async fn fflags_apply(State(s): St) -> ApiResult<FFlagState> {
    s.refresh_install().ok_or_else(|| ApiError::not_found("Roblox isn't installed"))?;
    s.sync_install_fflags()?;
    let outside = read(&s.settings).fflags.outside_clients;
    s.event(
        EventLevel::Success,
        None,
        if outside {
            "Graphics flags saved. Clients Mastermind launches and Roblox opened from the website both get them."
        } else {
            "Graphics flags saved for clients Mastermind launches."
        },
    );
    Ok(fflag_state(State(s)).await)
}

async fn fflags_clear(State(s): St) -> ApiResult<FFlagState> {
    let install = s.refresh_install().ok_or_else(|| ApiError::not_found("Roblox isn't installed"))?;
    fflags::clear(&PathBuf::from(&install.version_dir))?;
    s.event(EventLevel::Info, None, "Removed Mastermind's FFlags from the Roblox client");
    Ok(fflag_state(State(s)).await)
}

/// Close Roblox's background tray processes (no window, no game), which can
/// hold the lock that lets clients run side by side.
async fn close_tray(State(s): St) -> Json<Value> {
    let closed = {
        let mut mon = lock(&s.monitor);
        let pids: Vec<u32> = mon.tray_processes().into_iter().map(|(pid, _)| pid).collect();
        pids.into_iter().filter(|&pid| mon.kill(pid)).count()
    };
    if closed > 0 {
        s.event(EventLevel::Info, None, format!("Closed {closed} Roblox tray process{}", if closed == 1 { "" } else { "es" }));
    }
    Json(json!({ "closed": closed }))
}

async fn clean_cache(State(s): St) -> ApiResult<CleanReport> {
    let report = tokio::task::spawn_blocking(|| cleaner::clean(&cleaner::cache_locations()))
        .await
        .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    s.event(
        EventLevel::Success,
        None,
        format!(
            "Cache cleaned: {} files, {:.1} MB freed ({} in use skipped)",
            report.files_removed,
            report.bytes_freed as f64 / 1_048_576.0,
            report.skipped_in_use
        ),
    );
    Ok(Json(report))
}

async fn protocol_status(State(_s): St) -> Json<ProtocolStatus> {
    let command = process::protocol_command();
    let exists = command.as_deref().and_then(process::exe_from_command).map(|p| p.is_file()).unwrap_or(false);
    Json(ProtocolStatus { command, points_to_existing_file: exists })
}

async fn repair_protocol(State(s): St) -> ApiResult<ProtocolStatus> {
    let install = s.refresh_install().ok_or_else(|| ApiError::not_found("Roblox isn't installed"))?;
    process::repair_protocol(&PathBuf::from(&install.exe))?;
    s.event(EventLevel::Success, None, "Repaired the roblox-player: link handler");
    Ok(protocol_status(State(s)).await)
}

async fn refresh_install(State(s): St) -> Json<Option<RobloxInstall>> {
    Json(s.refresh_install())
}

// ---------------------------------------------------------------- vault backup

async fn vault_export(State(s): St, Json(req): Json<FileRequest>) -> ApiResult<Value> {
    let path = checked_path(&req.path, "ramvault")?;
    let payload = backup::new_vault_payload(
        read(&s.accounts).clone(),
        lock(&s.vault).export_all(),
        s.settings(),
        read(&s.schedules).clone(),
    );
    let pass = req.passphrase.clone();
    let sealed = tokio::task::spawn_blocking(move || backup::seal_vault(&payload, &pass, KdfParams::DEFAULT))
        .await
        .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;
    ram_core::store::write_bytes_atomic(&path, &sealed)?;
    s.event(EventLevel::Success, None, format!("Encrypted backup written to {}", path.display()));
    Ok(Json(json!({ "path": path.display().to_string() })))
}

async fn vault_import(State(s): St, Json(req): Json<FileRequest>) -> ApiResult<ImportReport> {
    let path = checked_path(&req.path, "ramvault")?;
    let data = std::fs::read(&path).map_err(|e| ApiError::bad(format!("couldn't read file: {e}")))?;
    let pass = req.passphrase.clone();
    let payload = tokio::task::spawn_blocking(move || backup::open_vault(&data, &pass))
        .await
        .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;
    let mut report = ImportReport { added: 0, updated: 0 };
    for a in &payload.accounts {
        let cookie = payload.secrets.get(&vault::cookie_key(&a.id)).cloned();
        let totp = payload.secrets.get(&vault::totp_key(&a.id)).cloned();
        if merge_imported(&s, a.clone(), cookie, totp)? {
            report.added += 1;
        } else {
            report.updated += 1;
        }
    }
    if let Some(url) = payload.secrets.get(vault::WEBHOOK_KEY) {
        let mut vault = lock(&s.vault);
        if !vault.contains(vault::WEBHOOK_KEY) {
            vault.set(vault::WEBHOOK_KEY, url)?;
        }
    }
    s.event(
        EventLevel::Success,
        None,
        format!("Backup restored: {} added, {} updated", report.added, report.updated),
    );
    tokio::spawn(tasks::validate_all(s.clone()));
    Ok(Json(report))
}

async fn analytics_summary(State(s): St) -> Json<AnalyticsSummary> {
    Json(analytics::summary(&s))
}

async fn shutdown(State(s): St) -> Json<Value> {
    s.event(EventLevel::Info, None, "Daemon shutting down (Roblox clients keep running)");
    s.shutdown.notify_waiters();
    Json(json!({ "stopping": true }))
}
