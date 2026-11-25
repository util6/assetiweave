use crate::backend::infrastructure::browser_host::BrowserEngine;

/// 浏览器托管控制面的结构化错误。
///
/// 该子系统严格站点无关：错误只描述宿主环境与进程生命周期事实，
/// 不包含任何站点域名、API 路径或反爬特征。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BrowserHostError {
    #[error("未检测到受支持的浏览器：请先安装 Google Chrome 或 Microsoft Edge")]
    NoSupportedBrowser,
    #[error("账号锁定的浏览器内核 {engine} 已不可用（锁定路径 {stored_path}），请重新为该账号绑定浏览器")]
    LockedEngineUnavailable {
        engine: BrowserEngine,
        stored_path: String,
    },
    #[error("浏览器启动参数非法：{message}")]
    InvalidRequest { message: String },
    #[error("浏览器进程启动失败：{message}")]
    LaunchFailed { message: String },
    #[error("浏览器 Profile 目录不可用：{message}")]
    ProfileUnavailable { message: String },
    #[error("CDP 调试端口分配失败：{message}")]
    PortUnavailable { message: String },
    #[error("浏览器会话已取消：{reason}")]
    Cancelled { reason: String },
    #[error("浏览器 I/O 失败：{message}")]
    Io { message: String },
}

impl BrowserHostError {
    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self::InvalidRequest {
            message: message.into(),
        }
    }

    pub fn launch_failed(message: impl Into<String>) -> Self {
        Self::LaunchFailed {
            message: message.into(),
        }
    }

    pub fn profile_unavailable(message: impl Into<String>) -> Self {
        Self::ProfileUnavailable {
            message: message.into(),
        }
    }

    pub fn port_unavailable(message: impl Into<String>) -> Self {
        Self::PortUnavailable {
            message: message.into(),
        }
    }

    pub fn cancelled(reason: impl Into<String>) -> Self {
        Self::Cancelled {
            reason: reason.into(),
        }
    }

    pub fn io(message: impl std::fmt::Display) -> Self {
        Self::Io {
            message: message.to_string(),
        }
    }

    /// 稳定的机器可读错误码，供上层（任务中心 / Tauri 视图）映射展示。
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoSupportedBrowser => "browser_not_installed",
            Self::LockedEngineUnavailable { .. } => "browser_locked_engine_unavailable",
            Self::InvalidRequest { .. } => "browser_invalid_request",
            Self::LaunchFailed { .. } => "browser_launch_failed",
            Self::ProfileUnavailable { .. } => "browser_profile_unavailable",
            Self::PortUnavailable { .. } => "browser_port_unavailable",
            Self::Cancelled { .. } => "browser_session_cancelled",
            Self::Io { .. } => "browser_io_error",
        }
    }

    /// 是否值得原样重试。浏览器未安装、内核锁定失效与参数非法属于确定性失败。
    pub fn retryable(&self) -> bool {
        !matches!(
            self,
            Self::NoSupportedBrowser
                | Self::LockedEngineUnavailable { .. }
                | Self::InvalidRequest { .. }
        )
    }
}

impl From<BrowserHostError> for crate::backend::infrastructure::InfraError {
    fn from(error: BrowserHostError) -> Self {
        use crate::backend::infrastructure::InfraError;
        // 保留失败性质（可重试 / 确定性失败），避免全部塌成可重试的外部错误。
        // 结构化 `code()` 需在进入 InfraError 之前由编排层捕获并透出。
        match error {
            BrowserHostError::NoSupportedBrowser => {
                InfraError::NotFound("未检测到受支持的浏览器（Chrome / Edge）".to_string())
            }
            BrowserHostError::LockedEngineUnavailable {
                engine,
                stored_path,
            } => InfraError::NotFound(format!(
                "账号锁定的浏览器内核 {engine} 已不可用（{stored_path}），请重新绑定浏览器"
            )),
            BrowserHostError::InvalidRequest { message }
            | BrowserHostError::ProfileUnavailable { message } => InfraError::Validation(message),
            BrowserHostError::PortUnavailable { message } => InfraError::Conflict(message),
            BrowserHostError::Cancelled { reason } => InfraError::Cancelled(reason),
            BrowserHostError::LaunchFailed { message } | BrowserHostError::Io { message } => {
                InfraError::External(message)
            }
        }
    }
}

#[cfg(test)]
#[path = "error_tests.rs"]
mod tests;
