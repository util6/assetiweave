import type {
  ConversationSearchCardType,
  ConversationSessionDetail,
  ConversationTurn,
  ConversationTurnDetail,
} from "../../types";
import type { MemoryNavigationTarget } from "../../types/memory";
import type { MemoryOriginSubNavId } from "../../store/ui/conversationUiStore";
import type { ConversationNavigationTarget } from "../../router/navigationTargets";
import { conversationIdFragment } from "../../utils/conversationIds";
import type {
  BlockLocator,
  ResolvedTurnJumpTarget,
  TurnJumpRequest,
  TurnLocator,
} from "./types";

const DIGITS_ONLY_REGEX = /^\d+$/;
const T_INDEX_REGEX = /^T(\d+)$/i;
const HEX_SHORT_ID_REGEX = /^[a-f0-9]{6,64}$/;
const SESSION_HASH_REGEX = /(?:^|[^a-f0-9])([a-f0-9]{12,64})(?![a-f0-9])/;

export function normalizeLegacyTurnId(id: string): string {
  if (id.startsWith("conversation-question-")) {
    return `conversation-turn-${id.slice("conversation-question-".length)}`;
  }
  if (id.startsWith("web-record-question-")) {
    return `web-record-turn-${id.slice("web-record-question-".length)}`;
  }
  return id;
}

export function normalizeLegacyBlockId(blockId: string): string {
  for (const suffix of ["-question", "-prompt"] as const) {
    if (blockId.endsWith(suffix)) {
      const prefix = blockId.slice(0, -suffix.length);
      return `${normalizeLegacyTurnId(prefix)}${suffix}`;
    }
  }
  return blockId;
}

export function matchesSessionIdentifier(
  session: { id: string; short_id?: string | null },
  requestedSessionId: string,
): boolean {
  const target = requestedSessionId.trim();
  if (!target) return false;
  const targetLower = target.toLowerCase();
  const idLower = session.id.toLowerCase();
  if (idLower === targetLower) return true;
  if (
    session.short_id &&
    session.short_id.trim().toLowerCase() === targetLower
  ) {
    return true;
  }
  if (conversationIdFragment(session.id) === targetLower) return true;
  if (HEX_SHORT_ID_REGEX.test(targetLower)) {
    const hash = idLower.match(SESSION_HASH_REGEX)?.[1];
    if (hash && hash.startsWith(targetLower)) return true;
  }
  return session.id.startsWith(target) || idLower.startsWith(targetLower);
}

function parseIndexToken(raw: string): number | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  if (DIGITS_ONLY_REGEX.test(trimmed)) {
    const parsed = Number.parseInt(trimmed, 10);
    return Number.isSafeInteger(parsed) && parsed >= 0 ? parsed : null;
  }
  const tMatch = T_INDEX_REGEX.exec(trimmed);
  if (tMatch) {
    const parsed = Number.parseInt(tMatch[1]!, 10);
    return Number.isSafeInteger(parsed) && parsed >= 0 ? parsed : null;
  }
  return null;
}

function toNumberOrZeroLocator(value: number): TurnLocator {
  return value === 0
    ? { kind: "turn-index", turnIndex: 0 }
    : { kind: "turn-number", turnNumber: value };
}

export function parseTurnLocatorFromLegacy(
  rawTurnId?: string | null,
  explicitTurnNumber?: number | null,
): TurnLocator | null {
  if (
    typeof explicitTurnNumber === "number" &&
    Number.isSafeInteger(explicitTurnNumber) &&
    explicitTurnNumber >= 0
  ) {
    return toNumberOrZeroLocator(explicitTurnNumber);
  }
  const trimmed = rawTurnId?.trim();
  if (!trimmed) return null;
  const parsedIndex = parseIndexToken(trimmed);
  if (parsedIndex !== null) {
    return toNumberOrZeroLocator(parsedIndex);
  }
  return { kind: "turn-id", turnId: normalizeLegacyTurnId(trimmed) };
}

function preferredFallbackTurn(
  turns: readonly ConversationTurnDetail[],
): ConversationTurnDetail | null {
  return (
    turns.find((turnDetail) => turnDetail.parts.length > 0) ?? turns[0] ?? null
  );
}

function matchesTurnAnchor(turn: ConversationTurn, blockId: string): boolean {
  if (
    `${turn.id}-prompt` === blockId ||
    `${turn.id}-question` === blockId ||
    turn.id === blockId
  ) {
    return true;
  }
  const parsedIndex = parseIndexToken(blockId);
  if (parsedIndex === null) return false;
  return parsedIndex === 0
    ? turn.turn_index === 0
    : turn.turn_index === parsedIndex - 1;
}

function resolveTurnsByNumber(
  session: ConversationSessionDetail,
  turnNumber: number,
): ConversationTurnDetail[] {
  if (turnNumber <= 0) {
    return session.turns.filter(
      (turnDetail) => turnDetail.turn.turn_index === 0,
    );
  }
  const exact = session.turns.filter(
    (turnDetail) => turnDetail.turn.turn_index === turnNumber - 1,
  );
  if (exact.length > 0) return exact;
  // 兼容稀疏空洞 turn_index：按 turn_index 升序取 1 基位序，与 outline.rs 一致。
  const sorted = [...session.turns].sort(
    (left, right) => left.turn.turn_index - right.turn.turn_index,
  );
  const picked = sorted[turnNumber - 1];
  return picked ? [picked] : [];
}

