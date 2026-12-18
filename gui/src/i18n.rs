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
    pub delete_file: &'static str,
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
    pub close: &'static str,
    pub link_copied: &'static str,
    pub already: &'static str,
    pub not_a_link: &'static str,
    pub file_missing: &'static str,
    pub added_n: &'static str,
    pub just_now: &'static str,
    pub theme_tip: &'static str,
    pub lang_tip: &'static str,
    pub on: &'static str,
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
    delete_file: "Delete file",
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
    close: "Close",
    link_copied: "Link copied",
    already: "Already in your list",
    not_a_link: "That is not a web link",
    file_missing: "The file is no longer there",
    added_n: "downloads added",
    just_now: "just now",
    theme_tip: "Light or dark",
    lang_tip: "العربية",
    on: "On",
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
    delete_file: "حذف الملف",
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
    close: "إغلاق",
    link_copied: "تم نسخ الرابط",
    already: "موجود في قائمتك",
    not_a_link: "هذا ليس رابط ويب",
    file_missing: "الملف لم يعد موجوداً",
    added_n: "تنزيلات أضيفت",
    just_now: "الآن",
    theme_tip: "فاتح أو داكن",
    lang_tip: "English",
    on: "تشغيل",
};

pub fn t(l: Lang) -> &'static T {
    match l {
        Lang::En => &EN,
        Lang::Ar => &AR,
    }
}

pub fn of(l: Lang, a: &str, b: &str) -> String {
    match l {
        Lang::En => format!("{a} of {b}"),
        Lang::Ar => format!("{a} من {b}"),
    }
}

pub fn left(l: Lang, secs: u64) -> String {
    let (n, en, ar) = match secs {
        0..60 => (secs.max(1), "sec", "ث"),
        60..3600 => (secs.div_ceil(60), "min", "د"),
        _ => (secs / 3600, "h", "س"),
    };
    let extra = if secs >= 3600 { format!(" {}", (secs % 3600) / 60) } else { String::new() };
    match l {
        Lang::En => {
            let extra = if extra.is_empty() { extra } else { format!("{extra} min") };
            format!("{n} {en}{extra} left")
        }
        Lang::Ar => {
            let extra = if extra.is_empty() { extra } else { format!("{extra} د") };
            format!("متبقٍ {n} {ar}{extra}")
        }
    }
}

pub fn conns(l: Lang, n: usize) -> String {
    match (l, n) {
        (Lang::En, 1) => "1 connection".into(),
        (Lang::En, n) => format!("{n} connections"),
        (Lang::Ar, 1) => "اتصال واحد".into(),
        (Lang::Ar, n) => format!("{n} اتصالات"),
    }
}

pub fn waiting_net(l: Lang, safe: &str) -> String {
    match l {
        Lang::En => format!("Waiting for the internet. {safe} is safe and it continues by itself."),
        Lang::Ar => format!("بانتظار الإنترنت. {safe} محفوظة وسيستمر تلقائياً."),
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
        (Lang::En, _) => format!("{} days ago", secs / 86400),
        (Lang::Ar, _) => format!("قبل {} يوم", secs / 86400),
    }
}

/// Error title and fix, by the engine's stable error code.
pub fn problem(l: Lang, code: &str, english: &str, fix: &str) -> (String, String) {
    if l == Lang::En {
        return (english.to_string(), fix.to_string());
    }
    let (a, b) = match code {
        "invalid_url" => ("هذا ليس رابط ويب صالحاً", "انسخ الرابط مرة أخرى. يجب أن يبدأ بـ http:// أو https://."),
        "link_expired" => (
            "انتهت صلاحية رابط التنزيل",
            "افتح الصفحة التي حصلت منها عليه، وانسخ الرابط الجديد والصقه هنا. لن تفقد ما نُزّل.",
        ),
        "not_found" => ("الملف غير موجود على الخادم", "تحقق من الرابط، أو ابحث عن الملف في الموقع مرة أخرى."),
        "refused" => ("رفض الخادم التنزيل", "افتح الرابط في متصفحك لترى ما يطلبه الموقع."),
        "login_required" => ("يحتاج هذا الموقع إلى تسجيل الدخول أولاً", "سجّل الدخول في متصفحك، ثم ابدأ التنزيل من هناك."),
        "got_web_page" => ("الرابط يؤدي إلى صفحة ويب وليس إلى ملف", "قد يطلب الموقع تسجيل الدخول أو الضغط على زر التنزيل."),
        "file_changed" => ("تغيّر الملف على الخادم منذ بدء التنزيل", "لا يمكن خلط الأجزاء القديمة بالملف الجديد. ابدأ من جديد."),
        "hash_mismatch" => ("الملف المكتمل لا يطابق بصمته المنشورة", "لا تفتح الملف. ابدأ من جديد أو جرّب مصدراً آخر."),
        "disk_full" => ("لا توجد مساحة كافية", "أفرغ بعض المساحة أو اختر مجلداً آخر، ثم استأنف."),
        "disk" => ("تعذّرت الكتابة على القرص", "تأكد من وجود المجلد وأنه يمكنك الحفظ فيه، ثم استأنف."),
        "unreachable" => ("تعذّر الوصول إلى الخادم", "تحقق من اتصالك بالإنترنت ومن الرابط، ثم حاول مرة أخرى."),
        "server_trouble" => ("الخادم يواجه مشكلة", "انتظر قليلاً ثم استأنف."),
        "bad_server" => ("أرسل الخادم بيانات غير صحيحة", "استأنف للمحاولة مرة أخرى."),
        "already_running" => ("هذا الملف قيد التنزيل في نافذة أخرى", "استخدم النافذة التي تنزّله حالياً."),
        "nothing_to_resume" => ("لا يوجد شيء للاستئناف", "ابدأ التنزيل من رابطه مرة أخرى."),
        _ => return (english.to_string(), fix.to_string()),
    };
    (a.into(), b.into())
}
