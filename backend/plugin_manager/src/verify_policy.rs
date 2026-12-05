//! Explicit digest-verification policy for artifact installs.
//!
//! The historical contract — every artifact must match a caller-supplied
//! SHA-256 — is preserved as the *default*: [`VerificationPolicy::RequireDigest`].
//! A caller may opt into [`VerificationPolicy::AllowUnsigned`] for a **trusted
//! remote source** whose upstream does not publish a digest. That relaxation
//! only drops the digest *comparison*: the download and extraction byte caps,
//! the entry cap, the path-traversal and symlink screening and the caller's
//! post-extraction verifier all keep running unchanged.
//!
//! "Trusted remote" means an `https://` URL, or a plaintext `http://` URL on
//! loopback ([`crate::artifact_download::validate_remote_url`] is the single
//! scheme authority). A local filesystem path is *not* an authenticated
//! transport, so an unsigned local artifact is rejected — supply its digest
//! instead. The policy type carries no business vocabulary: it is equally usable
//! by the conversation-adapter market, the ACP market and any future market.

use crate::artifact::{normalize_sha256, ArtifactSource, ArtifactSpec};
use crate::artifact_download::validate_remote_url;
use crate::error::RegistryError;

/// How strictly an artifact's SHA-256 must be enforced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VerificationPolicy {
    /// Default. A SHA-256 is mandatory and a mismatch aborts the install.
    #[default]
    RequireDigest,
    /// A trusted remote source (HTTPS, or loopback HTTP) may omit its digest.
    ///
    /// Every other safety rail still applies; only the digest comparison is
    /// skipped, and a digest that *is* supplied is still enforced.
    AllowUnsigned,
}

impl VerificationPolicy {
    /// Stable label for logs and diagnostics.
    pub fn label(self) -> &'static str {
        match self {
            Self::RequireDigest => "require-digest",
            Self::AllowUnsigned => "allow-unsigned",
        }
    }

    /// Whether this policy tolerates a missing digest at all.
    pub fn permits_unsigned(self) -> bool {
        matches!(self, Self::AllowUnsigned)
    }
}

/// Resolves the digest the installer must enforce, if any.
///
/// * [`VerificationPolicy::RequireDigest`] → the digest is mandatory; a blank
///   one is [`RegistryError::ArtifactHashMissing`] and a malformed one is
///   [`RegistryError::ArtifactHashInvalid`].
/// * [`VerificationPolicy::AllowUnsigned`] with a supplied digest → still
///   enforced (an explicitly published checksum is never weakened).
/// * [`VerificationPolicy::AllowUnsigned`] with a blank digest → `None`, but only
///   for a trusted remote source; a local path or a plaintext public URL is
///   rejected with [`RegistryError::ArtifactInsecureSource`].
pub(crate) fn expected_digest(spec: &ArtifactSpec) -> Result<Option<String>, RegistryError> {
    let provided = spec.sha256.trim();
    match spec.verification {
        VerificationPolicy::RequireDigest => Ok(Some(normalize_sha256(provided)?)),
        VerificationPolicy::AllowUnsigned => {
            if provided.is_empty() {
                ensure_unsigned_source_trusted(&spec.source)?;
                Ok(None)
            } else {
                Ok(Some(normalize_sha256(provided)?))
            }
        }
    }
}

/// Rejects an unsigned artifact whose source is not an authenticated transport.
fn ensure_unsigned_source_trusted(source: &ArtifactSource) -> Result<(), RegistryError> {
    match source {
        ArtifactSource::Remote { url } => validate_remote_url(url),
        ArtifactSource::Local { path } => Err(RegistryError::ArtifactInsecureSource {
            // A local path has no transport to authenticate; surface it as a
            // file URL so the error message stays coherent.
            url: format!("file://{}", path.display()),
        }),
    }
}

#[cfg(test)]
#[path = "verify_policy_tests.rs"]
mod tests;
