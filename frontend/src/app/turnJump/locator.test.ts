import { describe, expect, it, vi, beforeEach, afterEach } from "vitest";
import type {
  ConversationSessionDetail,
  ConversationTurnDetail,
} from "../../types";
import {
  fromLegacyNavigationTarget,
  fromMemoryNavigationTarget,
  matchesSessionIdentifier,
  parseTurnLocatorFromLegacy,
  resolveTurnJumpTarget,
} from "./locator";
import {
  TURN_JUMP_HIGHLIGHT_DURATION_MS,
  useTurnJumpStore,
} from "./turnJumpStore";

function createTurnDetail(
  id: string,
  turnIndex: number,
  options: {
    parts?: ConversationTurnDetail["parts"];
    nodes?: ConversationTurnDetail["projected_content_nodes"];
  } = {},
): ConversationTurnDetail {
  return {
    turn: {
      id,
      session_id: "conversation-session-abcdef0123456789",
      turn_index: turnIndex,
      title: `Turn ${turnIndex}`,
      prompt: `Prompt ${turnIndex}`,
      started_at: "2026-12-01T00:00:00Z",
      imported_at: "2026-12-01T00:00:00Z",
    },
    parts: options.parts ?? [],
    projected_content_nodes: options.nodes ?? [],
  };
}

function createSessionDetail(
  turns: ConversationTurnDetail[],
): ConversationSessionDetail {
  return {
    session: {
      id: "conversation-session-abcdef0123456789",
      source_id: "source-1",
      adapter_id: "codex",
      external_id: "ext-1",
      title: "Sample Session",
      project_path: "/repo",
      started_at: "2026-12-01T00:00:00Z",
      updated_at: "2026-12-01T00:00:00Z",
      source_locator: "/tmp/s.jsonl",
      missing: false,
      created_at: "2026-12-01T00:00:00Z",
      imported_at: "2026-12-01T00:00:00Z",
      execution_origin: "user",
      user_visible: true,
    },
    short_id: "abcdef01",
    turns,
  };
}

