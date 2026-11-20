#!/usr/bin/env node

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test, { after } from "node:test";
import { fileURLToPath } from "node:url";

const scriptPath = fileURLToPath(
  new URL("./check-private-task-events.mjs", import.meta.url),
);
const repoRoot = path.resolve(path.dirname(scriptPath), "..");

const fixtures = fs.mkdtempSync(
  path.join(os.tmpdir(), "assetiweave-private-task-events-"),
);

/**
 * 构造一个最小仓库骨架：desktop/src 下放 Rust 源码，scripts 下放基线 JSON。
 */
function makeFixture({ name, source, events }) {
  const root = path.join(fixtures, name);
  fs.mkdirSync(path.join(root, "desktop/src/adapters"), { recursive: true });
  fs.mkdirSync(path.join(root, "scripts"), { recursive: true });
  fs.writeFileSync(
    path.join(root, "desktop/src/adapters/tasks.rs"),
    source,
    "utf8",
  );
  const baselinePath = path.join(root, "scripts/baseline.json");
  fs.writeFileSync(
    baselinePath,
    `${JSON.stringify({ events }, null, 2)}\n`,
    "utf8",
  );
  return { root, baselinePath };
}

function runGuard({ root, baselinePath, args = [] }) {
  const result = spawnSync(
    process.execPath,
    [scriptPath, "--baseline", baselinePath, ...args, root],
    { encoding: "utf8" },
  );
  return {
    status: result.status,
    stdout: result.stdout ?? "",
    stderr: result.stderr ?? "",
  };
}

test("新增第 13 个白名单外事件名时失败，并输出事件名与命中位置", () => {
  const fixture = makeFixture({
    name: "unknown-name",
    source: [
      "pub(crate) const A: &str = \"alpha-task-updated\";",
      "pub fn emit(app: &AppHandle) {",
      "    let _ = app.emit(\"beta-task-updated\", ());",
      "}",
      "",
    ].join("\n"),
    events: { "alpha-task-updated": 1 },
  });

  const { status, stderr } = runGuard(fixture);
  assert.equal(status, 1);
  assert.match(stderr, /beta-task-updated/);
  assert.match(stderr, /desktop\/src\/adapters\/tasks\.rs:3:/);
  assert.doesNotMatch(stderr, /alpha-task-updated/);
});

test("存量事件名出现次数高于基线时失败", () => {
  const fixture = makeFixture({
    name: "count-growth",
    source: [
      "pub fn emit(app: &AppHandle) {",
      "    let _ = app.emit(\"alpha-task-updated\", ());",
      "    let _ = app.emit(\"alpha-task-updated\", ());",
      "}",
      "",
    ].join("\n"),
    events: { "alpha-task-updated": 1 },
  });

  const { status, stderr } = runGuard(fixture);
  assert.equal(status, 1);
  assert.match(stderr, /alpha-task-updated/);
  assert.match(stderr, /实际 2 处 > 基线上限 1 处/);
  assert.match(stderr, /desktop\/src\/adapters\/tasks\.rs:2:/);
});

test("基线收紧后仍可通过，并打印受管通道数", () => {
  const fixture = makeFixture({
    name: "tightened-baseline",
    source: [
      "pub fn emit(app: &AppHandle) {",
      "    let _ = app.emit(\"alpha-task-updated\", ());",
      "}",
      "",
    ].join("\n"),
    // 实际只剩 1 处，基线已收紧到 1；收紧方向永远放行。
    events: { "alpha-task-updated": 1, "legacy-gone-task-updated": 0 },
  });

  const { status, stdout } = runGuard(fixture);
  assert.equal(status, 0);
  assert.match(stdout, /受管通道 1 个/);
});

test("常量定义形态的私有通道与内联 emit 字面量同等命中", () => {
  const fixture = makeFixture({
    name: "const-and-inline",
    source: [
      "pub(crate) const AI_EVENT: &str = \"ai-execution://task-updated\";",
      "pub fn emit(app: &AppHandle) {",
      "    let _ = app.emit(AI_EVENT, ());",
      "    let _ = app.emit(\"ai-execution://task-updated\", ());",
      "    // 注释里的 \"commented-task-updated\" 不算命中。",
      "    let _ = app.emit(\"task-updated\", ());",
      "}",
      "",
    ].join("\n"),
    events: { "ai-execution://task-updated": 2 },
  });

  const { status, stdout, stderr } = runGuard(fixture);
  assert.equal(status, 0, stderr);
  // 统一通道既不计入受管数，也不因后缀不匹配被漏掉。
  assert.match(stdout, /受管通道 1 个/);
  assert.match(stdout, /2 处/);

  const raised = makeFixture({
    name: "const-count-growth",
    source: [
      "pub(crate) const AI_EVENT: &str = \"ai-execution://task-updated\";",
      "pub fn emit(app: &AppHandle) {",
      "    let _ = app.emit(AI_EVENT, ());",
      "}",
      "",
    ].join("\n"),
    events: { "ai-execution://task-updated": 0 },
  });

  const failure = runGuard(raised);
  assert.equal(failure.status, 1);
  assert.match(failure.stderr, /ai-execution:\/\/task-updated/);
});

test("--update 只准收紧基线，拒绝把次数抬高", () => {
  const fixture = makeFixture({
    name: "update-tighten",
    source: [
      "pub fn emit(app: &AppHandle) {",
      "    let _ = app.emit(\"alpha-task-updated\", ());",
      "}",
      "",
    ].join("\n"),
    events: { "alpha-task-updated": 3 },
  });

  const tightened = runGuard({ ...fixture, args: ["--update"] });
  assert.equal(tightened.status, 0, tightened.stderr);
  const afterTighten = JSON.parse(fs.readFileSync(fixture.baselinePath, "utf8"));
  assert.equal(afterTighten.events["alpha-task-updated"], 1);

  const grown = makeFixture({
    name: "update-reject-growth",
    source: [
      "pub fn emit(app: &AppHandle) {",
      "    let _ = app.emit(\"alpha-task-updated\", ());",
      "    let _ = app.emit(\"alpha-task-updated\", ());",
      "}",
      "",
    ].join("\n"),
    events: { "alpha-task-updated": 1 },
  });

  const rejected = runGuard({ ...grown, args: ["--update"] });
  assert.equal(rejected.status, 1);
  assert.match(rejected.stderr, /只准收紧/);
  const unchanged = JSON.parse(fs.readFileSync(grown.baselinePath, "utf8"));
  assert.equal(unchanged.events["alpha-task-updated"], 1);
});

test("真实仓库存量 12 个私有通道全部处于受管范围", () => {
  const result = spawnSync(process.execPath, [scriptPath, repoRoot], {
    encoding: "utf8",
  });
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /受管通道 12 个/);

  const baseline = JSON.parse(
    fs.readFileSync(
      path.join(repoRoot, "scripts/private-task-events-baseline.json"),
      "utf8",
    ),
  );
  const names = Object.keys(baseline.events);
  assert.equal(names.length, 12);
  assert.ok(names.includes("ai-execution://task-updated"));
});

after(() => {
  fs.rmSync(fixtures, { recursive: true, force: true });
});
