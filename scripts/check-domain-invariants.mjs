#!/usr/bin/env node

import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import {
  discoverBackendRustSrcDirs,
  isExplicitlyTestOnlyRustFile,
  stripTestOnlyItems,
} from "./rust-test-files.mjs";

/**
 * 统一跨栈领域不变量与退役逻辑墓碑守卫（4 合 1）：
 *   1. `no-tenants`（ADR-0027 / #433 / #439）：单机本地 Cockpit 零租户残留
 *   2. `no-conversation-sources`（#351）：零 `conversation_sources` / `ConversationSource` 残留
 *   3. `portable-stream-ids`（#492）：便携 `stream_id` 防主机路径污染 + `streams.rs` 校验入口
 *   4. `private-task-events`（ADR-0017）：桌面宿主私有 `*-task-updated` 通道棘轮
 *
 * 设计要点：
 *   - 单次目录遍历构建文件清单与缓存，避免 4 个脚本重复扫描全仓；
 *   - 退役概念通过声明式 `TOMBSTONE_RULES` 登记（每条含 id / patterns / scopes / allowlist / reason）；
 *   - 保留 `scripts/private-task-events-baseline.json` 与 `--update` 只准收紧语义。
 */

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(SCRIPT_DIR, "..");

export const UNIFIED_TASK_EVENT = "task-updated";
export const DEFAULT_BASELINE_PATH = path.join(
  SCRIPT_DIR,
  "private-task-events-baseline.json",
);
const PRIVATE_EVENT_MARKER = "task-updated";

const EXTRA_GLOBAL_SCAN_DIRS = ["frontend/src", "builtin-assets"];
const CONTRACT_SCAN_FILE = "backend/cli/schema/contract.json";
const STREAMS_REL_PATH = "backend/conversations/src/storage/conversation_repo/streams.rs";

const TEXT_EXTENSIONS = new Set([
  ".rs",
  ".ts",
  ".tsx",
  ".js",
  ".jsx",
  ".mjs",
  ".cjs",
  ".json",
  ".md",
  ".sql",
  ".toml",
  ".yaml",
  ".yml",
]);

const PORTABLE_STREAM_EXTENSIONS = new Set([
  ".rs",
  ".js",
  ".mjs",
  ".cjs",
  ".ts",
  ".tsx",
  ".json",
]);

const IGNORED_DIR_NAMES = new Set([
  "node_modules",
  "target",
  "dist",
  "build",
  ".git",
  "gen",
  "coverage",
]);

/**
 * 声明式退役逻辑墓碑表（Tombstones）：
 * 未来每次大重构退场旧概念时，在此追加一条配置即可永久封死回流。
 */
