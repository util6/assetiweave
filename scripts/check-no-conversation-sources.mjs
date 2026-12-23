#!/usr/bin/env node

import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { discoverBackendRustSrcDirs } from "./rust-test-files.mjs";

/**
 * #351 (T17)：`conversation_sources` 作为用户概念已彻底拔除。
 *
 * 本守卫静态扫描业务代码，确保零残留：
 *   - 表名 `conversation_sources`；
 *   - 领域类型 `ConversationSource`（按整词匹配，`ConversationSourceKind` 合法保留，
 *     它仍被适配器 `input_kinds` 复用）。
 *
 * 唯一白名单是「迁移历史」：`backend/asset_core/migrations/**` 记录旧表存在过，
 * 以及一份刻意冻结 pre-#351 旧 schema 的迁移回填测试夹具
 * （`sync_cursors_tests.rs`，用于验证 #347 游标回填）。
 */

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(SCRIPT_DIR, "..");

const EXTRA_SCAN_DIRS = ["frontend/src", "builtin-assets"];

const TEXT_EXTENSIONS = new Set([
  ".rs",
  ".ts",
  ".tsx",
  ".js",
  ".jsx",
  ".mjs",
  ".cjs",
  ".json",
  ".md",
  ".sql",
  ".toml",
  ".yaml",
  ".yml",
]);

const IGNORED_DIR_NAMES = new Set([
  "node_modules",
  "target",
  "dist",
  "build",
  ".git",
  "gen",
  "coverage",
]);

/** 迁移历史 + 冻结旧 schema 的迁移回填/重放夹具，允许出现旧表名。 */
const ALLOWLIST = [
  /(^|\/)backend\/asset_core\/migrations\//,
  /(^|\/)backend\/conversations\/src\/storage\/conversation_repo\/sync_cursors_tests\.rs$/,
  // 迁移重放夹具：为验证 20261024000001 的历史 util6 清理语句，临时重建最小旧表。
  /(^|\/)backend\/asset_core\/src\/db\/database_tests\.rs$/,
];

const TABLE_PATTERN = /conversation_sources/g;
const TYPE_PATTERN = /\bConversationSource\b/g;

function isAllowlisted(relativePath) {
  return ALLOWLIST.some((pattern) => pattern.test(relativePath));
}

function walk(dir, rootDir, files) {
  let entries;
  try {
    entries = fs.readdirSync(dir, { withFileTypes: true });
  } catch {
    return;
  }
  for (const entry of entries) {
    if (entry.name.startsWith(".") && entry.name !== ".well-known") continue;
    const fullPath = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (IGNORED_DIR_NAMES.has(entry.name)) continue;
      walk(fullPath, rootDir, files);
    } else if (entry.isFile()) {
      if (!TEXT_EXTENSIONS.has(path.extname(entry.name))) continue;
      files.push(fullPath);
    }
  }
}

function lineAndColumn(source, index) {
  let line = 1;
  let column = 1;
  for (let cursor = 0; cursor < index; cursor += 1) {
    if (source[cursor] === "\n") {
      line += 1;
      column = 1;
    } else {
      column += 1;
    }
  }
  return { line, column };
}

export function scanForConversationSources(root = REPO_ROOT) {
  const rootDir = path.resolve(root);
  const scanDirs = [...new Set([...discoverBackendRustSrcDirs(rootDir), ...EXTRA_SCAN_DIRS])];
  const files = [];
  for (const relativeDir of scanDirs) {
    const dir = path.join(rootDir, relativeDir);
    if (fs.existsSync(dir)) walk(dir, rootDir, files);
  }

  const hits = [];
  for (const file of files) {
    const relativePath = path.relative(rootDir, file).split(path.sep).join("/");
    if (isAllowlisted(relativePath)) continue;
    const source = fs.readFileSync(file, "utf8");
    for (const pattern of [TABLE_PATTERN, TYPE_PATTERN]) {
      pattern.lastIndex = 0;
      let match;
      while ((match = pattern.exec(source)) !== null) {
        hits.push({
          file: relativePath,
          token: match[0],
          ...lineAndColumn(source, match.index),
        });
      }
    }
  }

  return { scannedFiles: files.length, hits };
}

function main() {
  const { scannedFiles, hits } = scanForConversationSources(REPO_ROOT);
  if (hits.length > 0) {
    console.error(
      `#351 守卫失败：业务代码仍残留 ${hits.length} 处 conversation_sources / ConversationSource 引用`,
    );
    for (const hit of hits) {
      console.error(`  ${hit.file}:${hit.line}:${hit.column}  ${hit.token}`);
    }
    console.error(
      "白名单仅限 backend/asset_core/migrations/** 与 sync_cursors_tests.rs（冻结旧 schema 夹具）。",
    );
    process.exit(1);
  }
  console.log(
    `#351 守卫通过：扫描 ${scannedFiles} 个文件，零 conversation_sources / ConversationSource 残留`,
  );
}

const isDirectExecution =
  process.argv[1] &&
  fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  main();
}
