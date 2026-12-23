#!/usr/bin/env node

import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { stripTestOnlyItemsPreservingLiterals } from "./rust-test-files.mjs";

/**
 * #501 / ADR-0029 (T05)：SQL 表归属与写入门禁。
 *
 * 1. Schema 全覆盖：重放/解析 `backend/asset_core/migrations/*.sql` 的 DDL，
 *    确认每张现存表都在 `scripts/table-ownership.json` 登记。
 * 2. DML 写归属：扫描全仓生产 Rust 文件中的 INSERT/UPDATE/DELETE/REPLACE，
 *    校验写入路径属于 owner crate、`allowed_paths_in_asset_core` 过渡白名单
 *    或启动期 bootstrap 白名单；`deprecated_readonly` 僵尸表一律禁写。
 */

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(SCRIPT_DIR, "..");
export const DEFAULT_OWNERSHIP_PATH = path.join(SCRIPT_DIR, "table-ownership.json");
export const DEFAULT_MIGRATIONS_DIR = path.join("backend", "asset_core", "migrations");
export const DEPRECATED_READONLY_OWNER = "deprecated_readonly";

const SKIP_DIRS = new Set([
  "node_modules",
  "target",
  "dist",
  "build",
  "gen",
  "coverage",
  ".git",
  ".worktrees",
  ".cargo-target",
  ".worktree-state",
  ".tauri",
  "tests",
  "test-fixtures",
  "fixtures",
]);

function toPosix(value) {
  return value.split(path.sep).join("/");
}

function normalizeRepoPath(value) {
  return toPosix(String(value ?? "").trim()).replace(/^\.\//, "");
}

function isIgnoredProductionRustFile(relativePath) {
  return (
    relativePath.endsWith("_tests.rs") ||
    relativePath.endsWith("/tests.rs") ||
    relativePath === "tests.rs" ||
    /(^|\/)test_support[^/]*\.rs$/.test(relativePath)
  );
}

export function loadTableOwnership(ownershipPath = DEFAULT_OWNERSHIP_PATH) {
  const raw = fs.readFileSync(ownershipPath, "utf8");
  const parsed = JSON.parse(raw);
  if (!parsed || typeof parsed !== "object" || !parsed.tables || typeof parsed.tables !== "object") {
    throw new Error(`${ownershipPath}: expected top-level "tables" object`);
  }
  return parsed;
}

function blankNonNewlineRange(chars, start, end) {
  for (let index = start; index < end; index += 1) {
    if (chars[index] !== "\n" && chars[index] !== "\r") chars[index] = " ";
  }
}

function stripRustCommentsPreservingStrings(source) {
  const chars = source.split("");
  let index = 0;
  while (index < source.length) {
    const ch = source[index];
    if (ch === "/" && source[index + 1] === "/") {
      const start = index;
      while (index < source.length && source[index] !== "\n") index += 1;
      blankNonNewlineRange(chars, start, index);
      continue;
    }
    if (ch === "/" && source[index + 1] === "*") {
      const start = index;
      let depth = 1;
      index += 2;
      while (index < source.length && depth > 0) {
        if (source.startsWith("/*", index)) {
          depth += 1;
          index += 2;
        } else if (source.startsWith("*/", index)) {
          depth -= 1;
          index += 2;
        } else {
          index += 1;
        }
      }
      blankNonNewlineRange(chars, start, index);
      continue;
    }

    // Raw string literals: r"...", r#"..."#, br#"..."#.
    const rawPrefix = source.slice(index).match(/^(br|r)(#*)"/);
    if (rawPrefix) {
      const hashes = rawPrefix[2];
      const start = index;
      index += rawPrefix[0].length;
      const terminator = `"${hashes}`;
      const closeIndex = source.indexOf(terminator, index);
      index = closeIndex >= 0 ? closeIndex + terminator.length : source.length;
      continue;
    }

    if (ch === '"') {
      index += 1;
      let escaped = false;
      while (index < source.length) {
        const current = source[index];
        index += 1;
        if (escaped) escaped = false;
        else if (current === "\\") escaped = true;
        else if (current === '"') break;
      }
      continue;
    }

    if (ch === "'" && /^'(?:\\.|[^'\\])'/.test(source.slice(index))) {
      index += source.slice(index).match(/^'(?:\\.|[^'\\])'/)[0].length;
      continue;
    }

    index += 1;
  }
  return chars.join("");
}

function stripSqlCommentsPreservingNewlines(sql) {
  const chars = sql.split("");
  let index = 0;
  while (index < sql.length) {
    const ch = sql[index];
    // Only SQL single-quoted literals and bracketed identifiers are protected here:
    // double quotes are Rust string delimiters in the scanned source and must stay
    // transparent so inline `--` / `/* */` comments inside SQL strings are removed.
    if (ch === "'" || ch === "`") {
      const quote = ch;
      index += 1;
      while (index < sql.length) {
        if (sql[index] === quote) {
          if (sql[index + 1] === quote) {
            index += 2;
            continue;
          }
          index += 1;
          break;
        }
        index += 1;
      }
      continue;
    }
    if (ch === "[") {
      while (index < sql.length && sql[index] !== "]") index += 1;
      index += 1;
      continue;
    }
    if (ch === "-" && sql[index + 1] === "-") {
      const start = index;
      while (index < sql.length && sql[index] !== "\n") index += 1;
      blankNonNewlineRange(chars, start, index);
      continue;
    }
    if (ch === "/" && sql[index + 1] === "*") {
      const start = index;
      const closeIndex = sql.indexOf("*/", index + 2);
      index = closeIndex >= 0 ? closeIndex + 2 : sql.length;
      blankNonNewlineRange(chars, start, index);
      continue;
    }
    index += 1;
  }
  return chars.join("");
}

