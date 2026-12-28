#!/usr/bin/env node

import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import {
  RULE_ADE_ATTRIBUTION_REDLINE,
  RULE_CLEANING_NO_HOST_IO,
  RULE_CLEANING_PASS_HYGIENE,
  RULE_DEAD_GUARD_SCOPE,
  RULE_EMBEDDED_JS_DEV_PROFILE,
  RULE_LAYER_BOUNDARY,
  RULE_NO_BARREL_SHELL,
  RULE_NO_BLOCKING_HTTP,
  RULE_NO_COMPANION_CONTENT_SCRIPTS,
  RULE_NO_DRIVER_HORIZONTAL_LAYERS,
  RULE_NO_DUPLICATE_DRIVER_HELPER,
  RULE_NO_EMBEDDED_PLUGIN_ASSETS,
  RULE_NO_FORBIDDEN_RUNTIME_PRIMITIVES,
  RULE_NO_LEGACY_WEB_CAPTURE,
  RULE_NO_OUT_OF_PACKAGE_SDK,
  RULE_NO_UNBOUNDED_ADAPTER_BUFFERING,
  RULE_RQUICKJS_DROP_ORDER,
  RULE_SINGLE_SOURCE_OF_TRUTH,
  checkPluginArchitectureGuards,
  formatViolation,
} from "./check-plugin-architecture-guards.mjs";

function writeTempFile(root, relPath, content) {
  const full = path.join(root, relPath);
  fs.mkdirSync(path.dirname(full), { recursive: true });
  fs.writeFileSync(full, content, "utf8");
}

function withFixtureRepo(fn) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "assetiweave-plugin-guards-"));
  try {
    fn(root);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
}

test("real repository passes all plugin architecture guards", () => {
  const repoRoot = path.resolve(import.meta.dirname, "..");
  const { violations, stats } = checkPluginArchitectureGuards(repoRoot, {
    requireScopesExist: true,
  });
  assert.equal(
    violations.length,
    0,
    `expected zero guard violations on real repo, got:\n${violations.map(formatViolation).join("\n")}`,
  );
  assert.ok(stats.blockingScanned > 0, "expected plugin Rust files to be scanned");
  assert.ok(stats.embeddedScanned > 0, "expected Rust files to be scanned for embeddings");
  assert.ok(stats.adapterFilesScanned > 0, "expected adapter JS files to be scanned");
});

test("reports dead guard scopes when requireScopesExist is enabled", () => {
  withFixtureRepo((root) => {
    const { violations } = checkPluginArchitectureGuards(root, {
      requireScopesExist: true,
    });
    assert.ok(violations.some((v) => v.rule === RULE_DEAD_GUARD_SCOPE));
  });
});

test("detects reqwest::blocking in plugin/adapter paths with exact file:line and rule", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "backend/conversations/src/adapters/bad.rs",
      "// comment reqwest::blocking\npub fn fetch() {\n    let _ = reqwest::blocking::Client::new();\n}\n",
    );
    const { violations } = checkPluginArchitectureGuards(root);
    assert.equal(violations.length, 1);
    assert.equal(violations[0].rule, RULE_NO_BLOCKING_HTTP);
    assert.equal(violations[0].file, "backend/conversations/src/adapters/bad.rs");
    assert.equal(violations[0].line, 3);
    assert.match(formatViolation(violations[0]), /^backend\/conversations\/src\/adapters\/bad\.rs:3 \[no-blocking-http-in-plugin-paths\]/);
  });
});

test("does not false-positive on legacy agent_market blocking HTTP", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "backend/asset_core/src/infrastructure/agent_market/cache.rs",
      "pub fn fetch(client: &reqwest::blocking::Client) {}\n",
    );
    writeTempFile(
      root,
      "backend/asset_core/src/infrastructure/http_client.rs",
      "pub fn client() { let _ = reqwest::blocking::Client::builder(); }\n",
    );
    writeTempFile(
      root,
      "backend/asset_core/src/infrastructure/extensions/upstream_probe.rs",
      "pub fn probe(client: &reqwest::blocking::Client) {}\n",
    );
    const { violations } = checkPluginArchitectureGuards(root);
    assert.equal(violations.length, 0);
  });
});

