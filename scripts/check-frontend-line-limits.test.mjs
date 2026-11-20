#!/usr/bin/env node

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { MAX_LINES, SOFT_LINE_LIMIT } from "./line-limits.mjs";

// 与后端口径统一：500 是关注线（只提示），1000 是硬上限（直接失败）。
assert.equal(SOFT_LINE_LIMIT, 500);
assert.equal(MAX_LINES, 1000);

const scriptPath = path.resolve("scripts/check-frontend-line-limits.mjs");
const fixtureRoot = fs.mkdtempSync(
  path.join(os.tmpdir(), "assetiweave-frontend-line-guard-"),
);
const baselinePath = path.join(
  fixtureRoot,
  "frontend-line-limits.baseline.json",
);

const writeSource = (relativePath, lineCount) => {
  const absolutePath = path.join(fixtureRoot, relativePath);
  fs.mkdirSync(path.dirname(absolutePath), { recursive: true });
  fs.writeFileSync(
    absolutePath,
    "export const line = 0;\n".repeat(lineCount),
  );
  return absolutePath;
};

const writeBaseline = (files) => {
  fs.writeFileSync(
    baselinePath,
    `${JSON.stringify({ schemaVersion: 1, files }, null, 2)}\n`,
  );
};

const runScript = () =>
  execFileSync(process.execPath, [scriptPath, fixtureRoot, baselinePath], {
    encoding: "utf8",
  });

const runScriptFailing = () => {
  try {
    execFileSync(process.execPath, [scriptPath, fixtureRoot, baselinePath], {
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
  assert.fail("expected frontend line limits guard to fail");
};

try {
  writeBaseline({});

  // 1. 普通业务文件：全部计数，无 notice、无失败。
  writeSource("frontend/src/app/App.tsx", 100);
  writeSource("frontend/src/services/api.ts", 200);

  const cleanOutput = runScript();
  assert.ok(cleanOutput.includes("frontend line limits passed"));
  assert.ok(cleanOutput.includes("2 production files"));
  assert.ok(cleanOutput.includes(`0 exceed ${MAX_LINES} lines`));
  assert.ok(!cleanOutput.includes("notice"));

  // 2. 500~1000 行：只输出 notice，退出码保持 0。
  writeSource("frontend/src/app/App.tsx", 951);
  writeSource("frontend/src/services/api.ts", 620);

  const softOutput = runScript();
  assert.ok(softOutput.includes("frontend line limits passed"));
  assert.ok(
    softOutput.includes("frontend line limits notice: 2 production file(s)"),
  );
  assert.ok(softOutput.includes("951 lines: frontend/src/app/App.tsx"));
  assert.ok(softOutput.includes("620 lines: frontend/src/services/api.ts"));

  // 3. 恰好等于硬上限：仍然通过（上限含等号）。
  writeSource("frontend/src/app/App.tsx", MAX_LINES);
  writeSource("frontend/src/services/api.ts", 100);

  const boundaryOutput = runScript();
  assert.ok(boundaryOutput.includes("frontend line limits passed"));
  assert.ok(
    boundaryOutput.includes(`${MAX_LINES} lines: frontend/src/app/App.tsx`),
  );

  // 4. 未登记文件越过硬上限一行：失败，并列出文件与行数。
  writeSource("frontend/src/services/api.ts", MAX_LINES + 1);

  const failure = runScriptFailing();
  assert.equal(failure.status, 1);
  assert.ok(
    failure.stderr.includes("1 production file(s) exceed"),
    failure.stderr,
  );
  assert.ok(
    failure.stderr.includes(
      `${MAX_LINES + 1} lines: frontend/src/services/api.ts`,
    ),
    failure.stderr,
  );
  assert.ok(!failure.stderr.includes("baseline"), failure.stderr);

  // 5. 基线棘轮：已登记文件以基线上限，持平或下降都通过。
  writeBaseline({ "frontend/src/services/api.ts": 1500 });
  writeSource("frontend/src/services/api.ts", 1500);

  const ratchetEqual = runScript();
  assert.ok(ratchetEqual.includes("frontend line limits passed"));
  assert.ok(ratchetEqual.includes("frontend line limits notice"));

  writeSource("frontend/src/services/api.ts", 1200);
  const ratchetShrank = runScript();
  assert.ok(ratchetShrank.includes("frontend line limits passed"));
  assert.ok(
    ratchetShrank.includes("1200 lines: frontend/src/services/api.ts"),
  );

  // 6. 已登记文件行数上涨：失败，并同时输出基线与实际值。
  writeSource("frontend/src/services/api.ts", 1501);

  const ratchetGrew = runScriptFailing();
  assert.equal(ratchetGrew.status, 1);
  assert.ok(
    ratchetGrew.stderr.includes(
      "1501 lines: frontend/src/services/api.ts (baseline 1500, actual 1501)",
    ),
    ratchetGrew.stderr,
  );

  // 7. 排除项：测试、类型声明、样式与静态手册注册数据都不计规模。
  writeSource("frontend/src/services/api.ts", 100);
  writeBaseline({});
  writeSource("frontend/src/app/example.test.ts", MAX_LINES + 500);
  writeSource("frontend/src/app/example.test.tsx", MAX_LINES + 500);
  writeSource("frontend/src/types/global.d.ts", MAX_LINES + 500);
  writeSource("frontend/src/styles/app.css", MAX_LINES + 500);
  writeSource("frontend/src/manuals/registry.ts", MAX_LINES + 500);

  const excludedOutput = runScript();
  assert.ok(excludedOutput.includes("frontend line limits passed"));
  assert.ok(excludedOutput.includes("2 production files"));
  for (const skipped of [
    "example.test.ts",
    "example.test.tsx",
    "global.d.ts",
    "app.css",
    "manuals/registry.ts",
  ]) {
    assert.ok(!excludedOutput.includes(skipped), skipped);
  }

  // 8. 基线缺失：配置错误，退出码 2。
  fs.rmSync(baselinePath);

  const missingBaseline = runScriptFailing();
  assert.equal(missingBaseline.status, 2);
  assert.ok(missingBaseline.stderr.includes("baseline not found"));

  // 9. 前端目录缺失：配置错误，退出码 2。
  writeBaseline({});
  fs.rmSync(path.join(fixtureRoot, "frontend"), {
    recursive: true,
    force: true,
  });

  const missingFrontend = runScriptFailing();
  assert.equal(missingFrontend.status, 2);
  assert.ok(missingFrontend.stderr.includes("frontend directory not found"));

  console.log("frontend line limits self-test passed");
} finally {
  fs.rmSync(fixtureRoot, { recursive: true, force: true });
}
