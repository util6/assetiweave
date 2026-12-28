#!/usr/bin/env node

import assert from "node:assert/strict";
import test from "node:test";
import { analyzeImpact } from "./change-impact.mjs";
import { resolveRustTestInvocation } from "./rust-test-entry.mjs";

test("rust:test runs full workspace in CI, with ASSETIWEAVE_ALLOW_FULL_CHECK=1, or with --full", () => {
  const ciResult = resolveRustTestInvocation({ argv: [], env: { CI: "true" } });
  assert.equal(ciResult.mode, "full");
  assert.equal(ciResult.command, "cargo");
  assert.deepEqual(ciResult.args, ["nextest", "run", "--workspace"]);

  const allowEnvResult = resolveRustTestInvocation({
    argv: [],
    env: { ASSETIWEAVE_ALLOW_FULL_CHECK: "1" },
  });
  assert.equal(allowEnvResult.mode, "full");
  assert.deepEqual(allowEnvResult.args, ["nextest", "run", "--workspace"]);

  const fullFlagResult = resolveRustTestInvocation({
    argv: ["--full"],
    env: {},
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
  });
  assert.equal(passthrough.mode, "passthrough");
  assert.deepEqual(passthrough.args, ["nextest", "run", "-p", "cli", "-E", "test(skill)"]);
});
