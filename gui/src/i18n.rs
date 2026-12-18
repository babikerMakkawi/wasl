//! Every word the window shows, in English and Arabic.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Lang {
    #[default]
    En,
    Ar,
}

pub struct T {
    pub paste: &'static str,
    pub download: &'static str,
    pub copied_link: &'static str,
    pub all: &'static str,
    pub downloading: &'static str,
    pub finished: &'static str,
    pub problems: &'static str,
    pub search: &'static str,
    pub pause_all: &'static str,
    pub resume_all: &'static str,
    pub clear_finished: &'static str,
    pub empty_title: &'static str,
    pub empty_body: &'static str,
    pub empty_hint: &'static str,
    pub nothing_here: &'static str,
    pub connecting: &'static str,
    pub checking: &'static str,
    pub queued: &'static str,
    pub paused: &'static str,
    pub done: &'static str,
    pub verified: &'static str,
    pub no_resume: &'static str,
    pub resume: &'static str,
    pub pause: &'static str,
    pub open: &'static str,
    pub show_in_folder: &'static str,
    pub retry: &'static str,
    pub start_over: &'static str,
    pub new_link: &'static str,
    pub continue_: &'static str,
    pub copy_link: &'static str,
    pub open_in_browser: &'static str,
    pub remove: &'static str,
    pub cancel_delete: &'static str,
    pub save_page: &'static str,
    pub more: &'static str,
    pub saving_to: &'static str,
    pub change: &'static str,
    pub settings: &'static str,
    pub folder: &'static str,
    pub at_once: &'static str,
    pub connections: &'static str,
    pub auto: &'static str,
    pub speed_limit: &'static str,
    pub off: &'static str,
    pub appearance: &'static str,
    pub system: &'static str,
    pub light: &'static str,
    pub dark: &'static str,
    pub language: &'static str,
    pub resume_on_start: &'static str,
    pub watch_clipboard: &'static str,
    pub link_copied: &'static str,
    pub already: &'static str,
    pub not_a_link: &'static str,
    pub file_missing: &'static str,
    pub just_now: &'static str,
    pub offline: &'static str,
    pub ask_close: &'static str,
    pub close_anyway: &'static str,
    pub keep_open: &'static str,
    pub closing: &'static str,
    pub not_saved: &'static str,
    pub nothing_found: &'static str,
    pub start_now: &'static str,
    pub sort: &'static str,
    pub keep_awake: &'static str,
    pub hours: &'static str,
    pub any_time: &'static str,
    pub after: &'static str,
    pub nothing: &'static str,
    pub sleep: &'static str,
    pub shut_down: &'static str,
    pub cancel: &'static str,
    pub browsers: &'static str,
    pub connect: &'static str,
    pub show_folder: &'static str,
    pub connect_about: &'static str,
    pub connect_steps: &'static str,
    pub connect_failed: &'static str,
    pub fingerprint: &'static str,
    pub check: &'static str,
    pub not_a_print: &'static str,
    pub comparing: &'static str,
    pub print_kept: &'static str,
    pub downloads: &'static str,
    pub history: &'static str,
    pub video: &'static str,
    pub music: &'static str,
    pub archives: &'static str,
    pub documents: &'static str,
    pub images: &'static str,
    pub programs: &'static str,
    pub discs: &'static str,
    pub quiet: &'static str,
    pub name: &'static str,
    pub progress: &'static str,
    pub speed: &'static str,
    pub size: &'static str,
    pub time_left: &'static str,
    pub source: &'static str,
    pub problem_one: &'static str,
    pub paused_short: &'static str,
    pub waits: &'static str,
    pub connections_short: &'static str,
    pub history_empty: &'static str,
    pub search_history: &'static str,
    pub clear_history: &'static str,
    pub files_stay: &'static str,
    pub again: &'static str,
    pub general: &'static str,
    pub connection: &'static str,
    pub schedule: &'static str,
    pub sort_about: &'static str,
    pub watch_about: &'static str,
    pub connections_about: &'static str,
    pub limit_about: &'static str,
    pub hours_about: &'static str,
    pub after_about: &'static str,
    pub template: &'static str,
    pub mode: &'static str,
    pub colors: &'static str,
    pub own_colors: &'static str,
    pub c_main: &'static str,
    pub c_second: &'static str,
    pub c_problem: &'static str,
    pub c_back: &'static str,
    pub c_panel: &'static str,
    pub c_text: &'static str,
    pub color_about: &'static str,
    pub color_wrong: &'static str,
    pub color_reset: &'static str,
    pub dots: &'static str,
    pub dots_about: &'static str,
    pub full: &'static str,
    pub calm: &'static str,
    pub off_dots: &'static str,
    pub shape: &'static str,
    pub ring: &'static str,
    pub ribbons: &'static str,
    pub blob: &'static str,
    pub galaxy: &'static str,
    pub dust: &'static str,
    pub arrow: &'static str,
    pub screen: &'static str,
    pub follow: &'static str,
    pub glow: &'static str,
    pub zoom: &'static str,
    pub round: &'static str,
    pub solid: &'static str,
    pub solid_about: &'static str,
    pub dotted: &'static str,
    pub compact: &'static str,
    pub copy_look: &'static str,
    pub paste_look: &'static str,
    pub reset_look: &'static str,
    pub look_copied: &'static str,
    pub no_look: &'static str,
    pub copied: &'static str,
    pub torrents: &'static str,
    pub searching: &'static str,
    pub all_files: &'static str,
    pub one_file: &'static str,
    pub file_is_here: &'static str,
    pub share: &'static str,
    pub sharing: &'static str,
    pub stop_sharing: &'static str,
    pub share_stopped: &'static str,
    pub share_after: &'static str,
    pub share_about: &'static str,
    pub no: &'static str,
    pub as_much: &'static str,
    pub always: &'static str,
    pub upload_limit: &'static str,
    pub open_port: &'static str,
    pub open_port_about: &'static str,
    pub magnets: &'static str,
    pub magnets_about: &'static str,
    pub magnets_ours: &'static str,
    pub set_up: &'static str,
    pub pick_torrent: &'static str,
    pub pick_about: &'static str,
    pub bad_torrent: &'static str,
    pub given: &'static str,
    pub look_for: &'static str,
    pub look_title: &'static str,
    pub look_about: &'static str,
    pub look_own: &'static str,
    pub look_fair: &'static str,
    pub looking: &'static str,
    pub books: &'static str,
    pub data: &'static str,
    pub others: &'static str,
    pub sort_by: &'static str,
    pub best: &'static str,
    pub people: &'static str,
    pub nobody: &'static str,
    pub on_web: &'static str,
    pub in_list: &'static str,
    pub taken: &'static str,
    pub no_sources: &'static str,
    pub sources: &'static str,
    pub archive_about: &'static str,
    pub academic_about: &'static str,
    pub free_about: &'static str,
    pub own_title: &'static str,
    pub own_about: &'static str,
    pub own_name: &'static str,
    pub own_url: &'static str,
    pub own_key: &'static str,
    pub own_added: &'static str,
    pub add: &'static str,
    pub from_web: &'static str,
    pub leave_out: &'static str,
    pub play: &'static str,
    pub stop: &'static str,
    pub previous: &'static str,
    pub next: &'static str,
    pub now_playing: &'static str,
    pub full_screen: &'static str,
    pub window_again: &'static str,
    pub subtitles: &'static str,
    pub subs_off: &'static str,
    pub volume: &'static str,
    pub other_player: &'static str,
    pub buffering: &'static str,
    pub cannot_play: &'static str,
    pub cannot_about: &'static str,
    pub no_player: &'static str,
    pub no_sound: &'static str,
    pub app: &'static str,
    pub ask_title: &'static str,
    pub save_in: &'static str,
    pub file_name: &'static str,
    pub cannot_pause: &'static str,
    pub head_start: &'static str,
    pub is_here: &'static str,
    pub had_before: &'static str,
    pub no_room: &'static str,
    pub start: &'static str,
    pub start_all: &'static str,
    pub later: &'static str,
    pub now_instead: &'static str,
    pub in_line: &'static str,
    pub at_time: &'static str,
    pub by_hand: &'static str,
    pub pc_on: &'static str,
    pub keep: &'static str,
    pub status: &'static str,
    pub got: &'static str,
    pub pausable: &'static str,
    pub yes: &'static str,
    pub more_details: &'static str,
    pub fewer_details: &'static str,
    pub this_limit: &'static str,
    pub after_all: &'static str,
    pub knocking: &'static str,
    pub stuck: &'static str,
    pub small_window: &'static str,
    pub close: &'static str,
    pub quality: &'static str,
    pub quality_about: &'static str,
    pub page_again: &'static str,
    pub best_quality: &'static str,
    pub ask_first: &'static str,
    pub ask_about: &'static str,
    pub ask_never: &'static str,
    pub ask_outside: &'static str,
    pub ask_always: &'static str,
    pub small_about: &'static str,
    pub small_show: &'static str,
    pub own_folders: &'static str,
    pub not_moved: &'static str,
    pub moving: &'static str,
}

