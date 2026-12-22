#![cfg_attr(test, allow(clippy::disallowed_methods))]
//! Database-free plugin substrate for AssetIWeave.
//!
//! `plugin_manager` is the lowest layer every plugin surface (conversation
//! adapter market today, ACP providers tomorrow) builds on. It owns five
//! concerns and nothing else:
//!
//! 1. **Fetching a registry document** — async HTTP only, with byte caps,
//!    timeouts and redirect handling folded into [`RegistryClient`].
//! 2. **Caching that document on disk** — raw bytes plus ETag and fetch
//!    timestamp under `$ASSETIWEAVE_HOME/cache/plugin-registry/<namespace>/`,
//!    with conditional revalidation and offline reuse.
//! 3. **Judging versions** — [`UpdateStatus`] is the single strict-SemVer
//!    authority, so no surface compares version strings by hand.
//! 4. **Declaring enablement** — [`EnabledPluginsStore`] owns
//!    `$ASSETIWEAVE_HOME/plugins.json`, and [`normalize_plugin_id`] is the one
//!    legacy-id rewrite shared by SQL, disk renames and that file.
//! 5. **Installing an artifact** — [`ArtifactInstaller`] streams a `.zip`,
//!    `.tar.gz` or single binary, enforces a SHA-256 that is mandatory by
//!    default ([`VerificationPolicy::RequireDigest`]) or explicitly waived for
//!    a trusted remote source ([`VerificationPolicy::AllowUnsigned`]), plus byte
//!    and entry caps, screens every entry (zip-slip, symlinks, case collisions)
//!    and promotes the result with an atomic swap that rolls back to the
//!    previous version on failure.
//! 6. **Removing a managed version directory** — [`ManagedRoot`] removes a
//!    version tree strictly inside a package root, refusing `..`, absolute
//!    escapes and symlink escapes before touching the disk, then deletes via an
//!    atomic rename so a failure never leaves a half-deleted live version.
//!
//! The crate is deliberately narrow: zero `sqlx`, zero knowledge of
//! conversations, agents or Tauri. It must not depend on any other backend
//! business crate (ADR-0024 keeps the dependency DAG acyclic and pushes shared
//! substrate *below* `asset_core` / `agent_providers`, never beside them).
//!
//! ```no_run
//! use plugin_manager::{RegistryCache, RegistryClient};
//!
//! # async fn run() -> Result<(), plugin_manager::RegistryError> {
//! let client = RegistryClient::new(RegistryCache::from_env()?)?;
//! let document = client
//!     .fetch("com.assetiweave.market", "https://example.test/index.json")
//!     .await?;
//! println!("{} bytes, cached_at={:?}", document.bytes().len(), document.cached_at());
//! # Ok(())
//! # }
//! ```
//!
//! ## Cache layout
//!
//! ```text
//! $ASSETIWEAVE_HOME/cache/plugin-registry/<namespace>/
//! ├── document.bin   # raw response body, never transcoded
//! └── meta.json      # { url, etag, fetched_at }
//! ```
//!
//! ## Local source convention
//!
//! A `source` that is not an `http(s)://` URL is read from disk. When it names a
//! directory, [`LOCAL_SOURCE_DOCUMENT_FILE`] (`index.json`) inside it is read;
//! when it names a file, that file is read. Local sources perform no HTTP
//! request and write no cache entry.
//!
//! ## Install layout
//!
//! ```text
//! <packages>/<id>/versions/
//! ├── .plugin-install-staging/<pid>-<nanos>/   # scratch, removed on every exit path
//! │   ├── artifact                              # downloaded bytes
//! │   └── payload/                              # unpacked, verified payload
//! └── <version>/                               # target, replaced atomically
//! ```
//!
//! ```no_run
//! use std::path::Path;
//! use plugin_manager::{ArtifactFormat, ArtifactInstaller, ArtifactSource, ArtifactSpec, ProgressReporter};
//!
//! # async fn run() -> Result<(), plugin_manager::RegistryError> {
//! let installer = ArtifactInstaller::with_defaults()?;
//! let spec = ArtifactSpec::new(
//!     ArtifactSource::remote("https://example.test/adapter-1.2.0.tar.gz"),
//!     ArtifactFormat::TarGz,
//!     "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
//! );
//! let progress = ProgressReporter::from_fn(|tick| {
//!     // bridge into an ADR-0017 task pipeline here
//!     let _ = (tick.phase, tick.fraction());
//! });
//! installer
//!     .install(&spec, Path::new("/tmp/demo/versions/1.2.0"), progress)
//!     .await?;
//! # Ok(())
//! # }
//! ```

pub mod artifact;
mod artifact_download;
mod artifact_extract;
mod artifact_swap;
pub mod brand_id;
pub mod cache;
pub mod client;
pub mod document;
pub mod enabled_store;
pub mod error;
pub mod managed_dir;
mod namespace;
pub mod package_runner;
mod redact;
pub mod update_status;
pub mod verify_policy;

#[cfg(test)]
pub mod test_support;

pub use artifact::{
    ArtifactFormat, ArtifactInstallOptions, ArtifactInstaller, ArtifactPhase, ArtifactProgress,
    ArtifactSource, ArtifactSpec, ArtifactVerifier, InstalledArtifact, ProgressReporter,
    DEFAULT_DOWNLOAD_TIMEOUT, DEFAULT_MAX_DOWNLOAD_BYTES, DEFAULT_MAX_ENTRIES,
    DEFAULT_MAX_EXTRACTED_BYTES,
};
pub use brand_id::{
    is_legacy_brand_id, normalize_plugin_id, BRAND_ID_PREFIX, BRAND_ID_ROOT, LEGACY_ID_PREFIX,
    LEGACY_ID_ROOT,
};
pub use cache::{scoped_namespace, RegistryCache, RegistryCacheEntry, RegistryCacheMeta};
pub use client::{
    is_remote_source, RegistryClient, RegistryClientConfig, LOCAL_SOURCE_DOCUMENT_FILE,
};
pub use document::{RegistryDocument, RegistryDocumentOrigin};
pub use enabled_store::{
    EnabledPlugins, EnabledPluginsStore, ENABLED_PLUGINS_SCHEMA_VERSION, PLUGINS_FILE_NAME,
};
pub use error::{PackageRunnerError, PluginError, PluginErrorKind, RegistryError};
pub use managed_dir::ManagedRoot;
pub use package_runner::{
    ExecutableVariant, HostPlatform, ManagedRunnerDir, ManagedRunnerEnvironment, PackageName,
    PackageRunnerKind, PackageRunnerSpec, RunnerExecutable, RunnerHost,
};
pub use redact::{redact, Redacted, REDACTED_PLACEHOLDER};
pub use semver::Version;
pub use update_status::UpdateStatus;
pub use verify_policy::VerificationPolicy;

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
