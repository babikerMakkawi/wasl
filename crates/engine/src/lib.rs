//! Thrust: a download engine that does not lose your progress.
//!
//! There are three kinds of downloads, each in a folder of its own: files from the
//! `web`, streamed `film`s and `torrent`s. They share the disk (`storage`), the names
//! of files and the errors. `docs/ARCHITECTURE.md` shows how it fits together.

pub mod error;
pub mod filename;
pub mod film;
pub mod play;
pub mod search;
pub mod storage;
pub mod subs;
pub mod torrent;
pub mod web;

pub use error::{Error, Result};
pub use film::stream::{Size, sizes};
pub use torrent::{ShareJob, TorrentFile, TorrentJob, Torrents};
pub use web::{Finished, Handle, Homes, Job, Lane, Limiter, Options, Phase, Progress, download};
