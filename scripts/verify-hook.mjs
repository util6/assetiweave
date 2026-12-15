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
  /\bpnpm\s+(?:run\s+)?(?:rust:test|rust:clippy|rust:check)\b/i;

const CARGO_CHECK_OR_TEST_VERB_PATTERN =
  /\bcargo\s+(?:test|nextest\s+run|clippy|check)\b/i;

const CARGO_PACKAGE_SCOPE_PATTERN =
  /(?:^|\s)(?:-p|--package|--manifest-path)(?:\s|=|\S|$)/;

const CARGO_EXPLICIT_ALL_PATTERN = /(?:^|\s)(?:--workspace|--all)\b/;

const ANY_RUST_CHECK_PATTERN =
  /\b(?:cargo\s+(?:test|nextest|clippy|check|build)\b|pnpm\s+(?:run\s+)?(?:rust:(?:test|clippy|check|fmt|deny)|cli:test(?::rust|:e2e)?|engine:build)\b)/i;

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
