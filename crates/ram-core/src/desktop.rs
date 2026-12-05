//! Hidden Win32 desktops for isolating Roblox clients.
//!
//! A desktop made with `CreateDesktopW` lives in the user's window station but
//! is never shown unless switched to, so clients on it can't steal focus or
//! clutter the screen. Clients there keep running and rendering (verified on
//! Roblox 0.749), so pair this with a low graphics preset.
//!
//! [`view`] switches the screen to a hidden desktop and puts a small
//! always-on-top "Back" window there. Esc, Ctrl+Shift+M, the button or a timer
//! all switch back, so the user can never get stranded on a desktop with no
//! taskbar.

use crate::tiling::Rect;
use crate::{Error, Result};
use std::path::Path;
use std::time::Duration;

pub const PREFIX: &str = "Mastermind-";

/// Desktop name for an account group: `Mastermind-<group>` with anything
/// unsafe replaced, or `Mastermind-Ungrouped`.
pub fn name_for_group(group: Option<&str>) -> String {
    let raw = group.map(str::trim).filter(|g| !g.is_empty()).unwrap_or("Ungrouped");
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .take(48)
        .collect();
    format!("{PREFIX}{cleaned}")
}

pub fn is_ours(name: &str) -> bool {
    name.starts_with(PREFIX) && name.len() > PREFIX.len() && !name.contains('\\')
}

#[cfg(windows)]
pub use imp::*;

#[cfg(not(windows))]
pub use stub::*;

#[cfg(windows)]
mod imp {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::sync::Once;
    use windows_sys::Win32::Foundation::{GetLastError, BOOL, GENERIC_ALL, HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{GetStockObject, COLOR_WINDOW, DEFAULT_GUI_FONT};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::StationsAndDesktops::{
        CloseDesktop, CreateDesktopW, EnumDesktopWindows, OpenDesktopW, SetThreadDesktop, SwitchDesktop,
    };
    use windows_sys::Win32::System::Threading::{CreateProcessW, PROCESS_INFORMATION, STARTUPINFOW};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, VK_ESCAPE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn last_error(what: &str) -> Error {
        Error::Io(std::io::Error::other(format!("{what} failed: {}", std::io::Error::last_os_error())))
    }

    pub struct HiddenDesktop {
        name: String,
        handle: isize,
    }

    // A desktop handle is a process-wide kernel handle; sharing it across threads is fine.
    unsafe impl Send for HiddenDesktop {}
    unsafe impl Sync for HiddenDesktop {}

    impl HiddenDesktop {
        /// Create the desktop, or open it if it already exists (for example
        /// from an earlier service run whose clients are still on it).
        pub fn open_or_create(name: &str) -> Result<Self> {
            if !is_ours(name) {
                return Err(Error::invalid(format!("'{name}' isn't a Mastermind desktop name")));
            }
            let w = wide(name);
            let h = unsafe { CreateDesktopW(w.as_ptr(), std::ptr::null(), std::ptr::null(), 0, GENERIC_ALL, std::ptr::null()) };
            if h.is_null() {
                return Err(last_error("CreateDesktop"));
            }
            Ok(Self { name: name.to_string(), handle: h as isize })
        }

        pub fn name(&self) -> &str {
            &self.name
        }

        /// Start `exe arg` on this desktop.
        pub fn spawn(&self, exe: &Path, arg: &str, cwd: &Path) -> Result<u32> {
            if arg.contains('"') {
                return Err(Error::invalid("launch argument contains a quote"));
            }
            let exe_w = wide(&exe.display().to_string());
            let mut cmd = wide(&format!("\"{}\" {arg}", exe.display()));
            let cwd_w = wide(&cwd.display().to_string());
            let mut desk = wide(&format!("WinSta0\\{}", self.name));
            unsafe {
                let mut si: STARTUPINFOW = std::mem::zeroed();
                si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
                si.lpDesktop = desk.as_mut_ptr();
                let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
                let ok = CreateProcessW(
                    exe_w.as_ptr(),
                    cmd.as_mut_ptr(),
                    std::ptr::null(),
                    std::ptr::null(),
                    0,
                    0,
                    std::ptr::null(),
                    cwd_w.as_ptr(),
                    &si,
                    &mut pi,
                );
                if ok == 0 {
                    return Err(last_error("CreateProcess"));
                }
                windows_sys::Win32::Foundation::CloseHandle(pi.hThread);
                windows_sys::Win32::Foundation::CloseHandle(pi.hProcess);
                Ok(pi.dwProcessId)
            }
        }

        /// Visible, titled top-level windows on this desktop owned by `pid`.
        pub fn windows_of(&self, pid: u32) -> Vec<isize> {
            struct Ctx {
                pid: u32,
                found: Vec<isize>,
            }
            unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
                let ctx = &mut *(lparam as *mut Ctx);
                let mut owner = 0u32;
                GetWindowThreadProcessId(hwnd, &mut owner);
                if owner == ctx.pid && IsWindowVisible(hwnd) != 0 && GetWindowTextLengthW(hwnd) > 0 {
                    ctx.found.push(hwnd as isize);
                }
                1
            }
            let mut ctx = Ctx { pid, found: Vec::new() };
            unsafe {
                EnumDesktopWindows(self.handle as _, Some(cb), &mut ctx as *mut Ctx as LPARAM);
            }
            ctx.found
        }

        /// Run `f` on a short-lived thread attached to this desktop (needed for
        /// window calls that must come from the same desktop).
        pub fn run_on<T: Send + 'static>(&self, f: impl FnOnce() -> T + Send + 'static) -> Result<T> {
            let h = self.handle;
            std::thread::spawn(move || {
                if unsafe { SetThreadDesktop(h as _) } == 0 {
                    return Err(last_error("SetThreadDesktop"));
                }
                Ok(f())
            })
            .join()
            .map_err(|_| Error::invalid("desktop worker thread panicked"))?
        }

