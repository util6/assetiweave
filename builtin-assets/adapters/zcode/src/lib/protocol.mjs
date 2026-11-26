import { createHash } from "node:crypto";

export const CONTENT_CARD_SCHEMA_VERSION = "zcode-content-cards-v7";

export function sanitizeSessionShortTitle(text, maxLength = 36) {
  if (!text) return null;
  let cleaned = String(text).trim();
  cleaned = cleaned.replace(/<USER_REQUEST>([\s\S]*?)<\/USER_REQUEST>/i, "$1");
  cleaned = cleaned.replace(/<\/?(?:USER_REQUEST|ADDITIONAL_METADATA|system_information|context|prompt)[^>]*>/gi, " ");
  cleaned = cleaned.replace(/^#+\s+/gm, "");
  cleaned = cleaned.replace(/```[\s\S]*?```/g, " ");
  cleaned = cleaned.replace(/`([^`]+)`/g, "$1");
  cleaned = cleaned.replace(/^\s*[-*+]\s+/gm, "");
  const firstLine = cleaned.split(/\r?\n/).map((line) => line.trim()).find((line) => Boolean(line) && !line.startsWith("<!--")) ?? "";
  if (!firstLine) return null;
  if (firstLine.length <= maxLength) return firstLine;
  return `${firstLine.slice(0, maxLength - 3).trim()}...`;
}

export function emit(payload) {
  process.stdout.write(`${JSON.stringify(payload)}\n`);
}

export function fail(error) {
  emit({
    type: "error",
    error: {
      message: error instanceof Error ? error.message : String(error),
      kind: error?.name || "Error",
    },
  });
}

export function emitProgress(progress = {}) {
  emit({
    type: "progress",
    progress: {
      stage: progress.stage ?? "reading",
      operation: progress.operation ?? "scanning",
      worker: progress.worker ?? process.env.ASSETIWEAVE_WORKER_ID ?? undefined,
      path: progress.path,
      current: progress.current,
      total: progress.total,
    },
  });
}

export function compactJson(value) {
  return JSON.stringify(value);
}

export function parseJson(text) {
  if (typeof text !== "string") return {};
  try {
    const value = JSON.parse(text);
    return value && typeof value === "object" && !Array.isArray(value) ? value : {};
  } catch {
    return {};
  }
}

export function compactObject(value) {
  if (!value || typeof value !== "object") return {};
  return Object.fromEntries(
    Object.entries(value).filter(([, entry]) => entry !== null && entry !== undefined && entry !== ""),
  );
}

export function contentCardMetadata(contentCard, extra = {}) {
  const metadata = { ...(extra && typeof extra === "object" ? extra : {}) };
  metadata.content_card = compactObject(contentCard);
  return compactJson(metadata);
}

export function smallMetadata(data) {
  if (!data || typeof data !== "object") return {};
  return compactObject({
    source_type: data.type,
    tool: data.tool || data.tool_name || data.toolName,
    title: data.title,
  });
}

export function sessionVersionToken(row) {
  const hash = createHash("sha256");
  hash.update(CONTENT_CARD_SCHEMA_VERSION);
  hash.update("\0");
  for (const key of ["id", "time_updated", "message_marker", "part_marker"]) {
    hash.update(String(row[key] ?? ""));
    hash.update("\0");
  }
  return hash.digest("hex");
}

export function timestamp(value) {
  if (value == null || typeof value === "boolean") return null;
  if (typeof value === "number") return String(Math.floor(value));
  const text = String(value).trim();
  return text || null;
}
