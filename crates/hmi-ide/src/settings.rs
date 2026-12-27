//! What the IDE remembers between starts, outside projects.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const MAX_RECENT: usize = 8;

#[derive(Default)]
pub struct Settings {
    /// The panel to download to: its address, and port when not 8080.
    pub panel: String,
    pub recent: Vec<PathBuf>,
}

impl Settings {
    pub fn load(dir: &Path) -> Settings {
        let v: Value = std::fs::read_to_string(dir.join("studio.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Settings {
            panel: v["panel"].as_str().unwrap_or_default().into(),
            recent: v["recent"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(PathBuf::from)).collect(),
        }
    }

    /// Losing these is no reason to disturb anyone, so errors are ignored.
    pub fn save(&self, dir: &Path) {
        let v = json!({ "panel": self.panel, "recent": self.recent });
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(dir.join("studio.json"), v.to_string());
    }

    pub fn add_recent(&mut self, path: &Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.into());
        self.recent.retain(|p| *p != path);
        self.recent.insert(0, path);
        self.recent.truncate(MAX_RECENT);
    }
}
