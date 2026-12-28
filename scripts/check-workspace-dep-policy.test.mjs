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

test("slice crate and desktop policy catches reverse or cross-slice edges", () => {
  const policy = loadWorkspaceDepPolicy();
  assert.ok(policy.forbiddenDirectDeps.assetiweave.includes("base64"));
  for (const dep of ["tantivy", "tantivy-jieba", "conversation_search"]) {
    assert.ok(
      policy.forbiddenDirectDeps.conversations.includes(dep),
      `conversations must forbid direct dependency on ${dep}`,
    );
  }
  const report = evaluateWorkspaceDepPolicy(
    {
      packages: [
        { name: "memory", dependencies: [{ name: "asset_service", kind: "dev" }, { name: "agent_engine", kind: null }] },
        { name: "conversations", dependencies: [{ name: "agent_engine", kind: null }, { name: "tantivy", kind: null }, { name: "tantivy-jieba", kind: null }, { name: "conversation_search", kind: "dev" }] },
        { name: "web_bridge", dependencies: [{ name: "agent_engine", kind: null }] },
        { name: "agent_engine", dependencies: [{ name: "asset_core", kind: "dev" }] },
        { name: "assetiweave", dependencies: [{ name: "base64", kind: null }] },
      ],
    },
    policy,
  );
  assert.ok(report.violations.some((v) => v.rule === "forbidden-direct-dep" && v.crate === "memory" && v.dependency === "asset_service"));
  assert.ok(report.violations.some((v) => v.rule === "forbidden-direct-dep" && v.crate === "conversations" && v.dependency === "agent_engine"));
  assert.ok(report.violations.some((v) => v.rule === "forbidden-direct-dep" && v.crate === "conversations" && v.dependency === "tantivy"));
  assert.ok(report.violations.some((v) => v.rule === "forbidden-direct-dep" && v.crate === "conversations" && v.dependency === "tantivy-jieba"));
  assert.ok(report.violations.some((v) => v.rule === "forbidden-direct-dep" && v.crate === "conversations" && v.dependency === "conversation_search"));
  assert.ok(report.violations.some((v) => v.rule === "forbidden-direct-dep" && v.crate === "web_bridge" && v.dependency === "agent_engine"));
  assert.ok(report.violations.some((v) => v.rule === "forbidden-direct-dep" && v.crate === "agent_engine" && v.dependency === "asset_core"));
  assert.ok(report.violations.some((v) => v.rule === "forbidden-direct-dep" && v.crate === "assetiweave" && v.dependency === "base64"));
  assert.ok(report.violations.some((v) => v.rule === "disallowed-workspace-dep" && v.crate === "conversations" && v.dependency === "agent_engine"));
});

test("unmanaged workspace crate, disallowed edge, and dev-dependency cycles are rejected while self dev-dep passes", () => {
  const policy = {
    reservedCrateNames: ["core"],
    allowedWorkspaceDeps: {
      asset_core: [],
      memory: ["asset_core"],
      asset_service: ["asset_core", "memory"],
    },
    allowedWorkspaceDevDeps: {
      // Even if a cycle edge were mistakenly allowlisted, cycle detection must still reject it.
      memory: ["asset_service"],
    },
    forbiddenDirectDeps: {},
  };

  const report = evaluateWorkspaceDepPolicy(
    {
      packages: [
        { name: "asset_core", dependencies: [{ name: "asset_core", kind: "dev" }] },
        { name: "memory", dependencies: [{ name: "asset_core", kind: null }, { name: "asset_service", kind: "dev" }] },
        { name: "asset_service", dependencies: [{ name: "asset_core", kind: null }, { name: "memory", kind: null }] },
        { name: "new_slice", dependencies: [{ name: "asset_core", kind: null }] },
      ],
    },
    policy,
  );

  assert.ok(report.violations.some((v) => v.rule === "unmanaged-workspace-crate" && v.crate === "new_slice"));
  assert.ok(report.violations.some((v) => v.rule === "workspace-dependency-cycle"));
  assert.ok(!report.violations.some((v) => v.crate === "asset_core" && v.dependency === "asset_core"));

  const stalePolicy = {
    reservedCrateNames: [],
    allowedWorkspaceDeps: {
      asset_core: [],
      removed_crate: [],
    },
    allowedWorkspaceDevDeps: {},
    forbiddenDirectDeps: {},
  };
  const staleReport = evaluateWorkspaceDepPolicy(
    { packages: [{ name: "asset_core", dependencies: [] }] },
    stalePolicy,
  );
  assert.ok(staleReport.violations.some((v) => v.rule === "stale-workspace-policy-entry" && v.crate === "removed_crate"));
});

