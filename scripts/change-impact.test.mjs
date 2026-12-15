#!/usr/bin/env node

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import {
  ALL_WORKSPACE_CRATES,
  GITHUB_OUTPUT_KEYS,
  analyzeImpact,
  collectGitChangedFiles,
  formatGithubOutputs,
  resolveImpactFromGit,
} from "./change-impact.mjs";

function withTempGitRepo(fn) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "aiw-change-impact-"));
  const runGit = (...args) =>
    execFileSync("git", args, { cwd: dir, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });

  try {
    runGit("init", "-b", "main");
    runGit("config", "user.name", "Test");
    runGit("config", "user.email", "test@example.com");
    fs.writeFileSync(path.join(dir, "README.md"), "# Init\n", "utf8");
    runGit("add", "README.md");
    runGit("commit", "-m", "init");
    fn(dir, runGit);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

test("pure docs changes route to docs-only with lightweight guards and zero compile/test", () => {
  const impact = analyzeImpact([
    "README.md",
    "docs/user-guides/getting-started.md",
    "agent-docs/adr/0027-single-machine-cockpit-de-tenantization.md",
    "AGENTS.md",
  ]);

  assert.equal(impact.mode, "docs-only");
  assert.equal(impact.docs_only, true);
  assert.equal(impact.is_full, false);
  assert.equal(impact.run_guards, true);
  assert.equal(impact.run_frontend, false);
  assert.equal(impact.run_rust, false);
  assert.equal(impact.run_windows, false);
  assert.equal(impact.run_cli_e2e, false);
  assert.equal(impact.run_conversation_adapters, false);
  assert.equal(impact.run_web_companion, false);
  assert.deepEqual(impact.affected_crates, []);
});

test("pure frontend changes run frontend + guards and skip Rust and Windows", () => {
  const impact = analyzeImpact([
    "frontend/src/components/common/PillTabs.tsx",
    "frontend/src/index.css",
  ]);

  assert.equal(impact.mode, "scoped");
  assert.equal(impact.docs_only, false);
  assert.equal(impact.is_full, false);
  assert.equal(impact.run_frontend, true);
  assert.equal(impact.run_guards, true);
  assert.equal(impact.run_rust, false);
  assert.equal(impact.run_windows, false);
  assert.equal(impact.run_cli_e2e, false);
  assert.equal(impact.run_conversation_adapters, false);
  assert.deepEqual(impact.affected_crates, []);
});

test("bottom-layer contract crate changes propagate transitively to all upstream crates", () => {
  const impact = analyzeImpact(["backend/agent_contracts/src/adapter.rs"]);

  assert.equal(impact.mode, "scoped");
  assert.equal(impact.is_full, false);
  assert.equal(impact.run_rust, true);
  assert.equal(impact.run_windows, true);
  assert.equal(impact.run_cli_e2e, true);
  assert.equal(impact.run_frontend, false);
  assert.equal(impact.rust_has_desktop, true);
  assert.equal(impact.rust_has_cli, true);
  assert.deepEqual(impact.affected_crates, [
    "agent_contracts",
    "agent_engine",
    "agent_providers",
    "asset_core",
    "cli",
    "assetiweave",
  ]);
});

test("single business crate change scopes to its crate and direct/transitive dependents", () => {
  const cliOnly = analyzeImpact(["backend/cli/src/commands/system.rs"]);
  assert.equal(cliOnly.run_rust, true);
  assert.equal(cliOnly.run_cli_e2e, true);
  assert.equal(cliOnly.run_windows, true);
  assert.equal(cliOnly.rust_has_cli, true);
  assert.equal(cliOnly.rust_has_desktop, false);
  assert.deepEqual(cliOnly.affected_crates, ["cli"]);

  const assetCoreOnly = analyzeImpact(["backend/asset_core/src/domain/mounting/read_models.rs"]);
  assert.equal(assetCoreOnly.run_rust, true);
  assert.equal(assetCoreOnly.run_frontend, false);
  assert.deepEqual(assetCoreOnly.affected_crates, ["asset_core", "cli", "assetiweave"]);
});

test("conversation adapter script changes trigger adapter suite and guards without full Rust", () => {
  const adapterScript = analyzeImpact(["builtin-assets/adapters/codex/src/adapter.mjs"]);
  assert.equal(adapterScript.mode, "scoped");
  assert.equal(adapterScript.run_conversation_adapters, true);
  assert.equal(adapterScript.run_guards, true);
  assert.equal(adapterScript.run_rust, false);
  assert.equal(adapterScript.run_windows, false);
  assert.equal(adapterScript.run_frontend, false);

  // common embedded scripts are include_str! in asset_core, so asset_core chain is affected
  const commonScript = analyzeImpact(["builtin-assets/adapters/common/payload-policy.mjs"]);
  assert.equal(commonScript.run_conversation_adapters, true);
  assert.equal(commonScript.run_rust, true);
  assert.deepEqual(commonScript.affected_crates, ["asset_core", "cli", "assetiweave"]);
});

test("rust guard script changes trigger rust guards without full workspace cargo compilation", () => {
  const impact = analyzeImpact(["scripts/check-backend-line-limits.mjs"]);
  assert.equal(impact.mode, "scoped");
  assert.equal(impact.is_full, false);
  assert.equal(impact.run_rust_guards, true);
  assert.equal(impact.run_rust, false);
  assert.equal(impact.run_windows, false);
  assert.deepEqual(impact.affected_crates, []);
});

test("unknown or shared root paths strictly fail-open to full verification", () => {
  const unknown = analyzeImpact(["some-new-top-level-dir/file.txt"]);
  assert.equal(unknown.mode, "full");
  assert.equal(unknown.is_full, true);
  assert.equal(unknown.run_frontend, true);
  assert.equal(unknown.run_rust, true);
  assert.equal(unknown.run_rust_full_workspace, true);
  assert.equal(unknown.run_windows, true);
  assert.equal(unknown.run_cli_e2e, true);
  assert.equal(unknown.run_conversation_adapters, true);
  assert.equal(unknown.run_web_companion, true);
  assert.equal(unknown.run_guards, true);
  assert.deepEqual(unknown.affected_crates, ALL_WORKSPACE_CRATES);

  const lockfile = analyzeImpact(["Cargo.lock"]);
  assert.equal(lockfile.mode, "full");
  assert.equal(lockfile.is_full, true);
});

test("local git diff collects committed, staged, unstaged, and untracked files relative to base", () => {
  withTempGitRepo((dir, runGit) => {
    runGit("checkout", "-b", "feat/test");
    fs.mkdirSync(path.join(dir, "frontend/src"), { recursive: true });
    fs.writeFileSync(path.join(dir, "frontend/src/a.ts"), "export const a = 1;\n");
    runGit("add", "frontend/src/a.ts");
    runGit("commit", "-m", "committed change");

    // staged change
    fs.writeFileSync(path.join(dir, "frontend/src/b.ts"), "export const b = 2;\n");
    runGit("add", "frontend/src/b.ts");

    // unstaged change to committed file
    fs.writeFileSync(path.join(dir, "frontend/src/a.ts"), "export const a = 2;\n");

    // untracked file
    fs.mkdirSync(path.join(dir, "docs"), { recursive: true });
    fs.writeFileSync(path.join(dir, "docs/note.md"), "# Note\n");

    const files = collectGitChangedFiles({ cwd: dir, base: "main" });
    assert.deepEqual(files.sort(), [
      "docs/note.md",
      "frontend/src/a.ts",
      "frontend/src/b.ts",
    ]);

    const impact = resolveImpactFromGit({ cwd: dir, base: "main" });
    assert.equal(impact.mode, "scoped");
    assert.equal(impact.run_frontend, true);
    assert.equal(impact.run_rust, false);
  });
});

test("formatGithubOutputs and CLI --github-output emit complete key=value pairs and JSON lists", () => {
  const impact = analyzeImpact(["backend/agent_providers/src/service.rs"]);
  const text = formatGithubOutputs(impact);
  const lines = Object.fromEntries(
    text
      .trim()
      .split("\n")
      .map((line) => {
        const idx = line.indexOf("=");
        return [line.slice(0, idx), line.slice(idx + 1)];
      }),
  );

  for (const key of GITHUB_OUTPUT_KEYS) {
    assert.ok(Object.hasOwn(lines, key), `missing GitHub output key: ${key}`);
  }
  assert.equal(lines.mode, "scoped");
  assert.equal(lines.run_rust, "true");
  assert.equal(lines.run_frontend, "false");
  assert.deepEqual(JSON.parse(lines.affected_crates), [
    "agent_providers",
    "asset_core",
    "cli",
    "assetiweave",
  ]);

  const tmpOut = path.join(os.tmpdir(), `aiw-gh-out-${process.pid}-${Date.now()}.txt`);
  try {
    execFileSync(
      process.execPath,
      [
        path.resolve(import.meta.dirname, "change-impact.mjs"),
        "--files",
        "frontend/src/App.tsx",
        "--github-output",
        tmpOut,
      ],
      { encoding: "utf8" },
    );
    const written = fs.readFileSync(tmpOut, "utf8");
    assert.match(written, /^run_frontend=true$/m);
    assert.match(written, /^run_rust=false$/m);
    assert.match(written, /^run_windows=false$/m);
  } finally {
    fs.rmSync(tmpOut, { force: true });
  }
});

test("cross-domain embedded builtin-assets and app-icon-display propagate to asset_core and desktop", () => {
  const targetCatalog = analyzeImpact(["builtin-assets/targets/codex.json"]);
  assert.equal(targetCatalog.run_rust, true);
  assert.deepEqual(targetCatalog.affected_crates, ["asset_core", "cli", "assetiweave"]);

  const builtinSkill = analyzeImpact(["builtin-assets/skills/foo/SKILL.md"]);
  assert.equal(builtinSkill.run_conversation_adapters, true);
  assert.equal(builtinSkill.run_rust, true);
  assert.deepEqual(builtinSkill.affected_crates, ["asset_core", "cli", "assetiweave"]);

  const pricing = analyzeImpact(["builtin-assets/pricing/model_prices.json"]);
  assert.equal(pricing.run_conversation_adapters, true);
  assert.equal(pricing.run_rust, true);
  assert.deepEqual(pricing.affected_crates, ["asset_core", "cli", "assetiweave"]);

  const appIconDisplay = analyzeImpact(["assets/assetiweave/app-icon-display.png"]);
  assert.equal(appIconDisplay.run_frontend, true);
  assert.equal(appIconDisplay.run_rust, true);
  assert.deepEqual(appIconDisplay.affected_crates, ["assetiweave"]);

  const ciConsistencyTest = analyzeImpact(["scripts/ci-workflow-consistency.test.mjs"]);
  assert.equal(ciConsistencyTest.mode, "scoped");
  assert.equal(ciConsistencyTest.is_full, false);
  assert.equal(ciConsistencyTest.run_guards, true);
  assert.equal(ciConsistencyTest.run_rust, false);
});
