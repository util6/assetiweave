#!/usr/bin/env node

import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { stripTestOnlyItems } from "./rust-test-files.mjs";

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(SCRIPT_DIR, "..");

const TARGET_FILES = ["backend/skills/src/ports.rs"];
const TARGET_DIRS = [
  "backend/conversations/src/records",
  "backend/conversations/src/storage",
];

const BLOCKING_FS_PATTERN =
  /(?<!tokio::)(?:\bstd::)?\bfs::canonicalize\s*\(|\b(?:resolve_real_path_lossy|resolve_skill_invocation)\s*\(/g;

function isIgnoredRustFile(relativePath) {
  return (
    relativePath.endsWith("_tests.rs") ||
    /(^|\/)tests\//.test(relativePath) ||
    /(^|\/)test_support[^/]*\.rs$/.test(relativePath)
  );
}

function walkRsFiles(dir, out) {
  let entries;
  try {
    entries = fs.readdirSync(dir, { withFileTypes: true });
  } catch {
    return;
  }
  for (const entry of entries) {
    if (entry.name.startsWith(".")) continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      walkRsFiles(full, out);
    } else if (entry.isFile() && entry.name.endsWith(".rs")) {
      out.push(full);
    }
  }
}

function collectTargetFiles(rootDir) {
  const files = new Set();
  for (const relFile of TARGET_FILES) {
    const full = path.join(rootDir, relFile);
    if (fs.existsSync(full)) files.add(full);
  }
  for (const relDir of TARGET_DIRS) {
    const dir = path.join(rootDir, relDir);
    if (!fs.existsSync(dir)) continue;
    const found = [];
    walkRsFiles(dir, found);
    for (const full of found) files.add(full);
  }
  return [...files].sort();
}

function blankNonCode(source) {
  const chars = [...source];
  let i = 0;
  while (i < chars.length) {
    const ch = chars[i];
    const next = chars[i + 1];
    if (ch === "/" && next === "/") {
      chars[i] = " ";
      chars[i + 1] = " ";
      i += 2;
      while (i < chars.length && chars[i] !== "\n") {
        chars[i] = " ";
        i += 1;
      }
      continue;
    }
    if (ch === "/" && next === "*") {
      let depth = 1;
      chars[i] = " ";
      chars[i + 1] = " ";
      i += 2;
      while (i < chars.length && depth > 0) {
        if (chars[i] === "/" && chars[i + 1] === "*") {
          depth += 1;
          chars[i] = " ";
          chars[i + 1] = " ";
          i += 2;
        } else if (chars[i] === "*" && chars[i + 1] === "/") {
          depth -= 1;
          chars[i] = " ";
          chars[i + 1] = " ";
          i += 2;
        } else {
          if (chars[i] !== "\n") chars[i] = " ";
          i += 1;
        }
      }
      continue;
    }
    if (ch === "r" && (next === '"' || next === "#")) {
      let hashes = 0;
      let j = i + 1;
      while (j < chars.length && chars[j] === "#") {
        hashes += 1;
        j += 1;
      }
      if (chars[j] === '"') {
        for (let k = i; k <= j; k += 1) chars[k] = " ";
        i = j + 1;
        while (i < chars.length) {
          if (chars[i] === '"') {
            let matched = true;
            for (let h = 1; h <= hashes; h += 1) {
              if (chars[i + h] !== "#") {
                matched = false;
                break;
              }
            }
            if (matched) {
              for (let k = i; k <= i + hashes; k += 1) chars[k] = " ";
              i += hashes + 1;
              break;
            }
          }
          if (chars[i] !== "\n") chars[i] = " ";
          i += 1;
        }
        continue;
      }
    }
    if (ch === '"') {
      chars[i] = " ";
      i += 1;
      while (i < chars.length) {
        const cur = chars[i];
        if (cur === "\\") {
          chars[i] = " ";
          if (i + 1 < chars.length && chars[i + 1] !== "\n") chars[i + 1] = " ";
          i += 2;
          continue;
        }
        if (cur === '"') {
          chars[i] = " ";
          i += 1;
          break;
        }
        if (cur !== "\n") chars[i] = " ";
        i += 1;
      }
      continue;
    }
    if (ch === "'" && (chars[i + 1] === "\\" || chars[i + 2] === "'")) {
      const end = chars[i + 1] === "\\" ? i + 3 : i + 2;
      for (let k = i; k <= Math.min(end, chars.length - 1); k += 1) {
        if (chars[k] !== "\n") chars[k] = " ";
      }
      i = end + 1;
      continue;
    }
    i += 1;
  }
  return chars.join("");
}

function findMatchingDelim(code, openIndex, openChar, closeChar) {
  let depth = 0;
  for (let i = openIndex; i < code.length; i += 1) {
    if (code[i] === openChar) depth += 1;
    else if (code[i] === closeChar) {
      depth -= 1;
      if (depth === 0) return i;
    }
  }
  return code.length - 1;
}

function findAsyncBodyRanges(code) {
  const ranges = [];
  const asyncFnPattern = /\basync\s+fn\b/g;
  let match;
  while ((match = asyncFnPattern.exec(code)) !== null) {
    let parenDepth = 0;
    let bodyStart = -1;
    for (let i = match.index; i < code.length; i += 1) {
      const ch = code[i];
      if (ch === "(") parenDepth += 1;
      else if (ch === ")") parenDepth -= 1;
      else if (parenDepth === 0 && ch === ";") break;
      else if (parenDepth === 0 && ch === "{") {
        bodyStart = i;
        break;
      }
    }
    if (bodyStart >= 0) {
      ranges.push([bodyStart, findMatchingDelim(code, bodyStart, "{", "}")]);
    }
  }
  const asyncBlockPattern = /\basync\s+(?:move\s+)?\{/g;
  while ((match = asyncBlockPattern.exec(code)) !== null) {
    const bodyStart = code.indexOf("{", match.index);
    if (bodyStart >= 0) {
      ranges.push([bodyStart, findMatchingDelim(code, bodyStart, "{", "}")]);
    }
  }
  return ranges;
}

function findSpawnBlockingRanges(code) {
  const ranges = [];
  const pattern = /\bspawn_blocking\s*\(/g;
  let match;
  while ((match = pattern.exec(code)) !== null) {
    const openParen = code.indexOf("(", match.index);
    if (openParen >= 0) {
      ranges.push([openParen, findMatchingDelim(code, openParen, "(", ")")]);
    }
  }
  return ranges;
}

function isInsideRanges(index, ranges) {
  return ranges.some(([start, end]) => index >= start && index <= end);
}

function lineAndColumn(source, index) {
  let line = 1;
  let column = 1;
  for (let i = 0; i < index; i += 1) {
    if (source[i] === "\n") {
      line += 1;
      column = 1;
    } else {
      column += 1;
    }
  }
  return { line, column };
}

export function scanSourceForAsyncBlockingFs(raw, relativePath = "<inline>") {
  const stripped = stripTestOnlyItems(raw);
  const code = blankNonCode(stripped);
  const asyncRanges = findAsyncBodyRanges(code);
  const spawnBlockingRanges = findSpawnBlockingRanges(code);
  const hits = [];

  BLOCKING_FS_PATTERN.lastIndex = 0;
  let match;
  while ((match = BLOCKING_FS_PATTERN.exec(code)) !== null) {
    const idx = match.index;
    if (!isInsideRanges(idx, asyncRanges)) continue;
    if (isInsideRanges(idx, spawnBlockingRanges)) continue;
    const snippet = stripped
      .slice(Math.max(0, idx - 16), Math.min(stripped.length, idx + 48))
      .replace(/\s+/g, " ")
      .trim();
    hits.push({
      file: relativePath,
      snippet,
      ...lineAndColumn(stripped, idx),
    });
  }
  return hits;
}

export function scanForAsyncBlockingFs(root = REPO_ROOT) {
  const rootDir = path.resolve(root);
  const files = collectTargetFiles(rootDir);
  const hits = [];
  let scannedFiles = 0;

  for (const file of files) {
    const relativePath = path.relative(rootDir, file).split(path.sep).join("/");
    if (isIgnoredRustFile(relativePath)) continue;
    scannedFiles += 1;
    const raw = fs.readFileSync(file, "utf8");
    hits.push(...scanSourceForAsyncBlockingFs(raw, relativePath));
  }

  return { scannedFiles, hits };
}

function main() {
  const { scannedFiles, hits } = scanForAsyncBlockingFs(REPO_ROOT);
  if (hits.length > 0) {
    console.error(
      `异步阻塞 FS 守卫失败：检测到 ${hits.length} 处 async fn 内未放入 spawn_blocking 的路径规范化调用`,
    );
    console.error(
      "请改用 tokio::task::spawn_blocking 去重预解析（如 resolve_unique_raw_paths_blocking）+ resolve_skill_invocation_with_path。",
    );
    for (const hit of hits) {
      console.error(`  ${hit.file}:${hit.line}:${hit.column}  ${hit.snippet}`);
    }
    process.exit(1);
  }
  console.log(
    `异步阻塞 FS 守卫通过：扫描 ${scannedFiles} 个关键异步 Rust 文件，零 inline 阻塞 canonicalize/resolve 调用`,
  );
}

const isDirectExecution =
  process.argv[1] &&
  fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  main();
}
