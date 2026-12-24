# Thrust: notes for Claude Code

Thrust is a download manager written fully in Rust. Windows comes first; the same
code must keep building for Linux and macOS. It was called Wasl until
December 2026; `store.rs` and `bridge.rs` bring the data of that name along.

## What the owner wants
- **Fully Rust and very fast**, both the app and the download speed. No web view,
  no Electron, no JavaScript UI.
- **A real Windows app with a window**, not a command-line tool.
- **UI/UX better than IDM**: calm, modern, one main window, and the two small
  windows the owner asked for (before a download, and its progress).
- **Arabic and English**, with proper right-to-left layout.
- **Research before each real decision** (library, protocol, design pattern) and
  say what the research found.
- Plain, short explanations. The owner reads Arabic and English.

## Layout
`docs/ARCHITECTURE.md` is the map of all files; keep it right when one is added or moved.
- `crates/engine` is the download engine (library `thrust`) plus a command-line program
  (its `main.rs`). Tested and working. Read `README.md` for how it works.
- `crates/engine/tests/engine.rs` runs real downloads against a server that misbehaves on
  purpose (`crates/engine/tests/common/mod.rs`). Keep every test passing.
- `crates/engine/src/torrent` does torrents. `librqbit` talks to people; every file on the
  disk goes through our `Store`. `crates/engine/tests/torrent.rs` runs real torrents on
  127.0.0.1, with the library alone as the other side.
- `crates/engine/src/torrent/webseed.rs` is a small peer on 127.0.0.1 that gives `librqbit` pieces from
  web servers (BEP 19). `crates/engine/src/search.rs` asks the search sources; `crates/app/src/pages/search.rs`
  is its page.
- `crates/engine/src/film/stream.rs` downloads streamed films (HLS): each piece is a file in the
  folder `film.mp4.part`, so `part_path` can be a folder (`storage::wipe_part`).
  `hls.rs` reads the lists, `ts.rs` and `mp4.rs` the pieces, `join.rs` puts them
  into one MP4 and keeps picture and sound together. `crates/engine/tests/stream.rs` has its
  server, `crates/engine/tests/media` real pieces made by VLC and Chrome.
- Films without a link (Facebook and such) come as `parts::Given`: a DASH list
  from the page (`dash.rs`) or files the player loaded. `parts.rs` reads what each
  file is and how long, and `pair` never guesses. The item's link is then the page
  plus `#film-..`; the page itself is never asked, and gets no cookies.
- `extension/src/lists.js` finds such lists in a page's data, `tap.js` (inside the
  page) passes on data that comes later. A browser injects each file only once per
  page, so the two worlds cannot share one.
- The size is chosen before a film starts: `Ask::Sizes` in `bridge.rs`, `sizes` in
  `stream.rs`. Raise the version in `manifest.json` and `background.js` with every
  change of the extension: it renews itself by that.
- Films with no file at all (YouTube) are kept while they play, on a click only, in a
  small hidden frame that `player.js` opens, so that the watched video is left alone.
  `extension/src/keep.js` (inside the page, does nothing without an order) copies what
  the player gives the browser and moves it on; `keep-page.js` carries it and shows
  how far it is; `background.js` knows whether a person asked. The messenger writes
  the pieces itself (`crates/app/src/system/keep.rs`), `crates/engine/src/film/kept.rs` puts them in order and says
  which second is missing. The film is offered only when it is whole.
- `crates/engine/src/play.rs` is a web server on 127.0.0.1 with a secret address that feeds
  players from unfinished files. A reader's place goes to `Pieces::read_from` (web)
  or the torrent library, so those bytes come first.
- `crates/app/src/player/cinema` gets pictures from Media Foundation and draws them as part of
  our page; `player/mod.rs` is the page. A picture window of its own ended up behind
  ours, so do not go back to that. The pictures never leave the graphics card (`ring`); measure
  before changing that. `film.wgsl` places and colours them, `tune.rs` is the panel for it.
- VP9 and AV1 are our own: `codec.rs` gives our decoders to the player of Windows (in this process only),
  `hard.rs` has the card do it, `soft.rs` the processor, which also leaves pictures out if the computer is
  too slow, so that the sound stays right. `the_card_makes_the_same_pictures` compares both dot by dot, on
  every card there is; run it after every change there (THRUST_FILM and THRUST_CARD try more).
