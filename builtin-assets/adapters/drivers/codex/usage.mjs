/**
 * @file Per-turn token usage accumulator for Codex `event_msg.token_count` events.
 */
export const DEFAULT_USAGE_MODEL = "gpt-5.4";
export const DEFAULT_USAGE_PROVIDER = "openai";

export function tokenCount(value) {
  const num = Number(value);
  return Number.isFinite(num) && num > 0 ? Math.trunc(num) : 0;
}

export function accumulateTurnUsage(turn, usage, providerFallback) {
  if (!turn || !usage || typeof usage !== "object") return;
  const delta = {
    input_tokens: tokenCount(usage.input_tokens),
    output_tokens: tokenCount(usage.output_tokens),
    cache_read_tokens: tokenCount(usage.cached_input_tokens),
    cache_write_tokens: tokenCount(usage.cache_write_input_tokens),
    reasoning_tokens: tokenCount(usage.reasoning_output_tokens),
  };
  const total = delta.input_tokens + delta.output_tokens + delta.cache_read_tokens
    + delta.cache_write_tokens + delta.reasoning_tokens;
  if (total === 0) return;
  if (!turn.usage) {
    turn.usage = {
      input_tokens: 0,
      output_tokens: 0,
      cache_read_tokens: 0,
      cache_write_tokens: 0,
      reasoning_tokens: 0,
      provider: providerFallback || DEFAULT_USAGE_PROVIDER,
    };
  }
  for (const key of Object.keys(delta)) turn.usage[key] += delta[key];
  if (!turn.model) turn.model = DEFAULT_USAGE_MODEL;
}
