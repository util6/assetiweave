#!/usr/bin/env node

import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { resolveImpactFromGit } from "./change-impact.mjs";

/**
 * #440 / #447：运行期防越界工具拦截 Hook。
 *
 * 在支持 PreToolUse 的客户端中：
 * 1. 纯前端或纯文档改动时，阻断 Cargo/Rust 编译或测试命令；
 * 2. 开发循环中未显式携带 ASSETIWEAVE_ALLOW_FULL_CHECK=1 时，阻断全工作区重型 Rust 检查；
 *    提示改用 `pnpm verify:changed` 或在最终集成阶段显式放行。
 */

const SHELL_TOOL_NAMES = new Set(["bash", "run_command", "shell", "terminal"]);

const PNPM_FULL_RUST_PATTERN =
  /\bpnpm\s+(?:run\s+)?(?:rust:test:full|rust:clippy|rust:check)\b/i;

const PNPM_RUST_TEST_PATTERN = /\bpnpm\s+(?:run\s+)?rust:test\b(?!:)/i;

const PNPM_RUST_TEST_FULL_FLAG_PATTERN = /(?:^|\s)(?:--full|--workspace|--all)\b/;

const CARGO_CHECK_OR_TEST_VERB_PATTERN =
  /\bcargo\s+(?:test|nextest\s+run|clippy|check)\b/i;

const CARGO_PACKAGE_SCOPE_PATTERN =
  /(?:^|\s)(?:-p|--package|--manifest-path)(?:\s|=|\S|$)/;

const CARGO_EXPLICIT_ALL_PATTERN = /(?:^|\s)(?:--workspace|--all)\b/;

const ANY_RUST_CHECK_PATTERN =
  /\b(?:cargo\s+(?:test|nextest|clippy|check|build)\b|pnpm\s+(?:run\s+)?(?:rust:(?:test(?::full)?|clippy|check|fmt|deny)|cli:test(?::rust|:e2e)?|engine:build)\b)/i;

const VERIFY_CHANGED_SEGMENT_PATTERN =
  /^\s*(?:[A-Za-z_][A-Za-z0-9_]*=\S+\s+)*(?:pnpm\s+(?:run\s+)?verify:changed|node\s+scripts\/verify-changed\.mjs)\b/;

export function splitShellSegments(command) {
  const segments = [];
  let current = "";
  let quote = null;
  let escaped = false;

  for (let i = 0; i < command.length; i += 1) {
    const ch = command[i];
    if (escaped) {
      current += ch;
      escaped = false;
      continue;
    }
    if (ch === "\\" && quote !== "'") {
      current += ch;
      escaped = true;
      continue;
    }
    if (ch === "'" || ch === '"') {
      if (quote === ch) {
        quote = null;
      } else if (quote === null) {
        quote = ch;
      }
      current += ch;
      continue;
    }
    if (quote === null) {
      const next = command[i + 1];
      if ((ch === "&" && next === "&") || (ch === "|" && next === "|")) {
        if (current.trim()) segments.push(current.trim());
        current = "";
        i += 1;
        continue;
      }
      if (ch === ";" || ch === "|" || ch === "\n") {
        if (current.trim()) segments.push(current.trim());
        current = "";
        continue;
      }
    }
    current += ch;
  }

  if (current.trim()) segments.push(current.trim());
  return segments;
}

function extractCommand(payload) {
  if (!payload || typeof payload !== "object") return "";
  const toolName = String(payload.tool_name ?? payload.toolName ?? "").toLowerCase();
  if (toolName && !SHELL_TOOL_NAMES.has(toolName)) return "";
  const input = payload.tool_input ?? payload.input ?? payload;
  if (typeof input === "string") return input;
  return String(input?.command ?? input?.CommandLine ?? payload.command ?? "").trim();
}

function hasAllowFullCheck(command, env) {
  if (String(env?.ASSETIWEAVE_ALLOW_FULL_CHECK ?? "").trim() === "1") {
    return true;
  }
  return /(?:^|\s)ASSETIWEAVE_ALLOW_FULL_CHECK=1(?:\s|$)/.test(command);
}

