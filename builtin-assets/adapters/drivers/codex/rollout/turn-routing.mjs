/**
 * @file Codex three-plane protocol frame turn routing helpers.
 */
import { anchorText, summarizeReport } from "../subagents.mjs";
import { parseJsonValue } from "./json-text.mjs";
import { buildAbsorbedProtocolPart } from "./protocol-runtime.mjs";
import { tagAttribute } from "./wire-signals.mjs";

function anchorMetadata(part) {
  const parsed = parseJsonValue(part?.metadata_json);
  return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : {};
}

function findSubagentAnchor(turn, teammateId) {
  if (!turn || !Array.isArray(turn.parts)) return null;
  const candidates = turn.parts.filter((part) => part?.kind === "subagent");
  if (candidates.length === 0) return null;
  if (!teammateId) return candidates[0];
  return candidates.find((part) => {
    const metadata = anchorMetadata(part);
    const childId = String(metadata.child_external_id ?? "");
    return childId === teammateId
      || childId.endsWith(`:${teammateId}`)
      || metadata.spawn_anchor === teammateId;
  }) ?? null;
}

export function updateSubagentAnchor(part, patch) {
  if (!part) return;
  const metadata = { ...anchorMetadata(part), ...patch };
  for (const key of Object.keys(metadata)) {
    if (metadata[key] === null || metadata[key] === undefined) delete metadata[key];
  }
  part.metadata_json = JSON.stringify(metadata);
  part.text = anchorText(metadata.title, metadata.report_summary);
  if (metadata.status) part.status = metadata.status;
}

export function routeSubagentNotification({ current, parentCompleted = false, classification, text, timestamp }) {
  if (!current) return false;
  const teammateId = classification.attrs?.teammate_id
    ?? classification.attrs?.agent_id
    ?? tagAttribute(text, "subagent_notification", "teammate_id")
    ?? tagAttribute(text, "subagent_notification", "agent_id");
  const summary = summarizeReport(
    classification.attrs?.summary
      ?? tagAttribute(text, "subagent_notification", "summary")
      ?? text,
  );
  const anchor = findSubagentAnchor(current, teammateId);
  if (anchor) {
    updateSubagentAnchor(anchor, { status: "completed", report_summary: summary });
  }
  if (parentCompleted) {
    return false;
  }
  if (!anchor) {
    current.parts.push(buildAbsorbedProtocolPart({
      adapterPrefix: "codex",
      tag: "subagent_notification",
      plane: "subagent",
      text: String(text ?? "").trim(),
      metadata: {
        route: "subagent_anchor",
        status: "completed",
        ...(teammateId ? { teammate_id: teammateId } : {}),
        ...(summary ? { report_summary: summary } : {}),
      },
    }));
  }
  current.ended_at = timestamp ?? current.ended_at;
  return true;
}

export function recordTurnAbort({ current, text, timestamp }) {
  if (!current) return false;
  current.parts.push(buildAbsorbedProtocolPart({
    adapterPrefix: "codex",
    tag: "turn_aborted",
    plane: "harness",
    text: String(text ?? "").trim() || "turn aborted",
    metadata: { aborted: true, route: "interrupt" },
  }));
  current.aborted = true;
  current.ended_at = timestamp ?? current.ended_at;
  return true;
}
