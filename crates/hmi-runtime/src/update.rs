//! Updates of this program that RhubarbHMI Studio sends.
//!
//! The runtime has no rights to replace the installed program, and needs none: the one that
//! was sent lies in the data folder, and the installed one starts it in its place. So an
//! update can do no more than the runtime could before. If it doesn't stay up, the installed
//! one goes on by itself. The installer removes it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Set for a program that was sent: the version of the installed one, and its file.
const INSTALLED: &str = "RHUBARBHMI_INSTALLED_VERSION";
const LAUNCHER: &str = "RHUBARBHMI_LAUNCHER";
/// It counts as working after this time.
pub const PROVEN: Duration = Duration::from_secs(20);
/// Starts without getting that far, until it is given up.
const TRIES: u32 = 4;
pub const MAX_SIZE: usize = 100 << 20;
const NAME: &str = "rhubarbhmi-runtime";

pub struct Updates {
    folder: PathBuf,
    /// Nothing older is taken: it might not know updates, and then there is no way back.
    oldest: String,
}

impl Updates {
    pub fn new(data: &Path) -> Updates {
        let oldest = std::env::var(INSTALLED).unwrap_or_else(|_| env!("CARGO_PKG_VERSION").into());
        Updates { folder: data.join("runtime"), oldest }
    }

    /// Checks a program and puts it in place for the next start. Returns its version.
    pub fn install(&self, program: &[u8]) -> Result<String, String> {
        right_kind(program)?;
        let write = |e: std::io::Error| format!("The panel can't store the update: {e}");
        std::fs::create_dir_all(&self.folder).map_err(write)?;
        let new = self.folder.join("new");
        let result = store(&new, program).map_err(write).and_then(|()| {
            let version = version_of(&new)?;
            if number(&version) < number(&self.oldest) {
                return Err(format!("Version {version} is older than the installed one ({}). To go back, run its installer on the panel.", self.oldest));
            }
            let _ = std::fs::remove_file(self.folder.join("starts"));
            std::fs::rename(&new, self.folder.join(NAME)).map_err(write)?;
            Ok(version)
        });
        if result.is_err() {
            let _ = std::fs::remove_file(&new);
        }
        result
    }

    /// This start went well.
    pub fn proven(&self) {
        let _ = std::fs::remove_file(self.folder.join("starts"));
    }
}

fn store(path: &Path, program: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let _ = std::fs::remove_file(path);
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o755);
    let mut f = o.open(path)?;
    f.write_all(program)?;
    f.sync_all()
}

/// A Linux program for this processor: by the ELF header.
fn right_kind(program: &[u8]) -> Result<(), String> {
    if program.len() < 64 || !program.starts_with(b"\x7fELF") {
        return Err("This file is not a RhubarbHMI runtime for the panel.".into());
    }
    let name = |machine: u16| match machine {
        183 => "aarch64",
        40 => "arm",
        62 => "x86_64",
        _ => "another processor",
    };
    let is = name(u16::from_le_bytes([program[18], program[19]]));
    if is != std::env::consts::ARCH {
        return Err(format!("This runtime is for {is}, but the panel needs the one for {}.", std::env::consts::ARCH));
    }
    Ok(())
}

