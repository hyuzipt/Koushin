//! The folder with everything Koushin keeps: `%AppData%\Koushin`.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;
use std::{env, ffi::OsString, thread};

static FOLDER: LazyLock<PathBuf> = LazyLock::new(|| {
    let base = env::var_os("APPDATA").filter(|v| !v.is_empty());
    let folder = PathBuf::from(base.unwrap_or_else(|| OsString::from(env::temp_dir()))).join("Koushin");
    let _ = fs::create_dir_all(&folder);
    folder
});

pub fn path(name: &str) -> PathBuf {
    FOLDER.join(name)
}

pub fn write(name: &str, content: &[u8]) -> io::Result<()> {
    replace(&path(name), content)
}

/// Writes a whole file. If the computer stops halfway, the old one is still
/// there.
pub fn replace(file: &Path, content: &[u8]) -> io::Result<()> {
    let mut name = file.as_os_str().to_owned();
    name.push(".new");
    let new = PathBuf::from(name);
    let mut out = File::create(&new)?;
    out.write_all(content)?;
    out.sync_all()?;
    drop(out);
    // Another program can be reading the old one for a moment.
    let mut tries = 0;
    while let Err(e) = fs::rename(&new, file) {
        tries += 1;
        if tries == 10 {
            let _ = fs::remove_file(&new);
            return Err(e);
        }
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::windows::fs::OpenOptionsExt;

    use super::*;

    #[test]
    fn someone_reads_the_old_one() {
        let file = env::temp_dir().join(format!("koushin-files-{}", std::process::id()));
        replace(&file, b"old").unwrap();
        let open = || File::options().read(true).share_mode(1).open(&file).unwrap();
        let reader = open();
        let done = thread::spawn(move || {
            thread::sleep(Duration::from_millis(60));
            drop(reader);
        });
        replace(&file, b"new").unwrap();
        done.join().unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");
        // Not forever.
        let reader = open();
        assert!(replace(&file, b"newer").is_err());
        drop(reader);
        assert_eq!(fs::read(&file).unwrap(), b"new");
        fs::remove_file(file).unwrap();
    }
}
