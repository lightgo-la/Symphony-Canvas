//! Secrets kept in the settings file (API keys, alarm tokens, search keys).
//!
//! On Windows they are written encrypted with DPAPI for the signed-in user: the file alone,
//! copied to another account or PC, does not give the keys away. A value without the
//! `dpapi:` prefix is an older plain-text save and is read as is; the next save encrypts it.
//! A value that cannot be decrypted (another user's or another PC's file) reads as empty,
//! so the app asks for the key again instead of sending garbage.

/// Prefix of an encrypted value: `dpapi:` + hex of the DPAPI blob.
const PREFIX: &str = "dpapi:";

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

/// The stored form of `plain`. Empty stays empty; without DPAPI the value is kept as is.
pub fn protect(plain: &str) -> String {
    if plain.is_empty() {
        return String::new();
    }
    match dpapi_protect(plain.as_bytes()) {
        Some(blob) => format!("{PREFIX}{}", hex(&blob)),
        None => plain.to_string(),
    }
}

/// The plain value of a stored one ("" when it cannot be decrypted).
pub fn unprotect(stored: &str) -> String {
    let Some(rest) = stored.strip_prefix(PREFIX) else {
        return stored.to_string();
    };
    unhex(rest)
        .and_then(|blob| dpapi_unprotect(&blob))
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
fn dpapi_protect(plain: &[u8]) -> Option<Vec<u8>> {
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
fn dpapi_unprotect(blob: &[u8]) -> Option<Vec<u8>> {
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };
    let input = blob_in(blob);
    let entropy = blob_in(ENTROPY);
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    // SAFETY: as in `dpapi_protect`.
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

#[cfg(not(windows))]
fn dpapi_protect(_plain: &[u8]) -> Option<Vec<u8>> {
    None
}

#[cfg(not(windows))]
fn dpapi_unprotect(_blob: &[u8]) -> Option<Vec<u8>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_encrypted_and_read_back() {
        let stored = protect("sk-secret-123");
        #[cfg(windows)]
        {
            assert!(stored.starts_with(PREFIX), "{stored}");
            assert!(!stored.contains("sk-secret"));
            // Same plain text, different blob each time (DPAPI salts it).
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
        let stored = protect("abc");
        if stored.starts_with(PREFIX) {
            // Flip the last byte: the blob no longer verifies.
            let mut damaged = stored.clone();
            let last = damaged.pop().unwrap();
            damaged.push(if last == '0' { '1' } else { '0' });
            assert_eq!(unprotect(&damaged), "");
        }
    }
}
