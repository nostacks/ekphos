//! Self-contained note encryption for Ekphos.
//!
//! Encrypted notes stay in-place as UTF-8 ASCII-armored files so filenames,
//! wikilinks, git diffs, and sync tools keep working seamlessly:
//!
//! ```text
//! -----BEGIN EKPHOS ENCRYPTED NOTE-----
//! version: 1
//! kdf: argon2id,m=65536,t=3,p=1
//! salt: <base64>
//! nonce: <base64>
//!
//! <base64 XChaCha20-Poly1305 ciphertext + tag>
//! -----END EKPHOS ENCRYPTED NOTE-----
//! ```
//!
//! The header lines (`version` through `nonce`) are authenticated as AEAD
//! associated data so tampering with KDF parameters, version, salt, or nonce
//! causes decryption to fail cleanly.

use argon2::{Algorithm, Argon2, Params, Version};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use zeroize::{Zeroize, Zeroizing};

pub const BEGIN_MARKER: &str = "-----BEGIN EKPHOS ENCRYPTED NOTE-----";
pub const END_MARKER: &str = "-----END EKPHOS ENCRYPTED NOTE-----";
pub const FORMAT_VERSION: u32 = 1;
pub const PROBE_PREFIX_LEN: usize = BEGIN_MARKER.len() + 2;

const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const KEY_LEN: usize = 32;
const ARMOR_LINE_WIDTH: usize = 76;

const MIN_M_COST_KIB: u32 = 1024;
const MAX_M_COST_KIB: u32 = 1_048_576;
const MIN_T_COST: u32 = 1;
const MAX_T_COST: u32 = 32;
const MIN_P_COST: u32 = 1;
const MAX_P_COST: u32 = 16;

/// Redacted, automatically zeroized passphrase container.
#[derive(Clone, PartialEq, Eq)]
pub struct Passphrase(Zeroizing<String>);

