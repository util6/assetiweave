#!/usr/bin/env node

import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import {
  discoverBackendRustSrcDirs,
  isExplicitlyTestOnlyRustFile,
  maskRustNonCode,
  walkRustFiles,
} from "./rust-test-files.mjs";

/**
 * AGENTS.md §4：Rust 单元测试分离与镜像命名静态守卫。
 *
 * 1. `no-inline-unit-tests`：生产 Rust 文件禁止内联包含 `#[test]` / `#[tokio::test]`
 *    的 `#[cfg(test)] mod <name> { ... }`；必须拆分至同级 `<file>_tests.rs`
 *    并以 `#[cfg(test)] #[path = "<file>_tests.rs"] mod tests;` 挂载。
 *    不含测试函数的轻量故障注入模块（如 `artifact_swap.rs::faults`）允许保留。
 * 2. `no-new-unmirrored-tests-rs`：禁止在 `backend/<crate>/src/**` 或 `desktop/src/**`
 *    新增 `tests.rs`（目录模块 `dir/mod.rs` 应镜像为 `dir/<dir>_tests.rs`）；
 *    存量 4 个历史文件写入棘轮白名单，只准减少不准新增。
 */

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(SCRIPT_DIR, "..");

export const LEGACY_UNMIRRORED_TESTS_RS_ALLOWLIST = [
  "backend/asset_core/src/maintenance/backup/tests.rs",
  "backend/asset_core/src/runtime/tests.rs",
  "backend/conversations/src/infra/conversations/tests.rs",
  "backend/skills/src/infra/scanner/tests.rs",
];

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

function findMatchingBrace(source, openBraceIndex) {
  let depth = 0;
  for (let i = openBraceIndex; i < source.length; i += 1) {
    if (source[i] === "{") depth += 1;
    else if (source[i] === "}") {
      depth -= 1;
      if (depth === 0) return i;
    }
  }
  return -1;
}

export function scanInlineUnitTestsInSource(source, relPath) {
  const code = maskRustNonCode(source);
  const violations = [];
  const modPattern = /#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]\s*(?:#\s*\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*\{/g;
  let match;

  while ((match = modPattern.exec(code)) !== null) {
    const modName = match[1];
    const openBrace = match.index + match[0].length - 1;
    const closeBrace = findMatchingBrace(code, openBrace);
    if (closeBrace < 0) continue;
    const body = code.slice(openBrace, closeBrace + 1);
    if (!/#\s*\[\s*(?:tokio::)?test\b/.test(body)) continue;

    const line = lineNumberAt(code, match.index);
    const stem = path.posix.basename(relPath, ".rs");
    const targetFile =
      stem === "mod"
        ? `${path.posix.basename(path.posix.dirname(relPath))}_tests.rs`
        : `${stem}_tests.rs`;
    violations.push({
      rule: "no-inline-unit-tests",
      file: relPath,
      line,
      message: `${relPath}:${line}: inline \`#[cfg(test)] mod ${modName} { ... }\` with test functions is forbidden; extract it to sibling \`${targetFile}\` and mount via \`#[cfg(test)] #[path = "${targetFile}"] mod tests;\` (AGENTS.md §4)`,
    });
  }

  return violations;
}

export function checkRustTestOrganization(
  rootDir = REPO_ROOT,
  { requireLegacyAllowlistExists = false } = {},
) {
  const resolvedRoot = path.resolve(rootDir);
  const srcDirs = discoverBackendRustSrcDirs(resolvedRoot);
  const allowSet = new Set(LEGACY_UNMIRRORED_TESTS_RS_ALLOWLIST);
  const violations = [];
  let scannedFiles = 0;

  for (const relDir of srcDirs) {
    const absDir = path.join(resolvedRoot, relDir);
    for (const file of walkRustFiles(absDir)) {
      const relPath = toPosix(path.relative(resolvedRoot, file));
      if (path.posix.basename(relPath) === "tests.rs") {
        if (!allowSet.has(relPath)) {
          const dirName = path.posix.basename(path.posix.dirname(relPath));
          violations.push({
            rule: "no-new-unmirrored-tests-rs",
            file: relPath,
            line: 1,
            message: `${relPath}: new \`tests.rs\` is forbidden; rename to \`${dirName}_tests.rs\` to mirror its directory module (AGENTS.md §4)`,
          });
        }
        continue;
      }

      if (
        relPath.endsWith("_tests.rs") ||
        /(^|\/)test_support[^/]*\.rs$/.test(relPath) ||
        /(^|\/)test_harness[^/]*\.rs$/.test(relPath) ||
        isExplicitlyTestOnlyRustFile(file)
      ) {
        continue;
      }

      scannedFiles += 1;
      const source = fs.readFileSync(file, "utf8");
      violations.push(...scanInlineUnitTestsInSource(source, relPath));
    }
  }

  if (requireLegacyAllowlistExists) {
    for (const relPath of LEGACY_UNMIRRORED_TESTS_RS_ALLOWLIST) {
      if (!fs.existsSync(path.join(resolvedRoot, relPath))) {
        violations.push({
          rule: "stale-unmirrored-tests-allowlist",
          file: relPath,
          line: 1,
          message: `${relPath}: legacy \`tests.rs\` allowlist entry no longer exists; tighten LEGACY_UNMIRRORED_TESTS_RS_ALLOWLIST in scripts/check-rust-test-organization.mjs`,
        });
      }
    }
  }

  return { scannedFiles, violations };
}

function main() {
  const root = process.argv[2] ? path.resolve(process.argv[2]) : REPO_ROOT;
  const { scannedFiles, violations } = checkRustTestOrganization(root, {
    requireLegacyAllowlistExists: true,
  });
  if (violations.length > 0) {
    console.error(`Rust 测试组织守卫失败：发现 ${violations.length} 处违规：`);
    for (const violation of violations) {
      console.error(`  [${violation.rule}] ${violation.message}`);
    }
    process.exit(1);
  }
  console.log(
    `Rust 测试组织守卫通过：扫描 ${scannedFiles} 个生产 Rust 文件，零内联单元测试与零新增 tests.rs`,
  );
}

const isDirectExecution =
  process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  main();
}
