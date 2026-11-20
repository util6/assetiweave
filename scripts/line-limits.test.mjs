#!/usr/bin/env node

import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import {
  countLines,
  MAX_LINES,
  scanLineLimits,
  SOFT_LINE_LIMIT,
} from "./line-limits.mjs";

// 统一口径：500 是关注线（只提示），1000 是硬上限（直接失败）。
assert.equal(SOFT_LINE_LIMIT, 500);
assert.equal(MAX_LINES, 1000);

// 行数统计以「换行符结尾不加行」为准，兼容 CRLF 与缺失尾部换行。
assert.equal(countLines(""), 0);
assert.equal(countLines("pub fn foo() {}\n".repeat(500)), 500);
assert.equal(countLines("pub fn foo() {}\r\n".repeat(500)), 500);
assert.equal(countLines("pub fn foo() {}\n".repeat(500).slice(0, -1)), 500);
assert.equal(countLines("pub fn foo() {}\n".repeat(501)), 501);

const fixtureRoot = fs.mkdtempSync(
  path.join(os.tmpdir(), "assetiweave-line-limits-"),
);

const writeFile = (relativePath, lineCount) => {
  const absolutePath = path.join(fixtureRoot, relativePath);
  fs.mkdirSync(path.dirname(absolutePath), { recursive: true });
  fs.writeFileSync(absolutePath, "line\n".repeat(lineCount));
  return absolutePath;
};

const collectMarkdownFiles = (directory) => {
  if (!fs.existsSync(directory)) return [];
  return fs
    .readdirSync(directory, { withFileTypes: true })
    .flatMap((entry) => {
      const entryPath = path.join(directory, entry.name);
      return entry.isDirectory()
        ? collectMarkdownFiles(entryPath)
        : entry.name.endsWith(".md")
          ? [entryPath]
          : [];
    });
};

try {
  // 多扫描根：两个根目录的业务文件都要被统计。
  writeFile("docs/a.md", 10);
  writeFile("notes/nested/b.md", 20);

  const multiRoot = scanLineLimits({
    root: fixtureRoot,
    scanRoots: [path.join(fixtureRoot, "docs"), path.join(fixtureRoot, "notes")],
    collectFiles: collectMarkdownFiles,
  });

  assert.equal(multiRoot.scannedCount, 2);
  assert.deepEqual(multiRoot.overLimit, []);
  assert.deepEqual(multiRoot.overSoftLimit, []);

  // 硬上限边界：恰好 1000 行通过；1001 行失败并带出文件与行数。
  writeFile("docs/exact.md", MAX_LINES);
  const boundary = scanLineLimits({
    root: fixtureRoot,
    scanRoots: [path.join(fixtureRoot, "docs")],
    collectFiles: collectMarkdownFiles,
  });
  assert.deepEqual(
    boundary.overSoftLimit.map((item) => [item.file, item.lineCount]),
    [["docs/exact.md", MAX_LINES]],
  );

  writeFile("docs/exceed.md", MAX_LINES + 1);
  const exceeded = scanLineLimits({
    root: fixtureRoot,
    scanRoots: [path.join(fixtureRoot, "docs")],
    collectFiles: collectMarkdownFiles,
  });
  assert.deepEqual(
    exceeded.overLimit.map((item) => [item.file, item.lineCount, item.limit]),
    [["docs/exceed.md", MAX_LINES + 1, MAX_LINES]],
  );
  assert.ok(!exceeded.overSoftLimit.some((item) => item.file === "docs/exceed.md"));
  fs.rmSync(path.join(fixtureRoot, "docs/exceed.md"));

  // 排除回调：被排除的文件既不计数也不参与行限判断。
  writeFile("docs/skip.md", MAX_LINES + 10);
  const excluded = scanLineLimits({
    root: fixtureRoot,
    scanRoots: [path.join(fixtureRoot, "docs")],
    collectFiles: collectMarkdownFiles,
    isExcluded: (file) => path.basename(file) === "skip.md",
  });
  assert.equal(excluded.scannedCount, 2);
  assert.deepEqual(excluded.overLimit, []);
  fs.rmSync(path.join(fixtureRoot, "docs/skip.md"));

  // 基线棘轮：已登记文件以当前行数为硬上限，只允许持平或下降。
  const baseline = { "docs/exact.md": MAX_LINES };
  const ratchetEqual = scanLineLimits({
    root: fixtureRoot,
    scanRoots: [path.join(fixtureRoot, "docs")],
    collectFiles: collectMarkdownFiles,
    baseline,
  });
  assert.deepEqual(ratchetEqual.overLimit, []);

  writeFile("docs/exact.md", MAX_LINES + 5);
  const ratchetGrew = scanLineLimits({
    root: fixtureRoot,
    scanRoots: [path.join(fixtureRoot, "docs")],
    collectFiles: collectMarkdownFiles,
    baseline,
  });
  assert.deepEqual(
    ratchetGrew.overLimit.map((item) => [item.file, item.lineCount, item.baseline]),
    [["docs/exact.md", MAX_LINES + 5, MAX_LINES]],
  );

  writeFile("docs/exact.md", 700);
  const ratchetShrank = scanLineLimits({
    root: fixtureRoot,
    scanRoots: [path.join(fixtureRoot, "docs")],
    collectFiles: collectMarkdownFiles,
    baseline,
  });
  assert.deepEqual(ratchetShrank.overLimit, []);
  assert.deepEqual(
    ratchetShrank.overSoftLimit.map((item) => [item.file, item.lineCount]),
    [["docs/exact.md", 700]],
  );

  // 未登记文件超过硬限时不会被基线放过。
  writeFile("notes/nested/c.md", MAX_LINES + 1);
  const unregistered = scanLineLimits({
    root: fixtureRoot,
    scanRoots: [path.join(fixtureRoot, "notes")],
    collectFiles: collectMarkdownFiles,
    baseline,
  });
  assert.deepEqual(
    unregistered.overLimit.map((item) => [item.file, item.lineCount, item.baseline]),
    [["notes/nested/c.md", MAX_LINES + 1, undefined]],
  );

  console.log("line limits shared tool self-test passed");
} finally {
  fs.rmSync(fixtureRoot, { recursive: true, force: true });
}
