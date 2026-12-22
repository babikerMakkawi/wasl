//! Films that come in pieces: reading their lists, fetching the pieces, joining them.

pub mod dash;
pub mod hls;
pub mod join;
pub mod kept;
pub mod mp4;
pub mod parts;
pub(crate) mod stream;
pub mod ts;
