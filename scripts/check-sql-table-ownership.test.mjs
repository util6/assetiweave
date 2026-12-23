#!/usr/bin/env node

import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import {
  DEFAULT_OWNERSHIP_PATH,
  checkTableOwnership,
  collectSchemaTables,
  loadTableOwnership,
  scanDmlWrites,
} from "./check-sql-table-ownership.mjs";

function writeTempFile(root, relPath, content) {
  const full = path.join(root, relPath);
  fs.mkdirSync(path.dirname(full), { recursive: true });
  fs.writeFileSync(full, content, "utf8");
}

function withFixtureRepo(fn) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "aiw-sql-table-ownership-"));
  try {
    fn(root);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
}

test("real repository registers every schema table and passes DML ownership", () => {
  const repoRoot = path.resolve(import.meta.dirname, "..");
  const ownership = loadTableOwnership(DEFAULT_OWNERSHIP_PATH);
  const report = checkTableOwnership(repoRoot, ownership);

  assert.deepEqual(
    report.violations,
    [],
    `unexpected SQL ownership violations:\n${report.violations.map((v) => `[${v.rule}] ${v.message}`).join("\n")}`,
  );
  assert.equal(report.schemaTables.length, 63, "expected 57 durable tables + 6 transient tables");
  assert.equal(Object.keys(ownership.tables).length, 63);

  const transient = report.schemaTables.filter((name) => name.startsWith("_legacy_v1_"));
  assert.equal(transient.length, 6);
  for (const table of [
    "app_settings",
    "navigation_state",
    "brand_icon_catalog",
    "skills",
    "accounts",
    "web_companion_pairings",
    "conversation_sessions",
    "memory_recall_sessions",
    "teams",
  ]) {
    assert.ok(Object.hasOwn(ownership.tables, table), `missing ownership registry entry: ${table}`);
  }
  for (const table of [
    "teams",
    "team_members",
    "team_runs",
    "team_tasks",
    "team_task_claims",
    "team_mailbox_messages",
    "team_tool_credentials",
  ]) {
    assert.equal(ownership.tables[table].owner_crate, "deprecated_readonly");
  }
});

test("migration DDL parsing handles create/rename/drop and ignores temp/virtual scratch tables", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "backend/asset_core/migrations/001_init.sql",
      [
        "CREATE TABLE keep_me (id TEXT);",
        "CREATE TABLE old_name (id TEXT);",
        "ALTER TABLE old_name RENAME TO new_name;",
        "CREATE TABLE dropped (id TEXT);",
        "DROP TABLE IF EXISTS dropped;",
        "CREATE TEMP TABLE scratch (id TEXT);",
        "CREATE VIRTUAL TABLE fts_idx USING fts5(body);",
        "CREATE TABLE IF NOT EXISTS \"quoted_table\" (id TEXT);",
      ].join("\n"),
    );
    const tables = [...collectSchemaTables(root)].sort();
    assert.deepEqual(tables, ["keep_me", "new_name", "quoted_table"]);
  });
});

test("unregistered schema table fails the guard", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "backend/asset_core/migrations/001_init.sql",
      "CREATE TABLE leaked_table (id TEXT);\n",
    );
    const report = checkTableOwnership(root, {
      tables: {},
      bootstrap_migration_allowlist: [],
    });
    assert.equal(report.violations.length, 1);
    assert.equal(report.violations[0].rule, "unregistered-schema-table");
    assert.equal(report.violations[0].table, "leaked_table");
  });
});

test("cross-slice SQL write is rejected unless owner path or explicit asset_core allowance matches", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "backend/asset_core/migrations/001_init.sql",
      "CREATE TABLE skills (id TEXT);\nCREATE TABLE skill_sources (id TEXT);\n",
    );
    const ownership = {
      tables: {
        skills: {
          owner_crate: "skills",
          allowed_paths_in_asset_core: ["backend/asset_core/src/store/catalog/"],
        },
        skill_sources: {
          owner_crate: "skills",
          allowed_paths_in_asset_core: ["backend/asset_core/src/store/catalog/"],
        },
      },
      bootstrap_migration_allowlist: [],
    };

    writeTempFile(
      root,
      "backend/asset_core/src/store/catalog/allowed.rs",
      'pub fn save() { sqlx::query("INSERT INTO skills (id) VALUES (?1)"); }\n',
    );
    writeTempFile(
      root,
      "backend/asset_core/src/store/rogue.rs",
      'pub fn overwrite() { sqlx::query("UPDATE skills SET id = ?1 WHERE id = ?2"); }\n',
    );
    writeTempFile(
      root,
      "backend/asset_core/src/store/rogue_delete.rs",
      'pub fn remove() { sqlx::query("DELETE FROM skill_sources WHERE id = ?1"); }\n',
    );

    const report = checkTableOwnership(root, ownership);
    assert.deepEqual(
      report.violations.map((v) => ({
        rule: v.rule,
        file: v.file,
        table: v.table,
      })),
      [
        {
          rule: "cross-slice-sql-write",
          file: "backend/asset_core/src/store/rogue_delete.rs",
          table: "skill_sources",
        },
        {
          rule: "cross-slice-sql-write",
          file: "backend/asset_core/src/store/rogue.rs",
          table: "skills",
        },
      ],
    );

    // Once the slice crate exists, its own backend/<crate>/ path is accepted.
    writeTempFile(
      root,
      "backend/skills/src/store.rs",
      'pub fn save() { sqlx::query("INSERT INTO skills (id) VALUES (?1)"); }\n',
    );
    const afterMigration = checkTableOwnership(root, ownership);
    assert.ok(
      afterMigration.violations.every((v) => !v.file.startsWith("backend/skills/")),
      "owner crate path must be accepted",
    );
  });
});