test("allows host-owned cleaning/ and wrappers/ fallback embedding while blocking drivers/", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "backend/conversations/src/adapters/runner/embedded_js/cleaning_runtime.rs",
      [
        'const PIPE: &str = include_str!("../../../../../../builtin-assets/adapters/cleaning/pipeline.mjs");',
        'const DRV: &str = include_str!("../../../../../../builtin-assets/adapters/drivers/zcode/driver.mjs");',
        'const WRAP: &str = include_str!("../../../../../../builtin-assets/adapters/wrappers/t3code/wrapper.mjs");',
      ].join("\n"),
    );
    const { violations } = checkPluginArchitectureGuards(root);
    assert.deepEqual(
      violations.map((v) => [v.rule, v.line]),
      [[RULE_NO_EMBEDDED_PLUGIN_ASSETS, 2]],
    );
  });
});

test("detects compile-time embedding of catalog JSON, SDK, and zcode adapter", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "backend/asset_core/src/application/conversations/reembed.rs",
      [
        'const IDX: &str = include_str!("../../../../../builtin-assets/index.json");',
        'const HIST: &str = include_str!("../../../../../builtin-assets/history/com.assetiweave.codex-session.json");',
        'const CAT: &str = include_str!("../../../../../builtin-assets/catalog.json");',
        'const SDK: &str = include_str!("../../../../../builtin-assets/adapters/common/web-plugin-sdk.cjs");',
        'const ZCODE: &[u8] = include_bytes!("../../../../../builtin-assets/adapters/zcode/adapter.mjs");',
        '#[cfg(test)] mod tests { const TEST_SDK: &str = include_str!("../../../../../builtin-assets/adapters/common/web-plugin-sdk.cjs"); }',
      ].join("\n"),
    );
    const { violations } = checkPluginArchitectureGuards(root);
    assert.equal(violations.length, 5, `expected 5 production violations, got ${violations.map(formatViolation).join(" | ")}`);
    assert.deepEqual(
      violations.map((v) => [v.rule, v.line]),
      [
        [RULE_NO_EMBEDDED_PLUGIN_ASSETS, 1],
        [RULE_NO_EMBEDDED_PLUGIN_ASSETS, 2],
        [RULE_NO_EMBEDDED_PLUGIN_ASSETS, 3],
        [RULE_NO_EMBEDDED_PLUGIN_ASSETS, 4],
        [RULE_NO_EMBEDDED_PLUGIN_ASSETS, 5],
      ],
    );
  });
});

test("allows host-owned cleaning core under builtin-assets/adapters/cleaning/ and rejects common/", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "backend/conversations/src/adapters/runner/embedded_js/cleaning_runtime.rs",
      'const PIPELINE: &str = include_str!("../../../../../builtin-assets/adapters/cleaning/pipeline.mjs");\n',
    );
    const allowed = checkPluginArchitectureGuards(root);
    assert.equal(allowed.violations.length, 0);

    writeTempFile(
      root,
      "backend/conversations/src/adapters/runner/legacy.rs",
      'const SHELL: &str = include_str!("../../../../../builtin-assets/adapters/common/shell-projector.cjs");\n',
    );
    const rejected = checkPluginArchitectureGuards(root);
    assert.equal(rejected.violations.length, 1);
    assert.equal(rejected.violations[0].rule, RULE_NO_EMBEDDED_PLUGIN_ASSETS);
  });
});

test("detects out-of-package SDK require, env var fallback, and createRequire in Node adapters", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "builtin-assets/adapters/chatgpt-web/web-plugin.cjs",
      [
        '"use strict";',
        'const sdk = require("../common/web-plugin-sdk.cjs");',
        "const envSdk = require(process.env.ASSETIWEAVE_WEB_PLUGIN_SDK);",
        'const { createRequire } = require("node:module");',
      ].join("\n"),
    );
    const { violations } = checkPluginArchitectureGuards(root);
    assert.ok(violations.length >= 3, `expected >= 3 violations, got ${violations.length}`);
    assert.ok(
      violations.every(
        (v) =>
          v.rule === RULE_NO_OUT_OF_PACKAGE_SDK ||
          v.rule === RULE_NO_FORBIDDEN_RUNTIME_PRIMITIVES,
      ),
    );
    assert.ok(violations.some((v) => v.line === 2 && v.message.includes("escaping package boundary")));
    assert.ok(violations.some((v) => v.line === 3 && v.message.includes("ASSETIWEAVE_WEB_PLUGIN_SDK")));
    assert.ok(violations.some((v) => v.line === 4 && v.message.includes("createRequire")));
  });
});