export const TOMBSTONE_RULES = [
  {
    id: "no-tenants-global",
    group: "no-tenants",
    reason: "ADR-0027 / #433: single-machine local Cockpit forbids retired tenant symbols",
    scopes: ["backend-rust-src", "frontend/src", "builtin-assets"],
    allowlist: [
      /(^|\/)backend\/asset_core\/migrations\//,
      /(^|\/)backend\/asset_core\/src\/db\/database_tests\.rs$/,
    ],
    patterns: [
      { name: "retired_tenant_symbol", regex: /\bQueryScope\b/g },
      { name: "retired_tenant_symbol", regex: /\buseQueryScope\b/g },
      { name: "retired_tenant_symbol", regex: /\buseTenantController\b/g },
      { name: "retired_tenant_symbol", regex: /\bTenantSwitcher\b/g },
      { name: "retired_tenant_symbol", regex: /\bcreate_tenant\b/g },
      { name: "retired_tenant_symbol", regex: /\bswitch_tenant\b/g },
      { name: "retired_tenant_symbol", regex: /\blist_tenants\b/g },
      { name: "retired_tenant_symbol", regex: /\bget_active_tenant\b/g },
      { name: "retired_tenant_symbol", regex: /\baiwc\s+tenant\b/g },
      { name: "retired_tenant_symbol", regex: /\btenant_state\b/g },
      { name: "retired_tenant_symbol", regex: /\btenant_memberships\b/g },
    ],
  },
  {
    id: "no-tenants-surface",
    group: "no-tenants",
    reason: "ADR-0027 / #439: frontend and CLI surfaces forbid tenant_id/tenantId/all_tenants",
    scopes: ["frontend/src", "backend/cli/src"],
    allowlist: [
      /(^|\/)frontend\/src\/types\/stateInvalidation\.ts$/,
      /(^|\/)frontend\/src\/types\/agentSession\.ts$/,
      /(^|\/)frontend\/src\/types\/taskCenter\.test\.ts$/,
      /(^|\/)frontend\/src\/app\/state\/StateInvalidationBridge\.tsx$/,
    ],
    patterns: [
      { name: "retired_tenant_param", regex: /\btenant_id\b/g },
      { name: "retired_tenant_param", regex: /\btenantId\b/g },
      { name: "retired_tenant_param", regex: /\ball_tenants\b/g },
      { name: "retired_tenant_param", regex: /\ballTenants\b/g },
    ],
  },
  {
    id: "no-tenants-cli-contract",
    group: "no-tenants",
    reason: "ADR-0027: CLI contract snapshot must not expose retired tenant symbols or params",
    scopes: ["cli-contract"],
    allowlist: [],
    patterns: [
      { name: "retired_tenant_symbol", regex: /\bQueryScope\b/g },
      { name: "retired_tenant_symbol", regex: /\buseQueryScope\b/g },
      { name: "retired_tenant_symbol", regex: /\buseTenantController\b/g },
      { name: "retired_tenant_symbol", regex: /\bTenantSwitcher\b/g },
      { name: "retired_tenant_symbol", regex: /\bcreate_tenant\b/g },
      { name: "retired_tenant_symbol", regex: /\bswitch_tenant\b/g },
      { name: "retired_tenant_symbol", regex: /\blist_tenants\b/g },
      { name: "retired_tenant_symbol", regex: /\bget_active_tenant\b/g },
      { name: "retired_tenant_symbol", regex: /\baiwc\s+tenant\b/g },
      { name: "retired_tenant_symbol", regex: /\btenant_state\b/g },
      { name: "retired_tenant_symbol", regex: /\btenant_memberships\b/g },
      { name: "retired_tenant_param", regex: /\btenant_id\b/g },
      { name: "retired_tenant_param", regex: /\btenantId\b/g },
      { name: "retired_tenant_param", regex: /\ball_tenants\b/g },
      { name: "retired_tenant_param", regex: /\ballTenants\b/g },
    ],
  },
  {
    id: "no-tenants-backend-task-helpers",
    group: "no-tenants",
    reason: "ADR-0027: backend slices must not call *_for_tenant or with_tenant_id in prod code",
    scopes: ["backend-slice-rs"],
    stripTests: true,
    allowlist: [
      /(^|\/)backend\/asset_core\/src\/tasks\/task_runtime_query\.rs$/,
      /(^|\/)backend\/asset_core\/src\/tasks\/task_models\.rs$/,
    ],
    patterns: [
      { name: "retired_tenant_task_helper", regex: /\bget_for_tenant\b/g },
      { name: "retired_tenant_task_helper", regex: /\blist_for_tenant\b/g },
      { name: "retired_tenant_task_helper", regex: /\bcancel_for_tenant\b/g },
      { name: "retired_tenant_task_helper", regex: /\bwith_tenant_id\b/g },
    ],
  },
  {
    id: "no-conversation-sources",
    group: "no-conversation-sources",
    reason: "#351: conversation_sources table and ConversationSource type are retired",
    scopes: ["backend-rust-src", "frontend/src", "builtin-assets"],
    allowlist: [
      /(^|\/)backend\/asset_core\/migrations\//,
      /(^|\/)backend\/conversations\/src\/storage\/conversation_repo\/sync_cursors_tests\.rs$/,
      /(^|\/)backend\/asset_core\/src\/db\/database_tests\.rs$/,
    ],
    patterns: [
      { name: "retired_conversation_sources_table", regex: /conversation_sources/g },
      { name: "retired_conversation_source_type", regex: /\bConversationSource\b/g },
    ],
  },
  {
    id: "portable-stream-ids-literals",
    group: "portable-stream-ids",
    reason: "#492: forbid host paths or usernames inside stream_id / source_id",
    scopes: ["backend-rust-src", "builtin-assets/adapters"],
    extensions: PORTABLE_STREAM_EXTENSIONS,
    ignoreDirs: ["migrations", "tests"],
    skipCommentLines: true,
    allowlist: [
      /(^|\/)backend\/conversations\/src\/model\/stream_id\.rs$/,
      /(^|\/)backend\/conversations\/src\/maintenance\/migration\.rs$/,
      /_tests\.rs$/,
      /\.test\.(mjs|js|ts|tsx)$/,
    ],
    patterns: [
      {
        name: "polluted_chatgpt_web_users_prefix",
        regex: /chatgpt-web-users-/gi,
      },
      {
        name: "host_user_path_in_stream_or_source_id",
        regex:
          /\b(?:stream_id|source_id)\b[^\n;]{0,120}(?:\/Users\/|C:\\\\Users\\\\|C:\\Users\\|\bhomedir\s*\(|\bUSERPROFILE\b)/g,
      },
    ],
  },
];

const VALID_GROUPS = new Set([
  "no-tenants",
  "no-conversation-sources",
  "portable-stream-ids",
  "private-task-events",
]);

function isAllowlisted(relativePath, allowlist) {
  return allowlist.some((pattern) => pattern.test(relativePath));
}

function toPosix(relPath) {
  return relPath.split(path.sep).join("/");
}

function lineAndColumn(source, index) {
  let line = 1;
  let column = 1;
  for (let cursor = 0; cursor < index; cursor += 1) {
    if (source[cursor] === "\n") {
      line += 1;
      column = 1;
    } else {
      column += 1;
    }
  }
  return { line, column };
}

function walkTreeOnce(dir, rootDir, collected, seenAbs) {
  let entries;
  try {
    entries = fs.readdirSync(dir, { withFileTypes: true });
  } catch {
    return;
  }
  for (const entry of entries) {
    if (entry.name.startsWith(".") && entry.name !== ".well-known") continue;
    const fullPath = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (IGNORED_DIR_NAMES.has(entry.name)) continue;
      walkTreeOnce(fullPath, rootDir, collected, seenAbs);
    } else if (entry.isFile()) {
      if (!TEXT_EXTENSIONS.has(path.extname(entry.name))) continue;
      if (seenAbs.has(fullPath)) continue;
      seenAbs.add(fullPath);
      collected.push({
        absPath: fullPath,
        relPath: toPosix(path.relative(rootDir, fullPath)),
        ext: path.extname(entry.name),
      });
    }
  }
}

