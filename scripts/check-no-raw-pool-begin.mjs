#!/usr/bin/env node

import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { stripTestOnlyItems } from "./rust-test-files.mjs";

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(SCRIPT_DIR, "..");

const SQLITE_TRANSACTION_BEGIN_ALLOWLIST = new Set([
  "backend/asset_core/src/store/database_pool.rs",
  "backend/agent_providers/src/db.rs",
]);

function isIgnoredRustFile(relativePath) {
  return (
    relativePath.endsWith("_tests.rs") ||
    /(^|\/)tests\//.test(relativePath) ||
    /(^|\/)test_support[^/]*\.rs$/.test(relativePath)
  );
}

function walkRsFiles(dir, out) {
  let entries;
  try {
    entries = fs.readdirSync(dir, { withFileTypes: true });
  } catch {
    return;
  }
  for (const entry of entries) {
    if (entry.name.startsWith(".")) continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      walkRsFiles(full, out);
    } else if (entry.isFile() && entry.name.endsWith(".rs")) {
      out.push(full);
    }
  }
}

function collectProductionRsFiles(rootDir) {
  const files = [];
  const backendDir = path.join(rootDir, "backend");
  if (fs.existsSync(backendDir)) {
    for (const entry of fs.readdirSync(backendDir, { withFileTypes: true })) {
      if (!entry.isDirectory()) continue;
      const srcDir = path.join(backendDir, entry.name, "src");
      if (fs.existsSync(srcDir)) walkRsFiles(srcDir, files);
    }
  }
  const desktopSrc = path.join(rootDir, "desktop", "src");
  if (fs.existsSync(desktopSrc)) walkRsFiles(desktopSrc, files);
  return files;
}

function lineAndColumn(source, index) {
  let line = 1;
  let column = 1;
  for (let i = 0; i < index; i += 1) {
    if (source[i] === "\n") {
      line += 1;
      column = 1;
    } else {
      column += 1;
    }
  }
  return { line, column };
}

function isNonSqliteShutdownBegin(code, dotIndex) {
  const before = code.slice(Math.max(0, dotIndex - 64), dotIndex);
  return /\bshutdown\s*$/.test(before);
}

function isAllowlistedTransactionBegin(relativePath, code, raw, matchIndex, matchLength) {
  if (!SQLITE_TRANSACTION_BEGIN_ALLOWLIST.has(relativePath)) return false;
  const before = code.slice(Math.max(0, matchIndex - 64), matchIndex);
  if (!/\bTransaction\s*$/.test(before.trimEnd())) return false;
  const argsSlice = raw.slice(matchIndex + matchLength, matchIndex + matchLength + 160);
  if (argsSlice.includes('"BEGIN IMMEDIATE"')) return true;
  if (
    relativePath === "backend/asset_core/src/store/database_pool.rs" &&
    argsSlice.includes('"BEGIN DEFERRED"')
  ) {
    return true;
  }
  return false;
}

export function scanForRawPoolBegin(root = REPO_ROOT) {
  const rootDir = path.resolve(root);
  const files = collectProductionRsFiles(rootDir);
  const hits = [];
  let scannedFiles = 0;

  // Matches `.begin(`, `.begin_with(`, `::begin(`, or `::begin_with(` across lines.
  const pattern = /(\.|::)\s*begin(?:_with)?\s*\(/g;

  for (const file of files) {
    const relativePath = path.relative(rootDir, file).split(path.sep).join("/");
    if (isIgnoredRustFile(relativePath)) continue;
    scannedFiles += 1;
    const raw = fs.readFileSync(file, "utf8");
    const code = stripTestOnlyItems(raw);

    pattern.lastIndex = 0;
    let match;
    while ((match = pattern.exec(code)) !== null) {
      const op = match[1];
      const start = match.index;
      if (op === "." && isNonSqliteShutdownBegin(code, start)) continue;
      if (
        op === "::" &&
        isAllowlistedTransactionBegin(relativePath, code, raw, start, match[0].length)
      ) {
        continue;
      }
      const snippet = code.slice(Math.max(0, start - 24), Math.min(code.length, start + 16)).replace(/\s+/g, " ").trim();
      hits.push({
        file: relativePath,
        snippet,
        ...lineAndColumn(code, start),
      });
    }
  }

  return { scannedFiles, hits };
}

function main() {
  const { scannedFiles, hits } = scanForRawPoolBegin(REPO_ROOT);
  if (hits.length > 0) {
    console.error(`#485 BEGIN IMMEDIATE 守卫失败：检测到 ${hits.length} 处裸 .begin() / ::begin() 调用`);
    for (const hit of hits) {
      console.error(`  ${hit.file}:${hit.line}:${hit.column}  ${hit.snippet}`);
    }
    process.exit(1);
  }
  console.log(`#485 BEGIN IMMEDIATE 守卫通过：扫描 ${scannedFiles} 个生产 Rust 文件，零裸 .begin() 调用`);
}

const isDirectExecution =
  process.argv[1] &&
  fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  main();
}
