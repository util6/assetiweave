import assert from "node:assert/strict";
import { test } from "node:test";
import {
  GOLDEN_TRIANGLE,
  MIN_MARKET_ENTRIES,
  aggregateResult,
  buildCargoArgs,
  buildVerifyEnv,
  checkBusiness,
  checkEngines,
  checkMarket,
  formatReport,
  main,
  parseArgs,
  parseReport,
} from "./verify-providers-live.mjs";

const BEGIN = "ASSETIWEAVE_VERIFY_REPORT_BEGIN";
const END = "ASSETIWEAVE_VERIFY_REPORT_END";

function makeReport(overrides = {}) {
  return {
    ok: true,
    home: "/tmp/aiw-providers-live-x/home",
    databasePath: "/tmp/aiw-providers-live-x/home/control_plane.sqlite",
    isolated: true,
    providers: [...GOLDEN_TRIANGLE],
    market: {
      status: "passed",
      source: "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json",
      state: "remote",
      entries: 46,
      iconEntries: 46,
      iconViolations: [],
      minEntries: MIN_MARKET_ENTRIES,
      elapsedMs: 930,
    },
    engines: [
      { id: "opencode", status: "passed", health: "ready", version: null, models: 109 },
      { id: "antigravity", status: "passed", health: "ready", version: null, models: 5 },
      { id: "codex", status: "passed", health: "ready", version: "0.174.0", models: 6 },
    ],
    business: {
      status: "passed",
      translation: { status: "passed", engine: "opencode", chars: 6 },
      optimization: { status: "passed", engine: "codex", chars: 21 },
    },
    scratch: { probeEntries: 0, executionEntries: 0, clean: true },
    failures: [],
    ...overrides,
  };
}

function wrapReport(report) {
  return [
    "running 1 test",
    BEGIN,
    JSON.stringify(report, null, 2),
    END,
    "test providers_live_verify ... ok",
  ].join("\n");
}

test("parseArgs 默认核验黄金三角", () => {
  const parsed = parseArgs([]);
  assert.deepEqual(parsed.providers, GOLDEN_TRIANGLE);
  assert.equal(parsed.skipMarket, false);
  assert.equal(parsed.skipAi, false);
  assert.equal(parsed.cargoTargetDir, null);
  assert.equal(parsed.help, false);
});

test("parseArgs 解析重复/逗号分隔 provider 与跳过开关", () => {
  const parsed = parseArgs([
    "--provider",
    "opencode,codex",
    "--provider=antigravity",
    "--skip-market",
    "--skip-ai",
    "--cargo-target-dir=/tmp/cargo-target",
  ]);
  assert.deepEqual(parsed.providers, ["opencode", "codex", "antigravity"]);
  assert.equal(parsed.skipMarket, true);
  assert.equal(parsed.skipAi, true);
  assert.equal(parsed.cargoTargetDir, "/tmp/cargo-target");
});

test("parseArgs 拒绝未知 provider、缺值参数与未知开关", () => {
  assert.throws(() => parseArgs(["--provider", "gemini"]), /未知 provider/);
  assert.throws(() => parseArgs(["--provider"]), /缺少参数值/);
  assert.throws(() => parseArgs(["--cargo-target-dir"]), /缺少参数值/);
  assert.throws(() => parseArgs(["--nope"]), /未知参数/);
});

test("parseArgs 支持 -- 分隔与 -h/--help", () => {
  const parsed = parseArgs(["--", "--provider", "claude", "-h"]);
  assert.deepEqual(parsed.providers, ["claude"]);
  assert.equal(parsed.help, true);
});

test("buildCargoArgs 只调用受控 Rust 入口，不带 aiwc 子命令", () => {
  const args = buildCargoArgs({ providers: GOLDEN_TRIANGLE, cargoTargetDir: null });
  assert.deepEqual(args, [
    "test",
    "-p",
    "asset_core",
    "--test",
    "providers_live_verify",
    "--",
    "--ignored",
    "--nocapture",
  ]);
  assert.equal(args.includes("aiwc"), false);

  const withTarget = buildCargoArgs(
    { providers: GOLDEN_TRIANGLE, cargoTargetDir: null },
    { cargoTargetDir: "/tmp/ct" },
  );
  assert.deepEqual(withTarget.slice(0, 7), [
    "test",
    "-p",
    "asset_core",
    "--test",
    "providers_live_verify",
    "--target-dir",
    "/tmp/ct",
  ]);
});