describe("turnJump locator", () => {
  it("separates 0-based turnIndex, 1-based turnNumber, and stable turnId while handling legacy tokens", () => {
    expect(parseTurnLocatorFromLegacy("42", 7)).toEqual({
      kind: "turn-number",
      turnNumber: 7,
    });
    expect(parseTurnLocatorFromLegacy("18", null)).toEqual({
      kind: "turn-number",
      turnNumber: 18,
    });
    expect(parseTurnLocatorFromLegacy("T5", null)).toEqual({
      kind: "turn-number",
      turnNumber: 5,
    });
    expect(parseTurnLocatorFromLegacy("T0", null)).toEqual({
      kind: "turn-index",
      turnIndex: 0,
    });
    expect(parseTurnLocatorFromLegacy("0", null)).toEqual({
      kind: "turn-index",
      turnIndex: 0,
    });
    expect(parseTurnLocatorFromLegacy(null, 0)).toEqual({
      kind: "turn-index",
      turnIndex: 0,
    });
    expect(
      parseTurnLocatorFromLegacy("conversation-question-abc", null),
    ).toEqual({
      kind: "turn-id",
      turnId: "conversation-turn-abc",
    });
    expect(parseTurnLocatorFromLegacy(null, null)).toBeNull();
  });

  it("matches canonical session IDs, short IDs, collision-extended prefixes, case-insensitively, and fragments", () => {
    const session = {
      id: "conversation-session-abcdef0123456789",
      short_id: "abcdef01",
    };
    expect(matchesSessionIdentifier(session, session.id)).toBe(true);
    expect(matchesSessionIdentifier(session, "abcdef01")).toBe(true);
    expect(matchesSessionIdentifier(session, "abcdef0123")).toBe(true);
    expect(matchesSessionIdentifier(session, "ABCDEF0123")).toBe(true);
    expect(matchesSessionIdentifier(session, "conversation-session-abcd")).toBe(
      true,
    );
    expect(
      matchesSessionIdentifier(
        { id: "non-hex-session-id", short_id: "custom-short" },
        "CUSTOM-SHORT",
      ),
    ).toBe(true);
    expect(matchesSessionIdentifier(session, "deadbeef")).toBe(false);
    expect(matchesSessionIdentifier(session, "")).toBe(false);
  });

  it("resolves 1-based turn-number accurately for exact boundary, 10-turn, sparse, and out-of-range sessions", () => {
    const eightTurnSession = createSessionDetail(
      Array.from({ length: 8 }, (_, idx) =>
        createTurnDetail(`conversation-turn-${idx}`, idx),
      ),
    );
    expect(
      resolveTurnJumpTarget(eightTurnSession, {
        turn: { kind: "turn-number", turnNumber: 8 },
        block: { kind: "prompt" },
      }),
    ).toMatchObject({
      turnId: "conversation-turn-7",
      blockId: "conversation-turn-7-prompt",
      blockFound: true,
    });
    expect(
      resolveTurnJumpTarget(eightTurnSession, {
        turn: { kind: "turn-number", turnNumber: 1 },
        block: { kind: "prompt" },
      }),
    ).toMatchObject({ turnId: "conversation-turn-0" });

    const tenTurnSession = createSessionDetail(
      Array.from({ length: 10 }, (_, idx) =>
        createTurnDetail(`conversation-turn-${idx}`, idx),
      ),
    );
    expect(
      resolveTurnJumpTarget(tenTurnSession, {
        turn: { kind: "turn-number", turnNumber: 8 },
        block: { kind: "prompt" },
      }),
    ).toMatchObject({ turnId: "conversation-turn-7" });
    expect(
      resolveTurnJumpTarget(tenTurnSession, {
        turn: { kind: "turn-index", turnIndex: 7 },
        block: { kind: "prompt" },
      }),
    ).toMatchObject({ turnId: "conversation-turn-7" });
    expect(
      resolveTurnJumpTarget(tenTurnSession, {
        turn: { kind: "turn-id", turnId: "T8" },
        block: { kind: "prompt" },
      }),
    ).toMatchObject({ turnId: "conversation-turn-7" });
    expect(
      resolveTurnJumpTarget(tenTurnSession, {
        turn: { kind: "turn-number", turnNumber: 99 },
        block: { kind: "prompt" },
      }),
    ).toBeNull();

    const sparseSession = createSessionDetail([
      createTurnDetail("conversation-turn-0", 0),
      createTurnDetail("conversation-turn-2", 2),
      createTurnDetail("conversation-turn-4", 4),
    ]);
    expect(
      resolveTurnJumpTarget(sparseSession, {
        turn: { kind: "turn-number", turnNumber: 2 },
        block: { kind: "prompt" },
      }),
    ).toMatchObject({ turnId: "conversation-turn-2" });
    expect(
      resolveTurnJumpTarget(sparseSession, {
        turn: { kind: "turn-number", turnNumber: 4 },
        block: { kind: "prompt" },
      }),
    ).toBeNull();
  });

  it("resolves turn-index, legacy anchor, part_id, subagent portal part, and silently falls back to prompt when block is stale", () => {
    const session = createSessionDetail([
      createTurnDetail("conversation-turn-0", 0, {
        parts: [
          {
            id: "portal-part-1",
            turn_id: "conversation-turn-0",
            part_index: 1,
            role: "assistant",
            kind: "text",
            text: "",
          },
        ],
        nodes: [
          {
            node_id: "node-answer-0",
            node_type: "codex.answer",
            part_id: "part-answer-0",
            turn_id: "conversation-turn-0",
            turn_order: 0,
            part_order: 0,
            node_order: 0,
            renderer: "plain",
            role: "assistant",
            legacy_anchor_ids: ["legacy-answer-anchor"],
            content: "Answer",
            semantic_role: "answer",
            locator: {
              node_order: 0,
              part_id: "part-answer-0",
              turn_id: "conversation-turn-0",
            },
          },
        ],
      }),
      createTurnDetail("conversation-turn-1", 1),
    ]);

    expect(
      resolveTurnJumpTarget(session, {
        turn: { kind: "turn-index", turnIndex: 1 },
        block: { kind: "prompt" },
      }),
    ).toEqual({
      turnId: "conversation-turn-1",
      blockId: "conversation-turn-1-prompt",
      cardType: "prompt",
      semanticRole: null,
      blockFound: true,
    });

    expect(
      resolveTurnJumpTarget(session, {
        turn: { kind: "turn-id", turnId: "conversation-question-0" },
        block: { kind: "block-id", blockId: "legacy-answer-anchor" },
      }),
    ).toEqual({
      turnId: "conversation-turn-0",
      blockId: "node-answer-0",
      cardType: "codex.answer",
      semanticRole: "answer",
      blockFound: true,
    });

    expect(
      resolveTurnJumpTarget(session, {
        turn: { kind: "turn-index", turnIndex: 0 },
        block: {
          kind: "block-id",
          blockId: "portal-part-1",
          cardType: "subagent",
        },
      }),
    ).toEqual({
      turnId: "conversation-turn-0",
      blockId: "portal-part-1",
      cardType: "subagent",
      semanticRole: null,
      blockFound: true,
    });

    expect(
      resolveTurnJumpTarget(session, {
        turn: { kind: "turn-index", turnIndex: 0 },
        block: { kind: "block-id", blockId: "removed-block-id" },
      }),
    ).toEqual({
      turnId: "conversation-turn-0",
      blockId: "conversation-turn-0-prompt",
      cardType: "prompt",
      semanticRole: null,
      blockFound: false,
    });

    expect(
      resolveTurnJumpTarget(session, {
        turn: { kind: "turn-index", turnIndex: 99 },
        block: { kind: "prompt" },
      }),
    ).toBeNull();
  });

  it("maps MemoryNavigationTarget and legacy navigationTarget cleanly", () => {
    const fromMemory = fromMemoryNavigationTarget(
      {
        record_kind: "session",
        source_id: null,
        session_id: "abcdef01",
        turn_id: null,
        turn_index: 3,
        part_id: null,
        block_id: "3",
      },
      "recent",
    );
    expect(fromMemory).toEqual({
      recordKind: "session",
      sessionId: "abcdef01",
      turn: { kind: "turn-number", turnNumber: 3 },
      block: { kind: "prompt" },
      returnOrigin: { kind: "memory", subNavId: "recent" },
      returnOriginMode: "replace",
      source: "memory",
    });

    const fromLegacy = fromLegacyNavigationTarget({
      nonce: "n-1",
      recordKind: "web",
      sessionId: "web-1",
      turnId: "turn-2",
      blockId: "block-2",
    });
    expect(fromLegacy.turn).toEqual({ kind: "turn-id", turnId: "turn-2" });
    expect(fromLegacy.block).toEqual({ kind: "block-id", blockId: "block-2" });
    expect(fromLegacy.nonce).toBe("n-1");
  });
});

