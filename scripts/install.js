import { spawnSync } from "node:child_process";
import {
  chmodSync,
  copyFileSync,
  existsSync,
  lstatSync,
  mkdirSync,
  renameSync,
  rmSync,
  symlinkSync,
} from "node:fs";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const cliArgs = process.argv.slice(2);
const profile = resolveProfile(cliArgs, process.env);

function run(command, args, options = {}) {
  const result = spawnSync(command, args, {
    cwd: root,
    stdio: "inherit",
    env: {
      ...process.env,
      ...options.env,
    },
  });
  if (result.error) {
    console.error(`${command} failed: ${result.error.message}`);
    process.exit(1);
  }
  if (result.status !== 0) {
    process.exit(result.status ?? 1);
  }
}

const exe = process.platform === "win32" ? ".exe" : "";
const installDir = resolveInstallDir();
const aiwcName = `aiwc${exe}`;
const legacyCliName = `assetiweave-cli${exe}`;
const cliSource = join(root, "target", profile, aiwcName);

if (process.env.ASSETIWEAVE_INSTALL_SKIP_BUILD !== "1") {
  run(process.execPath, [join(root, "scripts", "build-cli.js"), `--${profile}`], {
    env: { CARGO_PROFILE: profile },
  });
}

if (!existsSync(cliSource)) {
  throw new Error(`built CLI is missing at ${cliSource}`);
}

mkdirSync(installDir, { recursive: true });
installExecutable(cliSource, join(installDir, aiwcName));
if (process.platform !== "win32") {
  installSymlink(aiwcName, join(installDir, legacyCliName));
}

console.log(`Installed aiwc (${profile}) to ${installDir}`);

function resolveProfile(args, env) {
  if (args.includes("--release")) return "release";
  if (args.includes("--debug")) return "debug";
  const fromEnv = env.CARGO_PROFILE?.trim().toLowerCase();
  if (fromEnv === "release" || fromEnv === "debug") return fromEnv;
  return "release";
}

function resolveInstallDir() {
  const override = process.env.ASSETIWEAVE_INSTALL_DIR?.trim();
  if (override) {
    return resolve(override.startsWith("~/") ? join(homedir(), override.slice(2)) : override);
  }
  if (process.platform === "win32") {
    const localAppData = process.env.LOCALAPPDATA?.trim();
    return join(localAppData || homedir(), "AssetIWeave", "bin");
  }
  return join(homedir(), ".local", "bin");
}

function installExecutable(source, target) {
  const temporary = `${target}.tmp-${process.pid}`;
  removeInstallTarget(temporary);
  copyFileSync(source, temporary);
  if (process.platform !== "win32") chmodSync(temporary, 0o755);
  replaceInstallTarget(temporary, target);
}

function installSymlink(targetName, target) {
  const temporary = `${target}.tmp-${process.pid}`;
  removeInstallTarget(temporary);
  symlinkSync(targetName, temporary);
  replaceInstallTarget(temporary, target);
}

function replaceInstallTarget(temporary, target) {
  removeInstallTarget(target);
  renameSync(temporary, target);
}

function removeInstallTarget(target) {
  if (!existsSync(target) && !isSymlink(target)) return;
  if (lstatSync(target).isDirectory()) {
    throw new Error(`refusing to replace directory: ${target}`);
  }
  rmSync(target, { force: true });
}

function isSymlink(target) {
  try {
    return lstatSync(target).isSymbolicLink();
  } catch {
    return false;
  }
}