function resolveDesktopSourceRelDir(rootDir) {
  for (const candidate of ["desktop/src", "src-tauri/src"]) {
    if (fs.existsSync(path.join(rootDir, candidate))) {
      return candidate;
    }
  }
  return null;
}

/**
 * 构建单次遍历的文件索引快照，供全部 4 组规则复用。
 */
export function buildWorkspaceFileIndex(root = REPO_ROOT) {
  const rootDir = path.resolve(root);
  const backendSrcDirs = discoverBackendRustSrcDirs(rootDir).map(toPosix);
  const desktopRelDir = resolveDesktopSourceRelDir(rootDir);
  const scanDirs = [
    ...new Set([
      ...backendSrcDirs,
      ...EXTRA_GLOBAL_SCAN_DIRS,
      ...(desktopRelDir ? [desktopRelDir] : []),
    ]),
  ];

  const files = [];
  const seenAbs = new Set();
  for (const relativeDir of scanDirs) {
    const absDir = path.join(rootDir, relativeDir);
    if (fs.existsSync(absDir)) {
      walkTreeOnce(absDir, rootDir, files, seenAbs);
    }
  }

  const contractPath = path.join(rootDir, CONTRACT_SCAN_FILE);
  if (fs.existsSync(contractPath) && !seenAbs.has(contractPath)) {
    seenAbs.add(contractPath);
    files.push({
      absPath: contractPath,
      relPath: CONTRACT_SCAN_FILE,
      ext: ".json",
    });
  }

  files.sort((a, b) => a.relPath.localeCompare(b.relPath));

  const contentCache = new Map();
  const strippedCache = new Map();

  function readRaw(entry) {
    if (!contentCache.has(entry.relPath)) {
      contentCache.set(entry.relPath, fs.readFileSync(entry.absPath, "utf8"));
    }
    return contentCache.get(entry.relPath);
  }

  function readStripped(entry) {
    if (!strippedCache.has(entry.relPath)) {
      strippedCache.set(entry.relPath, stripTestOnlyItems(readRaw(entry)));
    }
    return strippedCache.get(entry.relPath);
  }

  function inDirPrefix(relPath, prefix) {
    return relPath === prefix || relPath.startsWith(`${prefix}/`);
  }

  function matchesAnyScope(entry, scopes) {
    for (const scope of scopes) {
      if (scope === "backend-rust-src") {
        if (backendSrcDirs.some((dir) => inDirPrefix(entry.relPath, dir))) return true;
      } else if (scope === "backend-slice-rs") {
        if (
          entry.ext === ".rs" &&
          backendSrcDirs.some(
            (dir) => dir.startsWith("backend/") && inDirPrefix(entry.relPath, dir),
          )
        ) {
          return true;
        }
      } else if (scope === "cli-contract") {
        if (entry.relPath === CONTRACT_SCAN_FILE) return true;
      } else if (inDirPrefix(entry.relPath, scope)) {
        return true;
      }
    }
    return false;
  }

  return {
    rootDir,
    backendSrcDirs,
    desktopRelDir,
    files,
    readRaw,
    readStripped,
    matchesAnyScope,
  };
}

