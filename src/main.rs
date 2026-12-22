//! The command line, and a simple question-and-answer mode for people who
//! just double-click the program.

use clap::{Args, Parser, Subcommand};
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use thrust::search::{Finder, Place};
use thrust::{Error, Finished, Job, Options, Phase, Progress, Torrents, download, engine, torrent};

#[derive(Parser)]
#[command(
    name = "thrust",
    version,
    about = "Downloads files reliably. Run it without arguments to be asked for a link."
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Download a link, a magnet link or a .torrent file (continues by itself
    /// if it was started before)
    Get {
        link: String,
        #[command(flatten)]
        common: Common,
        /// Save under this name
        #[arg(long)]
        name: Option<String>,
        /// Folder to save in
        #[arg(short, long, default_value = ".")]
        out: PathBuf,
        /// Replace an existing file with the same name
        #[arg(long)]
        overwrite: bool,
        /// Throw away a started download and begin again
        #[arg(long)]
        restart: bool,
        /// Streamed films: at most this many lines, for example 720
        #[arg(long)]
        quality: Option<u32>,
        /// Save the page even if the link leads to a web page
        #[arg(long)]
        allow_html: bool,
    },
    /// Continue an unfinished file
    Resume {
        file: PathBuf,
        /// New link, if the old one has expired
        #[arg(long = "link")]
        new_link: Option<String>,
        #[command(flatten)]
        common: Common,
    },
    /// Search for torrents in free and public collections
    Search { words: Vec<String> },
    /// Show unfinished downloads in a folder
    List {
        #[arg(default_value = ".")]
        folder: PathBuf,
    },
}

#[derive(Args)]
struct Common {
    /// Another address with the same file (can be repeated)
    #[arg(long)]
    mirror: Vec<String>,
    /// Expected SHA-256 of the file
    #[arg(long)]
    sha256: Option<String>,
    /// Most connections at once
    #[arg(short = 'c', long, default_value_t = 16)]
    connections: usize,
    /// Most connections to one server
    #[arg(long, default_value_t = 8)]
    per_server: usize,
    /// Speed limit per second, for example 2M or 500K
    #[arg(long, value_parser = parse_size)]
    limit: Option<u64>,
    /// Extra request header "Name: value" (can be repeated)
    #[arg(short = 'H', long, value_parser = parse_header)]
    header: Vec<(String, String)>,
    /// Cookie text copied from the browser
    #[arg(long)]
    cookie: Option<String>,
    /// Page the link was on
    #[arg(long)]
    referer: Option<String>,
    #[arg(long)]
    user_agent: Option<String>,
    /// Print progress as JSON lines, for other programs
    #[arg(long)]
    json: bool,
}

fn parse_size(s: &str) -> Result<u64, String> {
    let t = s.trim().to_ascii_uppercase();
    let t = t.trim_end_matches("/S").trim_end_matches('B');
    let (n, m) = match t.chars().last() {
        Some('K') => (&t[..t.len() - 1], 1u64 << 10),
        Some('M') => (&t[..t.len() - 1], 1 << 20),
        Some('G') => (&t[..t.len() - 1], 1 << 30),
        _ => (t, 1),
    };
    match n.trim().parse::<f64>() {
        Ok(v) if v > 0.0 && v.is_finite() => Ok((v * m as f64) as u64),
        _ => Err("use a number like 500K or 2M".into()),
    }
}

fn parse_header(s: &str) -> Result<(String, String), String> {
    let (k, v) = s.split_once(':').ok_or("use the form \"Name: value\"")?;
    let (k, v) = (k.trim(), v.trim());
    let good = !k.is_empty()
        && k.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !good || v.chars().any(char::is_control) {
        return Err("use the form \"Name: value\"".into());
    }
    Ok((k.into(), v.into()))
}

impl Common {
    fn options(&self) -> Options {
        let mut o = Options {
            mirrors: self.mirror.clone(),
            sha256: self.sha256.clone(),
            max_connections: self.connections,
            per_server: self.per_server,
            limit: self.limit,
            ..Default::default()
        };
        o.session.headers = self.header.clone();
        for (k, v) in [("Cookie", &self.cookie), ("Referer", &self.referer)] {
            if let Some(v) = v {
                o.session.headers.push((k.into(), v.trim().into()));
            }
        }
        o.session.user_agent = self.user_agent.clone();
        o
    }
}

// More threads are no faster, they only cost more.
#[tokio::main(worker_threads = 4)]
async fn main() -> std::process::ExitCode {
    let cli = Cli::parse();
    let code = match cli.command {
        None => interactive().await,
        Some(Command::List { folder }) => list(&folder),
        Some(Command::Search { words }) => search(&words.join(" ")).await,
        Some(Command::Get {
            link,
            common,
            name,
            out,
            overwrite,
            restart,
            quality,
            allow_html,
        }) => {
            let o = Options {
                dir: out,
                name,
                overwrite,
                restart,
                quality,
                allow_html,
                ..common.options()
            };
            report(run(Job::Get(link), o, common.json).await, common.json)
        }
        Some(Command::Resume {
            file,
            new_link,
            common,
        }) => report(
            run(
                Job::Resume { file, new_link },
                common.options(),
                common.json,
            )
            .await,
            common.json,
        ),
    };
    std::process::ExitCode::from(code)
}

