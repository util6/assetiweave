use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::{Component, Path, PathBuf},
    sync::OnceLock,
};

use anyhow::Context;

use crate::backend::infrastructure::{InfraError, InfraResult};

pub const CREDENTIALS_DIR_NAME: &str = "credentials";

static INITIAL_HOST_HOME_DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
static PROCESS_RUNTIME_CONFIG: OnceLock<std::sync::Arc<RuntimeConfig>> = OnceLock::new();

pub fn install_process_runtime_config(config: std::sync::Arc<RuntimeConfig>) {
    let _ = PROCESS_RUNTIME_CONFIG.set(config);
}

pub(crate) fn record_initial_host_home_dir() {
    let _ = INITIAL_HOST_HOME_DIR
        .get_or_init(|| RuntimeConfigDefaults::from_dirs().ok().map(|d| d.home_dir));
}

fn exe_is_in_deps_dir(exe: &Path) -> bool {
    exe.parent()
        .and_then(|parent| parent.file_name())
        .is_some_and(|name| name == "deps")
}

/// 跨 Crate 检测当前进程是否属于 Rust 测试二进制（单元测试 / 集成测试 / nextest）。
///
/// 仅依赖 `cfg!(test)` 在多 Crate  workspace 中会漏掉 `desktop` 与 `cli` 测试对
/// `asset_core` 的调用；结合可执行文件是否位于 Cargo `deps/` 目录判断，可覆盖
/// 全仓测试二进制而不误伤 `target/debug/assetiweave`、`target/debug/aiwc` 等正常进程。
pub(crate) fn is_rust_test_process() -> bool {
    cfg!(test)
        || std::env::current_exe()
            .ok()
            .is_some_and(|exe| exe_is_in_deps_dir(&exe))
}

fn env_var_is_non_empty(env: &BTreeMap<String, OsString>, key: &str) -> bool {
    let Some(raw) = env.get(key) else {
        return false;
    };
    match raw.to_str() {
        Some(text) => !text.is_empty(),
        None => !raw.is_empty(),
    }
}

fn env_var_is_non_empty_trimmed(env: &BTreeMap<String, OsString>, key: &str) -> bool {
    let Some(raw) = env.get(key) else {
        return false;
    };
    match raw.to_str() {
        Some(text) => !text.trim().is_empty(),
        None => !raw.is_empty(),
    }
}

fn normalize_lexical_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalized.pop() {
                    normalized.push(component);
                }
            }
            _ => normalized.push(component),
        }
    }
    normalized
}

fn canonical_or_lexical_path(path: &Path) -> PathBuf {
    if let Ok(canonical) = path.canonicalize() {
        return canonical;
    }
    if let (Some(parent), Some(file_name)) = (path.parent(), path.file_name()) {
        if !parent.as_os_str().is_empty() {
            if let Ok(canonical_parent) = parent.canonicalize() {
                return canonical_parent.join(file_name);
            }
        }
    }
    normalize_lexical_path(path)
}

fn paths_match(left: &Path, right: &Path) -> bool {
    normalize_lexical_path(left) == normalize_lexical_path(right)
        || canonical_or_lexical_path(left) == canonical_or_lexical_path(right)
}

fn is_temp_path(path: &Path) -> bool {
    let temp_dir = std::env::temp_dir();
    if path.starts_with(&temp_dir) {
        return true;
    }
    if let (Ok(canon_path), Ok(canon_temp)) = (
        canonical_or_lexical_path(path)
            .canonicalize()
            .or_else(|_| Ok::<_, std::io::Error>(canonical_or_lexical_path(path))),
        temp_dir.canonicalize(),
    ) {
        if canon_path.starts_with(&canon_temp) {
            return true;
        }
    }
    #[cfg(unix)]
    {
        if path.starts_with("/tmp") || path.starts_with("/private/tmp") {
            return true;
        }
    }
    false
}

pub(crate) fn is_host_production_db_path(
    db_path: &Path,
    defaults: Option<&RuntimeConfigDefaults>,
) -> bool {
    if let Some(defaults) = defaults {
        let default_db_path = defaults.home_dir.join(".assetiweave").join("app.db");
        if paths_match(db_path, &default_db_path) && !is_temp_path(db_path) {
            return true;
        }
    }
    if let Some(Some(real_home)) = INITIAL_HOST_HOME_DIR.get() {
        let real_db_path = real_home.join(".assetiweave").join("app.db");
        if paths_match(db_path, &real_db_path) && !is_temp_path(db_path) {
            return true;
        }
    }
    false
}

fn path_starts_with_normalized(path: &Path, base: &Path) -> bool {
    normalize_lexical_path(path).starts_with(normalize_lexical_path(base))
        || canonical_or_lexical_path(path).starts_with(canonical_or_lexical_path(base))
}

