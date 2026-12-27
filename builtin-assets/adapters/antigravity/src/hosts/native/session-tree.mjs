import { appendPolicyFingerprint } from "../../../payload-policy.mjs";
import path from "node:path";
import { compactObject, emitWarning, firstNonEmptyString } from "../../lib/protocol.mjs";
import { isInternalExecutionPath } from "../../lib/paths.mjs";
import { displayTurns, titleFromUserText } from "../../lib/text-budget.mjs";
import { buildTurnsFromSteps, findTranscriptFile, readStableTranscriptSteps } from "../../raw/transcript-parser.mjs";
import { inferProjectPath } from "../../domain/project-path.mjs";
import {
  SUBAGENT_PROMPT_FALLBACK,
  firstRealUserInputFromSteps,
  readSubagentRegistry,
  summarizeChildSession,
  updateSubagentAnchor,
} from "../../domain/subagents.mjs";
import { isSyntheticWorkOrderText } from "../../domain/work-orders.mjs";
import { detectClientFlavor, sessionVersionToken } from "./discovery.mjs";

export function materializeSessionTree(tree) {
  if (!tree) return [];
  return [tree.session, ...tree.children];
}

export function buildSessionTree(options) {
  const {
    conversationDir,
    externalId,
    hidden = false,
    parentLink = null,
    visited = new Set(),
    titleHint = null,
    parentProjectPath = null,
    summaryStore,
    normalizeUserText = null,
    externalIdForChild = (childId) => childId,
    parentExternalIdForSession = (id) => id,
    executionOriginOverride = null,
    allowInternalInferredProject = false,
  } = options;
  if (!conversationDir || !externalId) return null;
  if (visited.has(externalId)) {
    if (hidden) {
      emitWarning(`Antigravity subagent ${externalId} is already expanded (cycle); skipped`);
    }
    return null;
  }

  const transcriptPath = findTranscriptFile(conversationDir);
  if (!transcriptPath) {
    if (hidden) {
      emitWarning(`Antigravity subagent ${externalId} has no child session record; kept the dispatch anchor only`);
    }
    return null;
  }
  visited.add(externalId);

  const registryEntries = readSubagentRegistry(conversationDir);
  const { steps: rawSteps, versionToken } = readStableTranscriptSteps(
    transcriptPath,
    (filePath) => sessionVersionToken(filePath, externalId),
  );
  let delegationPrompt = null;
  let steps = rawSteps;
  if (hidden) {
    delegationPrompt = firstNonEmptyString(parentLink?.prompt) ?? firstRealUserInputFromSteps(rawSteps);
    if (!delegationPrompt) {
      emitWarning(`Antigravity subagent ${externalId} has no task prompt; using placeholder text`);
      delegationPrompt = SUBAGENT_PROMPT_FALLBACK;
    }
    steps = [
      {
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        content: `<USER_REQUEST>${delegationPrompt}</USER_REQUEST>`,
        created_at: rawSteps[0]?.created_at ?? null,
      },
      ...rawSteps.filter((step) => !(step?.type === "USER_INPUT" && step?.source === "USER_EXPLICIT")),
    ];
  }

  const parsed = buildTurnsFromSteps(steps, {
    registryEntries,
    normalizeUserText: hidden ? null : normalizeUserText,
  });
  let turns = displayTurns(parsed.turns);
  if (!turns.length) return null;

  if (hidden) {
    const mergedParts = turns.flatMap((turn) => turn.parts ?? []);
    const merged = {
      external_id: `${externalId}-turn-0`,
      turn_index: 0,
      user_text: delegationPrompt,
      title: null,
      started_at: turns[0]?.started_at ?? null,
      ended_at: turns.at(-1)?.ended_at ?? turns.at(-1)?.started_at ?? null,
      model: turns.map((turn) => turn.model).find(Boolean) ?? null,
      parts: mergedParts,
    };
    for (const anchor of parsed.anchors) anchor.turn = merged;
    turns = [merged];
  } else {
    if (isSyntheticWorkOrderText(turns[0]?.user_text)) return null;
    if (!allowInternalInferredProject && isInternalExecutionPath(parsed.projectPath)) return null;
  }

  const inferredProjectPath = parsed.projectPath ?? inferProjectPath(turns);
  const projectPath = summaryStore.resolveProjectPath(inferredProjectPath, externalId) ?? parentProjectPath ?? null;
  const title = hidden
    ? (titleHint || summaryStore.getSummaryTitle(externalId) || titleFromUserText(turns[0]?.user_text))
    : (summaryStore.getSummaryTitle(externalId) || titleFromUserText(turns[0]?.user_text));

  const children = [];
  for (const anchor of parsed.anchors) {
    const childId = anchor.childId;
    if (!childId) continue;
    const childExternalId = externalIdForChild(childId, externalId);
    if (anchor.part) {
      try {
        const meta = JSON.parse(anchor.part.metadata_json ?? "{}");
        meta.child_external_id = childExternalId;
        anchor.part.metadata_json = JSON.stringify(meta);
      } catch {}
    }
    const childConversationDir = path.join(path.dirname(conversationDir), childId);
    const childTree = buildSessionTree({
      conversationDir: childConversationDir,
      externalId: childExternalId,
      hidden: true,
      parentLink: {
        parentExternalId: parentExternalIdForSession(externalId),
        parentTurnIndex: anchor.turn?.turn_index ?? 0,
        agentRole: anchor.agentRole,
        spawnAnchor: anchor.spawnAnchor,
        prompt: anchor.prompt,
      },
      visited,
      titleHint: anchor.titleHint,
      parentProjectPath: projectPath,
      summaryStore,
      externalIdForChild,
      parentExternalIdForSession,
    });
    if (!childTree) continue;
    const summary = summarizeChildSession(childTree.session.turns);
    updateSubagentAnchor(anchor.part, {
      status: "completed",
      model: summary.model,
      step_count: summary.stepCount,
      report_summary: summary.reportSummary,
    });
    children.push(childTree.session, ...childTree.children);
  }

  const session = {
    external_id: externalId,
    title,
    project_path: projectPath,
    started_at: turns[0]?.started_at ?? null,
    updated_at: turns.at(-1)?.ended_at ?? turns.at(-1)?.started_at ?? null,
    source_locator: transcriptPath,
    source_fingerprint: appendPolicyFingerprint(versionToken),
    user_visible: !hidden,
    execution_origin: hidden
      ? "subagent"
      : (executionOriginOverride ?? detectClientFlavor(transcriptPath)),
    execution_purpose: hidden
      ? JSON.stringify(compactObject({
        parent_external_id: parentLink?.parentExternalId ?? null,
        parent_turn_index: Number.isInteger(parentLink?.parentTurnIndex) ? parentLink.parentTurnIndex : null,
        agent_role: parentLink?.agentRole ?? null,
        spawn_anchor: parentLink?.spawnAnchor ?? null,
      }))
      : null,
    turns,
  };
  return { session, children };
}
