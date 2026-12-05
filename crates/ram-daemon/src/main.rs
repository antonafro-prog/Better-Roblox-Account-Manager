//! `ram-daemon`: the headless fleet engine. The desktop UI and `ram-cli`
//! both talk to it over its loopback API, so Roblox clients keep being
//! watched and rejoined even if the UI crashes or is closed.

mod analytics;
mod api;
mod engine;
mod state;
mod tasks;

use chrono::Utc;
use ram_core::daemon_info::DaemonInfo;
use ram_core::paths::AppPaths;
use std::time::Duration;
use tracing_subscriber::EnvFilter;

async fn already_running(info: &DaemonInfo) -> bool {
    let Ok(client) = reqwest::Client::builder().timeout(Duration::from_millis(1500)).build() else {
        return false;
    };
    client
        .get(format!("{}/v1/status", info.base_url()))
        .bearer_auth(&info.token)
        .send()
        .await
        .map(|r| r.status().is_success())
        .unwrap_or(false)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let paths = AppPaths::detect();
    paths.ensure()?;

    let file_appender = tracing_appender::rolling::daily(paths.logs_dir(), "daemon.log");
    let (file_writer, _guard) = tracing_appender::non_blocking(file_appender);
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .with_writer(file_writer)
        .with_ansi(false)
        .init();

    // One daemon per data directory. The OS releases the lock if we crash.
    let lock_file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(paths.root.join("daemon.lock"))?;
    if lock_file.try_lock().is_err() {
        if let Some(info) = DaemonInfo::read(&paths) {
            if already_running(&info).await {
                eprintln!("ram-daemon is already running on port {}", info.port);
                return Ok(());
            }
        }
        anyhow::bail!("another ram-daemon holds the lock for {}", paths.root.display());
    }

    let state = state::AppState::load(paths.clone())?;
    state.apply_multi_instance();

    let port: u16 = std::env::var("RAM_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(0);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    let port = listener.local_addr()?.port();
    DaemonInfo {
        port,
        token: state.token.clone(),
        pid: std::process::id(),
        version: ram_core::VERSION.to_string(),
        started_at: Utc::now(),
    }
    .write(&paths)?;

    state.event(
        ram_core::model::EventLevel::Info,
        None,
        format!(
            "Service started. Sessions are encrypted with a key held by {}{}.",
            state.vault_backend,
            if paths.portable { " (portable mode)" } else { "" }
        ),
    );
    // Older versions wrote graphics flags into Roblox's install, where every
    // client (including ones opened from the website) picked them up.
    match state.sync_install_fflags() {
        Ok(true) if !state.settings().fflags.outside_clients => state.event(
            ram_core::model::EventLevel::Info,
            None,
            "Graphics flags now apply only to clients Mastermind launches. Roblox opened from the website is back to normal graphics.",
        ),
        Ok(_) => {}
        Err(e) => tracing::warn!("couldn't update Roblox's own flag file: {e}"),
    }
    println!("ram-daemon listening on 127.0.0.1:{port} (data: {})", paths.root.display());

    tokio::spawn(tasks::sampler(state.clone()));
    tokio::spawn(tasks::memory_loop(state.clone()));
    tokio::spawn(engine::queue_worker(state.clone()));
    tokio::spawn(engine::watchdog(state.clone()));
    tokio::spawn(tasks::validator_loop(state.clone()));
    tokio::spawn(tasks::economy_loop(state.clone()));
    tokio::spawn(tasks::scheduler_loop(state.clone()));

    let app = api::router(state.clone());
    let shutdown_state = state.clone();
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {},
                _ = shutdown_state.shutdown.notified() => {},
            }
        })
        .await?;

    DaemonInfo::remove(&paths);
    drop(lock_file);
    Ok(())
}