export function collectSchemaTables(rootDir = REPO_ROOT, migrationsDir = DEFAULT_MIGRATIONS_DIR) {
  const absoluteDir = path.join(rootDir, migrationsDir);
  const tables = new Set();
  if (!fs.existsSync(absoluteDir)) return tables;

  const files = fs
    .readdirSync(absoluteDir)
    .filter((name) => name.endsWith(".sql"))
    .sort();

  const ddlPattern =
    /\bCREATE\s+(TEMP(?:ORARY)?\s+|VIRTUAL\s+)?TABLE\s+(?:IF\s+NOT\s+EXISTS\s+)?(?:(?:main|temp)\s*\.\s*)?[`"[]?([A-Za-z_][A-Za-z0-9_]*)[`"\]]?|\bDROP\s+TABLE\s+(?:IF\s+EXISTS\s+)?(?:(?:main|temp)\s*\.\s*)?[`"[]?([A-Za-z_][A-Za-z0-9_]*)[`"\]]?|\bALTER\s+TABLE\s+(?:IF\s+EXISTS\s+)?(?:(?:main|temp)\s*\.\s*)?[`"[]?([A-Za-z_][A-Za-z0-9_]*)[`"\]]?\s+RENAME\s+TO\s+(?:(?:main|temp)\s*\.\s*)?[`"[]?([A-Za-z_][A-Za-z0-9_]*)[`"\]]?/gi;

  for (const file of files) {
    const sql = stripSqlCommentsPreservingNewlines(
      fs.readFileSync(path.join(absoluteDir, file), "utf8"),
    );
    let match;
    ddlPattern.lastIndex = 0;
    while ((match = ddlPattern.exec(sql)) !== null) {
      if (match[2] !== undefined) {
        const modifier = (match[1] ?? "").toUpperCase();
        // TEMP/VIRTUAL tables are transient migration scratch structures, never durable schema.
        if (modifier.includes("TEMP") || modifier.includes("VIRTUAL")) continue;
        tables.add(match[2]);
      } else if (match[3] !== undefined) {
        tables.delete(match[3]);
      } else if (match[4] !== undefined && match[5] !== undefined) {
        tables.delete(match[4]);
        tables.add(match[5]);
      }
    }
  }

  return tables;
}

function walkRustFiles(directory, rootDir, out) {
  if (!fs.existsSync(directory)) return;
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    if (entry.name.startsWith(".") || SKIP_DIRS.has(entry.name)) continue;
    const full = path.join(directory, entry.name);
    if (entry.isDirectory()) {
      walkRustFiles(full, rootDir, out);
    } else if (entry.isFile() && entry.name.endsWith(".rs")) {
      const relativePath = toPosix(path.relative(rootDir, full));
      if (isIgnoredProductionRustFile(relativePath)) continue;
      out.push({ full, relativePath });
    }
  }
}

export function collectProductionRustFiles(rootDir = REPO_ROOT) {
  const files = [];
  for (const top of ["backend", "desktop"]) {
    walkRustFiles(path.join(rootDir, top), rootDir, files);
  }
  return files.sort((a, b) => a.relativePath.localeCompare(b.relativePath));
}

