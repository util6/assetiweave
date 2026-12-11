//! Read-only resolution of *where* an external account store lives.
//!
//! The probe order is the one the ticket fixes, and it is deliberately explicit:
//!
//! 1. an explicitly chosen directory (the "browse for a backup directory" affordance);
//! 2. an environment override;
//! 3. the `~/.cockpit_tools-data-root.json` pointer file, which declares an absolute root;
//! 4. `~/.cockpit_tools`;
//! 5. the legacy `~/.antigravity_cockpit`.
//!
//! Every step is a **read**: a pointer file is parsed, never written, and a candidate directory
//! that does not exist is skipped rather than created.

use std::path::{Path, PathBuf};

use super::AccountImportSourceKind;

/// Environment override for the shared external data root.
pub const DATA_ROOT_ENV: &str = "ASSETIWEAVE_IMPORT_DATA_DIR";

/// Legacy environment override kept for operators who already set it.
pub const LEGACY_DATA_ROOT_ENV: &str = "COCKPIT_TOOLS_DATA_DIR";

/// Pointer file that declares an absolute data root.
pub const DATA_ROOT_POINTER_FILE: &str = ".cockpit_tools-data-root.json";

/// Default external data root.
pub const DEFAULT_DATA_ROOT_DIR: &str = ".cockpit_tools";

/// Historical data root kept for machines that never migrated.
pub const LEGACY_DATA_ROOT_DIR: &str = ".antigravity_cockpit";

/// Directories an import pass reads.
///
/// `shared` is the single external data root that holds every source's index — the real
/// layout. The four per-source fields exist so a test (or an operator pointing at one exported
/// directory) can narrow a pass without touching the probe.
#[derive(Clone, Debug, Default)]
pub struct AccountImportSourceRoots {
    pub codex: Option<PathBuf>,
    pub claude: Option<PathBuf>,
    pub antigravity: Option<PathBuf>,
    pub codebuddy: Option<PathBuf>,
    /// The shared data root holding every source's index files.
    pub shared: Option<PathBuf>,
    /// Which probe step produced [`Self::shared`]; diagnostics only, never persisted.
    pub origin: Option<RootOrigin>,
}

/// Which probe step produced the shared data root.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RootOrigin {
    /// An explicitly chosen directory.
    Explicit,
    /// An environment override.
    Environment,
    /// The `~/.cockpit_tools-data-root.json` pointer file.
    PointerFile,
    /// `~/.cockpit_tools`.
    DefaultDirectory,
    /// The legacy `~/.antigravity_cockpit`.
    LegacyDirectory,
}

impl RootOrigin {
    /// Stable machine-readable identifier for diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Explicit => "explicit",
            Self::Environment => "environment",
            Self::PointerFile => "pointer_file",
            Self::DefaultDirectory => "default_directory",
            Self::LegacyDirectory => "legacy_directory",
        }
    }
}

impl AccountImportSourceRoots {
    /// Builds roots from explicit directories (tests and sandboxes).
    pub fn new(
        codex: Option<PathBuf>,
        claude: Option<PathBuf>,
        antigravity: Option<PathBuf>,
        codebuddy: Option<PathBuf>,
    ) -> Self {
        Self {
            codex,
            claude,
            antigravity,
            codebuddy,
            shared: None,
            origin: None,
        }
    }

    /// Builds roots from a single shared data root.
    pub fn shared(root: impl Into<PathBuf>) -> Self {
        Self {
            shared: Some(root.into()),
            origin: Some(RootOrigin::Explicit),
            ..Self::default()
        }
    }

    /// Resolves the shared root from the host environment and home directory.
    ///
    /// The per-source environment overrides stay available for narrow passes; they never
    /// replace the shared-root probe.
    pub fn from_env() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
        Self::probe(&home, None)
    }

    /// Runs the full probe against `home`.
    ///
    /// `explicit` is the manually chosen directory; it wins over everything else. A pointer
    /// file whose declared root does not exist is ignored rather than trusted, so a stale
    /// pointer can never make an import read an unrelated directory.
    pub fn probe(home: &Path, explicit: Option<&Path>) -> Self {
        let per_source = |key: &str| {
            std::env::var_os(key)
                .map(PathBuf::from)
                .filter(|path| !path.as_os_str().is_empty())
        };
        let mut roots = Self {
            codex: per_source("ASSETIWEAVE_IMPORT_CODEX_DIR"),
            claude: per_source("ASSETIWEAVE_IMPORT_CLAUDE_DIR"),
            antigravity: per_source("ASSETIWEAVE_IMPORT_ANTIGRAVITY_DIR"),
            codebuddy: per_source("ASSETIWEAVE_IMPORT_CODEBUDDY_DIR"),
            shared: None,
            origin: None,
        };

        if let Some(path) = explicit.filter(|path| path.is_dir()) {
            roots.shared = Some(path.to_path_buf());
            roots.origin = Some(RootOrigin::Explicit);
            return roots;
        }

        for key in [DATA_ROOT_ENV, LEGACY_DATA_ROOT_ENV] {
            if let Some(path) = std::env::var_os(key)
                .map(PathBuf::from)
                .filter(|path| path.is_dir())
            {
                roots.shared = Some(path);
                roots.origin = Some(RootOrigin::Environment);
                return roots;
            }
        }

        if let Some(path) = read_pointer_file(&home.join(DATA_ROOT_POINTER_FILE)) {
            roots.shared = Some(path);
            roots.origin = Some(RootOrigin::PointerFile);
            return roots;
        }

        for (name, origin) in [
            (DEFAULT_DATA_ROOT_DIR, RootOrigin::DefaultDirectory),
            (LEGACY_DATA_ROOT_DIR, RootOrigin::LegacyDirectory),
        ] {
            let candidate = home.join(name);
            if candidate.is_dir() {
                roots.shared = Some(candidate);
                roots.origin = Some(origin);
                return roots;
            }
        }

        roots
    }

    /// Returns the configured root for `kind`, if any.
    ///
    /// A per-source directory wins over the shared root so a narrow pass stays narrow.
    pub fn root_for(&self, kind: AccountImportSourceKind) -> Option<&Path> {
        match kind {
            AccountImportSourceKind::Codex => self.codex.as_deref(),
            AccountImportSourceKind::Claude => self.claude.as_deref(),
            AccountImportSourceKind::Antigravity => self.antigravity.as_deref(),
            AccountImportSourceKind::CodeBuddy => self.codebuddy.as_deref(),
        }
        .or(self.shared.as_deref())
    }
}

/// Reads the data-root pointer file, returning `None` for anything unusable.
///
/// The file is parsed, never written. Both a bare JSON string and the common object spellings
/// are accepted; a relative declaration is rejected because the pointer is defined to name an
/// **absolute** root.
fn read_pointer_file(path: &Path) -> Option<PathBuf> {
    let raw = std::fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let declared = value.as_str().map(str::to_string).or_else(|| {
        ["dataRoot", "data_root", "root", "path", "dir"]
            .iter()
            .find_map(|key| value.get(*key).and_then(serde_json::Value::as_str))
            .map(str::to_string)
    })?;
    let trimmed = declared.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = PathBuf::from(trimmed);
    if !candidate.is_absolute() || !candidate.is_dir() {
        return None;
    }
    Some(candidate)
}

#[cfg(test)]
#[path = "roots_tests.rs"]
mod tests;
