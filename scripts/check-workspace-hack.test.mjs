#!/usr/bin/env node

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import process from "node:process";
import test from "node:test";
import { fileURLToPath } from "node:url";
import {
  formatWorkspaceHackReport,
  resolveCargoBin,
  runWorkspaceHackChecks,
} from "./check-workspace-hack.mjs";

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const SCRIPT_PATH = path.join(SCRIPT_DIR, "check-workspace-hack.mjs");
const REPO_ROOT = path.resolve(SCRIPT_DIR, "..");

function writeFile(root, relativePath, content) {
  const fullPath = path.join(root, relativePath);
  fs.mkdirSync(path.dirname(fullPath), { recursive: true });
  fs.writeFileSync(fullPath, content, "utf8");
}

function createPreflightFixture() {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "aiw-workspace-hack-preflight-"));
  writeFile(root, ".config/hakari.toml", 'hakari-package = "workspace-hack"\n');
  writeFile(
    root,
    "workspace-hack/Cargo.toml",
    '[package]\nname = "workspace-hack"\nversion = "0.1.0"\nedition = "2021"\n',
  );
  return root;
}

function createHakariWorkspaceFixture() {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "aiw-workspace-hack-fixture-"));
  writeFile(
    root,
    ".config/hakari.toml",
    [
      'hakari-package = "workspace-hack"',
      'dep-format-version = "4"',
      'resolver = "2"',
      "platforms = []",
      "",
    ].join("\n"),
  );
  writeFile(
    root,
    "Cargo.toml",
    ['[workspace]', 'members = ["member", "workspace-hack"]', 'resolver = "2"', ""].join(
      "\n",
    ),
  );
  writeFile(
    root,
    "member/Cargo.toml",
    [
      "[package]",
      'name = "member"',
      'version = "0.1.0"',
      'edition = "2021"',
      "",
      "[dependencies]",
      'workspace-hack = { version = "0.1", path = "../workspace-hack" }',
      "",
    ].join("\n"),
  );
  writeFile(root, "member/src/lib.rs", "pub fn ok() {}\n");
  writeFile(
    root,
    "workspace-hack/Cargo.toml",
    [
      "[package]",
      'name = "workspace-hack"',
      'version = "0.1.0"',
      'edition = "2021"',
      "publish = false",
      "",
      "### BEGIN HAKARI SECTION",
      "### END HAKARI SECTION",
      "",
    ].join("\n"),
  );
  writeFile(root, "workspace-hack/src/lib.rs", "pub fn ok() {}\n");
  return root;
}

function fakeSpawn(responses = {}) {
  const calls = [];
  function spawn(command, args, options) {
    calls.push({ command, args, options });
    const subcommand = args[1];
    const response = responses[subcommand] ?? { status: 0, stdout: "", stderr: "" };
    return typeof response === "function" ? response({ command, args, options }) : response;
  }
  spawn.calls = calls;
  return spawn;
}

function detectCargoHakari() {
  const result = spawnSync(resolveCargoBin(process.env), ["hakari", "--version"], {
    encoding: "utf8",
    env: { ...process.env, CARGO_TERM_COLOR: "never" },
    timeout: 15000,
  });
  return result.status === 0;
}

const cargoHakariAvailable = detectCargoHakari();
const skipWithoutCargoHakari = cargoHakariAvailable
  ? false
  : "cargo-hakari is not installed in this environment";

test("resolveCargoBin prefers the explicit override, then CARGO, then PATH cargo", () => {
  assert.equal(
    resolveCargoBin({ ASSETIWEAVE_CARGO_BIN: "/custom/cargo", CARGO: "/ignored/cargo" }),
    "/custom/cargo",
  );
  assert.equal(resolveCargoBin({ CARGO: "/usr/local/bin/cargo" }), "/usr/local/bin/cargo");
  assert.equal(resolveCargoBin({}), "cargo");
  assert.equal(resolveCargoBin({ ASSETIWEAVE_CARGO_BIN: "  " }), "cargo");
});

