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
    pub theme_tip: &'static str,
    pub lang_tip: &'static str,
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
    empty_body: "Paste a link above, or copy one anywhere. Wasl notices it when you come back.",
    empty_hint: "Ctrl + V works anywhere in this window",
    nothing_here: "Nothing here",
    connecting: "Connecting…",
    checking: "Checking the file…",
    queued: "Waiting for a free slot",
    paused: "Paused",
    done: "Finished",
    verified: "Fingerprint checked",
    no_resume: "This site cannot resume. Keep Wasl open until it finishes.",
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
    resume_on_start: "Continue unfinished downloads when Wasl opens",
    watch_clipboard: "Offer links I copy",
    link_copied: "Link copied",
    already: "Already in your list",
    not_a_link: "That is not a web link",
    file_missing: "The file is no longer there",
    just_now: "just now",
    theme_tip: "Light or dark",
    lang_tip: "العربية",
    offline: "Waiting for the internet. It continues by itself.",
    ask_close: "A download here cannot resume. If you close Wasl now, it starts from zero next time.",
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
    connect_about: "Lets Chrome, Edge and Brave hand their downloads to Wasl.",
    connect_steps: "Almost done. In your browser, open the Extensions page, turn on Developer mode, choose \"Load unpacked\" and pick this folder.",
    connect_failed: "Could not connect the browsers",
    fingerprint: "Fingerprint from the site (SHA-256), optional",
    check: "Check",
    not_a_print: "That is not a SHA-256 fingerprint",
    comparing: "Comparing the fingerprint…",
    print_kept: "It will be checked when the download is finished",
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
    empty_body: "الصق رابطاً في الأعلى، أو انسخه من أي مكان وسيلاحظه وصل عند عودتك.",
    empty_hint: "يعمل Ctrl + V في أي مكان من هذه النافذة",
    nothing_here: "لا شيء هنا",
    connecting: "جارٍ الاتصال…",
    checking: "جارٍ فحص الملف…",
    queued: "في انتظار دوره",
    paused: "متوقف مؤقتاً",
    done: "اكتمل",
    verified: "تم التحقق من البصمة",
    no_resume: "هذا الموقع لا يدعم الاستئناف. أبقِ وصل مفتوحاً حتى ينتهي.",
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
    resume_on_start: "متابعة التنزيلات غير المكتملة عند فتح وصل",
    watch_clipboard: "اقتراح الروابط التي أنسخها",
    link_copied: "تم نسخ الرابط",
    already: "موجود في قائمتك",
    not_a_link: "هذا ليس رابط ويب",
    file_missing: "الملف لم يعد موجوداً",
    just_now: "الآن",
    theme_tip: "فاتح أو داكن",
    lang_tip: "English",
    offline: "بانتظار الإنترنت. سيستمر تلقائياً.",
    ask_close: "يوجد تنزيل لا يدعم الاستئناف. إذا أغلقت وصل الآن فسيبدأ من الصفر في المرة القادمة.",
    close_anyway: "إغلاق على أي حال",
    keep_open: "إبقاء وصل مفتوحاً",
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
    connect_about: "يتيح لمتصفحات Chrome وEdge وBrave إرسال تنزيلاتها إلى وصل.",
    connect_steps: "بقيت خطوة. افتح صفحة الإضافات في متصفحك، وفعّل وضع المطوّر، ثم اختر «تحميل إضافة غير مضغوطة» وحدد هذا المجلد.",
    connect_failed: "تعذّر ربط المتصفحات",
    fingerprint: "بصمة الملف من الموقع (SHA-256)، اختياري",
    check: "تحقق",
    not_a_print: "هذه ليست بصمة SHA-256",
    comparing: "جارٍ مقارنة البصمة…",
    print_kept: "سيتم التحقق منها عند اكتمال التنزيل",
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
        "bad_server" => ("أرسل الخادم بيانات غير صحيحة", "استأنف للمحاولة مرة أخرى."),
        "already_running" => (
            "هذا الملف قيد التنزيل في نافذة أخرى",
            "استخدم النافذة التي تنزّله حالياً.",
        ),
        "nothing_to_resume" => ("لا يوجد شيء للاستئناف", "ابدأ التنزيل من رابطه مرة أخرى."),
        _ => return (english.to_string(), "حاول مرة أخرى.".into()),
    };
    (a.into(), b.into())
}