- `card.rs` finds out if there is a card; `THRUST_NO_CARD=1` pretends there is none. Then tiny-skia draws,
  the dots rest, and `plain.rs` shows films. `vendor/` has three libraries with small
  changes, see their READMEs.
- The player also opens files that are no downloads (`Own` in `player.rs`). Ask `player::bytes` and
  `player::series` for the bytes and the neighbours, never the list alone.
- `crates/app/src/player/float.rs` is the film in its small window above all others, `caption.rs` the subtitles,
  `crates/engine/src/subs.rs` the questions to OpenSubtitles.com. That site hears something only when the person
  wants it, and the key goes nowhere else.
- `crates/app/src/ui/small.rs` is the question before a download and the small progress
  window. `tend_small` opens, closes and resizes them after every message, from
  what is true in the list; nothing else touches them. The download already runs
  while the question is open (`Item::asking`); another folder or name is a `wish`
  that `List::move_next` carries out.
- `crates/app/src/ui/many.rs` has the tick boxes, the bar about the ticked ones and the `menu` of a
  download. It acts only on what can be seen. Files are deleted through `system::to_bin`,
  after a question, never directly. `pop.rs` shows that menu above the page, where the
  mouse is, for "Actions" and the right button alike.
- `crates/app/src/system/tray.rs` is our icon beside the clock (Windows only), there only for those who chose it (`OnClose` in
  `store.rs`, asked at the first X). `app/beside.rs` says what its menu offers; links never stand in it, and programs are never started from it. The main window can be hidden (`App::hidden`): show it with `come_forward` only.
- Every text box goes through `field()` in `crates/app/src/ui/field.rs`: that is its right-click menu.
- `crates/app/src/ui/bar.rs` is the top bar of all our windows on Windows (the system's own
  stays on Linux and macOS). Its buttons stay on the right in Arabic too, like in
  every other window of the computer. `behind_bar` in `frame.rs` lets sidebars
  reach the top.
- `crates/app` is the window app (iced 0.14), working. `list.rs` holds the rules of the
  list and `store.rs` saves it; neither draws. `app/mod.rs` is the state, `app/msg.rs` what can
  happen, `app/update.rs` one table that says who takes care of it (the files beside it, by subject),
  `i18n.rs` every word in both languages.
- `crates/app/src/pages/frame.rs` holds the four templates (where things sit), `view.rs` the
  parts they share, `prefs.rs` the settings pages, `history()` in `frame.rs`.
- `crates/app/src/ui/look.rs` turns a few chosen colours into a readable theme and reads
  any colour notation. Never use a fixed colour elsewhere; take it from `Palette`:
  `accent` for words and icons, `fill` with `on_fill` for areas.
- `crates/app/src/ui/dots.rs` and `dots.wgsl` move and draw the dots. All numbers for that are in `TUNING`. `home` in
  the shader is where a dot belongs; `move_dots` pulls it there on a spring, on the card, and nothing
  else may set its place. `Dots::pause` decides
  when the next picture is worth it: handing over a picture costs more than what is in it. The tests run the real card. `design/templates.html` is the
  page the templates were chosen from; its shader is the same one in GLSL.
- `crates/app/src/system/bridge.rs` talks to browsers and to a second start, over a named pipe.
  `extension/` is the browser side; its decisions are in `rules.js`, which has
  no browser calls and is tested with Node.
- `extension/src/finder.js` judges links (also without browser calls), `collect.js`
  reads them out of a page, `links.js` is the list. `shield.js` runs inside the
  page, `shield-page.js` beside it. `extension/tricks/` is a page with the tricks
  of ad-heavy sites; a new trick gets added there first.
- `extension/src/boxes.js` tells false boxes over a page from real ones (no browser calls, tested with
  Node); `shield-page.js` takes them away. Real captchas, sign-ins, cookie questions and words
  about ad blockers always stay. New kinds go into `boxes.test.mjs` first.
