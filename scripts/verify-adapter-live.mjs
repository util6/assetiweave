import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, readdirSync, statSync } from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

export const T3_CAPABLE_ADAPTERS = [
  "antigravity",
  "claude-code",
  "codebuddy",
  "codex",
  "opencode",
];

export const LOCAL_SESSION_ADAPTERS = [
  "antigravity",
  "claude-code",
  "codebuddy",
  "codex",
  "opencode",
  "zcode",
];

export const WEB_ADAPTERS = ["chatgpt-web", "doubao-web", "gemini-web", "qwen-web"];

const USAGE_TEXT = `用法:
  pnpm conversation-adapters:verify-live -- [选项]

选项:
  --adapter <id>     指定待验证的 adapter ID（可重复或逗号分隔）
  --all              验证 builtin-assets/adapters/drivers/ 下全部驱动适配器
  --thread-id <id>   覆盖 T3 线程 ID（默认读取环境变量 T3CODE_THREAD_ID）
  --dry-run          向 aiwc conversation adapter upgrade / conversation sync 透传 --dry-run，不改动运行时与数据库
  --require-t3       强制校验当前 T3 线程是否存在于同步/可读会话中
  --no-t3-check      跳过当前 T3 线程存在性校验
  -h, --help         显示帮助信息

非 dry-run 运行时额外核验 #348 的对称开关：disable -> list 断言未启用 -> enable 恢复，
因此会临时改写 SQLite plugin_enablements（结束时恢复为启用）。`;

/**
 * 解析命令行参数。
 * @param {string[]} argv
 */
export function parseArgs(argv = []) {
  const adapters = [];
  let all = false;
  let dryRun = false;
  let threadId = null;
  let explicitThreadId = false;
  let requireT3 = false;
  let noT3Check = false;
  let help = false;

  const pushAdapters = (raw) => {
    const items = raw
      .split(",")
      .map((item) => item.trim())
      .filter(Boolean);
    if (items.length === 0) {
      throw new Error(`--adapter 参数不能为空\n\n${USAGE_TEXT}`);
    }
    adapters.push(...items);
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
    if (arg === "--all") {
      all = true;
      continue;
    }
    if (arg === "--dry-run") {
      dryRun = true;
      continue;
    }
    if (arg === "--require-t3") {
      requireT3 = true;
      continue;
    }
    if (arg === "--no-t3-check") {
      noT3Check = true;
      continue;
    }
    if (arg === "--adapter") {
      const next = argv[i + 1];
      if (!next || next.startsWith("-")) {
        throw new Error(`--adapter 缺少参数值\n\n${USAGE_TEXT}`);
      }
      pushAdapters(next);
      i += 1;
      continue;
    }
    if (arg.startsWith("--adapter=")) {
      pushAdapters(arg.slice("--adapter=".length));
      continue;
    }
    if (arg === "--thread-id") {
      const next = argv[i + 1];
      if (!next || next.startsWith("-")) {
        throw new Error(`--thread-id 缺少参数值\n\n${USAGE_TEXT}`);
      }
      threadId = next.trim();
      if (!threadId) {
        throw new Error(`--thread-id 参数不能为空\n\n${USAGE_TEXT}`);
      }
      explicitThreadId = true;
      i += 1;
      continue;
    }
    if (arg.startsWith("--thread-id=")) {
      const val = arg.slice("--thread-id=".length).trim();
      if (!val) {
        throw new Error(`--thread-id 参数不能为空\n\n${USAGE_TEXT}`);
      }
      threadId = val;
      explicitThreadId = true;
      continue;
    }
    throw new Error(`未知参数: ${arg}\n\n${USAGE_TEXT}`);
  }

  if (requireT3 && noT3Check) {
    throw new Error("--require-t3 与 --no-t3-check 不能同时使用");
  }

  return {
    adapters: [...new Set(adapters)],
    all,
    dryRun,
    threadId,
    explicitThreadId,
    requireT3,
    noT3Check,
    help,
  };
}

/**
 * 从 `git status --porcelain -- builtin-assets/adapters/` 输出中识别受影响的适配器。
 * @param {string} porcelainOutput
 * @param {string[]} availableAdapters
 * @returns {string[]}
 */
