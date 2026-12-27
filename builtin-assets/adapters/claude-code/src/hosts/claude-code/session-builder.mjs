import { appendPolicyFingerprint } from "../../../payload-policy.mjs";
/**
 * @file Claude Code 父会话与子代理会话组装器
 */
import path from "node:path";
import { isInternalExecutionPath } from "../../lib/paths.mjs";
import { collapseWhitespace, compactObject, readStableJsonlFile } from "../../lib/protocol.mjs";
import { displayTurns, resolveSessionTitle } from "../../lib/text.mjs";
import { inferProjectPathFromTurns } from "../../domain/project-path.mjs";
import {
  parseMetadataObject,
  SUBAGENT_INLINE_LOCATOR_MARKER,
  subagentExternalId,
  summarizeChildSession,
  updateSubagentAnchor,
} from "../../domain/subagents.mjs";
import { parseJsonl } from "../../raw/jsonl-turns.mjs";

/** 子代理会话自身已由 `execution_origin = "subagent"` 标明，委派 Prompt 永不标记为系统触发轮。 */
function clearSystemPromptKind(turns) {
  for (const turn of turns ?? []) {
    delete turn.prompt_kind;
    delete turn.prompt_tag;
  }
  return turns;
}
import {
  agentIdFromFilePath,
  discoverSubagentFiles,
  readSubagentMeta,
  subagentMetaIndex,
} from "../../raw/subagent-files.mjs";

/**
 * 把一个子代理文件产出为独立的 `Subagent Session`。
 * @param {string} agentFile
 * @param {string} parentExternalId
 * @returns {object|null}
 */
export function buildSubagentSession(agentFile, parentExternalId) {
  const agentId = agentIdFromFilePath(agentFile);
  const meta = readSubagentMeta(agentFile);
  const { lines, versionToken } = readStableJsonlFile(agentFile);
  const parsed = parseJsonl(lines, { parentExternalId, ignoreSidechain: true });
  const turns = clearSystemPromptKind(displayTurns(parsed.turns));
  if (!turns.length) return null;
  const projectPath = parsed.projectPath ?? inferProjectPathFromTurns(turns);
  const title = collapseWhitespace(meta?.description)
    || resolveSessionTitle(parsed, turns, agentFile);
  return {
    external_id: subagentExternalId(parentExternalId, agentId),
    title,
    project_path: projectPath,
    started_at: turns[0]?.started_at ?? null,
    updated_at: turns.at(-1)?.ended_at ?? turns.at(-1)?.started_at ?? null,
    source_locator: agentFile,
    source_fingerprint: appendPolicyFingerprint(versionToken),
    user_visible: false,
    execution_origin: "subagent",
    execution_purpose: JSON.stringify(compactObject({
      parent_external_id: parentExternalId,
      agent_role: meta?.agentType ?? null,
      spawn_anchor: meta?.toolUseId ?? null,
    })),
    turns,
  };
}

/**
 * 把内联 `isSidechain` 事件流产出为独立的 `Subagent Session`。
 * @param {string} agentId
 * @param {string[]} rawRows
 * @param {string} parentExternalId
 * @param {string} parentFilePath
 * @returns {object|null}
 */
export function buildInlineSubagentSession(agentId, rawRows, parentExternalId, parentFilePath) {
  const parsed = parseJsonl(rawRows.join("\n"), { parentExternalId, ignoreSidechain: true });
  const turns = clearSystemPromptKind(displayTurns(parsed.turns));
  if (!turns.length) return null;
  return {
    external_id: subagentExternalId(parentExternalId, agentId),
    title: resolveSessionTitle(parsed, turns, parentFilePath),
    project_path: parsed.projectPath ?? inferProjectPathFromTurns(turns),
    started_at: turns[0]?.started_at ?? null,
    updated_at: turns.at(-1)?.ended_at ?? turns.at(-1)?.started_at ?? null,
    source_locator: `${parentFilePath}${SUBAGENT_INLINE_LOCATOR_MARKER}${agentId}`,
    source_fingerprint: null,
    user_visible: false,
    execution_origin: "subagent",
    execution_purpose: JSON.stringify(compactObject({
      parent_external_id: parentExternalId,
      agent_role: "Sidechain Subagent",
      spawn_anchor: null,
    })),
    turns,
  };
}

