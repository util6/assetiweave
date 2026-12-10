import test from "node:test";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import path from "node:path";

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

async function load(adapter, file) {
  return import(path.join(repoRoot, "builtin-assets/adapters", adapter, "src/lib", file));
}

const INTERNAL = [
  "/Users/me/.assetiweave/cache/execution-scratch/execution-8f1c",
  "/Users/me/.assetiweave/cache/probe/4242-0",
  "/var/folders/xy/T/assetiweave-probe/4242-0",
];

const USER = [
  "/Users/me/code/my-probe",
  "/Users/me/code/probe-x",
  "/Users/me/code/probe",
  "/Users/me/code/probing",
  "/Users/me/code/execution-scratchpad",
];

const PATH_ADAPTERS = [
  "antigravity",
  "claude-code",
  "codex",
  "opencode",
  "codebuddy",
  "zcode",
];

for (const adapter of PATH_ADAPTERS) {
  test(`${adapter} ignores the engine's own scratch, probe and execution workspaces`, async () => {
    const { isInternalExecutionPath } = await load(adapter, "paths.mjs");
    for (const value of INTERNAL) {
      assert.equal(
        isInternalExecutionPath(value),
        true,
        `${adapter} must ignore ${value}`,
      );
    }
  });

  test(`${adapter} never swallows a genuine user project directory whose name contains "probe"`, async () => {
    const { isInternalExecutionPath } = await load(adapter, "paths.mjs");
    for (const value of USER) {
      assert.equal(
        isInternalExecutionPath(value),
        false,
        `${adapter} must keep the user project ${value}`,
      );
    }
  });
}

test("codebuddy and zcode treat a bare internal directory name as internal", async () => {
  for (const adapter of ["codebuddy", "zcode"]) {
    const { isInternalExecutionDirName } = await load(adapter, "paths.mjs").catch(
      () => ({}),
    );
    if (!isInternalExecutionDirName) continue;
    assert.equal(isInternalExecutionDirName("execution-scratch"), true);
    assert.equal(isInternalExecutionDirName("assetiweave-probe"), true);
    // A bare `probe` directory name is a plausible user project and must stay untouched.
    assert.equal(isInternalExecutionDirName("probe"), false);
    assert.equal(isInternalExecutionDirName("my-probe"), false);
  }
});

test("the Codex SQL thread filter narrows its probe match to a real path segment", async () => {
  const source = await import("node:fs").then((fs) =>
    fs.readFileSync(
      path.join(
        repoRoot,
        "builtin-assets/adapters/codex/src/hosts/codex/sqlite-threads.mjs",
      ),
      "utf8",
    ),
  );
  assert.ok(
    source.includes("LIKE '%/probe/%'"),
    "a bare `%probe%` LIKE would drop user threads from any project whose name contains probe",
  );
  assert.ok(source.includes("execution-scratch"));
  assert.ok(source.includes("assetiweave-probe"));
});
