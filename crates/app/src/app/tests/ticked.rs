//! Many at once, the menu of a download, and the right button.

use super::*;
use iced_test::simulator::click;

#[test]
fn ticking_many() {
    both(|mut d, t| {
        let l = d.app.settings.lang;
        d.app.height = 1300.0; // all of them can be seen
        let ids = d.fill();
        // The little square is in front of every name, in both directions.
        let mut s = d.screen();
        let name = s.find("notes.pdf").unwrap().bounds();
        let x = match d.app.rtl() {
            true => name.x + name.width + 86.0,
            false => name.x - 86.0,
        };
        s.point_at(iced::Point::new(x, name.center().y + 14.0));
        let _ = s.simulate(click());
        let all: Vec<Msg> = s.into_messages().collect();
        assert_eq!(format!("{all:?}"), format!("[Many(Mark({}))]", ids[3]));
        for m in all {
            d.say(m);
        }
        assert!(d.shows(&i18n::marked(l, 1)) && d.shows(t.move_to) && !d.shows(t.problems));
        // With Shift, everything in between.
        let shown: Vec<u64> = view::shown(&d.app).iter().map(|i| i.id).collect();
        let at = shown.iter().position(|id| *id == ids[3]).unwrap();
        d.say(Msg::Many(To::Keys(iced::keyboard::Modifiers::SHIFT)));
        d.mark(shown[at - 2]);
        assert_eq!(d.app.marked().len(), 3);
        d.say(Msg::Many(To::Keys(Default::default())));
        d.picture("ticked");
        d.say(Msg::Many(To::All));
        assert_eq!(d.app.marked().len(), ids.len());
        // Nothing happens to what a search hides.
        d.say(Msg::Search("notes".into()));
        assert_eq!(d.app.marked(), [ids[3]]);
        d.say(Msg::Search(String::new()));
        // Only the finished one leaves the list, the others are not lost by it.
        d.say(Msg::Many(To::Act(Act::Remove, None)));
        assert_eq!(d.app.list.items.len(), ids.len() - 1);
        d.say(Msg::Many(To::Act(Act::Pause, None)));
        assert!(d.app.list.items.iter().all(|i| i.status == Status::Paused));
        d.say(Msg::Escape);
        assert!(d.app.marked().is_empty() && d.shows(t.problems));
    });
}

#[test]
fn deleting_asks_first() {
    both(|mut d, t| {
        let l = d.app.settings.lang;
        let a = d.real("a.zip");
        let b = d.add("b.zip");
        d.moves(b, Phase::Downloading, true);
        // The key of that name does nothing while nothing is ticked.
        d.say(Msg::Many(To::Act(Act::Delete, None)));
        assert!(d.app.many.doomed.is_empty());
        d.mark(a);
        d.mark(b);
        // The menu of a ticked one is about all of them.
        d.say(Msg::More(a));
        assert!(d.shows(t.copy_links) && !d.shows(t.rename));
        d.picture("menu-many");
        d.say(Msg::MenuOver);
        d.click(t.delete);
        assert!(d.shows(&i18n::delete_question(l, 2, "", 1)));
        d.picture("delete");
        d.click(t.keep_it);
        assert!(d.item(a).moving.is_none() && d.app.list.items.len() == 2);
        d.say(Msg::Many(To::Act(Act::Delete, Some(a))));
        assert!(d.shows(&i18n::delete_question(l, 1, "a.zip", 1)));
        d.say(Msg::Escape);
        assert!(d.app.many.doomed.is_empty());
        d.say(Msg::Many(To::Act(Act::Delete, Some(a))));
        d.say(Msg::Many(To::Yes));
        // Nothing else may touch it now. It stays in the list if it stays on the disk.
        assert!(d.item(a).moving.is_some());
        d.say(Msg::Many(To::Binned(vec![(a, false)])));
        assert!(d.item(a).moving.is_none() && d.shows(t.not_deleted));
        d.say(Msg::Many(To::Binned(vec![(a, true)])));
        assert!(d.app.list.get(a).is_none());
    });
}