test("buildVerifyEnv 透传引擎选择与跳过开关", () => {
  const env = buildVerifyEnv(
    { providers: ["codex"], skipMarket: true, skipAi: false },
    { PATH: "/usr/bin" },
  );
  assert.equal(env.PATH, "/usr/bin");
  assert.equal(env.ASSETIWEAVE_PROVIDERS_LIVE_VERIFY, "1");
  assert.equal(env.ASSETIWEAVE_VERIFY_PROVIDERS, "codex");
  assert.equal(env.ASSETIWEAVE_VERIFY_SKIP_MARKET, "1");
  assert.equal(env.ASSETIWEAVE_VERIFY_SKIP_AI, "0");
});

test("parseReport 抽取标记之间的结构化摘要", () => {
  const report = makeReport();
  const parsed = parseReport(wrapReport(report));
  assert.deepEqual(parsed, report);

  assert.equal(parseReport(""), null);
  assert.equal(parseReport("no markers here"), null);
  assert.equal(parseReport(`${BEGIN}\nnot json\n${END}`), null);
  assert.equal(parseReport(`${BEGIN}\n{"ok":true}\n`), null);
});

test("checkMarket 断言条目下界与图标白名单", () => {
  assert.deepEqual(checkMarket(makeReport().market), []);
  assert.deepEqual(
    checkMarket({ ...makeReport().market, entries: MIN_MARKET_ENTRIES - 1 }),
    [`官方 CDN 可用条目 ${MIN_MARKET_ENTRIES - 1} < ${MIN_MARKET_ENTRIES}`],
  );
  assert.deepEqual(
    checkMarket({ ...makeReport().market, iconViolations: ["https://evil.example/icon.svg"] }),
    ["图标元数据越界: https://evil.example/icon.svg"],
  );
  assert.deepEqual(checkMarket({ status: "skipped" }), ["阶段 A 未执行：报告中缺少市场核验结果"]);
  assert.deepEqual(checkMarket({ status: "skipped" }, { skipMarket: true }), []);
});

test("checkEngines 要求每个被请求引擎都通过", () => {
  const options = { providers: ["opencode", "codex"] };
  assert.deepEqual(checkEngines(makeReport().engines, options), []);

  assert.deepEqual(checkEngines(makeReport().engines, { providers: ["claude"] }), [
    "阶段 B 缺少引擎 claude 的核验结果",
  ]);

  const failed = [
    { id: "opencode", status: "passed" },
    { id: "codex", status: "failed", error: "workspace routing discovery timed out" },
  ];
  assert.deepEqual(checkEngines(failed, options), [
    '引擎 codex 未通过（status="failed", error=workspace routing discovery timed out）',
  ]);
});

test("checkBusiness 断言翻译/优化非空且临时目录无残留", () => {
  const report = makeReport();
  assert.deepEqual(checkBusiness(report.business, report.scratch), []);

  assert.deepEqual(checkBusiness({ ...report.business, translation: { status: "passed", chars: 0 } }, report.scratch), [
    "translation 返回空文本",
  ]);
  assert.deepEqual(
    checkBusiness({ ...report.business, optimization: { status: "failed", error: "timeout" } }, report.scratch),
    ['optimization 未通过（status="failed", error=timeout）'],
  );
  assert.deepEqual(checkBusiness(report.business, { probeEntries: 2, executionEntries: 1 }), [
    "探活临时目录残留 2 个",
    "执行临时目录残留 1 个",
  ]);
  assert.deepEqual(
    checkBusiness({ status: "skipped" }, report.scratch, { skipAi: true }),
    [],
  );
});

test("aggregateResult 全绿时退出码为 0", () => {
  const options = { providers: [...GOLDEN_TRIANGLE], skipMarket: false, skipAi: false };
  const verdict = aggregateResult({ report: makeReport(), cargoStatus: 0, options });
  assert.equal(verdict.ok, true);
  assert.equal(verdict.exitCode, 0);
  assert.deepEqual(verdict.problems, []);
});

