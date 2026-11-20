#!/usr/bin/env node

import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath, pathToFileURL } from "node:url";
import { gzipSync } from "node:zlib";

/**
 * 首屏入口 chunk 的 gzip 体积棘轮。
 *
 * 只锁入口 chunk：现有 chunkSizeWarningLimit 只 warning 不阻断，
 * artifacts:check 管的是 target/ + dist/ 磁盘占用，都与首屏体积无关；
 * 若只预算全量 JS 总量，把代码堆进入口 chunk 的退化会完全隐形。
 */
export const ENTRY_CHUNK_GZIP_BUDGET_KIB = 520;

const ENTRY_HTML_FILE = "index.html";

export function formatBytes(bytes) {
  if (bytes < 1024) {
    return `${bytes} B`;
  }

  const units = ["KiB", "MiB", "GiB", "TiB"];
  let value = bytes;
  let unit = "B";
  for (const nextUnit of units) {
    value /= 1024;
    unit = nextUnit;
    if (value < 1024) {
      break;
    }
  }
  return `${value.toFixed(1)} ${unit}`;
}

export function maxEntryChunkGzipBytes(env = process.env) {
  const rawValue =
    env.ASSETIWEAVE_ENTRY_CHUNK_GZIP_MAX_KIB ??
    String(ENTRY_CHUNK_GZIP_BUDGET_KIB);
  const maxKiB = Number(rawValue);
  if (!Number.isInteger(maxKiB) || maxKiB <= 0) {
    throw new Error(
      "ASSETIWEAVE_ENTRY_CHUNK_GZIP_MAX_KIB 必须是正整数（单位 KiB）",
    );
  }
  return maxKiB * 1024;
}

/**
 * 从构建产物的入口 HTML 解析主入口脚本的 src。
 * Vite 会为文件名加 hash，因此不能硬编码入口文件名。
 */
export function parseEntryScript(html) {
  const scriptTags = html.match(/<script\b[^>]*>/gi) ?? [];
  for (const tag of scriptTags) {
    if (!/type\s*=\s*["']?module["']?/i.test(tag)) continue;

    const srcMatch = tag.match(
      /\bsrc\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))/i,
    );
    const src = (srcMatch?.[1] ?? srcMatch?.[2] ?? srcMatch?.[3] ?? "").trim();
    if (!src) continue;
    // 外链脚本不是构建产物，跳过。
    if (
      /^(?:[a-z][a-z0-9+.-]*:)?\/\//i.test(src) ||
      /^[a-z][a-z0-9+.-]*:/i.test(src)
    )
      continue;

    return src;
  }
  return null;
}

function toDistRelativeFile(src) {
  const withoutQuery = src.split(/[?#]/, 1)[0].replace(/\\/g, "/");
  return withoutQuery.replace(/^[./]+/, "");
}

/**
 * 解析入口 HTML，读取入口脚本并按 gzip 计算体积。
 * 入口缺失或解析不到入口脚本一律抛错：静默放过等于没有门禁。
 */
export async function measureEntryChunk({ distDir }) {
  const htmlPath = path.join(distDir, ENTRY_HTML_FILE);
  let html;
  try {
    html = await fs.promises.readFile(htmlPath, "utf8");
  } catch (error) {
    if (error?.code === "ENOENT" || error?.code === "ENOTDIR") {
      throw new Error(
        `入口页面缺失：${htmlPath} 不存在，构建必须产出入口 HTML`,
      );
    }
    throw error;
  }

  const entrySrc = parseEntryScript(html);
  if (!entrySrc) {
    throw new Error(
      `无法解析出入口脚本：${htmlPath} 中没有找到 <script type="module" src="...">`,
    );
  }

  const entryFile = toDistRelativeFile(entrySrc);
  const entryPath = path.join(distDir, entryFile);
  const distPrefix = `${path.resolve(distDir)}${path.sep}`;
  if (!path.resolve(entryPath).startsWith(distPrefix)) {
    throw new Error(
      `入口脚本缺失：${entryPath} 不在构建产物目录 ${distDir} 内`,
    );
  }

  let entryBuffer;
  try {
    entryBuffer = await fs.promises.readFile(entryPath);
  } catch (error) {
    if (error?.code === "ENOENT" || error?.code === "EISDIR") {
      throw new Error(
        `入口脚本缺失：${entryPath} 不存在（入口 HTML 引用了 ${entrySrc}）`,
      );
    }
    throw error;
  }

  return {
    entryFile,
    entryPath,
    rawBytes: entryBuffer.length,
    gzipBytes: gzipSync(entryBuffer, { level: 9 }).length,
  };
}

export function assertEntryChunkBudget(measurement, budgetBytes) {
  if (measurement.gzipBytes > budgetBytes) {
    throw new Error(
      `入口 chunk gzip 体积超预算：${measurement.entryFile} 实际 ` +
        `${formatBytes(measurement.gzipBytes)}，上限 ${formatBytes(budgetBytes)}` +
        `（原始 ${formatBytes(measurement.rawBytes)}）`,
    );
  }
}

async function main() {
  const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
  const distDir = path.resolve(process.argv[2] ?? path.join(root, "dist"));
  try {
    const measurement = await measureEntryChunk({ distDir });
    const budgetBytes = maxEntryChunkGzipBytes();
    assertEntryChunkBudget(measurement, budgetBytes);
    console.log(
      `入口 chunk 体积校验通过：${measurement.entryFile} 原始 ` +
        `${formatBytes(measurement.rawBytes)} / gzip ${formatBytes(measurement.gzipBytes)}，` +
        `上限 ${formatBytes(budgetBytes)}`,
    );
  } catch (error) {
    console.error(error.message);
    process.exit(1);
  }
}

const isDirectExecution =
  process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href;

if (isDirectExecution) {
  main();
}
