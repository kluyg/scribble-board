//! What goes to the relay and comes back: encrypted records. See `protocol/README.md`.

use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use ring::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::digest::{SHA256, digest};
use ring::hkdf::{HKDF_SHA256, Salt};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};

/// What all phones and the board share.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key(String);

/// So that it can't end up in the log.
impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Key")
    }
}

impl Key {
    pub fn new() -> Self {
        let mut bytes = [0; 32];
        SystemRandom::new().fill(&mut bytes).expect("the system has random numbers");
        Self(URL_SAFE_NO_PAD.encode(bytes))
    }

    fn derive(&self, info: &str) -> [u8; 32] {
        let key = URL_SAFE_NO_PAD.decode(&self.0).unwrap_or_default();
        let mut out = [0; 32];
        Salt::new(HKDF_SHA256, &[])
            .extract(&key)
            .expand(&[info.as_bytes()], HKDF_SHA256)
            .and_then(|okm| okm.fill(&mut out))
            .expect("32 bytes is a length that HKDF has");
        out
    }

    /// Tells the relay which board is meant.
    pub fn token(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.derive("scribble-board token v1"))
    }

    fn cipher(&self) -> LessSafeKey {
        let key = self.derive("scribble-board notes v1");
        LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &key).expect("the key has 32 bytes"))
    }

    pub fn seal(&self, id: &str, data: &[u8]) -> String {
        let mut nonce = [0; NONCE_LEN];
        SystemRandom::new().fill(&mut nonce).expect("the system has random numbers");
        let mut sealed = data.to_vec();
        self.cipher()
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(id.as_bytes()),
                &mut sealed,
            )
            .expect("notes are far from the limit");
        STANDARD.encode([&nonce[..], &sealed].concat())
    }

    /// `None` if this wasn't made with the same key for the same record.
    pub fn open(&self, id: &str, data: &str) -> Option<Vec<u8>> {
        let mut bytes = STANDARD.decode(data).ok()?;
        let (nonce, sealed) = bytes.split_at_mut_checked(NONCE_LEN)?;
        let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
        let opened = self.cipher().open_in_place(nonce, Aad::from(id.as_bytes()), sealed).ok()?;
        Some(opened.to_vec())
    }

    /// For the QR code.
    pub fn link(&self, relay: &str) -> String {
        let relay: String = relay
            .bytes()
            .map(|byte| match byte {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                    char::from(byte).to_string()
                }
                _ => format!("%{byte:02X}"),
            })
            .collect();
        format!("scribbleboard://join?relay={relay}&key={}", self.0)
    }
}

impl Default for Key {
    fn default() -> Self {
        Self::new()
    }
}

/// Changes whenever the picture does.
pub fn fingerprint(picture: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(&digest(&SHA256, picture).as_ref()[..12])
}

pub fn to_base64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

pub fn from_base64(text: &str) -> Option<Vec<u8>> {
    STANDARD.decode(text).ok()
}

#[derive(Serialize)]
pub struct Change {
    pub id: String,
    pub base: u64,
    pub data: Option<String>,
}

#[derive(Serialize)]
pub struct Request<'a> {
    pub since: u64,
    pub changes: &'a [Change],
    pub create: bool,
}

#[derive(Deserialize)]
pub struct Record {
    pub id: String,
    pub rev: u64,
    pub data: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Answer {
    pub rev: u64,
    pub accepted: BTreeMap<String, u64>,
    pub records: Vec<Record>,
    pub more: bool,
    pub reset: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypts_as_agreed() {
        let vectors: serde_json::Value =
            serde_json::from_str(include_str!("../../../protocol/vectors.json")).unwrap();
        let (pairing, sealed) = (&vectors["pairing"], &vectors["sealed"]);
        let text = |value: &serde_json::Value| value.as_str().unwrap().to_owned();
        let key = Key(text(&pairing["key"]));
        assert_eq!(key.token(), text(&pairing["token"]));
        assert_eq!(key.link(&text(&pairing["relay"])), text(&pairing["link"]));
        let (id, data) = (text(&sealed["id"]), text(&sealed["data"]));
        let opened: serde_json::Value = serde_json::from_slice(&key.open(&id, &data).unwrap()).unwrap();
        assert_eq!(opened, sealed["opened"]);
        assert!(key.open("1", &data).is_none(), "it belongs to another record");
        assert!(Key::new().open(&id, &data).is_none());
        assert!(key.open(&id, "").is_none() && key.open(&id, "?").is_none());

        let new = Key::new();
        assert_ne!(new, Key::new());
        assert_eq!(new.open("a", &new.seal("a", b"milk")).unwrap(), b"milk");
        assert_ne!(new.seal("a", b"milk"), new.seal("a", b"milk"));
        assert_eq!(format!("{new:?}"), "Key");
    }
}
