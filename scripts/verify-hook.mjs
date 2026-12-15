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

const FULL_WORKSPACE_RUST_PATTERN =
  /\b(?:cargo\s+(?:test|nextest\s+run|clippy|check)\b[^\n;|&]*--workspace|pnpm\s+(?:rust:test|rust:clippy|rust:check)\b)/i;

const ANY_RUST_CHECK_PATTERN =
  /\b(?:cargo\s+(?:test|nextest|clippy|check|build)\b|pnpm\s+(?:rust:(?:test|clippy|check|fmt|deny)|cli:test(?::rust|:e2e)?|engine:build)\b)/i;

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

export function evaluateVerifyHook(payload, { env = process.env, impact } = {}) {
  const command = extractCommand(payload);
  if (!command) {
    return { allow: true, exitCode: 0 };
  }

  // Always allow the unified impact-aware verifier itself.
  if (/\bpnpm\s+verify:changed\b|node\s+scripts\/verify-changed\.mjs\b/.test(command)) {
    return { allow: true, exitCode: 0 };
  }

  const allowFull = hasAllowFullCheck(command, env);

  if (FULL_WORKSPACE_RUST_PATTERN.test(command) && !allowFull) {
    return {
      allow: false,
      exitCode: 2,
      reason:
        "Blocked full-workspace Rust check during dev loop. Use `pnpm verify:changed` (scoped checks), or set `ASSETIWEAVE_ALLOW_FULL_CHECK=1` for final integration.",
    };
  }

  if (ANY_RUST_CHECK_PATTERN.test(command) && !allowFull) {
    const cwd = payload?.cwd ? path.resolve(payload.cwd) : process.cwd();
    const resolvedImpact = impact ?? resolveImpactFromGit({ cwd });
    if (resolvedImpact.mode !== "none" && !resolvedImpact.run_rust) {
      return {
        allow: false,
        exitCode: 2,
        reason: `Blocked Rust command because current changes are ${resolvedImpact.mode} (no Rust impact). Run \`pnpm verify:changed\` instead, or set \`ASSETIWEAVE_ALLOW_FULL_CHECK=1\` to override.`,
      };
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
  const payloadFlagIdx = process.argv.indexOf("--payload");
  const raw =
    payloadFlagIdx >= 0 && process.argv[payloadFlagIdx + 1]
      ? process.argv[payloadFlagIdx + 1]
      : readStdinSync();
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
