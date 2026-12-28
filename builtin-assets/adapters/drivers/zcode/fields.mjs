export const IGNORED_PART_TYPES = new Set([
  "compaction",
  "reasoning",
  "retry",
  "snapshot",
  "step-finish",
  "step-start",
]);

export function parseJson(value) {
  if (value && typeof value === "object") return value;
  if (typeof value !== "string" || !value.trim()) return {};
  try {
    const parsed = JSON.parse(value);
    return parsed && typeof parsed === "object" ? parsed : {};
  } catch {
    return {};
  }
}

export function timestamp(value) {
  if (value == null || value === "") return null;
  if (typeof value === "number" && Number.isFinite(value)) {
    const ms = value > 1e12 ? value : value * 1000;
    const date = new Date(ms);
    return Number.isNaN(date.getTime()) ? null : date.toISOString();
  }
  if (typeof value === "string") {
    const trimmed = value.trim();
    if (!trimmed) return null;
    if (/^\d+$/.test(trimmed)) {
      return timestamp(Number(trimmed));
    }
    const date = new Date(trimmed);
    return Number.isNaN(date.getTime()) ? trimmed : date.toISOString();
  }
  return null;
}

export function sanitizeSessionShortTitle(text) {
  if (typeof text !== "string") return "";
  const cleaned = text.replace(/\s+/g, " ").trim();
  if (!cleaned) return "";
  return cleaned.length > 80 ? `${cleaned.slice(0, 77)}...` : cleaned;
}

export function messageTimestamp(row, data) {
  const direct = timestamp(row.time_created);
  if (direct) return direct;
  const timeValue = data?.time;
  if (timeValue && typeof timeValue === "object") {
    return timestamp(timeValue.created);
  }
  return timestamp(timeValue);
}

export function collectStrings(value, output) {
  if (typeof value === "string") {
    if (value.trim()) output.push(value);
    return;
  }
  if (Array.isArray(value)) {
    for (const item of value) collectStrings(item, output);
    return;
  }
  if (!value || typeof value !== "object") return;
  if (
    value.ignored === true
    || value.synthetic === true
    || value.isSynthetic === true
    || value.isMeta === true
  ) {
    return;
  }
  if (IGNORED_PART_TYPES.has(value.type)) return;
  for (const key of [
    "text",
    "content",
    "output",
    "result",
    "summary",
    "stdout",
    "stderr",
    "preview",
    "message",
    "title",
    "patch",
    "diff",
    "error",
  ]) {
    if (key in value) collectStrings(value[key], output);
  }
}

export function toolText(data) {
  const values = [];
  for (const key of ["output", "result", "content", "error"]) {
    if (key in data) collectStrings(data[key], values);
  }
  const state = data?.state;
  if (state && typeof state === "object") {
    for (const key of ["output", "error", "message"]) {
      if (key in state) collectStrings(state[key], values);
    }
  }
  if (values.length === 0) {
    for (const source of [data, state && typeof state === "object" ? state : {}]) {
      for (const key of ["summary", "message", "title"]) {
        if (key in source) collectStrings(source[key], values);
      }
    }
  }
  const unique = [...new Set(values)];
  const text = unique.join("\n").trim();
  return text || null;
}

export function nestedString(value, names, depth = 0) {
  if (depth > 8 || !value || typeof value !== "object") return null;
  for (const name of names) {
    const candidate = value[name];
    if (typeof candidate === "string" && candidate.trim()) return candidate;
  }
  for (const key of [
    "state",
    "input",
    "tool_input",
    "toolInput",
    "action",
    "request",
    "params",
    "parameters",
  ]) {
    const candidate = nestedString(value[key], names, depth + 1);
    if (candidate) return candidate;
  }
  for (const key of ["arguments", "args"]) {
    let child = value[key];
    if (typeof child === "string" && (child.trimStart().startsWith("{") || child.trimStart().startsWith("["))) {
      try {
        child = JSON.parse(child);
      } catch {
        continue;
      }
    }
    const candidate = nestedString(child, names, depth + 1);
    if (candidate) return candidate;
  }
  return null;
}

export function nestedInt(value, names, depth = 0) {
  if (depth > 8 || !value || typeof value !== "object") return null;
  for (const name of names) {
    const candidate = value[name];
    if (Number.isInteger(candidate) && typeof candidate !== "boolean") return candidate;
  }
  for (const key of ["state", "input", "result", "metadata"]) {
    const candidate = nestedInt(value[key], names, depth + 1);
    if (candidate !== null) return candidate;
  }
  return null;
}
