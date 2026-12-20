import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import {
  formatSummaryReport,
  parseArgs,
  parseTimeLOutput,
  snapshotPathIntegrity,
} from "./bench-conversation-storage.mjs";

test("parseArgs parses real and synthetic options with defaults", () => {
  const real = parseArgs(["--mode", "real", "--out", "/tmp/r.json", "--skip-build"]);
  assert.equal(real.mode, "real");
  assert.equal(real.out, "/tmp/r.json");
  assert.equal(real.skipBuild, true);

  const syn = parseArgs(["--mode", "synthetic", "--scale", "10", "--iterations", "5"]);
  assert.equal(syn.mode, "synthetic");
  assert.equal(syn.scale, 10);
  assert.equal(syn.iterations, 5);
  assert.throws(() => parseArgs(["--mode", "bogus"]), /Invalid --mode/);
  for (const flag of ["--mode", "--out", "--scale", "--iterations", "--source-home", "--keyword"]) {
    assert.throws(() => parseArgs([flag]), new RegExp(`Missing value for ${flag}`));
  }
  assert.throws(() => parseArgs(["--mode", "--skip-build"]), /Missing value for --mode/);
});

test("parseTimeLOutput extracts elapsed ms, max rss, and peak footprint", () => {
  const sample = `
        1.42 real         0.31 user         0.12 sys
           48168960  maximum resident set size
                  0  average shared memory size
           29491200  peak memory footprint
`;
  const parsed = parseTimeLOutput(sample);
  assert.deepEqual(parsed, {
    elapsed_ms: 1420,
    max_rss_bytes: 48168960,
    peak_footprint_bytes: 29491200,
  });
});

test("snapshotPathIntegrity tracks files and directories without mutation", async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "aiw-bench-test-"));
  try {
    const file = path.join(dir, "sample.db");
    fs.writeFileSync(file, "hello sqlite");
    const snap1 = await snapshotPathIntegrity(file);
    const snap2 = await snapshotPathIntegrity(file);
    assert.equal(snap1.exists, true);
    assert.equal(snap1.kind, "file");
    assert.deepEqual(snap1, snap2);

    const dirSnap = await snapshotPathIntegrity(dir);
    assert.equal(dirSnap.exists, true);
    assert.equal(dirSnap.kind, "dir");
    assert.equal(dirSnap.fileCount, 1);

    const missing = await snapshotPathIntegrity(path.join(dir, "nope"));
    assert.deepEqual(missing, { exists: false });
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("formatSummaryReport renders all five metric sections", () => {
  const text = formatSummaryReport({
    mode: "real",
    scale: 1,
    cli_cold_start: [
      { command: "aiwc conversation list --no-sync --format json", exit_code: 0, wall_ms: 120, max_rss_bytes: 33554432 },
    ],
    storage: {
      disk: {
        db_bytes: 104857600,
        page_count: 25600,
        freelist_count: 100,
        sessions_count: 3000,
        turns_count: 10000,
        parts_count: 240000,
        search_index_bytes: 52428800,
        search_index_files: 12,
      },
      queries: {
        list_50_with_model_tags: { p50_us: 1200, p99_us: 3400, avg_us: 1500 },
        prefix_part_8hex: null,
      },
      import: { sessions: 30, turns: 150, parts: 2250, elapsed_ms: 500, turns_per_sec: 300, parts_per_sec: 4500 },
      concurrency: { read_count: 100, read_errors: 0, read_p99_us: 4000, write_count: 10, busy_snapshot_517_count: 0, busy_5_count: 0, other_write_errors: 0 },
    },
  });
  assert.match(text, /DB: 100\.00 MiB/);
  assert.match(text, /Search index: 50\.00 MiB/);
  assert.match(text, /max_rss=32\.00 MiB/);
  assert.match(text, /Query list_50_with_model_tags:/);
  assert.match(text, /Import: 30s\/150t\/2250p/);
  assert.match(text, /busy_517=0/);
});
