//! Strict Linux update manifest parsing (with recursive duplicate-key and
//! unknown-key rejection), canonical trusted-comment formatting, and
//! verify-before-parse manifest verification.

use core::fmt;
use std::collections::BTreeMap;

use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde_json::{Map as JsonMap, Number as JsonNumber, Value as JsonValue};

use crate::error::UpdaterError;
use crate::keys::{
    APPLICATION_ID, CHANNEL_STABLE, KeyNum, KeyRing, ParsedSignature, ct_eq, verify_bytes_raw,
};
use crate::url::{
    MAX_ARCHIVE_BYTES, MAX_MANIFEST_BYTES, MAX_MINISIG_BYTES, is_valid_commit_sha,
    is_valid_sha256_hex, validate_payload_initial_url, validate_release_notes_page_url,
};
use crate::version::{
    SemVer, parse_rfc3339_utc_unix, validate_build_number, validate_plain_summary,
};

/// Linux x86-64 GNU target triple supported by the release feed.
pub const LINUX_TARGET_X86_64: &str = "x86_64-unknown-linux-gnu";

/// Linux AArch64 GNU target triple supported by the release feed.
pub const LINUX_TARGET_AARCH64: &str = "aarch64-unknown-linux-gnu";

/// All Linux target triples recognized in `linux.json`.
pub const SUPPORTED_LINUX_TARGETS: &[&str] = &[LINUX_TARGET_X86_64, LINUX_TARGET_AARCH64];

const MAX_JSON_DEPTH: usize = 32;

/// Returns the architecture label segment used in Linux release tarball names.
fn linux_arch_label(target: &str) -> Result<&'static str, UpdaterError> {
    match target {
        LINUX_TARGET_X86_64 => Ok("linux-x86_64"),
        LINUX_TARGET_AARCH64 => Ok("linux-aarch64"),
        _ => Err(UpdaterError::UnsupportedTarget),
    }
}

/// Returns the canonical top-level bundle directory stem inside a Linux release `.tar.gz`
/// (`GitTurtle-<version>-<rev12>-linux-<arch>-release`).
pub fn expected_linux_bundle_stem(
    version: &str,
    source_revision: &str,
    target: &str,
) -> Result<String, UpdaterError> {
    SemVer::parse_strict(version)?;
    if !is_valid_commit_sha(source_revision) {
        return Err(UpdaterError::InvalidManifest(
            "source_revision must be 40 lowercase hex digits",
        ));
    }
    let arch_label = linux_arch_label(target)?;
    Ok(format!(
        "GitTurtle-{version}-{}-{arch_label}-release",
        &source_revision[..12]
    ))
}

/// Returns the canonical Linux release archive filename matching
/// `scripts/release/update_feed.py:507-512`.
pub fn expected_linux_archive_name(
    version: &str,
    source_revision: &str,
    target: &str,
) -> Result<String, UpdaterError> {
    let stem = expected_linux_bundle_stem(version, source_revision, target)?;
    Ok(format!("{stem}.tar.gz"))
}

/// Per-target release archive metadata in `linux.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetAsset {
    pub url: String,
    pub signature_url: String,
    pub size: u64,
    pub sha256: String,
}

/// Validated Linux update manifest (`schema_version == 1`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinuxManifest {
    pub schema_version: u64,
    pub application: String,
    pub channel: String,
    pub published_at: String,
    pub published_at_unix: i64,
    pub version: String,
    pub semver: SemVer,
    pub build: u64,
    pub source_revision: String,
    pub release_notes_url: String,
    pub summary: String,
    pub targets: BTreeMap<String, TargetAsset>,
}

impl LinuxManifest {
    /// Returns the exact canonical `trusted comment` body for `linux.json.minisig`,
    /// matching `scripts/release/update_feed.py:515-519` byte-for-byte.
    #[must_use]
    pub fn canonical_manifest_comment(&self) -> String {
        format!(
            "app={APPLICATION_ID} kind=manifest channel={CHANNEL_STABLE} version={} build={} rev={}",
            self.version, self.build, self.source_revision
        )
    }

    /// Returns the exact canonical `trusted comment` body for `<archive>.tar.gz.minisig`,
    /// matching `scripts/release/update_feed.py:522-536` byte-for-byte.
    #[must_use]
    pub fn canonical_archive_comment(&self, target: &str, asset: &TargetAsset) -> String {
        format!(
            "app={APPLICATION_ID} kind=archive channel={CHANNEL_STABLE} target={target} version={} build={} rev={} sha256={} size={}",
            self.version, self.build, self.source_revision, asset.sha256, asset.size
        )
    }

