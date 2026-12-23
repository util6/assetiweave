#!/usr/bin/env node

import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { maskRustNonCode } from "./rust-test-files.mjs";

const projectRoot = path.resolve(process.argv[2] ?? ".");
const moduleFile = path.join(projectRoot, "backend", "asset_core", "src", "lib.rs");
const requiredProductionModules = new Set([
  "contracts",
  "db",
  "events",
  "extensions",
  "host",
  "maintenance",
  "runtime",
  "tasks",
]);

function fail(message) {
  console.error(`BACKEND ROOT LAYOUT VIOLATION: ${message}`);
  process.exitCode = 1;
}

if (!fs.existsSync(moduleFile) || !fs.statSync(moduleFile).isFile()) {
  console.error(`BACKEND ROOT LAYOUT CONFIGURATION ERROR: missing ${moduleFile}`);
  process.exit(2);
}

const source = fs.readFileSync(moduleFile, "utf8");
const code = maskRustNonCode(source);
const declarationPattern = /(^|\n)[\t ]*(?<attributes>(?:#\s*\[[^\]\n]*\][\t ]*\n[\t ]*)*)(?<visibility>pub(?:\s*\([^)]*\))?\s+)?mod\s+(?<name>[A-Za-z_]\w*)\b[^;{}]*(?<terminator>[;{])/g;
const declarations = [...code.matchAll(declarationPattern)].map((match) => ({
  name: match.groups.name,
  attributes: match.groups.attributes,
  visibility: match.groups.visibility,
  terminator: match.groups.terminator,
}));
const declarationCounts = new Map();
for (const declaration of declarations) {
  declarationCounts.set(
    declaration.name,
    (declarationCounts.get(declaration.name) ?? 0) + 1,
  );
}

for (const moduleName of requiredProductionModules) {
  if (declarationCounts.get(moduleName) !== 1) {
    fail(`asset_core/src/lib.rs must declare kernel module ${moduleName} exactly once`);
    continue;
  }
  const declaration = declarations.find((item) => item.name === moduleName);
  if (/\btest\b/.test(declaration.attributes)) {
    fail(`kernel module ${moduleName} must not be gated by #[cfg(test)]`);
  }
}

for (const [moduleName, count] of declarationCounts) {
  if (!requiredProductionModules.has(moduleName)) {
    fail(`unexpected asset_core root module declaration ${moduleName} (${count} occurrence(s))`);
  }
}

if (/pub\s+use\s+self\s+as\s+backend\s*;/.test(code)) {
  fail("asset_core/src/lib.rs must not declare `pub use self as backend;`");
}
if (/pub\s+use\s+asset_core\s+as\s+backend\s*;/.test(code)) {
  fail("asset_core/src/lib.rs must not alias `asset_core` as `backend`");
}

const backendRoot = path.dirname(moduleFile);
let directoryNames;
try {
  directoryNames = fs
    .readdirSync(backendRoot, { withFileTypes: true })
    .filter((entry) => entry.isDirectory())
    .map((entry) => entry.name)
    .sort();
} catch (error) {
  console.error(`BACKEND ROOT LAYOUT CONFIGURATION ERROR: cannot inspect ${backendRoot}: ${error}`);
  process.exit(2);
}
const expectedDirectories = [...requiredProductionModules].sort();
if (JSON.stringify(directoryNames) !== JSON.stringify(expectedDirectories)) {
  fail(
    `asset_core/src top-level directories must be exactly [${expectedDirectories.join(", ")}], found [${directoryNames.join(", ")}]`,
  );
}

if (process.exitCode !== 1) {
  console.log(`asset_core kernel layout passed: ${[...requiredProductionModules].sort().join(", ")}`);
}
