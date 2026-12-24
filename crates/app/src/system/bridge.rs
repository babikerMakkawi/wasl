//! How browsers, and a second start of Thrust, talk to the open window.
//!
//! Browser extension -> (native messaging) -> this same program in "host mode"
//! -> (named pipe, or a socket outside Windows) -> the open window.
//!
//! Nothing here opens a network port, and cookies stay in memory.

use crate::Msg;
use crate::system::keep;
use futures::SinkExt;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::oneshot;

/// Fixed by the "key" in extension/src/manifest.json.
pub const EXTENSION: &str = "ickncnhnkemffnihekiehfaebpfoifjk";
const HOST: &str = "com.thrust.host";
/// Says to a start: come up in the background.
pub const QUIET: &str = "--quiet";
/// Longest message from a browser. Cookies and lists of films can be long, files
/// are not sent.
const LONGEST: usize = 2 << 20;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Ask {
    /// A second start: come forward.
    Show,
    /// An update or a removal: close, unless a download would be lost.
    Leave,
    /// Is anybody there?
    Hello,
    Add(Offer),
    /// Which sizes does this film have? Nothing is downloaded yet.
    Sizes(Offer),
    /// Links somebody chose from a page. They wait in the list like any other.
    AddMany {
        items: Vec<Offer>,
    },
    /// A second start with something to open: magnet links, torrent files.
    Open {
        what: Vec<String>,
    },
    /// One more piece of a film that plays in the browser. These three are
    /// answered by the messenger itself, see `keep.rs`.
    Keep {
        id: String,
        part: String,
        data: String,
    },
    /// Is all of it here?
    Check {
        #[serde(flatten)]
        kept: thrust::film::kept::Kept,
        seconds: f64,
    },
    Forget {
        id: String,
    },
}

/// A download the browser would like to hand over.
#[derive(Serialize, Deserialize, Clone, PartialEq, Default)]
pub struct Offer {
    pub url: String,
    #[serde(default)]
    pub referrer: String,
    #[serde(default)]
    pub user_agent: String,
    /// As in the Cookie header.
    #[serde(default)]
    pub cookies: String,
    /// What to call it, if the browser knows better than the link.
    #[serde(default)]
    pub name: String,
    /// A film that only its page has: a list that was written there, or the
    /// files its player has loaded. The link is then that of the page.
    #[serde(flatten)]
    pub film: thrust::film::parts::Given,
    /// Not higher than this, if the person has chosen a size.
    #[serde(default)]
    pub quality: Option<u32>,
    /// One of several that were chosen together: they go into a folder with this name,
    /// and nobody is asked about each.
    #[serde(default)]
    pub folder: String,
    /// The page that several links were chosen from. They stay together in the list only.
    #[serde(default)]
    pub group: String,
}

/// Cookies and links never end up in a log by accident.
impl fmt::Debug for Offer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Offer(..)")
    }
}

