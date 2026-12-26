//! Tries the real network with your own account: logs in, searches, and downloads the
//! best small file into a folder. Shares nothing.
//!
//! Set SOULSEEK_USER and SOULSEEK_PASSWORD, then
//! `cargo run --release -p soulseek --example try -- "<search>" <folder>`

use anyhow::{Context, Result, anyhow, bail};
use soulseek::{Account, Client, Refused, SERVER, Status, best};
use std::path::Path;
use std::time::{Duration, Instant};

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let (query, to) = args.next().zip(args.next()).context("usage: try \"<search>\" <folder>")?;
    let var = |n: &str| std::env::var(n).with_context(|| format!("set {n}"));
    let account = Account {
        username: var("SOULSEEK_USER")?,
        password: var("SOULSEEK_PASSWORD")?,
        port: 2234,
        share: vec![],
        server: SERVER.into(),
    };
    let t = Instant::now();
    let mut c = Client::new(&account)?;
    c.connect().map_err(|(Refused::Login(e) | Refused::Network(e))| anyhow!(e))?;
    println!("logged in after {:.1} s", t.elapsed().as_secs_f64());

    c.search(&query)?;
    for _ in 0..5 {
        std::thread::sleep(Duration::from_secs(3));
        println!("{} users answered", c.answers(&query));
    }
    let hits = best(c.hits(&query), 300);
    println!("{} files, {} of them good", hits.len(), hits.iter().filter(|h| h.good()).count());
    for h in hits.iter().take(10) {
        println!("  {} {:?} kbps, {} MB, {} (free slot: {})", h.format, h.bitrate, h.size / 1_000_000, h.name, h.free_slot);
    }

    // The first user may be gone or say no, as in real life.
    for h in hits.iter().filter(|h| !h.blocked && h.size < 80_000_000).take(5) {
        println!("asking for {} from {}", h.name, h.user);
        let status = c.download(&h.user, &h.path, h.size, Path::new(&to))?;
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(90) {
            match status.recv_timeout(Duration::from_secs(1)) {
                Ok(Status::Completed) => {
                    println!("done after {:.0} s", t.elapsed().as_secs_f64());
                    return Ok(());
                }
                Ok(s @ (Status::Failed(_) | Status::TimedOut | Status::Cancelled)) => {
                    println!("  {s:?}");
                    break;
                }
                _ => {}
            }
        }
        c.cancel(&h.user, &h.path);
    }
    bail!("none of the first five users sent the file")
}