const DML_PATTERN =
  /\b(INSERT(?:\s+OR\s+[A-Z]+)?\s+INTO|REPLACE\s+INTO|DELETE\s+FROM|UPDATE(?:\s+OR\s+[A-Z]+)?)\s+(?:(main|temp)\s*\.\s*)?[`"[]?([A-Za-z_][A-Za-z0-9_]*)[`"\]]?/gi;

function lineNumberAt(source, index) {
  let line = 1;
  for (let i = 0; i < index; i += 1) {
    if (source[i] === "\n") line += 1;
  }
  return line;
}

export function scanDmlWrites(rootDir = REPO_ROOT, knownTables = null) {
  const files = collectProductionRustFiles(rootDir);
  const writes = [];
  for (const { full, relativePath } of files) {
    const raw = fs.readFileSync(full, "utf8");
    const withoutTestItems = stripTestOnlyItemsPreservingLiterals(raw);
    const code = stripSqlCommentsPreservingNewlines(
      stripRustCommentsPreservingStrings(withoutTestItems),
    );
    let match;
    DML_PATTERN.lastIndex = 0;
    while ((match = DML_PATTERN.exec(code)) !== null) {
      const qualifier = (match[2] ?? "").toLowerCase();
      if (qualifier === "temp") continue;
      const table = match[3];
      // Internal sqlx migration ledger is framework-owned, not business schema.
      if (table.startsWith("_sqlx_migrations")) continue;
      if (knownTables && !knownTables.has(table)) continue;
      writes.push({
        table,
        file: relativePath,
        line: lineNumberAt(code, match.index),
        op: match[1].replace(/\s+/g, " ").trim().toUpperCase(),
      });
    }
  }
  return { scannedFiles: files.length, writes };
}

function matchesAllowedPath(filePath, rawEntry) {
  let entry = normalizeRepoPath(rawEntry);
  if (!entry) return false;
  // Accept both repo-relative paths and asset_core src-relative shorthand.
  if (!entry.startsWith("backend/")) {
    entry = `backend/asset_core/src/${entry}`;
  }
  if (entry.endsWith("/")) return filePath.startsWith(entry);
  return filePath === entry;
}

function isPathAccepted(filePath, entry, bootstrapAllowlist) {
  const owner = entry.owner_crate;
  if (owner === DEPRECATED_READONLY_OWNER) return false;
  if (owner === "asset_core") {
    if (
      (entry.allowed_paths_in_asset_core ?? []).some((allowed) =>
        matchesAllowedPath(filePath, allowed),
      )
    ) {
      return true;
    }
    return bootstrapAllowlist.some((allowed) => matchesAllowedPath(filePath, allowed));
  }
  if (owner && filePath.startsWith(`backend/${owner}/`)) {
    const ownerPaths = entry.allowed_paths_in_owner ?? [];
    if (ownerPaths.length === 0) return true;
    return ownerPaths.some((allowed) => matchesAllowedPath(filePath, allowed));
  }
  if (
    (entry.allowed_paths_in_asset_core ?? []).some((allowed) =>
      matchesAllowedPath(filePath, allowed),
    )
  ) {
    return true;
  }
  return bootstrapAllowlist.some((allowed) => matchesAllowedPath(filePath, allowed));
}

export function checkTableOwnership(rootDir = REPO_ROOT, ownership = loadTableOwnership()) {
  const root = path.resolve(rootDir);
  const schemaTables = collectSchemaTables(root);
  const violations = [];
  const tables = ownership.tables ?? {};
  const bootstrapAllowlist = ownership.bootstrap_migration_allowlist ?? [];

  for (const table of [...schemaTables].sort()) {
    if (!Object.hasOwn(tables, table)) {
      violations.push({
        rule: "unregistered-schema-table",
        table,
        message: `schema table "${table}" is not registered in scripts/table-ownership.json`,
      });
    }
  }
  for (const table of Object.keys(tables).sort()) {
    if (!schemaTables.has(table)) {
      violations.push({
        rule: "stale-ownership-entry",
        table,
        message: `scripts/table-ownership.json registers "${table}" but no migration produces it`,
      });
    }
  }

  const knownTables = new Set(Object.keys(tables));
  const { scannedFiles, writes } = scanDmlWrites(root, knownTables);
  for (const write of writes) {
    const entry = tables[write.table];
    if (!entry || !entry.owner_crate) {
      violations.push({
        rule: "missing-owner-crate",
        ...write,
        message: `${write.file}:${write.line}: ${write.op} on "${write.table}" has no owner_crate`,
      });
      continue;
    }
    if (entry.owner_crate === DEPRECATED_READONLY_OWNER) {
      violations.push({
        rule: "write-deprecated-readonly",
        ...write,
        message: `${write.file}:${write.line}: ${write.op} on deprecated_readonly table "${write.table}" is forbidden`,
      });
      continue;
    }
    if (!isPathAccepted(write.file, entry, bootstrapAllowlist)) {
      violations.push({
        rule: "cross-slice-sql-write",
        ...write,
        message: `${write.file}:${write.line}: ${write.op} on "${write.table}" crosses slice ownership (owner=${entry.owner_crate})`,
      });
    }
  }

  return {
    schemaTables: [...schemaTables].sort(),
    scannedFiles,
    writeCount: writes.length,
    writes,
    violations,
  };
}

function main() {
  const root = process.argv[2] ? path.resolve(process.argv[2]) : REPO_ROOT;
  let ownership;
  try {
    ownership = loadTableOwnership();
  } catch (error) {
    console.error(`SQL 表归属守卫失败：无法读取 table-ownership.json：${error.message}`);
    process.exit(1);
  }
  const report = checkTableOwnership(root, ownership);
  if (report.violations.length > 0) {
    console.error(`SQL 表归属守卫失败：发现 ${report.violations.length} 处违规：`);
    for (const violation of report.violations) {
      console.error(`  [${violation.rule}] ${violation.message}`);
    }
    process.exit(1);
  }
  console.log(
    `SQL 表归属守卫通过：登记 ${Object.keys(ownership.tables).length} 张表（含 ${ownership.bootstrap_migration_allowlist?.length ?? 0} 个 bootstrap 白名单），扫描 ${report.scannedFiles} 个生产 Rust 文件、${report.writeCount} 处 DML 写入`,
  );
}

const isDirectExecution =
  process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  main();
}
