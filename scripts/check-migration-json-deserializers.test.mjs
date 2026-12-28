#!/usr/bin/env node

import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import {
  RULE_MIGRATION_JSON_STRING_DESERIALIZER,
  checkMigrationJsonDeserializers,
  extractNestedJsonObjectKeys,
  formatViolation,
} from "./check-migration-json-deserializers.mjs";

function writeTempFile(root, relPath, content) {
  const full = path.join(root, relPath);
  fs.mkdirSync(path.dirname(full), { recursive: true });
  fs.writeFileSync(full, content, "utf8");
}

function withFixtureRepo(fn) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "assetiweave-migration-json-guard-"));
  try {
    fn(root);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
}

test("fault-injection: catches bare Option<String> for migration-nested source_json in release_meta_json (real #541 regression)", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "backend/asset_core/migrations/20261031000001_test.sql",
      [
        "SELECT json_object(",
        "  'source_json', CASE WHEN source_json IS NOT NULL THEN json(source_json) ELSE NULL END",
        ") AS release_meta_json;",
      ].join("\n"),
    );
    writeTempFile(
      root,
      "backend/conversations/src/adapters/package_releases.rs",
      [
        "#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]",
        "pub(super) struct ConversationAdapterReleaseMeta {",
        "    pub source_json: Option<String>,",
        "}",
        "fn read() { let _ = \"release_meta_json\"; }",
      ].join("\n"),
    );
    const { violations } = checkMigrationJsonDeserializers(root);
    assert.equal(violations.length, 1, violations.map(formatViolation).join(" | "));
    assert.equal(violations[0].rule, RULE_MIGRATION_JSON_STRING_DESERIALIZER);
    assert.match(violations[0].message, /deserialize_optional_json_string_flexible/);
    assert.match(violations[0].message, /20261031000001_test\.sql/);
  });
});

test("allows migration-nested JSON field when deserialize_with is declared", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "backend/asset_core/migrations/20261031000001_test.sql",
      "SELECT json_object('source_json', json(source_json)) AS release_meta_json;\n",
    );
    writeTempFile(
      root,
      "backend/conversations/src/adapters/package_releases.rs",
      [
        "#[derive(serde::Deserialize)]",
        "struct ConversationAdapterReleaseMeta {",
        "    #[serde(",
        "        default,",
        '        deserialize_with = "row_mappers::deserialize_optional_json_string_flexible"',
        "    )]",
        "    pub source_json: Option<String>,",
        "}",
        "fn read() { let _ = \"release_meta_json\"; }",
      ].join("\n"),
    );
    const { violations } = checkMigrationJsonDeserializers(root);
    assert.equal(violations.length, 0, violations.map(formatViolation).join(" | "));
  });
});

test("real repository passes migration JSON deserializer guard and discovers release_meta keys", () => {
  const repoRoot = path.resolve(import.meta.dirname, "..");
  const { keys } = extractNestedJsonObjectKeys(repoRoot);
  assert.ok(keys.includes("adapter_manifest_json"), `missing adapter_manifest_json in [${keys.join(", ")}]`);
  assert.ok(keys.includes("source_json"), `missing source_json in [${keys.join(", ")}]`);
  const { violations, stats } = checkMigrationJsonDeserializers(repoRoot);
  assert.equal(violations.length, 0, violations.map(formatViolation).join("\n"));
  assert.ok(stats.scanned >= 1);
});
