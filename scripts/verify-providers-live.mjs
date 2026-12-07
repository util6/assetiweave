import { spawnSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

/**
 * Golden triangle: the three engines every run verifies unless `--provider` narrows it.
 * @type {string[]}
 */
export const GOLDEN_TRIANGLE = ["opencode", "antigravity", "codex"];

/** Engines accepted on the command line (claude is optional / host dependent). */
export const KNOWN_PROVIDERS = [...GOLDEN_TRIANGLE, "claude"];

/** Lower bound for the live official CDN catalog, mirrored from the Rust gate. */
export const MIN_MARKET_ENTRIES = 20;

const REPORT_BEGIN = "ASSETIWEAVE_VERIFY_REPORT_BEGIN";
const REPORT_END = "ASSETIWEAVE_VERIFY_REPORT_END";

/** Cargo test target that owns the real-host verification. */
export const TEST_PACKAGE = "asset_core";
export const TEST_TARGET = "providers_live_verify";

const USAGE_TEXT = `用法:
  pnpm providers:verify-live -- [选项]

选项:
  --provider <id>        指定待核验的引擎（可重复或逗号分隔：opencode / antigravity / codex / claude）
                         缺省核验黄金三角 opencode + antigravity + codex
  --skip-market          跳过阶段 A（官方 CDN 市场拉取）
  --skip-ai              跳过阶段 C（卡片翻译与提示词优化端到端）
  --cargo-target-dir <p> 指定 Rust 编译缓存目录（默认取环境变量 CARGO_TARGET_DIR）
  -h, --help             显示帮助信息

三个阶段：
  A · 官方 CDN ACP 市场：真实拉取 ${"https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json"}
      并断言可用条目 >= ${MIN_MARKET_ENTRIES}、图标落在受信 CDN 域名内。
  B · 黄金三角真机探活：ProviderService::probe_active 断言 Ready、版本与动态模型非空
      （agy / opencode 不回报版本属已知情况；单引擎允许重试一次并在报告中标注）。
  C · 单环境业务端到端：经 AppService::translate_conversation_card 与 optimize_prompt
      真机跑通最小请求，并断言受管缓存下的临时执行目录无残留。

真机入口全程使用临时 ASSETIWEAVE_HOME（tempfile），不触碰 ~/.assetiweave 的
control_plane.sqlite 与业务会话库，结束即清理。`;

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
  const body = lines.slice(begin + 1, end).join("\n").trim();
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
  if (Array.isArray(market.iconViolations) && market.iconViolations.length > 0) {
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
 * 校验阶段 C：翻译与优化都返回有效文本，且临时目录无残留。
 * @param {object | null} business
 * @param {object | null} scratch
 * @param {{ skipAi: boolean }} options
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
  if (!business || business.status === "skipped") {
    problems.push("阶段 C 未执行：报告中缺少业务端到端结果");
    return problems;
  }
  for (const key of ["translation", "optimization"]) {
    const item = business[key];
    if (!item) {
      problems.push(`阶段 C 缺少 ${key} 结果`);
      continue;
    }
    if (item.status !== "passed") {
      problems.push(
        `${key} 未通过（status=${JSON.stringify(item.status)}${
          item.error ? `, error=${item.error}` : ""
        }）`,
      );
      continue;
    }
    if (!Number.isFinite(Number(item.chars)) || Number(item.chars) <= 0) {
      problems.push(`${key} 返回空文本`);
    }
  }
  return problems;
}

/**
 * 汇总全部阶段的判定与退出码。
 *
 * 只有「结构化报告 ok === true」且三个阶段复核都通过时才算绿；cargo 进程本身失败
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
    problems.push(...(failures.length > 0 ? failures : ["结构化摘要报告 ok=false"]));
  }
  problems.push(...checkMarket(report.market, options));
  problems.push(...checkEngines(report.engines, options));
  problems.push(...checkBusiness(report.business, report.scratch, options));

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
    const retry = engine.retried ? ` retried(${engine.retryReason ?? "transient"})` : "";
    const note = engine.versionNote ? ` note=${engine.versionNote}` : "";
    lines.push(
      `  B · ${engine.id}: ${engine.status} health=${engine.health ?? "?"} ` +
        `version=${version} models=${engine.models ?? 0} ${engine.elapsedMs ?? "?"}ms${retry}${note}`,
    );
  }

  const business = report.business ?? {};
  if (business.status === "skipped") {
    lines.push(`  C · 业务端到端: skipped (${business.reason ?? "-"})`);
  } else {
    for (const key of ["translation", "optimization"]) {
      const item = business[key] ?? {};
      lines.push(
        `  C · ${key}: ${item.status} engine=${item.engine ?? "?"} chars=${item.chars ?? 0} ` +
          `${item.elapsedMs ?? "?"}ms${item.retried ? " (retried)" : ""}`,
      );
    }
  }

  const scratch = report.scratch ?? {};
  lines.push(
    `  临时目录清理: probe=${scratch.probeEntries ?? 0} execution=${scratch.executionEntries ?? 0}`,
  );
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
    options: parsed,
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
    logger.error(`[providers-verify-live] 失败: ${verdict.problems.join(" | ")}`);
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
