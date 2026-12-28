#!/usr/bin/env node

import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import {
  isExplicitlyTestOnlyRustFile,
  maskRustNonCode,
  stripTestOnlyItems,
  walkRustFiles,
} from "./rust-test-files.mjs";

/**
 * Host & mounting filesystem mutation guard (agent-docs/governance/testing.md §4).
 *
 * Any production Rust file under `backend/asset_core/src/host` or
 * `backend/skills/src/mounting` that performs filesystem mutations must call
 * `ensure_test_filesystem_mutation_isolated` so tests can never write into or
 * delete files from the developer's real `$HOME`.
 */

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(SCRIPT_DIR, "..");

export const HOST_FS_GUARD_SCOPES = [
  "backend/asset_core/src/host",
  "backend/skills/src/mounting",
];

const FS_MUTATION_PATTERN =
  /\b(?:(?:std::)?fs::(?:write|create_dir|create_dir_all|remove_file|remove_dir|remove_dir_all|rename|hard_link|copy)|(?:(?:std::)?fs::)?OpenOptions::new|(?:(?:std::)?fs::)?File::create)\s*\(/g;

const ISOLATION_GUARD_TOKEN = "ensure_test_filesystem_mutation_isolated(";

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

function isNonProductionPath(relPath) {
  return (
    relPath.includes("/tests/") ||
    relPath.endsWith("_tests.rs") ||
    relPath.endsWith("/tests.rs") ||
    /(^|\/)[^/]*test_support[^/]*\.rs$/.test(relPath) ||
    /(^|\/)[^/]*test_harness[^/]*\.rs$/.test(relPath)
  );
}

export function scanSourceForHostFsMutationGuard(source, relPath) {
  const code = maskRustNonCode(stripTestOnlyItems(source));
  const matches = [];
  FS_MUTATION_PATTERN.lastIndex = 0;
  let match;
  while ((match = FS_MUTATION_PATTERN.exec(code)) !== null) {
    matches.push({
      line: lineNumberAt(code, match.index),
      snippet: match[0].trim(),
    });
  }
  if (matches.length === 0) {
    return [];
  }
  if (code.includes(ISOLATION_GUARD_TOKEN)) {
    return [];
  }
  const first = matches[0];
  return [
    {
      file: relPath,
      line: first.line,
      snippet: first.snippet,
      mutationCount: matches.length,
      message: `${relPath}:${first.line}: found ${matches.length} filesystem mutation call(s) (first: \`${first.snippet}\`) without \`ensure_test_filesystem_mutation_isolated\`. Call asset_core::runtime::config::ensure_test_filesystem_mutation_isolated(path, "<op>") before mutating the host filesystem (agent-docs/governance/testing.md §4)`,
    },
  ];
}

export function scanHostFsMutationGuard(rootDir = REPO_ROOT) {
  const resolvedRoot = path.resolve(rootDir);
  const violations = [];
  let scannedFiles = 0;

  for (const relScope of HOST_FS_GUARD_SCOPES) {
    const absScope = path.join(resolvedRoot, relScope);
    if (!fs.existsSync(absScope)) continue;
    for (const file of walkRustFiles(absScope)) {
      const relPath = toPosix(path.relative(resolvedRoot, file));
      if (isNonProductionPath(relPath) || isExplicitlyTestOnlyRustFile(file)) {
        continue;
      }
      scannedFiles += 1;
      const source = fs.readFileSync(file, "utf8");
      violations.push(...scanSourceForHostFsMutationGuard(source, relPath));
    }
  }

  return { scannedFiles, violations };
}

function main() {
  const root = process.argv[2] ? path.resolve(process.argv[2]) : REPO_ROOT;
  const { scannedFiles, violations } = scanHostFsMutationGuard(root);
  if (violations.length > 0) {
    console.error(`宿主机文件系统写前熔断守卫失败：发现 ${violations.length} 处违规：`);
    for (const violation of violations) {
      console.error(`  ${violation.message}`);
    }
    process.exit(1);
  }
  console.log(
    `宿主机文件系统写前熔断守卫通过：扫描 ${scannedFiles} 个 host/mounting 生产 Rust 文件，零违规`,
  );
}

const isDirectExecution =
  process.argv[1] &&
  fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  main();
}
