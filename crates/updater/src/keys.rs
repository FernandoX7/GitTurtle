//! Compiled updater constants, canonical base64 decoding, key ring handling,
//! and strict prehashed (`ED`) minisign verification.

use core::fmt;

use minisign_verify::{PublicKey, Signature, StreamVerifier};
use sha2::{Digest, Sha256};

use crate::error::UpdaterError;
use crate::url::MAX_MINISIG_BYTES;

/// Reverse-DNS application identifier matching `scripts/release/updater-config.json`.
pub const APPLICATION_ID: &str = "com.gitturtle.GitTurtle";

/// Only supported release channel for `v0.1.0`.
pub const CHANNEL_STABLE: &str = "stable";

/// Canonical macOS signed appcast URL.
pub const MACOS_FEED_URL: &str = "https://gitturtle.com/updates/macos/appcast.xml";

/// Canonical macOS signed HTML release-notes base URL.
pub const MACOS_RELEASE_NOTES_BASE_URL: &str = "https://gitturtle.com/updates/macos/notes/";

/// Canonical Linux signed JSON manifest URL.
pub const LINUX_MANIFEST_URL: &str = "https://gitturtle.com/updates/linux.json";

/// Canonical Linux detached manifest minisign signature URL.
pub const LINUX_MANIFEST_SIG_URL: &str = "https://gitturtle.com/updates/linux.json.minisig";

/// Canonical GitHub Releases base URL.
pub const GITHUB_RELEASES_URL: &str = "https://github.com/FernandoX7/GitTurtle/releases";

/// Canonical GitTurtle website URL for manual update fallback guidance.
pub const WEBSITE_URL: &str = "https://gitturtle.com";

/// Default automatic update-check polling interval (24 hours).
pub const DEFAULT_CHECK_INTERVAL_SECS: u64 = 86_400;

/// Minimum allowed automatic update-check polling interval (1 hour).
pub const MIN_CHECK_INTERVAL_SECS: u64 = 3_600;

/// Committed macOS Sparkle Ed25519 public key (`scripts/release/updater-config.json`).
pub const SPARKLE_PUBLIC_ED_KEY: &str = "ldamx0FsY3OaZxMIaKDoR5En/svdTGeh222pGGECpxM=";

/// Committed Linux minisign Ed25519 public keys (`scripts/release/updater-config.json`).
pub const TRUSTED_PUBLIC_KEYS: &[&str] =
    &["RWTaFxgwAEGYkYEEQeDZvo3JUbRt+OiARkLojOx/31a40fmyQ6UXWZmK"];

/// Validates a canonical base64-encoded 32-byte non-zero Sparkle Ed25519 public key.
pub fn validate_sparkle_public_ed_key(encoded: &str) -> Result<[u8; 32], UpdaterError> {
    let raw = decode_canonical_b64(encoded, 32).ok_or(UpdaterError::InvalidKeyRing(
        "malformed or non-canonical Sparkle Ed25519 public key",
    ))?;
    let mut key = [0u8; 32];
    key.copy_from_slice(&raw);
    if key == [0u8; 32] {
        return Err(UpdaterError::InvalidKeyRing(
            "Sparkle Ed25519 public key is all zeros",
        ));
    }
    Ok(key)
}

/// Raw 8-byte minisign key identifier (`raw[2..10]`).
pub type KeyNum = [u8; 8];

const MINISIGN_PUBKEY_BYTES: usize = 42;
const MINISIGN_SIG_BYTES: usize = 74;
const MINISIGN_GLOBAL_SIG_BYTES: usize = 64;
const UNTRUSTED_COMMENT_PREFIX: &str = "untrusted comment: ";
const TRUSTED_COMMENT_PREFIX: &str = "trusted comment: ";
const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// A validated compiled-in minisign Ed25519 public key.
#[derive(Clone)]
pub struct TrustedKey {
    keynum: KeyNum,
    raw_pubkey: [u8; 32],
    inner: PublicKey,
}

impl fmt::Debug for TrustedKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TrustedKey")
            .field("key_id", &self.key_id_hex())
            .finish_non_exhaustive()
    }
}

