#!/usr/bin/env node

import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { scanForTenants } from "./check-no-tenants.mjs";

function writeTempFile(root, relPath, content) {
  const full = path.join(root, relPath);
  fs.mkdirSync(path.dirname(full), { recursive: true });
  fs.writeFileSync(full, content, "utf8");
}

function withFixtureRepo(fn) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "assetiweave-no-tenants-"));
  try {
    fn(root);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
}

function formatHits(hits) {
  return hits.map((hit) => `${hit.file}:${hit.line}:${hit.column} ${hit.token}`).join("\n");
}

test("real repository has no retired tenant symbols or surface parameters", () => {
  const repoRoot = path.resolve(import.meta.dirname, "..");
  const { scannedFiles, hits } = scanForTenants(repoRoot);
  assert.equal(hits.length, 0, `expected zero tenant guard hits on real repo, got:\n${formatHits(hits)}`);
  assert.ok(scannedFiles > 0, "expected repository files to be scanned");
});

test("clean cockpit fixture passes", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "frontend/src/app/StateInvalidationBridge.tsx",
      "export function StateInvalidationBridge() { return null; }\n",
    );
    writeTempFile(
      root,
      "backend/cli/src/commands/system.rs",
      "pub fn run() -> &'static str { \"ok\" }\n",
    );
    const { hits } = scanForTenants(root);
    assert.equal(hits.length, 0, `expected clean fixture to pass:\n${formatHits(hits)}`);
  });
});

test("retired tenant commands and frontend symbols fail with exact locations", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "frontend/src/bad.tsx",
      "import { useQueryScope } from './scope';\nconst x = invoke('switch_tenant');\n",
    );
    writeTempFile(
      root,
      "backend/cli/src/bad.rs",
      "pub const CMD: &str = \"aiwc tenant list\";\n",
    );
    writeTempFile(
      root,
      "desktop/src/bad.rs",
      "pub fn create_tenant() {}\n",
    );
    const { hits } = scanForTenants(root);
    assert.equal(hits.length, 4, `expected 4 hits, got:\n${formatHits(hits)}`);
    assert.deepEqual(
      hits.map((h) => h.token).sort(),
      ["aiwc tenant", "create_tenant", "switch_tenant", "useQueryScope"],
    );
  });
});

test("frontend and CLI reject tenantId / tenant_id outside allowlisted compat files", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "frontend/src/types/stateInvalidation.ts",
      "export interface Payload { tenantId?: string; domains: string[]; }\n",
    );
    writeTempFile(
      root,
      "frontend/src/pages/BadPage.tsx",
      "export const q = (tenantId: string) => tenantId;\n",
    );
    writeTempFile(
      root,
      "backend/cli/src/args/bad.rs",
      "pub struct Bad { pub tenant_id: String }\n",
    );
    const { hits } = scanForTenants(root);
    assert.equal(hits.length, 3, `expected 3 surface hits, got:\n${formatHits(hits)}`);
    assert.equal(hits[0].file, "frontend/src/pages/BadPage.tsx");
    assert.equal(hits[2].file, "backend/cli/src/args/bad.rs");
  });
});

test("agent_engine and cli contract snapshot reject retired tenant symbols and params", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "backend/agent_engine/src/bad.rs",
      "pub fn switch_tenant() {}\n",
    );
    writeTempFile(
      root,
      "backend/cli/schema/contract.json",
      JSON.stringify({
        methods: ["list_public_tasks"],
        properties: { tenant_id: {}, all_tenants: {} },
      }),
    );
    const { hits } = scanForTenants(root);
    assert.equal(hits.length, 3, `expected 3 hits, got:\n${formatHits(hits)}`);
    assert.deepEqual(
      hits.map((h) => [h.file, h.token]),
      [
        ["backend/agent_engine/src/bad.rs", "switch_tenant"],
        ["backend/cli/schema/contract.json", "tenant_id"],
        ["backend/cli/schema/contract.json", "all_tenants"],
      ],
    );
  });
});

test("failure proof: rejects pre-fix backend task *_for_tenant / with_tenant_id helpers while ignoring cfg(test)", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "backend/ai_orchestration/src/service.rs",
      `
pub fn lookup(rt: &TaskRuntime, id: &str) {
    let _ = rt.get_for_tenant("default", id);
    let _ = TaskSpec::new(TaskKind::Memory, None).with_tenant_id("default");
}

#[cfg(test)]
mod tests {
    fn ok_in_tests(rt: &TaskRuntime) {
        let _ = rt.get_for_tenant("tenant-a", "t1");
    }
}
`,
    );
    const { hits } = scanForTenants(root);
    assert.deepEqual(
      hits.map((h) => [h.file, h.token]).sort(),
      [
        ["backend/ai_orchestration/src/service.rs", "get_for_tenant"],
        ["backend/ai_orchestration/src/service.rs", "with_tenant_id"],
      ],
    );
  });
});
