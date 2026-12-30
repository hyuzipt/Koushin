//! A test Wrapped, only for dev builds:
//!
//! - `--wrapped-test` makes one of the year until today and opens it. It has
//!   a folder of its own, so the real one doesn't notice.
//! - `--wrapped-test-delete` deletes it again.
//! - `--wrapped-regenerate 2026` deletes a real one, so it's made again.
//! - `--wrapped-preview` shows made-up data (see preview.rs).
//!
//! Only `cargo build --release --features wrapped-test` has the key of the
//! statistics too.

/// Does what it was started for. Then it shouldn't be a normal Koushin.
#[cfg(all(feature = "release", not(feature = "wrapped-test")))]
pub fn run() -> bool {
    false
}

#[cfg(any(not(feature = "release"), feature = "wrapped-test"))]
pub use testing::run;

#[cfg(any(not(feature = "release"), feature = "wrapped-test"))]
mod testing {
    use std::fs::{self, File};
    use std::path::{Path, PathBuf};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};
    use std::{env, io, thread};

    use super::super::anilist::Problem;
    use super::super::dates;
    use super::super::file::{remove_others, Finished};
    use super::super::make::{Failed, Maker};
    use super::super::page::Page;
    use crate::windows::{browser, message};
    use crate::{log, settings, stats};

    const TITLE: &str = "Koushin Wrapped (test)";

    pub fn run() -> bool {
        let mut args = env::args().skip(1).skip_while(|a| !a.starts_with("--wrapped-"));
        let (Some(what), value) = (args.next(), args.next().unwrap_or_default()) else {
            return false;
        };
        match &*what {
            "--wrapped-test" => test(),
            "--wrapped-test-delete" => delete(),
            "--wrapped-regenerate" => {
                if let Ok(year) = value.parse::<i64>() {
                    let _ = fs::remove_file(stats::folder().join(format!("wrapped-{year}.dat")));
                    log::write(&format!("wrapped: removed {year}; it will be generated again"));
                }
            }
            #[cfg(not(feature = "release"))]
            "--wrapped-preview" => super::super::preview::show(&value),
            _ => return false,
        }
        true
    }

    fn folder() -> PathBuf {
        stats::folder().join("wrapped-test")
    }

    fn failed(what: &str, why: &str) {
        log::write(&format!("wrapped test: {why}"));
        message::error(TITLE, &format!("The test Wrapped couldn't be {what}.\n\n{why}"));
    }

    fn test() {
        let Some(vault) = stats::vault() else {
            let text = "A test Wrapped needs a test build (--features wrapped-test): development builds have \
                statistics off.\n\nIn a development build, use --wrapped-preview instead.";
            return message::error(TITLE, text);
        };
        settings::load();
        let maker = Maker {
            dates: dates::until_today(),
            folder: folder(),
            vault,
            // It opens right away, with or without the song.
            patience: 0,
        };
        if !maker.place().exists() {
            // Two would share AniList's limit, and slow each other down.
            let Ok(_only_one) = only_one(&maker.folder) else {
                let text = "A test Wrapped is already being made. It opens in your browser when it's ready.";
                return message::info(TITLE, text);
            };
            if let Err(why) = make(&maker) {
                let nothing = "There's nothing to show yet: you're not signed in to AniList and Koushin hasn't \
                    recorded any watching this year.";
                let why = if why == Failed::Nothing {
                    nothing.into()
                } else {
                    why.to_string()
                };
                return failed("made", &why);
            }
        }
        match maker.place().load(&maker.vault) {
            Ok(finished) => {
                if let Err(e) = show(finished) {
                    log::write(&format!("wrapped test: {e}"));
                }
            }
            Err(e) => failed(
                "opened",
                &format!("{e}\n\nDelete it with --wrapped-test-delete and try again."),
            ),
        }
    }

    /// Nobody else can lock the file until it's closed.
    fn only_one(folder: &Path) -> io::Result<File> {
        fs::create_dir_all(folder)?;
        let file = File::create(folder.join("making.lock"))?;
        file.try_lock()?;
        Ok(file)
    }

    fn make(maker: &Maker) -> Result<(), Failed> {
        thread::spawn(|| {
            let text = "Making a test Wrapped from your Koushin statistics and AniList so far.\n\nIt takes a minute \
                or two and opens in your browser when it's ready. If AniList is busy it takes longer: it waits and \
                goes on by itself. You can close this message.";
            message::info(TITLE, text);
        });
        let start = Instant::now();
        loop {
            let (asked, result) = maker.make();
            let Err(why) = result else {
                let time = start.elapsed().as_secs();
                log::write(&format!("wrapped test: made ({asked} AniList requests, {time} s)"));
                return Ok(());
            };
            let refused = matches!(why, Failed::AniList(Problem::Refused(_)));
            if asked == 0 || refused || start.elapsed() > Duration::from_secs(3 * 60 * 60) {
                return Err(why);
            }
            log::write(&format!("wrapped test: {why}; trying again in a minute"));
            thread::sleep(Duration::from_secs(60));
        }
    }

    /// Opens it and waits until it's closed.
    pub fn show(finished: Finished) -> io::Result<()> {
        let (done, closed) = mpsc::channel();
        let page = Page::open(finished, move || {
            let _ = done.send(());
        })?;
        browser::open(&page.url);
        let _ = closed.recv();
        Ok(())
    }

    fn delete() {
        let folder = folder();
        if !folder.exists() {
            return message::info(TITLE, "There's no test Wrapped to delete.");
        }
        remove_others(&folder, None);
        if let Err(e) = fs::remove_dir_all(&folder) {
            return message::error(TITLE, &format!("The test Wrapped couldn't be deleted.\n\n{e}"));
        }
        log::write("wrapped test: deleted");
        message::info(TITLE, "Test Wrapped deleted. Your real Wrapped isn't affected.");
    }
}
#[cfg(not(feature = "release"))]
pub use testing::show;
