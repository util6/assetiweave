use super::cookie_header;
use super::error::ManualCredentialError;
use super::ParsedManual;
use crate::backend::infrastructure::system_browser::cookie::BrowserCookie;
use crate::backend::infrastructure::system_browser::domain_filter::normalize_target_domain;

/// 解析浏览器 DevTools 的 `Copy as cURL` 文本。
///
/// 解析是**纯文本词法**的：先按 shell 引号规则切词，再按 curl 参数语义挑出
/// `Cookie` / `-b` / `User-Agent` / 目标 URL。`$`、反引号、管道、重定向、
/// `$(cmd)` 等一律作为普通字符保留在字符串里，绝不交给 shell 执行。
pub(crate) fn parse(
    input: &str,
    default_domain: &str,
) -> Result<ParsedManual, ManualCredentialError> {
    let tokens = tokenize(input)?;
    // 容忍文档里常见的 `$ curl ...` / `> curl ...` 提示符前缀。
    let command_index = match tokens.first().map(String::as_str) {
        Some("$" | ">") => 1,
        _ => 0,
    };
    let Some(command) = tokens.get(command_index) else {
        return Err(ManualCredentialError::CurlInvalid {
            reason: "command is empty".to_string(),
        });
    };
    if !is_curl_command(command) {
        return Err(ManualCredentialError::CurlInvalid {
            reason: "input is not a curl command".to_string(),
        });
    }

    let mut cookie_strings: Vec<String> = Vec::new();
    let mut user_agent: Option<String> = None;
    let mut explicit_url: Option<String> = None;
    let mut positionals: Vec<String> = Vec::new();

    let mut index = command_index + 1;
    while index < tokens.len() {
        let token = tokens[index].clone();
        index += 1;

        if token == "--" {
            positionals.extend(tokens.iter().skip(index).cloned());
            break;
        }

        if let Some(long) = token.strip_prefix("--") {
            let (name, inline) = split_long_option(long);
            match name {
                "header" => {
                    let value = take_value(inline, &tokens, &mut index, "--header")?;
                    collect_header(&value, &mut cookie_strings, &mut user_agent);
                }
                "cookie" => {
                    let value = take_value(inline, &tokens, &mut index, "--cookie")?;
                    cookie_strings.push(validate_cookie_source(value)?);
                }
                "user-agent" => {
                    user_agent = Some(take_value(inline, &tokens, &mut index, "--user-agent")?);
                }
                "url" => {
                    explicit_url = Some(take_value(inline, &tokens, &mut index, "--url")?);
                }
                name if LONG_OPTIONS_WITH_VALUE.contains(&name) => {
                    // 与凭据无关但带值的选项必须消费掉，避免其取值被误当成目标 URL
                    // （例如 `--proxy http://p:8080` 会把 Cookie 归到代理主机上）。
                    let _ = take_value(inline, &tokens, &mut index, name)?;
                }
                _ => {}
            }
            continue;
        }

        // 短选项按 ASCII 切分；非 ASCII token 不做 `[..2]` 切片，避免字节边界 panic。
        if token.len() >= 2 && token.starts_with('-') && token.is_ascii() {
            let flag = &token[..2];
            let attached = &token[2..];
            let inline = (!attached.is_empty()).then(|| attached.to_string());
            match flag {
                "-H" => {
                    let value = take_value(inline, &tokens, &mut index, "-H")?;
                    collect_header(&value, &mut cookie_strings, &mut user_agent);
                }
                "-b" => {
                    let value = take_value(inline, &tokens, &mut index, "-b")?;
                    cookie_strings.push(validate_cookie_source(value)?);
                }
                "-A" => {
                    user_agent = Some(take_value(inline, &tokens, &mut index, "-A")?);
                }
                flag if SHORT_OPTIONS_WITH_VALUE.contains(&flag) => {
                    let _ = take_value(inline, &tokens, &mut index, flag)?;
                }
                _ => {}
            }
            continue;
        }

        positionals.push(token);
    }

    // DevTools 把真实 URL 放在最前面；后续未知选项的取值即使像 URL 也不该覆盖它。
    let url = explicit_url.or_else(|| preferred_positional_url(&positionals));

    let domain = match url.as_deref().and_then(host_from_url) {
        Some(host) => {
            normalize_target_domain(&host).map_err(|_| ManualCredentialError::CurlInvalid {
                reason: "request URL host is not a valid domain".to_string(),
            })?
        }
        None => {
            if default_domain.trim().is_empty() {
                return Err(ManualCredentialError::DomainMissing);
            }
            normalize_target_domain(default_domain).map_err(|_| {
                ManualCredentialError::CookieInvalid {
                    reason: "target domain is not a valid host".to_string(),
                }
            })?
        }
    };

    let mut cookies = Vec::new();
    for source in cookie_strings {
        // `-b` 可能重复出现多次，逐个合并；同名 Cookie 由 CookieJar 负责"后者覆盖"。
        for (name, value) in cookie_header::parse_pairs(&source)? {
            let cookie = BrowserCookie::new(name, value, domain.clone(), "/")
                .map_err(cookie_header::map_cookie_error)?
                .with_host_only(true);
            cookies.push(cookie);
        }
    }

    if cookies.is_empty() {
        return Err(ManualCredentialError::NoCookiesFound);
    }

    Ok(ParsedManual {
        cookies,
        user_agent,
        request_host: Some(domain),
    })
}