pub const EN: T = T {
    paste: "Paste a link to download",
    download: "Download",
    copied_link: "Copied link",
    all: "All",
    downloading: "Downloading",
    finished: "Finished",
    problems: "Problems",
    search: "Search",
    pause_all: "Pause all",
    resume_all: "Resume all",
    clear_finished: "Clear finished",
    empty_title: "Nothing downloading yet",
    empty_body: "Paste a link above, or copy one anywhere. Thrust notices it when you come back.",
    empty_hint: "Ctrl + V works anywhere in this window",
    nothing_here: "Nothing here",
    connecting: "Connecting…",
    checking: "Checking the file…",
    queued: "Waiting for a free slot",
    paused: "Paused",
    done: "Finished",
    verified: "Fingerprint checked",
    no_resume: "This site cannot resume. Keep Thrust open until it finishes.",
    resume: "Resume",
    pause: "Pause",
    open: "Open",
    show_in_folder: "Show in folder",
    retry: "Try again",
    start_over: "Start over",
    new_link: "Paste the new link here",
    continue_: "Continue",
    copy_link: "Copy link",
    open_in_browser: "Open in browser",
    remove: "Remove from list",
    cancel_delete: "Cancel and delete",
    save_page: "Save the page anyway",
    more: "More",
    saving_to: "Saving to",
    change: "Change",
    settings: "Settings",
    folder: "Download folder",
    at_once: "Downloads at the same time",
    connections: "Connections per download",
    auto: "Auto",
    speed_limit: "Speed limit",
    off: "Off",
    appearance: "Appearance",
    system: "System",
    light: "Light",
    dark: "Dark",
    language: "Language",
    resume_on_start: "Continue unfinished downloads when Thrust opens",
    watch_clipboard: "Offer links I copy",
    link_copied: "Link copied",
    already: "Already in your list",
    not_a_link: "That is not a web link",
    file_missing: "The file is no longer there",
    just_now: "just now",
    offline: "Waiting for the internet. It continues by itself.",
    ask_close: "A download here cannot resume. If you close Thrust now, it starts from zero next time.",
    close_anyway: "Close anyway",
    keep_open: "Keep open",
    closing: "Saving your downloads…",
    not_saved: "Could not save the list. Check that your disk is not full.",
    nothing_found: "No download matches your search",
    start_now: "Start now",
    sort: "Sort files into folders by type",
    keep_awake: "Keep the computer awake while downloading",
    hours: "Run the queue",
    any_time: "Any time",
    after: "When everything is finished",
    nothing: "Do nothing",
    sleep: "Sleep",
    shut_down: "Shut down",
    cancel: "Cancel",
    browsers: "Browsers",
    connect: "Connect browsers",
    show_folder: "Show the folder",
    connect_about: "Lets Chrome, Edge and Brave hand their downloads to Thrust.",
    connect_steps: "Almost done. In your browser, open the Extensions page, turn on Developer mode, choose \"Load unpacked\" and pick this folder.",
    connect_failed: "Could not connect the browsers",
    fingerprint: "Fingerprint from the site (SHA-256), optional",
    check: "Check",
    not_a_print: "That is not a SHA-256 fingerprint",
    comparing: "Comparing the fingerprint…",
    print_kept: "It will be checked when the download is finished",
    downloads: "Downloads",
    history: "History",
    video: "Video",
    music: "Music",
    archives: "Archives",
    documents: "Documents",
    images: "Images",
    programs: "Programs",
    discs: "Disc images",
    quiet: "All quiet",
    name: "Name",
    progress: "Progress",
    speed: "Speed",
    size: "Size",
    time_left: "Time left",
    source: "Source",
    problem_one: "Needs you",
    paused_short: "Paused",
    waits: "Waiting",
    connections_short: "Connections",
    history_empty: "Finished downloads will be listed here",
    search_history: "Search the history",
    clear_history: "Clear the history",
    files_stay: "Your files stay where they are.",
    again: "Download again",
    general: "General",
    connection: "Connection",
    schedule: "Schedule",
    sort_about: "Video, Music, Documents and so on",
    watch_about: "Nothing starts without your click",
    connections_about: "Auto uses only as many as really help",
    limit_about: "For all downloads together",
    hours_about: "What you start by hand does not wait",
    after_about: "Only this time, with a minute to stop it",
    template: "Template",
    mode: "Light or dark",
    colors: "Colours",
    own_colors: "Your own colours",
    c_main: "Main",
    c_second: "Second",
    c_problem: "Problem",
    c_back: "Background",
    c_panel: "Panels",
    c_text: "Text",
    color_about: "Type it any way you like: #39FF88, #39F8, rgb(), hsl(), hsv(), cmyk(), oklch(), 57 255 136, or a name such as tomato.",
    color_wrong: "That is not a colour yet",
    color_reset: "Back to the theme's colour",
    dots: "Live dots",
    dots_about: "They rest while the window is in the background",
    full: "Full",
    calm: "Calm",
    off_dots: "Off",
    shape: "Shape",
    ring: "Ring",
    ribbons: "Ribbons",
    blob: "Blob",
    galaxy: "Galaxy",
    dust: "Dust",
    arrow: "Arrow",
    screen: "Screen",
    follow: "Dots follow the mouse",
    glow: "Brightness of the dots",
    zoom: "Size of everything",
    round: "Rounded corners",
    solid: "Solid panels",
    solid_about: "Lower lets the dots shine through",
    dotted: "Progress as dots",
    compact: "Compact list",
    copy_look: "Copy my look",
    paste_look: "Use a copied look",
    reset_look: "Start fresh",
    look_copied: "Your look is copied. Send it to anyone with Thrust.",
    no_look: "There is no look in the clipboard",
    copied: "Copied",
    torrents: "Torrents",
    searching: "Looking for people who have it",
    all_files: "Choose all",
    one_file: "At least one file has to stay chosen",
    file_is_here: "This file is already here. Delete it in its folder.",
    share: "Share",
    sharing: "Sharing",
    stop_sharing: "Stop sharing",
    share_stopped: "The files have changed, so they are not shared any more",
    share_after: "Keep sharing finished torrents",
    share_about: "While a torrent downloads, its parts also go to others. That is how torrents work, and these people can see your internet address.",
    no: "No",
    as_much: "As much as I got",
    always: "Always",
    upload_limit: "Upload limit",
    open_port: "Let others connect to me",
    open_port_about: "Helps when few people have a file. Thrust asks your router to open a port, and Windows may ask you once. Works from the next start.",
    magnets: "Open magnet links with Thrust",
    magnets_about: "Also torrent files. Windows may ask once which program you want.",
    magnets_ours: "Magnet links open in Thrust now",
    set_up: "Set up",
    pick_torrent: "Open a torrent file",
    pick_about: "You can also drop it on the window, or paste a magnet link.",
    bad_torrent: "This torrent file cannot be read",
    given: "Given to others",
    look_for: "Search for films, music, books, programs…",
    look_title: "Find free and public torrents",
    look_about: "Thrust asks the Internet Archive, Academic Torrents and FOSS Torrents.",
    look_own: "Add your own sources in Settings > Torrents.",
    look_fair: "Only download what you are allowed to.",
    looking: "Searching…",
    books: "Books",
    data: "Data",
    others: "Other",
    sort_by: "Order:",
    best: "Best",
    people: "People sharing",
    nobody: "Nobody shares it now",
    on_web: "Always available",
    in_list: "In your list",
    taken: "Added to your downloads",
    no_sources: "Switch on a search source in Settings > Torrents first",
    sources: "Search sources",
    archive_about: "Films, music, books and programs. Your search words go to archive.org.",
    academic_about: "Data sets, papers and courses. Searched on this computer.",
    free_about: "Linux and other free programs. Searched on this computer.",
    own_title: "Add your own source",
    own_about: "Any address that speaks Torznab, for example from Jackett or Prowlarr. Thrust checks it first.",
    own_name: "Name",
    own_url: "Address",
    own_key: "Key",
    own_added: "The source works and was added",
    add: "Add",
    from_web: "from a web server",
    leave_out: "Go on without them",
    play: "Play",
    stop: "Stop",
    previous: "Previous",
    next: "Next",
    now_playing: "Now playing",
    full_screen: "Full screen",
    window_again: "Leave full screen",
    subtitles: "Subtitles",
    subs_off: "None",
    volume: "Volume",
    other_player: "Open in another player",
    buffering: "Waiting for the next part…",
    cannot_play: "Windows cannot play this file here",
    cannot_about: "Another player such as VLC can, also while it downloads.",
    no_player: "No other player was found. VLC is free and plays almost everything.",
    no_sound: "No sound here? Try another player.",
    app: "Thrust",
    ask_title: "Download this file?",
    save_in: "Save in",
    file_name: "File name",
    cannot_pause: "Cannot be paused: this site always starts again",
    head_start: "It already loads while you decide",
    is_here: "It is already here",
    had_before: "You have this file already",
    no_room: "Not enough space on this disk",
    start: "Start",
    start_all: "Start all",
    later: "Later",
    now_instead: "Start now instead",
    in_line: "When its turn comes",
    at_time: "At a time",
    by_hand: "When I say so",
    pc_on: "The computer and Thrust must be on then",
    keep: "Keep for later",
    status: "Status",
    got: "Downloaded",
    pausable: "Can be paused",
    yes: "Yes",
    more_details: "Details",
    fewer_details: "Hide details",
    this_limit: "Limit for this one",
    after_all: "When everything is done",
    knocking: "connecting",
    stuck: "waiting",
    small_window: "Small window",
    close: "Close",
    quality: "Quality",
    page_again: "Open its page again and press Thrust's button on the video. Nothing already downloaded is lost.",
    quality_about: "For videos from web pages, not higher than this",
    best_quality: "Best",
    ask_first: "Ask before a download",
    ask_about: "A small window with size, name and folder",
    ask_never: "Never",
    ask_outside: "From browsers",
    ask_always: "Always",
    small_about: "For downloads that come from a browser",
    small_show: "Show progress in a small window",
    own_folders: "Folders you chose",
    not_moved: "It could not be moved and stays where it was",
    moving: "Moving it…",
};

