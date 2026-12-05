#!/usr/bin/env node

import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { isExplicitlyTestOnlyRustFile, walkRustFiles } from "./rust-test-files.mjs";

/**
 * ADR-0017 的唯一合法后台任务事件出口。它不属于私有通道，永远豁免。
 */
export const UNIFIED_TASK_EVENT = "task-updated";

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));

export const DEFAULT_BASELINE_PATH = path.join(
  SCRIPT_DIR,
  "private-task-events-baseline.json",
);

const PRIVATE_EVENT_MARKER = "task-updated";

function lineStartsOf(source) {
  const starts = [0];
  for (let index = 0; index < source.length; index += 1) {
    if (source[index] === "\n") starts.push(index + 1);
  }
  return starts;
}

function positionOf(lineStarts, index) {
  let low = 0;
  let high = lineStarts.length - 1;
  while (low < high) {
    const middle = Math.ceil((low + high) / 2);
    if (lineStarts[middle] <= index) low = middle;
    else high = middle - 1;
  }
  return { line: low + 1, column: index - lineStarts[low] + 1 };
}

function skipLineComment(source, index) {
  let cursor = index;
  while (cursor < source.length && source[cursor] !== "\n") cursor += 1;
  return cursor;
}

function skipBlockComment(source, index) {
  let cursor = index + 2;
  let depth = 1;
  while (cursor < source.length && depth > 0) {
    if (source.startsWith("/*", cursor)) {
      depth += 1;
      cursor += 2;
    } else if (source.startsWith("*/", cursor)) {
      depth -= 1;
      cursor += 2;
    } else cursor += 1;
  }
  return cursor;
}

/**
 * 识别 r"..." / r#"..."# / br#"..."# 形态的原始字符串。
 * 前缀前必须是边界字符，避免把标识符里的 r 误判为原始字符串前缀。
 */
function matchRawString(source, index) {
  let cursor = index;
  if (source.startsWith("br", index)) cursor += 2;
  else if (source[index] === "r") cursor += 1;
  else return null;

  const previous = index === 0 ? "" : source[index - 1];
  if (/[A-Za-z0-9_]/.test(previous)) return null;

  let hashes = 0;
  while (source[cursor] === "#") {
    hashes += 1;
    cursor += 1;
  }
  if (source[cursor] !== '"') return null;

  const contentStart = cursor + 1;
  const terminator = `"${"#".repeat(hashes)}`;
  const closeIndex = source.indexOf(terminator, contentStart);
  if (closeIndex < 0) {
    return { value: source.slice(contentStart), end: source.length };
  }
  return {
    value: source.slice(contentStart, closeIndex),
    end: closeIndex + terminator.length,
  };
}

function matchStringLiteral(source, index) {
  let cursor = index + 1;
  let value = "";
  while (cursor < source.length) {
    const char = source[cursor];
    if (char === "\\") {
      value += source.slice(cursor, cursor + 2);
      cursor += 2;
      continue;
    }
    if (char === '"') return { value, end: cursor + 1 };
    value += char;
    cursor += 1;
  }
  return { value, end: source.length };
}

function matchCharLiteral(source, index) {
  const literal = /^'(?:\\u\{[0-9a-fA-F]+\}|\\.|[^'\\])'/.exec(
    source.slice(index, index + 16),
  );
  return literal ? literal[0].length : 0;
}

/**
 * 扫描 Rust 源码中的字符串字面量（含常量定义处），并给出精确行列位置。
 * 注释与字符字面量被跳过，避免注释里的示例文字被判为通道。
 */
export function scanRustStringLiterals(source) {
  const lineStarts = lineStartsOf(source);
  const literals = [];
  let index = 0;

  while (index < source.length) {
    if (source.startsWith("//", index)) {
      index = skipLineComment(source, index);
      continue;
    }
    if (source.startsWith("/*", index)) {
      index = skipBlockComment(source, index);
      continue;
    }

    const raw = matchRawString(source, index);
    if (raw) {
      literals.push({
        value: raw.value,
        ...positionOf(lineStarts, index),
      });
      index = raw.end;
      continue;
    }

    if (source[index] === '"') {
      const literal = matchStringLiteral(source, index);
      literals.push({
        value: literal.value,
        ...positionOf(lineStarts, index),
      });
      index = literal.end;
      continue;
    }

    const charLiteralLength = matchCharLiteral(source, index);
    if (charLiteralLength > 0) {
      index += charLiteralLength;
      continue;
    }

    index += 1;
  }

  return literals;
}

