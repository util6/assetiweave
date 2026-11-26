/**
 * @file 通用 JSON 与嵌套对象字段提取工具
 * @description 供 raw 与 domain 层复用的无副作用纯函数，避免 domain 反向依赖 raw 层。
 */

export function stringField(value, names) {
  for (const name of names) {
    const candidate = value?.[name];
    if (typeof candidate === "string") return candidate;
    if (typeof candidate === "number") return String(candidate);
  }
  return null;
}

export function parseJsonString(value) {
  if (typeof value !== "string") return null;
  const text = value.trim();
  if (!text.startsWith("{") && !text.startsWith("[")) return null;
  try {
    return JSON.parse(text);
  } catch {
    return null;
  }
}

export function nestedStringField(value, names, depth = 0) {
  if (depth > 6) return null;
  const direct = stringField(value, names);
  if (direct?.trim()) return direct.trim();
  if (!value || typeof value !== "object") return null;
  for (const key of ["tool_input", "input", "arguments", "args", "payload", "message"]) {
    const child = value[key];
    if (child == null) continue;
    const parsed = parseJsonString(child);
    const found = nestedStringField(parsed ?? child, names, depth + 1);
    if (found) return found;
  }
  return null;
}

export function objectFlagTrue(value, names) {
  return names.some((name) => value?.[name] === true);
}

export function valueContainsType(value, expectedType) {
  if (Array.isArray(value)) return value.some((item) => valueContainsType(item, expectedType));
  if (value && typeof value === "object") {
    return value.type === expectedType || valueContainsType(value.content, expectedType);
  }
  return false;
}
