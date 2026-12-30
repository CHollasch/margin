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
            _ => Message::Open(std::path::absolute(&arg).unwrap_or_else(|_| arg.into())),
        },
    };
    // Nothing else may happen before this: when Margin is already running, this is all we do.
    if let Claim::Primary(server) = instance::claim(&message) {
        app::run(server, message);
    }
}
