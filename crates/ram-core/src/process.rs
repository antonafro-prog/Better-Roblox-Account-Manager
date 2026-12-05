//! Roblox install discovery, spawning and window control.
//!
//! Nothing here injects into or reads the memory of the Roblox client.
//! Multiple clients need two things: each launched through its own path
//! ([`crate::slots`]), and `ROBLOX_singletonMutex` kept owned
//! ([`hold_singleton_mutex`]). Windows are moved with ordinary `SetWindowPos`.

use crate::model::RobloxInstall;
use crate::tiling::Rect;
use crate::{Error, Result};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{SystemTime, UNIX_EPOCH};

pub const PLAYER_EXE: &str = "RobloxPlayerBeta.exe";

fn version_roots() -> Vec<(PathBuf, &'static str)> {
    let mut v = Vec::new();
    if let Some(local) = crate::paths::local_app_data() {
        v.push((local.join("Roblox").join("Versions"), "Roblox"));
        v.push((local.join("Bloxstrap").join("Versions"), "Bloxstrap"));
        v.push((local.join("Fishstrap").join("Versions"), "Fishstrap"));
    }
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Ok(pf) = std::env::var(var) {
            v.push((PathBuf::from(pf).join("Roblox").join("Versions"), "Roblox (all users)"));
        }
    }
    v
}

fn install_from_exe(exe: &Path, source: &str) -> RobloxInstall {
    let dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    RobloxInstall {
        exe: exe.display().to_string(),
        version: dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        version_dir: dir.display().to_string(),
        source: source.to_string(),
    }
}

/// Find the newest `RobloxPlayerBeta.exe`, so launches keep working after
/// Roblox's weekly update moves it into a new `version-xxxx` folder.
pub fn resolve_player(override_path: Option<&str>) -> Option<RobloxInstall> {
    if let Some(p) = override_path.map(str::trim).filter(|p| !p.is_empty()) {
        let p = PathBuf::from(p);
        let exe = if p.is_dir() { p.join(PLAYER_EXE) } else { p };
        if exe.is_file() {
            return Some(install_from_exe(&exe, "Custom path"));
        }
    }
    let mut candidates: Vec<(SystemTime, PathBuf, &'static str)> = Vec::new();
    for (root, source) in version_roots() {
        let Ok(rd) = std::fs::read_dir(&root) else { continue };
        for entry in rd.flatten() {
            let exe = entry.path().join(PLAYER_EXE);
            if let Ok(meta) = std::fs::metadata(&exe) {
                candidates.push((meta.modified().unwrap_or(UNIX_EPOCH), exe, source));
            }
        }
    }
    if let Some(exe) = protocol_command().as_deref().and_then(exe_from_command) {
        let is_player = exe.file_name().map(|n| n.eq_ignore_ascii_case(PLAYER_EXE)).unwrap_or(false);
        if is_player && !candidates.iter().any(|(_, p, _)| p == &exe) {
            if let Ok(meta) = std::fs::metadata(&exe) {
                candidates.push((meta.modified().unwrap_or(UNIX_EPOCH), exe, "Protocol handler"));
            }
        }
    }
    candidates.sort_by(|a, b| b.0.cmp(&a.0));
    candidates.first().map(|(_, exe, src)| install_from_exe(exe, src))
}

/// Pull the executable path out of a shell command like `"C:\x\y.exe" %1`.
pub fn exe_from_command(cmd: &str) -> Option<PathBuf> {
    let cmd = cmd.trim();
    if let Some(rest) = cmd.strip_prefix('"') {
        return rest.split('"').next().map(PathBuf::from);
    }
    let lower = cmd.to_ascii_lowercase();
    lower.find(".exe").map(|i| PathBuf::from(&cmd[..i + 4]))
}

/// Start `exe uri` on the current desktop. `exe` is normally a launch-slot
/// path (see [`crate::slots`]) so several clients can run at once.
pub fn spawn_player(exe: &Path, uri: &str) -> Result<u32> {
    if !exe.is_file() {
        return Err(Error::NotFound(format!("{} (Roblox may have updated; refresh the install)", exe.display())));
    }
    let cwd = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    let child = std::process::Command::new(exe)
        .arg(uri)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(child.id())
}

// ------------------------------------------------------------------ registry

#[cfg(windows)]
pub fn protocol_command() -> Option<String> {
    use winreg::enums::{HKEY_CLASSES_ROOT, HKEY_CURRENT_USER};
    use winreg::RegKey;
    let read = |root: RegKey, path: &str| root.open_subkey(path).ok()?.get_value::<String, _>("").ok();
    read(RegKey::predef(HKEY_CURRENT_USER), r"Software\Classes\roblox-player\shell\open\command")
        .or_else(|| read(RegKey::predef(HKEY_CLASSES_ROOT), r"roblox-player\shell\open\command"))
}

#[cfg(not(windows))]
pub fn protocol_command() -> Option<String> {
    None
}

/// Point the per-user `roblox-player:` and `roblox:` handlers at `exe`.
/// Writes HKCU only, so no admin rights are needed.
#[cfg(windows)]
pub fn repair_protocol(exe: &Path) -> Result<()> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    if !exe.is_file() {
        return Err(Error::NotFound(exe.display().to_string()));
    }
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let exe_s = exe.display().to_string();
    for scheme in ["roblox-player", "roblox"] {
        let (key, _) = hkcu.create_subkey(format!(r"Software\Classes\{scheme}"))?;
        key.set_value("", &format!("URL: Roblox Protocol"))?;
        key.set_value("URL Protocol", &"")?;
        let (icon, _) = key.create_subkey("DefaultIcon")?;
        icon.set_value("", &exe_s)?;
        let (cmd, _) = key.create_subkey(r"shell\open\command")?;
        cmd.set_value("", &format!("\"{exe_s}\" %1"))?;
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn repair_protocol(_exe: &Path) -> Result<()> {
    Err(Error::Unsupported("protocol repair is Windows-only"))
}

// ------------------------------------------------------------------ singleton mutex

/// Every running Roblox client (0.749) polls `ROBLOX_singletonMutex` every
/// 250 ms. If it can take the mutex and a new client has signalled, it closes
/// itself, so a new launch replaces the old one. Keeping the mutex owned stops
/// that. Ownership is per thread, so a dedicated thread takes it (waiting if
/// another program, such as the old Roblox Account Manager, holds it) and
/// keeps it until this value is dropped.
pub const SINGLETON_MUTEX: &str = "ROBLOX_singletonMutex";

pub struct MutexHold {
    owned: std::sync::Arc<std::sync::atomic::AtomicBool>,
    #[cfg(windows)]
    stop: isize,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl MutexHold {
    pub fn is_owned(&self) -> bool {
        self.owned.load(std::sync::atomic::Ordering::SeqCst)
    }
}

pub fn hold_singleton_mutex() -> Result<MutexHold> {
    hold_named_mutex(SINGLETON_MUTEX)
}

#[cfg(windows)]
pub fn hold_named_mutex(name: &str) -> Result<MutexHold> {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_ABANDONED, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        CreateEventW, CreateMutexW, ReleaseMutex, WaitForMultipleObjects, WaitForSingleObject, INFINITE,
    };
    let stop = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
    if stop.is_null() {
        return Err(Error::Io(std::io::Error::last_os_error()));
    }
    let stop_h = stop as isize;
    let owned = Arc::new(AtomicBool::new(false));
    let flag = owned.clone();
    let wide_name: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let thread = std::thread::Builder::new().name("singleton-mutex".into()).spawn(move || unsafe {
        let m = CreateMutexW(std::ptr::null(), 0, wide_name.as_ptr());
        if m.is_null() {
            return;
        }
        let handles = [m, stop_h as _];
        let r = WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE);
        if r == WAIT_OBJECT_0 || r == WAIT_ABANDONED {
            flag.store(true, Ordering::SeqCst);
            WaitForSingleObject(stop_h as _, INFINITE);
            ReleaseMutex(m);
            flag.store(false, Ordering::SeqCst);
        }
        CloseHandle(m);
    })?;
    Ok(MutexHold { owned, stop: stop_h, thread: Some(thread) })
}

#[cfg(not(windows))]
pub fn hold_named_mutex(_name: &str) -> Result<MutexHold> {
    Err(Error::Unsupported("the Roblox singleton mutex is Windows-only"))
}

impl Drop for MutexHold {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            windows_sys::Win32::System::Threading::SetEvent(self.stop as _);
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        #[cfg(windows)]
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.stop as _);
        }
    }
}