impl TrustedKey {
    /// Parses a single canonical base64-encoded 42-byte minisign Ed25519 public key.
    pub fn from_base64(encoded: &str) -> Result<Self, UpdaterError> {
        let raw = decode_canonical_b64(encoded, MINISIGN_PUBKEY_BYTES).ok_or(
            UpdaterError::InvalidKeyRing("malformed or non-canonical minisign public key"),
        )?;
        if &raw[0..2] != b"Ed" {
            return Err(UpdaterError::InvalidKeyRing(
                "minisign public key must use 'Ed' algorithm prefix",
            ));
        }
        let mut keynum = [0u8; 8];
        keynum.copy_from_slice(&raw[2..10]);
        let mut raw_pubkey = [0u8; 32];
        raw_pubkey.copy_from_slice(&raw[10..42]);
        if raw_pubkey == [0u8; 32] {
            return Err(UpdaterError::InvalidKeyRing(
                "minisign public key is all zeros",
            ));
        }
        let inner = PublicKey::from_base64(encoded)
            .map_err(|_| UpdaterError::InvalidKeyRing("minisign-verify rejected public key"))?;
        Ok(Self {
            keynum,
            raw_pubkey,
            inner,
        })
    }

    /// Returns the raw 8-byte key identifier extracted from the public key bytes.
    #[must_use]
    pub const fn keynum(&self) -> KeyNum {
        self.keynum
    }

    /// Returns the uppercase hexadecimal key ID matching `minisign` CLI display order.
    #[must_use]
    pub fn key_id_hex(&self) -> String {
        let mut out = String::with_capacity(16);
        for &byte in self.keynum.iter().rev() {
            out.push(hex_upper_nibble(byte >> 4));
            out.push(hex_upper_nibble(byte & 0x0F));
        }
        out
    }

    /// Returns the raw 32-byte compressed Ed25519 public key.
    #[must_use]
    pub const fn public_key_bytes(&self) -> &[u8; 32] {
        &self.raw_pubkey
    }
}

/// Collection of trusted minisign public keys with guaranteed distinct `KeyNum` values.
#[derive(Clone, Debug)]
pub struct KeyRing {
    keys: Vec<TrustedKey>,
}

impl KeyRing {
    /// Builds the compiled-in production key ring from [`TRUSTED_PUBLIC_KEYS`].
    pub fn production() -> Result<Self, UpdaterError> {
        Self::from_base64_keys(TRUSTED_PUBLIC_KEYS)
    }

    /// Builds a key ring from canonical base64 public keys, enforcing non-emptiness
    /// and distinct 8-byte key identifiers.
    pub fn from_base64_keys(encoded_keys: &[&str]) -> Result<Self, UpdaterError> {
        if encoded_keys.is_empty() {
            return Err(UpdaterError::InvalidKeyRing(
                "at least one public key is required",
            ));
        }
        let mut keys = Vec::with_capacity(encoded_keys.len());
        for encoded in encoded_keys {
            let key = TrustedKey::from_base64(encoded)?;
            if keys
                .iter()
                .any(|existing: &TrustedKey| existing.keynum == key.keynum)
            {
                return Err(UpdaterError::InvalidKeyRing(
                    "duplicate minisign keynum in trusted key ring",
                ));
            }
            keys.push(key);
        }
        Ok(Self { keys })
    }

    /// Looks up a trusted key by its exact 8-byte key identifier.
    #[must_use]
    pub fn lookup(&self, keynum: KeyNum) -> Option<&TrustedKey> {
        self.keys.iter().find(|key| key.keynum == keynum)
    }

    /// Returns the number of trusted keys in the ring.
    #[must_use]
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Returns `true` if the key ring holds no keys.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

/// Strictly parsed 4-line prehashed (`ED`) detached minisign signature.
///
/// The untrusted comment from line 1 is validated only for its required prefix
/// and immediately discarded; it is never stored, formatted, logged, or returned.
#[derive(Clone)]
pub struct ParsedSignature {
    keynum: KeyNum,
    inner: Signature,
}

impl fmt::Debug for ParsedSignature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ParsedSignature")
            .field("keynum", &self.keynum)
            .finish_non_exhaustive()
    }
}

