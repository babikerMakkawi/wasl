# Thrust

A download program that does not lose your progress. Written in Rust, made for
Windows first, and the same code runs on Linux and macOS.

**Status: early.** The window app, the browser extension, the download engine
and a command-line program work. It is not signed yet.

## Try it

On Windows, `Thrust-Setup.exe` installs it for you alone, without administrator
rights: a double-click, and it is in the Start menu and open. A newer setup file
updates it. Remove it under Settings, Apps, like any other. The setup file is the
program itself; under any other name (`thrust-gui.exe`) it runs from where it lies and
installs nothing. It is not signed yet, so Windows warns at the first start.

Paste a link. One window, no pop-ups, in English and
Arabic. Ctrl+V works anywhere in it, and a link you copied elsewhere is offered
when you come back. Closing it is safe: unfinished downloads continue next time.

- `https://site/photo[01-20].jpg` adds twenty downloads. Text files with links
  can be dropped on the window.
- **More** on a download takes the SHA-256 a site shows and checks the file.
- **Settings**: one speed limit for everything, hours in which the queue runs
  (what you start by hand does not wait), folders by type, keeping the computer
  awake, and sleeping or shutting down when all is finished.

- **Torrents** sit in the same list: paste a magnet link, drop a `.torrent`
  file, or click a link to one. Open "More" to choose the files you want, also
  while it runs or after it finished. See "Torrents" below.
- **Search** has shelves to look around on (open films, old films, cartoons, music,
  audiobooks, books, free programs) with pictures, finds things in free collections,
  and takes addresses of your own. See below.
- **History** keeps what you downloaded after the list is cleared.

### Downloads from the browser

Click on a file in Chrome, Edge or Brave and Thrust takes it. A small window asks
where it goes: name, size, free space, folder ("always save videos here"), and
whether to start now, at a time, when its turn comes, or when you say so. It
already downloads while you decide; "Cancel" leaves nothing behind. Several
downloads share one window, with "Start all".

Then a small progress window shows speed, time left, every connection, and a
speed limit for this download alone. Both windows can be switched off under
Settings, General. What Thrust cannot get stays in the browser.

### Videos in web pages

When a page plays a video, Thrust's button in the browser shows a number. Click it
to see the videos, or move the mouse onto the video and press "Download with
Thrust". If it comes in several sizes, you choose one before anything starts. A size
marked "not for every player" exists only in a newer format.

Streamed videos (HLS) come in hundreds of small pieces, often with the sound on
its own. Thrust fetches them side by side, goes on after a pause, and joins them
into one ordinary MP4. Nothing is encoded again and no other program is needed.

Not possible: copy-protected videos (DRM), and live broadcasts before they end.

YouTube has no file to fetch. There Thrust keeps what the player receives **while it
plays**: press the button and choose a size. A second player that you neither see nor
hear does the collecting, your own video goes on as it was, and a ring in the corner
shows how far it is. Leave the tab open until then. Nothing is recorded from the screen, so the quality
is what the site sent. YouTube's terms allow saving only with permission; whether
you have it is up to you.

Facebook, Instagram and others give their videos no link, and send picture and
sound apart. Thrust reads the list that the open page carries, or finds the right
picture and sound among the files its player has loaded, and joins them. If the
best quality is in a format that many computers cannot play, it takes the one that
plays everywhere; the other can be chosen by hand.

### Watching while it downloads

Films and songs have a "Play" button, also while they download. What you watch is
fetched first; jump ahead and Thrust fetches that part next. It goes on where you
stopped last time, plays the next film of a series by itself, and shows subtitles
that came with a torrent (SRT and WebVTT, also old Arabic files).

- **Any film of this computer**: open it on the page "Player", drop it on the window, or choose
  Thrust under "Open with" in Windows. What lies beside it in the folder can be reached with Previous and
  Next. A link to a film can be pasted there too; it is downloaded while it plays.
- **Small window**: the film in a window of its own that stays above all others. Pull it
  anywhere, make it larger at its edges. The key is P.
- **Picture**: brightness, contrast, colours, sharpness, filters, zoom, turning, shape. The file
  itself is never changed.
- **Subtitles**: from the torrent, from a file beside the film, from a file you open or drop, or
  from OpenSubtitles.com. That site wants a key, which is free there; it hears the name and the
  fingerprint of the film, and only when you search. Timing and size can be changed.

On Windows the player uses Windows' own engine, so nothing has to be installed. VP9 and AV1, which
Windows lacks, are part of Thrust. The graphics card does the work where it can; computers without one
play films too, and where a film is too heavy, pictures are left out and the sound stays right.
It plays MP4, MKV, MP3 and more. If Windows lacks a format, "Open in another
player" hands the file to VLC or a similar player, even unfinished.

Keys: Space, arrows (10 seconds, volume), F11, Esc.

### Finding links in a page

Click the Thrust button in the browser, then "Find links on this page" (or right
click on the page). You get a list in three parts:

- **Files**: links that lead straight to a file, also when they were wrapped in an
  ad address, packed in a button or only written down.
