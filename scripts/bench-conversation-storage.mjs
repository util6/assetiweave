import { execFileSync, spawnSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

export function parseArgs(argv) {
  const opts = {
    mode: "real",
    out: null,
    skipBuild: false,
    scale: 10,
    iterations: 20,
    sourceHome: path.join(os.homedir(), ".assetiweave"),
    keyword: "session",
  };
  const requireValue = (flag, index) => {
    const value = argv[index];
    if (value === undefined || value === "" || value.startsWith("--")) {
      throw new Error(`Missing value for ${flag}`);
    }
    return value;
  };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--mode") opts.mode = requireValue(arg, ++i);
    else if (arg === "--out") opts.out = requireValue(arg, ++i);
    else if (arg === "--skip-build") opts.skipBuild = true;
    else if (arg === "--scale") opts.scale = Math.max(1, Number(requireValue(arg, ++i)) || 1);
    else if (arg === "--iterations") opts.iterations = Math.max(1, Number(requireValue(arg, ++i)) || 20);
    else if (arg === "--source-home") opts.sourceHome = requireValue(arg, ++i);
    else if (arg === "--keyword") opts.keyword = requireValue(arg, ++i);
    else throw new Error(`Unknown argument: ${arg}`);
  }
  if (opts.mode !== "real" && opts.mode !== "synthetic") {
    throw new Error(`Invalid --mode ${opts.mode}; expected real|synthetic`);
  }
  return opts;
}

export function parseTimeLOutput(stderrText) {
  const text = String(stderrText || "");
  const realMatch = text.match(/^\s*([\d.]+)\s+real\b/m);
  const rssMatch = text.match(/^\s*(\d+)\s+maximum resident set size\b/m);
  const peakFootprintMatch = text.match(/^\s*(\d+)\s+peak memory footprint\b/m);
  return {
    elapsed_ms: realMatch ? Math.round(Number(realMatch[1]) * 1000) : null,
    max_rss_bytes: rssMatch ? Number(rssMatch[1]) : null,
    peak_footprint_bytes: peakFootprintMatch ? Number(peakFootprintMatch[1]) : null,
  };
}

export async function sha256File(filePath) {
  if (!fs.existsSync(filePath)) return null;
  const hash = crypto.createHash("sha256");
  return new Promise((resolve, reject) => {
    const stream = fs.createReadStream(filePath);
    stream.on("data", (chunk) => hash.update(chunk));
    stream.on("error", reject);
    stream.on("end", () => resolve(hash.digest("hex")));
  });
}

export async function snapshotPathIntegrity(targetPath) {
  if (!fs.existsSync(targetPath)) return { exists: false };
  const stat = fs.statSync(targetPath);
  if (stat.isFile()) {
    return {
      exists: true,
      kind: "file",
      size: stat.size,
      mtimeMs: stat.mtimeMs,
      sha256: await sha256File(targetPath),
    };
  }
  const files = [];
  const walk = (dir) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.isFile()) {
        const s = fs.statSync(full);
        files.push(`${path.relative(targetPath, full)}:${s.size}:${s.mtimeMs}`);
      }
    }
  };
  walk(targetPath);
  const digest = crypto.createHash("sha256").update(files.join("\n")).digest("hex");
  return {
    exists: true,
    kind: "dir",
    fileCount: files.length,
    mtimeMs: stat.mtimeMs,
    manifestSha256: digest,
  };
}

function clonePath(src, dst, isDir) {
  if (!fs.existsSync(src)) return false;
  const args = isDir ? ["-cR", src, dst] : ["-c", src, dst];
  const res = spawnSync("cp", args, { stdio: "pipe" });
  if (res.status === 0) return true;
  fs.cpSync(src, dst, { recursive: isDir });
  return true;
}