export function detectChangedAdapters(porcelainOutput, availableAdapters) {
  const availableSet = new Set(availableAdapters);
  const selected = new Set();

  for (const rawLine of porcelainOutput.split(/\r?\n/)) {
    if (!rawLine.trim()) {
      continue;
    }
    let pathPart = rawLine;
    if (/^[ MADRCU?!]{2}\s/.test(pathPart)) {
      pathPart = pathPart.slice(3);
    } else if (/^[MADRCU?!]\s/.test(pathPart)) {
      pathPart = pathPart.slice(2);
    } else {
      pathPart = pathPart.trim();
    }
    if (pathPart.includes(" -> ")) {
      const segments = pathPart.split(" -> ");
      pathPart = segments[segments.length - 1];
    }
    pathPart = pathPart.trim();
    if (pathPart.startsWith('"') && pathPart.endsWith('"')) {
      pathPart = pathPart.slice(1, -1);
    }
    pathPart = pathPart.replaceAll("\\", "/");

    const match = pathPart.match(/(?:^|\/)builtin-assets\/adapters\/([^/]+)(?:\/(.*))?$/);
    if (!match) {
      continue;
    }
    const topDir = match[1];
    const subPath = match[2] ?? "";

    if (topDir === "cleaning") {
      for (const adapterId of [...LOCAL_SESSION_ADAPTERS, ...WEB_ADAPTERS]) {
        if (availableSet.has(adapterId)) {
          selected.add(adapterId);
        }
      }
      continue;
    }

    if (topDir === "wrappers") {
      const wrapperId = subPath.split("/")[0] ?? "";
      const targets =
        wrapperId === "t3code"
          ? T3_CAPABLE_ADAPTERS
          : wrapperId === "aionui"
            ? ["antigravity"]
            : wrapperId === "web"
              ? WEB_ADAPTERS
              : LOCAL_SESSION_ADAPTERS;
      for (const adapterId of targets) {
        if (availableSet.has(adapterId)) {
          selected.add(adapterId);
        }
      }
      continue;
    }

    if (topDir === "drivers") {
      const driverId = subPath.split("/")[0] ?? "";
      if (availableSet.has(driverId)) {
        selected.add(driverId);
      }
      continue;
    }

    if (availableSet.has(topDir)) {
      selected.add(topDir);
    }
  }

  return [...selected].sort();
}

/**
 * 探测当前运行中的宿主 Agent 类型。
 * @param {Record<string, string | undefined>} env
 * @returns {string | null}
 */
export function detectCurrentRuntimeAdapter(env = process.env) {
  if (env.ANTIGRAVITY_CONVERSATION_ID || env.ANTIGRAVITY_AGENT) {
    return "antigravity";
  }
  if (env.CLAUDECODE || env.CLAUDE_CODE_ENTRYPOINT) {
    return "claude-code";
  }
  if (env.CODEX_THREAD_ID || env.CODEX_CI) {
    return "codex";
  }
  if (env.OPENCODE || env.OPENCODE_SESSION_ID) {
    return "opencode";
  }
  if (Object.keys(env).some((key) => key.startsWith("CODEBUDDY_") && env[key])) {
    return "codebuddy";
  }
  return null;
}

/**
 * 计算与后端 `stable_id("conversation-session", &[sourceId, externalId])` 一致的会话主键。
 * @param {string} sourceId
 * @param {string} externalId
 * @returns {string}
 */
export function computeConversationSessionId(sourceId, externalId) {
  if (!sourceId || !externalId) {
    throw new Error("computeConversationSessionId requires non-empty sourceId and externalId");
  }
  const hash = createHash("sha256")
    .update(sourceId)
    .update("\0")
    .update(externalId)
    .update("\0")
    .digest("hex");
  return `conversation-session-${hash}`;
}

/**
 * 解析当前工作区可用的 aiwc 二进制路径（优先环境变量与更新的 target 编译产物）。
 */
export function resolveAiwcBinary({
  repoRoot,
  env = process.env,
  platform = process.platform,
}) {
  if (env.ASSETIWEAVE_CLI && existsSync(env.ASSETIWEAVE_CLI)) {
    return env.ASSETIWEAVE_CLI;
  }
  const exe = platform === "win32" ? ".exe" : "";
  const candidates = [
    path.join(repoRoot, "target", "debug", `aiwc${exe}`),
    path.join(repoRoot, "target", "release", `aiwc${exe}`),
  ]
    .map((candidate) => {
      if (!existsSync(candidate)) {
        return null;
      }
      const stat = statSync(candidate);
      return stat.isFile() ? { path: candidate, mtimeMs: stat.mtimeMs } : null;
    })
    .filter(Boolean)
    .sort((a, b) => b.mtimeMs - a.mtimeMs);

  if (candidates.length > 0) {
    return candidates[0].path;
  }
  return "aiwc";
}