impl ParsedSignature {
    /// Decodes a detached `.minisig` payload enforcing strict LF-only 4-line format,
    /// canonical base64, prehashed `ED` algorithm (`Ed` rejected), printable ASCII
    /// trusted comment, and the 4 KiB cap.
    pub fn decode_strict(raw: &[u8]) -> Result<Self, UpdaterError> {
        if raw.is_empty() {
            return Err(UpdaterError::InvalidSignature(
                "minisign signature is empty",
            ));
        }
        if raw.len() > MAX_MINISIG_BYTES {
            return Err(UpdaterError::SizeCapExceeded(
                "minisign signature exceeds 4 KiB limit",
            ));
        }
        if raw.contains(&0x00) || raw.contains(&b'\r') {
            return Err(UpdaterError::InvalidSignature(
                "minisign signature contains forbidden NUL or CR bytes",
            ));
        }
        let text = std::str::from_utf8(raw)
            .map_err(|_| UpdaterError::InvalidSignature("minisign signature is not valid UTF-8"))?;
        if text.chars().any(is_non_lf_line_separator) {
            return Err(UpdaterError::InvalidSignature(
                "minisign signature contains forbidden non-LF line separator",
            ));
        }

        let trimmed = text.strip_suffix('\n').unwrap_or(text);
        let mut parts = trimmed.split('\n');
        let line1 = parts.next().ok_or(UpdaterError::InvalidSignature(
            "minisign signature missing line 1",
        ))?;
        let line2 = parts.next().ok_or(UpdaterError::InvalidSignature(
            "minisign signature missing line 2",
        ))?;
        let line3 = parts.next().ok_or(UpdaterError::InvalidSignature(
            "minisign signature missing line 3",
        ))?;
        let line4 = parts.next().ok_or(UpdaterError::InvalidSignature(
            "minisign signature missing line 4",
        ))?;
        if parts.next().is_some() {
            return Err(UpdaterError::InvalidSignature(
                "minisign signature must contain exactly 4 lines",
            ));
        }

        if !line1.starts_with(UNTRUSTED_COMMENT_PREFIX) {
            return Err(UpdaterError::InvalidSignature(
                "minisign signature missing untrusted comment prefix",
            ));
        }

        let sig_blob = decode_canonical_b64(line2, MINISIGN_SIG_BYTES).ok_or(
            UpdaterError::InvalidSignature("non-canonical or wrong-length signature body"),
        )?;
        match &sig_blob[0..2] {
            b"ED" => {}
            b"Ed" => return Err(UpdaterError::LegacySignatureRejected),
            _ => {
                return Err(UpdaterError::InvalidSignature(
                    "unsupported minisign signature algorithm",
                ));
            }
        }
        let mut keynum = [0u8; 8];
        keynum.copy_from_slice(&sig_blob[2..10]);

        let Some(trusted_comment) = line3.strip_prefix(TRUSTED_COMMENT_PREFIX) else {
            return Err(UpdaterError::InvalidSignature(
                "minisign signature missing trusted comment prefix",
            ));
        };
        if !trusted_comment
            .bytes()
            .all(|byte| (0x20..=0x7E).contains(&byte))
        {
            return Err(UpdaterError::InvalidSignature(
                "minisign trusted comment must be printable ASCII",
            ));
        }

        let _global_sig = decode_canonical_b64(line4, MINISIGN_GLOBAL_SIG_BYTES).ok_or(
            UpdaterError::InvalidSignature("non-canonical or wrong-length global signature"),
        )?;

        // Strip line 1 payload text before handing to `minisign-verify` so untrusted
        // comment bytes are never retained in memory.
        let sanitized = format!("{UNTRUSTED_COMMENT_PREFIX}\n{line2}\n{line3}\n{line4}");
        let inner = Signature::decode(&sanitized)
            .map_err(|_| UpdaterError::InvalidSignature("minisign-verify rejected signature"))?;
        if inner.trusted_comment().as_bytes() != trusted_comment.as_bytes() {
            return Err(UpdaterError::InvalidSignature(
                "minisign trusted comment parse mismatch",
            ));
        }

        Ok(Self { keynum, inner })
    }