/// 纯函数判定路径是否落在受保护的宿主机 `$HOME` 内（排除 `temp_dir` 及 Unix `/tmp`）。
///
/// 必须先排除 `temp_dir`，以兼容 Windows 上 `temp_dir` 位于
/// `%USERPROFILE%\AppData\Local\Temp` 之下的目录层级。
// Explicit host/env/process boundary (ADR-0029 T05).
#[allow(clippy::disallowed_methods)]
pub(crate) fn is_protected_host_home_path(path: &Path, real_home: &Path, temp_dir: &Path) -> bool {
    if path_starts_with_normalized(path, temp_dir) {
        return false;
    }
    #[cfg(unix)]
    {
        if path_starts_with_normalized(path, Path::new("/tmp"))
            || path_starts_with_normalized(path, Path::new("/private/tmp"))
        {
            return false;
        }
    }
    if let Some(target_dir) = std::env::var_os("CARGO_TARGET_DIR") {
        let target_path = PathBuf::from(target_dir);
        if !target_path.as_os_str().is_empty() && path_starts_with_normalized(path, &target_path) {
            return false;
        }
    }
    path_starts_with_normalized(path, real_home)
}

/// 测试进程文件系统写/删前熔断守卫：拒绝在真实宿主机 `$HOME` 下执行挂载、软链接或清单写删。
pub(crate) fn ensure_test_filesystem_mutation_isolated(
    path: &Path,
    operation: &str,
) -> InfraResult<()> {
    if !is_rust_test_process() {
        return Ok(());
    }
    record_initial_host_home_dir();
    if is_temp_path(path) {
        return Ok(());
    }
    let real_home = INITIAL_HOST_HOME_DIR
        .get()
        .and_then(|value| value.clone())
        .or_else(|| RuntimeConfigDefaults::from_dirs().ok().map(|d| d.home_dir));
    if let Some(real_home) = real_home {
        if is_protected_host_home_path(path, &real_home, &std::env::temp_dir()) {
            return Err(InfraError::Validation(format!(
                "refusing to mutate host home path {} during {} in test process; isolate target paths under temp_dir",
                path.display(),
                operation
            )));
        }
    }
    Ok(())
}