test("aggregateResult 在缺少摘要、ok=false 或 cargo 失败时非零", () => {
  const options = { providers: [...GOLDEN_TRIANGLE], skipMarket: false, skipAi: false };

  const missing = aggregateResult({ report: null, cargoStatus: 101, options });
  assert.equal(missing.ok, false);
  assert.equal(missing.exitCode, 1);
  assert.match(missing.problems[0], /未在 cargo 输出中找到结构化摘要/);

  const failedReport = aggregateResult({
    report: makeReport({ ok: false, failures: ["engine: codex: state=Error"] }),
    cargoStatus: 101,
    options,
  });
  assert.equal(failedReport.ok, false);
  assert.ok(failedReport.problems.includes("engine: codex: state=Error"));

  const cargoFailed = aggregateResult({ report: makeReport(), cargoStatus: 101, options });
  assert.equal(cargoFailed.ok, false);
  assert.deepEqual(cargoFailed.problems, ["cargo test 退出码 101"]);
});

test("formatReport 渲染三阶段摘要与重试标注", () => {
  const report = makeReport({
    engines: [
      { id: "opencode", status: "passed", health: "ready", version: null, models: 109, elapsedMs: 1300 },
      {
        id: "codex",
        status: "passed",
        health: "ready",
        version: "0.174.0",
        models: 6,
        elapsedMs: 3800,
        retried: true,
        retryReason: "first attempt was state=error models=0",
      },
    ],
    providers: ["opencode", "codex"],
  });
  const lines = [];
  formatReport(report, { ok: true, problems: [] }, { log: (line) => lines.push(line) });
  const text = lines.join("\n");
  assert.match(text, /A · 官方 CDN 市场: passed entries=46/);
  assert.match(text, /B · opencode: passed health=ready/);
  assert.match(text, /B · codex: passed .*retried\(first attempt was state=error models=0\)/);
  assert.match(text, /C · translation: passed engine=opencode chars=6/);
  assert.match(text, /临时目录清理: probe=0 execution=0/);
  assert.match(text, /结论: PASS/);
});

test("main 调用 cargo 并解析摘要；全绿返回 0，失败返回 1", () => {
  const calls = [];
  const logs = [];
  const logger = { log: (line) => logs.push(line), error: (line) => logs.push(line) };
  const env = { CARGO_TARGET_DIR: "/tmp/cargo-target" };

  const okCode = main([], {
    env,
    logger,
    cwd: "/repo",
    spawn: (cmd, args, options) => {
      calls.push({ cmd, args, options });
      return { status: 0, stdout: wrapReport(makeReport()), stderr: "" };
    },
  });
  assert.equal(okCode, 0);
  assert.equal(calls[0].cmd, "cargo");
  assert.deepEqual(calls[0].args, [
    "test",
    "-p",
    "asset_core",
    "--test",
    "providers_live_verify",
    "--target-dir",
    "/tmp/cargo-target",
    "--",
    "--ignored",
    "--nocapture",
  ]);
  assert.equal(calls[0].options.env.ASSETIWEAVE_PROVIDERS_LIVE_VERIFY, "1");
  assert.equal(calls[0].options.env.CARGO_TARGET_DIR, "/tmp/cargo-target");

  const failCode = main(["--provider", "codex"], {
    env,
    logger,
    cwd: "/repo",
    spawn: () => ({
      status: 101,
      stdout: wrapReport(
        makeReport({
          ok: false,
          engines: [{ id: "codex", status: "failed", error: "routing timeout" }],
          failures: ["engine: codex: probe failed"],
        }),
      ),
      stderr: "",
    }),
  });
  assert.equal(failCode, 1);
  assert.match(logs.join("\n"), /结论: FAIL/);
});

test("main 在 cargo 未产出摘要时打印原始输出尾部并失败", () => {
  const logs = [];
  const code = main([], {
    env: {},
    logger: { log: (line) => logs.push(line), error: (line) => logs.push(line) },
    cwd: "/repo",
    spawn: () => ({ status: 101, stdout: "", stderr: "error[E0308]: mismatched types" }),
  });
  assert.equal(code, 1);
  assert.match(logs.join("\n"), /error\[E0308\]: mismatched types/);
});

test("main --help 直接返回 0 且不启动 cargo", () => {
  let spawned = false;
  const logs = [];
  const code = main(["--help"], {
    env: {},
    logger: { log: (line) => logs.push(line), error: () => {} },
    spawn: () => {
      spawned = true;
      return { status: 0, stdout: "", stderr: "" };
    },
  });
  assert.equal(code, 0);
  assert.equal(spawned, false);
  assert.match(logs.join("\n"), /pnpm providers:verify-live/);
});
