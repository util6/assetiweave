#!/usr/bin/env node

import { execFileSync, spawn } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { analyzeImpact, normalizeRepoPath, resolveImpactFromGit } from "./change-impact.mjs";

const GIB = 1024 * 1024 * 1024;
const DEFAULT_STEP_TIMEOUT_MS = 10 * 60 * 1000;
const MEMORY_PER_TASK_BYTES = 2 * GIB;

function detectAvailableMemoryBytes() {
  if (process.platform === "darwin" && fs.existsSync("/usr/bin/vm_stat")) {
    try {
      const vm = execFileSync("/usr/bin/vm_stat", [], {
        encoding: "utf8",
        stdio: ["ignore", "pipe", "ignore"],
      });
      const pageMatch = vm.match(/page size of (\d+) bytes/i);
      const pageSize = pageMatch ? Number(pageMatch[1]) : 4096;
      const pagesOf = (label) => {
        const m = vm.match(new RegExp(`^Pages ${label}:\\s+(\\d+)\\.`, "mi"));
        return m ? Number(m[1]) : 0;
      };
      const availPages = pagesOf("free") + pagesOf("inactive") + pagesOf("purgeable") + pagesOf("speculative");
      if (availPages > 0) {
        return availPages * pageSize;
      }
    } catch {
      // Fallback to os.freemem below.
    }
  }
  return os.freemem();
}

export function computeConcurrencyBudget({
  cpuCount = os.cpus().length || 2,
  availableMemoryBytes = detectAvailableMemoryBytes(),
  maxConcurrency = 4,
} = {}) {
  const cpuCap = Math.max(1, Math.floor(Math.max(1, cpuCount) / 2));
  const memCap = Math.max(1, Math.floor(Math.max(0, availableMemoryBytes) / MEMORY_PER_TASK_BYTES));
  const hardCap = Math.max(1, maxConcurrency);
  return Math.max(1, Math.min(cpuCap, memCap, hardCap));
}