function formatOutdatedHint(message) {
  if (typeof message === "string" && message.includes("outdated aiwc binary")) {
    return "\n提示: 请先执行 `pnpm cli:build` 或 `pnpm cli:install` 更新 aiwc 二进制。";
  }
  return "";
}

/**
 * 创建调用 `aiwc` 并解析标准 JSON 信封的执行器。
 */
export function createAiwcRunner({ aiwcBin, cwd, env = process.env }) {
  const childEnv = {
    ...env,
    ASSETIWEAVE_ENV: env.ASSETIWEAVE_ENV || "development",
  };

  return (args, { allowFailure = false } = {}) => {
    const cmdText = `${aiwcBin} ${args.join(" ")}`;
    const result = spawnSync(aiwcBin, args, {
      cwd,
      encoding: "utf8",
      env: childEnv,
      maxBuffer: 20 * 1024 * 1024,
    });

    if (result.error) {
      throw new Error(`执行失败 (${cmdText}): ${result.error.message}`);
    }

    const stdout = (result.stdout ?? "").trim();
    const stderr = (result.stderr ?? "").trim();
    let payload = null;
    if (stdout) {
      try {
        payload = JSON.parse(stdout);
      } catch (parseError) {
        throw new Error(
          `aiwc 未返回有效 JSON (${cmdText}, exit=${result.status}): ${parseError.message}\nstdout: ${stdout.slice(0, 500)}\nstderr: ${stderr.slice(0, 500)}`,
        );
      }
    }

    if (!payload || typeof payload !== "object") {
      throw new Error(
        `aiwc 返回空响应 (${cmdText}, exit=${result.status})\nstderr: ${stderr.slice(0, 500)}`,
      );
    }

    if (payload.ok !== true) {
      const code = payload.error?.code ?? "UNKNOWN_ERROR";
      const message = payload.error?.message ?? stderr ?? `exit status ${result.status}`;
      const outdatedHint = formatOutdatedHint(message);
      if (outdatedHint) {
        throw new Error(`执行失败 (${cmdText}) [${code}]: ${message}${outdatedHint}`);
      }
      if (allowFailure) {
        return payload;
      }
      throw new Error(`执行失败 (${cmdText}) [${code}]: ${message}`);
    }

    if (result.status !== 0 && !allowFailure) {
      throw new Error(`执行异常退出 (${cmdText}, exit=${result.status})`);
    }

    return payload;
  };
}

/** sha256 哈希的字面形态：64 位十六进制。 */
const CONTENT_HASH_PATTERN = /^[0-9a-f]{64}$/i;

/** 正式执行时允许的升级条目状态。 */
const UPGRADE_APPLIED_STATUSES = new Set(["installed", "upgraded", "unchanged"]);

/** dry-run 时允许的条目状态：`preview` 覆盖会写盘的判定，`unchanged` 保留原状。 */
const UPGRADE_DRY_RUN_STATUSES = new Set(["preview", "unchanged"]);

function findUpgradeEntry(items, adapterId) {
  return items.find((item) => item?.adapter_id === adapterId) ?? null;
}

/**
 * 校验本次目标适配器的升级条目，任何不符合契约的情况都直接抛错（不降级为 warning）。
 * @param {unknown} entry
 * @param {string} adapterId
 * @param {boolean} dryRun
 */
function assertUpgradeEntry(entry, adapterId, dryRun) {
  const allowed = dryRun ? UPGRADE_DRY_RUN_STATUSES : UPGRADE_APPLIED_STATUSES;
  const status = entry?.status;
  if (typeof status !== "string" || !allowed.has(status)) {
    throw new Error(
      `[${adapterId}] adapter upgrade 状态异常: 期望 ${[...allowed].join("/")}，实际为 ${JSON.stringify(status)}`,
    );
  }

  // dry-run 只预览、尚未激活，用候选内容哈希；正式执行则以激活哈希为准。
  const hashField = dryRun ? "content_hash" : "activated_hash";
  const hash = entry?.[hashField];
  if (typeof hash !== "string" || !CONTENT_HASH_PATTERN.test(hash)) {
    throw new Error(
      `[${adapterId}] adapter upgrade 未返回合法的 ${hashField}（需 64 位十六进制），实际为 ${JSON.stringify(hash)}`,
    );
  }

  const identical = entry?.file_diff?.identical;
  if (status === "unchanged" && identical === false) {
    throw new Error(
      `[${adapterId}] adapter upgrade 结果自相矛盾: status=unchanged 但 file_diff.identical=false`,
    );
  }

  return hash;
}