    /// Looks up the validated [`TargetAsset`] for `target`.
    pub fn target_asset(&self, target: &str) -> Result<&TargetAsset, UpdaterError> {
        self.targets
            .get(target)
            .ok_or(UpdaterError::UnsupportedTarget)
    }
}

#[derive(Default)]
struct ParseFlags {
    duplicate_key: bool,
    unknown_key: bool,
    depth_exceeded: bool,
}

struct ExactU64Seed;

impl<'de> DeserializeSeed<'de> for ExactU64Seed {
    type Value = u64;

    fn deserialize<D: de::Deserializer<'de>>(self, deserializer: D) -> Result<u64, D::Error> {
        struct ExactU64Visitor;
        impl Visitor<'_> for ExactU64Visitor {
            type Value = u64;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an exact non-negative JSON integer")
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<u64, E> {
                Ok(value)
            }
        }
        deserializer.deserialize_any(ExactU64Visitor)
    }
}

struct ExactStringSeed;

impl<'de> DeserializeSeed<'de> for ExactStringSeed {
    type Value = String;

    fn deserialize<D: de::Deserializer<'de>>(self, deserializer: D) -> Result<String, D::Error> {
        struct ExactStringVisitor;
        impl Visitor<'_> for ExactStringVisitor {
            type Value = String;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON string")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<String, E> {
                Ok(value.to_owned())
            }

            fn visit_string<E: de::Error>(self, value: String) -> Result<String, E> {
                Ok(value)
            }
        }
        deserializer.deserialize_any(ExactStringVisitor)
    }
}

struct TargetAssetSeed<'a> {
    flags: &'a mut ParseFlags,
}

impl<'de> DeserializeSeed<'de> for TargetAssetSeed<'_> {
    type Value = TargetAsset;

    fn deserialize<D: de::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<TargetAsset, D::Error> {
        deserializer.deserialize_map(TargetAssetVisitor { flags: self.flags })
    }
}

struct TargetAssetVisitor<'a> {
    flags: &'a mut ParseFlags,
}

impl<'de> Visitor<'de> for TargetAssetVisitor<'_> {
    type Value = TargetAsset;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a target asset JSON object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<TargetAsset, A::Error> {
        let mut url = None;
        let mut signature_url = None;
        let mut size = None;
        let mut sha256 = None;

        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "url" => {
                    if url.is_some() {
                        self.flags.duplicate_key = true;
                        return Err(de::Error::custom("duplicate key"));
                    }
                    url = Some(map.next_value_seed(ExactStringSeed)?);
                }
                "signature_url" => {
                    if signature_url.is_some() {
                        self.flags.duplicate_key = true;
                        return Err(de::Error::custom("duplicate key"));
                    }
                    signature_url = Some(map.next_value_seed(ExactStringSeed)?);
                }
                "size" => {
                    if size.is_some() {
                        self.flags.duplicate_key = true;
                        return Err(de::Error::custom("duplicate key"));
                    }
                    size = Some(map.next_value_seed(ExactU64Seed)?);
                }
                "sha256" => {
                    if sha256.is_some() {
                        self.flags.duplicate_key = true;
                        return Err(de::Error::custom("duplicate key"));
                    }
                    sha256 = Some(map.next_value_seed(ExactStringSeed)?);
                }
                _ => {
                    self.flags.unknown_key = true;
                    return Err(de::Error::custom("unknown target key"));
                }
            }
        }

        Ok(TargetAsset {
            url: url.ok_or_else(|| de::Error::missing_field("url"))?,
            signature_url: signature_url
                .ok_or_else(|| de::Error::missing_field("signature_url"))?,
            size: size.ok_or_else(|| de::Error::missing_field("size"))?,
            sha256: sha256.ok_or_else(|| de::Error::missing_field("sha256"))?,
        })
    }
}

struct TargetsMapSeed<'a> {
    flags: &'a mut ParseFlags,
}

impl<'de> DeserializeSeed<'de> for TargetsMapSeed<'_> {
    type Value = BTreeMap<String, TargetAsset>;

    fn deserialize<D: de::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<BTreeMap<String, TargetAsset>, D::Error> {
        deserializer.deserialize_map(TargetsMapVisitor { flags: self.flags })
    }
}

