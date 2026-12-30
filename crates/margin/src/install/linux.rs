//! Follows the freedesktop.org conventions, so it works the same on GNOME, KDE and others.

use super::{add_skill, remove_skill, show_command, start_detached};
use crate::instance::{self, Message};
use crate::settings::Settings;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const DESKTOP: &str = include_str!("../../../../packaging/linux/margin.desktop");
const AUTOSTART: &str = include_str!("../../../../packaging/linux/margin-autostart.desktop");
const ICON: &[u8] = include_bytes!("../../assets/icon.svg");

fn base(variable: &str, fallback: &str) -> io::Result<PathBuf> {
    let set = std::env::var_os(variable).map(PathBuf::from).filter(|p| p.is_absolute());
    set.or_else(|| Some(std::env::home_dir()?.join(fallback))).ok_or_else(|| io::Error::other("Your home folder isn't set."))
}

struct Places {
    exe: PathBuf,
    launcher: PathBuf,
    icon: PathBuf,
    autostart: PathBuf,
}

fn places() -> io::Result<Places> {
    let data = base("XDG_DATA_HOME", ".local/share")?;
    Ok(Places {
        exe: base("", ".local/bin/margin")?,
        launcher: data.join("applications/margin.desktop"),
        icon: data.join("icons/hicolor/scalable/apps/margin.svg"),
        autostart: base("XDG_CONFIG_HOME", ".config")?.join("autostart/margin.desktop"),
    })
}

/// Installed by the system's package manager, which then owns the program and its launcher.
fn packaged(exe: &Path) -> bool {
    exe.starts_with("/usr") || exe.starts_with("/opt")
}

fn write(path: &Path, contents: impl AsRef<[u8]>) -> io::Result<()> {
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(path, contents)
}

/// Quoted as desktop files require.
fn for_exe(template: &str, exe: &Path) -> String {
    let quoted: String = exe.display().to_string().chars().flat_map(|c| match c {
        '"' | '`' | '$' | '\\' => vec!['\\', '\\', c],
        '%' => vec!['%', '%'],
        c => vec![c],
    }).collect();
    template.replace("Exec=margin", &format!("Exec=\"{quoted}\""))
}

/// These only refresh caches, so a system without them is fine.
fn quietly(program: &str, args: &[&std::ffi::OsStr]) {
    let _ = Command::new(program).args(args).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

pub fn install() -> io::Result<()> {
    let current = std::env::current_exe()?;
    let mut exe = current.clone();
    if instance::send(&Message::Quit) {
        std::thread::sleep(Duration::from_millis(300));
    }
    if !packaged(&current) {
        let to = places()?;
        exe = to.exe;
        if current != exe {
            std::fs::create_dir_all(exe.parent().unwrap())?;
            // Replaced in one step: a program that is running can't be overwritten.
            let new = exe.with_extension("new");
            std::fs::copy(&current, &new)?;
            std::fs::rename(&new, &exe)?;
        }
        write(&to.icon, ICON)?;
        write(&to.launcher, for_exe(DESKTOP, &exe))?;
        write(&to.autostart, for_exe(AUTOSTART, &exe))?;
        quietly("update-desktop-database", &[to.launcher.parent().unwrap().as_os_str()]);
    }
    add_skill(&show_command(&exe))?;
    Settings::note_set_up(true);
    make_default()?;
    if std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some() {
        start_detached(&exe, "--background".as_ref())?;
    }
    Ok(())
}

pub fn make_default() -> io::Result<()> {
    let done = Command::new("xdg-mime").args(["default", "margin.desktop", "text/markdown", "text/x-markdown"]).status();
    match done {
        Ok(status) if status.success() => Ok(()),
        _ => Err(io::Error::other("Margin is installed, but couldn't be made the default for markdown. Is xdg-utils installed?")),
    }
}

/// The part of installing that a system package can't do, because it is about this user.
/// Returns whether to offer to become the default.
pub fn first_run(settings: &mut Settings) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    if !packaged(&exe) {
        return false;
    }
    if settings.is_new_version() {
        let _ = add_skill(&show_command(&exe));
    }
    !settings.offered
}

pub fn uninstall() -> io::Result<()> {
    if instance::send(&Message::Quit) {
        std::thread::sleep(Duration::from_millis(300));
    }
    remove_skill();
    Settings::note_set_up(false);
    let current = std::env::current_exe()?;
    if packaged(&current) {
        println!("Remove the margin package to finish.");
        return Ok(());
    }
    let to = places()?;
    for file in [&to.exe, &to.icon, &to.launcher, &to.autostart] {
        match std::fs::remove_file(file) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    quietly("update-desktop-database", &[to.launcher.parent().unwrap().as_os_str()]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launchers_name_the_installed_program() {
        let text = for_exe(DESKTOP, Path::new("/home/a b/50%/margin"));
        assert!(text.contains("\nExec=\"/home/a b/50%%/margin\" %f\n"), "{text}");
        assert!(for_exe(AUTOSTART, Path::new("/x/margin")).contains("\nExec=\"/x/margin\" --background\n"));
    }
}