/// Where things are remembered between two runs.
fn home() -> PathBuf {
    let home = ["APPDATA", "XDG_CONFIG_HOME", "HOME"]
        .iter()
        .find_map(std::env::var_os)
        .map_or_else(std::env::temp_dir, PathBuf::from);
    home.join("Thrust")
}

fn torrents() -> Arc<Torrents> {
    let dir = home().join("torrents-cli");
    Arc::new(Torrents::new(dir, Default::default()))
}

async fn run(job: Job, mut opts: Options, json: bool) -> thrust::Result<Finished> {
    let mut job = job;
    if let Job::Get(link) = &job {
        let file = Path::new(link);
        let is_file = link.to_lowercase().ends_with(".torrent") && file.is_file();
        if is_file || torrent::is_magnet(link) {
            let all = torrents();
            if is_file {
                job = Job::Get(all.adopt(&std::fs::read(file)?, None)?);
            }
            opts.torrents = Some(all);
        }
    }
    let h = download(job, opts);
    let stop = h.stopper();
    let ctrl_c = tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            stop.cancel();
        }
    });
    let mut rx = h.progress.clone();
    let screen = std::io::stdout().is_terminal();
    let painter = tokio::spawn(async move {
        let mut note = None;
        let mut last_line = std::time::Instant::now() - Duration::from_secs(60);
        while rx.changed().await.is_ok() {
            let p = rx.borrow_and_update().clone();
            if json {
                println!("{}", serde_json::to_string(&p).expect("plain data"));
                continue;
            }
            if p.note != note {
                note = p.note.clone();
                if let Some(n) = &note {
                    println!("{}{n}", if screen { "\r\x1b[K" } else { "" });
                }
            }
            if screen {
                print!("\r\x1b[K{}", line(&p));
                let _ = std::io::stdout().flush();
            } else if last_line.elapsed() > Duration::from_secs(5) {
                last_line = std::time::Instant::now();
                println!("{}", line(&p));
            }
        }
    });
    let r = h.wait().await;
    let _ = painter.await;
    ctrl_c.abort();
    if screen && !json {
        print!("\r\x1b[K");
    }
    r
}

fn line(p: &Progress) -> String {
    let got = size(p.received);
    match p.phase {
        Phase::Connecting => "Connecting...".into(),
        Phase::Searching => format!("Looking for people who have it... {got}"),
        Phase::Checking => format!("Checking the file... {got}"),
        Phase::WaitingForInternet => {
            format!("Waiting for the internet. {got} is safe; it continues by itself.")
        }
        _ => {
            let total = p.size.map_or("?".into(), size);
            let pct = p
                .size
                .filter(|s| *s > 0)
                .map_or("".into(), |s| format!("{:3}% ", p.received * 100 / s));
            let left = p
                .seconds_left
                .map_or("".into(), |s| format!("  {} left", time(s)));
            let n = p.connections;
            format!(
                "{}{pct}{got} of {total}  {}/s{left}  {n} connection{}",
                bar(&p.map),
                size(p.speed as u64),
                if n == 1 { "" } else { "s" }
            )
        }
    }
}

/// 64 cells become 32 blocks that fill in where the pieces really are.
fn bar(map: &str) -> String {
    if map.is_empty() {
        return String::new();
    }
    let d: Vec<u32> = map.chars().filter_map(|c| c.to_digit(10)).collect();
    let s: String = d
        .chunks(2)
        .map(|c| match c.iter().sum::<u32>() / c.len() as u32 {
            0 => '░',
            1..=4 => '▒',
            5..=8 => '▓',
            _ => '█',
        })
        .collect();
    format!("{s} ")
}

fn size(b: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let (mut v, mut i) = (b as f64, 0);
    while v >= 1024.0 && i < 4 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{b} B")
    } else {
        format!("{v:.1} {}", U[i])
    }
}

fn time(s: u64) -> String {
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m {:02}s", s / 60, s % 60),
        _ => format!("{}h {:02}m", s / 3600, s % 3600 / 60),
    }
}

fn report(r: thrust::Result<Finished>, json: bool) -> u8 {
    match r {
        Ok(f) => {
            if json {
                println!("{}", serde_json::json!({ "finished": f }));
            } else {
                let v = if f.verified {
                    ", fingerprint correct"
                } else {
                    ""
                };
                println!("Done: {} ({}{v})", f.path.display(), size(f.size));
            }
            0
        }
        Err(e) => {
            if json {
                println!(
                    "{}",
                    serde_json::json!({ "error": { "code": e.code(), "message": e.to_string(), "fix": e.fix() } })
                );
            } else {
                println!("{e}.\n{}", e.fix());
            }
            if e == Error::Cancelled { 130 } else { 1 }
        }
    }
}