function hasIgnoredSegment(relPath, ignoreDirs) {
  if (!ignoreDirs || ignoreDirs.length === 0) return false;
  const segments = relPath.split("/");
  return segments.some((seg) => ignoreDirs.includes(seg));
}

function scanTombstoneRule(index, rule) {
  const hits = [];
  let scannedFiles = 0;

  for (const entry of index.files) {
    if (!index.matchesAnyScope(entry, rule.scopes)) continue;
    if (rule.extensions && !rule.extensions.has(entry.ext)) continue;
    if (hasIgnoredSegment(entry.relPath, rule.ignoreDirs)) continue;
    if (isAllowlisted(entry.relPath, rule.allowlist)) continue;
    if (
      rule.stripTests &&
      (entry.relPath.includes("/tests/") || isExplicitlyTestOnlyRustFile(entry.absPath))
    ) {
      continue;
    }

    scannedFiles += 1;
    const raw = index.readRaw(entry);

    if (rule.skipCommentLines) {
      const lines = raw.split(/\r?\n/);
      for (let i = 0; i < lines.length; i += 1) {
        const line = lines[i];
        const trimmed = line.trim();
        if (trimmed.startsWith("//") || trimmed.startsWith("*")) continue;
        for (const pat of rule.patterns) {
          pat.regex.lastIndex = 0;
          const match = pat.regex.exec(line);
          if (match) {
            hits.push({
              ruleId: rule.id,
              group: rule.group,
              rule: pat.name,
              file: entry.relPath,
              line: i + 1,
              column: match.index + 1,
              token: match[0],
              snippet: trimmed.slice(0, 140),
            });
          }
        }
      }
      continue;
    }

    const source = rule.stripTests ? index.readStripped(entry) : raw;
    for (const pat of rule.patterns) {
      pat.regex.lastIndex = 0;
      let match;
      while ((match = pat.regex.exec(source)) !== null) {
        const pos = lineAndColumn(source, match.index);
        hits.push({
          ruleId: rule.id,
          group: rule.group,
          rule: pat.name,
          file: entry.relPath,
          line: pos.line,
          column: pos.column,
          token: match[0],
          snippet: match[0],
        });
      }
    }
  }

  return { scannedFiles, hits };
}

