import { spawnSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

/**
 * Golden triangle: the three engines every run verifies unless `--provider` narrows it.
 * @type {string[]}
 */
export const GOLDEN_TRIANGLE = ["opencode", "antigravity", "codex"];

/** Engines accepted on the command line (claude / codebuddy are optional / host dependent). */
export const KNOWN_PROVIDERS = [...GOLDEN_TRIANGLE, "claude", "codebuddy"];

/** Lower bound for the live official CDN catalog, mirrored from the Rust gate. */
export const MIN_MARKET_ENTRIES = 20;

/**
 * Engines that must be admitted to the stateless-ephemeral workload class and therefore
 * carry the real business end-to-end matrix.
 * @type {string[]}
 */
export const ADMITTED_BUSINESS_ENGINES = ["opencode", "codex"];

/**
 * Antigravity releases the Rust gate pins as **not** advertising
 * `sessionCapabilities.delete`. Mirrored here so the node layer re-checks the same
 * expectation instead of trusting a single `status` field.
 * @type {string[]}
 */
export const ANTIGRAVITY_NO_SESSION_DELETE_VERSIONS = ["1.5.25"];

/** Engines whose native traceless mode must make them admissible. */
const EPHEMERAL_REQUIRED = ["opencode", "codex", "claude"];

const REPORT_BEGIN = "ASSETIWEAVE_VERIFY_REPORT_BEGIN";
const REPORT_END = "ASSETIWEAVE_VERIFY_REPORT_END";

/** Cargo test target that owns the real-host verification. */
export const TEST_PACKAGE = "asset_service";
export const TEST_TARGET = "providers_live_verify";

const USAGE_TEXT = `用法:
  pnpm providers:verify-live -- [选项]

选项:
  --provider <id>        指定待核验的引擎（可重复或逗号分隔：opencode / antigravity / codex / claude / codebuddy）
                         缺省核验黄金三角 opencode + antigravity + codex
                         codebuddy 无播种默认槽位且厂商 OAuth 握手未核验，显式选择时按 skipped 报告
  --skip-market          跳过阶段 A（官方 CDN 市场拉取）
  --skip-ai              跳过阶段 D（卡片翻译与提示词优化端到端）
  --cargo-target-dir <p> 指定 Rust 编译缓存目录（默认取环境变量 CARGO_TARGET_DIR）
  -h, --help             显示帮助信息

七个阶段：
  A · 官方 CDN ACP 市场：真实拉取 ${"https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json"}
      并断言可用条目 >= ${MIN_MARKET_ENTRIES}、图标落在受信 CDN 域名内。
  B · 黄金三角真机探活 + 能力真值：ProviderService::probe_active 断言 Ready 与动态模型非空，
      并断言 probedVersion 非空、probeState=confirmed；codex / opencode 必须
      supportsEphemeralSession=true（opencode 需精确识别 sessionCapabilities.delete）；
      antigravity 必须对已钉死的版本集合 ${ANTIGRAVITY_NO_SESSION_DELETE_VERSIONS.join("/")} 诚实回报 false，
      版本不在集合内时直接判失败，要求人工重新验收。
  C · 能力门控拒绝：把 antigravity 用于单轮卡片翻译，断言执行门面在拉起子进程之前以
      unsupported_capability 拒绝（缺失能力含 ephemeral_session），业务边界以
      ai_binding_needs_repair 拒绝，且外部会话存储零新增。
  D · 业务端到端与零残留：经 translation.card / prompt.optimization 业务绑定在准入引擎上
      真机跑通最小请求，并断言受管缓存临时目录与宿主外部会话存储均无本轮归属的残留。
      违反本仓自身护栏（tool_call_denied / unsupported_capability / output_limit …）永远硬失败；
      上游环境缺口（账号不支持该模型、网关不可达）默认记为警告，可用环境变量
      ASSETIWEAVE_VERIFY_REQUIRE_NATIVE=1 升为硬失败。
  E · 外部账号库只读导入预览：本机若存在外部账号数据目录，则真实只读扫描 + 加密/明文信封
      预览，并对比执行前后源目录文件 mtime 与字节哈希断言 100% 零改动；本机无该目录时
      干净跳过（不判失败）。
  F · 受管 AuthOverlay：在临时受管锚点目录下物化单层软链 Shadow Home，断言私有凭证不被投影、
      共享目录零回写，并做真机零残留握手联通。
  G · Antigravity ManualOnly：用计数适配替身断言自动刷新路径触达配额接缝的次数严格为 0，
      显式手动触发是唯一可达路径。

真机入口全程使用临时 ASSETIWEAVE_HOME（tempfile），不触碰 ~/.assetiweave 的
control_plane.sqlite 与业务会话库，结束即清理；外部会话存储与外部账号源目录只读。`;

/**
 * 解析命令行参数。
 * @param {string[]} argv
 */
export function parseArgs(argv = []) {
  const providers = [];
  let skipMarket = false;
  let skipAi = false;
  let cargoTargetDir = null;
  let help = false;

  const pushProviders = (raw) => {
    const items = raw
      .split(",")
      .map((item) => item.trim())
      .filter(Boolean);
    if (items.length === 0) {
      throw new Error(`--provider 参数不能为空\n\n${USAGE_TEXT}`);
    }
    for (const item of items) {
      if (!KNOWN_PROVIDERS.includes(item)) {
        throw new Error(
          `未知 provider: ${item}。可选值: ${KNOWN_PROVIDERS.join(", ")}\n\n${USAGE_TEXT}`,
        );
      }
    }
    providers.push(...items);
  };

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--") {
      continue;
    }
    if (arg === "-h" || arg === "--help") {
      help = true;
      continue;
    }
    if (arg === "--skip-market") {
      skipMarket = true;
      continue;
    }
    if (arg === "--skip-ai") {
      skipAi = true;
      continue;
    }
    if (arg === "--provider") {
      const next = argv[i + 1];
      if (!next || next.startsWith("-")) {
        throw new Error(`--provider 缺少参数值\n\n${USAGE_TEXT}`);
      }
      pushProviders(next);
      i += 1;
      continue;
    }
    if (arg.startsWith("--provider=")) {
      pushProviders(arg.slice("--provider=".length));
      continue;
    }
    if (arg === "--cargo-target-dir") {
      const next = argv[i + 1];
      if (!next || next.startsWith("-")) {
        throw new Error(`--cargo-target-dir 缺少参数值\n\n${USAGE_TEXT}`);
      }
      cargoTargetDir = next.trim();
      i += 1;
      continue;
    }
    if (arg.startsWith("--cargo-target-dir=")) {
      cargoTargetDir = arg.slice("--cargo-target-dir=".length).trim();
      continue;
    }
    throw new Error(`未知参数: ${arg}\n\n${USAGE_TEXT}`);
  }

  const selected = [...new Set(providers)];
  return {
    providers: selected.length > 0 ? selected : [...GOLDEN_TRIANGLE],
    skipMarket,
    skipAi,
    cargoTargetDir: cargoTargetDir || null,
    help,
  };
}

