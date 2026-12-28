/**
 * @file Antigravity turn token usage extraction.
 */
export const DEFAULT_USAGE_MODEL = "gemini-2.5-pro";

function tokenCount(value) {
  const num = Number(value);
  return Number.isFinite(num) && num > 0 ? Math.trunc(num) : 0;
}

export function accumulateTurnUsage(turn, step) {
  if (!turn || !step) return;
  const delta = {
    input_tokens: tokenCount(step.input_tokens),
    output_tokens: tokenCount(step.output_tokens),
    cache_read_tokens: tokenCount(step.cache_read_tokens),
    cache_write_tokens: tokenCount(step.cache_write_tokens),
    reasoning_tokens: tokenCount(step.reasoning_tokens),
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
      provider: "google",
    };
  }
  for (const key of Object.keys(delta)) turn.usage[key] += delta[key];
  if (!turn.model) turn.model = DEFAULT_USAGE_MODEL;
}
