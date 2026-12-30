//! The format of the encrypted files:
//!
//! - 8 bytes that say what it is: "KSTA", the version of the format, the kind
//!   of file, the number of the key and a 0.
//! - Entries: 4 bytes with the length, 12 that are different every time, and
//!   the encrypted text.

use crate::windows::cipher::{Cipher, NONCE, TAG};
use crate::windows::random;

pub const HEAD: usize = 8;
const FORMAT: u8 = 1;
/// Goes up if there's ever another key.
const KEY_NUMBER: u8 = 1;
/// No entry is this long, so then the length is damaged.
const LONGEST: usize = 64 << 20;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Journal = 1,
    /// See checkpoint.rs. 2 was the old index.dat.
    Checkpoint = 3,
    /// A finished Wrapped (see wrapped/file.rs).
    Wrapped = 4,
}

impl Kind {
    pub fn head(self) -> [u8; HEAD] {
        [b'K', b'S', b'T', b'A', FORMAT, self as u8, KEY_NUMBER, 0]
    }
}

pub struct Vault(Cipher);

/// The entries of a file, and what's wrong with it.
#[derive(Default)]
pub struct Entries<'a> {
    /// The whole entry, and its text.
    pub good: Vec<(&'a [u8], Vec<u8>)>,
    pub damaged: usize,
    /// It ends in the middle of an entry.
    pub torn: bool,
}

impl Entries<'_> {
    pub fn all_fine(&self) -> bool {
        self.damaged == 0 && !self.torn
    }
}

impl Vault {
    pub fn new(key: &[u8; 32]) -> Vault {
        Vault(Cipher::new(key))
    }

    /// Makes an entry for this kind of file.
    pub fn seal(&self, kind: Kind, text: &[u8]) -> Vec<u8> {
        let nonce: [u8; NONCE] = random();
        let sealed = self.0.seal(&nonce, &kind.head(), text);
        let length = (NONCE + sealed.len()) as u32;
        [&length.to_le_bytes()[..], &nonce, &sealed].concat()
    }

    /// `None` if it's not a file of this kind, or one of a newer Koushin.
    pub fn open<'a>(&self, kind: Kind, file: &'a [u8]) -> Option<Entries<'a>> {
        let mut entries = Entries::default();
        let Some((head, mut rest)) = file.split_at_checked(HEAD) else {
            entries.torn = !file.is_empty();
            return Some(entries);
        };
        if head != kind.head() {
            return None;
        }
        while !rest.is_empty() {
            let Some((length, body)) = rest.split_first_chunk() else {
                entries.torn = true;
                break;
            };
            let length = u32::from_le_bytes(*length) as usize;
            if !(NONCE + TAG..=LONGEST).contains(&length) {
                // Nobody knows where the next one begins.
                entries.damaged += 1;
                entries.torn = true;
                break;
            }
            let Some(sealed) = body.get(..length) else {
                entries.torn = true;
                break;
            };
            let text = sealed
                .split_first_chunk()
                .and_then(|(nonce, data)| self.0.open(nonce, head, data));
            match text {
                Some(text) => entries.good.push((&rest[..4 + length], text)),
                None => entries.damaged += 1,
            }
            rest = &body[length..];
        }
        Some(entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seals_and_opens() {
        let vault = Vault::new(&[3; 32]);
        let texts = [&b"{\"title\":\"Show\"}"[..], b"2", b""];
        let mut file = Kind::Journal.head().to_vec();
        for text in texts {
            file.extend(vault.seal(Kind::Journal, text));
        }
        assert!(!file.windows(4).any(|w| w == b"Show"));
        let open = |file: &[u8]| {
            let e = vault.open(Kind::Journal, file)?;
            Some((
                e.good.iter().map(|(_, text)| text.clone()).collect::<Vec<_>>(),
                e.damaged,
                e.torn,
            ))
        };
        assert_eq!(open(&file).unwrap(), (texts.map(<[u8]>::to_vec).to_vec(), 0, false));
        assert_eq!(open(&[]).unwrap(), (vec![], 0, false));

        // Every byte counts, and one damaged entry doesn't cost the others.
        for i in 0..file.len() {
            let mut bad = file.clone();
            bad[i] ^= 1;
            match open(&bad) {
                None => assert!(i < HEAD),
                Some((good, damaged, torn)) => assert!(i >= HEAD && good.len() < 3 && (damaged > 0 || torn)),
            }
        }
        let mut bad = file.clone();
        bad[HEAD + 20] ^= 1;
        assert_eq!(open(&bad).unwrap(), (vec![b"2".to_vec(), vec![]], 1, false));

        // The power went out while it was written.
        let first = HEAD + 4 + NONCE + texts[0].len() + TAG;
        for end in 1..file.len() {
            let (good, damaged, torn) = open(&file[..end]).unwrap();
            assert_eq!((damaged, !good.is_empty()), (0, end >= first));
            assert_eq!(torn, ![HEAD, first, first + 4 + NONCE + 1 + TAG].contains(&end), "{end}");
        }

        // Another kind, and another key
        assert!(vault.open(Kind::Checkpoint, &file).is_none());
        file[5] = Kind::Checkpoint as u8;
        assert_eq!(vault.open(Kind::Checkpoint, &file).unwrap().damaged, 3);
        file[5] = Kind::Journal as u8;
        assert_eq!(Vault::new(&[4; 32]).open(Kind::Journal, &file).unwrap().damaged, 3);
    }
}
