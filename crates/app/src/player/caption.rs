//! Subtitles of the film that plays: those of its torrent, those that lie beside the film,
//! a file of the person, and those from OpenSubtitles.com (`thrust::subs`). That site is
//! asked only on a press, or if the person has switched it on.

use crate::player::tune;
use crate::player::{self, Line, Player, read_subtitles};
use crate::ui::field::field;
use crate::ui::style::{self, Kind, MEDIUM, SEMIBOLD, icon, line, start};
use crate::ui::view::{El, Kit, act, shorten, wide};
use crate::{App, Msg, i18n};
use iced::widget::{button, checkbox, column, container, scrollable, text, text_input};
use iced::{Fill, Task};
use std::path::{Path, PathBuf};
use std::time::Duration;
use thrust::play::From;
use thrust::subs::{self, Found, Site, Taken, Title, Why};

/// No file of subtitles is larger.
const LARGEST: u64 = 8 << 20;
/// Languages to choose from, as they call themselves.
const LANGUAGES: [(&str, &str); 6] = [
    ("ar", "العربية"),
    ("en", "English"),
    ("fr", "Français"),
    ("es", "Español"),
    ("de", "Deutsch"),
    ("tr", "Türkçe"),
];
/// A key that comes with the program, if whoever builds it has one. It can be read by
/// anybody, so it may open nothing but the search for subtitles.
const OURS: Option<&str> = option_env!("THRUST_SUBS_KEY");

/// What is remembered for all films.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Wishes {
    pub key: String,
    /// The first one is liked best. Empty: the language of the window, then English.
    pub languages: Vec<String>,
    /// Look for them if a film has none.
    pub auto: bool,
    /// Percent.
    pub size: u16,
}

impl Default for Wishes {
    fn default() -> Self {
        Wishes {
            key: String::new(),
            languages: vec![],
            auto: false,
            size: 100,
        }
    }
}

impl Wishes {
    fn key(&self) -> Option<&str> {
        let own = Some(self.key.as_str()).filter(|k| !k.is_empty());
        own.or(OURS)
    }
    fn languages(&self, rtl: bool) -> Vec<String> {
        if !self.languages.is_empty() {
            return self.languages.clone();
        }
        let all: &[&str] = if rtl { &["ar", "en"] } else { &["en"] };
        all.iter().map(|s| s.to_string()).collect()
    }
}

#[derive(Default)]
pub struct Captions {
    pub open: bool,
    /// Seconds. More than nothing: they come later.
    pub delay: f64,
    /// Those that are not in the torrent: name and lines.
    pub own: Vec<(String, Vec<Line>)>,
    pub on: Option<usize>,
    found: Vec<Found>,
    busy: bool,
    said: Option<String>,
    /// A key that is being typed.
    key: String,
}

