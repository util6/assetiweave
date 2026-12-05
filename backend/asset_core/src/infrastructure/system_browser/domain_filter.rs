use super::error::BrowserReadError;

/// 常见多标签公共后缀（effective TLD）。
///
/// 严格来说公共后缀需要 Public Suffix List 才能穷尽；这里内置的是一份"宁可少读也不
/// 越界"的保守清单：目标域名的父域一旦落在公共后缀上就停止上溯，避免把
/// `co.uk` / `github.io` 之类的**别家站点共享域**纳入读取范围。
const PUBLIC_SUFFIXES: &[&str] = &[
    "co.uk",
    "org.uk",
    "ac.uk",
    "gov.uk",
    "com.cn",
    "net.cn",
    "org.cn",
    "gov.cn",
    "com.au",
    "net.au",
    "org.au",
    "co.jp",
    "co.kr",
    "com.br",
    "com.tw",
    "com.hk",
    "co.in",
    "com.sg",
    "com.mx",
    "com.tr",
    "github.io",
    "gitlab.io",
    "vercel.app",
    "netlify.app",
    "pages.dev",
    "workers.dev",
    "herokuapp.com",
    "azurewebsites.net",
    "cloudfront.net",
    "s3.amazonaws.com",
];

/// 目标域名白名单匹配器。
///
/// 语义刻意收敛为"浏览器实际会发送给目标主机的 Cookie"：
///
/// - host-only Cookie 只在域**完全等于**目标域名时命中；
/// - 带 Domain 属性的 Cookie 可以是目标域名，也可以是目标域名的合法父域
///   （目标 `gemini.google.com` 时接受 `.google.com`）。
///
/// 反例——兄弟子域（目标 `gemini.google.com` 时的 `mail.google.com`）、无关站点、
/// 以及公共后缀（`co.uk` / `github.io`）一律不读。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomainMatcher {
    targets: Vec<String>,
    accepted_domains: Vec<String>,
}

impl DomainMatcher {
    pub fn new(domains: &[String]) -> Result<Self, BrowserReadError> {
        let mut targets: Vec<String> = Vec::with_capacity(domains.len());
        let mut accepted_domains: Vec<String> = Vec::new();

        for raw in domains {
            let target = normalize_target_domain(raw)?;
            if targets.contains(&target) {
                continue;
            }
            for domain in accepted_domains_for(&target) {
                if !accepted_domains.contains(&domain) {
                    accepted_domains.push(domain);
                }
            }
            targets.push(target);
        }

        if targets.is_empty() {
            return Err(BrowserReadError::NoTargetDomains);
        }

        Ok(Self {
            targets,
            accepted_domains,
        })
    }

    /// 归一化后的目标域名（去重、保持声明顺序）。
    pub fn targets(&self) -> &[String] {
        &self.targets
    }

    pub fn is_empty(&self) -> bool {
        self.targets.is_empty()
    }

    /// 该 Cookie 是否属于所选目标站点。
    ///
    /// `host_only` 为 `true` 时只允许精确同域——浏览器不会把 host-only Cookie
    /// 发给子域，读取它等于越界拿别处会话。
    pub fn matches_cookie(&self, cookie_domain: &str, host_only: bool) -> bool {
        let normalized = normalize_domain_lenient(cookie_domain);
        if normalized.is_empty() {
            return false;
        }
        if host_only {
            return self.targets.contains(&normalized);
        }
        self.accepted_domains.contains(&normalized)
    }

    /// 供 SQL `lower(host_key) IN (...)` 使用的精确匹配集合。
    pub fn sql_host_patterns(&self) -> Vec<String> {
        let mut patterns = Vec::with_capacity(self.accepted_domains.len() * 2);
        for domain in &self.accepted_domains {
            patterns.push(domain.clone());
            patterns.push(format!(".{domain}"));
        }
        patterns
    }
}

/// 判断某个 Cookie 域是否落在站点域名的"同一站点族"内。
///
/// 用于手动粘贴导入：既接受站点自身与其父域，也接受站点子域（例如导出的
/// `chat.openai.com` Cookie），但拒绝公共后缀与完全无关的站点。
pub fn is_same_site(candidate: &str, site: &str) -> bool {
    let candidate = normalize_domain_lenient(candidate);
    let site = normalize_domain_lenient(site);
    if candidate.is_empty()
        || site.is_empty()
        || is_public_suffix(&candidate)
        // 单标签（顶级域）不可能是某个站点自己的 Cookie 域。
        || !candidate.contains('.')
    {
        return false;
    }
    candidate == site
        || candidate.ends_with(&format!(".{site}"))
        || site.ends_with(&format!(".{candidate}"))
}

/// 归一化单个目标域名：容忍用户粘贴的 URL、端口与前导点。
pub fn normalize_target_domain(raw: &str) -> Result<String, BrowserReadError> {
    let mut value = raw.trim();
    if let Some((_scheme, rest)) = value.split_once("://") {
        value = rest;
    }
    let value = value
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .trim();
    let value = value
        .rsplit_once('@')
        .map(|(_, host)| host)
        .unwrap_or(value);
    let value = value
        .rsplit_once(':')
        .filter(|(host, port)| !host.is_empty() && port.chars().all(|ch| ch.is_ascii_digit()))
        .map(|(host, _port)| host)
        .unwrap_or(value);
    let normalized = normalize_domain_lenient(value);

    if normalized.is_empty()
        || normalized.len() > 253
        || normalized.contains("..")
        || (!normalized.contains('.') && normalized != "localhost")
        || is_public_suffix(&normalized)
    {
        return Err(BrowserReadError::InvalidTargetDomain);
    }
    let invalid = normalized.chars().any(|ch| {
        ch.is_control()
            || ch.is_whitespace()
            || matches!(
                ch,
                '/' | '\\' | ':' | '@' | '?' | '#' | ';' | ',' | '*' | '"' | '\'' | '=' | '&'
            )
    });
    if invalid {
        return Err(BrowserReadError::InvalidTargetDomain);
    }

    Ok(normalized)
}

/// 小写化并去掉首尾点；不做任何合法性校验。
fn normalize_domain_lenient(value: &str) -> String {
    value
        .trim()
        .trim_start_matches('.')
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

pub(crate) fn is_public_suffix(domain: &str) -> bool {
    PUBLIC_SUFFIXES.contains(&domain)
}

/// `gemini.google.com` → `["gemini.google.com", "google.com"]`；
/// 遇到公共后缀或单标签顶级域即停止上溯。
fn accepted_domains_for(target: &str) -> Vec<String> {
    let mut accepted = Vec::new();
    let mut current = target;
    loop {
        if is_public_suffix(current) {
            break;
        }
        accepted.push(current.to_string());
        let Some((_, parent)) = current.split_once('.') else {
            break;
        };
        if !parent.contains('.') {
            break;
        }
        current = parent;
    }
    accepted
}

#[cfg(test)]
#[path = "domain_filter_tests.rs"]
mod tests;