function findActiveSearchGeneration(indexBaseDir, dbPath, prodDbPath) {
  if (!fs.existsSync(indexBaseDir)) return null;
  try {
    const out = execFileSync(
      "sqlite3",
      [`file:${dbPath}?mode=ro`, "SELECT active_generation FROM conversation_search_index_state LIMIT 1;"],
      { encoding: "utf8" },
    ).trim();
    if (!out) return null;
    const preferredHash = crypto
      .createHash("sha256")
      .update(path.resolve(prodDbPath || dbPath))
      .digest("hex")
      .slice(0, 16);
    const preferredCandidate = path.join(indexBaseDir, preferredHash, "index", out);
    if (fs.existsSync(preferredCandidate) && fs.statSync(preferredCandidate).isDirectory()) {
      return preferredCandidate;
    }
    for (const entry of fs.readdirSync(indexBaseDir)) {
      const candidate = path.join(indexBaseDir, entry, "index", out);
      if (fs.existsSync(candidate) && fs.statSync(candidate).isDirectory()) return candidate;
    }
  } catch (err) {
    console.warn(`[bench] failed to locate active search generation: ${err?.message || err}`);
    return null;
  }
  return null;
}

function pickSampleSession8Hex(dbPath) {
  try {
    const hex = execFileSync(
      "sqlite3",
      [
        `file:${dbPath}?mode=ro`,
        "SELECT lower(hex(session_id)) FROM conversation_sessions WHERE turn_count BETWEEN 20 AND 40 ORDER BY turn_count DESC LIMIT 1;",
      ],
      { encoding: "utf8" },
    ).trim();
    const fallback = hex || execFileSync(
      "sqlite3",
      [`file:${dbPath}?mode=ro`, "SELECT lower(hex(session_id)) FROM conversation_sessions LIMIT 1;"],
      { encoding: "utf8" },
    ).trim();
    if (!fallback) return null;
    return fallback.slice(0, 8);
  } catch (err) {
    console.warn(`[bench] failed to pick sample session: ${err?.message || err}`);
    return null;
  }
}

function cargoTargetDir() {
  return process.env.CARGO_TARGET_DIR || path.join(REPO_ROOT, "target");
}

function ensureReleaseBinaries(skipBuild) {
  const targetDir = cargoTargetDir();
  const benchBin = path.join(targetDir, "release", "examples", "storage_bench");
  const aiwcBin = path.join(targetDir, "release", "aiwc");
  if (!skipBuild) {
    const buildEnv = {
      ...process.env,
      ...(process.platform === "darwin" && !process.env.CARGO_PROFILE_RELEASE_BUILD_OVERRIDE_DEBUG
        ? { CARGO_PROFILE_RELEASE_BUILD_OVERRIDE_DEBUG: "line-tables-only" }
        : {}),
    };
    execFileSync(
      "cargo",
      ["build", "--release", "-p", "conversation_search", "--example", "storage_bench"],
      { cwd: REPO_ROOT, env: buildEnv, stdio: "inherit" },
    );
    execFileSync(
      "cargo",
      ["build", "--release", "-p", "cli", "--bin", "aiwc"],
      { cwd: REPO_ROOT, env: buildEnv, stdio: "inherit" },
    );
  }
  if (!fs.existsSync(benchBin)) throw new Error(`Missing release binary: ${benchBin}`);
  if (!fs.existsSync(aiwcBin)) throw new Error(`Missing release binary: ${aiwcBin}`);
  return { benchBin, aiwcBin };
}

function measureCliColdStart(aiwcBin, args, env) {
  const t0 = performance.now();
  let res;
  if (process.platform === "darwin" && fs.existsSync("/usr/bin/time")) {
    res = spawnSync("/usr/bin/time", ["-l", aiwcBin, ...args], {
      env,
      encoding: "utf8",
      maxBuffer: 32 * 1024 * 1024,
    });
    const metrics = parseTimeLOutput(res.stderr);
    return {
      command: `aiwc ${args.join(" ")}`,
      exit_code: res.status,
      wall_ms: Math.round(performance.now() - t0),
      ...metrics,
    };
  }
  res = spawnSync(aiwcBin, args, { env, encoding: "utf8", maxBuffer: 32 * 1024 * 1024 });
  return {
    command: `aiwc ${args.join(" ")}`,
    exit_code: res.status,
    wall_ms: Math.round(performance.now() - t0),
    elapsed_ms: Math.round(performance.now() - t0),
    max_rss_bytes: null,
    peak_footprint_bytes: null,
  };
}