/**
 * 构造真机核验的 cargo 调用参数（受控 Rust 入口，零 aiwc 子命令改动）。
 * @param {{ providers: string[], skipMarket: boolean, skipAi: boolean }} options
 * @param {{ cargoTargetDir?: string | null }} [extra]
 * @returns {string[]}
 */
export function buildCargoArgs(options, extra = {}) {
  const targetDir = extra.cargoTargetDir ?? options.cargoTargetDir ?? null;
  const args = ["test", "-p", TEST_PACKAGE, "--test", TEST_TARGET];
  if (targetDir) {
    args.push("--target-dir", targetDir);
  }
  args.push("--", "--ignored", "--nocapture");
  return args;
}

/**
 * 构造真机核验子进程的环境变量。
 * @param {{ providers: string[], skipMarket: boolean, skipAi: boolean }} options
 * @param {Record<string, string | undefined>} [env]
 */
export function buildVerifyEnv(options, env = process.env) {
  return {
    ...env,
    ASSETIWEAVE_PROVIDERS_LIVE_VERIFY: "1",
    ASSETIWEAVE_VERIFY_PROVIDERS: options.providers.join(","),
    ASSETIWEAVE_VERIFY_SKIP_MARKET: options.skipMarket ? "1" : "0",
    ASSETIWEAVE_VERIFY_SKIP_AI: options.skipAi ? "1" : "0",
  };
}

/**
 * 从 cargo test 输出中抽取结构化摘要。
 * @param {string} stdout
 * @returns {object | null}
 */
export function parseReport(stdout) {
  if (typeof stdout !== "string" || stdout.length === 0) {
    return null;
  }
  const lines = stdout.split(/\r?\n/);
  const begin = lines.lastIndexOf(REPORT_BEGIN);
  if (begin < 0) {
    return null;
  }
  const end = lines.indexOf(REPORT_END, begin + 1);
  if (end < 0) {
    return null;
  }
  const body = lines
    .slice(begin + 1, end)
    .join("\n")
    .trim();
  if (!body) {
    return null;
  }
  try {
    const parsed = JSON.parse(body);
    return parsed && typeof parsed === "object" ? parsed : null;
  } catch {
    return null;
  }
}

/**
 * 校验阶段 A 的断言，返回失败原因列表。
 * @param {object | null} market
 * @param {{ skipMarket: boolean }} options
 * @returns {string[]}
 */
export function checkMarket(market, options = {}) {
  if (options.skipMarket) {
    return [];
  }
  if (!market || market.status === "skipped") {
    return ["阶段 A 未执行：报告中缺少市场核验结果"];
  }
  const problems = [];
  if (market.status !== "passed") {
    problems.push(`阶段 A 未通过（status=${JSON.stringify(market.status)}）`);
  }
  const entries = Number(market.entries ?? 0);
  if (!Number.isFinite(entries) || entries < MIN_MARKET_ENTRIES) {
    problems.push(`官方 CDN 可用条目 ${entries} < ${MIN_MARKET_ENTRIES}`);
  }
  if (
    Array.isArray(market.iconViolations) &&
    market.iconViolations.length > 0
  ) {
    problems.push(`图标元数据越界: ${market.iconViolations.join(", ")}`);
  }
  return problems;
}

/**
 * 校验阶段 B：每个被请求的引擎都必须 passed。
 * @param {Array<object>} engines
 * @param {{ providers: string[] }} options
 * @returns {string[]}
 */
