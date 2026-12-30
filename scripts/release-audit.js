import { readFileSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { assertWindowsGuiSubsystemFile } from "./pe-subsystem.mjs";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");

function parseCliOptions(argv) {
  const options = { staticOnly: false, windowsExe: null };
  const args = argv.slice(2);
  for (let index = 0; index < args.length; index += 1) {
    const arg = args[index];
    if (arg === "--static-only") {
      options.staticOnly = true;
    } else if (arg === "--windows-exe" || arg === "--assert-windows-gui") {
      const value = args[index + 1];
      if (!value || value.startsWith("--")) {
        fail(`${arg} requires a path to a Windows PE executable`);
      }
      options.windowsExe = resolve(value);
      index += 1;
    } else if (arg.startsWith("--windows-exe=")) {
      const value = arg.slice("--windows-exe=".length);
      if (!value) fail("--windows-exe requires a path to a Windows PE executable");
      options.windowsExe = resolve(value);
    } else if (arg.startsWith("--assert-windows-gui=")) {
      const value = arg.slice("--assert-windows-gui=".length);
      if (!value) fail("--assert-windows-gui requires a path to a Windows PE executable");
      options.windowsExe = resolve(value);
    } else {
      fail(`unknown argument: ${arg}`);
    }
  }
  return options;
}

function assertWindowsExeGui(windowsExe) {
  if (!windowsExe) return;
  try {
    const parsed = assertWindowsGuiSubsystemFile(windowsExe);
    console.log(
      `Windows PE GUI subsystem check passed: ${windowsExe} (${parsed.format}, subsystem=${parsed.subsystem} ${parsed.subsystemName})`,
    );
  } catch (error) {
    fail(error.message);
  }
}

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

// `fail` is a hoisted function declaration used during option parsing above.
const options = parseCliOptions(process.argv);
const staticOnly = options.staticOnly;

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
// #440 migrated the CI CLI suite from `pnpm cli:test` to the explicit nextest command.
if (!ciWorkflow.includes("cargo nextest run --profile ci -p cli")) {
  fail("CI workflow must run CLI tests via `cargo nextest run --profile ci -p cli` (#440)");
}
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
requireIncludes("CLI installer", read("desktop/src/adapters/cli_tools/installer.rs"), "CLI_ALIAS");
requireIncludes("CLI installer", read("desktop/src/adapters/cli_tools/installer.rs"), '"aiwc"');
const windowsTauriConfig = readJSON("desktop/tauri.windows.conf.json");
requireEqual(
  "Windows NSIS installerHooks",
  windowsTauriConfig.bundle?.windows?.nsis?.installerHooks,
  "./windows/nsis/installer-hooks.nsh",
);
const nsisHooks = read("desktop/windows/nsis/installer-hooks.nsh");
requireIncludes("Windows NSIS hooks", nsisHooks, "NSIS_HOOK_POSTINSTALL");
requireIncludes("Windows NSIS hooks", nsisHooks, "NSIS_HOOK_POSTUNINSTALL");
requireNotIncludes("release workflow", releaseWorkflow, "macOS app archive");
requireNotIncludes("release workflow", releaseWorkflow, ".app.zip");
requireNotIncludes("release workflow", releaseWorkflow, " libfuse2 rpm");
const cliBinariesJob = workflowJob(releaseWorkflow, "cli-binaries");
requireIncludes("standalone CLI job", cliBinariesJob, "ldd");
requireIncludes("standalone CLI job", cliBinariesJob, "cargo build --locked --release -p cli --bin aiwc");
requireIncludes("release workflow", releaseWorkflow, "scripts/cli-manifest.mjs");
requireIncludes("CLI manifest script", read("scripts/cli-manifest.mjs"), "CLI_TARGETS");
requireIncludes("Unix CLI installer script", read("scripts/install-aiwc.sh"), "cli-install-meta.json");
const ps1Installer = read("scripts/install-aiwc.ps1");
requireIncludes("Windows CLI installer script", ps1Installer, "SendMessageTimeout");
requireNotIncludes("Windows CLI installer script", ps1Installer, "setx");

// Optional Windows release artifact audit: assert PE Optional Header Subsystem == GUI (2).
assertWindowsExeGui(options.windowsExe);

if (!staticOnly) {
  run("cargo", ["test", "-p", "cli", "--test", "cli_tests"]);
}

console.log(staticOnly ? "release static audit passed" : "release audit passed");
