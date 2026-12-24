//! Things that came together: one card, that opens and closes.

use super::*;
use crate::system::tray::{Entry, Press};
use crate::ui::style::icon;

impl Desk {
    /// Several things chosen on one page, as the browser sends them.
    fn together(&mut self, folder: &str, names: &[&str]) -> Vec<u64> {
        let from = self.app.list.items.len();
        let items = names.iter().map(|n| bridge::Offer {
            name: n.to_string(),
            folder: folder.into(),
            ..offer(&format!("https://example.com/{n}?{from}"))
        });
        let items = items.collect();
        self.say(Msg::Bridge(Ask::AddMany { items }, Reply::new().0));
        let new = &self.app.list.items[from..];
        new.iter().map(|i| i.id).collect()
    }

    /// Its server has answered: now it has the name it was given.
    fn whole(&mut self, id: u64) {
        let name = self.item(id).title.clone().unwrap();
        self.app.list.get_mut(id).unwrap().name = name;
        self.finishes(id);
    }

    fn group(&self) -> u64 {
        self.app.list.groups.last().unwrap().id
    }
}

const WAVES: [&str; 4] = ["wave.jpg", "gull.jpg", "boat.mp4", "sand.jpg"];

#[test]
fn a_gallery_is_one_card() {
    both(|mut d, t| {
        let l = d.app.settings.lang;
        d.app.height = 1300.0;
        let alone = d.add("notes.pdf");
        let ids = d.together("Sea", &WAVES);
        let g = d.group();
        d.whole(ids[1]);
        d.moves(ids[0], Phase::Downloading, true);
        // Closed: its name, how far it is, and nothing of what is in it.
        assert!(d.shows("Sea") && d.shows("notes.pdf"));
        assert!(d.shows(&i18n::done_of(l, 1, 4)) && !d.shows("002 - gull.jpg"));
        d.picture("group-closed");
        // The name opens it, like everything else on the card.
        d.click("Sea");
        assert!(d.shows("002 - gull.jpg") && d.app.list.group(g).unwrap().open);
        d.picture("group-open");
        let y = |s: &mut Simulator<'_, Msg>, n: &str| s.find(n).unwrap().bounds().y;
        let mut s = d.screen();
        assert!(y(&mut s, "Sea") < y(&mut s, "002 - gull.jpg"));
        drop(s);
        // It stays open after the next start, too.
        let again = store::load(&d.app.home).1;
        assert!(again.groups == d.app.list.groups && again.groups[0].open);
        assert!(again.items.iter().filter(|i| i.group == Some(g)).count() == 4);
        d.click("Sea");
        assert!(!d.shows("002 - gull.jpg"));

        // Its tick is that of all of them, and a part of them has a sign of its own.
        d.mark(g);
        assert_eq!(d.app.marked(), ids);
        d.mark(ids[2]);
        assert_eq!(d.app.marked().len(), 3);
        d.picture("group-ticked");
        d.mark(g);
        assert_eq!(d.app.marked().len(), 4, "from some to all");
        d.mark(g);
        assert!(d.app.marked().is_empty());
        // With Shift, a closed group comes along as a whole, from both sides.
        for (from, to) in [(alone, g), (g, alone)] {
            d.mark(from);
            d.say(Msg::Many(To::Keys(iced::keyboard::Modifiers::SHIFT)));
            d.mark(to);
            assert_eq!(d.app.marked().len(), 5);
            d.say(Msg::Many(To::Keys(Default::default())));
            d.say(Msg::Many(To::Nothing));
        }

        // One button for all that still run, and one for those that need somebody.
        d.say(Msg::Many(To::Act(Act::Pause, Some(g))));
        let state = |d: &Desk, n: usize| d.item(ids[n]).status.clone();
        assert!(state(&d, 0) == Status::Paused && state(&d, 3) == Status::Paused);
        assert!(state(&d, 1) == Status::Finished && d.item(alone).status != Status::Paused);
        d.ends(ids[0], Error::Cancelled);
        d.say(Msg::Many(To::Act(Act::Resume, Some(g))));
        d.ends(ids[0], Error::LinkExpired);
        assert!(d.shows(&i18n::some_need_you(l, 1)));
        d.picture("group-problem");
        d.click(t.retry);
        assert!(!d.shows(&i18n::some_need_you(l, 1)));
    });
}