test("runs generate --diff, manage-deps --dry-run and verify in order with clear passing summary", (t) => {
  const root = createPreflightFixture();
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const spawn = fakeSpawn();

  const report = runWorkspaceHackChecks({ root, cargoBin: "cargo", spawn });

  assert.equal(report.ok, true, formatWorkspaceHackReport(report));
  assert.equal(spawn.calls.length, 3);
  assert.deepEqual(
    spawn.calls.map((call) => call.args),
    [
      ["hakari", "generate", "--diff", "--color", "never"],
      ["hakari", "manage-deps", "--dry-run", "--color", "never"],
      ["hakari", "verify", "--color", "never"],
    ],
  );
  for (const call of spawn.calls) {
    assert.equal(call.command, "cargo");
    assert.equal(call.options.cwd, root);
    assert.equal(call.options.encoding, "utf8");
  }
  assert.deepEqual(
    report.checks.filter((check) => !check.ok),
    [],
  );
  const summary = formatWorkspaceHackReport(report);
  assert.match(summary, /workspace-hack check passed/i);
});

test("generate --diff drift fails the check with actionable remediation and diff output", (t) => {
  const root = createPreflightFixture();
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const diff = "--- original\n+++ modified\n@@ -1 +0,0 @@\n-# hand-written drift\n";
  const spawn = fakeSpawn({
    generate: { status: 1, stdout: diff, stderr: "" },
  });

  const report = runWorkspaceHackChecks({ root, cargoBin: "cargo", spawn });
  assert.equal(report.ok, false);
  const failed = report.checks.find((check) => check.id === "generate-diff");
  assert.equal(failed.ok, false);
  assert.match(failed.message, /workspace-hack\/Cargo\.toml is out of date/);
  assert.match(failed.message, /cargo hakari generate/);
  assert.match(failed.output, /# hand-written drift/);

  const formatted = formatWorkspaceHackReport(report);
  assert.match(formatted, /workspace-hack check failed/i);
  assert.match(formatted, /\[FAIL\] generate-diff/);
  assert.match(formatted, /cargo hakari generate/);
  assert.match(formatted, /# hand-written drift/);
});

test("manage-deps --dry-run wiring drift fails the check with actionable remediation", (t) => {
  const root = createPreflightFixture();
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const spawn = fakeSpawn({
    "manage-deps": {
      status: 1,
      stdout: "",
      stderr:
        "info: operations to perform:\n* add or update dependency workspace-hack v0.1.0 to packages:\n   - new_member (at path backend/new_member)\n",
    },
  });

  const report = runWorkspaceHackChecks({ root, cargoBin: "cargo", spawn });
  assert.equal(report.ok, false);
  const failed = report.checks.find((check) => check.id === "manage-deps");
  assert.equal(failed.ok, false);
  assert.match(failed.message, /dependencies are out of sync with workspace members/);
  assert.match(failed.message, /cargo hakari manage-deps --yes/);
  assert.match(failed.output, /new_member/);
  assert.match(formatWorkspaceHackReport(report), /\[FAIL\] manage-deps/);
});

test("verify failure fails the check and surfaces cargo-hakari diagnostics", (t) => {
  const root = createPreflightFixture();
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const spawn = fakeSpawn({
    verify: {
      status: 1,
      stdout: "",
      stderr: "info: workspace-hack does not unify features for `tokio`\n",
    },
  });

  const report = runWorkspaceHackChecks({ root, cargoBin: "cargo", spawn });
  assert.equal(report.ok, false);
  const failed = report.checks.find((check) => check.id === "verify");
  assert.equal(failed.ok, false);
  assert.match(failed.message, /cargo hakari verify failed/);
  assert.match(failed.message, /cargo hakari generate/);
  assert.match(failed.output, /does not unify features for `tokio`/);
  assert.match(formatWorkspaceHackReport(report), /\[FAIL\] verify/);
});

test("missing hakari config or workspace-hack crate fails preflight without invoking cargo", (t) => {
  for (const missing of [".config/hakari.toml", "workspace-hack/Cargo.toml"]) {
    const root = createPreflightFixture();
    t.after(() => fs.rmSync(root, { recursive: true, force: true }));
    fs.rmSync(path.join(root, missing));
    const spawn = fakeSpawn();

    const report = runWorkspaceHackChecks({ root, cargoBin: "cargo", spawn });

    assert.equal(report.ok, false);
    assert.equal(spawn.calls.length, 0);
    const failed = report.checks.filter((check) => !check.ok);
    assert.equal(failed.length, 1);
    assert.equal(failed[0].file, missing);
    assert.match(failed[0].message, new RegExp(missing.replace(".", "\\.")));
    assert.match(failed[0].message, /cargo hakari/);
    assert.match(formatWorkspaceHackReport(report), /workspace-hack check failed/i);
  }
});

test("missing cargo executable is reported as an actionable failure", (t) => {
  const root = createPreflightFixture();
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const enoent = Object.assign(new Error("spawn cargo ENOENT"), { code: "ENOENT" });
  const spawn = fakeSpawn({
    generate: { status: null, stdout: "", stderr: "", error: enoent },
    "manage-deps": { status: null, stdout: "", stderr: "", error: enoent },
    verify: { status: null, stdout: "", stderr: "", error: enoent },
  });

  const report = runWorkspaceHackChecks({ root, cargoBin: "cargo", spawn });
  assert.equal(report.ok, false);
  for (const id of ["generate-diff", "manage-deps", "verify"]) {
    const failed = report.checks.find((check) => check.id === id);
    assert.equal(failed.ok, false);
    assert.match(failed.message, /not found on PATH/);
    assert.match(failed.message, /cargo install cargo-hakari --locked/);
  }
  assert.match(formatWorkspaceHackReport(report), /cargo-hakari/);
});

test("real repository workspace-hack state passes all authoritative checks", {
  skip: skipWithoutCargoHakari,
}, () => {
  const report = runWorkspaceHackChecks({ root: REPO_ROOT });
  assert.equal(report.ok, true, formatWorkspaceHackReport(report));
  assert.match(formatWorkspaceHackReport(report), /workspace-hack check passed/i);
});

test(
  "real cargo-hakari drift in a temporary workspace copy is rejected with nonzero exit and is not hidden",
  { skip: skipWithoutCargoHakari },
  (t) => {
    const root = createHakariWorkspaceFixture();
    t.after(() => fs.rmSync(root, { recursive: true, force: true }));

    const workspaceHackManifestPath = path.join(root, "workspace-hack/Cargo.toml");
    const drifted = fs
      .readFileSync(workspaceHackManifestPath, "utf8")
      .replace("### END HAKARI SECTION", "# hand-written drift\n### END HAKARI SECTION");
    fs.writeFileSync(workspaceHackManifestPath, drifted, "utf8");

    const memberManifestPath = path.join(root, "member/Cargo.toml");
    const missingDep = fs
      .readFileSync(memberManifestPath, "utf8")
      .replace('workspace-hack = { version = "0.1", path = "../workspace-hack" }\n', "");
    fs.writeFileSync(memberManifestPath, missingDep, "utf8");

    const result = spawnSync(process.execPath, [SCRIPT_PATH, "--root", root], {
      encoding: "utf8",
      env: { ...process.env, CARGO_TERM_COLOR: "never" },
      timeout: 120000,
    });
    const combinedOutput = `${result.stdout}\n${result.stderr}`;

    assert.equal(result.status, 1, combinedOutput);
    assert.match(combinedOutput, /workspace-hack check failed/i);
    assert.match(combinedOutput, /\[FAIL\] generate-diff/);
    assert.match(combinedOutput, /cargo hakari generate/);
    assert.match(combinedOutput, /# hand-written drift/);
    assert.match(combinedOutput, /\[FAIL\] manage-deps/);
    assert.match(combinedOutput, /cargo hakari manage-deps --yes/);
    assert.doesNotMatch(combinedOutput, /\[FAIL\] verify/);
  },
);

test("failure proof: hakari preflight rejects workspace with desktop/Cargo.toml missing assetiweave exclusion (#566)", (t) => {
  const root = createHakariWorkspaceFixture();
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));

  writeFile(root, "desktop/Cargo.toml", '[package]\nname = "assetiweave"\nversion = "0.1.0"\n');

  const failing = runWorkspaceHackChecks({ root, spawn: fakeSpawn() });
  assert.equal(failing.ok, false);
  const excludeCheck = failing.checks.find((check) => check.id === "hakari-excludes-desktop");
  assert.ok(excludeCheck, "expected hakari-excludes-desktop preflight check");
  assert.equal(excludeCheck.ok, false);
  assert.match(excludeCheck.message, /assetiweave/);
  assert.match(excludeCheck.message, /traversal-excludes/);

  writeFile(
    root,
    ".config/hakari.toml",
    [
      'hakari-package = "workspace-hack"',
      'dep-format-version = "4"',
      'resolver = "2"',
      "platforms = []",
      "",
      "[traversal-excludes]",
      'workspace-members = ["assetiweave"]',
      "",
    ].join("\n"),
  );
  const passing = runWorkspaceHackChecks({ root, spawn: fakeSpawn() });
  assert.equal(passing.ok, true, formatWorkspaceHackReport(passing));
  assert.equal(
    passing.checks.find((check) => check.id === "hakari-excludes-desktop")?.ok,
    true,
  );
});
