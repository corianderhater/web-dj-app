//! A small Soulseek server for tests, so that they need neither the internet nor an
//! account. It introduces clients to each other; the rest happens between them.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard};

/// Every name is accepted with this password.
pub const PASSWORD: &str = "right";

struct User {
    stream: TcpStream,
    port: u32,
}

type Users = Arc<Mutex<HashMap<String, User>>>;

pub struct FakeServer {
    /// `127.0.0.1:port`
    pub address: String,
    users: Users,
}

fn lock(u: &Users) -> MutexGuard<'_, HashMap<String, User>> {
    u.lock().unwrap_or_else(|e| e.into_inner())
}

impl FakeServer {
    pub fn start() -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let address = listener.local_addr()?.to_string();
        let users = Users::default();
        let all = users.clone();
        std::thread::spawn(move || {
            for s in listener.incoming().flatten() {
                let all = all.clone();
                std::thread::spawn(move || serve(s, &all));
            }
        });
        Ok(Self { address, users })
    }

    /// Cuts everybody off, like a server that restarts.
    pub fn drop_everyone(&self) {
        for (_, u) in lock(&self.users).drain() {
            let _ = u.stream.shutdown(std::net::Shutdown::Both);
        }
    }
}

struct Body(Vec<u8>, usize);

impl Body {
    fn bytes(&mut self, n: usize) -> Option<&[u8]> {
        let b = self.0.get(self.1..self.1 + n)?;
        self.1 += n;
        Some(b)
    }
    fn number(&mut self) -> Option<u32> {
        self.bytes(4)?.try_into().ok().map(u32::from_le_bytes)
    }
    fn text(&mut self) -> Option<String> {
        let n = self.number()? as usize;
        self.bytes(n).map(|b| String::from_utf8_lossy(b).into_owned())
    }
}

fn text(s: &str) -> Vec<u8> {
    [&(s.len() as u32).to_le_bytes()[..], s.as_bytes()].concat()
}

fn send(mut to: &TcpStream, code: u32, body: &[u8]) {
    let head = [(body.len() as u32 + 4).to_le_bytes(), code.to_le_bytes()].concat();
    let _ = to.write_all(&[&head, body].concat());
}

fn serve(mut s: TcpStream, users: &Users) -> Option<()> {
    let mut me = String::new();
    loop {
        let mut n = [0; 4];
        s.read_exact(&mut n).ok()?;
        let mut body = vec![0; u32::from_le_bytes(n) as usize];
        s.read_exact(&mut body).ok()?;
        let mut m = Body(body, 0);
        match m.number()? {
            1 => {
                me = m.text()?;
                if m.text()? != PASSWORD {
                    send(&s, 1, &[&[0], &text("INVALIDPASS")[..]].concat());
                    continue;
                }
                // Greeting, own address, hash of the password, not a supporter.
                send(&s, 1, &[&[1], &text("hello")[..], &[1, 0, 0, 127], &text("")[..], &[0]].concat());
                let new = User { stream: s.try_clone().ok()?, port: 0 };
                if let Some(old) = lock(users).insert(me.clone(), new) {
                    send(&old.stream, 41, &[]);
                    let _ = old.stream.shutdown(std::net::Shutdown::Both);
                }
            }
            2 => {
                let port = m.number()?;
                if let Some(u) = lock(users).get_mut(&me) {
                    u.port = port;
                }
            }
            3 => {
                let who = m.text()?;
                let port = lock(users).get(&who).map_or(0, |u| u.port);
                let ip: [u8; 4] = if port == 0 { [0; 4] } else { [1, 0, 0, 127] };
                send(&s, 3, &[&text(&who)[..], &ip, &port.to_le_bytes(), &[0; 8]].concat());
            }
            26 => {
                let token = m.number()?;
                let query = m.text()?;
                for (_, u) in lock(users).iter().filter(|(name, _)| **name != me) {
                    send(&u.stream, 26, &[&text(&me)[..], &token.to_le_bytes(), &text(&query)].concat());
                }
            }
            _ => {}
        }
    }
}