#[derive(Clone, Debug)]
pub enum Do {
    Show,
    Delay(f64),
    Size(i16),
    Own(usize),
    Pick,
    /// Files that were chosen or dropped.
    Files(Vec<PathBuf>),
    Key(String),
    KeepKey,
    OtherKey,
    GetKey,
    Language(&'static str),
    Auto(bool),
    /// `true`: the person has not pressed anything now.
    Find(bool),
    Found(String, bool, Result<Vec<Found>, Why>),
    Take(usize),
    Took(String, Found, Result<Taken, Why>),
}

/// Is this a file with subtitles?
pub fn is_one(p: &Path) -> bool {
    let e = thrust::filename::extension(&p.to_string_lossy());
    matches!(e.as_str(), "srt" | "vtt")
}

fn name_of(p: &Path) -> String {
    let n = p.file_name().unwrap_or_default();
    n.to_string_lossy().into_owned()
}

fn read(p: &Path) -> Option<(String, Vec<Line>)> {
    let small = std::fs::metadata(p).is_ok_and(|m| m.len() <= LARGEST);
    let lines = read_subtitles(&small.then(|| std::fs::read(p).ok()).flatten()?);
    (!lines.is_empty()).then(|| (name_of(p), lines))
}

/// "Film.srt" and "Film.ar.srt" beside "Film.mkv".
fn beside(film: &Path) -> Vec<(String, Vec<Line>)> {
    let Some(stem) = film.file_stem().map(|s| s.to_string_lossy().to_lowercase()) else {
        return vec![];
    };
    let all = film.parent().and_then(|d| std::fs::read_dir(d).ok());
    let ours = |p: &PathBuf| {
        let n = name_of(p).to_lowercase();
        let rest = n.strip_prefix(&stem).is_some_and(|r| r.starts_with('.'));
        rest && is_one(p)
    };
    let mut all: Vec<PathBuf> = all
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(ours)
        .collect();
    all.sort();
    all.iter().take(12).filter_map(|p| read(p)).collect()
}

impl Captions {
    fn add(&mut self, one: (String, Vec<Line>)) -> usize {
        self.own.retain(|o| o.0 != one.0);
        self.own.push(one);
        self.own.len() - 1
    }
}

impl App {
    /// The film itself, if all of it is on this disk.
    fn film_file(&self) -> Option<PathBuf> {
        let p = self.player.as_ref()?;
        match player::bytes(self, p, p.file) {
            From::File(f) => Some(f),
            _ => None,
        }
    }

    /// A film begins: what is there already, and a search if it is wished.
    pub fn captions_first(&mut self) -> Task<Msg> {
        let own = self.film_file().map(|f| beside(&f)).unwrap_or_default();
        let like = self.settings.subs.languages(self.rtl());
        let ready = self.settings.subs.auto && self.settings.subs.key().is_some();
        let Some(p) = &mut self.player else {
            return Task::none();
        };
        let nothing = own.is_empty() && p.tracks.is_empty();
        p.captions.own = own;
        // One that lies there in a language of the person is meant to be seen.
        let fits = |n: &str| {
            let l = player::language(n).to_lowercase();
            like.contains(&l) || !n.trim_end_matches(".srt").contains('.')
        };
        if p.track.is_none()
            && let Some(n) = p.captions.own.iter().position(|o| fits(&o.0))
        {
            return self.captions(Do::Own(n));
        }
        match nothing && ready {
            true => Task::done(Msg::Captions(Do::Find(true))),
            false => Task::none(),
        }
    }