#[test]
fn the_actions_of_one() {
    both(|mut d, t| {
        let id = d.add("My film.mkv");
        d.say(Msg::Ended(
            id,
            Ok(Finished {
                path: d.dir.path().join("My film.mkv"),
                size: 9 << 20,
                fetched: 9 << 20,
                verified: false,
            }),
        ));
        // The right button on the card is the same as "Actions".
        let mut s = d.screen();
        let at = s.find("My film.mkv").unwrap().bounds().center();
        s.point_at(at);
        let right = iced::mouse::Event::ButtonPressed(iced::mouse::Button::Right);
        let _ = s.simulate([Event::Mouse(right)]);
        for m in s.into_messages().collect::<Vec<_>>() {
            d.say(m);
        }
        assert_eq!(d.app.more, Some(id));
        for s in [
            t.open,
            t.rename,
            t.move_to,
            t.copy_to,
            t.again,
            t.delete_file,
        ] {
            assert!(d.shows(s), "{s}");
        }
        assert!(
            !d.shows(t.check),
            "a box for few people is not in everybody's way"
        );
        for (template, name) in Template::ALL {
            d.look(|l| l.template = template);
            for width in [1280.0, 760.0] {
                d.app.width = width;
                // Where the mouse is, and never out of the window.
                let y = d.app.height - 60.0;
                d.app.pointer.set(iced::Point::new(width * 0.6, y));
                d.say(Msg::More(id));
                let place = d.screen().find(t.delete_file).unwrap().bounds();
                assert!(place.y + place.height < d.app.height, "{name} {width}");
                d.picture(&format!("actions-{name}-{width}"));
            }
        }
        d.look(|l| l.template = Template::Strand);
        // Even in a very low window all of it can be reached.
        d.app.height = 300.0;
        let mut s = d.screen();
        let x = if d.app.rtl() { 400.0 } else { 520.0 };
        s.point_at(iced::Point::new(x, 150.0));
        let down = iced::mouse::ScrollDelta::Lines { x: 0.0, y: -30.0 };
        let _ = s.simulate([Event::Mouse(iced::mouse::Event::WheelScrolled {
            delta: down,
        })]);
        let _ = s.click(t.delete_file).expect("it scrolls");
        let all: Vec<Msg> = s.into_messages().collect();
        assert!(matches!(all.as_slice(), [Msg::Picked(_)]), "{all:?}");
        d.app.height = 900.0;
        // A click beside it closes it and does nothing else; so does Escape.
        let beside = |d: &Desk| {
            let mut s = d.screen();
            s.point_at(iced::Point::new(60.0, 120.0));
            let _ = s.simulate(click());
            s.into_messages().collect::<Vec<_>>()
        };
        assert_eq!(format!("{:?}", beside(&d)), "[MenuOver]");
        d.say(Msg::Escape);
        assert!(!d.shows(t.delete_file) && d.app.more.is_none());
        d.click(t.more);
        d.click(t.compare);
        assert!(d.shows(t.check) && d.app.more.is_none());
        d.click(t.more);
        d.click(t.rename);
        assert!(d.app.many.renaming.is_some());
        d.picture("rename");
        d.type_in(many::RENAME_BOX.into(), "!");
        // The ending stays, or Windows would not know the file any more.
        d.say(Msg::Many(To::Name("Summer: 2026".into())));
        d.enter(many::RENAME_BOX.into());
        let i = d.item(id);
        assert_eq!(i.wish, Some(d.dir.path().join("Summer_ 2026.mkv")));
    });
}

/// Paste, copy, cut and select all, with the mouse alone.
#[test]
fn the_right_button_in_text_boxes() {
    both(|mut d, t| {
        let right = || {
            [Event::Mouse(iced::mouse::Event::ButtonPressed(
                iced::mouse::Button::Right,
            ))]
        };
        let mut s = d.screen();
        let place = s.find(iced::widget::Id::new(PASTE_BOX)).unwrap().bounds();
        s.point_at(place.center());
        let _ = s.simulate(right());
        assert!(s.find(t.paste_text).is_ok() && s.find(t.cut).is_ok());
        s.click(t.paste_text).unwrap();
        let all: Vec<Msg> = s.into_messages().collect();
        assert!(matches!(all.as_slice(), [Msg::PastedInBox(_)]), "{all:?}");

        d.say(Msg::Typed("https://example.com/a".into()));
        let mut s = d.screen();
        s.point_at(place.center());
        let _ = s.simulate(right());
        s.click(t.select_all).unwrap();
        assert!(s.find(t.cut).is_err(), "it closes again");
        s.point_at(place.center());
        let _ = s.simulate(right());
        s.click(t.cut).unwrap();
        let all: Vec<Msg> = s.into_messages().collect();
        assert!(
            matches!(all.as_slice(), [Msg::Typed(s)] if s.is_empty()),
            "{all:?}"
        );

        // A click elsewhere closes it, and nothing happens.
        let mut s = d.screen();
        s.point_at(place.center());
        let _ = s.simulate(right());
        if let Some(to) = std::env::var_os("THRUST_PICTURES") {
            let path = PathBuf::from(to).join(format!("right-{:?}", d.app.settings.lang));
            let _ = s.snapshot(&d.app.theme()).unwrap().matches_image(path);
        }
        s.point_at(iced::Point::new(d.app.width / 2.0, d.app.height - 120.0));
        let _ = s.simulate(click());
        assert!(s.find(t.cut).is_err());
        assert_eq!(s.into_messages().count(), 0);
    });
}