function extractFunctionBody(source, fnName) {
  const sigIndex = source.indexOf(`fn ${fnName}`);
  if (sigIndex === -1) return null;
  const openBrace = source.indexOf("{", sigIndex);
  if (openBrace === -1) return null;
  let depth = 0;
  for (let i = openBrace; i < source.length; i += 1) {
    if (source[i] === "{") depth += 1;
    else if (source[i] === "}") {
      depth -= 1;
      if (depth === 0) return source.slice(openBrace, i + 1);
    }
  }
  return null;
}

function checkStreamsValidation(rootDir) {
  const violations = [];
  const streamsPath = path.join(rootDir, STREAMS_REL_PATH);
  if (fs.existsSync(streamsPath)) {
    const content = fs.readFileSync(streamsPath, "utf8");
    for (const fnName of [
      "upsert_conversation_stream_sqlx",
      "upsert_conversation_stream_tx",
    ]) {
      const body = extractFunctionBody(content, fnName);
      if (!body || !body.includes("validate_portable_stream_id")) {
        violations.push({
          rule: "missing_validate_portable_stream_id",
          file: STREAMS_REL_PATH,
          line: 1,
          snippet: `${fnName} must call validate_portable_stream_id`,
        });
      }
    }
  } else {
    violations.push({
      rule: "missing_streams_file",
      file: STREAMS_REL_PATH,
      line: 1,
      snippet: "streams.rs not found",
    });
  }
  return violations;
}

// ---------------------------------------------------------------------------
// Rust string literal scanner for ADR-0017 private *-task-updated ratchet
// ---------------------------------------------------------------------------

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

export function isPrivateTaskEventName(value) {
  return value !== UNIFIED_TASK_EVENT && value.includes(PRIVATE_EVENT_MARKER);
}

function collectPrivateTaskEventsFromIndex(index) {
  if (!index.desktopRelDir) {
    const candidates = ["desktop/src", "src-tauri/src"];
    throw new Error(
      `未找到桌面宿主 Rust 源码目录，期望其中之一存在：${candidates.join("、")}`,
    );
  }
  const channels = new Map();
  let fileCount = 0;

  for (const entry of index.files) {
    if (entry.ext !== ".rs") continue;
    if (
      entry.relPath !== index.desktopRelDir &&
      !entry.relPath.startsWith(`${index.desktopRelDir}/`)
    ) {
      continue;
    }
    if (isExplicitlyTestOnlyRustFile(entry.absPath)) continue;
    fileCount += 1;
    const source = index.readRaw(entry);
    for (const literal of scanRustStringLiterals(source)) {
      if (!isPrivateTaskEventName(literal.value)) continue;
      const occurrences = channels.get(literal.value) ?? [];
      occurrences.push({
        file: entry.relPath,
        line: literal.line,
        column: literal.column,
      });
      channels.set(literal.value, occurrences);
    }
  }

  return {
    sourceDir: index.desktopRelDir,
    fileCount,
    channels,
  };
}

