import { closeSync, openSync, readSync } from "node:fs";
import { StringDecoder } from "node:string_decoder";
import { readStableValue } from "./stable-read.mjs";

export const DEFAULT_JSONL_CHUNK_BYTES = 256 * 1024;

/**
 * Stream a UTF-8 line-delimited file in fixed byte chunks without materializing
 * the entire file as a single V8 string. Return `false` from `visitor` to stop early.
 * @param {string} filePath
 * @param {(line: string, lineIndex: number) => (boolean|void)} visitor
 * @param {{ chunkBytes?: number, maxLines?: number }} [options={}]
 */
export function forEachFileLine(filePath, visitor, options = {}) {
  const chunkBytes = Math.max(256, Math.trunc(Number(options.chunkBytes) || DEFAULT_JSONL_CHUNK_BYTES));
  const hasMaxLines = Number.isInteger(options.maxLines) && options.maxLines >= 0;
  const maxLines = hasMaxLines ? options.maxLines : Infinity;
  if (maxLines === 0) return;

  const buffer = Buffer.allocUnsafe(chunkBytes);
  const decoder = new StringDecoder("utf8");
  let fd = null;
  let pending = "";
  let lineIndex = 0;
  let stopped = false;

  const emitLine = (rawLine) => {
    if (lineIndex >= maxLines || stopped) {
      stopped = true;
      return false;
    }
    const line = rawLine.endsWith("\r") ? rawLine.slice(0, -1) : rawLine;
    const res = visitor(line, lineIndex);
    lineIndex += 1;
    if (res === false || lineIndex >= maxLines) {
      stopped = true;
      return false;
    }
    return true;
  };

  try {
    fd = openSync(filePath, "r");
    while (!stopped) {
      const bytesRead = readSync(fd, buffer, 0, chunkBytes, null);
      if (bytesRead <= 0) break;
      pending += decoder.write(bytesRead === chunkBytes ? buffer : buffer.subarray(0, bytesRead));
      let newlineIndex = pending.indexOf("\n");
      let start = 0;
      while (newlineIndex >= 0) {
        if (!emitLine(pending.slice(start, newlineIndex))) break;
        start = newlineIndex + 1;
        newlineIndex = pending.indexOf("\n", start);
      }
      if (!stopped && start > 0) {
        pending = pending.slice(start);
      }
    }
    if (!stopped) {
      pending += decoder.end();
      if (pending.length > 0) {
        emitLine(pending);
      }
    }
  } finally {
    if (fd !== null) {
      try { closeSync(fd); } catch {}
    }
  }
}

/**
 * Read at most `maxLines` lines from the head of a file using a small buffer.
 * @param {string} filePath
 * @param {number} [maxLines=8]
 * @param {{ chunkBytes?: number }} [options={}]
 * @returns {string[]}
 */
export function readFirstFileLines(filePath, maxLines = 8, options = {}) {
  const lines = [];
  forEachFileLine(
    filePath,
    (line) => {
      lines.push(line);
    },
    { maxLines, chunkBytes: options.chunkBytes ?? 16 * 1024 },
  );
  return lines;
}

/**
 * Split a raw UTF-8 Buffer/Uint8Array directly by `0x0A` byte offsets so large
 * decompressed payloads (e.g. `.jsonl.zst`) never become one giant V8 string.
 * @param {Buffer|Uint8Array} input
 * @returns {string[]}
 */
export function bufferToLines(input) {
  if (!input || input.length === 0) return [];
  const buffer = Buffer.isBuffer(input)
    ? input
    : Buffer.from(input.buffer, input.byteOffset, input.byteLength);
  const lines = [];
  let start = 0;
  while (start < buffer.length) {
    const nl = buffer.indexOf(0x0a, start);
    if (nl < 0) {
      const end = buffer[buffer.length - 1] === 0x0d ? buffer.length - 1 : buffer.length;
      if (end > start) lines.push(buffer.toString("utf8", start, end));
      break;
    }
    const end = nl > start && buffer[nl - 1] === 0x0d ? nl - 1 : nl;
    lines.push(buffer.toString("utf8", start, end));
    start = nl + 1;
  }
  return lines;
}

/**
 * Read all lines of a JSONL file into an array via chunked streaming.
 * @param {string} filePath
 * @param {{ chunkBytes?: number }} [options={}]
 * @returns {string[]}
 */
export function readJsonlLines(filePath, options = {}) {
  const lines = [];
  forEachFileLine(
    filePath,
    (line) => {
      lines.push(line);
    },
    options,
  );
  return lines;
}

/**
 * Read a JSONL file's lines stably with before/after version-token checks.
 * @param {string} filePath
 * @param {(filePath: string) => string} readToken
 * @param {{ maxAttempts?: number, baseDelayMs?: number, chunkBytes?: number }} [options={}]
 * @returns {{ lines: string[], versionToken: string }}
 */
export function readStableJsonlLines(filePath, readToken, options = {}) {
  const res = readStableValue({
    readToken: () => readToken(filePath),
    readValue: () => readJsonlLines(filePath, options),
    label: filePath,
    ...options,
  });
  return { lines: res.value, versionToken: res.versionToken };
}

/**
 * Stream-parse JSON objects from a JSONL file with before/after version-token checks.
 * Corrupt JSON lines are skipped so active partial writes never fail the whole session.
 * @param {string} filePath
 * @param {(filePath: string) => string} readToken
 * @param {{ maxAttempts?: number, baseDelayMs?: number, chunkBytes?: number }} [options={}]
 * @returns {{ objects: object[], versionToken: string }}
 */
export function readStableJsonlObjects(filePath, readToken, options = {}) {
  const res = readStableValue({
    readToken: () => readToken(filePath),
    readValue: () => {
      const objects = [];
      forEachFileLine(
        filePath,
        (line) => {
          if (!line.trim()) return;
          try {
            objects.push(JSON.parse(line));
          } catch {}
        },
        options,
      );
      return objects;
    },
    label: filePath,
    ...options,
  });
  return { objects: res.value, versionToken: res.versionToken };
}