test("detects legacy web capture regression tokens while skipping cfg(test) and comments", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "backend/asset_core/src/application/web_bridge/bad.rs",
      [
        "// remote-debugging-port in a comment is allowed",
        'const FLAG: &str = "--remote-debugging-port=9222";',
        'const PROTO: &str = "web_plugin_protocol";',
        '#[cfg(test)] mod tests { const OK: &str = "harvester.json"; }',
      ].join("\n"),
    );
    writeTempFile(
      root,
      "builtin-assets/adapters/gemini-web/conversation-adapter.json",
      JSON.stringify({ id: "gemini-web", legacy: "harvester.json" }),
    );
    writeTempFile(
      root,
      "builtin-assets/adapters/gemini-web/conversation-adapter-package.json",
      JSON.stringify({ changelog: "retired web_plugin_protocol and harvester.json" }),
    );
    const { violations } = checkPluginArchitectureGuards(root);
    assert.equal(violations.length, 3, violations.map(formatViolation).join(" | "));
    assert.ok(violations.every((v) => v.rule === RULE_NO_LEGACY_WEB_CAPTURE));
  });
});

test("detects forbidden content_scripts, web_accessible_resources, or scripting in companion manifest", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "extensions/web-companion/manifest.json",
      JSON.stringify({
        manifest_version: 3,
        permissions: ["alarms", "scripting"],
        content_scripts: [{ matches: ["https://gemini.google.com/*"], js: ["inject.js"] }],
        web_accessible_resources: [{ resources: ["x.js"], matches: ["<all_urls>"] }],
      }),
    );
    const { violations } = checkPluginArchitectureGuards(root);
    assert.equal(violations.length, 3, violations.map(formatViolation).join(" | "));
    assert.ok(violations.every((v) => v.rule === RULE_NO_COMPANION_CONTENT_SCRIPTS));
  });
});

test("fault-injection: rejects host I/O calls inside cleaning/", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "builtin-assets/adapters/cleaning/bad-pass.mjs",
      "export function clean(x) { return host.fs.readText(x); }\nexport function db() { return host.sqlite.query('select 1'); }\n",
    );
    const { violations } = checkPluginArchitectureGuards(root);
    const hits = violations.filter((v) => v.rule === RULE_CLEANING_NO_HOST_IO);
    assert.equal(hits.length, 2, violations.map(formatViolation).join(" | "));
    assert.ok(hits.some((v) => v.line === 1 && v.message.includes("host.fs")));
    assert.ok(hits.some((v) => v.line === 2 && v.message.includes("host.sqlite")));
  });
});

test("fault-injection: rejects driver importing cleaning/ internals or another driver", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "builtin-assets/adapters/cleaning/passes/01.mjs",
      "export function p() {}\n",
    );
    writeTempFile(
      root,
      "builtin-assets/adapters/drivers/beta/helper.mjs",
      "export function b() {}\n",
    );
    writeTempFile(
      root,
      "builtin-assets/adapters/drivers/alpha/driver.mjs",
      [
        'import { p } from "../../cleaning/passes/01.mjs";',
        'import { b } from "../beta/helper.mjs";',
        "export { p, b };",
      ].join("\n"),
    );
    const { violations } = checkPluginArchitectureGuards(root);
    const hits = violations.filter((v) => v.rule === RULE_LAYER_BOUNDARY);
    assert.equal(hits.length, 2, violations.map(formatViolation).join(" | "));
    assert.ok(hits.some((v) => v.message.includes("cleaning/")));
    assert.ok(hits.some((v) => v.message.includes("another driver")));
  });
});

test("fault-injection: rejects node:*, child_process, sqlite3 CLI, createRequire, and process.env across all adapter layers", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "builtin-assets/adapters/cleaning/bad.mjs",
      [
        'import fs from "node:fs";',
        'import { spawn } from "child_process";',
        'const cli = "sqlite3";',
        "const env = process.env.HOME;",
        "const loader = createRequire(import.meta.url);",
        "export { fs, spawn, cli, env, loader };",
      ].join("\n"),
    );
    const { violations } = checkPluginArchitectureGuards(root);
    assert.ok(violations.some((v) => v.rule === RULE_NO_FORBIDDEN_RUNTIME_PRIMITIVES && v.message.includes("node:fs")));
    assert.ok(violations.some((v) => v.rule === RULE_NO_FORBIDDEN_RUNTIME_PRIMITIVES && v.message.includes("child_process")));
    assert.ok(violations.some((v) => v.rule === RULE_NO_FORBIDDEN_RUNTIME_PRIMITIVES && v.message.includes("sqlite3")));
    assert.ok(violations.some((v) => v.rule === RULE_NO_FORBIDDEN_RUNTIME_PRIMITIVES && v.message.includes("process.env")));
    assert.ok(violations.some((v) => v.rule === RULE_NO_OUT_OF_PACKAGE_SDK && v.message.includes("createRequire")));
  });
});