pub const AR: T = T {
    paste: "الصق رابطاً لتنزيله",
    download: "تنزيل",
    copied_link: "رابط منسوخ",
    all: "الكل",
    downloading: "قيد التنزيل",
    finished: "مكتملة",
    problems: "مشكلات",
    search: "بحث",
    pause_all: "إيقاف الكل",
    resume_all: "استئناف الكل",
    clear_finished: "مسح المكتملة",
    empty_title: "لا توجد تنزيلات بعد",
    empty_body: "الصق رابطاً في الأعلى، أو انسخه من أي مكان وسيلاحظه Thrust عند عودتك.",
    empty_hint: "يعمل Ctrl + V في أي مكان من هذه النافذة",
    nothing_here: "لا شيء هنا",
    connecting: "جارٍ الاتصال…",
    checking: "جارٍ فحص الملف…",
    queued: "في انتظار دوره",
    paused: "متوقف مؤقتاً",
    done: "اكتمل",
    verified: "تم التحقق من البصمة",
    no_resume: "هذا الموقع لا يدعم الاستئناف. أبقِ Thrust مفتوحاً حتى ينتهي.",
    resume: "استئناف",
    pause: "إيقاف مؤقت",
    open: "فتح",
    show_in_folder: "إظهار في المجلد",
    retry: "إعادة المحاولة",
    start_over: "البدء من جديد",
    new_link: "الصق الرابط الجديد هنا",
    continue_: "متابعة",
    copy_link: "نسخ الرابط",
    open_in_browser: "فتح في المتصفح",
    remove: "إزالة من القائمة",
    cancel_delete: "إلغاء وحذف",
    save_page: "حفظ الصفحة على أي حال",
    more: "المزيد",
    saving_to: "الحفظ في",
    change: "تغيير",
    settings: "الإعدادات",
    folder: "مجلد التنزيل",
    at_once: "عدد التنزيلات في وقت واحد",
    connections: "الاتصالات لكل تنزيل",
    auto: "تلقائي",
    speed_limit: "حد السرعة",
    off: "بلا حد",
    appearance: "المظهر",
    system: "النظام",
    light: "فاتح",
    dark: "داكن",
    language: "اللغة",
    resume_on_start: "متابعة التنزيلات غير المكتملة عند فتح Thrust",
    watch_clipboard: "اقتراح الروابط التي أنسخها",
    link_copied: "تم نسخ الرابط",
    already: "موجود في قائمتك",
    not_a_link: "هذا ليس رابط ويب",
    file_missing: "الملف لم يعد موجوداً",
    just_now: "الآن",
    offline: "بانتظار الإنترنت. سيستمر تلقائياً.",
    ask_close: "يوجد تنزيل لا يدعم الاستئناف. إذا أغلقت Thrust الآن فسيبدأ من الصفر في المرة القادمة.",
    close_anyway: "إغلاق على أي حال",
    keep_open: "إبقاء Thrust مفتوحاً",
    closing: "جارٍ حفظ تنزيلاتك…",
    not_saved: "تعذّر حفظ القائمة. تأكد من أن القرص غير ممتلئ.",
    nothing_found: "لا يوجد تنزيل يطابق بحثك",
    start_now: "ابدأ الآن",
    sort: "ترتيب الملفات في مجلدات حسب النوع",
    keep_awake: "إبقاء الجهاز مستيقظاً أثناء التنزيل",
    hours: "تشغيل قائمة الانتظار",
    any_time: "في أي وقت",
    after: "عند اكتمال كل شيء",
    nothing: "لا شيء",
    sleep: "سكون",
    shut_down: "إيقاف التشغيل",
    cancel: "إلغاء",
    browsers: "المتصفحات",
    connect: "ربط المتصفحات",
    show_folder: "إظهار المجلد",
    connect_about: "يتيح لمتصفحات Chrome وEdge وBrave إرسال تنزيلاتها إلى Thrust.",
    connect_steps: "بقيت خطوة. افتح صفحة الإضافات في متصفحك، وفعّل وضع المطوّر، ثم اختر «تحميل إضافة غير مضغوطة» وحدد هذا المجلد.",
    connect_failed: "تعذّر ربط المتصفحات",
    fingerprint: "بصمة الملف من الموقع (SHA-256)، اختياري",
    check: "تحقق",
    not_a_print: "هذه ليست بصمة SHA-256",
    comparing: "جارٍ مقارنة البصمة…",
    print_kept: "سيتم التحقق منها عند اكتمال التنزيل",
    downloads: "التنزيلات",
    history: "السجل",
    video: "فيديو",
    music: "موسيقى",
    archives: "ملفات مضغوطة",
    documents: "مستندات",
    images: "صور",
    programs: "برامج",
    discs: "صور أقراص",
    quiet: "كل شيء هادئ",
    name: "الاسم",
    progress: "التقدم",
    speed: "السرعة",
    size: "الحجم",
    time_left: "الوقت المتبقي",
    source: "المصدر",
    problem_one: "يحتاج إليك",
    paused_short: "متوقف",
    waits: "ينتظر",
    connections_short: "الاتصالات",
    history_empty: "ستظهر التنزيلات المكتملة هنا",
    search_history: "بحث في السجل",
    clear_history: "مسح السجل",
    files_stay: "تبقى ملفاتك في مكانها.",
    again: "تنزيل مرة أخرى",
    general: "عام",
    connection: "الاتصال",
    schedule: "الجدولة",
    sort_about: "Video وMusic وDocuments وغيرها",
    watch_about: "لا يبدأ شيء دون ضغطة منك",
    connections_about: "التلقائي يستخدم ما يفيد فعلاً فقط",
    limit_about: "لكل التنزيلات معاً",
    hours_about: "ما تبدؤه بيدك لا ينتظر",
    after_about: "لهذه المرة فقط، مع دقيقة لإلغائه",
    template: "القالب",
    mode: "فاتح أو داكن",
    colors: "الألوان",
    own_colors: "ألوانك الخاصة",
    c_main: "الأساسي",
    c_second: "الثانوي",
    c_problem: "المشكلات",
    c_back: "الخلفية",
    c_panel: "اللوحات",
    c_text: "النص",
    color_about: "اكتبه بأي طريقة: ‎#39FF88‎ أو ‎rgb()‎ أو ‎hsl()‎ أو ‎cmyk()‎ أو اسم مثل ‎tomato‎.",
    color_wrong: "هذا ليس لوناً بعد",
    color_reset: "العودة إلى لون السمة",
    dots: "النقاط الحية",
    dots_about: "تستريح عندما تكون النافذة في الخلفية",
    full: "كاملة",
    calm: "هادئة",
    off_dots: "إيقاف",
    shape: "الشكل",
    ring: "حلقة",
    ribbons: "أشرطة",
    blob: "كرة",
    galaxy: "مجرة",
    dust: "غبار",
    arrow: "سهم",
    screen: "شاشة",
    follow: "النقاط تتبع الفأرة",
    glow: "سطوع النقاط",
    zoom: "حجم كل شيء",
    round: "استدارة الزوايا",
    solid: "صلابة اللوحات",
    solid_about: "القيمة الأقل تُظهر النقاط من خلفها",
    dotted: "التقدم على شكل نقاط",
    compact: "قائمة مضغوطة",
    copy_look: "نسخ مظهري",
    paste_look: "استخدام مظهر منسوخ",
    reset_look: "البدء من جديد",
    look_copied: "تم نسخ مظهرك. أرسله لأي شخص لديه Thrust.",
    no_look: "لا يوجد مظهر في الحافظة",
    copied: "تم النسخ",
    torrents: "التورنت",
    searching: "جارٍ البحث عمّن لديه الملف",
    all_files: "اختيار الكل",
    one_file: "يجب أن يبقى ملف واحد مختاراً على الأقل",
    file_is_here: "هذا الملف موجود لديك. احذفه من مجلده.",
    share: "مشاركة",
    sharing: "تجري المشاركة",
    stop_sharing: "إيقاف المشاركة",
    share_stopped: "تغيّرت الملفات، لذلك توقفت مشاركتها",
    share_after: "متابعة مشاركة التورنت المكتمل",
    share_about: "أثناء تنزيل التورنت تُرسل أجزاؤه إلى الآخرين أيضاً. هكذا يعمل التورنت، ويمكنهم رؤية عنوانك على الإنترنت.",
    no: "لا",
    as_much: "بقدر ما أخذت",
    always: "دائماً",
    upload_limit: "حد سرعة الرفع",
    open_port: "السماح للآخرين بالاتصال بي",
    open_port_about: "يفيد عندما يكون الملف لدى قلّة. يطلب Thrust من الموجّه فتح منفذ، وقد يسألك ويندوز مرة واحدة. يعمل من التشغيل القادم.",
    magnets: "فتح روابط المغناطيس في Thrust",
    magnets_about: "وملفات التورنت أيضاً. قد يسألك ويندوز مرة واحدة عن البرنامج المفضّل.",
    magnets_ours: "روابط المغناطيس تُفتح في Thrust الآن",
    set_up: "إعداد",
    pick_torrent: "فتح ملف تورنت",
    pick_about: "يمكنك أيضاً إفلاته على النافذة، أو لصق رابط مغناطيس.",
    bad_torrent: "لا يمكن قراءة ملف التورنت هذا",
    given: "أُرسل إلى الآخرين",
    look_for: "ابحث عن أفلام أو موسيقى أو كتب أو برامج…",
    look_title: "اعثر على تورنت مجاني وعام",
    look_about: "يبحث Thrust في أرشيف الإنترنت وAcademic Torrents وFOSS Torrents.",
    look_own: "أضف مصادرك الخاصة من الإعدادات ثم التورنت.",
    look_fair: "نزّل فقط ما يُسمح لك بتنزيله.",
    looking: "جارٍ البحث…",
    books: "كتب",
    data: "بيانات",
    others: "أخرى",
    sort_by: "الترتيب:",
    best: "الأفضل",
    people: "المشاركون",
    nobody: "لا أحد يشاركه الآن",
    on_web: "متاح دائماً",
    in_list: "في قائمتك",
    taken: "أُضيف إلى تنزيلاتك",
    no_sources: "فعّل مصدر بحث أولاً من الإعدادات ثم التورنت",
    sources: "مصادر البحث",
    archive_about: "أفلام وموسيقى وكتب وبرامج. تُرسل كلمات بحثك إلى archive.org.",
    academic_about: "بيانات وأبحاث ودورات. يجري البحث على هذا الحاسوب.",
    free_about: "لينكس وبرامج حرة أخرى. يجري البحث على هذا الحاسوب.",
    own_title: "أضف مصدراً خاصاً بك",
    own_about: "أي عنوان يدعم Torznab، مثل Jackett أو Prowlarr. يتحقق منه Thrust أولاً.",
    own_name: "الاسم",
    own_url: "العنوان",
    own_key: "المفتاح",
    own_added: "المصدر يعمل وتمت إضافته",
    add: "إضافة",
    from_web: "من خادم ويب",
    leave_out: "المتابعة بدونها",
    play: "تشغيل",
    stop: "إيقاف",
    previous: "السابق",
    next: "التالي",
    now_playing: "قيد التشغيل",
    full_screen: "ملء الشاشة",
    window_again: "إنهاء ملء الشاشة",
    subtitles: "الترجمة",
    subs_off: "بدون",
    volume: "الصوت",
    other_player: "فتح في مشغّل آخر",
    buffering: "بانتظار الجزء التالي…",
    cannot_play: "لا يستطيع ويندوز تشغيل هذا الملف هنا",
    cannot_about: "يستطيع ذلك مشغّل آخر مثل VLC، حتى أثناء التنزيل.",
    no_player: "لم يُعثر على مشغّل آخر. برنامج VLC مجاني ويشغّل كل شيء تقريباً.",
    no_sound: "لا يوجد صوت؟ جرّب مشغّلاً آخر.",
    app: "Thrust",
    ask_title: "تنزيل هذا الملف؟",
    save_in: "الحفظ في",
    file_name: "اسم الملف",
    cannot_pause: "لا يمكن إيقافه: هذا الموقع يبدأ من جديد دائماً",
    head_start: "يُنزَّل الآن بينما تقرّر",
    is_here: "اكتمل تنزيله",
    had_before: "لديك هذا الملف من قبل",
    no_room: "لا توجد مساحة كافية على هذا القرص",
    start: "ابدأ",
    start_all: "ابدأ الكل",
    later: "لاحقاً",
    now_instead: "ابدأ الآن بدلاً من ذلك",
    in_line: "حين يأتي دوره",
    at_time: "في وقت محدد",
    by_hand: "حين أطلب ذلك",
    pc_on: "يجب أن يكون الحاسوب وThrust يعملان حينها",
    keep: "احفظه لوقت لاحق",
    status: "الحالة",
    got: "تم تنزيل",
    pausable: "يقبل الإيقاف المؤقت",
    yes: "نعم",
    more_details: "التفاصيل",
    fewer_details: "إخفاء التفاصيل",
    this_limit: "حد هذا التنزيل",
    after_all: "عند انتهاء كل شيء",
    knocking: "يتصل",
    stuck: "ينتظر",
    small_window: "نافذة صغيرة",
    close: "إغلاق",
    quality: "الجودة",
    page_again: "افتح صفحته مرة أخرى واضغط زر Thrust على الفيديو. لن تفقد ما نُزّل.",
    quality_about: "لفيديوهات صفحات الويب، لا تتجاوز هذه الجودة",
    best_quality: "الأفضل",
    ask_first: "السؤال قبل التنزيل",
    ask_about: "نافذة صغيرة فيها الحجم والاسم والمجلد",
    ask_never: "أبداً",
    ask_outside: "من المتصفحات",
    ask_always: "دائماً",
    small_about: "للتنزيلات القادمة من المتصفح",
    small_show: "عرض التقدم في نافذة صغيرة",
    own_folders: "مجلدات اخترتها",
    not_moved: "تعذّر نقله، وبقي في مكانه",
    moving: "جارٍ نقله…",
};