const TOGGLE_PAYLOAD_KEYS = ["adapterId", "enabled", "pluginId", "source"];

/**
 * 断言 `conversation adapter enable|disable` 的 JSON 负载稳定且无幽灵字段。
 * @param {unknown} data
 * @param {string} adapterId
 * @param {boolean} enabled
 */
function assertTogglePayload(data, adapterId, enabled) {
  if (!data || typeof data !== "object") {
    throw new Error(`[${adapterId}] adapter toggle 未返回 data 对象: ${JSON.stringify(data)}`);
  }
  const keys = Object.keys(data).sort();
  if (keys.join(",") !== TOGGLE_PAYLOAD_KEYS.join(",")) {
    throw new Error(
      `[${adapterId}] adapter toggle JSON 字段不稳定: 期望 [${TOGGLE_PAYLOAD_KEYS.join(", ")}]，实际 [${keys.join(", ")}]`,
    );
  }
  if (data.adapterId !== adapterId) {
    throw new Error(
      `[${adapterId}] adapter toggle 回传的 adapterId 不一致: ${JSON.stringify(data.adapterId)}`,
    );
  }
  if (data.enabled !== enabled) {
    throw new Error(
      `[${adapterId}] adapter toggle 期望 enabled=${enabled}，实际 ${JSON.stringify(data.enabled)}`,
    );
  }
  if (data.source !== "sqlite") {
    throw new Error(
      `[${adapterId}] adapter toggle 的 source 必须是单一真相源 sqlite，实际 ${JSON.stringify(data.source)}`,
    );
  }
  if (typeof data.pluginId !== "string" || data.pluginId.length === 0) {
    throw new Error(
      `[${adapterId}] adapter toggle 缺少非空 pluginId: ${JSON.stringify(data.pluginId)}`,
    );
  }
}

/**
 * #348：真机核验 `conversation adapter disable|enable` 的对称开关。
 *
 * 顺序为 disable -> list 断言未启用 -> enable 恢复；恢复放在 finally 中，
 * 任何断言失败都不会把用户的适配器留在停用态，也不会影响紧随其后的同步。
 *
 * @param {{ adapterId: string, runAiwc: Function, logger?: Console }} options
 */
export function verifyAdapterToggleContract({ adapterId, runAiwc, logger = console }) {
  const disableRes = runAiwc([
    "conversation",
    "adapter",
    "disable",
    adapterId,
    "--format",
    "json",
  ]);
  if (disableRes?.ok !== true) {
    throw new Error(
      `[${adapterId}] adapter disable 返回失败: ${JSON.stringify(disableRes?.error ?? disableRes)}`,
    );
  }
  assertTogglePayload(disableRes.data, adapterId, false);

  let disabledSeenInList = false;
  try {
    const listRes = runAiwc(["conversation", "adapter", "list", "--format", "json"]);
    if (listRes?.ok !== true || !Array.isArray(listRes.data)) {
      throw new Error(
        `[${adapterId}] adapter list 返回失败: ${JSON.stringify(listRes?.error ?? listRes)}`,
      );
    }
    const listed = listRes.data.find((item) => item?.id === adapterId);
    if (!listed) {
      throw new Error(
        `[${adapterId}] adapter list 未列出该适配器，实际包含: [${listRes.data
          .map((item) => item?.id ?? "<unknown>")
          .join(", ")}]`,
      );
    }
    if (listed.enabled !== false) {
      throw new Error(
        `[${adapterId}] disable 之后 adapter list 仍报告 enabled=${JSON.stringify(listed.enabled)}`,
      );
    }
    disabledSeenInList = true;
  } finally {
    // 恢复启用：即使上面的 list 断言失败也要写回，避免把用户适配器留在停用态。
    const enableRes = runAiwc([
      "conversation",
      "adapter",
      "enable",
      adapterId,
      "--format",
      "json",
    ]);
    if (enableRes?.ok !== true) {
      throw new Error(
        `[${adapterId}] adapter enable 恢复失败: ${JSON.stringify(enableRes?.error ?? enableRes)}`,
      );
    }
    assertTogglePayload(enableRes.data, adapterId, true);
  }

  const pluginId = disableRes.data.pluginId;
  logger.log(
    `[verify-adapter-live] ${adapterId}: toggle disable->list(false)->enable ok (${pluginId})`,
  );
  return { adapterId, disabledSeenInList, pluginId };
}

