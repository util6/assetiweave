#!/usr/bin/env node

import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { checkCrateExportPolicy } from "./check-crate-export-policy.mjs";

function writeFile(root, relPath, content) {
  const full = path.join(root, relPath);
  fs.mkdirSync(path.dirname(full), { recursive: true });
  fs.writeFileSync(full, content, "utf8");
}

function withTempRepo(fn) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "assetiweave-export-policy-"));
  try {
    fn(dir);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

test("real repository satisfies crate export policy", () => {
  const repoRoot = path.resolve(import.meta.dirname, "..");
  const { violations } = checkCrateExportPolicy(repoRoot, {
    requireLegacyAllowlistExists: true,
  });
  assert.deepEqual(
    violations,
    [],
    `unexpected crate export policy violations:\n${violations.map((v) => v.message).join("\n")}`,
  );
});

test("rejects slice public submodules, wildcard re-exports, and new prelude.rs (reproduces #496 H3)", () => {
  withTempRepo((root) => {
    writeFile(
      root,
      "backend/accounts/src/lib.rs",
      "pub mod store;\nmod service;\npub use service::AccountsService;\n",
    );
    writeFile(
      root,
      "backend/asset_service/src/agents/mod.rs",
      "pub use asset_core::contracts::agents::*;\n",
    );
    writeFile(
      root,
      "backend/asset_service/src/lib.rs",
      "pub mod delegates;\npub mod skills {\n    pub use ::skills::Skill;\n}\n",
    );
    writeFile(root, "backend/accounts/src/prelude.rs", "pub use crate::store::*;\n");

    const { violations } = checkCrateExportPolicy(root);
    assert.ok(
      violations.some((v) => v.rule === "no-public-slice-submodule" && v.file === "backend/accounts/src/lib.rs"),
    );
    assert.ok(
      violations.some((v) => v.rule === "no-root-wildcard-reexport" && v.file === "backend/asset_service/src/agents/mod.rs"),
    );
    assert.ok(
      violations.some((v) => v.rule === "no-public-slice-submodule" && v.file === "backend/asset_service/src/lib.rs"),
    );
    assert.ok(
      violations.some((v) => v.rule === "no-new-prelude-file" && v.file === "backend/accounts/src/prelude.rs"),
    );
  });
});

test("allows cfg-gated test_support in slice crate root", () => {
  withTempRepo((root) => {
    writeFile(
      root,
      "backend/conversations/src/lib.rs",
      'mod domain;\n#[cfg(any(test, feature = "test-support"))]\npub mod test_support;\npub use domain::Id;\n',
    );
    const { violations } = checkCrateExportPolicy(root);
    assert.deepEqual(violations, []);
  });
});

test("rejects rebuilding horizontal domain/store/infra/service directories in slice crates", () => {
  withTempRepo((root) => {
    writeFile(root, "backend/skills/src/domain/mod.rs", "pub struct Skill;\n");
    writeFile(root, "backend/memory/src/service/mod.rs", "pub struct Memory;\n");
    writeFile(root, "backend/conversations/src/search/infra/engine.rs", "pub struct Engine;\n");
    writeFile(root, "backend/skills/src/tests/domain/mod.rs", "pub struct Fixture;\n");
    writeFile(root, "backend/accounts/src/store.rs", "pub struct Account;\n");

    const { violations } = checkCrateExportPolicy(root);
    const dirViolations = violations.filter((v) => v.rule === "no-horizontal-layer-dirs");
    assert.deepEqual(
      dirViolations.map((v) => v.file).sort(),
      [
        "backend/conversations/src/search/infra",
        "backend/memory/src/service",
        "backend/skills/src/domain",
        "backend/skills/src/tests/domain",
      ],
    );
  });
});

test("allows single-file service/store modules and capability dirs in slice crates", () => {
  withTempRepo((root) => {
    writeFile(
      root,
      "backend/skills/src/lib.rs",
      "mod catalog;\nmod service;\n#[cfg(any(test, feature = \"test-support\"))]\npub mod test_support;\n",
    );
    writeFile(root, "backend/skills/src/service.rs", "pub struct SkillsService;\n");
    writeFile(root, "backend/skills/src/catalog/model.rs", "pub struct Skill;\n");
    writeFile(root, "backend/accounts/src/store.rs", "pub struct Account;\n");
    writeFile(root, "backend/conversations/src/storage/three_tier/mod.rs", "pub struct Tier;\n");

    const { violations } = checkCrateExportPolicy(root);
    assert.deepEqual(violations, []);
  });
});

test("rejects agent_engine/agent_providers pub mod, application/infrastructure dirs, and reserved top-level mod names", () => {
  withTempRepo((root) => {
    writeFile(
      root,
      "backend/agent_engine/src/lib.rs",
      "pub mod core;\npub mod drivers;\n",
    );
    writeFile(
      root,
      "backend/agent_providers/src/lib.rs",
      "pub mod service;\n",
    );
    writeFile(root, "backend/agent_engine/src/application/mod.rs", "");
    writeFile(root, "backend/agent_engine/src/infrastructure/mod.rs", "");
    writeFile(root, "desktop/src/main.rs", "mod test;\nfn main() {}\n");

    const { violations } = checkCrateExportPolicy(root);
    assert.ok(
      violations.some(
        (v) =>
          v.rule === "no-public-slice-submodule" &&
          v.file === "backend/agent_engine/src/lib.rs",
      ),
    );
    assert.ok(
      violations.some(
        (v) =>
          v.rule === "no-public-slice-submodule" &&
          v.file === "backend/agent_providers/src/lib.rs",
      ),
    );
    assert.deepEqual(
      violations
        .filter((v) => v.rule === "no-horizontal-layer-dirs")
        .map((v) => v.file)
        .sort(),
      [
        "backend/agent_engine/src/application",
        "backend/agent_engine/src/infrastructure",
      ],
    );
    assert.deepEqual(
      violations
        .filter((v) => v.rule === "no-reserved-top-level-module")
        .map((v) => v.file)
        .sort(),
      ["backend/agent_engine/src/lib.rs", "desktop/src/main.rs"],
    );
  });
});