fn validate_test_runtime_config(
    env: &BTreeMap<String, OsString>,
    defaults: &RuntimeConfigDefaults,
    config: &RuntimeConfig,
) -> InfraResult<()> {
    let has_explicit_db_path = env_var_is_non_empty(env, "ASSETIWEAVE_DB_PATH");
    let has_explicit_home = env_var_is_non_empty_trimmed(env, "ASSETIWEAVE_HOME");
    if !has_explicit_db_path && !has_explicit_home {
        return Err(InfraError::Validation(format!(
            "refusing to resolve RuntimeConfig from environment in test process without explicit ASSETIWEAVE_DB_PATH or ASSETIWEAVE_HOME (would fall back to {})",
            config.db_path.display()
        )));
    }
    if is_host_production_db_path(&config.db_path, Some(defaults)) {
        return Err(InfraError::Validation(format!(
            "refusing to resolve host production database path {} in test process",
            config.db_path.display()
        )));
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    pub home_dir: PathBuf,
    pub db_path: PathBuf,
    pub log_dir: PathBuf,
    pub policy_path: Option<PathBuf>,
    /// 记忆存储根目录（租户子目录的父目录）。
    ///
    /// 生产环境默认 `~/.assetiweave/memories`，允许 `ASSETIWEAVE_MEMORY_ROOT` 显式覆盖；
    /// 绑定非默认数据库路径（临时库 / 测试库）时由 [`Self::anchor_isolated_state_roots`]
    /// 强制重锚定到数据库同级的隔离目录——此时显式环境变量也会被忽略，
    /// 优先级是「隔离安全 > 用户覆盖」，避免测试误触真实记忆资产。
    pub memory_root: PathBuf,
    /// 账号凭据快照根目录（`0700` 目录 / `0600` 文件）。
    ///
    /// 与 `memory_root` 同样的隔离策略：绑定到非当前进程数据库时强制重锚定，
    /// 避免测试或临时实例写脏用户真实凭据。
    pub credentials_root: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeConfigDefaults {
    pub home_dir: PathBuf,
    pub data_dir: PathBuf,
}

impl RuntimeConfigDefaults {
    #[allow(dead_code)]
    pub fn from_dirs() -> InfraResult<Self> {
        let base_dirs = directories::BaseDirs::new();
        let home_dir = base_dirs
            .as_ref()
            .map(|b| b.home_dir().to_path_buf())
            .or_else(dirs::home_dir)
            .context("discovering user home directory")
            .map_err(|e| InfraError::NotFound(format!("{e:#}")))?;
        let data_dir = directories::ProjectDirs::from("", "", "AssetIWeave")
            .and_then(|proj| proj.data_dir().parent().map(Path::to_path_buf))
            .or_else(|| base_dirs.as_ref().map(|b| b.data_dir().to_path_buf()))
            .unwrap_or_else(|| home_dir.join(".local").join("share"));
        Ok(Self { home_dir, data_dir })
    }
}

#[derive(serde::Deserialize, Default)]
struct Utf8Overrides {
    home_dir: Option<String>,
    db_path: Option<String>,
    log_dir: Option<String>,
    policy_path: Option<String>,
    memory_root: Option<String>,
}

impl RuntimeConfig {
    pub fn from_env_map(
        env: &BTreeMap<String, OsString>,
        defaults: &RuntimeConfigDefaults,
    ) -> InfraResult<Self> {
        let mut builder = config::Config::builder();

        for (env_key, field) in [
            ("ASSETIWEAVE_HOME", "home_dir"),
            ("ASSETIWEAVE_DB_PATH", "db_path"),
            ("ASSETIWEAVE_LOG_DIR", "log_dir"),
            ("ASSETIWEAVE_POLICY_PATH", "policy_path"),
            ("ASSETIWEAVE_MEMORY_ROOT", "memory_root"),
        ] {
            if let Some(raw) = env.get(env_key).and_then(|value| value.to_str()) {
                let value = if env_key == "ASSETIWEAVE_HOME" {
                    raw.trim()
                } else {
                    raw
                };
                if (env_key == "ASSETIWEAVE_HOME" || env_key == "ASSETIWEAVE_DB_PATH")
                    && value.is_empty()
                {
                    continue;
                }
                builder = builder
                    .set_override(field, value)
                    .map_err(InfraError::external)?;
            }
        }

        let parsed: Utf8Overrides = builder
            .build()
            .map_err(InfraError::external)?
            .try_deserialize()
            .map_err(InfraError::external)?;

        let mut home_dir = parsed
            .home_dir
            .map(PathBuf::from)
            .unwrap_or_else(|| defaults.home_dir.join(".assetiweave"));

        let mut db_path = parsed
            .db_path
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir.join("app.db"));

        let mut log_dir = parsed
            .log_dir
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir.join("logs"));

        let mut policy_path = parsed.policy_path.map(PathBuf::from);

        let mut memory_root = parsed
            .memory_root
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir.join("memories"));

        // Preserve non-UTF-8 OsString values without lossy conversion
        if let Some(raw) = env.get("ASSETIWEAVE_HOME") {
            if raw.to_str().is_none() && !raw.is_empty() {
                home_dir = PathBuf::from(raw.clone());
            }
        }
        if let Some(raw) = env.get("ASSETIWEAVE_DB_PATH") {
            if raw.to_str().is_none() && !raw.is_empty() {
                db_path = PathBuf::from(raw.clone());
            }
        }
        if let Some(raw) = env.get("ASSETIWEAVE_LOG_DIR") {
            if raw.to_str().is_none() {
                log_dir = PathBuf::from(raw.clone());
            }
        }
        if let Some(raw) = env.get("ASSETIWEAVE_POLICY_PATH") {
            if raw.to_str().is_none() {
                policy_path = Some(PathBuf::from(raw.clone()));
            }
        }
        if let Some(raw) = env.get("ASSETIWEAVE_MEMORY_ROOT") {
            if raw.to_str().is_none() && !raw.is_empty() {
                memory_root = PathBuf::from(raw.clone());
            }
        }

        Ok(Self {
            credentials_root: home_dir.join(CREDENTIALS_DIR_NAME),
            home_dir,
            db_path,
            log_dir,
            policy_path,
            memory_root,
        })
    }

    #[allow(dead_code)]
    // Explicit host/env/process boundary (ADR-0029 T05).
    #[allow(clippy::disallowed_methods)]
    pub fn from_environment() -> InfraResult<Self> {
        record_initial_host_home_dir();
        let defaults = RuntimeConfigDefaults::from_dirs()?;
        let mut env = BTreeMap::new();
        for key in [
            "ASSETIWEAVE_HOME",
            "ASSETIWEAVE_DB_PATH",
            "ASSETIWEAVE_LOG_DIR",
            "ASSETIWEAVE_POLICY_PATH",
            "ASSETIWEAVE_MEMORY_ROOT",
        ] {
            if let Some(value) = std::env::var_os(key) {
                env.insert(key.to_string(), value);
            }
        }
        Self::from_environment_with(is_rust_test_process(), &env, &defaults)
    }

    pub(crate) fn from_environment_with(
        is_test_process: bool,
        env: &BTreeMap<String, OsString>,
        defaults: &RuntimeConfigDefaults,
    ) -> InfraResult<Self> {
        let config = Self::from_env_map(env, defaults)?;
        if is_test_process {
            validate_test_runtime_config(env, defaults, &config)?;
        }
        Ok(config)
    }

    /// 显式绑定数据库路径时解析运行配置：优先读取环境配置并锚定状态根目录；
    /// 在测试进程未配置环境变量时，回落到基于显式隔离 `db_path` 的全隔离配置，
    /// 同时严禁传入真实宿主机生产库路径。
    // Explicit host/env/process boundary (ADR-0029 T05).
    #[allow(clippy::disallowed_methods)]
    pub(crate) fn from_environment_or_isolated(db_path: &Path) -> InfraResult<Self> {
        record_initial_host_home_dir();
        let is_test = is_rust_test_process();
        if is_test {
            let defaults = RuntimeConfigDefaults::from_dirs().ok();
            if is_host_production_db_path(db_path, defaults.as_ref()) {
                return Err(InfraError::Validation(format!(
                    "refusing to bootstrap host production database path {} in test process",
                    db_path.display()
                )));
            }
        }

        let has_env_isolation = ["ASSETIWEAVE_DB_PATH", "ASSETIWEAVE_HOME"]
            .iter()
            .any(|key| {
                std::env::var_os(key).is_some_and(|raw| match raw.to_str() {
                    Some(text) if *key == "ASSETIWEAVE_HOME" => !text.trim().is_empty(),
                    Some(text) => !text.is_empty(),
                    None => !raw.is_empty(),
                })
            });

        if is_test && !has_env_isolation {
            return Ok(Self::for_isolated_db(db_path.to_path_buf()));
        }

        let mut config = Self::from_environment()?;
        let environment_db_path = std::mem::replace(&mut config.db_path, db_path.to_path_buf());
        config.anchor_isolated_state_roots(&environment_db_path);
        Ok(config)
    }

    /// 把应用状态根目录锚定到数据库同级的隔离目录。
    ///
    /// `environment_db_path` 是本进程解析出的数据库路径。当运行时绑定的数据库
    /// 与之不同（临时库、测试库或显式指定的其它库），说明当前实例不是用户的生产
    /// 实例，记忆、账号凭据与网页 Profile 读写必须整体隔离到 `<db_parent>/...`
    /// ——此时即使显式设置了 `ASSETIWEAVE_MEMORY_ROOT` 也不采纳，因为
    /// 「绝不触碰用户真实资产」优先于「允许覆盖路径」，否则测试仍可能清空宿主机数据。
    pub fn anchor_isolated_state_roots(&mut self, environment_db_path: &Path) {
        if self.db_path == environment_db_path {
            return;
        }
        let Some(parent) = self.db_path.parent().filter(|p| !p.as_os_str().is_empty()) else {
            return;
        };
        self.memory_root = parent.join("memories");
        self.credentials_root = parent.join(CREDENTIALS_DIR_NAME);
    }

    /// 测试专用：完全不读取进程环境变量，数据库与全部应用状态根目录都锚定在隔离目录下。
    pub fn for_isolated_db(db_path: PathBuf) -> Self {
        let parent = db_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        Self {
            home_dir: parent.join("home"),
            memory_root: parent.join("memories"),
            credentials_root: parent.join(CREDENTIALS_DIR_NAME),
            log_dir: parent.join("logs"),
            db_path,
            policy_path: None,
        }
    }
}

impl RuntimeConfig {
    /// 隔离态敏感状态根（生产环境等于 `home_dir`，隔离库/测试实例等于 `<db_parent>`）。
    pub fn isolated_state_root(&self) -> &Path {
        self.credentials_root.parent().unwrap_or(&self.home_dir)
    }

    pub fn web_sources_root(&self) -> PathBuf {
        self.isolated_state_root().join("web-sources")
    }

    pub fn common_runtime_dir(&self) -> PathBuf {
        self.isolated_state_root()
            .join("conversation-adapters")
            .join("common")
    }

    pub fn conversation_adapter_dir(&self) -> PathBuf {
        self.home_dir.join("conversation-adapters")
    }
}

pub fn runtime_config() -> InfraResult<std::sync::Arc<RuntimeConfig>> {
    if let Some(config) = PROCESS_RUNTIME_CONFIG.get() {
        return Ok(config.clone());
    }
    RuntimeConfig::from_environment().map(std::sync::Arc::new)
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
