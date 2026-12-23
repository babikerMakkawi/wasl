//! Our icon beside the clock. Windows talks about it to a window that nobody sees, on a
//! thread of its own; what somebody presses there comes back as a message.
//!
//! Only on Windows. Linux has no common place for it, and macOS keeps programs in its dock.

use crate::Msg;
use crate::system::After;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use std::path::PathBuf;
use std::sync::Mutex;

/// Tests decide as if it were there, but show nothing.
pub const HERE: bool = cfg!(any(windows, test));

#[derive(Clone, Debug, PartialEq)]
pub enum Press {
    Open,
    /// The links that were copied.
    Take(Vec<String>),
    PauseAll,
    ResumeAll,
    /// MB per second.
    Limit(Option<u64>),
    After(After),
    Folder,
    File(PathBuf),
    Quit,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    Do(Press, String),
    /// One of several, with a tick if it is the one.
    Tick(Press, String, bool),
    /// Here belongs what the clipboard has when the menu opens. Words for one link, and for
    /// several with their number at `{n}`.
    Copied(&'static str, &'static str),
    More(String, Vec<Entry>),
    Line,
}

/// What the icon says, and what its menu offers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub tip: String,
    pub menu: Vec<Entry>,
    pub rtl: bool,
}

/// The menu as it is shown. Links are never written out: they may hold a key.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn filled(menu: &[Entry], clipboard: &str) -> Vec<Entry> {
    let links = crate::list::only_links(clipboard);
    let one = |e: &Entry| match e {
        Entry::Copied(one, many) => match links.len() {
            0 => None,
            1 => Some(Entry::Do(Press::Take(links.clone()), one.to_string())),
            n => {
                let words = many.replace("{n}", &n.to_string());
                Some(Entry::Do(Press::Take(links.clone()), words))
            }
        },
        e => Some(e.clone()),
    };
    menu.iter().filter_map(one).collect()
}