// ------------------------------------------------------------------ priority & windows

#[cfg(windows)]
pub fn set_below_normal_priority(pid: u32) -> Result<()> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, SetPriorityClass, BELOW_NORMAL_PRIORITY_CLASS, PROCESS_SET_INFORMATION,
    };
    unsafe {
        let h = OpenProcess(PROCESS_SET_INFORMATION, 0, pid);
        if h.is_null() {
            return Err(Error::Io(std::io::Error::last_os_error()));
        }
        let ok = SetPriorityClass(h, BELOW_NORMAL_PRIORITY_CLASS);
        CloseHandle(h);
        if ok == 0 {
            return Err(Error::Io(std::io::Error::last_os_error()));
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn set_below_normal_priority(_pid: u32) -> Result<()> {
    Err(Error::Unsupported("priority control is Windows-only"))
}

/// Ask Windows to take back the memory a process isn't actively using. Pages
/// it touches again come straight back (from RAM if they're still cached), so
/// it only costs a little time; for an idle client most pages stay out.
/// Nothing inside the process is read or changed.
#[cfg(windows)]
pub fn trim_working_set(pid: u32) -> Result<()> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Memory::SetProcessWorkingSetSizeEx;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA};
    unsafe {
        let h = OpenProcess(PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return Err(Error::Io(std::io::Error::last_os_error()));
        }
        // (SIZE_T)-1 for both limits: remove as many pages as possible.
        let ok = SetProcessWorkingSetSizeEx(h, usize::MAX, usize::MAX, 0);
        CloseHandle(h);
        if ok == 0 {
            return Err(Error::Io(std::io::Error::last_os_error()));
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn trim_working_set(_pid: u32) -> Result<()> {
    Err(Error::Unsupported("memory trimming is Windows-only"))
}

/// The process that owns the window the user is using right now.
#[cfg(windows)]
pub fn foreground_pid() -> Option<u32> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    unsafe {
        let h = GetForegroundWindow();
        if h.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, &mut pid);
        (pid != 0).then_some(pid)
    }
}

#[cfg(not(windows))]
pub fn foreground_pid() -> Option<u32> {
    None
}

#[cfg(windows)]
pub fn find_main_window(pid: u32) -> Option<isize> {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible,
    };
    struct Ctx {
        pid: u32,
        found: Option<isize>,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam as *mut Ctx);
        let mut owner = 0u32;
        GetWindowThreadProcessId(hwnd, &mut owner);
        if owner == ctx.pid && IsWindowVisible(hwnd) != 0 && GetWindowTextLengthW(hwnd) > 0 {
            ctx.found = Some(hwnd as isize);
            return 0;
        }
        1
    }
    let mut ctx = Ctx { pid, found: None };
    unsafe {
        EnumWindows(Some(cb), &mut ctx as *mut Ctx as LPARAM);
    }
    ctx.found
}