/**
 * 私有任务事件判定：统一出口 task-updated 豁免，其余任何带 task-updated
 * 标记的字面量都是私有轨道。按整串包含判定而不是 `-task-updated` 后缀，
 * 因为 `ai-execution://task-updated` 合法存在且必须受管。
 */
export function isPrivateTaskEventName(value) {
  return value !== UNIFIED_TASK_EVENT && value.includes(PRIVATE_EVENT_MARKER);
}

function resolveDesktopSourceDir(root) {
  const rootDir = path.resolve(root);
  const candidates = [
    path.join(rootDir, "desktop/src"),
    path.join(rootDir, "src-tauri/src"),
  ];
  const found = candidates.find((dir) => fs.existsSync(dir));
  if (!found) {
    throw new Error(
      `未找到桌面宿主 Rust 源码目录，期望其中之一存在：${candidates
        .map((dir) => path.relative(rootDir, dir))
        .join("、")}`,
    );
  }
  return { rootDir, sourceDir: found };
}

/**
 * 收集桌面宿主源码里的私有任务事件通道，返回 名称 -> 命中位置列表。
 */
export function collectPrivateTaskEvents(root) {
  const { rootDir, sourceDir } = resolveDesktopSourceDir(root);
  // 只排除被 #[cfg(test)] 显式挂载的独立测试文件；生产文件里的字面量一律受管，
  // 因此不存在“把新通道写进测试模块就绕过棘轮”的逃逸口。
  const files = walkRustFiles(sourceDir).filter(
    (file) => !isExplicitlyTestOnlyRustFile(file),
  );
  const channels = new Map();

  for (const file of files) {
    const relativePath = path.relative(rootDir, file).split(path.sep).join("/");
    const source = fs.readFileSync(file, "utf8");
    for (const literal of scanRustStringLiterals(source)) {
      if (!isPrivateTaskEventName(literal.value)) continue;
      const occurrences = channels.get(literal.value) ?? [];
      occurrences.push({
        file: relativePath,
        line: literal.line,
        column: literal.column,
      });
      channels.set(literal.value, occurrences);
    }
  }

  return {
    sourceDir: path.relative(rootDir, sourceDir).split(path.sep).join("/"),
    fileCount: files.length,
    channels,
  };
}

function readBaseline(baselinePath) {
  let parsed;
  try {
    parsed = JSON.parse(fs.readFileSync(baselinePath, "utf8"));
  } catch (error) {
    throw new Error(`无法读取私有任务事件基线 ${baselinePath}：${error.message}`);
  }
  if (!parsed || typeof parsed.events !== "object" || parsed.events === null) {
    throw new Error(
      `私有任务事件基线格式错误 ${baselinePath}：缺少 events 映射`,
    );
  }
  return parsed;
}

export function checkPrivateTaskEvents({ root, baselinePath }) {
  const baseline = readBaseline(baselinePath);
  const { sourceDir, fileCount, channels } = collectPrivateTaskEvents(root);

  const unknown = [];
  const exceeded = [];
  let literalCount = 0;

  for (const [name, occurrences] of channels) {
    literalCount += occurrences.length;
    if (!Object.hasOwn(baseline.events, name)) {
      unknown.push({ name, occurrences });
      continue;
    }
    const ceiling = baseline.events[name];
    if (occurrences.length > ceiling) {
      exceeded.push({ name, ceiling, occurrences });
    }
  }

  const tightenCandidates = Object.keys(baseline.events).filter((name) => {
    const ceiling = baseline.events[name];
    return ceiling > (channels.get(name)?.length ?? 0);
  });

  return {
    baseline,
    baselinePath,
    sourceDir,
    fileCount,
    channels,
    literalCount,
    unknown,
    exceeded,
    tightenCandidates,
  };
}

