#!/usr/bin/env node

import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { GITHUB_OUTPUT_KEYS } from "./change-impact.mjs";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");
const CI_WORKFLOW_PATH = path.join(REPO_ROOT, ".github/workflows/ci.yml");

function readCiWorkflow() {
  return fs.readFileSync(CI_WORKFLOW_PATH, "utf8");
}

function extractChangesOutputs(yamlText) {
  const changesStart = yamlText.indexOf("\n  changes:\n");
  assert.ok(changesStart >= 0, "ci.yml must define a changes job");
  const afterChanges = yamlText.slice(changesStart + 1);
  const nextJobMatch = afterChanges.slice(10).search(/\n  [a-zA-Z0-9_-]+:\n/);
  const changesBlock = nextJobMatch < 0 ? afterChanges : afterChanges.slice(0, nextJobMatch + 10);

  const outputsMatch = changesBlock.match(/\n    outputs:\n([\s\S]*?)\n    steps:\n/);
  assert.ok(outputsMatch, "changes job must declare outputs before steps");
  const declared = [];
  for (const line of outputsMatch[1].split("\n")) {
    const m = line.match(/^\s{6}([a-zA-Z0-9_]+):\s+\$\{\{\s*steps\.impact\.outputs\.([a-zA-Z0-9_]+)\s*\}\}/);
    if (m) {
      assert.equal(m[1], m[2], `changes output key ${m[1]} must mirror steps.impact.outputs.${m[2]}`);
      declared.push(m[1]);
    }
  }
  return declared;
}

test("ci.yml enables PR-scoped concurrency auto-cancellation", () => {
  const yaml = readCiWorkflow();
  assert.match(yaml, /^concurrency:\s*$/m, "ci.yml must configure top-level concurrency");
  assert.match(
    yaml,
    /cancel-in-progress:\s*\$\{\{\s*github\.event_name\s*==\s*'pull_request'\s*\}\}/,
    "ci.yml must auto-cancel stale runs on pull_request",
  );
});

test("ci.yml changes job invokes change-impact.mjs and every referenced output key matches GITHUB_OUTPUT_KEYS", () => {
  const yaml = readCiWorkflow();
  assert.match(yaml, /node scripts\/change-impact\.mjs/);

  const declaredOutputs = extractChangesOutputs(yaml);
  assert.ok(declaredOutputs.length > 0, "changes job must declare at least one output");

  for (const key of declaredOutputs) {
    assert.ok(
      GITHUB_OUTPUT_KEYS.includes(key),
      `changes.outputs.${key} is not in change-impact.mjs GITHUB_OUTPUT_KEYS`,
    );
  }

  const referencedKeys = new Set();
  const refPattern = /needs\.changes\.outputs\.([a-zA-Z0-9_]+)/g;
  let match;
  while ((match = refPattern.exec(yaml)) !== null) {
    referencedKeys.add(match[1]);
  }
  assert.ok(referencedKeys.size > 0, "downstream jobs must reference needs.changes.outputs.*");

  for (const key of referencedKeys) {
    assert.ok(
      GITHUB_OUTPUT_KEYS.includes(key),
      `ci.yml references unknown change-impact output key: ${key}`,
    );
    assert.ok(
      declaredOutputs.includes(key),
      `ci.yml references needs.changes.outputs.${key} which is missing from changes.outputs`,
    );
  }
});

test("ci.yml avoids duplicate desktop system dependency installs and separate cli-e2e job", () => {
  const yaml = readCiWorkflow();
  const webkitInstallCount = (yaml.match(/libwebkit2gtk-4\.1-dev/g) ?? []).length;
  assert.equal(
    webkitInstallCount,
    1,
    `expected exactly 1 desktop dependency install block in ci.yml, found ${webkitInstallCount}`,
  );
  assert.doesNotMatch(yaml, /^  cli-e2e:\s*$/m, "cli-e2e must be consolidated into the rust job");
  assert.match(yaml, /pnpm cli:install/);
  assert.match(yaml, /pnpm cli:test/);
});

test("ci.yml defines a summary CI Gate job that treats skipped jobs as satisfied", () => {
  const yaml = readCiWorkflow();
  const gateIdx = yaml.indexOf("\n  ci-gate:\n");
  assert.ok(gateIdx >= 0, "ci.yml must define a ci-gate summary job");
  const gateBlock = yaml.slice(gateIdx);
  assert.match(gateBlock, /name:\s*CI Gate/);
  assert.match(gateBlock, /if:\s*always\(\)/);
  assert.match(gateBlock, /skipped/);
  assert.match(gateBlock, /failure|cancelled/);
});