export function checkEngines(engines, options) {
  const problems = [];
  const list = Array.isArray(engines) ? engines : [];
  for (const provider of options.providers) {
    const entry = list.find((item) => item?.id === provider);
    if (!entry) {
      problems.push(`阶段 B 缺少引擎 ${provider} 的核验结果`);
      continue;
    }
    // An optional engine with no seeded default slot is reported as `skipped` with a reason;
    // that is an honest statement about this build, not a pass.
    if (entry.status === "skipped" && entry.optional === true) {
      continue;
    }
    if (entry.status !== "passed") {
      problems.push(
        `引擎 ${provider} 未通过（status=${JSON.stringify(entry.status)}${
          entry.error ? `, error=${entry.error}` : ""
        }）`,
      );
    }
  }
  return problems;
}

/**
 * 校验阶段 B 的能力真值断言（与 Rust 侧独立复核，不只看 status）。
 * @param {Array<object>} engines
 * @param {{ providers: string[] }} options
 * @returns {string[]}
 */
export function checkCapabilities(engines, options) {
  const problems = [];
  const list = Array.isArray(engines) ? engines : [];
  for (const provider of options.providers) {
    const entry = list.find((item) => item?.id === provider);
    if (!entry) {
      continue; // checkEngines already reports the missing entry
    }
    if (entry.status === "skipped" && entry.optional === true) {
      continue; // no seeded slot / unverified vendor handshake: nothing to assert
    }
    const capabilities = entry.capabilities;
    if (!capabilities || typeof capabilities !== "object") {
      problems.push(`引擎 ${provider} 缺少能力快照`);
      continue;
    }
    if (capabilities.status !== "passed") {
      problems.push(
        `引擎 ${provider} 能力真值未通过（status=${JSON.stringify(capabilities.status)}）`,
      );
    }
    const probedVersion =
      typeof capabilities.probedVersion === "string"
        ? capabilities.probedVersion.trim()
        : "";
    if (!probedVersion) {
      problems.push(`引擎 ${provider} 的 probedVersion 为空`);
    }
    if (capabilities.probeState !== "confirmed") {
      problems.push(
        `引擎 ${provider} 的 probeState=${JSON.stringify(capabilities.probeState)}，期望 confirmed`,
      );
    }

    if (EPHEMERAL_REQUIRED.includes(provider)) {
      if (capabilities.supportsEphemeralSession !== true) {
        problems.push(
          `引擎 ${provider} 的 supportsEphemeralSession=${JSON.stringify(
            capabilities.supportsEphemeralSession,
          )}，期望 true`,
        );
      }
    }
    if (
      provider === "opencode" &&
      capabilities.supportsNativeSessionDelete !== true
    ) {
      problems.push("引擎 opencode 未识别到 sessionCapabilities.delete");
    }
    if (provider === "antigravity") {
      if (!ANTIGRAVITY_NO_SESSION_DELETE_VERSIONS.includes(probedVersion)) {
        problems.push(
          `引擎 antigravity 的 probedVersion=${JSON.stringify(
            probedVersion,
          )} 不在已钉死的「未宣告 delete」版本集合 ${ANTIGRAVITY_NO_SESSION_DELETE_VERSIONS.join(
            "/",
          )} 内，需要人工重新验收该门禁`,
        );
      } else if (capabilities.supportsEphemeralSession !== false) {
        problems.push(
          `引擎 antigravity（${probedVersion}）的 supportsEphemeralSession=${JSON.stringify(
            capabilities.supportsEphemeralSession,
          )}，期望 false`,
        );
      } else if (capabilities.supportsNativeSessionDelete !== false) {
        problems.push(
          `引擎 antigravity（${probedVersion}）的 supportsNativeSessionDelete=${JSON.stringify(
            capabilities.supportsNativeSessionDelete,
          )}，期望 false`,
        );
      }
    }
  }
  return problems;
}

/**
 * 校验阶段 C：Antigravity 的无状态任务必须被门控在拉起子进程之前拒绝。
 * @param {object | null} gating
 * @param {{ providers: string[] }} options
 * @returns {string[]}
 */