function formatLocation(occurrence) {
  return `${occurrence.file}:${occurrence.line}:${occurrence.column}`;
}

function reportViolations({ unknown, exceeded }) {
  if (unknown.length > 0) {
    console.error(
      `私有任务事件棘轮失败：发现 ${unknown.length} 个白名单外的私有任务事件名（ADR-0017 禁止私造事件轨道）`,
    );
    for (const { name, occurrences } of unknown) {
      console.error(`  ${name}`);
      for (const occurrence of occurrences) {
        console.error(`    ${formatLocation(occurrence)}`);
      }
    }
  }

  if (exceeded.length > 0) {
    console.error(
      `私有任务事件棘轮失败：存量事件字面量次数高于基线（基线只准收紧，不准回涨）`,
    );
    for (const { name, ceiling, occurrences } of exceeded) {
      console.error(`  ${name} 实际 ${occurrences.length} 处 > 基线上限 ${ceiling} 处`);
      for (const occurrence of occurrences) {
        console.error(`    ${formatLocation(occurrence)}`);
      }
    }
  }
}

function rewriteTightenedBaseline(result) {
  const nextEvents = {};
  for (const name of Object.keys(result.baseline.events)) {
    nextEvents[name] = Math.min(
      result.baseline.events[name],
      result.channels.get(name)?.length ?? 0,
    );
  }
  const nextBaseline = { ...result.baseline, events: nextEvents };
  fs.writeFileSync(
    result.baselinePath,
    `${JSON.stringify(nextBaseline, null, 2)}\n`,
    "utf8",
  );
  return nextEvents;
}

function parseArgs(argv) {
  let root = process.cwd();
  let baselinePath = DEFAULT_BASELINE_PATH;
  let update = false;

  for (let index = 0; index < argv.length; index += 1) {
    const argument = argv[index];
    if (argument === "--baseline") {
      index += 1;
      if (index >= argv.length) throw new Error("--baseline 缺少路径参数");
      baselinePath = path.resolve(argv[index]);
    } else if (argument === "--update") {
      update = true;
    } else if (argument === "--help" || argument === "-h") {
      root = null;
    } else if (argument.startsWith("-")) {
      throw new Error(`未知参数：${argument}`);
    } else {
      root = argument;
    }
  }

  return { root, baselinePath, update };
}

function printUsage() {
  console.log(
    [
      "用法：node scripts/check-private-task-events.mjs [选项] [仓库根目录]",
      "",
      "选项：",
      "  --baseline <路径>  指定基线 JSON（默认取脚本同级 private-task-events-baseline.json）",
      "  --update           按当前实际次数收紧基线；只准下调，拒绝回涨",
      "  -h, --help         打印本帮助",
    ].join("\n"),
  );
}

const isDirectExecution =
  process.argv[1] &&
  fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  let options;
  try {
    options = parseArgs(process.argv.slice(2));
  } catch (error) {
    console.error(error.message);
    process.exit(2);
  }

  if (options.root === null) {
    printUsage();
    process.exit(0);
  }

  let result;
  try {
    result = checkPrivateTaskEvents(options);
  } catch (error) {
    console.error(error.message);
    process.exit(2);
  }

  const hasViolations = result.unknown.length > 0 || result.exceeded.length > 0;
  if (hasViolations) {
    reportViolations(result);
    process.exit(1);
  }

  if (options.update) {
    const nextEvents = rewriteTightenedBaseline(result);
    console.log(
      `私有任务事件基线已收紧：受管通道 ${Object.keys(nextEvents).length} 个，` +
        `当前命中 ${result.literalCount} 处`,
    );
    process.exit(0);
  }

  if (result.tightenCandidates.length > 0) {
    console.log(
      `私有任务事件基线可收紧：${result.tightenCandidates.join("、")} ` +
        `（实际次数低于上限，可运行 --update 收紧）`,
    );
  }

  console.log(
    `私有任务事件棘轮通过：受管通道 ${result.channels.size} 个，` +
      `字面量 ${result.literalCount} 处（扫描 ${result.sourceDir}，${result.fileCount} 个生产 Rust 文件）`,
  );
}