impl Passphrase {
    pub fn new(value: impl Into<String>) -> Self {
        Self(Zeroizing::new(value.into()))
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for Passphrase {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Passphrase([REDACTED])")
    }
}

/// Argon2id parameters stored in the envelope header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KdfParams {
    pub m_cost: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl KdfParams {
    /// OWASP-aligned Argon2id defaults (64 MiB, 3 iterations, 1 lane).
    pub const DEFAULT: Self = Self { m_cost: 65_536, t_cost: 3, p_cost: 1 };

    /// Lightweight parameters for unit and integration tests.
    #[cfg(test)]
    pub const TEST_FAST: Self = Self { m_cost: 1024, t_cost: 1, p_cost: 1 };

    fn validate(self) -> Result<(), CryptoError> {
        if !(MIN_M_COST_KIB..=MAX_M_COST_KIB).contains(&self.m_cost) || !(MIN_T_COST..=MAX_T_COST).contains(&self.t_cost) || !(MIN_P_COST..=MAX_P_COST).contains(&self.p_cost) {
            return Err(CryptoError::InvalidFormat("KDF parameters out of safe bounds"));
        }
        Ok(())
    }

    fn format_header(self) -> String {
        format!("argon2id,m={},t={},p={}", self.m_cost, self.t_cost, self.p_cost)
    }

    fn parse_header(value: &str) -> Result<Self, CryptoError> {
        let mut parts = value.split(',');
        if parts.next() != Some("argon2id") {
            return Err(CryptoError::InvalidFormat("unsupported KDF algorithm"));
        }
        let mut m_cost = None;
        let mut t_cost = None;
        let mut p_cost = None;
        for part in parts {
            let Some((key, raw)) = part.split_once('=') else {
                return Err(CryptoError::InvalidFormat("malformed KDF parameter"));
            };
            let parsed = raw.parse::<u32>().map_err(|_| CryptoError::InvalidFormat("invalid KDF number"))?;
            match key {
                "m" => m_cost = Some(parsed),
                "t" => t_cost = Some(parsed),
                "p" => p_cost = Some(parsed),
                _ => return Err(CryptoError::InvalidFormat("unknown KDF parameter")),
            }
        }
        let params = Self { m_cost: m_cost.ok_or(CryptoError::InvalidFormat("missing KDF m parameter"))?, t_cost: t_cost.ok_or(CryptoError::InvalidFormat("missing KDF t parameter"))?, p_cost: p_cost.ok_or(CryptoError::InvalidFormat("missing KDF p parameter"))? };
        params.validate()?;
        Ok(params)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CryptoError {
    EmptyPassphrase,
    NotEncrypted,
    UnsupportedVersion(u32),
    InvalidFormat(&'static str),
    WrongPassword,
    InvalidUtf8,
    KeyDerivation(String),
    Random(String),
}

impl fmt::Display for CryptoError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyPassphrase => formatter.write_str("passphrase cannot be empty"),
            Self::NotEncrypted => formatter.write_str("file is not an encrypted Ekphos note"),
            Self::UnsupportedVersion(version) => write!(formatter, "unsupported encryption format version {version}"),
            Self::InvalidFormat(reason) => write!(formatter, "invalid encrypted note format: {reason}"),
            Self::WrongPassword => formatter.write_str("incorrect password or corrupted encrypted note"),
            Self::InvalidUtf8 => formatter.write_str("decrypted note is not valid UTF-8"),
            Self::KeyDerivation(reason) => write!(formatter, "key derivation failed: {reason}"),
            Self::Random(reason) => write!(formatter, "random generator failed: {reason}"),
        }
    }
}

impl std::error::Error for CryptoError {}

/// Fast O(1) prefix check suitable for vault scanning without loading file bodies.
pub fn is_encrypted_prefix(prefix: &[u8]) -> bool {
    let marker = BEGIN_MARKER.as_bytes();
    if !prefix.starts_with(marker) {
        return false;
    }
    let rest = &prefix[marker.len()..];
    rest.starts_with(b"\n") || rest.starts_with(b"\r\n")
}

/// Returns true when `content` begins with an Ekphos encrypted note envelope.
pub fn is_encrypted_content(content: &str) -> bool {
    is_encrypted_prefix(content.as_bytes())
}

/// Probe only the first few bytes of a file to check whether it is encrypted.
pub fn is_encrypted_file(path: &Path) -> io::Result<bool> {
    let mut file = File::open(path)?;
    let mut prefix = [0u8; PROBE_PREFIX_LEN];
    let mut len = 0usize;
    while len < prefix.len() {
        let read = file.read(&mut prefix[len..])?;
        if read == 0 {
            break;
        }
        len += read;
    }
    Ok(is_encrypted_prefix(&prefix[..len]))
}

/// Encrypt UTF-8 note text into a self-contained ASCII-armored envelope.
pub fn encrypt_note(plaintext: &str, passphrase: &Passphrase) -> Result<String, CryptoError> {
    #[cfg(test)]
    let params = KdfParams::TEST_FAST;
    #[cfg(not(test))]
    let params = KdfParams::DEFAULT;
    encrypt_note_with_params(plaintext, passphrase, params)
}

/// Encrypt UTF-8 note text with explicit Argon2id parameters.
pub fn encrypt_note_with_params(plaintext: &str, passphrase: &Passphrase, params: KdfParams) -> Result<String, CryptoError> {
    if passphrase.is_empty() {
        return Err(CryptoError::EmptyPassphrase);
    }
    params.validate()?;

    let mut salt = [0u8; SALT_LEN];
    let mut nonce = [0u8; NONCE_LEN];
    getrandom::getrandom(&mut salt).map_err(|error| CryptoError::Random(error.to_string()))?;
    getrandom::getrandom(&mut nonce).map_err(|error| CryptoError::Random(error.to_string()))?;

    let salt_b64 = BASE64.encode(salt);
    let nonce_b64 = BASE64.encode(nonce);
    let aad = canonical_header(FORMAT_VERSION, params, &salt_b64, &nonce_b64);

    let mut key = derive_key(passphrase, &salt, params)?;
    let cipher = XChaCha20Poly1305::new((&*key).into());
    let ciphertext = cipher.encrypt(XNonce::from_slice(&nonce), Payload { msg: plaintext.as_bytes(), aad: aad.as_bytes() }).map_err(|_| CryptoError::InvalidFormat("encryption failed"))?;
    key.zeroize();

    let encoded_body = wrap_base64(&BASE64.encode(&ciphertext), ARMOR_LINE_WIDTH);
    Ok(format!("{BEGIN_MARKER}\n{aad}\n\n{encoded_body}\n{END_MARKER}\n"))
}

/// Decrypt an ASCII-armored encrypted note envelope back to UTF-8 text.
pub fn decrypt_note(envelope: &str, passphrase: &Passphrase) -> Result<String, CryptoError> {
    if passphrase.is_empty() {
        return Err(CryptoError::WrongPassword);
    }
    let parsed = parse_envelope(envelope)?;
    let mut key = derive_key(passphrase, &parsed.salt, parsed.params)?;
    let cipher = XChaCha20Poly1305::new((&*key).into());
    let decrypted = cipher.decrypt(XNonce::from_slice(&parsed.nonce), Payload { msg: &parsed.ciphertext, aad: parsed.aad.as_bytes() }).map_err(|_| CryptoError::WrongPassword);
    key.zeroize();
    let mut plaintext_bytes = decrypted?;
    let result = String::from_utf8(plaintext_bytes.clone()).map_err(|_| CryptoError::InvalidUtf8);
    plaintext_bytes.zeroize();
    result
}

struct ParsedEnvelope {
    params: KdfParams,
    salt: [u8; SALT_LEN],
    nonce: [u8; NONCE_LEN],
    aad: String,
    ciphertext: Vec<u8>,
}

fn canonical_header(version: u32, params: KdfParams, salt_b64: &str, nonce_b64: &str) -> String {
    format!("version: {version}\nkdf: {}\nsalt: {salt_b64}\nnonce: {nonce_b64}", params.format_header())
}

fn derive_key(passphrase: &Passphrase, salt: &[u8; SALT_LEN], params: KdfParams) -> Result<Zeroizing<[u8; KEY_LEN]>, CryptoError> {
    let argon_params = Params::new(params.m_cost, params.t_cost, params.p_cost, Some(KEY_LEN)).map_err(|error| CryptoError::KeyDerivation(error.to_string()))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, argon_params);
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    argon2.hash_password_into(passphrase.as_bytes(), salt, &mut *key).map_err(|error| CryptoError::KeyDerivation(error.to_string()))?;
    Ok(key)
}

