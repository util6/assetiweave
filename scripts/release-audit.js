import { readFileSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const staticOnly = process.argv.includes("--static-only");

function read(path) {
  return readFileSync(join(root, path), "utf8");
}

function readJSON(path) {
  return JSON.parse(read(path));
}

function fail(message) {
  console.error(`release audit failed: ${message}`);
  process.exit(1);
}

function requireEqual(label, actual, expected) {
  if (actual !== expected) {
    fail(`${label} = ${actual}, want ${expected}`);
  }
}

function requireIncludes(label, text, needle) {
  if (!text.includes(needle)) {
    fail(`${label} must include ${needle}`);
  }
}

function requireNotIncludes(label, text, needle) {
  if (text.includes(needle)) {
    fail(`${label} must not include ${needle}`);
  }
}

function workflowJob(text, jobName) {
  const marker = `\n  ${jobName}:\n`;
  const start = text.indexOf(marker);
  if (start < 0) {
    fail(`CI workflow must define the ${jobName} job`);
  }
  const bodyStart = start + marker.length;
  const nextJob = text.slice(bodyStart).search(/\n  [a-zA-Z0-9_-]+:\n/u);
  return nextJob < 0 ? text.slice(start) : text.slice(start, bodyStart + nextJob);
}

function run(command, args, options = {}) {
  const result = spawnSync(command, args, {
    cwd: options.cwd ?? root,
    stdio: "inherit",
    env: { ...process.env },
  });
  if (result.error) {
    fail(`${command} failed: ${result.error.message}`);
  }
  if (result.status !== 0) {
    process.exit(result.status ?? 1);
  }
}

const packageJSON = readJSON("package.json");
const tauriConfig = readJSON("desktop/tauri.conf.json");
const cargoToml = read("desktop/Cargo.toml");
const cargoVersion = cargoToml.match(/^\[package\][\s\S]*?^version = "([^"]+)"/m)?.[1];
const cliCargoToml = read("backend/cli/Cargo.toml");
const cliCargoVersion = cliCargoToml.match(/^\[package\][\s\S]*?^version = "([^"]+)"/m)?.[1];

// Version consistency across the app, desktop engine, Tauri config, and CLI crate.
requireEqual("desktop/Cargo.toml version", cargoVersion, packageJSON.version);
requireEqual("desktop/tauri.conf.json version", tauriConfig.version, packageJSON.version);
requireEqual("backend/cli/Cargo.toml version", cliCargoVersion, packageJSON.version);

const ciWorkflow = read(".github/workflows/ci.yml");
requireIncludes("CI workflow", ciWorkflow, "pnpm cli:test");
const windowsCiJob = workflowJob(ciWorkflow, "windows");
requireIncludes("Windows CI job", windowsCiJob, "pnpm typecheck");
requireIncludes("Windows CI job", windowsCiJob, "pnpm test");
requireIncludes("Windows CI job", windowsCiJob, "pnpm build");
requireIncludes("Windows CI job", windowsCiJob, "pnpm bundle:cli");

const releaseWorkflow = read(".github/workflows/release.yml");
requireIncludes("release workflow", releaseWorkflow, "node scripts/release-audit.js --static-only");
requireIncludes("release workflow", releaseWorkflow, 'github.ref_type == \'tag\'');
requireIncludes("release workflow", releaseWorkflow, "github.event.created == true");
requireIncludes("release workflow", releaseWorkflow, "skip_release");
requireNotIncludes("release workflow", releaseWorkflow, "workflow_dispatch:");
requireIncludes("release workflow", releaseWorkflow, "--bundles appimage,deb");
requireIncludes("release workflow", releaseWorkflow, "--bundles nsis");
requireIncludes("release workflow", releaseWorkflow, "--bundles app,dmg");
requireIncludes("release workflow", releaseWorkflow, "updaterJsonPreferNsis: true");
requireIncludes("package scripts", JSON.stringify(packageJSON.scripts), "bundle:cli");
requireIncludes("Tauri beforeBuildCommand", tauriConfig.build.beforeBuildCommand, "pnpm bundle:cli");
requireIncludes("Tauri bundle resources", JSON.stringify(tauriConfig.bundle.resources), "bundled-cli/cli");
requireIncludes("CLI build", read("scripts/build-cli.js"), "aiwc");
requireIncludes("CLI installer", read("desktop/src/adapters/cli_tools.rs"), "CLI_ALIAS");
requireIncludes("CLI installer", read("desktop/src/adapters/cli_tools.rs"), '"aiwc"');
requireNotIncludes("release workflow", releaseWorkflow, "macOS app archive");
requireNotIncludes("release workflow", releaseWorkflow, ".app.zip");
requireNotIncludes("release workflow", releaseWorkflow, " libfuse2 rpm");

if (!staticOnly) {
  run("cargo", ["test", "-p", "cli", "--test", "cli_tests"]);
}

console.log(staticOnly ? "release static audit passed" : "release audit passed");
