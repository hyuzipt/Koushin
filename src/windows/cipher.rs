//! Encryption that also notices every change to the data (AES-256-GCM).

use std::ptr;

use windows_sys::Win32::Security::Cryptography::{
    BCryptDecrypt, BCryptDestroyKey, BCryptEncrypt, BCryptGenerateSymmetricKey, BCRYPT_AES_GCM_ALG_HANDLE,
    BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO, BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION, BCRYPT_KEY_HANDLE,
};

/// Has to be another one every time.
pub const NONCE: usize = 12;
/// How much longer the encrypted data is.
pub const TAG: usize = 16;

pub struct Cipher(BCRYPT_KEY_HANDLE);

impl Cipher {
    pub fn new(key: &[u8; 32]) -> Cipher {
        let mut handle = ptr::null_mut();
        // SAFETY: Windows only reads the 32 bytes, and makes room for itself.
        let status = unsafe {
            BCryptGenerateSymmetricKey(
                BCRYPT_AES_GCM_ALG_HANDLE,
                &mut handle,
                ptr::null_mut(),
                0,
                key.as_ptr(),
                32,
                0,
            )
        };
        assert_eq!(status, 0, "no encryption");
        Cipher(handle)
    }

    /// `head` isn't encrypted, but `open` needs exactly the same one.
    pub fn seal(&self, nonce: &[u8; NONCE], head: &[u8], text: &[u8]) -> Vec<u8> {
        let mut out = vec![0; text.len() + TAG];
        let (data, tag) = out.split_at_mut(text.len());
        let (info, mut size) = (info(nonce, head, tag.as_mut_ptr()), 0);
        // SAFETY: everything in `info` lives long enough, and `data` has
        // room for as many bytes as `text`.
        let status = unsafe {
            BCryptEncrypt(
                self.0,
                text.as_ptr(),
                text.len() as u32,
                (&raw const info).cast(),
                ptr::null_mut(),
                0,
                data.as_mut_ptr(),
                data.len() as u32,
                &mut size,
                0,
            )
        };
        assert_eq!(status, 0, "encryption failed");
        out
    }

    /// `None` if it was changed, or encrypted with another key.
    pub fn open(&self, nonce: &[u8; NONCE], head: &[u8], data: &[u8]) -> Option<Vec<u8>> {
        let (data, tag) = data.split_at_checked(data.len().checked_sub(TAG)?)?;
        let mut out = vec![0; data.len()];
        // Windows only reads the tag here.
        let (info, mut size) = (info(nonce, head, tag.as_ptr().cast_mut()), 0);
        // SAFETY: see `seal`.
        let status = unsafe {
            BCryptDecrypt(
                self.0,
                data.as_ptr(),
                data.len() as u32,
                (&raw const info).cast(),
                ptr::null_mut(),
                0,
                out.as_mut_ptr(),
                out.len() as u32,
                &mut size,
                0,
            )
        };
        (status == 0).then_some(out)
    }
}

impl Drop for Cipher {
    fn drop(&mut self) {
        // SAFETY: the key is only destroyed here.
        unsafe { BCryptDestroyKey(self.0) };
    }
}

fn info(nonce: &[u8; NONCE], head: &[u8], tag: *mut u8) -> BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
    BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
        cbSize: size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32,
        dwInfoVersion: BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION,
        // Windows only reads these two.
        pbNonce: nonce.as_ptr().cast_mut(),
        cbNonce: NONCE as u32,
        pbAuthData: head.as_ptr().cast_mut(),
        cbAuthData: head.len() as u32,
        pbTag: tag,
        cbTag: TAG as u32,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Test case 16 of the specification of GCM, so others can read it too.
    #[test]
    fn same_as_everywhere() {
        let bytes = |hex: &str| -> Vec<u8> {
            let digits = hex.as_bytes().chunks(2);
            digits
                .map(|d| u8::from_str_radix(std::str::from_utf8(d).unwrap(), 16).unwrap())
                .collect()
        };
        let key = bytes("feffe9928665731c6d6a8f9467308308feffe9928665731c6d6a8f9467308308");
        let nonce = bytes("cafebabefacedbaddecaf888").try_into().unwrap();
        let head = bytes("feedfacedeadbeeffeedfacedeadbeefabaddad2");
        let text = bytes(
            "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a72\
             1c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39",
        );
        let want = bytes(
            "522dc1f099567d07f47f37a32a84427d643a8cdcbfe5c0c97598a2bd2555d1aa\
             8cb08e48590dbb3da7b08b1056828838c5f61e6393ba7a0abcc9f662\
             76fc6ece0f4e1768cddf8853bb2d551b",
        );
        let cipher = Cipher::new(&key.try_into().unwrap());
        let mut sealed = cipher.seal(&nonce, &head, &text);
        assert_eq!(sealed, want);
        assert_eq!(cipher.open(&nonce, &head, &sealed), Some(text));
        assert_eq!(cipher.open(&nonce, b"another", &sealed), None);
        sealed[3] ^= 1;
        assert_eq!(cipher.open(&nonce, &head, &sealed), None);
        assert_eq!(cipher.open(&nonce, &head, b"short"), None);
    }
}
