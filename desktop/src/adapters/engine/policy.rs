//! Engine 命令执行策略与安全鉴权模块
//!
//! 根据环境变量中指定的策略文件（`ASSETIWEAVE_POLICY_PATH`），对发起的 CLI / Engine 命令进行匹配与风险审查（包含 Glob 白名单、黑名单及最大允许风险等级校验）。

use super::registry::{CommandRisk, CommandSpec};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{fs, path::Path};

/// 支持的策略文件版本号
const POLICY_VERSION: u32 = 1;
/// 诊断性免策略鉴权的白名单方法列表
const DIAGNOSTIC_METHODS: &[&str] = &["system.version", "schema.list", "schema.get", "doctor.run"];

/// 策略鉴权失败拒绝的错误详情描述
#[derive(Debug)]
pub(crate) struct PolicyFailure {
    /// 失败类型标识
    pub(crate) kind: &'static str,
    /// 错误可读消息
    pub(crate) message: String,
    /// 附加诊断上下文 JSON 对象
    pub(crate) details: Value,
}

/// 策略配置文档结构定义
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PolicyDocument {
    /// 策略版本号
    version: u32,
    /// 策略名称标识
    #[serde(default)]
    name: Option<String>,
    /// 允许执行的方法通配符规则列表 (Glob)
    #[serde(default)]
    allow: Vec<String>,
    /// 明确拒绝执行的方法通配符规则列表 (Glob)
    #[serde(default)]
    deny: Vec<String>,
    /// 允许的最大风险等级 (CommandRisk)
    #[serde(default)]
    max_risk: Option<CommandRisk>,
}

/// 对指定的命令规范执行策略鉴权
///
/// 若未设置 `ASSETIWEAVE_POLICY_PATH` 环境变量，或方法属于免鉴权诊断方法，则默认放行。
pub(crate) fn authorize(spec: &CommandSpec) -> Result<(), PolicyFailure> {
    if DIAGNOSTIC_METHODS.contains(&spec.method) {
        return Ok(());
    }
    let config = asset_core::runtime::config::runtime_config()
        .map_err(|error| invalid_policy(Path::new("<runtime_config>"), error.to_string()))?;

    let Some(path) = config.policy_path.as_deref() else {
        return Ok(());
    };
    let content =
        fs::read_to_string(path).map_err(|error| invalid_policy(path, error.to_string()))?;
    let policy: PolicyDocument =
        serde_json::from_str(&content).map_err(|error| invalid_policy(path, error.to_string()))?;
    if policy.version != POLICY_VERSION {
        return Err(invalid_policy(
            path,
            format!(
                "unsupported policy version {}; expected {POLICY_VERSION}",
                policy.version
            ),
        ));
    }
    validate_patterns(&policy, path)?;
    evaluate(&policy, spec, path)
}

fn validate_patterns(policy: &PolicyDocument, path: &Path) -> Result<(), PolicyFailure> {
    for pattern in policy.allow.iter().chain(&policy.deny) {
        compile_method_glob(pattern)
            .map_err(|error| invalid_policy(path, format!("invalid glob {pattern:?}: {error}")))?;
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum MethodGlobToken {
    AnySeq,
    AnyChar,
    Literal(char),
    Class(Vec<(char, char)>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MethodGlobError {
    UnclosedClass,
    UnexpectedClosingBracket,
}

impl std::fmt::Display for MethodGlobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnclosedClass => f.write_str("unclosed character class"),
            Self::UnexpectedClosingBracket => f.write_str("unexpected closing bracket"),
        }
    }
}

fn compile_method_glob(pattern: &str) -> Result<Vec<MethodGlobToken>, MethodGlobError> {
    let mut tokens = Vec::new();
    let mut chars = pattern.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '*' => {
                if !matches!(tokens.last(), Some(MethodGlobToken::AnySeq)) {
                    tokens.push(MethodGlobToken::AnySeq);
                }
            }
            '?' => tokens.push(MethodGlobToken::AnyChar),
            '[' => {
                let mut ranges = Vec::new();
                let mut closed = false;
                while let Some(inner) = chars.next() {
                    if inner == ']' {
                        closed = true;
                        break;
                    }
                    let start = inner;
                    if chars.peek() == Some(&'-') {
                        chars.next();
                        if chars.peek() == Some(&']') {
                            ranges.push((start, start));
                            ranges.push(('-', '-'));
                        } else {
                            let end = chars.next().unwrap_or(start);
                            ranges.push((start, end));
                        }
                    } else {
                        ranges.push((start, start));
                    }
                }
                if !closed || ranges.is_empty() {
                    return Err(MethodGlobError::UnclosedClass);
                }
                tokens.push(MethodGlobToken::Class(ranges));
            }
            ']' => return Err(MethodGlobError::UnexpectedClosingBracket),
            other => tokens.push(MethodGlobToken::Literal(other)),
        }
    }
    Ok(tokens)
}

