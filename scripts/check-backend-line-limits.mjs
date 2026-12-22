#!/usr/bin/env node

import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { MAX_LINES, scanLineLimits, SOFT_LINE_LIMIT } from "./line-limits.mjs";
import { isExplicitlyTestOnlyRustFile, walkRustFiles } from "./rust-test-files.mjs";

const BACKEND_SCAN_ROOTS = [
  "backend/asset_core/src",
  "backend/conversations/src",
  "backend/agent_engine/src",
  "backend/agent_providers/src",
  "backend/agent_contracts/src",
  "backend/plugin_manager/src",
  "desktop/src",
  "backend/cli/src",
];

const LEGACY_BACKEND_ROOT = "src-tauri/src/backend";

export function checkBackendLineLimits(root = process.cwd()) {
  const candidateDirs = BACKEND_SCAN_ROOTS.map((dir) =>
    path.resolve(root, dir),
  ).filter((dir) => fs.existsSync(dir));

  const legacyDir = path.resolve(root, LEGACY_BACKEND_ROOT);
  if (candidateDirs.length === 0 && fs.existsSync(legacyDir)) {
    candidateDirs.push(legacyDir);
  }

  if (candidateDirs.length === 0) {
    throw new Error(`backend directory not found under: ${root}`);
  }

  const { scannedCount, overLimit, overSoftLimit } = scanLineLimits({
    root,
    scanRoots: candidateDirs,
    collectFiles: walkRustFiles,
    isExcluded: isExplicitlyTestOnlyRustFile,
  });

  return { productionCount: scannedCount, overLimit, overSoftLimit };
}

const isDirectExecution =
  process.argv[1] &&
  fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  const root = process.argv[2] ?? process.cwd();
  try {
    const { productionCount, overLimit, overSoftLimit } =
      checkBackendLineLimits(root);

    if (overSoftLimit.length > 0) {
      console.log(
        `backend line limits notice: ${overSoftLimit.length} production file(s) between ` +
          `${SOFT_LINE_LIMIT} and ${MAX_LINES} lines, consider splitting:`,
      );
      for (const item of overSoftLimit) {
        console.log(`  ${item.lineCount} lines: ${item.file}`);
      }
    }

    if (overLimit.length > 0) {
      console.error(
        `backend line limits failed: ${overLimit.length} production file(s) exceed ` +
          `${MAX_LINES} lines:`,
      );
      for (const item of overLimit) {
        console.error(`  ${item.lineCount} lines: ${item.file}`);
      }
      process.exit(1);
    }
    console.log(
      `backend line limits passed: ${productionCount} production files, 0 exceed ` +
        `${MAX_LINES} lines`,
    );
  } catch (err) {
    console.error(err.message);
    process.exit(2);
  }
}