struct TargetsMapVisitor<'a> {
    flags: &'a mut ParseFlags,
}

impl<'de> Visitor<'de> for TargetsMapVisitor<'_> {
    type Value = BTreeMap<String, TargetAsset>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a targets JSON object")
    }

    fn visit_map<A: MapAccess<'de>>(
        self,
        mut map: A,
    ) -> Result<BTreeMap<String, TargetAsset>, A::Error> {
        let mut out = BTreeMap::new();
        while let Some(key) = map.next_key::<String>()? {
            if out.contains_key(&key) {
                self.flags.duplicate_key = true;
                return Err(de::Error::custom("duplicate target key"));
            }
            if !SUPPORTED_LINUX_TARGETS.contains(&key.as_str()) {
                self.flags.unknown_key = true;
                return Err(de::Error::custom("unknown target key"));
            }
            let asset = map.next_value_seed(TargetAssetSeed { flags: self.flags })?;
            out.insert(key, asset);
        }
        Ok(out)
    }
}

struct RawManifest {
    schema_version: u64,
    application: String,
    channel: String,
    published_at: String,
    version: String,
    build: u64,
    source_revision: String,
    release_notes_url: String,
    summary: String,
    targets: BTreeMap<String, TargetAsset>,
}

struct RawManifestSeed<'a> {
    flags: &'a mut ParseFlags,
}

impl<'de> DeserializeSeed<'de> for RawManifestSeed<'_> {
    type Value = RawManifest;

    fn deserialize<D: de::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<RawManifest, D::Error> {
        deserializer.deserialize_map(RawManifestVisitor { flags: self.flags })
    }
}

struct RawManifestVisitor<'a> {
    flags: &'a mut ParseFlags,
}

impl<'de> Visitor<'de> for RawManifestVisitor<'_> {
    type Value = RawManifest;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a Linux update manifest JSON object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<RawManifest, A::Error> {
        let mut schema_version = None;
        let mut application = None;
        let mut channel = None;
        let mut published_at = None;
        let mut version = None;
        let mut build = None;
        let mut source_revision = None;
        let mut release_notes_url = None;
        let mut summary = None;
        let mut targets = None;

        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "schema_version" => {
                    if schema_version.is_some() {
                        self.flags.duplicate_key = true;
                        return Err(de::Error::custom("duplicate key"));
                    }
                    schema_version = Some(map.next_value_seed(ExactU64Seed)?);
                }
                "application" => {
                    if application.is_some() {
                        self.flags.duplicate_key = true;
                        return Err(de::Error::custom("duplicate key"));
                    }
                    application = Some(map.next_value_seed(ExactStringSeed)?);
                }
                "channel" => {
                    if channel.is_some() {
                        self.flags.duplicate_key = true;
                        return Err(de::Error::custom("duplicate key"));
                    }
                    channel = Some(map.next_value_seed(ExactStringSeed)?);
                }
                "published_at" => {
                    if published_at.is_some() {
                        self.flags.duplicate_key = true;
                        return Err(de::Error::custom("duplicate key"));
                    }
                    published_at = Some(map.next_value_seed(ExactStringSeed)?);
                }
                "version" => {
                    if version.is_some() {
                        self.flags.duplicate_key = true;
                        return Err(de::Error::custom("duplicate key"));
                    }
                    version = Some(map.next_value_seed(ExactStringSeed)?);
                }
                "build" => {
                    if build.is_some() {
                        self.flags.duplicate_key = true;
                        return Err(de::Error::custom("duplicate key"));
                    }
                    build = Some(map.next_value_seed(ExactU64Seed)?);
                }
                "source_revision" => {
                    if source_revision.is_some() {
                        self.flags.duplicate_key = true;
                        return Err(de::Error::custom("duplicate key"));
                    }
                    source_revision = Some(map.next_value_seed(ExactStringSeed)?);
                }
                "release_notes_url" => {
                    if release_notes_url.is_some() {
                        self.flags.duplicate_key = true;
                        return Err(de::Error::custom("duplicate key"));
                    }
                    release_notes_url = Some(map.next_value_seed(ExactStringSeed)?);
                }
                "summary" => {
                    if summary.is_some() {
                        self.flags.duplicate_key = true;
                        return Err(de::Error::custom("duplicate key"));
                    }
                    summary = Some(map.next_value_seed(ExactStringSeed)?);
                }
                "targets" => {
                    if targets.is_some() {
                        self.flags.duplicate_key = true;
                        return Err(de::Error::custom("duplicate key"));
                    }
                    targets = Some(map.next_value_seed(TargetsMapSeed { flags: self.flags })?);
                }
                _ => {
                    self.flags.unknown_key = true;
                    return Err(de::Error::custom("unknown root key"));
                }
            }
        }

        Ok(RawManifest {
            schema_version: schema_version
                .ok_or_else(|| de::Error::missing_field("schema_version"))?,
            application: application.ok_or_else(|| de::Error::missing_field("application"))?,
            channel: channel.ok_or_else(|| de::Error::missing_field("channel"))?,
            published_at: published_at.ok_or_else(|| de::Error::missing_field("published_at"))?,
            version: version.ok_or_else(|| de::Error::missing_field("version"))?,
            build: build.ok_or_else(|| de::Error::missing_field("build"))?,
            source_revision: source_revision
                .ok_or_else(|| de::Error::missing_field("source_revision"))?,
            release_notes_url: release_notes_url
                .ok_or_else(|| de::Error::missing_field("release_notes_url"))?,
            summary: summary.ok_or_else(|| de::Error::missing_field("summary"))?,
            targets: targets.ok_or_else(|| de::Error::missing_field("targets"))?,
        })
    }
}

