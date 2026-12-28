#!/usr/bin/env node

import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

export const CLI_MANIFEST_SCHEMA_VERSION = 1;

export const CLI_TARGETS = [
  { triple: "x86_64-unknown-linux-gnu", os: "linux", arch: "x86_64", format: "tar.gz" },
  { triple: "aarch64-unknown-linux-gnu", os: "linux", arch: "aarch64", format: "tar.gz" },
  { triple: "aarch64-apple-darwin", os: "macos", arch: "aarch64", format: "tar.gz" },
  { triple: "x86_64-apple-darwin", os: "macos", arch: "x86_64", format: "tar.gz" },
  { triple: "x86_64-pc-windows-msvc", os: "windows", arch: "x86_64", format: "zip" },
];

export function archiveFileName(tag, target) {
  return `aiwc_${tag}_${target.os}_${target.arch}.${target.format}`;
}

export function sha256FileHex(filePath) {
  const data = fs.readFileSync(filePath);
  return createHash("sha256").update(data).digest("hex");
}

function normalizeRepo(repo) {
  const trimmed = String(repo ?? "").trim().replace(/^\/+|\/+$/g, "");
  if (!/^[A-Za-z0-9._-]+\/[A-Za-z0-9._-]+$/.test(trimmed)) {
    throw new Error(`Invalid repository slug '${repo}' (expected owner/repo)`);
  }
  return trimmed;
}

export function generateCliManifest({ tag, version, repo, assetsDir, publishedAt }) {
  if (!tag || !String(tag).trim()) {
    throw new Error("Missing required --tag");
  }
  if (!version || !String(version).trim()) {
    throw new Error("Missing required --version");
  }
  const cleanRepo = normalizeRepo(repo);
  const resolvedAssetsDir = path.resolve(assetsDir);

  const targets = {};
  const checksumLines = [];
  const missing = [];

  for (const target of CLI_TARGETS) {
    const fileName = archiveFileName(tag, target);
    const fullPath = path.join(resolvedAssetsDir, fileName);
    if (!fs.existsSync(fullPath) || !fs.statSync(fullPath).isFile()) {
      missing.push(fileName);
      continue;
    }
    const sha256 = sha256FileHex(fullPath);
    targets[target.triple] = {
      url: `https://github.com/${cleanRepo}/releases/download/${tag}/${fileName}`,
      sha256,
      format: target.format,
    };
    checksumLines.push({ fileName, line: `${sha256}  ${fileName}` });
  }

  if (missing.length > 0) {
    throw new Error(`Missing required CLI release archive(s): ${missing.join(", ")}`);
  }

  checksumLines.sort((a, b) => a.fileName.localeCompare(b.fileName));
  const manifest = {
    schema_version: CLI_MANIFEST_SCHEMA_VERSION,
    version: String(version).trim(),
    tag: String(tag).trim(),
    published_at: publishedAt ?? new Date().toISOString(),
    targets,
  };
  const checksums = `${checksumLines.map((entry) => entry.line).join("\n")}\n`;
  return { manifest, checksums };
}

export function parseChecksums(raw) {
  const map = new Map();
  for (const line of String(raw).split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    const match = trimmed.match(/^([0-9a-fA-F]{64})\s+\*?(.+)$/);
    if (!match) {
      throw new Error(`Invalid SHA256SUMS line: '${line}'`);
    }
    map.set(match[2].trim(), match[1].toLowerCase());
  }
  return map;
}

