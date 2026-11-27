/**
 * @file T3 Code 原生会话标识归一化与不透明提取。
 */
const UUID_EXACT_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const UUID_ANY_RE = /([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})/i;

function decodeSafe(text) {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
}

function stripInstancePrefix(text) {
  const match = String(text ?? "").match(/^provider-instance:[^:]+:(.+)$/i);
  return match ? match[1] : text;
}

/** 会话标识归一化：UUID 归一为小写，其余不透明标识保持原样。 */
export function normalizeNativeSessionId(value) {
  if (typeof value !== "string") return null;
  const trimmed = value.trim();
  if (!trimmed) return null;
  return UUID_EXACT_RE.test(trimmed) ? trimmed.toLowerCase() : trimmed;
}

/**
 * 从任意 provider thread/turn 标识或 payload 原生引用中提取底层原生会话标识。
 * 优先 `native-thread:` / `native-turn:`，其次任意 UUID，均按不透明字符串兜底。
 */
export function extractNativeSessionId(value) {
  if (typeof value !== "string" || !value) return null;
  const decoded = decodeSafe(value).replace(/:turn:\d+\s*$/i, "").replace(/\/+$/, "");
  const threadMatch = decoded.match(/native-thread:(.+)$/i);
  if (threadMatch) return normalizeNativeSessionId(stripInstancePrefix(threadMatch[1]));
  const turnMatch = decoded.match(/native-turn:(.+)$/i);
  if (turnMatch) return normalizeNativeSessionId(stripInstancePrefix(turnMatch[1]));
  const uuidMatch = decoded.match(UUID_ANY_RE);
  if (uuidMatch) return uuidMatch[1].toLowerCase();
  return null;
}
