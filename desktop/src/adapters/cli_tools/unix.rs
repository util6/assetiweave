use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::NamedTempFile;

use asset_core::contracts::{AppError, AppResult};

const PATH_MARKER: &str = "# Added by AssetIWeave";
const SHELL_PROBE_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Default)]
pub(super) struct ShellPath {
    pub(super) path: Option<String>,
    pub(super) shell_name: String,
    pub(super) config_home: Option<PathBuf>,
}

impl ShellPath {
    #[cfg(test)]
    pub(super) fn from_path(path: impl Into<String>) -> Self {
        Self {
            path: Some(path.into()),
            shell_name: default_shell_name().to_string(),
            config_home: None,
        }
    }

    pub(super) fn first_cli(&self) -> Option<PathBuf> {
        let raw_path = self.path.as_deref()?;
        std::env::split_paths(raw_path)
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join(super::installer::CLI_ALIAS))
            .find(|candidate| is_executable(candidate))
    }

    pub(super) fn contains_dir(&self, dir: &Path) -> bool {
        let Some(raw_path) = self.path.as_deref() else {
            return false;
        };
        std::env::split_paths(raw_path).any(|entry| same_path(&entry, dir))
    }
}

pub(super) fn install_dir() -> AppResult<PathBuf> {
    dirs::home_dir()
        .map(|home| home.join(".local").join("bin"))
        .ok_or_else(|| AppError::NotFound("resolve home directory".to_string()))
}

pub(super) fn is_executable(path: &Path) -> bool {
    fs::metadata(path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

pub(super) fn same_path(a: &Path, b: &Path) -> bool {
    a == b
        || fs::canonicalize(a)
            .ok()
            .zip(fs::canonicalize(b).ok())
            .is_some_and(|(lhs, rhs)| lhs == rhs)
}

// Explicit host/env/process entrypoint boundary (ADR-0029 T05).
#[allow(clippy::disallowed_methods)]
pub(super) fn read_shell_path() -> ShellPath {
    let default_shell = if cfg!(target_os = "macos") {
        "/bin/zsh"
    } else {
        "/bin/bash"
    };
    let shell = PathBuf::from(std::env::var_os("SHELL").unwrap_or_else(|| default_shell.into()));
    let shell_name = shell
        .file_name()
        .and_then(OsStr::to_str)
        .filter(|name| matches!(*name, "zsh" | "bash" | "fish"))
        .unwrap_or(default_shell_name())
        .to_string();

    let fallback_path = std::env::var_os("PATH").map(|val| val.to_string_lossy().to_string());
    let Some(home) = dirs::home_dir() else {
        return ShellPath {
            path: fallback_path,
            shell_name,
            config_home: None,
        };
    };

    let probe_script = if shell_name == "fish" {
        "printf '\\nASSETIWEAVE_PATH=%s\\nASSETIWEAVE_CONFIG=%s\\n' (string join : -- $PATH) \"$XDG_CONFIG_HOME\""
    } else {
        "printf '\\nASSETIWEAVE_PATH=%s\\nASSETIWEAVE_CONFIG=%s\\n' \"$PATH\" \"${ZDOTDIR:-}\""
    };

    if let Some(output) = run_shell_probe(&shell, probe_script, &home, SHELL_PROBE_TIMEOUT) {
        let probed_path = extract_field(&output, "ASSETIWEAVE_PATH=").map(str::to_owned);
        let config_home = extract_field(&output, "ASSETIWEAVE_CONFIG=")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        if probed_path.is_some() {
            return ShellPath {
                path: probed_path,
                shell_name,
                config_home,
            };
        }
    }

    ShellPath {
        path: fallback_path,
        shell_name,
        config_home: None,
    }
}

pub(super) fn add_to_path(dir: &Path, shell: &ShellPath) -> io::Result<()> {
    let home = dirs::home_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "resolve home directory"))?;
    add_to_path_at(&home, &shell.shell_name, shell.config_home.as_deref(), dir)
}

pub(super) fn add_to_path_at(
    home: &Path,
    shell_name: &str,
    config_home: Option<&Path>,
    dir: &Path,
) -> io::Result<()> {
    let (profiles, line) = shell_profile_targets(home, shell_name, config_home, dir);
    for profile in profiles {
        append_path_to_profile(&profile, PATH_MARKER, &line)?;
    }
    Ok(())
}

pub(super) fn replace_executable(temp: NamedTempFile, target: &Path) -> io::Result<()> {
    let mut perms = fs::metadata(temp.path())?.permissions();
    perms.set_mode(0o755);
    fs::set_permissions(temp.path(), perms)?;
    temp.persist(target).map_err(|err| err.error)?;
    Ok(())
}

