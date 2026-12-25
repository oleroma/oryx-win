//! "Update engine": what the engine download says and whether to take it. modules' CI signs each
//! engine and publishes it with a text of two lines, a manifest and its signature (the format is in
//! modules, `engine/PHONE-UPDATES.md`, the same for the phone). The Windows side
//! (`sys::engine_update`) downloads it and puts it where `sys::engine_file` swaps it in.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};
use p256::pkcs8::DecodePublicKey;
use serde::Deserialize;
use sha2::{Digest, Sha256};

/// The public half of the key CI signs engines with: modules' `engine/android/phone-engine.pub`.
pub const KEY: &str = include_str!("engine.pub");
/// The manifest's layout Oryx reads.
const FORMAT: u32 = 1;
/// The machine Oryx's engine file is for.
const ABI: &str = "x86_64-windows";
/// Far above any engine's size: a manifest that says more is wrong.
const MOST_BYTES: u64 = 256 << 20;

/// What a published engine says it is. Fields Oryx doesn't know are ignored.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Manifest {
    /// Goes up with every published build, whatever it was built from.
    pub build: u64,
    /// Its engine release, such as 0.57.0.
    pub version: String,
    pub kind: Kind,
    /// The `engine::pack::API` it speaks.
    api: u32,
    abi: String,
    /// Its library: the name on the release, the bytes and their hash (lowercase hex).
    pub file: String,
    pub size: u64,
    sha256: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Release,
    /// Built from a branch, to be tried.
    Test,
}

/// Read before the rest: another format's other fields may be anything.
#[derive(Deserialize)]
struct Format {
    format: u32,
}

/// The engine Oryx runs now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Running<'a> {
    /// The one it was built with, of this release.
    BuiltIn(&'a str),
    /// An engine it downloaded, by its build.
    Downloaded(u64),
    /// A file put next to Oryx by hand.
    ByHand,
}

impl Manifest {
    /// The manifest in `text` (the published file), once `key` (PEM) has signed it and Oryx can run
    /// what it names. Err says why not, for the Settings page.
    pub fn read(text: &str, key: &str) -> Result<Manifest, String> {
        let line = signed_line(text, key).ok_or("its signature isn't right, so it was left alone")?;
        let unreadable = |e: serde_json::Error| format!("its description can't be read: {e}");
        let Format { format } = serde_json::from_str(line).map_err(unreadable)?;
        if format != FORMAT {
            return Err("it needs a newer Oryx".into());
        }
        let manifest: Manifest = serde_json::from_str(line).map_err(unreadable)?;
        match &manifest {
            m if m.abi != ABI => Err("it isn't an engine for Windows".into()),
            m if m.api > engine::pack::API => Err(format!("engine {} needs a newer Oryx", m.version)),
            m if m.api < engine::pack::API => Err(format!("engine {} is too old for this Oryx", m.version)),
            m if m.size > MOST_BYTES => Err("its size can't be right".into()),
            _ => Ok(manifest),
        }
    }

    /// Whether to take it in place of the engine that runs. An engine put there by hand is always
    /// replaced: the button is asked for the published one.
    pub fn replaces(&self, running: Running) -> bool {
        match running {
            Running::BuiltIn(version) if self.kind == Kind::Test => release(&self.version) >= release(version),
            Running::BuiltIn(version) => release(&self.version) > release(version),
            Running::Downloaded(build) => self.build > build,
            Running::ByHand => true,
        }
    }

    /// Whether `library` is the engine it names.
    pub fn names(&self, library: &[u8]) -> bool {
        library.len() as u64 == self.size && hash(library) == self.sha256
    }
}

/// Line 1 of `text` without its line end, when line 2 is its signature by `key`.
fn signed_line<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let (line, signature) = text.split_once('\n')?;
    let key = VerifyingKey::from_public_key_pem(key).ok()?;
    let signature = Signature::from_der(&STANDARD.decode(signature.trim_end()).ok()?).ok()?;
    key.verify(line.as_bytes(), &signature).ok().map(|()| line)
}

/// SHA-256 as the manifest writes it.
fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// An engine release's numbers, to compare: 0.9.0 comes before 0.10.0.
fn release(version: &str) -> Vec<u32> {
    version.split('.').map(|part| part.parse().unwrap_or(0)).collect()
}

/// How often Oryx ended soon after it took the engine file of time `stamp`, as `kept` (the file
/// [`tries_text`] writes) says: 0 for another file's.
pub fn tries(kept: &str, stamp: u128) -> u32 {
    match kept.trim().split_once(' ') {
        Some((of, n)) if of.parse() == Ok(stamp) => n.parse().unwrap_or(0),
        _ => 0,
    }
}

