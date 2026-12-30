//! One running Margin per user. Later launches hand their request to the first and exit.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Foundation::{ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE};
use windows::Win32::Storage::FileSystem::{FILE_FLAGS_AND_ATTRIBUTES, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeServerProcessId, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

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
fn pipe_name() -> String {
    let user = std::env::var("USERNAME").unwrap_or_default();
    let suffix = std::env::var("MARGIN_INSTANCE").map(|s| format!("-{s}")).unwrap_or_default();
    format!(r"\\.\pipe\margin-{user}{suffix}")
}

pub fn claim(message: &Message) -> Claim {
    claim_named(&pipe_name(), message)
}

/// Sends to a running copy. False if there is none.
pub fn send(message: &Message) -> bool {
    try_send(&pipe_name(), message).is_ok()
}

fn claim_named(name: &str, message: &Message) -> Claim {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if try_send(name, message).is_ok() {
            return Claim::Sent;
        }
        if let Ok(first) = create_pipe(name, true) {
            return Claim::Primary(Server { name: name.to_string(), pipe: first });
        }
        // Someone else became primary between the two attempts, or it is busy.
        if Instant::now() > deadline {
            // It exists but does not answer. A working second copy beats doing nothing.
            if let Ok(pipe) = create_pipe(name, false) {
                return Claim::Primary(Server { name: name.to_string(), pipe });
            }
            return Claim::Sent;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn try_send(name: &str, message: &Message) -> io::Result<()> {
    let deadline = Instant::now() + PATIENCE;
    let mut pipe = loop {
        match OpenOptions::new().read(true).write(true).open(name) {
            Ok(pipe) => break pipe,
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(e) => return Err(e),
        }
    };
    // This process was started by the user's click, so it may pass on the right to come to the front.
    let mut pid = 0;
    unsafe {
        if GetNamedPipeServerProcessId(HANDLE(pipe.as_raw_handle()), &mut pid).is_ok() {
            let _ = AllowSetForegroundWindow(pid);
        }
    }
    let text = message.encode();
    pipe.write_all(&(text.len() as u32).to_le_bytes())?;
    pipe.write_all(text.as_bytes())?;
    pipe.read_exact(&mut [0])
}

fn create_pipe(name: &str, first: bool) -> io::Result<File> {
    let first = if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { FILE_FLAGS_AND_ATTRIBUTES(0) };
    // The default security lets only this user (and administrators) write to the pipe.
    let handle = unsafe {
        CreateNamedPipeW(
            &HSTRING::from(name),
            PIPE_ACCESS_DUPLEX | first,
            PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            4096,
            4096,
            0,
            None,
        )
    };
    if handle.is_invalid() {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { File::from_raw_handle(handle.0) })
}

pub struct Server {
    name: String,
    pipe: File,
}

impl Server {
    /// Delivers each message to `handle` on a background thread.
    pub fn listen(self, handle: impl Fn(Message) + Send + Clone + 'static) {
        std::thread::spawn(move || {
            let mut pipe = self.pipe;
            loop {
                let connected = unsafe { ConnectNamedPipe(HANDLE(pipe.as_raw_handle()), None) };
                let ok = connected.is_ok()
                    || io::Error::last_os_error().raw_os_error() == Some(ERROR_PIPE_CONNECTED.0 as i32);
                // Have the next one ready before serving this one, so the name never disappears.
                let next = loop {
                    match create_pipe(&self.name, false) {
                        Ok(next) => break next,
                        Err(_) => std::thread::sleep(Duration::from_millis(50)),
                    }
                };
                let client = std::mem::replace(&mut pipe, next);
                if ok {
                    let handle = handle.clone();
                    std::thread::spawn(move || {
                        if let Ok(message) = receive(client) {
                            handle(message);
                        }
                    });
                }
            }
        });
    }
}

fn receive(mut pipe: File) -> io::Result<Message> {
    let mut length = [0; 4];
    pipe.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if length > MAX_MESSAGE {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut text = vec![0; length];
    pipe.read_exact(&mut text)?;
    let message = std::str::from_utf8(&text).ok().and_then(Message::decode);
    pipe.write_all(&[1])?;
    let _ = pipe.sync_all();
    message.ok_or_else(|| io::ErrorKind::InvalidData.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn many_launches_make_one_primary_and_lose_nothing() {
        let name = format!(r"\\.\pipe\margin-test-{}", std::process::id());
        let (tx, rx) = mpsc::channel();
        let launches: Vec<_> = (0..12)
            .map(|i| {
                let (name, tx) = (name.clone(), tx.clone());
                std::thread::spawn(move || {
                    let message = Message::Open(format!(r"C:\Mes notés {i}\漢字 plan.md").into());
                    match claim_named(&name, &message) {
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