pub fn t(l: Lang) -> &'static T {
    match l {
        Lang::En => &EN,
        Lang::Ar => &AR,
    }
}

/// The word between "1.2 GB" and "6.0 GB".
pub fn of(l: Lang) -> &'static str {
    match l {
        Lang::En => "of",
        Lang::Ar => "من",
    }
}

/// What the installer may have to say, see `install.rs`.
#[cfg(windows)]
pub enum Says {
    Failed(String),
    Remove,
    Busy,
    Removed,
}

#[cfg(windows)]
pub fn says(l: Lang, s: &Says) -> String {
    match (l, s) {
        (Lang::En, Says::Failed(why)) => format!("Thrust could not be installed.\n\n{why}"),
        (Lang::Ar, Says::Failed(why)) => format!("لم يتم تثبيت Thrust.\n\n{why}"),
        (Lang::En, Says::Remove) => "Thrust will be removed. The files you downloaded stay.\n\n\
            Keep the list, the history and the settings, in case you come back?\n\n\
            Yes: keep them\nNo: delete them too\nCancel: do not remove Thrust"
            .into(),
        (Lang::Ar, Says::Remove) => "ستتم إزالة Thrust، وتبقى الملفات التي نزّلتها.\n\n\
            هل تريد الاحتفاظ بالقائمة والسجل والإعدادات لاستخدامها لاحقاً؟\n\n\
            نعم: الاحتفاظ بها\nلا: حذفها أيضاً\nإلغاء الأمر: عدم إزالة Thrust"
            .into(),
        (Lang::En, Says::Busy) => "Thrust is still open, with a download that could not be \
            continued later. Wait for it or close Thrust yourself, then try again."
            .into(),
        (Lang::Ar, Says::Busy) => "ما زال Thrust مفتوحاً، وفيه تنزيل لا يمكن متابعته لاحقاً. \
            انتظر اكتماله أو أغلق Thrust بنفسك، ثم حاول من جديد."
            .into(),
        (Lang::En, Says::Removed) => "Thrust was removed.".into(),
        (Lang::Ar, Says::Removed) => "تمت إزالة Thrust.".into(),
    }
}

