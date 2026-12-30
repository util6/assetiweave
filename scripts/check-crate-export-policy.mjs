#!/usr/bin/env node

import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { maskRustNonCode } from "./rust-test-files.mjs";

/**
 * ADR-0029 §2/§3：切片 crate 与组合根导出边界静态守卫。
 *
 * 1. 10 个纵切业务 crate（含 `agent_engine`、`agent_providers`）的 `src/lib.rs` 默认私有 + 精选 `pub use`：
 *    - 禁止 `pub use ...::*;` 通配再导出（`no-root-wildcard-reexport`）
 *    - 禁止 `pub mod <name>`，仅豁免受 `#[cfg(any(test, feature = "test-support"))]`
 *      门控的 `pub mod test_support;`（`no-public-slice-submodule`）
 * 2. `asset_service` 组合根：
 *    - `src/lib.rs`、`src/agents/mod.rs`、`src/workbench/mod.rs` 禁止 `pub use ...::*;`
 *    - `src/lib.rs` 仅允许暴露 ADR-0029 白名单命名空间 `pub mod`
 *    - `src/agents/mod.rs` 与 `src/workbench/mod.rs` 禁止 `pub mod`
 * 3. `prelude.rs` 棘轮：
 *    - 禁止任何 crate 根 `src/prelude.rs`
 *    - 仅允许存量旧内部 `prelude.rs`（当前 `LEGACY_PRELUDE_ALLOWLIST = []`，删除即收紧）
 * 4. 纵切业务 crate 禁重建横切分层目录：
 *    - `backend/<slice>/src/**` 下禁止存在名为 `application` / `domain` / `infrastructure` /
 *      `infra` / `store` / `service` 的目录（`service.rs` 等单文件合法，仅禁目录；`no-horizontal-layer-dirs`）
 * 5. 顶层模块保留名禁令（ADR-0029 §2）：
 *    - `backend/<crate>/src/{lib,main}.rs` 与 `desktop/src/{lib,main}.rs` 禁止声明顶层
 *      `mod core/std/alloc/proc_macro/test`（`no-reserved-top-level-module`）
 */

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(SCRIPT_DIR, "..");

export const SLICE_CRATES = [
  "brand_icons",
  "skills",
  "accounts",
  "conversations",
  "conversation_search",
  "memory",
  "web_bridge",
  "ai_orchestration",
  "agent_engine",
  "agent_providers",
];

export const RESERVED_TOP_LEVEL_MODULE_NAMES = [
  "core",
  "std",
  "alloc",
  "proc_macro",
  "test",
];

export const ALLOWED_ASSET_SERVICE_PUB_MODS = new Set([
  "agents",
  "workbench",
  "web_bridge",
  "ai_orchestration",
  "kernel",
  "memory",
  "brand_icons",
  "skills",
  "accounts",
  "conversations",
  "conversation_search",
]);

export const LEGACY_PRELUDE_ALLOWLIST = [];

export const HORIZONTAL_LAYER_DIR_NAMES = [
  "application",
  "domain",
  "infrastructure",
  "infra",
  "store",
  "service",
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

function checkWildcardReexports(code, relPath, violations) {
  const wildcardPattern = /\bpub\s+use\s+[^;]*::\s*\*\s*;/g;
  let match;
  while ((match = wildcardPattern.exec(code)) !== null) {
    const line = lineNumberAt(code, match.index);
    violations.push({
      rule: "no-root-wildcard-reexport",
      file: relPath,
      line,
      message: `${relPath}:${line}: wildcard re-export \`${match[0].replace(/\s+/g, " ")}\` is forbidden; use explicit curated \`pub use\` items instead (ADR-0029 §3)`,
    });
  }
}

function checkPubMods(rawSource, code, relPath, { allowedNames = new Set(), allowGatedTestSupport = false }, violations) {
  // Only match top-level `pub mod` declarations (column 0), not curated nested
  // sub-namespaces inside `pub mod conversations { pub mod ... { ... } }`.
  const modPattern = /((?:^#\[[^\n]*\]\r?\n)*)^pub\s+mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*[;{]/gm;
  let match;
  while ((match = modPattern.exec(code)) !== null) {
    const modName = match[2];
    const line = lineNumberAt(code, match.index + match[1].length);
    if (allowedNames.has(modName)) continue;

    if (allowGatedTestSupport && modName === "test_support") {
      const attrs = rawSource.slice(match.index, match.index + match[1].length);
      if (/cfg\s*\(\s*any\s*\([^)]*test[^)]*test-support[^)]*\)\s*\)/.test(attrs)) {
        continue;
      }
    }

    const allowedHint =
      allowedNames.size > 0
        ? `only allowlisted namespaces [${[...allowedNames].sort().join(", ")}] may be \`pub mod\``
        : "keep submodules private (`mod ...;`) and re-export curated symbols via explicit `pub use`";
    violations.push({
      rule: "no-public-slice-submodule",
      file: relPath,
      line,
      message: `${relPath}:${line}: public submodule \`pub mod ${modName}\` is forbidden; ${allowedHint} (ADR-0029 §3)`,
    });
  }
}

