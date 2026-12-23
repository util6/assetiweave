import assert from "node:assert/strict";
import { test } from "node:test";
import {
  ADMITTED_BUSINESS_ENGINES,
  ANTIGRAVITY_NO_SESSION_DELETE_VERSIONS,
  GOLDEN_TRIANGLE,
  MIN_MARKET_ENTRIES,
  aggregateResult,
  buildCargoArgs,
  buildVerifyEnv,
  checkBusiness,
  checkCapabilities,
  checkEngines,
  checkExternalSessions,
  checkAuthOverlay,
  checkGating,
  checkImportReadOnly,
  checkManualOnly,
  checkMarket,
  formatReport,
  main,
  parseArgs,
  parseReport,
} from "./verify-providers-live.mjs";

const BEGIN = "ASSETIWEAVE_VERIFY_REPORT_BEGIN";
const END = "ASSETIWEAVE_VERIFY_REPORT_END";

function capabilities(overrides = {}) {
  return {
    status: "passed",
    probedVersion: "1.0.0",
    probeState: "confirmed",
    supportsEphemeralSession: true,
    supportsNativeSessionDelete: true,
    supportsNativeResume: true,
    supportsNativeSessionList: false,
    supportsNativeFork: false,
    supportsTextGeneration: true,
    supportsMcpTools: true,
    supportsImageInput: true,
    supportsAudioInput: false,
    supportsEmbeddedContext: true,
    expectedEphemeralSession: true,
    problems: [],
    ...overrides,
  };
}

function makeEngine(id, overrides = {}) {
  const base = {
    opencode: {
      version: null,
      probedVersion: "2.4.5",
      models: 109,
      capabilities: capabilities({ probedVersion: "2.4.5" }),
    },
    antigravity: {
      version: null,
      probedVersion: "1.5.25",
      models: 5,
      capabilities: capabilities({
        probedVersion: "1.5.25",
        supportsEphemeralSession: false,
        supportsNativeSessionDelete: false,
        supportsTextGeneration: false,
        expectedEphemeralSession: false,
      }),
    },
    codex: {
      version: "0.174.0",
      probedVersion: "0.174.0",
      models: 6,
      capabilities: capabilities({
        probedVersion: "0.174.0",
        supportsNativeSessionDelete: false,
      }),
    },
  }[id];
  return {
    id,
    status: "passed",
    health: "ready",
    elapsedMs: 1200,
    attempts: 1,
    retried: false,
    ...base,
    ...overrides,
  };
}

function makeGating(overrides = {}) {
  return {
    status: "passed",
    engine: "antigravity",
    slot: "translation.card",
    port: {
      status: "rejected",
      code: "unsupported_capability",
      missing: ["text_generation", "ephemeral_session"],
      unconfirmed: false,
      elapsedMs: 0,
    },
    business: {
      status: "rejected",
      code: "ai_binding_needs_repair",
      repairReason: "capability_missing",
      missingCapabilities: ["text_generation", "ephemeral_session"],
      candidateSelectable: false,
    },
    executionScratch: { before: 0, after: 0 },
    antigravityConversations: { before: 1088, after: 1088, new: [] },
    foreign: [],
    ...overrides,
  };
}

function makeBusiness(overrides = {}) {
  const runs = [];
  for (const engine of ADMITTED_BUSINESS_ENGINES) {
    runs.push({
      slot: "translation.card",
      engine,
      status: "passed",
      classification: "passed",
      chars: 6,
    });
    runs.push({
      slot: "prompt.optimization",
      engine,
      status: "passed",
      classification: "passed",
      chars: 21,
    });
  }
  return {
    status: "passed",
    engines: [...ADMITTED_BUSINESS_ENGINES],
    completedEngines: [...ADMITTED_BUSINESS_ENGINES],
    upstreamGaps: [],
    bindings: [
      {
        slot: "translation.card",
        engine: "opencode",
        repairReason: null,
        missingCapabilities: [],
      },
    ],
    runs,
    ...overrides,
  };
}