test("deprecated_readonly tables reject every write even from bootstrap allowlist", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "backend/asset_core/migrations/001_init.sql",
      "CREATE TABLE teams (id TEXT);\n",
    );
    const ownership = {
      tables: {
        teams: { owner_crate: "deprecated_readonly", allowed_paths_in_asset_core: [] },
      },
      bootstrap_migration_allowlist: ["backend/asset_core/src/store/database.rs"],
    };
    writeTempFile(
      root,
      "backend/asset_core/src/store/database.rs",
      'pub fn cleanup() { sqlx::query("DELETE FROM teams WHERE id = ?1"); }\n',
    );

    const report = checkTableOwnership(root, ownership);
    assert.equal(report.violations.length, 1);
    assert.equal(report.violations[0].rule, "write-deprecated-readonly");
    assert.equal(report.violations[0].table, "teams");
  });
});

test("inline #[cfg(test)] items and SQL comments are ignored while real writes are detected", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "backend/asset_core/migrations/001_init.sql",
      [
        "CREATE TABLE app_settings (id TEXT);",
        "CREATE TABLE conversation_sessions (id TEXT);",
      ].join("\n"),
    );
    writeTempFile(
      root,
      "backend/asset_core/src/store/mixed.rs",
      [
        "// UPDATE app_settings SET id = 1 -- Rust comment",
        'pub fn real() { sqlx::query("/* comment */ UPDATE main.app_settings SET id = ?1"); }',
        'pub fn temp_scratch() { sqlx::query("INSERT INTO temp._merge_plan_conv VALUES (1)"); }',
        'pub fn comment_only() { sqlx::query("SELECT 1 -- DELETE FROM app_settings\\n"); }',
        "#[cfg(test)]",
        "mod tests {",
        '    fn test_only() { sqlx::query("DELETE FROM conversation_sessions"); }',
        "}",
      ].join("\n"),
    );

    const { writes } = scanDmlWrites(root, new Set(["app_settings", "conversation_sessions"]));
    assert.deepEqual(
      writes.map((w) => ({ table: w.table, file: w.file, line: w.line, op: w.op })),
      [
        {
          table: "app_settings",
          file: "backend/asset_core/src/store/mixed.rs",
          line: 2,
          op: "UPDATE",
        },
      ],
    );
  });
});

test("asset_core own tables and owner-scoped transient tables enforce exact file paths", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "backend/asset_core/migrations/001_init.sql",
      [
        "CREATE TABLE app_settings (id TEXT);",
        "CREATE TABLE _legacy_v1_conversation_sessions (id TEXT);",
      ].join("\n"),
    );
    const ownership = {
      tables: {
        app_settings: {
          owner_crate: "asset_core",
          allowed_paths_in_asset_core: ["backend/asset_core/src/db/settings_repo.rs"],
        },
        _legacy_v1_conversation_sessions: {
          owner_crate: "conversations",
          allowed_paths_in_owner: ["backend/conversations/src/store/three_tier/migration.rs"],
          allowed_paths_in_asset_core: [],
        },
      },
      bootstrap_migration_allowlist: [],
    };
    writeTempFile(
      root,
      "backend/asset_core/src/db/settings_repo.rs",
      'pub fn ok() { sqlx::query("UPDATE app_settings SET id = 1"); }\n',
    );
    writeTempFile(
      root,
      "backend/asset_core/src/db/settings_repo.rs.bak.rs",
      'pub fn spoof() { sqlx::query("UPDATE app_settings SET id = 1"); }\n',
    );
    writeTempFile(
      root,
      "backend/asset_core/src/db/other.rs",
      'pub fn stray() { sqlx::query("UPDATE app_settings SET id = 1"); }\n',
    );
    writeTempFile(
      root,
      "backend/conversations/src/store/three_tier/migration.rs",
      'pub fn ok() { sqlx::query("DELETE FROM _legacy_v1_conversation_sessions"); }\n',
    );
    writeTempFile(
      root,
      "backend/conversations/src/store/other.rs",
      'pub fn bad() { sqlx::query("DELETE FROM _legacy_v1_conversation_sessions"); }\n',
    );

    const report = checkTableOwnership(root, ownership);
    const offenders = report.violations.map((v) => `${v.table}:${v.file}`).sort();
    assert.deepEqual(offenders, [
      "_legacy_v1_conversation_sessions:backend/conversations/src/store/other.rs",
      "app_settings:backend/asset_core/src/db/other.rs",
      "app_settings:backend/asset_core/src/db/settings_repo.rs.bak.rs",
    ]);
  });
});
