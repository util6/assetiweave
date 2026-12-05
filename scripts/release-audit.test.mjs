#!/usr/bin/env node

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const ROOT = path.resolve(import.meta.dirname, "..");
const SCRIPT = path.join(ROOT, "scripts", "release-audit.js");

const result = spawnSync(process.execPath, [SCRIPT, "--static-only"], {
  cwd: ROOT,
  encoding: "utf8",
});

assert.equal(
  result.status,
  0,
  `release-audit --static-only must exit 0\nstdout:\n${result.stdout}\nstderr:\n${result.stderr}`,
);
assert.match(result.stdout, /release static audit passed/);

// The audit must no longer police the archived Go CLI source tree.
const source = fs.readFileSync(SCRIPT, "utf8");
for (const archivedPath of [
  "cli/cmd/",
  "cli/internal/selfupdate",
  "cli/internal/schema",
  "cli/internal/output",
  "cli/internal/update",
  "cli/tests/cli_e2e",
]) {
  assert.ok(
    !source.includes(archivedPath),
    `release-audit must not read archived Go CLI path: ${archivedPath}`,
  );
}

console.log("release-audit static checks passed");
