//! cargo run --release --example testserver -- [MB] [bytes per second per connection]
//! A local server for trying things out by hand. Prints its address and the
//! SHA-256 of the file. Create a file named "down" next to it to cut the line.

#[path = "../tests/common/mod.rs"]
mod common;

#[tokio::main]
async fn main() {
    use sha2::Digest;
    let mut a = std::env::args().skip(1);
    let mb: usize = a.next().and_then(|v| v.parse().ok()).unwrap_or(50);
    let rate: usize = a.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let port: u16 = a.next().and_then(|v| v.parse().ok()).unwrap_or(8099);
    let data = common::noise(mb << 20, 7);
    let sha: String = sha2::Sha256::digest(&data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let mut r = common::Rules::new(data);
    r.rate = (rate > 0).then_some(rate);
    let s = common::Server::start_on(r, port).await;
    println!("{}\nsha256 {sha}", s.url("test.bin"));
    loop {
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        s.down.store(
            std::path::Path::new("down").exists(),
            std::sync::atomic::Ordering::SeqCst,
        );
    }
}