/// Asks the program itself, which also shows that it runs here.
fn version_of(program: &Path) -> Result<String, String> {
    let not = || "This program doesn't run on the panel, or is not a RhubarbHMI runtime.".to_string();
    let start = Instant::now();
    let mut child = loop {
        let c = Command::new(program).arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
        match c {
            Ok(c) => break c,
            // Another thread that starts a program right now holds the file open for writing
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && start.elapsed() < Duration::from_secs(3) => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => return Err(not()),
        }
    };
    while child.try_wait().map_err(|_| not())?.is_none() {
        if start.elapsed() > Duration::from_secs(15) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(not());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut text = String::new();
    std::io::Read::read_to_string(&mut child.stdout.take().ok_or_else(not)?, &mut text).map_err(|_| not())?;
    text.trim().strip_prefix(NAME).map(|v| v.trim().to_string()).filter(|v| number(v) > [0; 3]).ok_or_else(not)
}

fn number(version: &str) -> [u32; 3] {
    let mut parts = version.split(['.', '-', '+']).map(|p| p.parse().unwrap_or(0));
    [(); 3].map(|()| parts.next().unwrap_or(0))
}

/// The program that was sent, if this one should start it: counts the start.
fn to_start(data: &Path) -> Option<PathBuf> {
    let folder = data.join("runtime");
    let program = folder.join(NAME);
    if !program.exists() {
        return None;
    }
    let count = folder.join("starts");
    let starts = std::fs::read_to_string(&count).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0u32);
    if starts >= TRIES {
        log::error!("the runtime sent from Studio did not stay up: going on with the installed one");
        let _ = std::fs::rename(&program, folder.join("failed"));
        let _ = std::fs::remove_file(count);
        return None;
    }
    if let Err(e) = std::fs::write(&count, (starts + 1).to_string()) {
        // Uncounted, a broken one would be started forever
        log::error!("cannot write {}: {e}; going on with the installed runtime", count.display());
        return None;
    }
    Some(program)
}

/// Goes on as the program that Studio sent last, if there is one.
pub fn start_newest(data: &Path) {
    if std::env::var_os(INSTALLED).is_some() {
        return;
    }
    let (Some(program), Ok(own)) = (to_start(data), std::env::current_exe()) else { return };
    let mut c = Command::new(&program);
    c.args(arguments()).env(INSTALLED, env!("CARGO_PKG_VERSION")).env(LAUNCHER, own);
    let e = replace_self(c);
    log::error!("cannot start {}: {e}; going on with the installed runtime", program.display());
}

/// Starts again from the installed program, with the same arguments.
pub fn restart() -> std::io::Error {
    let program = match std::env::var_os(LAUNCHER) {
        Some(p) => PathBuf::from(p),
        None => match std::env::current_exe() {
            Ok(p) => p,
            Err(e) => return e,
        },
    };
    let mut c = Command::new(program);
    c.args(arguments()).env_remove(INSTALLED).env_remove(LAUNCHER);
    replace_self(c)
}

fn arguments() -> impl Iterator<Item = OsString> {
    std::env::args_os().skip(1)
}

#[cfg(unix)]
fn replace_self(mut c: Command) -> std::io::Error {
    std::os::unix::process::CommandExt::exec(&mut c)
}

#[cfg(not(unix))]
fn replace_self(_: Command) -> std::io::Error {
    std::io::ErrorKind::Unsupported.into()
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hmi-update-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn wrong_files_are_refused() {
        let data = folder("wrong");
        let u = Updates { folder: data.join("runtime"), oldest: "0.1.0".into() };
        assert!(u.install(b"hello").unwrap_err().contains("not a RhubarbHMI runtime"));
        let mut other = vec![0u8; 100];
        other[..4].copy_from_slice(b"\x7fELF");
        other[18] = 8;
        assert!(u.install(&other).unwrap_err().contains("another processor"));
        // A program for this processor, but another one
        let e = u.install(&std::fs::read("/bin/true").unwrap()).unwrap_err();
        assert!(e.contains("is not a RhubarbHMI runtime"), "{e}");
        assert_eq!(std::fs::read_dir(data.join("runtime")).unwrap().count(), 0, "nothing stays behind");
        assert!(to_start(&data).is_none());
    }

    #[test]
    fn one_that_fails_is_given_up() {
        let data = folder("fails");
        store_program(&data);
        for _ in 0..TRIES {
            assert!(to_start(&data).is_some());
        }
        assert!(to_start(&data).is_none());
        assert!(to_start(&data).is_none(), "and stays so");

        store_program(&data);
        let u = Updates { folder: data.join("runtime"), oldest: "0.1.0".into() };
        for _ in 0..3 * TRIES {
            assert!(to_start(&data).is_some());
            u.proven();
        }
    }

    fn store_program(data: &Path) {
        std::fs::create_dir_all(data.join("runtime")).unwrap();
        store(&data.join("runtime").join(NAME), b"x").unwrap();
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(number("0.1.10") > number("0.1.9") && number("1.0.0-rc1") == number("1.0"));
        assert_eq!(number("no version"), [0; 3]);
    }
}