function makeExternal(overrides = {}) {
  return {
    status: "passed",
    sandboxMarker: "aiw-providers-live-test",
    providers: [...GOLDEN_TRIANGLE],
    baseline: {
      opencodeSession: 718,
      opencodeSessionV2: 757,
      codexRollouts: 22,
      antigravityConversations: 1087,
    },
    afterProbes: {
      opencodeSession: 718,
      opencodeSessionV2: 757,
      codexRollouts: 22,
      antigravityConversations: 1088,
    },
    afterBusiness: {
      opencodeSession: 718,
      opencodeSessionV2: 757,
      codexRollouts: 22,
      antigravityConversations: 1088,
    },
    probeResidue: {
      ours: [],
      foreign: [],
      antigravity: ["09cd40f3"],
      antigravityOurs: ["09cd40f3"],
    },
    postProbeResidue: {
      ours: [],
      foreign: [],
      antigravity: [],
      antigravityOurs: [],
    },
    residue: {
      ours: [],
      foreign: [],
      probeAntigravity: ["09cd40f3"],
      postProbeAntigravity: [],
      verdict: "none",
    },
    clean: true,
    ...overrides,
  };
}

function makeImportReadOnly(overrides = {}) {
  return {
    status: "passed",
    root: "/Users/tester/.cockpit_tools",
    rootOrigin: "default_directory",
    entriesFingerprinted: 12,
    changedEntries: [],
    addedEntries: [],
    removedEntries: [],
    ambientChurn: [],
    ambientChurnEntries: 0,
    controlWindowClean: true,
    importWindowChanged: 0,
    indexFilesPresent: 4,
    zeroChange: true,
    newCount: 2,
    refreshableCount: 0,
    alreadyUpToDateCount: 0,
    conflictCount: 0,
    unreadableCount: 0,
    items: [],
    caveat: "the external on-disk schema is inferred, not observed",
    ...overrides,
  };
}

function makeAuthOverlay(overrides = {}) {
  return {
    status: "passed",
    sharedHome: "/tmp/managed-anchors/codex-shared",
    shadowHome: "/tmp/managed-anchors/codex-overlay",
    projectedEntries: ["sessions", "skills", "logs"],
    violations: [],
    handshake: {
      status: "passed",
      state: "Ready",
      probedVersion: "0.174.0",
      probeState: "confirmed",
    },
    hostResidue: [],
    ...overrides,
  };
}

function makeManualOnly(overrides = {}) {
  return {
    status: "passed",
    policy: "manual_only",
    automaticReads: 0,
    manualReads: 1,
    autoReport: {
      refreshed: ["codex"],
      skippedManualOnly: ["antigravity"],
      skippedCooldown: [],
      failed: [],
    },
    problems: [],
    caveat: "the production usage reader is not wired; the guard is what is asserted",
    ...overrides,
  };
}