function isFullWorkspaceSegment(segment) {
  if (PNPM_FULL_RUST_PATTERN.test(segment)) {
    return true;
  }
  if (PNPM_RUST_TEST_PATTERN.test(segment) && PNPM_RUST_TEST_FULL_FLAG_PATTERN.test(segment)) {
    return true;
  }
  if (CARGO_CHECK_OR_TEST_VERB_PATTERN.test(segment)) {
    if (CARGO_EXPLICIT_ALL_PATTERN.test(segment)) {
      return true;
    }
    if (!CARGO_PACKAGE_SCOPE_PATTERN.test(segment)) {
      return true;
    }
  }
  return false;
}

const VALUE_FLAGS = new Set([
  "-p",
  "--package",
  "--profile",
  "--manifest-path",
  "--target",
  "--target-dir",
  "--features",
  "--jobs",
  "-j",
  "--threads",
  "--test-threads",
  "--retries",
  "--slow-timeout",
  "--status-level",
  "--final-status-level",
  "--format",
  "--config-file",
  "--partition",
]);

function tokenizeShellSegment(segment) {
  const tokens = [];
  let current = "";
  let quote = null;
  let escaped = false;
  for (let i = 0; i < segment.length; i += 1) {
    const ch = segment[i];
    if (escaped) {
      current += ch;
      escaped = false;
      continue;
    }
    if (ch === "\\" && quote !== "'") {
      escaped = true;
      continue;
    }
    if (ch === "'" || ch === '"') {
      if (quote === ch) quote = null;
      else if (quote === null) quote = ch;
      continue;
    }
    if (quote === null && /\s/.test(ch)) {
      if (current) {
        tokens.push(current);
        current = "";
      }
      continue;
    }
    current += ch;
  }
  if (current) tokens.push(current);
  return tokens;
}

export function isUnfilteredAssetCoreTestSegment(segment) {
  const tokens = tokenizeShellSegment(segment);
  let argStart = -1;
  let isNextest = false;
  let skipFirstPnpmDashDash = false;

  const cargoIdx = tokens.indexOf("cargo");
  if (cargoIdx >= 0) {
    const sub = tokens[cargoIdx + 1];
    if (sub === "test") {
      argStart = cargoIdx + 2;
    } else if (sub === "nextest" && tokens[cargoIdx + 2] === "run") {
      argStart = cargoIdx + 3;
      isNextest = true;
    }
  }

  if (argStart < 0) {
    const pnpmIdx = tokens.indexOf("pnpm");
    if (pnpmIdx >= 0) {
      const scriptIdx = tokens[pnpmIdx + 1] === "run" ? pnpmIdx + 2 : pnpmIdx + 1;
      if (tokens[scriptIdx] === "rust:test") {
        argStart = scriptIdx + 1;
        isNextest = true;
        skipFirstPnpmDashDash = true;
      }
    }
  }

  if (argStart < 0) {
    return false;
  }

  let targetsAssetCore = false;
  let hasFilter = false;
  let afterDoubleDash = false;
  let skippedPnpmDashDash = false;

  for (let i = argStart; i < tokens.length; i += 1) {
    const token = tokens[i];
    if (afterDoubleDash) {
      if (token && !token.startsWith("-")) {
        hasFilter = true;
      }
      continue;
    }
    if (token === "--") {
      if (skipFirstPnpmDashDash && !skippedPnpmDashDash) {
        skippedPnpmDashDash = true;
        continue;
      }
      afterDoubleDash = true;
      continue;
    }
    if (token === "-p" || token === "--package") {
      const pkg = tokens[i + 1];
      if (pkg === "asset_core") targetsAssetCore = true;
      i += 1;
      continue;
    }
    if (token.startsWith("--package=")) {
      if (token.slice("--package=".length) === "asset_core") targetsAssetCore = true;
      continue;
    }
    if (token.startsWith("-p=")) {
      if (token.slice("-p=".length) === "asset_core") targetsAssetCore = true;
      continue;
    }
    if (
      token === "-E" ||
      token === "--filterset" ||
      token.startsWith("-E=") ||
      token.startsWith("--filterset=") ||
      token === "--test" ||
      token.startsWith("--test=") ||
      token === "--bin" ||
      token.startsWith("--bin=") ||
      token === "--example" ||
      token.startsWith("--example=") ||
      token === "--doc"
    ) {
      hasFilter = true;
      if (token === "-E" || token === "--filterset" || token === "--test" || token === "--bin" || token === "--example") {
        i += 1;
      }
      continue;
    }
    if (VALUE_FLAGS.has(token)) {
      i += 1;
      continue;
    }
    if (token.startsWith("-")) {
      continue;
    }
    if (!isNextest || token) {
      hasFilter = true;
    }
  }

  return targetsAssetCore && !hasFilter;
}