function findCandidateTurns(
  session: ConversationSessionDetail,
  turn?: TurnLocator | null,
): ConversationTurnDetail[] {
  if (!turn) return session.turns;
  if (turn.kind === "turn-number") {
    return resolveTurnsByNumber(session, turn.turnNumber);
  }
  if (turn.kind === "turn-index") {
    return session.turns.filter(
      (turnDetail) => turnDetail.turn.turn_index === turn.turnIndex,
    );
  }
  const normalizedId = normalizeLegacyTurnId(turn.turnId);
  const directMatches = session.turns.filter(
    (turnDetail) => turnDetail.turn.id === normalizedId,
  );
  if (directMatches.length > 0) return directMatches;

  // 防御性兼容：若调用方仍以纯数字或 `T{n}` 作为 `turnId` 传入，按 1 基序号（0 兼容首轮）匹配。
  const fallbackIndex = parseIndexToken(normalizedId);
  if (fallbackIndex !== null) {
    return fallbackIndex === 0
      ? session.turns.filter((turnDetail) => turnDetail.turn.turn_index === 0)
      : resolveTurnsByNumber(session, fallbackIndex);
  }
  return [];
}

/**
 * 纯函数定位器：从会话详情中解析目标 Turn 与 Block。
 * 找不到目标 Turn 返回 `null`；Turn 存在但非 prompt 块失效时，静默落位到该轮 Prompt 顶部，
 * 并通过 `blockFound: false` 如实标出。
 */
export function resolveTurnJumpTarget(
  session: ConversationSessionDetail,
  request: Pick<TurnJumpRequest, "turn" | "block">,
): ResolvedTurnJumpTarget | null {
  const candidateTurns = findCandidateTurns(session, request.turn);
  if (candidateTurns.length === 0) return null;

  const block = request.block;
  if (!block || block.kind === "prompt") {
    const selected =
      request.turn == null
        ? preferredFallbackTurn(candidateTurns)
        : candidateTurns[0]!;
    if (!selected) return null;
    return {
      turnId: selected.turn.id,
      blockId: `${selected.turn.id}-prompt`,
      cardType: "prompt",
      semanticRole: null,
      blockFound: true,
    };
  }

  const normalizedBlockId = normalizeLegacyBlockId(block.blockId);
  for (const turnDetail of candidateTurns) {
    const turn = turnDetail.turn;
    if (matchesTurnAnchor(turn, normalizedBlockId)) {
      return {
        turnId: turn.id,
        blockId: `${turn.id}-prompt`,
        cardType: "prompt",
        semanticRole: null,
        blockFound: true,
      };
    }
    const projected = turnDetail.projected_content_nodes.find(
      (candidate) =>
        candidate.node_id === block.blockId ||
        candidate.part_id === block.blockId ||
        candidate.legacy_anchor_ids.includes(block.blockId),
    );
    if (projected) {
      return {
        turnId: turn.id,
        blockId: projected.node_id,
        cardType: projected.node_type,
        semanticRole: projected.semantic_role ?? null,
        blockFound: true,
      };
    }
    const part = turnDetail.parts.find(
      (candidate) => candidate.id === block.blockId,
    );
    if (part) {
      return {
        turnId: turn.id,
        blockId: part.id,
        cardType: block.cardType ?? null,
        semanticRole: null,
        blockFound: true,
      };
    }
  }

  const fallback = candidateTurns[0]!;
  return {
    turnId: fallback.turn.id,
    blockId: `${fallback.turn.id}-prompt`,
    cardType: "prompt",
    semanticRole: null,
    blockFound: false,
  };
}

function buildBlockLocatorFromLegacy(
  blockId: string | null | undefined,
  sessionId: string,
  cardType?: ConversationSearchCardType,
): BlockLocator {
  const trimmed = blockId?.trim();
  if (!trimmed) return { kind: "prompt" };
  if (trimmed === sessionId.trim()) return { kind: "prompt" };
  if (parseIndexToken(trimmed) !== null) return { kind: "prompt" };
  return {
    kind: "block-id",
    blockId: trimmed,
    ...(cardType ? { cardType } : {}),
  };
}

export function fromMemoryNavigationTarget(
  target: MemoryNavigationTarget,
  originSubNavId: MemoryOriginSubNavId,
): TurnJumpRequest {
  const turn = parseTurnLocatorFromLegacy(target.turn_id, target.turn_index);
  const block = buildBlockLocatorFromLegacy(target.block_id, target.session_id);
  return {
    recordKind: target.record_kind,
    sessionId: target.session_id,
    turn,
    block,
    returnOrigin: { kind: "memory", subNavId: originSubNavId },
    returnOriginMode: "replace",
    source: "memory",
  };
}

export function fromLegacyNavigationTarget(
  target: ConversationNavigationTarget,
): TurnJumpRequest {
  const turn = parseTurnLocatorFromLegacy(target.turnId, null);
  const block = target.blockId
    ? buildBlockLocatorFromLegacy(target.blockId, target.sessionId)
    : { kind: "prompt" as const };
  return {
    recordKind: target.recordKind,
    sessionId: target.sessionId,
    turn,
    block,
    returnOrigin: target.returnOrigin ?? { kind: "browser" },
    returnOriginMode: "replace",
    source: "legacy-prop",
    nonce: target.nonce,
  };
}
