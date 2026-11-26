/**
 * @file 协议输出、版本哈希与对象归一化基础库
 * @description 封装 stdio-ndjson-v1 协议发射、进度信封、文件稳定读取及 metadata 组装。
 */
import { createHash } from "node:crypto";
import { readFileSync, statSync } from "node:fs";

export const CONTENT_CARD_SCHEMA_VERSION = "claude-code-content-cards-v8";

export function emit(type, payload = {}) {
  process.stdout.write(`${JSON.stringify({ type, ...payload })}\n`);
}

export function fail(message) {
  emit("error", { message });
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
  for (let attempt = 0; attempt < 2; attempt++) {
    const before = fileVersionToken(filePath);
    const text = readFileSync(filePath, "utf8");
    const after = fileVersionToken(filePath);
    if (before === after) return { text, versionToken: after };
  }
  throw new Error(`session changed while being read: ${filePath}`);
}

export function compact(value) {
  return JSON.stringify(value);
}

export function compactObject(value) {
  return Object.fromEntries(
    Object.entries(value).filter(([, entry]) => entry !== null && entry !== undefined && entry !== ""),
  );
}

export function metadata(contentCard, extra = {}) {
  return JSON.stringify({
    ...(extra && typeof extra === "object" && !Array.isArray(extra) ? extra : {}),
    content_card: contentCard,
  });
}

export function collapseWhitespace(text) {
  return String(text ?? "").replace(/\s+/g, " ").trim();
}
