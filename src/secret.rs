//! Secrets kept in the settings file (API keys, alarm tokens, search keys).
//!
//! On Windows they are written encrypted with DPAPI for the signed-in user: the file alone,
//! copied to another account or PC, does not give the keys away. A value without the
//! `dpapi:` prefix is an older plain-text save and is read as is; the next save encrypts it.
//! A value that cannot be decrypted (another user's or another PC's file) reads as empty,
//! so the app asks for the key again instead of sending garbage.
//!
//! On macOS they are encrypted with AES-256-GCM under a random key that only the login
//! Keychain holds (`keychain:` prefix). When the Keychain says no, the value is not written
//! at all: the settings window promises that a saved key is encrypted.

/// Prefix of a value encrypted on this system: the prefix + hex of the blob.
#[cfg(not(target_os = "macos"))]
const PREFIX: &str = DPAPI;
#[cfg(target_os = "macos")]
const PREFIX: &str = KEYCHAIN;

const DPAPI: &str = "dpapi:";
const KEYCHAIN: &str = "keychain:";

/// Extra entropy: another program running as the same user cannot decrypt the values
/// without knowing it.
#[cfg(windows)]
const ENTROPY: &[u8] = b"SymphonyCanvas/settings-secret/v1";

/// Serde adapter for `#[serde(with = "crate::secret::serde_secret")]` string fields.
pub mod serde_secret {
    pub fn serialize<S: serde::Serializer>(value: &str, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&super::protect(value))
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
        let stored = <String as serde::Deserialize>::deserialize(d)?;
        Ok(super::unprotect(&stored))
    }
}

/// The stored form of `plain`. Empty stays empty; on a system without either way to encrypt
/// (Linux) the value is kept as is.
pub fn protect(plain: &str) -> String {
    if plain.is_empty() {
        return String::new();
    }
    match os_protect(plain.as_bytes()) {
        Some(blob) => format!("{PREFIX}{}", hex(&blob)),
        None if cfg!(target_os = "macos") => String::new(),
        None => plain.to_string(),
    }
}

/// The plain value of a stored one ("" when it cannot be decrypted).
pub fn unprotect(stored: &str) -> String {
    let Some(rest) = stored.strip_prefix(PREFIX) else {
        // Another system's blob is not a key.
        let foreign = stored.starts_with(DPAPI) || stored.starts_with(KEYCHAIN);
        return if foreign {
            String::new()
        } else {
            stored.to_string()
        };
    };
    unhex(rest)
        .and_then(|blob| os_unprotect(&blob))
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

#[cfg(windows)]
fn blob_in(bytes: &[u8]) -> windows_sys::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB {
    windows_sys::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr() as *mut u8,
    }
}

/// Copies an output blob and frees the OS allocation.
#[cfg(windows)]
fn take_blob(out: windows_sys::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB) -> Vec<u8> {
    // SAFETY: on success the API filled `out` with a LocalAlloc'd buffer of cbData bytes,
    // which is read once and then released.
    unsafe {
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        windows_sys::Win32::Foundation::LocalFree(out.pbData as _);
        bytes
    }
}

#[cfg(windows)]
fn os_protect(plain: &[u8]) -> Option<Vec<u8>> {
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
    };
    let input = blob_in(plain);
    let entropy = blob_in(ENTROPY);
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    // SAFETY: every pointer refers to a live local for the duration of the call.
    let ok = unsafe {
        CryptProtectData(
            &input,
            std::ptr::null(),
            &entropy,
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        )
    };
    (ok != 0).then(|| take_blob(out))
}

#[cfg(windows)]
fn os_unprotect(blob: &[u8]) -> Option<Vec<u8>> {
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };
    let input = blob_in(blob);
    let entropy = blob_in(ENTROPY);
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    // SAFETY: as in `os_protect`.
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            std::ptr::null_mut(),
            &entropy,
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        )
    };
    (ok != 0).then(|| take_blob(out))
}

#[cfg(target_os = "macos")]
mod keychain {
    use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
    use security_framework::passwords::{get_generic_password, set_generic_password};

    const KEY_LEN: usize = 32;
    /// `errSecItemNotFound`: there is no such item yet.
    const NOT_FOUND: i32 = -25300;

