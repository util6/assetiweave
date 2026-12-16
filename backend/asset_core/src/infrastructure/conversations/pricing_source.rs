//! Resolution, validation, and cache scoping for the model pricing catalog source.

use super::pricing_fetcher::LITELLM_PRIMARY_URL;
use sha2::{Digest, Sha256};
use std::path::Path;

/// Environment override for the model pricing catalog source (tests and scripts).
pub const MODEL_PRICING_SOURCE_ENV: &str = "ASSETIWEAVE_MODEL_PRICING_SOURCE";

/// `model_pricing_metadata` key holding the user's custom pricing catalog source.
pub const PRICING_CATALOG_SOURCE_SETTING_KEY: &str = "pricing_catalog_source";

/// Longest accepted pricing catalog source, in bytes.
pub const MAX_PRICING_SOURCE_LEN: usize = 2048;

/// Which precedence rung supplied the effective pricing catalog source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PricingCatalogSourceOrigin {
    Explicit,
    Environment,
    Database,
    Default,
}

impl PricingCatalogSourceOrigin {
    /// Stable machine-readable code for the frontend.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Explicit => "explicit",
            Self::Environment => "env",
            Self::Database => "database",
            Self::Default => "default",
        }
    }
}

/// Effective pricing catalog source paired with its resolution origin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PricingCatalogSource {
    pub source: String,
    pub origin: PricingCatalogSourceOrigin,
}

impl Default for PricingCatalogSource {
    fn default() -> Self {
        Self {
            source: LITELLM_PRIMARY_URL.to_string(),
            origin: PricingCatalogSourceOrigin::Default,
        }
    }
}

impl PricingCatalogSource {
    /// Pure precedence resolution: explicit > environment > database > default.
    pub fn resolve(
        explicit: Option<&str>,
        environment: Option<&str>,
        stored: Option<&str>,
    ) -> Self {
        let pick = |value: Option<&str>| {
            value
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
        };
        if let Some(source) = pick(explicit) {
            return Self {
                source,
                origin: PricingCatalogSourceOrigin::Explicit,
            };
        }
        if let Some(source) = pick(environment) {
            return Self {
                source,
                origin: PricingCatalogSourceOrigin::Environment,
            };
        }
        if let Some(source) = pick(stored) {
            return Self {
                source,
                origin: PricingCatalogSourceOrigin::Database,
            };
        }
        Self::default()
    }

    pub fn is_default(&self) -> bool {
        self.origin == PricingCatalogSourceOrigin::Default && self.source == LITELLM_PRIMARY_URL
    }

    pub fn is_remote_http(&self) -> bool {
        self.source.starts_with("https://") || self.source.starts_with("http://")
    }

    /// Returns true only when `url` uses plain `http://` targeting a loopback host.
    pub fn is_loopback_http(url: &str) -> bool {
        let Ok(parsed) = url::Url::parse(url) else {
            return false;
        };
        if parsed.scheme() != "http" {
            return false;
        }
        is_loopback_host(parsed.host())
    }

    /// Stable cache scope suffix for non-default sources so switching sources
    /// never mixes disk caches or cooldown windows.
    pub fn cache_scope_key(&self) -> Option<String> {
        if self.is_default() {
            return None;
        }
        let mut hasher = Sha256::new();
        hasher.update(self.source.as_bytes());
        let digest = hasher.finalize();
        let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
        Some(hex)
    }
}

fn is_loopback_host(host: Option<url::Host<&str>>) -> bool {
    match host {
        Some(url::Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// Validates and normalizes a user-supplied pricing catalog source.
///
/// Accepts HTTPS URLs, loopback HTTP URLs (`localhost`, `127.0.0.1`, `::1`),
/// or an existing absolute local JSON file path.
pub fn validate_pricing_catalog_source(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("价格源地址不能为空".to_string());
    }
    if trimmed.len() > MAX_PRICING_SOURCE_LEN {
        return Err(format!("价格源地址不能超过 {MAX_PRICING_SOURCE_LEN} 字节"));
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("价格源地址不能包含空白或控制字符".to_string());
    }
    if trimmed.contains("://") {
        let parsed =
            url::Url::parse(trimmed).map_err(|_| "价格源地址必须是合法的 URL".to_string())?;
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err("价格源地址不能包含用户名或密码".to_string());
        }
        match parsed.scheme() {
            "https" => {
                let valid_host = match parsed.host() {
                    Some(url::Host::Domain(domain)) => {
                        domain.contains('.') || domain.eq_ignore_ascii_case("localhost")
                    }
                    Some(url::Host::Ipv4(_)) | Some(url::Host::Ipv6(_)) => true,
                    None => false,
                };
                if !valid_host {
                    return Err("价格源地址必须是合法的 HTTPS URL".to_string());
                }
                return Ok(trimmed.to_string());
            }
            "http" => {
                if !is_loopback_host(parsed.host()) {
                    return Err(
                        "价格源地址仅支持 HTTPS URL、本地环回 HTTP 地址或本地 JSON 文件路径"
                            .to_string(),
                    );
                }
                return Ok(trimmed.to_string());
            }
            _ => {
                return Err(
                    "价格源地址仅支持 HTTPS URL、本地环回 HTTP 地址或本地 JSON 文件路径"
                        .to_string(),
                );
            }
        }
    }

    let path = Path::new(trimmed);
    if !path.is_absolute() {
        return Err("本地价格源必须是绝对路径".to_string());
    }
    if !path.is_file() {
        return Err("本地价格源文件不存在或不是有效文件".to_string());
    }
    Ok(trimmed.to_string())
}

#[cfg(test)]
#[path = "pricing_source_tests.rs"]
mod tests;
