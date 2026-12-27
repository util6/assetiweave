import { createHash } from "node:crypto";
import { statSync } from "node:fs";
import { readStableJsonlLines } from "../../jsonl-reader.mjs";
import { readStableTextFile } from "../../stable-read.mjs";

export const ADAPTER_ID = "codebuddy";
export const CONTENT_CARD_SCHEMA_VERSION = "codebuddy-content-cards-v3";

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

export function emit(type, payload = {}) {
  process.stdout.write(`${JSON.stringify({ type, ...payload })}\n`);
}

export function fail(message) {
  emit("error", { message: message instanceof Error ? message.message : String(message) });
  emit("complete", { item: {} });
}

export function emitProgress(progress = {}) {
  emit("progress", {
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

export function sha256(text) {
  return createHash("sha256").update(text).digest("hex");
}

export function fileVersionToken(filePath) {
  const stat = statSync(filePath);
  return sha256(`${CONTENT_CARD_SCHEMA_VERSION}\0${stat.size}\0${stat.mtimeMs}`);
}

export function readStableFile(filePath) {
  return readStableTextFile(filePath, fileVersionToken);
}

export function readStableJsonlFile(filePath) {
  return readStableJsonlLines(filePath, fileVersionToken);
}

export function compactObject(value) {
  return Object.fromEntries(
    Object.entries(value).filter(([, entry]) => entry !== null && entry !== undefined && entry !== ""),
  );
}

export function collapseWhitespace(value) {
  return String(value ?? "").replace(/\s+/g, " ").trim();
}
