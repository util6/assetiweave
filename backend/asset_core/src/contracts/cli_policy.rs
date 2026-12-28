//! Pure-kernel CLI policy scope contracts shared between `ai_orchestration` and `aiwc`.
//!
//! Zero I/O and zero business-slice dependencies (ADR-0029 / ADR-0031).

use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::error::{AppError, AppResult};

/// Environment variable carrying the ephemeral policy token injected into controlled ACP runs.
pub const AIWC_POLICY_TOKEN_ENV: &str = "AIWC_POLICY_TOKEN";

/// Environment variable pointing controlled subprocesses at the exact `aiwc` binary.
pub const AIWC_BIN_ENV: &str = "AIWC_BIN";

/// Prefix identifying an HMAC-SHA256 sealed stateless policy token (`aiwc_v1.<b64url>.<hex_mac>`).
pub const SEALED_POLICY_TOKEN_PREFIX: &str = "aiwc_v1.";

/// Conservative default cap on bytes returned by a single policy-scoped `aiwc` invocation.
pub const DEFAULT_CLI_POLICY_MAX_OUTPUT_BYTES: usize = 256 * 1024;

const HMAC_BLOCK_SIZE: usize = 64;
const FORBIDDEN_OVERRIDE_FLAGS: &[&str] = &["--db", "--db-path", "--home", "--config"];
const SHELL_WRAPPERS: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "dash",
    "fish",
    "ksh",
    "cmd",
    "cmd.exe",
    "powershell",
    "powershell.exe",
    "pwsh",
    "pwsh.exe",
    "env",
    "sudo",
    "xargs",
];

/// Coarse read/write classification for an allowed `aiwc` command prefix.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CliCommandAction {
    Read,
    Write,
}

/// One allowlisted `aiwc` subcommand prefix (e.g. `["conversation", "outline"]`).
#[derive(Clone, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct CliCommandRule {
    pub prefix: Vec<String>,
    pub action: CliCommandAction,
}

impl CliCommandRule {
    pub fn read(prefix: &[&str]) -> Self {
        Self {
            prefix: prefix.iter().map(|s| (*s).to_string()).collect(),
            action: CliCommandAction::Read,
        }
    }

    pub fn write(prefix: &[&str]) -> Self {
        Self {
            prefix: prefix.iter().map(|s| (*s).to_string()).collect(),
            action: CliCommandAction::Write,
        }
    }
}

/// Scoped allowlist attached to an ephemeral `aiwc` policy token.
#[derive(Clone, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct CliPolicyScope {
    pub capability_id: String,
    pub allowed_commands: Vec<CliCommandRule>,
    pub max_output_bytes: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at_unix_secs: Option<i64>,
}

/// Returns true when `token` matches the allowed ASCII URL-safe policy token syntax.
pub fn is_valid_policy_token_format(token: &str) -> bool {
    let len = token.len();
    if !(16..=128).contains(&len) {
        return false;
    }
    token
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Returns true iff subcommand `argv` (without the leading executable name) matches at least one
/// non-empty rule prefix in `scope`.
pub fn is_command_allowed(scope: &CliPolicyScope, argv: &[String]) -> bool {
    if argv.is_empty() || argv.iter().any(|arg| arg.contains('\0')) {
        return false;
    }
    scope.allowed_commands.iter().any(|rule| {
        if rule.prefix.is_empty()
            || argv.len() < rule.prefix.len()
            || !rule
                .prefix
                .iter()
                .zip(argv.iter())
                .all(|(expected, actual)| !expected.is_empty() && expected == actual)
        {
            return false;
        }
        // `aiwc conversation list` triggers an implicit writable sync unless `--no-sync` is passed.
        if rule.action == CliCommandAction::Read
            && argv.first().map(String::as_str) == Some("conversation")
            && matches!(argv.get(1).map(String::as_str), Some("list" | "ls"))
            && !argv.iter().any(|arg| arg == "--no-sync")
        {
            return false;
        }
        true
    })
}

/// Time-aware variant of [`is_command_allowed`].
pub fn is_command_allowed_at(scope: &CliPolicyScope, argv: &[String], now_unix_secs: i64) -> bool {
    if let Some(expires_at) = scope.expires_at_unix_secs {
        if now_unix_secs > expires_at {
            return false;
        }
    }
    is_command_allowed(scope, argv)
}

/// Returns true when `token` carries the sealed token prefix (`aiwc_v1.`).
pub fn is_sealed_policy_token(token: &str) -> bool {
    token.starts_with(SEALED_POLICY_TOKEN_PREFIX)
}

/// Constant-time byte slice comparison to prevent timing side-channels on MAC verification.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// RFC 2104 HMAC-SHA256 using `sha2::Sha256` (zero extra crypto crate dependencies).
pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut key_block = [0u8; HMAC_BLOCK_SIZE];
    if key.len() > HMAC_BLOCK_SIZE {
        let hashed = Sha256::digest(key);
        key_block[..32].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; HMAC_BLOCK_SIZE];
    let mut opad = [0x5cu8; HMAC_BLOCK_SIZE];
    for i in 0..HMAC_BLOCK_SIZE {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(msg);
    let inner_digest = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_digest);
    outer.finalize().into()
}

