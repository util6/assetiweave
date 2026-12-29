#!/usr/bin/env node

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { analyzeImpact } from "./change-impact.mjs";
import {
  buildVerificationPlan,
  computeConcurrencyBudget,
  computeFingerprint,
  formatCompactReport,
  isCiEnvironment,
  parseCliArgs,
  resolveRelatedFrontendTests,
  runVerification,
} from "./verify-changed.mjs";

test("concurrency budget caps parallelism by both CPU cores and available memory", () => {
  assert.equal(
    computeConcurrencyBudget({
      cpuCount: 16,
      availableMemoryBytes: 3 * 1024 * 1024 * 1024, // 3 GiB -> max 1 (at 2 GiB/task)
    }),
    1,
  );
  assert.equal(
    computeConcurrencyBudget({
      cpuCount: 4,
      availableMemoryBytes: 32 * 1024 * 1024 * 1024,
    }),
    2,
  );
  assert.equal(
    computeConcurrencyBudget({
      cpuCount: 12,
      availableMemoryBytes: 16 * 1024 * 1024 * 1024,
      maxConcurrency: 3,
    }),
    3,
  );
});

test("verification plan maps frontend, rust crate, and docs-only impacts accurately", () => {
  const docsPlan = buildVerificationPlan(analyzeImpact(["README.md"]));
  assert.deepEqual(
    docsPlan.map((s) => s.id),
    ["guards:test"],
  );

  const frontendPlan = buildVerificationPlan(analyzeImpact(["frontend/src/App.tsx"]), {
    full: true,
    ci: false,
  });
  assert.ok(frontendPlan.some((s) => s.id === "frontend:test" && s.mutexGroup === "frontend-test"));
  assert.ok(frontendPlan.some((s) => s.id === "frontend:knip"));
  assert.ok(frontendPlan.some((s) => s.id === "frontend:artifacts-test"));
  assert.ok(frontendPlan.some((s) => s.id === "frontend:build" && s.mutexGroup === "frontend-test"));
  const fullLineLimitsStep = frontendPlan.find((s) => s.id === "frontend:line-limits");
  assert.ok(fullLineLimitsStep, "full frontend plan must run line limit check");
  assert.deepEqual(fullLineLimitsStep.args, ["scripts/check-frontend-line-limits.mjs"]);
  assert.ok(!frontendPlan.some((s) => s.id.startsWith("rust:")));

  const rustGuardsPlan = buildVerificationPlan(analyzeImpact(["scripts/check-backend-line-limits.mjs"]));
  assert.ok(rustGuardsPlan.some((s) => s.id === "rust:guard-self-tests"));
  assert.ok(!rustGuardsPlan.some((s) => s.id === "rust:clippy"));
  assert.ok(!rustGuardsPlan.some((s) => s.id === "rust:test"));

  const cratePlan = buildVerificationPlan(analyzeImpact(["backend/cli/src/main.rs"]));
  assert.ok(!cratePlan.some((s) => s.id === "guards:boundaries" || s.id === "rust:boundaries"));
  const clippyStep = cratePlan.find((s) => s.id === "rust:clippy");
  const testStep = cratePlan.find((s) => s.id === "rust:test");
  assert.ok(clippyStep);
  assert.ok(testStep);
  assert.ok(clippyStep.args.includes("-p"));
  assert.ok(clippyStep.args.includes("cli"));
  assert.ok(!clippyStep.args.includes("--workspace"));
});

test("rust verification plan checks workspace-hack feature unification when Cargo inputs change", () => {
  for (const file of ["Cargo.toml", "Cargo.lock", "backend/cli/Cargo.toml", ".config/hakari.toml", "workspace-hack/Cargo.toml"]) {
    const plan = buildVerificationPlan(analyzeImpact([file]), { ci: false });
    const step = plan.find((s) => s.id === "rust:workspace-hack");
    assert.ok(step, `${file} must plan workspace-hack check`);
    assert.equal(step.args.join(" "), "workspace-hack:check");
    assert.equal(step.mutexGroup, "cargo");
  }

  const forcedFullPlan = buildVerificationPlan(analyzeImpact([], { forceFull: true }), { ci: false });
  const forcedStep = forcedFullPlan.find((s) => s.id === "rust:workspace-hack");
  assert.ok(forcedStep, "forceFull impact must plan workspace-hack check");
  assert.equal(forcedStep.mutexGroup, "cargo");

  const sourcePlan = buildVerificationPlan(analyzeImpact(["backend/cli/src/main.rs"]), { ci: false });
  assert.ok(!sourcePlan.some((s) => s.id === "rust:workspace-hack"));
});