#[test]
fn the_menu_of_a_group() {
    both(|mut d, t| {
        let l = d.app.settings.lang;
        d.app.height = 1100.0;
        let ids = d.together("Sea", &WAVES);
        let g = d.group();
        ids.iter().for_each(|id| d.whole(*id));
        assert!(d.shows(t.done) && d.shows(t.open_this_folder));
        d.say(Msg::More(g));
        for s in [t.show_files, t.move_to, t.copy_links, t.ungroup, t.delete] {
            assert!(d.shows(s), "{s}");
        }
        d.picture("group-menu");
        d.click(t.show_files);
        assert!(d.app.more.is_none() && d.shows("001 - wave.jpg"));
        // Deleting asks about all of them. What a tab hides is left out.
        d.say(Msg::Many(To::Act(Act::Delete, Some(g))));
        assert!(d.shows(&i18n::delete_question(l, 4, "", 4)));
        d.click(t.keep_it);
        d.say(Msg::Restart(ids[2]));
        d.say(Msg::Show(Filter::Finished));
        d.say(Msg::Many(To::Act(Act::Delete, Some(g))));
        assert_eq!(d.app.many.doomed.len(), 3);
        d.say(Msg::Many(To::No));
        d.say(Msg::Show(Filter::All));
        // Out of the list, but the files stay. One that is left needs no frame.
        d.say(Msg::Many(To::Act(Act::Remove, Some(g))));
        assert!(d.app.list.items.len() == 1 && d.shows(&d.item(ids[2]).name));
        assert!(!d.shows("Sea"));
        d.say(Msg::Remove(ids[2]));
        d.ends(ids[2], Error::Cancelled);
        assert!(d.app.list.groups.is_empty() && d.app.list.items.is_empty());

        let ids = d.together("Sky", &WAVES);
        let g = d.group();
        d.say(Msg::Many(To::Ungroup(g)));
        assert!(d.app.list.groups.is_empty() && d.item(ids[0]).group.is_none());
        assert_eq!(view::rows(&d.app).len(), 4);
    });
}

#[test]
fn looking_for_something_in_a_group() {
    both(|mut d, t| {
        let ids = d.together("Sea", &WAVES);
        ids.iter().for_each(|id| d.whole(*id));
        // It opens by itself, for what was looked for only.
        d.say(Msg::Search("gull".into()));
        assert!(d.shows("Sea") && d.shows("002 - gull.jpg") && !d.shows("001 - wave.jpg"));
        assert!(!d.app.list.groups[0].open, "only for now");
        // Its own name finds all of it.
        d.say(Msg::Search("sea".into()));
        assert!(d.shows("Sea") && view::shown(&d.app).len() == 4);
        d.say(Msg::Search("mountain".into()));
        assert!(d.shows(t.nothing_found));
        d.say(Msg::Search(String::new()));
        d.say(Msg::Kind(icon::VIDEO));
        assert_eq!(view::shown(&d.app).len(), 1);
        d.say(Msg::Show(Filter::Downloading));
        assert!(d.shows(t.nothing_here));
    });
}