fn encode_base64url_nopad(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = chunk.get(1).copied().map(u32::from).unwrap_or(0);
        let b2 = chunk.get(2).copied().map(u32::from).unwrap_or(0);
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3f) as usize] as char);
        }
    }
    out
}

fn decode_base64url_val(byte: u8) -> Option<u32> {
    match byte {
        b'A'..=b'Z' => Some(u32::from(byte - b'A')),
        b'a'..=b'z' => Some(u32::from(byte - b'a') + 26),
        b'0'..=b'9' => Some(u32::from(byte - b'0') + 52),
        b'-' => Some(62),
        b'_' => Some(63),
        _ => None,
    }
}

fn decode_base64url_nopad(input: &str) -> AppResult<Vec<u8>> {
    let bytes = input.as_bytes();
    if bytes.is_empty() || bytes.len() % 4 == 1 {
        return Err(AppError::Validation(
            "invalid base64url payload length".to_string(),
        ));
    }
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.chunks(4) {
        let v0 = decode_base64url_val(chunk[0])
            .ok_or_else(|| AppError::Validation("invalid base64url character".to_string()))?;
        let v1 = decode_base64url_val(chunk[1])
            .ok_or_else(|| AppError::Validation("invalid base64url character".to_string()))?;
        let v2 = if chunk.len() > 2 {
            decode_base64url_val(chunk[2])
                .ok_or_else(|| AppError::Validation("invalid base64url character".to_string()))?
        } else {
            0
        };
        let v3 = if chunk.len() > 3 {
            decode_base64url_val(chunk[3])
                .ok_or_else(|| AppError::Validation("invalid base64url character".to_string()))?
        } else {
            0
        };
        let n = (v0 << 18) | (v1 << 12) | (v2 << 6) | v3;
        out.push(((n >> 16) & 0xff) as u8);
        if chunk.len() > 2 {
            out.push(((n >> 8) & 0xff) as u8);
        }
        if chunk.len() > 3 {
            out.push((n & 0xff) as u8);
        }
    }
    Ok(out)
}

fn encode_hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn decode_hex_32(input: &str) -> AppResult<[u8; 32]> {
    if input.len() != 64 {
        return Err(AppError::Validation(
            "MAC must be 64 hex characters".to_string(),
        ));
    }
    let bytes = input.as_bytes();
    let mut out = [0u8; 32];
    for i in 0..32 {
        let hi = (bytes[i * 2] as char)
            .to_digit(16)
            .ok_or_else(|| AppError::Validation("MAC contains non-hex digit".to_string()))?;
        let lo = (bytes[i * 2 + 1] as char)
            .to_digit(16)
            .ok_or_else(|| AppError::Validation("MAC contains non-hex digit".to_string()))?;
        out[i] = ((hi << 4) | lo) as u8;
    }
    Ok(out)
}

/// Seals `scope` into an HMAC-SHA256 authenticated stateless token (`aiwc_v1.<b64url>.<hex>`).
pub fn seal_policy_token(scope: &CliPolicyScope, key: &[u8]) -> AppResult<String> {
    let payload_json = serde_json::to_vec(scope)
        .map_err(|err| AppError::Validation(format!("failed to serialize policy scope: {err}")))?;
    let payload_b64 = encode_base64url_nopad(&payload_json);
    let signing_input = format!("{SEALED_POLICY_TOKEN_PREFIX}{payload_b64}");
    let mac = hmac_sha256(key, signing_input.as_bytes());
    Ok(format!("{signing_input}.{}", encode_hex_lower(&mac)))
}

