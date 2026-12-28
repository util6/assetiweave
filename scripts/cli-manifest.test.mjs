#!/usr/bin/env node

import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import {
  CLI_MANIFEST_SCHEMA_VERSION,
  CLI_TARGETS,
  archiveFileName,
  generateCliManifest,
  verifyCliManifest,
} from "./cli-manifest.mjs";

function populateArchives(dir, tag) {
  for (const target of CLI_TARGETS) {
    const file = path.join(dir, archiveFileName(tag, target));
    fs.writeFileSync(file, `payload-${target.triple}-${tag}`);
  }
}

test("cli-manifest generates and verifies all 5 required targets matching Rust schema", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "aiwc-manifest-"));
  try {
    const tag = "v0.7.0";
    populateArchives(dir, tag);

    const { manifest, checksums } = generateCliManifest({
      tag,
      version: "0.7.0",
      repo: "util6/assetiweave-releases",
      assetsDir: dir,
      publishedAt: "2026-12-29T00:00:00Z",
    });

    assert.equal(manifest.schema_version, CLI_MANIFEST_SCHEMA_VERSION);
    assert.equal(manifest.version, "0.7.0");
    assert.equal(manifest.tag, "v0.7.0");
    assert.equal(manifest.published_at, "2026-12-29T00:00:00Z");
    assert.equal(Object.keys(manifest.targets).length, 5);
    assert.equal(
      manifest.targets["x86_64-pc-windows-msvc"].format,
      "zip",
    );
    assert.equal(
      manifest.targets["x86_64-unknown-linux-gnu"].format,
      "tar.gz",
    );
    assert.match(
      manifest.targets["aarch64-apple-darwin"].url,
      /^https:\/\/github\.com\/util6\/assetiweave-releases\/releases\/download\/v0\.7\.0\/aiwc_v0\.7\.0_macos_aarch64\.tar\.gz$/,
    );

    const manifestPath = path.join(dir, "cli-manifest.json");
    const checksumsPath = path.join(dir, "SHA256SUMS.txt");
    fs.writeFileSync(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`);
    fs.writeFileSync(checksumsPath, checksums);

    const verified = verifyCliManifest({
      manifestPath,
      assetsDir: dir,
      checksumsPath,
    });
    assert.deepEqual(verified, manifest);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("cli-manifest rejects missing platform archive", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "aiwc-manifest-missing-"));
  try {
    const tag = "v0.7.0";
    populateArchives(dir, tag);
    fs.unlinkSync(path.join(dir, archiveFileName(tag, CLI_TARGETS[1])));

    assert.throws(
      () =>
        generateCliManifest({
          tag,
          version: "0.7.0",
          repo: "util6/assetiweave-releases",
          assetsDir: dir,
        }),
      /Missing required CLI release archive.*linux_aarch64/,
    );
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("cli-manifest verify rejects tampered archive and checksums drift", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "aiwc-manifest-tamper-"));
  try {
    const tag = "v0.7.0";
    populateArchives(dir, tag);
    const { manifest, checksums } = generateCliManifest({
      tag,
      version: "0.7.0",
      repo: "util6/assetiweave-releases",
      assetsDir: dir,
    });
    const manifestPath = path.join(dir, "cli-manifest.json");
    const checksumsPath = path.join(dir, "SHA256SUMS.txt");
    fs.writeFileSync(manifestPath, JSON.stringify(manifest, null, 2));
    fs.writeFileSync(checksumsPath, checksums);

    // Tamper archive payload.
    fs.writeFileSync(
      path.join(dir, archiveFileName(tag, CLI_TARGETS[0])),
      "tampered-bytes",
    );
    assert.throws(
      () => verifyCliManifest({ manifestPath, assetsDir: dir, checksumsPath }),
      /SHA256 mismatch/,
    );

    // Restore archive and tamper SHA256SUMS.txt.
    populateArchives(dir, tag);
    fs.writeFileSync(
      checksumsPath,
      checksums.replace(/^[0-9a-f]{64}/m, "0".repeat(64)),
    );
    assert.throws(
      () => verifyCliManifest({ manifestPath, assetsDir: dir, checksumsPath }),
      /SHA256SUMS mismatch/,
    );
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
