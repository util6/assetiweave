import { createHash } from "node:crypto";

export const CONTENT_CARD_SCHEMA_VERSION = "antigravity-content-cards-v10";

export function emit(type, payload = {}) {
  process.stdout.write(`${JSON.stringify({ type, ...payload })}\n`);
}

export function fail(message) {
  emit("error", { message });
  emit("complete", { item: {} });
}

export function emitProgress(progress = {}) {
  const p = {
    stage: progress.stage ?? "reading",
    operation: progress.operation ?? "scanning",
    worker: progress.worker ?? process.env.ASSETIWEAVE_WORKER_ID ?? undefined,
    path: progress.path,
    current: progress.current,
    total: progress.total,
  };
  emit("progress", {
    ...p,
    progress: p,
  });
}

export function emitWarning(message) {
  emit("warning", { message });
}

export function sha256(text) {
  return createHash("sha256").update(text).digest("hex");
}

export function sourceFingerprint(text) {
  return sha256(`${CONTENT_CARD_SCHEMA_VERSION}\0${text}`);
}

export function parseJsonValue(value) {
  if (typeof value !== "string") return null;
  const text = value.trim();
  if (!text.startsWith("{") && !text.startsWith("[")) return null;
  try {
    return JSON.parse(text);
  } catch {
    return null;
  }
}

export function metadata(contentCard, extra = {}) {
  return JSON.stringify({
    ...(extra && typeof extra === "object" && !Array.isArray(extra) ? extra : {}),
    content_card: contentCard,
  });
}

export function compactObject(value) {
  return Object.fromEntries(
    Object.entries(value).filter(([, entry]) => entry !== null && entry !== undefined && entry !== ""),
  );
}

export function smallMetadata(value) {
  if (!value || typeof value !== "object") return {};
  return compactObject({
    source_type: value.type,
    name: value.name,
    tool: value.tool ?? value.tool_name ?? value.toolName,
  });
}

export function firstString(...values) {
  return values.find((value) => typeof value === "string") ?? null;
}

export function firstNonEmptyString(...values) {
  for (const value of values) {
    if (typeof value === "string" && value.trim()) return value.trim();
  }
  return null;
}

export function collapseWhitespace(text) {
  return String(text ?? "").replace(/\s+/g, " ").trim();
}