function makeReport(overrides = {}) {
  return {
    ok: true,
    home: "/tmp/aiw-providers-live-x/home",
    databasePath: "/tmp/aiw-providers-live-x/home/control_plane.sqlite",
    isolated: true,
    providers: [...GOLDEN_TRIANGLE],
    market: {
      status: "passed",
      source:
        "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json",
      state: "remote",
      entries: 46,
      iconEntries: 46,
      iconViolations: [],
      minEntries: MIN_MARKET_ENTRIES,
      elapsedMs: 930,
    },
    engines: [
      makeEngine("opencode"),
      makeEngine("antigravity"),
      makeEngine("codex"),
    ],
    gating: makeGating(),
    business: makeBusiness(),
    importReadOnly: makeImportReadOnly(),
    authOverlay: makeAuthOverlay(),
    manualOnly: makeManualOnly(),
    scratch: { probeEntries: 0, executionEntries: 0, clean: true },
    externalSessions: makeExternal(),
    failures: [],
    warnings: [],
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
  const args = buildCargoArgs({
    providers: GOLDEN_TRIANGLE,
    cargoTargetDir: null,
  });
  assert.deepEqual(args, [
    "test",
    "-p",
    "asset_service",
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
    "asset_service",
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
    checkMarket({
      ...makeReport().market,
      iconViolations: ["https://evil.example/icon.svg"],
    }),
    ["图标元数据越界: https://evil.example/icon.svg"],
  );
  assert.deepEqual(checkMarket({ status: "skipped" }), [
    "阶段 A 未执行：报告中缺少市场核验结果",
  ]);
  assert.deepEqual(
    checkMarket({ status: "skipped" }, { skipMarket: true }),
    [],
  );
});

test("checkEngines 要求每个被请求引擎都通过", () => {
  const options = { providers: ["opencode", "codex"] };
  assert.deepEqual(checkEngines(makeReport().engines, options), []);

  assert.deepEqual(
    checkEngines(makeReport().engines, { providers: ["claude"] }),
    ["阶段 B 缺少引擎 claude 的核验结果"],
  );

  const failed = [
    { id: "opencode", status: "passed" },
    {
      id: "codex",
      status: "failed",
      error: "workspace routing discovery timed out",
    },
  ];
  assert.deepEqual(checkEngines(failed, options), [
    '引擎 codex 未通过（status="failed", error=workspace routing discovery timed out）',
  ]);
});

test("checkCapabilities 断言能力真值、probedVersion 与确认态", () => {
  const options = { providers: [...GOLDEN_TRIANGLE] };
  assert.deepEqual(checkCapabilities(makeReport().engines, options), []);

  const noVersion = makeReport().engines.map((engine) =>
    engine.id === "codex"
      ? { ...engine, capabilities: capabilities({ probedVersion: "" }) }
      : engine,
  );
  assert.deepEqual(checkCapabilities(noVersion, options), [
    "引擎 codex 的 probedVersion 为空",
  ]);

  const unconfirmed = makeReport().engines.map((engine) =>
    engine.id === "opencode"
      ? { ...engine, capabilities: capabilities({ probeState: "unprobed" }) }
      : engine,
  );
  assert.deepEqual(checkCapabilities(unconfirmed, options), [
    '引擎 opencode 的 probeState="unprobed"，期望 confirmed',
  ]);
});

test("checkCapabilities 要求 opencode 精确识别 sessionCapabilities.delete", () => {
  const options = { providers: ["opencode"] };
  const engines = [
    makeEngine("opencode", {
      capabilities: capabilities({ supportsNativeSessionDelete: false }),
    }),
  ];
  assert.deepEqual(checkCapabilities(engines, options), [
    "引擎 opencode 未识别到 sessionCapabilities.delete",
  ]);
});

test("checkCapabilities 把 antigravity 版本期望钉死，未知版本直接判失败", () => {
  const options = { providers: ["antigravity"] };

  // 已钉死版本 + 诚实回报 false → 通过
  assert.deepEqual(checkCapabilities([makeEngine("antigravity")], options), []);

  // 已钉死版本却回报 true → 硬失败
  const lying = [
    makeEngine("antigravity", {
      capabilities: capabilities({
        probedVersion: ANTIGRAVITY_NO_SESSION_DELETE_VERSIONS[0],
        supportsEphemeralSession: true,
        supportsNativeSessionDelete: true,
      }),
    }),
  ];
  assert.deepEqual(checkCapabilities(lying, options), [
    `引擎 antigravity（${ANTIGRAVITY_NO_SESSION_DELETE_VERSIONS[0]}）的 supportsEphemeralSession=true，期望 false`,
  ]);

  // 升级到未钉死的版本 → 必须由人重新验收，而不是静默放行
  const upgraded = [
    makeEngine("antigravity", {
      capabilities: capabilities({
        probedVersion: "9.9.9",
        supportsEphemeralSession: true,
        supportsNativeSessionDelete: true,
      }),
    }),
  ];
  assert.deepEqual(checkCapabilities(upgraded, options), [
    `引擎 antigravity 的 probedVersion="9.9.9" 不在已钉死的「未宣告 delete」版本集合 ${ANTIGRAVITY_NO_SESSION_DELETE_VERSIONS.join(
      "/",
    )} 内，需要人工重新验收该门禁`,
  ]);
});

test("checkGating 断言门面与业务边界都在拉起子进程之前拒绝", () => {
  const options = { providers: [...GOLDEN_TRIANGLE] };
  assert.deepEqual(checkGating(makeGating(), options), []);

  // antigravity 不在选择内时门控阶段被跳过
  assert.deepEqual(
    checkGating({ status: "skipped" }, { providers: ["codex"] }),
    [],
  );

  const admitted = makeGating({
    port: { status: "admitted", code: "ok", missing: [], unconfirmed: false },
  });
  assert.ok(
    checkGating(admitted, options).includes(
      '执行门面未以 unsupported_capability 拒绝（code="ok"）',
    ),
  );

  const unconfirmed = makeGating({
    port: {
      status: "rejected",
      code: "unsupported_capability",
      missing: [],
      unconfirmed: true,
    },
  });
  assert.ok(
    checkGating(unconfirmed, options).some((problem) =>
      /unconfirmed=true/.test(problem),
    ),
  );

  const spawned = makeGating({ executionScratch: { before: 0, after: 1 } });
  assert.ok(
    checkGating(spawned, options).some((problem) =>
      /被拒绝的执行创建了执行临时目录/.test(problem),
    ),
  );

  const leaked = makeGating({
    antigravityConversations: { before: 1088, after: 1089, new: ["abc"] },
  });
  assert.ok(
    checkGating(leaked, options).some((problem) =>
      /Antigravity 外部存储留下了 1 条新会话/.test(problem),
    ),
  );

  const swapped = makeGating({
    business: {
      status: "rejected",
      code: "ai_binding_needs_repair",
      repairReason: "instance_missing",
      missingCapabilities: [],
      candidateSelectable: false,
    },
  });
  assert.ok(
    checkGating(swapped, options).some((problem) =>
      /repairReason="instance_missing"，期望 capability_missing/.test(problem),
    ),
  );
});

test("checkBusiness 断言每个准入引擎上的两个槽位都返回有效文本", () => {
  const report = makeReport();
  const options = { providers: [...GOLDEN_TRIANGLE], skipAi: false };
  assert.deepEqual(checkBusiness(report.business, report.scratch, options), []);

  const missingRun = makeBusiness({
    runs: report.business.runs.filter((run) => run.engine !== "codex"),
  });
  assert.deepEqual(checkBusiness(missingRun, report.scratch, options), [
    "阶段 D 缺少 codex 上的 translation.card 请求",
    "阶段 D 缺少 codex 上的 prompt.optimization 请求",
  ]);

  const empty = makeBusiness({
    runs: report.business.runs.map((run) =>
      run.slot === "translation.card" && run.engine === "opencode"
        ? { ...run, chars: 0 }
        : run,
    ),
  });
  assert.deepEqual(checkBusiness(empty, report.scratch, options), [
    "opencode 上的 translation.card 返回空文本",
  ]);

  const broken = makeBusiness({
    bindings: [
      {
        slot: "translation.card",
        engine: "opencode",
        repairReason: "capability_missing",
        missingCapabilities: ["ephemeral_session"],
      },
    ],
  });
  assert.deepEqual(checkBusiness(broken, report.scratch, options), [
    "槽位 translation.card 在 opencode 上绑定需修复（capability_missing）",
  ]);

  assert.deepEqual(
    checkBusiness(
      report.business,
      { probeEntries: 2, executionEntries: 1 },
      options,
    ),
    ["探活临时目录残留 2 个", "执行临时目录残留 1 个"],
  );

  assert.deepEqual(
    checkBusiness({ status: "skipped" }, report.scratch, {
      skipAi: true,
      providers: [],
    }),
    [],
  );

  // 没有准入引擎时阶段 D 合法跳过
  assert.deepEqual(
    checkBusiness({ status: "skipped" }, report.scratch, {
      skipAi: false,
      providers: ["antigravity"],
    }),
    [],
  );
});

test("checkExternalSessions 断言零本轮残留且探活后 Antigravity 不得新增", () => {
  assert.deepEqual(checkExternalSessions(makeExternal()), []);

  assert.deepEqual(checkExternalSessions(null), [
    "报告中缺少外部会话存储核验结果",
  ]);

  const ours = makeExternal({
    residue: {
      ours: [
        "opencode.session_v2:ses_x (directory=/tmp/aiw-providers-live-test/...)",
      ],
      foreign: [],
      probeAntigravity: [],
      postProbeAntigravity: [],
      verdict: "present",
    },
    clean: false,
  });
  assert.ok(
    checkExternalSessions(ours).some((problem) =>
      /新增 1 条本轮归属的会话/.test(problem),
    ),
  );

  const leaked = makeExternal({
    postProbeResidue: {
      ours: [],
      foreign: [],
      antigravity: ["deadbeef"],
      antigravityOurs: ["deadbeef"],
    },
    clean: false,
  });
  assert.ok(
    checkExternalSessions(leaked).some((problem) =>
      /探活之后 Antigravity 外部存储仍新增 1 条会话/.test(problem),
    ),
  );
});

test("checkBusiness 区分本仓护栏违规与上游环境缺口", () => {
  const options = { providers: [...GOLDEN_TRIANGLE], skipAi: false };
  const base = makeBusiness();
  const scratch = makeReport().scratch;

  const upstream = base.runs.map((run) =>
    run.engine === "codex"
      ? {
          ...run,
          status: "failed",
          classification: "upstream_environment",
          code: "protocol",
          error:
            "The 'gpt-6-astra' model is not supported when using Codex with a ChatGPT account. (modelNotFound)",
        }
      : run,
  );
  const withGap = makeBusiness({
    runs: upstream,
    completedEngines: ["opencode"],
    upstreamGaps: ["codex/translation.card: model not supported"],
  });
  assert.deepEqual(checkBusiness(withGap, scratch, options), []);
  assert.ok(
    checkBusiness(withGap, scratch, { ...options, requireNative: true }).some(
      (problem) => /上游环境缺口，--require-native/.test(problem),
    ),
  );

  const violation = base.runs.map((run) =>
    run.engine === "codex" && run.slot === "translation.card"
      ? {
          ...run,
          status: "failed",
          classification: "guarantee_violation",
          code: "tool_call_denied",
          error:
            "the agent attempted a tool call during a stateless one-shot execution",
        }
      : run,
  );
  const withViolation = makeBusiness({
    runs: violation,
    completedEngines: ["opencode"],
  });
  assert.ok(
    checkBusiness(withViolation, scratch, options).some((problem) =>
      /违反本仓自身护栏（tool_call_denied）/.test(problem),
    ),
  );

  const noneCompleted = makeBusiness({ completedEngines: [] });
  assert.ok(
    checkBusiness(noneCompleted, scratch, options).includes(
      "没有任何准入引擎跑通业务矩阵",
    ),
  );
});

test("aggregateResult 全绿时退出码为 0", () => {
  const options = {
    providers: [...GOLDEN_TRIANGLE],
    skipMarket: false,
    skipAi: false,
  };
  const verdict = aggregateResult({
    report: makeReport(),
    cargoStatus: 0,
    options,
  });
  assert.equal(verdict.ok, true);
  assert.equal(verdict.exitCode, 0);
  assert.deepEqual(verdict.problems, []);
});

test("aggregateResult 在缺少摘要、ok=false 或 cargo 失败时非零", () => {
  const options = {
    providers: [...GOLDEN_TRIANGLE],
    skipMarket: false,
    skipAi: false,
  };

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

  const cargoFailed = aggregateResult({
    report: makeReport(),
    cargoStatus: 101,
    options,
  });
  assert.equal(cargoFailed.ok, false);
  assert.deepEqual(cargoFailed.problems, ["cargo test 退出码 101"]);
});

test("aggregateResult 把能力、门控与外部残留问题一并计入", () => {
  const options = {
    providers: [...GOLDEN_TRIANGLE],
    skipMarket: false,
    skipAi: false,
  };
  const report = makeReport({
    engines: [
      makeEngine("opencode", {
        capabilities: capabilities({ supportsEphemeralSession: false }),
      }),
      makeEngine("antigravity"),
      makeEngine("codex"),
    ],
    gating: makeGating({ executionScratch: { before: 0, after: 1 } }),
    externalSessions: makeExternal({ clean: false }),
  });
  const verdict = aggregateResult({ report, cargoStatus: 0, options });
  assert.equal(verdict.ok, false);
  assert.ok(
    verdict.problems.some((problem) =>
      /opencode 的 supportsEphemeralSession/.test(problem),
    ),
  );
  assert.ok(verdict.problems.some((problem) => /执行临时目录/.test(problem)));
  assert.ok(verdict.problems.some((problem) => /未标记为 clean/.test(problem)));
});

test("formatReport 渲染四阶段摘要、能力真值与残留明细", () => {
  const report = makeReport({
    engines: [
      makeEngine("opencode", { elapsedMs: 1300 }),
      makeEngine("codex", {
        elapsedMs: 3800,
        retried: true,
        retryReason: "first attempt was state=error models=0",
      }),
    ],
    providers: ["opencode", "codex"],
  });
  const lines = [];
  formatReport(
    report,
    { ok: true, problems: [] },
    { log: (line) => lines.push(line) },
  );
  const text = lines.join("\n");
  assert.match(text, /A · 官方 CDN 市场: passed entries=46/);
  assert.match(text, /B · opencode: passed health=ready/);
  assert.match(
    text,
    /能力真值: passed probedVersion=2\.4\.5 probeState=confirmed ephemeral=true delete=true/,
  );
  assert.match(
    text,
    /B · codex: passed .*retried\(first attempt was state=error models=0\)/,
  );
  assert.match(
    text,
    /C · 能力门控拒绝: passed engine=antigravity slot=translation\.card/,
  );
  assert.match(
    text,
    /执行门面: rejected code=unsupported_capability unconfirmed=false/,
  );
  assert.match(text, /D · translation\.card: passed engine=opencode chars=6/);
  assert.match(text, /临时目录清理: probe=0 execution=0/);
  assert.match(text, /外部会话存储: passed clean=true/);
  assert.match(text, /结论: PASS/);
});

test("main 调用 cargo 并解析摘要；全绿返回 0，失败返回 1", () => {
  const calls = [];
  const logs = [];
  const logger = {
    log: (line) => logs.push(line),
    error: (line) => logs.push(line),
  };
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
    "asset_service",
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
          engines: [
            makeEngine("codex", { status: "failed", error: "routing timeout" }),
          ],
          gating: {
            status: "skipped",
            reason: "antigravity 不在 --provider 选择内",
          },
          business: {
            status: "skipped",
            reason: "本次 --provider 选择内没有准入引擎",
          },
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
    logger: {
      log: (line) => logs.push(line),
      error: (line) => logs.push(line),
    },
    cwd: "/repo",
    spawn: () => ({
      status: 101,
      stdout: "",
      stderr: "error[E0308]: mismatched types",
    }),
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

test("checkImportReadOnly 源目录被外部并发写入时判 inconclusive 而非通过", () => {
  assert.deepEqual(
    checkImportReadOnly(
      makeImportReadOnly({
        status: "inconclusive",
        zeroChange: false,
        controlWindowClean: false,
        ambientChurnEntries: 179,
        changedEntries: ["kiro_accounts/kiro_x.json"],
      }),
    ),
    [],
  );
});

test("checkImportReadOnly 本机无外部账号目录时干净跳过", () => {
  assert.deepEqual(
    checkImportReadOnly({
      status: "skipped",
      reason: "no external account data directory on this host",
      root: null,
    }),
    [],
  );
  assert.deepEqual(checkImportReadOnly(null), [
    "阶段 E 未执行：报告中缺少外部账号导入核验结果",
  ]);
});

test("checkImportReadOnly 断言源目录零改动与真实指纹", () => {
  assert.deepEqual(checkImportReadOnly(makeImportReadOnly()), []);

  const changed = checkImportReadOnly(
    makeImportReadOnly({
      status: "failed",
      zeroChange: false,
      changedEntries: ["accounts.json", "accounts/alice.json"],
      entriesFingerprinted: 0,
    }),
  );
  assert.ok(changed.some((problem) => /未通过/.test(problem)));
  assert.ok(changed.some((problem) => /未断言外部账号源目录 100% 零改动/.test(problem)));
  assert.ok(changed.some((problem) => /源目录发生 2 处改动/.test(problem)));
  assert.ok(changed.some((problem) => /未对源目录做任何文件 mtime\/字节哈希指纹/.test(problem)));
});

test("checkAuthOverlay 断言单层软链投影、握手与零宿主残留", () => {
  assert.deepEqual(checkAuthOverlay(makeAuthOverlay()), []);

  const broken = checkAuthOverlay(
    makeAuthOverlay({
      status: "failed",
      projectedEntries: [],
      violations: ["auth.json was projected as a symlink"],
      handshake: { status: "failed", error: "codex app-server exited" },
      hostResidue: ["codex:2026/12/12/rollout.jsonl"],
    }),
  );
  assert.ok(broken.some((problem) => /未把任何共享条目投影进 Shadow Home/.test(problem)));
  assert.ok(broken.some((problem) => /单层软链投影违规 1 处/.test(problem)));
  assert.ok(broken.some((problem) => /握手失败/.test(problem)));
  assert.ok(broken.some((problem) => /宿主会话存储留下 1 条残留/.test(problem)));
});

test("checkManualOnly 断言自动路径零读、显式手动触发可达", () => {
  assert.deepEqual(checkManualOnly(makeManualOnly()), []);

  const leaked = checkManualOnly(
    makeManualOnly({
      status: "failed",
      automaticReads: 2,
      manualReads: 0,
      autoReport: {
        refreshed: ["antigravity"],
        skippedManualOnly: [],
        skippedCooldown: [],
        failed: [],
      },
    }),
  );
  assert.ok(leaked.some((problem) => /自动刷新路径触达 Antigravity 配额接缝 2 次/.test(problem)));
  assert.ok(leaked.some((problem) => /显式手动刷新触达配额接缝 0 次/.test(problem)));
  assert.ok(leaked.some((problem) => /未把 antigravity 列入 skippedManualOnly/.test(problem)));
  assert.ok(leaked.some((problem) => /自动刷新刷新了 antigravity/.test(problem)));
});

test("checkEngines 把无播种槽位的可选引擎 skipped 视为诚实跳过而非通过", () => {
  const problems = checkEngines(
    [
      {
        id: "codebuddy",
        status: "skipped",
        required: false,
        optional: true,
        reason: "no default instance is seeded for this engine in this build",
      },
    ],
    { providers: ["codebuddy"] },
  );
  assert.deepEqual(problems, []);
});