        /// Arrange the given windows on this desktop.
        pub fn place_windows(&self, placements: Vec<(isize, Rect)>) -> Result<usize> {
            self.run_on(move || placements.into_iter().filter(|(h, r)| crate::process::place_window(*h, *r).is_ok()).count())
        }
    }

    impl Drop for HiddenDesktop {
        fn drop(&mut self) {
            unsafe {
                CloseDesktop(self.handle as _);
            }
        }
    }

    /// Name of the desktop currently on screen ("Default" normally).
    pub fn input_desktop_name() -> Option<String> {
        use windows_sys::Win32::System::StationsAndDesktops::{GetUserObjectInformationW, OpenInputDesktop, UOI_NAME};
        unsafe {
            let h = OpenInputDesktop(0, 0, 0x0001);
            if h.is_null() {
                return None;
            }
            let mut buf = [0u16; 256];
            let mut needed = 0u32;
            let ok = GetUserObjectInformationW(h as _, UOI_NAME, buf.as_mut_ptr() as _, (buf.len() * 2) as u32, &mut needed);
            CloseDesktop(h);
            if ok == 0 {
                return None;
            }
            let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
            Some(String::from_utf16_lossy(&buf[..len]))
        }
    }

    pub fn switch_to_default() -> Result<()> {
        let name = wide("Default");
        unsafe {
            let h = OpenDesktopW(name.as_ptr(), 0, 0, 0x0100);
            if h.is_null() {
                return Err(last_error("OpenDesktop(Default)"));
            }
            let ok = SwitchDesktop(h);
            CloseDesktop(h);
            if ok == 0 {
                return Err(last_error("SwitchDesktop(Default)"));
            }
        }
        Ok(())
    }

    static VIEWING: AtomicBool = AtomicBool::new(false);
    static VIEW_HWND: AtomicIsize = AtomicIsize::new(0);
    const BACK_ID: usize = 1;
    const HOTKEY_ID: i32 = 0x4d4d;
    const TIMER_ID: usize = 7;

    pub fn is_viewing() -> bool {
        VIEWING.load(Ordering::SeqCst)
    }

    /// Ask an open view to switch back now.
    pub fn end_view() {
        let h = VIEW_HWND.load(Ordering::SeqCst);
        if h != 0 {
            unsafe {
                PostMessageW(h as HWND, WM_CLOSE, 0, 0);
            }
        }
    }

    unsafe extern "system" fn back_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_COMMAND if (wparam & 0xffff) == BACK_ID => {
                PostQuitMessage(0);
                0
            }
            WM_TIMER | WM_HOTKEY | WM_CLOSE => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    /// Switch the screen to `desktop` until the user returns or `auto_return`
    /// passes. Returns once the switch happened (or failed); the view itself
    /// runs on its own thread.
    pub fn view(desktop: &HiddenDesktop, label: &str, auto_return: Duration) -> Result<()> {
        if VIEWING.swap(true, Ordering::SeqCst) {
            return Err(Error::invalid("already viewing a hidden desktop"));
        }
        let h = desktop.handle;
        let text = format!(
            "Viewing hidden desktop \"{label}\".\r\nPress Esc or Ctrl+Shift+M, or click Back. Returns on its own after {} min.",
            (auto_return.as_secs() + 59) / 60
        );
        let ms = auto_return.as_millis().clamp(10_000, 3_600_000) as u32;
        let (tx, rx) = std::sync::mpsc::channel::<Result<()>>();
        std::thread::spawn(move || unsafe {
            let fail = |e: Error| {
                VIEWING.store(false, Ordering::SeqCst);
                let _ = tx.send(Err(e));
            };
            if SetThreadDesktop(h as _) == 0 {
                return fail(last_error("SetThreadDesktop"));
            }
            static REGISTER: Once = Once::new();
            let class = wide("MastermindBackWindow");
            let hinst = GetModuleHandleW(std::ptr::null());
            REGISTER.call_once(|| {
                let wc = WNDCLASSW {
                    style: 0,
                    lpfnWndProc: Some(back_proc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: hinst,
                    hIcon: std::ptr::null_mut(),
                    hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                    hbrBackground: (COLOR_WINDOW + 1) as usize as _,
                    lpszMenuName: std::ptr::null(),
                    lpszClassName: class.as_ptr(),
                };
                RegisterClassW(&wc);
            });
            let title = wide("Mastermind");
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class.as_ptr(),
                title.as_ptr(),
                WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
                24,
                24,
                430,
                140,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinst,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return fail(last_error("CreateWindowEx"));
            }
            let font = GetStockObject(DEFAULT_GUI_FONT);
            let static_cls = wide("STATIC");
            let text_w = wide(&text);
            let label_hwnd = CreateWindowExW(
                0,
                static_cls.as_ptr(),
                text_w.as_ptr(),
                WS_CHILD | WS_VISIBLE,
                14,
                12,
                400,
                44,
                hwnd,
                std::ptr::null_mut(),
                hinst,
                std::ptr::null(),
            );
            let button_cls = wide("BUTTON");
            let button_text = wide("Back to my desktop");
            let button = CreateWindowExW(
                0,
                button_cls.as_ptr(),
                button_text.as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | (BS_DEFPUSHBUTTON as u32),
                14,
                62,
                180,
                32,
                hwnd,
                BACK_ID as _,
                hinst,
                std::ptr::null(),
            );
            for c in [label_hwnd, button] {
                SendMessageW(c, WM_SETFONT, font as usize, 1);
            }
            RegisterHotKey(hwnd, HOTKEY_ID, MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, 'M' as u32);
            SetTimer(hwnd, TIMER_ID, ms, None);
            VIEW_HWND.store(hwnd as isize, Ordering::SeqCst);

            if SwitchDesktop(h as _) == 0 {
                let err = last_error("SwitchDesktop");
                VIEW_HWND.store(0, Ordering::SeqCst);
                DestroyWindow(hwnd);
                return fail(err);
            }
            SetForegroundWindow(hwnd);
            windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(button);
            let _ = tx.send(Ok(()));

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                if msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE as usize {
                    break;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            // Always try to give the screen back, even if the loop ended oddly.
            let _ = switch_to_default();
            UnregisterHotKey(hwnd, HOTKEY_ID);
            VIEW_HWND.store(0, Ordering::SeqCst);
            DestroyWindow(hwnd);
            VIEWING.store(false, Ordering::SeqCst);
        });
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(r) => r,
            Err(_) => Err(Error::invalid(format!("switching desktops timed out (error {})", unsafe { GetLastError() }))),
        }
    }
}

