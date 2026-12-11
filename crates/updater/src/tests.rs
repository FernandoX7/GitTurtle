//! Unit and property-based tests for `gitturtle-updater`.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use flate2::Compression;
use flate2::write::GzEncoder;
use proptest::prelude::*;
use sha2::{Digest, Sha256};

use crate::archive::{
    extract_tar_gz_to_dir, extract_tar_gz_to_dir_with_limits, inspect_elf64_bytes,
    inspect_elf64_file, validate_tar_gz_stream, verify_build_info_json,
};
use crate::error::UpdaterError;
use crate::install::{
    CheckOutcome, InstallPaths, SwapFailPoint, check_for_linux_update, prune_previous_backups,
    resolve_xdg_data_home, spawn_relaunch, stage_linux_update, walk_dir_nofollow,
};
use crate::keys::{
    APPLICATION_ID, CHANNEL_STABLE, KeyRing, LINUX_MANIFEST_SIG_URL, LINUX_MANIFEST_URL,
    MACOS_FEED_URL, MACOS_RELEASE_NOTES_BASE_URL, ParsedSignature, SPARKLE_PUBLIC_ED_KEY,
    TRUSTED_PUBLIC_KEYS, VerifiedStream, encode_b64, encode_hex_lower,
    validate_sparkle_public_ed_key, verify_bytes_with_comment,
};
use crate::manifest::{
    LINUX_TARGET_AARCH64, LINUX_TARGET_X86_64, expected_linux_archive_name,
    expected_linux_bundle_stem, parse_linux_manifest_strict, parse_unique_json_object,
    verify_and_parse_manifest,
};
use crate::origin::{
    InstallOrigin, OriginProbe, UserLocalCheck, apt_sources_has_gitturtle_repo,
    classify_with_probes, escape_dpkg_glob, is_valid_package_name, parse_dpkg_query_owner,
    parse_pacman_owner, verify_system_tool,
};
use crate::state::{AvailableUpdate, StateMachine, UpdaterState};
use crate::test_signer::TestKeyPair;
use crate::transport::{
    CurlTransport, HttpTransport, ProgressCallback, normalize_no_proxy, normalize_proxy_url,
    parse_http_headers,
};
use crate::url::{
    MAX_ARCHIVE_BYTES, MAX_DELTA_BYTES, MAX_HEADER_DUMP_BYTES, MAX_MINISIG_BYTES, MAX_URL_BYTES,
    RequestKind, validate_linux_manifest_sig_url, validate_linux_manifest_url,
    validate_macos_appcast_url, validate_macos_info_url, validate_macos_release_notes_url,
    validate_payload_initial_url, validate_payload_redirect_url, validate_redirect,
    validate_release_notes_page_url,
};
use crate::version::{
    InstalledIdentity, MAX_BUILD_NUMBER, MacosCandidate, SemVer, check_candidate_upgrade,
    is_manifest_older_than_build, parse_build_number_str, parse_rfc3339_utc_unix,
    validate_macos_update_candidate, validate_plain_summary,
};

const TEST_REV: &str = "0123456789abcdef0123456789abcdef01234567";
const TEST_SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn test_key_l1() -> TestKeyPair {
    TestKeyPair::from_seed([0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88], [7u8; 32])
}

fn test_key_l2() -> TestKeyPair {
    TestKeyPair::from_seed([0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff, 0x01, 0x02], [9u8; 32])
}

#[expect(clippy::too_many_arguments)]
fn sample_manifest_json(
    version: &str,
    build: u64,
    rev: &str,
    published_at: &str,
    summary: &str,
    x64_size: u64,
    x64_sha: &str,
    arm64_size: u64,
    arm64_sha: &str,
) -> Vec<u8> {
    let x64_name = expected_linux_archive_name(version, rev, LINUX_TARGET_X86_64).unwrap();
    let arm_name = expected_linux_archive_name(version, rev, LINUX_TARGET_AARCH64).unwrap();
    format!(
        r#"{{
  "schema_version": 1,
  "application": "{APPLICATION_ID}",
  "channel": "{CHANNEL_STABLE}",
  "published_at": "{published_at}",
  "version": "{version}",
  "build": {build},
  "source_revision": "{rev}",
  "release_notes_url": "https://github.com/FernandoX7/GitTurtle/releases/tag/v{version}",
  "summary": "{summary}",
  "targets": {{
    "{LINUX_TARGET_X86_64}": {{
      "url": "https://github.com/FernandoX7/GitTurtle/releases/download/v{version}/{x64_name}",
      "signature_url": "https://github.com/FernandoX7/GitTurtle/releases/download/v{version}/{x64_name}.minisig",
      "size": {x64_size},
      "sha256": "{x64_sha}"
    }},
    "{LINUX_TARGET_AARCH64}": {{
      "url": "https://github.com/FernandoX7/GitTurtle/releases/download/v{version}/{arm_name}",
      "signature_url": "https://github.com/FernandoX7/GitTurtle/releases/download/v{version}/{arm_name}.minisig",
      "size": {arm64_size},
      "sha256": "{arm64_sha}"
    }}
  }}
}}"#
    )
    .into_bytes()
}

// ---------------------------------------------------------------------------
// Tarball & ELF64 builder helpers
// ---------------------------------------------------------------------------

struct TarBuilder {
    raw: Vec<u8>,
}

impl TarBuilder {
    fn new() -> Self {
        Self { raw: Vec::new() }
    }

    fn write_header(
        &mut self,
        name: &str,
        prefix: &str,
        mode: u32,
        size: u64,
        typeflag: u8,
        ustar: bool,
    ) {
        let mut h = [0u8; 512];
        let nb = name.as_bytes();
        assert!(nb.len() <= 100);
        h[..nb.len()].copy_from_slice(nb);
        write!(&mut h[100..107], "{mode:07o}").unwrap();
        h[107] = 0;
        write!(&mut h[108..115], "{:07o}", 0).unwrap();
        write!(&mut h[116..123], "{:07o}", 0).unwrap();
        write!(&mut h[124..135], "{size:011o}").unwrap();
        h[135] = 0;
        write!(&mut h[136..147], "{:011o}", 1_700_000_000u64).unwrap();
        h[148..156].fill(b' ');
        h[156] = typeflag;
        if ustar {
            h[257..263].copy_from_slice(b"ustar\0");
            h[263..265].copy_from_slice(b"00");
            let pb = prefix.as_bytes();
            assert!(pb.len() <= 155);
            h[345..345 + pb.len()].copy_from_slice(pb);
        }
        let cksum: u32 = h.iter().map(|&b| u32::from(b)).sum();
        write!(&mut h[148..154], "{cksum:06o}").unwrap();
        h[154] = 0;
        h[155] = b' ';
        self.raw.extend_from_slice(&h);
    }

    fn add_payload(&mut self, data: &[u8]) {
        self.raw.extend_from_slice(data);
        let rem = data.len() % 512;
        if rem != 0 {
            self.raw.resize(self.raw.len() + (512 - rem), 0);
        }
    }

    fn add_dir(&mut self, path: &str, mode: u32) {
        self.write_header(path, "", mode, 0, b'5', true);
    }

    fn add_file(&mut self, path: &str, mode: u32, data: &[u8]) {
        if path.len() <= 100 {
            self.write_header(path, "", mode, data.len() as u64, b'0', true);
        } else {
            self.add_gnu_longname(path);
            self.write_header(&path[..99], "", mode, data.len() as u64, b'0', false);
        }
        self.add_payload(data);
    }

    fn add_gnu_longname(&mut self, long_path: &str) {
        let mut payload = long_path.as_bytes().to_vec();
        payload.push(0);
        self.write_header(
            "././@LongLink",
            "",
            0o644,
            payload.len() as u64,
            b'L',
            false,
        );
        self.add_payload(&payload);
    }

    fn add_ustar_split_file(&mut self, prefix: &str, name: &str, mode: u32, data: &[u8]) {
        self.write_header(name, prefix, mode, data.len() as u64, b'0', true);
        self.add_payload(data);
    }

    fn add_raw_entry(&mut self, path: &str, mode: u32, typeflag: u8, data: &[u8]) {
        self.write_header(path, "", mode, data.len() as u64, typeflag, true);
        self.add_payload(data);
    }

    fn finish_gz(mut self) -> Vec<u8> {
        self.raw.resize(self.raw.len() + 1024, 0);
        let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
        enc.write_all(&self.raw).unwrap();
        enc.finish().unwrap()
    }
}

fn minimal_valid_bundle_gz(stem: &str, bin_bytes: &[u8], licenses: &[(&str, &[u8])]) -> Vec<u8> {
    let mut tb = TarBuilder::new();
    tb.add_dir(&format!("{stem}/"), 0o755);
    tb.add_dir(&format!("{stem}/bin/"), 0o755);
    tb.add_file(&format!("{stem}/bin/gitturtle"), 0o755, bin_bytes);
    tb.add_file(
        &format!("{stem}/build-info.json"),
        0o644,
        br#"{"version":"0.1.1"}"#,
    );
    tb.add_file(&format!("{stem}/README.md"), 0o644, b"# GitTurtle 0.1.1\n");
    tb.add_file(
        &format!("{stem}/install.py"),
        0o755,
        b"#!/usr/bin/env python3\n",
    );
    tb.add_file(&format!("{stem}/package_identity.py"), 0o644, b"# helper\n");
    tb.add_file(&format!("{stem}/SHA256SUMS"), 0o644, b"");
    if !licenses.is_empty() {
        tb.add_dir(&format!("{stem}/licenses/"), 0o755);
        for &(rel, body) in licenses {
            tb.add_file(&format!("{stem}/licenses/{rel}"), 0o644, body);
        }
    }
    tb.add_file(
        &format!("{stem}/icons/app-icon.png"),
        0o644,
        b"PNG-NEW-ROOT",
    );
    tb.add_file(
        &format!("{stem}/icons/hicolor/64x64/apps/{APPLICATION_ID}.png"),
        0o644,
        b"PNG-NEW-64",
    );
    tb.finish_gz()
}

fn build_elf64(
    e_type: u16,
    e_machine: u16,
    interp: Option<&[u8]>,
    dyn_tags: &[(i64, u64)],
) -> Vec<u8> {
    let phnum = u16::from(interp.is_some()) + u16::from(!dyn_tags.is_empty());
    let phoff = 64u64;
    let mut data_off = phoff + u64::from(phnum) * 56;
    let mut phdrs = Vec::new();
    let mut body = Vec::new();

    if let Some(interp_bytes) = interp {
        let mut ph = [0u8; 56];
        ph[0..4].copy_from_slice(&3u32.to_le_bytes()); // PT_INTERP
        ph[8..16].copy_from_slice(&data_off.to_le_bytes());
        ph[32..40].copy_from_slice(&(interp_bytes.len() as u64).to_le_bytes());
        phdrs.extend_from_slice(&ph);
        body.extend_from_slice(interp_bytes);
        data_off += interp_bytes.len() as u64;
    }

    if !dyn_tags.is_empty() {
        let dyn_size = (dyn_tags.len() * 16) as u64;
        let mut ph = [0u8; 56];
        ph[0..4].copy_from_slice(&2u32.to_le_bytes()); // PT_DYNAMIC
        ph[8..16].copy_from_slice(&data_off.to_le_bytes());
        ph[32..40].copy_from_slice(&dyn_size.to_le_bytes());
        phdrs.extend_from_slice(&ph);
        for &(tag, val) in dyn_tags {
            body.extend_from_slice(&tag.to_le_bytes());
            body.extend_from_slice(&val.to_le_bytes());
        }
    }

    let mut ehdr = [0u8; 64];
    ehdr[0..4].copy_from_slice(b"\x7fELF");
    ehdr[4] = 2; // ELFCLASS64
    ehdr[5] = 1; // ELFDATA2LSB
    ehdr[6] = 1; // EV_CURRENT
    ehdr[16..18].copy_from_slice(&e_type.to_le_bytes());
    ehdr[18..20].copy_from_slice(&e_machine.to_le_bytes());
    ehdr[20..24].copy_from_slice(&1u32.to_le_bytes());
    ehdr[32..40].copy_from_slice(&phoff.to_le_bytes());
    ehdr[54..56].copy_from_slice(&56u16.to_le_bytes());
    ehdr[56..58].copy_from_slice(&phnum.to_le_bytes());

    let mut out = Vec::with_capacity(64 + phdrs.len() + body.len());
    out.extend_from_slice(&ehdr);
    out.extend_from_slice(&phdrs);
    out.extend_from_slice(&body);
    out
}

struct MapTransport {
    entries: BTreeMap<String, Vec<u8>>,
}

impl HttpTransport for MapTransport {
    fn fetch_bytes(
        &self,
        url: &str,
        _kind: RequestKind,
        max_bytes: usize,
        _timeout_secs: u64,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, UpdaterError> {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(UpdaterError::Cancelled);
        }
        let Some(bytes) = self.entries.get(url) else {
            return Err(UpdaterError::HttpStatus(404));
        };
        if bytes.len() > max_bytes {
            return Err(UpdaterError::SizeCapExceeded("mock fetch exceeded cap"));
        }
        Ok(bytes.clone())
    }

    fn download_to_file(
        &self,
        url: &str,
        _kind: RequestKind,
        dest: &mut std::fs::File,
        expected_size: u64,
        _timeout_secs: u64,
        cancel: &AtomicBool,
        on_progress: Option<ProgressCallback<'_>>,
    ) -> Result<u64, UpdaterError> {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(UpdaterError::Cancelled);
        }
        let Some(bytes) = self.entries.get(url) else {
            return Err(UpdaterError::HttpStatus(404));
        };
        if bytes.len() as u64 > expected_size {
            return Err(UpdaterError::SizeCapExceeded("mock download exceeded cap"));
        }
        dest.write_all(bytes).unwrap();
        if let Some(cb) = on_progress {
            cb(bytes.len() as u64, Some(expected_size));
        }
        Ok(bytes.len() as u64)
    }
}

/// Returns a canonicalized temporary root under a directory whose ancestors pass
/// `walk_dir_nofollow` (macOS `/var` -> `/private/var`; Linux skips `/tmp` sticky `0o1777`
/// and avoids leaving `.local` group-writable under `umask 0002`).
fn canonical_test_root() -> tempfile::TempDir {
    let local_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.local");
    let preferred = local_dir.join("tmp-updater-tests");
    let _ = std::fs::create_dir_all(&preferred);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let euid = rustix::process::geteuid().as_raw();
        if let Ok(meta) = std::fs::symlink_metadata(&local_dir)
            && meta.file_type().is_dir()
            && meta.uid() == euid
            && (meta.mode() & 0o022) != 0
        {
            let _ = std::fs::set_permissions(
                &local_dir,
                std::fs::Permissions::from_mode(meta.mode() & 0o7777 & !0o022),
            );
        }
        let _ = std::fs::set_permissions(&preferred, std::fs::Permissions::from_mode(0o700));
    }
    let mut canonical = preferred.canonicalize().unwrap();
    #[cfg(unix)]
    {
        let euid = rustix::process::geteuid().as_raw();
        if walk_dir_nofollow(&canonical, &canonical, euid).is_err()
            && let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR")
            && let Ok(rt_canon) = PathBuf::from(runtime_dir).canonicalize()
            && let Ok((rt_fd, _)) = walk_dir_nofollow(&rt_canon, &rt_canon, euid)
            && let Ok(vfs) = rustix::fs::fstatvfs(&rt_fd)
        {
            #[cfg(target_os = "linux")]
            let forbidden =
                rustix::fs::StatVfsMountFlags::RDONLY | rustix::fs::StatVfsMountFlags::NOEXEC;
            #[cfg(not(target_os = "linux"))]
            let forbidden = rustix::fs::StatVfsMountFlags::RDONLY;
            if !vfs.f_flag.intersects(forbidden) {
                canonical = rt_canon;
            }
        }
    }
    let dir = tempfile::Builder::new()
        .prefix("gt-upd-")
        .tempdir_in(&canonical)
        .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    dir
}

// ---------------------------------------------------------------------------
// Keyring & Config Sync Tests
// ---------------------------------------------------------------------------