export function checkGating(gating, options) {
  if (!options.providers.includes("antigravity")) {
    return [];
  }
  if (!gating || typeof gating !== "object") {
    return ["阶段 C 未执行：报告中缺少门控核验结果"];
  }
  if (gating.status === "skipped") {
    return [
      `阶段 C 被跳过（${gating.reason ?? "-"}），但 antigravity 在本次选择内`,
    ];
  }
  const problems = [];
  if (gating.status !== "passed") {
    problems.push(`阶段 C 未通过（status=${JSON.stringify(gating.status)}）`);
  }

  const port = gating.port ?? {};
  if (port.code !== "unsupported_capability") {
    problems.push(
      `执行门面未以 unsupported_capability 拒绝（code=${JSON.stringify(port.code)}）`,
    );
  }
  if (port.unconfirmed !== false) {
    problems.push(
      `执行门面回报 unconfirmed=${JSON.stringify(port.unconfirmed)}；已主动探活的实例必须是「实测不支持」`,
    );
  }
  const missing = Array.isArray(port.missing) ? port.missing : [];
  if (!missing.includes("ephemeral_session")) {
    problems.push(
      `执行门面缺失能力列表未包含 ephemeral_session: ${JSON.stringify(missing)}`,
    );
  }

  const business = gating.business ?? {};
  if (business.code !== "ai_binding_needs_repair") {
    problems.push(
      `业务边界未以 ai_binding_needs_repair 拒绝（code=${JSON.stringify(business.code)}）`,
    );
  }
  if (business.repairReason !== "capability_missing") {
    problems.push(
      `业务边界 repairReason=${JSON.stringify(business.repairReason)}，期望 capability_missing`,
    );
  }
  const missingCapabilities = Array.isArray(business.missingCapabilities)
    ? business.missingCapabilities
    : [];
  if (!missingCapabilities.includes("ephemeral_session")) {
    problems.push(
      `绑定视图缺失能力未包含 ephemeral_session: ${JSON.stringify(missingCapabilities)}`,
    );
  }
  if (business.candidateSelectable !== false) {
    problems.push(
      "antigravity 在无状态任务候选中仍可选（candidateSelectable !== false）",
    );
  }

  const scratch = gating.executionScratch ?? {};
  if (Number(scratch.before ?? -1) !== Number(scratch.after ?? -2)) {
    problems.push(
      `被拒绝的执行创建了执行临时目录（before=${scratch.before} after=${scratch.after}）`,
    );
  }

  const conversations = gating.antigravityConversations ?? {};
  const created = Array.isArray(conversations.new) ? conversations.new : [];
  if (created.length > 0) {
    problems.push(
      `被拒绝的执行在 Antigravity 外部存储留下了 ${created.length} 条新会话`,
    );
  }
  return problems;
}

/**
 * 校验阶段 D：翻译与优化都返回有效文本，且临时目录无残留。
 *
 * 与 Rust 侧同一条判定：违反本仓自身护栏（`tool_call_denied` / `unsupported_capability` /
 * `output_limit` …）永远硬失败；上游环境缺口（账号不支持该模型、网关不可达）只有在
 * `--require-native` 或「没有任何准入引擎跑通矩阵」时才是硬失败。
 *
 * @param {object | null} business
 * @param {object | null} scratch
 * @param {{ skipAi: boolean, providers: string[], requireNative?: boolean }} options
 * @returns {string[]}
 */
export function checkBusiness(business, scratch, options = {}) {
  const problems = [];
  if (scratch && Number(scratch.probeEntries ?? 0) > 0) {
    problems.push(`探活临时目录残留 ${scratch.probeEntries} 个`);
  }
  if (scratch && Number(scratch.executionEntries ?? 0) > 0) {
    problems.push(`执行临时目录残留 ${scratch.executionEntries} 个`);
  }
  if (options.skipAi) {
    return problems;
  }
  const providers = Array.isArray(options.providers) ? options.providers : [];
  const expectedEngines = ADMITTED_BUSINESS_ENGINES.filter((engine) =>
    providers.includes(engine),
  );
  if (expectedEngines.length === 0) {
    return problems;
  }
  if (!business || business.status === "skipped") {
    problems.push("阶段 D 未执行：报告中缺少业务端到端结果");
    return problems;
  }

  const runs = Array.isArray(business.runs) ? business.runs : [];
  if (runs.length === 0) {
    problems.push("阶段 D 缺少业务请求记录");
  }
  for (const engine of expectedEngines) {
    for (const slot of ["translation.card", "prompt.optimization"]) {
      const run = runs.find(
        (item) => item?.engine === engine && item?.slot === slot,
      );
      if (!run) {
        problems.push(`阶段 D 缺少 ${engine} 上的 ${slot} 请求`);
        continue;
      }
      if (run.status === "passed") {
        if (!Number.isFinite(Number(run.chars)) || Number(run.chars) <= 0) {
          problems.push(`${engine} 上的 ${slot} 返回空文本`);
        }
        continue;
      }
      const classification = run.classification ?? "upstream_environment";
      if (classification === "guarantee_violation") {
        problems.push(
          `${engine} 上的 ${slot} 违反本仓自身护栏（${run.code ?? "?"}）：${run.error ?? ""}`,
        );
      } else if (options.requireNative) {
        problems.push(
          `${engine} 上的 ${slot} 未通过（上游环境缺口，--require-native）：${run.error ?? ""}`,
        );
      }
    }
  }

  const completed = Array.isArray(business.completedEngines)
    ? business.completedEngines
    : [];
  if (completed.length === 0) {
    problems.push("没有任何准入引擎跑通业务矩阵");
  }

  const bindings = Array.isArray(business.bindings) ? business.bindings : [];
  for (const binding of bindings) {
    if (binding?.repairReason != null) {
      problems.push(
        `槽位 ${binding.slot} 在 ${binding.engine} 上绑定需修复（${binding.repairReason}）`,
      );
    }
  }
  return problems;
}

/**
 * 校验外部会话存储零残留。
 *
 * OpenCode（`session` + `session_v2`）与 Codex rollout 中任何本轮归属的新增都是硬失败；
 * Antigravity 探活本身留下的会话（该版本未宣告 `session/delete`）按 spec 由会话同步忽略
 * 清单兜底，因此只在「探活之后」出现的新会话才算门控泄漏。
 *
 * @param {object | null} external
 * @returns {string[]}
 */
