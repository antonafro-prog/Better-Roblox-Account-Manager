fn main() {
    // Declaring the app's commands makes Tauri generate permissions for them,
    // so only windows granted those permissions (the main window) can call
    // them. The Roblox sign-in window gets none.
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(&["daemon_request", "ensure_daemon", "open_login"])),
    )
    .expect("failed to run tauri-build");
}
