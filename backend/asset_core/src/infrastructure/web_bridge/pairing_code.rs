//! 内存存活的 8 位数字配对码（#410）。
//!
//! 规则：仅内存存活、5 分钟有效、单次消费即失效、连续错误超限自动作废。
//! 明文配对码不落盘、不进日志；展示形态为 `1234-5678`，校验时接受带或不带连字符。

use std::time::{Duration, Instant};

/// 配对码有效期。
pub const PAIRING_CODE_TTL: Duration = Duration::from_secs(5 * 60);
/// 连续错误上限；达到后本次配对码立即作废。
pub const PAIRING_CODE_MAX_FAILURES: u32 = 5;
const DIGITS: usize = 8;

/// 配对码校验结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairingCodeError {
    /// 当前没有待消费的配对码。
    Missing,
    /// 配对码已过期。
    Expired,
    /// 配对码不匹配。
    Invalid,
    /// 连续错误超限，配对码已作废。
    Locked,
}

/// 一个待消费的配对码槽位。
#[derive(Debug, Clone)]
pub struct PairingCodeSlot {
    digits: String,
    expires_at: Instant,
    failures: u32,
}

impl PairingCodeSlot {
    /// 生成一个新的 8 位数字配对码。
    pub fn issue(now: Instant) -> Self {
        let seed = uuid::Uuid::new_v4();
        let bytes = seed.as_bytes();
        let raw = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        let value = raw % 100_000_000;
        Self {
            digits: format!("{value:0width$}", width = DIGITS),
            expires_at: now + PAIRING_CODE_TTL,
            failures: 0,
        }
    }

    /// 展示形态：`1234-5678`。
    pub fn display(&self) -> String {
        format!("{}-{}", &self.digits[..4], &self.digits[4..])
    }

    /// 剩余有效时间（秒，向下取整）。
    pub fn remaining_seconds(&self, now: Instant) -> u64 {
        self.expires_at.saturating_duration_since(now).as_secs()
    }

    /// 是否已超过 TTL。
    pub fn is_expired(&self, now: Instant) -> bool {
        now >= self.expires_at
    }

    /// 校验候选配对码。成功即单次消费；失败会累进错误计数。
    pub fn verify(&mut self, candidate: &str, now: Instant) -> Result<(), PairingCodeError> {
        if now >= self.expires_at {
            return Err(PairingCodeError::Expired);
        }
        if self.failures >= PAIRING_CODE_MAX_FAILURES {
            return Err(PairingCodeError::Locked);
        }
        if normalize(candidate) == self.digits {
            return Ok(());
        }
        self.failures += 1;
        if self.failures >= PAIRING_CODE_MAX_FAILURES {
            return Err(PairingCodeError::Locked);
        }
        Err(PairingCodeError::Invalid)
    }
}

fn normalize(candidate: &str) -> String {
    candidate
        .chars()
        .filter(|ch| ch.is_ascii_digit())
        .collect::<String>()
}

#[cfg(test)]
#[path = "pairing_code_tests.rs"]
mod tests;
