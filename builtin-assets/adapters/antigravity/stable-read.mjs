import { readFileSync } from "node:fs";
import { sleepSync } from "./sqlite.mjs";

export const DEFAULT_STABLE_READ_ATTEMPTS = 3;
export const DEFAULT_STABLE_READ_DELAY_MS = 35;

/**
 * Execute a read surrounded by before/after version-token checks with short
 * incremental backoff so concurrent writes do not produce torn snapshots.
 * @template T
 * @param {{
 *   readToken: () => string,
 *   readValue: () => T,
 *   maxAttempts?: number,
 *   baseDelayMs?: number,
 *   label?: string,
 * }} options
 * @returns {{ value: T, versionToken: string }}
 */
export function readStableValue({
  readToken,
  readValue,
  maxAttempts = DEFAULT_STABLE_READ_ATTEMPTS,
  baseDelayMs = DEFAULT_STABLE_READ_DELAY_MS,
  label = "session",
}) {
  const attempts = Math.max(1, Math.trunc(Number(maxAttempts) || 1));
  for (let attempt = 0; attempt < attempts; attempt += 1) {
    const before = readToken();
    const value = readValue();
    const after = readToken();
    if (before === after) {
      return { value, versionToken: after };
    }
    if (attempt + 1 < attempts) {
      sleepSync(baseDelayMs * (attempt + 1));
    }
  }
  throw new Error(`session changed while being read: ${label}`);
}

/**
 * Read a UTF-8 file stably with before/after version-token checks and backoff.
 * @param {string} filePath
 * @param {(filePath: string) => string} readToken
 * @param {{ maxAttempts?: number, baseDelayMs?: number }} [options={}]
 * @returns {{ text: string, versionToken: string }}
 */
export function readStableTextFile(filePath, readToken, options = {}) {
  const res = readStableValue({
    readToken: () => readToken(filePath),
    readValue: () => readFileSync(filePath, "utf8"),
    label: filePath,
    ...options,
  });
  return { text: res.value, versionToken: res.versionToken };
}