pub fn added(l: Lang, n: usize) -> String {
    match (l, n) {
        (Lang::En, n) => format!("{n} downloads added"),
        (Lang::Ar, 2) => "أضيف تنزيلان".into(),
        (Lang::Ar, 3..=10) => format!("أضيفت {n} تنزيلات"),
        (Lang::Ar, n) => format!("أضيف {n} تنزيلاً"),
    }
}

pub fn left(l: Lang, secs: u64) -> String {
    let (n, en, ar) = match secs {
        0..60 => (secs.max(1), "sec", "ث"),
        60..3600 => (secs.div_ceil(60), "min", "د"),
        _ => (secs / 3600, "h", "س"),
    };
    let extra = if secs >= 3600 {
        format!(" {}", (secs % 3600) / 60)
    } else {
        String::new()
    };
    match l {
        Lang::En => {
            let extra = if extra.is_empty() {
                extra
            } else {
                format!("{extra} min")
            };
            format!("{n} {en}{extra} left")
        }
        Lang::Ar => {
            let extra = if extra.is_empty() {
                extra
            } else {
                format!("{extra} د")
            };
            format!("متبقٍ {n} {ar}{extra}")
        }
    }
}

pub fn conns(l: Lang, n: usize) -> String {
    match (l, n) {
        (Lang::En, 1) => "1 connection".into(),
        (Lang::En, n) => format!("{n} connections"),
        (Lang::Ar, 1) => "اتصال واحد".into(),
        (Lang::Ar, 2) => "اتصالان".into(),
        (Lang::Ar, 3..=10) => format!("{n} اتصالات"),
        (Lang::Ar, n) => format!("{n} اتصالاً"),
    }
}

