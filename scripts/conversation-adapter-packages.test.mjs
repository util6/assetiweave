import assert from "node:assert/strict";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import {
  assertGuardedAdapterArchitecture,
  buildReleaseArtifactUrl,
  pathsEqual,
  selfTestGeneratedCopyDriftDetection,
} from "./conversation-adapter-packages.mjs";

const repositoryRoot = path.resolve(import.meta.dirname, "..");

test("Package guard: real antigravity adapter passes line limits and self-containment with zero warnings", () => {
  const warnings = [];
  const result = assertGuardedAdapterArchitecture(
    "antigravity",
    path.join(repositoryRoot, "builtin-assets/adapters/antigravity"),
    { warn: (msg) => warnings.push(msg) },
  );
  assert.equal(result.guarded, true);
  assert.ok(result.checkedFiles >= 20);
  assert.deepEqual(warnings, []);
});

for (const { adapterId, minCheckedFiles, maxWarnings = 0 } of [
  { adapterId: "codex", minCheckedFiles: 15 },
  { adapterId: "claude-code", minCheckedFiles: 15 },
  { adapterId: "codebuddy", minCheckedFiles: 15 },
  { adapterId: "opencode", minCheckedFiles: 15 },
  { adapterId: "zcode", minCheckedFiles: 13 },
  { adapterId: "chatgpt-web", minCheckedFiles: 5, maxWarnings: 2 },
  { adapterId: "gemini-web", minCheckedFiles: 5, maxWarnings: 2 },
  { adapterId: "qwen-web", minCheckedFiles: 5 },
]) {
  test(`Package guard: real ${adapterId} adapter is guarded by default and passes hard limits and self-containment`, () => {
    const warnings = [];
    const result = assertGuardedAdapterArchitecture(
      adapterId,
      path.join(repositoryRoot, "builtin-assets/adapters", adapterId),
      { warn: (msg) => warnings.push(msg) },
    );
    assert.equal(result.guarded, true);
    assert.ok(result.checkedFiles >= minCheckedFiles);
    assert.ok(warnings.length <= maxWarnings, `unexpected warnings for ${adapterId}: ${warnings.join("; ")}`);
  });
}

test("Package guard: enforces mandatory guard for any new adapter id without allowlist", () => {
  const fixture = mkdtempSync(path.join(tmpdir(), "ag-guard-new-adapter-"));
  try {
    const adapterDir = path.join(fixture, "adapters", "brand-new-adapter");
    mkdirSync(adapterDir, { recursive: true });
    writeFileSync(path.join(adapterDir, "adapter.mjs"), "import { x } from '../../shared/x.mjs';\n");
    assert.throws(
      () => assertGuardedAdapterArchitecture("brand-new-adapter", adapterDir, { warn: () => {} }),
      /imports outside package boundary/,
    );
  } finally {
    rmSync(fixture, { force: true, recursive: true });
  }
});

test("Package guard: enforces 500-line warning, 1000-line hard cap, explicit exemptions injection, and blocks external relative imports", () => {
  const fixture = mkdtempSync(path.join(tmpdir(), "ag-guard-fixture-"));
  try {
    const adapterDir = path.join(fixture, "adapters", "antigravity");
    mkdirSync(path.join(adapterDir, "src"), { recursive: true });

    writeFileSync(path.join(adapterDir, "adapter.mjs"), 'import { ok } from "./src/helper.mjs";\nexport { ok };\n');
    writeFileSync(path.join(adapterDir, "src", "helper.mjs"), `${"const x = 1;\n".repeat(520)}export const ok = x;\n`);
    writeFileSync(path.join(adapterDir, "payload-policy.mjs"), "const big = 1;\n".repeat(1200));

    // Without explicit exemptions, >1000-line payload-policy.mjs fails hard
    assert.throws(
      () => assertGuardedAdapterArchitecture("antigravity", adapterDir, { warn: () => {} }),
      /payload-policy\.mjs has 1200 lines, exceeding hard limit \(1000\)/,
    );

    // With explicit options.exemptions injection, exempted file is skipped while non-exempt 521-line helper warns
    const warnings = [];
    const warnResult = assertGuardedAdapterArchitecture("antigravity", adapterDir, {
      warn: (msg) => warnings.push(msg),
      exemptions: new Set(["payload-policy.mjs"]),
    });
    assert.equal(warnResult.warnings.length, 1);
    assert.match(warnResult.warnings[0], /src\/helper\.mjs has 521 lines/);

    // Exceeding 1,000 lines fails hard
    writeFileSync(path.join(adapterDir, "src", "helper.mjs"), "const x = 1;\n".repeat(1001));
    assert.throws(
      () => assertGuardedAdapterArchitecture("antigravity", adapterDir, {
        warn: () => {},
        exemptions: new Set(["payload-policy.mjs"]),
      }),
      /exceeding hard limit \(1000\)/,
    );

    // Relative import escaping package boundary fails hard
    writeFileSync(path.join(adapterDir, "src", "helper.mjs"), 'import { shared } from "../../../common/payload-policy.mjs";\n');
    assert.throws(
      () => assertGuardedAdapterArchitecture("antigravity", adapterDir, {
        warn: () => {},
        exemptions: new Set(["payload-policy.mjs"]),
      }),
      /imports outside package boundary/,
    );
  } finally {
    rmSync(fixture, { force: true, recursive: true });
  }
});

