//! Our icon beside the clock. Windows talks about it to a window that nobody sees, on a
//! thread of its own; what somebody presses there comes back as a message.
//!
//! Only on Windows. Linux has no common place for it, and macOS keeps programs in its dock.

use crate::Msg;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use std::sync::Mutex;

/// Tests decide as if it were there, but show nothing.
pub const HERE: bool = cfg!(any(windows, test));

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    Open,
    PauseAll,
    ResumeAll,
    Quit,
}

/// What the icon says, and what its menu offers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub tip: String,
    pub menu: Vec<(Press, &'static str)>,
    pub rtl: bool,
}

static OUT: Mutex<Option<UnboundedSender<Msg>>> = Mutex::new(None);

pub fn presses() -> impl futures::Stream<Item = Msg> {
    let (out, all) = unbounded();
    *OUT.lock().unwrap() = Some(out);
    all
}

/// None: no icon.
pub fn show(now: Option<State>) {
    #[cfg(all(windows, not(test)))]
    icon::show(now);
    #[cfg(not(all(windows, not(test))))]
    let _ = now;
}

/// At the very end. Without it Windows shows a dead icon until the mouse comes by.
pub fn gone() {
    #[cfg(all(windows, not(test)))]
    icon::gone();
}

#[cfg(windows)]
#[cfg_attr(test, allow(dead_code))]
mod icon {
    use super::{OUT, Press, State};
    use crate::Msg;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::SeqCst};
    use std::sync::{Mutex, Once};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
        NIM_SETVERSION, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const CHANGED: u32 = WM_APP + 1;
    const ABOUT_ICON: u32 = WM_APP + 2;
    /// A click, and Enter or the space bar on the icon.
    const CHOSEN: [u32; 2] = [WM_USER, WM_USER + 1];

    static NOW: Mutex<Option<State>> = Mutex::new(None);
    static WINDOW: AtomicIsize = AtomicIsize::new(0);
    static THERE: AtomicBool = AtomicBool::new(false);
    /// Windows says this when its taskbar has started again, without our icon.
    static NEW_TASKBAR: AtomicU32 = AtomicU32::new(0);

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    pub fn show(now: Option<State>) {
        static THREAD: Once = Once::new();
        let wanted = now.is_some();
        *NOW.lock().unwrap() = now;
        if wanted {
            THREAD.call_once(|| {
                let _ = std::thread::Builder::new().name("tray".into()).spawn(live);
            });
        }
        let window = WINDOW.load(SeqCst);
        if window != 0 {
            // SAFETY: only a message to our own window.
            unsafe { PostMessageW(window as HWND, CHANGED, 0, 0) };
        }
    }

    pub fn gone() {
        *NOW.lock().unwrap() = None;
        let window = WINDOW.load(SeqCst);
        if window != 0 && THERE.swap(false, SeqCst) {
            // SAFETY: live data, and any thread may say this.
            unsafe { Shell_NotifyIconW(NIM_DELETE, &about(window as HWND)) };
        }
    }

    fn about(window: HWND) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window,
            uID: 1,
            ..Default::default()
        }
    }

    fn live() {
        // SAFETY: a window of our own on this thread, and texts that live long enough.
        unsafe {
            NEW_TASKBAR.store(
                RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
                SeqCst,
            );
            let name = wide("ThrustTray");
            let us = GetModuleHandleW(null());
            let class = WNDCLASSW {
                lpfnWndProc: Some(hear),
                hInstance: us,
                lpszClassName: name.as_ptr(),
                ..Default::default()
            };
            RegisterClassW(&class);
            // Not a "message-only" window: those do not hear about a new taskbar.
            let window = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                name.as_ptr(),
                name.as_ptr(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                us,
                null(),
            );
            if window.is_null() {
                return;
            }
            WINDOW.store(window as isize, SeqCst);
            refresh(window);
            let mut m = MSG::default();
            while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
                DispatchMessageW(&m);
            }
        }
    }

    /// SAFETY: on the thread of the window.
    unsafe fn refresh(window: HWND) {
        let now = NOW.lock().unwrap().clone();
        let mut n = about(window);
        let Some(now) = now else {
            if THERE.swap(false, SeqCst) {
                unsafe { Shell_NotifyIconW(NIM_DELETE, &n) };
            }
            return;
        };
        n.uFlags = NIF_TIP | NIF_SHOWTIP | NIF_MESSAGE;
        n.uCallbackMessage = ABOUT_ICON;
        let room = n.szTip.len() - 1; // Windows wants a zero at the end
        for (to, c) in n.szTip.iter_mut().zip(now.tip.encode_utf16().take(room)) {
            *to = c;
        }
        unsafe {
            if THERE.load(SeqCst) {
                Shell_NotifyIconW(NIM_MODIFY, &n);
                return;
            }
            let size = GetSystemMetrics(SM_CXSMICON);
            let us = GetModuleHandleW(null());
            // The one from `app.rc`, shared, so it is never freed.
            n.hIcon = LoadImageW(us, 1 as _, IMAGE_ICON, size, size, LR_SHARED) as HICON;
            n.uFlags |= NIF_ICON;
            if Shell_NotifyIconW(NIM_ADD, &n) != 0 {
                THERE.store(true, SeqCst);
                n.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                Shell_NotifyIconW(NIM_SETVERSION, &n);
            }
        }
    }

    unsafe extern "system" fn hear(window: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        let say = |p| {
            if let Some(out) = &*OUT.lock().unwrap() {
                let _ = out.unbounded_send(Msg::Tray(p));
            }
        };
        match m {
            CHANGED => unsafe { refresh(window) },
            ABOUT_ICON => {
                let what = l as u32 & 0xFFFF;
                if CHOSEN.contains(&what) {
                    say(Press::Open);
                } else if what == WM_CONTEXTMENU {
                    let (x, y) = (w as i16 as i32, (w >> 16) as i16 as i32);
                    if let Some(p) = unsafe { menu(window, x, y) } {
                        say(p);
                    }
                }
            }
            _ if m != 0 && m == NEW_TASKBAR.load(SeqCst) => {
                THERE.store(false, SeqCst);
                unsafe { refresh(window) };
            }
            _ => return unsafe { DefWindowProcW(window, m, w, l) },
        }
        0
    }

    /// SAFETY: on the thread of the window.
    unsafe fn menu(window: HWND, x: i32, y: i32) -> Option<Press> {
        let now = NOW.lock().unwrap().clone()?;
        unsafe {
            let menu = CreatePopupMenu();
            for (i, (p, words)) in now.menu.iter().enumerate() {
                if *p == Press::Quit {
                    AppendMenuW(menu, MF_SEPARATOR, 0, null());
                }
                AppendMenuW(menu, MF_STRING, i + 1, wide(words).as_ptr());
            }
            SetMenuDefaultItem(menu, 1, 0);
            // Without these two the menu would stay when somebody clicks beside it.
            SetForegroundWindow(window);
            let mut how = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
            if now.rtl {
                how |= TPM_LAYOUTRTL | TPM_RIGHTALIGN;
            }
            let n = TrackPopupMenuEx(menu, how, x, y, window, null());
            PostMessageW(window, WM_NULL, 0, 0);
            DestroyMenu(menu);
            Some(now.menu.get((n as usize).checked_sub(1)?)?.0)
        }
    }
}
