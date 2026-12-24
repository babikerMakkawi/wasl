# Where everything is

```
crates/engine     the download engine (library `thrust`) and the command-line program
crates/app        the window (program `thrust-gui`), built on the engine
extension         the browser side: Chrome, Brave, Edge
vendor            three libraries with small changes of ours, each with a README
design            the logo with the script that draws it, and the page of templates
docs              this map, and research
HANDOFF.md        why things are as they are, round by round, and what comes next
CLAUDE.md         the rules for working on it
```

The app knows the engine; the engine knows nothing of the app. The extension talks to
the app only through `system/bridge.rs`.

## The engine: `crates/engine/src`

There are three kinds of downloads, a folder for each.

| Place | Job |
|---|---|
| `web/mod.rs` | What a download is asked for and what it tells: `Job`, `Options`, `Progress`, `download()` |
| `web/start.rs` | Beginning or going on: asks the servers, chooses the file |
| `web/engine.rs` | Who works, how many, and what is written down |
| `web/connections.rs` | One connection: ask for a piece, take the bytes, write them |
| `web/trouble.rs` | Servers that fail, expired links, "is it still the same file?" |
| `web/simple.rs` | Servers that cannot go on in the middle |
| `web/pieces.rs`, `web/journal.rs` | Who downloads which piece; the crash-safe memory |
| `web/net.rs`, `web/sources.rs`, `web/tuner.rs`, `web/limiter.rs` | Requests; limits of servers; number of connections; the speed limit |
| `film/hls.rs`, `film/dash.rs` | Reading the lists of streamed films |
| `film/stream.rs`, `film/parts.rs` | Fetching the pieces; which picture and sound belong together |
| `film/ts.rs`, `film/mp4.rs`, `film/join.rs`, `film/kept.rs` | Joining everything into one MP4 |
| `torrent/mod.rs`, `torrent/job.rs` | All torrents together; one torrent |
| `torrent/magnet.rs`, `torrent/contents.rs`, `torrent/files.rs` | Links; what is inside; the files on the disk |
| `torrent/webseed.rs` | Torrent pieces from web servers |
| `storage.rs`, `filename.rs`, `error.rs` | Disk, safe names, and every error with its fix |
| `play.rs`, `search.rs`, `subs.rs` | Feeding players; search sources; OpenSubtitles.com |

`tests/` runs real downloads against servers that misbehave on purpose
(`tests/common`), `tests/media` has the films for that.

## The app: `crates/app/src`

| Place | Job |
|---|---|
| `main.rs` | The start: only one window, fonts, graphics card |
| `app/mod.rs`, `app/msg.rs` | What the window knows; everything that can happen |
| `app/update.rs` | One table: what happens, and who takes care of it |
| `app/downloads.rs`, `beside.rs` (the menu beside the clock), `browser.rs`, `looking.rs`, `playing.rs`, `settings.rs`, `windows.rs` | Those who take care, by subject |
| `app/tests/` | Clicks and types in the real view, by subject |
| `list.rs`, `group.rs`, `store.rs`, `i18n.rs` | The rules of the list; what belongs together in it; saving; every word in both languages |
| `pages/` | The four templates (`frame.rs`), settings, search |
| `ui/` | What pages are made of: colours, boxes, menus, the small windows, the dots |
| `player/` | The player page, its small window, subtitles, picture settings |
| `player/cinema/` | The pictures of a film: how they are drawn, and the engine of Windows |
| `player/codec.rs`, `hard.rs`, `soft.rs`, `plain.rs` | VP9 and AV1 by the card or the processor; computers without a card |
| `system/` | Windows itself: browsers (`bridge.rs`), setup (`install.rs`), the icon beside the clock (`tray.rs`), graphics card, taskbar |

A new thing that can happen: add it to `app/msg.rs`; the compiler then asks for its line in
`app/update.rs`. If it takes more than a few lines, they go into the file of its subject.

## The extension: `extension`

`src` is exactly what the browser gets, and what the app carries inside (`FILES` in
`system/bridge.rs`). `tests` checks its decisions with Node. `tricks` is a page with the
tricks of ad-heavy sites, and the same tests in a real browser.
