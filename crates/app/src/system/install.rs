//! Thrust installs itself. The setup file is this same program under a name with
//! "setup" in it: it copies itself to the programs of this one person, without
//! administrator rights, adds itself to the Start menu and to the list of apps in
//! the settings of Windows, and starts. A newer one does the same again.
//!
//! Any other copy just runs from where it lies, and installs nothing.

use crate::i18n::{self, Lang, Says};
use crate::system::bridge::{self, Answer, Ask};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A start that only asks the open window to close, for an update.
const LEAVE: &str = "--leave";
const UNINSTALL: &str = "--uninstall";
/// No questions: what is remembered stays.
const NO_QUESTIONS: &str = "--silent";
const PATIENCE: Duration = Duration::from_secs(12);

/// Where things go.
pub struct Place {
    dir: PathBuf,
    menu: PathBuf,
    /// In the registry, below the person's own part of it.
    key: String,
    /// There Windows looks for what it offers under "Open with".
    with: String,
}

impl Place {
    /// THRUST_PLACE puts everything into one folder, for tests.
    fn real() -> io::Result<Place> {
        if let Some(d) = std::env::var_os("THRUST_PLACE") {
            return Ok(Place::inside(Path::new(&d)));
        }
        let none = || io::Error::from(io::ErrorKind::NotFound);
        Ok(Place {
            dir: dirs::data_local_dir()
                .ok_or_else(none)?
                .join(r"Programs\Thrust"),
            menu: dirs::config_dir()
                .ok_or_else(none)?
                .join(r"Microsoft\Windows\Start Menu\Programs"),
            key: r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Thrust".into(),
            with: r"Software\Classes\Applications\Thrust.exe".into(),
        })
    }
    fn inside(d: &Path) -> Place {
        let name = d.file_name().unwrap_or_default().to_string_lossy();
        Place {
            dir: d.join("app"),
            menu: d.join("menu"),
            key: format!(r"Software\ThrustTest\{name}"),
            with: format!(r"Software\ThrustTest\{name}\with"),
        }
    }
    fn exe(&self) -> PathBuf {
        self.dir.join("Thrust.exe")
    }
    fn shortcut(&self) -> PathBuf {
        self.menu.join("Thrust.lnk")
    }
}

/// True: this start had such a job, and there is no window to open.
pub fn at_start(home: &Path) -> bool {
    let has = |flag: &str| std::env::args().skip(1).any(|a| a == flag);
    if has(LEAVE) {
        let _ = bridge::ask(home, &Ask::Leave, Duration::from_millis(500));
        return true;
    }
    let silent = has(NO_QUESTIONS);
    if has(UNINSTALL) {
        uninstall(home, silent);
        return true;
    }
    if !std::env::current_exe().is_ok_and(|e| is_setup(&e)) {
        return false;
    }
    let done = Place::real().and_then(|p| {
        install(&p, &std::env::current_exe()?)?;
        // On its own: whoever started the setup may go on when that is done.
        let mut open = Command::new(p.exe());
        open.stdin(Stdio::null()).stdout(Stdio::null());
        open.stderr(Stdio::null()).spawn()
    });
    if let Err(e) = done
        && !silent
    {
        say(lang(home), &Says::Failed(e.to_string()), false);
    }
    true
}

fn is_setup(exe: &Path) -> bool {
    let name = exe.file_stem().unwrap_or_default().to_string_lossy();
    name.to_lowercase().contains("setup")
}

fn lang(home: &Path) -> Lang {
    crate::store::load(home).0.lang
}

// ------------------------------------------------------------- installing

fn install(p: &Place, from: &Path) -> io::Result<()> {
    std::fs::create_dir_all(&p.dir)?;
    // Read and written, not copied: the mark "from the internet" belongs to the
    // setup file, which somebody has just agreed to start.
    let program = std::fs::read(from)?;
    if program.get(..2) != Some(b"MZ") {
        return Err(io::ErrorKind::InvalidData.into());
    }
    make_room(p)?;
    let fresh = p.dir.join("Thrust.new.exe");
    std::fs::write(&fresh, &program)?;
    // Before it takes its place, as nothing runs it yet. Without this it is only larger.
    let _ = pack(&fresh);
    std::fs::rename(&fresh, p.exe())?;
    forget_old_ones(&p.dir);
    forget_old_ones(&std::env::temp_dir()); // where `remove` leaves one
    std::fs::create_dir_all(&p.menu)?;
    shortcut(&p.shortcut(), &p.exe())?;
    list_it(p, on_disk(&p.exe()).unwrap_or(program.len() as u64)).map_err(io::Error::other)?;
    offer_it(p).map_err(io::Error::other)
}