export function checkExternalSessions(external) {
  if (!external || typeof external !== "object") {
    return ["报告中缺少外部会话存储核验结果"];
  }
  if (external.status === "skipped") {
    return [`外部会话存储核验被跳过（${external.reason ?? "-"}）`];
  }
  const problems = [];
  const residue = external.residue ?? {};
  const ours = Array.isArray(residue.ours) ? residue.ours : [];
  if (ours.length > 0) {
    problems.push(
      `外部会话存储新增 ${ours.length} 条本轮归属的会话: ${ours.join(", ")}`,
    );
  }
  const postProbe = external.postProbeResidue ?? {};
  const leaked = Array.isArray(postProbe.antigravity)
    ? postProbe.antigravity
    : [];
  if (leaked.length > 0) {
    problems.push(
      `探活之后 Antigravity 外部存储仍新增 ${leaked.length} 条会话: ${leaked.join(", ")}`,
    );
  }
  if (external.clean !== true) {
    problems.push("外部会话存储核验未标记为 clean");
  }
  return problems;
}

/**
 * 校验阶段 E：外部账号库只读导入预览与源目录 100% 零改动。
 *
 * 本机不存在外部账号数据目录时必须**干净跳过**（`status === "skipped"`），绝不判失败。
 *
 * @param {object | null} importReadOnly
 * @returns {string[]}
 */
export function checkImportReadOnly(importReadOnly) {
  if (!importReadOnly || typeof importReadOnly !== "object") {
    return ["阶段 E 未执行：报告中缺少外部账号导入核验结果"];
  }
  if (importReadOnly.status === "skipped") {
    return [];
  }
  // `inconclusive` is not a pass and not a failure: the source directory is under concurrent
  // external write, so the whole-directory zero-change assertion cannot be made honestly.
  if (importReadOnly.status === "inconclusive") {
    return [];
  }
  const problems = [];
  if (importReadOnly.status !== "passed") {
    problems.push(
      `阶段 E 未通过（status=${JSON.stringify(importReadOnly.status)}${
        importReadOnly.error ? `, error=${importReadOnly.error}` : ""
      }）`,
    );
  }
  if (importReadOnly.zeroChange !== true) {
    problems.push("阶段 E 未断言外部账号源目录 100% 零改动");
  }
  const changed = Array.isArray(importReadOnly.changedEntries)
    ? importReadOnly.changedEntries
    : [];
  if (changed.length > 0) {
    problems.push(
      `阶段 E 源目录发生 ${changed.length} 处改动: ${changed.join(", ")}`,
    );
  }
  if (!(Number(importReadOnly.entriesFingerprinted) > 0)) {
    problems.push("阶段 E 未对源目录做任何文件 mtime/字节哈希指纹");
  }
  return problems;
}

/**
 * 校验阶段 F：受管 AuthOverlay 单层软链物化与零残留握手。
 * @param {object | null} authOverlay
 * @returns {string[]}
 */
export function checkAuthOverlay(authOverlay) {
  if (!authOverlay || typeof authOverlay !== "object") {
    return ["阶段 F 未执行：报告中缺少受管 AuthOverlay 核验结果"];
  }
  const problems = [];
  if (authOverlay.status !== "passed") {
    problems.push(
      `阶段 F 未通过（status=${JSON.stringify(authOverlay.status)}${
        authOverlay.error ? `, error=${authOverlay.error}` : ""
      }）`,
    );
  }
  const projected = Array.isArray(authOverlay.projectedEntries)
    ? authOverlay.projectedEntries
    : [];
  if (projected.length === 0) {
    problems.push("阶段 F 未把任何共享条目投影进 Shadow Home");
  }
  const violations = Array.isArray(authOverlay.violations)
    ? authOverlay.violations
    : [];
  if (violations.length > 0) {
    problems.push(
      `阶段 F 单层软链投影违规 ${violations.length} 处: ${violations.join(", ")}`,
    );
  }
  const handshake = authOverlay.handshake ?? {};
  if (handshake.status === "failed") {
    problems.push(`阶段 F 握手失败（${handshake.error ?? "-"}）`);
  }
  const residue = Array.isArray(authOverlay.hostResidue)
    ? authOverlay.hostResidue
    : [];
  if (residue.length > 0) {
    problems.push(
      `阶段 F 在宿主会话存储留下 ${residue.length} 条残留: ${residue.join(", ")}`,
    );
  }
  return problems;
}

/**
 * 校验阶段 G：Antigravity ManualOnly 配额策略零自动触发。
 * @param {object | null} manualOnly
 * @returns {string[]}
 */
