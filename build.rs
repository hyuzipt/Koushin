//! Puts the icon, version info and manifest in the exe. Release builds also
//! get the statistics key.

use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    exe_info();
    if env::var_os("CARGO_FEATURE_RELEASE").is_some() {
        statistics_key(Path::new("statistics.key"));
    }
}

/// The version comes from Cargo.toml.
#[cfg(windows)]
fn exe_info() {
    println!("cargo:rerun-if-changed=assets");
    let mut info = winresource::WindowsResource::new();
    info.set_language(0x0409)
        .set_icon_with_id("assets/koushin.ico", "APP")
        .set_manifest_file("assets/koushin.manifest")
        .set("ProductName", "Koushin")
        .set("FileDescription", "Koushin")
        .set("InternalName", "Koushin")
        .set("OriginalFilename", "Koushin.exe")
        .set("CompanyName", "hyuzipt")
        .set("LegalCopyright", "Copyright (c) 2025 hyuzipt")
        .set(
            "Comments",
            "Shows what you watch in mpv on Discord and keeps AniList up to date.",
        );
    info.compile().expect("the icon and version info can't be made");
}

/// The key is in a file that isn't on GitHub. No key = no release build,
/// otherwise everyone's statistics would just stop.
fn statistics_key(file: &Path) {
    println!("cargo:rerun-if-changed={}", file.display());
    let text = fs::read_to_string(file).unwrap_or_else(|_| panic!("the statistics key is missing: {}", file.display()));
    let key = read(&text).unwrap_or_else(|| panic!("there's no real key in {}", file.display()));
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("statistics.key");
    fs::write(out, key).expect("the statistics key can't be passed on");
}

/// 64 letters and numbers. A real key has many different bytes.
fn read(hex: &str) -> Option<[u8; 32]> {
    let hex = hex.trim();
    if hex.len() != 64 || !hex.is_ascii() {
        return None;
    }
    let mut key = [0; 32];
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    let mut different = key.to_vec();
    different.sort_unstable();
    different.dedup();
    (different.len() >= 8).then_some(key)
}
