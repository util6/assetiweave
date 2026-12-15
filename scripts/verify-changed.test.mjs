#!/usr/bin/env node

import assert from "node:assert/strict";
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

  const frontendPlan = buildVerificationPlan(analyzeImpact(["frontend/src/App.tsx"]));
  assert.ok(frontendPlan.some((s) => s.id === "frontend:test" && s.mutexGroup === "frontend-test"));
  assert.ok(frontendPlan.some((s) => s.id === "frontend:artifacts-test"));
  assert.ok(frontendPlan.some((s) => s.id === "frontend:build" && s.mutexGroup === "frontend-test"));
  assert.ok(!frontendPlan.some((s) => s.id.startsWith("rust:")));

  const rustGuardsPlan = buildVerificationPlan(analyzeImpact(["scripts/check-backend-line-limits.mjs"]));
  assert.ok(rustGuardsPlan.some((s) => s.id === "rust:guard-self-tests"));
  assert.ok(!rustGuardsPlan.some((s) => s.id === "rust:clippy"));
  assert.ok(!rustGuardsPlan.some((s) => s.id === "rust:test"));

  const cratePlan = buildVerificationPlan(analyzeImpact(["backend/cli/src/main.rs"]));
  const clippyStep = cratePlan.find((s) => s.id === "rust:clippy");
  const testStep = cratePlan.find((s) => s.id === "rust:test");
  assert.ok(clippyStep);
  assert.ok(testStep);
  assert.ok(clippyStep.args.includes("-p"));
  assert.ok(clippyStep.args.includes("cli"));
  assert.ok(!clippyStep.args.includes("--workspace"));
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
