//! Small favours from the operating system. Where one is missing (outside
//! Windows, mostly) nothing happens and downloads still work.

pub mod bridge;
pub mod card;
#[cfg(windows)]
pub mod install;
pub mod keep;
pub mod tray;

use chrono::Timelike;
use std::path::{Path, PathBuf};

/// Hours of the day in which the queue may run, like (22, 7): from 22:00 to
/// 07:00. Equal numbers would mean the whole day.
pub type Hours = (u8, u8);

pub fn open_at(h: Hours, hour: u8) -> bool {
    let (from, to) = h;
    if from <= to {
        from == to || (from..to).contains(&hour)
    } else {
        hour >= from || hour < to
    }
}

pub fn hour() -> u8 {
    chrono::Local::now().hour() as u8
}

/// The next moment the clock on the wall shows this minute of the day.
pub fn next_time(minute: u16) -> u64 {
    let now = chrono::Local::now();
    let m = minute as u32 % 1440;
    let on = |d: chrono::NaiveDate| {
        let t = d.and_hms_opt(m / 60, m % 60, 0)?;
        t.and_local_timezone(chrono::Local).earliest()
    };
    let today = on(now.date_naive()).filter(|t| *t > now);
    let next = today.or_else(|| on(now.date_naive().succ_opt()?));
    next.unwrap_or(now).timestamp().max(0) as u64
}

/// "02:00", and whether that is still today.
pub fn clock(at: u64) -> (String, bool) {
    use chrono::TimeZone;
    let t = chrono::Local.timestamp_opt(at as i64, 0).single();
    let t = t.unwrap_or_else(chrono::Local::now);
    let today = t.date_naive() == chrono::Local::now().date_naive();
    (format!("{:02}:{:02}", t.hour(), t.minute()), today)
}

/// What to do when the last download is finished.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum After {
    #[default]
    Nothing,
    Sleep,
    ShutDown,
}

impl After {
    /// Nothing is forced: programs with unsaved work can still say no.
    pub fn act(self) {
        if cfg!(test) {
            return;
        }
        let run = |p: &str, a: &[&str]| {
            let mut c = std::process::Command::new(p);
            c.args(a);
            #[cfg(windows)]
            std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // no console
            let _ = c.spawn();
        };
        match self {
            After::Nothing => {}
            #[cfg(windows)]
            After::Sleep => {
                // SAFETY: a plain call. It returns after waking up, so it gets
                // a thread of its own.
                std::thread::spawn(|| unsafe {
                    windows_sys::Win32::System::Power::SetSuspendState(false, false, false)
                });
            }
            #[cfg(windows)]
            After::ShutDown => run("shutdown.exe", &["/s", "/t", "0"]),
            #[cfg(target_os = "macos")]
            After::Sleep => run("pmset", &["sleepnow"]),
            #[cfg(target_os = "macos")]
            After::ShutDown => run(
                "osascript",
                &["-e", "tell app \"System Events\" to shut down"],
            ),
            #[cfg(not(any(windows, target_os = "macos")))]
            After::Sleep => run("systemctl", &["suspend"]),
            #[cfg(not(any(windows, target_os = "macos")))]
            After::ShutDown => run("systemctl", &["poweroff"]),
        }
    }
}

/// Keep the computer, but not the screen, awake. Call from the main thread:
/// Windows remembers this per thread.
pub fn keep_awake(on: bool) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Power::{
            ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
        };
        let flags = if on {
            ES_CONTINUOUS | ES_SYSTEM_REQUIRED
        } else {
            ES_CONTINUOUS
        };
        // SAFETY: a plain call with valid flags.
        unsafe { SetThreadExecutionState(flags) };
    }
    #[cfg(not(windows))]
    let _ = on;
}

/// Can files be copied so that a folder or a chat takes them with "paste"?
pub const COPIES_FILES: bool = cfg!(any(windows, target_os = "macos"));
/// Can the system ask with which program to open a file?
pub const ASKS_PROGRAM: bool = cfg!(windows);