    pub fn captions(&mut self, what: Do) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        let rtl = self.rtl();
        let key = self.settings.subs.key().map(str::to_string);
        let film = self.film_file();
        let Some(p) = &mut self.player else {
            return Task::none();
        };
        p.stirred = std::time::Instant::now();
        let on = p.key();
        let c = &mut p.captions;
        match what {
            Do::Show => {
                c.open = !c.open;
                p.tune = false;
            }
            Do::Delay(by) => {
                let d = c.delay + by;
                c.delay = if by == 0.0 {
                    0.0
                } else {
                    (d * 10.0).round() / 10.0
                };
            }
            Do::Size(by) => {
                let s = &mut self.settings.subs.size;
                *s = s.saturating_add_signed(by).clamp(60, 200);
                return self.save();
            }
            Do::Own(n) => {
                if let Some((_, lines)) = c.own.get(n) {
                    p.lines = lines.clone();
                    (c.on, p.track) = (Some(n), None);
                }
            }
            Do::Pick => {
                return Task::future(async move {
                    let all = rfd::AsyncFileDialog::new()
                        .add_filter("SRT, WebVTT", &["srt", "vtt"])
                        .pick_files()
                        .await;
                    let all = all.into_iter().flatten();
                    let all = all.map(|f| f.path().to_path_buf()).collect();
                    Msg::Captions(Do::Files(all))
                });
            }
            Do::Files(all) => {
                let some = !all.is_empty();
                let all: Vec<_> = all.iter().filter_map(|f| read(f)).collect();
                if all.is_empty() {
                    c.said = some.then(|| t.subs_unread.into());
                    return Task::none();
                }
                c.said = None;
                let mut last = 0;
                for one in all {
                    last = c.add(one);
                }
                return self.captions(Do::Own(last));
            }
            Do::Key(k) => c.key = k,
            Do::KeepKey => {
                let k = std::mem::take(&mut c.key).trim().to_string();
                // A key is one word; everything else was pasted by mistake.
                if k.is_empty() || !k.bytes().all(|b| b.is_ascii_graphic()) {
                    return Task::none();
                }
                c.said = None;
                self.settings.subs.key = k;
                return self.save();
            }
            Do::OtherKey => {
                self.settings.subs.key.clear();
                return self.save();
            }
            Do::GetKey => {
                let _ = open::that_detached(subs::KEYS);
            }
            Do::Language(l) => {
                let mut all = self.settings.subs.languages(rtl);
                match all.iter().position(|x| x == l) {
                    Some(n) if all.len() > 1 => drop(all.remove(n)),
                    Some(_) => {}
                    None => all.push(l.into()),
                }
                self.settings.subs.languages = all;
                return self.save();
            }
            Do::Auto(on) => {
                self.settings.subs.auto = on;
                return self.save();
            }
            Do::Find(quiet) => {
                let (Some(key), Some(th), false) = (key, self.theatre.clone(), c.busy) else {
                    return Task::none();
                };
                (c.busy, c.said) = (true, None);
                c.found.clear();
                let like = self.settings.subs.languages(rtl);
                let (film, name, size) = (on, p.name.clone(), p.size);
                return Task::future(async move {
                    // Both ends of the film may still be on their way.
                    let ends = async {
                        let first = th.part(&film, 0, subs::ENDS).await.ok()?;
                        let at = size.checked_sub(subs::ENDS)?;
                        let last = th.part(&film, at, subs::ENDS).await.ok()?;
                        subs::fingerprint(size, &first, &last)
                    };
                    let hash = tokio::time::timeout(Duration::from_secs(12), ends).await;
                    let hash = hash.ok().flatten();
                    let all = match Site::new(&key) {
                        Ok(s) => s.find(hash.as_deref(), &Title::read(&name), &like).await,
                        Err(e) => Err(Why::Site(e.to_string())),
                    };
                    Msg::Captions(Do::Found(film, quiet, all))
                });
            }
            // It belongs to a film that is not on any more.
            Do::Found(film, ..) | Do::Took(film, ..) if film != on => {}
            Do::Found(_, quiet, all) => {
                c.busy = false;
                match all {
                    Ok(all) if all.is_empty() => c.said = Some(t.subs_nothing.into()),
                    Ok(all) => {
                        c.found = all;
                        // By itself only what was made for this very file.
                        if quiet && c.found[0].exact && p.lines.is_empty() {
                            return self.captions(Do::Take(0));
                        }
                    }
                    Err(w) => c.said = Some(said(t, w)),
                }
            }
            Do::Take(n) => {
                let (Some(key), Some(one), false) = (key, c.found.get(n).cloned(), c.busy) else {
                    return Task::none();
                };
                (c.busy, c.said) = (true, None);
                let film = on;
                return Task::future(async move {
                    let r = match Site::new(&key) {
                        Ok(s) => s.take(one.file).await,
                        Err(e) => Err(Why::Site(e.to_string())),
                    };
                    Msg::Captions(Do::Took(film, one, r))
                });
            }
            Do::Took(_, one, r) => {
                c.busy = false;
                let taken = match r {
                    Ok(x) => x,
                    Err(w) => {
                        c.said = Some(said(t, w));
                        return Task::none();
                    }
                };
                let lines = read_subtitles(&taken.bytes);
                if lines.is_empty() {
                    c.said = Some(t.subs_unread.into());
                    return Task::none();
                }
                c.said = taken.left.map(|n| i18n::subs_left(self.settings.lang, n));
                let mut name = format!("{}.{}.srt", shorten(&one.name, 40), one.language);
                // Beside the film, where every player finds it the next time.
                if let Some(f) = film.filter(|f| f.is_file())
                    && let (Some(dir), Some(stem)) = (f.parent(), f.file_stem())
                {
                    let stem = stem.to_string_lossy();
                    let l = thrust::filename::sanitize(&one.language).unwrap_or_default();
                    let (to, _claim) = thrust::storage::claim(dir, &format!("{stem}.{l}.srt"));
                    if std::fs::write(&to, &taken.bytes).is_ok() {
                        name = name_of(&to);
                    }
                }
                let n = c.add((name, lines));
                return self.captions(Do::Own(n));
            }
        }
        Task::none()
    }
}