fn method_glob_matches(tokens: &[MethodGlobToken], text: &[char]) -> bool {
    let m = text.len();
    let mut prev = vec![false; m + 1];
    prev[0] = true;
    let mut curr = vec![false; m + 1];

    for token in tokens {
        match token {
            MethodGlobToken::AnySeq => {
                curr[0] = prev[0];
                for j in 1..=m {
                    curr[j] = prev[j] || curr[j - 1];
                }
            }
            MethodGlobToken::AnyChar => {
                curr[0] = false;
                curr[1..=m].copy_from_slice(&prev[..m]);
            }
            MethodGlobToken::Literal(expected) => {
                curr[0] = false;
                for j in 1..=m {
                    curr[j] = prev[j - 1] && text[j - 1] == *expected;
                }
            }
            MethodGlobToken::Class(ranges) => {
                curr[0] = false;
                for j in 1..=m {
                    let ch = text[j - 1];
                    curr[j] =
                        prev[j - 1] && ranges.iter().any(|(start, end)| ch >= *start && ch <= *end);
                }
            }
        }
        std::mem::swap(&mut prev, &mut curr);
    }

    prev[m]
}

fn evaluate(policy: &PolicyDocument, spec: &CommandSpec, path: &Path) -> Result<(), PolicyFailure> {
    if let Some(pattern) = matching_pattern(&policy.deny, spec, path)? {
        return Err(denied(
            policy,
            spec,
            path,
            "deny_match",
            format!("command matched deny pattern {pattern}"),
        ));
    }
    if !policy.allow.is_empty() && matching_pattern(&policy.allow, spec, path)?.is_none() {
        return Err(denied(
            policy,
            spec,
            path,
            "not_allowed",
            "command did not match any allow pattern".to_string(),
        ));
    }
    if policy
        .max_risk
        .is_some_and(|max_risk| risk_rank(spec.risk) > risk_rank(max_risk))
    {
        return Err(denied(
            policy,
            spec,
            path,
            "risk_exceeds_max",
            format!(
                "command risk {} exceeds policy maximum {}",
                spec.risk.as_str(),
                policy.max_risk.expect("checked max risk").as_str()
            ),
        ));
    }
    Ok(())
}

fn matching_pattern(
    patterns: &[String],
    spec: &CommandSpec,
    path: &Path,
) -> Result<Option<String>, PolicyFailure> {
    for pattern in patterns {
        let tokens = compile_method_glob(pattern)
            .map_err(|error| invalid_policy(path, format!("invalid glob {pattern:?}: {error}")))?;
        let method: Vec<char> = spec.method.chars().collect();
        let canonical: Vec<char> = spec.canonical_method.chars().collect();
        if method_glob_matches(&tokens, &method) || method_glob_matches(&tokens, &canonical) {
            return Ok(Some(pattern.clone()));
        }
    }
    Ok(None)
}

fn risk_rank(risk: CommandRisk) -> u8 {
    match risk {
        CommandRisk::Read => 0,
        CommandRisk::Write => 1,
        CommandRisk::HighRiskWrite => 2,
    }
}

fn denied(
    policy: &PolicyDocument,
    spec: &CommandSpec,
    path: &Path,
    reason_code: &'static str,
    reason: String,
) -> PolicyFailure {
    PolicyFailure {
        kind: "command_denied",
        message: format!("command denied by policy: {}", spec.method),
        details: json!({
            "method": spec.method,
            "canonical_method": spec.canonical_method,
            "risk": spec.risk,
            "policy_path": path,
            "policy_name": policy.name,
            "reason_code": reason_code,
            "reason": reason
        }),
    }
}

fn invalid_policy(path: &Path, message: String) -> PolicyFailure {
    PolicyFailure {
        kind: "policy_invalid",
        message: "command policy is invalid; refusing to run command".to_string(),
        details: json!({
            "policy_path": path,
            "reason_code": "policy_invalid",
            "reason": message
        }),
    }
}

#[cfg(test)]
#[path = "policy_tests.rs"]
mod tests;
