#!/usr/bin/env node

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

/**
 * #501 / ADR-0029 (T05)：工作区依赖策略门禁。
 *
 * 以 `cargo metadata --no-deps --format-version 1` 为唯一事实源：
 *  1. 任何工作区 package 名不得命中保留名（core/std/alloc/proc_macro/test）。
 *  2. 受管 crate 的直接依赖（非传递）不得命中 forbiddenDirectDeps；
 *     因为只检查 package.dependencies 而非索引传递闭包，workspace-hack 对
 *     zstd / base64 的传递依赖不会误伤。
 */

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(SCRIPT_DIR, "..");
export const DEFAULT_POLICY_PATH = path.join(SCRIPT_DIR, "workspace-dep-policy.json");
const DEFAULT_TIMEOUT_MS = 120_000;

export function loadWorkspaceDepPolicy(policyPath = DEFAULT_POLICY_PATH) {
  const parsed = JSON.parse(fs.readFileSync(policyPath, "utf8"));
  const reservedCrateNames = parsed.reservedCrateNames ?? parsed.reserved_crate_names ?? [];
  const forbiddenDirectDeps = parsed.forbiddenDirectDeps ?? parsed.forbidden_direct_deps ?? {};
  const productionOnlyForbiddenDeps =
    parsed.productionOnlyForbiddenDeps ?? parsed.production_only_forbidden_deps ?? {};
  return {
    reservedCrateNames: Array.isArray(reservedCrateNames) ? reservedCrateNames : [],
    forbiddenDirectDeps:
      forbiddenDirectDeps && typeof forbiddenDirectDeps === "object" ? forbiddenDirectDeps : {},
    productionOnlyForbiddenDeps:
      productionOnlyForbiddenDeps && typeof productionOnlyForbiddenDeps === "object"
        ? productionOnlyForbiddenDeps
        : {},
  };
}

export function loadWorkspaceMetadata(
  rootDir = REPO_ROOT,
  { cargoBin = process.env.CARGO?.trim() || "cargo", timeoutMs = DEFAULT_TIMEOUT_MS } = {},
) {
  const result = spawnSync(
    cargoBin,
    ["metadata", "--no-deps", "--format-version", "1"],
    {
      cwd: rootDir,
      encoding: "utf8",
      timeout: timeoutMs,
      maxBuffer: 64 * 1024 * 1024,
      env: { ...process.env, CARGO_TERM_COLOR: "never" },
    },
  );
  if (result.error) {
    throw new Error(`failed to run \`${cargoBin} metadata --no-deps\`: ${result.error.message}`);
  }
  if (result.status !== 0) {
    throw new Error(
      `\`${cargoBin} metadata --no-deps\` exited with ${result.status}: ${(result.stderr ?? "").trim()}`,
    );
  }
  return JSON.parse(result.stdout);
}

export function evaluateWorkspaceDepPolicy(metadata, policy) {
  const packages = Array.isArray(metadata?.packages) ? metadata.packages : [];
  const reserved = new Set(policy?.reservedCrateNames ?? []);
  const forbiddenMap = policy?.forbiddenDirectDeps ?? {};
  const violations = [];

  for (const pkg of packages) {
    const name = String(pkg.name ?? "");
    if (reserved.has(name)) {
      violations.push({
        rule: "reserved-crate-name",
        crate: name,
        message: `workspace crate "${name}" uses a reserved Rust crate name (${[...reserved].join(", ")})`,
      });
    }
  }

  const productionOnlyMap = policy?.productionOnlyForbiddenDeps ?? {};
  const managedCrates = new Set([
    ...Object.keys(forbiddenMap),
    ...Object.keys(productionOnlyMap),
  ]);
  for (const crateName of managedCrates) {
    const forbiddenRaw = forbiddenMap[crateName] ?? [];
    const pkg = packages.find((candidate) => candidate.name === crateName);
    if (!pkg) continue;
    const forbidden = new Set(Array.isArray(forbiddenRaw) ? forbiddenRaw : []);
    const productionOnly = new Set(
      Array.isArray(productionOnlyMap[crateName]) ? productionOnlyMap[crateName] : [],
    );
    for (const dep of pkg.dependencies ?? []) {
      const depName = String(dep.name ?? "");
      const kind = dep.kind ?? "normal";
      const forbiddenAll = forbidden.has(depName) || productionOnly.has(depName);
      const forbiddenHere = forbidden.has(depName) || (productionOnly.has(depName) && kind === "normal");
      if (!forbiddenAll || !forbiddenHere) continue;
      violations.push({
        rule: "forbidden-direct-dep",
        crate: crateName,
        dependency: depName,
        kind,
        message: `managed crate "${crateName}" must not directly depend on "${depName}" (${kind} dependency; ADR-0029 dependency policy)`,
      });
    }
  }

  return {
    scannedPackages: packages.length,
    violations,
  };
}

export function checkWorkspaceDepPolicy(
  rootDir = REPO_ROOT,
  { policyPath = DEFAULT_POLICY_PATH, metadata, ...metadataOptions } = {},
) {
  const policy = loadWorkspaceDepPolicy(policyPath);
  const resolvedMetadata = metadata ?? loadWorkspaceMetadata(rootDir, metadataOptions);
  return evaluateWorkspaceDepPolicy(resolvedMetadata, policy);
}

function main() {
  const root = process.argv[2] ? path.resolve(process.argv[2]) : REPO_ROOT;
  let report;
  try {
    report = checkWorkspaceDepPolicy(root);
  } catch (error) {
    console.error(`工作区依赖策略守卫失败：${error.message}`);
    process.exit(1);
  }
  if (report.violations.length > 0) {
    console.error(`工作区依赖策略守卫失败：发现 ${report.violations.length} 处违规：`);
    for (const violation of report.violations) {
      console.error(`  [${violation.rule}] ${violation.message}`);
    }
    process.exit(1);
  }
  console.log(
    `工作区依赖策略守卫通过：扫描 ${report.scannedPackages} 个工作区 crate（保留名 + 直接依赖策略）`,
  );
}

const isDirectExecution =
  process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  main();
}