test("fault-injection: allows SQLite file extension regex without false-positive sqlite3 violation", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "builtin-assets/adapters/drivers/demo/db.mjs",
      "export const isDb = (p) => /\\.(?:sqlite|sqlite3|db)$/i.test(p);\n",
    );
    const { violations } = checkPluginArchitectureGuards(root);
    assert.equal(violations.length, 0, violations.map(formatViolation).join(" | "));
  });
});

test("fault-injection: rejects generatedCopies and duplicate large files across adapter dirs", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "scripts/conversation-adapter-packages.mjs",
      "const generatedCopies = [];\n",
    );
    const shared = "export function sharedLogic(x) { return String(x ?? '').trim().replace(/\\s+/g, ' ').slice(0, 128); }\n".repeat(2);
    writeTempFile(root, "builtin-assets/adapters/drivers/a/dup.mjs", shared);
    writeTempFile(root, "builtin-assets/adapters/drivers/b/dup.mjs", shared);
    const { violations } = checkPluginArchitectureGuards(root);
    const hits = violations.filter((v) => v.rule === RULE_SINGLE_SOURCE_OF_TRUTH);
    assert.equal(hits.length, 2, violations.map(formatViolation).join(" | "));
    assert.ok(hits.some((v) => v.message.includes("generatedCopies")));
    assert.ok(hits.some((v) => v.message.includes("duplicate file content")));
  });
});

test("fault-injection: rejects non-entry pass-through barrel file while allowing index.mjs", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "builtin-assets/adapters/drivers/demo/reexport-shell.mjs",
      'export { foo } from "./real.mjs";\nexport * from "./other.mjs";\n',
    );
    writeTempFile(
      root,
      "builtin-assets/adapters/cleaning/protocol-frames/index.mjs",
      'export { scanProtocolBlocks } from "./envelope-lexer.mjs";\n',
    );
    const { violations } = checkPluginArchitectureGuards(root);
    const hits = violations.filter((v) => v.rule === RULE_NO_BARREL_SHELL);
    assert.equal(hits.length, 1, violations.map(formatViolation).join(" | "));
    assert.equal(hits[0].file, "builtin-assets/adapters/drivers/demo/reexport-shell.mjs");
  });
});

test("fault-injection: rejects new duplicate top-level helper function across 2+ drivers", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "builtin-assets/adapters/drivers/alpha/util.mjs",
      "export function executionTextValue(v) { return String(v); }\nexport function probe() {}\n",
    );
    writeTempFile(
      root,
      "builtin-assets/adapters/drivers/beta/util.mjs",
      "export function executionTextValue(v) { return String(v ?? ''); }\nexport function probe() {}\n",
    );
    const { violations } = checkPluginArchitectureGuards(root);
    const hits = violations.filter((v) => v.rule === RULE_NO_DUPLICATE_DRIVER_HELPER);
    assert.equal(hits.length, 1, violations.map(formatViolation).join(" | "));
    assert.match(hits[0].message, /executionTextValue/);
  });
});