/// A path as the system's own functions want it.
#[cfg(windows)]
fn wide(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str().encode_wide().chain([0]).collect()
}

/// Into the recycle bin. Gives whether all of them are gone from their place.
/// Windows asks by itself if something is too big for the bin.
pub fn to_bin(all: &[PathBuf]) -> bool {
    let here: Vec<&PathBuf> = all.iter().filter(|p| p.exists()).collect();
    if here.is_empty() {
        return true;
    }
    if cfg!(test) {
        for p in &here {
            let _ = match p.is_dir() {
                true => std::fs::remove_dir_all(p),
                false => std::fs::remove_file(p),
            };
        }
    } else {
        bin(&here);
    }
    all.iter().all(|p| !p.exists())
}

#[cfg(windows)]
fn bin(all: &[&PathBuf]) {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    };
    use windows::Win32::UI::Shell::{
        FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING,
        FOFX_RECYCLEONDELETE, FileOperation, IFileOperation, IShellItem,
        SHCreateItemFromParsingName,
    };
    let go = || -> windows::core::Result<()> {
        // SAFETY: COM is started on this thread of our own, and the strings live
        // until the end of each call.
        unsafe {
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
            op.SetOperationFlags(
                FOF_ALLOWUNDO
                    | FOFX_RECYCLEONDELETE
                    | FOF_NOCONFIRMATION
                    | FOF_WANTNUKEWARNING
                    | FOF_SILENT
                    | FOF_NOERRORUI,
            )?;
            for p in all {
                let name = wide(p);
                let name = windows::core::PCWSTR(name.as_ptr());
                let item: IShellItem = SHCreateItemFromParsingName(name, None)?;
                op.DeleteItem(&item, None)?;
            }
            op.PerformOperations()
        }
    };
    std::thread::scope(|s| {
        s.spawn(|| {
            // SAFETY: started and ended on the same new thread.
            unsafe {
                if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() {
                    let _ = go();
                    CoUninitialize();
                }
            }
        });
    });
}
#[cfg(target_os = "macos")]
fn bin(all: &[&PathBuf]) {
    for p in all {
        let _ = std::process::Command::new("osascript")
            .args(["-e", "on run a", "-e"])
            .arg("tell application \"Finder\" to delete POSIX file (item 1 of a)")
            .args(["-e", "end run"])
            .arg(p)
            .output();
    }
}
#[cfg(not(any(windows, target_os = "macos")))]
fn bin(all: &[&PathBuf]) {
    let _ = std::process::Command::new("gio")
        .args(["trash", "--"])
        .args(all)
        .output();
}

/// Files for the clipboard, to be pasted into a folder or a message.
#[cfg(windows)]
pub fn copy_files(window: u64, all: &[PathBuf]) -> bool {
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    };
    const FILES: u32 = 15; // CF_HDROP
    // A head of 20 bytes: where the names begin, and at its end "they are UTF-16".
    let mut data = vec![0u8; 20];
    (data[0], data[16]) = (20, 1);
    for p in all {
        data.extend(wide(p).iter().flat_map(|c| c.to_le_bytes()));
    }
    data.extend([0, 0]);
    // Another program may be looking at the clipboard right now.
    // SAFETY: our own window; the memory belongs to Windows once it was taken.
    unsafe {
        let mut tries = 0;
        while OpenClipboard(window as *mut _) == 0 {
            tries += 1;
            if tries > 10 {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        EmptyClipboard();
        let memory = GlobalAlloc(GMEM_MOVEABLE, data.len());
        let to = GlobalLock(memory) as *mut u8;
        let mut fine = false;
        if !to.is_null() {
            std::ptr::copy_nonoverlapping(data.as_ptr(), to, data.len());
            GlobalUnlock(memory);
            fine = !SetClipboardData(FILES, memory).is_null();
        }
        CloseClipboard();
        fine
    }
}
#[cfg(target_os = "macos")]
pub fn copy_files(_: u64, all: &[PathBuf]) -> bool {
    // Finder's own words for it; it takes one file or folder at a time.
    let [one] = all else { return false };
    let done = std::process::Command::new("osascript")
        .args(["-e", "on run a", "-e"])
        .arg("set the clipboard to (POSIX file (item 1 of a))")
        .args(["-e", "end run"])
        .arg(one)
        .status();
    done.is_ok_and(|s| s.success())
}
#[cfg(not(any(windows, target_os = "macos")))]
pub fn copy_files(_: u64, _: &[PathBuf]) -> bool {
    false
}

/// Real pixels for each unit of the system, for this window.
pub fn scale(window: u64) -> f32 {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
        // SAFETY: only a question, and 0 for a window that is gone.
        match unsafe { GetDpiForWindow(window as *mut _) } {
            0 => 1.0,
            dpi => dpi as f32 / 96.0,
        }
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        1.0
    }
}

