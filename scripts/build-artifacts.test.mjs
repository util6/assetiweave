import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { link, mkdir, mkdtemp, stat, utimes, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import {
  artifactUsage,
  artifactUsageBreakdown,
  assertWithinBudget,
  cleanArtifacts,
  maxArtifactBytes,
  pruneStaleArtifacts,
  runGuard,
} from "./build-artifacts.mjs";

const packageJson = JSON.parse(
  readFileSync(new URL("../package.json", import.meta.url), "utf8"),
);

test("artifactUsage totals target and dist without counting dependencies", async () => {
  const root = await mkdtemp(join(tmpdir(), "assetiweave-artifacts-"));
  await mkdir(join(root, "target", "debug"), { recursive: true });
  await mkdir(join(root, "dist"), { recursive: true });
  await mkdir(join(root, "node_modules"), { recursive: true });
  await writeFile(join(root, "target", "debug", "app"), Buffer.alloc(7));
  await writeFile(join(root, "dist", "index.js"), Buffer.alloc(5));
  await writeFile(join(root, "node_modules", "dependency"), Buffer.alloc(11));

  const targetFile = await stat(join(root, "target", "debug", "app"));
  const distFile = await stat(join(root, "dist", "index.js"));
  const allocatedSize = (info) =>
    typeof info.blocks === "number" ? info.blocks * 512 : info.size;

  assert.equal(
    await artifactUsage(root),
    allocatedSize(targetFile) + allocatedSize(distFile),
  );
});

test("assertWithinBudget rejects usage above the configured maximum with breakdown and remediation", async () => {
  assert.doesNotThrow(() => assertWithinBudget(12, 12));
  assert.throws(
    () => assertWithinBudget(13, 12, { "target/debug": 8, "target/release": 4, dist: 1 }),
    /exceed the 12 B budget.*pnpm artifacts:clean.*ASSETIWEAVE_BUILD_ARTIFACT_MAX_MB/s,
  );
  const root = await mkdtemp(join(tmpdir(), "assetiweave-artifacts-breakdown-"));
  await mkdir(join(root, "target", "debug"), { recursive: true });
  await mkdir(join(root, "target", "release"), { recursive: true });
  await mkdir(join(root, "dist"), { recursive: true });
  await writeFile(join(root, "target", "debug", "a"), Buffer.alloc(10));
  await writeFile(join(root, "target", "release", "b"), Buffer.alloc(20));
  await writeFile(join(root, "dist", "c"), Buffer.alloc(30));
  const breakdown = await artifactUsageBreakdown(root);
  assert.ok(breakdown["target/debug"] > 0);
  assert.ok(breakdown["target/release"] > 0);
  assert.ok(breakdown.dist > 0);
});

test("artifactUsage counts hard-linked build files once", async () => {
  const root = await mkdtemp(join(tmpdir(), "assetiweave-artifacts-"));
  await mkdir(join(root, "target"), { recursive: true });
  await mkdir(join(root, "dist"), { recursive: true });
  const targetFile = join(root, "target", "shared-binary");
  await writeFile(targetFile, Buffer.alloc(7));
  await link(targetFile, join(root, "dist", "shared-binary"));

  const info = await stat(targetFile);
  const expected = typeof info.blocks === "number" ? info.blocks * 512 : info.size;
  assert.equal(await artifactUsage(root), expected);
});

test("maxArtifactBytes accepts a positive MiB override", () => {
  assert.equal(maxArtifactBytes({ ASSETIWEAVE_BUILD_ARTIFACT_MAX_MB: "128" }), 128 * 1024 * 1024);
  assert.throws(
    () => maxArtifactBytes({ ASSETIWEAVE_BUILD_ARTIFACT_MAX_MB: "0" }),
    /positive number/,
  );
});

test("cleanArtifacts removes generated roots and preserves dependencies", async () => {
  const root = await mkdtemp(join(tmpdir(), "assetiweave-artifacts-"));
  await mkdir(join(root, "target"), { recursive: true });
  await mkdir(join(root, "dist"), { recursive: true });
  await mkdir(join(root, "node_modules"), { recursive: true });

  await cleanArtifacts(root);

  await assert.rejects(stat(join(root, "target")), { code: "ENOENT" });
  await assert.rejects(stat(join(root, "dist")), { code: "ENOENT" });
  assert.equal((await stat(join(root, "node_modules"))).isDirectory(), true);
});

test("pruneStaleArtifacts prunes stale incremental sessions and dist while preserving build/deps and node_modules", async () => {
  const root = await mkdtemp(join(tmpdir(), "assetiweave-artifacts-prune-"));
  const staleSessionDir = join(root, "target", "debug", "incremental", "stale-session");
  const activeSessionDir = join(root, "target", "debug", "incremental", "active-session");
  const buildOutDir = join(root, "target", "debug", "build", "libsqlite3-sys-test", "out");
  const depsDir = join(root, "target", "debug", "deps");
  await mkdir(staleSessionDir, { recursive: true });
  await mkdir(activeSessionDir, { recursive: true });
  await mkdir(buildOutDir, { recursive: true });
  await mkdir(depsDir, { recursive: true });
  await mkdir(join(root, "dist"), { recursive: true });
  await mkdir(join(root, "node_modules"), { recursive: true });

  const staleIncrementalFile = join(staleSessionDir, "old.bin");
  const activeIncrementalFile = join(activeSessionDir, "fresh.bin");
  const buildOutBindgen = join(buildOutDir, "bindgen.rs");
  const depsFile = join(depsDir, "old.rlib");
  const staleDistFile = join(root, "dist", "old.js");
  const staleDepFile = join(root, "node_modules", "dep.js");

  await writeFile(staleIncrementalFile, Buffer.alloc(16));
  await writeFile(activeIncrementalFile, Buffer.alloc(16));
  await writeFile(buildOutBindgen, Buffer.alloc(32));
  await writeFile(depsFile, Buffer.alloc(24));
  await writeFile(staleDistFile, Buffer.alloc(8));
  await writeFile(staleDepFile, Buffer.alloc(32));

  const nowMs = 1_700_000_000_000;
  const maxAgeMs = 7 * 24 * 60 * 60 * 1000;
  const oldDate = new Date(nowMs - maxAgeMs - 60_000);
  const freshDate = new Date(nowMs - 60_000);

  await utimes(staleIncrementalFile, oldDate, oldDate);
  await utimes(buildOutBindgen, oldDate, oldDate);
  await utimes(depsFile, oldDate, oldDate);
  await utimes(staleDistFile, oldDate, oldDate);
  await utimes(staleDepFile, oldDate, oldDate);
  await utimes(activeIncrementalFile, freshDate, freshDate);

  const result = await pruneStaleArtifacts(root, { maxAgeMs, nowMs });

  assert.equal(result.removedFiles, 2);
  assert.ok(result.removedBytes > 0);
  await assert.rejects(stat(staleSessionDir), { code: "ENOENT" });
  await assert.rejects(stat(staleDistFile), { code: "ENOENT" });
  assert.equal((await stat(activeIncrementalFile)).isFile(), true);
  assert.equal((await stat(buildOutBindgen)).isFile(), true);
  assert.equal((await stat(depsFile)).isFile(), true);
  assert.equal((await stat(staleDepFile)).isFile(), true);
  assert.equal((await stat(join(root, "dist"))).isDirectory(), true);
});

test("pretauri:dev ensures Tauri resources without synchronously scanning build artifacts", () => {
  const script = packageJson.scripts["pretauri:dev"];
  assert.match(script, /node scripts\/ensure-tauri-resources\.mjs/);
  assert.doesNotMatch(script, /artifacts:guard/);
});

test("explicit build gates keep the artifact budget guard", () => {
  for (const hook of ["prebuild", "preengine:build", "precli:build", "precli:test"]) {
    assert.match(
      packageJson.scripts[hook],
      /pnpm artifacts:guard/,
      `${hook} must keep the explicit artifacts:guard budget gate`,
    );
  }
});

test("runGuard prunes stale incremental sessions without deleting active target when over budget", async () => {
  const root = await mkdtemp(join(tmpdir(), "assetiweave-artifacts-guard-"));
  const staleSessionDir = join(root, "target", "debug", "incremental", "stale-session");
  await mkdir(staleSessionDir, { recursive: true });
  const staleFile = join(staleSessionDir, "old.bin");
  const activeFile = join(root, "target", "debug", "active.bin");
  await writeFile(staleFile, Buffer.alloc(64));
  await writeFile(activeFile, Buffer.alloc(2 * 1024 * 1024));

  const nowMs = 1_700_000_000_000;
  const maxAgeMs = 7 * 24 * 60 * 60 * 1000;
  const oldDate = new Date(nowMs - maxAgeMs - 60_000);
  const freshDate = new Date(nowMs - 60_000);
  await utimes(staleFile, oldDate, oldDate);
  await utimes(activeFile, freshDate, freshDate);

  const logs = [];
  const warns = [];
  const outcome = await runGuard(root, {
    env: { ASSETIWEAVE_BUILD_ARTIFACT_MAX_MB: "1" },
    maxAgeMs,
    nowMs,
    log: (msg) => logs.push(msg),
    warn: (msg) => warns.push(msg),
  });

  assert.equal(outcome.pruned.removedFiles, 1);
  assert.ok(outcome.afterUsage > outcome.maximum);
  assert.equal((await stat(activeFile)).isFile(), true);
  await assert.rejects(stat(staleSessionDir), { code: "ENOENT" });
  assert.equal(logs.length, 1);
  assert.equal(warns.length, 1);
});