test("Package guard: rejects external SDK lookups via process.env require", () => {
  const fixture = mkdtempSync(path.join(tmpdir(), "ag-guard-envsdk-"));
  try {
    const adapterDir = path.join(fixture, "adapters", "chatgpt-web");
    mkdirSync(adapterDir, { recursive: true });

    // Literal env lookup inside require(): the classic out-of-package SDK escape.
    writeFileSync(path.join(adapterDir, "web-plugin.cjs"),
      'const sdk = require(process.env.ASSETIWEAVE_WEB_PLUGIN_SDK);\nmodule.exports = sdk;\n'
    );
    assert.throws(
      () => assertGuardedAdapterArchitecture("chatgpt-web", adapterDir, { warn: () => {} }),
      /process\.env/,
    );

    // Variable-indirection form: const p = process.env.X; require(p)
    writeFileSync(path.join(adapterDir, "web-plugin.cjs"),
      'const sdkPath = process.env.ASSETIWEAVE_WEB_PLUGIN_SDK;\nconst sdk = require(sdkPath);\nmodule.exports = sdk;\n'
    );
    assert.throws(
      () => assertGuardedAdapterArchitecture("chatgpt-web", adapterDir, { warn: () => {} }),
      /process\.env/,
    );

    // Any non-literal require cannot be verified as in-package and must fail closed.
    writeFileSync(path.join(adapterDir, "web-plugin.cjs"),
      'const specifier = "./lib/helper.cjs";\nconst sdk = require(specifier);\n'
    );
    assert.throws(
      () => assertGuardedAdapterArchitecture("chatgpt-web", adapterDir, { warn: () => {} }),
      /dynamically/,
    );

    // The bundled literal copy is accepted.
    writeFileSync(path.join(adapterDir, "web-plugin.cjs"),
      'const sdk = require("./web-plugin-sdk.cjs");\nmodule.exports = sdk;\n'
    );
    assert.doesNotThrow(
      () => assertGuardedAdapterArchitecture("chatgpt-web", adapterDir, { warn: () => {} }),
    );
  } finally {
    rmSync(fixture, { force: true, recursive: true });
  }
});