async fn search(text: &str) -> u8 {
    let finder = Finder::new(home().join("search"));
    for place in [Place::Archive, Place::Academic, Place::Free] {
        match finder.ask(&place, text).await {
            Ok(hits) => {
                println!("\n{}: {}", place.name(), hits.len());
                for h in hits.iter().take(10) {
                    let size = h.size.map_or(String::new(), size);
                    println!("{size:>9}  {}\n           {}", h.title, h.link);
                }
            }
            Err(e) => println!("\n{}: {e}", place.name()),
        }
    }
    0
}

fn list(folder: &Path) -> u8 {
    let all = engine::unfinished(folder);
    if all.is_empty() {
        println!("No unfinished downloads here.");
    }
    for (t, h, share) in all {
        println!(
            "{:3.0}%  {:>9}  {}",
            share * 100.0,
            size(h.size),
            t.display()
        );
    }
    0
}

// ------------------------------------------------------------ double-click

fn ask(q: &str) -> Option<String> {
    print!("{q} ");
    let _ = std::io::stdout().flush();
    let mut s = String::new();
    match std::io::stdin().lock().read_line(&mut s) {
        Ok(n) if n > 0 => Some(s.trim().trim_matches('"').to_string()),
        _ => None,
    }
}

fn downloads_folder() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    home.map(|h| PathBuf::from(h).join("Downloads"))
        .filter(|d| d.is_dir())
        .unwrap_or_else(|| ".".into())
}

async fn interactive() -> u8 {
    let dir = downloads_folder();
    println!(
        "Thrust {}  -  files are saved in {}\n",
        env!("CARGO_PKG_VERSION"),
        dir.display()
    );
    for (t, h, share) in engine::unfinished(&dir) {
        let name = t
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let q = format!(
            "Continue \"{name}\" ({:.0}% of {})? [Y/n]",
            share * 100.0,
            size(h.size)
        );
        match ask(&q) {
            None => return 0,
            Some(a) if a.to_ascii_lowercase().starts_with('n') => {}
            _ => {
                guided(
                    Job::Resume {
                        file: t,
                        new_link: None,
                    },
                    &dir,
                )
                .await
            }
        }
    }
    loop {
        match ask("Paste a link (or press Enter to close):") {
            None => return 0,
            Some(l) if l.is_empty() => return 0,
            Some(l) => guided(Job::Get(l), &dir).await,
        }
        println!();
    }
}

/// Run a download and offer the obvious fix when something is wrong.
async fn guided(mut job: Job, dir: &Path) {
    let mut o = Options {
        dir: dir.into(),
        ..Default::default()
    };
    loop {
        println!("Press Ctrl+C to pause.");
        let r = run(job.clone(), o.clone(), false).await;
        let e = r.as_ref().err().cloned();
        report(r, false);
        match (&e, &job) {
            (Some(Error::LinkExpired), _) => {
                let file = match &job {
                    Job::Resume { file, .. } => Some(file.clone()),
                    Job::Get(l) => engine::unfinished(dir)
                        .into_iter()
                        .find(|x| x.1.url == *l)
                        .map(|x| x.0),
                    Job::Torrent(_) | Job::Share(_) => None,
                };
                let Some(file) = file else { return };
                match ask("Paste the new link (or press Enter to do it later):") {
                    Some(l) if !l.is_empty() => {
                        job = Job::Resume {
                            file,
                            new_link: Some(l),
                        }
                    }
                    _ => return,
                }
            }
            (Some(Error::FileChanged | Error::HashMismatch { .. }), Job::Get(_)) if !o.restart => {
                match ask("Start again from the beginning? [y/N]") {
                    Some(a) if a.to_ascii_lowercase().starts_with('y') => o.restart = true,
                    _ => return,
                }
            }
            _ => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_times() {
        assert_eq!(parse_size("2M"), Ok(2 << 20));
        assert_eq!(parse_size("1.5 mb/s"), Ok(1572864));
        assert_eq!(parse_size("500k"), Ok(500 << 10));
        assert!(
            parse_size("fast").is_err() && parse_size("0").is_err() && parse_size("-1").is_err()
        );
        assert_eq!(size(1536), "1.5 KB");
        assert_eq!(time(3725), "1h 02m");
    }

    #[test]
    fn headers() {
        assert_eq!(parse_header("X-A: b: c"), Ok(("X-A".into(), "b: c".into())));
        assert!(parse_header("bad").is_err() && parse_header("a b: c").is_err());
    }

    #[test]
    fn help_is_consistent() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }
}