export function checkManualOnly(manualOnly) {
  if (!manualOnly || typeof manualOnly !== "object") {
    return ["阶段 G 未执行：报告中缺少 ManualOnly 核验结果"];
  }
  const problems = [];
  if (manualOnly.status !== "passed") {
    problems.push(
      `阶段 G 未通过（status=${JSON.stringify(manualOnly.status)}）`,
    );
  }
  if (manualOnly.policy !== "manual_only") {
    problems.push(
      `阶段 G 策略不是 manual_only（policy=${JSON.stringify(manualOnly.policy)}）`,
    );
  }
  if (Number(manualOnly.automaticReads) !== 0) {
    problems.push(
      `阶段 G 自动刷新路径触达 Antigravity 配额接缝 ${manualOnly.automaticReads} 次（期望 0）`,
    );
  }
  if (!(Number(manualOnly.manualReads) > 0)) {
    problems.push(
      `阶段 G 显式手动刷新触达配额接缝 ${manualOnly.manualReads} 次（期望 > 0）`,
    );
  }
  const report = manualOnly.autoReport ?? {};
  const skipped = Array.isArray(report.skippedManualOnly)
    ? report.skippedManualOnly
    : [];
  if (!skipped.includes("antigravity")) {
    problems.push("阶段 G 自动刷新未把 antigravity 列入 skippedManualOnly");
  }
  const refreshed = Array.isArray(report.refreshed) ? report.refreshed : [];
  if (refreshed.includes("antigravity")) {
    problems.push("阶段 G 自动刷新刷新了 antigravity");
  }
  const reported = Array.isArray(manualOnly.problems) ? manualOnly.problems : [];
  for (const problem of reported) {
    problems.push(`阶段 G: ${problem}`);
  }
  return problems;
}

/**
 * 汇总全部阶段的判定与退出码。
 *
 * 只有「结构化报告 ok === true」且四个阶段复核都通过时才算绿；cargo 进程本身失败
 * （编译错误、测试 panic、缺少报告）一律非零。
 *
 * @param {{ report: object | null, cargoStatus: number | null, options: object }} input
 * @returns {{ ok: boolean, exitCode: number, problems: string[] }}
 */
export function aggregateResult({ report, cargoStatus, options }) {
  const problems = [];
  if (!report) {
    problems.push(
      `未在 cargo 输出中找到结构化摘要（exit=${cargoStatus ?? "unknown"}）；请确认真机入口已编译并通过`,
    );
    return { ok: false, exitCode: 1, problems };
  }
  if (report.ok !== true) {
    const failures = Array.isArray(report.failures) ? report.failures : [];
    problems.push(
      ...(failures.length > 0 ? failures : ["结构化摘要报告 ok=false"]),
    );
  }
  problems.push(...checkMarket(report.market, options));
  problems.push(...checkEngines(report.engines, options));
  problems.push(...checkCapabilities(report.engines, options));
  problems.push(...checkGating(report.gating, options));
  problems.push(...checkBusiness(report.business, report.scratch, options));
  problems.push(...checkExternalSessions(report.externalSessions));
  problems.push(...checkImportReadOnly(report.importReadOnly));
  problems.push(...checkAuthOverlay(report.authOverlay));
  problems.push(...checkManualOnly(report.manualOnly));

  const unique = [...new Set(problems)];
  const cargoOk = cargoStatus === 0;
  if (!cargoOk && unique.length === 0) {
    unique.push(`cargo test 退出码 ${cargoStatus ?? "unknown"}`);
  }
  return {
    ok: unique.length === 0 && cargoOk,
    exitCode: unique.length === 0 && cargoOk ? 0 : 1,
    problems: unique,
  };
}

/**
 * 渲染人类可读报告。
 * @param {object} report
 * @param {{ ok: boolean, problems: string[] }} verdict
 * @param {{ log: Function }} [logger]
 */
