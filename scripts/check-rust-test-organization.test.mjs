#!/usr/bin/env node

import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import {
  LEGACY_UNMIRRORED_TESTS_RS_ALLOWLIST,
  checkRustTestOrganization,
  scanInlineUnitTestsInSource,
} from "./check-rust-test-organization.mjs";

function writeFile(root, relPath, content) {
  const full = path.join(root, relPath);
  fs.mkdirSync(path.dirname(full), { recursive: true });
  fs.writeFileSync(full, content, "utf8");
}

function withTempRepo(fn) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "assetiweave-test-org-"));
  try {
    fn(dir);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

test("real repository satisfies Rust test organization policy", () => {
  const repoRoot = path.resolve(import.meta.dirname, "..");
  const { scannedFiles, violations } = checkRustTestOrganization(repoRoot, {
    requireLegacyAllowlistExists: true,
  });
  assert.ok(scannedFiles > 0, "expected production Rust files to be scanned");
  assert.deepEqual(
    violations,
    [],
    `unexpected Rust test organization violations:\n${violations.map((v) => v.message).join("\n")}`,
  );
});

test("rejects new unmirrored tests.rs (reproduces #496 H7)", () => {
  withTempRepo((root) => {
    writeFile(root, "backend/skills/src/service/tests.rs", "#[test]\nfn ok() {}\n");
    const { violations } = checkRustTestOrganization(root);
    assert.equal(violations.length, 1);
    assert.equal(violations[0].rule, "no-new-unmirrored-tests-rs");
    assert.match(violations[0].message, /service_tests\.rs/);
  });
});

test("rejects inline #[cfg(test)] mod with #[test] or #[tokio::test]", () => {
  const sample = `
    pub fn add(a: i32, b: i32) -> i32 { a + b }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn bad() { assert_eq!(add(1, 2), 3); }
    }
  `;
  const violations = scanInlineUnitTestsInSource(sample, "backend/skills/src/math.rs");
  assert.equal(violations.length, 1);
  assert.equal(violations[0].rule, "no-inline-unit-tests");
  assert.match(violations[0].message, /math_tests\.rs/);
});

test("allows #[cfg(test)] helper modules without test functions (e.g. artifact_swap::faults)", () => {
  const sample = `
    #[cfg(test)]
    pub(crate) mod faults {
        use std::cell::Cell;
        thread_local! {
            static FAIL: Cell<bool> = const { Cell::new(false) };
        }
        pub(crate) fn arm() { FAIL.with(|f| f.set(true)); }
    }

    #[cfg(test)]
    #[path = "artifact_swap_tests.rs"]
    mod tests;
  `;
  const violations = scanInlineUnitTestsInSource(sample, "backend/plugin_manager/src/artifact_swap.rs");
  assert.deepEqual(violations, []);
});

test("legacy unmirrored tests.rs allowlist is empty (ratchet locked at zero)", () => {
  assert.deepEqual(LEGACY_UNMIRRORED_TESTS_RS_ALLOWLIST, []);
});

test("rejects directory-module tests.rs even next to a mirrored sibling", () => {
  withTempRepo((root) => {
    writeFile(root, "backend/asset_core/src/runtime/runtime_tests.rs", "#[test]\nfn ok() {}\n");
    writeFile(root, "backend/asset_core/src/runtime/tests.rs", "#[test]\nfn legacy() {}\n");
    const { violations } = checkRustTestOrganization(root);
    assert.equal(violations.length, 1);
    assert.equal(violations[0].rule, "no-new-unmirrored-tests-rs");
    assert.equal(violations[0].file, "backend/asset_core/src/runtime/tests.rs");
    assert.match(violations[0].message, /runtime_tests\.rs/);
  });
});