test("failure proof: rejects contradictory allowedWorkspaceDeps and forbiddenDirectDeps entries (T03 db6ba069)", () => {
  const report = evaluateWorkspaceDepPolicy(
    {
      packages: [
        { name: "ai_orchestration", dependencies: [] },
        { name: "assetiweave", dependencies: [] },
        { name: "cli", dependencies: [] },
      ],
    },
    {
      reservedCrateNames: [],
      allowedWorkspaceDeps: {
        ai_orchestration: [],
        assetiweave: ["ai_orchestration"],
        cli: ["ai_orchestration"],
      },
      allowedWorkspaceDevDeps: {},
      forbiddenDirectDeps: {
        assetiweave: ["ai_orchestration"],
        cli: ["ai_orchestration"],
      },
    },
  );
  const contradictions = report.violations.filter(
    (v) => v.rule === "contradictory-workspace-policy",
  );
  assert.deepEqual(
    contradictions.map((v) => [v.crate, v.dependency]).sort(),
    [
      ["assetiweave", "ai_orchestration"],
      ["cli", "ai_orchestration"],
    ],
  );
});

test("failure proof: cli enabling default features or desktop-slices on asset_service is rejected (#566)", () => {
  const policy = loadWorkspaceDepPolicy();
  const badDefault = evaluateWorkspaceDepPolicy(
    {
      packages: [
        {
          name: "cli",
          dependencies: [
            {
              name: "asset_service",
              kind: null,
              uses_default_features: true,
              features: [],
            },
          ],
        },
        { name: "asset_service", dependencies: [] },
      ],
    },
    { ...policy, allowedWorkspaceDeps: null },
  );
  assert.ok(
    badDefault.violations.some(
      (v) =>
        v.rule === "forbidden-dep-feature" &&
        v.crate === "cli" &&
        v.dependency === "asset_service",
    ),
    "cli with default-features=true on asset_service must fail",
  );

  const badFeature = evaluateWorkspaceDepPolicy(
    {
      packages: [
        {
          name: "cli",
          dependencies: [
            {
              name: "asset_service",
              kind: "dev",
              uses_default_features: false,
              features: ["test-support", "desktop-slices"],
            },
          ],
        },
        { name: "asset_service", dependencies: [] },
      ],
    },
    { ...policy, allowedWorkspaceDeps: null },
  );
  assert.ok(
    badFeature.violations.some(
      (v) =>
        v.rule === "forbidden-dep-feature" &&
        v.crate === "cli" &&
        v.feature === "desktop-slices",
    ),
    "cli enabling desktop-slices feature must fail",
  );
});

test("failure proof: shared third-party dependency not declared in [workspace.dependencies] is rejected (#571 tar)", () => {
  const metadata = {
    packages: [
      { name: "plugin_manager", dependencies: [{ name: "tar", path: null }] },
      { name: "cli", dependencies: [{ name: "tar", path: null }] },
    ],
  };
  const basePolicy = { reservedCrateNames: [], forbiddenDirectDeps: {} };

  const bad = evaluateWorkspaceDepPolicy(metadata, basePolicy, {
    rootCargoToml: '[workspace.dependencies]\nanyhow = "1"\n',
    memberManifests: {
      plugin_manager: '[dependencies]\ntar = "0.4"\n',
      cli: '[target.\'cfg(not(windows))\'.dependencies]\ntar = "0.4"\n',
    },
  });
  const sharedViolations = bad.violations.filter(
    (v) => v.rule === "shared-third-party-dep-not-workspace" && v.dependency === "tar",
  );
  assert.equal(sharedViolations.length, 3, JSON.stringify(sharedViolations));

  const good = evaluateWorkspaceDepPolicy(metadata, basePolicy, {
    rootCargoToml: '[workspace.dependencies]\ntar = "0.4"\n',
    memberManifests: {
      plugin_manager: '[dependencies]\ntar = { workspace = true }\n',
      cli: '[target.\'cfg(not(windows))\'.dependencies]\ntar = { workspace = true }\n',
    },
  });
  assert.deepEqual(
    good.violations.filter((v) => v.rule === "shared-third-party-dep-not-workspace"),
    [],
  );
});
