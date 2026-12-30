//! Per-user install: copies the program, tells Windows it opens markdown, starts it at login.

use crate::instance::{self, Message};
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use windows::core::{Interface, HSTRING};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::{IShellLinkW, SHChangeNotify, ShellLink, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

const TYPE: &str = "Margin.md";
const EXTENSIONS: [&str; 2] = [".md", ".markdown"];
const SKILL: &str = include_str!("../skill/SKILL.md");
const SKILL_FOLDER: &str = r"skills\margin";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

pub fn report(result: io::Result<()>) {
    if let Err(e) = result {
        crate::app::tell(&format!("That didn't work.\n\n{e}"));
        std::process::exit(1);
    }
}

fn known(variable: &str) -> io::Result<PathBuf> {
    std::env::var_os(variable).map(PathBuf::from).ok_or_else(|| io::Error::other(format!("{variable} is not set")))
}

fn folder() -> io::Result<PathBuf> {
    Ok(known("LOCALAPPDATA")?.join(r"Programs\Margin"))
}

fn shortcut() -> io::Result<PathBuf> {
    Ok(known("APPDATA")?.join(r"Microsoft\Windows\Start Menu\Programs\Margin.lnk"))
}

pub fn install() -> io::Result<()> {
    let exe = folder()?.join("margin.exe");
    let current = std::env::current_exe()?;
    if instance::send(&Message::Quit) {
        std::thread::sleep(Duration::from_millis(300));
    }
    if current != exe {
        std::fs::create_dir_all(folder()?)?;
        copy_when_free(&current, &exe)?;
    }
    register(&RegKey::predef(HKEY_CURRENT_USER), &exe)?;
    create_shortcut(&exe, &shortcut()?).map_err(|e| io::Error::other(e.message()))?;
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    if let Some(config) = claude_config() {
        add_skill(&config)?;
    }
    start_detached(&exe, "--background".as_ref())?;
    if std::env::args().all(|a| a != "--quiet") {
        // Windows only lets the user choose a default app, so take them to the right page.
        open::that_detached("ms-settings:defaultapps?registeredAppUser=Margin")?;
    }
    Ok(())
}

/// Detached from our output, or a script that runs this would wait for Margin to quit.
pub fn start_detached(exe: &Path, arg: &OsStr) -> io::Result<()> {
    std::process::Command::new(exe)
        .arg(arg)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
}

/// Claude Code's settings folder, if Claude Code is on this PC.
fn claude_config() -> Option<PathBuf> {
    let folder = match std::env::var_os("CLAUDE_CONFIG_DIR") {
        Some(folder) => PathBuf::from(folder),
        None => known("USERPROFILE").ok()?.join(".claude"),
    };
    folder.is_dir().then_some(folder)
}

/// Teaches every Claude Code session to open documents here and act on comments.
fn add_skill(config: &Path) -> io::Result<()> {
    let folder = config.join(SKILL_FOLDER);
    std::fs::create_dir_all(&folder)?;
    std::fs::write(folder.join("SKILL.md"), SKILL)
}

fn remove_skill(config: &Path) {
    let folder = config.join(SKILL_FOLDER);
    let _ = std::fs::remove_file(folder.join("SKILL.md"));
    // Only goes if nothing else was put there.
    let _ = std::fs::remove_dir(folder);
}

pub fn uninstall() -> io::Result<()> {
    if instance::send(&Message::Quit) {
        std::thread::sleep(Duration::from_millis(300));
    }
    unregister(&RegKey::predef(HKEY_CURRENT_USER));
    let _ = std::fs::remove_file(shortcut()?);
    if let Some(config) = claude_config() {
        remove_skill(&config);
    }
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    let exe = folder()?.join("margin.exe");
    if std::env::current_exe()? != exe {
        match std::fs::remove_file(&exe) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => drop(std::fs::remove_dir(folder()?)),
        }
    }
    Ok(())
}

fn copy_when_free(from: &Path, to: &Path) -> io::Result<()> {
    let mut tries = 0;
    loop {
        match std::fs::copy(from, to) {
            Ok(_) => return Ok(()),
            Err(_) if tries < 50 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(e),
        }
    }
}