/// Strictly parses and validates `linux.json` bytes, rejecting duplicate keys in the
/// root object, `targets`, and every target entry, rejecting unknown fields, rejecting
/// trailing non-whitespace tokens, and enforcing all canonical field invariants.
pub fn parse_linux_manifest_strict(raw: &[u8]) -> Result<LinuxManifest, UpdaterError> {
    check_json_buffer(raw, MAX_MANIFEST_BYTES, "linux.json")?;

    let mut flags = ParseFlags::default();
    let mut deserializer = serde_json::Deserializer::from_slice(raw);
    let Ok(parsed) = (RawManifestSeed { flags: &mut flags }).deserialize(&mut deserializer) else {
        if flags.duplicate_key {
            return Err(UpdaterError::DuplicateJsonKey);
        }
        if flags.unknown_key {
            return Err(UpdaterError::InvalidManifest(
                "manifest contains an unknown JSON field",
            ));
        }
        return Err(UpdaterError::InvalidManifest(
            "manifest JSON is malformed or missing required fields",
        ));
    };
    deserializer.end().map_err(|_| {
        UpdaterError::InvalidManifest("manifest contains trailing tokens after root JSON object")
    })?;

    if parsed.schema_version != 1 {
        return Err(UpdaterError::InvalidManifest(
            "manifest schema_version must be integer 1",
        ));
    }
    if parsed.application != APPLICATION_ID {
        return Err(UpdaterError::InvalidManifest(
            "manifest application identifier mismatch",
        ));
    }
    if parsed.channel != CHANNEL_STABLE {
        return Err(UpdaterError::UnsupportedChannel);
    }

    let published_at_unix = parse_rfc3339_utc_unix(&parsed.published_at)?;
    let semver = SemVer::parse_strict(&parsed.version)?;
    validate_build_number(parsed.build)?;
    if !is_valid_commit_sha(&parsed.source_revision) {
        return Err(UpdaterError::InvalidManifest(
            "manifest source_revision must be 40 lowercase hex digits",
        ));
    }
    validate_release_notes_page_url(&parsed.release_notes_url, &parsed.version)?;
    validate_plain_summary(&parsed.summary)?;

    if parsed.targets.is_empty() {
        return Err(UpdaterError::InvalidManifest(
            "manifest targets object must not be empty",
        ));
    }

    for (target, asset) in &parsed.targets {
        let asset_name = validate_payload_initial_url(&asset.url, &parsed.version)?;
        let expected_name =
            expected_linux_archive_name(&parsed.version, &parsed.source_revision, target)?;
        if asset_name != expected_name {
            return Err(UpdaterError::InvalidManifest(
                "target archive filename does not match version, revision, and target",
            ));
        }
        let expected_sig_url = format!("{}.minisig", asset.url);
        if asset.signature_url != expected_sig_url {
            return Err(UpdaterError::InvalidManifest(
                "target signature_url must equal url + '.minisig'",
            ));
        }
        validate_payload_initial_url(&asset.signature_url, &parsed.version)?;
        if asset.size == 0 {
            return Err(UpdaterError::InvalidManifest(
                "target archive size must be positive",
            ));
        }
        if asset.size > MAX_ARCHIVE_BYTES {
            return Err(UpdaterError::SizeCapExceeded(
                "target archive size exceeds 128 MiB limit",
            ));
        }
        if !is_valid_sha256_hex(&asset.sha256) {
            return Err(UpdaterError::InvalidManifest(
                "target sha256 must be 64 lowercase hex digits",
            ));
        }
    }

    Ok(LinuxManifest {
        schema_version: parsed.schema_version,
        application: parsed.application,
        channel: parsed.channel,
        published_at: parsed.published_at,
        published_at_unix,
        version: parsed.version,
        semver,
        build: parsed.build,
        source_revision: parsed.source_revision,
        release_notes_url: parsed.release_notes_url,
        summary: parsed.summary,
        targets: parsed.targets,
    })
}