- `extension/src/posts.js` reads posts (TikTok, Instagram: several videos and pictures) out of data, and `pick` says
  which one is on the screen (no browser calls, tested with Node). `tap.js` asks React whose an element is. Never
  guess between neighbours: the wrong film is worse than none. Test page: `/feed` in `tricks/serve.mjs`.
- `extension/src/gallery.js` is the panel with all videos and pictures of a page; `gather` in `player.js` fills it, `belong` in
  `posts.js` keeps strangers out. The page is scrolled only on a press. Test page: `/@maker` in `tricks/serve.mjs`.
- `extension/src/playlist.js` reads playlists of `PLAYED` sites and knows the queue (no browser calls, tested with
  Node); `playlist-page.js` puts the sign on the page, gives `gallery.js` the videos and has `player.js` keep one after
  the other. The queue is in `chrome.storage.local`. Test page: `/playlist?list=PLsea` on `played.localhost`.
- Things chosen together come with `Offer::folder`: `app/browser.rs` puts them into one folder and numbers them
  there; playlists bring their own numbers, the places in the list.
- `Found` in `list.rs`: is a finished file still there? Asked when the window comes forward (`look_for_files`), never on
  the window's thread and never on a timer (that would keep disks awake). Use `missing()` before offering anything that needs the
  file. `Away` (the whole drive is not there) is not `Gone`: such entries are never cleared together.
- `crates/app/src/group.rs` is what belongs together in the list: one card that opens. `view::rows` gives what is shown, `App::these` the
  downloads behind an id, which may be a group's. What is done to a group is done only to those of it that can be seen.
- `extension/src/trace.js` says which cookies may go after a walk (no browser calls, tested with Node).
  When in doubt they stay: a lost sign-in is worse than a kept ad cookie.