test("executor respects concurrency budget and serializes frontend-test mutexGroup", async () => {
  const impact = analyzeImpact(["frontend/src/App.tsx"]);
  let activeTotal = 0;
  let maxActiveTotal = 0;
  let activeFrontendTest = 0;
  let maxActiveFrontendTest = 0;

  const result = await runVerification({
    impact,
    cwd: process.cwd(),
    useCache: false,
    budget: { cpuCount: 16, availableMemoryBytes: 32 * 1024 * 1024 * 1024, maxConcurrency: 4 },
    executor: async (step) => {
      activeTotal += 1;
      maxActiveTotal = Math.max(maxActiveTotal, activeTotal);
      if (step.mutexGroup === "frontend-test") {
        activeFrontendTest += 1;
        maxActiveFrontendTest = Math.max(maxActiveFrontendTest, activeFrontendTest);
      }
      await new Promise((r) => setTimeout(r, 25));
      if (step.mutexGroup === "frontend-test") {
        activeFrontendTest -= 1;
      }
      activeTotal -= 1;
      return { exitCode: 0, timedOut: false, stdout: "ok\n", stderr: "", durationMs: 25 };
    },
  });

  assert.equal(result.ok, true);
  assert.ok(maxActiveTotal <= 4);
  assert.equal(maxActiveFrontendTest, 1, "frontend-test steps must run mutually exclusively");
});