test("Package guard: rejects createRequire call-expression indirection used by the web adapters", () => {
  const fixture = mkdtempSync(path.join(tmpdir(), "ag-guard-createrequire-"));
  try {
    const adapterDir = path.join(fixture, "adapters", "chatgpt-web");
    mkdirSync(adapterDir, { recursive: true });

    // The exact shape the web adapters used: createRequire(__filename)(variable)
    writeFileSync(path.join(adapterDir, "web-plugin.cjs"),
      'const { createRequire } = require("node:module");\n'
      + 'const legacy = process.env.ASSETIWEAVE_WEB_PLUGIN_SDK;\n'
      + 'const sdk = createRequire(__filename)(legacy.trim());\n'
      + "module.exports = sdk;\n"
    );
    assert.throws(
      () => assertGuardedAdapterArchitecture("chatgpt-web", adapterDir, { warn: () => {} }),
      (error) => /createRequire/.test(error.message)
        && /web-plugin\.cjs/.test(error.message)
        && error.message.includes("createRequire(__filename)(legacy.trim())"),
    );

    // Member-access form: module.createRequire(...)(...)
    writeFileSync(path.join(adapterDir, "web-plugin.cjs"),
      'const m = require("node:module");\n'
      + 'const sdkPath = "./sdk.cjs";\n'
      + 'const sdk = m.createRequire(__filename)(sdkPath);\n'
      + "module.exports = sdk;\n"
    );
    assert.throws(
      () => assertGuardedAdapterArchitecture("chatgpt-web", adapterDir, { warn: () => {} }),
      (error) => /createRequire/.test(error.message) && /web-plugin\.cjs/.test(error.message),
    );
  } finally {
    rmSync(fixture, { force: true, recursive: true });
  }
});

test("Package guard: rejects aliased createRequire loaders even when the specifier is a literal", () => {
  const fixture = mkdtempSync(path.join(tmpdir(), "ag-guard-createrequire-alias-"));
  try {
    const adapterDir = path.join(fixture, "adapters", "gemini-web");
    mkdirSync(adapterDir, { recursive: true });

    // Renamed binding, so a detector keyed on the call name alone would miss it.
    writeFileSync(path.join(adapterDir, "web-plugin.cjs"),
      'const { createRequire: makeLoader } = require("node:module");\n'
      + "const loader = makeLoader(__filename);\n"
      + 'module.exports = loader("./web-plugin-sdk.cjs");\n'
    );
    assert.throws(
      () => assertGuardedAdapterArchitecture("gemini-web", adapterDir, { warn: () => {} }),
      (error) => /createRequire/.test(error.message) && /web-plugin\.cjs/.test(error.message),
    );

    // Literal in-package require stays allowed once createRequire is gone.
    writeFileSync(path.join(adapterDir, "web-plugin.cjs"),
      'const sdk = require("./web-plugin-sdk.cjs");\nmodule.exports = sdk;\n'
    );
    assert.doesNotThrow(
      () => assertGuardedAdapterArchitecture("gemini-web", adapterDir, { warn: () => {} }),
    );
  } finally {
    rmSync(fixture, { force: true, recursive: true });
  }
});

test("Package guard: blocks package-boundary escape inside payload-policy/ subdirectory", () => {
  const fixture = mkdtempSync(path.join(tmpdir(), "ag-guard-policydir-"));
  try {
    const adapterDir = path.join(fixture, "adapters", "antigravity");
    mkdirSync(path.join(adapterDir, "payload-policy"), { recursive: true });

    writeFileSync(path.join(adapterDir, "adapter.mjs"), 'export * from "./payload-policy/bad.mjs";\n');
    writeFileSync(
      path.join(adapterDir, "payload-policy", "bad.mjs"),
      'import { PAYLOAD_POLICY_VERSION } from "../../../common/payload-policy/diff-and-meta.mjs";\nexport { PAYLOAD_POLICY_VERSION };\n',
    );

    assert.throws(
      () => assertGuardedAdapterArchitecture("antigravity", adapterDir, { warn: () => {} }),
      /payload-policy\/bad\.mjs imports outside package boundary/,
    );
  } finally {
    rmSync(fixture, { force: true, recursive: true });
  }
});

