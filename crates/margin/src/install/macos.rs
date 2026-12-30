//! macOS reads what an app can open from its bundle, so installing is mostly being in Applications.

use super::{add_skill, remove_skill, show_command};
use crate::instance::{self, Message};
use crate::settings::Settings;
use objc2_core_foundation::CFString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

const ID: &str = "io.github.chollasch.margin";
const MARKDOWN: &str = "net.daringfireball.markdown";
const ALL_ROLES: u32 = u32::MAX;

#[link(name = "CoreServices", kind = "framework")]
extern "C" {
    fn LSSetDefaultRoleHandlerForContentType(kind: &CFString, role: u32, handler: &CFString) -> i32;
}

/// The `.app` this program is in.
pub fn bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")).map(Path::to_path_buf)
}

fn agent() -> io::Result<PathBuf> {
    let home = std::env::home_dir().ok_or_else(|| io::Error::other("Your home folder isn't set."))?;
    Ok(home.join("Library/LaunchAgents").join(format!("{ID}.plist")))
}

/// Starts Margin at login, through `open` so that macOS knows it as the app and not just a program.
fn start_at_login(bundle: &Path) -> io::Result<()> {
    let path = bundle.display().to_string().replace('&', "&amp;").replace('<', "&lt;");
    let agent = agent()?;
    std::fs::create_dir_all(agent.parent().unwrap())?;
    std::fs::write(
        agent,
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>{ID}</string>
<key>ProgramArguments</key><array>
<string>/usr/bin/open</string><string>-g</string><string>-j</string><string>-a</string><string>{path}</string><string>--args</string><string>--background</string>
</array>
<key>RunAtLoad</key><true/>
</dict></plist>
"#
        ),
    )
}

fn set_up(bundle: &Path) -> io::Result<()> {
    start_at_login(bundle)?;
    add_skill(&show_command(&bundle.join("Contents/MacOS/margin")))
}

pub fn install() -> io::Result<()> {
    let bundle = bundle().ok_or_else(|| io::Error::other("Build Margin.app with packaging/macos/build.sh, put it in Applications, and run this from there."))?;
    set_up(&bundle)?;
    Settings::note_set_up(true);
    Command::new("/usr/bin/open").args(["-g", "-j", "-a"]).arg(&bundle).args(["--args", "--background"]).status()?;
    make_default()
}

pub fn make_default() -> io::Result<()> {
    let result = unsafe { LSSetDefaultRoleHandlerForContentType(&CFString::from_str(MARKDOWN), ALL_ROLES, &CFString::from_str(ID)) };
    match result {
        0 => Ok(()),
        code => Err(io::Error::other(format!("macOS wouldn't make Margin the default for markdown (error {code})."))),
    }
}

/// Dragging an app to Applications runs nothing, so the rest happens the first time it opens.
/// Returns whether to offer to become the default.
pub fn first_run(settings: &mut Settings) -> bool {
    // Not from the disk image, or from where it was built.
    let Some(bundle) = bundle().filter(|b| b.parent().is_some_and(|p| p.ends_with("Applications"))) else { return false };
    if settings.is_new_version() {
        let _ = set_up(&bundle);
    }
    !settings.offered
}

pub fn uninstall() -> io::Result<()> {
    if instance::send(&Message::Quit) {
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    remove_skill();
    Settings::note_set_up(false);
    match std::fs::remove_file(agent()?) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    println!("Move Margin to the Trash to finish.");
    Ok(())
}