pub(super) fn post_install_housekeeping(target: &Path) -> io::Result<()> {
    let Some(install_dir) = target.parent() else {
        return Ok(());
    };
    let legacy = install_dir.join(super::installer::LEGACY_CLI_NAME);
    if let Ok(meta) = fs::symlink_metadata(&legacy) {
        if meta.is_dir() {
            return Ok(());
        }
    }
    let temp = install_dir.join(format!(
        ".{}.tmp-{}",
        super::installer::LEGACY_CLI_NAME,
        std::process::id()
    ));
    let _ = fs::remove_file(&temp);
    symlink(super::installer::CLI_ALIAS, &temp)?;
    fs::rename(&temp, &legacy)?;
    Ok(())
}

pub(super) fn append_path_to_profile(profile: &Path, marker: &str, line: &str) -> io::Result<()> {
    if let Some(parent) = profile.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .open(profile)?;
    file.lock()?;
    let mut existing = String::new();
    file.read_to_string(&mut existing)?;
    if existing.contains(marker) || existing.lines().any(|old| old.trim() == line) {
        return Ok(());
    }
    let prefix = if existing.is_empty() || existing.ends_with('\n') {
        "\n"
    } else {
        "\n\n"
    };
    file.write_all(format!("{prefix}{marker}\n{line}\n").as_bytes())?;
    Ok(())
}

fn shell_profile_targets(
    home: &Path,
    shell_name: &str,
    config_home: Option<&Path>,
    dir: &Path,
) -> (Vec<PathBuf>, String) {
    let default_local_bin = home.join(".local").join("bin");
    let use_home_token = dir == default_local_bin;

    match shell_name {
        "fish" => {
            let base = config_home
                .map(|cfg| {
                    if cfg.is_absolute() {
                        cfg.to_path_buf()
                    } else {
                        home.join(cfg)
                    }
                })
                .unwrap_or_else(|| home.join(".config"));
            let line = if use_home_token {
                "fish_add_path --path --prepend -- $HOME/.local/bin".to_string()
            } else {
                format!(
                    "fish_add_path --path --prepend -- '{}'",
                    dir.to_string_lossy().replace('\'', "'\\''")
                )
            };
            (vec![base.join("fish").join("config.fish")], line)
        }
        "bash" => {
            let mut targets = Vec::new();
            let chosen = [".bash_profile", ".bash_login", ".profile"]
                .iter()
                .map(|name| home.join(name))
                .find(|path| path.exists())
                .unwrap_or_else(|| home.join(".bash_profile"));
            targets.push(chosen);
            let bashrc = home.join(".bashrc");
            if bashrc.exists() && !targets.contains(&bashrc) {
                targets.push(bashrc);
            }
            (targets, posix_path_line(dir, use_home_token))
        }
        _ => {
            let zdotdir = config_home
                .map(|cfg| {
                    if cfg.is_absolute() {
                        cfg.to_path_buf()
                    } else {
                        home.join(cfg)
                    }
                })
                .unwrap_or_else(|| home.to_path_buf());
            let mut targets = vec![zdotdir.join(".zprofile")];
            let zshrc = zdotdir.join(".zshrc");
            if zshrc.exists() {
                targets.push(zshrc);
            }
            (targets, posix_path_line(dir, use_home_token))
        }
    }
}

fn posix_path_line(dir: &Path, use_home_token: bool) -> String {
    if use_home_token {
        "case \":$PATH:\" in *\":$HOME/.local/bin:\"*) ;; *) export PATH=\"$HOME/.local/bin:$PATH\" ;; esac".to_string()
    } else {
        let escaped = dir
            .to_string_lossy()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        format!(
            "case \":$PATH:\" in *\":{escaped}:\"*) ;; *) export PATH=\"{escaped}:$PATH\" ;; esac"
        )
    }
}

// Explicit host/env/process entrypoint boundary (ADR-0029 T05).
#[allow(clippy::disallowed_methods)]
fn run_shell_probe(shell: &Path, script: &str, home: &Path, timeout: Duration) -> Option<String> {
    let mut child = Command::new(shell)
        .args(["-lic", script])
        .current_dir(home)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.by_ref().take(128 * 1024).read_to_end(&mut buf);
        buf
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(25)),
            Ok(None) | Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return None;
            }
        }
    };
    let output = reader.join().ok()?;
    status
        .success()
        .then(|| String::from_utf8_lossy(&output).into_owned())
}

fn extract_field<'a>(output: &'a str, prefix: &str) -> Option<&'a str> {
    output
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix(prefix))
}

fn default_shell_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "zsh"
    } else {
        "bash"
    }
}
