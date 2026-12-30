//! Puts Margin on the computer and tells it that Margin opens markdown.

#[cfg_attr(windows, path = "install/windows.rs")]
#[cfg_attr(target_os = "macos", path = "install/macos.rs")]
#[cfg_attr(target_os = "linux", path = "install/linux.rs")]
mod os;

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
#[cfg(target_os = "macos")]
pub use os::bundle;
pub use os::{first_run, install, make_default, uninstall};

const SKILL: &str = include_str!("../skill/SKILL.md");

pub fn report(result: io::Result<()>) {
    if let Err(e) = result {
        #[cfg(windows)]
        crate::platform::tell(&format!("That didn't work.\n\n{e}"));
        #[cfg(unix)]
        eprintln!("margin: {e}");
        std::process::exit(1);
    }
}

/// Detached from our output, or a script that runs this would wait for Margin to quit.
pub fn start_detached(exe: &Path, arg: &OsStr) -> io::Result<()> {
    let mut command = Command::new(exe);
    // Closing the terminal it came from must not end it.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    command.arg(arg).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(drop)
}

/// Claude Code's settings folder, if Claude Code is on this computer.
fn claude_config() -> Option<PathBuf> {
    let folder = match std::env::var_os("CLAUDE_CONFIG_DIR") {
        Some(folder) => PathBuf::from(folder),
        None => std::env::home_dir()?.join(".claude"),
    };
    folder.is_dir().then_some(folder)
}

/// Teaches every Claude Code session to open documents here and act on comments. `show` is
/// the text explaining which command to run.
fn add_skill(show: &str) -> io::Result<()> {
    claude_config().map_or(Ok(()), |config| write_skill(&config, show))
}

fn remove_skill() {
    if let Some(config) = claude_config() {
        delete_skill(&config);
    }
}

fn write_skill(config: &Path, show: &str) -> io::Result<()> {
    let folder = config.join("skills").join("margin");
    std::fs::create_dir_all(&folder)?;
    std::fs::write(folder.join("SKILL.md"), SKILL.replace("{{show}}", show))
}

fn delete_skill(config: &Path) {
    let folder = config.join("skills").join("margin");
    let _ = std::fs::remove_file(folder.join("SKILL.md"));
    // Only goes if nothing else was put there.
    let _ = std::fs::remove_dir(folder);
}

/// The skill's instructions for running this program from a shell.
#[cfg(unix)]
fn show_command(exe: &Path) -> String {
    format!("```bash\n\"{}\" show \"docs/plan.md\"\n```", exe.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_is_added_and_removed_without_touching_others() {
        let config = std::env::temp_dir().join(format!("margin-skill-{}", std::process::id()));
        let other = config.join("skills/other");
        std::fs::create_dir_all(&other).unwrap();
        write_skill(&config, "SHOW COMMAND").unwrap();
        write_skill(&config, "SHOW COMMAND").unwrap();
        let written = std::fs::read_to_string(config.join("skills/margin/SKILL.md")).unwrap();
        delete_skill(&config);
        let left = (config.join("skills/margin").exists(), other.exists());
        std::fs::remove_dir_all(&config).unwrap();

        assert!(written.starts_with("---\nname: margin\n"), "Claude Code needs the header first");
        assert!(written.contains("\nSHOW COMMAND\n") && !written.contains("{{"));
        assert_eq!(left, (false, true));
    }
}