/// People a torrent is exchanged with right now.
pub fn people(l: Lang, n: usize) -> String {
    match (l, n) {
        (Lang::En, 1) => "1 person".into(),
        (Lang::En, n) => format!("{n} people"),
        (Lang::Ar, 1) => "شخص واحد".into(),
        (Lang::Ar, 2) => "شخصان".into(),
        (Lang::Ar, 3..=10) => format!("{n} أشخاص"),
        (Lang::Ar, n) => format!("{n} شخصاً"),
    }
}

pub fn sharing_now(l: Lang, n: usize) -> String {
    match l {
        Lang::En => format!("{} sharing", people(l, n)),
        Lang::Ar => format!("يشاركه {}", people(l, n)),
    }
}

/// Files of a torrent that changed at their source.
pub fn lost(l: Lang, n: usize) -> String {
    match (l, n) {
        (Lang::En, 1) => "One file was changed at its source and cannot be completed".into(),
        (Lang::En, n) => format!("{n} files were changed at their source and cannot be completed"),
        (Lang::Ar, 1) => "تغيّر ملف واحد في مصدره ولا يمكن إكماله".into(),
        (Lang::Ar, 2) => "تغيّر ملفان في مصدرهما ولا يمكن إكمالهما".into(),
        (Lang::Ar, 3..=10) => format!("تغيّرت {n} ملفات في مصدرها ولا يمكن إكمالها"),
        (Lang::Ar, n) => format!("تغيّر {n} ملفاً في مصدرها ولا يمكن إكمالها"),
    }
}

