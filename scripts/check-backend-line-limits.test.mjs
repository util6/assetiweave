#!/usr/bin/env node

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { MAX_LINES, SOFT_LINE_LIMIT } from "./line-limits.mjs";

// 规模门禁的语义：500 是关注线（只提示），1000 是硬上限（直接失败）。
assert.equal(SOFT_LINE_LIMIT, 500);
assert.equal(MAX_LINES, 1000);

const scriptPath = path.resolve("scripts/check-backend-line-limits.mjs");
const fixtureRoot = fs.mkdtempSync(path.join(os.tmpdir(), "assetiweave-line-guard-"));

const writeSource = (relativePath, lineCount) => {
  const absolutePath = path.join(fixtureRoot, relativePath);
  fs.mkdirSync(path.dirname(absolutePath), { recursive: true });
  fs.writeFileSync(absolutePath, "pub fn foo() {}\n".repeat(lineCount));
  return absolutePath;
};

const runScript = () =>
  execFileSync(process.execPath, [scriptPath, fixtureRoot], {
    encoding: "utf8",
  });

const runScriptFailing = () => {
  try {
    execFileSync(process.execPath, [scriptPath, fixtureRoot], {
      encoding: "utf8",
      stdio: "pipe",
    });
  } catch (err) {
    return {
      status: err.status,
      stdout: err.stdout?.toString() ?? "",
      stderr: err.stderr?.toString() ?? "",
    };
  }
  assert.fail("expected backend line limits guard to fail");
};

try {
  // 1. 四个扫描根都要纳入统计：asset_core、agent_engine、desktop、cli。
  writeSource("backend/asset_core/src/lib.rs", 100);
  writeSource("backend/agent_engine/src/lib.rs", 100);
  writeSource("desktop/src/lib.rs", 100);
  writeSource("backend/cli/src/main.rs", 100);

  const multiRootOutput = runScript();
  assert.ok(multiRootOutput.includes("backend line limits passed"));
  assert.ok(multiRootOutput.includes("4 production files"));
  assert.ok(multiRootOutput.includes(`0 exceed ${MAX_LINES} lines`));
  assert.ok(!multiRootOutput.includes("notice"));

  // 2. desktop 与 cli 落在关注线区间：只打 notice 且退出码为 0。
  writeSource("desktop/src/lib.rs", 951);
  writeSource("backend/cli/src/main.rs", 620);

  const softOutput = runScript();
  assert.ok(softOutput.includes("backend line limits passed"));
  assert.ok(softOutput.includes("backend line limits notice: 2 production file(s)"));
  assert.ok(softOutput.includes("951 lines: desktop/src/lib.rs"));
  assert.ok(softOutput.includes("620 lines: backend/cli/src/main.rs"));

  // 3. 恰好等于硬上限：仍然通过（上限是 1000，不是 999）。
  writeSource("desktop/src/lib.rs", MAX_LINES);

  const boundaryOutput = runScript();
  assert.ok(boundaryOutput.includes("backend line limits passed"));
  assert.ok(boundaryOutput.includes(`${MAX_LINES} lines: desktop/src/lib.rs`));

  // 4. cli 越过硬上限一行：直接失败，并列出路径与行数。
  writeSource("backend/cli/src/main.rs", MAX_LINES + 1);

  const failure = runScriptFailing();
  assert.equal(failure.status, 1);
  assert.ok(failure.stderr.includes(`1 production file(s) exceed ${MAX_LINES} lines`));
  assert.ok(failure.stderr.includes(`${MAX_LINES + 1} lines: backend/cli/src/main.rs`));

  // 5. 测试文件不计入规模，哪怕远超硬上限；父模块显式 #[cfg(test)] 挂载才算测试文件。
  writeSource("backend/cli/src/main.rs", 100);
  fs.writeFileSync(
    path.join(fixtureRoot, "desktop/src/lib.rs"),
    'pub fn foo() {}\n#[cfg(test)]\n#[path = "lib_tests.rs"]\nmod tests;\n',
  );
  writeSource("desktop/src/lib_tests.rs", 2000);

  const testPassOutput = runScript();
  assert.ok(testPassOutput.includes("backend line limits passed"));
  assert.ok(testPassOutput.includes("4 production files"));
  assert.ok(!testPassOutput.includes("lib_tests.rs"));

  // 6. 遗留布局回退：四个新根都不存在时，仍扫描 src-tauri/src/backend。
  fs.rmSync(path.join(fixtureRoot, "backend"), { recursive: true, force: true });
  fs.rmSync(path.join(fixtureRoot, "desktop"), { recursive: true, force: true });
  writeSource("src-tauri/src/backend/domain/legacy.rs", 120);

  const legacyOutput = runScript();
  assert.ok(legacyOutput.includes("backend line limits passed"));
  assert.ok(legacyOutput.includes("1 production files"));
  assert.ok(!legacyOutput.includes("notice"));

  // 7. 新旧根都缺席：配置错误，退出码 2。
  fs.rmSync(path.join(fixtureRoot, "src-tauri"), { recursive: true, force: true });

  const missing = runScriptFailing();
  assert.equal(missing.status, 2);
  assert.ok(missing.stderr.includes("backend directory not found"));

  console.log("backend line limits self-test passed");
} finally {
  fs.rmSync(fixtureRoot, { recursive: true, force: true });
}
