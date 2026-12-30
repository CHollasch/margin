#![cfg_attr(not(test), windows_subsystem = "windows")]

mod app;
mod install;
mod instance;
mod messages;
mod protocol;
mod settings;
mod watch;
mod window;

use instance::{Claim, Message};
use std::ffi::OsString;
use std::io;
use std::path::PathBuf;

fn full_path(arg: OsString) -> PathBuf {
    std::path::absolute(&arg).unwrap_or_else(|_| arg.into())
}

fn show(file: Option<OsString>) -> io::Result<()> {
    let path = full_path(file.ok_or_else(|| io::Error::other("Usage: margin show <file>"))?);
    if instance::send(&Message::Open(path.clone())) {
        return Ok(());
    }
    install::start_detached(&std::env::current_exe()?, path.as_os_str())
}

fn main() {
    let mut args = std::env::args_os().skip(1);
    let message = match args.next() {
        None => Message::Pick,
        Some(arg) => match arg.to_str() {
            Some("install") => return install::report(install::install()),
            Some("uninstall") => return install::report(install::uninstall()),
            Some("--background") => Message::Wake,
            Some("--quit") => {
                instance::send(&Message::Quit);
                return;
            }
            // For scripts and agents: opens the file and always returns at once.
            Some("show") => return install::report(show(args.next())),
            _ => Message::Open(full_path(arg)),
        },
    };
    // Nothing else may happen before this: when Margin is already running, this is all we do.
    if let Claim::Primary(server) = instance::claim(&message) {
        app::run(server, message);
    }
}