- `extension/src/way.js` knows the way through pages that make people wait ("Jump to
  file"): it only thinks, `way-page.js` looks and presses, `way-main.js` is the clock
  inside the page; it touches `Date` only if a countdown needs it, as some ad scripts freeze the
  tab for that. A new trick with the clock must be tried on a real page in a real window.
  `cnl.js` reads lists that sites hand to download managers
  (Click'n'Load). Test pages: `waits` in `tricks/serve.mjs`.
- `extension/src/media.js` decides what is a video (no browser calls, tested with
  Node), `player.js` is the round button on videos: it takes a
  free spot, off the page's own buttons, and stays where people drag it (per site). One film is one entry: never offer
  its sizes or pieces.
- `crates/app/src/app/tests` clicks and types in the real view without a window, in
  both languages. Add to it with every change of the window.
- `crates/app/src/system/install.rs`: Windows only. The program installs, updates and removes
  itself; no other installer is involved. It has Windows keep the program compressed (`pack`): never open the
  installed file for writing, that unpacks it. It asks an open window to leave
  (`Ask::Leave`), which refuses if a download would be lost. Test it with
  `node crates/app/setup.mjs <thrust-gui.exe>`; `THRUST_PLACE` keeps it away from the real one.
- `design/logo.py` draws the logo and writes every icon file. Never edit those by hand.
  The name is written "Th" + bold "rust", also in Arabic.
- `HANDOFF.md` has the design decisions and what comes next.

## Commands
```
cargo test --workspace                    # everything (about 1.5 minutes)
cargo test -p thrust-gui                    # the window only (seconds)
THRUST_PICTURES=<folder> cargo test -p thrust-gui   # also saves a picture of every state
node --test extension/tests/*.test.mjs   # the browser extension
node extension/tricks/chrome.mjs          # the same in a real Chrome, with its own empty profile
CHROME=<brave.exe> node extension/tricks/chrome.mjs   # the same in Brave, which the owner uses
THRUST_REAL=1 node extension/tricks/chrome.mjs  # also clicks a download and waits for the installed Thrust
THRUST_HOST=com.thrust.test THRUST_REAL=1 node extension/tricks/chrome.mjs  # with a new build that is registered under that name, not installed
node extension/tricks/install.mjs         # install, update, sleep, remove, install again; CHROME and THRUST_REAL as above
node extension/tricks/serve.mjs           # the page of ad tricks, to look at
cargo run --release -p thrust-gui           # the window; THRUST_HOME=<folder> for a separate list
cargo test --test engine <name>           # one engine test
THRUST_SEEDS=30 cargo test total_chaos      # long torture run
cargo run --release -- get <link>         # command-line program
cargo run --release --example testserver  # local misbehaving server on :8099
cargo run --release --example seeder -- <path>  # a local torrent; start Thrust with THRUST_ALONE=1
thrust-gui --play <link>                    # play it as soon as possible
```

## Size of the program
- The first picture is there after 0.4 seconds: nothing that takes longer than a moment may happen before it
  or on the thread of the window. Measure start, card and memory before and after a change of these.
- `system::tidy_memory` gives memory back after the start and in the background. Four threads do the downloads:
  more were no faster and cost a third more work.
- `Cargo.toml` compiles for size, but for a list of fast libraries. New ones that data flows
  through, or that draw, go on that list; measure with a local download. No `panic = "abort"`.

## Rules for the engine
- Never produce a wrong file. A clear error is always better.
- Never lose finished pieces. The journal must stay crash-safe.
- Cookies and headers go only to the site they belong to, never to mirrors or
  redirect targets, and are never written to disk.
- A place for a file is held with `storage::claim` until the end; `free_name` alone is not enough,
  as two downloads can begin at once.
- A page on the web may not lead Thrust to private network addresses (`guard`).
- At the same size, and by default, take what plays everywhere (H.264, AAC): the
  owner's Windows has no VP9, AV1 or HEVC, and other programs need those of Windows.
- Other servers of a stream hear only from which site it is watched (the site, not
  the page), as browsers tell them too.
- Copy protection (DRM) is refused, never worked around. The only keys in use are
  those that the list itself hands out. If a key is refused, stop.
- Sites in `PLAYED` (`media.js`) are never asked for anything by Thrust: only what
  their own player receives is kept. Ads play as they are, checks of the site are
  not worked around. A version for a browser's store has to go without it.
- Do not add more connections than help; servers must be treated fairly.

- Torrents: never write into files that were there before, never share without
  the person's choice, and keep tests away from the internet (`Setup::alone`).
- Built-in search sources are free and legal collections only, asked the way they
  want to be asked. The index of all PeerTube sites is not one of them: many entries
  there carry a false licence, and adult films are not marked. People add addresses of
  their own; `Finder::detect` tells feeds, Torznab, PeerTube and `{q}` apart, and knows
  no single site. Keys of own sources never go into a magnet link, an error
  text or another site.

## Rules for the window
- Arabic text must not get `align_x` or `center` together with a wider width:
  iced 0.14 then draws it in the wrong place. Put it in a `container` that does
  the aligning (`wide()` in `view.rs`), and look at the picture.
- The window program is `thrust-gui.exe`. "Thrust.exe" would be the same file as
  `thrust.exe`, the command-line program, on Windows.
- A browser hears "accepted" only when the site has really given Thrust the file.
  Until then its own download is paused, not cancelled. Keep it that way.
- Jump to file never presses an ad, opens no pop-up, and leaves captchas and sign-ins to
  the person, and the buttons of them that take only a person's click: never fake one. It starts on a press, and by itself only on sites it has been through. A
  server that checks the time gets the time. No rules for single sites.
- The link finder visits nothing before the person asks, sends no cookies while it
  looks, and stops at captchas, sign-ins and refusals. No rules for single sites.
- Cookies from the browser live in memory only (`#[serde(skip)]`).
- The dots mean something (speed, a problem, how much of a file is here) and
  rest while the window is not in front. Keep both.
- A change must work in all four templates, light and dark, both languages:
  `every_template_shows_everything` checks that. For pictures with the dots:
  `THRUST_PICTURES=<folder> ICED_TEST_BACKEND=wgpu cargo test -p thrust-gui`.
- Tests are silent, too: the test films have a tone (`--mute-audio` in `drive.mjs`).
- No sounds, and no windows beside the main one except the two in `small.rs` and the film in
  `float.rs`. Never more than one of each, and those in `small.rs` can be switched off. Nothing starts
  without the person asking for it; a click on a file in the browser is asking.