/// The videos of a playlist come one by one, over hours; somebody may move them meanwhile.
#[test]
fn a_playlist_grows_and_stays_together() {
    let mut d = Desk::new(Lang::En);
    let film = |n: u32| bridge::Offer {
        film: thrust::film::parts::Given {
            seconds: 3.3,
            kept: Some(thrust::film::kept::Kept {
                id: format!("list{n}"),
                ..Default::default()
            }),
            ..Default::default()
        },
        name: format!("00{n} - Part {n}"),
        folder: "The sea".into(),
        ..offer(&format!("https://www.example.com/watch?v={n}#film-3300"))
    };
    let come = |d: &mut Desk, n| {
        d.say(Msg::Bridge(Ask::Add(film(n)), Reply::new().0));
        let id = d.app.list.items.last().unwrap().id;
        d.whole(id);
        id
    };
    let two = come(&mut d, 2);
    assert!(!d.shows("The sea"), "one alone needs no group");
    let one = come(&mut d, 1);
    assert!(d.shows("The sea") && d.app.list.groups.len() == 1);
    let g = d.group();
    let ids: Vec<u64> = d.app.list.members(g).iter().map(|i| i.id).collect();
    assert_eq!(ids, [one, two], "in the order of the playlist");
    // Its folder moves as a whole, and the next one follows.
    let there = d.dir.path().join("films");
    d.say(Msg::Many(To::To {
        copy: false,
        ids,
        dir: Some(there.clone()),
        group: Some(g),
    }));
    assert_eq!(
        d.item(one).wish,
        Some(there.join("The sea").join("001 - Part 1"))
    );
    let three = come(&mut d, 3);
    assert_eq!(d.item(three).dir, there.join("The sea"));
    assert!(d.app.list.groups.len() == 1 && d.app.list.members(g).len() == 3);
}

#[test]
fn links_that_belong_together() {
    both(|mut d, _| {
        let paste = |d: &mut Desk, text: &str| {
            d.say(Msg::Pasted {
                text: Some(text.into()),
                in_box: false,
            })
        };
        paste(&mut d, "https://a.com/one.zip https://b.com/two.pdf");
        assert!(d.app.list.groups.is_empty(), "these have nothing in common");
        paste(
            &mut d,
            "https://a.com/film.part1.rar https://a.com/film.part2.rar",
        );
        assert!(d.app.list.groups.len() == 1 && d.app.list.groups[0].name == "film");
        // They go where such files always go.
        assert!(d.app.list.items.iter().all(|i| !i.exact));
        // Chosen from a page: under its name, and later ones join them.
        for names in [&["x1", "x2"][..], &["x3"]] {
            let items = names.iter().map(|n| bridge::Offer {
                group: "Free books".into(),
                ..offer(&format!("https://c.com/{n}.epub"))
            });
            let items = items.collect();
            d.say(Msg::Bridge(Ask::AddMany { items }, Reply::new().0));
        }
        let g = d.group();
        assert!(d.app.list.groups.len() == 2 && d.app.list.members(g).len() == 3);
        assert!(d.shows("Free books") && d.app.list.items.iter().all(|i| !i.exact));
    });
}

#[test]
fn the_menu_beside_the_clock_names_a_group_once() {
    let mut d = Desk::new(Lang::En);
    d.app.settings.on_close = OnClose::Tray;
    let first = d.add("notes.pdf");
    d.finishes(first);
    let ids = d.together("Sea", &WAVES);
    let dir = d.item(ids[0]).dir.clone();
    for id in ids {
        let name = d.item(id).title.clone().unwrap();
        let f = Finished {
            path: dir.join(name),
            size: 5,
            fetched: 5,
            verified: false,
        };
        d.say(Msg::Ended(id, Ok(f)));
    }
    let menu = d.app.tray.as_ref().unwrap().0.menu.clone();
    let last = menu.iter().find_map(|e| match e {
        Entry::More(name, all) if name == d.t().last_finished => Some(all.clone()),
        _ => None,
    });
    let one = |p: PathBuf, n: &str| Entry::Do(Press::File(p), n.into());
    let notes = one(d.dir.path().join("notes.pdf"), "notes.pdf");
    assert_eq!(last.unwrap(), [one(dir, "Sea"), notes]);
}