/// Names as Windows menus want them: "&" would underline the next letter, and in an Arabic
/// menu a Latin name would lose its order without the marks around it.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn label(s: &str, rtl: bool) -> String {
    let s = s.replace('&', "&&").replace('\t', " ");
    let first = s.chars().find(|c| c.is_alphabetic());
    match first {
        Some(c) if rtl && c.is_ascii() => format!("\u{202a}{s}\u{202c}"),
        _ => s,
    }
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
    use super::{Entry, OUT, Press, State, filled, label};
    use crate::Msg;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::SeqCst};
    use std::sync::{Mutex, Once, OnceLock};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, OpenClipboard,
    };
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows_sys::Win32::UI::Shell::{
        NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETFOCUS,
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
    static DARK: OnceLock<Option<unsafe extern "system" fn()>> = OnceLock::new();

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
        if window != 0 {
            // Its own thread does it, so that nothing can put the icon back meanwhile.
            // SAFETY: only a message to our own window, and we wait half a second at most.
            unsafe {
                let mut answer = 0;
                let how = SMTO_ABORTIFHUNG;
                SendMessageTimeoutW(window as HWND, CHANGED, 0, 0, how, 500, &mut answer);
            }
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

    /// Menus are dark where the programs of Windows are. There is no written down way for it;
    /// this one is what browsers and editors use since 2018. Without it they stay light.
    fn dark_menus() -> Option<unsafe extern "system" fn()> {
        const ALLOW: i32 = 1;
        // SAFETY: a library of Windows itself, and both functions as everybody calls them.
        unsafe {
            let from = LOAD_LIBRARY_SEARCH_SYSTEM32;
            let theme = LoadLibraryExW(wide("uxtheme.dll").as_ptr(), null_mut(), from);
            if theme.is_null() {
                return None;
            }
            let mode = GetProcAddress(theme, 135 as _)?;
            let again = GetProcAddress(theme, 136 as _)?;
            let mode: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(mode);
            mode(ALLOW);
            Some(std::mem::transmute::<_, unsafe extern "system" fn()>(again))
        }
    }

    /// SAFETY: on the thread of the window.
    pub(super) unsafe fn clipboard(window: HWND) -> String {
        const TEXT: u32 = 13; // CF_UNICODETEXT
        unsafe {
            if OpenClipboard(window) == 0 {
                return String::new(); // somebody else has it right now
            }
            let mut out = String::new();
            let data = GetClipboardData(TEXT);
            let at = if data.is_null() {
                null()
            } else {
                GlobalLock(data) as *const u16
            };
            if !at.is_null() {
                let all = std::slice::from_raw_parts(at, (GlobalSize(data) / 2).min(1 << 20));
                let end = all.iter().position(|c| *c == 0).unwrap_or(all.len());
                out = String::from_utf16_lossy(&all[..end]);
                GlobalUnlock(data);
            }
            CloseClipboard();
            out
        }
    }

    /// Presses are found again by their number, which begins at 1.
    /// SAFETY: a live menu. The menus inside belong to it from then on.
    unsafe fn fill(menu: HMENU, all: &[Entry], rtl: bool, presses: &mut Vec<Press>) {
        for e in all {
            let (how, id, words) = match e {
                Entry::Line => (MF_SEPARATOR, 0, String::new()),
                Entry::Copied(..) => continue,
                Entry::Do(p, words) | Entry::Tick(p, words, _) => {
                    presses.push(p.clone());
                    let on = matches!(e, Entry::Tick(_, _, true));
                    let how = if on { MF_CHECKED } else { MF_STRING };
                    (how, presses.len(), label(words, rtl))
                }
                Entry::More(words, inside) => unsafe {
                    let sub = CreatePopupMenu();
                    fill(sub, inside, rtl, presses);
                    (MF_POPUP, sub as usize, label(words, rtl))
                },
            };
            unsafe { AppendMenuW(menu, how, id, wide(&words).as_ptr()) };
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
            let mut presses = vec![];
            let all = filled(&now.menu, &clipboard(window));
            fill(menu, &all, now.rtl, &mut presses);
            SetMenuDefaultItem(menu, 1, 0);
            if let Some(again) = *DARK.get_or_init(dark_menus) {
                again(); // the person may have changed it since the last time
            }
            // Without these two the menu would stay when somebody clicks beside it.
            SetForegroundWindow(window);
            let mut how = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
            if now.rtl {
                how |= TPM_LAYOUTRTL | TPM_RIGHTALIGN;
            }
            let n = TrackPopupMenuEx(menu, how, x, y, window, null());
            PostMessageW(window, WM_NULL, 0, 0);
            DestroyMenu(menu);
            if n == 0 {
                // Whoever came with the keyboard goes on from the icon.
                Shell_NotifyIconW(NIM_SETFOCUS, &about(window));
            }
            presses.into_iter().nth((n as usize).checked_sub(1)?)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copied_links_are_offered_but_never_shown() {
        let menu = [Entry::Line, Entry::Copied("one", "all {n}")];
        assert_eq!(filled(&menu, "just words"), [Entry::Line]);
        assert_eq!(filled(&menu, "see https://a.example/x.zip"), [Entry::Line]);
        let one = "https://a.example/x.zip?key=secret".to_string();
        let got = filled(&menu, &format!(" {one}\r\n"));
        assert_eq!(
            got[1],
            Entry::Do(Press::Take(vec![one.clone()]), "one".into())
        );
        let got = filled(&menu, &format!("{one}\nhttps://a.example/y.zip"));
        let Entry::Do(Press::Take(links), words) = &got[1] else {
            panic!("{got:?}")
        };
        assert!(links.len() == 2 && words == "all 2");
    }

    #[test]
    fn names_stay_what_they_are() {
        assert_eq!(
            label("Tom & Jerry.mkv", true),
            "\u{202a}Tom && Jerry.mkv\u{202c}"
        );
        assert_eq!(label("Tom & Jerry", false), "Tom && Jerry");
        assert_eq!(label("001 - a\tb", true), "\u{202a}001 - a b\u{202c}");
        assert_eq!(label("ملف & آخر.mkv", true), "ملف && آخر.mkv");
    }
    /// By hand: it gives this program a clipboard of its own, so yours is left alone.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn text_from_the_clipboard_for_real() {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::System::DataExchange::{
            CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
        };
        use windows_sys::Win32::System::Memory::{
            GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
        };
        #[link(name = "user32")]
        unsafe extern "system" {
            fn CreateWindowStationW(n: *const u16, f: u32, a: u32, s: *const u8) -> *mut u8;
            fn SetProcessWindowStation(h: *mut u8) -> i32;
        }
        let words: Vec<u16> = "https://a.example/ملف.zip\0rubbish"
            .encode_utf16()
            .collect();
        // SAFETY: plain calls, and the memory belongs to Windows once it was taken.
        unsafe {
            let own = CreateWindowStationW(null(), 0, 0x37F, null());
            assert!(!own.is_null() && SetProcessWindowStation(own) != 0);
            assert_eq!(icon::clipboard(null_mut()), "");
            assert!(OpenClipboard(null_mut()) != 0);
            EmptyClipboard();
            let m = GlobalAlloc(GMEM_MOVEABLE, words.len() * 2);
            std::ptr::copy_nonoverlapping(words.as_ptr(), GlobalLock(m) as *mut u16, words.len());
            GlobalUnlock(m);
            assert!(!SetClipboardData(13, m).is_null());
            CloseClipboard();
            assert_eq!(icon::clipboard(null_mut()), "https://a.example/ملف.zip");
        }
    }
}
