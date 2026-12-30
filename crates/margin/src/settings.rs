use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

/// Missing or unknown fields fall back to defaults, so old and new versions can share the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeChoice,
    /// Logical pixels.
    pub width: f64,
    pub height: f64,
    /// Physical pixels.
    pub position: Option<(i32, i32)>,
    pub maximized: bool,
    /// The version that last set itself up for this user, and whether it asked to be the default.
    pub set_up: String,
    pub offered: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { theme: ThemeChoice::System, width: 1240.0, height: 900.0, position: None, maximized: false, set_up: String::new(), offered: false }
    }
}

fn path() -> Option<PathBuf> {
    Some(crate::platform::settings_folder()?.join("settings.json"))
}

impl Settings {
    pub fn load() -> Self {
        path().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// True once for each version.
    #[cfg(unix)]
    pub fn is_new_version(&mut self) -> bool {
        let new = self.set_up != env!("CARGO_PKG_VERSION");
        if new {
            self.set_up = env!("CARGO_PKG_VERSION").into();
            self.save();
        }
        new
    }

    /// Remembers that this version was set up by hand, or forgets that any was.
    #[cfg(unix)]
    pub fn note_set_up(done: bool) {
        let mut settings = Self::load();
        settings.set_up = if done { env!("CARGO_PKG_VERSION").into() } else { String::new() };
        settings.offered = done;
        settings.save();
    }

    /// Losing a preference is not worth interrupting anyone, so failures are ignored.
    pub fn save(&self) {
        if let (Some(path), Ok(json)) = (path(), serde_json::to_vec_pretty(self)) {
            let _ = std::fs::create_dir_all(path.parent().unwrap());
            let _ = std::fs::write(path, json);
        }
    }
}