#[test]
fn compiled_constants_match_updater_config_json_verbatim() {
    let config_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/release/updater-config.json");
    let raw = std::fs::read(&config_path).expect("read updater-config.json");
    let root = parse_unique_json_object(&raw, 64 * 1024).unwrap();
    assert_eq!(root["application"].as_str(), Some(APPLICATION_ID));
    assert_eq!(root["channel"].as_str(), Some(CHANNEL_STABLE));

    let macos = root["macos"].as_object().unwrap();
    assert_eq!(macos["feed_url"].as_str(), Some(MACOS_FEED_URL));
    assert_eq!(
        macos["release_notes_base_url"].as_str(),
        Some(MACOS_RELEASE_NOTES_BASE_URL)
    );
    assert_eq!(
        macos["sparkle_public_ed_key"].as_str(),
        Some(SPARKLE_PUBLIC_ED_KEY)
    );
    assert!(validate_sparkle_public_ed_key(SPARKLE_PUBLIC_ED_KEY).is_ok());
    assert!(validate_sparkle_public_ed_key("").is_err());
    assert!(
        validate_sparkle_public_ed_key("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=").is_err()
    );
    assert!(validate_sparkle_public_ed_key(&format!(" {SPARKLE_PUBLIC_ED_KEY}")).is_err());
    assert!(
        validate_sparkle_public_ed_key("ldamx0FsY3OaZxMIaKDoR5En/svdTGeh222pGGECpxN=").is_err()
    );
    assert!(validate_sparkle_public_ed_key("AAAA").is_err());

    let linux = root["linux"].as_object().unwrap();
    assert_eq!(linux["manifest_url"].as_str(), Some(LINUX_MANIFEST_URL));
    assert_eq!(
        linux["manifest_signature_url"].as_str(),
        Some(LINUX_MANIFEST_SIG_URL)
    );
    let keys: Vec<&str> = linux["minisign_public_keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(keys.as_slice(), TRUSTED_PUBLIC_KEYS);

    let ring = KeyRing::production().unwrap();
    assert_eq!(ring.len(), 1);
    assert!(!ring.is_empty());
    let key = ring
        .lookup([0xDA, 0x17, 0x18, 0x30, 0x00, 0x41, 0x98, 0x91])
        .unwrap();
    assert_eq!(key.key_id_hex(), "91984100301817DA");
    let pub_sha = encode_hex_lower(&Sha256::digest(key.public_key_bytes()));
    assert_eq!(
        pub_sha,
        "77443864dbffa824ccdca17bdef91e12be705df53a103bd5e0c2f58bf28f19b5"
    );
}

#[test]
fn keyring_rejects_empty_malformed_non_canonical_and_duplicate_keynums() {
    assert!(matches!(
        KeyRing::from_base64_keys(&[]),
        Err(UpdaterError::InvalidKeyRing(_))
    ));
    let k1 = test_key_l1();
    let k1_b64 = k1.public_key_b64();
    assert!(matches!(
        KeyRing::from_base64_keys(&[&k1_b64, &k1_b64]),
        Err(UpdaterError::InvalidKeyRing(_))
    ));
    // Distinct seed sharing the exact same keynum must still be rejected.
    let same_id = TestKeyPair::from_seed(k1.keynum, [42u8; 32]).public_key_b64();
    assert!(matches!(
        KeyRing::from_base64_keys(&[&k1_b64, &same_id]),
        Err(UpdaterError::InvalidKeyRing(_))
    ));
    // Wrong algorithm prefix (`ED` instead of `Ed`).
    let mut bad = [0u8; 42];
    bad[0..2].copy_from_slice(b"ED");
    bad[10] = 1;
    let bad_b64 = encode_b64(&bad);
    assert!(matches!(
        KeyRing::from_base64_keys(&[&bad_b64]),
        Err(UpdaterError::InvalidKeyRing(_))
    ));
    // Leading whitespace rejected.
    let ws = format!(" {k1_b64}");
    assert!(matches!(
        KeyRing::from_base64_keys(&[&ws]),
        Err(UpdaterError::InvalidKeyRing(_))
    ));
}

#[test]
fn minisign_verification_dual_key_rotation_and_negative_cases() {
    let l1 = test_key_l1();
    let l2 = test_key_l2();
    let l1_pub = l1.public_key_b64();
    let l2_pub = l2.public_key_b64();
    let ring = KeyRing::from_base64_keys(&[&l1_pub, &l2_pub]).unwrap();
    let ring_l1_only = KeyRing::from_base64_keys(&[&l1_pub]).unwrap();

    let payload = b"hello signed gitturtle release payload";
    let comment = "app=com.gitturtle.GitTurtle kind=manifest channel=stable version=0.1.1 build=2 rev=0123456789abcdef0123456789abcdef01234567";

    let sig1 = l1.sign_prehashed(payload, comment, "SECRET_UNTRUSTED_COMMENT_DO_NOT_LEAK");
    let sig2 = l2.sign_prehashed(payload, comment, "key 2 signature");

    assert_eq!(
        verify_bytes_with_comment(&ring, payload, &sig1, comment).unwrap(),
        l1.keynum
    );
    assert_eq!(
        verify_bytes_with_comment(&ring, payload, &sig2, comment).unwrap(),
        l2.keynum
    );

    // Optional absence of trailing LF is permitted.
    let no_trailing = &sig1[..sig1.len() - 1];
    assert_eq!(
        verify_bytes_with_comment(&ring, payload, no_trailing, comment).unwrap(),
        l1.keynum
    );

    // Double trailing LF (5 lines) rejected.
    let mut double_lf = sig1.clone();
    double_lf.push(b'\n');
    assert!(matches!(
        ParsedSignature::decode_strict(&double_lf),
        Err(UpdaterError::InvalidSignature(_))
    ));

    // CRLF rejected.
    let crlf = String::from_utf8(sig1.clone())
        .unwrap()
        .replace('\n', "\r\n");
    assert!(matches!(
        ParsedSignature::decode_strict(crlf.as_bytes()),
        Err(UpdaterError::InvalidSignature(_))
    ));

    // Non-LF Unicode/C0 line separators rejected.
    for sep in [
        '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{0085}', '\u{2028}', '\u{2029}',
    ] {
        let mut s = String::from_utf8(sig1.clone()).unwrap();
        s.insert(20, sep);
        assert!(matches!(
            ParsedSignature::decode_strict(s.as_bytes()),
            Err(UpdaterError::InvalidSignature(_))
        ));
    }

    // Legacy `Ed` signature rejected with `LegacySignatureRejected`.
    let legacy = l1.sign_legacy(payload, comment, "legacy");
    assert_eq!(
        verify_bytes_with_comment(&ring, payload, &legacy, comment),
        Err(UpdaterError::LegacySignatureRejected)
    );

    // Wrong key rejected.
    assert_eq!(
        verify_bytes_with_comment(&ring_l1_only, payload, &sig2, comment),
        Err(UpdaterError::KeyMismatch)
    );

    // Tampered payload rejected.
    let mut tampered = payload.to_vec();
    tampered[0] ^= 0xFF;
    assert!(matches!(
        verify_bytes_with_comment(&ring, &tampered, &sig1, comment),
        Err(UpdaterError::InvalidSignature(_))
    ));

    // Modified trusted comment without re-signing fails Ed25519 FIRST (not TrustedCommentMismatch).
    let tampered_comment = String::from_utf8(sig1.clone())
        .unwrap()
        .replace("build=2", "build=3");
    assert!(matches!(
        verify_bytes_with_comment(&ring, payload, tampered_comment.as_bytes(), comment),
        Err(UpdaterError::InvalidSignature(_))
    ));

    // Re-signed with extra/duplicate trusted comment fails exact byte equality check.
    let extra_comment = format!("{comment} extra=1");
    let sig_extra = l1.sign_prehashed(payload, &extra_comment, "extra");
    assert_eq!(
        verify_bytes_with_comment(&ring, payload, &sig_extra, comment),
        Err(UpdaterError::TrustedCommentMismatch)
    );

    // Size cap (> 4 KiB) rejected.
    let huge_sig = vec![b'a'; MAX_MINISIG_BYTES + 1];
    assert!(matches!(
        ParsedSignature::decode_strict(&huge_sig),
        Err(UpdaterError::SizeCapExceeded(_))
    ));

    // Debug output of ParsedSignature never contains untrusted comment.
    let parsed = ParsedSignature::decode_strict(&sig1).unwrap();
    assert!(!format!("{parsed:?}").contains("SECRET_UNTRUSTED_COMMENT_DO_NOT_LEAK"));

    // Streaming verifier enforces same keynum + SHA-256 + trusted comment.
    let sha_hex = encode_hex_lower(&Sha256::digest(payload));
    let mut stream = VerifiedStream::new(&ring, &parsed, Some(l1.keynum)).unwrap();
    stream.update(&payload[..10]);
    stream.update(&payload[10..]);
    assert_eq!(stream.bytes_hashed(), payload.len() as u64);
    assert_eq!(stream.finalize(&sha_hex, comment).unwrap(), l1.keynum);

    assert!(matches!(
        VerifiedStream::new(&ring, &parsed, Some(l2.keynum)),
        Err(UpdaterError::KeyMismatch)
    ));
}

#[test]
fn blake2b_rfc7693_empty_and_abc_vectors() {
    let empty = encode_hex_lower(&crate::test_signer::blake2b_512(b""));
    assert_eq!(
        empty,
        "786a02f742015903c6c6fd852552d272912f4740e15847618a86e217f71f5419d25e1031afee585313896444934eb04b903a685b1448b755d56f701afe9be2ce"
    );
    let abc = encode_hex_lower(&crate::test_signer::blake2b_512(b"abc"));
    assert_eq!(
        abc,
        "ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923"
    );
}

// ---------------------------------------------------------------------------
// Manifest & Duplicate JSON Key Tests
// ---------------------------------------------------------------------------

#[test]
fn manifest_verify_before_parse_and_strict_schema_checks() {
    let l1 = test_key_l1();
    let l1_pub = l1.public_key_b64();
    let ring = KeyRing::from_base64_keys(&[&l1_pub]).unwrap();

    let raw = sample_manifest_json(
        "0.1.1",
        2,
        TEST_REV,
        "2026-12-15T18:00:00Z",
        "Fixes history scrolling and memory usage.",
        1_024,
        TEST_SHA,
        2_048,
        TEST_SHA,
    );
    let parsed = parse_linux_manifest_strict(&raw).unwrap();
    assert_eq!(
        parsed.canonical_manifest_comment(),
        format!(
            "app={APPLICATION_ID} kind=manifest channel=stable version=0.1.1 build=2 rev={TEST_REV}"
        )
    );
    let x64 = parsed.target_asset(LINUX_TARGET_X86_64).unwrap();
    assert_eq!(
        parsed.canonical_archive_comment(LINUX_TARGET_X86_64, x64),
        format!(
            "app={APPLICATION_ID} kind=archive channel=stable target={LINUX_TARGET_X86_64} version=0.1.1 build=2 rev={TEST_REV} sha256={TEST_SHA} size=1024"
        )
    );

    let sig = l1.sign_prehashed(&raw, &parsed.canonical_manifest_comment(), "manifest");
    let (verified, keynum) = verify_and_parse_manifest(&ring, &raw, &sig).unwrap();
    assert_eq!(verified, parsed);
    assert_eq!(keynum, l1.keynum);

    // Invalid JSON with invalid signature MUST return InvalidSignature (verify BEFORE parse!).
    let garbage = b"not json at all {{{";
    assert!(matches!(
        verify_and_parse_manifest(&ring, garbage, &sig),
        Err(UpdaterError::InvalidSignature(_))
    ));

    // Duplicate root key (including Unicode-escaped key).
    let text = String::from_utf8(raw.clone()).unwrap();
    let dup_root = text.replace(r#""build": 2,"#, r#""build": 2, "build": 3,"#);
    assert_eq!(
        parse_linux_manifest_strict(dup_root.as_bytes()),
        Err(UpdaterError::DuplicateJsonKey)
    );
    let dup_escaped = text.replace(r#""build": 2,"#, r#""build": 2, "\u0062uild": 3,"#);
    assert_eq!(
        parse_linux_manifest_strict(dup_escaped.as_bytes()),
        Err(UpdaterError::DuplicateJsonKey)
    );

    // Duplicate target key.
    let x64_name = expected_linux_archive_name("0.1.1", TEST_REV, LINUX_TARGET_X86_64).unwrap();
    let dup_targets = format!(
        r#"{{
  "schema_version": 1,
  "application": "{APPLICATION_ID}",
  "channel": "stable",
  "published_at": "2026-12-15T18:00:00Z",
  "version": "0.1.1",
  "build": 2,
  "source_revision": "{TEST_REV}",
  "release_notes_url": "https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.1",
  "summary": "ok",
  "targets": {{
    "{LINUX_TARGET_X86_64}": {{
      "url": "https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/{x64_name}",
      "signature_url": "https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/{x64_name}.minisig",
      "size": 100,
      "sha256": "{TEST_SHA}"
    }},
    "{LINUX_TARGET_X86_64}": {{
      "url": "https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/{x64_name}",
      "signature_url": "https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/{x64_name}.minisig",
      "size": 200,
      "sha256": "{TEST_SHA}"
    }}
  }}
}}"#
    );
    assert_eq!(
        parse_linux_manifest_strict(dup_targets.as_bytes()),
        Err(UpdaterError::DuplicateJsonKey)
    );

    // Duplicate key inside target asset.
    let dup_asset = text.replacen(r#""size": 1024,"#, r#""size": 1024, "size": 2048,"#, 1);
    assert_eq!(
        parse_linux_manifest_strict(dup_asset.as_bytes()),
        Err(UpdaterError::DuplicateJsonKey)
    );

    // Unknown root key rejected.
    let unknown_root = text.replace(r#""build": 2,"#, r#""build": 2, "extra": true,"#);
    assert!(matches!(
        parse_linux_manifest_strict(unknown_root.as_bytes()),
        Err(UpdaterError::InvalidManifest(_))
    ));

    // Float build number rejected (`2.0`).
    let float_build = text.replace(r#""build": 2,"#, r#""build": 2.0,"#);
    assert!(matches!(
        parse_linux_manifest_strict(float_build.as_bytes()),
        Err(UpdaterError::InvalidManifest(_))
    ));

    // Trailing JSON token rejected.
    let mut trailing = raw;
    trailing.extend_from_slice(b" {}");
    assert!(matches!(
        parse_linux_manifest_strict(&trailing),
        Err(UpdaterError::InvalidManifest(_))
    ));

    // Channel mismatch.
    let beta = text.replace(r#""channel": "stable""#, r#""channel": "beta""#);
    assert_eq!(
        parse_linux_manifest_strict(beta.as_bytes()),
        Err(UpdaterError::UnsupportedChannel)
    );

    // Release notes URL mismatch.
    let bad_notes = text.replace("tag/v0.1.1", "tag/v0.1.2");
    assert!(matches!(
        parse_linux_manifest_strict(bad_notes.as_bytes()),
        Err(UpdaterError::InvalidUrl(_))
    ));

    // Signature URL mismatch.
    let bad_sig_url = text.replacen(".tar.gz.minisig", ".tar.gz.sig", 1);
    assert!(matches!(
        parse_linux_manifest_strict(bad_sig_url.as_bytes()),
        Err(UpdaterError::InvalidManifest(_))
    ));

    // Summary bidi / C0 / C1 rejected.
    for bad_ch in [
        "\u{202E}", "\u{2066}", "\u{061C}", "\u{0085}", "\u{0007}", "\n",
    ] {
        assert!(matches!(
            validate_plain_summary(&format!("Release {bad_ch} note")),
            Err(UpdaterError::InvalidText(_))
        ));
    }
    assert!(matches!(
        validate_plain_summary("   "),
        Err(UpdaterError::InvalidText(_))
    ));
    assert!(matches!(
        validate_plain_summary(&"a".repeat(1025)),
        Err(UpdaterError::InvalidText(_))
    ));
    assert!(validate_plain_summary(&"a".repeat(1024)).is_ok());
}

// ---------------------------------------------------------------------------
// URL Allowlist & Redirect Tests
// ---------------------------------------------------------------------------

#[test]
fn url_allowlists_and_redirects_enforce_section_4() {
    assert!(validate_macos_appcast_url(MACOS_FEED_URL).is_ok());
    assert!(validate_linux_manifest_url(LINUX_MANIFEST_URL).is_ok());
    assert!(validate_linux_manifest_sig_url(LINUX_MANIFEST_SIG_URL).is_ok());
    assert!(
        validate_macos_release_notes_url(
            "https://gitturtle.com/updates/macos/notes/0.1.1.html",
            "0.1.1"
        )
        .is_ok()
    );
    assert!(
        validate_macos_info_url(
            "https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.1",
            "0.1.1"
        )
        .is_ok()
    );
    assert!(
        validate_macos_info_url(
            "https://gitturtle.com/updates/macos/notes/0.1.1.html",
            "0.1.1"
        )
        .is_ok()
    );
    assert!(
        validate_release_notes_page_url(
            "https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.1",
            "0.1.1"
        )
        .is_ok()
    );
    assert_eq!(
        validate_payload_initial_url(
            "https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/GitTurtle-0.1.1.tar.gz",
            "0.1.1"
        )
        .unwrap(),
        "GitTurtle-0.1.1.tar.gz"
    );

    // Payload CDN redirects (including explicit :443 and signed Azure SAS query with %2F).
    assert!(
        validate_payload_redirect_url(
            "https://objects.githubusercontent.com/github-production-release-asset/123?sig=ab%2Fcd%3D&sv=2018-11-09"
        )
        .is_ok()
    );
    assert!(
        validate_payload_redirect_url(
            "https://release-assets.githubusercontent.com:443/asset/456?token=xyz"
        )
        .is_ok()
    );

    // Rejected URLs.
    let bad_redirects = [
        "http://objects.githubusercontent.com/a",
        "HTTPS://objects.githubusercontent.com/a",
        "//objects.githubusercontent.com/a",
        "/relative/path",
        "https://OBJECTS.githubusercontent.com/a",
        "https://objects.githubusercontent.com./a",
        "https://user:pass@objects.githubusercontent.com/a",
        "https://objects.githubusercontent.com:/a",
        "https://objects.githubusercontent.com:0443/a",
        "https://objects.githubusercontent.com:8443/a",
        "https://127.0.0.1/a",
        "https://[::1]/a",
        "https://evil.example/a",
        "https://objects.githubusercontent.com/a//b",
        "https://objects.githubusercontent.com/a/../b",
        "https://objects.githubusercontent.com/a/./b",
        "https://objects.githubusercontent.com/a/%2e%2e/b",
        "https://objects.githubusercontent.com/a/%2F/b",
        "https://objects.githubusercontent.com/a/%5C/b",
        "https://objects.githubusercontent.com/a\\b",
        "https://objects.githubusercontent.com/a#frag",
        "https://objects.githubusercontent.com/a?x=1\n",
        "https://objects.githubusercontent.com/a?",
    ];
    for bad in bad_redirects {
        assert!(
            validate_payload_redirect_url(bad).is_err(),
            "expected rejection for {bad}"
        );
    }

    // Explicit port forbidden on canonical initial URLs.
    assert!(validate_linux_manifest_url("https://gitturtle.com:443/updates/linux.json").is_err());
    assert!(
        validate_payload_initial_url(
            "https://github.com:443/FernandoX7/GitTurtle/releases/download/v0.1.1/a.tar.gz",
            "0.1.1"
        )
        .is_err()
    );
    // Double dot inside asset filename forbidden.
    assert!(
        validate_payload_initial_url(
            "https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/a..b.tar.gz",
            "0.1.1"
        )
        .is_err()
    );
    // Length cap.
    let too_long = format!(
        "https://objects.githubusercontent.com/{}",
        "a".repeat(MAX_URL_BYTES)
    );
    assert!(validate_payload_redirect_url(&too_long).is_err());

    // Feeds NEVER allow redirects (even same-host or to payload CDN).
    for kind in [
        RequestKind::MacosAppcast,
        RequestKind::MacosReleaseNotes,
        RequestKind::LinuxManifest,
        RequestKind::LinuxManifestSignature,
        RequestKind::ReleaseNotesPage,
    ] {
        assert!(matches!(
            validate_redirect(kind, "https://objects.githubusercontent.com/a"),
            Err(UpdaterError::RedirectDisallowed(_))
        ));
        assert!(matches!(
            validate_redirect(kind, LINUX_MANIFEST_URL),
            Err(UpdaterError::RedirectDisallowed(_))
        ));
    }
}

// ---------------------------------------------------------------------------
// Version, Anti-Rollback, RFC 3339, macOS Candidate, State Machine Tests
// ---------------------------------------------------------------------------

#[test]
fn version_anti_rollback_and_macos_candidate_checks() {
    assert_eq!(SemVer::parse_strict("0.1.0").unwrap().to_string(), "0.1.0");
    for bad in [
        "",
        "01.0.0",
        "1.02.0",
        "1.0",
        "1.0.0.0",
        "1.0.0-beta.1",
        "1.0.0+1",
        " 1.0.0",
    ] {
        assert!(SemVer::parse_strict(bad).is_err(), "bad semver: {bad}");
    }

    assert_eq!(parse_build_number_str("1").unwrap(), 1);
    assert_eq!(
        parse_build_number_str("9999999999999999999").unwrap(),
        MAX_BUILD_NUMBER
    );
    for bad in ["", "0", "01", "-1", "10000000000000000000", "1a"] {
        assert!(parse_build_number_str(bad).is_err(), "bad build: {bad}");
    }

    let v1 = SemVer::parse_strict("0.1.0").unwrap();
    let v2 = SemVer::parse_strict("0.1.1").unwrap();
    assert!(check_candidate_upgrade(v1, 1, 1, v2, 2).is_ok());
    assert!(matches!(
        check_candidate_upgrade(v1, 2, 2, v2, 2),
        Err(UpdaterError::RollbackRejected(_))
    ));
    assert!(matches!(
        check_candidate_upgrade(v1, 2, 2, v2, 1),
        Err(UpdaterError::RollbackRejected(_))
    ));
    assert!(matches!(
        check_candidate_upgrade(v1, 1, 5, v2, 5),
        Err(UpdaterError::RollbackRejected(_))
    ));
    assert!(matches!(
        check_candidate_upgrade(v2, 1, 1, v2, 2),
        Err(UpdaterError::RollbackRejected(_))
    ));
    assert!(matches!(
        check_candidate_upgrade(v2, 1, 1, v1, 2),
        Err(UpdaterError::RollbackRejected(_))
    ));

    let installed = InstalledIdentity {
        version: "0.1.0".to_owned(),
        build: 1,
        source_revision: TEST_REV.to_owned(),
        target: "aarch64-apple-darwin".to_owned(),
        build_unix_seconds: Some(1_797_357_600),
    };
    let deltas = [(
        "https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/GitTurtle-0.1.1-from-0.1.0.delta",
        1024u64,
    )];
    let candidate = MacosCandidate {
        version_string: "2",
        display_version_string: "0.1.1",
        file_url: Some(
            "https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/GitTurtle-0.1.1.zip",
        ),
        content_length: 2048,
        is_delta: false,
        deltas: &deltas,
        release_notes_url: Some("https://gitturtle.com/updates/macos/notes/0.1.1.html"),
        info_url: Some("https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.1"),
        full_release_notes_url: Some("https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.1"),
        channel: None,
    };
    assert_eq!(
        validate_macos_update_candidate(&installed, 1, &candidate).unwrap(),
        (v2, 2)
    );

    let mut bad_chan = candidate;
    bad_chan.channel = Some("beta");
    assert_eq!(
        validate_macos_update_candidate(&installed, 1, &bad_chan),
        Err(UpdaterError::UnsupportedChannel)
    );

    let mut huge_zip = candidate;
    huge_zip.content_length = MAX_ARCHIVE_BYTES + 1;
    assert!(matches!(
        validate_macos_update_candidate(&installed, 1, &huge_zip),
        Err(UpdaterError::SizeCapExceeded(_))
    ));

    let huge_delta = [(deltas[0].0, MAX_DELTA_BYTES + 1)];
    let mut bad_delta = candidate;
    bad_delta.deltas = &huge_delta;
    assert!(matches!(
        validate_macos_update_candidate(&installed, 1, &bad_delta),
        Err(UpdaterError::SizeCapExceeded(_))
    ));

    // Direct delta SUAppcastItem selected by Sparkle (`isDeltaUpdate == YES`) enforces 64 MiB cap
    // and rejects nested delta declarations.
    let valid_direct_delta = MacosCandidate {
        file_url: Some(deltas[0].0),
        content_length: MAX_DELTA_BYTES,
        is_delta: true,
        deltas: &[],
        ..candidate
    };
    assert_eq!(
        validate_macos_update_candidate(&installed, 1, &valid_direct_delta).unwrap(),
        (v2, 2)
    );
    let oversized_direct_delta = MacosCandidate {
        content_length: MAX_DELTA_BYTES + 1,
        ..valid_direct_delta
    };
    assert!(matches!(
        validate_macos_update_candidate(&installed, 1, &oversized_direct_delta),
        Err(UpdaterError::SizeCapExceeded(_))
    ));
    let nested_direct_delta = MacosCandidate {
        deltas: &deltas,
        ..valid_direct_delta
    };
    assert!(matches!(
        validate_macos_update_candidate(&installed, 1, &nested_direct_delta),
        Err(UpdaterError::InvalidManifest(_))
    ));

    // RFC 3339 leap-year validation & epoch check.
    assert_eq!(parse_rfc3339_utc_unix("1970-01-01T00:00:00Z").unwrap(), 0);
    assert_eq!(
        parse_rfc3339_utc_unix("2024-02-29T12:30:45Z").unwrap(),
        1_709_209_845
    );
    assert!(parse_rfc3339_utc_unix("2000-02-29T00:00:00Z").is_ok());
    assert!(parse_rfc3339_utc_unix("1900-02-29T00:00:00Z").is_err());
    assert!(parse_rfc3339_utc_unix("2025-02-29T00:00:00Z").is_err());
    assert!(parse_rfc3339_utc_unix("2026-12-15T24:00:00Z").is_err());
    assert!(parse_rfc3339_utc_unix("2026-12-15T18:00:60Z").is_err());
    assert!(parse_rfc3339_utc_unix("2026-12-15T18:00:00+00:00").is_err());

    assert!(is_manifest_older_than_build(100, Some(200)));
    assert!(!is_manifest_older_than_build(200, Some(200)));
    assert!(!is_manifest_older_than_build(100, None));
}

#[test]
fn state_machine_discards_stale_generations() {
    let mut sm = StateMachine::new();
    assert_eq!(*sm.state(), UpdaterState::Idle);
    assert_eq!(sm.generation(), 0);

    let g1 = sm.begin_check();
    assert_eq!(g1, 1);
    assert!(sm.state().is_busy());

    let g2 = sm.begin_check();
    assert_eq!(g2, 2);
    assert!(!sm.apply(
        g1,
        UpdaterState::UpToDate {
            checked_at_unix: Some(1),
            stale_feed_note: None,
        }
    ));
    assert_eq!(*sm.state(), UpdaterState::Checking);

    let avail = AvailableUpdate {
        version: "0.1.1".to_owned(),
        build: 2,
        published_at: "2026-12-15T18:00:00Z".to_owned(),
        summary: "Summary".to_owned(),
        release_notes_url: "https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.1".to_owned(),
        archive_size: Some(4096),
        stale_feed_note: None,
    };
    assert!(sm.apply(g2, UpdaterState::Available(avail)));
    assert!(!sm.state().is_busy());

    let g3 = sm.cancel();
    assert_eq!(g3, 3);
    assert_eq!(*sm.state(), UpdaterState::Idle);
    assert!(!sm.apply(
        g2,
        UpdaterState::Error {
            message: "stale".to_owned()
        }
    ));

    sm.reset_idle();
    assert!(!sm.apply(
        g3,
        UpdaterState::Error {
            message: "stale".to_owned()
        }
    ));
}

// ---------------------------------------------------------------------------
// HTTP Header Dump & Mock Curl Transport Tests
// ---------------------------------------------------------------------------

#[test]
fn parse_http_headers_handles_interim_1xx_and_rejects_bad_headers() {
    let with_1xx = b"HTTP/1.1 100 Continue\r\n\r\nHTTP/2 200\r\ncontent-length: 42\r\n\r\n";
    let head = parse_http_headers(with_1xx).unwrap();
    assert_eq!(head.status, 200);
    assert_eq!(head.content_length, Some(42));
    assert_eq!(head.location, None);

    let dup_loc = b"HTTP/1.1 302 Found\r\nLocation: https://objects.githubusercontent.com/a\r\nlocation: https://objects.githubusercontent.com/b\r\n\r\n";
    assert!(matches!(
        parse_http_headers(dup_loc),
        Err(UpdaterError::RedirectDisallowed(_))
    ));

    let extra_block = b"HTTP/1.1 200 OK\r\n\r\nHTTP/1.1 200 OK\r\n\r\n";
    assert!(matches!(
        parse_http_headers(extra_block),
        Err(UpdaterError::TransportFailed(_))
    ));

    let folded = b"HTTP/1.1 200 OK\r\nX-Test: a\r\n continued\r\n\r\n";
    assert!(matches!(
        parse_http_headers(folded),
        Err(UpdaterError::TransportFailed(_))
    ));

    let huge = vec![b'X'; MAX_HEADER_DUMP_BYTES + 1];
    assert!(matches!(
        parse_http_headers(&huge),
        Err(UpdaterError::SizeCapExceeded(_))
    ));

    // Proxy normalization checks.
    assert_eq!(
        normalize_proxy_url("HTTPS://proxy.internal:8443"),
        Some("https://proxy.internal:8443".to_owned())
    );
    assert_eq!(
        normalize_proxy_url("http://user:pass@proxy.internal:3128"),
        Some("http://user:pass@proxy.internal:3128".to_owned())
    );
    assert_eq!(normalize_proxy_url("socks5://proxy:1080"), None);
    assert_eq!(normalize_proxy_url("http://proxy:3128\r\n"), None);
    assert_eq!(normalize_proxy_url("http://proxy:3128?q=1"), None);
    assert_eq!(
        normalize_no_proxy("localhost, .internal , 127.0.0.1/8"),
        Some("localhost,.internal,127.0.0.1/8".to_owned())
    );
    assert_eq!(normalize_no_proxy("bad;host"), None);
}

#[test]
fn mock_curl_verifies_fixed_args_env_clear_redirects_and_cap_plus_one() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = canonical_test_root();
    let args_log = tmp.path().join("args.txt");
    let env_log = tmp.path().join("env.txt");
    let mock = tmp.path().join("mock-curl.sh");

    let script = format!(
        r#"#!/bin/sh
set -eu
printf '%s\n' "$@" > "{args_log}"
env | sort > "{env_log}"
header_file=""
prev=""
last=""
for arg in "$@"; do
  if [ "$prev" = "-D" ]; then
    header_file="$arg"
  fi
  prev="$arg"
  last="$arg"
done
case "$last" in
  https://gitturtle.com/updates/linux.json)
    printf 'HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n' > "$header_file"
    printf 'hello'
    ;;
  https://gitturtle.com/updates/linux.json.minisig)
    printf 'HTTP/1.1 302 Found\r\nLocation: https://objects.githubusercontent.com/evil\r\n\r\n' > "$header_file"
    ;;
  https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/ok.tar.gz)
    printf 'HTTP/1.1 302 Found\r\nLocation: https://objects.githubusercontent.com/hop1?sig=a%%2Fb\r\n\r\n' > "$header_file"
    printf 'redirect body ignored'
    ;;
  https://objects.githubusercontent.com/hop1*)
    printf 'HTTP/2 200 OK\r\n\r\n' > "$header_file"
    printf 'PAYLOAD123'
    ;;
  https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/loop.tar.gz)
    printf 'HTTP/1.1 302 Found\r\nLocation: https://objects.githubusercontent.com/loop1\r\n\r\n' > "$header_file"
    ;;
  https://objects.githubusercontent.com/loop1)
    printf 'HTTP/1.1 302 Found\r\nLocation: https://objects.githubusercontent.com/loop2\r\n\r\n' > "$header_file"
    ;;
  https://objects.githubusercontent.com/loop2)
    printf 'HTTP/1.1 302 Found\r\nLocation: https://objects.githubusercontent.com/loop3\r\n\r\n' > "$header_file"
    ;;
  https://objects.githubusercontent.com/loop3)
    printf 'HTTP/1.1 302 Found\r\nLocation: https://objects.githubusercontent.com/loop4\r\n\r\n' > "$header_file"
    ;;
  https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/big.tar.gz)
    printf 'HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\n' > "$header_file"
    printf '12345678901234567890'
    ;;
  *)
    printf 'HTTP/1.1 404 Not Found\r\n\r\n' > "$header_file"
    ;;
esac
"#,
        args_log = args_log.display(),
        env_log = env_log.display(),
    );
    std::fs::write(&mock, script).unwrap();
    std::fs::set_permissions(&mock, std::fs::Permissions::from_mode(0o755)).unwrap();

    let transport = CurlTransport::with_binary(mock, "0.1.0".to_owned()).with_proxy_env(
        Some("https://proxy.example:8443".to_owned()),
        Some("localhost".to_owned()),
    );
    let cancel = AtomicBool::new(false);

    // 1. Direct fetch checks exact `-q` FIRST arg, `--proxy-tlsv1.2`, and cleared env.
    let data = transport
        .fetch_bytes(
            LINUX_MANIFEST_URL,
            RequestKind::LinuxManifest,
            64,
            10,
            &cancel,
        )
        .unwrap();
    assert_eq!(data, b"hello");

    let recorded_args: Vec<String> = std::fs::read_to_string(&args_log)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(recorded_args[0], "-q");
    assert_eq!(recorded_args[1], "-g");
    assert!(recorded_args.contains(&"--max-redirs".to_owned()));
    assert!(recorded_args.contains(&"--path-as-is".to_owned()));
    assert!(recorded_args.contains(&"--suppress-connect-headers".to_owned()));
    assert!(recorded_args.contains(&"--proxy-tlsv1.2".to_owned()));
    assert!(recorded_args.contains(&"--no-netrc".to_owned()));
    assert!(recorded_args.contains(&"--tlsv1.2".to_owned()));
    assert!(!recorded_args.contains(&"-L".to_owned()));
    assert!(!recorded_args.contains(&"--compressed".to_owned()));
    assert_eq!(recorded_args[recorded_args.len() - 2], "--");
    assert_eq!(recorded_args[recorded_args.len() - 1], LINUX_MANIFEST_URL);

    let env_text = std::fs::read_to_string(&env_log).unwrap();
    assert!(env_text.contains("LC_ALL=C\n"));
    assert!(env_text.contains("TZ=UTC\n"));
    assert!(env_text.contains("HTTPS_PROXY=https://proxy.example:8443\n"));
    assert!(env_text.contains("NO_PROXY=localhost\n"));
    assert!(!env_text.contains("HOME="));
    assert!(!env_text.contains("LD_PRELOAD="));
    assert!(!env_text.contains("GITHUB_TOKEN="));

    // 2. Feed redirect refused.
    assert!(matches!(
        transport.fetch_bytes(
            LINUX_MANIFEST_SIG_URL,
            RequestKind::LinuxManifestSignature,
            4096,
            10,
            &cancel,
        ),
        Err(UpdaterError::RedirectDisallowed(_))
    ));

    // 3. Payload redirect allowed & 302 body discarded before final 200 payload.
    let dest_path = tmp.path().join("payload.bin");
    let mut dest = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .read(true)
        .write(true)
        .open(&dest_path)
        .unwrap();
    let n = transport
        .download_to_file(
            "https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/ok.tar.gz",
            RequestKind::PayloadInitial,
            &mut dest,
            10,
            10,
            &cancel,
            None,
        )
        .unwrap();
    assert_eq!(n, 10);
    assert_eq!(std::fs::read(&dest_path).unwrap(), b"PAYLOAD123");

    // 4. More than 3 redirects returns TooManyRedirects.
    assert_eq!(
        transport.fetch_bytes(
            "https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/loop.tar.gz",
            RequestKind::PayloadInitial,
            64,
            10,
            &cancel,
        ),
        Err(UpdaterError::TooManyRedirects)
    );

    // 5. Untruthful Content-Length exceeding cap+1 returns SizeCapExceeded.
    assert!(matches!(
        transport.fetch_bytes(
            LINUX_MANIFEST_URL,
            RequestKind::LinuxManifest,
            4,
            10,
            &cancel,
        ),
        Err(UpdaterError::SizeCapExceeded(_))
    ));
    assert!(matches!(
        transport.fetch_bytes(
            "https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/big.tar.gz",
            RequestKind::PayloadInitial,
            4,
            10,
            &cancel,
        ),
        Err(UpdaterError::SizeCapExceeded(_))
    ));
}

