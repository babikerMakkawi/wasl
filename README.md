# Wasl (وصل)

A download program that does not lose your progress. Written in Rust, made for
Windows first, and the same code runs on Linux and macOS.

**Status: early.** The window app, the download engine and a command-line
program work. The installer and the browser extension come next. "Wasl" is a
working name.

## Try it

Open `wasl-gui.exe` and paste a link. One window, no pop-ups, in English and
Arabic. Ctrl+V works anywhere in it, and a link you copied elsewhere is offered
when you come back. Closing it is safe: unfinished downloads continue next time.

There is also a program for the terminal:

```
wasl get https://example.com/big.iso
wasl get https://example.com/big.iso --mirror https://other.example/big.iso --sha256 <fingerprint>
wasl resume big.iso --link https://example.com/new-link
wasl list
```

`wasl get --help` shows everything: speed limit, cookies, folder, connections.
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
stored in the `.part.wasl` file until the download is finished. The window keeps
its list, with the links, in `%APPDATA%\Wasl` until you remove them from it.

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
| `gui/src/main.rs`, `gui/src/view.rs` | What the window does and how it looks |
| `src/engine.rs` | Connections, retries, resume, mirrors, final check |
| `src/pieces.rs` | Who downloads which piece |
| `src/journal.rs` | Crash-safe memory of a download |
| `src/net.rs` | Requests, redirects, published mirrors and fingerprints |
| `src/sources.rs`, `src/tuner.rs` | Server limits, number of connections |
| `src/storage.rs`, `src/filename.rs` | Disk writing, safe file names |
| `src/error.rs` | Every error with a plain-words fix |

Other Rust programs can use the engine too: `wasl::download()` returns a handle
that reports progress four times a second, including a map of the pieces. Any
program can read `wasl get <link> --json`.

## Build and test

```
cargo run --release -p wasl-gui         # the window
cargo build --release --workspace       # both programs, in target/release
cargo test --workspace
WASL_SEEDS=30 cargo test total_chaos     # a longer torture run
cargo run --release --example testserver # a local server to play with
```

The tests run against a server that misbehaves on purpose: cut connections,
dead links, wrong mirrors, silent lines, connection limits and more.

## Limits

- Servers without range support cannot resume. The program says so.
- Copy-protected (DRM) streams are not supported and will not be.
- No torrents or FTP yet.
- Without a fingerprint, a mirror is checked by comparing samples, not every byte.