- **Could lead to a file**: a page is in between. "Find the file" looks behind it,
  step by step, without cookies and only when you ask.
- **Hidden**: fake download buttons, invisible sheets, ad frames, programs from
  strangers. You can open this part and see why.

Choose some and send them to Thrust. "Ad shield on this site" stops pop-ups and
invisible sheets on sites where you switch it on; a link you really click still
works. Captchas and sign-ins stay yours: open the page with the shield, do them,
and the download goes to Thrust.

### Torrents

- Unfinished data is called `.part` like any download. Nothing you have is
  overwritten, and names inside a torrent are made safe for Windows.
- Every piece is compared with its fingerprint. After a restart of Thrust the
  pieces on the disk are compared again, so a damaged file repairs itself.
- While a torrent downloads, its parts also go to other people, who can see your
  internet address; that is how torrents work. After finishing Thrust stops
  sharing, unless you choose otherwise in Settings > Torrents.
- The speed limit counts for torrents and the web together.
- Magnet links can open in Thrust by themselves: Settings > Torrents > Set up.
- **Web seeds**: many torrents also lie on a web server. Thrust fetches pieces from
  there too, so a torrent works even when nobody shares it. The Internet Archive
  works only this way.
- Files that changed on that server cannot be completed. Thrust says so and offers
  to go on without them.
- Not there yet: torrents that only have the newer v2 format, and people who
  only accept encrypted connections.

### Search

- Four free collections are built in: the Internet Archive, Academic Torrents, FOSS
  Torrents, and the films of the Blender Studio. Versions of the same title are one
  entry. **Play** starts as soon as enough of a film is here.
- **Add a source** takes any address, and Thrust finds out by itself what it is:
  - a feed (RSS, Atom, a podcast), or a page that names its feed;
  - a PeerTube site, such as `framatube.org`;
  - a search source that speaks Torznab, for example from Jackett or Prowlarr. Its key
    stays in the settings file on your computer and goes only to that address;
  - an address with `{q}` in it, where the words go: `https://site/rss?search={q}`.

  **Paste a list** adds many at once, one in each line.
- The lists of Academic Torrents and FOSS Torrents are fetched once a day, as both
  ask programs to do, and searched on your computer. Your words go to the Internet
  Archive, the Blender Studio, and the sources you have added. Opening the page asks for
  its shelves and pictures.
- Only download what you are allowed to.
- On the command line: `thrust search <words>`.

### Jump to file

Some pages make you wait, scroll and press "continue" on one site after another before
they show the link. **Jump to file** in the extension goes through them for you: it runs
the countdowns faster, presses the real buttons, leaves ads and pop-ups alone, and stops
at the file. If a site checks the time itself, Thrust waits there in your place. At a
captcha it is your turn: false ones ("Click Allow if you are not a robot") are taken away, and
a green frame shows the real one and the one real button, among those that
only look like it. Then it goes on. Pages like that also offer it by themselves,
and on sites it has been through before it starts on its own. At the end the cookies that
these pages and their ad companies have left are deleted; yours from before stay.

Sites that hand a list of links to download managers (Click'n'Load) can hand it to
Thrust: press their button, and the list opens, ready to send.

### Many downloads at once

Tick the box in front of a download, hold Shift for a whole row, or press Ctrl + A. Then
pause, continue, move, copy, remove or delete them together. **Copy file** puts the files
themselves into the clipboard, to be pasted into a folder or a message. Deleted files go to
the recycle bin, and Thrust asks first. The menu of a single download, with all of this and
rename, opens with **Actions** or the right mouse button. Text boxes have a menu there, too.

### Make it yours

Settings > Appearance: four templates (Strand, Cockpit, Phosphor, Deep field),
light and dark, eight colour pairs, and six colours of your own. Type them as
`#39FF88`, `#39F8`, `rgb()`, `hsl()`, `hsv()`, `cmyk()`, `oklch()`, `57 255 136`
or a name, or use the picker with transparency. Words stay readable whatever you
choose. The dots show what is going on: they flow with the speed, and a warm
patch is a download that needs you. Set their shape, brightness and motion, the
size of everything, corners and panels, then copy your look and share it.

### Chrome, Edge and Brave

Settings > Connect browsers, then load the folder it shows as an unpacked
extension. From then on the browser hands its downloads to Thrust, with the
cookies they need. It keeps everything Thrust should not or cannot have: private
windows, answers to forms, small files, files the browser warns about. If the
site does not give Thrust the file, the browser simply goes on by itself.

There is also a program for the terminal:

```
thrust get https://example.com/big.iso
thrust get https://example.com/big.iso --mirror https://other.example/big.iso --sha256 <fingerprint>
thrust resume big.iso --link https://example.com/new-link
thrust list
```

`thrust get --help` shows everything: speed limit, cookies, folder, connections.
To continue a download, run the same command again.

Windows may warn about an unknown publisher, because the program is not signed yet.

## What it does

