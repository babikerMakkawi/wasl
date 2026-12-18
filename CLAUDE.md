# Wasl: notes for Claude Code

## First run on this PC (do this once, then delete this section)
The project was copied here from a cloud session, which could not write the
`.git` and `.github` folders. Restore them:
```
git init -b main
git fetch setup/history.bundle main:main-history
git reset --soft main-history && git branch -D main-history
git status            # only CLAUDE.md and setup/ should show as changed
mkdir .github\workflows && move setup\ci.yml .github\workflows\ci.yml
del setup\history.bundle && rmdir setup
```
Then check the toolchain (`rustup`, Visual Studio Build Tools with C++), run
`cargo test`, and create the public GitHub repo with `gh repo create`.
The `.cargo/config.toml` from the cloud only set a Linux-to-Windows linker
and is not needed here.

Wasl is a download manager written fully in Rust. Windows comes first; the same
code must keep building for Linux and macOS. "Wasl" (وصل) is a working name.

## What the owner wants
- **Fully Rust and very fast**, both the app and the download speed. No web view,
  no Electron, no JavaScript UI.
- **A real Windows app with a window**, not a command-line tool.
- **UI/UX better than IDM**: calm, modern, one window, no pop-ups.
- **Arabic and English**, with proper right-to-left layout.
- **Research before each real decision** (library, protocol, design pattern) and
  say what the research found.
- Plain, short explanations. The owner reads Arabic and English.

## Layout
- `src/` is the download engine (library `wasl`) plus a command-line program
  (`src/main.rs`). Tested and working. Read `README.md` for how it works.
- `tests/engine.rs` runs real downloads against a server that misbehaves on
  purpose (`tests/common/mod.rs`). Keep every test passing.
- `gui/` is the window app, **started but not finished**. See `HANDOFF.md`.

## Commands
```
cargo test                                # everything (about 3 minutes)
cargo test --test engine <name>           # one engine test
WASL_SEEDS=30 cargo test total_chaos      # long torture run
cargo run --release -- get <link>         # command-line program
cargo run --release --example testserver  # local misbehaving server on :8099
```

## Rules for the engine
- Never produce a wrong file. A clear error is always better.
- Never lose finished pieces. The journal must stay crash-safe.
- Cookies and headers go only to the site they belong to, never to mirrors or
  redirect targets, and are never written to disk.
- Do not add more connections than help; servers must be treated fairly.
