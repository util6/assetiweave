import { copyFileSync, linkSync, mkdirSync, rmSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const exe = process.platform === "win32" ? ".exe" : "";
const cliArgs = process.argv.slice(2);
const profile = resolveProfile(cliArgs, process.env);

const cargoArgs = ["build", "-p", "cli", "--bin", "aiwc"];
if (profile === "release") {
  cargoArgs.push("--release");
}

const result = spawnSync("cargo", cargoArgs, {
  cwd: root,
  stdio: "inherit",
  env: process.env,
});
if (result.error) {
  console.error(`cargo build failed: ${result.error.message}`);
  process.exit(1);
}
if (result.status !== 0) {
  process.exit(result.status ?? 1);
}

const builtAiwc = join(root, "target", profile, `aiwc${exe}`);
if (process.env.ASSETIWEAVE_CLI_OUTPUT) {
  const output = resolve(root, process.env.ASSETIWEAVE_CLI_OUTPUT);
  if (output !== builtAiwc) {
    mkdirSync(dirname(output), { recursive: true });
    rmSync(output, { force: true });
    try {
      linkSync(builtAiwc, output);
    } catch {
      copyFileSync(builtAiwc, output);
    }
  }
}

function resolveProfile(args, env) {
  if (args.includes("--release")) return "release";
  if (args.includes("--debug")) return "debug";
  const fromEnv = env.CARGO_PROFILE?.trim().toLowerCase();
  if (fromEnv === "release" || fromEnv === "debug") return fromEnv;
  if (env.NODE_ENV === "production") return "release";
  return "debug";
}