fn parse_envelope(envelope: &str) -> Result<ParsedEnvelope, CryptoError> {
    let mut lines = envelope.lines();
    let Some(first) = lines.next() else {
        return Err(CryptoError::NotEncrypted);
    };
    if first != BEGIN_MARKER {
        return Err(CryptoError::NotEncrypted);
    }

    let mut version: Option<u32> = None;
    let mut params: Option<KdfParams> = None;
    let mut salt_b64: Option<&str> = None;
    let mut nonce_b64: Option<&str> = None;
    let mut found_blank_separator = false;

    for line in &mut lines {
        if line.is_empty() {
            found_blank_separator = true;
            break;
        }
        let Some((key, value)) = line.split_once(':') else {
            return Err(CryptoError::InvalidFormat("malformed header line"));
        };
        let value = value.trim();
        match key.trim() {
            "version" => {
                let parsed = value.parse::<u32>().map_err(|_| CryptoError::InvalidFormat("invalid version"))?;
                if parsed != FORMAT_VERSION {
                    return Err(CryptoError::UnsupportedVersion(parsed));
                }
                version = Some(parsed);
            }
            "kdf" => params = Some(KdfParams::parse_header(value)?),
            "salt" => salt_b64 = Some(value),
            "nonce" => nonce_b64 = Some(value),
            _ => return Err(CryptoError::InvalidFormat("unknown header field")),
        }
    }

    if !found_blank_separator {
        return Err(CryptoError::InvalidFormat("missing header separator"));
    }

    let version = version.ok_or(CryptoError::InvalidFormat("missing version header"))?;
    let params = params.ok_or(CryptoError::InvalidFormat("missing kdf header"))?;
    let salt_b64 = salt_b64.ok_or(CryptoError::InvalidFormat("missing salt header"))?;
    let nonce_b64 = nonce_b64.ok_or(CryptoError::InvalidFormat("missing nonce header"))?;

    let salt_vec = BASE64.decode(salt_b64).map_err(|_| CryptoError::InvalidFormat("invalid base64 salt"))?;
    let salt: [u8; SALT_LEN] = salt_vec.try_into().map_err(|_| CryptoError::InvalidFormat("invalid salt length"))?;
    let nonce_vec = BASE64.decode(nonce_b64).map_err(|_| CryptoError::InvalidFormat("invalid base64 nonce"))?;
    let nonce: [u8; NONCE_LEN] = nonce_vec.try_into().map_err(|_| CryptoError::InvalidFormat("invalid nonce length"))?;

    let mut body_b64 = String::new();
    let mut found_end = false;
    for line in lines {
        if line == END_MARKER {
            found_end = true;
            break;
        }
        body_b64.push_str(line.trim());
    }
    if !found_end {
        return Err(CryptoError::InvalidFormat("missing end marker"));
    }
    if body_b64.is_empty() {
        return Err(CryptoError::InvalidFormat("empty ciphertext"));
    }

    let ciphertext = BASE64.decode(&body_b64).map_err(|_| CryptoError::InvalidFormat("invalid base64 ciphertext"))?;
    let aad = canonical_header(version, params, salt_b64, nonce_b64);
    Ok(ParsedEnvelope { params, salt, nonce, aad, ciphertext })
}