test("real process runner kills the entire child process group on timeout", async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "aiw-pgid-timeout-"));
  const grandchildPidFile = path.join(tmpDir, "grandchild.pid");
  const impact = {
    mode: "scoped",
    changed_files: ["README.md"],
    affected_crates: [],
  };
  const customPlan = [
    {
      id: "hang-step",
      label: "Hang Step",
      command: process.execPath,
      args: [
        "-e",
        `const fs = require('node:fs'); const { spawn } = require('node:child_process');
         const child = spawn(process.execPath, ['-e', 'setTimeout(() => {}, 30000)'], { stdio: 'ignore' });
         fs.writeFileSync(${JSON.stringify(grandchildPidFile)}, String(child.pid));
         setTimeout(() => {}, 30000);`,
      ],
      timeoutMs: 250,
    },
  ];

  try {
    const result = await runVerification({
      impact,
      plan: customPlan,
      cwd: tmpDir,
      useCache: false,
    });

    assert.equal(result.ok, false);
    assert.equal(result.steps[0].timedOut, true);

    await new Promise((r) => setTimeout(r, 150));
    if (fs.existsSync(grandchildPidFile)) {
      const grandchildPid = Number(fs.readFileSync(grandchildPidFile, "utf8").trim());
      let alive = false;
      try {
        process.kill(grandchildPid, 0);
        alive = true;
      } catch {
        alive = false;
      }
      assert.equal(alive, false, `grandchild pid ${grandchildPid} must be terminated with process group`);
    }
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test("compact mode collapses passed steps and extracts only key diagnostics from failures", async () => {
  const noisySuccess = Array.from({ length: 120 }, (_, i) => `info line ${i}`).join("\n");
  const noisyFailure = [
    ...Array.from({ length: 40 }, (_, i) => `compile log ${i}`),
    "context before",
    "error[E0308]: mismatched types in src/lib.rs:42",
    "note: expected u32, found String",
    ...Array.from({ length: 40 }, (_, i) => `trailing line ${i}`),
  ].join("\n");

  const result = await runVerification({
    impact: analyzeImpact(["frontend/src/App.tsx"]),
    plan: [
      { id: "step:pass", label: "Pass", command: "echo", args: ["ok"] },
      { id: "step:fail", label: "Fail", command: "echo", args: ["bad"] },
    ],
    cwd: process.cwd(),
    useCache: false,
    executor: async (step) => {
      if (step.id === "step:pass") {
        return { exitCode: 0, timedOut: false, stdout: noisySuccess, stderr: "", durationMs: 12 };
      }
      return { exitCode: 1, timedOut: false, stdout: "", stderr: noisyFailure, durationMs: 34 };
    },
  });

  const report = formatCompactReport(result);
  assert.match(report, /\[PASS\] step:pass/);
  assert.doesNotMatch(report, /info line 50/);
  assert.match(report, /\[FAIL\] step:fail/);
  assert.match(report, /error\[E0308\]: mismatched types/);
  assert.doesNotMatch(report, /compile log 5/);
  assert.doesNotMatch(report, /trailing line 30/);
});

test("fingerprint cache skips execution on identical second run and invalidates on file change", async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "aiw-verify-cache-"));
  const cachePath = path.join(tmpDir, "verify-cache.json");
  const targetFile = path.join(tmpDir, "frontend/src/App.tsx");
  fs.mkdirSync(path.dirname(targetFile), { recursive: true });
  fs.writeFileSync(targetFile, "export const v = 1;\n", "utf8");

  let execCount = 0;
  const executor = async () => {
    execCount += 1;
    return { exitCode: 0, timedOut: false, stdout: "ok", stderr: "", durationMs: 5 };
  };

  try {
    const impact = analyzeImpact(["frontend/src/App.tsx"]);
    const plan = [{ id: "frontend:typecheck", label: "Typecheck", command: "pnpm", args: ["typecheck"] }];

    const first = await runVerification({ impact, plan, cwd: tmpDir, cachePath, executor });
    assert.equal(first.ok, true);
    assert.equal(first.skippedFromCache, false);
    assert.equal(execCount, 1);

    const second = await runVerification({ impact, plan, cwd: tmpDir, cachePath, executor });
    assert.equal(second.ok, true);
    assert.equal(second.skippedFromCache, true);
    assert.equal(execCount, 1, "identical fingerprint run must skip real command execution");

    // Mutate file -> fingerprint must change and re-run
    fs.writeFileSync(targetFile, "export const v = 2;\n", "utf8");
    const fp1 = computeFingerprint({ cwd: tmpDir, impact, plan });
    assert.ok(fp1);

    const third = await runVerification({ impact, plan, cwd: tmpDir, cachePath, executor });
    assert.equal(third.ok, true);
    assert.equal(third.skippedFromCache, false);
    assert.equal(execCount, 2);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

const FRONTEND_FIXTURE_FILES = {
  "frontend/src/feature/util.ts": "export const value = 1;\n",
  "frontend/src/feature/util.test.ts":
    'import { expect, it } from "vitest";\nimport { value } from "./util";\nit("util", () => expect(value).toBe(1));\n',
  "frontend/src/feature/Widget.tsx":
    'import { value } from "@/feature/util";\nexport const Widget = () => <span>{value}</span>;\n',
  "frontend/src/feature/Widget.test.tsx":
    'import { expect, it } from "vitest";\nimport { Widget } from "./Widget";\nit("widget", () => expect(Widget).toBeTruthy());\n',
  "frontend/src/pages/Page.tsx":
    'import { Widget } from "../feature/Widget";\nexport const Page = () => <Widget />;\n',
  "frontend/src/pages/Page.test.tsx":
    'import { expect, it } from "vitest";\nimport { Page } from "./Page";\nit("page", () => expect(Page).toBeTruthy());\n',
  "frontend/src/unmapped.ts": "export const unused = 42;\n",
};

async function withFrontendFixture(fn) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "aiw-frontend-related-"));
  for (const [relPath, content] of Object.entries(FRONTEND_FIXTURE_FILES)) {
    const absPath = path.join(dir, relPath);
    fs.mkdirSync(path.dirname(absPath), { recursive: true });
    fs.writeFileSync(absPath, content, "utf8");
  }
  try {
    return await fn(dir);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

test("resolveRelatedFrontendTests maps colocated, relative, alias, and transitive test importers", async () => {
  await withFrontendFixture((dir) => {
    const related = resolveRelatedFrontendTests(["frontend/src/feature/util.ts"], { cwd: dir });
    assert.equal(related.fallbackToFullSuite, false);
    assert.deepEqual(related.unmapped, []);
    assert.deepEqual(related.tests, [
      "frontend/src/feature/Widget.test.tsx",
      "frontend/src/feature/util.test.ts",
      "frontend/src/pages/Page.test.tsx",
    ]);

    const testItself = resolveRelatedFrontendTests(["frontend/src/feature/Widget.test.tsx"], {
      cwd: dir,
    });
    assert.equal(testItself.fallbackToFullSuite, false);
    assert.deepEqual(testItself.tests, ["frontend/src/feature/Widget.test.tsx"]);
  });
});

test("resolveRelatedFrontendTests falls back for unmapped frontend and non-frontend config changes", async () => {
  await withFrontendFixture((dir) => {
    const unmapped = resolveRelatedFrontendTests(["frontend/src/unmapped.ts"], { cwd: dir });
    assert.equal(unmapped.fallbackToFullSuite, true);
    assert.deepEqual(unmapped.tests, []);
    assert.deepEqual(unmapped.unmapped, ["frontend/src/unmapped.ts"]);

    const configOnly = resolveRelatedFrontendTests(["eslint.config.mjs"], { cwd: dir });
    assert.equal(configOnly.fallbackToFullSuite, true);
    assert.deepEqual(configOnly.tests, []);
  });
});

test("dev fast-track frontend plan runs related tests without knip, artifacts tests, build, or full suite", async () => {
  await withFrontendFixture((dir) => {
    const impact = analyzeImpact(["frontend/src/feature/util.ts"]);
    const plan = buildVerificationPlan(impact, { cwd: dir, ci: false });
    assert.deepEqual(
      plan.map((s) => s.id),
      [
        "guards:test",
        "frontend:lint",
        "frontend:format",
        "frontend:typecheck",
        "frontend:test:related",
        "frontend:line-limits",
      ],
    );
    const lineLimitsStep = plan.find((s) => s.id === "frontend:line-limits");
    assert.deepEqual(lineLimitsStep.args, ["scripts/check-frontend-line-limits.mjs"]);

    const relatedStep = plan.find((s) => s.id === "frontend:test:related");
    assert.equal(relatedStep.mutexGroup, "frontend-test");
    assert.deepEqual(relatedStep.args, [
      "test",
      "src/feature/Widget.test.tsx",
      "src/feature/util.test.ts",
      "src/pages/Page.test.tsx",
    ]);
    assert.equal(plan.find((s) => s.id === "frontend:lint").args.join(" "), "lint");
    assert.ok(plan.some((s) => s.id === "frontend:format"));
    assert.ok(plan.some((s) => s.id === "frontend:typecheck"));

    for (const skippedId of ["frontend:knip", "frontend:artifacts-test", "frontend:build", "frontend:test"]) {
      assert.ok(!plan.some((s) => s.id === skippedId), `dev fast-track must skip ${skippedId}`);
    }
  });
});

test("dev fast-track frontend plan falls back to the full frontend Vitest suite for unmapped changes", async () => {
  await withFrontendFixture((dir) => {
    const plan = buildVerificationPlan(analyzeImpact(["frontend/src/unmapped.ts"]), {
      cwd: dir,
      ci: false,
    });
    const ids = plan.map((s) => s.id);
    assert.ok(ids.includes("frontend:test"));
    assert.equal(plan.find((s) => s.id === "frontend:test").args.join(" "), "test");
    assert.ok(!ids.includes("frontend:test:related"));
    assert.ok(!ids.includes("frontend:knip"));
    assert.ok(!ids.includes("frontend:artifacts-test"));
    assert.ok(!ids.includes("frontend:build"));
  });
});

test("full mode, full impacts, and CI keep the complete frontend suite, knip, artifacts tests, and build", async () => {
  await withFrontendFixture((dir) => {
    const impact = analyzeImpact(["frontend/src/feature/util.ts"]);

    for (const [label, plan] of [
      ["explicit --full", buildVerificationPlan(impact, { cwd: dir, ci: false, full: true })],
      ["CI environment", buildVerificationPlan(impact, { cwd: dir, ci: true })],
      [
        "full impact",
        buildVerificationPlan(analyzeImpact(["unknown-top-level/blob.bin"]), { cwd: dir, ci: false }),
      ],
    ]) {
      const ids = plan.map((s) => s.id);
      assert.ok(ids.includes("frontend:knip"), `${label} must run knip`);
      assert.ok(ids.includes("frontend:artifacts-test"), `${label} must run artifacts tests`);
      assert.ok(ids.includes("frontend:build"), `${label} must run production build`);
      assert.ok(ids.includes("frontend:test"), `${label} must run the full Vitest suite`);
      assert.equal(plan.find((s) => s.id === "frontend:test").args.join(" "), "test", label);
      assert.ok(!ids.includes("frontend:test:related"), `${label} must not use related-only tests`);
    }
  });
});

test("parseCliArgs recognizes --full while keeping default dev mode", () => {
  assert.equal(parseCliArgs([]).full, false);
  assert.equal(parseCliArgs(["--compact"]).full, false);

  const parsed = parseCliArgs(["--full", "--dry-run", "--files", "frontend/src/feature/util.ts"]);
  assert.equal(parsed.full, true);
  assert.equal(parsed.dryRun, true);
  assert.deepEqual(parsed.files, ["frontend/src/feature/util.ts"]);
  assert.throws(() => parseCliArgs(["--unknown-flag"]), /Unknown argument/);
});

test("isCiEnvironment detects standard CI markers and ignores explicit false values", () => {
  assert.equal(isCiEnvironment({}), false);
  assert.equal(isCiEnvironment({ CI: "" }), false);
  assert.equal(isCiEnvironment({ CI: "false" }), false);
  assert.equal(isCiEnvironment({ CI: "0" }), false);
  assert.equal(isCiEnvironment({ CI: "true" }), true);
  assert.equal(isCiEnvironment({ CI: "1" }), true);
  assert.equal(isCiEnvironment({ GITHUB_ACTIONS: "true" }), true);
  assert.equal(isCiEnvironment({ GITHUB_ACTIONS: "false" }), false);
});

test("runVerification routes default dev plans, explicit full plans, and CI plans", async () => {
  await withFrontendFixture(async (dir) => {
    const impact = analyzeImpact(["frontend/src/feature/util.ts"]);
    const run = async (options) => {
      const executed = [];
      const result = await runVerification({
        impact,
        cwd: dir,
        useCache: false,
        ci: false,
        ...options,
        executor: async (step) => {
          executed.push(step.id);
          return { exitCode: 0, timedOut: false, stdout: "", stderr: "", durationMs: 1 };
        },
      });
      assert.equal(result.ok, true);
      return executed;
    };

    const devIds = await run({});
    assert.ok(devIds.includes("frontend:test:related"));
    assert.ok(!devIds.includes("frontend:build"));
    assert.ok(devIds.includes("frontend:line-limits"));

    const fullIds = await run({ full: true });
    assert.ok(fullIds.includes("frontend:test"));
    assert.ok(fullIds.includes("frontend:knip"));
    assert.ok(fullIds.includes("frontend:build"));
    assert.ok(fullIds.includes("frontend:line-limits"));

    const ciIds = await run({ ci: true });
    assert.ok(ciIds.includes("frontend:test"));
    assert.ok(ciIds.includes("frontend:artifacts-test"));
    assert.ok(ciIds.includes("frontend:build"));
  });
});

test("verify-changed CLI dry-run previews dev fast-track plan by default and full plan with --full", () => {
  const scriptPath = path.join(import.meta.dirname, "verify-changed.mjs");
  const repoRoot = path.resolve(import.meta.dirname, "..");
  const dryRun = (args, extraEnv = {}) => {
    const output = execFileSync(process.execPath, [scriptPath, "--dry-run", ...args], {
      cwd: repoRoot,
      encoding: "utf8",
      env: { ...process.env, CI: "", GITHUB_ACTIONS: "", ...extraEnv },
    });
    return JSON.parse(output);
  };

  const dev = dryRun(["--files", "frontend/src/types/taskCenter.ts"]);
  const devIds = dev.plan.map((s) => s.id);
  assert.ok(devIds.includes("frontend:test:related"));
  assert.ok(dev.plan.find((s) => s.id === "frontend:test:related").args.includes("src/types/taskCenter.test.ts"));
  assert.ok(!devIds.includes("frontend:build"));
  assert.ok(!devIds.includes("frontend:knip"));
  assert.ok(!devIds.includes("frontend:artifacts-test"));

  const full = dryRun(["--files", "frontend/src/types/taskCenter.ts", "--full"]);
  const fullIds = full.plan.map((s) => s.id);
  assert.ok(fullIds.includes("frontend:test"));
  assert.ok(fullIds.includes("frontend:knip"));
  assert.ok(fullIds.includes("frontend:artifacts-test"));
  assert.ok(fullIds.includes("frontend:build"));
  assert.ok(!fullIds.includes("frontend:test:related"));

  const ci = dryRun(["--files", "frontend/src/types/taskCenter.ts"], { CI: "true" });
  const ciIds = ci.plan.map((s) => s.id);
  assert.ok(ciIds.includes("frontend:test"));
  assert.ok(ciIds.includes("frontend:build"));
});

test("rust verification plan uses --profile local and domain-coupled nextest filters in dev mode, falling back in full/CI/shared", () => {
  const convImpact = analyzeImpact([
    "backend/conversations/src/sync/conversation_storage.rs",
  ]);

  const devPlan = buildVerificationPlan(convImpact, { ci: false, full: false });
  const devTest = devPlan.find((s) => s.id === "rust:test");
  assert.ok(devTest);
  assert.deepEqual(devTest.args.slice(0, 4), ["nextest", "run", "--profile", "local"]);
  assert.ok(devTest.args.includes("--no-tests=warn"));
  assert.ok(devTest.args.includes("-p") && devTest.args.includes("conversations"));
  assert.ok(devTest.args.includes("cli") && devTest.args.includes("assetiweave"));
  const devFilter = devTest.args[devTest.args.indexOf("-E") + 1];
  assert.match(devFilter, /conversations/);
  assert.match(devFilter, /memory/);
  assert.doesNotMatch(devFilter, /mounting|rehydrate/);
  assert.match(devTest.label, /domains: conversations, memory/);

  const fullPlan = buildVerificationPlan(convImpact, { ci: false, full: true });
  const fullTest = fullPlan.find((s) => s.id === "rust:test");
  assert.ok(fullTest);
  assert.deepEqual(fullTest.args.slice(0, 4), ["nextest", "run", "--profile", "local"]);
  assert.ok(!fullTest.args.includes("--no-tests=warn"));
  assert.equal(fullTest.args[fullTest.args.indexOf("-E") + 1], "not binary(providers_live_verify)");

  const ciPlan = buildVerificationPlan(convImpact, { ci: true, full: false });
  const ciTest = ciPlan.find((s) => s.id === "rust:test");
  assert.ok(ciTest);
  assert.deepEqual(ciTest.args.slice(0, 4), ["nextest", "run", "--profile", "ci"]);
  assert.ok(!ciTest.args.includes("--no-tests=warn"));
  assert.equal(ciTest.args[ciTest.args.indexOf("-E") + 1], "not binary(providers_live_verify)");

  const sharedImpact = analyzeImpact(["backend/asset_core/src/db/database.rs"]);
  const sharedPlan = buildVerificationPlan(sharedImpact, { ci: false, full: false });
  const sharedTest = sharedPlan.find((s) => s.id === "rust:test");
  assert.ok(sharedTest);
  assert.deepEqual(sharedTest.args.slice(0, 4), ["nextest", "run", "--profile", "local"]);
  assert.ok(!sharedTest.args.includes("--no-tests=warn"));
  assert.equal(sharedTest.args[sharedTest.args.indexOf("-E") + 1], "not binary(providers_live_verify)");
});

test("resolveRelatedFrontendTests maps TruncatedText edits to ConversationsPage.test.tsx in the real repo", () => {
  const related = resolveRelatedFrontendTests(
    ["frontend/src/components/foundation/TruncatedText.tsx"],
    { cwd: process.cwd() },
  );
  assert.equal(related.fallbackToFullSuite, false);
  assert.ok(
    related.tests.includes("frontend/src/pages/conversations/ConversationsPage.test.tsx"),
    `expected ConversationsPage.test.tsx in related tests, got: ${related.tests.join(", ")}`,
  );
});

test("rust:deny is planned for root and nested Cargo manifests as well as deny.toml", () => {
  for (const file of ["Cargo.toml", "Cargo.lock", "deny.toml", "backend/cli/Cargo.toml"]) {
    const plan = buildVerificationPlan(analyzeImpact([file]), { ci: false });
    assert.ok(
      plan.some((s) => s.id === "rust:deny"),
      `${file} must schedule rust:deny`,
    );
  }
});
