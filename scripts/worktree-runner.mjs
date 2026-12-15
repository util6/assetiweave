#!/usr/bin/env node

import { execFileSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

const DEFAULT_FORBIDDEN_DIRS = ["target", ".cargo-target", "dist", "build", "out", "node_modules"];
const DEFAULT_COPY_FILES = [".env", ".env.*", ".claude/settings.local.json"];
const DEFAULT_WORKTREE_ROOT = ".worktrees";
const DEFAULT_POOL_SIZE = 4;

function runGit(cwd, args) {
  return execFileSync("git", args, {
    cwd,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  }).trim();
}

function sha256File(filePath) {
  if (!fs.existsSync(filePath)) return null;
  return crypto.createHash("sha256").update(fs.readFileSync(filePath)).digest("hex");
}

function normalizePattern(p) {
  return String(p ?? "")
    .trim()
    .replace(/\\/g, "/")
    .replace(/^\.\//, "")
    .replace(/\/+$/, "");
}

function isForbiddenEntry(relPath, forbiddenList) {
  const segments = normalizePattern(relPath).split("/").filter(Boolean);
  return segments.some((seg) => forbiddenList.includes(seg));
}

export function loadWorktreeManifest(repoRoot) {
  const manifestPath = path.join(repoRoot, ".worktree-copy.json");
  let raw = {};
  if (fs.existsSync(manifestPath)) {
    raw = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
  }

  const forbiddenPatterns = [
    ...new Set([
      ...DEFAULT_FORBIDDEN_DIRS,
      ...(Array.isArray(raw.forbiddenPatterns) ? raw.forbiddenPatterns.map(normalizePattern) : []),
    ]),
  ];

  const copyFiles = Array.isArray(raw.copyFiles)
    ? raw.copyFiles.map(normalizePattern).filter(Boolean)
    : [...DEFAULT_COPY_FILES];

  for (const entry of copyFiles) {
    if (isForbiddenEntry(entry, forbiddenPatterns)) {
      throw new Error(`Worktree copy manifest includes forbidden artifact path: ${entry}`);
    }
  }

  const worktreeRoot = normalizePattern(raw.worktreeRoot || DEFAULT_WORKTREE_ROOT);
  return {
    schemaVersion: raw.schemaVersion ?? 1,
    worktreeRoot,
    copyFiles,
    forbiddenPatterns,
  };
}

function resolveCopyMatches(repoRoot, pattern, forbiddenPatterns) {
  if (!pattern.includes("*")) {
    const abs = path.join(repoRoot, pattern);
    if (!fs.existsSync(abs)) return [];
    return [pattern];
  }

  // Supports simple directory/prefix.* patterns (e.g., ".env.*")
  const dirPart = path.posix.dirname(pattern);
  const basePattern = path.posix.basename(pattern);
  const searchDir = dirPart === "." ? repoRoot : path.join(repoRoot, dirPart);
  if (!fs.existsSync(searchDir)) return [];

  const regex = new RegExp(
    `^${basePattern.replace(/[.+?^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*")}$`,
  );
  const matches = [];
  for (const entry of fs.readdirSync(searchDir, { withFileTypes: true })) {
    if (!entry.isFile()) continue;
    if (!regex.test(entry.name)) continue;
    if (entry.name === ".env.example" || entry.name === ".env.template") continue;
    const rel = dirPart === "." ? entry.name : `${dirPart}/${entry.name}`;
    if (!isForbiddenEntry(rel, forbiddenPatterns)) {
      matches.push(rel);
    }
  }
  return matches.sort();
}

export function syncIgnoredFiles(repoRoot, worktreePath, manifest) {
  const copied = [];
  for (const pattern of manifest.copyFiles) {
    const matches = resolveCopyMatches(repoRoot, pattern, manifest.forbiddenPatterns);
    for (const rel of matches) {
      if (isForbiddenEntry(rel, manifest.forbiddenPatterns)) {
        throw new Error(`Refusing to copy forbidden path into worktree: ${rel}`);
      }
      const src = path.join(repoRoot, rel);
      const dst = path.join(worktreePath, rel);
      if (!fs.existsSync(src)) continue;
      const stat = fs.lstatSync(src);
      if (!stat.isFile()) continue;
      fs.mkdirSync(path.dirname(dst), { recursive: true });
      fs.copyFileSync(src, dst);
      copied.push(rel);
    }
  }
  return copied;
}

export function defaultCowClone(srcDir, dstDir) {
  if (process.platform === "darwin") {
    execFileSync("cp", ["-cR", srcDir, dstDir], { stdio: ["ignore", "pipe", "pipe"] });
    return;
  }
  if (process.platform === "linux") {
    execFileSync("cp", ["--reflink=always", "-R", srcDir, dstDir], {
      stdio: ["ignore", "pipe", "pipe"],
    });
    return;
  }
  throw new Error(`CoW clone unsupported on platform: ${process.platform}`);
}

export function defaultOfflineInstall(worktreePath) {
  const pnpmCmd = process.platform === "win32" ? "pnpm.cmd" : "pnpm";
  execFileSync(pnpmCmd, ["install", "--frozen-lockfile", "--offline"], {
    cwd: worktreePath,
    stdio: "inherit",
    env: process.env,
  });
}

const LOCK_MARKER_FILE = ".assetiweave-lock.sha256";

function writeLockMarker(wtModules, lockHash) {
  if (lockHash !== null && fs.existsSync(wtModules)) {
    fs.writeFileSync(path.join(wtModules, LOCK_MARKER_FILE), `${lockHash}\n`, "utf8");
  }
}

export function prepareFrontendDependencies({
  repoRoot,
  worktreePath,
  cowCloneFn = defaultCowClone,
  offlineInstallFn = defaultOfflineInstall,
}) {
  const mainModules = path.join(repoRoot, "node_modules");
  const wtModules = path.join(worktreePath, "node_modules");
  const mainLockHash = sha256File(path.join(repoRoot, "pnpm-lock.yaml"));
  const wtLockHash = sha256File(path.join(worktreePath, "pnpm-lock.yaml"));
  const lockMatches = mainLockHash !== null && mainLockHash === wtLockHash;
  const markerPath = path.join(wtModules, LOCK_MARKER_FILE);
  const installedLockHash = fs.existsSync(markerPath)
    ? fs.readFileSync(markerPath, "utf8").trim()
    : null;

  if (fs.existsSync(wtModules) && wtLockHash !== null && installedLockHash === wtLockHash) {
    return "preserved";
  }

  if (fs.existsSync(wtModules)) {
    fs.rmSync(wtModules, { recursive: true, force: true });
  }

  if (lockMatches && fs.existsSync(mainModules)) {
    try {
      cowCloneFn(mainModules, wtModules);
      writeLockMarker(wtModules, wtLockHash);
      return "cow-clone";
    } catch {
      fs.rmSync(wtModules, { recursive: true, force: true });
      offlineInstallFn(worktreePath);
      writeLockMarker(wtModules, wtLockHash);
      return "offline-fallback";
    }
  }

  if (wtLockHash !== null) {
    offlineInstallFn(worktreePath);
    writeLockMarker(wtModules, wtLockHash);
    return "offline-install";
  }

  return "skipped-no-lockfile";
}

export function ensureIsolatedEnv(worktreePath) {
  const stateRoot = path.join(worktreePath, ".worktree-state");
  const homeDir = path.join(stateRoot, "home");
  const dbPath = path.join(homeDir, "app.db");
  const logDir = path.join(stateRoot, "logs");
  const memoryRoot = path.join(stateRoot, "memories");
  const cargoTargetDir = path.join(worktreePath, ".cargo-target");

  fs.mkdirSync(homeDir, { recursive: true });
  fs.mkdirSync(logDir, { recursive: true });
  fs.mkdirSync(memoryRoot, { recursive: true });
  fs.mkdirSync(cargoTargetDir, { recursive: true });

  const env = {
    ASSETIWEAVE_HOME: homeDir,
    ASSETIWEAVE_DB_PATH: dbPath,
    ASSETIWEAVE_LOG_DIR: logDir,
    ASSETIWEAVE_MEMORY_ROOT: memoryRoot,
    CARGO_TARGET_DIR: cargoTargetDir,
  };

  const shellLines = Object.entries(env).map(([k, v]) => `export ${k}=${JSON.stringify(v)}`);
  fs.writeFileSync(path.join(worktreePath, ".worktree-env.sh"), `${shellLines.join("\n")}\n`, "utf8");
  fs.writeFileSync(path.join(worktreePath, ".worktree-env.json"), `${JSON.stringify(env, null, 2)}\n`, "utf8");

  return env;
}

function poolStatePath(repoRoot, manifest) {
  return path.join(repoRoot, manifest.worktreeRoot, ".pool-state.json");
}

function readPoolState(repoRoot, manifest) {
  const filePath = poolStatePath(repoRoot, manifest);
  try {
    return JSON.parse(fs.readFileSync(filePath, "utf8"));
  } catch {
    return { slots: {} };
  }
}

function writePoolState(repoRoot, manifest, state) {
  const filePath = poolStatePath(repoRoot, manifest);
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  fs.writeFileSync(filePath, `${JSON.stringify(state, null, 2)}\n`, "utf8");
}

function resolveRepoCommit(repoRoot, ref) {
  return runGit(repoRoot, ["rev-parse", "--verify", `${ref || "HEAD"}^{commit}`]);
}

function resetWorktreeGitState(worktreePath, targetCommit) {
  runGit(worktreePath, ["reset", "--hard", targetCommit]);
  runGit(worktreePath, [
    "clean",
    "-fd",
    "-e",
    "node_modules",
    "-e",
    ".cargo-target",
    "-e",
    ".worktree-state",
    "-e",
    ".worktree-env.sh",
    "-e",
    ".worktree-env.json",
  ]);
}

export function createWorktree({
  repoRoot = process.cwd(),
  name,
  branch,
  baseRef = "HEAD",
  cowCloneFn = defaultCowClone,
  offlineInstallFn = defaultOfflineInstall,
} = {}) {
  if (!name) {
    throw new Error("Worktree name is required");
  }
  const resolvedRoot = path.resolve(repoRoot);
  const manifest = loadWorktreeManifest(resolvedRoot);
  const worktreeBaseDir = path.join(resolvedRoot, manifest.worktreeRoot);
  const worktreePath = path.join(worktreeBaseDir, name);

  const targetCommit = resolveRepoCommit(resolvedRoot, baseRef);

  fs.mkdirSync(worktreeBaseDir, { recursive: true });

  if (!fs.existsSync(worktreePath)) {
    const gitArgs = ["worktree", "add", "--detach"];
    if (branch) {
      gitArgs.splice(2, 1, "-B", branch);
    }
    gitArgs.push(worktreePath, targetCommit);
    runGit(resolvedRoot, gitArgs);
  } else {
    resetWorktreeGitState(worktreePath, targetCommit);
  }

  const copiedFiles = syncIgnoredFiles(resolvedRoot, worktreePath, manifest);
  const nodeModulesStrategy = prepareFrontendDependencies({
    repoRoot: resolvedRoot,
    worktreePath,
    cowCloneFn,
    offlineInstallFn,
  });
  const env = ensureIsolatedEnv(worktreePath);

  return {
    name,
    worktreePath,
    copiedFiles,
    nodeModulesStrategy,
    env,
  };
}

export function acquirePoolWorktree({
  repoRoot = process.cwd(),
  poolSize = DEFAULT_POOL_SIZE,
  baseRef = "HEAD",
  cowCloneFn = defaultCowClone,
  offlineInstallFn = defaultOfflineInstall,
} = {}) {
  const resolvedRoot = path.resolve(repoRoot);
  const manifest = loadWorktreeManifest(resolvedRoot);
  const state = readPoolState(resolvedRoot, manifest);

  for (let i = 1; i <= poolSize; i += 1) {
    const name = `pool-${i}`;
    if (!state.slots[name]?.busy) {
      const created = createWorktree({
        repoRoot: resolvedRoot,
        name,
        baseRef,
        cowCloneFn,
        offlineInstallFn,
      });
      state.slots[name] = {
        busy: true,
        acquiredAt: new Date().toISOString(),
        worktreePath: created.worktreePath,
      };
      writePoolState(resolvedRoot, manifest, state);
      return created;
    }
  }

  throw new Error(`Worktree pool exhausted (max ${poolSize} slots busy)`);
}

export function releaseWorktree({
  repoRoot = process.cwd(),
  name,
  baseRef = "HEAD",
  reset = true,
} = {}) {
  if (!name) {
    throw new Error("Worktree name is required for release");
  }
  const resolvedRoot = path.resolve(repoRoot);
  const manifest = loadWorktreeManifest(resolvedRoot);
  const worktreePath = path.join(resolvedRoot, manifest.worktreeRoot, name);

  if (fs.existsSync(worktreePath) && reset) {
    const targetCommit = resolveRepoCommit(resolvedRoot, baseRef);
    resetWorktreeGitState(worktreePath, targetCommit);
  }

  const state = readPoolState(resolvedRoot, manifest);
  if (state.slots[name]) {
    state.slots[name] = {
      ...state.slots[name],
      busy: false,
      releasedAt: new Date().toISOString(),
    };
    writePoolState(resolvedRoot, manifest, state);
  }

  return { name, worktreePath, released: true };
}

export function cleanupWorktrees({
  repoRoot = process.cwd(),
  name,
  remove = false,
  baseRef = "HEAD",
} = {}) {
  const resolvedRoot = path.resolve(repoRoot);
  const manifest = loadWorktreeManifest(resolvedRoot);
  const worktreeBaseDir = path.join(resolvedRoot, manifest.worktreeRoot);
  const state = readPoolState(resolvedRoot, manifest);

  const targets = name
    ? [name]
    : fs.existsSync(worktreeBaseDir)
      ? fs
          .readdirSync(worktreeBaseDir, { withFileTypes: true })
          .filter((entry) => entry.isDirectory())
          .map((entry) => entry.name)
      : [];

  const targetCommit = remove ? null : resolveRepoCommit(resolvedRoot, baseRef);

  const results = [];
  for (const targetName of targets) {
    const worktreePath = path.join(worktreeBaseDir, targetName);
    if (!fs.existsSync(worktreePath)) continue;

    if (remove) {
      runGit(resolvedRoot, ["worktree", "remove", "--force", worktreePath]);
      delete state.slots[targetName];
      results.push({ name: targetName, action: "removed", worktreePath });
    } else {
      resetWorktreeGitState(worktreePath, targetCommit);
      if (state.slots[targetName]) {
        state.slots[targetName].busy = false;
      }
      results.push({ name: targetName, action: "reset-preserved-cache", worktreePath });
    }
  }

  if (remove) {
    try {
      runGit(resolvedRoot, ["worktree", "prune"]);
    } catch {
      // Ignore if prune has nothing to clean.
    }
  }
  writePoolState(resolvedRoot, manifest, state);
  return results;
}

export function listWorktrees({ repoRoot = process.cwd() } = {}) {
  const resolvedRoot = path.resolve(repoRoot);
  const manifest = loadWorktreeManifest(resolvedRoot);
  const worktreeBaseDir = path.join(resolvedRoot, manifest.worktreeRoot);
  const state = readPoolState(resolvedRoot, manifest);

  if (!fs.existsSync(worktreeBaseDir)) return [];
  return fs
    .readdirSync(worktreeBaseDir, { withFileTypes: true })
    .filter((entry) => entry.isDirectory())
    .map((entry) => {
      const worktreePath = path.join(worktreeBaseDir, entry.name);
      const slot = state.slots[entry.name] ?? null;
      const envPath = path.join(worktreePath, ".worktree-env.json");
      const env = fs.existsSync(envPath) ? JSON.parse(fs.readFileSync(envPath, "utf8")) : null;
      return { name: entry.name, worktreePath, busy: Boolean(slot?.busy), env };
    });
}

function parseCliArgs(argv) {
  const positional = [];
  const opts = {
    repoRoot: process.cwd(),
    baseRef: "HEAD",
    branch: undefined,
    poolSize: DEFAULT_POOL_SIZE,
    remove: false,
    format: "json",
  };

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--") continue;
    if (arg === "--repo" && argv[i + 1]) opts.repoRoot = path.resolve(argv[++i]);
    else if (arg === "--base" && argv[i + 1]) opts.baseRef = argv[++i];
    else if (arg === "--branch" && argv[i + 1]) opts.branch = argv[++i];
    else if (arg === "--pool-size" && argv[i + 1]) opts.poolSize = Number(argv[++i]);
    else if (arg === "--remove") opts.remove = true;
    else if (arg === "--format" && argv[i + 1]) opts.format = argv[++i];
    else if (arg === "-h" || arg === "--help") opts.help = true;
    else if (arg.startsWith("-")) throw new Error(`Unknown option: ${arg}`);
    else positional.push(arg);
  }

  return { command: positional[0], name: positional[1], opts };
}

function printWorktreeOutput(format, worktreePath, payload) {
  if (format === "shell") {
    console.log(fs.readFileSync(path.join(worktreePath, ".worktree-env.sh"), "utf8"));
  } else {
    console.log(JSON.stringify(payload, null, 2));
  }
}

function main() {
  const { command, name, opts } = parseCliArgs(process.argv.slice(2));
  if (opts.help || !command) {
    console.log(
      "Usage: node scripts/worktree-runner.mjs <create|acquire|release|clean|list|env> [name] [--base <ref>] [--branch <branch>] [--pool-size <n>] [--remove] [--format json|shell]",
    );
    return;
  }

  if (command === "create") {
    const res = createWorktree({
      repoRoot: opts.repoRoot,
      name: name ?? `wt-${Date.now()}`,
      branch: opts.branch,
      baseRef: opts.baseRef,
    });
    printWorktreeOutput(opts.format, res.worktreePath, res);
    return;
  }

  if (command === "acquire") {
    const res = acquirePoolWorktree({
      repoRoot: opts.repoRoot,
      poolSize: opts.poolSize,
      baseRef: opts.baseRef,
    });
    printWorktreeOutput(opts.format, res.worktreePath, res);
    return;
  }

  if (command === "release") {
    const res = releaseWorktree({ repoRoot: opts.repoRoot, name, baseRef: opts.baseRef });
    console.log(JSON.stringify(res, null, 2));
    return;
  }

  if (command === "clean") {
    const res = cleanupWorktrees({
      repoRoot: opts.repoRoot,
      name,
      remove: opts.remove,
      baseRef: opts.baseRef,
    });
    console.log(JSON.stringify(res, null, 2));
    return;
  }

  if (command === "list") {
    console.log(JSON.stringify(listWorktrees({ repoRoot: opts.repoRoot }), null, 2));
    return;
  }

  throw new Error(`Unknown command: ${command}`);
}

const isDirectExecution =
  process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  try {
    main();
  } catch (error) {
    console.error(error.message);
    process.exit(1);
  }
}