const FRONTEND_TEST_FILE_PATTERN = /\.(?:test|spec)\.(?:ts|tsx)$/;
const FRONTEND_IMPORT_SPECIFIER_PATTERN =
  /(?:\bfrom\s*|\bimport\s*\(\s*|\bimport\s+|\bvi\.(?:mock|doMock|importActual|importMock)\(\s*)["']([^"']+)["']/g;

export function isCiEnvironment(env = process.env) {
  const isTruthy = (value) => {
    const normalized = String(value ?? "").trim().toLowerCase();
    return normalized !== "" && normalized !== "0" && normalized !== "false";
  };
  return isTruthy(env.CI) || isTruthy(env.GITHUB_ACTIONS);
}

function walkFrontendSourceFiles(directory, cwd) {
  const files = [];
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    const entryPath = path.join(directory, entry.name);
    if (entry.isDirectory()) {
      files.push(...walkFrontendSourceFiles(entryPath, cwd));
    } else if (entry.isFile() && /\.(?:ts|tsx|js|jsx)$/.test(entry.name)) {
      files.push(path.relative(cwd, entryPath).replace(/\\/g, "/"));
    }
  }
  return files;
}

function resolveFrontendImport(fromRepoPath, specifier, sourceFileSet) {
  let base;
  if (specifier.startsWith("@/")) {
    base = `frontend/src/${specifier.slice(2)}`;
  } else if (specifier.startsWith(".")) {
    base = path.posix.normalize(path.posix.join(path.posix.dirname(fromRepoPath), specifier));
  } else {
    return null;
  }
  if (!base.startsWith("frontend/")) return null;

  const candidates = [
    base,
    `${base}.ts`,
    `${base}.tsx`,
    `${base}.js`,
    `${base}.jsx`,
    `${base}.json`,
    `${base}/index.ts`,
    `${base}/index.tsx`,
    `${base}/index.js`,
    `${base}/index.jsx`,
  ];
  for (const candidate of candidates) {
    if (!candidate.startsWith("frontend/")) continue;
    if (sourceFileSet.has(candidate)) return candidate;
  }
  return null;
}

/**
 * Resolve changed frontend files to related Vitest test files via colocated naming
 * and the static import graph. Unmapped changes signal a conservative full-suite fallback.
 */
export function resolveRelatedFrontendTests(changedFiles = [], { cwd = process.cwd() } = {}) {
  const normalized = [...new Set((changedFiles ?? []).map(normalizeRepoPath).filter(Boolean))].sort();
  const frontendChanged = normalized.filter((filePath) => filePath.startsWith("frontend/"));
  if (frontendChanged.length === 0) {
    return { tests: [], unmapped: [], fallbackToFullSuite: true };
  }

  const sourceRoot = path.join(cwd, "frontend", "src");
  const sourceFiles = fs.existsSync(sourceRoot) ? walkFrontendSourceFiles(sourceRoot, cwd) : [];
  const sourceFileSet = new Set(sourceFiles);
  const importersByTarget = new Map();
  for (const fromFile of sourceFiles) {
    let content = "";
    try {
      content = fs.readFileSync(path.join(cwd, fromFile), "utf8");
    } catch {
      continue;
    }
    FRONTEND_IMPORT_SPECIFIER_PATTERN.lastIndex = 0;
    let match;
    while ((match = FRONTEND_IMPORT_SPECIFIER_PATTERN.exec(content)) !== null) {
      const target = resolveFrontendImport(fromFile, match[1], sourceFileSet);
      if (!target) continue;
      let importers = importersByTarget.get(target);
      if (!importers) {
        importers = new Set();
        importersByTarget.set(target, importers);
      }
      importers.add(fromFile);
    }
  }

  const tests = new Set();
  const unmapped = [];
  for (const relPath of frontendChanged) {
    const mapped = new Set();
    if (FRONTEND_TEST_FILE_PATTERN.test(relPath)) {
      if (sourceFileSet.has(relPath)) {
        mapped.add(relPath);
      }
    } else {
      const baseMatch = relPath.match(/\.(?:ts|tsx|js|jsx)$/);
      if (baseMatch) {
        const base = relPath.slice(0, -baseMatch[0].length);
        for (const suffix of [".test.ts", ".test.tsx", ".spec.ts", ".spec.tsx"]) {
          const candidate = `${base}${suffix}`;
          if (sourceFileSet.has(candidate)) {
            mapped.add(candidate);
          }
        }
      }
      const visited = new Set([relPath]);
      const queue = [relPath];
      while (queue.length > 0) {
        const current = queue.shift();
        for (const importer of importersByTarget.get(current) ?? []) {
          if (visited.has(importer)) continue;
          visited.add(importer);
          if (FRONTEND_TEST_FILE_PATTERN.test(importer)) {
            mapped.add(importer);
          } else {
            queue.push(importer);
          }
        }
      }
    }

    if (mapped.size === 0) {
      unmapped.push(relPath);
    } else {
      for (const testFile of mapped) tests.add(testFile);
    }
  }

  return {
    tests: [...tests].sort(),
    unmapped,
    fallbackToFullSuite: unmapped.length > 0,
  };
}

function buildFrontendSteps(impact, { timeoutMs, full, ci, cwd }) {
  const pnpmCmd = process.platform === "win32" ? "pnpm.cmd" : "pnpm";
  const fullVerification = Boolean(full) || Boolean(impact.is_full) || Boolean(ci);

  if (fullVerification) {
    return [
      {
        id: "frontend:lint",
        label: "Frontend ESLint",
        command: pnpmCmd,
        args: ["lint"],
        timeoutMs,
      },
      {
        id: "frontend:knip",
        label: "Frontend unused code (knip)",
        command: pnpmCmd,
        args: ["knip"],
        timeoutMs,
      },
      {
        id: "frontend:format",
        label: "Frontend formatting check",
        command: pnpmCmd,
        args: ["format:check"],
        timeoutMs,
      },
      {
        id: "frontend:typecheck",
        label: "Frontend TypeScript check",
        command: pnpmCmd,
        args: ["typecheck"],
        mutexGroup: "frontend-test",
        timeoutMs,
      },
      {
        id: "frontend:test",
        label: "Frontend Vitest suite",
        command: pnpmCmd,
        args: ["test"],
        mutexGroup: "frontend-test",
        timeoutMs,
      },
      {
        id: "frontend:artifacts-test",
        label: "Build artifact tooling tests",
        command: pnpmCmd,
        args: ["artifacts:test"],
        timeoutMs,
      },
      {
        id: "frontend:build",
        label: "Frontend production build",
        command: pnpmCmd,
        args: ["build"],
        mutexGroup: "frontend-test",
        timeoutMs,
      },
      {
        id: "frontend:line-limits",
        label: "Frontend line limit check",
        command: "node",
        args: ["scripts/check-frontend-line-limits.mjs"],
        timeoutMs,
      },
    ];
  }

  const related = resolveRelatedFrontendTests(impact.changed_files ?? [], { cwd });
  const testStep = related.fallbackToFullSuite
    ? {
        id: "frontend:test",
        label: "Frontend Vitest suite (fallback for unmapped changes)",
        command: pnpmCmd,
        args: ["test"],
        mutexGroup: "frontend-test",
        timeoutMs,
      }
    : {
        id: "frontend:test:related",
        label: `Frontend related Vitest tests (${related.tests.length})`,
        command: pnpmCmd,
        args: ["test", ...related.tests.map((testFile) => testFile.replace(/^frontend\//, ""))],
        mutexGroup: "frontend-test",
        timeoutMs,
      };

  return [
    {
      id: "frontend:lint",
      label: "Frontend ESLint",
      command: pnpmCmd,
      args: ["lint"],
      timeoutMs,
    },
    {
      id: "frontend:format",
      label: "Frontend formatting check",
      command: pnpmCmd,
      args: ["format:check"],
      timeoutMs,
    },
    {
      id: "frontend:typecheck",
      label: "Frontend TypeScript check",
      command: pnpmCmd,
      args: ["typecheck"],
      mutexGroup: "frontend-test",
      timeoutMs,
    },
    testStep,
    {
      id: "frontend:line-limits",
      label: "Frontend line limit check",
      command: "node",
      args: ["scripts/check-frontend-line-limits.mjs"],
      timeoutMs,
    },
  ];
}

export function buildRustNextestArgs(impact, { full = false, ci = false } = {}) {
  const crates = impact?.affected_crates ?? [];
  const isWorkspaceScope =
    Boolean(impact?.is_full) || Boolean(impact?.run_rust_full_workspace) || crates.length === 0;
  const scopeArgs = isWorkspaceScope ? ["--workspace"] : crates.flatMap((c) => ["-p", c]);
  const scopeLabel = isWorkspaceScope ? "workspace" : crates.join(", ");
  const useDomainFilter =
    !full &&
    !ci &&
    !impact?.is_full &&
    !impact?.run_rust_full_workspace &&
    !impact?.rust_domain_full &&
    Boolean(impact?.rust_nextest_filter);
  const touchesCli = (impact?.changed_files ?? []).some((file) =>
    String(file).startsWith("backend/cli/"),
  );
  const profile = ci ? "ci" : touchesCli ? "default" : "local";
  const filterExpr = useDomainFilter
    ? impact.rust_nextest_filter
    : "not binary(providers_live_verify)";
  return {
    args: [
      "nextest",
      "run",
      "--profile",
      profile,
      ...(useDomainFilter ? ["--no-tests=warn"] : []),
      ...scopeArgs,
      "-E",
      filterExpr,
    ],
    useDomainFilter,
    isWorkspaceScope,
    scopeLabel,
    domains: useDomainFilter ? [...(impact?.rust_coupled_domains ?? [])] : [],
  };
}

export function buildVerificationPlan(
  impact,
  {
    timeoutMs = DEFAULT_STEP_TIMEOUT_MS,
    full = false,
    ci = isCiEnvironment(),
    cwd = process.cwd(),
  } = {},
) {
  if (!impact || impact.mode === "none") {
    return [];
  }

  const steps = [];
  const pnpmCmd = process.platform === "win32" ? "pnpm.cmd" : "pnpm";
  const cargoCmd = "cargo";

  if (impact.run_guards) {
    steps.push({
      id: "guards:test",
      label: "Repository static guards",
      command: pnpmCmd,
      args: ["guards:test"],
      timeoutMs,
    });
  }

  if (impact.run_frontend) {
    steps.push(...buildFrontendSteps(impact, { timeoutMs, full, ci, cwd }));
  }

  if (impact.run_web_companion) {
    steps.push(
      {
        id: "web-companion:typecheck",
        label: "Web companion typecheck",
        command: pnpmCmd,
        args: ["web-companion:typecheck"],
        timeoutMs,
      },
      {
        id: "web-companion:test",
        label: "Web companion Vitest suite",
        command: pnpmCmd,
        args: ["web-companion:test"],
        mutexGroup: "frontend-test",
        timeoutMs,
      },
      {
        id: "web-companion:build",
        label: "Web companion build",
        command: pnpmCmd,
        args: ["web-companion:build"],
        mutexGroup: "frontend-test",
        timeoutMs,
      },
    );
  }

  if (impact.run_conversation_adapters) {
    steps.push(
      {
        id: "adapters:check",
        label: "Conversation adapter static check",
        command: pnpmCmd,
        args: ["conversation-adapters:check"],
        timeoutMs,
      },
      {
        id: "adapters:test",
        label: "Conversation adapter test suite",
        command: pnpmCmd,
        args: ["conversation-adapters:test"],
        timeoutMs,
      },
    );
  }

  if (impact.run_rust || impact.run_rust_guards) {
    // `guards:test` already runs `pnpm check:boundaries` and `check-plugin-architecture-guards.mjs`.
    if (!impact.run_guards) {
      steps.push(
        {
          id: "rust:boundaries",
          label: "Module boundary checks",
          command: pnpmCmd,
          args: ["check:boundaries"],
          timeoutMs,
        },
        {
          id: "rust:plugin-guards",
          label: "Plugin architecture guards",
          command: pnpmCmd,
          args: ["plugin-guards:check"],
          timeoutMs,
        },
      );
    }
    steps.push(
      {
        id: "rust:boundaries-test",
        label: "Module boundary guard self-tests",
        command: pnpmCmd,
        args: ["test:boundaries"],
        timeoutMs,
      },
      {
        id: "rust:guard-self-tests",
        label: "Backend/line-limit guard script tests",
        command: pnpmCmd,
        args: ["rust:guards:test"],
        timeoutMs,
      },
    );
  }

  if (impact.run_rust) {
    const changedFiles = impact.changed_files ?? [];
    const touchesWorkspaceHackInputs = changedFiles.some(
      (file) =>
        file === "Cargo.toml" ||
        file === "Cargo.lock" ||
        file.endsWith("/Cargo.toml") ||
        file === ".config/hakari.toml" ||
        file.startsWith("workspace-hack/"),
    );
    if (impact.is_full || touchesWorkspaceHackInputs) {
      steps.push({
        id: "rust:workspace-hack",
        label: "Workspace-hack dependency feature unification check",
        command: pnpmCmd,
        args: ["workspace-hack:check"],
        mutexGroup: "cargo",
        timeoutMs,
      });
    }

    steps.push({
      id: "rust:fmt",
      label: "Rust formatting check",
      command: pnpmCmd,
      args: ["rust:fmt"],
      timeoutMs,
    });

    if (impact.is_full || impact.rust_has_desktop) {
      steps.push({
        id: "rust:surface-matrix",
        label: "Engine/Tauri surface matrix check",
        command: pnpmCmd,
        args: ["check:surface-matrix"],
        timeoutMs,
      });
    }

    const crates = impact.affected_crates ?? [];
    const isWorkspaceScope = impact.is_full || impact.run_rust_full_workspace || crates.length === 0;
    const scopeArgs = isWorkspaceScope ? ["--workspace"] : crates.flatMap((c) => ["-p", c]);
    const scopeLabel = isWorkspaceScope ? "workspace" : crates.join(", ");
    const nextest = buildRustNextestArgs(impact, { full, ci });
    const testLabel = nextest.useDomainFilter
      ? `Rust tests (${nextest.scopeLabel}; domains: ${nextest.domains.join(", ")})`
      : `Rust tests (${nextest.scopeLabel})`;
    steps.push(
      {
        id: "rust:clippy",
        label: `Rust clippy (${scopeLabel})`,
        command: cargoCmd,
        args: ["clippy", ...scopeArgs, "--all-targets", "--", "-D", "warnings"],
        mutexGroup: "cargo",
        timeoutMs,
      },
      {
        id: "rust:arch-guard",
        label: "Rust architecture AST guards (arch_guard)",
        command: pnpmCmd,
        args: ["rust:arch-guard"],
        mutexGroup: "cargo",
        timeoutMs,
      },
      {
        id: "rust:test",
        label: testLabel,
        command: cargoCmd,
        args: nextest.args,
        mutexGroup: "cargo",
        timeoutMs,
      },
    );

    if (
      impact.is_full ||
      changedFiles.some(
        (f) =>
          f === "Cargo.toml" ||
          f === "Cargo.lock" ||
          f === "deny.toml" ||
          f.endsWith("/Cargo.toml"),
      )
    ) {
      steps.push({
        id: "rust:deny",
        label: "Rust cargo-deny check",
        command: pnpmCmd,
        args: ["rust:deny"],
        mutexGroup: "cargo",
        timeoutMs,
      });
    }
  }

  return steps;
}

export function computeFingerprint({ cwd = process.cwd(), impact, plan }) {
  const hash = crypto.createHash("sha256");
  hash.update(String(impact?.mode ?? ""));
  hash.update("\0");
  hash.update(JSON.stringify(impact?.affected_crates ?? []));
  hash.update("\0");
  hash.update(
    JSON.stringify(
      (plan ?? []).map((step) => ({
        id: step.id,
        command: step.command,
        args: step.args,
        env: step.env ?? null,
      })),
    ),
  );
  hash.update("\0");

  try {
    const head = execFileSync("git", ["rev-parse", "HEAD"], {
      cwd,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "ignore"],
    }).trim();
    hash.update(`HEAD:${head}\0`);
  } catch {
    hash.update("HEAD:none\0");
  }

  for (const relPath of impact?.changed_files ?? []) {
    hash.update(`FILE:${relPath}\0`);
    const absPath = path.join(cwd, relPath);
    try {
      const stat = fs.lstatSync(absPath);
      if (stat.isSymbolicLink()) {
        hash.update(`LINK:${fs.readlinkSync(absPath)}\0`);
      } else if (stat.isFile()) {
        hash.update(fs.readFileSync(absPath));
        hash.update("\0");
      } else {
        hash.update("DIR\0");
      }
    } catch {
      hash.update("MISSING\0");
    }
  }

  return hash.digest("hex");
}

function defaultCachePath(cwd) {
  const gitDir = path.join(cwd, ".git");
  if (fs.existsSync(gitDir) && fs.statSync(gitDir).isDirectory()) {
    return path.join(gitDir, "assetiweave-verify-cache.json");
  }
  const repoHash = crypto.createHash("sha256").update(path.resolve(cwd)).digest("hex").slice(0, 12);
  return path.join(os.tmpdir(), `assetiweave-verify-cache-${repoHash}.json`);
}

function readCache(cachePath) {
  try {
    return JSON.parse(fs.readFileSync(cachePath, "utf8"));
  } catch {
    return null;
  }
}

function writeCache(cachePath, entry) {
  try {
    fs.mkdirSync(path.dirname(cachePath), { recursive: true });
    fs.writeFileSync(cachePath, `${JSON.stringify(entry, null, 2)}\n`, "utf8");
  } catch {
    // Non-fatal if cache cannot be written.
  }
}

function terminateProcessTree(child) {
  if (!child || child.pid === undefined) return;
  if (process.platform === "win32") {
    try {
      spawn("taskkill", ["/T", "/F", "/PID", String(child.pid)], { stdio: "ignore" });
    } catch {
      try {
        child.kill("SIGKILL");
      } catch {
        // Ignore already-exited child.
      }
    }
    return;
  }

  try {
    process.kill(-child.pid, "SIGTERM");
  } catch {
    try {
      child.kill("SIGTERM");
    } catch {
      // Ignore already-exited child.
    }
  }

  const killTimer = setTimeout(() => {
    try {
      process.kill(-child.pid, "SIGKILL");
    } catch {
      try {
        child.kill("SIGKILL");
      } catch {
        // Ignore already-exited child.
      }
    }
  }, 200);
  killTimer.unref();
}

export function spawnProcessStep(step, { cwd = process.cwd(), env = process.env } = {}) {
  const startedAt = Date.now();
  const timeoutMs = step.timeoutMs ?? DEFAULT_STEP_TIMEOUT_MS;

  return new Promise((resolve) => {
    let stdout = "";
    let stderr = "";
    let timedOut = false;
    let settled = false;

    const child = spawn(step.command, step.args ?? [], {
      cwd,
      env: { ...env, ...(step.env ?? {}) },
      detached: process.platform !== "win32",
      stdio: ["ignore", "pipe", "pipe"],
    });

    const timer =
      timeoutMs > 0
        ? setTimeout(() => {
            timedOut = true;
            terminateProcessTree(child);
          }, timeoutMs)
        : null;
    if (timer) timer.unref();

    child.stdout?.on("data", (chunk) => {
      stdout += chunk.toString("utf8");
    });
    child.stderr?.on("data", (chunk) => {
      stderr += chunk.toString("utf8");
    });

    const finish = (exitCode, errorMessage) => {
      if (settled) return;
      settled = true;
      if (timer) clearTimeout(timer);
      resolve({
        exitCode: exitCode ?? (timedOut ? 124 : 1),
        timedOut,
        stdout,
        stderr: errorMessage ? `${stderr}\n${errorMessage}`.trim() : stderr,
        durationMs: Date.now() - startedAt,
      });
    };

    child.on("error", (err) => finish(1, err.message));
    child.on("close", (code) => finish(code));
  });
}

async function executeWithBudget(plan, { concurrency, cwd, executor }) {
  const results = new Array(plan.length);
  const pending = plan.map((step, index) => ({ step, index }));
  const activeMutexes = new Set();
  let running = 0;

  return new Promise((resolve) => {
    const launchNext = () => {
      if (pending.length === 0 && running === 0) {
        resolve(results);
        return;
      }

      while (running < concurrency) {
        const candidateIdx = pending.findIndex(
          ({ step }) => !step.mutexGroup || !activeMutexes.has(step.mutexGroup),
        );
        if (candidateIdx < 0) break;

        const [{ step, index }] = pending.splice(candidateIdx, 1);
        running += 1;
        if (step.mutexGroup) activeMutexes.add(step.mutexGroup);

        Promise.resolve()
          .then(() => executor(step, { cwd }))
          .then((outcome) => ({
            id: step.id,
            label: step.label,
            exitCode: outcome?.exitCode ?? 1,
            timedOut: Boolean(outcome?.timedOut),
            stdout: outcome?.stdout ?? "",
            stderr: outcome?.stderr ?? "",
            durationMs: outcome?.durationMs ?? 0,
            ok: !outcome?.timedOut && outcome?.exitCode === 0,
          }))
          .catch((error) => ({
            id: step.id,
            label: step.label,
            exitCode: 1,
            timedOut: false,
            stdout: "",
            stderr: error instanceof Error ? error.message : String(error),
            durationMs: 0,
            ok: false,
          }))
          .then((stepResult) => {
            results[index] = stepResult;
            running -= 1;
            if (step.mutexGroup) activeMutexes.delete(step.mutexGroup);
            launchNext();
          });
      }
    };

    launchNext();
  });
}

const DIAGNOSTIC_PATTERN =
  /(^|\s)(error(\[[^\]]+\])?:|FAIL\b|FAILED\b|ERR_[A-Z0-9_]+|AssertionError|panicked at|timed?\s*out|✖|×|warning:.*denied)/i;

export function extractDiagnosticLines(text, { contextLines = 2, maxLines = 32 } = {}) {
  const lines = String(text ?? "")
    .split(/\r?\n/)
    .filter((line, idx, arr) => !(idx === arr.length - 1 && line === ""));
  if (lines.length === 0) return [];

  const selected = new Set();
  for (let i = 0; i < lines.length; i += 1) {
    if (DIAGNOSTIC_PATTERN.test(lines[i])) {
      const start = Math.max(0, i - contextLines);
      const end = Math.min(lines.length - 1, i + contextLines);
      for (let j = start; j <= end; j += 1) {
        selected.add(j);
      }
    }
  }

  const indices =
    selected.size > 0
      ? [...selected].sort((a, b) => a - b)
      : Array.from(
          { length: Math.min(lines.length, maxLines) },
          (_, k) => Math.max(0, lines.length - Math.min(lines.length, maxLines)) + k,
        );

  const output = [];
  let prev = -1;
  for (const idx of indices) {
    if (prev >= 0 && idx > prev + 1) {
      output.push("  ...");
    }
    output.push(`  ${lines[idx]}`);
    prev = idx;
    if (output.length >= maxLines) break;
  }
  return output;
}

export function formatCompactReport(result) {
  const lines = [
    `verify-changed mode=${result.impact.mode} files=${result.impact.changed_files?.length ?? 0} concurrency=${result.concurrency} cached=${result.skippedFromCache}`,
  ];

  for (const step of result.steps) {
    if (result.skippedFromCache) {
      lines.push(`[SKIP] ${step.id} (cached)`);
    } else if (step.ok) {
      lines.push(`[PASS] ${step.id} (${step.durationMs}ms)`);
    } else {
      const tag = step.timedOut ? "TIMEOUT" : "FAIL";
      const detail = step.timedOut ? `after ${step.durationMs}ms` : `exit=${step.exitCode}`;
      lines.push(`[${tag}] ${step.id} (${detail})`);
      const combined = [step.stderr, step.stdout].filter(Boolean).join("\n");
      lines.push(...extractDiagnosticLines(combined));
    }
  }

  return `${lines.join("\n")}\n`;
}

export async function runVerification({
  cwd = process.cwd(),
  base,
  files,
  impact: providedImpact,
  plan: providedPlan,
  budget,
  timeoutMs = DEFAULT_STEP_TIMEOUT_MS,
  full = false,
  ci = isCiEnvironment(),
  useCache = true,
  cachePath = defaultCachePath(cwd),
  executor = spawnProcessStep,
} = {}) {
  const impact =
    providedImpact ??
    (files !== undefined ? analyzeImpact(files) : resolveImpactFromGit({ cwd, base }));
  const plan = providedPlan ?? buildVerificationPlan(impact, { timeoutMs, full, ci, cwd });
  const concurrency = computeConcurrencyBudget(budget);
  const fingerprint = computeFingerprint({ cwd, impact, plan });

  if (plan.length === 0) {
    return {
      ok: true,
      impact,
      concurrency,
      fingerprint,
      skippedFromCache: false,
      steps: [],
    };
  }

  if (useCache) {
    const cached = readCache(cachePath);
    if (cached && cached.fingerprint === fingerprint && cached.ok === true) {
      return {
        ok: true,
        impact,
        concurrency,
        fingerprint,
        skippedFromCache: true,
        steps: cached.steps ?? plan.map((s) => ({ id: s.id, label: s.label, ok: true, exitCode: 0, timedOut: false, durationMs: 0, stdout: "", stderr: "" })),
      };
    }
  }

  const steps = await executeWithBudget(plan, { concurrency, cwd, executor });
  const ok = steps.every((s) => s.ok);

  if (useCache) {
    if (ok) {
      writeCache(cachePath, {
        fingerprint,
        ok: true,
        timestamp: new Date().toISOString(),
        steps: steps.map((s) => ({
          id: s.id,
          label: s.label,
          ok: s.ok,
          exitCode: s.exitCode,
          timedOut: s.timedOut,
          durationMs: s.durationMs,
        })),
      });
    } else {
      writeCache(cachePath, { fingerprint: null, ok: false });
    }
  }

  return {
    ok,
    impact,
    concurrency,
    fingerprint,
    skippedFromCache: false,
    steps,
  };
}

export function parseCliArgs(argv) {
  const opts = {
    cwd: process.cwd(),
    base: undefined,
    files: undefined,
    compact: false,
    full: false,
    useCache: true,
    dryRun: false,
    timeoutMs: DEFAULT_STEP_TIMEOUT_MS,
    maxConcurrency: undefined,
    format: "text",
  };

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--") continue;
    if (arg === "--cwd" && argv[i + 1]) opts.cwd = path.resolve(argv[++i]);
    else if (arg === "--base" && argv[i + 1]) opts.base = argv[++i];
    else if (arg === "--files" && argv[i + 1]) {
      const raw = argv[++i];
      opts.files = raw ? raw.split(",").map((s) => s.trim()).filter(Boolean) : [];
    } else if (arg === "--compact") opts.compact = true;
    else if (arg === "--full") opts.full = true;
    else if (arg === "--no-cache" || arg === "--force") opts.useCache = false;
    else if (arg === "--dry-run") opts.dryRun = true;
    else if (arg === "--timeout-ms" && argv[i + 1]) opts.timeoutMs = Number(argv[++i]);
    else if (arg === "--max-concurrency" && argv[i + 1]) opts.maxConcurrency = Number(argv[++i]);
    else if (arg === "--format" && argv[i + 1]) opts.format = argv[++i];
    else if (arg === "-h" || arg === "--help") opts.help = true;
    else throw new Error(`Unknown argument: ${arg}`);
  }
  return opts;
}

async function main() {
  const args = parseCliArgs(process.argv.slice(2));
  if (args.help) {
    console.log(
      [
        "Usage: node scripts/verify-changed.mjs [--base <ref>] [--files <a,b>] [--full] [--compact] [--no-cache] [--dry-run] [--timeout-ms <ms>] [--max-concurrency <n>] [--format json|text]",
        "  --full  Run complete frontend verification (full Vitest suite, knip, artifacts tests, production build) instead of the dev fast-track",
      ].join("\n"),
    );
    return;
  }

  const ci = isCiEnvironment();

  if (args.dryRun) {
    const impact =
      args.files !== undefined
        ? analyzeImpact(args.files)
        : resolveImpactFromGit({ cwd: args.cwd, base: args.base });
    const plan = buildVerificationPlan(impact, {
      timeoutMs: args.timeoutMs,
      full: args.full,
      ci,
      cwd: args.cwd,
    });
    const concurrency = computeConcurrencyBudget({ maxConcurrency: args.maxConcurrency });
    console.log(JSON.stringify({ impact, concurrency, full: args.full, ci, plan }, null, 2));
    return;
  }

  const result = await runVerification({
    cwd: args.cwd,
    base: args.base,
    files: args.files,
    timeoutMs: args.timeoutMs,
    full: args.full,
    ci,
    useCache: args.useCache,
    budget: args.maxConcurrency ? { maxConcurrency: args.maxConcurrency } : undefined,
  });

  if (args.format === "json") {
    console.log(JSON.stringify(result, null, 2));
  } else if (args.compact) {
    process.stdout.write(formatCompactReport(result));
  } else {
    process.stdout.write(formatCompactReport(result));
    for (const step of result.steps) {
      if (!step.ok && (step.stdout || step.stderr)) {
        console.log(`\n--- ${step.id} ---`);
        if (step.stdout) process.stdout.write(step.stdout);
        if (step.stderr) process.stderr.write(step.stderr);
      }
    }
  }

  if (!result.ok) {
    process.exitCode = 1;
  }
}

const isDirectExecution =
  process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  main().catch((error) => {
    console.error(error.message);
    process.exitCode = 1;
  });
}
