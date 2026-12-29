//! Compatible `aiwc` binary discovery and bounded version probe for Channel A exploration.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use asset_core::contracts::cli_install_meta::{cli_install_meta_path, parse_cli_install_metadata};
use asset_core::contracts::AIWC_BIN_ENV;

const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
const PROBE_POLL_INTERVAL: Duration = Duration::from_millis(20);
const MAX_PROBE_STREAM_BYTES: usize = 64 * 1024;

fn drain_pipe_bounded<R: Read + Send + 'static>(mut stream: R) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            match stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    let remaining = MAX_PROBE_STREAM_BYTES.saturating_sub(buf.len());
                    if remaining > 0 {
                        buf.extend_from_slice(&chunk[..n.min(remaining)]);
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        buf
    })
}

/// Thin seam encapsulating executability and `<bin> version --format json` checks.
pub trait AiwcBinaryProbe: Send + Sync + std::fmt::Debug {
    fn is_executable(&self, path: &Path) -> bool;
    fn probe_version(&self, path: &Path) -> Result<String, String>;
}

/// Result of resolving a version-compatible `aiwc` executable for Channel A.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AiwcBinaryResolution {
    Compatible(PathBuf),
    Fallback { reason: String },
}

/// Production probe executing `<bin> version --format json` with a 2-second wall-clock bound.
#[derive(Clone, Debug, Default)]
pub struct HostAiwcBinaryProbe;

impl AiwcBinaryProbe for HostAiwcBinaryProbe {
    fn is_executable(&self, path: &Path) -> bool {
        if !path.is_file() {
            return false;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::metadata(path)
                .map(|m| m.permissions().mode() & 0o111 != 0)
                .unwrap_or(false)
        }
        #[cfg(not(unix))]
        {
            true
        }
    }

    // Explicit host process boundary for bounded `aiwc version` compatibility probe (ADR-0029 T05).
    #[allow(clippy::disallowed_methods)]
    fn probe_version(&self, path: &Path) -> Result<String, String> {
        let mut cmd = Command::new(path);
        cmd.args(["version", "--format", "json"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        asset_core::host::path_utils::configure_background_process(&mut cmd);

        let mut child = cmd.spawn().map_err(|err| format!("spawn failed: {err}"))?;
        let stdout_handle = child.stdout.take().map(drain_pipe_bounded);
        let stderr_handle = child.stderr.take().map(drain_pipe_bounded);
        let deadline = Instant::now() + PROBE_TIMEOUT;

        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err("probe timed out after 2s".to_string());
                    }
                    std::thread::sleep(PROBE_POLL_INTERVAL);
                }
                Err(err) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("wait failed: {err}"));
                }
            }
        };

        let stdout_bytes = stdout_handle
            .and_then(|handle| handle.join().ok())
            .unwrap_or_default();
        let stderr_bytes = stderr_handle
            .and_then(|handle| handle.join().ok())
            .unwrap_or_default();
        let stdout = String::from_utf8_lossy(&stdout_bytes);
        let stderr = String::from_utf8_lossy(&stderr_bytes);

        if !status.success() {
            let detail = stderr.trim();
            return Err(if detail.is_empty() {
                format!("exit status {status}")
            } else {
                format!("exit status {status}: {detail}")
            });
        }

        extract_version_from_json(&stdout)
    }
}

fn extract_version_from_json(raw: &str) -> Result<String, String> {
    let parsed: serde_json::Value =
        serde_json::from_str(raw.trim()).map_err(|err| format!("invalid JSON: {err}"))?;
    let version = parsed
        .pointer("/data/cli_version")
        .or_else(|| parsed.pointer("/data/engine_version"))
        .or_else(|| parsed.pointer("/data/version"))
        .or_else(|| parsed.get("cli_version"))
        .or_else(|| parsed.get("version"))
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    version
        .map(ToString::to_string)
        .ok_or_else(|| "version field missing from JSON output".to_string())
}

fn push_unique_candidate(
    candidates: &mut Vec<PathBuf>,
    seen: &mut BTreeSet<String>,
    path: PathBuf,
) {
    let key = path.to_string_lossy().to_string();
    if !key.trim().is_empty() && seen.insert(key) {
        candidates.push(path);
    }
}

