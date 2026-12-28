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
  const allowedWorkspaceDeps =
    parsed.allowedWorkspaceDeps ?? parsed.allowed_workspace_deps ?? null;
  const allowedWorkspaceDevDeps =
    parsed.allowedWorkspaceDevDeps ?? parsed.allowed_workspace_dev_deps ?? {};
  const requiredFeatureConstraints =
    parsed.requiredFeatureConstraints ?? parsed.required_feature_constraints ?? {};
  return {
    reservedCrateNames: Array.isArray(reservedCrateNames) ? reservedCrateNames : [],
    allowedWorkspaceDeps:
      allowedWorkspaceDeps && typeof allowedWorkspaceDeps === "object"
        ? allowedWorkspaceDeps
        : null,
    allowedWorkspaceDevDeps:
      allowedWorkspaceDevDeps && typeof allowedWorkspaceDevDeps === "object"
        ? allowedWorkspaceDevDeps
        : {},
    forbiddenDirectDeps:
      forbiddenDirectDeps && typeof forbiddenDirectDeps === "object" ? forbiddenDirectDeps : {},
    productionOnlyForbiddenDeps:
      productionOnlyForbiddenDeps && typeof productionOnlyForbiddenDeps === "object"
        ? productionOnlyForbiddenDeps
        : {},
    requiredFeatureConstraints:
      requiredFeatureConstraints && typeof requiredFeatureConstraints === "object"
        ? requiredFeatureConstraints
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

function parseWorkspaceDepsFromRootCargo(rootCargoToml) {
  const keys = new Set();
  let inSection = false;
  for (const rawLine of rootCargoToml.split(/\r?\n/)) {
    const line = rawLine.replace(/#.*$/, "").trim();
    if (!line) continue;
    const headerMatch = line.match(/^\[([^\]]+)\]$/);
    if (headerMatch) {
      inSection = headerMatch[1].trim() === "workspace.dependencies";
      continue;
    }
    if (!inSection) continue;
    const m = line.match(/^([A-Za-z0-9_-]+)\s*=/);
    if (m) keys.add(m[1]);
  }
  return keys;
}

function isDependencySectionHeader(header) {
  return /^(?:dependencies|dev-dependencies|build-dependencies|target\..+\.(?:dependencies|dev-dependencies|build-dependencies))$/.test(
    header,
  );
}

function memberDepUsesWorkspace(manifestText, depName) {
  const keyPattern = new RegExp(`^${depName.replace(/[-_]/g, "[-_]")}\\s*=\\s*(.+)$`);
  const subtablePattern = new RegExp(
    `^(?:dependencies|dev-dependencies|build-dependencies|target\\..+\\.(?:dependencies|dev-dependencies|build-dependencies))\\.${depName.replace(/[-_]/g, "[-_]")}$`,
  );
  let section = "";
  let found = false;
  let allWorkspace = true;
  for (const rawLine of manifestText.split(/\r?\n/)) {
    const line = rawLine.replace(/#.*$/, "").trim();
    if (!line) continue;
    const headerMatch = line.match(/^\[([^\]]+)\]$/);
    if (headerMatch) {
      section = headerMatch[1].trim();
      if (subtablePattern.test(section)) {
        found = true;
      }
      continue;
    }
    if (isDependencySectionHeader(section)) {
      const m = line.match(keyPattern);
      if (m) {
        found = true;
        if (!/\bworkspace\s*=\s*true\b/.test(m[1])) {
          allWorkspace = false;
        }
      }
    } else if (subtablePattern.test(section) && /^workspace\s*=\s*true\b/.test(line)) {
      found = true;
    }
  }
  return found ? allWorkspace : null;
}

function hasWorkspaceDepKey(wsDeps, depName) {
  if (wsDeps.has(depName)) return true;
  const normalized = depName.replace(/_/g, "-");
  for (const key of wsDeps) {
    if (key.replace(/_/g, "-") === normalized) return true;
  }
  return false;
}

export function evaluateWorkspaceDepPolicy(metadata, policy, options = {}) {
  const packages = Array.isArray(metadata?.packages) ? metadata.packages : [];
  const reserved = new Set(policy?.reservedCrateNames ?? []);
  const forbiddenMap = policy?.forbiddenDirectDeps ?? {};
  const allowedWsMap = policy?.allowedWorkspaceDeps ?? null;
  const allowedWsDevMap = policy?.allowedWorkspaceDevDeps ?? {};
  const violations = [];
  const workspaceNames = new Set(packages.map((pkg) => String(pkg.name ?? "")).filter(Boolean));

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

  if (allowedWsMap && Object.keys(allowedWsMap).length > 0) {
    for (const pkg of packages) {
      const name = String(pkg.name ?? "");
      if (!name) continue;
      if (!Object.hasOwn(allowedWsMap, name)) {
        violations.push({
          rule: "unmanaged-workspace-crate",
          crate: name,
          message: `workspace crate "${name}" is not registered in scripts/workspace-dep-policy.json allowedWorkspaceDeps; register its ADR-0029 dependency allowlist explicitly`,
        });
      }
    }
    for (const configuredName of Object.keys(allowedWsMap).sort()) {
      if (!workspaceNames.has(configuredName)) {
        violations.push({
          rule: "stale-workspace-policy-entry",
          crate: configuredName,
          message: `scripts/workspace-dep-policy.json allowedWorkspaceDeps lists "${configuredName}" which is no longer a workspace package; remove the stale entry`,
        });
      }
    }

    for (const pkg of packages) {
      const crateName = String(pkg.name ?? "");
      if (!Object.hasOwn(allowedWsMap, crateName)) continue;
      const allowedNormal = new Set(
        Array.isArray(allowedWsMap[crateName]) ? allowedWsMap[crateName] : [],
      );
      const allowedDevExtra = new Set(
        Array.isArray(allowedWsDevMap[crateName]) ? allowedWsDevMap[crateName] : [],
      );
      for (const dep of pkg.dependencies ?? []) {
        const depName = String(dep.name ?? "");
        if (!workspaceNames.has(depName)) continue;
        const kind = dep.kind ?? "normal";
        // Self dev-dependencies enable a crate's own `test-support` feature.
        if (depName === crateName && kind === "dev") continue;
        const permitted =
          kind === "dev"
            ? allowedNormal.has(depName) || allowedDevExtra.has(depName)
            : allowedNormal.has(depName);
        if (!permitted) {
          violations.push({
            rule: "disallowed-workspace-dep",
            crate: crateName,
            dependency: depName,
            kind,
            message: `workspace crate "${crateName}" must not depend on workspace crate "${depName}" (${kind}; not in scripts/workspace-dep-policy.json allowedWorkspaceDeps/allowedWorkspaceDevDeps). Route cross-slice access through asset_core::contracts narrow ports or move cross-slice tests to backend/asset_service/tests/integration_tests/ (ADR-0029)`,
          });
        }
      }
    }
  }

  // Always detect workspace dependency cycles across normal + dev + build edges
  // (ignoring self-edges such as `asset_core -> asset_core (dev)`).
  const adjacency = new Map();
  for (const pkg of packages) {
    const name = String(pkg.name ?? "");
    if (!name) continue;
    const edges = adjacency.get(name) ?? new Map();
    for (const dep of pkg.dependencies ?? []) {
      const depName = String(dep.name ?? "");
      if (!workspaceNames.has(depName) || depName === name) continue;
      const kind = dep.kind ?? "normal";
      const existingKinds = edges.get(depName) ?? new Set();
      existingKinds.add(kind);
      edges.set(depName, existingKinds);
    }
    adjacency.set(name, edges);
  }
  const color = new Map(); // 0=unvisited, 1=visiting, 2=done
  const stack = [];
  const reportedCycles = new Set();
  const visit = (node) => {
    color.set(node, 1);
    stack.push(node);
    const edges = adjacency.get(node);
    if (edges) {
      for (const next of [...edges.keys()].sort()) {
        const state = color.get(next) ?? 0;
        if (state === 1) {
          const cycleStart = stack.indexOf(next);
          const cycleNodes = stack.slice(cycleStart);
          const rotations = cycleNodes.map((_, idx) =>
            [...cycleNodes.slice(idx), ...cycleNodes.slice(0, idx)].join("->"),
          );
          const canonical = rotations.sort()[0];
          if (!reportedCycles.has(canonical)) {
            reportedCycles.add(canonical);
            const pathParts = [];
            for (let i = 0; i < cycleNodes.length; i += 1) {
              const from = cycleNodes[i];
              const to = cycleNodes[(i + 1) % cycleNodes.length];
              const kinds = [...(adjacency.get(from)?.get(to) ?? [])].sort().join("+");
              pathParts.push(`${from} --(${kinds})-->`);
            }
            pathParts.push(cycleNodes[0]);
            violations.push({
              rule: "workspace-dependency-cycle",
              cycle: cycleNodes,
              message: `workspace dependency cycle detected (including dev/build edges): ${pathParts.join(" ")}. Break the cycle via asset_core::contracts narrow ports or move cross-slice tests to backend/asset_service/tests/integration_tests/ (ADR-0029)`,
            });
          }
        } else if (state === 0) {
          visit(next);
        }
      }
    }
    stack.pop();
    color.set(node, 2);
  };
  for (const name of [...workspaceNames].sort()) {
    if ((color.get(name) ?? 0) === 0) {
      visit(name);
    }
  }

  const productionOnlyMap = policy?.productionOnlyForbiddenDeps ?? {};
  // Reject contradictory policy entries where a dependency is both allowed and forbidden.
  if (allowedWsMap) {
    for (const crateName of Object.keys(allowedWsMap).sort()) {
      const allowedNormal = Array.isArray(allowedWsMap[crateName]) ? allowedWsMap[crateName] : [];
      const forbiddenAll = new Set(
        Array.isArray(forbiddenMap[crateName]) ? forbiddenMap[crateName] : [],
      );
      const forbiddenProd = new Set(
        Array.isArray(productionOnlyMap[crateName]) ? productionOnlyMap[crateName] : [],
      );
      for (const dep of allowedNormal) {
        if (forbiddenAll.has(dep) || forbiddenProd.has(dep)) {
          violations.push({
            rule: "contradictory-workspace-policy",
            crate: crateName,
            dependency: dep,
            message: `scripts/workspace-dep-policy.json contradicts itself for "${crateName}": "${dep}" appears in both allowedWorkspaceDeps and forbiddenDirectDeps/productionOnlyForbiddenDeps`,
          });
        }
      }
      const allowedDevExtra = Array.isArray(allowedWsDevMap[crateName])
        ? allowedWsDevMap[crateName]
        : [];
      for (const dep of allowedDevExtra) {
        if (forbiddenAll.has(dep)) {
          violations.push({
            rule: "contradictory-workspace-policy",
            crate: crateName,
            dependency: dep,
            message: `scripts/workspace-dep-policy.json contradicts itself for "${crateName}": "${dep}" appears in both allowedWorkspaceDevDeps and forbiddenDirectDeps`,
          });
        }
      }
    }
  }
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

  const featureConstraintsMap = policy?.requiredFeatureConstraints ?? {};
  for (const [crateName, depMap] of Object.entries(featureConstraintsMap)) {
    const pkg = packages.find((candidate) => candidate.name === crateName);
    if (!pkg) continue;
    for (const [depName, constraint] of Object.entries(depMap ?? {})) {
      if (!constraint || typeof constraint !== "object") continue;
      for (const dep of pkg.dependencies ?? []) {
        if (String(dep.name ?? "") !== depName) continue;
        const kind = dep.kind ?? "normal";
        if (constraint.defaultFeatures === false && dep.uses_default_features !== false) {
          violations.push({
            rule: "forbidden-dep-feature",
            crate: crateName,
            dependency: depName,
            kind,
            message: `crate "${crateName}" must depend on "${depName}" (${kind}) with \`default-features = false\` in its Cargo.toml (scripts/workspace-dep-policy.json requiredFeatureConstraints; ADR-0032)`,
          });
        }
        const enabledFeatures = new Set(Array.isArray(dep.features) ? dep.features : []);
        for (const forbiddenFeature of constraint.forbiddenFeatures ?? []) {
          if (enabledFeatures.has(forbiddenFeature)) {
            violations.push({
              rule: "forbidden-dep-feature",
              crate: crateName,
              dependency: depName,
              feature: forbiddenFeature,
              kind,
              message: `crate "${crateName}" must not enable feature "${forbiddenFeature}" on "${depName}" (${kind}); remove "${forbiddenFeature}" from ${crateName}'s Cargo.toml (ADR-0032)`,
            });
          }
        }
      }
    }
  }

  let rootCargoToml = options.rootCargoToml ?? null;
  if (rootCargoToml === null && options.rootDir) {
    const rootCargoPath = path.join(options.rootDir, "Cargo.toml");
    if (fs.existsSync(rootCargoPath)) {
      rootCargoToml = fs.readFileSync(rootCargoPath, "utf8");
    }
  }
  if (typeof rootCargoToml === "string") {
    const wsDeps = parseWorkspaceDepsFromRootCargo(rootCargoToml);
    const memberManifests = options.memberManifests ?? null;
    const usage = new Map();
    for (const pkg of packages) {
      const crateName = String(pkg.name ?? "");
      if (!crateName || crateName === "workspace-hack") continue;
      const seenDeps = new Set();
      for (const dep of pkg.dependencies ?? []) {
        if (dep.path) continue;
        const depName = String(dep.name ?? "");
        if (!depName || seenDeps.has(depName)) continue;
        seenDeps.add(depName);
        const list = usage.get(depName) ?? [];
        list.push({ crateName, manifestPath: pkg.manifest_path });
        usage.set(depName, list);
      }
    }
    for (const [depName, consumers] of [...usage.entries()].sort((a, b) => a[0].localeCompare(b[0]))) {
      if (consumers.length < 2) continue;
      const consumerNames = consumers.map((c) => c.crateName).sort().join(", ");
      if (!hasWorkspaceDepKey(wsDeps, depName)) {
        violations.push({
          rule: "shared-third-party-dep-not-workspace",
          dependency: depName,
          consumers: consumers.map((c) => c.crateName).sort(),
          message: `shared third-party dependency "${depName}" is used by >=2 crates (${consumerNames}) but missing from root Cargo.toml [workspace.dependencies]; hoist it to Cargo.toml and switch members to \`${depName} = { workspace = true }\``,
        });
      }
      for (const consumer of consumers) {
        let manifestText = memberManifests?.[consumer.crateName] ?? null;
        if (manifestText === null && consumer.manifestPath && fs.existsSync(consumer.manifestPath)) {
          manifestText = fs.readFileSync(consumer.manifestPath, "utf8");
        }
        if (typeof manifestText !== "string") continue;
        const usesWs = memberDepUsesWorkspace(manifestText, depName);
        if (usesWs === false) {
          violations.push({
            rule: "shared-third-party-dep-not-workspace",
            crate: consumer.crateName,
            dependency: depName,
            message: `crate "${consumer.crateName}" pins shared third-party dependency "${depName}" directly instead of \`${depName} = { workspace = true }\` (shared by: ${consumerNames})`,
          });
        }
      }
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
  return evaluateWorkspaceDepPolicy(resolvedMetadata, policy, { rootDir });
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