fn wrap_base64(encoded: &str, width: usize) -> String {
    if encoded.len() <= width {
        return encoded.to_string();
    }
    let mut out = String::with_capacity(encoded.len() + encoded.len() / width + 1);
    for (index, chunk) in encoded.as_bytes().chunks(width).enumerate() {
        if index > 0 {
            out.push('\n');
        }
        // Base64 is strictly ASCII.
        out.push_str(std::str::from_utf8(chunk).expect("base64 output is valid ASCII"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_encrypt_and_decrypt_utf8_markdown() {
        let pass = Passphrase::new("correct-horse-battery-staple");
        let plaintext = "---\ntitle: Secret\ntags: [private, finance]\n---\n\n# Secret Plan\n\n日本語 & emoji 🔐\n";
        let encrypted = encrypt_note(plaintext, &pass).unwrap();
        assert!(is_encrypted_content(&encrypted));
        assert!(is_encrypted_prefix(encrypted.as_bytes()));
        assert!(!encrypted.contains("Secret Plan"));
        assert!(!encrypted.contains("finance"));

        let decrypted = decrypt_note(&encrypted, &pass).unwrap();
        assert_eq!(decrypted, plaintext);
    }

    #[test]
    fn roundtrip_empty_note() {
        let pass = Passphrase::new("pw");
        let encrypted = encrypt_note("", &pass).unwrap();
        assert_eq!(decrypt_note(&encrypted, &pass).unwrap(), "");
    }

    #[test]
    fn unique_salt_and_nonce_produce_distinct_ciphertexts() {
        let pass = Passphrase::new("same-passphrase");
        let a = encrypt_note("identical body", &pass).unwrap();
        let b = encrypt_note("identical body", &pass).unwrap();
        assert_ne!(a, b);
        assert_eq!(decrypt_note(&a, &pass).unwrap(), "identical body");
        assert_eq!(decrypt_note(&b, &pass).unwrap(), "identical body");
    }

    #[test]
    fn wrong_password_fails_cleanly() {
        let pass = Passphrase::new("right-password");
        let wrong = Passphrase::new("wrong-password");
        let encrypted = encrypt_note("secret data", &pass).unwrap();
        assert_eq!(decrypt_note(&encrypted, &wrong), Err(CryptoError::WrongPassword));
    }

    #[test]
    fn tampered_header_fails_aad_authentication() {
        let pass = Passphrase::new("secret");
        let encrypted = encrypt_note("payload", &pass).unwrap();
        let tampered = encrypted.replace("t=1", "t=2");
        assert_eq!(decrypt_note(&tampered, &pass), Err(CryptoError::WrongPassword));
    }

    #[test]
    fn tampered_ciphertext_fails_authentication() {
        let pass = Passphrase::new("secret");
        let encrypted = encrypt_note("payload", &pass).unwrap();
        let mut lines: Vec<String> = encrypted.lines().map(str::to_string).collect();
        let body_idx = lines.iter().position(|l| l.is_empty()).unwrap() + 1;
        let first = lines[body_idx].as_bytes()[0];
        let replacement = if first == b'A' { 'B' } else { 'A' };
        lines[body_idx].replace_range(0..1, &replacement.to_string());
        let tampered = format!("{}\n", lines.join("\n"));
        assert_eq!(decrypt_note(&tampered, &pass), Err(CryptoError::WrongPassword));
    }

    #[test]
    fn crlf_line_endings_are_accepted() {
        let pass = Passphrase::new("secret");
        let encrypted = encrypt_note("hello\nworld", &pass).unwrap().replace('\n', "\r\n");
        assert!(is_encrypted_content(&encrypted));
        assert_eq!(decrypt_note(&encrypted, &pass).unwrap(), "hello\nworld");
    }

    #[test]
    fn passphrase_debug_is_redacted() {
        let pass = Passphrase::new("super-secret-value");
        let debug = format!("{pass:?}");
        assert!(!debug.contains("super-secret-value"));
        assert!(debug.contains("REDACTED"));
    }

    #[test]
    fn default_production_params_roundtrip() {
        let pass = Passphrase::new("prod-test");
        let encrypted = encrypt_note_with_params("prod payload", &pass, KdfParams::DEFAULT).unwrap();
        assert!(encrypted.contains("kdf: argon2id,m=65536,t=3,p=1"));
        assert_eq!(decrypt_note(&encrypted, &pass).unwrap(), "prod payload");
    }
}
