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
//!
//! On Linux the same, with the key in the desktop's keyring (`keyring:` prefix): GNOME
//! Keyring, KWallet or another that answers as `org.freedesktop.secrets` on the session bus.

/// Prefix of a value encrypted on this system: the prefix + hex of the blob.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
const PREFIX: &str = DPAPI;
#[cfg(target_os = "macos")]
const PREFIX: &str = KEYCHAIN;
#[cfg(target_os = "linux")]
const PREFIX: &str = KEYRING;

const DPAPI: &str = "dpapi:";
const KEYCHAIN: &str = "keychain:";
const KEYRING: &str = "keyring:";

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

/// Whether a secret can be saved here at all. On Linux the keyring may ask for its password,
/// so this is for when one is about to be saved anyway.
pub fn can_save() -> bool {
    !cfg!(target_os = "linux") || !protect("probe").is_empty()
}

/// The stored form of `plain`. Empty stays empty; on a system without any way to encrypt
/// (neither Windows, macOS nor Linux) the value is kept as is.
pub fn protect(plain: &str) -> String {
    if plain.is_empty() {
        return String::new();
    }
    match os_protect(plain.as_bytes()) {
        Some(blob) => format!("{PREFIX}{}", hex(&blob)),
        None if cfg!(any(target_os = "macos", target_os = "linux")) => String::new(),
        None => plain.to_string(),
    }
}