/// Verifies a sealed token's prefix, constant-time HMAC-SHA256 MAC, schema, and expiry timestamp.
pub fn verify_sealed_policy_token(
    token: &str,
    key: &[u8],
    now_unix_secs: i64,
) -> AppResult<CliPolicyScope> {
    let rest = token
        .strip_prefix(SEALED_POLICY_TOKEN_PREFIX)
        .ok_or_else(|| AppError::Validation("missing sealed token prefix".to_string()))?;
    let mut parts = rest.split('.');
    let payload_b64 = parts
        .next()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::Validation("missing token payload".to_string()))?;
    let mac_hex = parts
        .next()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::Validation("missing token MAC".to_string()))?;
    if parts.next().is_some() {
        return Err(AppError::Validation(
            "unexpected extra token segments".to_string(),
        ));
    }

    let provided_mac = decode_hex_32(mac_hex)?;
    let signing_input = format!("{SEALED_POLICY_TOKEN_PREFIX}{payload_b64}");
    let expected_mac = hmac_sha256(key, signing_input.as_bytes());
    if !constant_time_eq(&provided_mac, &expected_mac) {
        return Err(AppError::Validation(
            "policy token signature mismatch".to_string(),
        ));
    }

    let payload_bytes = decode_base64url_nopad(payload_b64)?;
    let scope: CliPolicyScope = serde_json::from_slice(&payload_bytes)
        .map_err(|err| AppError::Validation(format!("invalid policy scope JSON: {err}")))?;
    if let Some(expires_at) = scope.expires_at_unix_secs {
        if now_unix_secs > expires_at {
            return Err(AppError::Validation("policy token expired".to_string()));
        }
    }
    Ok(scope)
}

fn is_forbidden_override_flag(arg: &str) -> bool {
    FORBIDDEN_OVERRIDE_FLAGS.iter().any(|flag| {
        arg == *flag
            || arg
                .strip_prefix(flag)
                .is_some_and(|rest| rest.starts_with('='))
    })
}

fn has_parent_dir_component(arg: &str) -> bool {
    Path::new(arg)
        .components()
        .any(|c| matches!(c, Component::ParentDir))
}

/// Validates and normalizes `aiwc` CLI arguments for policy matching (strips safe output flags).
pub fn normalize_cli_argv_for_policy(raw_args: &[String]) -> AppResult<Vec<String>> {
    let mut normalized = Vec::with_capacity(raw_args.len());
    let mut idx = 0;
    while idx < raw_args.len() {
        let arg = &raw_args[idx];
        if arg.contains('\0') || arg.chars().any(char::is_control) {
            return Err(AppError::Validation(
                "argument contains forbidden control character".to_string(),
            ));
        }
        if is_forbidden_override_flag(arg) {
            return Err(AppError::Validation(format!(
                "override flag '{arg}' is forbidden under policy scope"
            )));
        }
        if arg == "--format" || arg == "-f" {
            if idx + 1 >= raw_args.len() {
                return Err(AppError::Validation(format!(
                    "flag '{arg}' requires a value"
                )));
            }
            let fmt_val = &raw_args[idx + 1];
            if fmt_val.contains('\0') || fmt_val.chars().any(char::is_control) {
                return Err(AppError::Validation(
                    "format value contains forbidden control character".to_string(),
                ));
            }
            idx += 2;
            continue;
        }
        if arg.starts_with("--format=") || arg == "--json" {
            idx += 1;
            continue;
        }
        normalized.push(arg.clone());
        idx += 1;
    }
    if normalized.is_empty() {
        return Err(AppError::Validation("empty aiwc subcommand".to_string()));
    }
    Ok(normalized)
}