test("fault-injection: enforces ADE attribution and renderer red-lines", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "builtin-assets/adapters/wrappers/empty-wrap/conversation-adapter.json",
      JSON.stringify({ id: "empty-wrap", kind: "wrapper", wraps: [] }),
    );
    writeTempFile(
      root,
      "builtin-assets/adapters/drivers/t3code/conversation-adapter.json",
      JSON.stringify({ id: "t3code", renderer_script: "evil.js" }),
    );
    writeTempFile(
      root,
      "builtin-assets/adapters/drivers/t3code/conversation-adapter-package.json",
      JSON.stringify({ adapter_id: "t3code" }),
    );
    writeTempFile(
      root,
      "backend/conversations/src/adapters/runner/external_manifest.rs",
      "pub const RESERVED_WRAPPER_ADAPTER_IDS: &[&str] = &[];\n",
    );
    const { violations } = checkPluginArchitectureGuards(root);
    const hits = violations.filter((v) => v.rule === RULE_ADE_ATTRIBUTION_REDLINE);
    assert.equal(hits.length, 5, violations.map(formatViolation).join(" | "));
    assert.ok(hits.some((v) => v.message.includes("non-empty wraps")));
    assert.ok(hits.some((v) => v.message.includes("id = 't3code'")));
    assert.ok(hits.some((v) => v.message.includes("adapter_id = 't3code'")));
    assert.ok(hits.some((v) => v.message.includes("renderer_script")));
    assert.ok(hits.some((v) => v.message.includes("RESERVED_WRAPPER_ADAPTER_IDS")));
  });
});

test("fault-injection: rejects horizontal layer dirs under drivers/*/", () => {
  withFixtureRepo((root) => {
    for (const badDir of ["domain", "lib", "raw", "store", "infra", "service"]) {
      writeTempFile(root, `builtin-assets/adapters/drivers/demo/${badDir}/x.mjs`, "export const x = 1;\n");
    }
    writeTempFile(root, "builtin-assets/adapters/drivers/demo/bindings/t3code.mjs", "export const b = 1;\n");
    writeTempFile(root, "builtin-assets/adapters/drivers/demo/cards/diff.mjs", "export const c = 1;\n");
    const { violations } = checkPluginArchitectureGuards(root);
    const hits = violations.filter((v) => v.rule === RULE_NO_DRIVER_HORIZONTAL_LAYERS);
    assert.equal(hits.length, 6, violations.map(formatViolation).join(" | "));
    assert.ok(hits.every((v) => !v.file.includes("/bindings") && !v.file.includes("/cards")));
  });
});

test("fault-injection: rejects numeric-prefixed cleaning passes and cross-pass imports", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "builtin-assets/adapters/cleaning/passes/01-first.mjs",
      "export function run(s) { return s; }\n",
    );
    writeTempFile(
      root,
      "builtin-assets/adapters/cleaning/passes/second.mjs",
      'import { run as firstRun } from "./01-first.mjs";\nexport function run(s) { return firstRun(s); }\n',
    );
    writeTempFile(
      root,
      "builtin-assets/adapters/cleaning/passes/third.mjs",
      'import { parseMetadata } from "../shared/meta-and-diff.mjs";\nexport function run(s) { return parseMetadata(s); }\n',
    );
    const { violations } = checkPluginArchitectureGuards(root);
    const hits = violations.filter((v) => v.rule === RULE_CLEANING_PASS_HYGIENE);
    assert.equal(hits.length, 2, violations.map(formatViolation).join(" | "));
    assert.ok(hits.some((v) => v.file.endsWith("01-first.mjs") && v.message.includes("numeric prefix")));
    assert.ok(hits.some((v) => v.file.endsWith("second.mjs") && v.message.includes("must not import another pass")));
  });
});

test("cleaning pipeline validatePipelineOrder enforces declared after dependencies", async () => {
  const { PIPELINE_STEPS, validatePipelineOrder } = await import(
    "../builtin-assets/adapters/cleaning/pipeline.mjs"
  );
  assert.doesNotThrow(() => validatePipelineOrder(PIPELINE_STEPS));
  assert.throws(
    () => validatePipelineOrder([
      { id: "b", after: ["a"], run: () => {} },
      { id: "a", after: [], run: () => {} },
    ]),
    /order violation/,
  );
  assert.throws(
    () => validatePipelineOrder([
      { id: "dup", after: [], run: () => {} },
      { id: "dup", after: [], run: () => {} },
    ]),
    /duplicate/,
  );
});