/// Verifies `manifest_bytes` against `sig_bytes` **before** parsing JSON:
/// 1. Decodes strict 4-line prehashed (`ED`) minisign signature (`allow_legacy = false`).
/// 2. Verifies Ed25519 signature over raw `manifest_bytes`.
/// 3. Strictly parses `linux.json` (duplicate-key and unknown-key rejection).
/// 4. Enforces exact canonical trusted-comment byte equality.
pub fn verify_and_parse_manifest(
    keyring: &KeyRing,
    manifest_bytes: &[u8],
    sig_bytes: &[u8],
) -> Result<(LinuxManifest, KeyNum), UpdaterError> {
    if manifest_bytes.is_empty() {
        return Err(UpdaterError::InvalidManifest("manifest is empty"));
    }
    if manifest_bytes.len() > MAX_MANIFEST_BYTES {
        return Err(UpdaterError::SizeCapExceeded(
            "manifest exceeds 256 KiB limit",
        ));
    }
    if sig_bytes.len() > MAX_MINISIG_BYTES {
        return Err(UpdaterError::SizeCapExceeded(
            "minisign signature exceeds 4 KiB limit",
        ));
    }

    let parsed_sig = ParsedSignature::decode_strict(sig_bytes)?;
    let (keynum, verified_comment) = verify_bytes_raw(keyring, manifest_bytes, &parsed_sig)?;
    let manifest = parse_linux_manifest_strict(manifest_bytes)?;
    let expected_comment = manifest.canonical_manifest_comment();
    if !ct_eq(verified_comment, expected_comment.as_bytes()) {
        return Err(UpdaterError::TrustedCommentMismatch);
    }

    Ok((manifest, keynum))
}

struct UniqueValueSeed<'a> {
    depth: usize,
    flags: &'a mut ParseFlags,
}

impl<'de> DeserializeSeed<'de> for UniqueValueSeed<'_> {
    type Value = JsonValue;

    fn deserialize<D: de::Deserializer<'de>>(self, deserializer: D) -> Result<JsonValue, D::Error> {
        if self.depth > MAX_JSON_DEPTH {
            self.flags.depth_exceeded = true;
            return Err(de::Error::custom("maximum JSON nesting depth exceeded"));
        }
        deserializer.deserialize_any(UniqueValueVisitor {
            depth: self.depth,
            flags: self.flags,
        })
    }
}

struct UniqueValueVisitor<'a> {
    depth: usize,
    flags: &'a mut ParseFlags,
}