export function formatReport(report, verdict, logger = console) {
  const log = logger.log ?? console.log;
  const lines = [];
  lines.push("[providers-verify-live] 真机验收摘要");
  lines.push(`  隔离 home: ${report.home ?? "<unknown>"}`);
  lines.push(`  控制面库: ${report.databasePath ?? "<unknown>"}`);

  const market = report.market ?? {};
  if (market.status === "skipped") {
    lines.push(`  A · 官方 CDN 市场: skipped (${market.reason ?? "-"})`);
  } else {
    lines.push(
      `  A · 官方 CDN 市场: ${market.status} entries=${market.entries ?? "?"} ` +
        `icons=${market.iconEntries ?? "?"} state=${market.state ?? "?"} ${market.elapsedMs ?? "?"}ms`,
    );
  }

  const engines = Array.isArray(report.engines) ? report.engines : [];
  for (const engine of engines) {
    const version = engine.version ?? "—";
    const retry = engine.retried
      ? ` retried(${engine.retryReason ?? "transient"})`
      : "";
    const note = engine.versionNote ? ` note=${engine.versionNote}` : "";
    lines.push(
      `  B · ${engine.id}: ${engine.status} health=${engine.health ?? "?"} ` +
        `version=${version} models=${engine.models ?? 0} ${engine.elapsedMs ?? "?"}ms${retry}${note}`,
    );
    const capabilities = engine.capabilities ?? {};
    if (
      capabilities &&
      typeof capabilities === "object" &&
      "probeState" in capabilities
    ) {
      lines.push(
        `      能力真值: ${capabilities.status ?? "?"} probedVersion=${capabilities.probedVersion ?? "—"} ` +
          `probeState=${capabilities.probeState ?? "?"} ephemeral=${capabilities.supportsEphemeralSession} ` +
          `delete=${capabilities.supportsNativeSessionDelete} resume=${capabilities.supportsNativeResume} ` +
          `mcp=${capabilities.supportsMcpTools} text=${capabilities.supportsTextGeneration}`,
      );
    }
  }

  const gating = report.gating ?? {};
  if (gating.status === "skipped") {
    lines.push(`  C · 能力门控拒绝: skipped (${gating.reason ?? "-"})`);
  } else {
    const port = gating.port ?? {};
    const business = gating.business ?? {};
    const conversations = gating.antigravityConversations ?? {};
    lines.push(
      `  C · 能力门控拒绝: ${gating.status} engine=${gating.engine ?? "?"} slot=${gating.slot ?? "?"}`,
    );
    lines.push(
      `      执行门面: ${port.status ?? "?"} code=${port.code ?? "?"} unconfirmed=${port.unconfirmed} ` +
        `missing=${JSON.stringify(port.missing ?? [])} ${port.elapsedMs ?? "?"}ms`,
    );
    lines.push(
      `      业务边界: ${business.status ?? "?"} code=${business.code ?? "?"} ` +
        `repairReason=${business.repairReason ?? "—"} missing=${JSON.stringify(
          business.missingCapabilities ?? [],
        )} selectable=${business.candidateSelectable}`,
    );
    lines.push(
      `      外部会话: before=${conversations.before ?? "?"} after=${conversations.after ?? "?"} ` +
        `new=${(conversations.new ?? []).length}`,
    );
  }

  const business = report.business ?? {};
  if (business.status === "skipped") {
    lines.push(`  D · 业务端到端: skipped (${business.reason ?? "-"})`);
  } else {
    const runs = Array.isArray(business.runs) ? business.runs : [];
    for (const run of runs) {
      const detail =
        run.status === "passed"
          ? `chars=${run.chars ?? 0}`
          : `${run.classification ?? "?"}/${run.code ?? "?"} ${run.error ?? ""}`;
      lines.push(
        `  D · ${run.slot}: ${run.status} engine=${run.engine ?? "?"} ${detail} ` +
          `${run.elapsedMs ?? "?"}ms${run.retried ? " (retried)" : ""}`,
      );
    }
    const completed = Array.isArray(business.completedEngines)
      ? business.completedEngines
      : [];
    lines.push(`      跑通矩阵的引擎: ${completed.join(", ") || "<none>"}`);
  }

  const scratch = report.scratch ?? {};
  lines.push(
    `  临时目录清理: probe=${scratch.probeEntries ?? 0} execution=${scratch.executionEntries ?? 0}`,
  );

  const importReadOnly = report.importReadOnly ?? {};
  if (importReadOnly.status === "skipped") {
    lines.push(
      `  E · 外部账号只读导入: skipped (${importReadOnly.reason ?? "-"})`,
    );
  } else {
    lines.push(
      `  E · 外部账号只读导入: ${importReadOnly.status ?? "?"} root=${importReadOnly.root ?? "—"} ` +
        `origin=${importReadOnly.rootOrigin ?? "—"} 指纹=${importReadOnly.entriesFingerprinted ?? 0} ` +
        `本轮改动=${(importReadOnly.changedEntries ?? []).length} ` +
        `环境churn=${importReadOnly.ambientChurnEntries ?? 0} ` +
        `对照窗口干净=${importReadOnly.controlWindowClean} zeroChange=${importReadOnly.zeroChange}`,
    );
    lines.push(
      `      候选: new=${importReadOnly.newCount ?? 0} refreshable=${importReadOnly.refreshableCount ?? 0} ` +
        `upToDate=${importReadOnly.alreadyUpToDateCount ?? 0} conflict=${importReadOnly.conflictCount ?? 0} ` +
        `unreadable=${importReadOnly.unreadableCount ?? 0} 源目录索引条目=${importReadOnly.indexFilesPresent ?? 0}`,
    );
    if (importReadOnly.status === "inconclusive") {
      lines.push(
        "      ! 源目录正被外部进程并发写入，整目录 100% 零改动断言在本机无法诚实成立；" +
          "本轮仅做只读扫描，未对源目录打开任何写句柄",
      );
    }
    if (importReadOnly.caveat) {
      lines.push(`      ! ${importReadOnly.caveat}`);
    }
  }

  const authOverlay = report.authOverlay ?? {};
  const overlayHandshake = authOverlay.handshake ?? {};
  lines.push(
    `  F · 受管 AuthOverlay: ${authOverlay.status ?? "?"} ` +
      `投影=${(authOverlay.projectedEntries ?? []).length} 违规=${(authOverlay.violations ?? []).length} ` +
      `宿主残留=${(authOverlay.hostResidue ?? []).length}`,
  );
  lines.push(
    `      握手: ${overlayHandshake.status ?? "?"} state=${overlayHandshake.state ?? "—"} ` +
      `probedVersion=${overlayHandshake.probedVersion ?? "—"} probeState=${overlayHandshake.probeState ?? "—"}` +
      (overlayHandshake.reason ? ` reason=${overlayHandshake.reason}` : "") +
      (overlayHandshake.error ? ` error=${overlayHandshake.error}` : ""),
  );

  const manualOnly = report.manualOnly ?? {};
  const autoReport = manualOnly.autoReport ?? {};
  lines.push(
    `  G · Antigravity ManualOnly: ${manualOnly.status ?? "?"} policy=${manualOnly.policy ?? "—"} ` +
      `自动读=${manualOnly.automaticReads ?? "?"} 手动读=${manualOnly.manualReads ?? "?"}`,
  );
  lines.push(
    `      自动刷新: refreshed=${(autoReport.refreshed ?? []).length} ` +
      `skippedManualOnly=${JSON.stringify(autoReport.skippedManualOnly ?? [])} ` +
      `skippedCooldown=${(autoReport.skippedCooldown ?? []).length}`,
  );
  if (manualOnly.caveat) {
    lines.push(`      ! ${manualOnly.caveat}`);
  }

  const external = report.externalSessions ?? {};
  if (external.status === "skipped") {
    lines.push(`  外部会话存储: skipped (${external.reason ?? "-"})`);
  } else {
    const baseline = external.baseline ?? {};
    const after = external.afterBusiness ?? {};
    const residue = external.residue ?? {};
    const probeResidue = external.probeResidue ?? {};
    lines.push(
      `  外部会话存储: ${external.status} clean=${external.clean} ` +
        `opencode(session ${baseline.opencodeSession ?? "?"}→${after.opencodeSession ?? "?"}, ` +
        `session_v2 ${baseline.opencodeSessionV2 ?? "?"}→${after.opencodeSessionV2 ?? "?"}) ` +
        `codex(${baseline.codexRollouts ?? "?"}→${after.codexRollouts ?? "?"}) ` +
        `antigravity(${baseline.antigravityConversations ?? "?"}→${after.antigravityConversations ?? "?"})`,
    );
    lines.push(
      `      本轮归属残留: ${(residue.ours ?? []).length} 条; ` +
        `探活期 Antigravity 会话: ${(probeResidue.antigravityOurs ?? []).length} 条（协议未宣告 delete，spec 允许）; ` +
        `无关并发活动: ${(residue.foreign ?? []).length} 条`,
    );
  }

  const warnings = Array.isArray(report.warnings) ? report.warnings : [];
  for (const warning of warnings) {
    lines.push(`  ! 警告: ${warning}`);
  }
  lines.push(verdict.ok ? "结论: PASS" : "结论: FAIL");
  for (const problem of verdict.problems) {
    lines.push(`  - ${problem}`);
  }
  for (const line of lines) {
    log(line);
  }
  return lines.join("\n");
}

