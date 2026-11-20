#!/usr/bin/env node

import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { MAX_LINES, scanLineLimits, SOFT_LINE_LIMIT } from "./line-limits.mjs";

const FRONTEND_SCAN_ROOT = "frontend/src";
const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const BASELINE_FILE = "frontend-line-limits.baseline.json";

const STATIC_DATA_FILES = new Set(["frontend/src/manuals/registry.ts"]);

export function walkFrontendSourceFiles(directory) {
  if (!fs.existsSync(directory)) return [];
  const files = [];
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    const entryPath = path.join(directory, entry.name);
    if (entry.isDirectory()) files.push(...walkFrontendSourceFiles(entryPath));
    else if (entry.isFile() && /\.(ts|tsx|css)$/.test(entry.name))
      files.push(entryPath);
  }
  return files;
}

export function isExcludedFrontendFile(file) {
  const fileName = path.basename(file);
  if (fileName.endsWith(".d.ts")) return true;
  if (fileName.endsWith(".test.ts") || fileName.endsWith(".test.tsx"))
    return true;
  if (fileName.endsWith(".css")) return true;
  const normalized = file.replace(/\\/g, "/");
  return [...STATIC_DATA_FILES].some(
    (relative) =>
      normalized === relative || normalized.endsWith(`/${relative}`),
  );
}

function loadBaseline(baselinePath) {
  let raw;
  try {
    raw = fs.readFileSync(baselinePath, "utf8");
  } catch {
    throw new Error(`frontend line limits baseline not found: ${baselinePath}`);
  }

  let parsed;
  try {
    parsed = JSON.parse(raw);
  } catch (err) {
    throw new Error(
      `frontend line limits baseline is not valid JSON: ${baselinePath} (${err.message})`,
    );
  }

  const files = parsed?.files;
  if (!files || typeof files !== "object" || Array.isArray(files)) {
    throw new Error(
      `frontend line limits baseline must declare a "files" object: ${baselinePath}`,
    );
  }
  return files;
}

export function checkFrontendLineLimits(
  root = process.cwd(),
  baselinePath = path.join(SCRIPT_DIR, BASELINE_FILE),
) {
  const scanRoot = path.resolve(root, FRONTEND_SCAN_ROOT);
  if (!fs.existsSync(scanRoot)) {
    throw new Error(`frontend directory not found under: ${root}`);
  }

  const baseline = loadBaseline(baselinePath);
  const { scannedCount, overLimit, overSoftLimit } = scanLineLimits({
    root,
    scanRoots: [scanRoot],
    collectFiles: walkFrontendSourceFiles,
    isExcluded: isExcludedFrontendFile,
    baseline,
  });

  return { productionCount: scannedCount, overLimit, overSoftLimit };
}

const isDirectExecution =
  process.argv[1] &&
  fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  const root = process.argv[2] ?? process.cwd();
  const baselinePath = process.argv[3]
    ? path.resolve(process.argv[3])
    : path.join(SCRIPT_DIR, BASELINE_FILE);
  try {
    const { productionCount, overLimit, overSoftLimit } =
      checkFrontendLineLimits(root, baselinePath);

    if (overSoftLimit.length > 0) {
      console.log(
        `frontend line limits notice: ${overSoftLimit.length} production file(s) above ` +
          `${SOFT_LINE_LIMIT} lines, consider splitting:`,
      );
      for (const item of overSoftLimit) {
        console.log(`  ${item.lineCount} lines: ${item.file}`);
      }
    }

    if (overLimit.length > 0) {
      console.error(
        `frontend line limits failed: ${overLimit.length} production file(s) exceed ` +
          `the allowed line limit (${MAX_LINES} or registered ratchet):`,
      );
      for (const item of overLimit) {
        const ratchet =
          item.baseline === undefined
            ? ""
            : ` (baseline ${item.baseline}, actual ${item.lineCount})`;
        console.error(`  ${item.lineCount} lines: ${item.file}${ratchet}`);
      }
      process.exit(1);
    }
    console.log(
      `frontend line limits passed: ${productionCount} production files, 0 exceed ` +
        `${MAX_LINES} lines`,
    );
  } catch (err) {
    console.error(err.message);
    process.exit(2);
  }
}
