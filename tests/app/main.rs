//! Runs the whole app with a fake mpv and Discord. Doesn't work with
//! `--features release`, that one ignores the test variables.
#![cfg(all(windows, not(feature = "release")))]

mod anilist;
mod filler;
mod manga;
mod menu;
mod party;
mod playback;
mod programs;
mod relay;
mod site;
mod start;
mod startup;
mod statistics;
mod themes;
mod updates;
mod wrapped;
