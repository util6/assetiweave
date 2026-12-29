#!/usr/bin/env node

import assert from "node:assert/strict";
import test from "node:test";
import { analyzeImpact } from "./change-impact.mjs";
import { resolveRustTestInvocation } from "./rust-test-entry.mjs";

test("rust:test runs full workspace in CI, with ASSETIWEAVE_ALLOW_FULL_CHECK=1, or with --full", () => {
  const ciResult = resolveRustTestInvocation({ argv: [], env: { CI: "true" }, isTTY: true });
  assert.equal(ciResult.mode, "full");
  assert.equal(ciResult.command, "cargo");
  assert.deepEqual(ciResult.args, ["nextest", "run", "--workspace"]);

  const allowEnvResult = resolveRustTestInvocation({
    argv: [],
    env: { ASSETIWEAVE_ALLOW_FULL_CHECK: "1" },
    isTTY: true,
  });
  assert.equal(allowEnvResult.mode, "full");
  assert.deepEqual(allowEnvResult.args, ["nextest", "run", "--workspace"]);

  const fullFlagResult = resolveRustTestInvocation({
    argv: ["--full"],
    env: {},
    isTTY: true,
  });
  assert.equal(fullFlagResult.mode, "full");
  assert.deepEqual(fullFlagResult.args, ["nextest", "run", "--workspace"]);
});

test("rust:test skips cleanly locally when changes have no Rust impact", () => {
  const result = resolveRustTestInvocation({
    argv: [],
    env: {},
    impact: analyzeImpact(["frontend/src/App.tsx"]),
  });
  assert.equal(result.mode, "skip");
  assert.equal(result.command, null);
  assert.match(result.notice ?? "", /No Rust impact/);
});

test("rust:test routes local bare runs to --profile local and domain-coupled nextest filters", () => {
  const convImpact = analyzeImpact([
    "backend/conversations/src/sync/conversation_storage.rs",
  ]);
  const convResult = resolveRustTestInvocation({
    argv: [],
    env: {},
    impact: convImpact,
  });
  assert.equal(convResult.mode, "scoped");
  assert.equal(convResult.command, "cargo");
  assert.equal(convResult.args[0], "nextest");
  assert.equal(convResult.args[1], "run");
  assert.equal(convResult.args[2], "--profile");
  assert.equal(convResult.args[3], "local");
  const filterIdx = convResult.args.indexOf("-E");
  assert.ok(filterIdx >= 0);
  const filterExpr = convResult.args[filterIdx + 1];
  assert.match(filterExpr, /conversations/);
  assert.match(filterExpr, /memory/);
  assert.doesNotMatch(filterExpr, /rehydrate|mounting/);
  assert.match(convResult.notice ?? "", /conversations,memory/);
});

test("rust:test falls back to full crate filter with --profile local for shared changes", () => {
  const sharedImpact = analyzeImpact(["backend/asset_core/src/db/database.rs"]);
  const sharedResult = resolveRustTestInvocation({
    argv: [],
    env: {},
    impact: sharedImpact,
    isTTY: true,
  });
  assert.equal(sharedResult.mode, "scoped");
  assert.deepEqual(sharedResult.args, [
    "nextest",
    "run",
    "--profile",
    "local",
    "-p",
    "asset_core",
    "-p",
    "brand_icons",
    "-p",
    "skills",
    "-p",
    "accounts",
    "-p",
    "conversations",
    "-p",
    "conversation_search",
    "-p",
    "memory",
    "-p",
    "web_bridge",
    "-p",
    "ai_orchestration",
    "-p",
    "asset_service",
    "-p",
    "cli",
    "-p",
    "assetiweave",
    "-E",
    "not binary(providers_live_verify)",
  ]);
  assert.match(sharedResult.notice ?? "", /shared\/full-crate/);
});

test("rust:test passes through explicit package and filterset args in local mode", () => {
  const passthrough = resolveRustTestInvocation({
    argv: ["-p", "cli", "-E", "test(skill)"],
    env: {},
    isTTY: true,
  });
  assert.equal(passthrough.mode, "passthrough");
  assert.deepEqual(passthrough.args, ["nextest", "run", "-p", "cli", "-E", "test(skill)"]);

  const warned = resolveRustTestInvocation({
    argv: ["--profile", "local", "-p", "cli"],
    env: {},
  });
  assert.equal(warned.mode, "passthrough");
  assert.match(warned.notice ?? "", /excludes `package\(cli\) & kind\(test\)`/);
});

test("failure proof: changing backend/cli/tests/cli_tests/self_update_cli_tests.rs uses --profile default so cli_tests are never silently skipped (#571)", () => {
  const impact = analyzeImpact(["backend/cli/tests/cli_tests/self_update_cli_tests.rs"]);
  const result = resolveRustTestInvocation({
    argv: [],
    env: {},
    impact,
  });
  assert.equal(result.mode, "scoped");
  assert.equal(result.args[0], "nextest");
  assert.equal(result.args[1], "run");
  assert.equal(result.args[2], "--profile");
  assert.equal(result.args[3], "default");
  assert.ok(result.args.includes("-p") && result.args.includes("cli"));
  assert.ok(!result.args.includes("local"));
});

test("non-TTY nextest runs append immediate failure diagnostics unless caller overrides output flags", () => {
  const nonTty = resolveRustTestInvocation({
    argv: ["--full"],
    env: {},
    isTTY: false,
  });
  assert.deepEqual(nonTty.args, [
    "nextest",
    "run",
    "--workspace",
    "--status-level",
    "fail",
    "--final-status-level",
    "fail",
    "--failure-output",
    "immediate",
  ]);

  const explicit = resolveRustTestInvocation({
    argv: ["--full", "--failure-output", "final"],
    env: {},
    isTTY: false,
  });
  assert.equal(explicit.args.filter((arg) => arg === "--failure-output").length, 1);
  assert.ok(!explicit.args.includes("--status-level"));
});