// Explicit host env boundary discovering candidate `aiwc` binaries (ADR-0029 T05).
#[allow(clippy::disallowed_methods)]
fn collect_aiwc_candidates(override_bin: Option<&Path>, home_dir: &Path) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let mut seen = BTreeSet::new();

    if let Some(bin) = override_bin {
        push_unique_candidate(&mut candidates, &mut seen, bin.to_path_buf());
    }

    if let Ok(exe) = std::env::current_exe() {
        if exe
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("aiwc"))
        {
            push_unique_candidate(&mut candidates, &mut seen, exe);
        } else if let Some(dir) = exe.parent() {
            for name in ["aiwc", "aiwc.exe"] {
                push_unique_candidate(&mut candidates, &mut seen, dir.join(name));
            }
        }
    }

    if let Some(env_bin) = std::env::var_os(AIWC_BIN_ENV).filter(|v| !v.is_empty()) {
        push_unique_candidate(&mut candidates, &mut seen, PathBuf::from(env_bin));
    }

    let meta_path = cli_install_meta_path(home_dir);
    if let Ok(raw) = std::fs::read_to_string(meta_path) {
        if let Ok(meta) = parse_cli_install_metadata(&raw) {
            let trimmed = meta.install_path.trim();
            if !trimmed.is_empty() {
                push_unique_candidate(&mut candidates, &mut seen, PathBuf::from(trimmed));
            }
        }
    }

    if let Some(user_home) = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
    {
        push_unique_candidate(
            &mut candidates,
            &mut seen,
            user_home.join(".local").join("bin").join("aiwc"),
        );
        #[cfg(windows)]
        push_unique_candidate(
            &mut candidates,
            &mut seen,
            user_home.join(".local").join("bin").join("aiwc.exe"),
        );
    }

    if let Some(path_os) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_os) {
            for name in ["aiwc", "aiwc.exe"] {
                push_unique_candidate(&mut candidates, &mut seen, dir.join(name));
            }
        }
    }

    candidates
}

/// Pure compatibility selector over pre-collected candidate paths (testable with zero host FS/exec).
pub(crate) fn resolve_compatible_aiwc_bin_from_candidates(
    candidates: &[PathBuf],
    expected_version: &str,
    probe: &dyn AiwcBinaryProbe,
) -> AiwcBinaryResolution {
    let expected = expected_version.trim();
    let mut first_mismatch: Option<String> = None;
    let mut first_probe_err: Option<String> = None;

    for candidate in candidates {
        if !probe.is_executable(candidate) {
            continue;
        }
        match probe.probe_version(candidate) {
            Ok(found) => {
                let found_trimmed = found.trim();
                if found_trimmed == expected {
                    return AiwcBinaryResolution::Compatible(candidate.clone());
                }
                if first_mismatch.is_none() {
                    first_mismatch = Some(format!(
                        "aiwc_version_mismatch: found {found_trimmed}, expected {expected} ({})",
                        candidate.display()
                    ));
                }
            }
            Err(err) => {
                if first_probe_err.is_none() {
                    first_probe_err = Some(format!(
                        "aiwc_probe_failed: {} ({err})",
                        candidate.display()
                    ));
                }
            }
        }
    }

    let reason = first_mismatch
        .or(first_probe_err)
        .unwrap_or_else(|| "aiwc_binary_not_found".to_string());
    AiwcBinaryResolution::Fallback { reason }
}

/// Resolves the highest-priority executable `aiwc` matching `CARGO_PKG_VERSION`, or returns a fallback reason.
pub fn resolve_compatible_aiwc_bin(
    override_bin: Option<&Path>,
    home_dir: &Path,
    probe: &dyn AiwcBinaryProbe,
) -> AiwcBinaryResolution {
    let candidates = collect_aiwc_candidates(override_bin, home_dir);
    resolve_compatible_aiwc_bin_from_candidates(&candidates, env!("CARGO_PKG_VERSION"), probe)
}

#[cfg(test)]
#[path = "exploration_bin_tests.rs"]
mod tests;