/**
 * 用子会话内容回填父轮次锚点：补角色、标题、步骤数与汇报摘要，
 * 并把父轮次序号写回子会话的 `execution_purpose`。
 * @param {object[]} turns - 父会话轮次
 * @param {object[]} children - 子会话列表
 */
export function linkChildrenToAnchors(turns, children) {
  if (!children.length) return;
  const byExternalId = new Map(children.map((child) => [child.external_id, child]));
  for (const turn of turns) {
    for (const part of turn.parts ?? []) {
      if (part.kind !== "subagent") continue;
      const metadata = parseMetadataObject(part);
      const child = byExternalId.get(metadata.child_external_id);
      if (!child) continue;
      const { stepCount, reportSummary } = summarizeChildSession(child.turns);
      // 子代理自己的最终汇报才是权威来源；父文件里那条 tool_result 往往只是
      // "Async agent launched successfully" 之类的启动回执，不能拿去当结论摘要。
      updateSubagentAnchor(part, {
        agent_role: metadata.agent_role ?? null,
        title: metadata.title ?? child.title ?? null,
        status: metadata.status ?? "completed",
        model: child.turns.map((entry) => entry.model).find(Boolean) ?? null,
        step_count: stepCount,
        report_summary: reportSummary ?? metadata.report_summary ?? null,
      });
      if (metadata.spawn_anchor) {
        const purpose = JSON.parse(child.execution_purpose ?? "{}");
        purpose.parent_turn_index = turn.turn_index;
        child.execution_purpose = JSON.stringify(purpose);
      }
    }
  }
}

/**
 * 解析一个父会话文件：产出父会话本身 + 它名下全部子代理会话。
 *
 * `options` 是 T3 Code 宿主复用本函数的钩子：允许把父会话与子代理的外部标识
 * 重写进 `t3code:<threadId>` 命名空间并覆盖执行来源，其余解析与子代理挂载逻辑不变。
 * @param {string} filePath
 * @param {object} [options]
 * @param {string|null} [options.parentExternalId] - 子代理/锚点命名空间
 * @param {string|null} [options.mainExternalId] - 父会话自身的 external_id
 * @param {string|null} [options.originOverride] - 父会话执行来源覆盖
 * @returns {object[]}
 */
export function buildParentSessionWithChildren(filePath, options = {}) {
  const nativeExternalId = path.basename(filePath, ".jsonl") || "claude-session";
  const parentExternalId = options.parentExternalId ?? nativeExternalId;
  const mainExternalId = options.mainExternalId ?? parentExternalId;
  const agentFiles = discoverSubagentFiles(filePath);
  const { lines, versionToken } = readStableJsonlFile(filePath);
  const parsed = parseJsonl(lines, {
    parentExternalId,
    subagentMetaByToolUseId: subagentMetaIndex(agentFiles),
    collectSidechain: true,
  });
  const turns = displayTurns(parsed.turns);
  if (!turns.length) return [];
  const projectPath = parsed.projectPath ?? inferProjectPathFromTurns(turns);
  if (isInternalExecutionPath(projectPath)) return [];

  const children = agentFiles
    .map((agentFile) => buildSubagentSession(agentFile, parentExternalId))
    .filter(Boolean);
  for (const [agentId, bucket] of parsed.sidechain) {
    const inline = buildInlineSubagentSession(agentId, bucket.rows, parentExternalId, filePath);
    if (inline) children.push(inline);
  }
  linkChildrenToAnchors(turns, children);

  return [{
    external_id: mainExternalId,
    title: resolveSessionTitle(parsed, turns, filePath),
    project_path: projectPath,
    started_at: turns[0]?.started_at ?? null,
    updated_at: turns.at(-1)?.ended_at ?? turns.at(-1)?.started_at ?? null,
    source_locator: filePath,
    source_fingerprint: appendPolicyFingerprint(versionToken),
    user_visible: true,
    execution_origin: options.originOverride ?? "user",
    execution_purpose: null,
    turns,
  }, ...children];
}