// ---------------------------------------------------------------------------
// 8-Tier Linux Install-Origin Matrix Tests
// ---------------------------------------------------------------------------

struct FakeProbe {
    exe: Option<Vec<u8>>,
    flatpak_info: bool,
    flatpak_id: bool,
    snap_env: bool,
    pacman: Option<String>,
    dpkg: Option<String>,
    apt_repo_configured: bool,
    uid: u32,
    euid: u32,
    gid: u32,
    egid: u32,
    parent_writable: bool,
    local: UserLocalCheck,
}

impl Default for FakeProbe {
    fn default() -> Self {
        Self {
            exe: Some(b"/home/alice/.local/bin/gitturtle".to_vec()),
            flatpak_info: false,
            flatpak_id: false,
            snap_env: false,
            pacman: None,
            dpkg: None,
            apt_repo_configured: false,
            uid: 1000,
            euid: 1000,
            gid: 1000,
            egid: 1000,
            parent_writable: true,
            local: UserLocalCheck {
                is_expected_path: true,
                binary_valid_and_owned: true,
                ancestors_valid: true,
                fs_writable_and_exec: true,
                inode_matches_proc_self: true,
            },
        }
    }
}

impl OriginProbe for FakeProbe {
    fn exe_path_bytes(&self) -> Option<Vec<u8>> {
        self.exe.clone()
    }
    fn flatpak_info_exists(&self) -> bool {
        self.flatpak_info
    }
    fn env_non_empty(&self, name: &str) -> bool {
        match name {
            "FLATPAK_ID" => self.flatpak_id,
            "SNAP" => self.snap_env,
            _ => false,
        }
    }
    fn query_pacman_owner(&self, _exe: &[u8]) -> Option<String> {
        self.pacman.clone()
    }
    fn query_dpkg_owner(&self, _exe: &[u8]) -> Option<String> {
        self.dpkg.clone()
    }
    fn has_gitturtle_apt_source(&self) -> bool {
        self.apt_repo_configured
    }
    fn uid(&self) -> u32 {
        self.uid
    }
    fn euid(&self) -> u32 {
        self.euid
    }
    fn gid(&self) -> u32 {
        self.gid
    }
    fn egid(&self) -> u32 {
        self.egid
    }
    fn parent_owned_and_writable(&self, _exe: &[u8]) -> bool {
        self.parent_writable
    }
    fn check_user_local(&self, _exe: &[u8]) -> UserLocalCheck {
        self.local
    }
}