export function evaluateVerifyHook(payload, { env = process.env, impact } = {}) {
  const command = extractCommand(payload);
  if (!command) {
    return { allow: true, exitCode: 0 };
  }

  const globalAllowFull = hasAllowFullCheck(command, env);
  const segments = splitShellSegments(command);
  let resolvedImpact = impact;

  for (const segment of segments) {
    if (VERIFY_CHANGED_SEGMENT_PATTERN.test(segment)) {
      continue;
    }

    const segmentAllowFull = globalAllowFull || hasAllowFullCheck(segment, env);

    if (isFullWorkspaceSegment(segment) && !segmentAllowFull) {
      return {
        allow: false,
        exitCode: 2,
        reason:
          "Blocked full-workspace or unscoped Rust check during dev loop. Use `pnpm verify:changed` or `-p <crate>`, or set `ASSETIWEAVE_ALLOW_FULL_CHECK=1` for final integration.",
      };
    }

    if (ANY_RUST_CHECK_PATTERN.test(segment) && !segmentAllowFull) {
      if (!resolvedImpact) {
        const cwd = payload?.cwd ? path.resolve(payload.cwd) : process.cwd();
        resolvedImpact = resolveImpactFromGit({ cwd });
      }
      if (resolvedImpact.mode !== "none" && !resolvedImpact.run_rust) {
        return {
          allow: false,
          exitCode: 2,
          reason: `Blocked Rust command because current changes are ${resolvedImpact.mode} (no Rust impact). Run \`pnpm verify:changed\` instead, or set \`ASSETIWEAVE_ALLOW_FULL_CHECK=1\` to override.`,
        };
      }
      if (
        isUnfilteredAssetCoreTestSegment(segment) &&
        resolvedImpact.run_rust &&
        !resolvedImpact.rust_domain_full &&
        Array.isArray(resolvedImpact.rust_coupled_domains) &&
        resolvedImpact.rust_coupled_domains.length > 0 &&
        resolvedImpact.rust_nextest_filter
      ) {
        return {
          allow: false,
          exitCode: 2,
          reason: `Blocked unfiltered \`-p asset_core\` test run for domain-scoped change [${resolvedImpact.rust_coupled_domains.join(",")}]. Run \`pnpm verify:changed\` or pass \`-E '${resolvedImpact.rust_nextest_filter}'\`, or set \`ASSETIWEAVE_ALLOW_FULL_CHECK=1\` to override.`,
        };
      }
    }
  }

  return { allow: true, exitCode: 0 };
}

function readStdinSync() {
  try {
    return fs.readFileSync(0, "utf8");
  } catch {
    return "";
  }
}

function main() {
  const raw = readStdinSync();
  if (!raw.trim()) {
    process.exit(0);
  }

  let payload;
  try {
    payload = JSON.parse(raw);
  } catch {
    process.exit(0);
  }

  const decision = evaluateVerifyHook(payload, { env: process.env });
  if (!decision.allow) {
    console.error(decision.reason);
    process.exit(decision.exitCode);
  }
}

const isDirectExecution =
  process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  main();
}