/**
 * 执行三步真机验收（开发态升级 -> 增量同步 -> 当前 T3 会话校验）。
 */
export function verifyAdaptersLive({
  adapters,
  dryRun = false,
  threadId = null,
  explicitThreadId = false,
  requireT3 = false,
  noT3Check = false,
  runtimeAdapter = null,
  runAiwc,
  logger = console,
}) {
  if (!Array.isArray(adapters) || adapters.length === 0) {
    throw new Error("未提供待验证的 adapter 列表");
  }
  if (requireT3 && noT3Check) {
    throw new Error("--require-t3 与 --no-t3-check 不能同时使用");
  }

  const summaries = [];

  for (const adapterId of adapters) {
    // 第 1 步：开发态升级（#325 起 register 已移除，upgrade 是唯一入口）
    const upgradeArgs = [
      "conversation",
      "adapter",
      "upgrade",
      "--developer",
      adapterId,
      ...(dryRun ? ["--dry-run"] : []),
      "--format",
      "json",
    ];
    const upgradeRes = runAiwc(upgradeArgs);
    if (upgradeRes?.ok !== true) {
      throw new Error(`[${adapterId}] adapter upgrade 返回失败`);
    }
    const upgradeData = upgradeRes.data;
    if (!upgradeData || typeof upgradeData !== "object") {
      throw new Error(`[${adapterId}] adapter upgrade 未返回 data 对象`);
    }
    const upgradeItems = upgradeData.upgraded;
    if (!Array.isArray(upgradeItems) || upgradeItems.length === 0) {
      throw new Error(
        `[${adapterId}] adapter upgrade 未返回 data.upgraded 条目: ${JSON.stringify(upgradeData).slice(0, 500)}`,
      );
    }
    const upgradeEntry = findUpgradeEntry(upgradeItems, adapterId);
    if (!upgradeEntry) {
      throw new Error(
        `[${adapterId}] adapter upgrade 未找到 adapter_id="${adapterId}" 的条目，实际包含: [${upgradeItems
          .map((item) => item?.adapter_id ?? "<unknown>")
          .join(", ")}]`,
      );
    }
    const activatedHash = assertUpgradeEntry(upgradeEntry, adapterId, dryRun);

    let inspectInfo = null;
    let adapterEnabled = false;
    if (!dryRun) {
      const inspectRes = runAiwc([
        "conversation",
        "adapter",
        "inspect",
        adapterId,
        "--format",
        "json",
      ]);
      if (inspectRes?.ok !== true) {
        throw new Error(`[${adapterId}] adapter inspect 返回失败`);
      }
      const trustState = inspectRes.data?.adapter?.trust_state;
      const runtimeReady = inspectRes.data?.package?.runtime_ready;
      const installedHash = inspectRes.data?.package?.installed_content_hash;
      adapterEnabled = inspectRes.data?.adapter?.enabled === true;
      if (trustState !== "trusted") {
        throw new Error(
          `[${adapterId}] 期望 trust_state="trusted"，实际为 ${JSON.stringify(trustState)}`,
        );
      }
      if (runtimeReady !== true) {
        throw new Error(
          `[${adapterId}] 期望 package.runtime_ready=true，实际为 ${JSON.stringify(runtimeReady)}`,
        );
      }
      if (installedHash && installedHash !== activatedHash) {
        throw new Error(
          `[${adapterId}] 运行时激活哈希不一致: upgrade=${activatedHash}, inspect=${installedHash}`,
        );
      }
      inspectInfo = {
        trustState,
        runtimeReady,
        enabled: adapterEnabled,
        installedHash: installedHash ?? null,
      };
    }

    const isWebAdapter = WEB_ADAPTERS.includes(adapterId);

    // 第 2 步：使用新脚本执行一次增量同步（web 适配器仅离线重投本地快照）
    const syncArgs = [
      "conversation",
      "sync",
      "--adapter",
      adapterId,
      "--incremental",
      ...(dryRun ? ["--dry-run"] : []),
      "--format",
      "json",
    ];
    const syncRes = isWebAdapter
      ? runAiwc(syncArgs, { allowFailure: true })
      : runAiwc(syncArgs);
    let syncErrors;
    let syncResults;
    if (isWebAdapter && syncRes?.ok !== true) {
      const errorMessage = String(syncRes?.error?.message ?? "");
      const noSourcesYet = errorMessage.includes("no matching conversation sources");
      if ((dryRun || adapterEnabled) && noSourcesYet) {
        syncErrors = [];
        syncResults = [];
      } else {
        throw new Error(
          `[${adapterId}] conversation sync 返回失败: ${JSON.stringify(syncRes?.error ?? syncRes)}`,
        );
      }
    } else {
      if (syncRes?.ok !== true) {
        throw new Error(`[${adapterId}] conversation sync 返回失败`);
      }
      syncErrors = syncRes.data?.errors;
      syncResults = syncRes.data?.results;
    }
    if (!Array.isArray(syncErrors) || syncErrors.length > 0) {
      throw new Error(
        `[${adapterId}] conversation sync 存在错误: ${JSON.stringify(syncErrors)}`,
      );
    }
    if (!Array.isArray(syncResults) || (!isWebAdapter && syncResults.length === 0)) {
      throw new Error(`[${adapterId}] conversation sync 未返回任何数据源结果`);
    }

    let webVerification = null;
    if (isWebAdapter) {
      const listRes = runAiwc(
        ["conversation", "list", "--no-sync", "--adapter", adapterId, "--format", "json"],
        { allowFailure: true },
      );
      if (listRes && listRes.ok !== true) {
        throw new Error(
          `[${adapterId}] 网页会话只读查询返回失败: ${JSON.stringify(listRes.error ?? listRes)}`,
        );
      }
      let companionAccountCount = 0;
      let verifiedAccountCount = 0;
      if (!dryRun) {
        const accountsRes = runAiwc(
          ["account", "list", "--domain", "web", "--format", "json"],
          { allowFailure: true },
        );
        if (accountsRes && accountsRes.ok !== true) {
          throw new Error(
            `[${adapterId}] 网页账号查询返回失败: ${JSON.stringify(accountsRes.error ?? accountsRes)}`,
          );
        }
        const accounts = Array.isArray(accountsRes?.data) ? accountsRes.data : [];
        const companionAccounts = accounts.filter(
          (item) => item?.auth_type === "companion_bridge",
        );
        companionAccountCount = companionAccounts.length;
        for (const account of companionAccounts) {
          if (account?.id && account?.status === "active") {
            const verifyRes = runAiwc(
              ["account", "verify", account.id, "--format", "json"],
              { allowFailure: true },
            );
            if (verifyRes && verifyRes.ok !== true) {
              throw new Error(
                `[${adapterId}] companion_bridge 账号 ${account.id} 校验失败: ${JSON.stringify(verifyRes.error ?? verifyRes)}`,
              );
            }
            verifiedAccountCount += 1;
          }
        }
      }
      webVerification = {
        mode: "companion_offline_reprojection",
        cachedSources: syncResults.length,
        companionAccountCount,
        verifiedAccountCount,
      };
    }

    const sourceIds = [];
    const sourceSet = new Set();
    const succeededExternalIds = [];
    const externalSet = new Set();
    let totalDiscovered = 0;
    let totalChanged = 0;
    let totalSkipped = 0;

    for (const item of syncResults) {
      if (item?.status !== "completed") {
        throw new Error(
          `[${adapterId}] 数据源 ${item?.source_id ?? "<unknown>"} 同步未完成: status=${JSON.stringify(item?.status)}`,
        );
      }
      if ((item?.failed_session_count ?? 0) !== 0) {
        throw new Error(
          `[${adapterId}] 数据源 ${item?.source_id ?? "<unknown>"} 存在失败会话: failed_session_count=${item.failed_session_count}`,
        );
      }
      if (item.source_id && !sourceSet.has(item.source_id)) {
        sourceSet.add(item.source_id);
        sourceIds.push(item.source_id);
      }
      if (Array.isArray(item.succeeded_external_ids)) {
        for (const extId of item.succeeded_external_ids) {
          if (typeof extId === "string" && !externalSet.has(extId)) {
            externalSet.add(extId);
            succeededExternalIds.push(extId);
          }
        }
      }
      totalDiscovered += Number(item.session_count ?? 0);
      totalChanged += Number(item.changed_session_count ?? 0);
      totalSkipped += Number(item.skipped_session_count ?? 0);
    }

    // 第 3 步：核验当前 T3 会话信息
    let t3Check;
    if (noT3Check || !T3_CAPABLE_ADAPTERS.includes(adapterId)) {
      t3Check = {
        status: "skipped",
        reason: noT3Check ? "--no-t3-check" : "adapter_not_t3_capable",
      };
    } else if (!threadId) {
      if (requireT3) {
        throw new Error(
          `[${adapterId}] 当前环境未设置 T3CODE_THREAD_ID，无法校验当前 T3 会话；请使用 --thread-id <id> 指定`,
        );
      }
      logger.warn?.(
        `[${adapterId}] 警告: T3CODE_THREAD_ID 未设置且未传入 --thread-id，已跳过当前 T3 会话校验。`,
      );
      t3Check = {
        status: "skipped_no_thread_id",
        reason: "T3CODE_THREAD_ID 未设置且未提供 --thread-id",
      };
    } else {
      const expectedExternalId = `t3code:${threadId}`;
      const mustMatchCurrentThread = Boolean(
        requireT3 || explicitThreadId || !runtimeAdapter || runtimeAdapter === adapterId,
      );

      if (!mustMatchCurrentThread) {
        t3Check = {
          status: "skipped_other_runtime_adapter",
          expectedExternalId,
          runtimeAdapter,
          reason: `当前 T3 线程 ${expectedExternalId} 属于运行时 ${runtimeAdapter}，跳过跨宿主强匹配（可传 --require-t3 强制校验）`,
        };
      } else {
        const syncedInThisRun = externalSet.has(expectedExternalId);
        let matchedOutline = null;
        let lastOutlineError = null;

        for (const sourceId of sourceIds) {
          const candidateSessionId = computeConversationSessionId(
            sourceId,
            expectedExternalId,
          );
          const outlineRes = runAiwc(
            ["conversation", "outline", candidateSessionId, "--layer", "outline", "--format", "json"],
            { allowFailure: true },
          );
          if (
            outlineRes?.ok === true &&
            outlineRes.data?.level === "session" &&
            Number(outlineRes.data?.total_turns) >= 1
          ) {
            matchedOutline = {
              sourceId,
              sessionId: outlineRes.data.session_id ?? candidateSessionId,
              fullSessionId: candidateSessionId,
              totalTurns: Number(outlineRes.data.total_turns),
            };
            break;
          }
          lastOutlineError =
            outlineRes?.error?.message ??
            (outlineRes?.ok === true
              ? `outline total_turns=${outlineRes.data?.total_turns}`
              : "outline query failed");
        }

        if (dryRun) {
          if (!matchedOutline && !syncedInThisRun) {
            throw new Error(
              `[${adapterId}] dry-run 未命中当前 T3 会话 (${expectedExternalId})：既未出现在本次增量同步结果，也未在现有库中查到可读 outline (sources=[${sourceIds.join(", ")}], lastError=${lastOutlineError})`,
            );
          }
          t3Check = {
            status: matchedOutline ? "verified" : "dry_run_discovered",
            expectedExternalId,
            syncedInThisRun,
            matchedOutline,
          };
        } else {
          if (!matchedOutline) {
            const detail = syncedInThisRun
              ? `增量同步已报告包含 ${expectedExternalId}，但 outline 仍无法读取有效轮次`
              : `增量同步结果与本地 SQLite 均未命中当前 T3 会话 ${expectedExternalId}`;
            throw new Error(
              `[${adapterId}] ${detail} (sources=[${sourceIds.join(", ")}], lastError=${lastOutlineError})`,
            );
          }
          t3Check = {
            status: "verified",
            expectedExternalId,
            syncedInThisRun,
            matchedOutline,
          };
        }
      }
    }

    const summary = {
      adapterId,
      dryRun,
      upgrade: {
        status: upgradeEntry.status ?? null,
        version: upgradeEntry.version ?? null,
        previousVersion: upgradeEntry.previous_version ?? null,
        contentHash: upgradeEntry.content_hash ?? null,
        activatedHash,
        snapshotPath: upgradeEntry.snapshot_path ?? null,
        upgraded: upgradeEntry.upgraded ?? null,
      },
      inspect: inspectInfo,
      sync: {
        sourceIds,
        sessionCount: totalDiscovered,
        changedSessionCount: totalChanged,
        skippedSessionCount: totalSkipped,
        succeededExternalIdsCount: succeededExternalIds.length,
      },
      webVerification,
      t3Check,
    };
    summaries.push(summary);

    const hashPrefix = (activatedHash ?? "unknown").slice(0, 12);
    const t3Desc =
      t3Check.status === "verified"
        ? `verified (session=${t3Check.matchedOutline.sessionId}, turns=${t3Check.matchedOutline.totalTurns}, syncedInThisRun=${t3Check.syncedInThisRun})`
        : t3Check.status === "dry_run_discovered"
          ? `dry_run_discovered (${t3Check.expectedExternalId})`
          : `${t3Check.status}${t3Check.reason ? ` (${t3Check.reason})` : ""}`;

    logger.log(
      `[verify-adapter-live] ${adapterId}${dryRun ? " (dry-run)" : ""}: ` +
        `upgrade ${summary.upgrade.status} v${summary.upgrade.version ?? "?"}@${hashPrefix}, ` +
        `sync sources=[${sourceIds.join(",")}] discovered=${totalDiscovered} changed=${totalChanged} skipped=${totalSkipped}, ` +
        `t3=${t3Desc}`,
    );
  }

  return summaries;
}

