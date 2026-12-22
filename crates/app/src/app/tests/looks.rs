//! Settings, templates, colours and the dots.

use super::*;

#[test]
fn settings_work_at_once() {
    both(|mut d, t| {
        d.say(Msg::Go(Page::Settings));
        d.click(t.connection);
        d.click("5 MB/s");
        assert_eq!(d.app.settings.limit, Some(5));
        d.click("16");
        assert_eq!(d.app.settings.connections, Some(16));
        d.click(t.appearance);
        d.click(t.dark);
        assert!(d.app.pal.dark);
        let saved = store::load(&d.app.home).0;
        assert!(saved == d.app.settings);
        let other = if d.app.rtl() {
            "English"
        } else {
            "العربية"
        };
        let before = d.app.rtl();
        d.click(t.general);
        d.click(other);
        assert!(d.app.rtl() != before);
        d.say(Msg::Escape);
        assert!(d.app.page == Page::Downloads);
    });
}

#[test]
fn new_settings_are_kept() {
    both(|mut d, t| {
        d.say(Msg::Go(Page::Settings));
        d.click(t.schedule);
        d.click("22 - 07");
        assert_eq!(d.app.settings.hours, Some((22, 7)));
        d.picture("settings-hours");
        let mut s = d.app.settings.clone();
        s.sort = true;
        d.say(Msg::Set(s.clone()));
        assert!(store::load(&d.app.home).0 == s);
        d.click(t.browsers);
        assert!(d.screen().find(t.connect).is_ok());
        d.app.connected = true;
        assert!(d.screen().find(t.show_folder).is_ok());
    });
}

/// Four templates, three pages, light and dark, two languages, two widths.
#[test]
fn every_template_shows_everything() {
    both(|mut d, t| {
        let ids = d.fill();
        d.ends(ids[2], Error::LinkExpired);
        for (template, name) in Template::ALL {
            for mode in [Mode::Dark, Mode::Light] {
                d.look(|l| (l.template, l.mode) = (template, mode));
                for wide in [true, false] {
                    d.app.width = if wide { 1280.0 } else { 760.0 };
                    let at = format!("{name} {mode:?} wide: {wide}");
                    d.say(Msg::Go(Page::Downloads));
                    for s in ["notes.pdf", "Sintel.2160p.mkv", t.paused_short, t.all] {
                        let found = d.shows(s) || s == t.paused_short && d.shows(t.paused);
                        assert!(found, "{at}: {s}");
                    }
                    let mut s = d.screen();
                    assert!(s.find(iced::widget::Id::new(PASTE_BOX)).is_ok(), "{at}");
                    drop(s);
                    if wide {
                        d.picture(&format!("{name}-{mode:?}"));
                    }
                    d.say(Msg::Go(Page::History));
                    assert!(d.shows(t.again) && d.shows(t.clear_history), "{at}");
                    d.say(Msg::Go(Page::Settings));
                    assert!(d.shows(t.template) || d.shows(t.general), "{at}");
                }
            }
        }
    });
}

#[test]
fn choosing_looks() {
    both(|mut d, t| {
        d.fill();
        d.app.width = 1280.0;
        d.say(Msg::Go(Page::Settings));
        d.picture("looks");
        for (template, name) in Template::ALL {
            d.click(name);
            assert_eq!(d.app.settings.looks.template, template);
        }
        d.click(t.light);
        assert!(!d.app.pal.dark);
        // Typing a colour changes the window at once, in any notation.
        d.click(t.c_main);
        d.picture("picker");
        d.say(Msg::TypedColor("rgb(255 99 71 / 50%)".into()));
        assert_eq!(d.app.settings.looks.own.len(), 1);
        assert_eq!(d.app.typed_color, "rgb(255 99 71 / 50%)", "stays as typed");
        let before = d.app.pal.fill;
        d.say(Msg::TypedColor("rgb(255 99".into()));
        assert!(d.shows(t.color_wrong) && d.app.pal.fill == before);
        d.say(Msg::PickedColor(Hsva {
            h: 0.6,
            s: 1.0,
            v: 1.0,
            a: 0.5,
        }));
        assert!(d.app.typed_color.starts_with('#') && d.app.typed_color.len() == 9);
        d.say(Msg::Save);
        assert!(store::load(&d.app.home).0 == d.app.settings);
        d.click(t.color_reset);
        assert!(d.app.settings.looks.own.is_empty() && d.app.editing.is_some());
        d.say(Msg::Escape);
        assert!(d.app.editing.is_none() && d.app.page == Page::Settings);
    });
}

