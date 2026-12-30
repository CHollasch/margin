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
}

impl Default for Settings {
    fn default() -> Self {
        Self { theme: ThemeChoice::System, width: 1240.0, height: 900.0, position: None, maximized: false }
    }
}

fn path() -> Option<PathBuf> {
    let base = std::env::var_os("MARGIN_DATA").or_else(|| std::env::var_os("APPDATA"))?;
    Some(PathBuf::from(base).join("Margin").join("settings.json"))
}

impl Settings {
    pub fn load() -> Self {
        path().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Losing a preference is not worth interrupting anyone, so failures are ignored.
    pub fn save(&self) {
        if let (Some(path), Ok(json)) = (path(), serde_json::to_vec_pretty(self)) {
            let _ = std::fs::create_dir_all(path.parent().unwrap());
            let _ = std::fs::write(path, json);
        }
    }
}