/// 带值的长选项：必须消费掉取值，否则会被误判成目标 URL。
const LONG_OPTIONS_WITH_VALUE: &[&str] = &[
    "cookie-jar",
    "referer",
    "request",
    "data",
    "data-raw",
    "data-binary",
    "data-urlencode",
    "json",
    "form",
    "output",
    "proxy",
    "proxy-user",
    "noproxy",
    "resolve",
    "retry",
    "retry-delay",
    "retry-max-time",
    "max-time",
    "connect-timeout",
    "cacert",
    "capath",
    "cert",
    "key",
    "cert-type",
    "interface",
    "limit-rate",
    "user",
    "write-out",
    "config",
    "dump-header",
    "header-file",
    "max-filesize",
    "range",
    "time-cond",
    "upload-file",
    "oauth2-bearer",
    "aws-sigv4",
    "trace",
    "trace-ascii",
];

/// 带值的短选项（与凭据无关，消费取值后忽略）。
const SHORT_OPTIONS_WITH_VALUE: &[&str] = &[
    "-X", "-d", "-o", "-T", "-u", "-w", "-x", "-F", "-c", "-e", "-m", "-U", "-E", "-K", "-y", "-Y",
    "-z", "-C", "-r", "-D",
];

/// 位置参数里优先取第一个合法的 http(s) URL。
fn preferred_positional_url(positionals: &[String]) -> Option<String> {
    positionals
        .iter()
        .find(|candidate| {
            url::Url::parse(candidate)
                .map(|parsed| matches!(parsed.scheme(), "http" | "https"))
                .unwrap_or(false)
        })
        .or_else(|| positionals.first())
        .cloned()
}

/// 按 shell 引号规则切词：单引号内全部字面量，双引号内只处理 `\"` `\\` `\$` 转义。
pub fn tokenize(input: &str) -> Result<Vec<String>, ManualCredentialError> {
    let normalized = strip_line_continuations(input);
    let mut tokens: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut pending = false;
    let mut chars = normalized.chars().peekable();

    while let Some(character) = chars.next() {
        match character {
            character if character.is_whitespace() => {
                if pending {
                    tokens.push(std::mem::take(&mut current));
                    pending = false;
                }
            }
            '\'' => {
                pending = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(inner) => current.push(inner),
                        None => {
                            return Err(ManualCredentialError::CurlInvalid {
                                reason: "unbalanced single quote".to_string(),
                            })
                        }
                    }
                }
            }
            '"' => {
                pending = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(escaped @ ('"' | '\\' | '$' | '`')) => current.push(escaped),
                            Some(other) => {
                                current.push('\\');
                                current.push(other);
                            }
                            None => {
                                return Err(ManualCredentialError::CurlInvalid {
                                    reason: "unbalanced double quote".to_string(),
                                })
                            }
                        },
                        Some(inner) => current.push(inner),
                        None => {
                            return Err(ManualCredentialError::CurlInvalid {
                                reason: "unbalanced double quote".to_string(),
                            })
                        }
                    }
                }
            }
            other => {
                pending = true;
                current.push(other);
            }
        }
    }

    if pending {
        tokens.push(current);
    }
    Ok(tokens)
}

/// 合并 `\` + 换行 的续行；DevTools 粘贴时很常见。
fn strip_line_continuations(input: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '\\' {
            let mut lookahead = chars.clone();
            match lookahead.next() {
                Some('\n') => {
                    chars.next();
                    result.push(' ');
                    continue;
                }
                Some('\r') if lookahead.next() == Some('\n') => {
                    chars.next();
                    chars.next();
                    result.push(' ');
                    continue;
                }
                _ => {}
            }
        }
        result.push(character);
    }
    result
}

fn split_long_option(option: &str) -> (&str, Option<String>) {
    match option.split_once('=') {
        Some((name, value)) => (name, Some(value.to_string())),
        None => (option, None),
    }
}

fn take_value(
    inline: Option<String>,
    tokens: &[String],
    index: &mut usize,
    option: &str,
) -> Result<String, ManualCredentialError> {
    if let Some(value) = inline {
        return Ok(value);
    }
    let Some(value) = tokens.get(*index) else {
        return Err(ManualCredentialError::CurlInvalid {
            reason: format!("{option} is missing its value"),
        });
    };
    *index += 1;
    Ok(value.clone())
}

/// `-b` 只能接受内联的 Cookie 串；引用本地文件的形式必须显式拒绝。
fn validate_cookie_source(value: String) -> Result<String, ManualCredentialError> {
    if value.trim_start().starts_with('@') {
        return Err(ManualCredentialError::CurlOptionUnsupported {
            option: "-b @file".to_string(),
        });
    }
    Ok(value)
}

/// DevTools 既可能用 `-A` 传 UA，也可能直接写在 `-H 'user-agent: ...'` 里，两者都要收。
fn collect_header(header: &str, cookie_strings: &mut Vec<String>, user_agent: &mut Option<String>) {
    let Some((name, value)) = header.split_once(':') else {
        return;
    };
    let name = name.trim();
    let value = value.trim();
    if value.is_empty() {
        return;
    }
    if name.eq_ignore_ascii_case("cookie") {
        cookie_strings.push(value.to_string());
    } else if name.eq_ignore_ascii_case("user-agent") {
        *user_agent = Some(value.to_string());
    }
}

fn host_from_url(url: &str) -> Option<String> {
    if let Ok(parsed) = url::Url::parse(url) {
        return parsed.host_str().map(str::to_string);
    }
    if !url.contains("://") {
        // 容错裸 host 形式（没有 scheme 的粘贴片段）。
        return url.split(['/', '?', '#']).next().map(str::to_string);
    }
    None
}

fn is_curl_command(command: &str) -> bool {
    command == "curl"
        || command.ends_with("/curl")
        || command.ends_with("\\curl")
        || command.eq_ignore_ascii_case("curl.exe")
        || command.to_ascii_lowercase().ends_with("\\curl.exe")
}

#[cfg(test)]
#[path = "curl_tests.rs"]
mod tests;
