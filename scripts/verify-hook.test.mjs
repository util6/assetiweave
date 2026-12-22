#!/usr/bin/env node

import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { evaluateVerifyHook } from "./verify-hook.mjs";

const HOOK_SCRIPT = path.resolve(import.meta.dirname, "verify-hook.mjs");

function withTempGitRepo(fn) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "aiw-verify-hook-"));
  const runGit = (...args) =>
    execFileSync("git", args, { cwd: dir, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
  try {
    runGit("init", "-b", "main");
    runGit("config", "user.name", "Test");
    runGit("config", "user.email", "test@example.com");
    fs.writeFileSync(path.join(dir, "README.md"), "# Init\n");
    runGit("add", "README.md");
    runGit("commit", "-m", "init");
    fn(dir, runGit);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

test("blocks Rust commands when repository only has frontend or docs changes", () => {
  withTempGitRepo((dir) => {
    fs.mkdirSync(path.join(dir, "frontend/src"), { recursive: true });
    fs.writeFileSync(path.join(dir, "frontend/src/App.tsx"), "export const x = 1;\n");

    const decision = evaluateVerifyHook(
      { tool_name: "Bash", tool_input: { command: "cargo test -p asset_core" }, cwd: dir },
      { env: {} },
    );
    assert.equal(decision.allow, false);
    assert.equal(decision.exitCode, 2);
    assert.match(decision.reason, /frontend|verify:changed/i);

    const pnpmRustTestDecision = evaluateVerifyHook(
      { tool_name: "Bash", tool_input: { command: "pnpm rust:test" }, cwd: dir },
      { env: {} },
    );
    assert.equal(pnpmRustTestDecision.allow, false);
    assert.equal(pnpmRustTestDecision.exitCode, 2);
    assert.match(pnpmRustTestDecision.reason, /frontend|verify:changed/i);

    const proc = spawnSync(process.execPath, [HOOK_SCRIPT], {
      cwd: dir,
      input: JSON.stringify({
        tool_name: "Bash",
        tool_input: { command: "cargo check -p asset_core" },
        cwd: dir,
      }),
      encoding: "utf8",
      env: { ...process.env, ASSETIWEAVE_ALLOW_FULL_CHECK: "" },
    });
    assert.equal(proc.status, 2);
    assert.match(proc.stderr, /verify:changed/);
  });
});

test("blocks full-workspace Rust checks during dev loop unless ASSETIWEAVE_ALLOW_FULL_CHECK=1", () => {
  withTempGitRepo((dir) => {
    fs.mkdirSync(path.join(dir, "backend/cli/src"), { recursive: true });
    fs.writeFileSync(path.join(dir, "backend/cli/src/main.rs"), "fn main() {}\n");

    const blocked = spawnSync(process.execPath, [HOOK_SCRIPT], {
      cwd: dir,
      input: JSON.stringify({
        tool_name: "Bash",
        tool_input: { command: "cargo nextest run --workspace" },
        cwd: dir,
      }),
      encoding: "utf8",
      env: { ...process.env, ASSETIWEAVE_ALLOW_FULL_CHECK: "" },
    });
    assert.equal(blocked.status, 2);
    assert.match(blocked.stderr, /ASSETIWEAVE_ALLOW_FULL_CHECK=1/);
    assert.match(blocked.stderr, /verify:changed/);

    const allowedByEnv = spawnSync(process.execPath, [HOOK_SCRIPT], {
      cwd: dir,
      input: JSON.stringify({
        tool_name: "Bash",
        tool_input: { command: "cargo nextest run --workspace" },
        cwd: dir,
      }),
      encoding: "utf8",
      env: { ...process.env, ASSETIWEAVE_ALLOW_FULL_CHECK: "1" },
    });
    assert.equal(allowedByEnv.status, 0);

    const allowedInline = spawnSync(process.execPath, [HOOK_SCRIPT], {
      cwd: dir,
      input: JSON.stringify({
        tool_name: "Bash",
        tool_input: { command: "ASSETIWEAVE_ALLOW_FULL_CHECK=1 pnpm rust:test" },
        cwd: dir,
      }),
      encoding: "utf8",
      env: { ...process.env, ASSETIWEAVE_ALLOW_FULL_CHECK: "" },
    });
    assert.equal(allowedInline.status, 0);
  });
});

test("allows scoped Rust commands when Rust files changed and allows verify:changed", () => {
  withTempGitRepo((dir) => {
    fs.mkdirSync(path.join(dir, "backend/cli/src"), { recursive: true });
    fs.writeFileSync(path.join(dir, "backend/cli/src/main.rs"), "fn main() {}\n");

    const scoped = evaluateVerifyHook(
      { tool_name: "Bash", tool_input: { command: "cargo nextest run -p cli" }, cwd: dir },
      { env: {} },
    );
    assert.equal(scoped.allow, true);
    assert.equal(scoped.exitCode, 0);

    const verifyChanged = evaluateVerifyHook(
      { tool_name: "Bash", tool_input: { command: "pnpm verify:changed --compact" }, cwd: dir },
      { env: {} },
    );
    assert.equal(verifyChanged.allow, true);
  });
});

test("blocks compound verify:changed bypasses, pnpm run rust:*, --all, and unscoped cargo checks", () => {
  withTempGitRepo((dir) => {
    fs.mkdirSync(path.join(dir, "backend/cli/src"), { recursive: true });
    fs.writeFileSync(path.join(dir, "backend/cli/src/main.rs"), "fn main() {}\n");

    const bypassCommands = [
      "pnpm verify:changed && cargo test --workspace",
      "pnpm verify:changed; cargo nextest run",
      "pnpm rust:test:full",
      "pnpm rust:test -- --full",
      "pnpm rust:test -- --workspace",
      "pnpm rust:test -- --all",
      "cargo test --all",
      "cargo nextest run",
      "cargo clippy --all-targets -- -D warnings",
    ];
    for (const command of bypassCommands) {
      const res = evaluateVerifyHook(
        { tool_name: "Bash", tool_input: { command }, cwd: dir },
        { env: {} },
      );
      assert.equal(res.allow, false, `expected hook to block: ${command}`);
      assert.equal(res.exitCode, 2);
    }

    for (const allowedBarePnpm of ["pnpm rust:test", "pnpm run rust:test"]) {
      const res = evaluateVerifyHook(
        { tool_name: "Bash", tool_input: { command: allowedBarePnpm }, cwd: dir },
        { env: {} },
      );
      assert.equal(res.allow, true, `expected hook to allow routed bare command: ${allowedBarePnpm}`);
    }

    const allowedScoped = evaluateVerifyHook(
      { tool_name: "Bash", tool_input: { command: "cargo nextest run -p asset_core --lib" }, cwd: dir },
      { env: {} },
    );
    assert.equal(allowedScoped.allow, true);

    const allowedWithVar = evaluateVerifyHook(
      { tool_name: "Bash", tool_input: { command: "ASSETIWEAVE_ALLOW_FULL_CHECK=1 pnpm run rust:test" }, cwd: dir },
      { env: {} },
    );
    assert.equal(allowedWithVar.allow, true);

    const blockedFullAlias = evaluateVerifyHook(
      { tool_name: "Bash", tool_input: { command: "pnpm rust:test:full" }, cwd: dir },
      { env: {} },
    );
    assert.equal(blockedFullAlias.allow, false);
    assert.equal(blockedFullAlias.exitCode, 2);
  });
});

test("blocks unfiltered -p asset_core runs for domain-scoped changes and allows filtered or shared runs", () => {
  withTempGitRepo((dir) => {
    const convFile = path.join(
      dir,
      "backend/asset_core/src/application/conversations/conversation_storage.rs",
    );
    fs.mkdirSync(path.dirname(convFile), { recursive: true });
    fs.writeFileSync(convFile, "// conv\n");

    const blockedNextest = evaluateVerifyHook(
      { tool_name: "Bash", tool_input: { command: "cargo nextest run -p asset_core" }, cwd: dir },
      { env: {} },
    );
    assert.equal(blockedNextest.allow, false);
    assert.equal(blockedNextest.exitCode, 2);
    assert.match(blockedNextest.reason, /verify:changed/);
    assert.match(blockedNextest.reason, /-E '/);

    const blockedCargoTest = evaluateVerifyHook(
      { tool_name: "Bash", tool_input: { command: "cargo test -p asset_core --lib" }, cwd: dir },
      { env: {} },
    );
    assert.equal(blockedCargoTest.allow, false);

    const allowedNextestFilter = evaluateVerifyHook(
      {
        tool_name: "Bash",
        tool_input: { command: "cargo nextest run -p asset_core -E 'test(conversations)'" },
        cwd: dir,
      },
      { env: {} },
    );
    assert.equal(allowedNextestFilter.allow, true);

    const blockedPnpmAssetCore = evaluateVerifyHook(
      { tool_name: "Bash", tool_input: { command: "pnpm rust:test -- -p asset_core" }, cwd: dir },
      { env: {} },
    );
    assert.equal(blockedPnpmAssetCore.allow, false);
    assert.equal(blockedPnpmAssetCore.exitCode, 2);

    const allowedPnpmAssetCoreFilter = evaluateVerifyHook(
      {
        tool_name: "Bash",
        tool_input: { command: "pnpm rust:test -- -p asset_core -E 'test(conversations)'" },
        cwd: dir,
      },
      { env: {} },
    );
    assert.equal(allowedPnpmAssetCoreFilter.allow, true);

    const allowedCargoTestFilter = evaluateVerifyHook(
      {
        tool_name: "Bash",
        tool_input: { command: "cargo test -p asset_core conversation_storage" },
        cwd: dir,
      },
      { env: {} },
    );
    assert.equal(allowedCargoTestFilter.allow, true);

    const allowedOverride = evaluateVerifyHook(
      {
        tool_name: "Bash",
        tool_input: { command: "ASSETIWEAVE_ALLOW_FULL_CHECK=1 cargo nextest run -p asset_core" },
        cwd: dir,
      },
      { env: {} },
    );
    assert.equal(allowedOverride.allow, true);

    const sharedFile = path.join(dir, "backend/asset_core/src/store/database.rs");
    fs.mkdirSync(path.dirname(sharedFile), { recursive: true });
    fs.writeFileSync(sharedFile, "// shared\n");

    const allowedShared = evaluateVerifyHook(
      { tool_name: "Bash", tool_input: { command: "cargo nextest run -p asset_core" }, cwd: dir },
      { env: {} },
    );
    assert.equal(allowedShared.allow, true);
  });
});