#[test]
fn linux_origin_all_8_tiers_and_parsers() {
    // Tier 7 happy path.
    let base = FakeProbe::default();
    let origin = classify_with_probes(&base);
    assert_eq!(
        origin,
        InstallOrigin::UserLocal {
            executable: PathBuf::from("/home/alice/.local/bin/gitturtle")
        }
    );
    assert!(origin.can_self_update());

    // Tier 1: Flatpak (`/.flatpak-info`, `FLATPAK_ID` non-empty, `/app/`). Empty FLATPAK_ID stays false.
    let mut p = FakeProbe {
        flatpak_info: true,
        ..Default::default()
    };
    assert_eq!(classify_with_probes(&p), InstallOrigin::Flatpak);
    assert_eq!(
        InstallOrigin::Flatpak.update_command(),
        Some("flatpak update com.gitturtle.GitTurtle")
    );
    p.flatpak_info = false;
    p.flatpak_id = true;
    assert_eq!(classify_with_probes(&p), InstallOrigin::Flatpak);
    p.flatpak_id = false;
    p.exe = Some(b"/app/bin/gitturtle".to_vec());
    assert_eq!(classify_with_probes(&p), InstallOrigin::Flatpak);

    // Tier 2: Snap (`SNAP` env and `/snap/`).
    let p = FakeProbe {
        snap_env: true,
        ..Default::default()
    };
    assert_eq!(classify_with_probes(&p), InstallOrigin::Snap);
    let p = FakeProbe {
        exe: Some(b"/snap/gitturtle/current/bin/gitturtle".to_vec()),
        ..Default::default()
    };
    assert_eq!(classify_with_probes(&p), InstallOrigin::Snap);

    // Deleted executable refused.
    let p = FakeProbe {
        exe: Some(b"/home/alice/.local/bin/gitturtle (deleted)".to_vec()),
        ..Default::default()
    };
    assert!(matches!(
        classify_with_probes(&p),
        InstallOrigin::CustomOrDev { .. }
    ));
    assert!(!classify_with_probes(&p).can_self_update());

    // Tier 3: Nix.
    let p = FakeProbe {
        exe: Some(b"/nix/store/abc123-gitturtle/bin/gitturtle".to_vec()),
        ..Default::default()
    };
    assert_eq!(classify_with_probes(&p), InstallOrigin::Nix);

    // Tier 4: Pacman (`gitturtle-git`).
    let p = FakeProbe {
        pacman: Some("gitturtle-git".to_owned()),
        ..Default::default()
    };
    assert_eq!(
        classify_with_probes(&p),
        InstallOrigin::Pacman {
            package: "gitturtle-git".to_owned()
        }
    );

    // Tier 5: Dpkg (`gitturtle:amd64:`).
    assert_eq!(
        parse_dpkg_query_owner("gitturtle:amd64: /usr/bin/gitturtle\n"),
        Some("gitturtle".to_owned())
    );
    assert_eq!(
        parse_dpkg_query_owner("gitturtle-bin, other: /usr/bin/gitturtle\n"),
        Some("gitturtle-bin".to_owned())
    );
    assert_eq!(
        parse_dpkg_query_owner(
            "local diversion from: /usr/bin/gitturtle\nlocal diversion to: /usr/bin/gitturtle.distrib\ngitturtle:amd64: /usr/bin/gitturtle\n"
        ),
        Some("gitturtle".to_owned())
    );
    assert_eq!(
        parse_pacman_owner("gitturtle-git\n"),
        Some("gitturtle-git".to_owned())
    );
    assert_eq!(parse_pacman_owner("a\nb\n"), None);
    assert!(!is_valid_package_name("BadUpper"));
    assert!(!is_valid_package_name("pkg;rm"));
    assert_eq!(
        escape_dpkg_glob(b"/home/a*b?c[1]\\d"),
        b"/home/a\\*b\\?c\\[1\\]\\\\d"
    );
    let p = FakeProbe {
        dpkg: parse_dpkg_query_owner("gitturtle:amd64: /usr/bin/gitturtle\n"),
        apt_repo_configured: false,
        ..Default::default()
    };
    let standalone_dpkg = classify_with_probes(&p);
    assert_eq!(
        standalone_dpkg,
        InstallOrigin::Dpkg {
            package: "gitturtle".to_owned(),
            apt_repo_configured: false,
        }
    );
    assert_eq!(standalone_dpkg.update_command(), None);
    assert!(
        standalone_dpkg
            .guidance()
            .contains("https://gitturtle.com/install/ubuntu/")
    );

    let p_apt = FakeProbe {
        dpkg: parse_dpkg_query_owner("gitturtle:amd64: /usr/bin/gitturtle\n"),
        apt_repo_configured: true,
        ..Default::default()
    };
    let apt_dpkg = classify_with_probes(&p_apt);
    assert_eq!(
        apt_dpkg,
        InstallOrigin::Dpkg {
            package: "gitturtle".to_owned(),
            apt_repo_configured: true,
        }
    );
    assert_eq!(
        apt_dpkg.update_command(),
        Some("sudo apt update && sudo apt upgrade")
    );
    assert!(
        apt_dpkg
            .guidance()
            .contains("sudo apt update && sudo apt upgrade")
    );

    // APT .sources (deb822) and .list parser edge cases.
    assert!(apt_sources_has_gitturtle_repo(
        "gitturtle.sources",
        "Types: deb\nURIs: https://gitturtle.com/apt/\nSuites: stable\nComponents: main\nSigned-By: /etc/apt/keyrings/gitturtle-archive-keyring.asc\n"
    ));
    assert!(apt_sources_has_gitturtle_repo(
        "gitturtle.sources",
        "Types: deb\nURIs:\n https://example.invalid/repo\n https://gitturtle.com/apt\nSuites: stable\nComponents: main\n"
    ));
    assert!(!apt_sources_has_gitturtle_repo(
        "gitturtle.sources",
        "Enabled: no\nTypes: deb\nURIs: https://gitturtle.com/apt/\nSuites: stable\nComponents: main\n"
    ));
    assert!(!apt_sources_has_gitturtle_repo(
        "gitturtle.sources",
        "Types: deb-src\nURIs: https://gitturtle.com/apt/\nSuites: stable\nComponents: main\n"
    ));
    assert!(!apt_sources_has_gitturtle_repo(
        "gitturtle.sources",
        "Types: deb\nURIs: http://gitturtle.com/apt/\nSuites: stable\nComponents: main\n"
    ));
    assert!(!apt_sources_has_gitturtle_repo(
        "gitturtle.sources",
        "Types: deb\nURIs: https://gitturtle.com.evil.example/apt/\nSuites: stable\nComponents: main\n"
    ));
    assert!(!apt_sources_has_gitturtle_repo(
        "gitturtle.sources",
        "# URIs: https://gitturtle.com/apt/\nTypes: deb\nURIs: https://archive.ubuntu.com/ubuntu\n"
    ));
    assert!(apt_sources_has_gitturtle_repo(
        "gitturtle.list",
        "deb [arch=amd64 signed-by=/etc/apt/keyrings/gitturtle-archive-keyring.asc] https://gitturtle.com/apt/ stable main\n"
    ));
    assert!(!apt_sources_has_gitturtle_repo(
        "gitturtle.list",
        "# deb https://gitturtle.com/apt/ stable main\ndeb-src https://gitturtle.com/apt/ stable main\n"
    ));
    assert!(!apt_sources_has_gitturtle_repo(
        "gitturtle.txt",
        "deb https://gitturtle.com/apt/ stable main\n"
    ));

    // Hardened O_NOFOLLOW APT directory probe (Linux only).
    #[cfg(target_os = "linux")]
    {
        use rustix::fs::{CWD, Mode, OFlags, openat};
        use std::os::unix::fs::PermissionsExt;

        let euid = rustix::process::geteuid().as_raw();
        let tmp = canonical_test_root();
        let apt_dir = tmp.path().join("apt");
        let parts = apt_dir.join("sources.list.d");
        std::fs::create_dir_all(&parts).unwrap();
        std::fs::set_permissions(&apt_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(&parts, std::fs::Permissions::from_mode(0o755)).unwrap();
        let apt_fd = openat(
            CWD,
            &apt_dir,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .unwrap();
        assert!(!crate::origin::probe_apt_root_fd(&apt_fd, euid));

        // Symlinked .sources file must be ignored (O_NOFOLLOW).
        let target = tmp.path().join("outside.sources");
        std::fs::write(
            &target,
            "Types: deb\nURIs: https://gitturtle.com/apt/\nSuites: stable\nComponents: main\n",
        )
        .unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::os::unix::fs::symlink(&target, parts.join("gitturtle.sources")).unwrap();
        assert!(!crate::origin::probe_apt_root_fd(&apt_fd, euid));
        std::fs::remove_file(parts.join("gitturtle.sources")).unwrap();

        // Group-writable .sources file (0664) must be ignored.
        let src = parts.join("gitturtle.sources");
        std::fs::write(
            &src,
            "Types: deb\nURIs: https://gitturtle.com/apt/\nSuites: stable\nComponents: main\n",
        )
        .unwrap();
        std::fs::set_permissions(&src, std::fs::Permissions::from_mode(0o664)).unwrap();
        assert!(!crate::origin::probe_apt_root_fd(&apt_fd, euid));

        // Wrong expected UID (root=0 when owned by euid!=0) must be ignored.
        std::fs::set_permissions(&src, std::fs::Permissions::from_mode(0o644)).unwrap();
        if euid != 0 {
            assert!(!crate::origin::probe_apt_root_fd(&apt_fd, 0));
        }

        // Valid 0644 regular file owned by expected_uid matches!
        assert!(crate::origin::probe_apt_root_fd(&apt_fd, euid));

        // Oversized (> 64 KiB) file is ignored.
        let oversized = format!(
            "{}Types: deb\nURIs: https://gitturtle.com/apt/\nSuites: stable\nComponents: main\n",
            "# padding\n".repeat(7000)
        );
        std::fs::write(&src, oversized).unwrap();
        std::fs::set_permissions(&src, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(!crate::origin::probe_apt_root_fd(&apt_fd, euid));
    }

    // Tier 6: System paths, root euid==0, setuid, setgid, non-writable parent.
    for sys in [
        b"/usr/bin/gitturtle".as_slice(),
        b"/opt/gitturtle/gitturtle",
        b"/bin/gitturtle",
        b"/sbin/gitturtle",
        b"/lib/gitturtle/gitturtle",
    ] {
        let p = FakeProbe {
            exe: Some(sys.to_vec()),
            ..Default::default()
        };
        assert!(matches!(
            classify_with_probes(&p),
            InstallOrigin::SystemReadOnly { .. }
        ));
    }
    assert!(matches!(
        classify_with_probes(&FakeProbe {
            uid: 0,
            euid: 0,
            ..Default::default()
        }),
        InstallOrigin::SystemReadOnly { .. }
    ));
    assert!(matches!(
        classify_with_probes(&FakeProbe {
            uid: 1000,
            euid: 1001,
            ..Default::default()
        }),
        InstallOrigin::SystemReadOnly { .. }
    ));
    assert!(matches!(
        classify_with_probes(&FakeProbe {
            gid: 1000,
            egid: 1001,
            ..Default::default()
        }),
        InstallOrigin::SystemReadOnly { .. }
    ));
    assert!(matches!(
        classify_with_probes(&FakeProbe {
            parent_writable: false,
            ..Default::default()
        }),
        InstallOrigin::SystemReadOnly { .. }
    ));

    // Tier 7 failure modes: ST_RDONLY / ST_NOEXEC, group-writable ancestor dir.
    let mut noexec = FakeProbe::default();
    noexec.local.fs_writable_and_exec = false;
    assert!(matches!(
        classify_with_probes(&noexec),
        InstallOrigin::SystemReadOnly { .. }
    ));
    let mut bad_dir = FakeProbe::default();
    bad_dir.local.ancestors_valid = false;
    assert!(matches!(
        classify_with_probes(&bad_dir),
        InstallOrigin::CustomOrDev { .. }
    ));

    // Tier 8: dev checkout path.
    let mut dev = FakeProbe {
        exe: Some(b"/home/alice/GitTurtle/target/debug/gitturtle".to_vec()),
        ..Default::default()
    };
    dev.local.is_expected_path = false;
    assert!(matches!(
        classify_with_probes(&dev),
        InstallOrigin::CustomOrDev { .. }
    ));

    // verify_system_tool sanity on host `/usr/bin/curl` and rejecting non-root / writable / symlink files.
    if Path::new("/usr/bin/curl").exists() {
        assert!(verify_system_tool(Path::new("/usr/bin/curl"), false).is_ok());
        assert!(verify_system_tool(Path::new("/usr/bin/curl"), true).is_ok());
    }
    let tmp = canonical_test_root();
    let user_file = tmp.path().join("fake-curl");
    std::fs::write(&user_file, b"#!/bin/sh\n").unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&user_file, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    assert!(matches!(
        verify_system_tool(&user_file, false),
        Err(UpdaterError::TransportUnavailable(_))
    ));
    assert!(matches!(
        verify_system_tool(&user_file, true),
        Err(UpdaterError::TransportUnavailable(_))
    ));
    if Path::new("/usr/bin/curl").exists() {
        let sym_curl = tmp.path().join("sym-curl");
        std::os::unix::fs::symlink("/usr/bin/curl", &sym_curl).unwrap();
        assert!(matches!(
            verify_system_tool(&sym_curl, true),
            Err(UpdaterError::TransportUnavailable(_))
        ));
    }
}

#[test]
fn verify_system_tool_flatpak_user_and_host_policy_matrix() {
    use crate::origin::{
        system_tool_leaf_owner_allowed, system_tool_parent_dir_allowed,
        system_tool_root_dir_allowed,
    };

    const EUID: u32 = 1000;
    const NOBODY: u32 = 65_534;
    const OTHER: u32 = 1001;

    // Host mode (in_flatpak = false): strictly root-owned only, never relaxed even on RDONLY /usr/bin.
    assert!(system_tool_root_dir_allowed(0, 0o755, false, EUID));
    assert!(!system_tool_root_dir_allowed(0, 0o775, false, EUID));
    assert!(!system_tool_root_dir_allowed(NOBODY, 0o755, false, EUID));
    assert!(!system_tool_root_dir_allowed(EUID, 0o755, false, EUID));

    assert!(system_tool_parent_dir_allowed(
        0, 0o755, false, false, true, EUID
    ));
    assert!(!system_tool_parent_dir_allowed(
        NOBODY, 0o755, true, false, true, EUID
    ));
    assert!(!system_tool_parent_dir_allowed(
        EUID, 0o755, true, false, true, EUID
    ));

    assert!(system_tool_leaf_owner_allowed(0, false, false, true, EUID));
    assert!(!system_tool_leaf_owner_allowed(
        NOBODY, true, false, true, EUID
    ));
    assert!(!system_tool_leaf_owner_allowed(
        EUID, true, false, true, EUID
    ));

    // Flatpak mode (in_flatpak = true): `/` permits root, nobody, or euid when (mode & 0o022) == 0.
    assert!(system_tool_root_dir_allowed(0, 0o755, true, EUID));
    assert!(system_tool_root_dir_allowed(NOBODY, 0o755, true, EUID));
    assert!(system_tool_root_dir_allowed(EUID, 0o755, true, EUID));
    assert!(!system_tool_root_dir_allowed(EUID, 0o775, true, EUID));
    assert!(!system_tool_root_dir_allowed(EUID, 0o777, true, EUID));
    assert!(!system_tool_root_dir_allowed(OTHER, 0o755, true, EUID));

    // Flatpak mode on `/usr` and `/usr/bin`: euid requires RDONLY mount + in_usr_bin + non-0o022 mode.
    assert!(system_tool_parent_dir_allowed(
        EUID, 0o755, true, true, true, EUID
    ));
    assert!(!system_tool_parent_dir_allowed(
        EUID, 0o755, false, true, true, EUID
    ));
    assert!(!system_tool_parent_dir_allowed(
        EUID, 0o755, true, true, false, EUID
    ));
    assert!(!system_tool_parent_dir_allowed(
        EUID, 0o775, true, true, true, EUID
    ));
    assert!(!system_tool_parent_dir_allowed(
        OTHER, 0o755, true, true, true, EUID
    ));
    assert!(system_tool_parent_dir_allowed(
        NOBODY, 0o755, false, true, true, EUID
    ));

    // Flatpak mode on leaf binary: euid requires RDONLY mount + in_usr_bin.
    assert!(system_tool_leaf_owner_allowed(EUID, true, true, true, EUID));
    assert!(!system_tool_leaf_owner_allowed(
        EUID, false, true, true, EUID
    ));
    assert!(!system_tool_leaf_owner_allowed(
        EUID, true, true, false, EUID
    ));
    assert!(!system_tool_leaf_owner_allowed(
        OTHER, true, true, true, EUID
    ));
    assert!(system_tool_leaf_owner_allowed(
        NOBODY, false, true, true, EUID
    ));
}

// ---------------------------------------------------------------------------
// Tar Archive & ELF64 & `--build-info` Tests
// ---------------------------------------------------------------------------

#[test]
fn tar_extraction_accepts_valid_ustar_and_gnu_longname_and_skips_helpers() {
    let stem = expected_linux_bundle_stem("0.1.1", TEST_REV, LINUX_TARGET_X86_64).unwrap();
    let mut tb = TarBuilder::new();
    tb.add_dir(&format!("{stem}/"), 0o755);
    tb.add_file(&format!("{stem}/bin/gitturtle"), 0o755, b"BIN");
    tb.add_file(&format!("{stem}/build-info.json"), 0o644, b"{}");
    tb.add_file(&format!("{stem}/README.md"), 0o644, b"readme");
    tb.add_file(&format!("{stem}/install.py"), 0o755, b"helper");
    tb.add_file(&format!("{stem}/package_identity.py"), 0o644, b"helper");
    tb.add_file(&format!("{stem}/SHA256SUMS"), 0o644, b"sums");
    // POSIX ustar split prefix + name.
    tb.add_ustar_split_file(
        &format!("{stem}/licenses/sub"),
        "MIT.txt",
        0o644,
        b"mit-license",
    );
    // GNU 'L' longname (> 100 bytes).
    let long_rel = format!("licenses/{}.txt", "x".repeat(120));
    tb.add_file(&format!("{stem}/{long_rel}"), 0o644, b"long-license");
    let gz = tb.finish_gz();

    let tmp = canonical_test_root();
    let (dir_fd, _) =
        walk_dir_nofollow(tmp.path(), tmp.path(), rustix::process::geteuid().as_raw()).unwrap();
    let extracted = extract_tar_gz_to_dir(gz.as_slice(), dir_fd.as_fd(), &stem).unwrap();
    assert!(extracted.files.contains(&"bin/gitturtle".to_owned()));
    assert!(extracted.files.contains(&"licenses/sub/MIT.txt".to_owned()));
    assert!(extracted.files.contains(&long_rel));
    // Skipped helpers must NOT be written to disk.
    assert!(!tmp.path().join("install.py").exists());
    assert!(!tmp.path().join("package_identity.py").exists());
    assert!(!tmp.path().join("SHA256SUMS").exists());
    assert_eq!(
        std::fs::read(tmp.path().join("licenses/sub/MIT.txt")).unwrap(),
        b"mit-license"
    );
    assert_eq!(
        std::fs::read(tmp.path().join(&long_rel)).unwrap(),
        b"long-license"
    );

    use rustix::fd::AsFd;
}

#[test]
fn tar_extraction_rejects_all_forbidden_types_paths_modes_and_caps() {
    let stem = "GitTurtle-0.1.1-0123456789ab-linux-x86_64-release";

    let bad_types = *b"xgSK12346V";
    for tf in bad_types {
        let mut tb = TarBuilder::new();
        tb.add_raw_entry(&format!("{stem}/licenses/bad"), 0o644, tf, b"");
        let gz = tb.finish_gz();
        assert!(
            matches!(
                validate_tar_gz_stream(gz.as_slice(), stem),
                Err(UpdaterError::InvalidArchive(_))
            ),
            "expected rejection for typeflag {}",
            tf as char
        );
    }

    // Traversal / absolute / backslash / wrong stem.
    for bad_path in [
        format!("{stem}/../escape"),
        "/etc/passwd".to_owned(),
        format!("{stem}/licenses\\evil"),
        "OtherStem/bin/gitturtle".to_owned(),
        format!("{stem}/./bin/gitturtle"),
        format!("{stem}/unknown.txt"),
    ] {
        let mut tb = TarBuilder::new();
        tb.add_file(&bad_path, 0o644, b"x");
        let gz = tb.finish_gz();
        assert!(
            matches!(
                validate_tar_gz_stream(gz.as_slice(), stem),
                Err(UpdaterError::InvalidArchive(_))
            ),
            "expected rejection for path {bad_path}"
        );
    }

    // Duplicate and case-folded collision.
    let mut dup = TarBuilder::new();
    dup.add_file(&format!("{stem}/bin/gitturtle"), 0o755, b"a");
    dup.add_file(&format!("{stem}/build-info.json"), 0o644, b"{}");
    dup.add_file(&format!("{stem}/README.md"), 0o644, b"r");
    dup.add_file(&format!("{stem}/readme.md"), 0o644, b"r2");
    assert!(matches!(
        validate_tar_gz_stream(dup.finish_gz().as_slice(), stem),
        Err(UpdaterError::InvalidArchive(_))
    ));

    // Setuid bit rejected.
    let mut suid = TarBuilder::new();
    suid.add_file(&format!("{stem}/bin/gitturtle"), 0o4755, b"a");
    suid.add_file(&format!("{stem}/build-info.json"), 0o644, b"{}");
    suid.add_file(&format!("{stem}/README.md"), 0o644, b"r");
    assert!(matches!(
        validate_tar_gz_stream(suid.finish_gz().as_slice(), stem),
        Err(UpdaterError::InvalidArchive(_))
    ));

    // Standard S_IFMT bits (`S_IFREG` on regular files, `S_IFDIR` on directories) accepted.
    let mut ifmt_ok = TarBuilder::new();
    ifmt_ok.add_dir(&format!("{stem}/"), 0o040_755);
    ifmt_ok.add_dir(&format!("{stem}/bin/"), 0o040_755);
    ifmt_ok.add_file(&format!("{stem}/bin/gitturtle"), 0o100_755, b"a");
    ifmt_ok.add_file(&format!("{stem}/build-info.json"), 0o100_644, b"{}");
    ifmt_ok.add_file(&format!("{stem}/README.md"), 0o100_644, b"r");
    validate_tar_gz_stream(ifmt_ok.finish_gz().as_slice(), stem).unwrap();

    // Mismatched S_IFMT (`S_IFLNK`, `S_IFDIR` on file, `S_IFREG` on dir) and special bits rejected.
    for bad_file_mode in [
        0o120_755, // S_IFLNK
        0o040_755, // S_IFDIR on regular file
        0o104_755, // S_IFREG | setuid
        0o102_755, // S_IFREG | setgid
        0o101_755, // S_IFREG | sticky
        0o200_755, // high bit above 0o177777
    ] {
        let mut bad = TarBuilder::new();
        bad.add_file(&format!("{stem}/bin/gitturtle"), bad_file_mode, b"a");
        bad.add_file(&format!("{stem}/build-info.json"), 0o644, b"{}");
        bad.add_file(&format!("{stem}/README.md"), 0o644, b"r");
        assert!(
            matches!(
                validate_tar_gz_stream(bad.finish_gz().as_slice(), stem),
                Err(UpdaterError::InvalidArchive(_))
            ),
            "expected rejection for regular file mode {bad_file_mode:#o}"
        );
    }
    let mut bad_dir = TarBuilder::new();
    bad_dir.add_dir(&format!("{stem}/"), 0o100_755); // S_IFREG on directory
    bad_dir.add_file(&format!("{stem}/bin/gitturtle"), 0o755, b"a");
    bad_dir.add_file(&format!("{stem}/build-info.json"), 0o644, b"{}");
    bad_dir.add_file(&format!("{stem}/README.md"), 0o644, b"r");
    assert!(matches!(
        validate_tar_gz_stream(bad_dir.finish_gz().as_slice(), stem),
        Err(UpdaterError::InvalidArchive(_))
    ));

    // Execute bit on non-binary regular file rejected.
    let mut bad_exec = TarBuilder::new();
    bad_exec.add_file(&format!("{stem}/bin/gitturtle"), 0o755, b"a");
    bad_exec.add_file(&format!("{stem}/build-info.json"), 0o644, b"{}");
    bad_exec.add_file(&format!("{stem}/README.md"), 0o755, b"r");
    assert!(matches!(
        validate_tar_gz_stream(bad_exec.finish_gz().as_slice(), stem),
        Err(UpdaterError::InvalidArchive(_))
    ));

    // Missing execute bit on bin/gitturtle rejected.
    let mut no_exec = TarBuilder::new();
    no_exec.add_file(&format!("{stem}/bin/gitturtle"), 0o644, b"a");
    no_exec.add_file(&format!("{stem}/build-info.json"), 0o644, b"{}");
    no_exec.add_file(&format!("{stem}/README.md"), 0o644, b"r");
    assert!(matches!(
        validate_tar_gz_stream(no_exec.finish_gz().as_slice(), stem),
        Err(UpdaterError::InvalidArchive(_))
    ));

    // Duplicate GNU 'L' longname rejected.
    let mut dup_l = TarBuilder::new();
    dup_l.add_gnu_longname(&format!("{stem}/README.md"));
    dup_l.add_gnu_longname(&format!("{stem}/README.md"));
    dup_l.add_file(&format!("{stem}/README.md"), 0o644, b"r");
    assert!(matches!(
        validate_tar_gz_stream(dup_l.finish_gz().as_slice(), stem),
        Err(UpdaterError::InvalidArchive(_))
    ));

    // Byte & entry caps enforced.
    let tmp = canonical_test_root();
    use rustix::fd::AsFd;
    let (dir_fd, _) =
        walk_dir_nofollow(tmp.path(), tmp.path(), rustix::process::geteuid().as_raw()).unwrap();
    let gz = minimal_valid_bundle_gz(stem, &[b'A'; 200], &[]);
    assert!(matches!(
        extract_tar_gz_to_dir_with_limits(gz.as_slice(), dir_fd.as_fd(), stem, 100, 100),
        Err(UpdaterError::SizeCapExceeded(_))
    ));
    assert!(matches!(
        extract_tar_gz_to_dir_with_limits(gz.as_slice(), dir_fd.as_fd(), stem, 10_000, 2),
        Err(UpdaterError::SizeCapExceeded(_))
    ));
}

#[test]
fn elf64_and_build_info_validation() {
    let ok_x64 = build_elf64(
        3,
        62,
        Some(b"/lib64/ld-linux-x86-64.so.2\0"),
        &[(1, 10), (0, 0)],
    );
    assert!(inspect_elf64_bytes(&ok_x64, LINUX_TARGET_X86_64).is_ok());
    assert!(matches!(
        inspect_elf64_bytes(&ok_x64, LINUX_TARGET_AARCH64),
        Err(UpdaterError::InvalidElf(_))
    ));

    let ok_arm = build_elf64(
        2,
        183,
        Some(b"/lib/ld-linux-aarch64.so.1\0"),
        &[(1, 20), (0, 0)],
    );
    assert!(inspect_elf64_bytes(&ok_arm, LINUX_TARGET_AARCH64).is_ok());

    // File-based check.
    let tmp = canonical_test_root();
    let elf_path = tmp.path().join("bin");
    std::fs::write(&elf_path, &ok_x64).unwrap();
    let mut f = std::fs::File::open(&elf_path).unwrap();
    assert!(inspect_elf64_file(&mut f, LINUX_TARGET_X86_64).is_ok());

    // Missing PT_INTERP.
    let no_interp = build_elf64(3, 62, None, &[(0, 0)]);
    assert!(matches!(
        inspect_elf64_bytes(&no_interp, LINUX_TARGET_X86_64),
        Err(UpdaterError::InvalidElf(_))
    ));

    // DT_RPATH and DT_RUNPATH rejected.
    let with_rpath = build_elf64(
        3,
        62,
        Some(b"/lib64/ld-linux-x86-64.so.2\0"),
        &[(15, 0), (0, 0)],
    );
    assert!(matches!(
        inspect_elf64_bytes(&with_rpath, LINUX_TARGET_X86_64),
        Err(UpdaterError::InvalidElf(_))
    ));
    let with_runpath = build_elf64(
        3,
        62,
        Some(b"/lib64/ld-linux-x86-64.so.2\0"),
        &[(29, 0), (0, 0)],
    );
    assert!(matches!(
        inspect_elf64_bytes(&with_runpath, LINUX_TARGET_X86_64),
        Err(UpdaterError::InvalidElf(_))
    ));

    // Truncated / overflowing program header offset.
    let mut overflow = ok_x64;
    overflow[32..40].copy_from_slice(&u64::MAX.to_le_bytes());
    assert!(matches!(
        inspect_elf64_bytes(&overflow, LINUX_TARGET_X86_64),
        Err(UpdaterError::InvalidElf(_))
    ));

    // `--build-info` verification.
    let manifest_raw = sample_manifest_json(
        "0.1.1",
        2,
        TEST_REV,
        "2026-12-15T18:00:00Z",
        "ok",
        10,
        TEST_SHA,
        10,
        TEST_SHA,
    );
    let manifest = parse_linux_manifest_strict(&manifest_raw).unwrap();
    let good_info = format!(
        r#"{{"application":"GitTurtle","version":"0.1.1","build":2,"source_revision":"{TEST_REV}","target":"{LINUX_TARGET_X86_64}","source_tree":"clean","profile":"release","rustc":"rustc 1.100.0","build_unix_seconds":"1797357600"}}"#
    );
    assert!(verify_build_info_json(good_info.as_bytes(), &manifest, LINUX_TARGET_X86_64).is_ok());

    let dirty = good_info.replace("clean", "modified");
    assert!(matches!(
        verify_build_info_json(dirty.as_bytes(), &manifest, LINUX_TARGET_X86_64),
        Err(UpdaterError::IdentityMismatch(_))
    ));
    let dup = good_info.replace(r#""build":2"#, r#""build":2,"build":2"#);
    assert_eq!(
        verify_build_info_json(dup.as_bytes(), &manifest, LINUX_TARGET_X86_64),
        Err(UpdaterError::DuplicateJsonKey)
    );
}

// ---------------------------------------------------------------------------
// End-to-End Check, Staging, Transactional Swap, Rollback, Flock, Symlink & Prune Tests
// ---------------------------------------------------------------------------

fn setup_fake_home(root: &Path) -> (PathBuf, PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let home = root.join("home");
    let bin_dir = home.join(".local/bin");
    let xdg = home.join(".local/share");
    let data_gt = xdg.join("gitturtle");
    let licenses = data_gt.join("licenses");
    let icons_hicolor = xdg.join("icons/hicolor/64x64/apps");

    for d in [
        &home,
        &home.join(".local"),
        &bin_dir,
        &xdg,
        &data_gt,
        &licenses,
        &xdg.join("icons"),
        &xdg.join("icons/hicolor"),
        &xdg.join("icons/hicolor/64x64"),
        &icons_hicolor,
    ] {
        std::fs::create_dir_all(d).unwrap();
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    let bin = bin_dir.join("gitturtle");
    std::fs::write(&bin, b"OLD-BIN-V1").unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();

    std::fs::write(data_gt.join("build-info.json"), br#"{"version":"0.1.0"}"#).unwrap();
    std::fs::write(data_gt.join("README.md"), b"OLD-README").unwrap();
    std::fs::write(licenses.join("OLD_ONLY.txt"), b"obsolete-license").unwrap();
    std::fs::write(licenses.join("LICENSE"), b"old-mit").unwrap();
    std::fs::write(xdg.join(format!("icons/{APPLICATION_ID}.png")), b"OLD-ICON").unwrap();
    std::fs::write(
        icons_hicolor.join(format!("{APPLICATION_ID}.png")),
        b"OLD-64",
    )
    .unwrap();

    (home, xdg, bin)
}

fn signed_fixture(
    key: &TestKeyPair,
    archive_key: &TestKeyPair,
    archive_gz: &[u8],
    published_at: &str,
) -> (MapTransport, KeyRing, InstalledIdentity) {
    let sha = encode_hex_lower(&Sha256::digest(archive_gz));
    let manifest_raw = sample_manifest_json(
        "0.1.1",
        2,
        TEST_REV,
        published_at,
        "Bug fixes and polish.",
        archive_gz.len() as u64,
        &sha,
        archive_gz.len() as u64,
        &sha,
    );
    let manifest = parse_linux_manifest_strict(&manifest_raw).unwrap();
    let asset = manifest.target_asset(LINUX_TARGET_X86_64).unwrap();
    let manifest_sig = key.sign_prehashed(
        &manifest_raw,
        &manifest.canonical_manifest_comment(),
        "manifest",
    );
    let archive_sig = archive_key.sign_prehashed(
        archive_gz,
        &manifest.canonical_archive_comment(LINUX_TARGET_X86_64, asset),
        "archive",
    );

    let mut entries = BTreeMap::new();
    entries.insert(LINUX_MANIFEST_URL.to_owned(), manifest_raw);
    entries.insert(LINUX_MANIFEST_SIG_URL.to_owned(), manifest_sig);
    entries.insert(asset.url.clone(), archive_gz.to_vec());
    entries.insert(asset.signature_url.clone(), archive_sig);

    let p1 = key.public_key_b64();
    let p2 = archive_key.public_key_b64();
    let ring = if key.keynum == archive_key.keynum {
        KeyRing::from_base64_keys(&[&p1]).unwrap()
    } else {
        KeyRing::from_base64_keys(&[&p1, &p2]).unwrap()
    };
    let installed = InstalledIdentity {
        version: "0.1.0".to_owned(),
        build: 1,
        source_revision: TEST_REV.to_owned(),
        target: LINUX_TARGET_X86_64.to_owned(),
        build_unix_seconds: Some(1_797_357_600), // 2026-12-15T18:00:00Z
    };
    (MapTransport { entries }, ring, installed)
}

#[test]
fn end_to_end_check_stage_swap_prune_and_rollback() {
    let l1 = test_key_l1();
    let l2 = test_key_l2();
    let stem = expected_linux_bundle_stem("0.1.1", TEST_REV, LINUX_TARGET_X86_64).unwrap();
    let archive_gz = minimal_valid_bundle_gz(&stem, b"NEW-BIN-V2", &[("LICENSE", b"new-mit")]);
    let cancel = AtomicBool::new(false);

    // 1. Stale published_at produces informational note.
    let (transport, ring, installed) =
        signed_fixture(&l1, &l1, &archive_gz, "2026-12-01T00:00:00Z");
    let outcome = check_for_linux_update(&transport, &ring, &installed, 1, &cancel).unwrap();
    let (manifest, keynum) = match outcome {
        CheckOutcome::UpdateAvailable {
            manifest,
            keynum,
            stale_feed_note,
            ..
        } => {
            assert!(stale_feed_note.is_some());
            (manifest, keynum)
        }
        other => panic!("expected UpdateAvailable, got {other:?}"),
    };

    // Equal build & version -> UpToDate.
    let same = InstalledIdentity {
        version: "0.1.1".to_owned(),
        build: 2,
        ..installed.clone()
    };
    assert!(matches!(
        check_for_linux_update(&transport, &ring, &same, 2, &cancel).unwrap(),
        CheckOutcome::UpToDate {
            manifest_build: 2,
            ..
        }
    ));

    // Rollback rejected when highest_seen_build >= manifest.build.
    assert!(matches!(
        check_for_linux_update(&transport, &ring, &installed, 2, &cancel),
        Err(UpdaterError::RollbackRejected(_))
    ));

    // Mismatched keynum between manifest (L1) and archive (L2) rejected!
    let tmp = canonical_test_root();
    let (home, xdg, bin) = setup_fake_home(tmp.path());
    let mut paths = InstallPaths::new(home.clone(), xdg.clone());
    paths.skip_elf_and_probe_for_test = true;
    let bin_st = std::fs::metadata(&bin).unwrap();
    use std::os::unix::fs::MetadataExt;
    let exe_id = Some((bin_st.dev(), bin_st.ino()));

    let (mismatch_transport, dual_ring, _) =
        signed_fixture(&l1, &l2, &archive_gz, "2026-12-16T00:00:00Z");
    assert!(matches!(
        stage_linux_update(
            &mismatch_transport,
            &dual_ring,
            &installed,
            1,
            &manifest,
            keynum,
            &paths,
            exe_id,
            &cancel,
            None,
        ),
        Err(UpdaterError::KeyMismatch)
    ));

    // 2. Injected failures at every swap point roll back BOTH binary and `$XDG_DATA_HOME`.
    for fail_point in [
        SwapFailPoint::AfterBinaryRename,
        SwapFailPoint::AfterLicensesSwap,
        SwapFailPoint::AfterBuildInfoSwap,
    ] {
        let mut staged = stage_linux_update(
            &transport, &ring, &installed, 1, &manifest, keynum, &paths, exe_id, &cancel, None,
        )
        .unwrap();
        staged.set_fail_point(fail_point);
        assert!(matches!(
            staged.apply(),
            Err(UpdaterError::SwapRolledBack(_))
        ));

        assert_eq!(std::fs::read(&bin).unwrap(), b"OLD-BIN-V1");
        assert_eq!(
            std::fs::read(xdg.join("gitturtle/build-info.json")).unwrap(),
            br#"{"version":"0.1.0"}"#
        );
        assert_eq!(
            std::fs::read(xdg.join("gitturtle/README.md")).unwrap(),
            b"OLD-README"
        );
        assert_eq!(
            std::fs::read(xdg.join("gitturtle/licenses/OLD_ONLY.txt")).unwrap(),
            b"obsolete-license"
        );
        assert_eq!(
            std::fs::read(xdg.join("gitturtle/licenses/LICENSE")).unwrap(),
            b"old-mit"
        );
        assert_eq!(
            std::fs::read(xdg.join(format!("icons/{APPLICATION_ID}.png"))).unwrap(),
            b"OLD-ICON"
        );
    }

    // 3. Concurrent flock rejected while staged update holds lock.
    let staged = stage_linux_update(
        &transport, &ring, &installed, 1, &manifest, keynum, &paths, exe_id, &cancel, None,
    )
    .unwrap();
    assert!(matches!(
        stage_linux_update(
            &transport, &ring, &installed, 1, &manifest, keynum, &paths, exe_id, &cancel, None,
        ),
        Err(UpdaterError::AlreadyLocked)
    ));
    assert_eq!(
        prune_previous_backups(&home),
        Err(UpdaterError::AlreadyLocked)
    );

    // 4. Explicit `AppliedSwap::rollback()` restores everything after a successful swap.
    let applied = staged.apply().unwrap();
    assert_eq!(std::fs::read(&bin).unwrap(), b"NEW-BIN-V2");
    assert!(!xdg.join("gitturtle/licenses/OLD_ONLY.txt").exists());
    applied.rollback().unwrap();
    assert_eq!(std::fs::read(&bin).unwrap(), b"OLD-BIN-V1");
    assert_eq!(
        std::fs::read(xdg.join("gitturtle/licenses/OLD_ONLY.txt")).unwrap(),
        b"obsolete-license"
    );

    // 5. Full successful swap + cleanup_staging + prune_previous_backups (ignoring symlinks!).
    let mut progress_hits = 0usize;
    let mut cb = |_got: u64, _total: Option<u64>| {
        progress_hits += 1;
    };
    let staged = stage_linux_update(
        &transport,
        &ring,
        &installed,
        1,
        &manifest,
        keynum,
        &paths,
        exe_id,
        &cancel,
        Some(&mut cb),
    )
    .unwrap();
    assert!(progress_hits >= 1);
    let applied = staged.apply().unwrap();
    let backup_name = applied.backup_filename().to_owned();
    assert!(home.join(".local/bin").join(&backup_name).exists());
    applied.cleanup_staging();

    // Verify new files and pruned obsolete license file.
    assert_eq!(std::fs::read(&bin).unwrap(), b"NEW-BIN-V2");
    assert_eq!(
        std::fs::read(xdg.join("gitturtle/build-info.json")).unwrap(),
        br#"{"version":"0.1.1"}"#
    );
    assert_eq!(
        std::fs::read(xdg.join("gitturtle/README.md")).unwrap(),
        b"# GitTurtle 0.1.1\n"
    );
    assert_eq!(
        std::fs::read(xdg.join("gitturtle/licenses/LICENSE")).unwrap(),
        b"new-mit"
    );
    assert!(!xdg.join("gitturtle/licenses/OLD_ONLY.txt").exists());
    assert_eq!(
        std::fs::read(xdg.join(format!("icons/{APPLICATION_ID}.png"))).unwrap(),
        b"PNG-NEW-ROOT"
    );
    assert_eq!(
        std::fs::read(xdg.join(format!("icons/hicolor/64x64/apps/{APPLICATION_ID}.png"))).unwrap(),
        b"PNG-NEW-64"
    );

    // Plant a symlink named `.gitturtle-prev-symlink` pointing to a sentinel file; prune MUST NOT unlink target or symlink.
    let sentinel = tmp.path().join("sentinel.txt");
    std::fs::write(&sentinel, b"keep").unwrap();
    let sym = home.join(".local/bin/.gitturtle-prev-symlink");
    std::os::unix::fs::symlink(&sentinel, &sym).unwrap();

    let pruned = prune_previous_backups(&home).unwrap();
    assert_eq!(pruned, 1);
    assert!(!home.join(".local/bin").join(&backup_name).exists());
    assert!(sym.symlink_metadata().is_ok());
    assert_eq!(std::fs::read(&sentinel).unwrap(), b"keep");

    // No staging directories remain.
    for entry in std::fs::read_dir(home.join(".local/bin")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        assert!(!name.starts_with(".gitturtle-update-"), "leftover {name}");
    }
    for entry in std::fs::read_dir(xdg.join("gitturtle")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        assert!(
            !name.starts_with(".gitturtle-data-stage-"),
            "leftover {name}"
        );
    }

    // Relaunch helper runs a zero-arg executable cleanly.
    use std::os::unix::fs::PermissionsExt;
    let arg_dump = tmp.path().join("relaunch-argc.txt");
    let launcher = tmp.path().join("relaunch.sh");
    std::fs::write(
        &launcher,
        format!(
            "#!/bin/sh\nprintf '%s' \"$#\" > \"{}\"\n",
            arg_dump.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755)).unwrap();
    spawn_relaunch(&launcher).unwrap();
    for _ in 0..50 {
        if arg_dump.exists() && !std::fs::read(&arg_dump).unwrap().is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(std::fs::read_to_string(&arg_dump).unwrap(), "0");
}

#[test]
fn walk_dir_nofollow_and_xdg_resolution_reject_symlinks_and_relative_paths() {
    let tmp = canonical_test_root();
    let real_dir = tmp.path().join("real");
    let link_dir = tmp.path().join("link");
    std::fs::create_dir(&real_dir).unwrap();
    std::os::unix::fs::symlink(&real_dir, &link_dir).unwrap();

    let euid = rustix::process::geteuid().as_raw();
    let (_, confined) = walk_dir_nofollow(&real_dir, tmp.path(), euid).unwrap();
    assert!(
        confined,
        "canonical_test_root() is 0700 so descendants are confined to euid"
    );
    assert!(matches!(
        walk_dir_nofollow(&link_dir, tmp.path(), euid),
        Err(UpdaterError::UnsafePath(_))
    ));

    // Beneath the 0700-confined ancestor, euid-owned non-symlink children may be 0775 or 0777
    // (such as ~/.local/share/gitturtle 0775 and ~/.local/share/icons 0777 under 0700 ~/.local/share).
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&real_dir, std::fs::Permissions::from_mode(0o775)).unwrap();
    assert!(walk_dir_nofollow(&real_dir, tmp.path(), euid).is_ok());
    std::fs::set_permissions(&real_dir, std::fs::Permissions::from_mode(0o777)).unwrap();
    assert!(walk_dir_nofollow(&real_dir, tmp.path(), euid).is_ok());
    std::fs::set_permissions(&real_dir, std::fs::Permissions::from_mode(0o755)).unwrap();

    // Symlink inside a 0700-confined ancestor is still rejected.
    let nested_link = real_dir.join("sym");
    std::os::unix::fs::symlink(&real_dir, &nested_link).unwrap();
    assert!(matches!(
        walk_dir_nofollow(&nested_link, tmp.path(), euid),
        Err(UpdaterError::UnsafePath(_))
    ));

    // resolve_xdg_data_home checks.
    assert_eq!(
        resolve_xdg_data_home(Path::new("/home/alice"), None).unwrap(),
        PathBuf::from("/home/alice/.local/share")
    );
    assert_eq!(
        resolve_xdg_data_home(Path::new("/home/alice"), Some(std::ffi::OsStr::new(""))).unwrap(),
        PathBuf::from("/home/alice/.local/share")
    );
    assert_eq!(
        resolve_xdg_data_home(
            Path::new("/home/alice"),
            Some(std::ffi::OsStr::new("/data/xdg"))
        )
        .unwrap(),
        PathBuf::from("/data/xdg")
    );
    assert!(matches!(
        resolve_xdg_data_home(
            Path::new("/home/alice"),
            Some(std::ffi::OsStr::new("rel/xdg"))
        ),
        Err(UpdaterError::UnsafePath(_))
    ));
    assert!(matches!(
        resolve_xdg_data_home(
            Path::new("/home/alice"),
            Some(std::ffi::OsStr::new("/data/../xdg"))
        ),
        Err(UpdaterError::UnsafePath(_))
    ));
}

#[test]
fn strict_upg_table_parsing_and_dir_confinement_policy() {
    use crate::install::{check_dir_policy, is_strict_upg_from_tables};

    let nss_local = "passwd: files\ngroup: files\n";
    let nss_pop = "# comment\npasswd: files systemd\ngroup: files systemd\n";
    let nss_arch = "passwd: files systemd\ngroup: files [SUCCESS=merge] systemd\n";
    let passwd_ok = "root:x:0:0:root:/root:/bin/bash\nalice:x:1000:1000:Alice:/home/alice:/bin/bash\nbob:x:1001:1001:Bob:/home/bob:/bin/bash\n";
    let group_ok = "root:x:0:\nalice:x:1000:\nbob:x:1001:\n";

    // Positive strict UPG cases (including explicit local-only `initgroups`).
    assert!(is_strict_upg_from_tables(
        1000, 1000, nss_local, passwd_ok, group_ok
    ));
    assert!(is_strict_upg_from_tables(
        1000, 1000, nss_pop, passwd_ok, group_ok
    ));
    assert!(is_strict_upg_from_tables(
        1000, 1000, nss_arch, passwd_ok, group_ok
    ));
    assert!(is_strict_upg_from_tables(
        1000,
        1000,
        "passwd: files\ngroup: files\ninitgroups: files systemd\n",
        passwd_ok,
        group_ok,
    ));
    assert!(is_strict_upg_from_tables(
        1000,
        1000,
        nss_local,
        passwd_ok,
        "root:x:0:\nalice:x:1000:alice\n",
    ));

    // Root UID/GID always rejected.
    assert!(!is_strict_upg_from_tables(
        0, 0, nss_local, passwd_ok, group_ok
    ));
    assert!(!is_strict_upg_from_tables(
        1000, 0, nss_local, passwd_ok, group_ok
    ));

    // Shared groups (primary GID shared in passwd, supplementary member in group, or non-matching group name).
    assert!(!is_strict_upg_from_tables(
        1000,
        1000,
        nss_local,
        "alice:x:1000:1000::/home/alice:/bin/sh\nbob:x:1001:1000::/home/bob:/bin/sh\n",
        group_ok,
    ));
    assert!(!is_strict_upg_from_tables(
        1000,
        1000,
        nss_local,
        passwd_ok,
        "alice:x:1000:bob\n",
    ));
    assert!(!is_strict_upg_from_tables(
        1000,
        1000,
        nss_local,
        passwd_ok,
        "alice:x:1000:alice,bob\n",
    ));
    assert!(!is_strict_upg_from_tables(
        1000,
        100,
        nss_local,
        "alice:x:1000:100::/home/alice:/bin/sh\n",
        "users:x:100:\n",
    ));

    // Duplicate GIDs, duplicate UIDs, duplicate names, malformed / NIS lines.
    assert!(!is_strict_upg_from_tables(
        1000,
        1000,
        nss_local,
        passwd_ok,
        "alice:x:1000:\nextra:x:1000:\n",
    ));
    assert!(!is_strict_upg_from_tables(
        1000,
        1000,
        nss_local,
        "alice:x:1000:1000::/home/alice:/bin/sh\nshadow:x:1000:1000::/home/s:/bin/sh\n",
        group_ok,
    ));
    assert!(!is_strict_upg_from_tables(
        1000,
        1000,
        nss_local,
        "alice:x:1000:1000::/home/alice:/bin/sh\nalice:x:1002:1002::/home/a2:/bin/sh\n",
        group_ok,
    ));
    assert!(!is_strict_upg_from_tables(
        1000,
        1000,
        nss_local,
        passwd_ok,
        "alice:x:1000:\nalice:x:1002:\n",
    ));
    assert!(!is_strict_upg_from_tables(
        1000,
        1000,
        nss_local,
        "alice:x:1000:1000::/home/alice:/bin/sh\n+::::::\n",
        group_ok,
    ));

    // Remote / non-local / initgroups / mixed-case / malformed nsswitch.conf always fails closed.
    for bad_nss in [
        "passwd: files sss\ngroup: files sss\n",
        "passwd: files ldap\ngroup: files\n",
        "passwd: files\ngroup: files winbind\n",
        "passwd: files\ngroup: files\ninitgroups: files sss\n",
        "passwd: files\ngroup: files\ninitgroups: files [SUCCESS=continue] systemd\n",
        "passwd: files\ngroup: files\ninitgroups: files\ninitgroups: files\n",
        "passwd: files\ngroup: files\nINITGROUPS: files ldap\n",
        "passwd: files\nGROUP: files sss\n",
        "passwd: files\ngroup: files\nGROUP: files sss\n",
        "passwd: compat\ngroup: compat\n",
        "passwd: files db\ngroup: files\n",
        "passwd: files extrausers\ngroup: files\n",
        "passwd: systemd files\ngroup: files\n",
        "passwd: files [SUCCESS=continue] systemd\ngroup: files\n",
        "passwd: files [!SUCCESS=return] systemd\ngroup: files\n",
        "passwd: files \\\n  ldap\ngroup: files\n",
        "passwd: files\n",
        "passwd: files\npasswd: files\ngroup: files\n",
    ] {
        assert!(
            !is_strict_upg_from_tables(1000, 1000, bad_nss, passwd_ok, group_ok),
            "expected remote/bad nsswitch to fail closed: {bad_nss:?}"
        );
    }

    // Directory confinement, POSIX ACL, and UPG policy matrix.
    // 1. Unconfined 0775 allowed ONLY with strict UPG and NO POSIX ACL;
    //    world-write 0777 ALWAYS rejected unconfined.
    assert_eq!(
        check_dir_policy(1000, 1000, 0o775, true, 1000, false, |_, _| true, || true),
        Ok(false)
    );
    assert!(matches!(
        check_dir_policy(1000, 1000, 0o775, true, 1000, false, |_, _| true, || false),
        Err(UpdaterError::UnsafePath(_))
    ));
    assert!(matches!(
        check_dir_policy(1000, 100, 0o775, true, 1000, false, |_, _| false, || true),
        Err(UpdaterError::UnsafePath(_))
    ));
    assert!(matches!(
        check_dir_policy(1000, 1000, 0o777, true, 1000, false, |_, _| true, || true),
        Err(UpdaterError::UnsafePath(_))
    ));
    // Root-owned ancestor with 0775 is always rejected even if is_upg would say true.
    assert!(matches!(
        check_dir_policy(0, 0, 0o775, false, 1000, false, |_, _| true, || true),
        Err(UpdaterError::UnsafePath(_))
    ));

    // 2. Confinement establishment: 0700 always confines (ACL_MASK == 0 masks extended ACLs);
    //    0750 / 0770 confines ONLY with strict UPG AND no extended POSIX ACL.
    assert_eq!(
        check_dir_policy(1000, 100, 0o700, true, 1000, false, |_, _| false, || false),
        Ok(true)
    );
    assert_eq!(
        check_dir_policy(1000, 1000, 0o750, true, 1000, false, |_, _| true, || true),
        Ok(true)
    );
    assert_eq!(
        check_dir_policy(1000, 1000, 0o750, true, 1000, false, |_, _| true, || false),
        Ok(false)
    );
    assert_eq!(
        check_dir_policy(1000, 100, 0o750, true, 1000, false, |_, _| false, || true),
        Ok(false)
    );
    assert_eq!(
        check_dir_policy(1000, 1000, 0o770, true, 1000, false, |_, _| true, || true),
        Ok(true)
    );
    assert!(matches!(
        check_dir_policy(1000, 1000, 0o770, true, 1000, false, |_, _| true, || false),
        Err(UpdaterError::UnsafePath(_))
    ));
    assert!(matches!(
        check_dir_policy(1000, 100, 0o770, true, 1000, false, |_, _| false, || true),
        Err(UpdaterError::UnsafePath(_))
    ));

    // 3. Beneath a confined ancestor, euid-owned 0777 and 0775 children are allowed,
    //    while non-euid children are still rejected.
    assert_eq!(
        check_dir_policy(1000, 1000, 0o777, true, 1000, true, |_, _| false, || false),
        Ok(true)
    );
    assert_eq!(
        check_dir_policy(1000, 100, 0o775, true, 1000, true, |_, _| false, || false),
        Ok(true)
    );
    assert!(matches!(
        check_dir_policy(1001, 1001, 0o755, true, 1000, true, |_, _| true, || true),
        Err(UpdaterError::UnsafePath(_))
    ));

    // 4. Real on-disk fd checks via ensure_dir_nofollow_with_upg / open_existing_dir_nofollow_with_upg.
    {
        use crate::install::{ensure_dir_nofollow_with_upg, open_existing_dir_nofollow_with_upg};
        use rustix::fd::AsFd;
        use rustix::fs::Mode;
        use std::os::unix::fs::PermissionsExt;

        let tmp = canonical_test_root();
        let euid = rustix::process::geteuid().as_raw();
        let (base_fd, _) = walk_dir_nofollow(tmp.path(), tmp.path(), euid).unwrap();
        let sub = tmp.path().join("sub");
        std::fs::create_dir(&sub).unwrap();
        let m755 = Mode::RUSR
            | Mode::WUSR
            | Mode::XUSR
            | Mode::RGRP
            | Mode::XGRP
            | Mode::ROTH
            | Mode::XOTH;

        // 0775 unconfined: rejected when non-UPG, accepted when strict UPG.
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o775)).unwrap();
        assert!(matches!(
            ensure_dir_nofollow_with_upg(base_fd.as_fd(), &["sub"], euid, m755, false, |_, _| {
                false
            }),
            Err(UpdaterError::UnsafePath(_))
        ));
        assert!(matches!(
            open_existing_dir_nofollow_with_upg(base_fd.as_fd(), &["sub"], euid, false, |_, _| {
                false
            }),
            Err(UpdaterError::UnsafePath(_))
        ));
        let (_, conf) =
            ensure_dir_nofollow_with_upg(base_fd.as_fd(), &["sub"], euid, m755, false, |_, _| true)
                .unwrap();
        assert!(!conf);
        assert!(
            open_existing_dir_nofollow_with_upg(base_fd.as_fd(), &["sub"], euid, false, |_, _| {
                true
            })
            .is_ok()
        );

        // 0777 unconfined: ALWAYS rejected even with strict UPG; accepted ONLY when confined.
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(matches!(
            ensure_dir_nofollow_with_upg(base_fd.as_fd(), &["sub"], euid, m755, false, |_, _| true),
            Err(UpdaterError::UnsafePath(_))
        ));
        let (_, conf_yes) =
            ensure_dir_nofollow_with_upg(base_fd.as_fd(), &["sub"], euid, m755, true, |_, _| false)
                .unwrap();
        assert!(conf_yes);
        assert!(
            open_existing_dir_nofollow_with_upg(base_fd.as_fd(), &["sub"], euid, true, |_, _| {
                false
            })
            .is_ok()
        );

        // 0750 ancestor with strict UPG confines descendants (allowing 0777 child); without UPG it does not.
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o750)).unwrap();
        let nested = sub.join("nested");
        std::fs::create_dir(&nested).unwrap();
        std::fs::set_permissions(&nested, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(matches!(
            open_existing_dir_nofollow_with_upg(
                base_fd.as_fd(),
                &["sub", "nested"],
                euid,
                false,
                |_, _| false
            ),
            Err(UpdaterError::UnsafePath(_))
        ));
        assert!(
            open_existing_dir_nofollow_with_upg(
                base_fd.as_fd(),
                &["sub", "nested"],
                euid,
                false,
                |_, _| true
            )
            .is_ok()
        );
    }
}

#[test]
fn swap_and_rollback_honor_0700_confined_0777_icons_and_0775_gitturtle_dirs() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    let tmp = canonical_test_root();
    let home = tmp.path().join("home");
    let xdg = home.join(".local/share");
    std::fs::create_dir_all(home.join(".local/bin")).unwrap();
    std::fs::create_dir_all(xdg.join("gitturtle/licenses")).unwrap();
    std::fs::create_dir_all(xdg.join("icons/hicolor/64x64/apps")).unwrap();

    // Mirror Pop!_OS / Ubuntu host layout: 0700 ~/.local/share containing 0777 icons and 0775 gitturtle.
    std::fs::set_permissions(&xdg, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::set_permissions(xdg.join("icons"), std::fs::Permissions::from_mode(0o777)).unwrap();
    std::fs::set_permissions(
        xdg.join("gitturtle"),
        std::fs::Permissions::from_mode(0o775),
    )
    .unwrap();

    let bin = home.join(".local/bin/gitturtle");
    std::fs::write(&bin, b"OLD-BIN-V1").unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(
        xdg.join("gitturtle/build-info.json"),
        br#"{"version":"0.1.0"}"#,
    )
    .unwrap();
    std::fs::write(xdg.join("gitturtle/README.md"), b"OLD-README").unwrap();
    std::fs::write(xdg.join("gitturtle/licenses/LICENSE"), b"old-mit").unwrap();
    std::fs::write(xdg.join(format!("icons/{APPLICATION_ID}.png")), b"OLD-ICON").unwrap();

    let meta = std::fs::symlink_metadata(&bin).unwrap();
    let exe_id = Some((meta.dev(), meta.ino()));

    let k1 = test_key_l1();
    let stem = expected_linux_bundle_stem("0.1.1", TEST_REV, LINUX_TARGET_X86_64).unwrap();

    let mut tb = TarBuilder::new();
    tb.add_dir(&format!("{stem}/"), 0o755);
    tb.add_file(&format!("{stem}/bin/gitturtle"), 0o755, b"NEW-BIN-V2");
    tb.add_file(
        &format!("{stem}/build-info.json"),
        0o644,
        br#"{"version":"0.1.1"}"#,
    );
    tb.add_file(&format!("{stem}/README.md"), 0o644, b"NEW-README");
    tb.add_file(&format!("{stem}/licenses/LICENSE"), 0o644, b"new-mit");
    tb.add_file(&format!("{stem}/icons/app-icon.png"), 0o644, b"NEW-ICON");
    let archive_bytes = tb.finish_gz();

    let (transport, ring, installed) =
        signed_fixture(&k1, &k1, &archive_bytes, "2026-12-15T18:00:00Z");
    let cancel = AtomicBool::new(false);
    let CheckOutcome::UpdateAvailable {
        manifest, keynum, ..
    } = check_for_linux_update(&transport, &ring, &installed, 1, &cancel).unwrap()
    else {
        panic!("expected update available");
    };

    let mut paths = InstallPaths::new(home, xdg.clone());
    paths.skip_elf_and_probe_for_test = true;

    // 1. Apply succeeds across 0700 ~/.local/share -> 0777 icons & 0775 gitturtle,
    //    and explicit rollback also succeeds across those exact confined dirs.
    let staged = stage_linux_update(
        &transport, &ring, &installed, 1, &manifest, keynum, &paths, exe_id, &cancel, None,
    )
    .unwrap();
    let applied = staged.apply().unwrap();
    assert_eq!(std::fs::read(&bin).unwrap(), b"NEW-BIN-V2");
    assert_eq!(
        std::fs::read(xdg.join(format!("icons/{APPLICATION_ID}.png"))).unwrap(),
        b"NEW-ICON"
    );
    applied.rollback().unwrap();
    assert_eq!(std::fs::read(&bin).unwrap(), b"OLD-BIN-V1");
    assert_eq!(
        std::fs::read(xdg.join(format!("icons/{APPLICATION_ID}.png"))).unwrap(),
        b"OLD-ICON"
    );
    assert_eq!(
        std::fs::read(xdg.join("gitturtle/build-info.json")).unwrap(),
        br#"{"version":"0.1.0"}"#
    );

    // 2. Clean apply + cleanup_staging leaves new icon & metadata intact.
    let staged = stage_linux_update(
        &transport, &ring, &installed, 1, &manifest, keynum, &paths, exe_id, &cancel, None,
    )
    .unwrap();
    let applied = staged.apply().unwrap();
    applied.cleanup_staging();
    assert_eq!(std::fs::read(&bin).unwrap(), b"NEW-BIN-V2");
    assert_eq!(
        std::fs::read(xdg.join(format!("icons/{APPLICATION_ID}.png"))).unwrap(),
        b"NEW-ICON"
    );
}

#[test]
fn extra_security_edge_cases_manifest_tar_elf_and_swap() {
    // Manifest edge cases: BOM, schema_version, application, uppercase hex, empty/unknown targets, nested array dup key.
    let raw = sample_manifest_json(
        "0.1.1",
        2,
        TEST_REV,
        "2026-12-15T18:00:00Z",
        "Clean summary",
        512,
        TEST_SHA,
        512,
        TEST_SHA,
    );
    let mut with_bom = b"\xEF\xBB\xBF".to_vec();
    with_bom.extend_from_slice(&raw);
    assert!(matches!(
        parse_linux_manifest_strict(&with_bom),
        Err(UpdaterError::InvalidManifest(_))
    ));

    let text = String::from_utf8(raw).unwrap();
    assert!(matches!(
        parse_linux_manifest_strict(
            text.replace("\"schema_version\": 1", "\"schema_version\": 2")
                .as_bytes()
        ),
        Err(UpdaterError::InvalidManifest(_))
    ));
    assert!(matches!(
        parse_linux_manifest_strict(text.replace(APPLICATION_ID, "com.evil.App").as_bytes()),
        Err(UpdaterError::InvalidManifest(_))
    ));
    assert!(matches!(
        parse_linux_manifest_strict(text.replace(TEST_SHA, &TEST_SHA.to_uppercase()).as_bytes()),
        Err(UpdaterError::InvalidManifest(_))
    ));
    assert!(matches!(
        parse_linux_manifest_strict(text.replace("\"size\": 512", "\"size\": 0").as_bytes()),
        Err(UpdaterError::InvalidManifest(_))
    ));
    assert!(matches!(
        parse_linux_manifest_strict(
            text.replace(
                "\"size\": 512",
                &format!("\"size\": {}", MAX_ARCHIVE_BYTES + 1)
            )
            .as_bytes()
        ),
        Err(UpdaterError::SizeCapExceeded(_))
    ));
    assert_eq!(
        parse_unique_json_object(br#"{"arr":[{"a":1,"a":2}]}"#, 1024),
        Err(UpdaterError::DuplicateJsonKey)
    );
    let deep = format!(
        "{}{}",
        "{\"a\":".repeat(40),
        "1".to_owned() + &"}".repeat(40)
    );
    assert!(matches!(
        parse_unique_json_object(deep.as_bytes(), 4096),
        Err(UpdaterError::InvalidManifest(_))
    ));

    // Non-canonical base64 padding bits rejected.
    let mut non_canon_key = test_key_l1().public_key_b64().into_bytes();
    assert_eq!(non_canon_key.len(), 56);
    // Flip an unused base64 padding bit on line 4 (64 bytes -> 88 chars, ending in "==").
    let sig = test_key_l1().sign_prehashed(b"abc", "tc", "uc");
    let mut lines: Vec<String> = String::from_utf8(sig)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(lines[3].len(), 88);
    assert!(lines[3].ends_with("=="));
    let mut l3b = lines[3].as_bytes().to_vec();
    // 'B' has base64 value 1 (non-zero trailing padding bit before "==").
    l3b[85] = b'B';
    lines[3] = String::from_utf8(l3b).unwrap();
    let sig_str = format!("{}\n", lines.join("\n"));
    assert!(matches!(
        ParsedSignature::decode_strict(sig_str.as_bytes()),
        Err(UpdaterError::InvalidSignature(_))
    ));
    non_canon_key[0] = b' ';
    assert!(matches!(
        KeyRing::from_base64_keys(&[std::str::from_utf8(&non_canon_key).unwrap()]),
        Err(UpdaterError::InvalidKeyRing(_))
    ));

    // Multi-block (> 128 B) BLAKE2b prehashed signature round-trip.
    let big_msg = vec![0x5Au8; 4096];
    let k1 = test_key_l1();
    let k1_pub = k1.public_key_b64();
    let ring = KeyRing::from_base64_keys(&[&k1_pub]).unwrap();
    let big_sig = k1.sign_prehashed(&big_msg, "app=test", "big");
    assert_eq!(
        verify_bytes_with_comment(&ring, &big_msg, &big_sig, "app=test").unwrap(),
        k1.keynum
    );
    let empty_sig = k1.sign_prehashed(b"", "app=empty", "empty");
    assert_eq!(
        verify_bytes_with_comment(&ring, b"", &empty_sig, "app=empty").unwrap(),
        k1.keynum
    );

    // Tarball: base-256 size, bad checksum, exec bit on SHA256SUMS, missing required member.
    let stem = "GitTurtle-0.1.1-0123456789ab-linux-x86_64-release";
    let mut bad_helper = TarBuilder::new();
    bad_helper.add_file(&format!("{stem}/bin/gitturtle"), 0o755, b"a");
    bad_helper.add_file(&format!("{stem}/build-info.json"), 0o644, b"{}");
    bad_helper.add_file(&format!("{stem}/README.md"), 0o644, b"r");
    bad_helper.add_file(&format!("{stem}/SHA256SUMS"), 0o755, b"s");
    assert!(matches!(
        validate_tar_gz_stream(bad_helper.finish_gz().as_slice(), stem),
        Err(UpdaterError::InvalidArchive(_))
    ));

    let mut missing_req = TarBuilder::new();
    missing_req.add_file(&format!("{stem}/bin/gitturtle"), 0o755, b"a");
    missing_req.add_file(&format!("{stem}/build-info.json"), 0o644, b"{}");
    assert!(matches!(
        validate_tar_gz_stream(missing_req.finish_gz().as_slice(), stem),
        Err(UpdaterError::InvalidArchive(_))
    ));

    let mut base256_hdr = [0u8; 512];
    let name = format!("{stem}/README.md");
    base256_hdr[..name.len()].copy_from_slice(name.as_bytes());
    write!(&mut base256_hdr[100..107], "{:07o}", 0o644).unwrap();
    base256_hdr[124] = 0x80; // GNU base-256 size marker
    base256_hdr[148..156].fill(b' ');
    base256_hdr[156] = b'0';
    let sum: u32 = base256_hdr.iter().map(|&b| u32::from(b)).sum();
    write!(&mut base256_hdr[148..154], "{sum:06o}").unwrap();
    let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
    enc.write_all(&base256_hdr).unwrap();
    enc.write_all(&[0u8; 1024]).unwrap();
    let base256_gz = enc.finish().unwrap();
    assert!(matches!(
        validate_tar_gz_stream(base256_gz.as_slice(), stem),
        Err(UpdaterError::InvalidArchive(_))
    ));

    // ELF64: relative PT_INTERP and non-NUL-terminated PT_INTERP and ET_REL rejected.
    assert!(matches!(
        inspect_elf64_bytes(
            &build_elf64(3, 62, Some(b"ld-linux.so\0"), &[]),
            LINUX_TARGET_X86_64
        ),
        Err(UpdaterError::InvalidElf(_))
    ));
    assert!(matches!(
        inspect_elf64_bytes(
            &build_elf64(3, 62, Some(b"/lib64/ld.so"), &[]),
            LINUX_TARGET_X86_64
        ),
        Err(UpdaterError::InvalidElf(_))
    ));
    assert!(matches!(
        inspect_elf64_bytes(
            &build_elf64(1, 62, Some(b"/lib64/ld.so\0"), &[]),
            LINUX_TARGET_X86_64
        ),
        Err(UpdaterError::InvalidElf(_))
    ));

    // Staging rejects tampered archive, symlinked ~/.local/bin/gitturtle, and inode drift before apply.
    let l1 = test_key_l1();
    let l2 = test_key_l2();
    let archive_gz = minimal_valid_bundle_gz(stem, b"NEW-V2", &[("LICENSE", b"mit")]);
    let (mut transport, ring, installed) =
        signed_fixture(&l1, &l1, &archive_gz, "2026-12-16T00:00:00Z");
    let cancel = AtomicBool::new(false);
    let CheckOutcome::UpdateAvailable {
        manifest,
        keynum,
        asset,
        ..
    } = check_for_linux_update(&transport, &ring, &installed, 1, &cancel).unwrap()
    else {
        panic!("expected update");
    };

    let tmp = canonical_test_root();
    let (home, xdg, bin) = setup_fake_home(tmp.path());
    let mut paths = InstallPaths::new(home.clone(), xdg);
    paths.skip_elf_and_probe_for_test = true;
    use std::os::unix::fs::MetadataExt;
    let st = std::fs::metadata(&bin).unwrap();
    let exe_id = Some((st.dev(), st.ino()));

    // Tamper 1 byte inside archive payload -> InvalidSignature.
    let mut bad_archive = archive_gz.clone();
    bad_archive[0] ^= 0x01;
    transport.entries.insert(asset.url.clone(), bad_archive);
    assert!(matches!(
        stage_linux_update(
            &transport, &ring, &installed, 1, &manifest, keynum, &paths, exe_id, &cancel, None,
        ),
        Err(UpdaterError::InvalidSignature(_))
    ));
    transport.entries.insert(asset.url, archive_gz.clone());

    // Replace binary inode between stage and apply -> UnsafePath before swap!
    let staged = stage_linux_update(
        &transport, &ring, &installed, 1, &manifest, keynum, &paths, exe_id, &cancel, None,
    )
    .unwrap();
    let replacement = home.join(".local/bin/other");
    std::fs::write(&replacement, b"INTERLOPER").unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&replacement, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::rename(&replacement, &bin).unwrap();
    assert!(matches!(staged.apply(), Err(UpdaterError::UnsafePath(_))));
    assert_eq!(std::fs::read(&bin).unwrap(), b"INTERLOPER");

    // Dual-key rotation end-to-end: L2 signs both manifest & archive under `[L1, L2]`.
    let (rot_transport, _, _) = signed_fixture(&l2, &l2, &archive_gz, "2026-12-16T00:00:00Z");
    let p1 = l1.public_key_b64();
    let p2 = l2.public_key_b64();
    let dual_ring = KeyRing::from_base64_keys(&[&p1, &p2]).unwrap();
    let CheckOutcome::UpdateAvailable {
        manifest: rot_manifest,
        keynum: rot_keynum,
        ..
    } = check_for_linux_update(&rot_transport, &dual_ring, &installed, 1, &cancel).unwrap()
    else {
        panic!("expected update under L2");
    };
    assert_eq!(rot_keynum, l2.keynum);
    let st2 = std::fs::metadata(&bin).unwrap();
    let rot_staged = stage_linux_update(
        &rot_transport,
        &dual_ring,
        &installed,
        1,
        &rot_manifest,
        rot_keynum,
        &paths,
        Some((st2.dev(), st2.ino())),
        &cancel,
        None,
    )
    .unwrap();
    rot_staged.cleanup();

    // Symlinked bin/gitturtle rejected.
    let target = tmp.path().join("real-bin");
    std::fs::write(&target, b"real").unwrap();
    std::fs::remove_file(&bin).unwrap();
    std::os::unix::fs::symlink(&target, &bin).unwrap();
    assert!(matches!(
        stage_linux_update(
            &transport, &ring, &installed, 1, &manifest, keynum, &paths, None, &cancel, None,
        ),
        Err(UpdaterError::UnsafePath(_))
    ));

    // Error Display includes https://gitturtle.com for TransportUnavailable.
    let msg = UpdaterError::TransportUnavailable("missing curl").to_string();
    assert!(msg.contains("https://gitturtle.com"));
}

#[test]
fn mock_curl_handles_http_status_cancel_and_http_proxy_without_proxy_tlsv12() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = canonical_test_root();
    let args_log = tmp.path().join("args.txt");
    let mock = tmp.path().join("mock-curl2.sh");
    let script = format!(
        r#"#!/bin/sh
set -eu
printf '%s\n' "$@" > "{args_log}"
header_file=""
prev=""
last=""
for arg in "$@"; do
  if [ "$prev" = "-D" ]; then header_file="$arg"; fi
  prev="$arg"
  last="$arg"
done
case "$last" in
  https://gitturtle.com/updates/linux.json)
    printf 'HTTP/1.1 200 OK\r\n\r\n' > "$header_file"
    printf 'ok'
    ;;
  https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/dup.tar.gz)
    printf 'HTTP/1.1 302 Found\r\nLocation: https://objects.githubusercontent.com/a\r\nLocation: https://objects.githubusercontent.com/b\r\n\r\n' > "$header_file"
    ;;
  https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/rel.tar.gz)
    printf 'HTTP/1.1 302 Found\r\nLocation: /relative\r\n\r\n' > "$header_file"
    ;;
  https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/slow.tar.gz)
    sleep 5
    ;;
  *)
    printf 'HTTP/1.1 503 Service Unavailable\r\n\r\n' > "$header_file"
    ;;
esac
"#,
        args_log = args_log.display(),
    );
    std::fs::write(&mock, script).unwrap();
    std::fs::set_permissions(&mock, std::fs::Permissions::from_mode(0o755)).unwrap();

    let transport = CurlTransport::with_binary(mock, "0.1.0".to_owned())
        .with_proxy_env(Some("http://proxy.internal:3128".to_owned()), None);
    let cancel = AtomicBool::new(false);

    assert_eq!(
        transport
            .fetch_bytes(
                LINUX_MANIFEST_URL,
                RequestKind::LinuxManifest,
                16,
                10,
                &cancel
            )
            .unwrap(),
        b"ok"
    );
    let args = std::fs::read_to_string(&args_log).unwrap();
    assert!(!args.contains("--proxy-tlsv1.2"));

    assert_eq!(
        transport.fetch_bytes(
            "https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/missing.tar.gz",
            RequestKind::PayloadInitial,
            16,
            10,
            &cancel,
        ),
        Err(UpdaterError::HttpStatus(503))
    );
    assert!(matches!(
        transport.fetch_bytes(
            "https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/dup.tar.gz",
            RequestKind::PayloadInitial,
            16,
            10,
            &cancel,
        ),
        Err(UpdaterError::RedirectDisallowed(_))
    ));
    assert!(matches!(
        transport.fetch_bytes(
            "https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/rel.tar.gz",
            RequestKind::PayloadInitial,
            16,
            10,
            &cancel,
        ),
        Err(UpdaterError::RedirectDisallowed(_))
    ));

    // Pre-cancelled returns Cancelled immediately.
    let cancelled = AtomicBool::new(true);
    assert_eq!(
        transport.fetch_bytes(
            LINUX_MANIFEST_URL,
            RequestKind::LinuxManifest,
            16,
            10,
            &cancelled
        ),
        Err(UpdaterError::Cancelled)
    );

    // Timeout kills process group promptly (1 s timeout against `sleep 5`).
    assert!(matches!(
        transport.fetch_bytes(
            "https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/slow.tar.gz",
            RequestKind::PayloadInitial,
            16,
            1,
            &cancel,
        ),
        Err(UpdaterError::Timeout(_))
    ));
}

