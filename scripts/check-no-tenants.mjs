#!/usr/bin/env node

import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import {
  discoverBackendRustSrcDirs,
  isExplicitlyTestOnlyRustFile,
  stripTestOnlyItems,
} from "./rust-test-files.mjs";

/**
 * #433 / #439：单机本地 Cockpit 零租户静态守卫。
 *
 * 确保多租户剥离后业务代码与前端/CLI 交互面不再重新引入租户概念或旧接口：
 *   - 全局禁用符号（Rust / TS / Builtin Assets）：
 *     `QueryScope`, `useQueryScope`, `TenantSwitcher`,
 *     `create_tenant`, `switch_tenant`, `list_tenants`, `get_active_tenant`,
 *     `aiwc tenant`, `tenant_state`, `tenant_memberships`
 *   - 交互面严格禁用（`frontend/src` 与 `backend/cli/src`）：
 *     `tenant_id`, `tenantId`（仅允许极少数过渡期兼容类型与注释白名单）
 */

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(SCRIPT_DIR, "..");

const EXTRA_GLOBAL_SCAN_DIRS = ["frontend/src", "builtin-assets"];

const SURFACE_SCAN_DIRS = ["frontend/src", "backend/cli/src"];
const CONTRACT_SCAN_FILE = "backend/cli/schema/contract.json";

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

/** 迁移历史与冻结旧 schema 的迁移测试夹具，允许引用历史表名。 */
const GLOBAL_ALLOWLIST = [
  /(^|\/)backend\/asset_core\/migrations\//,
  /(^|\/)backend\/asset_core\/src\/db\/database_tests\.rs$/,
];

/** 前端仅保留过渡期反序列化兼容字段/注释；禁止业务层或 CLI 新增 tenantId/tenant_id。 */
const SURFACE_ALLOWLIST = [
  /(^|\/)frontend\/src\/types\/stateInvalidation\.ts$/,
  /(^|\/)frontend\/src\/types\/agentSession\.ts$/,
  /(^|\/)frontend\/src\/types\/taskCenter\.test\.ts$/,
  /(^|\/)frontend\/src\/app\/state\/StateInvalidationBridge\.tsx$/,
];

const GLOBAL_PATTERNS = [
  /\bQueryScope\b/g,
  /\buseQueryScope\b/g,
  /\buseTenantController\b/g,
  /\bTenantSwitcher\b/g,
  /\bcreate_tenant\b/g,
  /\bswitch_tenant\b/g,
  /\blist_tenants\b/g,
  /\bget_active_tenant\b/g,
  /\baiwc\s+tenant\b/g,
  /\btenant_state\b/g,
  /\btenant_memberships\b/g,
];

const SURFACE_PATTERNS = [
  /\btenant_id\b/g,
  /\btenantId\b/g,
  /\ball_tenants\b/g,
  /\ballTenants\b/g,
];

const BACKEND_TASK_TENANT_PATTERNS = [
  /\bget_for_tenant\b/g,
  /\blist_for_tenant\b/g,
  /\bcancel_for_tenant\b/g,
  /\bwith_tenant_id\b/g,
];

/** Legacy TaskRuntime/TaskSpec definitions kept only until desktop/src finishes unwinding. */
const BACKEND_TASK_TENANT_ALLOWLIST = [
  /(^|\/)backend\/asset_core\/src\/tasks\/task_runtime_query\.rs$/,
  /(^|\/)backend\/asset_core\/src\/tasks\/task_models\.rs$/,
];

function isAllowlisted(relativePath, allowlist) {
  return allowlist.some((pattern) => pattern.test(relativePath));
}

function walk(dir, files) {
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
      walk(fullPath, files);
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

function collectFiles(rootDir, relativeDirs) {
  const files = [];
  for (const relativeDir of relativeDirs) {
    const dir = path.join(rootDir, relativeDir);
    if (fs.existsSync(dir)) walk(dir, files);
  }
  return files;
}

function scanFiles(rootDir, files, patterns, allowlist, { stripTests = false } = {}) {
  const hits = [];
  for (const file of files) {
    const relativePath = path.relative(rootDir, file).split(path.sep).join("/");
    if (isAllowlisted(relativePath, allowlist)) continue;
    if (stripTests && (relativePath.includes("/tests/") || isExplicitlyTestOnlyRustFile(file))) {
      continue;
    }
    const raw = fs.readFileSync(file, "utf8");
    const source = stripTests ? stripTestOnlyItems(raw) : raw;
    for (const pattern of patterns) {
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
  return hits;
}

export function scanForTenants(root = REPO_ROOT) {
  const rootDir = path.resolve(root);
  const backendSrcDirs = discoverBackendRustSrcDirs(rootDir);
  const globalScanDirs = [...new Set([...backendSrcDirs, ...EXTRA_GLOBAL_SCAN_DIRS])];
  const backendFiles = collectFiles(
    rootDir,
    backendSrcDirs.filter((dir) => dir.startsWith("backend/")),
  ).filter((file) => file.endsWith(".rs"));
  const globalFiles = collectFiles(rootDir, globalScanDirs);
  const surfaceFiles = collectFiles(rootDir, SURFACE_SCAN_DIRS);
  const contractPath = path.join(rootDir, CONTRACT_SCAN_FILE);
  const contractFiles = fs.existsSync(contractPath) ? [contractPath] : [];

  const hits = [
    ...scanFiles(rootDir, globalFiles, GLOBAL_PATTERNS, GLOBAL_ALLOWLIST),
    ...scanFiles(rootDir, surfaceFiles, SURFACE_PATTERNS, SURFACE_ALLOWLIST),
    ...scanFiles(rootDir, contractFiles, [...GLOBAL_PATTERNS, ...SURFACE_PATTERNS], []),
    ...scanFiles(
      rootDir,
      backendFiles,
      BACKEND_TASK_TENANT_PATTERNS,
      BACKEND_TASK_TENANT_ALLOWLIST,
      { stripTests: true },
    ),
  ];

  return { scannedFiles: globalFiles.length + contractFiles.length, hits };
}

function main() {
  const { scannedFiles, hits } = scanForTenants(REPO_ROOT);
  if (hits.length > 0) {
    console.error(`#433 零租户守卫失败：检测到 ${hits.length} 处已淘汰的租户符号或参数引用`);
    console.error(
      "Use TaskRuntime::get/list/cancel and TaskSpec::new without tenant_id (ADR-0027).",
    );
    for (const hit of hits) {
      console.error(`  ${hit.file}:${hit.line}:${hit.column}  ${hit.token}`);
    }
    process.exit(1);
  }
  console.log(`#433 零租户守卫通过：扫描 ${scannedFiles} 个文件，零租户概念与命令残留`);
}

const isDirectExecution =
  process.argv[1] &&
  fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  main();
}