    /// The key under `service` in the login Keychain, made on first use. Only a missing item
    /// is made: after a refusal the one there must stay, or every saved value is lost.
    pub(super) fn key_in_keychain(service: &str) -> Option<[u8; KEY_LEN]> {
        const ACCOUNT: &str = "settings-key";
        match get_generic_password(service, ACCOUNT) {
            Ok(bytes) => bytes.try_into().ok(),
            Err(e) if e.code() == NOT_FOUND => {
                let mut key = [0u8; KEY_LEN];
                aws_lc_rs::rand::fill(&mut key).ok()?;
                set_generic_password(service, ACCOUNT, &key).ok()?;
                Some(key)
            }
            Err(e) => {
                eprintln!("Keychain: {e}");
                None
            }
        }
    }

    /// Asked once per run: every save encrypts, and a refusal must not ask again each time.
    fn key() -> Option<LessSafeKey> {
        // Tests never touch the user's Keychain.
        #[cfg(test)]
        let bytes = Some([7u8; KEY_LEN]);
        #[cfg(not(test))]
        let bytes = {
            static KEY: std::sync::OnceLock<Option<[u8; KEY_LEN]>> = std::sync::OnceLock::new();
            *KEY.get_or_init(|| key_in_keychain("Symphony Canvas"))
        };
        Some(LessSafeKey::new(
            UnboundKey::new(&AES_256_GCM, &bytes?).ok()?,
        ))
    }

    /// Nonce, then the sealed text with its tag.
    pub(super) fn seal(plain: &[u8]) -> Option<Vec<u8>> {
        let mut nonce = [0u8; NONCE_LEN];
        aws_lc_rs::rand::fill(&mut nonce).ok()?;
        let mut sealed = plain.to_vec();
        key()?
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::empty(),
                &mut sealed,
            )
            .ok()?;
        let mut out = nonce.to_vec();
        out.append(&mut sealed);
        Some(out)
    }

    pub(super) fn open(blob: &[u8]) -> Option<Vec<u8>> {
        let (nonce, sealed) = blob.split_at_checked(NONCE_LEN)?;
        let mut text = sealed.to_vec();
        let plain = key()?
            .open_in_place(
                Nonce::try_assume_unique_for_key(nonce).ok()?,
                Aad::empty(),
                &mut text,
            )
            .ok()?;
        Some(plain.to_vec())
    }
}

#[cfg(target_os = "macos")]
use keychain::{open as os_unprotect, seal as os_protect};

#[cfg(not(any(windows, target_os = "macos")))]
fn os_protect(_plain: &[u8]) -> Option<Vec<u8>> {
    None
}

#[cfg(not(any(windows, target_os = "macos")))]
fn os_unprotect(_blob: &[u8]) -> Option<Vec<u8>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_encrypted_and_read_back() {
        let stored = protect("sk-secret-123");
        #[cfg(any(windows, target_os = "macos"))]
        {
            assert!(stored.starts_with(PREFIX), "{stored}");
            assert!(!stored.contains("sk-secret"));
            // Same plain text, different blob each time (DPAPI's salt, the nonce).
            assert_ne!(stored, protect("sk-secret-123"));
        }
        assert_eq!(unprotect(&stored), "sk-secret-123");
        assert_eq!(protect(""), "");
        // An older plain-text save reads as is.
        assert_eq!(unprotect("legacy-plain"), "legacy-plain");
    }

    #[test]
    fn foreign_or_damaged_values_read_as_empty() {
        assert_eq!(unprotect("dpapi:zz"), "");
        assert_eq!(unprotect("dpapi:0102"), "");
        assert_eq!(unprotect("keychain:zz"), "");
        assert_eq!(unprotect("keychain:0102"), "");
        assert_eq!(unprotect(&format!("keychain:{}", "00".repeat(40))), "");
        let stored = protect("abc");
        if stored.starts_with(PREFIX) {
            // Flip the last byte: the blob no longer verifies.
            let mut damaged = stored.clone();
            let last = damaged.pop().unwrap();
            damaged.push(if last == '0' { '1' } else { '0' });
            assert_eq!(unprotect(&damaged), "");
        }
    }

    /// The real login Keychain, under a name of its own that is removed again.
    /// cargo test -- --ignored live_keychain
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore]
    fn live_keychain() {
        let service = format!("Symphony Canvas test {}", std::process::id());
        let made = keychain::key_in_keychain(&service).expect("made");
        assert_ne!(made, [0; 32]);
        let again = keychain::key_in_keychain(&service).expect("read back");
        assert_eq!(made, again, "kept, not made anew");
        security_framework::passwords::delete_generic_password(&service, "settings-key").unwrap();
    }
}
