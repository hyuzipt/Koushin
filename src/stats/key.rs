//! The key of the statistics. It's the same in every Koushin and never
//! changes, because nobody could read what they have with another one.
//!
//! Only the exe for people has it (see build.rs). Without it, Koushin doesn't
//! keep statistics.

#[cfg(feature = "release")]
pub fn get() -> Option<[u8; 32]> {
    Some(*include_bytes!(concat!(env!("OUT_DIR"), "/statistics.key")))
}

/// Tests bring their own.
#[cfg(not(feature = "release"))]
pub fn get() -> Option<[u8; 32]> {
    let text = crate::config::statistics_key();
    let mut key = [0; 32];
    if text.len() != 64 || !text.is_ascii() {
        return None;
    }
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(key)
}