fn split_strict_shell_tokens(command: &str) -> AppResult<Vec<String>> {
    if command.trim().is_empty() {
        return Err(AppError::Validation("empty shell command".to_string()));
    }
    if command.chars().any(char::is_control) {
        return Err(AppError::Validation(
            "shell command contains control characters".to_string(),
        ));
    }

    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut has_token = false;
    let mut chars = command.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            ' ' | '\t' => {
                if has_token {
                    tokens.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            '\'' => {
                has_token = true;
                let mut closed = false;
                for inner in chars.by_ref() {
                    if inner == '\'' {
                        closed = true;
                        break;
                    }
                    current.push(inner);
                }
                if !closed {
                    return Err(AppError::Validation("unclosed single quote".to_string()));
                }
            }
            '"' => {
                has_token = true;
                let mut closed = false;
                let mut buf = String::new();
                while let Some(inner) = chars.next() {
                    if inner == '"' {
                        closed = true;
                        break;
                    }
                    if inner == '\\' {
                        let Some(escaped) = chars.next() else {
                            return Err(AppError::Validation(
                                "trailing backslash inside double quotes".to_string(),
                            ));
                        };
                        if escaped == '`' {
                            return Err(AppError::Validation(
                                "backtick substitution is forbidden".to_string(),
                            ));
                        }
                        buf.push(escaped);
                        continue;
                    }
                    if inner == '`' {
                        return Err(AppError::Validation(
                            "backtick substitution is forbidden".to_string(),
                        ));
                    }
                    buf.push(inner);
                }
                if !closed {
                    return Err(AppError::Validation("unclosed double quote".to_string()));
                }
                // Only literal `"$AIWC_BIN"` is permitted as executable token argv[0].
                if buf.contains('$')
                    && !(tokens.is_empty() && current.is_empty() && buf == "$AIWC_BIN")
                {
                    return Err(AppError::Validation(
                        "variable or command expansion is forbidden".to_string(),
                    ));
                }
                current.push_str(&buf);
            }
            ';' | '|' | '&' | '>' | '<' | '`' | '(' | ')' => {
                return Err(AppError::Validation(format!(
                    "forbidden shell metacharacter '{ch}'"
                )));
            }
            '$' => {
                if tokens.is_empty() && current.is_empty() {
                    let mut var_buf = String::from("$");
                    while let Some(&next) = chars.peek() {
                        if next.is_ascii_alphanumeric() || next == '_' {
                            var_buf.push(chars.next().expect("peeked"));
                        } else {
                            break;
                        }
                    }
                    if var_buf == "$AIWC_BIN" {
                        has_token = true;
                        current.push_str(&var_buf);
                        continue;
                    }
                }
                return Err(AppError::Validation(
                    "variable or command expansion is forbidden".to_string(),
                ));
            }
            '\\' => {
                return Err(AppError::Validation(
                    "backslash escapes outside quotes are forbidden".to_string(),
                ));
            }
            _ => {
                has_token = true;
                current.push(ch);
            }
        }
    }
    if has_token {
        tokens.push(current);
    }
    Ok(tokens)
}

fn is_allowed_aiwc_binary_token(token: &str, expected_aiwc_bin: Option<&Path>) -> bool {
    if token == "$AIWC_BIN" {
        return true;
    }
    if token.is_empty() || has_parent_dir_component(token) {
        return false;
    }
    let lowered = token.to_ascii_lowercase();
    if SHELL_WRAPPERS.contains(&lowered.as_str()) {
        return false;
    }
    if matches!(lowered.as_str(), "aiwc" | "aiwc.exe") {
        return true;
    }
    expected_aiwc_bin.is_some_and(|expected| Path::new(token) == expected)
}

/// Strictly parses a shell command line into normalized `aiwc` subcommand argv (excluding binary),
/// accepting only `$AIWC_BIN`, bare `aiwc`/`aiwc.exe`, or the exact `expected_aiwc_bin` path.
///
/// Fails closed on chaining, pipes, redirection, command/variable expansion, shell wrappers,
/// arbitrary executable paths, path traversal (`..`), and override flags.
pub fn parse_and_validate_aiwc_shell_command_with_bin(
    command: &str,
    expected_aiwc_bin: Option<&Path>,
) -> AppResult<Vec<String>> {
    let tokens = split_strict_shell_tokens(command)?;
    let Some((exe, rest)) = tokens.split_first() else {
        return Err(AppError::Validation("empty shell command".to_string()));
    };
    if !is_allowed_aiwc_binary_token(exe, expected_aiwc_bin) {
        return Err(AppError::Validation(format!(
            "executable '{exe}' is not permitted (only aiwc is allowed)"
        )));
    }
    if rest.iter().any(|arg| has_parent_dir_component(arg)) {
        return Err(AppError::Validation(
            "path traversal ('..') is forbidden".to_string(),
        ));
    }
    normalize_cli_argv_for_policy(rest)
}

/// Convenience wrapper for [`parse_and_validate_aiwc_shell_command_with_bin`] without an injected path.
pub fn parse_and_validate_aiwc_shell_command(command: &str) -> AppResult<Vec<String>> {
    parse_and_validate_aiwc_shell_command_with_bin(command, None)
}

/// Prepends `binary_path`'s parent directory to `existing_path` using cross-platform `split_paths`/`join_paths`.
pub fn build_path_with_binary_dir(
    binary_path: &Path,
    existing_path: Option<&OsStr>,
) -> Option<OsString> {
    let parent = binary_path.parent()?;
    if parent.as_os_str().is_empty() {
        return existing_path.map(OsStr::to_os_string);
    }
    let mut entries: Vec<PathBuf> = vec![parent.to_path_buf()];
    if let Some(existing) = existing_path {
        for entry in std::env::split_paths(existing) {
            if entry != parent {
                entries.push(entry);
            }
        }
    }
    std::env::join_paths(entries).ok()
}

#[cfg(test)]
#[path = "cli_policy_tests.rs"]
mod tests;