describe("turnJumpStore experiment & state machine", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    useTurnJumpStore.getState().reset();
  });

  afterEach(() => {
    useTurnJumpStore.getState().reset();
    vi.useRealTimers();
  });

  it("drops stale slow transactions when a newer jump supersedes them", () => {
    const store = useTurnJumpStore.getState();
    const txA = store.requestJump({
      recordKind: "session",
      sessionId: "session-a",
      turn: { kind: "turn-index", turnIndex: 0 },
      block: { kind: "prompt" },
    });
    store.markLoadingSession(txA.txId);

    const txB = store.requestJump({
      recordKind: "session",
      sessionId: "session-b",
      turn: { kind: "turn-index", turnIndex: 2 },
      block: { kind: "prompt" },
    });
    store.markLoadingSession(txB.txId);

    // txB 先到先结算
    store.settleJump(txB.txId, {
      sessionId: "session-b",
      turnId: "turn-b-2",
      blockId: "turn-b-2-prompt",
      cardType: "prompt",
    });
    // txA 晚到尝试结算或失败，必须被 txId 拦截
    store.settleJump(txA.txId, {
      sessionId: "session-a",
      turnId: "turn-a-0",
      blockId: "turn-a-0-prompt",
      cardType: "prompt",
    });
    store.failJump(txA.txId, "session_missing");

    const state = useTurnJumpStore.getState();
    expect(state.activeTx?.txId).toBe(txB.txId);
    expect(state.activeTx?.status).toBe("settled");
    expect(state.highlight).toEqual({
      txId: txB.txId,
      sessionId: "session-b",
      turnId: "turn-b-2",
      blockId: "turn-b-2-prompt",
    });
  });

  it("fades out highlight after 3.5s without affecting newer highlights", () => {
    const store = useTurnJumpStore.getState();
    const tx1 = store.requestJump({
      recordKind: "session",
      sessionId: "session-1",
      turn: { kind: "turn-id", turnId: "t1" },
      block: { kind: "prompt" },
    });
    store.settleJump(tx1.txId, {
      sessionId: "session-1",
      turnId: "t1",
      blockId: "t1-prompt",
      cardType: "prompt",
    });
    expect(useTurnJumpStore.getState().highlight?.txId).toBe(tx1.txId);

    vi.advanceTimersByTime(TURN_JUMP_HIGHLIGHT_DURATION_MS - 100);
    expect(useTurnJumpStore.getState().highlight?.txId).toBe(tx1.txId);

    vi.advanceTimersByTime(100);
    expect(useTurnJumpStore.getState().highlight).toBeNull();
  });

  it("cancels only in-flight transactions and tracks consumed nonces", () => {
    const store = useTurnJumpStore.getState();
    const tx1 = store.requestJump({
      recordKind: "session",
      sessionId: "s-1",
      nonce: "nonce-1",
    });
    store.cancelJump();
    expect(useTurnJumpStore.getState().activeTx?.status).toBe("cancelled");

    const tx2 = store.requestJump({
      recordKind: "session",
      sessionId: "s-2",
      nonce: "nonce-2",
    });
    store.settleJump(tx2.txId, {
      sessionId: "s-2",
      turnId: "t-2",
      blockId: "t-2-prompt",
      cardType: "prompt",
    });
    store.cancelJump();
    expect(useTurnJumpStore.getState().activeTx?.status).toBe("settled");
    expect(useTurnJumpStore.getState().isNonceConsumed("nonce-2")).toBe(true);
    expect(useTurnJumpStore.getState().isNonceConsumed(tx1.nonce)).toBe(false);
  });
});