/// Windows keeps the file compressed and unpacks it while it is read; to everybody it looks
/// as before. This is what `compact /exe:lzx` does. Whoever opens the file for writing
/// makes Windows unpack it for good. An error means that it stayed as it was: another file
/// system than NTFS, or nothing to gain.
fn pack(file: &Path) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_PROVIDER_COMPRESSION_LZX, WOF_PROVIDER_FILE,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::FSCTL_SET_EXTERNAL_BACKING;
    // WOF_EXTERNAL_INFO (version, who does it) and FILE_PROVIDER_EXTERNAL_INFO_V1
    // (version, how, nothing).
    let order: [u32; 5] = [1, WOF_PROVIDER_FILE, 1, FILE_PROVIDER_COMPRESSION_LZX, 0];
    let file = std::fs::File::open(file)?;
    let mut told = 0;
    // SAFETY: the file is open and the order lives until the call is over; nothing comes back.
    let done = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            FSCTL_SET_EXTERNAL_BACKING,
            order.as_ptr().cast(),
            size_of_val(&order) as u32,
            std::ptr::null_mut(),
            0,
            &mut told,
            std::ptr::null_mut(),
        )
    };
    match done {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

/// How much of the disk a file takes.
fn on_disk(file: &Path) -> io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{GetCompressedFileSizeW, INVALID_FILE_SIZE};
    let name: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
    let mut high = 0;
    // SAFETY: the name ends with a zero and outlives the call.
    let low = unsafe { GetCompressedFileSizeW(name.as_ptr(), &mut high) };
    let e = io::Error::last_os_error();
    if low == INVALID_FILE_SIZE && e.raw_os_error() != Some(0) {
        return Err(e);
    }
    Ok((high as u64) << 32 | low as u64)
}

/// "Open with" for films and songs. What opens them by a double click stays as it is:
/// that is the person's choice, in the same menu of Windows.
fn offer_it(p: &Place) -> windows_registry::Result<()> {
    let user = windows_registry::CURRENT_USER;
    let k = user.create(&p.with)?;
    k.set_string("FriendlyAppName", "Thrust")?;
    let open = user.create(format!(r"{}\shell\open\command", p.with))?;
    open.set_string("", format!("\"{}\" \"%1\"", p.exe().display()))?;
    let types = user.create(format!(r"{}\SupportedTypes", p.with))?;
    for e in crate::player::MEDIA {
        types.set_string(format!(".{e}"), "")?;
    }
    Ok(())
}

/// An open Thrust saves everything and closes. If it would lose a download by that,
/// it stays open: its file moves aside, and the new one is there at the next start.
fn make_room(p: &Place) -> io::Result<()> {
    let exe = p.exe();
    if !exe.exists() || is_free(&exe) {
        return Ok(());
    }
    let _ = Command::new(&exe).arg(LEAVE).status();
    let began = Instant::now();
    while began.elapsed() < PATIENCE {
        if is_free(&exe) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    std::fs::rename(&exe, p.dir.join(old_name()))
}

/// Windows lets nobody write to a program that runs. (Adding to its end is allowed.)
fn is_free(exe: &Path) -> bool {
    std::fs::OpenOptions::new().write(true).open(exe).is_ok()
}

fn old_name() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    format!("Thrust.old{}.exe", now.map_or(0, |d| d.as_millis()))
}

fn forget_old_ones(dir: &Path) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().starts_with("Thrust.old") {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn shortcut(link: &Path, to: &Path) -> io::Result<()> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        IPersistFile,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{HSTRING, Interface};
    // SAFETY: plain calls; every text outlives the call it is given to.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.SetPath(&HSTRING::from(to))?;
        l.SetWorkingDirectory(&HSTRING::from(to.parent().unwrap_or(to)))?;
        l.SetIconLocation(&HSTRING::from(to), 0)?;
        l.cast::<IPersistFile>()?.Save(&HSTRING::from(link), true)?;
    }
    Ok(())
}

/// "Installed apps" in the settings of Windows.
fn list_it(p: &Place, size: u64) -> windows_registry::Result<()> {
    let exe = p.exe().display().to_string();
    let k = windows_registry::CURRENT_USER.create(&p.key)?;
    k.set_string("DisplayName", "Thrust")?;
    k.set_string("DisplayVersion", env!("CARGO_PKG_VERSION"))?;
    k.set_string("DisplayIcon", format!("{exe},0"))?;
    k.set_string("Publisher", "Thrust")?;
    k.set_string("InstallLocation", p.dir.display().to_string())?;
    k.set_string("UninstallString", format!("\"{exe}\" {UNINSTALL}"))?;
    k.set_string(
        "QuietUninstallString",
        format!("\"{exe}\" {UNINSTALL} {NO_QUESTIONS}"),
    )?;
    k.set_u32("EstimatedSize", (size >> 10) as u32)?;
    k.set_u32("NoModify", 1)?;
    k.set_u32("NoRepair", 1)
}

// ----------------------------------------------------------- and removing

fn uninstall(home: &Path, silent: bool) {
    let lang = lang(home);
    let Ok(p) = Place::real() else { return };
    let keep = match silent {
        true => true,
        false => match say(lang, &Says::Remove, true) {
            Some(keep) => keep,
            None => return,
        },
    };
    // Two of them cannot write the same list, so a free lock means it is closed.
    let busy = bridge::ask(home, &Ask::Leave, Duration::from_millis(300));
    let began = Instant::now();
    let closed = loop {
        match crate::store::only_one(home) {
            Ok(None) if matches!(busy, Ok(Answer::Refused { .. })) => break false,
            Ok(None) if began.elapsed() > PATIENCE => break false,
            Ok(None) => std::thread::sleep(Duration::from_millis(150)),
            _ => break true,
        }
    };
    if !closed {
        if !silent {
            say(lang, &Says::Busy, false);
        }
        return;
    }
    bridge::disconnect(home);
    remove(&p);
    if !keep && home.join("state.json").exists() {
        let _ = std::fs::remove_dir_all(home);
    }
    if !silent {
        say(lang, &Says::Removed, false);
    }
}

