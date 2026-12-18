//! Errors a person can act on. Every one carries a plain-words fix.

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Error {
    #[error("This is not a valid web link: {0}")]
    InvalidUrl(String),
    #[error("The download link has expired")]
    LinkExpired,
    #[error("The file was not found on the server")]
    NotFound,
    #[error("The server refused the download (code {0})")]
    Refused(u16),
    #[error("This site needs you to sign in first")]
    LoginRequired,
    #[error("The link leads to a web page, not to a file")]
    GotWebPage,
    #[error("The file on the server has changed since this download started")]
    FileChanged,
    #[error("The finished file does not match its published fingerprint")]
    HashMismatch { expected: String, actual: String },
    #[error("There is not enough free space: {needed} bytes needed, {free} free")]
    DiskFull { needed: u64, free: u64 },
    #[error("Could not write to the disk: {0}")]
    Disk(String),
    #[error("Could not reach the server: {0}")]
    Unreachable(String),
    #[error("The server keeps failing (code {0})")]
    ServerTrouble(u16),
    #[error("The server sent wrong data: {0}")]
    BadServer(String),
    #[error("This file is already being downloaded by another window")]
    AlreadyRunning,
    #[error("There is nothing to resume here: {0}")]
    NothingToResume(String),
    /// The link leads to a magnet link; whoever asked should go on with that.
    #[error("The link leads to a torrent")]
    IsMagnet(String),
    #[error("This torrent cannot be used: {0}")]
    BadTorrent(String),
    #[error("This video is protected by its provider")]
    Protected,
    #[error("This is a live broadcast that has not ended yet")]
    LiveStream,
    #[error("This video cannot be saved: {0}")]
    BadStream(String),
    #[error("Paused")]
    Cancelled,
}

impl Error {
    /// Stable name, for the future window and for translations.
    pub fn code(&self) -> &'static str {
        use Error::*;
        match self {
            InvalidUrl(_) => "invalid_url",
            LinkExpired => "link_expired",
            NotFound => "not_found",
            Refused(_) => "refused",
            LoginRequired => "login_required",
            GotWebPage => "got_web_page",
            FileChanged => "file_changed",
            HashMismatch { .. } => "hash_mismatch",
            DiskFull { .. } => "disk_full",
            Disk(_) => "disk",
            Unreachable(_) => "unreachable",
            ServerTrouble(_) => "server_trouble",
            BadServer(_) => "bad_server",
            AlreadyRunning => "already_running",
            NothingToResume(_) => "nothing_to_resume",
            IsMagnet(_) => "is_magnet",
            BadTorrent(_) => "bad_torrent",
            Protected => "protected",
            LiveStream => "live_stream",
            BadStream(_) => "bad_stream",
            Cancelled => "cancelled",
        }
    }

    /// What the person can do about it.
    pub fn fix(&self) -> &'static str {
        use Error::*;
        match self {
            InvalidUrl(_) => "Copy the link again. It should start with http:// or https://.",
            LinkExpired => {
                "Open the page you got it from, copy the new link, and resume with it. Nothing already downloaded is lost."
            }
            NotFound => "Check the link, or look for the file on the site again.",
            Refused(_) => "Open the link in your browser to see what the site wants.",
            LoginRequired => {
                "Sign in on the site in your browser, then send the download from there (or pass your cookie with --cookie)."
            }
            GotWebPage => {
                "The site may want you to sign in or press a download button. If you really want the page, add --allow-html."
            }
            FileChanged => {
                "The old parts cannot be mixed with the new file. Start again with --restart."
            }
            HashMismatch { .. } => {
                "Do not open the file. Start again with --restart, or try another source."
            }
            DiskFull { .. } => "Free some space or choose another folder, then resume.",
            Disk(_) => {
                "Check that the folder exists and that you can save files in it, then resume."
            }
            Unreachable(_) => "Check your internet connection and the link, then try again.",
            ServerTrouble(_) => "The site has a problem. Wait a little, then resume.",
            BadServer(_) => "Resume to try again, or add another source with --mirror.",
            AlreadyRunning => "Use the window that is already downloading it.",
            NothingToResume(_) => "Start the download again from its link.",
            IsMagnet(_) => "Open the link in your browser and copy the magnet link there.",
            BadTorrent(_) => "Look for another torrent of the same file.",
            Protected => {
                "Thrust does not download copy-protected videos (DRM). Watch it on its own site."
            }
            LiveStream => "Wait until the broadcast is over, then try again.",
            BadStream(_) => "Choose another quality, or look for the video on another site.",
            Cancelled => "Resume whenever you like.",
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        match e.kind() {
            std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded => {
                Error::DiskFull { needed: 0, free: 0 }
            }
            _ => Error::Disk(e.to_string()),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;
