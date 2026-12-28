#!/usr/bin/env node

import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import {
  isExplicitlyTestOnlyRustFile,
  maskRustNonCode,
  walkRustFiles,
} from "./rust-test-files.mjs";
import { stripCommentsAndCfgTestKeepStrings } from "./check-plugin-architecture-guards.mjs";

export const RULE_MIGRATION_JSON_STRING_DESERIALIZER =
  "migration-json-string-flexible-deserializer";

function toPosix(p) {
  return p.split(path.sep).join("/");
}

function lineNumberAt(source, index) {
  let line = 1;
  for (let i = 0; i < index; i += 1) {
    if (source.charCodeAt(i) === 10) line += 1;
  }
  return line;
}

/**
 * Scan SQLite migrations for `json_object('<key>_json', [CASE ... THEN] json(...))`
 * expressions that turn previously stringified JSON columns into nested JSON objects.
 */
export function extractNestedJsonObjectKeys(rootDir) {
  const migrationsDir = path.join(rootDir, "backend/asset_core/migrations");
  const keySources = new Map();
  if (!fs.existsSync(migrationsDir)) {
    return { keys: [], keySources };
  }
  const sqlFiles = fs
    .readdirSync(migrationsDir, { withFileTypes: true })
    .filter((entry) => entry.isFile() && entry.name.endsWith(".sql"))
    .map((entry) => entry.name)
    .sort((a, b) => a.localeCompare(b));

  const nestedKeyRe =
    /'([a-z0-9_]+_json)'\s*,\s*(?:CASE\b[\s\S]{0,220}?\bTHEN\s+)?json\s*\(/gi;

  for (const name of sqlFiles) {
    const content = fs.readFileSync(path.join(migrationsDir, name), "utf8");
    nestedKeyRe.lastIndex = 0;
    let match;
    while ((match = nestedKeyRe.exec(content)) !== null) {
      const key = match[1];
      if (!keySources.has(key)) keySources.set(key, []);
      const list = keySources.get(key);
      if (!list.includes(name)) list.push(name);
    }
  }

  return {
    keys: [...keySources.keys()].sort((a, b) => a.localeCompare(b)),
    keySources,
  };
}

function extractDeserializeStructs(rawCode) {
  const structs = [];
  const headerRe =
    /(#\[derive\([^\]]*\bDeserialize\b[^\]]*\)\]\s*(?:#\[[^\]]*\]\s*)*)(?:pub(?:\([^)]*\))?\s+)?struct\s+([A-Za-z_][A-Za-z0-9_]*)(?:<[^>{}]*>)?\s*\{/g;
  let match;
  while ((match = headerRe.exec(rawCode)) !== null) {
    const name = match[2];
    const openIdx = match.index + match[0].length - 1;
    let depth = 1;
    let i = openIdx + 1;
    while (i < rawCode.length && depth > 0) {
      if (rawCode[i] === "{") depth += 1;
      else if (rawCode[i] === "}") depth -= 1;
      i += 1;
    }
    if (depth !== 0) continue;
    const body = rawCode.slice(openIdx + 1, i - 1);
    const fields = [];
    let start = 0;
    let angle = 0;
    let paren = 0;
    let bracket = 0;
    let brace = 0;

    const pushSegment = (segment, offset) => {
      const trimmed = segment.trim();
      if (!trimmed) return;
      const attrs = [];
      let cursor = 0;
      while (cursor < trimmed.length) {
        const wsMatch = /^\s*(?:\/\/[^\n]*\n\s*)*/.exec(trimmed.slice(cursor));
        if (wsMatch) cursor += wsMatch[0].length;
        if (trimmed.startsWith("#[", cursor)) {
          let attrDepth = 1;
          let k = cursor + 2;
          while (k < trimmed.length && attrDepth > 0) {
            if (trimmed[k] === "[") attrDepth += 1;
            else if (trimmed[k] === "]") attrDepth -= 1;
            k += 1;
          }
          attrs.push(trimmed.slice(cursor, k));
          cursor = k;
          continue;
        }
        break;
      }
      const rest = trimmed.slice(cursor).trim();
      const fieldMatch = /^(?:pub(?:\([^)]*\))?\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*:\s*([\s\S]+)$/.exec(
        rest,
      );
      if (fieldMatch) {
        fields.push({
          name: fieldMatch[1],
          type: fieldMatch[2].replace(/\s+/g, " ").trim(),
          attrsText: attrs.join("\n"),
          line: lineNumberAt(rawCode, openIdx + 1 + offset + cursor),
        });
      }
    };

    for (let j = 0; j < body.length; j += 1) {
      const ch = body[j];
      if (ch === "<") angle += 1;
      else if (ch === ">" && angle > 0) angle -= 1;
      else if (ch === "(") paren += 1;
      else if (ch === ")" && paren > 0) paren -= 1;
      else if (ch === "[") bracket += 1;
      else if (ch === "]" && bracket > 0) bracket -= 1;
      else if (ch === "{") brace += 1;
      else if (ch === "}" && brace > 0) brace -= 1;
      else if (ch === "," && angle === 0 && paren === 0 && bracket === 0 && brace === 0) {
        pushSegment(body.slice(start, j), start);
        start = j + 1;
      }
    }
    pushSegment(body.slice(start), start);
    structs.push({ name, fields });
  }
  return structs;
}

export function checkMigrationJsonDeserializers(rootDir = process.cwd()) {
  const resolvedRoot = path.resolve(rootDir);
  const { keys, keySources } = extractNestedJsonObjectKeys(resolvedRoot);
  const keySet = new Set(keys);
  const violations = [];
  let scanned = 0;

  if (keySet.size === 0) {
    return { violations, stats: { keys, scanned } };
  }

  const backendDir = path.join(resolvedRoot, "backend");
  if (!fs.existsSync(backendDir)) {
    return { violations, stats: { keys, scanned } };
  }

  const crateDirs = fs
    .readdirSync(backendDir, { withFileTypes: true })
    .filter((entry) => entry.isDirectory())
    .map((entry) => path.join(backendDir, entry.name, "src"))
    .filter((dir) => fs.existsSync(dir))
    .sort((a, b) => a.localeCompare(b));

  for (const srcDir of crateDirs) {
    for (const file of walkRustFiles(srcDir)) {
      if (isExplicitlyTestOnlyRustFile(resolvedRoot, file)) continue;
      const raw = fs.readFileSync(file, "utf8");
      const stripped = stripCommentsAndCfgTestKeepStrings(raw);
      const masked = maskRustNonCode(stripped);
      if (
        !stripped.includes("release_meta_json") &&
        !stripped.includes("capability_meta_json")
      ) {
        continue;
      }
      scanned += 1;
      const rel = toPosix(path.relative(resolvedRoot, file));
      // Parse attributes directly from stripped (keeping attribute strings intact).
      const structs = extractDeserializeStructs(stripped);
      // Sanity: ignore structs only present in masked-out literals.
      for (const s of structs) {
        if (!masked.includes(`struct ${s.name}`)) continue;
        for (const f of s.fields) {
          if (!keySet.has(f.name)) continue;
          const compactType = f.type.replace(/\s+/g, "");
          if (compactType !== "String" && compactType !== "Option<String>") continue;
          if (/deserialize_with\s*=/.test(f.attrsText)) continue;
          const sources = (keySources.get(f.name) ?? []).join(", ");
          violations.push({
            rule: RULE_MIGRATION_JSON_STRING_DESERIALIZER,
            file: rel,
            line: f.line,
            message: `field '${s.name}.${f.name}: ${f.type}' lacks #[serde(deserialize_with = ...)] even though SQLite migration(s) (${sources}) write nested JSON via json(${f.name}); use deserialize_optional_json_string_flexible`,
          });
        }
      }
    }
  }

  return { violations, stats: { keys, scanned } };
}

export function formatViolation(v) {
  return `${v.file}:${v.line} [${v.rule}] ${v.message}`;
}

const isDirectExecution =
  process.argv[1] &&
  fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  const targetRoot = process.argv[2] ? path.resolve(process.argv[2]) : process.cwd();
  const { violations, stats } = checkMigrationJsonDeserializers(targetRoot);
  if (violations.length > 0) {
    console.error(
      `Migration JSON deserializer guard failed (${violations.length} violation(s)):`,
    );
    for (const v of violations) {
      console.error(`  ${formatViolation(v)}`);
    }
    process.exit(1);
  }
  console.log(
    `Migration JSON deserializer guard passed (nested keys: [${stats.keys.join(", ")}], scanned meta Rust files: ${stats.scanned})`,
  );
}
