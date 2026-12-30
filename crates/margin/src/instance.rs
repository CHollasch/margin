//! One running Margin per user. Later launches hand their request to the first and exit.

#[cfg(windows)]
#[path = "instance/pipe.rs"]
mod transport;
#[cfg(unix)]
#[path = "instance/socket.rs"]
mod transport;

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};
pub use transport::Server;

const PATIENCE: Duration = Duration::from_secs(5);
const MAX_MESSAGE: usize = 1 << 17;

#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Open(PathBuf),
    /// Ask which file to open.
    Pick,
    /// Just start, with no window.
    Wake,
    Quit,
}

impl Message {
    fn encode(&self) -> String {
        match self {
            Message::Open(path) => format!("open {}", path.display()),
            Message::Pick => "pick".into(),
            Message::Wake => "wake".into(),
            Message::Quit => "quit".into(),
        }
    }

    fn decode(text: &str) -> Option<Self> {
        Some(match text {
            "pick" => Message::Pick,
            "wake" => Message::Wake,
            "quit" => Message::Quit,
            _ => Message::Open(text.strip_prefix("open ")?.into()),
        })
    }
}

pub enum Claim {
    Primary(Server),
    /// The running copy has the message.
    Sent,
}

/// `MARGIN_INSTANCE` keeps development copies apart from the installed one.
fn name() -> io::Result<String> {
    transport::name(&std::env::var("MARGIN_INSTANCE").map(|s| format!("-{s}")).unwrap_or_default())
}

pub fn claim(message: &Message) -> io::Result<Claim> {
    claim_named(&name()?, message)
}

/// Sends to a running copy. False if there is none.
pub fn send(message: &Message) -> bool {
    name().and_then(|n| try_send(&n, message)).is_ok()
}

fn claim_named(name: &str, message: &Message) -> io::Result<Claim> {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if try_send(name, message).is_ok() {
            return Ok(Claim::Sent);
        }
        // This fails if someone else became primary between the two attempts, or it is busy.
        let error = match Server::first(name) {
            Ok(server) => return Ok(Claim::Primary(server)),
            Err(e) => e,
        };
        if Instant::now() > deadline {
            // It exists but does not answer. A working second copy beats doing nothing.
            return Server::another(name).map(Claim::Primary).map_err(|_| error);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn try_send(name: &str, message: &Message) -> io::Result<()> {
    let mut stream = transport::connect(name)?;
    let text = message.encode();
    stream.write_all(&(text.len() as u32).to_le_bytes())?;
    stream.write_all(text.as_bytes())?;
    stream.read_exact(&mut [0])
}

fn receive(stream: &mut (impl Read + Write)) -> io::Result<Message> {
    let mut length = [0; 4];
    stream.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if length > MAX_MESSAGE {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut text = vec![0; length];
    stream.read_exact(&mut text)?;
    let message = std::str::from_utf8(&text).ok().and_then(Message::decode);
    stream.write_all(&[1])?;
    message.ok_or_else(|| io::ErrorKind::InvalidData.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn many_launches_make_one_primary_and_lose_nothing() {
        #[cfg(windows)]
        let name = format!(r"\\.\pipe\margin-test-{}", std::process::id());
        #[cfg(unix)]
        let dir = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        let name = {
            let path = dir.path().join("s").display().to_string();
            // Left behind by a copy that was killed.
            drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
            path
        };
        let (tx, rx) = mpsc::channel();
        let launches: Vec<_> = (0..12)
            .map(|i| {
                let (name, tx) = (name.clone(), tx.clone());
                std::thread::spawn(move || {
                    let message = Message::Open(format!(r"C:\Mes notés {i}\漢字 plan.md").into());
                    match claim_named(&name, &message).unwrap() {
                        Claim::Primary(server) => {
                            server.listen(move |m| tx.send(m).unwrap());
                            Some(message)
                        }
                        Claim::Sent => None,
                    }
                })
            })
            .collect();
        let primaries: Vec<_> = launches.into_iter().filter_map(|t| t.join().unwrap()).collect();
        assert_eq!(primaries.len(), 1);
        let mut seen = primaries;
        for _ in 0..11 {
            seen.push(rx.recv_timeout(Duration::from_secs(5)).unwrap());
        }
        let expected = (0..12).map(|i| Message::Open(format!(r"C:\Mes notés {i}\漢字 plan.md").into()));
        assert!(expected.into_iter().all(|m| seen.contains(&m)), "{seen:?}");
    }
}