    /// Returns the 8-byte key identifier claimed by this signature.
    #[must_use]
    pub const fn keynum(&self) -> KeyNum {
        self.keynum
    }
}

/// Verifies raw bytes with a prehashed (`ED`) minisign signature (`allow_legacy = false`)
/// and returns the verified `KeyNum` and verified trusted-comment bytes.
///
/// Callers MUST compare the returned trusted-comment bytes for exact equality against
/// their canonical expected string.
pub(crate) fn verify_bytes_raw<'a>(
    keyring: &KeyRing,
    data: &[u8],
    sig: &'a ParsedSignature,
) -> Result<(KeyNum, &'a [u8]), UpdaterError> {
    let key = keyring
        .lookup(sig.keynum)
        .ok_or(UpdaterError::KeyMismatch)?;
    key.inner
        .verify(data, &sig.inner, false)
        .map_err(|_| UpdaterError::InvalidSignature("Ed25519 signature verification failed"))?;
    Ok((sig.keynum, sig.inner.trusted_comment().as_bytes()))
}

/// Verifies `data` against detached `sig_raw` using `keyring` (`allow_legacy = false`),
/// checking Ed25519 FIRST and exact trusted-comment byte equality SECOND.
pub fn verify_bytes_with_comment(
    keyring: &KeyRing,
    data: &[u8],
    sig_raw: &[u8],
    expected_trusted_comment: &str,
) -> Result<KeyNum, UpdaterError> {
    let sig = ParsedSignature::decode_strict(sig_raw)?;
    let (keynum, verified_comment) = verify_bytes_raw(keyring, data, &sig)?;
    if !ct_eq(verified_comment, expected_trusted_comment.as_bytes()) {
        return Err(UpdaterError::TrustedCommentMismatch);
    }
    Ok(keynum)
}

/// Single-pass streaming verifier combining `minisign_verify::StreamVerifier`
/// (prehashed BLAKE2b + Ed25519) with `SHA-256`.
pub struct VerifiedStream<'a> {
    keynum: KeyNum,
    sig: &'a ParsedSignature,
    verifier: StreamVerifier<'a>,
    sha256: Sha256,
    bytes_hashed: u64,
}

impl<'a> VerifiedStream<'a> {
    /// Creates a streaming verifier bound to `sig` and an optional pinned `required_keynum`
    /// (used to ensure manifest and archive signatures were produced by the same key).
    pub fn new(
        keyring: &'a KeyRing,
        sig: &'a ParsedSignature,
        required_keynum: Option<KeyNum>,
    ) -> Result<Self, UpdaterError> {
        if let Some(expected) = required_keynum
            && sig.keynum != expected
        {
            return Err(UpdaterError::KeyMismatch);
        }
        let key = keyring
            .lookup(sig.keynum)
            .ok_or(UpdaterError::KeyMismatch)?;
        let verifier = key
            .inner
            .verify_stream(&sig.inner)
            .map_err(|_| UpdaterError::InvalidSignature("failed to initialize stream verifier"))?;
        Ok(Self {
            keynum: sig.keynum,
            sig,
            verifier,
            sha256: Sha256::new(),
            bytes_hashed: 0,
        })
    }

    /// Feeds the next chunk of payload bytes into both BLAKE2b and SHA-256 hashers.
    pub fn update(&mut self, chunk: &[u8]) {
        self.verifier.update(chunk);
        self.sha256.update(chunk);
        self.bytes_hashed = self.bytes_hashed.saturating_add(chunk.len() as u64);
    }

    /// Returns the total number of bytes fed into the stream so far.
    #[must_use]
    pub const fn bytes_hashed(&self) -> u64 {
        self.bytes_hashed
    }

