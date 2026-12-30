//! What the panel's own screen shows: the HMI in the kiosk, or the computer's desktop.
//!
//! The runtime has no rights to change that. It leaves a request, an empty file, which a
//! service of the kiosk package carries out (packaging/pi/kiosk/switch).

use std::path::{Path, PathBuf};

pub struct Screen {
    /// Where the requests go; `None` if this isn't the installed service.
    requests: Option<PathBuf>,
    /// The system's folders; another one only in tests.
    root: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Show {
    Hmi,
    Desktop,
}

impl Screen {
    /// Of the computer it runs on. systemd says where the service's own folder is.
    pub fn new() -> Screen {
        Screen { requests: std::env::var_os("RUNTIME_DIRECTORY").map(PathBuf::from), root: "/".into() }
    }

    fn has(&self, path: &str) -> bool {
        self.root.join(path).symlink_metadata().is_ok()
    }

    /// Whether the kiosk is there to show the HMI on the whole screen.
    pub fn has_kiosk(&self) -> bool {
        self.requests.is_some() && self.has("usr/lib/rhubarbhmi-kiosk/switch")
    }

    fn has_desktop(&self) -> bool {
        self.has("etc/systemd/system/display-manager.service")
    }

    /// Whether the kiosk has the screen now: its folder exists only while it runs.
    pub fn hmi_shown(&self) -> bool {
        self.has("run/rhubarbhmi-kiosk")
    }

    pub fn show(&self, what: Show) -> Result<(), String> {
        let Some(folder) = self.requests.as_deref().filter(|_| self.has_kiosk()) else {
            return Err("There is no kiosk on this computer.".into());
        };
        match what {
            Show::Desktop if !self.has_desktop() => return Err("This panel has no desktop.".into()),
            Show::Desktop if !self.hmi_shown() => return Err("The desktop is already there: close this window.".into()),
            Show::Hmi if self.hmi_shown() => return Err("The HMI is already shown.".into()),
            _ => {}
        }
        log::info!("{}", if what == Show::Desktop { "going to the desktop" } else { "starting the HMI on the screen" });
        request(folder, if what == Show::Desktop { "show-desktop" } else { "show-hmi" }).map_err(|e| format!("The screen can't be switched: {e}"))
    }
}

fn request(folder: &Path, name: &str) -> std::io::Result<()> {
    std::fs::write(folder.join(name), "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests() {
        let root = std::env::temp_dir().join(format!("hmi-screen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let requests = root.join("run/rhubarbhmi");
        std::fs::create_dir_all(&requests).unwrap();
        let s = Screen { requests: Some(requests.clone()), root: root.clone() };
        assert!(s.show(Show::Desktop).unwrap_err().contains("no kiosk"));
        for d in ["usr/lib/rhubarbhmi-kiosk/switch", "run/rhubarbhmi-kiosk"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        assert!(s.show(Show::Desktop).unwrap_err().contains("no desktop"));
        std::fs::create_dir_all(root.join("etc/systemd/system/display-manager.service")).unwrap();
        assert!(s.show(Show::Hmi).is_err());
        s.show(Show::Desktop).unwrap();
        assert!(requests.join("show-desktop").exists());
        std::fs::remove_dir_all(root.join("run/rhubarbhmi-kiosk")).unwrap();
        assert!(s.show(Show::Desktop).is_err());
        s.show(Show::Hmi).unwrap();
        assert!(requests.join("show-hmi").exists());
        assert!(!Screen { requests: None, root }.has_kiosk());
    }
}