/// Open and closed, in four templates, light and dark, two languages, two widths.
#[test]
fn groups_in_every_template() {
    both(|mut d, t| {
        let l = d.app.settings.lang;
        d.fill();
        let ids = d.together("The sea, all of it and a rather long name", &WAVES);
        d.app.settings.at_once = 9;
        let g = d.group();
        d.whole(ids[1]);
        d.moves(ids[0], Phase::Downloading, true);
        d.ends(ids[2], Error::LinkExpired);
        d.app.height = 1500.0;
        for (template, name) in Template::ALL {
            for mode in [Mode::Dark, Mode::Light] {
                d.look(|l| (l.template, l.mode) = (template, mode));
                for width in [1280.0, 760.0] {
                    d.app.width = width;
                    let at = format!("{name} {mode:?} {width}");
                    assert!(d.shows("4") && !d.shows("002 - gull.jpg"), "{at}");
                    d.say(Msg::Many(To::Fold(g)));
                    assert!(d.shows("002 - gull.jpg"), "{at}");
                    if mode == Mode::Dark || template == Template::Strand {
                        d.picture(&format!("group-{name}-{mode:?}-{width}"));
                    }
                    d.say(Msg::Many(To::Fold(g)));
                }
            }
        }
        // The panel of the table is about the group, then about one in it.
        d.look(|l| l.template = Template::Cockpit);
        d.app.width = 1280.0;
        d.say(Msg::Many(To::Fold(g)));
        assert!(d.shows(&i18n::some_need_you(l, 1)) && d.shows(t.retry));
        let here = frame::dots(&d.app).here;
        assert!(here > 0.0 && here < 1.0);
        d.say(Msg::Choose(ids[1]));
        assert!(d.shows(t.show_in_folder) && frame::dots(&d.app).here == 1.0);
        // Hidden in a closed group it cannot be the chosen one.
        d.say(Msg::Many(To::Fold(g)));
        d.say(Msg::Choose(ids[1]));
        assert!(frame::dots(&d.app).here < 1.0);
    });
}

/// Files are also deleted outside of Thrust. The list says so, and lets go of them.
#[test]
fn what_was_deleted_elsewhere() {
    use crate::list::{Found, find};
    both(|mut d, t| {
        let l = d.app.settings.lang;
        d.app.height = 1300.0;
        let look = |d: &mut Desk| {
            let all = d.app.list.to_find().into_iter();
            let all = all.map(|(id, p)| (id, p.clone(), find(&p))).collect();
            d.say(Msg::Looked(all));
        };
        let real = |d: &mut Desk, id: u64| {
            d.whole(id);
            std::fs::write(d.item(id).path.clone().unwrap(), "x").unwrap();
        };
        let alone = d.real("notes.pdf");
        let film = d.real("film.mp4");
        let ids = d.together("Sea", &WAVES);
        let g = d.group();
        for id in &ids {
            real(&mut d, *id);
        }
        look(&mut d);
        assert_eq!(d.app.list.gone_ones(), 0);
        assert!(d.shows(t.play) && !d.shows(t.clear_gone));

        let delete = |d: &Desk, id| std::fs::remove_file(d.item(id).path.clone().unwrap()).unwrap();
        // One alone says it on its card, and offers what makes sense now.
        delete(&d, film);
        look(&mut d);
        let usual = std::mem::replace(&mut d.app.width, 1400.0);
        assert!(d.shows(t.file_missing) && d.shows(t.again) && d.shows(t.remove));
        d.app.width = usual;
        assert!(!d.shows(t.play) && !d.shows(t.clear_gone));
        // Two of the four in the group.
        delete(&d, ids[0]);
        delete(&d, ids[3]);
        look(&mut d);
        assert!(d.shows(&i18n::some_gone(l, 2)) && d.shows(t.open_this_folder));
        assert!(d.shows(&i18n::gone_files(l, 3)) && d.shows(t.clear_gone));
        d.click("Sea");
        d.picture("gone-some");
        d.click("Sea");
        // "Not now" holds until there are more.
        d.say(Msg::LeaveGone);
        assert!(!d.shows(t.clear_gone));
        delete(&d, ids[1]);
        delete(&d, ids[2]);
        look(&mut d);
        assert!(d.shows(t.clear_gone) && d.shows(t.files_missing));
        assert!(!d.shows(t.open_this_folder));
        d.picture("gone-all");
        for (template, _) in Template::ALL {
            d.app.settings.looks.template = template;
            for (w, h) in [(1280.0, 900.0), (760.0, 700.0)] {
                (d.app.width, d.app.height) = (w, h);
                d.picture(&format!("gone-{template:?}-{w}"));
            }
        }
        d.app.settings.looks.template = Template::ALL[0].0;
        (d.app.width, d.app.height) = (1000.0, 1300.0);

        // Its menu has nothing that needs the file.
        d.say(Msg::More(film));
        assert!(!d.shows(t.rename) && !d.shows(t.delete_file) && d.shows(t.copy_link));
        d.say(Msg::More(g));
        assert!(!d.shows(t.move_to) && !d.shows(t.delete) && d.shows(t.again));
        d.say(Msg::Escape);

        // A drive that is not there now is no reason to forget what is on it.
        let there = d.item(ids[1]).path.clone().unwrap();
        d.say(Msg::Looked(vec![(ids[1], there, Found::Away)]));
        assert!(d.item(ids[1]).missing() && !d.item(ids[1]).is_gone());
        // What was seen of another place says nothing about this one.
        let other = d.dir.path().join("elsewhere");
        d.say(Msg::Looked(vec![(alone, other, Found::Gone)]));
        assert!(!d.item(alone).missing());

        // Again: it loads into the same folder, and stays in its group.
        d.say(Msg::Restart(ids[0]));
        let i = d.item(ids[0]);
        assert!(!i.finished() && !i.missing() && i.group == Some(g));
        // One button for the rest. The file that is there stays, in both places.
        assert!(
            !d.shows(t.clear_gone),
            "three again, and to three somebody said no"
        );
        d.app.gone_seen = 0;
        d.click(t.clear_gone);
        let left: Vec<u64> = d.app.list.items.iter().map(|i| i.id).collect();
        assert_eq!(left, [alone, ids[0], ids[1]]);
        assert!(d.item(alone).path.as_ref().unwrap().exists());
    });
}

