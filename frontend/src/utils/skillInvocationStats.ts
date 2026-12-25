import type { Asset } from "../types";
import type { SkillInvocationCountEntry } from "../types/skillInvocations";

export interface ResolvedAssetInvocationDisplay {
  /** Whether the canonical asset or any deduplicated hidden copy belongs to enabled tracked skills. */
  tracked: boolean;
  /** Copy ID to select when jumping to Conversations -> Skill Invocations (prefers the invoked copy). */
  targetSkillId: string;
  /** Rolled-up invocation stats across the canonical asset and its deduplicated hidden copies. */
  stats?: SkillInvocationCountEntry;
}

function collectCandidateSkillIds(asset: Asset): string[] {
  const seen = new Set<string>([asset.id]);
  for (const hiddenId of asset.hidden_asset_ids ?? []) {
    if (hiddenId) seen.add(hiddenId);
  }
  for (const hiddenId of asset.backup_status?.hidden_asset_ids ?? []) {
    if (hiddenId) seen.add(hiddenId);
  }
  return [...seen];
}

/**
 * Maps a `content_hash`-deduplicated Catalog row onto exact `by_skill_id` entries
 * returned by `SkillInvocationStatsPort` without double-counting shared ambiguous turns.
 */
export function resolveAssetInvocationDisplay(
  asset: Asset,
  bySkillId?: Readonly<Record<string, SkillInvocationCountEntry>>,
): ResolvedAssetInvocationDisplay {
  if (!bySkillId) {
    return {
      tracked: false,
      targetSkillId: asset.id,
      stats: undefined,
    };
  }

  const candidateIds = collectCandidateSkillIds(asset);
  const matchedEntries: SkillInvocationCountEntry[] = [];
  for (const id of candidateIds) {
    const entry = bySkillId[id];
    if (entry) {
      matchedEntries.push(entry);
    }
  }

  if (matchedEntries.length === 0) {
    return {
      tracked: false,
      targetSkillId: asset.id,
      stats: undefined,
    };
  }

  let turnCount = 0;
  let sessionCount = 0;
  let ambiguousTurnCount = 0;
  let lastInvokedAt: string | null | undefined;
  let targetSkillId = matchedEntries[0].skill_id;
  let bestTurnCount = -1;
  let bestAmbiguousCount = -1;

  for (const entry of matchedEntries) {
    turnCount += entry.turn_count;
    sessionCount += entry.session_count;
    if (entry.ambiguous_turn_count > ambiguousTurnCount) {
      ambiguousTurnCount = entry.ambiguous_turn_count;
    }
    if (
      entry.last_invoked_at &&
      (!lastInvokedAt || entry.last_invoked_at > lastInvokedAt)
    ) {
      lastInvokedAt = entry.last_invoked_at;
    }

    const isStrictlyBetter =
      entry.turn_count > bestTurnCount ||
      (entry.turn_count === bestTurnCount &&
        entry.ambiguous_turn_count > bestAmbiguousCount);
    const isCanonicalTie =
      entry.skill_id === asset.id &&
      entry.turn_count === bestTurnCount &&
      entry.ambiguous_turn_count === bestAmbiguousCount;

    if (isStrictlyBetter || isCanonicalTie) {
      targetSkillId = entry.skill_id;
      bestTurnCount = entry.turn_count;
      bestAmbiguousCount = entry.ambiguous_turn_count;
    }
  }

  return {
    tracked: true,
    targetSkillId,
    stats: {
      skill_id: asset.id,
      turn_count: turnCount,
      session_count: sessionCount,
      ambiguous_turn_count: ambiguousTurnCount,
      ...(lastInvokedAt ? { last_invoked_at: lastInvokedAt } : {}),
    },
  };
}
