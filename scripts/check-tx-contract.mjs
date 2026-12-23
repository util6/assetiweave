#!/usr/bin/env node

import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import {
  discoverBackendRustSrcDirs,
  isExplicitlyTestOnlyRustFile,
  stripTestOnlyItems,
  walkRustFiles,
} from "./rust-test-files.mjs";

/**
 * ADR-0029 §4 / ADR-0025 互补静态守卫：
 *  1. `tx-fn-takes-transaction`：任何生产 `*_tx` 函数不得在参数列表中接收 `Transaction<`，
 *     必须使用 `conn: &mut sqlx::SqliteConnection`，以零开销适配 Transaction/PoolConnection/savepoint。
 *  2. `tx-fn-bumps-revision`：任何生产 `*_tx` 函数体内不得调用 `bump_state_revision_sqlx(`，
 *     修订号推进必须上提至开启 `begin_immediate` 的编排者在 `tx.commit()` 前恰好调用 1 次。
 *
 * （与 `asset_core::db::bump_state_revision_sqlx(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>, ...)`
 *  编译期类型门禁形成双闭环。）
 */

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(SCRIPT_DIR, "..");

function toPosix(relPath) {
  return relPath.split(path.sep).join("/");
}

function lineNumberAt(source, index) {
  let line = 1;
  for (let i = 0; i < index; i += 1) {
    if (source[i] === "\n") line += 1;
  }
  return line;
}

function findMatchingDelimiter(source, openIndex, openChar, closeChar) {
  let depth = 0;
  for (let i = openIndex; i < source.length; i += 1) {
    const ch = source[i];
    if (ch === openChar) depth += 1;
    else if (ch === closeChar) {
      depth -= 1;
      if (depth === 0) return i;
    }
  }
  return -1;
}

function isNonProductionPath(relPath) {
  return (
    relPath.includes("/tests/") ||
    relPath.endsWith("_tests.rs") ||
    relPath.endsWith("/tests.rs") ||
    /(^|\/)test_support[^/]*\.rs$/.test(relPath) ||
    /(^|\/)test_harness[^/]*\.rs$/.test(relPath)
  );
}

export function scanTxContractInSource(source, relPath) {
  const code = stripTestOnlyItems(source);
  const violations = [];
  const fnPattern = /\bfn\s+([a-z0-9_]+_tx)\b/g;
  let match;

  while ((match = fnPattern.exec(code)) !== null) {
    const fnName = match[1];
    let cursor = match.index + match[0].length;
    while (cursor < code.length && /\s/.test(code[cursor])) cursor += 1;
    if (code[cursor] === "<") {
      const genericEnd = findMatchingDelimiter(code, cursor, "<", ">");
      if (genericEnd < 0) continue;
      cursor = genericEnd + 1;
      while (cursor < code.length && /\s/.test(code[cursor])) cursor += 1;
    }
    if (code[cursor] !== "(") continue;
    const paramsEnd = findMatchingDelimiter(code, cursor, "(", ")");
    if (paramsEnd < 0) continue;
    const params = code.slice(cursor + 1, paramsEnd);
    const line = lineNumberAt(code, match.index);

    if (/\bTransaction\s*</.test(params)) {
      violations.push({
        rule: "tx-fn-takes-transaction",
        file: relPath,
        line,
        fnName,
        message: `${relPath}:${line}: ${fnName} accepts Transaction<...>; use \`conn: &mut sqlx::SqliteConnection\` so bare \`*_tx\` primitives compose across transactions/savepoints (ADR-0029 §4)`,
      });
    }

    // Find function body `{ ... }`; skip trait declarations ending with `;`.
    let bodyCursor = paramsEnd + 1;
    while (bodyCursor < code.length && code[bodyCursor] !== "{" && code[bodyCursor] !== ";") {
      bodyCursor += 1;
    }
    if (code[bodyCursor] !== "{") continue;
    const bodyEnd = findMatchingDelimiter(code, bodyCursor, "{", "}");
    if (bodyEnd < 0) continue;
    const body = code.slice(bodyCursor, bodyEnd + 1);
    const bumpMatch = /\bbump_state_revision_sqlx\s*\(/.exec(body);
    if (bumpMatch) {
      const bumpLine = lineNumberAt(code, bodyCursor + bumpMatch.index);
      violations.push({
        rule: "tx-fn-bumps-revision",
        file: relPath,
        line: bumpLine,
        fnName,
        message: `${relPath}:${bumpLine}: ${fnName} calls bump_state_revision_sqlx inside a \`*_tx\` helper; move the bump to the orchestrator that owns \`begin_immediate\` right before \`tx.commit()\` (ADR-0025 / ADR-0029 §4)`,
      });
    }
  }

  return violations;
}

export function checkTxContract(rootDir = REPO_ROOT) {
  const resolvedRoot = path.resolve(rootDir);
  const dirs = discoverBackendRustSrcDirs(resolvedRoot);
  const violations = [];
  let scannedFiles = 0;

  for (const relDir of dirs) {
    const absDir = path.join(resolvedRoot, relDir);
    for (const file of walkRustFiles(absDir)) {
      const relPath = toPosix(path.relative(resolvedRoot, file));
      if (isNonProductionPath(relPath) || isExplicitlyTestOnlyRustFile(file)) continue;
      scannedFiles += 1;
      const source = fs.readFileSync(file, "utf8");
      violations.push(...scanTxContractInSource(source, relPath));
    }
  }

  return { scannedFiles, violations };
}

function main() {
  const root = process.argv[2] ? path.resolve(process.argv[2]) : REPO_ROOT;
  const { scannedFiles, violations } = checkTxContract(root);
  if (violations.length > 0) {
    console.error(`*_tx 契约守卫失败：发现 ${violations.length} 处违规：`);
    for (const violation of violations) {
      console.error(`  [${violation.rule}] ${violation.message}`);
    }
    process.exit(1);
  }
  console.log(`*_tx 契约守卫通过：扫描 ${scannedFiles} 个生产 Rust 文件，零违规`);
}

const isDirectExecution =
  process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  main();
}