/// Long names and long buttons in a window of any width: no words in two lines.
#[test]
fn words_stay_in_one_line() {
    use crate::list::Found;
    both(|mut d, t| {
        let long = "Holiday pictures 2026-12-24 12.28 with a name that never ends";
        let names = ["wave-and-wind-over-the-harbour-at-night.jpg", "b.jpg"];
        for (n, gone) in [(1, 2), (2, 1)] {
            let ids = d.together(&format!("{n} {long}"), &names);
            for id in &ids {
                d.whole(*id);
            }
            let see = |id: &u64| (*id, d.item(*id).path.clone().unwrap(), Found::Gone);
            let all = ids.iter().take(gone).map(see).collect();
            d.say(Msg::Looked(all));
        }
        let id = d.add(&format!("{}.mp4", long.replace(' ', "-")));
        d.finishes(id);
        let path = d.item(id).path.clone().unwrap();
        d.say(Msg::Looked(vec![(id, path, Found::Gone)]));
        let some = i18n::some_gone(d.app.settings.lang, 1);
        assert_eq!((d.app.list.items.len(), d.app.list.groups.len()), (5, 2));
        d.app.height = 1300.0;
        let mut bad = vec![];
        for (template, _) in Template::ALL {
            d.app.settings.looks.template = template;
            for w in [760.0, 900.0, 1040.0, 1160.0, 1280.0, 1600.0] {
                d.app.width = w;
                let mut s = d.screen();
                let mut there = 0;
                let all = [t.file_missing, t.files_missing, t.gone_short, &some];
                for words in all {
                    if let Ok(e) = s.find(words) {
                        there += 1;
                        let h = e.bounds().height;
                        if h > 26.0 {
                            bad.push(format!("{template:?} {w}: \"{words}\" is {h} high"));
                        }
                    }
                }
                assert!(there > 0, "{template:?} {w}");
                drop(s);
                if [760.0, 1040.0, 1160.0].contains(&w) {
                    d.picture(&format!("long-{template:?}-{w}"));
                }
            }
        }
        assert!(bad.is_empty(), "{bad:#?}");
    });
}

/// A film that only its page had cannot come again by its link.
#[test]
fn again_from_its_page() {
    both(|mut d, t| {
        let id = d.add("watch");
        d.finishes(id);
        d.app.list.get_mut(id).unwrap().link = "https://www.example.com/watch/7#film-174".into();
        d.say(Msg::Restart(id));
        assert!(d.item(id).finished() && d.shows(t.on_its_page));
    });
}
