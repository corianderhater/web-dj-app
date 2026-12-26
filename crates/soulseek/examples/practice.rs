//! A Soulseek network on this computer with one other user, who shares a folder. For
//! trying the app without the internet: set `server` in its settings to the address
//! this prints. Any name works, with the password "right".
//!
//! `cargo run -p soulseek --example practice -- <folder>`

use soulseek::fake_server::{FakeServer, PASSWORD};
use soulseek::{Account, Client};

fn main() {
    let folder = std::env::args().nth(1).expect("usage: practice <folder>");
    let server = FakeServer::start().expect("a free port");
    let account = Account { username: "owner".into(), password: PASSWORD.into(), port: 0, share: vec![folder.into()], server: server.address.clone() };
    let mut owner = Client::new(&account).expect("a valid address");
    owner.connect().expect("the server is on this computer");
    println!("{}", server.address);
    loop {
        std::thread::park();
    }
}