fn register(root: &RegKey, exe: &Path) -> io::Result<()> {
    let exe = exe.display();
    let set = |path: &str, name: &str, value: String| root.create_subkey(path)?.0.set_value(name, &value);
    let class = format!(r"Software\Classes\{TYPE}");
    set(&class, "", "Markdown document".into())?;
    set(&format!(r"{class}\DefaultIcon"), "", format!("\"{exe}\",0"))?;
    set(&format!(r"{class}\shell\open\command"), "", format!("\"{exe}\" \"%1\""))?;
    let about = r"Software\Margin\Capabilities";
    set(about, "ApplicationName", "Margin".into())?;
    set(about, "ApplicationDescription", "Read and comment on markdown".into())?;
    for extension in EXTENSIONS {
        set(&format!(r"{about}\FileAssociations"), extension, TYPE.into())?;
        set(&format!(r"Software\Classes\{extension}\OpenWithProgids"), TYPE, String::new())?;
    }
    set(r"Software\RegisteredApplications", "Margin", about.into())?;
    set(RUN, "Margin", format!("\"{exe}\" --background"))
}

fn unregister(root: &RegKey) {
    let remove = |path: &str, name: &str| {
        if let Ok(key) = root.open_subkey_with_flags(path, winreg::enums::KEY_SET_VALUE) {
            let _ = key.delete_value(name);
        }
    };
    remove(RUN, "Margin");
    remove(r"Software\RegisteredApplications", "Margin");
    for extension in EXTENSIONS {
        remove(&format!(r"Software\Classes\{extension}\OpenWithProgids"), TYPE);
    }
    let _ = root.delete_subkey_all(format!(r"Software\Classes\{TYPE}"));
    let _ = root.delete_subkey_all(r"Software\Margin");
}

fn create_shortcut(exe: &Path, at: &Path) -> windows::core::Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(exe))?;
        link.SetDescription(&HSTRING::from("Read and comment on markdown"))?;
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(at), true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_is_added_and_removed_without_touching_others() {
        let config = std::env::temp_dir().join(format!("margin-skill-{}", std::process::id()));
        let other = config.join(r"skills\other");
        std::fs::create_dir_all(&other).unwrap();
        add_skill(&config).unwrap();
        add_skill(&config).unwrap();
        let written = std::fs::read_to_string(config.join(r"skills\margin\SKILL.md")).unwrap();
        remove_skill(&config);
        let left = (config.join(r"skills\margin").exists(), other.exists());
        std::fs::remove_dir_all(&config).unwrap();

        assert!(written.starts_with("---\nname: margin\n"), "Claude Code needs the header first");
        assert_eq!(left, (false, true));
    }

    #[test]
    fn unregister_leaves_other_apps_alone() {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let name = format!(r"Software\MarginTest{}", std::process::id());
        let (root, _) = hkcu.create_subkey(&name).unwrap();
        let progids = r"Software\Classes\.md\OpenWithProgids";
        root.create_subkey(progids).unwrap().0.set_value("Other.md", &"").unwrap();
        root.create_subkey(RUN).unwrap().0.set_value("Other", &"x").unwrap();

        register(&root, Path::new(r"C:\a b\margin.exe")).unwrap();
        let command: String = root.open_subkey(r"Software\Classes\Margin.md\shell\open\command").unwrap().get_value("").unwrap();
        let run: String = root.open_subkey(RUN).unwrap().get_value("Margin").unwrap();
        unregister(&root);
        let names = |path: &str| root.open_subkey(path).unwrap().enum_values().map(|v| v.unwrap().0).collect::<Vec<_>>();
        let left = (names(progids), names(RUN), root.open_subkey(r"Software\Classes\Margin.md").is_err());
        hkcu.delete_subkey_all(&name).unwrap();

        assert_eq!(command, r#""C:\a b\margin.exe" "%1""#);
        assert_eq!(run, r#""C:\a b\margin.exe" --background"#);
        assert_eq!(left, (vec!["Other.md".to_string()], vec!["Other".to_string()], true));
    }
}
