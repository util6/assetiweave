#!/usr/bin/env node

import fs from "node:fs";
import process from "node:process";
import { fileURLToPath } from "node:url";
import path from "node:path";

/**
 * #460 / #441 (T06)：发布标签语义分类。
 *
 * 正式版本使用 `v${app_version}`；预发布版本只允许在同一 app_version 后追加
 * 合法 semver prerelease 后缀（`v${app_version}-<prerelease>`），拒绝其他版本
 * 或非法标识符。
 */

function isValidPrereleaseIdentifier(identifier) {
  if (!/^[0-9A-Za-z-]+$/.test(identifier)) return false;
  if (/^[0-9]+$/.test(identifier)) {
    return identifier === "0" || !identifier.startsWith("0");
  }
  return true;
}

export function classifyReleaseTag(tag, appVersion) {
  if (typeof tag !== "string" || tag.length === 0) {
    throw new Error("Release tag is required");
  }
  if (typeof appVersion !== "string" || appVersion.length === 0) {
    throw new Error("Application version is required");
  }
  if (/\s/.test(appVersion)) {
    throw new Error(`Application version ${JSON.stringify(appVersion)} must not contain whitespace`);
  }

  const stableTag = `v${appVersion}`;
  if (tag === stableTag) {
    return { tag, appVersion, isPrerelease: false, prerelease: null };
  }

  const prereleasePrefix = `${stableTag}-`;
  if (tag.startsWith(prereleasePrefix)) {
    const prerelease = tag.slice(prereleasePrefix.length);
    const identifiers = prerelease.split(".");
    if (
      prerelease.length > 0 &&
      identifiers.every((identifier) => identifier.length > 0 && isValidPrereleaseIdentifier(identifier))
    ) {
      return { tag, appVersion, isPrerelease: true, prerelease };
    }
  }

  throw new Error(
    `Release tag ${JSON.stringify(tag)} must be ${stableTag} (stable) or ${stableTag}-<valid semver prerelease> (prerelease)`,
  );
}

function parseArgs(argv) {
  const options = { tag: null, appVersion: null, githubOutput: null };
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    if (arg === "--tag" || arg === "--app-version" || arg === "--github-output") {
      const value = argv[index + 1];
      if (value === undefined || value.startsWith("--")) {
        throw new Error(`${arg} requires a value`);
      }
      if (arg === "--tag") options.tag = value;
      if (arg === "--app-version") options.appVersion = value;
      if (arg === "--github-output") options.githubOutput = value;
      index += 1;
    } else {
      throw new Error(`unknown argument: ${arg}`);
    }
  }
  if (options.tag === null || options.appVersion === null) {
    throw new Error("usage: release-tag.mjs --tag <tag> --app-version <version> [--github-output <file>]");
  }
  return options;
}

function main() {
  try {
    const options = parseArgs(process.argv.slice(2));
    const result = classifyReleaseTag(options.tag, options.appVersion);
    if (options.githubOutput) {
      fs.appendFileSync(options.githubOutput, `is_prerelease=${result.isPrerelease}\n`);
    }
    console.log(
      `Release tag ${result.tag} classified as ${result.isPrerelease ? "prerelease" : "stable"} for app version ${result.appVersion}`,
    );
  } catch (error) {
    console.error(`::error::${error.message}`);
    process.exit(1);
  }
}

const isDirectExecution =
  process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  main();
}