#[cfg(not(windows))]
mod stub {
    use super::*;

    pub struct HiddenDesktop;

    impl HiddenDesktop {
        pub fn open_or_create(_name: &str) -> Result<Self> {
            Err(Error::Unsupported("hidden desktops are Windows-only"))
        }
        pub fn name(&self) -> &str {
            ""
        }
        pub fn spawn(&self, _exe: &Path, _arg: &str, _cwd: &Path) -> Result<u32> {
            Err(Error::Unsupported("hidden desktops are Windows-only"))
        }
        pub fn windows_of(&self, _pid: u32) -> Vec<isize> {
            Vec::new()
        }
        pub fn place_windows(&self, _p: Vec<(isize, Rect)>) -> Result<usize> {
            Ok(0)
        }
    }
    pub fn switch_to_default() -> Result<()> {
        Ok(())
    }
    pub fn input_desktop_name() -> Option<String> {
        None
    }
    pub fn is_viewing() -> bool {
        false
    }
    pub fn end_view() {}
    pub fn view(_d: &HiddenDesktop, _label: &str, _auto: Duration) -> Result<()> {
        Err(Error::Unsupported("hidden desktops are Windows-only"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_names_are_sanitised() {
        assert_eq!(name_for_group(Some("Grinders")), "Mastermind-Grinders");
        assert_eq!(name_for_group(Some("Night shift \\ 2")), "Mastermind-Night-shift---2");
        assert_eq!(name_for_group(None), "Mastermind-Ungrouped");
        assert_eq!(name_for_group(Some("  ")), "Mastermind-Ungrouped");
        assert!(is_ours("Mastermind-Grinders"));
        assert!(!is_ours("Default"));
        assert!(!is_ours("Mastermind-"));
    }

    #[cfg(windows)]
    #[test]
    fn spawns_a_process_on_a_hidden_desktop() {
        let d = HiddenDesktop::open_or_create("Mastermind-UnitTest").unwrap();
        let sys32 = std::path::PathBuf::from(std::env::var("SystemRoot").unwrap()).join("System32");
        let pid = d.spawn(&sys32.join("cmd.exe"), "/c exit 0", &sys32).unwrap();
        assert!(pid > 0);
        // No windows of ours should exist there.
        assert!(d.windows_of(std::process::id()).is_empty());
    }
}