function discoverAvailableAdapters(repoRoot) {
  const driversRoot = path.join(repoRoot, "builtin-assets", "adapters", "drivers");
  return readdirSync(driversRoot, { withFileTypes: true })
    .filter((entry) => entry.isDirectory() && !entry.name.startsWith("."))
    .map((entry) => entry.name)
    .sort();
}

export function main(argv = process.argv.slice(2), env = process.env) {
  const parsed = parseArgs(argv);
  if (parsed.help) {
    console.log(USAGE_TEXT);
    return 0;
  }

  const scriptDir = path.dirname(fileURLToPath(import.meta.url));
  const repoRoot = path.resolve(scriptDir, "..");
  const availableAdapters = discoverAvailableAdapters(repoRoot);

  let targetAdapters;
  if (parsed.all) {
    targetAdapters = availableAdapters;
  } else if (parsed.adapters.length > 0) {
    const unknown = parsed.adapters.filter((id) => !availableAdapters.includes(id));
    if (unknown.length > 0) {
      throw new Error(
        `未知 adapter ID: ${unknown.join(", ")}。可选值: ${availableAdapters.join(", ")}`,
      );
    }
    targetAdapters = parsed.adapters;
  } else {
    const gitStatus = spawnSync(
      "git",
      ["status", "--porcelain", "--", "builtin-assets/adapters/"],
      { cwd: repoRoot, encoding: "utf8" },
    );
    if (gitStatus.error || gitStatus.status !== 0) {
      throw new Error(
        `无法执行 git status 自动识别变更适配器: ${gitStatus.error?.message ?? gitStatus.stderr}`,
      );
    }
    targetAdapters = detectChangedAdapters(gitStatus.stdout ?? "", availableAdapters);
    if (targetAdapters.length === 0) {
      console.error(
        `未检测到 builtin-assets/adapters/ 未提交变更；请显式指定 --adapter <id> 或 --all。\n可选适配器: ${availableAdapters.join(", ")}`,
      );
      return 1;
    }
  }

  const aiwcBin = resolveAiwcBinary({ repoRoot, env });
  const runAiwc = createAiwcRunner({ aiwcBin, cwd: repoRoot, env });
  const threadId = parsed.threadId ?? (env.T3CODE_THREAD_ID?.trim() || null);
  const runtimeAdapter = detectCurrentRuntimeAdapter(env);

  verifyAdaptersLive({
    adapters: targetAdapters,
    dryRun: parsed.dryRun,
    threadId,
    explicitThreadId: parsed.explicitThreadId,
    requireT3: parsed.requireT3,
    noT3Check: parsed.noT3Check,
    runtimeAdapter,
    runAiwc,
  });

  // #348：真机核验 SQLite plugin_enablements 对称开关（dry-run 不写库，故跳过）。
  if (!parsed.dryRun) {
    for (const adapterId of targetAdapters) {
      verifyAdapterToggleContract({ adapterId, runAiwc });
    }
  }

  return 0;
}

const isEntrypoint =
  Boolean(process.argv[1]) &&
  import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href;

if (isEntrypoint) {
  try {
    process.exitCode = main();
  } catch (error) {
    console.error(`[verify-adapter-live] 失败: ${error instanceof Error ? error.message : String(error)}`);
    process.exitCode = 1;
  }
}
