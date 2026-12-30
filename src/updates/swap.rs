//! Changes the exe while it's running. Windows doesn't let anyone overwrite
//! it, but it can get another name: `Koushin.exe` becomes `Koushin.exe.old`,
//! and the new one takes its place. The new one deletes the old one.

use std::ffi::OsString;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{env, fs, thread};

use crate::log;

/// The new version gets this, so it waits until the old one is closed.
pub const UPDATED: &str = "--updated";

/// `Koushin.exe` with something behind it.
fn with(exe: &Path, end: &str) -> PathBuf {
    let mut name = OsString::from(exe);
    name.push(end);
    name.into()
}

/// The new version, already in place of the old one.
pub struct New {
    exe: PathBuf,
    old: PathBuf,
}

// windows is so fucking stupid man
/// Puts the new exe in place of the one that's running.
pub fn put_in_place(content: &[u8]) -> Result<New, String> {
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    swap(exe, content)
}

fn swap(exe: PathBuf, content: &[u8]) -> Result<New, String> {
    let (new, mut old) = (with(&exe, ".new"), with(&exe, ".old"));
    let write = || -> io::Result<()> {
        let mut file = fs::File::create(&new)?;
        file.write_all(content)?;
        file.sync_all()
    };
    let cancel = |what: &str, e: io::Error| {
        let _ = fs::remove_file(&new);
        if e.kind() == ErrorKind::NotFound {
            return "the downloaded update disappeared (an antivirus may have removed it)".to_string();
        }
        format!("{what}: {e}")
    };
    write().map_err(|e| cancel("save the update", e))?;
    // One from before that's still in use, by an antivirus for example.
    if fs::remove_file(&old).is_err_and(|e| e.kind() != ErrorKind::NotFound) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        old = with(&exe, &format!(".old-{}", now.as_secs()));
    }
    fs::rename(&exe, &old).map_err(|e| cancel("move the current version aside", e))?;
    if let Err(e) = fs::rename(&new, &exe) {
        put_back(&old, &exe);
        return Err(cancel("put the new version in place", e));
    }
    Ok(New { exe, old })
}

fn put_back(old: &Path, exe: &Path) {
    if let Err(e) = fs::rename(old, exe) {
        log::write(&format!("update: could not restore the previous version: {e}"));
    }
}

impl New {
    /// Starts it, or puts the old version back if that's not possible.
    pub fn start(self) -> Result<(), String> {
        let folder = self.exe.parent().unwrap_or(Path::new("."));
        let Err(e) = Command::new(&self.exe).arg(UPDATED).current_dir(folder).spawn() else {
            return Ok(());
        };
        let _ = fs::remove_file(&self.exe);
        put_back(&self.old, &self.exe);
        Err(if e.kind() == ErrorKind::NotFound {
            "the new version disappeared before it could start (an antivirus may have removed it); \
             the current version was kept"
                .into()
        } else {
            format!("start the new version: {e} (the current version was kept)")
        })
    }
}

/// Deletes what updates left behind, also the ones of older versions.
pub fn clean_up() {
    let Ok(exe) = env::current_exe() else { return };
    let mut files = leftovers(&exe);
    delete(&mut files);
    if files.is_empty() {
        return;
    }
    // The old version can take a moment to close.
    thread::spawn(move || {
        for _ in 0..10 {
            thread::sleep(Duration::from_secs(3));
            delete(&mut files);
            if files.is_empty() {
                return;
            }
        }
        for file in files {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            log::write(&format!("update: could not remove leftover file {name}"));
        }
    });
}

/// Keeps the ones that can't be deleted yet.
fn delete(files: &mut Vec<PathBuf>) {
    files.retain(|f| fs::remove_file(f).is_err_and(|e| e.kind() != ErrorKind::NotFound));
}

fn leftovers(exe: &Path) -> Vec<PathBuf> {
    let mut files: Vec<_> = [".old", ".new", ".new.part"].iter().map(|end| with(exe, end)).collect();
    let Some(folder) = exe.parent() else { return files };
    for name in ["Koushin_new.exe", "Koushin_new.exe.part", "koushin_update.bat"] {
        files.push(folder.join(name));
    }
    let start = with(exe, ".old-")
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    let all = fs::read_dir(folder).into_iter().flatten().flatten();
    files.extend(
        all.filter(|f| f.file_name().to_string_lossy().to_lowercase().starts_with(&start))
            .map(|f| f.path()),
    );
    files.retain(|f| f.exists());
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An empty folder for one test, with a fake Koushin.
    fn folder(name: &str) -> PathBuf {
        let folder = env::temp_dir().join(format!("koushin-swap-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("Koushin.exe"), "before").unwrap();
        folder
    }

    fn names(folder: &Path) -> Vec<String> {
        let files = fs::read_dir(folder).unwrap().flatten();
        let mut names: Vec<_> = files.map(|f| f.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn puts_the_old_one_back() {
        let folder = folder("back");
        let exe = folder.join("Koushin.exe");
        let new = swap(exe.clone(), b"not a program").unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"not a program");
        assert_eq!(names(&folder), ["Koushin.exe", "Koushin.exe.old"]);
        assert!(new.start().unwrap_err().contains("the current version was kept"));
        assert_eq!(fs::read(&exe).unwrap(), b"before");
        assert_eq!(names(&folder), ["Koushin.exe"]);
        // An antivirus takes it away.
        let new = swap(exe.clone(), b"new").unwrap();
        fs::remove_file(&exe).unwrap();
        assert!(new.start().unwrap_err().contains("may have removed it); the current"));
        assert_eq!(fs::read(&exe).unwrap(), b"before");
        assert_eq!(names(&folder), ["Koushin.exe"]);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_old_one_in_use() {
        let folder = folder("in-use");
        let exe = folder.join("Koushin.exe");
        // A folder can't be deleted like a file, just like a file in use.
        fs::create_dir(folder.join("Koushin.exe.old")).unwrap();
        swap(exe.clone(), b"new").unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new");
        assert!(names(&folder)[2].starts_with("Koushin.exe.old-"));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn leaves_other_files_alone() {
        let folder = folder("clean");
        let trash = "Koushin.exe.old Koushin.exe.new Koushin.exe.new.part Koushin.exe.old-17 koushin_update.bat Koushin_new.exe";
        for name in trash.split(' ').chain(["Koushin.exe.older", "Other.exe.old", "notes.txt"]) {
            fs::write(folder.join(name), "").unwrap();
        }
        let mut files = leftovers(&folder.join("Koushin.exe"));
        delete(&mut files);
        assert!(files.is_empty());
        assert_eq!(
            names(&folder),
            ["Koushin.exe", "Koushin.exe.older", "Other.exe.old", "notes.txt"]
        );
        fs::remove_dir_all(folder).unwrap();
    }
}