test("fault-injection: embedded-js-dev-profile-safety rejects missing opt-level=2 and wildcard debug=false", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "Cargo.toml",
      [
        "[profile.dev]",
        'debug = "line-tables-only"',
        '[profile.dev.package."*"]',
        "debug = false",
        "[profile.dev.package.rquickjs-sys]",
        "opt-level = 1",
        "[profile.dev.package.rquickjs-core]",
        "opt-level = 2",
      ].join("\n"),
    );
    const { violations } = checkPluginArchitectureGuards(root);
    const hits = violations.filter((v) => v.rule === RULE_EMBEDDED_JS_DEV_PROFILE);
    assert.equal(hits.length, 3, violations.map(formatViolation).join(" | "));
    assert.ok(hits.some((v) => v.message.includes("rquickjs-sys")));
    assert.ok(hits.some((v) => v.message.includes("zstd-sys")));
    assert.ok(hits.some((v) => v.message.includes("LINKEDIT")));
  });

  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "Cargo.toml",
      [
        "[profile.dev.package.rquickjs-sys]",
        "opt-level = 2",
        "[profile.dev.package.rquickjs-core]",
        "opt-level = 2",
        "[profile.dev.package.zstd-sys]",
        "opt-level = 2",
      ].join("\n"),
    );
    const { violations } = checkPluginArchitectureGuards(root);
    assert.equal(
      violations.filter((v) => v.rule === RULE_EMBEDDED_JS_DEV_PROFILE).length,
      0,
    );
  });
});

test("fault-injection: rquickjs-struct-drop-order catches Runtime before Persistent or Context before wrapper Persistent holder", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "backend/conversations/src/adapters/runner/embedded_js/bad_a.rs",
      [
        "struct BadRuntimeFirst {",
        "    runtime: Runtime,",
        "    context: Context,",
        "    driver_ns: Persistent<Object<'static>>,",
        "}",
      ].join("\n"),
    );
    writeTempFile(
      root,
      "backend/conversations/src/adapters/runner/embedded_js/bad_b.rs",
      [
        "struct LoadedOverlayWrapper {",
        "    ns: Persistent<Object<'static>>,",
        "}",
        "struct WarmRuntime {",
        "    context: Context,",
        "    overlay_wrappers: Vec<LoadedOverlayWrapper>,",
        "    _runtime: Runtime,",
        "}",
      ].join("\n"),
    );
    writeTempFile(
      root,
      "backend/conversations/src/adapters/runner/embedded_js/good.rs",
      [
        "struct LoadedOverlayWrapper {",
        "    ns: Persistent<Object<'static>>,",
        "}",
        "struct WarmRuntime {",
        "    driver_ns: Persistent<Object<'static>>,",
        "    overlay_wrappers: Vec<LoadedOverlayWrapper>,",
        "    context: Context,",
        "    _runtime: Runtime,",
        "}",
      ].join("\n"),
    );
    const { violations } = checkPluginArchitectureGuards(root);
    const hits = violations.filter((v) => v.rule === RULE_RQUICKJS_DROP_ORDER);
    assert.equal(hits.length, 2, violations.map(formatViolation).join(" | "));
    assert.ok(hits.some((v) => v.file.endsWith("bad_a.rs")));
    assert.ok(hits.some((v) => v.file.endsWith("bad_b.rs") && v.message.includes("overlay_wrappers")));
  });
});

test("fault-injection: no-unbounded-adapter-buffering flags decompressZstd, readText.split, and heavy table queries", () => {
  withFixtureRepo((root) => {
    writeTempFile(
      root,
      "builtin-assets/adapters/drivers/demo/bad.mjs",
      [
        "export function run(host, db, p) {",
        "  const bytes = host.fs.decompressZstd(p);",
        '  const lines = host.fs.readText(p).split("\\n");',
        '  const steps = queryAll(host, db, "SELECT * FROM steps;");',
        '  const parts = host.sqlite.query(db, "SELECT data FROM part WHERE session_id = ?", ["1"]);',
        "  return { bytes, lines, steps, parts };",
        "}",
      ].join("\n"),
    );
    writeTempFile(
      root,
      "builtin-assets/adapters/drivers/demo/good.mjs",
      [
        "export function run(host, db, p) {",
        "  host.fs.forEachJsonlLine(p, () => true);",
        '  host.sqlite.forEachRow(db, "SELECT data FROM part WHERE session_id = ?", ["1"], () => true);',
        '  const probe = queryAll(host, db, "SELECT 1 AS ok FROM steps LIMIT 1;");',
        "  return probe;",
        "}",
      ].join("\n"),
    );
    const { violations } = checkPluginArchitectureGuards(root);
    const hits = violations.filter((v) => v.rule === RULE_NO_UNBOUNDED_ADAPTER_BUFFERING);
    assert.equal(hits.length, 4, violations.map(formatViolation).join(" | "));
    assert.ok(hits.every((v) => v.file.endsWith("bad.mjs")));
  });
});