export function collectPrivateTaskEvents(root = REPO_ROOT) {
  const index = buildWorkspaceFileIndex(root);
  return collectPrivateTaskEventsFromIndex(index);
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

function checkPrivateTaskEventsFromIndex(index, baselinePath) {
  const baseline = readBaseline(baselinePath);
  const { sourceDir, fileCount, channels } = collectPrivateTaskEventsFromIndex(index);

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

export function checkPrivateTaskEvents({ root = REPO_ROOT, baselinePath = DEFAULT_BASELINE_PATH } = {}) {
  const index = buildWorkspaceFileIndex(root);
  return checkPrivateTaskEventsFromIndex(index, baselinePath);
}

// ---------------------------------------------------------------------------
// Per-group public APIs (preserving drop-in test ergonomics)
// ---------------------------------------------------------------------------

function scanGroup(index, group) {
  const hits = [];
  let scannedFiles = 0;
  for (const rule of TOMBSTONE_RULES) {
    if (rule.group !== group) continue;
    const res = scanTombstoneRule(index, rule);
    scannedFiles = Math.max(scannedFiles, res.scannedFiles);
    hits.push(...res.hits);
  }
  return { scannedFiles, hits };
}

export function scanForTenants(root = REPO_ROOT) {
  const index = buildWorkspaceFileIndex(root);
  const globalSet = new Set();
  const hits = [];
  for (const rule of TOMBSTONE_RULES) {
    if (rule.group !== "no-tenants") continue;
    const res = scanTombstoneRule(index, rule);
    hits.push(...res.hits);
    if (rule.id === "no-tenants-global" || rule.id === "no-tenants-cli-contract") {
      globalSet.add(rule.id);
    }
  }
  return { scannedFiles: index.files.length, hits };
}

export function scanForConversationSources(root = REPO_ROOT) {
  const index = buildWorkspaceFileIndex(root);
  return scanGroup(index, "no-conversation-sources");
}

export function checkPortableStreamIds(root = REPO_ROOT) {
  const index = buildWorkspaceFileIndex(root);
  const { hits } = scanGroup(index, "portable-stream-ids");
  const literalViolations = hits.map((hit) => ({
    rule: hit.rule,
    file: hit.file,
    line: hit.line,
    snippet: hit.snippet,
  }));
  return [...literalViolations, ...checkStreamsValidation(index.rootDir)];
}

export function checkDomainInvariants({
  root = REPO_ROOT,
  baselinePath = DEFAULT_BASELINE_PATH,
  only = null,
} = {}) {
  const index = buildWorkspaceFileIndex(root);
  const selected = only ?? VALID_GROUPS;

  const noTenants = selected.has("no-tenants") ? scanGroup(index, "no-tenants") : null;
  const noConversationSources = selected.has("no-conversation-sources")
    ? scanGroup(index, "no-conversation-sources")
    : null;
  const portableStreamIds = selected.has("portable-stream-ids")
    ? [
        ...scanGroup(index, "portable-stream-ids").hits.map((hit) => ({
          rule: hit.rule,
          file: hit.file,
          line: hit.line,
          snippet: hit.snippet,
        })),
        ...checkStreamsValidation(index.rootDir),
      ]
    : null;
  const privateTaskEvents = selected.has("private-task-events")
    ? checkPrivateTaskEventsFromIndex(index, baselinePath)
    : null;

  return {
    totalFiles: index.files.length,
    noTenants,
    noConversationSources,
    portableStreamIds,
    privateTaskEvents,
  };
}

function formatLocation(occurrence) {
  return `${occurrence.file}:${occurrence.line}:${occurrence.column}`;
}

function reportPrivateTaskViolations({ unknown, exceeded }) {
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
      "私有任务事件棘轮失败：存量事件字面量次数高于基线（基线只准收紧，不准回涨）",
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

function parseOnly(raw) {
  const selected = new Set();
  for (const part of raw.split(",")) {
    const name = part.trim();
    if (!name) continue;
    if (!VALID_GROUPS.has(name)) {
      throw new Error(
        `未知守卫分组：${name}（可选：${[...VALID_GROUPS].join(", ")}）`,
      );
    }
    selected.add(name);
  }
  if (selected.size === 0) {
    throw new Error("--only 需要至少指定一个守卫分组");
  }
  return selected;
}

function parseArgs(argv) {
  let root = REPO_ROOT;
  let baselinePath = DEFAULT_BASELINE_PATH;
  let update = false;
  let only = null;
  let help = false;

  for (let index = 0; index < argv.length; index += 1) {
    const argument = argv[index];
    if (argument === "--baseline") {
      index += 1;
      if (index >= argv.length) throw new Error("--baseline 缺少路径参数");
      baselinePath = path.resolve(argv[index]);
    } else if (argument === "--only") {
      index += 1;
      if (index >= argv.length) throw new Error("--only 缺少分组参数");
      only = parseOnly(argv[index]);
    } else if (argument === "--update") {
      update = true;
    } else if (argument === "--help" || argument === "-h") {
      help = true;
    } else if (argument.startsWith("-")) {
      throw new Error(`未知参数：${argument}`);
    } else {
      root = argument;
    }
  }

  return { root, baselinePath, update, only, help };
}

function printUsage() {
  console.log(
    [
      "用法：node scripts/check-domain-invariants.mjs [选项] [仓库根目录]",
      "",
      "选项：",
      "  --only <groups>    仅运行指定分组（逗号分隔：no-tenants,no-conversation-sources,portable-stream-ids,private-task-events）",
      "  --baseline <路径>  指定 private-task-events 基线 JSON（默认 scripts/private-task-events-baseline.json）",
      "  --update           按当前实际次数收紧 private-task-events 基线；只准下调，拒绝回涨",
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

  if (options.help) {
    printUsage();
    process.exit(0);
  }

  let report;
  try {
    report = checkDomainInvariants(options);
  } catch (error) {
    console.error(error.message);
    process.exit(2);
  }

  let failed = false;

  if (report.noTenants) {
    if (report.noTenants.hits.length > 0) {
      failed = true;
      console.error(
        `#433 零租户守卫失败：检测到 ${report.noTenants.hits.length} 处已淘汰的租户符号或参数引用`,
      );
      console.error(
        "Use TaskRuntime::get/list/cancel and TaskSpec::new without tenant_id (ADR-0027).",
      );
      for (const hit of report.noTenants.hits) {
        console.error(`  ${hit.file}:${hit.line}:${hit.column}  ${hit.token}`);
      }
    } else {
      console.log(
        `#433 零租户守卫通过：扫描 ${report.totalFiles} 个文件，零租户概念与命令残留`,
      );
    }
  }

  if (report.noConversationSources) {
    if (report.noConversationSources.hits.length > 0) {
      failed = true;
      console.error(
        `#351 守卫失败：业务代码仍残留 ${report.noConversationSources.hits.length} 处 conversation_sources / ConversationSource 引用`,
      );
      for (const hit of report.noConversationSources.hits) {
        console.error(`  ${hit.file}:${hit.line}:${hit.column}  ${hit.token}`);
      }
      console.error(
        "白名单仅限 backend/asset_core/migrations/** 与 sync_cursors_tests.rs（冻结旧 schema 夹具）。",
      );
    } else {
      console.log(
        `#351 守卫通过：扫描 ${report.noConversationSources.scannedFiles} 个文件，零 conversation_sources / ConversationSource 残留`,
      );
    }
  }

  if (report.portableStreamIds) {
    if (report.portableStreamIds.length > 0) {
      failed = true;
      console.error(
        `portable stream id guard failed (${report.portableStreamIds.length} violation(s)):`,
      );
      for (const v of report.portableStreamIds) {
        console.error(`  [${v.rule}] ${v.file}:${v.line} -> ${v.snippet}`);
      }
    } else {
      console.log("portable stream id guard passed");
    }
  }

  if (report.privateTaskEvents) {
    const res = report.privateTaskEvents;
    const hasPrivateViolations =
      res.unknown.length > 0 || res.exceeded.length > 0;
    if (hasPrivateViolations) {
      failed = true;
      reportPrivateTaskViolations(res);
    } else if (options.update) {
      const nextEvents = rewriteTightenedBaseline(res);
      console.log(
        `私有任务事件基线已收紧：受管通道 ${Object.keys(nextEvents).length} 个，` +
          `当前命中 ${res.literalCount} 处`,
      );
    } else {
      if (res.tightenCandidates.length > 0) {
        console.log(
          `私有任务事件基线可收紧：${res.tightenCandidates.join("、")} ` +
            `（实际次数低于上限，可运行 --update 收紧）`,
        );
      }
      console.log(
        `私有任务事件棘轮通过：受管通道 ${res.channels.size} 个，` +
          `字面量 ${res.literalCount} 处（扫描 ${res.sourceDir}，${res.fileCount} 个生产 Rust 文件）`,
      );
    }
  }

  process.exit(failed ? 1 : 0);
}
