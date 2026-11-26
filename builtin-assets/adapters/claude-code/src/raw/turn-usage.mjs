/**
 * @file 单轮次 Token 用量提取与累加
 */

export const FALLBACK_USAGE_MODEL = "claude-3-7-sonnet-20250219";

export function tokenCount(value) {
  const num = Number(value);
  return Number.isFinite(num) && num > 0 ? Math.trunc(num) : 0;
}

/**
 * 把一条事件上的 token 用量累加到所属轮次。
 *
 * 字段访问路径沿用原 `readUsage()`（message.usage / usage / payload.usage / item.usage）；
 * 五项全为 0 时不落 `usage`，避免零值轮次进入用量统计。
 * @param {object} turn - 当前轮次
 * @param {object} value - 原始事件
 */
export function accumulateTurnUsage(turn, value) {
  if (!turn) return;
  const usage = value?.message?.usage || value?.usage || value?.payload?.usage || value?.item?.usage;
  if (!usage || typeof usage !== "object") return;
  const delta = {
    input_tokens: tokenCount(usage.input_tokens),
    output_tokens: tokenCount(usage.output_tokens),
    cache_read_tokens: tokenCount(usage.cache_read_input_tokens ?? usage.cache_read_tokens),
    cache_write_tokens: tokenCount(usage.cache_creation_input_tokens ?? usage.cache_write_tokens),
    reasoning_tokens: tokenCount(usage.reasoning_tokens),
  };
  const total = delta.input_tokens + delta.output_tokens + delta.cache_read_tokens
    + delta.cache_write_tokens + delta.reasoning_tokens;
  if (total === 0) return;
  turn.usage ??= {
    input_tokens: 0,
    output_tokens: 0,
    cache_read_tokens: 0,
    cache_write_tokens: 0,
    reasoning_tokens: 0,
    provider: "anthropic",
  };
  for (const key of Object.keys(delta)) turn.usage[key] += delta[key];
}
