#!/usr/bin/env node

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

/**
 * #459 / #441 (T05)：工作区依赖特性统一（workspace-hack）防漂移校验。
 *
 * 以 cargo-hakari 自带校验命令作为唯一事实源：
 *  1. `cargo hakari generate --diff`：检测 workspace-hack/Cargo.toml 是否与
 *     依赖特性并集生成结果漂移（退出码非 0 即存在漂移）。
 *  2. `cargo hakari manage-deps --dry-run`：检测工作区成员是否遗漏或残留
 *     workspace-hack 依赖声明（有操作待执行即退出码非 0，不修改文件）。
 *  3. `cargo hakari verify`：验证 workspace-hack 是否真正把第三方依赖特性
 *     收敛为单一组合，防止切包 / 全工作区编译产生重复依赖指纹。
 *
 * 任一检查失败都会输出可执行的修复命令；脚本本身不修改仓库文件。
 */

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(SCRIPT_DIR, "..");

export const HAKARI_CONFIG_RELATIVE_PATH = ".config/hakari.toml";
export const WORKSPACE_HACK_CRATE = "workspace-hack";

const WORKSPACE_HACK_MANIFEST_RELATIVE_PATH = `${WORKSPACE_HACK_CRATE}/Cargo.toml`;
const DEFAULT_TIMEOUT_MS = 10 * 60 * 1000;
const OUTPUT_LIMIT_CHARS = 12000;
const INSTALL_HINT = "cargo-hakari is required; install it with `cargo install cargo-hakari --locked`";

const HAKARI_CHECKS = [
  {
    id: "generate-diff",
    label: "cargo hakari generate --diff",
    args: ["hakari", "generate", "--diff", "--color", "never"],
    failureMessage:
      "workspace-hack/Cargo.toml is out of date with `cargo hakari generate` (the generated dependency/feature union drifted). Run `cargo hakari generate` and commit workspace-hack/Cargo.toml.",
  },
  {
    id: "manage-deps",
    label: "cargo hakari manage-deps --dry-run",
    args: ["hakari", "manage-deps", "--dry-run", "--color", "never"],
    failureMessage:
      "workspace-hack dependencies are out of sync with workspace members. Run `cargo hakari manage-deps --yes`, then commit the updated member Cargo.toml files.",
  },
  {
    id: "verify",
    label: "cargo hakari verify",
    args: ["hakari", "verify", "--color", "never"],
    failureMessage:
      "cargo hakari verify failed: workspace dependency features are not unified (or workspace-hack failed to build). Run `cargo hakari generate` to refresh workspace-hack and inspect the cargo-hakari diagnostics above.",
  },
];

const USAGE = `Usage: node scripts/check-workspace-hack.mjs [options]

Verifies the cargo-hakari managed workspace-hack crate:
  - cargo hakari generate --diff      generated workspace-hack manifest drift
  - cargo hakari manage-deps --dry-run workspace member dependency wiring drift
  - cargo hakari verify               third-party dependency feature unification

Options:
  --root <dir>   Workspace root to check (default: repository root)
  --cargo <bin>  Cargo executable (default: $ASSETIWEAVE_CARGO_BIN, $CARGO, or cargo)
  --json         Print the structured report as JSON
  -h, --help     Show this help
`;

export function resolveCargoBin(env = process.env) {
  const override = env.ASSETIWEAVE_CARGO_BIN?.trim();
  if (override) return override;
  const cargo = env.CARGO?.trim();
  if (cargo) return cargo;
  return "cargo";
}

function clipOutput(output) {
  if (output.length <= OUTPUT_LIMIT_CHARS) return output;
  return `${output.slice(0, OUTPUT_LIMIT_CHARS)}\n... (output truncated to ${OUTPUT_LIMIT_CHARS} characters)`;
}