impl Offer {
    pub fn session(&self) -> thrust::web::net::Session {
        // A line break in a value would smuggle in another header.
        let ok = |s: &&String| !s.is_empty() && !s.contains(char::is_control);
        let mut headers = vec![];
        if let Some(c) = Some(&self.cookies).filter(ok) {
            headers.push(("Cookie".to_string(), c.clone()));
        }
        if let Some(r) = Some(&self.referrer).filter(ok) {
            headers.push(("Referer".to_string(), r.clone()));
        }
        thrust::web::net::Session {
            headers,
            user_agent: Some(&self.user_agent).filter(ok).cloned(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum Answer {
    Ok {
        version: String,
    },
    /// Thrust has it; the browser may cancel its own.
    Accepted,
    /// So many new ones are in the list.
    Added {
        count: usize,
    },
    /// What there is to choose, the largest first.
    Sizes {
        all: Vec<thrust::Size>,
    },
    /// This second of a kept film did not come, or not whole.
    Missing {
        at: f64,
    },
    /// The browser should go on by itself.
    Refused {
        code: String,
    },
}

impl Answer {
    pub fn ok() -> Self {
        Answer::Ok {
            version: env!("CARGO_PKG_VERSION").into(),
        }
    }
    pub fn refused(code: &str) -> Self {
        Answer::Refused { code: code.into() }
    }
}

/// The way back to whoever asked. Can be used once; dropping it refuses.
#[derive(Clone, Debug)]
pub struct Reply(Arc<Mutex<Option<oneshot::Sender<Answer>>>>);

impl Reply {
    pub fn new() -> (Self, oneshot::Receiver<Answer>) {
        let (tx, rx) = oneshot::channel();
        (Reply(Arc::new(Mutex::new(Some(tx)))), rx)
    }
    pub fn send(&self, a: Answer) {
        if let Some(tx) = self.0.lock().unwrap().take() {
            let _ = tx.send(a);
        }
    }
}

// ------------------------------------------------------- the window's side

/// Listen as long as the window is open.
pub fn serve() -> impl futures::Stream<Item = Msg> {
    iced::stream::channel(8, async |out: futures::channel::mpsc::Sender<Msg>| {
        let home = crate::store::home();
        // Without it only the browser link is missing; downloads still work.
        let _ = listen(&home, out).await;
        std::future::pending::<()>().await
    })
}

#[cfg(windows)]
fn address(home: &Path) -> String {
    // One pipe per list, and the list belongs to one Windows user.
    let home = std::path::absolute(home).unwrap_or_else(|_| home.into());
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for b in home.to_string_lossy().to_lowercase().bytes() {
        hash = (hash ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    format!(r"\\.\pipe\thrust-{hash:016x}")
}

#[cfg(windows)]
async fn listen(home: &Path, out: futures::channel::mpsc::Sender<Msg>) -> io::Result<()> {
    use tokio::net::windows::named_pipe::ServerOptions;
    let name = address(home);
    let mut options = ServerOptions::new();
    options.reject_remote_clients(true);
    // "First" fails if somebody else already sits on our name.
    let mut pipe = options.first_pipe_instance(true).create(&name)?;
    options.first_pipe_instance(false);
    loop {
        pipe.connect().await?;
        let next = options.create(&name)?;
        tokio::spawn(talk(std::mem::replace(&mut pipe, next), out.clone()));
    }
}

#[cfg(unix)]
async fn listen(home: &Path, out: futures::channel::mpsc::Sender<Msg>) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let path = home.join("bridge.sock");
    // We hold the lock of this list, so a socket here is a leftover.
    let _ = std::fs::remove_file(&path);
    let l = tokio::net::UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    loop {
        let (c, _) = l.accept().await?;
        tokio::spawn(talk(c, out.clone()));
    }
}

/// One question, one answer.
async fn talk<C>(mut c: C, mut out: futures::channel::mpsc::Sender<Msg>)
where
    C: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let mut line = String::new();
    let read = BufReader::new((&mut c).take(LONGEST as u64 + 1));
    let read = tokio::time::timeout(Duration::from_secs(5), async {
        let mut read = read;
        read.read_line(&mut line).await
    });
    if !matches!(read.await, Ok(Ok(n)) if n > 0) {
        return;
    }
    let answer = match serde_json::from_str::<Ask>(&line) {
        Ok(ask) => {
            let (reply, answer) = Reply::new();
            let _ = out.send(Msg::Bridge(ask, reply)).await;
            answer.await.unwrap_or(Answer::refused("closed"))
        }
        Err(_) => Answer::refused("unclear"),
    };
    let mut text = serde_json::to_string(&answer).unwrap_or_default();
    text.push('\n');
    let _ = c.write_all(text.as_bytes()).await;
    let _ = c.flush().await;
    // Let the other side read it before the pipe goes away.
    let mut rest = [0u8; 1];
    let _ = tokio::time::timeout(Duration::from_secs(2), c.read(&mut rest)).await;
}

// -------------------------------------------------------- the other side

#[cfg(windows)]
fn call(home: &Path) -> io::Result<std::fs::File> {
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(address(home))?;
    // Another program could have taken the name first, to collect cookies.
    if is_thrust(&f) {
        Ok(f)
    } else {
        Err(io::ErrorKind::PermissionDenied.into())
    }
}

#[cfg(windows)]
fn is_thrust(pipe: &std::fs::File) -> bool {
    use std::os::windows::{ffi::OsStringExt, io::AsRawHandle};
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    let mut buf = [0u16; 2048];
    let mut len = buf.len() as u32;
    // SAFETY: plain calls with a valid handle and a buffer of the given size.
    let ok = unsafe {
        let mut id = 0;
        if GetNamedPipeServerProcessId(pipe.as_raw_handle() as _, &mut id) == 0 {
            return false;
        }
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
        if p.is_null() {
            return false;
        }
        let ok = QueryFullProcessImageNameW(p, 0, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(p);
        ok
    };
    let theirs = PathBuf::from(std::ffi::OsString::from_wide(&buf[..len as usize]));
    let same = |a: &Path, b: &Path| match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    ok && std::env::current_exe().is_ok_and(|ours| same(&ours, &theirs))
}

#[cfg(unix)]
fn call(home: &Path) -> io::Result<std::os::unix::net::UnixStream> {
    std::os::unix::net::UnixStream::connect(home.join("bridge.sock"))
}

/// Ask the open window. Waits a little for it to appear.
pub fn ask(home: &Path, what: &Ask, patience: Duration) -> io::Result<Answer> {
    let began = Instant::now();
    let mut c = loop {
        match call(home) {
            Ok(c) => break c,
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => return Err(e),
            Err(e) if began.elapsed() > patience => return Err(e),
            Err(_) => std::thread::sleep(Duration::from_millis(60)),
        }
    };
    let mut text = serde_json::to_vec(what)?;
    text.push(b'\n');
    c.write_all(&text)?;
    c.flush()?;
    let mut line = String::new();
    io::BufRead::read_line(&mut io::BufReader::new(c.take(64 * 1024)), &mut line)?;
    Ok(serde_json::from_str(&line)?)
}

/// A second start by hand: let the open window take the front, and give it
/// what should be opened.
pub fn call_window(home: &Path, what: Vec<String>) {
    #[cfg(windows)]
    // SAFETY: no arguments that could be wrong. Windows lets only the program
    // in front pass the front on, and that is us for a moment.
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(u32::MAX);
    }
    let ask_for = match what.is_empty() {
        true => Ask::Show,
        false => Ask::Open { what },
    };
    let _ = ask(home, &ask_for, Duration::from_secs(3));
}

/// True if a browser started this program as its messenger.
pub fn started_by_browser() -> bool {
    std::env::args()
        .nth(1)
        .is_some_and(|a| a == format!("chrome-extension://{EXTENSION}/"))
}

/// Host mode: pass messages between the browser and the window until the
/// browser closes the line. Standard output belongs to the browser alone.
pub fn host(home: &Path, input: &mut impl Read, output: &mut impl Write) -> io::Result<()> {
    loop {
        let mut len = [0u8; 4];
        match input.read_exact(&mut len) {
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            r => r?,
        }
        let len = u32::from_ne_bytes(len) as usize;
        if len > LONGEST {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut body = vec![0u8; len];
        input.read_exact(&mut body)?;
        let answer = match serde_json::from_slice::<Ask>(&body) {
            // Files on this computer are nothing for a browser.
            Ok(Ask::Open { .. } | Ask::Leave) => Answer::refused("unclear"),
            Ok(Ask::Keep { id, part, data }) => keep::put(home, &id, &part, &data),
            Ok(Ask::Check { kept, seconds }) => keep::check(home, kept, seconds),
            Ok(Ask::Forget { id }) => keep::forget(home, &id),
            Ok(a) => pass_on(home, &a),
            Err(_) => Answer::refused("unclear"),
        };
        let text = serde_json::to_vec(&answer)?;
        output.write_all(&(text.len() as u32).to_ne_bytes())?;
        output.write_all(&text)?;
        output.flush()?;
    }
}

fn pass_on(home: &Path, a: &Ask) -> Answer {
    if let Ok(answer) = ask(home, a, Duration::from_millis(200)) {
        return answer;
    }
    // Asking "are you there" is no reason to open a window.
    if *a == Ask::Hello {
        return Answer::ok();
    }
    if open_window().is_err() {
        return Answer::refused("not_started");
    }
    ask(home, a, Duration::from_secs(15)).unwrap_or(Answer::refused("not_started"))
}

fn open_window() -> io::Result<()> {
    let exe = std::env::current_exe()?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Stdio;
        const DETACHED: u32 = 0x0000_0008;
        /// Browsers end everything their messenger started, unless it left.
        const LEAVE_JOB: u32 = 0x0100_0000;
        let start = |flags| {
            std::process::Command::new(&exe)
                .arg(QUIET)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(flags)
                .spawn()
        };
        start(DETACHED | LEAVE_JOB).or_else(|_| start(DETACHED))?;
    }
    #[cfg(not(windows))]
    std::process::Command::new(exe)
        .arg(QUIET)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .spawn()?;
    Ok(())
}

// -------------------------------------------------- magnet links in Windows

#[cfg(windows)]
fn command() -> io::Result<String> {
    Ok(format!("\"{}\" \"%1\"", std::env::current_exe()?.display()))
}

/// Open magnet links and torrent files with Thrust. Only on the person's click,
/// and only for this Windows user.
#[cfg(windows)]
pub fn take_magnets() -> io::Result<()> {
    let classes = windows_registry::CURRENT_USER
        .create(r"Software\Classes")
        .map_err(|e| io::Error::other(e.to_string()))?;
    let set = |key: &str, name: &str, value: &str| {
        let k = classes.create(key).and_then(|k| k.set_string(name, value));
        k.map_err(|e| io::Error::other(e.to_string()))
    };
    set("magnet", "", "URL:magnet")?;
    set("magnet", "URL Protocol", "")?;
    set(r"magnet\shell\open\command", "", &command()?)?;
    set("Thrust.torrent", "", "Torrent")?;
    set(r"Thrust.torrent\shell\open\command", "", &command()?)?;
    set(r".torrent\OpenWithProgids", "Thrust.torrent", "")?;
    // Another program may have these files already; then Windows asks.
    let free = classes
        .open(".torrent")
        .and_then(|k| k.get_string(""))
        .map_or(true, |s| s.is_empty());
    if free {
        set(".torrent", "", "Thrust.torrent")?;
    }
    Ok(())
}

#[cfg(windows)]
pub fn has_magnets() -> bool {
    let now = windows_registry::CURRENT_USER
        .open(r"Software\Classes\magnet\shell\open\command")
        .and_then(|k| k.get_string(""));
    now.is_ok_and(|n| command().is_ok_and(|c| c == n))
}

#[cfg(not(windows))]
pub fn take_magnets() -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}
#[cfg(not(windows))]
pub fn has_magnets() -> bool {
    false
}

// --------------------------------------------------- connecting browsers

const FILES: [(&str, &[u8]); 30] = [
    (
        "manifest.json",
        include_bytes!("../../../../extension/src/manifest.json"),
    ),
    (
        "background.js",
        include_bytes!("../../../../extension/src/background.js"),
    ),
    (
        "rules.js",
        include_bytes!("../../../../extension/src/rules.js"),
    ),
    (
        "popup.html",
        include_bytes!("../../../../extension/src/popup.html"),
    ),
    (
        "popup.js",
        include_bytes!("../../../../extension/src/popup.js"),
    ),
    (
        "icon.png",
        include_bytes!("../../../../extension/src/icon.png"),
    ),
    (
        "_locales/en/messages.json",
        include_bytes!("../../../../extension/src/_locales/en/messages.json"),
    ),
    (
        "_locales/ar/messages.json",
        include_bytes!("../../../../extension/src/_locales/ar/messages.json"),
    ),
    (
        "media.js",
        include_bytes!("../../../../extension/src/media.js"),
    ),
    (
        "player.js",
        include_bytes!("../../../../extension/src/player.js"),
    ),
    (
        "lists.js",
        include_bytes!("../../../../extension/src/lists.js"),
    ),
    ("tap.js", include_bytes!("../../../../extension/src/tap.js")),
    (
        "gallery.js",
        include_bytes!("../../../../extension/src/gallery.js"),
    ),
    (
        "playlist.js",
        include_bytes!("../../../../extension/src/playlist.js"),
    ),
    (
        "playlist-page.js",
        include_bytes!("../../../../extension/src/playlist-page.js"),
    ),
    (
        "posts.js",
        include_bytes!("../../../../extension/src/posts.js"),
    ),
    (
        "keep.js",
        include_bytes!("../../../../extension/src/keep.js"),
    ),
    (
        "keep-page.js",
        include_bytes!("../../../../extension/src/keep-page.js"),
    ),
    (
        "finder.js",
        include_bytes!("../../../../extension/src/finder.js"),
    ),
    ("way.js", include_bytes!("../../../../extension/src/way.js")),
    (
        "way-main.js",
        include_bytes!("../../../../extension/src/way-main.js"),
    ),
    (
        "way-page.js",
        include_bytes!("../../../../extension/src/way-page.js"),
    ),
    ("cnl.js", include_bytes!("../../../../extension/src/cnl.js")),
    (
        "collect.js",
        include_bytes!("../../../../extension/src/collect.js"),
    ),
    (
        "links.html",
        include_bytes!("../../../../extension/src/links.html"),
    ),
    (
        "links.js",
        include_bytes!("../../../../extension/src/links.js"),
    ),
    (
        "shield.js",
        include_bytes!("../../../../extension/src/shield.js"),
    ),
    (
        "boxes.js",
        include_bytes!("../../../../extension/src/boxes.js"),
    ),
    (
        "trace.js",
        include_bytes!("../../../../extension/src/trace.js"),
    ),
    (
        "shield-page.js",
        include_bytes!("../../../../extension/src/shield-page.js"),
    ),
];

fn manifest_path(home: &Path) -> PathBuf {
    home.join(format!("{HOST}.json"))
}

pub fn extension_folder(home: &Path) -> PathBuf {
    home.join("extension")
}

/// Tell Chrome, Edge, Brave and Chromium where Thrust is, and put the extension
/// in a folder they can load. Only on the person's click.
pub fn connect(home: &Path) -> io::Result<()> {
    write_files(home)?;
    tell_browsers(&manifest_path(home))
}

/// After an update or a move: refresh our own files, if there are any.
pub fn refresh(home: &Path) {
    // Somebody had connected browsers when this program was still called Wasl.
    let old = home.join("com.wasl.host.json");
    if old.exists() && connect(home).is_ok() {
        let _ = std::fs::remove_file(old);
        #[cfg(windows)]
        for browser in BROWSERS {
            let key = format!(r"Software\{browser}\NativeMessagingHosts\com.wasl.host");
            let _ = windows_registry::CURRENT_USER.remove_tree(key);
        }
    } else if connected(home) {
        let _ = write_files(home);
    }
}

/// Before this copy of Thrust is removed: take back what it told others.
#[cfg(windows)]
pub fn disconnect(home: &Path) {
    let ours = || -> Option<bool> {
        let m = std::fs::read(manifest_path(home)).ok()?;
        let m: serde_json::Value = serde_json::from_slice(&m).ok()?;
        Some(Path::new(m["path"].as_str()?) == std::env::current_exe().ok()?)
    };
    let user = windows_registry::CURRENT_USER;
    if ours() == Some(true) {
        let _ = std::fs::remove_file(manifest_path(home));
        for browser in BROWSERS {
            let key = format!(r"Software\{browser}\NativeMessagingHosts\{HOST}");
            let _ = user.remove_tree(key);
        }
    }
    if has_magnets() {
        let _ = user.remove_tree(r"Software\Classes\magnet");
        let _ = user.remove_tree(r"Software\Classes\Thrust.torrent");
    }
}

pub fn connected(home: &Path) -> bool {
    manifest_path(home).exists()
}

fn write_files(home: &Path) -> io::Result<()> {
    let to = extension_folder(home);
    // The extension watches its manifest and starts again when that has another
    // version, so it comes last (it is the first in the list).
    for (name, data) in FILES.iter().rev() {
        let path = to.join(name);
        std::fs::create_dir_all(path.parent().unwrap_or(&to))?;
        std::fs::write(path, data)?;
    }
    let manifest = serde_json::json!({
        "name": HOST,
        "description": "Thrust download manager",
        "path": std::env::current_exe()?,
        "type": "stdio",
        "allowed_origins": [format!("chrome-extension://{EXTENSION}/")],
    });
    std::fs::write(manifest_path(home), serde_json::to_vec_pretty(&manifest)?)
}

#[cfg(windows)]
const BROWSERS: [&str; 4] = [
    r"Google\Chrome",
    r"Microsoft\Edge",
    r"BraveSoftware\Brave-Browser",
    "Chromium",
];

#[cfg(windows)]
fn tell_browsers(manifest: &Path) -> io::Result<()> {
    let manifest = std::path::absolute(manifest)?;
    for browser in BROWSERS {
        windows_registry::CURRENT_USER
            .create(format!(r"Software\{browser}\NativeMessagingHosts\{HOST}"))
            .and_then(|k| k.set_string("", manifest.to_string_lossy()))
            .map_err(|e| io::Error::other(e.to_string()))?;
    }
    Ok(())
}

#[cfg(not(windows))]
fn tell_browsers(manifest: &Path) -> io::Result<()> {
    let Some(base) = dirs::config_dir() else {
        return Err(io::ErrorKind::NotFound.into());
    };
    let all = if cfg!(target_os = "macos") {
        [
            "Google/Chrome",
            "Microsoft Edge",
            "BraveSoftware/Brave-Browser",
            "Chromium",
        ]
    } else {
        [
            "google-chrome",
            "microsoft-edge",
            "BraveSoftware/Brave-Browser",
            "chromium",
        ]
    };
    for browser in all {
        let dir = base.join(browser);
        if dir.exists() {
            let dir = dir.join("NativeMessagingHosts");
            std::fs::create_dir_all(&dir)?;
            std::fs::copy(manifest, dir.join(format!("{HOST}.json")))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;

    fn framed(v: &serde_json::Value) -> Vec<u8> {
        let b = serde_json::to_vec(v).unwrap();
        [(b.len() as u32).to_ne_bytes().to_vec(), b].concat()
    }

    #[test]
    fn headers_cannot_be_smuggled_in() {
        let mut o = Offer {
            name: String::new(),
            film: Default::default(),
            quality: None,
            folder: String::new(),
            group: String::new(),
            url: "https://a.com/x".into(),
            cookies: "a=1; b=2".into(),
            referrer: "https://a.com/\r\nX-Evil: 1".into(),
            user_agent: "Browser".into(),
        };
        let s = o.session();
        assert_eq!(s.headers, [("Cookie".to_string(), "a=1; b=2".to_string())]);
        assert_eq!(s.user_agent.as_deref(), Some("Browser"));
        o.cookies.clear();
        assert!(o.session().headers.is_empty());
        assert!(!format!("{:?}", Ask::Add(o)).contains("a.com"));
    }

    #[test]
    fn the_extension_id_matches_its_key() {
        use base64::Engine as _;
        use sha2::Digest;
        let m: serde_json::Value = serde_json::from_slice(FILES[0].1).unwrap();
        let key = base64::engine::general_purpose::STANDARD
            .decode(m["key"].as_str().unwrap())
            .unwrap();
        let id: String = sha2::Sha256::digest(key)[..16]
            .iter()
            .flat_map(|b| [b >> 4, b & 15])
            .map(|n| (b'a' + n) as char)
            .collect();
        assert_eq!(id, EXTENSION);
    }

    /// The whole way: browser frames in, the window's answers out.
    #[tokio::test(flavor = "multi_thread")]
    async fn from_the_browser_to_the_window_and_back() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().to_path_buf();
        let (tx, mut rx) = futures::channel::mpsc::channel(8);
        let h = home.clone();
        tokio::spawn(async move { listen(&h, tx).await });
        tokio::spawn(async move {
            while let Some(Msg::Bridge(ask, reply)) = rx.next().await {
                reply.send(match ask {
                    Ask::Add(o) if o.cookies == "k=v" => Answer::Accepted,
                    Ask::Add(_) => Answer::refused("login_required"),
                    _ => Answer::ok(),
                });
            }
        });
        let out = tokio::task::spawn_blocking(move || {
            let mut input = vec![];
            for v in [
                serde_json::json!({"do": "hello"}),
                serde_json::json!({"do": "add", "url": "https://a.com/x", "cookies": "k=v"}),
                serde_json::json!({"do": "add", "url": "https://a.com/x"}),
                serde_json::json!({"do": "format_disk"}),
            ] {
                input.extend(framed(&v));
            }
            let mut out = vec![];
            host(&home, &mut input.as_slice(), &mut out).unwrap();
            out
        })
        .await
        .unwrap();
        let mut answers: Vec<Answer> = vec![];
        let mut rest = out.as_slice();
        while !rest.is_empty() {
            let n = u32::from_ne_bytes(rest[..4].try_into().unwrap()) as usize;
            answers.push(serde_json::from_slice(&rest[4..4 + n]).unwrap());
            rest = &rest[4 + n..];
        }
        assert_eq!(
            answers,
            [
                Answer::ok(),
                Answer::Accepted,
                Answer::refused("login_required"),
                Answer::refused("unclear"),
            ]
        );
    }

    #[test]
    fn a_giant_message_is_not_read() {
        let d = tempfile::tempdir().unwrap();
        let input = u32::MAX.to_ne_bytes();
        assert!(host(d.path(), &mut input.as_slice(), &mut vec![]).is_err());
    }

    #[test]
    fn the_files_for_browsers_are_complete() {
        let d = tempfile::tempdir().unwrap();
        assert!(!connected(d.path()));
        write_files(d.path()).unwrap();
        assert!(connected(d.path()));
        let m = std::fs::read(manifest_path(d.path())).unwrap();
        let m: serde_json::Value = serde_json::from_slice(&m).unwrap();
        assert!(Path::new(m["path"].as_str().unwrap()).exists());
        for (name, _) in FILES {
            assert!(extension_folder(d.path()).join(name).exists(), "{name}");
        }
    }
}