/// Did the person tell the computer to move less? ("Animation effects" in Windows. Elsewhere
/// there is no common way to ask; the settings of Thrust have a switch for the dots.)
pub fn less_motion() -> bool {
    #[cfg(all(windows, not(test)))]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
        };
        let mut moves = 1i32;
        // SAFETY: Windows writes one number to the address of a live one.
        let ok = unsafe {
            let to = (&raw mut moves).cast();
            SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, to, 0)
        };
        ok != 0 && moves == 0
    }
    #[cfg(not(all(windows, not(test))))]
    false
}

/// The start needs a lot that is never needed again: the shaders are made, all fonts are looked
/// through. Windows gets back what is free, and takes what nobody touches out of the memory.
pub fn tidy_memory() {
    #[cfg(all(windows, not(test)))]
    {
        use windows_sys::Win32::System::Memory::{
            GetProcessHeap, HeapCompact, HeapOptimizeResources, HeapSetInformation,
        };
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
        // SAFETY: plain orders for this program, with a live value of the right size.
        unsafe {
            // HEAP_OPTIMIZE_RESOURCES_INFORMATION: version 1, no flags.
            let how = [1u32, 0];
            let (at, long) = ((&raw const how).cast(), size_of_val(&how));
            HeapSetInformation(std::ptr::null_mut(), HeapOptimizeResources, at, long);
            HeapCompact(GetProcessHeap(), 0);
            SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        }
    }
}

/// Is this place on a screen that is there now? In units of the page.
pub fn on_screen(x: f32, y: f32) -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromPoint};
        // Larger units than pixels, so this can only be too careful.
        let at = POINT {
            x: x as i32,
            y: y as i32,
        };
        // SAFETY: only a question.
        !unsafe { MonitorFromPoint(at, MONITOR_DEFAULTTONULL) }.is_null()
    }
    #[cfg(not(windows))]
    {
        x >= 0.0 && y >= 0.0
    }
}

/// A page in the person's browser. Tests open none.
pub fn browse(url: &str) -> bool {
    cfg!(test) || open::that_detached(url).is_ok()
}

/// Windows' own question "How do you want to open this file?"
pub fn open_with(p: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // It takes the rest of the line as the path, without quotes.
        std::process::Command::new("rundll32.exe")
            .raw_arg(format!("shell32.dll,OpenAs_RunDLL {}", p.display()))
            .spawn()
            .is_ok()
    }
    #[cfg(not(windows))]
    {
        let _ = p;
        false
    }
}

/// The progress bar inside the taskbar button.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bar {
    Off,
    /// Running, but nobody knows how long.
    Busy,
    /// In thousandths.
    Share(u16),
    /// Waiting for the internet: yellow.
    Waiting(u16),
}

