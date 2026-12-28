#!/usr/bin/env node

import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import {
  isExplicitlyTestOnlyRustFile,
  stripTestOnlyItems,
  walkRustFiles,
} from "./rust-test-files.mjs";

export const MAX_DELEGATES_PRODUCTION_LINES = 400;

const SLICE_FIELDS = [
  "accounts",
  "ai_orchestration",
  "brand_icons",
  "conversations",
  "conversation_search",
  "memory",
  "skills",
  "web_bridge",
];

const SLICE_CALL_PREFIX = new RegExp(
  `^(?:return\\s+)?self\\s*\\.\\s*(?:${SLICE_FIELDS.join("|")})(?:\\s*\\(\\s*\\))?\\s*\\.\\s*[A-Za-z_][A-Za-z0-9_]*\\s*`,
);

function lineNumberAt(source, index) {
  let line = 1;
  for (let i = 0; i < index; i += 1) {
    if (source[i] === "\n") line += 1;
  }
  return line;
}

function findMatchingDelim(source, openIndex, openChar, closeChar) {
  let depth = 0;
  for (let i = openIndex; i < source.length; i += 1) {
    const ch = source[i];
    if (ch === openChar) depth += 1;
    else if (ch === closeChar) {
      depth -= 1;
      if (depth === 0) return i;
    }
  }
  return -1;
}

function countLines(text) {
  if (!text) return 0;
  return text.replace(/\r?\n$/, "").split(/\r?\n/).length;
}

function isAppServiceImplHeader(header) {
  const withoutWhere = header.split(/\bwhere\b/)[0];
  const forMatch = withoutWhere.match(/\bfor\b([\s\S]*)$/);
  const target = (forMatch ? forMatch[1] : withoutWhere.replace(/^\s*impl(?:\s*<[\s\S]*>)?\s*/, "")).trim();
  // Strip optional generic args and module prefix before checking exact type name.
  const withoutGenerics = target.replace(/<[\s\S]*>$/, "").trim();
  return /(?:^|::)\s*AppService$/.test(withoutGenerics);
}

function findAppServiceImplBlocks(code) {
  const blocks = [];
  const implPattern = /\bimpl\b/g;
  let match;

  while ((match = implPattern.exec(code)) !== null) {
    let cursor = match.index + match[0].length;
    let headerEnd = -1;
    for (; cursor < code.length; cursor += 1) {
      const ch = code[cursor];
      if (ch === "{") {
        headerEnd = cursor;
        break;
      }
      if (ch === ";") break;
    }
    if (headerEnd < 0) continue;

    const header = code.slice(match.index, headerEnd);
    const closeBrace = findMatchingDelim(code, headerEnd, "{", "}");
    if (closeBrace < 0) continue;

    if (isAppServiceImplHeader(header)) {
      blocks.push({ start: headerEnd + 1, end: closeBrace });
    }
    implPattern.lastIndex = closeBrace + 1;
  }

  return blocks;
}

function findMethodBodyRange(code, afterNameIndex, blockEnd) {
  let parenDepth = 0;
  let angleDepth = 0;
  let bracketDepth = 0;

  for (let i = afterNameIndex; i < blockEnd; i += 1) {
    const ch = code[i];
    if (ch === "(") parenDepth += 1;
    else if (ch === ")") parenDepth = Math.max(0, parenDepth - 1);
    else if (ch === "[") bracketDepth += 1;
    else if (ch === "]") bracketDepth = Math.max(0, bracketDepth - 1);
    else if (ch === "<") angleDepth += 1;
    else if (ch === ">") {
      // Ignore `->` return type arrows.
      if (i > 0 && code[i - 1] === "-") continue;
      angleDepth = Math.max(0, angleDepth - 1);
    } else if (parenDepth === 0 && bracketDepth === 0 && angleDepth === 0) {
      if (ch === "{") {
        const closeBrace = findMatchingDelim(code, i, "{", "}");
        if (closeBrace < 0 || closeBrace > blockEnd) return null;
        return { open: i, close: closeBrace };
      }
      if (ch === ";") return null;
    }
  }
  return null;
}