export function verifyCliManifest({ manifestPath, assetsDir, checksumsPath }) {
  const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
  if (manifest.schema_version !== CLI_MANIFEST_SCHEMA_VERSION) {
    throw new Error(
      `Unsupported manifest schema_version ${manifest.schema_version} (expected ${CLI_MANIFEST_SCHEMA_VERSION})`,
    );
  }
  if (!manifest.version || typeof manifest.version !== "string") {
    throw new Error("Manifest version must be a non-empty string");
  }
  if (!manifest.tag || typeof manifest.tag !== "string") {
    throw new Error("Manifest tag must be a non-empty string");
  }
  if (!manifest.targets || typeof manifest.targets !== "object") {
    throw new Error("Manifest targets must be an object");
  }

  const checksums = checksumsPath ? parseChecksums(fs.readFileSync(checksumsPath, "utf8")) : null;
  const resolvedAssetsDir = path.resolve(assetsDir);

  for (const target of CLI_TARGETS) {
    const entry = manifest.targets[target.triple];
    if (!entry) {
      throw new Error(`Manifest missing required target '${target.triple}'`);
    }
    if (entry.format !== target.format) {
      throw new Error(
        `Manifest target '${target.triple}' format '${entry.format}' != expected '${target.format}'`,
      );
    }
    if (!/^[0-9a-fA-F]{64}$/.test(entry.sha256 ?? "")) {
      throw new Error(`Manifest target '${target.triple}' has invalid sha256 '${entry.sha256}'`);
    }
    if (!entry.url || typeof entry.url !== "string") {
      throw new Error(`Manifest target '${target.triple}' has empty url`);
    }
    const fileName = archiveFileName(manifest.tag, target);
    const fullPath = path.join(resolvedAssetsDir, fileName);
    if (!fs.existsSync(fullPath)) {
      throw new Error(`Archive missing for target '${target.triple}': ${fileName}`);
    }
    const actualSha = sha256FileHex(fullPath);
    const expectedSha = entry.sha256.toLowerCase();
    if (actualSha !== expectedSha) {
      throw new Error(
        `SHA256 mismatch for ${fileName}: manifest=${expectedSha}, actual=${actualSha}`,
      );
    }
    if (checksums) {
      const sumSha = checksums.get(fileName);
      if (!sumSha) {
        throw new Error(`SHA256SUMS.txt missing entry for ${fileName}`);
      }
      if (sumSha !== actualSha) {
        throw new Error(
          `SHA256SUMS mismatch for ${fileName}: checksums=${sumSha}, actual=${actualSha}`,
        );
      }
    }
  }

  return manifest;
}

function parseFlags(args) {
  const flags = {};
  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i];
    if (!arg.startsWith("--")) {
      throw new Error(`Unexpected positional argument: ${arg}`);
    }
    const eqIdx = arg.indexOf("=");
    if (eqIdx >= 0) {
      flags[arg.slice(2, eqIdx)] = arg.slice(eqIdx + 1);
      continue;
    }
    const key = arg.slice(2);
    const val = args[i + 1];
    if (val === undefined || val.startsWith("--")) {
      throw new Error(`Flag --${key} requires a value`);
    }
    flags[key] = val;
    i += 1;
  }
  return flags;
}

function main() {
  const [command, ...rest] = process.argv.slice(2);
  const flags = parseFlags(rest);
  if (command === "generate") {
    const { manifest, checksums } = generateCliManifest({
      tag: flags.tag,
      version: flags.version,
      repo: flags.repo,
      assetsDir: flags["assets-dir"],
      publishedAt: flags["published-at"],
    });
    if (!flags["out-manifest"] || !flags["out-checksums"]) {
      throw new Error("generate requires --out-manifest and --out-checksums");
    }
    fs.mkdirSync(path.dirname(path.resolve(flags["out-manifest"])), { recursive: true });
    fs.mkdirSync(path.dirname(path.resolve(flags["out-checksums"])), { recursive: true });
    fs.writeFileSync(flags["out-manifest"], `${JSON.stringify(manifest, null, 2)}\n`, "utf8");
    fs.writeFileSync(flags["out-checksums"], checksums, "utf8");
    console.log(`Generated CLI manifest (${CLI_TARGETS.length} targets): ${flags["out-manifest"]}`);
    return;
  }
  if (command === "verify") {
    const manifest = verifyCliManifest({
      manifestPath: flags.manifest,
      assetsDir: flags["assets-dir"],
      checksumsPath: flags.checksums,
    });
    console.log(
      `Verified CLI manifest ${manifest.tag} (${Object.keys(manifest.targets).length} targets)`,
    );
    return;
  }
  throw new Error(`Unknown command '${command ?? ""}' (expected 'generate' or 'verify')`);
}

const isDirectExecution =
  process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  try {
    main();
  } catch (error) {
    console.error(`cli-manifest error: ${error.message}`);
    process.exit(1);
  }
}