#[cfg(not(windows))]
pub fn find_main_window(_pid: u32) -> Option<isize> {
    None
}

#[cfg(windows)]
pub fn place_window(hwnd: isize, r: Rect) -> Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsIconic, SetWindowPos, ShowWindow, SWP_NOACTIVATE, SWP_NOZORDER, SW_RESTORE,
    };
    unsafe {
        let h = hwnd as _;
        if IsIconic(h) != 0 {
            ShowWindow(h, SW_RESTORE);
        }
        if SetWindowPos(h, std::ptr::null_mut(), r.x, r.y, r.w, r.h, SWP_NOZORDER | SWP_NOACTIVATE) == 0 {
            return Err(Error::Io(std::io::Error::last_os_error()));
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn place_window(_hwnd: isize, _r: Rect) -> Result<()> {
    Err(Error::Unsupported("window tiling is Windows-only"))
}

/// Work areas (screen minus taskbar) of every monitor, primary first.
#[cfg(windows)]
pub fn monitor_work_areas() -> Vec<Rect> {
    use windows_sys::Win32::Foundation::{BOOL, LPARAM, RECT};
    use windows_sys::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
    const MONITORINFOF_PRIMARY: u32 = 1;
    unsafe extern "system" fn cb(mon: HMONITOR, _hdc: HDC, _r: *mut RECT, lparam: LPARAM) -> BOOL {
        let out = &mut *(lparam as *mut Vec<(bool, Rect)>);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(mon, &mut info) != 0 {
            let w = info.rcWork;
            out.push((
                info.dwFlags & MONITORINFOF_PRIMARY != 0,
                Rect { x: w.left, y: w.top, w: w.right - w.left, h: w.bottom - w.top },
            ));
        }
        1
    }
    let mut v: Vec<(bool, Rect)> = Vec::new();
    unsafe {
        EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(cb), &mut v as *mut _ as LPARAM);
    }
    v.sort_by_key(|(primary, r)| (!primary, r.x, r.y));
    v.into_iter().map(|(_, r)| r).collect()
}

#[cfg(not(windows))]
pub fn monitor_work_areas() -> Vec<Rect> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exe_from_shell_command() {
        assert_eq!(
            exe_from_command(r#""C:\Users\me\AppData\Local\Roblox\Versions\version-abc\RobloxPlayerBeta.exe" %1"#),
            Some(PathBuf::from(r"C:\Users\me\AppData\Local\Roblox\Versions\version-abc\RobloxPlayerBeta.exe"))
        );
        assert_eq!(
            exe_from_command(r"C:\Roblox\RobloxPlayerBeta.exe %1"),
            Some(PathBuf::from(r"C:\Roblox\RobloxPlayerBeta.exe"))
        );
        assert_eq!(exe_from_command("nonsense"), None);
    }

    #[cfg(windows)]
    #[test]
    fn mutex_hold_takes_over_when_the_previous_owner_lets_go() {
        let name = format!("Mastermind-test-mutex-{}", std::process::id());
        let wait = |h: &MutexHold, want: bool| {
            for _ in 0..50 {
                if h.is_owned() == want {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            false
        };
        let first = hold_named_mutex(&name).unwrap();
        assert!(wait(&first, true), "first holder should own the mutex");
        let second = hold_named_mutex(&name).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(150));
        assert!(!second.is_owned(), "only one holder can own it");
        drop(first);
        assert!(wait(&second, true), "second holder takes over when the first releases");
        drop(second);
    }

    #[test]
    fn override_path_wins() {
        let dir = tempfile::tempdir().unwrap();
        let vdir = dir.path().join("version-test");
        std::fs::create_dir_all(&vdir).unwrap();
        std::fs::write(vdir.join(PLAYER_EXE), b"").unwrap();
        let inst = resolve_player(Some(vdir.to_str().unwrap())).unwrap();
        assert_eq!(inst.version, "version-test");
        assert_eq!(inst.source, "Custom path");
    }
}
