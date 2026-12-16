//! Typed, sanitized error boundary for `gitturtle-updater`.
//!
//! Error messages carry only static ASCII descriptions (plus numeric HTTP status
//! codes) so untrusted comments, proxy URLs, credentials, or external diagnostic
//! strings can never leak into logs or user-facing notices.

use core::fmt;

/// All errors returned by `gitturtle-updater`.
///
/// Deriving [`Copy`] enforces at compile time that no variant can hold heap-allocated
/// untrusted strings (stderr, proxy URLs, credentials, or manifest comments).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum UpdaterError {
    /// A URL failed strict HTTPS or allowlist validation.
    InvalidUrl(&'static str),
    /// An HTTP redirect was forbidden or targeted a disallowed host or format.
    RedirectDisallowed(&'static str),
    /// The HTTP redirect chain exceeded `MAX_REDIRECTS`.
    TooManyRedirects,
    /// A response, signature, archive, or extracted payload exceeded its byte or entry cap.
    SizeCapExceeded(&'static str),
    /// A signature was malformed or failed cryptographic verification.
    InvalidSignature(&'static str),
    /// A legacy non-prehashed (`Ed`) minisign signature was rejected.
    LegacySignatureRejected,
    /// The signature key identifier was untrusted or differed from the manifest signing key.
    KeyMismatch,
    /// The verified trusted comment did not match the exact canonical expected string.
    TrustedCommentMismatch,
    /// The configured trusted key ring was empty, malformed, or held duplicate key identifiers.
    InvalidKeyRing(&'static str),
    /// The update manifest failed strict schema or syntax validation.
    InvalidManifest(&'static str),
    /// A JSON object contained a duplicate key.
    DuplicateJsonKey,
    /// The update channel is not supported by this client.
    UnsupportedChannel,
    /// The manifest does not advertise a supported asset for the requested target triple.
    UnsupportedTarget,
    /// The candidate build or version does not strictly advance past the anti-rollback floor.
    RollbackRejected(&'static str),
    /// Plain text failed UTF-8, length, control-character, or bidirectional-character checks.
    InvalidText(&'static str),
    /// The server returned a non-200 HTTP status code.
    HttpStatus(u16),
    /// The fixed system HTTPS transport binary was missing or unsafe to execute.
    TransportUnavailable(&'static str),
    /// The HTTPS transport failed before completing a verified response.
    TransportFailed(&'static str),
    /// The operation was cancelled by the caller.
    Cancelled,
    /// A network or subprocess operation exceeded its deadline.
    Timeout(&'static str),
    /// A filesystem path was non-canonical, symlinked, misowned, or writable by other users.
    UnsafePath(&'static str),
    /// Another update or backup-cleanup operation already holds the exclusive update lock.
    AlreadyLocked,
    /// The `.tar.gz` update archive violated structural or allowlist rules.
    InvalidArchive(&'static str),
    /// The staged Linux binary failed ELF64 header or dynamic-section validation.
    InvalidElf(&'static str),
    /// The staged binary's `--build-info` identity did not match the signed manifest.
    IdentityMismatch(&'static str),
    /// An update swap or rollback failed and could not cleanly restore the prior state.
    SwapFailed(&'static str),
    /// An update swap failed and the prior installation was restored from backups.
    SwapRolledBack(&'static str),
    /// Launching the newly installed executable failed.
    RelaunchFailed(&'static str),
    /// The current installation cannot self-update safely.
    NotSelfUpdatable(&'static str),
    /// A local filesystem or operating-system I/O operation failed.
    Io(&'static str),
}

impl fmt::Display for UpdaterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUrl(msg) => write!(f, "invalid update URL: {msg}"),
            Self::RedirectDisallowed(msg) => write!(f, "update redirect rejected: {msg}"),
            Self::TooManyRedirects => f.write_str("update request exceeded maximum redirect hops"),
            Self::SizeCapExceeded(msg) => write!(f, "update size limit exceeded: {msg}"),
            Self::InvalidSignature(msg) => write!(f, "invalid update signature: {msg}"),
            Self::LegacySignatureRejected => {
                f.write_str("legacy non-prehashed minisign signature is not allowed")
            }
            Self::KeyMismatch => f.write_str("update signature key is untrusted or mismatched"),
            Self::TrustedCommentMismatch => {
                f.write_str("update signature trusted comment does not match manifest metadata")
            }
            Self::InvalidKeyRing(msg) => write!(f, "invalid updater key ring: {msg}"),
            Self::InvalidManifest(msg) => write!(f, "invalid update manifest: {msg}"),
            Self::DuplicateJsonKey => f.write_str("duplicate JSON key in update metadata"),
            Self::UnsupportedChannel => f.write_str("unsupported update channel"),
            Self::UnsupportedTarget => f.write_str("unsupported update target platform"),
            Self::RollbackRejected(msg) => write!(f, "update rollback check failed: {msg}"),
            Self::InvalidText(msg) => write!(f, "invalid update text: {msg}"),
            Self::HttpStatus(code) => write!(f, "update server returned HTTP {code}"),
            Self::TransportUnavailable(msg) => {
                write!(
                    f,
                    "update transport unavailable ({msg}); download updates manually from https://gitturtle.com"
                )
            }
            Self::TransportFailed(msg) => write!(f, "update download failed: {msg}"),
            Self::Cancelled => f.write_str("update operation was cancelled"),
            Self::Timeout(msg) => write!(f, "update operation timed out: {msg}"),
            Self::UnsafePath(msg) => write!(f, "unsafe update path: {msg}"),
            Self::AlreadyLocked => f.write_str("another GitTurtle update is already in progress"),
            Self::InvalidArchive(msg) => write!(f, "invalid update archive: {msg}"),
            Self::InvalidElf(msg) => write!(f, "invalid Linux executable: {msg}"),
            Self::IdentityMismatch(msg) => write!(f, "update build identity mismatch: {msg}"),
            Self::SwapFailed(msg) => {
                write!(f, "update installation failed without rollback: {msg}")
            }
            Self::SwapRolledBack(msg) => {
                write!(f, "update installation failed and was rolled back: {msg}")
            }
            Self::RelaunchFailed(msg) => write!(f, "failed to relaunch updated GitTurtle: {msg}"),
            Self::NotSelfUpdatable(msg) => write!(f, "installation cannot self-update: {msg}"),
            Self::Io(msg) => write!(f, "update I/O error: {msg}"),
        }
    }
}

impl std::error::Error for UpdaterError {}

const _: fn() = || {
    fn assert_copy<T: Copy>() {}
    assert_copy::<UpdaterError>();
};
