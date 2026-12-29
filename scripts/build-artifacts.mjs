import { lstat, opendir, readdir, rm, rmdir, unlink } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const artifactDirectories = ["target", "dist"];
const defaultMaxArtifactMiB = 24576;
const defaultMaxArtifactAgeMs = 7 * 24 * 60 * 60 * 1000;

function allocatedBytes(info) {
  return typeof info.blocks === "number" ? info.blocks * 512 : info.size;
}

async function pathSize(path, seenFiles) {
  let info;
  try {
    info = await lstat(path);
  } catch (error) {
    if (error?.code === "ENOENT") {
      return 0;
    }
    throw error;
  }

  if (info.isSymbolicLink()) {
    return 0;
  }
  if (!info.isDirectory()) {
    const fileKey = `${info.dev}:${info.ino}`;
    if (seenFiles.has(fileKey)) {
      return 0;
    }
    seenFiles.add(fileKey);
    return allocatedBytes(info);
  }

  let total = 0;
  const directory = await opendir(path);
  for await (const entry of directory) {
    total += await pathSize(join(path, entry.name), seenFiles);
  }
  return total;
}

export async function artifactUsage(root) {
  const seenFiles = new Set();
  const sizes = await Promise.all(
    artifactDirectories.map((directory) => pathSize(join(root, directory), seenFiles)),
  );
  return sizes.reduce((total, size) => total + size, 0);
}

export async function artifactUsageBreakdown(root) {
  const entries = [
    ["target/debug", join(root, "target", "debug")],
    ["target/release", join(root, "target", "release")],
    ["dist", join(root, "dist")],
  ];
  const result = {};
  for (const [label, dirPath] of entries) {
    result[label] = await pathSize(dirPath, new Set());
  }
  return result;
}

export function maxArtifactBytes(env = process.env) {
  const rawValue = env.ASSETIWEAVE_BUILD_ARTIFACT_MAX_MB ?? String(defaultMaxArtifactMiB);
  const maxMiB = Number(rawValue);
  if (!Number.isFinite(maxMiB) || maxMiB <= 0) {
    throw new Error("ASSETIWEAVE_BUILD_ARTIFACT_MAX_MB must be a positive number");
  }
  return Math.floor(maxMiB * 1024 * 1024);
}

export function formatBytes(bytes) {
  if (bytes < 1024) {
    return `${bytes} B`;
  }

  const units = ["KiB", "MiB", "GiB", "TiB"];
  let value = bytes;
  let unit = "B";
  for (const nextUnit of units) {
    value /= 1024;
    unit = nextUnit;
    if (value < 1024) {
      break;
    }
  }
  return `${value.toFixed(1)} ${unit}`;
}

export function assertWithinBudget(usage, maximum, breakdown = null) {
  if (usage > maximum) {
    const details = breakdown
      ? ` (${Object.entries(breakdown)
          .map(([label, bytes]) => `${label}=${formatBytes(bytes)}`)
          .join(", ")})`
      : "";
    throw new Error(
      `Build artifacts use ${formatBytes(usage)}${details} and exceed the ${formatBytes(maximum)} budget. Run \`pnpm artifacts:clean\` or set ASSETIWEAVE_BUILD_ARTIFACT_MAX_MB to raise the limit.`,
    );
  }
}

export async function cleanArtifacts(root) {
  await Promise.all(
    artifactDirectories.map((directory) =>
      rm(join(root, directory), { recursive: true, force: true }),
    ),
  );
}

async function pruneDirectory(dirPath, cutoffMs, isTopLevel = false) {
  let info;
  try {
    info = await lstat(dirPath);
  } catch (error) {
    if (error?.code === "ENOENT") {
      return { removedFiles: 0, removedBytes: 0, empty: false };
    }
    throw error;
  }

  if (info.isSymbolicLink()) {
    return { removedFiles: 0, removedBytes: 0, empty: false };
  }

  if (!info.isDirectory()) {
    if (info.mtimeMs < cutoffMs) {
      const size = allocatedBytes(info);
      await unlink(dirPath);
      return { removedFiles: 1, removedBytes: size, empty: true };
    }
    return { removedFiles: 0, removedBytes: 0, empty: false };
  }

  let removedFiles = 0;
  let removedBytes = 0;
  let entries;
  try {
    entries = await readdir(dirPath);
  } catch (error) {
    if (error?.code === "ENOENT") {
      return { removedFiles: 0, removedBytes: 0, empty: false };
    }
    throw error;
  }

  let remaining = entries.length;
  for (const name of entries) {
    const childResult = await pruneDirectory(join(dirPath, name), cutoffMs, false);
    removedFiles += childResult.removedFiles;
    removedBytes += childResult.removedBytes;
    if (childResult.empty) {
      remaining -= 1;
    }
  }

  if (!isTopLevel && remaining === 0) {
    try {
      await rmdir(dirPath);
      return { removedFiles, removedBytes, empty: true };
    } catch {
      return { removedFiles, removedBytes, empty: false };
    }
  }

  return { removedFiles, removedBytes, empty: false };
}

