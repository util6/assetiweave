#!/usr/bin/env node

import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import {
  ALLOWED_INTEGRATION_TEST_ENTRIES,
  scanRustIntegrationEntries,
} from "./check-rust-integration-entries.mjs";

function writeTempFile(root, relPath, content) {
  const full = path.join(root, relPath);
  fs.mkdirSync(path.dirname(full), { recursive: true });
  fs.writeFileSync(full, content, "utf8");
}

function withFixtureRepo(fn) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "aiw-rust-it-entries-"));
  try {
    fn(root);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
}

test("real repository matches the integration test entry allowlist", () => {
  const repoRoot = path.resolve(import.meta.dirname, "..");
  const { entries, violations } = scanRustIntegrationEntries(repoRoot);
  assert.deepEqual(
    violations,
    [],
    `unexpected integration test entries:\n${violations.map((v) => v.message).join("\n")}`,
  );
  assert.deepEqual(entries, [...ALLOWED_INTEGRATION_TEST_ENTRIES].sort());
});

test("temporary repo rejects unlisted top-level integration test entry and allows submodules", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "Cargo.toml",
      `[workspace]\nmembers = [\n  "backend/asset_service",\n  "backend/cli",\n]\n`,
    );
    writeTempFile(root, "backend/asset_service/Cargo.toml", `[package]\nname = "asset_service"\n`);
    writeTempFile(root, "backend/cli/Cargo.toml", `[package]\nname = "cli"\n`);

    // Allowed entries + nested submodule
    writeTempFile(root, "backend/asset_service/tests/integration_tests.rs", "");
    writeTempFile(root, "backend/asset_service/tests/integration_tests/sub.rs", "");
    writeTempFile(root, "backend/asset_service/tests/providers_live_verify.rs", "");
    writeTempFile(root, "backend/cli/tests/cli_tests.rs", "");
    writeTempFile(root, "backend/cli/tests/cli_tests/sub_cli.rs", "");

    const clean = scanRustIntegrationEntries(root);
    assert.equal(clean.violations.length, 0);

    // Add unlisted top-level integration binary
    writeTempFile(root, "backend/asset_service/tests/rogue_integration_test.rs", "");
    // Add unlisted tests/<subdir>/main.rs binary
    writeTempFile(root, "backend/asset_service/tests/rogue_suite/main.rs", "");
    const dirty = scanRustIntegrationEntries(root);
    assert.equal(dirty.violations.length, 2);
    assert.deepEqual(
      dirty.violations.map((v) => v.file).sort(),
      [
        "backend/asset_service/tests/rogue_integration_test.rs",
        "backend/asset_service/tests/rogue_suite/main.rs",
      ],
    );
  });
});

test("newly added workspace crate is discovered dynamically and scanned for integration test entries", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "Cargo.toml",
      `[workspace]\nmembers = [\n  "backend/asset_service",\n  "backend/skills",\n]\n`,
    );
    writeTempFile(root, "backend/asset_service/Cargo.toml", `[package]\nname = "asset_service"\n`);
    writeTempFile(root, "backend/skills/Cargo.toml", `[package]\nname = "skills"\n`);

    writeTempFile(root, "backend/asset_service/tests/integration_tests.rs", "");
    writeTempFile(root, "backend/skills/tests/rogue_entry.rs", "");

    const dirty = scanRustIntegrationEntries(root);
    assert.deepEqual(
      dirty.violations.map((v) => v.file),
      ["backend/skills/tests/rogue_entry.rs"],
    );

    fs.rmSync(path.join(root, "backend/skills/tests/rogue_entry.rs"));
    const clean = scanRustIntegrationEntries(root);
    assert.equal(clean.violations.length, 0);
  });
});