/// Everything that `install` has made, and nothing else.
fn remove(p: &Place) {
    let _ = std::fs::remove_file(p.shortcut());
    let _ = windows_registry::CURRENT_USER.remove_tree(&p.with);
    let _ = windows_registry::CURRENT_USER.remove_tree(&p.key);
    forget_old_ones(&p.dir);
    // A program cannot delete itself while it runs, but it can move out. The next
    // `install` clears it away, or Windows does.
    if std::fs::remove_file(p.exe()).is_err() {
        let _ = std::fs::rename(p.exe(), std::env::temp_dir().join(old_name()));
    }
    // Only if it is empty: somebody may have put something there.
    let _ = std::fs::remove_dir(&p.dir);
}

/// A small window of Windows itself. `asks`: Some(yes or no), None for "cancel".
fn say(lang: Lang, what: &Says, asks: bool) -> Option<bool> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IDNO, IDYES, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_RIGHT, MB_RTLREADING,
        MB_SETFOREGROUND, MB_YESNOCANCEL, MessageBoxW,
    };
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (text, title) = (wide(&i18n::says(lang, what)), wide("Thrust"));
    let mut style = MB_SETFOREGROUND;
    style |= match asks {
        true => MB_YESNOCANCEL | MB_ICONQUESTION,
        false => MB_OK | MB_ICONINFORMATION,
    };
    if lang == Lang::Ar {
        style |= MB_RTLREADING | MB_RIGHT;
    }
    // SAFETY: both texts end with a zero and outlive the call.
    match unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), style) } {
        IDYES => Some(true),
        IDNO => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_setup_file_installs() {
        for yes in ["Thrust-Setup.exe", "thrust-setup (1).exe", "SETUP.EXE"] {
            assert!(is_setup(Path::new(yes)), "{yes}");
        }
        for no in ["Thrust.exe", "thrust-gui.exe", r"C:\setup\Thrust.exe"] {
            assert!(!is_setup(Path::new(no)), "{no}");
        }
    }

    #[test]
    fn it_takes_less_of_the_disk() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("program");
        let bytes: Vec<u8> = (0..400_000u32)
            .flat_map(|n| (n / 9).to_le_bytes())
            .collect();
        std::fs::write(&file, &bytes).unwrap();
        let was = on_disk(&file).unwrap();
        assert!(was >= bytes.len() as u64);
        pack(&file).unwrap();
        let is = on_disk(&file).unwrap();
        assert!(is > 0 && is < was / 2, "{is} of {was}");
        assert!(std::fs::read(&file).unwrap() == bytes, "the same bytes");
        assert_eq!(file.metadata().unwrap().len(), bytes.len() as u64);

        // Nothing to gain, or nothing there: no harm done.
        std::fs::write(&file, b"MZ").unwrap();
        let _ = pack(&file);
        assert_eq!(std::fs::read(&file).unwrap(), b"MZ");
        let none = d.path().join("none");
        assert!(pack(&none).is_err() && on_disk(&none).is_err());
    }

    #[test]
    fn installed_updated_and_gone_again() {
        let d = tempfile::tempdir().unwrap();
        let p = Place::inside(d.path());
        let setup = d.path().join("Thrust-Setup.exe");
        std::fs::write(&setup, b"MZ first").unwrap();
        install(&p, &setup).unwrap();
        assert_eq!(std::fs::read(p.exe()).unwrap(), b"MZ first");
        assert!(p.shortcut().exists());
        let key = || windows_registry::CURRENT_USER.open(&p.key);
        let told = key().unwrap().get_string("UninstallString").unwrap();
        assert!(told.contains("Thrust.exe\" --uninstall"), "{told}");

        // Half a download is not a program, and the old one stays.
        std::fs::write(&setup, b"<html>").unwrap();
        assert!(install(&p, &setup).is_err());
        assert_eq!(std::fs::read(p.exe()).unwrap(), b"MZ first");

        std::fs::write(&setup, b"MZ second").unwrap();
        std::fs::write(p.dir.join("Thrust.old7.exe"), b"MZ").unwrap();
        install(&p, &setup).unwrap();
        assert_eq!(std::fs::read(p.exe()).unwrap(), b"MZ second");
        assert_eq!(std::fs::read_dir(&p.dir).unwrap().count(), 1);

        std::fs::write(p.dir.join("mine.txt"), b"x").unwrap();
        remove(&p);
        assert!(!p.exe().exists() && !p.shortcut().exists() && key().is_err());
        assert!(p.dir.join("mine.txt").exists(), "somebody's own file");
        let _ = windows_registry::CURRENT_USER.remove_tree(r"Software\ThrustTest");
    }
}