// ---------------------------------------------------------------------------
// Property-Based (`proptest`) Fuzz-Safety & Monotonicity Suites
// ---------------------------------------------------------------------------

proptest! {
    #[test]
    fn prop_manifest_parser_never_panics(bytes in prop::collection::vec(any::<u8>(), 0..512)) {
        let _ = parse_linux_manifest_strict(&bytes);
        let _ = parse_unique_json_object(&bytes, 1024);
    }

    #[test]
    fn prop_url_validators_never_accept_http_or_control(input in ".*") {
        if !input.starts_with("https://") || input.bytes().any(|b| b <= 0x20 || b == 0x7F) {
            prop_assert!(validate_payload_redirect_url(&input).is_err());
            prop_assert!(validate_linux_manifest_url(&input).is_err());
            prop_assert!(validate_macos_appcast_url(&input).is_err());
        }
    }

    #[test]
    fn prop_semver_roundtrip_and_anti_rollback_monotonic(
        a_maj in 0u64..1000,
        a_min in 0u64..1000,
        a_pat in 0u64..1000,
        b_maj in 0u64..1000,
        b_min in 0u64..1000,
        b_pat in 0u64..1000,
        inst_build in 1u64..10_000,
        high_build in 0u64..10_000,
        cand_build in 0u64..10_000,
    ) {
        let va = SemVer { major: a_maj, minor: a_min, patch: a_pat };
        let vb = SemVer { major: b_maj, minor: b_min, patch: b_pat };
        prop_assert_eq!(SemVer::parse_strict(&va.to_string()).unwrap(), va);
        let accepted = check_candidate_upgrade(va, inst_build, high_build, vb, cand_build).is_ok();
        let expected = cand_build >= 1 && cand_build > inst_build.max(high_build) && vb > va;
        prop_assert_eq!(accepted, expected);
    }

    #[test]
    fn prop_rfc3339_never_panics_and_valid_dates_monotonic(
        s in ".*",
        year in 1970i64..2200,
        month in 1i64..=12,
        day in 1i64..=28,
        hour in 0i64..=23,
        min in 0i64..=59,
        sec in 0i64..=58,
    ) {
        let _ = parse_rfc3339_utc_unix(&s);
        let t1 = format!("{year:04}-{month:02}-{day:02}T{hour:02}:{min:02}:{sec:02}Z");
        let t2 = format!("{year:04}-{month:02}-{day:02}T{hour:02}:{min:02}:{:02}Z", sec + 1);
        let u1 = parse_rfc3339_utc_unix(&t1).unwrap();
        let u2 = parse_rfc3339_utc_unix(&t2).unwrap();
        prop_assert_eq!(u2 - u1, 1);
    }

    #[test]
    fn prop_tar_and_elf_parsers_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..1024)) {
        let _ = validate_tar_gz_stream(bytes.as_slice(), "GitTurtle-0.1.1-0123456789ab-linux-x86_64-release");
        let _ = inspect_elf64_bytes(&bytes, LINUX_TARGET_X86_64);
        let _ = inspect_elf64_bytes(&bytes, LINUX_TARGET_AARCH64);
    }

    #[test]
    fn prop_minisign_decode_and_headers_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..512)) {
        let _ = ParsedSignature::decode_strict(&bytes);
        let _ = parse_http_headers(&bytes);
    }
}
