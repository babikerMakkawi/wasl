//! Gives a file or folder as a torrent, only to this computer, to try Thrust
//! without the internet: `cargo run --example seeder -- <path> [KB per second]`
//! Then give the printed link to Thrust, started with THRUST_ALONE=1.

use librqbit::{CreateTorrentOptions, ListenerOptions, Session, SessionOptions};
use std::num::NonZeroU32;

#[tokio::main]
async fn main() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let mut args = std::env::args().skip(1);
    let path = std::path::PathBuf::from(args.next().expect("a path"));
    let speed: Option<u32> = args.next().and_then(|s| s.parse().ok());
    let mut o = SessionOptions {
        dht: None,
        disable_trackers: true,
        disable_local_service_discovery: true,
        listen: Some(ListenerOptions {
            listen_addr: "127.0.0.1:0".parse().unwrap(),
            ipv4_only: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    o.ratelimits.upload_bps = speed.and_then(|s| NonZeroU32::new(s << 10));
    let s = Session::new_with_opts(".".into(), o).await.unwrap();
    let (t, _h) = s
        .create_and_serve_torrent(&path, CreateTorrentOptions::default())
        .await
        .unwrap();
    println!(
        "magnet:?xt=urn:btih:{}&x.pe={}",
        t.info_hash().as_string(),
        s.listen_addr().unwrap()
    );
    std::future::pending::<()>().await
}