#[cfg(windows)]
pub fn taskbar(window: u64, bar: Bar) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Shell::{
        ITaskbarList3, TBPF_INDETERMINATE, TBPF_NOPROGRESS, TBPF_NORMAL, TBPF_PAUSED, TaskbarList,
    };
    thread_local! {
        // SAFETY: the window library has started COM on this thread. If not,
        // this is an error value and nothing else.
        static LIST: Option<ITaskbarList3> =
            unsafe { CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER).ok() };
    }
    let window = HWND(window as *mut _);
    let (state, share) = match bar {
        Bar::Off => (TBPF_NOPROGRESS, None),
        Bar::Busy => (TBPF_INDETERMINATE, None),
        Bar::Share(n) => (TBPF_NORMAL, Some(n)),
        Bar::Waiting(n) => (TBPF_PAUSED, Some(n)),
    };
    LIST.with(|l| {
        if let Some(l) = l {
            // SAFETY: our own window, which is still open.
            unsafe {
                let _ = l.SetProgressState(window, state);
                if let Some(n) = share {
                    let _ = l.SetProgressValue(window, n as u64, 1000);
                }
            }
        }
    });
}
#[cfg(not(windows))]
pub fn taskbar(_: u64, _: Bar) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hours_may_cross_midnight() {
        let open = |h| (0..24).filter(|x| open_at(h, *x)).count();
        assert_eq!((open((0, 6)), open((22, 7)), open((5, 5))), (6, 9, 24));
        assert!(open_at((22, 7), 23) && open_at((22, 7), 0) && !open_at((22, 7), 7));
        assert!(open_at((0, 6), 0) && !open_at((0, 6), 6));
        assert!(hour() < 24);
    }

    /// By hand, because it leaves a small file in the real recycle bin:
    /// cargo test -p thrust-gui -- --ignored recycle
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn recycle_bin_for_real() {
        let d = tempfile::tempdir().unwrap();
        let all = ["thrust test ملف.txt", "thrust test, two"].map(|n| d.path().join(n));
        std::fs::write(&all[0], "x").unwrap();
        std::fs::create_dir(&all[1]).unwrap();
        std::fs::write(all[1].join("in it.txt"), "x").unwrap();
        bin(&all.iter().collect::<Vec<_>>());
        assert!(all.iter().all(|p| !p.exists()));
    }

    /// By hand: it gives this program a clipboard of its own, so yours is left alone.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn clipboard_for_real() {
        use std::ffi::c_void;
        use std::ptr::{null, null_mut};
        #[link(name = "user32")]
        unsafe extern "system" {
            fn CreateWindowStationW(n: *const u16, f: u32, a: u32, s: *const c_void)
            -> *mut c_void;
            fn SetProcessWindowStation(h: *mut c_void) -> i32;
            fn OpenClipboard(w: *mut c_void) -> i32;
            fn GetClipboardData(f: u32) -> *mut c_void;
            fn CloseClipboard() -> i32;
        }
        #[link(name = "shell32")]
        unsafe extern "system" {
            fn DragQueryFileW(h: *mut c_void, i: u32, to: *mut u16, n: u32) -> u32;
        }
        let all = ["C:\\a b.txt", "D:\\ملف.mkv"].map(PathBuf::from);
        // SAFETY: plain calls; what they give is only used here.
        unsafe {
            let own = CreateWindowStationW(null(), 0, 0x37F, null());
            assert!(!own.is_null() && SetProcessWindowStation(own) != 0);
            assert!(copy_files(0, &all));
            assert!(OpenClipboard(null_mut()) != 0);
            let h = GetClipboardData(15);
            assert_eq!(DragQueryFileW(h, u32::MAX, null_mut(), 0), 2);
            for (i, p) in all.iter().enumerate() {
                let mut name = [0u16; 300];
                let n = DragQueryFileW(h, i as u32, name.as_mut_ptr(), 300) as usize;
                assert_eq!(String::from_utf16_lossy(&name[..n]), p.to_string_lossy());
            }
            CloseClipboard();
        }
    }
}
