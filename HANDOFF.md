# Thrust: design decisions and next steps

The engine and the window app work. This file keeps the reasons behind the
design, and what comes next.

## Decisions already made (with the research behind them)
- **Toolkit: iced 0.14** (pure Rust, draws on the graphics card). Chosen over
  egui, which cannot join Arabic letters, and over Slint, whose license is
  GPL or royalty-free with conditions. iced's text engine (cosmic-text) shapes
  Arabic and handles right-to-left text; this was checked with a test window.
  It is the toolkit behind the COSMIC desktop and Kraken's desktop app.
- A test build for Windows gave a single 25 MB `.exe` needing only Windows'
  own DLLs. Build with `--release`; `lto` and `strip` will shrink it.
- **Font:** IBM Plex Sans Arabic (covers Arabic and Latin, OFL license) in
  `crates/app/assets`. **Icons:** Lucide, trimmed to the glyphs below (ISC license).
- **App icon:** `crates/app/assets/app.ico`, embedded by `crates/app/build.rs` with a
  manifest for sharp text on high-DPI screens. `logo64.rgba` is 64×64 RGBA
  for the window icon (`iced::window::icon::from_rgba`).
- `crates/app/src/i18n.rs` holds every English and Arabic string, including Arabic
  versions of all engine errors (by `Error::code()`).
- Engine already reports what a window needs: `thrust::download()` returns a
  handle with a progress channel (four times a second), including the file's
  full `path` and a 64-cell piece map.

## Done
- The engine starts with 8 connections. Doing so uncovered a real bug: a mirror
  that joined while the main server was full never got work. Fixed.
- One speed limit for all downloads (`thrust::Limiter`), changeable while they run.
- The window: everything in the design below, in both languages, with tests.
- A rare bug that could mark a file complete with one piece missing: a piece
  finished by a racing connection was forgotten when its row was split. Fixed.
- Checked on real Windows 11: a list of 23 with five running, an internet
  outage, a new link for a killed download, https, closing and reopening, a
  second start. Not yet tried by hand: copying a link elsewhere and coming back
  (the chip has tests), and pulling the real Wi-Fi.

## Second round: a review with ChatGPT, checked against the code
Taken up, because the code or a measurement agreed:
- A piece is declared finished under its lock, packed answers are refused, a
  resume re-reads more, links may not lead into private networks.
- Own file handles for writers and 1 MB blocks. Measured with 2 GB from a local
  server: about 1,100 to 1,200 MB/s; the disk alone does 1,500 with its flush.
  100 MB take 0.14 s. The engine is not what slows a download down, so there is
  no reason for a more complicated way of writing.
- Browser extension, hours for the queue, sleep or shut down afterwards, folders
  by type, "start now", fingerprints in the window, taskbar progress, staying
  awake, rows of links.

Not taken up, and why:
- "An empty file may be overwritten": true, but only one that appears during the
  download, and it has no contents to lose.
- "Samples do not prove it is the same file": true for a new link without a
  fingerprint. Refusing would break the new-link feature. README says so.
- A mirror's name could point to a private address through DNS. Mirrors are only
  used with a fingerprint, and a web page can make the same request. Open.

Checked end to end with the real extension code, the real program and a site
that wants a cookie. Only the browser itself was simulated. **Still to do by
hand:** load the extension in a real browser; look at the taskbar progress; try
sleep and shut down once.

