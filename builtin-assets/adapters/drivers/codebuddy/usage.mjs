/**
 * @file CodeBuddy / WorkBuddy turn token usage extraction.
 */
function tokenCount(value) {
  const num = Number(value);
  return Number.isFinite(num) && num > 0 ? Math.trunc(num) : 0;
}

export function accumulateTurnUsage(turn, entry) {
  const usage = entry?.message?.usage || entry?.usage || entry?.providerData?.rawUsage;
  if (!turn || !usage || typeof usage !== "object") return;
  const delta = {
    input_tokens: tokenCount(usage.input_tokens ?? usage.prompt_tokens),
    output_tokens: tokenCount(usage.output_tokens ?? usage.completion_tokens),
    cache_read_tokens: tokenCount(usage.cache_read_input_tokens ?? usage.prompt_cache_hit_tokens),
    cache_write_tokens: tokenCount(usage.cache_creation_input_tokens ?? usage.cache_write_tokens),
    reasoning_tokens: tokenCount(usage.reasoning_tokens ?? usage.completion_thinking_tokens),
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
    provider: "tencent",
  };
  for (const key of Object.keys(delta)) turn.usage[key] += delta[key];
  if (!turn.model) {
    turn.model = entry?.providerData?.model || entry?.providerData?.requestModelId
      || entry?.providerData?.requestModelName || (typeof entry?.model === "string" ? entry.model : null);
  }
}
