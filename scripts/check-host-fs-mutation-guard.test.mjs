#!/usr/bin/env node

import assert from "node:assert/strict";
import path from "node:path";
import test from "node:test";
import {
  scanHostFsMutationGuard,
  scanSourceForHostFsMutationGuard,
} from "./check-host-fs-mutation-guard.mjs";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");

test("failure proof: rejects pre-f554be8f cli_policy_key.rs mutating home_dir without isolation guard", () => {
  const oldCliPolicyKey = `
pub fn load_or_create_cli_policy_key(home_dir: &Path) -> InfraResult<[u8; 32]> {
    let dir = home_dir.join(".runtime");
    fs::create_dir_all(&dir)?;
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    Ok([0u8; 32])
}
`;
  const violations = scanSourceForHostFsMutationGuard(
    oldCliPolicyKey,
    "backend/asset_core/src/host/cli_policy_key.rs",
  );
  assert.equal(violations.length, 1);
  assert.match(violations[0].message, /ensure_test_filesystem_mutation_isolated/);
});

test("allows guarded mutations, read-only files, and cfg(test)-only mutations", () => {
  const guarded = `
pub fn write_key(home_dir: &Path) -> InfraResult<()> {
    crate::runtime::config::ensure_test_filesystem_mutation_isolated(home_dir, "create")?;
    fs::create_dir_all(home_dir)?;
    Ok(())
}
`;
  assert.deepEqual(
    scanSourceForHostFsMutationGuard(guarded, "backend/asset_core/src/host/cli_policy_key.rs"),
    [],
  );

  const readOnlyAndTest = `
pub fn read_key(path: &Path) -> std::io::Result<Vec<u8>> {
    fs::read(path)
}

#[cfg(test)]
mod tests {
    fn setup(path: &Path) {
        let _ = fs::create_dir_all(path);
        let _ = std::fs::File::create(path.join("x"));
    }
}
`;
  assert.deepEqual(
    scanSourceForHostFsMutationGuard(readOnlyAndTest, "backend/asset_core/src/host/reader.rs"),
    [],
  );
});

test("real repository passes host and mounting fs mutation guard", () => {
  const { scannedFiles, violations } = scanHostFsMutationGuard(REPO_ROOT);
  assert.ok(scannedFiles > 0, "expected host/mounting production files to be scanned");
  assert.deepEqual(
    violations,
    [],
    `unexpected host fs mutation guard violations:\n${violations.map((v) => v.message).join("\n")}`,
  );
});
