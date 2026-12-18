//! Small favours from the operating system. Where one is missing (outside
//! Windows, mostly) nothing happens and downloads still work.

use chrono::Timelike;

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
}