function repoRootFromScript() {
  const scriptDir = path.dirname(fileURLToPath(import.meta.url));
  return path.resolve(scriptDir, "..");
}

/**
 * 主入口：调用受控 Rust 真机核验，解析摘要，打印报告并返回退出码。
 * @param {string[]} argv
 * @param {{ env?: Record<string, string|undefined>, spawn?: Function, logger?: Console }} [deps]
 */
export function main(argv = process.argv.slice(2), deps = {}) {
  const env = deps.env ?? process.env;
  const logger = deps.logger ?? console;
  const spawn = deps.spawn ?? spawnSync;
  const parsed = parseArgs(argv);
  if (parsed.help) {
    logger.log(USAGE_TEXT);
    return 0;
  }

  const cargoTargetDir = parsed.cargoTargetDir ?? env.CARGO_TARGET_DIR ?? null;
  const args = buildCargoArgs(parsed, { cargoTargetDir });
  const childEnv = buildVerifyEnv(parsed, env);
  const cwd = deps.cwd ?? repoRootFromScript();
  const options = {
    ...parsed,
    requireNative:
      String(env.ASSETIWEAVE_VERIFY_REQUIRE_NATIVE ?? "").trim() === "1",
  };

  logger.log(
    `[providers-verify-live] 目标引擎: ${parsed.providers.join(", ")}` +
      `${parsed.skipMarket ? " (跳过市场)" : ""}${parsed.skipAi ? " (跳过业务)" : ""}`,
  );

  const result = spawn("cargo", args, {
    cwd,
    env: childEnv,
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
  });

  if (result.error) {
    throw new Error(`无法启动 cargo test: ${result.error.message}`);
  }

  const stdout = result.stdout ?? "";
  const stderr = result.stderr ?? "";
  const report = parseReport(stdout);
  const verdict = aggregateResult({
    report,
    cargoStatus: result.status ?? null,
    options,
  });

  if (report) {
    formatReport(report, verdict, logger);
  } else {
    const tail = (stderr || stdout).trim().split(/\r?\n/).slice(-40).join("\n");
    logger.error(
      `[providers-verify-live] 未获得结构化摘要（exit=${result.status ?? "unknown"}）。原始输出尾部:\n${tail}`,
    );
  }

  if (!verdict.ok) {
    logger.error(
      `[providers-verify-live] 失败: ${verdict.problems.join(" | ")}`,
    );
  }
  return verdict.exitCode;
}

const isEntrypoint =
  Boolean(process.argv[1]) &&
  import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href;

if (isEntrypoint) {
  try {
    process.exitCode = main();
  } catch (error) {
    console.error(
      `[providers-verify-live] 失败: ${error instanceof Error ? error.message : String(error)}`,
    );
    process.exitCode = 1;
  }
}
