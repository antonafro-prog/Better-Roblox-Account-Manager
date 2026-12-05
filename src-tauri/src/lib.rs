//! Desktop UI host. The window is a thin client of `ram-daemon`: every data
//! call goes through `daemon_request`, which adds the bearer token in Rust so
//! the token never reaches the web view.

use ram_core::daemon_info::DaemonInfo;
use ram_core::paths::AppPaths;
use serde::Serialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

struct Daemon {
    http: reqwest::Client,
    paths: AppPaths,
}

async fn call(d: &Daemon, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    if !path.starts_with("/v1/") || path.contains("..") {
        return Err("invalid API path".into());
    }
    let info = DaemonInfo::read(&d.paths).ok_or("The Mastermind service isn't running.")?;
    let method = reqwest::Method::from_bytes(method.as_bytes()).map_err(|_| "invalid HTTP method")?;
    let mut req = d.http.request(method, format!("{}{}", info.base_url(), path)).bearer_auth(&info.token);
    if let Some(b) = body {
        req = req.json(&b);
    }
    let resp = req.send().await.map_err(|_| "Couldn't reach the Mastermind service.".to_string())?;
    let status = resp.status();
    let v: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        return Err(v["error"].as_str().map(str::to_string).unwrap_or_else(|| status.to_string()));
    }
    Ok(v)
}

#[tauri::command]
async fn daemon_request(
    state: tauri::State<'_, Daemon>,
    method: String,
    path: String,
    body: Option<Value>,
) -> Result<Value, String> {
    call(&state, &method, &path, body).await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DaemonStatus {
    running: bool,
    started_now: bool,
    data_dir: String,
    error: Option<String>,
}

async fn ping(d: &Daemon) -> bool {
    call(d, "GET", "/v1/status", None).await.is_ok()
}

fn daemon_exe() -> Option<PathBuf> {
    let dir = ram_core::paths::exe_dir()?;
    let name = if cfg!(windows) { "ram-daemon.exe" } else { "ram-daemon" };
    let p = dir.join(name);
    p.is_file().then_some(p)
}

fn spawn_daemon(exe: &PathBuf) -> std::io::Result<()> {
    let mut cmd = std::process::Command::new(exe);
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    }
    cmd.spawn().map(|_| ())
}

/// Make sure the daemon is up, starting it if needed. It keeps running after
/// the window closes so clients stay watched.
#[tauri::command]
async fn ensure_daemon(state: tauri::State<'_, Daemon>) -> Result<DaemonStatus, String> {
    let data_dir = state.paths.root.display().to_string();
    if ping(&state).await {
        return Ok(DaemonStatus { running: true, started_now: false, data_dir, error: None });
    }
    let Some(exe) = daemon_exe() else {
        return Ok(DaemonStatus {
            running: false,
            started_now: false,
            data_dir,
            error: Some("ram-daemon wasn't found next to the app. Build it with `cargo build -p ram-daemon`.".into()),
        });
    };
    if let Err(e) = spawn_daemon(&exe) {
        return Ok(DaemonStatus { running: false, started_now: false, data_dir, error: Some(format!("Couldn't start the service: {e}")) });
    }
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        if ping(&state).await {
            return Ok(DaemonStatus { running: true, started_now: true, data_dir, error: None });
        }
    }
    Ok(DaemonStatus {
        running: false,
        started_now: false,
        data_dir: data_dir.clone(),
        error: Some(format!("The service started but didn't respond. Check the log in {data_dir}\\logs.")),
    })
}

const AUTOFILL_JS: &str = r#"(function(code){
  var el = document.querySelector('#two-step-verification-code-input, input[autocomplete="one-time-code"], input[name="two-step-verification-code-input"]');
  if (!el || el.value) return;
  var setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
  setter.call(el, code);
  el.dispatchEvent(new Event('input', { bubbles: true }));
})"#;

/// Open an isolated (InPrivate) Roblox sign-in window and capture the
/// `.ROBLOSECURITY` cookie as soon as the sign-in completes. With an
/// `account_id`, the captured cookie refreshes that account and its stored
/// 2FA code is filled in automatically.
#[tauri::command]
async fn open_login(app: AppHandle, account_id: Option<String>) -> Result<(), String> {
    let label = format!("login-{}", uuid::Uuid::new_v4().simple());
    let start: tauri::Url = "https://www.roblox.com/login".parse().map_err(|_| "bad url")?;
    let window = WebviewWindowBuilder::new(&app, &label, WebviewUrl::External(start))
        .title("Sign in to Roblox — Mastermind")
        .inner_size(500.0, 780.0)
        .incognito(true)
        .build()
        .map_err(|e| e.to_string())?;
    drop(window);

    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        let roblox: tauri::Url = "https://www.roblox.com/".parse().expect("static url");
        for tick in 0..(15 * 60) {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let Some(w) = app2.get_webview_window(&label) else {
                let _ = app2.emit("login-finished", json!({ "ok": false, "cancelled": true }));
                return;
            };
            let daemon = app2.state::<Daemon>();
            if let (Some(id), true) = (&account_id, tick % 2 == 0) {
                if let Ok(code) = call(&daemon, "GET", &format!("/v1/accounts/{id}/totp"), None).await {
                    if let Some(c) = code["code"].as_str() {
                        let _ = w.eval(format!("{AUTOFILL_JS}({});", json!(c)));
                    }
                }
            }
            let Ok(cookies) = w.cookies_for_url(roblox.clone()) else { continue };
            let Some(cookie) = cookies.iter().find(|c| c.name() == ".ROBLOSECURITY").map(|c| c.value().to_string()) else {
                continue;
            };
            let result = match &account_id {
                Some(id) => call(&daemon, "PATCH", &format!("/v1/accounts/{id}"), Some(json!({ "cookie": cookie }))).await,
                None => call(&daemon, "POST", "/v1/accounts", Some(json!({ "cookie": cookie }))).await,
            };
            let payload = match result {
                Ok(account) => json!({ "ok": true, "account": account }),
                Err(e) => json!({ "ok": false, "error": e }),
            };
            let _ = app2.emit("login-finished", payload);
            let _ = w.close();
            return;
        }
    });
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Daemon {
            http: reqwest::Client::builder().timeout(Duration::from_secs(60)).build().expect("http client"),
            paths: AppPaths::detect(),
        })
        .invoke_handler(tauri::generate_handler![daemon_request, ensure_daemon, open_login])
        .run(tauri::generate_context!())
        .expect("error while running Mastermind");
}
