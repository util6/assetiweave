import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { mkdir, mkdtemp, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { gzipSync } from "node:zlib";

import {
  ENTRY_CHUNK_GZIP_BUDGET_KIB,
  assertEntryChunkBudget,
  maxEntryChunkGzipBytes,
  measureEntryChunk,
} from "./check-entry-chunk-budget.mjs";

const run = promisify(execFile);
const scriptPath = resolve(
  dirname(fileURLToPath(import.meta.url)),
  "check-entry-chunk-budget.mjs",
);

function entryHtml(entrySrc) {
  return [
    "<!doctype html>",
    '<html lang="zh-CN">',
    "  <head>",
    '    <meta charset="UTF-8" />',
    '    <script type="module" crossorigin src="' + entrySrc + '"></script>',
    '    <link rel="stylesheet" crossorigin href="/assets/index-abc123.css">',
    "  </head>",
    '  <body><div id="root"></div></body>',
    "</html>",
    "",
  ].join("\n");
}

/**
 * 生成几乎不可压缩的伪随机字节，保证 gzip 体积贴近原始体积，
 * 用于稳定构造「超预算」样本（全零字节会被 gzip 压缩到接近 0）。
 */
function incompressibleBytes(size, seed = 0x9e3779b9) {
  const buffer = Buffer.alloc(size);
  let state = seed >>> 0;
  for (let index = 0; index < size; index += 1) {
    state ^= (state << 13) >>> 0;
    state = state >>> 0;
    state ^= state >>> 17;
    state ^= (state << 5) >>> 0;
    state = state >>> 0;
    buffer[index] = (state >>> 16) & 0xff;
  }
  return buffer;
}

async function createDistFixture({
  html,
  entryName = "assets/index-abc123.js",
  entryBytes,
}) {
  const distDir = await mkdtemp(join(tmpdir(), "assetiweave-entry-chunk-"));
  await mkdir(join(dirname(join(distDir, entryName))), { recursive: true });
  if (entryBytes) {
    await writeFile(join(distDir, entryName), entryBytes);
  }
  if (html !== undefined) {
    await writeFile(join(distDir, "index.html"), html);
  }
  return distDir;
}

function gzipBytes(buffer) {
  return gzipSync(buffer, { level: 9 }).length;
}

test("从入口 HTML 解析入口脚本并按 gzip 计算体积", async () => {
  const entryBytes = Buffer.concat([
    Buffer.alloc(64, 0x61),
    incompressibleBytes(8 * 1024),
  ]);
  const distDir = await createDistFixture({
    html: entryHtml("/assets/index-abc123.js"),
    entryBytes,
  });

  const measurement = await measureEntryChunk({ distDir });

  assert.equal(measurement.entryFile, "assets/index-abc123.js");
  assert.equal(measurement.rawBytes, entryBytes.length);
  assert.equal(measurement.gzipBytes, gzipBytes(entryBytes));
});

test("入口 chunk gzip 体积低于上限时通过校验", async () => {
  const entryBytes = Buffer.alloc(1024 * 1024, 0x20);
  const distDir = await createDistFixture({
    html: entryHtml("/assets/index-abc123.js"),
    entryBytes,
  });

  const measurement = await measureEntryChunk({ distDir });

  assert.doesNotThrow(() => assertEntryChunkBudget(measurement, 520 * 1024));
});

test("入口 chunk gzip 体积超过上限时报错并输出实际值与上限", async () => {
  const entryBytes = incompressibleBytes(600 * 1024);
  const distDir = await createDistFixture({
    html: entryHtml("/assets/index-abc123.js"),
    entryBytes,
  });

  const measurement = await measureEntryChunk({ distDir });

  assert.throws(
    () => assertEntryChunkBudget(measurement, 520 * 1024),
    (error) => {
      assert.match(error.message, /入口 chunk/);
      assert.match(error.message, /实际 \d+\.\d KiB/);
      assert.match(error.message, /上限 520\.0 KiB/);
      return true;
    },
  );
});

test("入口 HTML 缺失时报错而不是静默通过", async () => {
  const distDir = await createDistFixture({ entryBytes: Buffer.alloc(16) });

  await assert.rejects(() => measureEntryChunk({ distDir }), /入口页面缺失/);
});

test("入口 HTML 中解析不到入口脚本时报错", async () => {
  const distDir = await createDistFixture({
    html: '<!doctype html><html><head><link rel="stylesheet" href="/assets/a.css"></head></html>',
    entryBytes: Buffer.alloc(16),
  });

  await assert.rejects(
    () => measureEntryChunk({ distDir }),
    /无法解析出入口脚本/,
  );
});

test("入口脚本文件缺失时报错", async () => {
  const distDir = await createDistFixture({
    html: entryHtml("/assets/index-missing.js"),
  });

  await assert.rejects(() => measureEntryChunk({ distDir }), /入口脚本缺失/);
});

test("默认预算锁定为 520 KiB gzip，并支持整数 KiB 覆盖", () => {
  assert.equal(ENTRY_CHUNK_GZIP_BUDGET_KIB, 520);
  assert.equal(maxEntryChunkGzipBytes({}), 520 * 1024);
  assert.equal(
    maxEntryChunkGzipBytes({ ASSETIWEAVE_ENTRY_CHUNK_GZIP_MAX_KIB: "1024" }),
    1024 * 1024,
  );
  assert.throws(
    () => maxEntryChunkGzipBytes({ ASSETIWEAVE_ENTRY_CHUNK_GZIP_MAX_KIB: "0" }),
    /正整数/,
  );
});

test("CLI 在达标时退出码为 0 并打印实际体积与上限", async () => {
  const entryBytes = Buffer.alloc(1024 * 1024, 0x20);
  const distDir = await createDistFixture({
    html: entryHtml("/assets/index-abc123.js"),
    entryBytes,
  });

  const { stdout } = await run(process.execPath, [scriptPath, distDir]);

  assert.match(stdout, /入口 chunk/);
  assert.match(stdout, /gzip/);
  assert.match(stdout, /上限 520\.0 KiB/);
});

test("CLI 在超限时退出码非零并打印实际体积与上限", async () => {
  const entryBytes = incompressibleBytes(600 * 1024);
  const distDir = await createDistFixture({
    html: entryHtml("/assets/index-abc123.js"),
    entryBytes,
  });

  await assert.rejects(
    () => run(process.execPath, [scriptPath, distDir]),
    (error) => {
      assert.equal(error.code, 1);
      assert.match(error.stderr, /超预算/);
      assert.match(error.stderr, /上限 520\.0 KiB/);
      return true;
    },
  );
});

test("CLI 在入口缺失时退出码非零", async () => {
  const distDir = await createDistFixture({ entryBytes: Buffer.alloc(16) });

  await assert.rejects(
    () => run(process.execPath, [scriptPath, distDir]),
    (error) => {
      assert.equal(error.code, 1);
      assert.match(error.stderr, /入口页面缺失/);
      return true;
    },
  );
});