pub fn tries_text(stamp: u128, n: u32) -> String {
    format!("{stamp} {n}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::SigningKey;
    use p256::ecdsa::signature::Signer;
    use p256::pkcs8::{EncodePublicKey, LineEnding};

    const LIBRARY: &[u8] = b"an engine";

    fn line(edit: impl Fn(&mut serde_json::Value)) -> String {
        let mut json = serde_json::json!({
            "format": 1, "build": 7, "version": "0.57.0", "kind": "release", "ref": "engine-v0.57.0",
            "api": engine::pack::API, "abi": "x86_64-windows", "file": "engine-7.dll",
            "size": LIBRARY.len(), "sha256": hash(LIBRARY), "a later field": true,
        });
        edit(&mut json);
        json.to_string()
    }

    /// `line` as CI publishes it, and the public key it was signed for.
    fn signed(line: &str) -> (String, String) {
        let secret = SigningKey::from_slice(&[7; 32]).unwrap();
        let signature: Signature = secret.sign(line.as_bytes());
        let key = secret.verifying_key().to_public_key_pem(LineEnding::LF).unwrap();
        (format!("{line}\n{}\n", STANDARD.encode(signature.to_der())), key)
    }

    fn read(edit: impl Fn(&mut serde_json::Value)) -> Result<Manifest, String> {
        let (text, key) = signed(&line(edit));
        Manifest::read(&text, &key)
    }

    #[test]
    fn a_signed_engine_for_this_oryx_is_read() {
        let m = read(|_| ()).unwrap();
        assert_eq!(
            (m.build, m.version.as_str(), m.kind, m.file.as_str()),
            (7, "0.57.0", Kind::Release, "engine-7.dll")
        );
        assert!(m.names(LIBRARY));
        assert!(!m.names(b"an enginE"), "as long, but another");
        assert!(!m.names(b"an"));
    }

    #[test]
    fn a_changed_or_wrongly_signed_text_is_refused() {
        let (text, key) = signed(&line(|_| ()));
        assert!(Manifest::read(&text.replace("0.57.0", "0.58.0"), &key).is_err(), "changed");
        assert!(Manifest::read(&text, KEY).is_err(), "signed by another key");
        assert!(Manifest::read(text.lines().next().unwrap(), &key).is_err(), "not signed");
        assert!(Manifest::read("", &key).is_err());
    }

    #[test]
    fn an_engine_this_oryx_cant_run_is_refused() {
        let why = |edit: &dyn Fn(&mut serde_json::Value)| read(edit).unwrap_err();
        assert_eq!(why(&|j| *j = serde_json::json!({"format": 2})), "it needs a newer Oryx");
        assert_eq!(why(&|j| j["api"] = (engine::pack::API + 1).into()), "engine 0.57.0 needs a newer Oryx");
        assert_eq!(why(&|j| j["api"] = (engine::pack::API - 1).into()), "engine 0.57.0 is too old for this Oryx");
        assert_eq!(why(&|j| j["abi"] = "arm64-v8a".into()), "it isn't an engine for Windows");
        assert!(read(|j| j["size"] = u64::MAX.into()).is_err());
    }

    #[test]
    fn cis_own_signature_holds_and_the_phones_engine_is_refused() {
        // Published by modules' CI on 2026-12-25 for the phone, signed with the real key.
        let phone = include_str!("phone.txt");
        assert!(signed_line(phone, KEY).is_some());
        assert_eq!(Manifest::read(phone, KEY).unwrap_err(), "it isn't an engine for Windows");
    }

    #[test]
    fn tries_count_for_one_engine_file_only() {
        assert_eq!(tries(&tries_text(1766649600123, 2), 1766649600123), 2);
        assert_eq!(tries(&tries_text(1766649600123, 2), 1766649600124), 0, "a new file starts over");
        assert_eq!(tries("", 1), 0);
        assert_eq!(tries("1 x", 1), 0);
    }

    #[test]
    fn only_a_newer_engine_replaces_the_one_that_runs() {
        let released = read(|_| ()).unwrap();
        let test = read(|j| j["kind"] = "test".into()).unwrap();
        assert!(released.replaces(Running::BuiltIn("0.56.0")));
        assert!(released.replaces(Running::BuiltIn("0.9.0")), "0.57 is newer than 0.9");
        assert!(!released.replaces(Running::BuiltIn("0.57.0")), "the same release");
        assert!(!released.replaces(Running::BuiltIn("0.58.0")));
        assert!(test.replaces(Running::BuiltIn("0.57.0")), "a branch's engine has its release's number");
        assert!(released.replaces(Running::Downloaded(6)));
        assert!(!released.replaces(Running::Downloaded(7)));
        assert!(released.replaces(Running::ByHand));
    }
}