impl<'de> Visitor<'de> for UniqueValueVisitor<'_> {
    type Value = JsonValue;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("any valid JSON value without duplicate object keys")
    }

    fn visit_bool<E: de::Error>(self, value: bool) -> Result<JsonValue, E> {
        Ok(JsonValue::Bool(value))
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<JsonValue, E> {
        Ok(JsonValue::Number(JsonNumber::from(value)))
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<JsonValue, E> {
        Ok(JsonValue::Number(JsonNumber::from(value)))
    }

    fn visit_f64<E: de::Error>(self, value: f64) -> Result<JsonValue, E> {
        JsonNumber::from_f64(value)
            .map(JsonValue::Number)
            .ok_or_else(|| de::Error::custom("non-finite JSON number"))
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<JsonValue, E> {
        Ok(JsonValue::String(value.to_owned()))
    }

    fn visit_string<E: de::Error>(self, value: String) -> Result<JsonValue, E> {
        Ok(JsonValue::String(value))
    }

    fn visit_unit<E: de::Error>(self) -> Result<JsonValue, E> {
        Ok(JsonValue::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<JsonValue, A::Error> {
        let mut items = Vec::new();
        while let Some(elem) = seq.next_element_seed(UniqueValueSeed {
            depth: self.depth + 1,
            flags: self.flags,
        })? {
            items.push(elem);
        }
        Ok(JsonValue::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<JsonValue, A::Error> {
        let mut object = JsonMap::new();
        while let Some(key) = map.next_key::<String>()? {
            if object.contains_key(&key) {
                self.flags.duplicate_key = true;
                return Err(de::Error::custom("duplicate JSON key"));
            }
            let value = map.next_value_seed(UniqueValueSeed {
                depth: self.depth + 1,
                flags: self.flags,
            })?;
            object.insert(key, value);
        }
        Ok(JsonValue::Object(object))
    }
}

struct RootUniqueObjectSeed<'a> {
    flags: &'a mut ParseFlags,
}

impl<'de> DeserializeSeed<'de> for RootUniqueObjectSeed<'_> {
    type Value = BTreeMap<String, JsonValue>;

    fn deserialize<D: de::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<BTreeMap<String, JsonValue>, D::Error> {
        deserializer.deserialize_map(RootUniqueObjectVisitor { flags: self.flags })
    }
}

struct RootUniqueObjectVisitor<'a> {
    flags: &'a mut ParseFlags,
}

impl<'de> Visitor<'de> for RootUniqueObjectVisitor<'_> {
    type Value = BTreeMap<String, JsonValue>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a top-level JSON object without duplicate keys")
    }

    fn visit_map<A: MapAccess<'de>>(
        self,
        mut map: A,
    ) -> Result<BTreeMap<String, JsonValue>, A::Error> {
        let mut out = BTreeMap::new();
        while let Some(key) = map.next_key::<String>()? {
            if out.contains_key(&key) {
                self.flags.duplicate_key = true;
                return Err(de::Error::custom("duplicate JSON key"));
            }
            let value = map.next_value_seed(UniqueValueSeed {
                depth: 1,
                flags: self.flags,
            })?;
            out.insert(key, value);
        }
        Ok(out)
    }
}

/// Parses a bounded UTF-8 JSON object rejecting duplicate keys at every nesting depth
/// and rejecting trailing non-whitespace tokens. Reused for `--build-info` verification.
pub fn parse_unique_json_object(
    raw: &[u8],
    limit: usize,
) -> Result<BTreeMap<String, JsonValue>, UpdaterError> {
    check_json_buffer(raw, limit, "JSON object")?;

    let mut flags = ParseFlags::default();
    let mut deserializer = serde_json::Deserializer::from_slice(raw);
    let Ok(object) = (RootUniqueObjectSeed { flags: &mut flags }).deserialize(&mut deserializer)
    else {
        if flags.duplicate_key {
            return Err(UpdaterError::DuplicateJsonKey);
        }
        if flags.depth_exceeded {
            return Err(UpdaterError::InvalidManifest(
                "JSON nesting depth exceeded maximum limit",
            ));
        }
        return Err(UpdaterError::InvalidManifest(
            "input is not a valid JSON object",
        ));
    };
    deserializer
        .end()
        .map_err(|_| UpdaterError::InvalidManifest("JSON object has trailing tokens"))?;
    Ok(object)
}

fn check_json_buffer(raw: &[u8], limit: usize, _label: &str) -> Result<(), UpdaterError> {
    if raw.is_empty() {
        return Err(UpdaterError::InvalidManifest("JSON payload is empty"));
    }
    if raw.len() > limit {
        return Err(UpdaterError::SizeCapExceeded(
            "JSON payload exceeds size cap",
        ));
    }
    let text = std::str::from_utf8(raw)
        .map_err(|_| UpdaterError::InvalidManifest("JSON payload is not valid UTF-8"))?;
    if text.starts_with('\u{FEFF}') {
        return Err(UpdaterError::InvalidManifest(
            "JSON payload must not begin with a UTF-8 BOM",
        ));
    }
    Ok(())
}
