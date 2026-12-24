//! Everything that can happen.

use super::*;

#[derive(Clone, Debug)]
pub enum Msg {
    // The paste box and the clipboard
    Typed(String),
    Submit,
    PastedInBox(String),
    Paste,
    Pasted {
        text: Option<String>,
        in_box: bool,
    },
    ClipSeen(Option<String>),
    TakeOffer,
    DropOffer,
    // The engine
    Progress(u64, Progress),
    Ended(u64, Result<Finished, Error>),
    /// A finished torrent is being given to others.
    Shared(u64, Progress),
    ShareEnded(u64, Result<Finished, Error>),
    // One download
    Pause(u64),
    Resume(u64),
    Restart(u64),
    SavePage(u64),
    Remove(u64),
    Open(u64),
    Reveal(u64),
    CopyLink(u64),
    Browse(u64),
    /// Open the menu of this download where the mouse is.
    More(u64),
    MenuOver,
    /// Something from that menu.
    Picked(Box<Msg>),
    NewLink(u64, String),
    UseNewLink(u64),
    StartNow(u64),
    Print(u64, String),
    CheckPrint(u64),
    Compared(u64, Option<String>),
    /// Tick or untick a file of a torrent. None: all of them.
    File(u64, Option<usize>),
    Share(u64, bool),
    // The list
    Show(Filter),
    Search(String),
    PauseAll,
    ResumeAll,
    ClearFinished,
    /// Look whether the finished files are still there.
    LookForFiles,
    Looked(Vec<(u64, std::path::PathBuf, crate::list::Found)>),
    /// Out of the list with those that are not.
    ClearGone,
    /// Not now: say nothing until there are more of them.
    LeaveGone,
    // Settings
    Go(Page),
    /// Only this kind of file; again: all of them.
    Kind(char),
    /// The download the side panel is about.
    Choose(u64),
    Pref(Pref),
    Set(Settings),
    /// Show a change while a slider moves; `Save` follows.
    Try(Settings),
    Save,
    EditColor(Option<Field>),
    TypedColor(String),
    PickedColor(Hsva),
    ResetColor(Field),
    CopyText(String),
    CopyLook,
    PasteLook,
    PastedLook(Option<String>),
    ResetLook,
    HistorySearch(String),
    OpenPast(PathBuf),
    Again(String),
    ClearHistory,
    PickTorrent,
    /// Choose a film or song of this computer.
    PickFilm,
    FilmPicked(Option<PathBuf>),
    FilmLink(String),
    PlayLink,
    /// Magnet links and torrent files, from a start, a drop or the dialog.
    OpenThese(Vec<String>),
    TakeMagnets,
    PickFolder,
    FolderPicked(Option<PathBuf>),
    SystemLook(iced::theme::Mode),
    Connect,
    ShowExtension,
    SetAfter(After),
    /// One second of the countdown before sleeping or shutting down.
    Second,
    StopCountdown,
    // The search page
    LookFor(String),
    Look,
    Found(u64, usize, Result<Vec<Hit>, Error>),
    HitKind(Option<HitKind>),
    Order(Order),
    /// Download a result, and play it as soon as possible if somebody wants to watch.
    Take(Box<Hit>, bool),
    /// The same for a film of a PeerTube site: here is its file.
    FilmAt(Box<Hit>, bool, Result<String, Error>),
    OnShelf(Shelf, Result<Vec<Hit>, Error>),
    OpenShelf(Shelf),
    Peek(Box<Hit>),
    LookBack,
    WantPicture(String),
    Picture(String, Option<iced::widget::image::Handle>),
    AddPlace,
    OpenPage(String),
    OwnUrl(String),
    OwnKey(String),
    AddOwn,
    /// What somebody typed, and what it turned out to be.
    OwnChecked(String, Result<Own, Error>),
    /// Many addresses at once, one in each line.
    PasteOwn,
    PastedOwn(Option<String>),
    DropOwn(usize),
    /// Go on without the files that can never be complete.
    LeaveOut(u64),
    // The player
    /// A download, and which file of it. None: the first one worth it.
    Play(u64, Option<usize>),
    /// Another film of the same torrent: +1 or -1.
    Other(i32),
    Beat,
    PlayPause,
    Hold(f64),
    Let,
    Skip(f64),
    Louder(i8),
    Volume(u8),
    FullScreen,
    Stir,
    StopPlaying,
    Subtitle(Option<usize>),
    GotSubtitle(usize, Vec<player::Line>),
    Elsewhere,
    // Browsers and a second start
    Bridge(Ask, Reply),
    /// A browser has waited long enough for an answer.
    HoldOver(u64),
    /// Something on the top bar of a window.
    Bar(bar::Of, bar::Press),
    Maximized(bool),
    Settled,
    // The small windows
    Small(Do),
    /// Tick boxes, and what is done with one or many.
    Many(many::Do),
    /// A download is where it should be. None: it stayed where it was.
    Moved(u64, Option<PathBuf>),
    /// Something on our icon beside the clock.
    Tray(tray::Press),
    /// The answer to "stay beside the clock?".
    OnClose(OnClose),
    /// Something that happened in this window.
    In(window::Id, Box<Msg>),
    /// The Enter key, with nothing else to do.
    Enter,
    // The window
    Opened(window::Id),
    Handle(u64),
    Focused,
    Unfocused,
    Dropped(PathBuf),
    Resized(iced::Size),
    Placed(iced::Point),
    Float(float::Do),
    Tune(tune::Do),
    Captions(caption::Do),
    Escape,
    FindKey,
    Tick,
    NoticeOver(u64),
    AskClose,
    CloseAnyway,
    KeepOpen,
    Quit,
}
