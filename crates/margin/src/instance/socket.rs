//! A Unix socket. Holding a lock on a file beside it is what makes a process the primary, so a
//! socket left behind by a crash is simply replaced.

use super::{receive, Message, PATIENCE};
use crate::platform;
use std::fs::{File, Permissions};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};

pub fn name(suffix: &str) -> io::Result<String> {
    let folder = platform::socket_folder().ok_or_else(|| io::Error::other("Your home folder isn't set."))?;
    std::fs::create_dir_all(&folder)?;
    Ok(folder.join(format!("margin{suffix}.sock")).display().to_string())
}

pub fn connect(name: &str) -> io::Result<UnixStream> {
    let stream = UnixStream::connect(name)?;
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    Ok(stream)
}

pub struct Server {
    listener: UnixListener,
    /// Held until this process ends.
    _lock: Option<File>,
}

impl Server {
    pub fn first(name: &str) -> io::Result<Self> {
        let lock = File::create(format!("{name}.lock"))?;
        lock.try_lock()?;
        Ok(Self { _lock: Some(lock), ..Self::another(name)? })
    }

    /// Takes over the name without the lock, for when its holder has stopped answering.
    pub fn another(name: &str) -> io::Result<Self> {
        match std::fs::remove_file(name) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let listener = UnixListener::bind(name)?;
        std::fs::set_permissions(name, Permissions::from_mode(0o600))?;
        Ok(Self { listener, _lock: None })
    }

    /// Delivers each message to `handle` on a background thread.
    pub fn listen(self, handle: impl Fn(Message) + Send + Clone + 'static) {
        std::thread::spawn(move || {
            for client in self.listener.incoming() {
                let Ok(mut client) = client else {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    continue;
                };
                let handle = handle.clone();
                std::thread::spawn(move || {
                    let _ = client.set_read_timeout(Some(PATIENCE));
                    if let Ok(message) = receive(&mut client) {
                        handle(message);
                    }
                });
            }
        });
    }
}