export function formatSummaryReport(report) {
  const lines = [
    `=== Conversation Storage Bench (${report.mode}, scale=${report.scale}) ===`,
    `DB: ${(report.storage.disk.db_bytes / 1048576).toFixed(2)} MiB | pages=${report.storage.disk.page_count} | freelist=${report.storage.disk.freelist_count} | sessions=${report.storage.disk.sessions_count} | turns=${report.storage.disk.turns_count} | parts=${report.storage.disk.parts_count}`,
  ];
  if (report.storage.disk.search_index_bytes != null) {
    lines.push(
      `Search index: ${(report.storage.disk.search_index_bytes / 1048576).toFixed(2)} MiB (${report.storage.disk.search_index_files} files)`,
    );
  }
  for (const cli of report.cli_cold_start || []) {
    const rssMb = cli.max_rss_bytes ? `${(cli.max_rss_bytes / 1048576).toFixed(2)} MiB` : "n/a";
    lines.push(`CLI: ${cli.command} -> exit=${cli.exit_code} wall=${cli.wall_ms}ms max_rss=${rssMb}`);
  }
  const q = report.storage.queries;
  for (const [name, stat] of Object.entries(q)) {
    if (!stat) continue;
    lines.push(`Query ${name}: p50=${(stat.p50_us / 1000).toFixed(2)}ms p99=${(stat.p99_us / 1000).toFixed(2)}ms avg=${(stat.avg_us / 1000).toFixed(2)}ms`);
  }
  const imp = report.storage.import;
  lines.push(`Import: ${imp.sessions}s/${imp.turns}t/${imp.parts}p in ${imp.elapsed_ms.toFixed(1)}ms (${imp.turns_per_sec.toFixed(1)} turns/s, ${imp.parts_per_sec.toFixed(1)} parts/s)`);
  const c = report.storage.concurrency;
  lines.push(`Concurrency: reads=${c.read_count} (err=${c.read_errors}) read_p99=${(c.read_p99_us / 1000).toFixed(2)}ms writes=${c.write_count} busy_517=${c.busy_snapshot_517_count} busy_5=${c.busy_5_count} other_err=${c.other_write_errors}`);
  return lines.join("\n");
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  const { benchBin, aiwcBin } = ensureReleaseBinaries(opts.skipBuild);

  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "aiw-storage-bench-"));
  const tmpHome = path.join(tmpDir, "home");
  const tmpLogs = path.join(tmpDir, "logs");
  const tmpMemories = path.join(tmpDir, "memories");
  fs.mkdirSync(tmpHome, { recursive: true });
  fs.mkdirSync(tmpLogs, { recursive: true });
  fs.mkdirSync(tmpMemories, { recursive: true });
  const clonedDb = path.join(tmpHome, "app.db");

  let prodBefore = null;
  let searchIndexArg = null;
  let cliColdStart = [];
  let cloneDbMutationDuringCli = null;

  try {
    const isolatedEnv = {
      ...process.env,
      ASSETIWEAVE_HOME: tmpHome,
      ASSETIWEAVE_DB_PATH: clonedDb,
      ASSETIWEAVE_LOG_DIR: tmpLogs,
      ASSETIWEAVE_MEMORY_ROOT: tmpMemories,
    };

    if (opts.mode === "real") {
      const prodDb = path.join(opts.sourceHome, "app.db");
      const prodWal = `${prodDb}-wal`;
      const prodShm = `${prodDb}-shm`;
      const prodIdx = path.join(opts.sourceHome, "conversation-search-index");
      if (!fs.existsSync(prodDb)) throw new Error(`Production DB not found: ${prodDb}`);

      prodBefore = {
        db: await snapshotPathIntegrity(prodDb),
        wal: await snapshotPathIntegrity(prodWal),
        index: await snapshotPathIntegrity(prodIdx),
      };

      clonePath(prodDb, clonedDb, false);
      clonePath(prodWal, `${clonedDb}-wal`, false);
      clonePath(prodShm, `${clonedDb}-shm`, false);
      const clonedIdx = path.join(tmpHome, "conversation-search-index");
      if (fs.existsSync(prodIdx)) {
        clonePath(prodIdx, clonedIdx, true);
        searchIndexArg = findActiveSearchGeneration(clonedIdx, clonedDb, prodDb);
      }

      const cloneBeforeCli = {
        db: await snapshotPathIntegrity(clonedDb),
        wal: await snapshotPathIntegrity(`${clonedDb}-wal`),
      };
      cliColdStart.push(measureCliColdStart(aiwcBin, ["conversation", "list", "--no-sync", "--format", "json"], isolatedEnv));
      const sample8 = pickSampleSession8Hex(clonedDb);
      if (sample8) {
        cliColdStart.push(measureCliColdStart(aiwcBin, ["conversation", "outline", sample8, "--layer", "outline", "--format", "json"], isolatedEnv));
      }
      const cloneAfterCli = {
        db: await snapshotPathIntegrity(clonedDb),
        wal: await snapshotPathIntegrity(`${clonedDb}-wal`),
      };
      cloneDbMutationDuringCli = {
        db_changed: JSON.stringify(cloneBeforeCli.db) !== JSON.stringify(cloneAfterCli.db),
        wal_changed: JSON.stringify(cloneBeforeCli.wal) !== JSON.stringify(cloneAfterCli.wal),
      };
    }

    const benchArgs = [
      "--db", clonedDb,
      "--mode", opts.mode,
      "--scale", String(opts.scale),
      "--iterations", String(opts.iterations),
      "--keyword", opts.keyword,
    ];
    if (searchIndexArg) benchArgs.push("--search-index", searchIndexArg);

    const benchOut = execFileSync(benchBin, benchArgs, {
      env: isolatedEnv,
      encoding: "utf8",
      maxBuffer: 16 * 1024 * 1024,
    }).trim();
    const lastLine = benchOut.split(/\r?\n/).pop();
    const storage = JSON.parse(lastLine);

    let prodUnchanged = null;
    if (opts.mode === "real") {
      const prodDb = path.join(opts.sourceHome, "app.db");
      const prodWal = `${prodDb}-wal`;
      const prodIdx = path.join(opts.sourceHome, "conversation-search-index");
      const prodAfter = {
        db: await snapshotPathIntegrity(prodDb),
        wal: await snapshotPathIntegrity(prodWal),
        index: await snapshotPathIntegrity(prodIdx),
      };
      prodUnchanged = JSON.stringify(prodBefore) === JSON.stringify(prodAfter);
      if (!prodUnchanged) {
        throw new Error("CRITICAL: production DB or search index changed during benchmark!");
      }
    }

    const report = {
      captured_at: new Date().toISOString(),
      mode: opts.mode,
      scale: opts.scale,
      prod_unchanged: prodUnchanged,
      clone_db_mutation_during_cli: cloneDbMutationDuringCli,
      cli_cold_start: cliColdStart,
      storage,
    };

    if (opts.out) {
      fs.mkdirSync(path.dirname(path.resolve(opts.out)), { recursive: true });
      fs.writeFileSync(opts.out, `${JSON.stringify(report, null, 2)}\n`, "utf8");
    }
    console.log(formatSummaryReport(report));
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  await main();
}