## Differences from the plan below
- Good, warning and problem colours are a little darker in the light theme
  (#0B7A3B, #965900, #C9252B). The planned ones had too little contrast as text.
- Running downloads come first in the list, then the newest.
- A download that cannot resume has no Pause button, and closing the window
  asks first (a strip in the window, not a pop-up).

## Known limits
- iced 0.14 tells screen readers nothing and Tab does not reach the buttons.
- A changed "connections per download" counts from the next start of a download.

## Design (based on what users dislike in IDM, Motrix and others)
IDM's main window has a toolbar full of buttons ("Tell A Friend", "Delete
Completed", "Scheduler"...), a category tree, and dated icons; reviewers call
it outdated. Motrix was criticised for icon-only buttons and forgetting
history. Users everywhere complain about "download complete" pop-ups and
sounds. So:

- **One window, no pop-ups, no sounds** by default.
- **Top:** small logo and name, then a large paste box ("Paste a link to
  download") with a Download button. Right side: theme, language, settings.
- **Copied-link chip:** when the window gains focus and the clipboard holds a
  new http(s) link, show a slim chip under the paste box: "Copied link: name
  [Download] [x]". Never auto-start. Ctrl+V anywhere adds links directly.
  Several links pasted at once (one per line) are all added.
- **Filters as tabs with counts:** All · Downloading · Finished · Problems.
  Search box on the right. Pause all / Resume all / Clear finished nearby.
- **Each download is a card:** file-type badge (video, music, archive, image,
  document, app, disc image, other; each with its own soft colour), the name
  (clipped, full name in a tooltip), the live piece map as the progress bar,
  then one line: "1.2 GB of 6.0 GB · 24 MB/s · 3 min left · 8 connections".
  Buttons have words, not just icons: Pause / Resume / Open / Show in folder.
  A "More" button opens a row: Copy link, Open in browser, Start over,
  Remove from list (keeps the file) or Cancel and delete (for unfinished).
- **States:** Queued ("Waiting for a free slot"), Connecting, Downloading,
  Waiting for the internet (amber: "1.2 GB is safe; it continues by
  itself"), Checking, Paused, Finished (green; "Fingerprint checked" when
  verified), Problem (red box with the plain-words fix and the right button).
- **Problem buttons by error code:** `link_expired` shows an inline box
  "Paste the new link here" + Continue (resume with the new link);
  `file_changed` and `hash_mismatch` show Start over; `got_web_page` shows
  Open in browser + Save the page anyway; `login_required` and `refused` show
  Open in browser + Try again; anything else shows Try again.
- **Empty state:** logo, "Nothing downloading yet", one sentence, and the hint
  "Ctrl + V works anywhere in this window".
- **Footer:** total speed, "2 downloading · 1 waiting", and "Saving to
  Downloads [Change]".
- **Settings panel** sliding over the right side: download folder (native
  folder picker, `rfd`), downloads at the same time (1-5, default 3),
  connections per download (Auto, 4, 8, 16), speed limit (Off, 1, 5, 10 MB/s),
  appearance (System, Light, Dark), language, "Continue unfinished downloads
  when Thrust opens" (on), "Offer links I copy" (on).
- **Arabic:** mirror every row (reverse children) and right-align text.
- **Title bar** shows progress when downloading, e.g. "45% · 12 MB/s - Thrust".

### Colours
| | Light | Dark |
|---|---|---|
| Background | #F6F7F9 | #0F1115 |
| Card | #FFFFFF | #171A21 |
| Raised | #F1F2F5 | #1E222B |
| Border | #E4E6EB | #2A2F3A |
| Text | #16181D | #ECEEF2 |
| Muted text | #5F6675 | #A3AAB8 |
| Accent | #4F5BD5 (soft #EEF0FF) | #7C86FF (soft #23274A) |
| Good | #12A150 (soft #E7F7EE) | #3DD68C (soft #12291D) |
| Warning | #C77700 (soft #FFF4E0) | #F5B14C (soft #2E2412) |
| Problem | #D93036 (soft #FDECEC) | #FF6B6B (soft #33181A) |

Cards: radius 12, 1 px border, padding 14, 10 px apart. Logo gradient runs
from #5C60F0 (top) to #14B8A6 (bottom).

### Icon codes (Lucide font, family "lucide")
download E0B2, pause E12E, play E13C, folder-open E247, folder E0D7,
file E0C0, file-video E321, file-music E55E, file-archive E30D,
file-image E31C, file-text E0CC, package E129, app-window E426, x E1B2,
trash-2 E18E, settings E154, sun E178, moon E11E, languages E0FE, link E102,
clipboard E085, rotate-cw E149, circle-check E226, triangle-alert E193,
search E151, chevrons down, left and right E06D to E06F, gauge E1BF, plus E13D, ellipsis E0B6, external-link E0B9,
copy E09E, refresh-cw E145, arrow-down-to-line E455, zap E1B4, wifi-off E1AF,
shield-check E1FF, clock E087, file-code E0C3, disc E0AF, monitor E11D.

## How the app should drive the engine
- Start: `Job::Resume { file: path }` when the item has a path and its
  `.part` file exists; otherwise `Job::Get(link)`. Options come from settings
  (`dir`, `max_connections`, `limit`), plus `restart` for Start over and
  `allow_html` for Save the page anyway.
- Run each download as an iced `Task::run` over a stream that sends
  `Started(id, stopper)`, then `Progress(id, Progress)` on every change, then
  `Ended(id, Result<Finished, Error>)`.
- `Error::Cancelled` means paused. Pause = `stopper.cancel()`.
- Queue: at most N running; start the next queued one whenever one ends.
- Save the list as JSON in `%APPDATA%\Thrust\state.json` (write to a temp
  file, then rename). On start, items that were running are queued again if
  "Continue unfinished downloads" is on, otherwise shown as paused.
- Closing: turn off `exit_on_close_request`, pause everything, save, then
  exit. The journal makes a hard kill safe too, but a clean pause is nicer.
- Open a file with `explorer <path>`; show it with `explorer /select,"<path>"`
  (use `raw_arg` on Windows). Only open http(s) links in the browser.

## Test on real Windows before calling it done
- Arabic shows joined letters and the whole layout mirrors.
- 125%, 150% and 200% display scaling look sharp.
- Pause, close the app, reopen: it continues from where it was.
- Wi-Fi off for 20 seconds: the card turns amber, then continues by itself.
- An expired link: paste a new one into the card and it continues.
- 20 downloads in the list stay smooth; memory and CPU stay low.
- https links work (the Windows certificate check could not be tested in the
  cloud workspace).

## Third round: the look
The owner wanted black and phosphor green, futuristic, with living dots like two
Dribbble shots (a ring of ribbons; a cloud that becomes a galaxy or a bird). Four
templates were tried in one HTML file first (`design/templates.html`). All four
went into the app, because people differ. Strand is the default.

- The dots are 36,000 small squares drawn by one wgpu pipeline inside iced's
  shader widget. With three downloads running, the whole app takes 9 to 24% of
  one core and about 6% of the graphics card on the owner's PC.
- The mouse is a soft lens: the push grows with the distance and fades again. The
  first version pushed by a fixed amount, so dots piled up in a hard white rim.
- The software renderer (no graphics card) shows no dots; everything else works.

## Fourth round: torrents
`librqbit` 9.1 (pure Rust, Apache-2.0) was read before it was used. It finds and
serves people well, but its file handling was not enough for our promises: it
creates every file of a torrent, also the unticked ones, writes over files with
the same name when asked to continue, and after a restart only spot-checks. It
accepts other storage, so `Store` in `crates/engine/src/torrent` does all of that our way.

- Pieces reach over file borders. Bytes for unticked files wait in Thrust's own
  folder (`torrents/<hash>.rest`), and move if the file is ticked later.
- After a restart everything here is read and compared again. That costs time
  for very big torrents, but a wrong file is worse.
- A link to a `.torrent` is first an ordinary download (with the browser's
  cookies) and then turns into the torrent.
- A torrent nobody has right now does not take a place in the queue.
- No open port unless asked: it changes the router and makes Windows ask.

## Fifth round: torrent search
- **Sources.** The Internet Archive has an open search that also gives the
  fingerprint of each torrent. Academic Torrents asks programs, in a note on its
  search page, to use its daily file instead; FOSS Torrents has a feed made for
  programs. DistroWatch was left out (only the 25 newest). Everything else comes
  in through Torznab, the standard that Jackett and Prowlarr speak.
- **Web seeds were necessary.** archive.org does not share its torrents, it only
  offers the files on its web servers, and `librqbit` cannot use those. Its
  interface has no way to hand in pieces, so `crates/engine/src/torrent/webseed.rs` plays a peer that has
  everything. Pieces are checked before they are passed on.
- Archive torrents carry notes (`_meta.xml` and others) that change later and then
  never fit. They are left out unless somebody ticks them.
- A result is a magnet link with the address of its torrent file (`xs`), because
  nobody could answer a plain one.

## Sixth round: the link grabber
The owner's hardest examples are ad-heavy film and game pages. Their tricks were
rebuilt in `extension/tricks/serve.mjs` instead of making rules for those sites, so
the finder is general and nothing in it knows a single site.

- **Signs, not lists.** A link is judged by where it leads, where it sits, what
  covers it and what it claims. Best single signs: a program from another site
  behind a "Download film" button, an ad frame, an invisible sheet. A host that
  shows up with traps drags its other links down.
- **Wrapped addresses** (plain, base64, reversed, hex, nested) are unpacked
  without a visit.
- **Pages in between** are fetched without cookies by the list page. Waiting pages
  usually have the address in their own script. Captchas and sign-ins end it.
- **Pop-ups come three ways** (`window.open`, scripted clicks, scripted forms).
  The shield stops them in the page; a tab that slips through is closed unless it
  is the link somebody really clicked. Its address can come late, so wait a bit.
- Chrome 137 and later ignore `--load-extension`; the test loads the extension
  with `Extensions.loadUnpacked` over the DevTools pipe.

## Seventh round: the player
- **Engine.** The ready-made video widgets for iced need GStreamer, a big extra
  install. Media Foundation is part of Windows, decodes on the graphics card, and
  can be used from Rust. What it lacks (AC-3 on newer Windows, HEVC without the
  store extension) goes to VLC and others.
- **Picture.** Its own "draw into this window" mode and a swap chain of ours both
  worked, but the child window stayed behind iced's surface. So frames are copied
  at the size they are shown and drawn by a small shader. About 20% of one core.
- **Bytes.** Players read over http from `crates/engine/src/play.rs`. With a reader the engine
  hands out short rows (a second of work per connection), otherwise one slow
  connection would carry everything the player needs next.

## Eighth round: catching downloads, and two small windows
The owner asked for IDM's "Download File Info" and progress windows.
- **What IDM does** (its help pages): it downloads while the question is open,
  remembers a folder per category, "Download later" puts it in the list, and
  every dialog can be switched off.
- **What is different here.** One window for all questions, not one each, and
  none for lists of links. It opens only when the site has really answered, so
  it shows the true name and size and never flashes for something that goes back
  to the browser. It says when the same file is already here, or the disk is too
  full. A time of day for one download, without a scheduler window.
- **Folder or name changed while it runs:** the engine stops, part and journal
  move, it goes on (`storage::relocate`). A server that cannot resume is not
  interrupted; the finished file moves instead. A torrent begins again there.
- **iced::daemon** instead of `application`, because only a daemon's view knows
  which window it draws. Events arrive as `Msg::In(window, ..)`.
- **The question is always on top**: Windows gives the front to nobody in the
  background. A start by a browser keeps the main window minimized.
- **Chrome's own "Save as"** waits (`onDeterminingFilename`) until Thrust answered.
- A start at a time needs Thrust and the computer to be on; nothing wakes it yet.

## Ninth round: a top bar of our own
The grey bar of Windows did not fit. Ours is part of the page, shows how far
everything is, and moves, maximizes and resizes the window. winit keeps the
window's style bits, so snapping, shadow and animations stay. Missing: the snap
menu that appears when the mouse rests on "maximize"; Windows+Z and dragging to
an edge do the same. The bar stands on quiet ground because the dots are bright.

## Tenth round: videos in web pages
The research is in `docs/extension-research.md`; this is what came of it.
- **Own code for joining.** The crates found were too new, too large, or wanted
  a newer Rust. What is needed is small: H.264 and AAC out of MPEG-TS, samples
  of a fragmented MP4 as they are (so any format works there), one MP4 writer.
- **Checked by others.** Chrome opened a joined piece of Sintel, showed the same
  pictures as the original at ten places and played it to the end with sound;
  Windows' engine plays it too. The real stream found what small ones did not:
  tables longer than a packet, and stretches that are longer than their list
  says.
- **A break in time** (ads, for example) moves picture and sound together to
  where the stretch before it really ended.
- **One film, one entry.** Lists that follow the first one in the same frame
  within eight seconds are its sizes and its sound.
- Other kinds of pictures or sound in MPEG-TS are saved as `.ts`.
- **On the internet**: Apple's example (fragmented MP4, separate sound) and Mux's
  test stream (MPEG-TS), ten minutes each, play from beginning to end. Apple's had
  Dolby sound that many computers cannot play; at the same size Thrust now takes
  H.264 with AAC. Film sites themselves were not tried.

**Brave** matters to the owner. All twelve checks pass there too, with the real
Thrust (Brave 159). Edge was not tried.

## Eleventh round: large sites, with our own code only
The owner wants no other program (no yt-dlp), so each site was looked at in a real
browser first (18 December 2026, signed out).
- **Facebook, Instagram**: the page carries a DASH list with all sizes as text in
  its data, often VP9 only, and beside it an ordinary H.264 file. The player loads
  picture and sound apart, with `bytestart` and `byteend` in the address.
- No rules for single sites were needed: find the list, or judge the files by their
  own index, and match them by the length of the video on the page.
- **YouTube** sends everything through one address with a protocol of its own
  (SABR), tied to proofs that its own player runs in a real browser. There is no
  file to fetch. The only way without breaking that is to keep what the player has
  received while it plays. The owner chose that, knowing YouTube's terms.

## Twelfth round: kept while it plays
- **A fresh page.** The button loads the page again, so that nothing is missed and
  the player can be told that only H.264 and AAC are supported (up to 1080p there).
- **Moving on**: the film jumps to just before the first missing second. An ad has
  another length than the film and is left to play.
- **Two opinions**: the page says when it believes to have all; `thrust::kept` reads
  the pieces and names the second that is missing. It is then played again.
- Pieces go from the browser to its messenger, which writes them to
  `<home>/kept/<id>`. Folders that nobody needs go away after a day.
- **Measured** (18 December 2026, Big Buck Bunny, nothing saved): 62 seconds of
  1080p arrived in about 7. After 60 seconds YouTube stops every browser that is
  driven by a program, with or without Thrust. That was not worked around, so a whole
  film from YouTube has not been tried by a program; a person has to.
- A page that nobody has looked at yet loads no video, so the tab has to be seen once.
- Not built: going on with a half-kept film after its page was closed; showing the
  progress in Thrust's own window. (Its place and the sizes: see the seventeenth round.)

## Thirteenth round: the name Thrust
- Until 18 December 2026 the working name was Wasl, which many delivery apps share.
  The owner wanted one English word about speed and Rust: th**rust**.
- **The logo** is a rocket's flame that is also the arrow of a download. The owner
  chose the one made of dots, the same drawing at every size. `design/logo.py` draws
  it and writes all icon files.
- **What was there comes along**: `store.rs` renames the folder `%APPDATA%\Wasl`,
  `bridge.rs` tells the browsers the new name. The extension keeps its id.
- **Known about the name**: NVIDIA has a C++ library called Thrust; thrust.app and
  thrust.dev are taken. Trademarks were not looked up. That comes before a release.
- Idea, not built: the flame in the window burns with the speed of the downloads.

## Fourteenth round: an installer, and a larger sky
- **Looked at**: Velopack, Inno Setup, NSIS and MSIX. For one person without
  administrator rights they all copy files, write a shortcut and one registry key. Our
  program is one file, so it does that itself, in Rust, and the setup file is the app.
- One double-click, no questions. Removing asks one thing: keep the list and settings?
- An update replaces the file in one step, so a power cut never leaves half a program.
- **Not signed.** Microsoft says (2026) that new files are warned about until enough
  people have them, signed or not. The choices: SignPath Foundation (free for open source,
  now that there is a license), Azure Artifact Signing (about 10 dollars a month), or none.
- **The galaxy** fills the page while the list is empty (`dots` and `hero` in
  `frame.rs`); the strip with the ring grows with the window. Dots grow with their shape.
  Its arms are wide in a small window and slim in a large one, and it turns as a whole: when the middle was faster, the arms wound
  up into thin lines within minutes.

## Fifteenth round: a search page to look around on
- The owner asked for the results of MediaGet. Most of what that finds is shared without
  permission, so it is not built in. Its comfort is: shelves, pictures, one entry for all
  versions of a title, quality marks, a closer look, play at once.
- **Shelves** are searches in the Internet Archive that keep to a collection and to what
  is marked as free (`Finder::shelf`), the open films of the Blender Studio (a PeerTube
  site), and FOSS Torrents. Packs above 30 GB are left out.
- **PeerTube** gives only a page; `Finder::film` asks the site for the file when somebody
  takes it. Its index of all sites was tried and left out, see CLAUDE.md.
- **Own addresses**: feeds were chosen over reading pages of single sites. They are made
  for programs, and no site needs rules of its own.
- Pictures are fetched when they can be seen, six at a time, and made small.
- The window library puts long Arabic texts that wrap in the wrong place. Each sentence
  of an explanation has a line of its own.

## Sixteenth round: Jump to file
- **Looked at**: financeguidz.com and clksz.com (a front of clk.sh). Their first pages are
  plain blogs; the waiting pages only come behind a short link, so they were rebuilt from
  their known tricks: countdowns by timer and by clock, only while one looks, only after
  scrolling, late buttons between fake ones, pop-ups on every click, forms, and a server
  with its own clock. FastForward and others use rules for single sites or ask somebody
  else's server; both were left out.
- **The clock** (`way-main.js`) is in place before the page's scripts but runs normally
  until a walk begins. It has to be registered for a site first, and fast sites win that
  race: then the page is opened once more.
- **Two tries**: fast, and if nothing comes of it, once more in real time.
- **Measured** in Chrome and Brave: four pages with 30 seconds of waiting took 17.
- **Click'n'Load** is a form to 127.0.0.1:9666. The extension reads it before it leaves the
  browser, so Thrust opens no port. The key script that comes along is read, never run.
- **Not tried**: the real waiting pages and a real filecrypt folder. That needs a link.

## Seventeenth round: the size first, and out of sight
- **A second player.** A film without a file is now collected in a hidden frame of the same
  page, so the video people watch does not load again, jump or go silent. Tried on YouTube:
  the page inside itself works, its player for other sites does not (error 152). At
  1280x720 the hidden frame made the browser's page process crash every time, at 480x270
  never, so it is small; the size of the film does not depend on that.
- The frame must leave no trace: it tells the site nothing of its silence, and does not let
  it remember the size. A site that cannot be opened inside itself (`X-Frame-Options`) is
  noticed at once, and Thrust asks whether it may use the page itself, as before.
- **The size is asked before anything starts**, on every site. Thrust reads the list
  (`thrust::sizes`, `Ask::Sizes`), so there is one opinion about what a list says; only
  players like YouTube's and `<source size>` are asked in the page. It also says which sizes
  play everywhere. An older Thrust does not know the question, and takes the best.
- **Sound**: of loose files the best is taken now, not the first one. Players begin with
  the weakest. YouTube sends AAC with 128 kbit/s also with small pictures; Facebook often
  has only HE-AAC with about 70.
- **The extension renews itself.** 20 seconds after it woke up it compares the manifest on
  the disk with its own version, and starts again if nothing is going on. Thrust writes
  the manifest last. When a browser starts, it reads the new manifest but goes on with the
  old worker from its store (seen in the owner's Chrome, repeated in Brave), so
  `background.js` carries its own `VERSION`; a test keeps it equal to the manifest. The
  developer mode has to stay on: without it, starting again switches the extension off.
- **One name, two downloads.** Two files of the same name that began in the same moment got
  the same unfinished file: an error, or without resume both in one. `storage::claim` now
  holds a name from the moment it is chosen. Two browsers tested at once showed it.
- The tests with the real program saved films into the real Downloads folder and left them
  there. They remove them now.

## Eighteenth round: captcha pages
- **Looked at**: a short link of srnky.com (a front of ShrinkEarn), which uses a widely
  used kit for such sites. Nothing counts on its first page: a captcha, a "Continue" that is
  off, and three pictures that look like download buttons. Thrust did not offer itself, and
  when asked it scrolled away from the captcha and waited for nothing.
- **Seeing it**: Cloudflare's captcha sits in a closed shadow root. What shows it is an empty
  answer field, with a place around it that is taken although nothing can be found in it.
  A captcha that holds the way on is a waiting page now; a sign-up form is not.
- **Showing it**: the captcha and the one real button get a green frame.
- **The person's click**: the site takes only clicks of people on "Continue". That is not
  worked around: one press, then the person is asked, and Thrust goes on behind it.
- **Answers to forms** are walked in real time from the start. If the server found us too
  fast, the page could not be opened again, and the captcha would have to be solved anew.
  Their address may carry another one (here that of an ad company); it is not followed.
- **Pop-ups**: "the same address twice is meant" was wrong, this site always opens the same
  ad. An address that also stands behind a picture without words is an ad.
- The page is rebuilt as `/w/gate` in `tricks/serve.mjs`.
- **Not tried**: what comes behind the real captcha. Only a person can go there.

## Nineteenth round: many at once, and the right mouse button
- **"More" said nothing.** It is "Actions" now, and opens the same menu as the right mouse
  button, where the mouse is (`pop.rs`). A panel inside the card was tried first; the owner
  wanted a real menu. On a ticked download the menu is about all ticked ones. Only what needs
  room opens in the card: a new name, a fingerprint, the files of a torrent.
- **Ticking**: while something is ticked, a bar takes the place of the tabs, so nothing
  jumps. What a search or a tab hides is never touched, even if it is ticked.
- **Moving** goes the way that another folder in the first question goes (`wish`,
  `move_next`). Unfinished torrents stay, they would begin again. Shared ones pause for it.
- **Copying** writes under another name until it is whole (`storage::duplicate`).
- **Deleting** asks in the window and uses the recycle bin: `IFileOperation`, as the `trash`
  library is no longer looked after. If somebody put files of their own into the folder of a
  torrent, only ours go (`torrent::belongings`). Failed: it stays in the list.
- **Text boxes** of iced 0.14 do not know the right button. `field.rs` puts a menu around
  them that presses Ctrl + V and so on in the box itself. The menu is made once when it
  opens; made anew for every drawing, its buttons forget that they can be pressed.
- The font of icons has only 39 of them; there is no pencil for "Rename" yet.

## Twentieth round: frozen tabs, and every way to open an ad
- **Our fault**: with Jump to file on srnky.com the tab froze, took a whole processor and
  gigabytes of memory. Parts of the clock were taken out one by one until it was clear: a
  script of the page looks whether `Date` was touched, and then keeps the tab busy for ever.
  Headless browsers never showed it, the ad script is quiet there. Try such pages in a real
  window (`SHOW=1`), and measure with `Performance.getMetrics`.
- **The date** is only touched for a countdown that does not get faster without it
  (`thrust-date`). Timers have numbers of the browser's own: pages stop all timers by counting
  up to the newest, and ours began at a billion.
- **A guard for frozen tabs**: a page that is led through says something every few seconds.
  After 15 silent ones, and no answer to a question, the tab is closed and opened anew, and
  the site goes on the list `gentle`: no clock there any more.
- **Ads, read out of the real scripts**: `open` borrowed from an empty frame; the page opened
  once more in a new tab while the old one becomes the ad; the site's own pop-up form on the
  first click; pictures that look like buttons. `shield.js` covers frames now, and is strict
  while somebody is led: no new window at all, unless with Ctrl, the middle button or the menu.
  Behind it `background.js` closes what still comes. The shield is there from the offer on.
- **What comes behind the captcha** is known from the site's script only: 15 seconds, then the
  server gives the address; for that the page is walked in real time.
- **Load**: an ordinary page costs the same with and without the extension. Looking at a page
  takes at most a twentieth of the time, however heavy it is.

## Twenty-first round: boxes that are not what they say
- **Seen by the owner**: "Click Allow if you are not a robot" over the real button, which we had
  just asked them to press. On the real page it is a see-through `div` over the whole window,
  beside the body, with a frame that a script writes (`srcdoc`). Every click lands in it.
- **What there is** (read about, and looked at): false captchas that want leave to send
  notifications; false notifications in a corner; see-through sheets; "press Win + R, then
  Ctrl + V", where the page has put a command into the clipboard.
- **`boxes.js` judges**, `shield-page.js` looks and takes away. Either the words are a lure, or
  there are two odd signs (beside the page, on the very top, a frame written by a script or from
  elsewhere, nothing to be found in it); one is enough over the real button. Captchas, sign-ins,
  cookies and words about ad blockers stay: those are for the person. What a person has opened
  with a click stays too, where nobody is led.
- Removed, not hidden, so that it does not go on working; after eight times only hidden.
- While Thrust leads, a page gets no leave for notifications, no full screen, and cannot write
  into the clipboard. "Leave this site?" is left alone: a tab that listens for it cannot be closed
  when it is frozen (the test for frozen tabs found that).

## Twenty-second round: behind the captcha, and no trace
- **Where it stuck**: behind the captcha of srnky.com comes an article (loanbixby.com). Opened
  directly it is only an article; its script shows the rest: a box `startButton` has to be
  pressed, then 15 seconds, then `getmylink`. Such boxes are often no buttons for the browser.
  `buttons()` finds them by the mouse pointer now, and `way.js` reads the names of their makers.
  What the box says is not known; only people who came through the chain see it.
- **The real button in this tab**: links and forms that want a new one are turned (`stayHere`).
- **The button behind the captcha** takes clicks of people only. The owner asked three times for
  a tool that makes that click. The answer stays no: it is part of the question whether a person
  is there.
- **Leave no trace** (`trace.js`, a switch in the popup): cookies that came on the way are deleted
  at its end. What was there before is remembered as numbers, in memory. What servers set counts
  only if it was set in that very tab; cookies by script only for the walked pages. The site where
  it ends, sites with a sign-in, and what is open in other tabs stay. On a site that is met for
  the first time, ads may have left something before "Jump to file" was pressed; that stays. The same for what is
  set in the first tenth of a second: a browser needs that long until a new listener hears.
  Guessing whose cookies those are could cost somebody a sign-in.

## Twenty-third round: a smaller program
- **27.1 MB became 21.0**, the command-line program 12.9 became 11.3. Nothing was taken out that
  anybody would miss. Measured on the owner's computer, old against new: 644 and 668 MB/s for
  1.2 GB from the same computer, window 258 and 210 MB of memory, a film 18.8 and 11.7 percent of
  one processor.
- **What did it**: `lto = "fat"`; no log texts of the libraries (`release_max_level_off`); on Windows
  only DirectX 12 (`wgpu-bare`, Linux and macOS keep all); `opt-level = "s"` for what is not in the
  list of fast ones in `Cargo.toml`. A library that data flows through belongs on that list.
- **Left alone on purpose**: `panic = "abort"` would save more, but then one error in a background
  task would end the whole program, downloads and all.
- To see what takes the room: `cargo rustc --release -p thrust-gui --bin thrust-gui -- -C
  link-arg=/MAP:app.map`. A release build takes three to five minutes now.

## Twenty-fourth round: a review from outside
- **ChatGPT read the whole source**; every point was checked in the code before anything was
  changed, and each fix in Rust has a test that fails on the old code.
- **Two torrents with one name** wrote into one folder, and one was "complete" with wrong bytes.
  `torrent::place` now holds the name (`Claim`) until the end. `<hash>.place` notes count too:
  a torrent that rests before its first byte has nothing else to show that a name is taken.
- **Files of a torrent chosen while it runs**: a write holds its file (`Store::with`), so `choose`
  cannot move the bytes away under it.
- **A torrent from the web leads to no private address** (`is_from_near`), and Windows hears only
  the site of a torrent, not the magnet link: trackers of closed groups put a key in it.
- **Packed answers** are refused in the middle of a download too, not only at its beginning.
- **Two downloads that move to one name at once** each get their own.
- **Cookie cleanup cost a sign-in**: a request without cookies was read as "never been here", but
  strict cookies are held back from links of other sites. Now all that is there stays. Only what
  appears while we look (about 0.1 s) is judged, by `wouldBeSent` in `trace.js`.
- **Strict cookies** go along with a download only from a page of the same site. If the site then
  refuses, the browser goes on by itself.
- **Not followed**: giving up where a drive has no locks; reading every piece again at each resume
  (each is safe on the disk before it is written down); no cleanup by default.
- **Open, to be measured first**: lines with delay and loss, a list of 1,000 downloads, the list
  being saved on the window's thread.

## Twenty-fifth round: the player
- **Discussed with ChatGPT first**, then measured. On the owner's laptop one graphics card decoded
  the film, the other one drew the page, and every picture went through the memory in between.
- **Now the pictures stay on the card** (`ring` in `cinema.rs`): the page makes four textures in
  DirectX 12, the engine opens them in DirectX 11 and paints on them. Both must use the same card,
  found by its number (`remember_card`). A picture is shown when the card has finished it, and its
  texture is free again when nobody has it any more (`Slot`). If any of it fails, the old way
  through the memory goes on. `pictures_stay_on_the_card` plays a real film in a test.
- **The page is drawn for a new picture, not all the time** (`Pace`), and Thrust uses the graphics
  card that saves power (`WGPU_POWER_PREF`, kept if somebody has set it).
- **Measured** full screen on the owner's laptop, old against new. HD, 24 pictures a second: 20 and
  about 11 percent of one processor (six runs, 8 to 15), 400 and 240 MB. 4K: 29 and 10 percent,
  430 and 290 MB (one run each, the test film is short). The NVIDIA card was at work before and
  sleeps now.
- **The small window** (`float.rs`) stays above all others, is pulled by its picture, takes the
  shape of the film again after somebody has pulled at its edge, and comes back where it was.
  Closing it stops nothing for good: the film waits on its page. The key is P.
- **Light, colours, filters, zoom, turning** (`tune.rs`) are worked out in `film.wgsl`. Nothing of it
  costs anything while nothing is changed. The wheel is for the sound, and zooms only while the
  panel is open or the film is larger already.
- **Subtitles** (`caption.rs`, `thrust::subs`): files beside the film, files of the person (also
  dropped), timing, size, and OpenSubtitles.com by fingerprint, then by name. It needs a key. The
  site was never asked for real yet, as there is no key: only a small server that answers like it.
  SubDL and SubSource have official ways in too, each with a key of its own: not built yet.
- **From the second look at the last fixes**: magnet links from outside lose addresses of the own
  network (`torrent::from_outside`); an unfinished torrent belongs to us only if our own note says
  so; on names that many people share, like github.io, strict cookies do not go along.

## Twenty-sixth round: any film, not only downloads
- The owner could not open other films. Now there is always a page "Player". A file that is no
  download is `Player::own` (`Own` in `player.rs`): it never goes into the list, its folder is its
  series, and only episodes of one show follow each other by themselves.
- Ways in: the button, a drop (the first of several plays), a path or link on the page, the command
  line, and "Open with" in Windows. `install.rs` (`offer_it`) only offers Thrust there; what opens
  films by a double click stays the person's choice.
- Where somebody stopped is in `Settings::stopped`, at most 200, and goes with the history.
- In the template Deep Field messages were seen on the page of the downloads only.

## Twenty-seventh round: all kinds of computers
- The owner pointed out that many people have an old card, none, or a weak computer. Measured first
  (with the card hidden): Windows then offers a card made of software, and the moving dots alone took
  more than 8 processors. **Now `card.rs` looks at the start**; without a real card tiny-skia draws the
  page and the dots rest: nothing at all while nothing moves.
- **Films without a card** (`plain.rs`): the same colours as `film.wgsl`, checked in a test. tiny-skia put
  every dot down through a calculation (1.5 processors full screen); ours copies (about 0.6). That is
  the one change in `vendor/iced_tiny_skia`.
- **VP9 and AV1 for everybody.** The engine of Windows opens WebM and MKV and plays Opus; only the decoder
  of the picture is missing, and it accepts one from our own process (`codec.rs`). If a computer has one
  from the shop of Microsoft, that is used. Chosen after a race: `rusty_vp9` (Apache-2.0) and `av1oxide`
  (BSD-2). `rav1d` without its assembler, which needs a tool at build time, took five times as long for
  AV1; `vp9-mt` has threads but is slower; `rav1d-safe` is AGPL.
- **By the card** (`hard.rs`, DXVA 11): both cards of the owner's laptop give the same dots as the
  processor, 8 and 10 bits, hidden pictures, odd sizes. Two traps: the structures of `dxva.h` have no gaps,
  and the NVIDIA driver crashes at the 25th AV1 picture if one asks for reports and never fetches
  them. So we ask for none. AV1's film grain is left out on the card. Very small films (under 128
  dots) go to the processor, as NVIDIA refuses them.
- **Measured** for 1080p full screen, 24 pictures a second, in percent of one processor of the owner's
  laptop: with a card VP9 6, AV1 7, H.264 7; without any card 71, 86 and 73.
- **The program grew from 21 to 30 MB**, nearly all of it `av1oxide` (the same code for many kinds of
  processors). Without the part for AVX-512 it would be 2 MB less, but that needs a copy of the library.
- **Too slow a computer** (`Lag` in `soft.rs`): work that piles up is counted. First pictures go that no
  other is built on (AV1 only; in VP9 the next one may need them), then all until the next whole one.
  The player says so once, for a moment. For films that Windows decodes, its own count of late
  pictures says it (`Late` in `cinema.rs`).
- HEVC stays out: it would need licenses for its patents. Windows plays it if the computer has the
  decoder from the shop of Microsoft.

## Twenty-eighth round: dots on springs
- The owner wanted better motion and finer dots, with the same shapes, colours and places. Before, the
  place of every dot was worked out anew for each picture, so nothing could swing or be thrown.
- **Now each dot has a place and a speed of its own**, kept on the card (`move_dots` in `dots.wgsl`, 36,000
  dots, no work for the processor). What the shape was before is the `home` they are pulled to. The
  shape turns by itself and takes them along; the spring is for what comes on top: another shape, the
  pointer, a click. Without that every shape would be a little late and smeared.
- **The same at any number of pictures a second**: one step is a matrix, and it is raised to the power of the
  time that has gone by. At 30, 120 and 144 a second half of the dots are within 0.02 points of
  where they are at 60.
- A click bursts only on a free place, as buttons keep theirs. The dots capture nothing.
- Dots are 1 to 2.1 points (the few bright stars were larger before), with an edge that covers parts
  of a pixel. What they cover less they give as light.
- Fewer dots on a slow computer (`Pace`), never fewer than 4,000. They are in no order, so any part of
  them forms the whole shape. If Windows is told to show no animations, the shape stands still.

## Twenty-ninth round: lighter and faster as a whole
- **Measured first, and the guesses were wrong.** Not the dots cost the card, but handing over a picture:
  an empty one cost three quarters of a full one. So there are fewer: 60 a second only while the pointer,
  a click or a new shape is at work, or the shape is fast; 30 while it only turns; 20 for the screen of
  dots, which stands still; none after a minute without anybody and without a download.
- **The start** took 1.1 seconds. wgpu asked every graphics card of the computer what it can, the shaders were
  made one after the other, and nothing was shown before that. Now only the wanted card is asked (the large
  one of a laptop sleeps on), the shaders are made side by side while the window opens, the fonts are
  read meanwhile, and the dots come a moment after the page.
- What is left of the start is Windows itself: opening the surface of the window loads the drivers of
  both cards (0.2 seconds). Loading them earlier on another thread did not help, and drawing through
  DirectComposition does not work with the window library.
- **Memory**: the shaders and fonts leave a lot behind. `system::tidy_memory` gives it back six seconds after the
  start, and when the window goes to the back without work.
- **Threads**: one for each processor (16) downloaded no faster than four, for a third more work.
- **Size stayed at 31.1 MB.** Tried and taken back: `av1oxide` without its part for AVX-512 is 1.8 MB less, but
  AV1 without a card then takes a fifth more (88 and 106 percent of one processor, 1080p); the JPEG
  library compiled for size is 24 KB less. What is left is what the program can do.
- **Before and after** on the owner's laptop, window in front, nothing downloading: first picture 1166 and 424 ms;
  work of the card 350 and 186 thousandths of a second each second for the galaxy, 151 and 109 for the screen;
  of the processor 198 and 111, 86 and 73 million cycles; threads 45 and 32. Memory of its own 152 and
  137 MB; in use at the moment 136 and 14 MB, which is mostly memory handed back that Windows can
  give to others, not memory that is no longer needed. AV1 without a card is as before.

## Thirtieth round: folders by subject
- The engine was the root of the project and the window a folder inside of it, with 24 and 34 files side by
  side. Now both are in `crates`, and inside there is a folder for each subject. `docs/ARCHITECTURE.md` is the map.
- The four largest files (1,700 to 2,700 lines) are split where their own section lines were: the engine,
  torrents, the window with its tests, and the pictures of a film. Nothing was rewritten: long
  arms of the message table became functions, that is all. The same tests pass, as many as before.
- What a browser gets is alone in `extension/src`, so that tests cannot slip into it. Its files stay side by
  side, as their places are part of what installed browsers know.
- **Size**: the setup asks Windows to keep the program compressed (`pack` in `install.rs`, the same as
  `compact /exe:lzx`): 31.1 MB take 11.9 MB of the disk. Setup takes 2.2 seconds, 1.2 of them for this. The first
  picture is as fast as before: 0.40 seconds, and 1.04 instead of 1.07 for a copy that was never started.
  Not measured: the first start after the computer was off, as Windows keeps files in memory until then.
- Whoever opens such a file for writing makes Windows unpack it for good. So the new copy is packed before it takes
  its place, and `is_free` may only look at a program that is about to be replaced. If packing fails (no NTFS), the
  program is installed as it is.

## Thirty-first round: posts, and always the video that plays
- **Why the wrong film came**: a video without an address was matched by its length alone, and if nothing fitted, by
  what the page had loaded last. Feeds load the next clips early, so that was often another one.
- **Now the page says whose a video is.** TikTok and Instagram are made with React, which keeps beside every
  element what it was made of. `tap.js` (inside the page) reads that for the one element our script asks about, and
  takes the present state: React keeps an older one too, and it looks the same. `posts.js` knows the two shapes in which such sites
  describe posts (looked at signed out, December 2026) and matches by address, list, or number. The length only says no.
  If two films are equally long and the page says nothing, none is taken from the page's data.
- **Pictures** of posts get the button too, in the size they were sent in. Other pictures do not: browsers save those.
- **Posts with several**: "This one (2 of 5)" or "All 5". All of them go through `add_many`, which now takes names
  and films without a link. They wait in the list; no window asks about each.
- The button also stays away from what is cut off: in rows to swipe, the next picture lies unseen beside the row.
- `/feed` in `tricks/serve.mjs` has all this: two clips of one length, an old state of React, and a row to swipe.
- **Tried on the real sites, signed out** (public posts of NASA): a TikTok video (720x1280, 36 seconds), and from Instagram a reel
  (73 seconds), a picture (1440x1440) and a row of two pictures. All five files came whole, the films with sound.
  Not tried: photo posts on TikTok (a puzzle for people came, and that is where we stop; their data was read in a normal
  browser and has the shape of the tests), rows with videos on Instagram, and everything behind a sign-in.

## Thirty-second round: all videos and pictures of a page
- `gallery.js` is a panel over the page, not a page of its own: sites load more only when they are scrolled in front of
  somebody, and some refuse their pictures elsewhere. The menu puts it there (`jobs.gallery`); `gather` in `player.js` says
  what there is, `belong` in `posts.js` which posts are of this page. It is not there for sites in `PLAYED`.
- **Strangers**: sites load posts of others for later. On "/@name" only that person's count, and what is linked there, also
  while nothing of theirs has come. The first try on TikTok offered six clips of strangers; now none.
- Covers of videos are not offered as pictures. A small picture that leads to a large file gives the large one.
- "Load more" stops after five looks without anything new, at 2,000, or when a question of the site holds the page.
- **Found on the way**: numbers in one paragraph were compared with each other and looked like a countdown, so an article of
  Wikipedia was taken for a waiting page and got the shield. And the shield took our own panel for a false box.
- **Tried signed out**: Instagram gives the pictures of its grid (640 dots, no videos). TikTok gave a Chrome
  without a person no grid at all; in a normal browser its answers (16 posts for each scroll, also with several pictures) have the
  shape of the tests. Wikipedia: pictures come as the page is scrolled. Not tried: anything behind a sign-in.

## Thirty-third round: playlists, and one folder for what belongs together
- **Use cases** were talked through with ChatGPT. Taken: courses (order and numbers), music (one size for
  all), long lists (search in the titles, Shift for a range, "all" goes on to the end of the list), lists that grow ("saved" marks), breaks
  ("Go on"), private lists (the browser's own sign-in), videos that are gone or live (marked, numbers stay), and one that is in the
  list twice (saved once). Not taken: several at once, watching lists by itself, endless tries, a sync that deletes.
- **It stays in the open page of the list**: the videos play one by one in the small unseen frame that single ones use.
  The person sees the tab, and can stop it there. The queue is written down after each video.
- Three stops of the site in a row end the queue: it is not asked for all the rest.
- **A link pasted into Thrust** opens the list in the browser with `#thrust-list`, which makes the panel come by itself. Thrust
  asks the site for nothing. Mixes ("RD..") have no page and are left alone.
- **Folders**: `Offer::folder`. For pictures of pages and posts Thrust counts on from the highest number in the folder.
  Nobody is asked about each, and they are not sorted by kind.
- A name with "1/2" in it lost everything before the stroke, as names were read like paths. Now it becomes "1-2".
- **The beep** people heard came from our tests: the test films have a tone, and the unseen browser played it aloud. Muted.
- **Tried on YouTube, signed out**: the reader finds all 24 videos of a public list with names, lengths and places. Saving there was only
  tried with the test site: YouTube stops browsers that a program drives.

## Thirty-fourth round: beside the clock
- **Asked, not assumed**: Microsoft's rules for that area say that a program asks before it puts a lasting icon there. The first X
  shows a strip in the window: "Stay beside the clock" or "Quit". The answer is remembered (`Settings::on_close`), and is in
  Settings, General. Esc leaves the window open; X a second time quits. Without that wish there is no icon at all.
- `system/tray.rs` is our own, about 200 lines on `Shell_NotifyIconW`, no new library. It lives on a thread with a window that
  nobody sees. That window is not "message-only", as those do not hear when the taskbar starts again (`TaskbarCreated`).
- Hidden means `Mode::Hidden`: nothing is drawn, downloads go on, songs too, a film in the main window pauses. Everything that shows the main
  window goes through `come_forward`, never through `minimize` alone.
- "Quit" there asks as before if a download would be lost, and brings the window back for it. `Ask::Leave` (an update) really ends it.
  A countdown to sleep or shut down brings the window back, as the way to stop it is there.
- A start by a browser goes straight there, for those who chose it.
- **Tried with the real icon** in a copy of its own: hide, click, menu in both languages, second start, a new taskbar, quit.
- **Measured** (release, hidden): 2 MB in use and 0.0 % of a core with nothing to do; 0 to 3 % of a core while it downloads.
- **Found on the way**: `the_card_makes_the_same_pictures` failed when the computer was busy, as our decoder leaves pictures out then. The
  test tells it now that there is time.

## Thirty-fifth round: the menu beside the clock, and a second look at the code
- **Talked through with ChatGPT**, which read the code on GitHub. The menu: open, the copied link, pause and resume, speed limit, when
  everything is finished, the folder, the last five, quit. Not taken: settings (one click away in the window) and a menu we draw ourselves.
- The clipboard is read only at the moment the menu opens, and links are never written out in it: they may hold a key.
- Programs, scripts and unknown kinds of files are shown in their folder from there, not started; films and such open.
- **Dark menus**: Windows has no written down way for it. We call numbers 135 and 136 of `uxtheme.dll`, as browsers and editors do; if they
  are missing, the menu stays light.
- All calls about the icon are made on its own thread now (`gone` sends a message), so nothing can put it back while it is taken away.
- `app/beside.rs` has what the menu offers and does, `system/tray.rs` how Windows shows it.
- **Found in that review and mended**: (1) videos added to a playlist while one was on its way made the wrong one count as done: `after` goes
  by the video now, and changes of the queue take turns; (2) the computer could go to sleep between two videos of a playlist
  (`keep::busy`, three minutes after the last piece); (3) a kept film was "accepted" before the list was on the disk, and its pieces were
  deleted if the answer got lost; (4) the last picture of a film was let go while the card could still be drawing it.
- **A hidden window was slow to act**: "Quit" beside the clock took up to 20 seconds. iced keeps answers that are ready at once until the
  next event, and a window that is not drawn has none. `App::update` makes such answers wait a moment, as those wake it. A test that failed
  once in three runs led there: the menu itself had only been closed by a click elsewhere.
- **Seen, not mended yet**: a name on the web that leads to an address at home (`is_public` looks at the name only); a crash
  between moving a file and writing the list; ranges that a server packs although we asked it not to, for .gz and such; "All videos of a
  page" marks what Thrust has refused as done; the list is written on the thread of the window; cookies that a page sets very early.

## Thirty-sixth round: groups in the list
- **What others do**: JDownloader puts links into packages (the parts of an archive together, loose ones into one of their own), VLC
  shows a playlist as one entry that opens. For tables that open and boxes with three states the W3C has written patterns; ours follow them.
- `group.rs`: a `Group` has a name, perhaps a folder of its own, and whether it is open; an `Item` knows its group. Ids come from one
  counter, so `more`, `chosen` and `Do::Mark` take both. A group of one is shown as a plain download.
- **What makes a group**: what a page, a post or a playlist put into one folder (the folder is how later ones find it, also after it was
  moved); links chosen from one page or handed over by Click'n'Load (`Offer::group`, no folder); pasted links with a common name
  (`film.part1.rar`, `Show.S01E01`) or five and more from one site. Two links with nothing in common stay alone. A torrent is one download anyway.
- **Acting on it** acts on those of its files that can be seen: a tab or a search leaves the others alone, also when deleting. Moving takes the
  folder along if all of it moves. "Try again" is only for those with a problem. "Ungroup" touches no file.
- `view::rows` is what the list shows, `view::shown` every download in it. A search that hits only something inside opens the group for that time.
- **Old lists**: `state.json` has version 2. Numbered files in one folder of their own become a group once, at the first start.
- Beside the clock a group stands once under "Last finished", and opens its folder.
- Narrow cards leave facts out now, so words do not break into two lines.
- Instagram calls bright JPEGs `jpegr`; they are saved as `.jpg` now, as no program knows the other ending.
- The three chevrons were drawn into `icons.ttf` by numbers (Lucide's own lines: 24 units, stroke 2, round ends).

## Thirty-seventh round: files that were deleted elsewhere
- The owner deleted 68 files in the file manager; the list went on saying "Finished", with buttons that could not work.
- **What others do**: qBittorrent marks such an entry "Missing files" and waits for the person; Chrome does not watch the disk
  either, it looks when somebody asks, at most every ten seconds. Ours looks when the window comes forward and at the start.
- Grey card, "The file is no longer there", "Download again" and "Remove from list". A group says how many. From two on there is one
  quiet line above the list with "Clear leftovers"; its X holds until there are more. Nothing leaves the list by itself.
- **A drive that is not connected is not a deleted file** (`Found::Away`): marked, never cleared. A file that may not be looked at counts as there.
- "Download again" for a film that only its page had (`#film-`) opens that page: the link alone would only fetch the page itself.
- **Leftovers of our own**: removing Thrust leaves the program in the temp folder, as it cannot delete itself while it runs. The next
  installation clears that away.

## Next
0. What the thirty-fifth round has seen and not mended; then updates that are signed and look for themselves.
1. Videos, part three: subtitles of streams, recording live ones, cookies for other
   servers of a stream, WebM.
2. The player: HDR (ten bits play, but bright films look flat), subtitles
   inside of MKV files. A key for OpenSubtitles.com that belongs to Thrust: whoever builds it
   gives it in `THRUST_SUBS_KEY`; the owner has to make it there.
3. Firefox: `started_by_browser()` knows only Chrome's way of starting us, and
   Mozilla has to sign the extension.
4. The license is MIT (the owner chose it on 18 December 2026); all 500 or so
   libraries allow that. Before a release: a file with the license texts of those
   libraries, as they ask for, shipped with the program. Then code signing. The setup
   does not look for updates by itself yet.
5. README with pictures, contributing guide, changelog, releases.