/// The plain value of a stored one ("" when it cannot be decrypted).
pub fn unprotect(stored: &str) -> String {
    let Some(rest) = stored.strip_prefix(PREFIX) else {
        // Another system's blob is not a key.
        let foreign = [DPAPI, KEYCHAIN, KEYRING]
            .iter()
            .any(|p| stored.starts_with(p));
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

/// The settings' encryption key in the login Keychain.
#[cfg(target_os = "macos")]
mod keychain {
    use super::sealed::KEY_LEN;
    use security_framework::passwords::{get_generic_password, set_generic_password};

    /// `errSecItemNotFound`: there is no such item yet.
    const NOT_FOUND: i32 = -25300;

    /// The key under `service` in the login Keychain, made on first use. Only a missing item
    /// is made: after a refusal the one there must stay, or every saved value is lost.
    pub(super) fn key(service: &str) -> Option<[u8; KEY_LEN]> {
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
}

/// The settings' encryption key in the desktop's keyring, over the Secret Service API:
/// https://specifications.freedesktop.org/secret-service/latest/
#[cfg(target_os = "linux")]
mod keyring {
    use super::sealed::KEY_LEN;
    use std::collections::HashMap;
    use std::time::Duration;
    use zbus::blocking::{Connection, Proxy, connection};
    use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

    /// Session, parameters, value and content type of a secret on the bus.
    type Secret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

    const BUS: &str = "org.freedesktop.secrets";
    const ROOT: &str = "/org/freedesktop/secrets";
    /// How long a call may take that asks the user nothing.
    const CALL: Duration = Duration::from_secs(10);
    /// How long the keyring's password window may stay open.
    const ANSWER: Duration = Duration::from_secs(180);

    /// The key under `service` in the keyring, made on first use. Only a missing item is
    /// made: after a refusal the one there must stay, or every saved value is lost.
    pub(super) fn key(service: &str) -> Option<[u8; KEY_LEN]> {
        // On a thread of its own: a password window nobody answers must not hold the app.
        let (tx, rx) = std::sync::mpsc::channel();
        let service = service.to_string();
        crate::aside::spawn("keyring", move || {
            let _ = tx.send(Keyring::open().and_then(|k| k.key(&service)));
        });
        match rx.recv_timeout(ANSWER) {
            Ok(Ok(key)) => Some(key),
            Ok(Err(e)) => {
                eprintln!("Keyring: {e}");
                None
            }
            Err(_) => {
                eprintln!("Keyring: no answer");
                None
            }
        }
    }

    fn other(text: &str) -> zbus::Error {
        zbus::Error::Failure(text.to_string())
    }

    struct Keyring {
        bus: Connection,
        session: OwnedObjectPath,
    }

    impl Keyring {
        fn open() -> zbus::Result<Self> {
            let bus = connection::Builder::session()?
                .method_timeout(CALL)
                .build()?;
            // "plain": the bus is this user's own, and whoever can listen on it can ask the
            // keyring itself.
            let (_, session): (OwnedValue, OwnedObjectPath) =
                Self::proxy(&bus, ROOT, "Service")?
                    .call("OpenSession", &("plain", Value::from("")))?;
            Ok(Self { bus, session })
        }

        fn proxy<'a>(bus: &Connection, path: &'a str, what: &str) -> zbus::Result<Proxy<'a>> {
            Proxy::new(bus, BUS, path, format!("org.freedesktop.Secret.{what}"))
        }

        fn service(&self) -> zbus::Result<Proxy<'static>> {
            Self::proxy(&self.bus, ROOT, "Service")
        }

        fn key(&self, service: &str) -> zbus::Result<[u8; KEY_LEN]> {
            let names = HashMap::from([("application", service), ("item", "settings-key")]);
            let (open, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) =
                self.service()?.call("SearchItems", &(&names,))?;
            let item = match (open.into_iter().next(), locked.into_iter().next()) {
                (Some(item), _) => Some(item),
                (None, Some(item)) => {
                    self.unlock(&item)?;
                    Some(item)
                }
                (None, None) => None,
            };
            if let Some(item) = item {
                let secret: Secret =
                    Self::proxy(&self.bus, &item, "Item")?.call("GetSecret", &(&self.session,))?;
                return std::str::from_utf8(&secret.2)
                    .ok()
                    .and_then(super::unhex)
                    .and_then(|bytes| bytes.try_into().ok())
                    .ok_or_else(|| other("the saved item is not a key"));
            }
            let mut key = [0u8; KEY_LEN];
            aws_lc_rs::rand::fill(&mut key).map_err(|_| other("no random numbers"))?;
            let collection = self.collection()?;
            let about = HashMap::from([
                (
                    "org.freedesktop.Secret.Item.Label",
                    Value::from(format!("{service} settings key")),
                ),
                ("org.freedesktop.Secret.Item.Attributes", Value::from(names)),
            ]);
            let secret: Secret = (
                self.session.clone(),
                Vec::new(),
                super::hex(&key).into_bytes(),
                "text/plain".to_string(),
            );
            let (item, prompt): (OwnedObjectPath, OwnedObjectPath) =
                Self::proxy(&self.bus, &collection, "Collection")?
                    .call("CreateItem", &(about, secret, true))?;
            if item.as_str() == "/" {
                self.ask(&prompt)?;
            }
            Ok(key)
        }

        /// The keyring new items go to, unlocked. A user who never had one is asked to make
        /// it.
        fn collection(&self) -> zbus::Result<OwnedObjectPath> {
            let service = self.service()?;
            let path: OwnedObjectPath = service.call("ReadAlias", &("default",))?;
            if path.as_str() != "/" {
                self.unlock(&path)?;
                return Ok(path);
            }
            let about = HashMap::from([(
                "org.freedesktop.Secret.Collection.Label",
                Value::from("Login"),
            )]);
            let (made, prompt): (OwnedObjectPath, OwnedObjectPath) =
                service.call("CreateCollection", &(about, "default"))?;
            if made.as_str() != "/" {
                return Ok(made);
            }
            OwnedObjectPath::try_from(self.ask(&prompt)?).map_err(Into::into)
        }

        fn unlock(&self, object: &OwnedObjectPath) -> zbus::Result<()> {
            let (open, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = self
                .service()?
                .call("Unlock", &(vec![ObjectPath::from(object)],))?;
            if !open.contains(object) {
                self.ask(&prompt)?;
            }
            Ok(())
        }

        /// Shows the keyring's own window (its password, a new keyring) and waits for it.
        fn ask(&self, prompt: &OwnedObjectPath) -> zbus::Result<OwnedValue> {
            if prompt.as_str() == "/" {
                return Err(other("refused"));
            }
            let proxy = Self::proxy(&self.bus, prompt, "Prompt")?;
            // Before the window opens, so that its answer is not missed.
            let mut answers = proxy.receive_signal("Completed")?;
            let () = proxy.call("Prompt", &("",))?;
            let answer = answers.next().ok_or_else(|| other("no answer"))?;
            let (dismissed, result): (bool, OwnedValue) = answer.body().deserialize()?;
            if dismissed {
                return Err(other("the password window was closed"));
            }
            Ok(result)
        }
    }
}

/// AES-256-GCM under the key the Keychain or the keyring holds.
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod sealed {
    use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};

    pub(super) const KEY_LEN: usize = 32;

    /// Asked once per run: every save encrypts, and a refusal must not ask again each time.
    fn key() -> Option<LessSafeKey> {
        // Tests never touch the user's Keychain or keyring.
        #[cfg(test)]
        let bytes = Some([7u8; KEY_LEN]);
        #[cfg(not(test))]
        let bytes = {
            static KEY: std::sync::OnceLock<Option<[u8; KEY_LEN]>> = std::sync::OnceLock::new();
            #[cfg(target_os = "macos")]
            use super::keychain::key;
            #[cfg(target_os = "linux")]
            use super::keyring::key;
            *KEY.get_or_init(|| key("Symphony Canvas"))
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

#[cfg(any(target_os = "macos", target_os = "linux"))]
use sealed::{open as os_unprotect, seal as os_protect};

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn os_protect(_plain: &[u8]) -> Option<Vec<u8>> {
    None
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn os_unprotect(_blob: &[u8]) -> Option<Vec<u8>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_encrypted_and_read_back() {
        let stored = protect("sk-secret-123");
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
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
        assert_eq!(unprotect("keyring:zz"), "");
        assert_eq!(unprotect(&format!("keyring:{}", "00".repeat(40))), "");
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
        let made = keychain::key(&service).expect("made");
        assert_ne!(made, [0; 32]);
        let again = keychain::key(&service).expect("read back");
        assert_eq!(made, again, "kept, not made anew");
        security_framework::passwords::delete_generic_password(&service, "settings-key").unwrap();
    }

    /// The real keyring of the session (an item of the test's own stays in it: run it in a
    /// session made for it, as the CI does).
    /// cargo test -- --ignored live_keyring
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore]
    fn live_keyring() {
        let service = format!("Symphony Canvas test {}", std::process::id());
        let made = keyring::key(&service).expect("made");
        assert_ne!(made, [0; 32]);
        let again = keyring::key(&service).expect("read back");
        assert_eq!(made, again, "kept, not made anew");
        assert_ne!(keyring::key(&format!("{service} 2")), Some(made));
    }

    /// A header field of a kind D-Bus may get later is ignored: such a message, from any
    /// program of the session, ended the connection to the keyring and the screen reader
    /// (RUSTSEC-2026-0724). Code 0 is no field at all.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_unknown_header_field_does_not_end_the_bus() {
        use zbus::zvariant::{NATIVE_ENDIAN, serialized};
        let sent = zbus::Message::signal("/a", "b.c", "D")
            .unwrap()
            .build(&())
            .unwrap();
        let with_field = |code: u8| {
            // The fields: their length at byte 12, each at a multiple of 8 from byte 16.
            let mut bytes = sent.data().bytes().to_vec();
            assert_eq!(bytes.len() % 8, 0);
            bytes.extend([code, 1, b'u', 0]);
            bytes.extend(7u32.to_ne_bytes());
            let len = bytes.len() as u32 - 16;
            bytes[12..16].copy_from_slice(&len.to_ne_bytes());
            let context = serialized::Context::new_dbus(NATIVE_ENDIAN, 0);
            // SAFETY: only its header is read, which this checks.
            unsafe { zbus::Message::from_bytes(serialized::Data::new(bytes, context)) }
        };
        for code in [10, 42, 255] {
            let got = with_field(code).unwrap_or_else(|e| panic!("{code}: {e}"));
            let header = got.header();
            assert_eq!(header.member().map(|m| m.as_str()), Some("D"), "{code}");
            assert_eq!(header.path().map(|p| p.as_str()), Some("/a"), "{code}");
        }
        assert!(with_field(0).is_err());
    }
}