| Situation | What happens |
|---|---|
| Internet drops | Waits, then continues by itself at full speed |
| Program or PC crashes | Usually loses only the last seconds |
| Temporary address expires | Asks the original link for a new one |
| Link is really dead | Says so; paste a new link and keep what you have |
| One connection is stuck at the end | Other connections race it |
| Site limits connections | Slows down instead of failing |
| Site sends a sign-in page instead of the file | Tells you; never saves the page as your file |
| File on the server changed | Stops; never mixes two versions |
| A mirror sends wrong data | With a fingerprint: found, and only those pieces are fetched again |

Cookies and passwords go only to the site they belong to, never to mirrors or
redirect targets, and are never written to disk. The download link itself is
stored in the `.part.thrust` file until the download is finished. The window keeps
its list, with the links, in `%APPDATA%\Thrust` until you remove them from it.

## How it works

- The file is split into pieces of 256 KB to 16 MB. A connection takes a row of
  pieces; an idle connection takes half of the slowest row.
- Pieces go straight to their final place on disk, so nothing is joined at 99%.
- A small journal records each finished piece with a fingerprint, after the data
  is safely on disk. A half-written line is detected and ignored.
- It starts with 8 connections and adds more only while the total gets faster
  (at most 8 per server, 16 in total, so more than 8 needs a mirror).
- A resume starts slightly early and compares the overlap with what is on disk,
  which proves it is the same file even with a link that works only once.

| File | Job |
|---|---|
| `gui/src/list.rs`, `gui/src/store.rs` | The window's list, its rules, and saving it |
| `extension/finder.js` | Which links are real, and where wrapped ones lead |
| `extension/shield*.js` | The ad shield |
| `src/torrent.rs` | Torrents: our own files, `librqbit` for the people |
| `src/play.rs` | Feeds players from unfinished files |
| `src/dash.rs`, `src/parts.rs` | Lists written in pages; which picture and sound belong together |
| `src/hls.rs`, `src/stream.rs` | Streamed films: their lists, and fetching the pieces |
| `src/ts.rs`, `src/mp4.rs`, `src/join.rs` | Joining the pieces into one MP4 |
| `gui/src/bar.rs` | The top bar of the windows |
| `gui/src/small.rs` | The question before a download, and the small progress window |
| `gui/src/many.rs` | Tick boxes, the bar for many, and the menu of a download |
| `gui/src/pop.rs`, `field.rs` | The menus behind the right mouse button: above the page, and in text boxes |
| `gui/src/player.rs`, `gui/src/cinema.rs` | The player page; picture and sound |
| `gui/src/float.rs`, `gui/src/tune.rs`, `gui/src/caption.rs` | The film in its small window; how it looks; subtitles |
| `src/subs.rs` | Asks OpenSubtitles.com |
| `src/webseed.rs` | Torrent pieces from web servers |
| `src/search.rs` | Search sources: what they are asked and what they answer |
| `gui/src/main.rs` | What the window does |
| `gui/src/frame.rs`, `gui/src/view.rs` | The four templates, and the parts they share |
| `gui/src/prefs.rs`, `gui/src/look.rs` | Settings pages; colours and everything else to choose |
| `gui/src/codec.rs`, `gui/src/hard.rs`, `gui/src/soft.rs` | VP9 and AV1, by the graphics card or the processor |
| `gui/src/card.rs`, `gui/src/plain.rs` | Computers without a graphics card |
| `gui/src/dots.rs`, `gui/src/dots.wgsl` | The living dots, on the graphics card |
| `gui/src/bridge.rs`, `extension/` | Browsers hand over their downloads |
| `gui/src/system.rs` | Taskbar, staying awake, sleeping afterwards |
| `src/engine.rs` | Connections, retries, resume, mirrors, final check |
| `src/pieces.rs` | Who downloads which piece |
| `src/journal.rs` | Crash-safe memory of a download |
| `src/net.rs` | Requests, redirects, published mirrors and fingerprints |
| `src/sources.rs`, `src/tuner.rs` | Server limits, number of connections |
| `src/storage.rs`, `src/filename.rs` | Disk writing, safe file names |
| `src/error.rs` | Every error with a plain-words fix |

Other Rust programs can use the engine too: `thrust::download()` returns a handle
that reports progress four times a second, including a map of the pieces. Any
program can read `thrust get <link> --json`.

## Build and test

```
cargo run --release -p thrust-gui         # the window
cargo build --release --workspace       # both programs, in target/release
cargo test --workspace
node --test extension/test.mjs
THRUST_SEEDS=30 cargo test total_chaos     # a longer torture run
cargo run --release --example testserver # a local server to play with
```

The tests run against a server that misbehaves on purpose: cut connections,
dead links, wrong mirrors, silent lines, connection limits and more.

## Limits

- Servers without range support cannot resume. The program says so.
- Copy-protected (DRM) streams are not supported and will not be.
- No torrents or FTP yet.
- Without a fingerprint, a mirror is checked by comparing samples, not every byte.

## License

MIT, see `LICENSE`: use it, change it, pass it on. The font (IBM Plex, OFL) and the
icons (Lucide, ISC) have their own, beside them in `gui/assets`.