function isSingleExpressionSlicePassthrough(body) {
  const trimmed = body.trim();
  const prefixMatch = trimmed.match(SLICE_CALL_PREFIX);
  if (!prefixMatch) return false;

  let cursor = prefixMatch[0].length;
  // Skip optional turbofish `::<...>`.
  if (trimmed.startsWith("::", cursor)) {
    cursor += 2;
    while (cursor < trimmed.length && /\s/.test(trimmed[cursor])) cursor += 1;
    if (trimmed[cursor] !== "<") return false;
    const closeAngle = findMatchingDelim(trimmed, cursor, "<", ">");
    if (closeAngle < 0) return false;
    cursor = closeAngle + 1;
    while (cursor < trimmed.length && /\s/.test(trimmed[cursor])) cursor += 1;
  }

  if (trimmed[cursor] !== "(") return false;
  const closeParen = findMatchingDelim(trimmed, cursor, "(", ")");
  if (closeParen < 0) return false;

  const rest = trimmed.slice(closeParen + 1);
  return /^(?:\s*\.\s*await)?\s*;?\s*$/.test(rest);
}

function scanImplBlockForPassthroughs(code, block, relPath) {
  const violations = [];
  const fnPattern = /\bfn\s+([A-Za-z_][A-Za-z0-9_]*)\b/g;
  fnPattern.lastIndex = block.start;

  let match;
  while ((match = fnPattern.exec(code)) !== null && match.index < block.end) {
    const method = match[1];
    const bodyRange = findMethodBodyRange(code, fnPattern.lastIndex, block.end);
    if (!bodyRange) continue;

    const body = code.slice(bodyRange.open + 1, bodyRange.close);
    if (isSingleExpressionSlicePassthrough(body)) {
      violations.push({
        rule: "no-passthrough-delegate",
        file: relPath,
        line: lineNumberAt(code, match.index),
        method,
        message: `AppService::${method} is a pure single-expression pass-through to a slice field`,
      });
    }
    fnPattern.lastIndex = bodyRange.close + 1;
  }

  return violations;
}

export function checkAssetServiceDelegates(rootDir = process.cwd()) {
  const resolvedRoot = path.resolve(rootDir);
  const serviceSrcDir = path.join(resolvedRoot, "backend", "asset_service", "src");
  const delegatesDir = path.join(serviceSrcDir, "delegates");
  const files = walkRustFiles(serviceSrcDir).sort();

  const violations = [];
  let delegatesProductionLines = 0;

  for (const filePath of files) {
    if (isExplicitlyTestOnlyRustFile(filePath)) continue;
    const relPath = path.relative(resolvedRoot, filePath).split(path.sep).join("/");
    const raw = fs.readFileSync(filePath, "utf8");
    const stripped = stripTestOnlyItems(raw);

    const resolvedFile = path.resolve(filePath);
    if (resolvedFile.startsWith(delegatesDir + path.sep)) {
      delegatesProductionLines += countLines(stripped);
    }

    const blocks = findAppServiceImplBlocks(stripped);
    for (const block of blocks) {
      violations.push(...scanImplBlockForPassthroughs(stripped, block, relPath));
    }
  }

  if (delegatesProductionLines > MAX_DELEGATES_PRODUCTION_LINES) {
    violations.push({
      rule: "delegates-line-budget-exceeded",
      file: "backend/asset_service/src/delegates",
      line: 1,
      method: "",
      message: `delegates/ production lines (${delegatesProductionLines}) exceed limit (${MAX_DELEGATES_PRODUCTION_LINES})`,
    });
  }

  return {
    delegatesProductionLines,
    maxDelegatesProductionLines: MAX_DELEGATES_PRODUCTION_LINES,
    violations,
  };
}

const isCli =
  process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);

if (isCli) {
  const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
  const result = checkAssetServiceDelegates(repoRoot);
  if (result.violations.length > 0) {
    console.error("asset_service delegates guard failed:");
    for (const violation of result.violations) {
      console.error(
        `  [${violation.rule}] ${violation.file}:${violation.line}: ${violation.message}`,
      );
    }
    process.exit(1);
  }
  console.log(
    `asset_service delegates guard passed (${result.delegatesProductionLines}/${result.maxDelegatesProductionLines} production lines, 0 pass-throughs).`,
  );
}
