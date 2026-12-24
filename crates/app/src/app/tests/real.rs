//! The window with the engine and a server, for real.

use super::*;

#[path = "../../../../engine/tests/common/mod.rs"]
mod common;

type Tasks =
    futures::stream::SelectAll<iced_test::futures::BoxStream<iced_test::runtime::Action<Msg>>>;

/// Runs the program's tasks like iced does, only without windows.
async fn live(d: &mut Desk, all: &mut Tasks, first: Msg, mut until: impl FnMut(&mut App) -> bool) {
    use iced_test::runtime::{Action, task};
    all.extend(task::into_stream(d.app.update(first)));
    let end = tokio::time::Instant::now() + Duration::from_secs(40);
    while !until(&mut d.app) {
        let a = tokio::time::timeout_at(end, all.next()).await;
        if let Action::Output(m) = a.expect("too slow").expect("nothing left to do") {
            all.extend(task::into_stream(d.app.update(m)));
        }
    }
}

/// From the click in the browser to the whole file under another name.
#[tokio::test(flavor = "multi_thread")]
async fn renamed_while_it_downloads() {
    let data = common::noise(10 << 20, 5);
    let mut rules = common::Rules::new(data.clone());
    rules.rate = Some(700_000);
    let server = common::Server::start(rules).await;
    let mut d = Desk::new(Lang::En);
    let mut all = Tasks::new();
    let (reply, mut answer) = Reply::new();
    let add = Msg::Bridge(Ask::Add(offer(&server.url("photos.zip"))), reply);
    live(&mut d, &mut all, add, |a| {
        a.small.question.is_some() && a.list.items[0].received > 3 << 20
    })
    .await;
    assert_eq!(answer.try_recv().unwrap(), Answer::Accepted);
    let there = d.dir.path().join("2026");
    d.say(Msg::Small(Do::Name("my-photos".into())));
    d.say(Msg::Small(Do::Dir(Some(there.clone()))));
    let mut again = 0;
    live(&mut d, &mut all, Msg::Small(Do::Yes), |a| {
        let i = &a.list.items[0];
        let from = i.live.as_ref().map_or(0, |l| l.progress.resumed_from);
        again = again.max(from);
        i.finished()
    })
    .await;
    assert!(again >= 1 << 20, "it began again at {again}");
    let path = d.app.list.items[0].path.clone().unwrap();
    assert_eq!(path, there.join("my-photos.zip"));
    assert!(std::fs::read(&path).unwrap() == data);
    let old = std::fs::read_dir(d.dir.path()).unwrap();
    let old = old.filter(|e| {
        let n = e.as_ref().unwrap().file_name();
        n.to_string_lossy().contains("photos")
    });
    assert_eq!(old.count(), 0);
}

/// Many real files: copied, moved, renamed and deleted.
#[tokio::test(flavor = "multi_thread")]
async fn many_files_go_where_they_should() {
    let mut d = Desk::new(Lang::En);
    let mut all = Tasks::new();
    let ids = ["a.zip", "b.zip", "c.zip"].map(|n| d.real(n));
    let there = d.dir.path().join("there");
    std::fs::create_dir(&there).unwrap();
    std::fs::write(there.join("b.zip"), "somebody else's").unwrap();
    let read = |p: PathBuf| std::fs::read_to_string(p).unwrap_or_default();
    let go = |copy, ids: &[u64]| {
        let (ids, dir) = (ids.to_vec(), Some(there.clone()));
        Msg::Many(To::To {
            copy,
            ids,
            dir,
            group: None,
        })
    };
    let copied = i18n::copied_files(Lang::En, 2);
    live(&mut d, &mut all, go(true, &ids[..2]), |a| {
        a.notice.as_ref().is_some_and(|n| n.1 == copied)
    })
    .await;
    // Nothing is ever written over, and the first ones are still there.
    assert_eq!(read(there.join("b.zip")), "somebody else's");
    assert_eq!(read(there.join("b (1).zip")), "b.zip");
    assert_eq!(read(d.dir.path().join("b.zip")), "b.zip");

    live(&mut d, &mut all, go(false, &ids), |a| {
        a.list
            .items
            .iter()
            .all(|i| i.wish.is_none() && i.moving.is_none())
    })
    .await;
    assert_eq!(d.item(ids[2]).path, Some(there.join("c.zip")));
    assert_eq!(read(there.join("b (2).zip")), "b.zip");
    assert!(!d.dir.path().join("a.zip").exists());
    let past = d.app.history.iter().all(|p| p.path.exists());
    assert!(past, "the history knows the new places");

    d.say(Msg::Many(To::Rename(ids[2])));
    d.say(Msg::Many(To::Name("holiday".into())));
    live(&mut d, &mut all, Msg::Many(To::NameIt), |a| {
        a.list.items.iter().any(|i| i.name == "holiday.zip")
    })
    .await;
    assert_eq!(read(there.join("holiday.zip")), "c.zip");

    for id in ids {
        d.mark(id);
    }
    d.say(Msg::Many(To::Act(Act::Delete, None)));
    live(&mut d, &mut all, Msg::Many(To::Yes), |a| {
        a.list.items.is_empty()
    })
    .await;
    let left: Vec<_> = std::fs::read_dir(&there).unwrap().flatten().collect();
    // Those that were there before, and the two copies, which are nobody's download.
    assert_eq!(left.len(), 3, "{left:?}");
    assert_eq!(read(there.join("b.zip")), "somebody else's");
}

/// The folder of a group goes along, and nothing stays behind.
#[tokio::test(flavor = "multi_thread")]
async fn a_group_moves_as_a_whole() {
    let mut d = Desk::new(Lang::En);
    let mut all = Tasks::new();
    let ids = ["a.jpg", "b.jpg"].map(|n| d.real(n));
    let sea = d.dir.path().join("Sea");
    std::fs::create_dir(&sea).unwrap();
    for (n, id) in ids.into_iter().enumerate() {
        let i = d.app.list.get_mut(id).unwrap();
        let to = sea.join(&i.name);
        std::fs::rename(i.path.as_ref().unwrap(), &to).unwrap();
        (i.dir, i.path, i.exact) = (sea.clone(), Some(to), true);
        i.title = Some(format!("00{n} - {}", i.name));
    }
    d.app.list.find_old_groups();
    let g = d.app.list.groups[0].id;
    let go = Msg::Many(To::To {
        copy: false,
        ids: d.app.these(g),
        dir: Some(d.dir.path().join("there")),
        group: Some(g),
    });
    live(&mut d, &mut all, go, |a| {
        let there = |i: &Item| i.wish.is_none() && i.moving.is_none();
        a.list.items.iter().all(there)
    })
    .await;
    let new = d.dir.path().join("there").join("Sea");
    assert!(new.join("a.jpg").exists() && new.join("b.jpg").exists());
    assert!(!sea.exists(), "the empty folder went, too");
    assert_eq!(d.app.list.groups[0].dir, Some(new.clone()));
    // Out of the list: the files stay, and so does their folder.
    d.say(Msg::Many(To::Act(Act::Remove, Some(g))));
    assert!(d.app.list.groups.is_empty() && new.join("a.jpg").exists());
}
