#!/usr/bin/env node

import { spawnSync } from "node:child_process";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { resolveImpactFromGit } from "./change-impact.mjs";
import { buildRustNextestArgs, isCiEnvironment } from "./verify-changed.mjs";

const EXPLICIT_SCOPE_FLAGS = new Set([
  "-p",
  "--package",
  "-E",
  "--filterset",
  "--workspace",
  "--all",
]);

function hasExplicitScopeArg(args) {
  return args.some((arg) => {
    if (EXPLICIT_SCOPE_FLAGS.has(arg)) return true;
    return (
      arg.startsWith("--package=") ||
      arg.startsWith("--filterset=") ||
      arg.startsWith("-p=") ||
      arg.startsWith("-E=")
    );
  });
}

function hasWorkspaceArg(args) {
  return args.some((arg) => arg === "--workspace" || arg === "--all");
}

const OUTPUT_DIAGNOSTIC_FLAGS = [
  "--status-level",
  "--final-status-level",
  "--failure-output",
  "--message-format",
];

function appendNonTtyFailureFlags(args, isTTY) {
  if (isTTY) return args;
  const hasExplicitOutputFlag = args.some((arg) =>
    OUTPUT_DIAGNOSTIC_FLAGS.some((flag) => arg === flag || arg.startsWith(`${flag}=`)),
  );
  if (hasExplicitOutputFlag) return args;
  return [
    ...args,
    "--status-level",
    "fail",
    "--final-status-level",
    "fail",
    "--failure-output",
    "immediate",
  ];
}

export function resolveRustTestInvocation({
  argv = [],
  env = process.env,
  cwd = process.cwd(),
  impact,
  isTTY = Boolean(process.stdout.isTTY),
} = {}) {
  const fullFlag = argv.includes("--full");
  const passthrough = argv.filter((arg) => arg !== "--full" && arg !== "--");
  const allowFullEnv = String(env?.ASSETIWEAVE_ALLOW_FULL_CHECK ?? "").trim() === "1";
  const inCi = isCiEnvironment(env);

  if (inCi || allowFullEnv || fullFlag) {
    const scopeArgs = hasExplicitScopeArg(passthrough) ? passthrough : ["--workspace", ...passthrough];
    return {
      mode: "full",
      command: "cargo",
      args: appendNonTtyFailureFlags(["nextest", "run", ...scopeArgs], isTTY),
      notice: null,
    };
  }

  if (hasExplicitScopeArg(passthrough) && !hasWorkspaceArg(passthrough)) {
    const usesLocalProfile = passthrough.some(
      (arg, idx) =>
        arg === "--profile=local" ||
        (arg === "--profile" && passthrough[idx + 1] === "local"),
    );
    const targetsCli = passthrough.some(
      (arg, idx) =>
        arg === "-p=cli" ||
        arg === "--package=cli" ||
        ((arg === "-p" || arg === "--package") && passthrough[idx + 1] === "cli"),
    );
    const ignoresDefaultFilter = passthrough.includes("--ignore-default-filter");
    const notice =
      usesLocalProfile && targetsCli && !ignoresDefaultFilter
        ? "[rust:test] WARNING: `--profile local` default-filter excludes `package(cli) & kind(test)` (all cli_tests integration tests). Drop `--profile local` or use `--profile default` when verifying backend/cli/."
        : null;
    return {
      mode: "passthrough",
      command: "cargo",
      args: appendNonTtyFailureFlags(["nextest", "run", ...passthrough], isTTY),
      notice,
    };
  }

  const resolvedImpact = impact ?? resolveImpactFromGit({ cwd });
  if (!resolvedImpact || !resolvedImpact.run_rust) {
    return {
      mode: "skip",
      command: null,
      args: [],
      notice: `[rust:test] No Rust impact detected (mode=${resolvedImpact?.mode ?? "none"}). Skipping local Rust tests; use \`pnpm rust:test:full\` or \`ASSETIWEAVE_ALLOW_FULL_CHECK=1\` to run the full workspace.`,
    };
  }

  const nextest = buildRustNextestArgs(resolvedImpact, { full: false, ci: false });
  const domainSummary = nextest.useDomainFilter
    ? ` domains=[${nextest.domains.join(",")}]`
    : " domains=[shared/full-crate]";
  return {
    mode: "scoped",
    command: "cargo",
    args: appendNonTtyFailureFlags(nextest.args, isTTY),
    notice: `[rust:test] Local scoped mode (${nextest.scopeLabel}${domainSummary}). Use \`pnpm rust:test:full\` or \`ASSETIWEAVE_ALLOW_FULL_CHECK=1\` for full workspace regression.`,
  };
}

function main() {
  const invocation = resolveRustTestInvocation({
    argv: process.argv.slice(2),
    env: process.env,
    cwd: process.cwd(),
  });
  if (invocation.notice) {
    console.error(invocation.notice);
  }
  if (invocation.mode === "skip") {
    process.exit(0);
  }
  const result = spawnSync(invocation.command, invocation.args, {
    cwd: process.cwd(),
    env: process.env,
    stdio: "inherit",
  });
  if (result.error) {
    console.error(result.error.message);
    process.exit(1);
  }
  process.exit(result.status ?? 1);
}

const isDirectExecution =
  process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  main();
}
