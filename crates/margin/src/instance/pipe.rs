//! A named pipe, which Windows removes when its last user exits.

use super::{receive, Message, PATIENCE};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Foundation::{ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE};
use windows::Win32::Storage::FileSystem::{FILE_FLAGS_AND_ATTRIBUTES, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeServerProcessId, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

pub fn name(suffix: &str) -> io::Result<String> {
    let user = std::env::var("USERNAME").unwrap_or_default();
    Ok(format!(r"\\.\pipe\margin-{user}{suffix}"))
}

pub fn connect(name: &str) -> io::Result<File> {
    let deadline = Instant::now() + PATIENCE;
    let pipe = loop {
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
    Ok(pipe)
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
    pub fn first(name: &str) -> io::Result<Self> {
        Ok(Self { name: name.to_string(), pipe: create_pipe(name, true)? })
    }

    pub fn another(name: &str) -> io::Result<Self> {
        Ok(Self { name: name.to_string(), pipe: create_pipe(name, false)? })
    }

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
                let mut client = std::mem::replace(&mut pipe, next);
                if ok {
                    let handle = handle.clone();
                    std::thread::spawn(move || {
                        let message = receive(&mut client);
                        // Waits until the reply has been read, because closing the pipe would discard it.
                        let _ = client.sync_all();
                        if let Ok(message) = message {
                            handle(message);
                        }
                    });
                }
            }
        });
    }
}