async function inspectDirectoryUnit(unitPath) {
  let info;
  try {
    info = await lstat(unitPath);
  } catch (error) {
    if (error?.code === "ENOENT") {
      return { maxMtimeMs: Infinity, fileCount: 0, totalBytes: 0, exists: false };
    }
    throw error;
  }

  if (info.isSymbolicLink()) {
    return { maxMtimeMs: Infinity, fileCount: 0, totalBytes: 0, exists: true };
  }

  if (!info.isDirectory()) {
    return {
      maxMtimeMs: info.mtimeMs,
      fileCount: 1,
      totalBytes: allocatedBytes(info),
      exists: true,
    };
  }

  let entries;
  try {
    entries = await readdir(unitPath);
  } catch (error) {
    if (error?.code === "ENOENT") {
      return { maxMtimeMs: Infinity, fileCount: 0, totalBytes: 0, exists: false };
    }
    throw error;
  }

  let maxMtimeMs = 0;
  let fileCount = 0;
  let totalBytes = 0;
  for (const name of entries) {
    const child = await inspectDirectoryUnit(join(unitPath, name));
    if (child.maxMtimeMs > maxMtimeMs) {
      maxMtimeMs = child.maxMtimeMs;
    }
    fileCount += child.fileCount;
    totalBytes += child.totalBytes;
  }

  if (fileCount === 0) {
    maxMtimeMs = info.mtimeMs;
  }

  return { maxMtimeMs, fileCount, totalBytes, exists: true };
}

async function pruneIncrementalSessions(incrementalDir, cutoffMs) {
  let entries;
  try {
    entries = await readdir(incrementalDir, { withFileTypes: true });
  } catch (error) {
    if (error?.code === "ENOENT") {
      return { removedFiles: 0, removedBytes: 0 };
    }
    throw error;
  }

  let removedFiles = 0;
  let removedBytes = 0;
  for (const entry of entries) {
    if (!entry.isDirectory()) {
      continue;
    }
    const unitPath = join(incrementalDir, entry.name);
    const summary = await inspectDirectoryUnit(unitPath);
    if (!summary.exists || summary.maxMtimeMs >= cutoffMs) {
      continue;
    }
    await rm(unitPath, { recursive: true, force: true });
    removedFiles += summary.fileCount;
    removedBytes += summary.totalBytes;
  }

  return { removedFiles, removedBytes };
}

export async function pruneStaleArtifacts(
  root,
  { maxAgeMs = defaultMaxArtifactAgeMs, nowMs = Date.now() } = {},
) {
  const cutoffMs = nowMs - maxAgeMs;
  const targetDir = join(root, "target");
  const tasks = [
    pruneDirectory(join(root, "dist"), cutoffMs, true),
    pruneDirectory(join(targetDir, "tmp"), cutoffMs, true),
  ];

  let targetEntries = [];
  try {
    targetEntries = await readdir(targetDir, { withFileTypes: true });
  } catch (error) {
    if (error?.code !== "ENOENT") {
      throw error;
    }
  }

  for (const entry of targetEntries) {
    if (entry.isDirectory() && entry.name !== "tmp") {
      tasks.push(pruneIncrementalSessions(join(targetDir, entry.name, "incremental"), cutoffMs));
    }
  }

  const results = await Promise.all(tasks);
  return results.reduce(
    (acc, item) => ({
      removedFiles: acc.removedFiles + item.removedFiles,
      removedBytes: acc.removedBytes + item.removedBytes,
    }),
    { removedFiles: 0, removedBytes: 0 },
  );
}

export async function runGuard(
  root,
  { env = process.env, maxAgeMs = defaultMaxArtifactAgeMs, nowMs = Date.now(), log = console.log, warn = console.warn } = {},
) {
  const maximum = maxArtifactBytes(env);
  const usage = await artifactUsage(root);

  if (usage <= maximum) {
    log(`Build artifacts use ${formatBytes(usage)} of ${formatBytes(maximum)}.`);
    return { usage, afterUsage: usage, maximum, pruned: { removedFiles: 0, removedBytes: 0 } };
  }

  const pruned = await pruneStaleArtifacts(root, { maxAgeMs, nowMs });
  const afterUsage = await artifactUsage(root);
  log(
    `Build artifacts reached ${formatBytes(usage)}, above the ${formatBytes(maximum)} budget; pruned ${pruned.removedFiles} stale files (${formatBytes(pruned.removedBytes)}), remaining ${formatBytes(afterUsage)}.`,
  );
  if (afterUsage > maximum) {
    warn(
      `Warning: Build artifacts still use ${formatBytes(afterUsage)} (above ${formatBytes(maximum)}); active target/ kept intact. Run \`pnpm artifacts:clean\` manually if you want a full cleanup.`,
    );
  }
  return { usage, afterUsage, maximum, pruned };
}

async function main() {
  const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
  const command = process.argv[2] ?? "check";

  if (command === "clean") {
    const usage = await artifactUsage(root);
    await cleanArtifacts(root);
    console.log(`Removed ${formatBytes(usage)} of build artifacts from target/ and dist/.`);
    return;
  }

  if (command === "guard") {
    await runGuard(root);
    return;
  }

  if (command !== "check") {
    throw new Error(`Unknown command: ${command}. Use check, guard, or clean.`);
  }

  const maximum = maxArtifactBytes();
  const usage = await artifactUsage(root);
  const breakdown = usage > maximum ? await artifactUsageBreakdown(root) : null;

  assertWithinBudget(usage, maximum, breakdown);
  console.log(`Build artifacts use ${formatBytes(usage)} of ${formatBytes(maximum)}.`);
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  main().catch((error) => {
    console.error(error.message);
    process.exitCode = 1;
  });
}
