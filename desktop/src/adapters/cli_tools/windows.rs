use asset_core::contracts::{AppError, AppResult};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::UI::WindowsAndMessaging::{
    SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
};
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_EXPAND_SZ};
use winreg::types::{FromRegValue, ToRegValue};
use winreg::{RegKey, RegValue};

#[derive(Debug, Clone, Default)]
pub(super) struct ShellPath {
    directories: Option<Vec<PathBuf>>,
}

impl ShellPath {
    pub(super) fn first_cli(&self) -> Option<PathBuf> {
        let extensions = read_pathext();
        self.directories
            .as_ref()?
            .iter()
            .filter(|directory| directory.is_absolute())
            .flat_map(|directory| {
                extensions.iter().map(move |extension| {
                    directory.join(format!("{}{extension}", super::installer::CLI_ALIAS))
                })
            })
            .find(|candidate| is_executable(candidate))
    }

    pub(super) fn contains_dir(&self, dir: &Path) -> bool {
        self.directories
            .as_ref()
            .is_some_and(|dirs| dirs.iter().any(|entry| same_path(entry, dir)))
    }
}

pub(super) fn install_dir() -> AppResult<PathBuf> {
    dirs::data_local_dir()
        .map(|dir| dir.join("AssetIWeave").join("bin"))
        .ok_or_else(|| AppError::NotFound("resolve local application data directory".to_string()))
}

pub(super) fn is_executable(path: &Path) -> bool {
    path.is_file()
}

pub(super) fn same_path(a: &Path, b: &Path) -> bool {
    let normalize = |path: &Path| {
        path.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    normalize(a) == normalize(b)
}

pub(super) fn read_shell_path() -> ShellPath {
    ShellPath {
        directories: registry_paths().ok(),
    }
}

pub(super) fn add_to_path(directory: &Path, _shell: &ShellPath) -> io::Result<()> {
    if directory
        .as_os_str()
        .encode_wide()
        .any(|unit| unit == u16::from(b';'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "PATH directory contains ';'",
        ));
    }

    let (user, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey("Environment")?;
    let old = read_path_value(&user)?;
    if split_path_value(&old)?
        .iter()
        .any(|entry| same_path(entry, directory))
    {
        return Ok(());
    }

    let mut path = OsString::from_reg_value(&old)?;
    if !path.is_empty() && !path.to_string_lossy().ends_with(';') {
        path.push(";");
    }
    path.push(directory.as_os_str());
    let mut updated = path.to_reg_value();
    updated.vtype = old.vtype;
    user.set_raw_value("Path", &updated)?;

    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(w!("Environment").as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            1000,
            None,
        );
    }
    Ok(())
}

pub(super) fn replace_executable(temp: NamedTempFile, target: &Path) -> io::Result<()> {
    let old_path = target.with_extension("exe.old");
    let _ = fs::remove_file(&old_path);
    match temp.persist(target) {
        Ok(_) => Ok(()),
        Err(persist_err) => {
            if !target.exists() {
                return Err(persist_err.error);
            }
            fs::rename(target, &old_path)?;
            persist_err.file.persist(target).map_err(|err| err.error)?;
            Ok(())
        }
    }
}

pub(super) fn post_install_housekeeping(target: &Path) -> io::Result<()> {
    let old_path = target.with_extension("exe.old");
    if old_path.exists() {
        let _ = fs::remove_file(&old_path);
    }
    Ok(())
}

// Explicit host/env/process entrypoint boundary (ADR-0029 T05).
#[allow(clippy::disallowed_methods)]
fn read_pathext() -> Vec<String> {
    std::env::var("PATHEXT")
        .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string())
        .split(';')
        .filter(|ext| !ext.is_empty())
        .map(str::to_owned)
        .collect()
}

fn registry_paths() -> io::Result<Vec<PathBuf>> {
    let machine = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment")?;
    let mut directories = split_path_value(&read_path_value(&machine)?)?;
    match RegKey::predef(HKEY_CURRENT_USER).open_subkey("Environment") {
        Ok(user) => directories.extend(split_path_value(&read_path_value(&user)?)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    Ok(directories)
}

fn read_path_value(key: &RegKey) -> io::Result<RegValue> {
    match key.get_raw_value("Path") {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let mut value = OsStr::new("").to_reg_value();
            value.vtype = REG_EXPAND_SZ;
            Ok(value)
        }
        value => value,
    }
}

fn split_path_value(value: &RegValue) -> io::Result<Vec<PathBuf>> {
    let raw = OsString::from_reg_value(value)?;
    let expanded = if value.vtype == REG_EXPAND_SZ {
        expand_environment_strings(&raw)?
    } else {
        raw
    };
    Ok(std::env::split_paths(&expanded).collect())
}

fn expand_environment_strings(raw: &OsStr) -> io::Result<OsString> {
    let input: Vec<u16> = raw.encode_wide().chain(std::iter::once(0)).collect();
    let input_ptr = PCWSTR(input.as_ptr());
    let size = unsafe { ExpandEnvironmentStringsW(input_ptr, None) } as usize;
    if size == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut expanded = vec![0u16; size];
    let written = unsafe { ExpandEnvironmentStringsW(input_ptr, Some(&mut expanded)) } as usize;
    if written == 0 {
        return Err(io::Error::last_os_error());
    }
    if written > size {
        return Err(io::Error::other("environment changed while reading PATH"));
    }
    Ok(OsString::from_wide(&expanded[..written - 1]))
}