function walkPreludeFiles(dir, rootDir, out) {
  if (!fs.existsSync(dir)) return;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    if (entry.name === "target" || entry.name === "tests") continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      walkPreludeFiles(full, rootDir, out);
    } else if (entry.isFile() && entry.name === "prelude.rs") {
      out.push(toPosix(path.relative(rootDir, full)));
    }
  }
}

function walkHorizontalLayerDirs(dir, rootDir, sliceName, out) {
  if (!fs.existsSync(dir)) return;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue;
    const full = path.join(dir, entry.name);
    if (HORIZONTAL_LAYER_DIR_NAMES.includes(entry.name)) {
      out.push({
        sliceName,
        relPath: toPosix(path.relative(rootDir, full)),
        layer: entry.name,
      });
      continue;
    }
    walkHorizontalLayerDirs(full, rootDir, sliceName, out);
  }
}

function checkReservedTopLevelModules(code, relPath, violations) {
  const reservedSet = new Set(RESERVED_TOP_LEVEL_MODULE_NAMES);
  const topLevelModPattern = /^(?:pub(?:\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*[;{]/gm;
  let match;
  while ((match = topLevelModPattern.exec(code)) !== null) {
    const modName = match[1];
    if (!reservedSet.has(modName)) continue;
    const line = lineNumberAt(code, match.index);
    violations.push({
      rule: "no-reserved-top-level-module",
      file: relPath,
      line,
      message: `${relPath}:${line}: top-level module \`mod ${modName}\` uses a reserved Rust name [${RESERVED_TOP_LEVEL_MODULE_NAMES.join(", ")}] (ADR-0029 §2)`,
    });
  }
}

export function checkCrateExportPolicy(
  rootDir = REPO_ROOT,
  { requireLegacyAllowlistExists = false } = {},
) {
  const resolvedRoot = path.resolve(rootDir);
  const violations = [];

  // 1. Slice crates
  for (const crateName of SLICE_CRATES) {
    const relPath = `backend/${crateName}/src/lib.rs`;
    const fullPath = path.join(resolvedRoot, relPath);
    if (!fs.existsSync(fullPath)) continue;
    const raw = fs.readFileSync(fullPath, "utf8");
    const code = maskRustNonCode(raw);
    checkWildcardReexports(code, relPath, violations);
    checkPubMods(raw, code, relPath, { allowGatedTestSupport: true }, violations);
  }

  // 1b. Slice crates must not rebuild horizontal domain/store/infra/service dirs
  for (const crateName of SLICE_CRATES) {
    const srcDir = path.join(resolvedRoot, "backend", crateName, "src");
    const found = [];
    walkHorizontalLayerDirs(srcDir, resolvedRoot, crateName, found);
    for (const hit of found.sort((a, b) => a.relPath.localeCompare(b.relPath))) {
      violations.push({
        rule: "no-horizontal-layer-dirs",
        file: hit.relPath,
        line: 1,
        message: `${hit.relPath}: vertical slice \`${hit.sliceName}\` must not rebuild horizontal \`${hit.layer}/\` layer directory (keep capability submodules and \`service.rs\` single files instead; ADR-0029)`,
      });
    }
  }

  // 2. asset_service composition root
  const assetServiceChecks = [
    { relPath: "backend/asset_service/src/lib.rs", allowedNames: ALLOWED_ASSET_SERVICE_PUB_MODS },
    { relPath: "backend/asset_service/src/agents/mod.rs", allowedNames: new Set() },
    { relPath: "backend/asset_service/src/workbench/mod.rs", allowedNames: new Set() },
  ];
  for (const { relPath, allowedNames } of assetServiceChecks) {
    const fullPath = path.join(resolvedRoot, relPath);
    if (!fs.existsSync(fullPath)) continue;
    const raw = fs.readFileSync(fullPath, "utf8");
    const code = maskRustNonCode(raw);
    checkWildcardReexports(code, relPath, violations);
    checkPubMods(raw, code, relPath, { allowedNames }, violations);
  }

  // 3. prelude.rs ratchet across backend crates
  const foundPreludes = [];
  const backendDir = path.join(resolvedRoot, "backend");
  if (fs.existsSync(backendDir)) {
    for (const entry of fs.readdirSync(backendDir, { withFileTypes: true })) {
      if (!entry.isDirectory()) continue;
      walkPreludeFiles(path.join(backendDir, entry.name, "src"), resolvedRoot, foundPreludes);
    }
  }
  const allowSet = new Set(LEGACY_PRELUDE_ALLOWLIST);
  for (const relPath of foundPreludes.sort()) {
    if (/^backend\/[^/]+\/src\/prelude\.rs$/.test(relPath) || !allowSet.has(relPath)) {
      violations.push({
        rule: "no-new-prelude-file",
        file: relPath,
        line: 1,
        message: `${relPath}: new \`prelude.rs\` is forbidden (ADR-0029 §3); import required symbols explicitly instead`,
      });
    }
  }
  if (requireLegacyAllowlistExists) {
    for (const relPath of LEGACY_PRELUDE_ALLOWLIST) {
      if (!fs.existsSync(path.join(resolvedRoot, relPath))) {
        violations.push({
          rule: "stale-prelude-allowlist",
          file: relPath,
          line: 1,
          message: `${relPath}: legacy prelude allowlist entry no longer exists; tighten LEGACY_PRELUDE_ALLOWLIST in scripts/check-crate-export-policy.mjs`,
        });
      }
    }
  }

  // 4. Reserved top-level module names across backend/*/src/{lib,main}.rs and desktop/src/{lib,main}.rs
  const entryFiles = [];
  if (fs.existsSync(backendDir)) {
    for (const entry of fs.readdirSync(backendDir, { withFileTypes: true })) {
      if (!entry.isDirectory()) continue;
      for (const fileName of ["lib.rs", "main.rs"]) {
        const relPath = `backend/${entry.name}/src/${fileName}`;
        if (fs.existsSync(path.join(resolvedRoot, relPath))) entryFiles.push(relPath);
      }
    }
  }
  for (const fileName of ["lib.rs", "main.rs"]) {
    const relPath = `desktop/src/${fileName}`;
    if (fs.existsSync(path.join(resolvedRoot, relPath))) entryFiles.push(relPath);
  }
  for (const relPath of entryFiles.sort()) {
    const raw = fs.readFileSync(path.join(resolvedRoot, relPath), "utf8");
    const code = maskRustNonCode(raw);
    checkReservedTopLevelModules(code, relPath, violations);
  }

  return { violations };
}

function main() {
  const root = process.argv[2] ? path.resolve(process.argv[2]) : REPO_ROOT;
  const { violations } = checkCrateExportPolicy(root, {
    requireLegacyAllowlistExists: true,
  });
  if (violations.length > 0) {
    console.error(`Crate 导出边界守卫失败：发现 ${violations.length} 处违规：`);
    for (const violation of violations) {
      console.error(`  [${violation.rule}] ${violation.message}`);
    }
    process.exit(1);
  }
  console.log("Crate 导出边界守卫通过：切片默认私有 + asset_service 命名空间 + prelude 棘轮 + 禁横切目录 + 禁顶层保留模块名");
}

const isDirectExecution =
  process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  main();
}
