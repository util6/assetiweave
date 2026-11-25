import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { assertGuardedAdapterArchitecture } from "./conversation-adapter-packages.mjs";

const repositoryRoot = path.resolve(import.meta.dirname, "..");

test("Package guard: real antigravity adapter passes line limits and self-containment with zero non-exempt warnings", () => {
  const warnings = [];
  const result = assertGuardedAdapterArchitecture(
    "antigravity",
    path.join(repositoryRoot, "builtin-assets/adapters/antigravity"),
    { warn: (msg) => warnings.push(msg) },
  );
  assert.equal(result.guarded, true);
  assert.ok(result.checkedFiles >= 15);
  assert.deepEqual(warnings, []);
});

test("Package guard: enforces 500-line warning, 1000-line hard cap, temporary exemption, and blocks external relative imports", () => {
  const fixture = mkdtempSync(path.join(tmpdir(), "ag-guard-fixture-"));
  try {
    const adapterDir = path.join(fixture, "adapters", "antigravity");
    mkdirSync(path.join(adapterDir, "src"), { recursive: true });

    writeFileSync(path.join(adapterDir, "adapter.mjs"), 'import { ok } from "./src/helper.mjs";\nexport { ok };\n');
    writeFileSync(path.join(adapterDir, "src", "helper.mjs"), `${"const x = 1;\n".repeat(520)}export const ok = x;\n`);
    writeFileSync(path.join(adapterDir, "payload-policy.mjs"), "const big = 1;\n".repeat(1200));

    const warnings = [];
    const warnResult = assertGuardedAdapterArchitecture("antigravity", adapterDir, {
      warn: (msg) => warnings.push(msg),
    });
    assert.equal(warnResult.warnings.length, 1);
    assert.match(warnResult.warnings[0], /src\/helper\.mjs has 521 lines/);

    // Exceeding 1,000 lines fails hard
    writeFileSync(path.join(adapterDir, "src", "helper.mjs"), "const x = 1;\n".repeat(1001));
    assert.throws(
      () => assertGuardedAdapterArchitecture("antigravity", adapterDir, { warn: () => {} }),
      /exceeding hard limit \(1000\)/,
    );

    // Relative import escaping package boundary fails hard
    writeFileSync(path.join(adapterDir, "src", "helper.mjs"), 'import { shared } from "../../../common/payload-policy.mjs";\n');
    assert.throws(
      () => assertGuardedAdapterArchitecture("antigravity", adapterDir, { warn: () => {} }),
      /imports outside package boundary/,
    );
  } finally {
    rmSync(fixture, { force: true, recursive: true });
  }
});
