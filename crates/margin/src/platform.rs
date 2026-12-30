//! Everything that differs between systems, apart from installing and finding a running copy.
//! Each system's file provides the same functions.

#[cfg_attr(windows, path = "platform/windows.rs")]
#[cfg_attr(target_os = "macos", path = "platform/macos.rs")]
#[cfg_attr(target_os = "linux", path = "platform/linux.rs")]
mod os;
#[cfg(not(target_os = "linux"))]
#[path = "platform/dialogs.rs"]
mod dialogs;

pub use os::*;
#[cfg(not(target_os = "linux"))]
pub use dialogs::{ask, pick_files, tell};

/// `MARGIN_DATA` gives a development copy its own settings.
fn own_folder() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("MARGIN_DATA")?).join("Margin"))
}

pub fn whole(monitor: &tao::monitor::MonitorHandle) -> crate::window::Area {
    let (at, size) = (monitor.position(), monitor.size());
    crate::window::Area { x: at.x, y: at.y, width: size.width as i32, height: size.height as i32 }
}