test("Package guard: detects directory-level drift, orphan/missing files, and symlinks while ignoring OS metadata", () => {
  selfTestGeneratedCopyDriftDetection();

  const fixture = mkdtempSync(path.join(tmpdir(), "ag-dir-drift-"));
  try {
    const sourceDir = path.join(fixture, "src-policy");
    const targetDir = path.join(fixture, "dst-policy");
    mkdirSync(path.join(sourceDir, "nested"), { recursive: true });
    writeFileSync(path.join(sourceDir, "diff-and-meta.mjs"), "export const v = 13;\n");
    writeFileSync(path.join(sourceDir, "nested", "helper.mjs"), "export const h = true;\n");

    cpSync(sourceDir, targetDir, { recursive: true });
    writeFileSync(path.join(targetDir, ".DS_Store"), "junk");
    assert.equal(pathsEqual(sourceDir, targetDir), true);

    // Modified nested file
    writeFileSync(path.join(targetDir, "nested", "helper.mjs"), "export const h = false;\n");
    assert.equal(pathsEqual(sourceDir, targetDir), false);

    // Extra orphan file
    writeFileSync(path.join(targetDir, "nested", "helper.mjs"), "export const h = true;\n");
    writeFileSync(path.join(targetDir, "orphan.mjs"), "export const o = 1;\n");
    assert.equal(pathsEqual(sourceDir, targetDir), false);

    // Missing nested file
    rmSync(path.join(targetDir, "orphan.mjs"));
    rmSync(path.join(targetDir, "nested", "helper.mjs"));
    assert.equal(pathsEqual(sourceDir, targetDir), false);

    // Symlink rejection
    writeFileSync(path.join(targetDir, "nested", "helper.mjs"), "export const h = true;\n");
    symlinkSync(path.join(sourceDir, "diff-and-meta.mjs"), path.join(targetDir, "link.mjs"));
    assert.equal(pathsEqual(sourceDir, targetDir), false);
  } finally {
    rmSync(fixture, { force: true, recursive: true });
  }
});

// Brand contract: every packaged adapter publishes a `com.assetiweave.*` package
// id, and no shipped catalog artifact (index / legacy catalog / history /
// package manifest) may still carry the legacy `io.github.util6.` prefix. This
// guards the one-time brand migration from silently reintroducing dual naming.
test("Brand: shipped adapter catalogs and manifests use only the com.assetiweave.* namespace", () => {
  const catalogRoot = path.join(repositoryRoot, "builtin-assets");
  const readJson = (file) => JSON.parse(readFileSync(file, "utf8"));
  const brandPattern = /^com\.assetiweave\.[a-z0-9]+(?:-[a-z0-9]+)*$/;

  const index = readJson(path.join(catalogRoot, "index.json"));
  const legacyCatalog = readJson(path.join(catalogRoot, "catalog.json"));
  assert.equal(index.packages.length, 9, "expected exactly nine packaged adapters");

  const indexIds = new Set(index.packages.map((entry) => entry.package_id));
  for (const entry of index.packages) {
    assert.match(entry.package_id, brandPattern, `legacy or malformed package id: ${entry.package_id}`);
    assert.equal(entry.history_url, `history/${entry.package_id}.json`, `history_url must mirror package id: ${entry.package_id}`);
    const historyPath = path.join(catalogRoot, entry.history_url);
    const history = readJson(historyPath);
    assert.equal(history.package_id, entry.package_id, `history package id mismatch for ${entry.package_id}`);
    const serializedHistory = JSON.stringify(history);
    assert.ok(!serializedHistory.includes("io.github.util6."), `legacy package id remains inside ${entry.history_url}`);
  }

  const catalogIds = new Set(legacyCatalog.items.map((item) => item.id));
  for (const id of catalogIds) {
    assert.match(id, brandPattern, `legacy or malformed legacy-catalog id: ${id}`);
  }
  assert.deepEqual([...catalogIds].sort(), [...indexIds].sort(), "legacy catalog ids must match the v2 index");

  const adapterDirs = ["antigravity", "chatgpt-web", "claude-code", "codebuddy", "codex", "gemini-web", "opencode", "qwen-web", "zcode"];
  for (const adapterId of adapterDirs) {
    const manifest = readJson(path.join(catalogRoot, "adapters", adapterId, "conversation-adapter-package.json"));
    assert.match(manifest.package_id, brandPattern, `manifest package id not rebranded: ${adapterId}`);
    assert.ok(!JSON.stringify(manifest).includes("io.github.util6."), `legacy package id remains in ${adapterId} manifest`);
  }
});

test("buildReleaseArtifactUrl formats util6/assetiweave-plugins release download URLs", () => {
  assert.equal(
    buildReleaseArtifactUrl("com.assetiweave.codex-session", "1.9.4", {
      repo: "util6/assetiweave-plugins",
      tag: "v1.0.0",
    }),
    "https://github.com/util6/assetiweave-plugins/releases/download/v1.0.0/com.assetiweave.codex-session-1.9.4-universal.zip",
  );
});
