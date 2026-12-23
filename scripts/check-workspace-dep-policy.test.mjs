#!/usr/bin/env node

import assert from "node:assert/strict";
import path from "node:path";
import test from "node:test";
import {
  checkWorkspaceDepPolicy,
  evaluateWorkspaceDepPolicy,
  loadWorkspaceDepPolicy,
} from "./check-workspace-dep-policy.mjs";

test("real repository satisfies reserved crate names and direct-dependency policy", () => {
  const repoRoot = path.resolve(import.meta.dirname, "..");
  const policy = loadWorkspaceDepPolicy();
  for (const name of ["core", "std", "alloc", "proc_macro", "test"]) {
    assert.ok(policy.reservedCrateNames.includes(name), `missing reserved name: ${name}`);
  }
  const report = checkWorkspaceDepPolicy(repoRoot);
  assert.deepEqual(
    report.violations,
    [],
    `unexpected dependency policy violations:\n${report.violations.map((v) => v.message).join("\n")}`,
  );
  assert.ok(report.scannedPackages >= 6);
});

test("reserved crate names are rejected", () => {
  const report = evaluateWorkspaceDepPolicy(
    {
      packages: [
        { name: "core", dependencies: [] },
        { name: "skills", dependencies: [] },
      ],
    },
    { reservedCrateNames: ["core", "std"], forbiddenDirectDeps: {} },
  );
  assert.equal(report.violations.length, 1);
  assert.equal(report.violations[0].rule, "reserved-crate-name");
  assert.equal(report.violations[0].crate, "core");
});

test("forbidden direct dependency is rejected while non-listed dependencies pass", () => {
  const report = evaluateWorkspaceDepPolicy(
    {
      packages: [
        {
          name: "cli",
          dependencies: [
            { name: "asset_service", kind: null },
            { name: "sqlx", kind: "dev" },
          ],
        },
        {
          name: "asset_core",
          dependencies: [{ name: "workspace-hack", kind: null }],
        },
      ],
    },
    {
      reservedCrateNames: ["core"],
      forbiddenDirectDeps: {
        cli: ["brand_icons"],
        asset_core: ["zstd"],
      },
      productionOnlyForbiddenDeps: { cli: ["sqlx"] },
    },
  );
  assert.equal(report.violations.length, 0);

  const prodViolation = evaluateWorkspaceDepPolicy(
    {
      packages: [
        {
          name: "cli",
          dependencies: [{ name: "sqlx", kind: null }],
        },
      ],
    },
    {
      reservedCrateNames: ["core"],
      forbiddenDirectDeps: {},
      productionOnlyForbiddenDeps: { cli: ["sqlx"] },
    },
  );
  assert.equal(prodViolation.violations.length, 1);
  assert.equal(prodViolation.violations[0].dependency, "sqlx");
  assert.equal(prodViolation.violations[0].kind, "normal");
});