function hasHakariTraversalExclude(tomlText, memberName) {
  const sectionMatch = tomlText.match(/^\[traversal-excludes\]\s*$([\s\S]*?)(?=^\[|$(?![\r\n]))/m);
  if (!sectionMatch) return false;
  const membersMatch = sectionMatch[1].match(/\bworkspace-members\s*=\s*\[([\s\S]*?)\]/);
  if (!membersMatch) return false;
  const stripped = membersMatch[1].replace(/#.*$/gm, "");
  const escaped = memberName.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return new RegExp(`["']${escaped}["']`).test(stripped);
}

function preflightChecks(root) {
  const checks = [];
  const configPath = path.join(root, HAKARI_CONFIG_RELATIVE_PATH);
  if (fs.existsSync(configPath)) {
    checks.push({
      id: "hakari-config",
      file: HAKARI_CONFIG_RELATIVE_PATH,
      ok: true,
      message: `${HAKARI_CONFIG_RELATIVE_PATH} is present`,
    });
    const desktopCargoPath = path.join(root, "desktop/Cargo.toml");
    if (fs.existsSync(desktopCargoPath)) {
      const configText = fs.readFileSync(configPath, "utf8");
      const excludesDesktop = hasHakariTraversalExclude(configText, "assetiweave");
      checks.push({
        id: "hakari-excludes-desktop",
        file: HAKARI_CONFIG_RELATIVE_PATH,
        ok: excludesDesktop,
        message: excludesDesktop
          ? `${HAKARI_CONFIG_RELATIVE_PATH} excludes desktop crate "assetiweave"`
          : `${HAKARI_CONFIG_RELATIVE_PATH} must list "assetiweave" under [traversal-excludes] workspace-members so desktop GUI dependencies cannot contaminate cli/backend crates (ADR-0032)`,
      });
    }
  } else {
    checks.push({
      id: "hakari-config",
      file: HAKARI_CONFIG_RELATIVE_PATH,
      ok: false,
      message: `missing ${HAKARI_CONFIG_RELATIVE_PATH}: workspace dependency feature unification is not configured. Initialize it with \`cargo hakari init workspace-hack --yes\` and commit ${HAKARI_CONFIG_RELATIVE_PATH}.`,
    });
  }

  const manifestPath = path.join(root, WORKSPACE_HACK_MANIFEST_RELATIVE_PATH);
  if (fs.existsSync(manifestPath)) {
    checks.push({
      id: "workspace-hack-crate",
      file: WORKSPACE_HACK_MANIFEST_RELATIVE_PATH,
      ok: true,
      message: `${WORKSPACE_HACK_MANIFEST_RELATIVE_PATH} is present`,
    });
  } else {
    checks.push({
      id: "workspace-hack-crate",
      file: WORKSPACE_HACK_MANIFEST_RELATIVE_PATH,
      ok: false,
      message: `missing ${WORKSPACE_HACK_MANIFEST_RELATIVE_PATH}: the hakari-managed internal crate is absent. Initialize it with \`cargo hakari init workspace-hack --yes\` and commit the workspace-hack crate.`,
    });
  }

  return checks;
}

function runHakariCheck(definition, { root, cargoBin, env, spawn, timeoutMs }) {
  const spawnOptions = {
    cwd: root,
    encoding: "utf8",
    env: { ...env, CARGO_TERM_COLOR: "never" },
    timeout: timeoutMs,
    maxBuffer: 64 * 1024 * 1024,
  };

  let result;
  try {
    result = spawn(cargoBin, definition.args, spawnOptions);
  } catch (error) {
    result = { status: null, stdout: "", stderr: "", error };
  }

  const stdout = typeof result.stdout === "string" ? result.stdout : "";
  const stderr = typeof result.stderr === "string" ? result.stderr : "";
  const output = [stdout.trimEnd(), stderr.trimEnd()].filter(Boolean).join("\n").trim();
  const exitCode = typeof result.status === "number" ? result.status : null;
  const ok = !result.error && result.status === 0;

  let message;
  if (ok) {
    message = `${definition.label} passed`;
  } else if (result.error) {
    if (result.error.code === "ENOENT") {
      message = `cargo executable \`${cargoBin}\` was not found on PATH. ${INSTALL_HINT}, and ensure cargo is available on PATH.`;
    } else if (result.error.code === "ETIMEDOUT") {
      message = `${definition.label} timed out after ${timeoutMs}ms. ${definition.failureMessage}`;
    } else {
      message = `${definition.label} could not be executed: ${result.error.message}. ${definition.failureMessage}`;
    }
  } else {
    message = `${definition.failureMessage} (exit code ${exitCode ?? "unknown"})`;
  }

  return {
    id: definition.id,
    label: definition.label,
    command: [cargoBin, ...definition.args].join(" "),
    args: definition.args,
    ok,
    exitCode,
    output,
    message,
  };
}

export function runWorkspaceHackChecks(options = {}) {
  const env = options.env ?? process.env;
  const root = path.resolve(options.root ?? REPO_ROOT);
  const cargoBin = options.cargoBin ?? resolveCargoBin(env);
  const spawn = options.spawn ?? spawnSync;
  const timeoutMs = options.timeoutMs ?? DEFAULT_TIMEOUT_MS;

  const checks = preflightChecks(root);
  if (checks.every((check) => check.ok)) {
    for (const definition of HAKARI_CHECKS) {
      checks.push(runHakariCheck(definition, { root, cargoBin, env, spawn, timeoutMs }));
    }
  }

  return {
    ok: checks.every((check) => check.ok),
    root,
    cargoBin,
    checks,
  };
}

export function formatWorkspaceHackReport(report) {
  if (report.ok) {
    const checkIds = report.checks.map((check) => check.id).join(", ");
    return `workspace-hack check passed: ${checkIds}`;
  }

  const failed = report.checks.filter((check) => !check.ok);
  const lines = [
    `workspace-hack check failed (${failed.length} of ${report.checks.length} checks):`,
  ];
  for (const check of failed) {
    lines.push(`  [FAIL] ${check.id}: ${check.message}`);
    if (check.command) lines.push(`    command: ${check.command}`);
    if (check.output) {
      lines.push("    output:");
      for (const line of clipOutput(check.output).split(/\r?\n/)) {
        lines.push(`      ${line}`);
      }
    }
  }
  lines.push(
    "Fix: rerun the remediation command(s) above, then rerun `pnpm workspace-hack:check` and commit the updated manifests.",
  );
  return lines.join("\n");
}

function parseCliArgs(argv) {
  const options = { json: false, help: false, root: undefined, cargoBin: undefined };
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    if (arg === "-h" || arg === "--help") {
      options.help = true;
      continue;
    }
    if (arg === "--json") {
      options.json = true;
      continue;
    }
    if (arg === "--root" || arg === "--cargo") {
      const value = argv[index + 1];
      if (!value) throw new Error(`missing value for ${arg}`);
      if (arg === "--root") options.root = path.resolve(value);
      else options.cargoBin = value;
      index += 1;
      continue;
    }
    throw new Error(`unknown argument: ${arg}`);
  }
  return options;
}

const isMainModule =
  process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);

if (isMainModule) {
  let options;
  try {
    options = parseCliArgs(process.argv.slice(2));
  } catch (error) {
    console.error(`${error.message}\n\n${USAGE.trimEnd()}`);
    process.exit(2);
  }

  if (options.help) {
    console.log(USAGE.trimEnd());
    process.exit(0);
  }

  const report = runWorkspaceHackChecks({
    root: options.root ?? REPO_ROOT,
    cargoBin: options.cargoBin,
  });

  if (options.json) {
    process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
  } else if (report.ok) {
    console.log(formatWorkspaceHackReport(report));
  } else {
    console.error(formatWorkspaceHackReport(report));
  }
  process.exit(report.ok ? 0 : 1);
}
