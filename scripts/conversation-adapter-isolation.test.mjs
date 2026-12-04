import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { buildZip, collectPackageAdapters } from "./conversation-adapter-packages.mjs";

// Isolation acceptance: every released .zip must run from a temp directory that
// contains no sibling `common/` tree. Anything resolved outside the package would
// surface here as MODULE_NOT_FOUND (or a missing SDK path).

const WEB_ADAPTER_IDS = new Set(["chatgpt-web", "gemini-web", "qwen-web"]);

function readStoredZip(buffer) {
  // Our builder emits STORE-only archives (method 0) with a fixed DOS date, so a
  // local-file-header walk is enough to extract them without shelling out.
  const entries = new Map();
  let offset = 0;
  while (offset + 30 <= buffer.length && buffer.readUInt32LE(offset) === 0x04034b50) {
    const method = buffer.readUInt16LE(offset + 8);
    const compressedSize = buffer.readUInt32LE(offset + 18);
    const nameLength = buffer.readUInt16LE(offset + 26);
    const extraLength = buffer.readUInt16LE(offset + 28);
    const nameStart = offset + 30;
    const name = buffer.subarray(nameStart, nameStart + nameLength).toString("utf8");
    const dataStart = nameStart + nameLength + extraLength;
    assert.equal(method, 0, `unexpected compression method for ${name}`);
    entries.set(name, buffer.subarray(dataStart, dataStart + compressedSize));
    offset = dataStart + compressedSize;
  }
  return entries;
}

function extractPackage(zipPath, destination) {
  const entries = readStoredZip(fs.readFileSync(zipPath));
  assert.ok(entries.size > 0, `zip has no entries: ${zipPath}`);
  for (const [name, data] of entries) {
    const target = path.join(destination, name);
    const resolved = path.resolve(target);
    assert.ok(resolved.startsWith(`${path.resolve(destination)}${path.sep}`),
      `zip entry escapes extraction dir: ${name}`);
    fs.mkdirSync(path.dirname(target), { recursive: true });
    fs.writeFileSync(target, data);
  }
  return entries;
}

function runNode(entryPath, payload, { cwd, extraEnv = {} } = {}) {
  const env = { ...process.env };
  delete env.ASSETIWEAVE_WEB_PLUGIN_SDK;
  Object.assign(env, extraEnv);
  return spawnSync(process.execPath, [entryPath], {
    cwd,
    env,
    encoding: "utf8",
    timeout: 30_000,
    input: JSON.stringify(payload),
  });
}

function parseEvents(stdout) {
  return stdout
    .trim()
    .split(/\r?\n/)
    .filter(Boolean)
    .map((line) => JSON.parse(line));
}

for (const pkg of collectPackageAdapters()) {
  test(`isolation: ${pkg.packageId} loads and self-checks without a global common/`, () => {
    const fixtureRoot = fs.mkdtempSync(path.join(os.tmpdir(), `assetiweave-isolation-${pkg.adapterId}-`));
    try {
      const zipPath = path.join(fixtureRoot, pkg.artifactName);
      const extractDir = path.join(fixtureRoot, "unpacked");
      fs.mkdirSync(extractDir, { recursive: true });
      buildZip(pkg.adapterDir, zipPath);
      const entries = extractPackage(zipPath, extractDir);

      assert.ok(!fs.existsSync(path.join(extractDir, "common")),
        "package must not depend on a sibling common/ directory");
      assert.ok(![...entries.keys()].some((name) => name.split("/").includes("common")),
        "package must not bundle or reference a common/ directory");

      if (WEB_ADAPTER_IDS.has(pkg.adapterId)) {
        assert.ok(entries.has("web-plugin-sdk.cjs"),
          `${pkg.adapterId} package must bundle web-plugin-sdk.cjs`);
      }

      const manifest = JSON.parse(fs.readFileSync(path.join(extractDir, "conversation-adapter.json"), "utf8"));
      const stdioEntry = manifest.runtime?.entry ?? manifest.command?.[0];
      assert.ok(stdioEntry, `adapter manifest has no stdio entry: ${pkg.adapterId}`);

      const probe = runNode(path.join(extractDir, stdioEntry), { protocol_version: 1, method: "probe" }, { cwd: extractDir });
      assert.equal(probe.status, 0, `${pkg.adapterId} probe crashed: ${probe.stderr}`);
      assert.doesNotMatch(probe.stderr, /Cannot find module|MODULE_NOT_FOUND/,
        `${pkg.adapterId} leaked an out-of-package module: ${probe.stderr}`);
      const probeEvents = parseEvents(probe.stdout);
      assert.ok(probeEvents.some((event) => event.type === "complete"),
        `${pkg.adapterId} probe did not self-check: ${probe.stdout}`);

      const webEntry = manifest.web_runtime?.entry;
      if (WEB_ADAPTER_IDS.has(pkg.adapterId)) {
        assert.ok(webEntry, `${pkg.adapterId} is missing web_runtime.entry`);
        const workDir = path.join(fixtureRoot, "web-work");
        fs.mkdirSync(workDir, { recursive: true });
        const plugin = runNode(path.join(extractDir, webEntry), {
          protocol_version: 2,
          action: "whoami",
          mode: "http",
          target_url: "https://example.invalid/",
          work_dir: workDir,
          credentials: { cookies: [] },
        }, { cwd: extractDir });
        assert.equal(plugin.status, 0, `${pkg.adapterId} web plugin crashed: ${plugin.stderr}`);
        assert.doesNotMatch(plugin.stderr, /Cannot find module|is required for/,
          `${pkg.adapterId} could not resolve its bundled SDK: ${plugin.stderr}`);
        const pluginEvents = parseEvents(plugin.stdout);
        assert.ok(pluginEvents.some((event) => event.type === "result"),
          `${pkg.adapterId} web plugin did not emit a result: ${plugin.stdout}`);
      }
    } finally {
      fs.rmSync(fixtureRoot, { force: true, recursive: true });
    }
  });
}