/// Why a search source gave nothing. The second part is the error's code.
pub fn source_problem(l: Lang, e: &thrust::Error) -> (&'static str, &'static str) {
    use thrust::Error::*;
    let words = match (l, e) {
        (Lang::En, LoginRequired | Refused(_)) => "The source does not accept the key",
        (Lang::Ar, LoginRequired | Refused(_)) => "لا يقبل المصدر هذا المفتاح",
        (Lang::En, Unreachable(_)) => "The source cannot be reached right now",
        (Lang::Ar, Unreachable(_)) => "يتعذّر الوصول إلى المصدر الآن",
        (Lang::En, ServerTrouble(_)) => "The source has a problem. Try again later.",
        (Lang::Ar, ServerTrouble(_)) => "يواجه المصدر مشكلة. حاول لاحقاً.",
        (Lang::En, _) => "This address does not answer like a search source",
        (Lang::Ar, _) => "لا يجيب هذا العنوان كمصدر بحث",
    };
    (words, e.code())
}

pub fn files_of(l: Lang, chosen: usize, all: usize) -> String {
    match l {
        Lang::En if chosen == all => format!("{all} files"),
        Lang::En => format!("{chosen} of {all} files"),
        Lang::Ar if chosen == all => match all {
            2 => "ملفان".into(),
            3..=10 => format!("{all} ملفات"),
            _ => format!("{all} ملفاً"),
        },
        Lang::Ar => format!("{chosen} من {all} من الملفات"),
    }
}

pub fn gave(l: Lang, size: &str) -> String {
    match l {
        Lang::En => format!("{size} given"),
        Lang::Ar => format!("أُرسل {size}"),
    }
}

pub fn waiting_net(l: Lang, safe: &str) -> String {
    match l {
        Lang::En => format!("Waiting for the internet. {safe} is safe and it continues by itself."),
        // The marks keep "1.2 GB" in its own order inside Arabic text.
        Lang::Ar => format!("بانتظار الإنترنت. \u{2066}{safe}\u{2069} محفوظة وسيستمر تلقائياً."),
    }
}

pub fn active_line(l: Lang, running: usize, queued: usize) -> String {
    match l {
        Lang::En => match queued {
            0 => format!("{running} downloading"),
            q => format!("{running} downloading · {q} waiting"),
        },
        Lang::Ar => match queued {
            0 => format!("{running} قيد التنزيل"),
            q => format!("{running} قيد التنزيل · {q} في الانتظار"),
        },
    }
}

pub fn ago(l: Lang, secs: u64) -> String {
    match (l, secs) {
        (_, 0..60) => t(l).just_now.into(),
        (Lang::En, 60..3600) => format!("{} min ago", secs / 60),
        (Lang::Ar, 60..3600) => format!("قبل {} د", secs / 60),
        (Lang::En, 3600..86400) => format!("{} h ago", secs / 3600),
        (Lang::Ar, 3600..86400) => format!("قبل {} س", secs / 3600),
        (Lang::En, 86400..172800) => "yesterday".into(),
        (Lang::Ar, 86400..172800) => "أمس".into(),
        (Lang::En, _) => format!("{} days ago", secs / 86400),
        (Lang::Ar, _) => format!("قبل {} يوم", secs / 86400),
    }
}

/// "Starts at 02:00"
pub fn starts_at(l: Lang, at: u64) -> String {
    let (clock, today) = crate::system::clock(at);
    match (l, today) {
        (Lang::En, true) => format!("Starts today at {clock}"),
        (Lang::En, false) => format!("Starts tomorrow at {clock}"),
        (Lang::Ar, true) => format!("يبدأ اليوم في {clock}"),
        (Lang::Ar, false) => format!("يبدأ غداً في {clock}"),
    }
}

/// "Always save videos here"
pub fn always_here(l: Lang, kind: &str) -> String {
    match l {
        Lang::En => format!("Always save here: {kind}"),
        Lang::Ar => format!("احفظ هنا دائماً: {kind}"),
    }
}

pub fn free(l: Lang, size: &str) -> String {
    match l {
        Lang::En => format!("{size} free"),
        Lang::Ar => format!("{size} متاحة"),
    }
}

pub fn more_waiting(l: Lang, n: usize) -> String {
    match (l, n) {
        (Lang::En, n) => format!("{n} more"),
        (Lang::Ar, 1) => "وواحد آخر".into(),
        (Lang::Ar, 2) => "واثنان آخران".into(),
        (Lang::Ar, n) => format!("و{n} أخرى"),
    }
}

pub fn need_you(l: Lang, n: usize) -> String {
    match (l, n) {
        (Lang::En, 1) => "One download needs you".into(),
        (Lang::En, n) => format!("{n} downloads need you"),
        (Lang::Ar, 1) => "تنزيل واحد يحتاج إليك".into(),
        (Lang::Ar, 2) => "تنزيلان يحتاجان إليك".into(),
        (Lang::Ar, n) => format!("{n} تنزيلات تحتاج إليك"),
    }
}

pub fn in_a_month(l: Lang, files: usize) -> String {
    match l {
        Lang::En => format!("in the last 30 days, {files} files"),
        Lang::Ar => format!("في آخر 30 يوماً، عدد الملفات {files}"),
    }
}

/// "14:05", on the clock on the wall.
pub fn clock(at: u64) -> String {
    when(at, "%H:%M")
}

/// The heading of a day in the history.
pub fn day(l: Lang, ago: i64, at: u64) -> String {
    match (l, ago) {
        (Lang::En, 0) => "Today".into(),
        (Lang::En, 1) => "Yesterday".into(),
        (Lang::Ar, 0) => "اليوم".into(),
        (Lang::Ar, 1) => "أمس".into(),
        _ => when(at, "%Y-%m-%d"),
    }
}

