#![cfg_attr(not(test), windows_subsystem = "windows")]

mod app;
#[cfg(feature = "drive")]
mod drive;
mod install;
mod instance;
mod messages;
mod platform;
mod protocol;
mod settings;
mod watch;
mod window;

use instance::{Claim, Message};
use std::ffi::OsString;
#[cfg(unix)]
use std::io::IsTerminal;
use std::io;
use std::path::{Path, PathBuf};

fn full_path(arg: OsString) -> PathBuf {
    std::path::absolute(&arg).unwrap_or_else(|_| arg.into())
}

fn show(file: Option<OsString>) -> io::Result<()> {
    let path = full_path(file.ok_or_else(|| io::Error::other("Usage: margin show <file>"))?);
    if instance::send(&Message::Open(path.clone())) {
        return Ok(());
    }
    start(&path)
}

/// Starts a copy that outlives this one.
fn start(path: &Path) -> io::Result<()> {
    // Through `open`, so that macOS knows it as the app and not just a program.
    #[cfg(target_os = "macos")]
    if let Some(bundle) = install::bundle() {
        return std::process::Command::new("/usr/bin/open").arg("-a").arg(bundle).arg(path).status().map(drop);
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
    match instance::claim(&message) {
        Ok(Claim::Primary(server)) => {
            // Started from a terminal, it would hold the terminal and close with it.
            #[cfg(unix)]
            if let (true, Message::Open(path)) = (io::stdout().is_terminal(), &message) {
                drop(server);
                return install::report(start(path));
            }
            app::run(server, message);
        }
        Ok(Claim::Sent) => {}
        Err(e) => install::report(Err(e)),
    }
}
