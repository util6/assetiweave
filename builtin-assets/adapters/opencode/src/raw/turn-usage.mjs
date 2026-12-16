export function tokenCount(value) {
  const num = Number(value);
  return Number.isFinite(num) && num > 0 ? Math.trunc(num) : 0;
}

/**
 * 把一条 message.data 上的 token 用量累加到所属轮次。
 *
 * 字段路径沿用原 `readUsage()`：data.tokens.{input,output,reasoning} 与 data.tokens.cache.{read,write}；
 * 五项全为 0 时不落 `usage`。provider 取本轮首次出现的归属，与 turn.model 同源。
 * @param {object} turn - 当前轮次
 * @param {object} data - message.data 反序列化对象
 */
export function accumulateTurnUsage(turn, data) {
  const tokens = data?.tokens;
  if (!turn || !tokens || typeof tokens !== "object") return;
  const delta = {
    input_tokens: tokenCount(tokens.input),
    output_tokens: tokenCount(tokens.output),
    cache_read_tokens: tokenCount(tokens.cache?.read),
    cache_write_tokens: tokenCount(tokens.cache?.write),
    reasoning_tokens: tokenCount(tokens.reasoning),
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
      provider: String(
        data?.providerID
        || data?.provider
        || data?.model?.providerID
        || data?.model?.provider
        || "opencode",
      ),
    };
  }
  for (const key of Object.keys(delta)) turn.usage[key] += delta[key];
  const cost = typeof data?.cost === "number" ? data.cost : null;
  if (cost != null && cost > 0) {
    turn.usage.host_reported_cost = (turn.usage.host_reported_cost ?? 0) + cost;
    const currency = typeof data?.currency === "string" ? data.currency.toUpperCase() : null;
    if (!turn.usage.host_reported_currency && ["USD", "CNY"].includes(currency)) {
      turn.usage.host_reported_currency = currency;
    }
  }
  if (!turn.model) {
    turn.model = data?.modelID
      || (typeof data?.model === "string" ? data.model : data?.model?.id || data?.model?.modelID)
      || null;
  }
}
