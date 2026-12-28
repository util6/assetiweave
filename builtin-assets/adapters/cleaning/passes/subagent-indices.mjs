/**
 * @file Pass 08: Synchronize child subagent `execution_purpose.parent_turn_index`
 * after parent turn continuation merging and empty-turn pruning re-indexed turns.
 */
import { parseMetadata } from "../shared/meta-and-diff.mjs";
import { isChildSession } from "../shared/part-predicates.mjs";

const hasNonEmptyString = (value) => typeof value === "string" && value.trim().length > 0;
const isPlainObject = (value) => Boolean(value) && typeof value === "object" && !Array.isArray(value);

function parsePurpose(value) {
  if (isPlainObject(value)) return value;
  if (typeof value !== "string" || !value.trim()) return null;
  try {
    const parsed = JSON.parse(value);
    return isPlainObject(parsed) ? parsed : null;
  } catch {
    return null;
  }
}

export function syncChildParentTurnIndices(sessions) {
  if (!Array.isArray(sessions) || sessions.length === 0) return sessions;
  const childAnchors = new Map();
  for (const session of sessions) {
    if (!session || typeof session !== "object" || !Array.isArray(session.turns)) continue;
    for (const turn of session.turns) {
      if (!turn || typeof turn !== "object" || !Array.isArray(turn.parts)) continue;
      for (const part of turn.parts) {
        if (!part || part.kind !== "subagent") continue;
        const metadata = parseMetadata(part.metadata_json);
        const childExternalId = metadata?.child_external_id;
        if (!hasNonEmptyString(childExternalId)) continue;
        childAnchors.set(childExternalId.trim(), {
          parentExternalId: session.external_id ?? null,
          parentTurnIndex: turn.turn_index,
        });
      }
    }
  }
  if (childAnchors.size === 0) return sessions;
  for (const session of sessions) {
    if (!isChildSession(session) || !hasNonEmptyString(session.external_id)) continue;
    const entry = childAnchors.get(session.external_id.trim());
    if (!entry) continue;
    const purpose = parsePurpose(session.execution_purpose);
    if (!purpose) continue;
    if (purpose.parent_external_id && entry.parentExternalId && purpose.parent_external_id !== entry.parentExternalId) {
      continue;
    }
    if (purpose.parent_turn_index === entry.parentTurnIndex) continue;
    purpose.parent_turn_index = entry.parentTurnIndex;
    session.execution_purpose = JSON.stringify(purpose);
  }
  return sessions;
}

export function run(sessions, ctx = {}) {
  syncChildParentTurnIndices(sessions);
  if (ctx.options?.reindexParts === true) {
    for (const session of sessions) {
      for (const turn of Array.isArray(session?.turns) ? session.turns : []) {
        turn.parts = (Array.isArray(turn?.parts) ? turn.parts : []).map((part, idx) => ({
          ...part,
          part_index: idx,
        }));
      }
    }
  }
  return sessions;
}

export const subagentIndicesPass = Object.freeze({
  id: "subagent-indices",
  after: Object.freeze(["turn-continuation", "prune-empty-turns"]),
  run,
});
