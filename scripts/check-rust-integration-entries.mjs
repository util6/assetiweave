#!/usr/bin/env node

import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { loadWorkspaceGraph } from "./change-impact.mjs";

/**
 * #440 / #447：全仓 Rust 集成测试入口白名单防反弹守卫。
 *
 * 锁死 T03（18 合 1）与 T04（12 合 1）物理合并成果：
 * 扫描工作区全部 Rust crate 的 `tests/` 根目录，任何未在白名单登记的
 * 顶层 `.rs`、`tests/<subdir>/main.rs` 集成测试二进制入口（或 `[[test]]` 声明）均判定守卫失败。
 */

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(SCRIPT_DIR, "..");

export const ALLOWED_INTEGRATION_TEST_ENTRIES = [
  "backend/agent_providers/tests/real_host_probe.rs",
  "backend/asset_core/tests/integration_tests.rs",
  "backend/asset_service/tests/integration_tests.rs",
  "backend/asset_service/tests/providers_live_verify.rs",
  "backend/cli/tests/cli_tests.rs",
  "backend/conversations/tests/integration_tests.rs",
];

function toPosix(relPath) {
  return relPath.split(path.sep).join("/");
}

function parseCargoTestTargets(rootDir, memberRel) {
  const cargoPath = path.join(rootDir, memberRel, "Cargo.toml");
  if (!fs.existsSync(cargoPath)) return [];
  const source = fs.readFileSync(cargoPath, "utf8");
  const targets = [];
  const blockPattern = /\[\[test\]\]([\s\S]*?)(?=\n\[|$)/g;
  let block;
  while ((block = blockPattern.exec(source)) !== null) {
    const pathMatch = block[1].match(/^\s*path\s*=\s*"([^"]+)"/m);
    const nameMatch = block[1].match(/^\s*name\s*=\s*"([^"]+)"/m);
    if (pathMatch) {
      targets.push(toPosix(path.posix.normalize(path.posix.join(toPosix(memberRel), pathMatch[1]))));
    } else if (nameMatch) {
      targets.push(toPosix(path.posix.join(toPosix(memberRel), "tests", `${nameMatch[1]}.rs`)));
    }
  }
  return targets;
}

export function scanRustIntegrationEntries(root = REPO_ROOT) {
  const rootDir = path.resolve(root);
  const allowedSet = new Set(ALLOWED_INTEGRATION_TEST_ENTRIES);
  // Dynamically discovered workspace members (cargo metadata --no-deps with
  // Cargo.toml fallback) so T07–T13 newly added crates are scanned automatically.
  const crateDirs = loadWorkspaceGraph(rootDir).crateRoots
    .map((entry) => entry.prefix.replace(/\/+$/, ""))
    .filter(Boolean);

  const entries = new Set();
  const violations = [];

  for (const memberRel of crateDirs) {
    const testsDir = path.join(rootDir, memberRel, "tests");
    if (fs.existsSync(testsDir) && fs.statSync(testsDir).isDirectory()) {
      for (const entry of fs.readdirSync(testsDir, { withFileTypes: true })) {
        let candidatePath = null;
        if (entry.isFile() && entry.name.endsWith(".rs")) {
          candidatePath = path.join(testsDir, entry.name);
        } else if (entry.isDirectory()) {
          const subdirMain = path.join(testsDir, entry.name, "main.rs");
          if (fs.existsSync(subdirMain) && fs.statSync(subdirMain).isFile()) {
            candidatePath = subdirMain;
          }
        }
        if (!candidatePath) continue;
        const relFile = toPosix(path.relative(rootDir, candidatePath));
        entries.add(relFile);
        if (!allowedSet.has(relFile)) {
          violations.push({
            file: relFile,
            message: `${relFile}: unlisted top-level Rust integration test binary; move tests as a submodule under an allowlisted suite (${ALLOWED_INTEGRATION_TEST_ENTRIES.join(", ")})`,
          });
        }
      }
    }

    for (const declaredTarget of parseCargoTestTargets(rootDir, memberRel)) {
      entries.add(declaredTarget);
      if (!allowedSet.has(declaredTarget)) {
        violations.push({
          file: declaredTarget,
          message: `${declaredTarget}: unlisted [[test]] target in ${memberRel}/Cargo.toml`,
        });
      }
    }
  }

  return {
    entries: [...entries].sort(),
    violations,
  };
}

function main() {
  const { entries, violations } = scanRustIntegrationEntries(REPO_ROOT);
  if (violations.length > 0) {
    console.error(`Rust 集成测试入口白名单守卫失败：发现 ${violations.length} 个未登记顶层集成测试二进制：`);
    for (const v of violations) {
      console.error(`  ${v.message}`);
    }
    process.exit(1);
  }
  console.log(
    `Rust 集成测试入口白名单守卫通过：共 ${entries.length} 个顶层集成测试入口 (${entries.join(", ")})`,
  );
}

const isDirectExecution =
  process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  main();
}
