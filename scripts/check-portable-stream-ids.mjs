#!/usr/bin/env node

import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { discoverBackendRustSrcDirs } from "./rust-test-files.mjs";

/**
 * #492：便携 Stream ID 静态守卫。
 *
 * 确保不再将主机绝对路径或用户名硬编码/拼入 `stream_id` / `source_id`，
 * 并确保 `streams.rs` 的两个写入入口均调用 `validate_portable_stream_id`。
 */

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(SCRIPT_DIR, "..");

const EXTRA_SCAN_DIRS = ["builtin-assets/adapters"];

const TEXT_EXTENSIONS = new Set([
  ".rs",
  ".js",
  ".mjs",
  ".cjs",
  ".ts",
  ".tsx",
  ".json",
]);

const IGNORED_DIR_NAMES = new Set([
  "node_modules",
  "target",
  "dist",
  "build",
  ".git",
  "gen",
  "coverage",
  "migrations",
  "tests",
]);

const ALLOWLIST_FILES = [
  /(^|\/)backend\/conversations\/src\/domain\/stream_id\.rs$/,
  /(^|\/)backend\/conversations\/src\/store\/three_tier\/migration\.rs$/,
  /_tests\.rs$/,
  /\.test\.(mjs|js|ts|tsx)$/,
];

const POLLUTED_LITERAL_PATTERNS = [
  {
    name: "polluted_chatgpt_web_users_prefix",
    regex: /chatgpt-web-users-/i,
  },
  {
    name: "host_user_path_in_stream_or_source_id",
    regex:
      /\b(?:stream_id|source_id)\b[^\n;]{0,120}(?:\/Users\/|C:\\\\Users\\\\|C:\\Users\\|\bhomedir\s*\(|\bUSERPROFILE\b)/,
  },
];

function isAllowlisted(relPath) {
  return ALLOWLIST_FILES.some((pattern) => pattern.test(relPath));
}

function walkFiles(dir, out = []) {
  if (!fs.existsSync(dir)) return out;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    if (IGNORED_DIR_NAMES.has(entry.name)) continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      walkFiles(full, out);
    } else if (entry.isFile() && TEXT_EXTENSIONS.has(path.extname(entry.name))) {
      out.push(full);
    }
  }
  return out;
}

function extractFunctionBody(source, fnName) {
  const sigIndex = source.indexOf(`fn ${fnName}`);
  if (sigIndex === -1) return null;
  const openBrace = source.indexOf("{", sigIndex);
  if (openBrace === -1) return null;
  let depth = 0;
  for (let i = openBrace; i < source.length; i += 1) {
    if (source[i] === "{") depth += 1;
    else if (source[i] === "}") {
      depth -= 1;
      if (depth === 0) return source.slice(openBrace, i + 1);
    }
  }
  return null;
}

export function checkPortableStreamIds(root = REPO_ROOT) {
  const violations = [];
  const scanDirs = [...new Set([...discoverBackendRustSrcDirs(root), ...EXTRA_SCAN_DIRS])];

  for (const scanDir of scanDirs) {
    const absDir = path.join(root, scanDir);
    for (const file of walkFiles(absDir)) {
      const rel = path.relative(root, file).replace(/\\/g, "/");
      if (isAllowlisted(rel)) continue;
      const content = fs.readFileSync(file, "utf8");
      const lines = content.split(/\r?\n/);
      for (let i = 0; i < lines.length; i += 1) {
        const line = lines[i];
        const trimmed = line.trim();
        if (trimmed.startsWith("//") || trimmed.startsWith("*")) continue;
        for (const rule of POLLUTED_LITERAL_PATTERNS) {
          if (rule.regex.test(line)) {
            violations.push({
              rule: rule.name,
              file: rel,
              line: i + 1,
              snippet: trimmed.slice(0, 140),
            });
          }
        }
      }
    }
  }

  const streamsPath = path.join(
    root,
    "backend/conversations/src/store/conversation_repo/streams.rs",
  );
  if (fs.existsSync(streamsPath)) {
    const content = fs.readFileSync(streamsPath, "utf8");
    for (const fnName of [
      "upsert_conversation_stream_sqlx",
      "upsert_conversation_stream_tx",
    ]) {
      const body = extractFunctionBody(content, fnName);
      if (!body || !body.includes("validate_portable_stream_id")) {
        violations.push({
          rule: "missing_validate_portable_stream_id",
          file: "backend/conversations/src/store/conversation_repo/streams.rs",
          line: 1,
          snippet: `${fnName} must call validate_portable_stream_id`,
        });
      }
    }
  } else {
    violations.push({
      rule: "missing_streams_file",
      file: "backend/conversations/src/store/conversation_repo/streams.rs",
      line: 1,
      snippet: "streams.rs not found",
    });
  }

  return violations;
}

if (
  process.argv[1] &&
  path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
  const violations = checkPortableStreamIds(REPO_ROOT);
  if (violations.length > 0) {
    console.error(
      `portable stream id guard failed (${violations.length} violation(s)):`,
    );
    for (const v of violations) {
      console.error(`  [${v.rule}] ${v.file}:${v.line} -> ${v.snippet}`);
    }
    process.exit(1);
  }
  console.log("portable stream id guard passed");
}
