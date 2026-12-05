//! 全仓统一的时间过滤参数：`--time <N>h|<N>d`。
//!
//! # 职责
//!
//! 这是一个纯解析模块，刻意**不**复用 `asset_core::application::resolve_unified_time`
//! 那套「小时数 / 绝对日期 / 双端点 / 自然词 / 范围表达式」的旧语义。人手与 AI 共用
//! 同一条极简契约：只认「正整数 + 小时或天」，其余输入一律以清晰错误拒绝。
//!
//! 三个消费方通过 `#[command(flatten)]` 共享 [`TimeFilterArgs`]：
//!
//! - `aiwc conversation list --time 24h`
//! - `aiwc conversation search --time 7d --query ...`
//! - `aiwc memory recent get --time 30d`
//!
//! [`TimeWindow`] 把解析结果转成后端查询需要的 `since` 时间戳与人类描述，业务层无需
//! 再关心原始字符串。

use chrono::{DateTime, Duration, Utc};

use crate::error::CliError;

/// `--time` 支持的时间单位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeUnit {
    Hours,
    Days,
}

impl TimeUnit {
    fn multiplier(self) -> i64 {
        match self {
            TimeUnit::Hours => 1,
            TimeUnit::Days => 24,
        }
    }

    fn suffix(self) -> char {
        match self {
            TimeUnit::Hours => 'h',
            TimeUnit::Days => 'd',
        }
    }
}

/// 成功解析的 `--time` 值：`amount` 个 `unit`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeWindow {
    /// 用户输入的原始正整数（不含单位）。
    pub amount: u64,
    /// 时间单位。
    pub unit: TimeUnit,
    /// 换算成小时后的总时长；解析时已确保不溢出 `i64`。
    hours: i64,
}

impl TimeWindow {
    /// 换算成小时的总时长。
    pub fn hours(&self) -> i64 {
        self.hours
    }

    /// 规范化后的 `--time` 表达式，例如 `24h`、`7d`。
    pub fn canonical(&self) -> String {
        format!("{}{}", self.amount, self.unit.suffix())
    }

    /// 人类可读描述，用于表尾「Showing N active sessions ...」提示。
    pub fn describe(&self) -> String {
        let unit_word = match self.unit {
            TimeUnit::Hours => {
                if self.amount == 1 {
                    "hour"
                } else {
                    "hours"
                }
            }
            TimeUnit::Days => {
                if self.amount == 1 {
                    "day"
                } else {
                    "days"
                }
            }
        };
        format!("in past {} {}", self.amount, unit_word)
    }

    /// 以 `now` 为终点向前推 [`Self::hours`] 小时得到 `since` 时间戳。
    pub fn since(&self, now: DateTime<Utc>) -> DateTime<Utc> {
        now - Duration::hours(self.hours())
    }
}

/// 共享的 `--time` 参数，三个命令通过 `#[command(flatten)]` 复用。
#[derive(clap::Args, Debug, Clone, Default)]
pub struct TimeFilterArgs {
    #[arg(
        long,
        value_name = "N h|N d",
        // 允许 `-1d` 这类负值进入解析函数，以便给出「只接受正整数」的清晰错误，
        // 而不是 clap 的 "unexpected argument" 半途报错。
        allow_hyphen_values = true,
        help = "Only include activity from the last N hours or days (e.g. 24h, 48H, 7d, 30D)"
    )]
    pub time: Option<String>,
}

impl TimeFilterArgs {
    /// 解析已提供的 `--time`；未提供时返回 `Ok(None)`。
    ///
    /// 校验错误以 boxed [`CliError`] 返回（与 `json_only::enforce` 一致的轻量错误
    /// 通道），可被顶层 `render_error` 双态渲染（人类模式与 `--format json` 都得到
    /// 统一的 `INVALID_PARAMETER` + 格式提示）。
    pub fn resolve(&self) -> Result<Option<TimeWindow>, Box<CliError>> {
        self.time.as_deref().map(parse_time_window).transpose()
    }
}

/// 纯解析函数：仅接受 `<正整数>h` 或 `<正整数>d`（大小写不敏感）。
pub fn parse_time_window(raw: &str) -> Result<TimeWindow, Box<CliError>> {
    let trimmed = raw.trim();
    let (digit_part, unit) = match trimmed.char_indices().last() {
        Some((index, last)) if last.eq_ignore_ascii_case(&'h') => {
            (&trimmed[..index], TimeUnit::Hours)
        }
        Some((index, last)) if last.eq_ignore_ascii_case(&'d') => {
            (&trimmed[..index], TimeUnit::Days)
        }
        _ => return Err(invalid_value(raw)),
    };

    if digit_part.is_empty() || !digit_part.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(invalid_value(raw));
    }

    let amount = digit_part.parse::<u64>().map_err(|_| too_large(raw))?;
    if amount == 0 {
        return Err(invalid_value(raw));
    }

    let hours = i64::try_from(amount)
        .ok()
        .and_then(|value| value.checked_mul(unit.multiplier()))
        .ok_or_else(|| too_large(raw))?;

    Ok(TimeWindow {
        amount,
        unit,
        hours,
    })
}

fn invalid_value(raw: &str) -> Box<CliError> {
    CliError::new_with_hint(
        "INVALID_PARAMETER",
        format!(
            "invalid --time value '{raw}': expected a positive integer followed by 'h' (hours) or 'd' (days)"
        ),
        time_format_hint(),
    )
    .into()
}

fn too_large(raw: &str) -> Box<CliError> {
    CliError::new_with_hint(
        "INVALID_PARAMETER",
        format!("invalid --time value '{raw}': duration is too large"),
        time_format_hint(),
    )
    .into()
}

fn time_format_hint() -> String {
    // 以 `run ` 开头，`render::kit::hint_line` 会原样渲染（否则会被再包一层引号）。
    "run with '<N>h' or '<N>d' (e.g. --time 24h, --time 7d)".to_string()
}

#[cfg(test)]
#[path = "time_filter_tests.rs"]
mod tests;