fn said(t: &i18n::T, w: Why) -> String {
    match w {
        Why::Key => t.subs_bad_key.into(),
        Why::SignIn => t.subs_sign_in.into(),
        Why::Limit(when) if when.is_empty() => t.subs_limit.into(),
        Why::Limit(when) => format!("{} ({when})", t.subs_limit),
        Why::Site(s) => format!("{} ({s})", t.subs_site),
    }
}

pub fn panel<'a>(app: &'a App, k: Kit, p: &'a Player) -> El<'a> {
    let (t, c) = (k.t, &p.captions);
    let wishes = &app.settings.subs;
    let chip = |on: bool, name: String, m: Msg| -> El<'a> {
        let kind = if on { Kind::Chosen } else { Kind::Quiet };
        button(text(name).size(13).font(MEDIUM))
            .padding([6, 9])
            .style(style::button_style(k.p, kind))
            .on_press(m)
            .into()
    };
    let title = |s: &'static str| text(s).size(13).font(SEMIBOLD).color(k.p.muted);
    let quiet = |s: &'a str| wide(k, text(s).size(13).color(k.p.muted));
    let head = line(
        k.rtl,
        vec![
            wide(k, text(t.subtitles).size(16).font(SEMIBOLD)),
            act(k, Kind::Quiet, icon::X, t.shut, Msg::Captions(Do::Show)).into(),
        ],
    );
    let none = p.track.is_none() && c.on.is_none();
    let mut all = vec![chip(none, t.subs_off.into(), Msg::Subtitle(None))];
    for (n, name, _) in &p.tracks {
        let m = Msg::Subtitle(Some(*n));
        all.push(chip(p.track == Some(*n), player::language(name), m));
    }
    for (n, (name, _)) in c.own.iter().enumerate() {
        let m = Msg::Captions(Do::Own(n));
        all.push(chip(c.on == Some(n), shorten(name, 34), m));
    }
    let mut v = column![head].spacing(10);
    v = v.push(tune::rows(k, all, if c.own.is_empty() { 5 } else { 2 }));
    v = v.push(act(
        k,
        Kind::Plain,
        icon::FOLDER_OPEN,
        t.subs_file,
        Msg::Captions(Do::Pick),
    ));
    if !p.lines.is_empty() {
        let by = |s: f64| Msg::Captions(Do::Delay(s));
        let now = format!("{:+.1} s", c.delay);
        v = v.push(title(t.subs_time)).push(line(
            false,
            vec![
                chip(false, "−0.5".into(), by(-0.5)),
                chip(false, "−0.1".into(), by(-0.1)),
                chip(c.delay != 0.0, now, by(0.0)),
                chip(false, "+0.1".into(), by(0.1)),
                chip(false, "+0.5".into(), by(0.5)),
            ],
        ));
        let size = |n| Msg::Captions(Do::Size(n));
        v = v.push(title(t.subs_size)).push(line(
            false,
            vec![
                chip(false, "−".into(), size(-10)),
                text(format!("{}%", wishes.size)).size(13).into(),
                chip(false, "+".into(), size(10)),
            ],
        ));
    }
    v = v.push(title(t.subs_web));
    if wishes.key().is_none() {
        let typed = text_input(t.subs_key, &c.key)
            .on_input(|s| Msg::Captions(Do::Key(s)))
            .on_submit(Msg::Captions(Do::KeepKey))
            .size(13)
            .padding([8, 10])
            .style(style::input_style(k.p));
        let get = act(
            k,
            Kind::Plain,
            icon::EXTERNAL,
            t.subs_get_key,
            Msg::Captions(Do::GetKey),
        );
        let keep = act(
            k,
            Kind::Main,
            icon::CHECK,
            t.save,
            Msg::Captions(Do::KeepKey),
        );
        v = v
            .push(quiet(t.subs_about))
            .push(field(k, &c.key, typed))
            .push(line(k.rtl, vec![keep.into(), get.into()]).spacing(6));
    } else {
        let like = wishes.languages(k.rtl);
        let all = LANGUAGES.iter().map(|(l, name)| {
            let on = like.iter().any(|x| x == l);
            chip(on, name.to_string(), Msg::Captions(Do::Language(l)))
        });
        v = v.push(tune::rows(k, all.collect(), 3));
        let go = act(
            k,
            Kind::Main,
            icon::SEARCH,
            t.subs_find,
            Msg::Captions(Do::Find(false)),
        );
        v = v.push(if c.busy {
            quiet(t.subs_busy)
        } else {
            go.into()
        });
        for (n, f) in c.found.iter().take(15).enumerate() {
            let mut about = vec![f.language.clone()];
            about.extend(f.exact.then(|| t.subs_exact.to_string()));
            about.extend(f.machine.then(|| t.subs_machine.to_string()));
            about.extend(f.sounds.then(|| t.subs_sounds.to_string()));
            let words = column![
                wide(k, text(shorten(&f.name, 38)).size(13).font(MEDIUM)),
                wide(
                    k,
                    text(about.join(" · ")).size(12).color(if f.exact {
                        k.p.accent
                    } else {
                        k.p.muted
                    })
                ),
            ];
            v = v.push(
                button(words.spacing(2))
                    .width(Fill)
                    .padding([7, 9])
                    .style(style::button_style(k.p, Kind::Quiet))
                    .on_press(Msg::Captions(Do::Take(n))),
            );
        }
        let auto = checkbox(wishes.auto)
            .on_toggle(|on| Msg::Captions(Do::Auto(on)))
            .size(17);
        v = v.push(line(k.rtl, vec![auto.into(), quiet(t.subs_auto)]).spacing(8));
        if !wishes.key.is_empty() {
            v = v.push(chip(
                false,
                t.subs_other_key.into(),
                Msg::Captions(Do::OtherKey),
            ));
        }
    }
    if let Some(s) = &c.said {
        v = v.push(wide(k, text(s).size(13).color(k.p.accent)));
    }
    let v = v
        .width(Fill)
        .align_x(start(k.rtl))
        .padding(iced::Padding::new(16.0));
    container(scrollable(v).style(style::scroll_style(k.p)))
        .width(330)
        .max_height(620)
        .style(style::floating(k.p))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_beside_the_film() {
        let d = tempfile::tempdir().unwrap();
        let srt = "1\n00:00:01,000 --> 00:00:02,000\nHi\n";
        for n in [
            "Film.srt",
            "film.AR.srt",
            "Film.2.srt.txt",
            "Filmed.srt",
            "Other.srt",
        ] {
            std::fs::write(d.path().join(n), srt).unwrap();
        }
        std::fs::write(d.path().join("Film.en.srt"), "nothing").unwrap();
        let all = beside(&d.path().join("Film.mkv"));
        let names: Vec<_> = all.iter().map(|a| a.0.as_str()).collect();
        assert_eq!(names.len(), 2, "{names:?}");
        assert!(names.contains(&"Film.srt") && names.contains(&"film.AR.srt"));
        assert!(beside(Path::new("")).is_empty());
    }
}