    /// Finalizes Ed25519 signature verification first, then verifies the SHA-256 hex digest
    /// and exact trusted-comment byte equality.
    pub fn finalize(
        mut self,
        expected_sha256_hex: &str,
        expected_trusted_comment: &str,
    ) -> Result<KeyNum, UpdaterError> {
        self.verifier
            .finalize()
            .map_err(|_| UpdaterError::InvalidSignature("archive signature verification failed"))?;
        let digest = self.sha256.finalize();
        let actual_hex = encode_hex_lower(&digest);
        if !ct_eq(actual_hex.as_bytes(), expected_sha256_hex.as_bytes()) {
            return Err(UpdaterError::InvalidSignature(
                "archive SHA-256 digest mismatch",
            ));
        }
        if !ct_eq(
            self.sig.inner.trusted_comment().as_bytes(),
            expected_trusted_comment.as_bytes(),
        ) {
            return Err(UpdaterError::TrustedCommentMismatch);
        }
        Ok(self.keynum)
    }
}

const fn is_non_lf_line_separator(ch: char) -> bool {
    matches!(
        ch,
        '\r' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{0085}' | '\u{2028}' | '\u{2029}'
    )
}

/// Decodes standard RFC 4648 base64 requiring exact length `expected_len`,
/// zero whitespace, zero non-canonical trailing padding bits, and canonical round-trip.
pub(crate) fn decode_canonical_b64(input: &str, expected_len: usize) -> Option<Vec<u8>> {
    if expected_len == 0 || !input.is_ascii() {
        return None;
    }
    let expected_chars = expected_len.div_ceil(3).checked_mul(4)?;
    let bytes = input.as_bytes();
    if bytes.len() != expected_chars {
        return None;
    }

    let mut out = Vec::with_capacity(expected_len);
    let (chunks, _) = bytes.as_chunks::<4>();
    let last_idx = chunks.len() - 1;
    for (idx, chunk) in chunks.iter().enumerate() {
        let is_last = idx == last_idx;
        let a = b64_val(chunk[0])?;
        let b = b64_val(chunk[1])?;
        match (chunk[2], chunk[3]) {
            (b'=', b'=') => {
                if !is_last || (b & 0x0F) != 0 {
                    return None;
                }
                out.push((a << 2) | (b >> 4));
            }
            (c_byte, b'=') => {
                if !is_last {
                    return None;
                }
                let c = b64_val(c_byte)?;
                if (c & 0x03) != 0 {
                    return None;
                }
                out.push((a << 2) | (b >> 4));
                out.push((b << 4) | (c >> 2));
            }
            (b'=', _) => return None,
            (c_byte, d_byte) => {
                let c = b64_val(c_byte)?;
                let d = b64_val(d_byte)?;
                out.push((a << 2) | (b >> 4));
                out.push((b << 4) | (c >> 2));
                out.push((c << 6) | d);
            }
        }
    }

    if out.len() != expected_len || encode_b64(&out) != input {
        return None;
    }
    Some(out)
}

/// Encodes `bytes` as canonical standard RFC 4648 base64 with `=` padding.
pub(crate) fn encode_b64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(B64_ALPHABET[(b0 >> 2) as usize] as char);
        out.push(B64_ALPHABET[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(B64_ALPHABET[(((b1 & 0x0F) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(B64_ALPHABET[(b2 & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

const fn b64_val(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Encodes bytes as lowercase ASCII hexadecimal.
pub(crate) fn encode_hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(hex_lower_nibble(byte >> 4));
        out.push(hex_lower_nibble(byte & 0x0F));
    }
    out
}

const fn hex_lower_nibble(nibble: u8) -> char {
    match nibble {
        0..=9 => (b'0' + nibble) as char,
        10..=15 => (b'a' + (nibble - 10)) as char,
        _ => '0',
    }
}

const fn hex_upper_nibble(nibble: u8) -> char {
    match nibble {
        0..=9 => (b'0' + nibble) as char,
        10..=15 => (b'A' + (nibble - 10)) as char,
        _ => '0',
    }
}

/// Constant-time byte-slice equality (for equal lengths).
#[must_use]
pub(crate) fn ct_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&a, &b) in left.iter().zip(right.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}