fn when(at: u64, how: &str) -> String {
    use chrono::TimeZone;
    let t = chrono::Local.timestamp_opt(at as i64, 0).single();
    t.map_or(String::new(), |t| t.format(how).to_string())
}

pub fn waits_until(l: Lang, hour: u8) -> String {
    match l {
        Lang::En => format!("Waits until {hour:02}:00"),
        Lang::Ar => format!("ينتظر حتى \u{2066}{hour:02}:00\u{2069}"),
    }
}

/// The strip before the computer sleeps or shuts down.
pub fn soon(l: Lang, sleep: bool, secs: u8) -> String {
    match (l, sleep) {
        (Lang::En, true) => format!("Everything is finished. The computer sleeps in {secs} s."),
        (Lang::En, false) => {
            format!("Everything is finished. The computer shuts down in {secs} s.")
        }
        (Lang::Ar, true) => format!("اكتمل كل شيء. سيدخل الجهاز في السكون بعد {secs} ث."),
        (Lang::Ar, false) => format!("اكتمل كل شيء. سيتوقف الجهاز عن العمل بعد {secs} ث."),
    }
}

/// Error title and fix, by the engine's stable error code. The engine's own
/// fixes talk about the command line, so the window has others.
pub fn problem(l: Lang, code: &str, english: &str) -> (String, String) {
    if l == Lang::En {
        let fix = match code {
            "invalid_url" => "Copy the link again. It should start with http:// or https://.",
            "link_expired" => {
                "Open the page you got it from, copy the new link and paste it here. Nothing already downloaded is lost."
            }
            "not_found" => "Check the link, or look for the file on the site again.",
            "refused" => "Open the link in your browser to see what the site wants.",
            "login_required" => {
                "Sign in on the site in your browser, then copy the download link from there."
            }
            "got_web_page" => "The site may want you to sign in or press a download button.",
            "file_changed" => {
                "The old parts cannot be mixed with the new file. Start over to get the new one."
            }
            "hash_mismatch" => "Do not open the file. Start over, or try another source.",
            "disk_full" => "Free some space or choose another folder, then try again.",
            "disk" => {
                "Check that the folder exists and that you can save files in it, then try again."
            }
            "unreachable" => "Check your internet connection and the link, then try again.",
            "server_trouble" => "The site has a problem. Wait a little, then try again.",
            "bad_server" => "Try again. If it keeps happening, look for the file on another site.",
            "already_running" => "Use the window that is already downloading it.",
            "bad_torrent" => "Look for another torrent of the same file.",
            "protected" => {
                "Thrust does not save copy-protected videos (DRM). Watch it on its own site."
            }
            "live_stream" => "Wait until the broadcast is over, then try again.",
            "bad_stream" => "Choose another quality, or look for the video on another site.",
            _ => "Start over to download it again from its link.",
        };
        return (english.to_string(), fix.to_string());
    }
    let (a, b) = match code {
        "invalid_url" => (
            "هذا ليس رابط ويب صالحاً",
            "انسخ الرابط مرة أخرى. يجب أن يبدأ بـ http:// أو https://.",
        ),
        "link_expired" => (
            "انتهت صلاحية رابط التنزيل",
            "افتح الصفحة التي حصلت منها عليه، وانسخ الرابط الجديد والصقه هنا. لن تفقد ما نُزّل.",
        ),
        "not_found" => (
            "الملف غير موجود على الخادم",
            "تحقق من الرابط، أو ابحث عن الملف في الموقع مرة أخرى.",
        ),
        "refused" => (
            "رفض الخادم التنزيل",
            "افتح الرابط في متصفحك لترى ما يطلبه الموقع.",
        ),
        "login_required" => (
            "يحتاج هذا الموقع إلى تسجيل الدخول أولاً",
            "سجّل الدخول في متصفحك، ثم ابدأ التنزيل من هناك.",
        ),
        "got_web_page" => (
            "الرابط يؤدي إلى صفحة ويب وليس إلى ملف",
            "قد يطلب الموقع تسجيل الدخول أو الضغط على زر التنزيل.",
        ),
        "file_changed" => (
            "تغيّر الملف على الخادم منذ بدء التنزيل",
            "لا يمكن خلط الأجزاء القديمة بالملف الجديد. ابدأ من جديد.",
        ),
        "hash_mismatch" => (
            "الملف المكتمل لا يطابق بصمته المنشورة",
            "لا تفتح الملف. ابدأ من جديد أو جرّب مصدراً آخر.",
        ),
        "disk_full" => (
            "لا توجد مساحة كافية",
            "أفرغ بعض المساحة أو اختر مجلداً آخر، ثم استأنف.",
        ),
        "disk" => (
            "تعذّرت الكتابة على القرص",
            "تأكد من وجود المجلد وأنه يمكنك الحفظ فيه، ثم استأنف.",
        ),
        "unreachable" => (
            "تعذّر الوصول إلى الخادم",
            "تحقق من اتصالك بالإنترنت ومن الرابط، ثم حاول مرة أخرى.",
        ),
        "server_trouble" => ("الخادم يواجه مشكلة", "انتظر قليلاً ثم استأنف."),
        "protected" => (
            "هذا الفيديو محمي من ناشره",
            "لا يحفظ Thrust مقاطع الفيديو المحمية من النسخ (DRM). شاهده في موقعه.",
        ),
        "live_stream" => (
            "هذا بث مباشر لم ينتهِ بعد",
            "انتظر حتى ينتهي البث، ثم حاول مرة أخرى.",
        ),
        "bad_stream" => (
            "لا يمكن حفظ هذا الفيديو",
            "اختر جودة أخرى، أو ابحث عن الفيديو في موقع آخر.",
        ),
        "bad_server" => ("أرسل الخادم بيانات غير صحيحة", "استأنف للمحاولة مرة أخرى."),
        "already_running" => (
            "هذا الملف قيد التنزيل في نافذة أخرى",
            "استخدم النافذة التي تنزّله حالياً.",
        ),
        "bad_torrent" => (
            "لا يمكن استخدام هذا التورنت",
            "ابحث عن تورنت آخر للملف نفسه.",
        ),
        "nothing_to_resume" => ("لا يوجد شيء للاستئناف", "ابدأ التنزيل من رابطه مرة أخرى."),
        _ => return (english.to_string(), "حاول مرة أخرى.".into()),
    };
    (a.into(), b.into())
}
