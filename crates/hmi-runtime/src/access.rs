//! Who may operate: the panel itself always, other computers after the PIN.

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Wrong PINs in a row before logins pause, for everyone: a PIN is short, so guesses
/// must be few. The panel needs no login, so it is not affected.
const TRIES: u32 = 5;
const PAUSE: Duration = Duration::from_secs(30);
/// Each pause without a right PIN between is twice as long, up to this. The PIN also
/// protects downloads, whose scripts run on the panel.
const MAX_PAUSE: Duration = Duration::from_secs(10 * 60);
/// Without any operation, a login ends after this time.
pub const IDLE: Duration = Duration::from_secs(15 * 60);

/// What must not be in a project file, kept in the runtime's data folder.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Secrets {
    pub pin: Option<String>,
    /// OPC UA passwords by connection.
    pub passwords: BTreeMap<String, String>,
}

impl Secrets {
    pub fn load(path: &Path) -> anyhow::Result<Secrets> {
        match std::fs::read_to_string(path) {
            // Without toml's message, which quotes the line.
            Ok(t) => toml::from_str(&t).map_err(|_| anyhow::anyhow!("{} is damaged", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Secrets::default()),
            Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
        }
    }

    /// Writes the file, readable by its owner only.
    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        use std::io::Write;
        let tmp = path.with_extension("tmp");
        let _ = std::fs::remove_file(&tmp);
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        let mut f = o.open(&tmp).with_context(|| format!("cannot write {}", tmp.display()))?;
        f.write_all(toml::to_string(self)?.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

pub fn check_pin(pin: &str) -> anyhow::Result<()> {
    if !(4..=12).contains(&pin.len()) || !pin.bytes().all(|b| b.is_ascii_digit()) {
        bail!("a PIN has 4 to 12 digits");
    }
    Ok(())
}

pub struct Access {
    pin: Option<String>,
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    failed: u32,
    pauses: u32,
    paused_until: Option<Instant>,
    /// Logins and when each ends.
    logins: HashMap<String, Instant>,
}

impl Access {
    pub fn new(pin: Option<String>) -> Access {
        Access { pin, inner: Mutex::default() }
    }

    pub fn has_pin(&self) -> bool {
        self.pin.is_some()
    }

    /// A token for this login, or why not.
    pub fn login(&self, pin: &str) -> Result<String, String> {
        let Some(right) = &self.pin else {
            return Err("Remote operation is off: no PIN is set on the panel.".into());
        };
        let mut n = self.inner.lock().unwrap();
        let now = Instant::now();
        if let Some(left) = n.paused_until.and_then(|t| t.checked_duration_since(now)) {
            return Err(format!("Too many wrong PINs. Try again in {} s.", left.as_secs() + 1));
        }
        if pin != right {
            n.failed += 1;
            if n.failed >= TRIES {
                n.failed = 0;
                n.paused_until = Some(now + (PAUSE * 2u32.pow(n.pauses.min(8))).min(MAX_PAUSE));
                n.pauses += 1;
            }
            return Err("Wrong PIN.".into());
        }
        (n.failed, n.pauses) = (0, 0);
        n.logins.retain(|_, end| *end > now);
        let mut raw = [0u8; 16];
        getrandom::fill(&mut raw).map_err(|_| "No random numbers available.".to_string())?;
        let token: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        n.logins.insert(token.clone(), now + IDLE);
        Ok(token)
    }

    pub fn valid(&self, token: &str) -> bool {
        self.inner.lock().unwrap().logins.get(token).is_some_and(|end| *end > Instant::now())
    }

    /// Whether the login still holds; if so, it starts counting again.
    pub fn renew(&self, token: &str) -> bool {
        let mut n = self.inner.lock().unwrap();
        let now = Instant::now();
        match n.logins.get_mut(token) {
            Some(end) if *end > now => {
                *end = now + IDLE;
                true
            }
            _ => false,
        }
    }

    pub fn logout(&self, token: &str) {
        self.inner.lock().unwrap().logins.remove(token);
    }
}

/// Whether a browser runs on the panel itself. The Host is checked too: a web page
/// elsewhere can point its own name at 127.0.0.1.
pub fn is_panel(peer: IpAddr, host: &str) -> bool {
    let name = match host.rsplit_once(':') {
        Some((n, port)) if port.bytes().all(|b| b.is_ascii_digit()) => n,
        _ => host,
    };
    peer.to_canonical().is_loopback() && ["localhost", "127.0.0.1", "[::1]"].contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guesses_are_limited() {
        let a = Access::new(Some("1234".into()));
        for _ in 0..TRIES {
            assert_eq!(a.login("0000"), Err("Wrong PIN.".into()));
        }
        // Even the right one has to wait.
        assert!(a.login("1234").unwrap_err().contains("Too many"));
    }

    #[test]
    fn logins() {
        let a = Access::new(Some("1234".into()));
        let t = a.login("1234").unwrap();
        assert!(a.valid(&t) && a.renew(&t) && !a.valid("") && !a.renew("x"));
        a.logout(&t);
        assert!(!a.valid(&t));
        assert!(Access::new(None).login("").is_err());
    }

    #[test]
    fn panel() {
        let local: IpAddr = "127.0.0.1".parse().unwrap();
        assert!(is_panel(local, "localhost:8080") && is_panel(local, "127.0.0.1"));
        assert!(is_panel("::1".parse().unwrap(), "[::1]:8080") && is_panel("::ffff:127.0.0.1".parse().unwrap(), "localhost"));
        assert!(!is_panel(local, "evil.example:8080"));
        assert!(!is_panel("192.168.0.9".parse().unwrap(), "localhost:8080"));
    }
}
