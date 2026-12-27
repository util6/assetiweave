#!/usr/bin/env node

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const ROOT = path.resolve(import.meta.dirname, "..");
const SCRIPT = path.join(ROOT, "scripts", "export-plugins-repo.mjs");

// Auto-included roots: the only files a clean plugins snapshot is allowed to contain.
const ALLOWED_PREFIXES = [
  "builtin-assets/adapters/",
  "builtin-assets/history/",
  "builtin-assets/index.json",
  "builtin-assets/catalog.json",
  "builtin-assets/skills/",
  "scripts/conversation-adapter-",
  "scripts/verify-adapter-live",
  "README.md",
];

// Paths that must never leak into the public plugin repo.
const FORBIDDEN_FRAGMENTS = [
  ".git/",
  "/.env",
  ".env.",
  ".specstory",
  "agent-docs/",
  "backend/",
  "frontend/",
  "builtin-assets/agent-market/",
  "src-tauri/",
  "target/",
];

function runDryRun() {
  const stdout = execFileSync(process.execPath, [SCRIPT, "--dry-run"], {
    cwd: ROOT,
    encoding: "utf8",
  });
  return JSON.parse(stdout);
}

const manifest = runDryRun();

assert.equal(manifest.schema, 1, "manifest schema must be 1");
assert.ok(Array.isArray(manifest.files) && manifest.files.length > 0, "manifest must list files");
assert.ok(typeof manifest.target === "string" && manifest.target.length > 0, "manifest must name a target");

for (const file of manifest.files) {
  assert.equal(path.isAbsolute(file), false, `manifest path must be repo-relative: ${file}`);
  assert.ok(
    !file.startsWith("./") && !file.includes("\\"),
    `manifest path must be normalised POSIX: ${file}`,
  );
  const allowed = ALLOWED_PREFIXES.some(
    (prefix) => file === prefix || file.startsWith(prefix),
  );
  assert.ok(allowed, `unexpected file in plugin export: ${file}`);
  for (const forbidden of FORBIDDEN_FRAGMENTS) {
    assert.ok(!file.includes(forbidden), `forbidden path leaked into manifest: ${file}`);
  }
}

const files = new Set(manifest.files);
assert.ok(files.has("builtin-assets/index.json"), "manifest must include generated index.json");
assert.ok(
  manifest.files.some((file) => file.startsWith("builtin-assets/history/") && file.endsWith(".json")),
  "manifest must include generated history metadata",
);
assert.ok(
  manifest.files.some((file) => file.startsWith("builtin-assets/adapters/")),
  "manifest must include public adapter sources",
);
assert.ok(
  files.has("scripts/conversation-adapter-packages.mjs"),
  "manifest must include the packaging script needed to rebuild",
);
assert.ok(
  files.has("builtin-assets/adapters/cleaning/shell-projector.mjs") &&
    files.has("builtin-assets/adapters/cleaning/pipeline.mjs"),
  "manifest must include shared cleaning core sources",
);

// Dry-run must not materialise the target directory.
const targetAbs = path.isAbsolute(manifest.target)
  ? manifest.target
  : path.join(ROOT, manifest.target);
assert.ok(!fs.existsSync(targetAbs), `--dry-run must not create target: ${manifest.target}`);

// --- private-content guards -------------------------------------------------
// The excluded list is documented and must cover the private roots.
assert.ok(Array.isArray(manifest.excluded), "manifest must document excluded private roots");
for (const required of [".env", ".specstory", "agent-docs", "backend", "frontend"]) {
  assert.ok(
    manifest.excluded.some((entry) => entry.includes(required)),
    `excluded list must mention ${required}`,
  );
}

console.log("export-plugins-repo dry-run manifest checks passed");
