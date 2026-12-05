//! Web Plugin v2 协议运行器与能力契约（#265）。
//!
//! - [`manifest`]：解析与校验声明了 `web_plugin_protocol = 2` 的插件清单（兼容旧版
//!   `harvester.json` 回落）；
//! - [`protocol`]：定义 stdin 单次运行上下文 JSON 与 stdout NDJSON 语义事件行协议；
//! - [`runner`]：受控子进程流式执行器，负责注入公共 SDK、实时转发事件、校验会话载荷
//!   并屏蔽敏感凭据日志。

pub mod manifest;
pub mod protocol;
pub mod redact;
pub mod runner;

pub use manifest::{
    resolve_site_target_domains, resolve_site_url, resolve_web_plugin_v2_manifest,
    WebPluginCapability, WebPluginManifest, WebPluginMode, WEB_PLUGIN_PROTOCOL_V2,
};
pub use protocol::{
    parse_web_plugin_v2_event_line, WebPluginAction, WebPluginCredentialsInput,
    WebPluginCredentialsUpdatedEvent, WebPluginIdentityEvent, WebPluginInteractiveReason,
    WebPluginNeedInteractiveEvent, WebPluginProgressEvent, WebPluginResultEvent,
    WebPluginResultStatus, WebPluginV2Event, WebPluginV2Request,
};
pub use redact::{sanitize_plugin_error_message, sanitize_plugin_error_text};
pub use runner::{
    run_web_plugin_v2, WebPluginV2EventSink, WebPluginV2RunOptions, WebPluginV2RunOutput,
};
