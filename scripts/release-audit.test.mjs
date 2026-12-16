#!/usr/bin/env node

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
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

function buildSyntheticPe({ format = "PE32+", subsystem = 2, optionalHeaderSize } = {}) {
  const peOffset = 0x80;
  const optionalSize = optionalHeaderSize ?? (format === "PE32+" ? 240 : 224);
  const buffer = Buffer.alloc(0x200);
  buffer.write("MZ", 0, "ascii");
  buffer.writeUInt32LE(peOffset, 0x3c);
  buffer.write("PE\0\0", peOffset, "ascii");
  const coffOffset = peOffset + 4;
  buffer.writeUInt16LE(format === "PE32+" ? 0x8664 : 0x014c, coffOffset);
  buffer.writeUInt16LE(1, coffOffset + 2);
  buffer.writeUInt16LE(optionalSize, coffOffset + 16);
  buffer.writeUInt16LE(0x0022, coffOffset + 18);
  const optionalOffset = coffOffset + 20;
  buffer.writeUInt16LE(format === "PE32+" ? 0x20b : 0x10b, optionalOffset);
  buffer.writeUInt16LE(subsystem, optionalOffset + 0x44);
  return buffer;
}

function withTempExe(buffer, fn) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "assetiweave-release-audit-pe-"));
  try {
    const exePath = path.join(dir, "assetiweave.exe");
    fs.writeFileSync(exePath, buffer);
    fn(exePath);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

for (const format of ["PE32", "PE32+"]) {
  withTempExe(buildSyntheticPe({ format, subsystem: 2 }), (exePath) => {
    const audited = spawnSync(
      process.execPath,
      [SCRIPT, "--static-only", "--windows-exe", exePath],
      { cwd: ROOT, encoding: "utf8" },
    );
    assert.equal(
      audited.status,
      0,
      `${format} GUI exe must pass release audit\nstdout:\n${audited.stdout}\nstderr:\n${audited.stderr}`,
    );
    assert.match(audited.stdout, /release static audit passed/);
    assert.match(audited.stdout, /Windows PE GUI subsystem check passed/);
    assert.match(audited.stdout, new RegExp(format.replace("+", "\\+")));
  });
}

withTempExe(buildSyntheticPe({ format: "PE32+", subsystem: 3 }), (exePath) => {
  const audited = spawnSync(
    process.execPath,
    [SCRIPT, "--static-only", "--windows-exe", exePath],
    { cwd: ROOT, encoding: "utf8" },
  );
  assert.notEqual(audited.status, 0, "Console subsystem (3) exe must fail release audit");
  assert.match(audited.stderr, /subsystem/i);
  assert.match(audited.stderr, /expected Windows GUI subsystem \(2\)/);
  assert.match(audited.stderr, /got 3/);
  assert.match(audited.stderr, /Console/i);
});

withTempExe(Buffer.from("not a pe image"), (exePath) => {
  const audited = spawnSync(
    process.execPath,
    [SCRIPT, "--static-only", "--windows-exe", exePath],
    { cwd: ROOT, encoding: "utf8" },
  );
  assert.notEqual(audited.status, 0, "Malformed exe must fail release audit");
  assert.match(audited.stderr, /invalid PE image/i);
});

{
  const missingPath = path.join(os.tmpdir(), "assetiweave-definitely-missing-release.exe");
  const audited = spawnSync(
    process.execPath,
    [SCRIPT, "--static-only", "--windows-exe", missingPath],
    { cwd: ROOT, encoding: "utf8" },
  );
  assert.notEqual(audited.status, 0, "Missing exe must fail release audit");
  assert.match(audited.stderr, /unable to read Windows executable/i);
}

{
  const missingValue = spawnSync(process.execPath, [SCRIPT, "--static-only", "--windows-exe"], {
    cwd: ROOT,
    encoding: "utf8",
  });
  assert.notEqual(missingValue.status, 0, "--windows-exe without a path must fail");
  assert.match(missingValue.stderr, /--windows-exe requires/i);
}

console.log("release-audit static checks passed");
