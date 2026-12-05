//! Host-platform facts used by Antigravity profile preparation and process spawn.

use std::path::PathBuf;

/// Host platform relevant to Antigravity's environment contract.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AntigravityPlatform {
    MacOs,
    Linux,
    Windows,
}

impl AntigravityPlatform {
    /// Detects the current host platform.
    pub const fn current() -> Self {
        if cfg!(target_os = "windows") {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }

    /// Returns true on Windows, where environment keys are case-insensitive.
    pub const fn is_windows(self) -> bool {
        matches!(self, Self::Windows)
    }

    /// Returns the executable names accepted as an Antigravity CLI on this platform.
    pub const fn executable_names(self) -> &'static [&'static str] {
        if self.is_windows() {
            &[
                "agy.exe",
                "antigravity.exe",
                "antigravity.cmd",
                "antigravity.bat",
            ]
        } else {
            &["agy", "antigravity"]
        }
    }

    /// Returns the managed runtime executable name used inside a downloaded release.
    pub const fn managed_executable_name(self) -> &'static str {
        if self.is_windows() {
            "agy.exe"
        } else {
            "antigravity"
        }
    }

    /// Returns a shell command that suppresses a native browser launch.
    ///
    /// The OAuth URL is still delivered through the ACP stdout marker, so waiting for the user to
    /// open the link keeps remote/headless machines from spawning a browser they cannot show.
    pub const fn browser_suppression_command(self) -> &'static str {
        if self.is_windows() {
            "cmd /c exit 0"
        } else {
            "/usr/bin/true"
        }
    }

    /// Returns the temp-directory environment variable the runtime honors.
    pub const fn temp_env_var(self) -> &'static str {
        if self.is_windows() {
            "TEMP"
        } else {
            "TMPDIR"
        }
    }

    /// Returns the extra temp-directory alias Windows runtimes may consult.
    pub const fn temp_env_alias(self) -> Option<&'static str> {
        if self.is_windows() {
            Some("TMP")
        } else {
            None
        }
    }

    /// Returns the conventional CA bundle candidates, in preference order.
    pub fn ca_bundle_candidates(&self) -> &'static [&'static str] {
        match self {
            Self::Linux => &[
                "/etc/ssl/certs/ca-bundle.crt",
                "/etc/ssl/certs/ca-certificates.crt",
                "/etc/pki/tls/certs/ca-bundle.crt",
                "/etc/ssl/cert.pem",
            ],
            Self::MacOs | Self::Windows => &[],
        }
    }

    /// Resolves the user's `.gemini` directory below their home directory.
    pub fn user_gemini_home(self, home: &std::path::Path) -> PathBuf {
        home.join(".gemini")
    }
}

#[cfg(test)]
#[path = "platform_tests.rs"]
mod tests;