#[test]
fn looks_can_be_shared() {
    let mut d = Desk::new(Lang::En);
    d.look(|l| (l.round, l.template) = (3, Template::Phosphor));
    let mine = d.app.settings.looks.clone();
    let text = serde_json::to_string(&mine).unwrap();
    d.say(Msg::ResetLook);
    assert!(d.app.settings.looks == Looks::default());
    d.say(Msg::PastedLook(Some("{\"a\":1}".into())));
    assert!(d.shows(d.t().no_look) && d.app.settings.looks == Looks::default());
    d.say(Msg::PastedLook(Some(text)));
    assert!(d.app.settings.looks == mine);
    // Numbers from a stranger cannot make the window unusable.
    d.say(Msg::PastedLook(Some(
        r#"{"template":"Cockpit","zoom":255,"solid":0}"#.into(),
    )));
    assert_eq!(
        (d.app.settings.looks.zoom, d.app.settings.looks.solid),
        (140, 30)
    );
}

#[test]
fn kinds_and_the_side_panel() {
    both(|mut d, t| {
        d.app.width = 1280.0;
        d.fill();
        d.click(t.video);
        assert!(d.shows("Sintel.2160p.mkv") && !d.shows("notes.pdf"));
        d.click(t.video);
        assert!(d.shows("notes.pdf"));
        d.look(|l| l.template = Template::Cockpit);
        d.click("notes.pdf");
        assert_eq!(
            d.app.chosen,
            d.app
                .list
                .items
                .iter()
                .find(|i| i.name == "notes.pdf")
                .map(|i| i.id)
        );
        assert!(d.shows(t.show_in_folder) && d.shows(t.source));
        assert_eq!(frame::dots(&d.app).here, 1.0);
    });
}

#[test]
fn the_dots_mean_something() {
    let mut d = Desk::new(Lang::En);
    assert!(frame::dots(&d.app).shape == look::Shape::Galaxy);
    d.look(|l| l.mode = look::Mode::Dark);
    // In pixels from the middle to the last star. An empty page is all sky.
    let reach = |d: &Desk| frame::dots(&d.app).spot.size * d.app.height * 1.78;
    for (w, h) in [
        (760.0, 520.0),
        (1000.0, 737.0),
        (1680.0, 865.0),
        (2560.0, 1400.0),
    ] {
        (d.app.width, d.app.height) = (w, h);
        let side = if w < 900.0 { 68.0 } else { 226.0 };
        let share = reach(&d) / ((w - side) / 2.0);
        assert!(share > 0.8, "{w}x{h}: only {share}");
        d.picture(&format!("sky-{w}"));
        if w == 1000.0 {
            d.look(|l| l.template = Template::DeepField);
            d.picture("sky-deep");
            d.look(|l| l.template = Template::Strand);
        }
    }
    let id = d.add("film.mkv");
    d.moves(id, Phase::Downloading, true);
    let large = reach(&d);
    d.picture("ring-2560");
    (d.app.width, d.app.height) = (1000.0, 737.0);
    assert!(
        large > reach(&d) * 1.5,
        "the ring grows with the window too"
    );
    let dots = frame::dots(&d.app);
    assert!(dots.shape == look::Shape::Ring && dots.energy > 0.5 && !dots.problem);
    d.ends(id, Error::LinkExpired);
    assert!(frame::dots(&d.app).problem);
    d.say(Msg::Settled);
    d.say(Msg::Unfocused);
    assert!(!frame::dots(&d.app).awake, "they rest in the background");
    d.look(|l| l.shape = look::Shape::Blob);
    assert!(frame::dots(&d.app).shape == look::Shape::Blob);
}

/// Our own top bar: the buttons do what they should, and the rest moves the
/// window. Nothing on the page below is in its way.
#[test]
#[cfg(windows)]
fn the_top_bar() {
    both(|mut d, _| {
        d.fill();
        // The buttons are on the right, like everywhere else on this computer.
        let hit = |d: &Desk, x: f32, y: f32| -> Vec<Msg> {
            let mut s = d.screen();
            s.point_at(iced::Point::new(x, y));
            let _ = s.simulate(iced_test::simulator::click());
            s.into_messages().collect()
        };
        let w = d.app.width;
        let one = |x: f32, y: f32, d: &Desk| format!("{:?}", hit(d, x, y));
        for (template, _) in look::Template::ALL {
            d.app.settings.looks.template = template;
            assert_eq!(one(w - 25.0, 19.0, &d), "[Bar(Main, Close)]");
        }
        d.app.settings.looks.template = look::Template::Strand;
        assert_eq!(one(w - 65.0, 19.0, &d), "[Bar(Main, Max)]");
        assert_eq!(one(w - 105.0, 19.0, &d), "[Bar(Main, Min)]");
        assert_eq!(one(300.0, 19.0, &d), "[Bar(Main, Drag)]");
        assert_eq!(one(2.0, 400.0, &d), "[Bar(Main, Edge(West))]");
        assert_eq!(one(w - 2.0, 2.0, &d), "[Bar(Main, Edge(NorthEast))]");
        // A maximized window has no edges to hold.
        d.say(Msg::Maximized(true));
        assert_eq!(one(w - 2.0, 2.0, &d), "[Bar(Main, Drag)]");
        d.comes("film.mkv");
        d.say(Msg::Bar(bar::Of::Ask, bar::Press::Close));
        assert!(!d.asks());
    });
}
