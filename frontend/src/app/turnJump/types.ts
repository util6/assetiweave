import type {
  ConversationRecordKind,
  ConversationSearchCardType,
} from "../../types";
import type { ConversationReturnOrigin } from "../../store/ui/conversationUiStore";

/**
 * 强类型轮次定位器：彻底分离稳定主键 `turn-id`、0 基存储索引 `turn-index`
 * （数据库 `turn.turn_index` / 子代理 `parentTurnIndex`）与 1 基人类序号 `turn-number`
 * （Memory `#T8` / `outline` / `aiwc://session/.../turn/8` / UI `#8`），
 * 避免上游把数字转成字符串塞进 `turn_id` 或混用 0/1 基坐标系。
 */
export type TurnLocator =
  | { kind: "turn-id"; turnId: string }
  | { kind: "turn-index"; turnIndex: number }
  | { kind: "turn-number"; turnNumber: number };

/**
 * 强类型块定位器：默认直接定位 Prompt，仅在已知具体卡片标识时传入 `block-id`。
 */
export type BlockLocator =
  | { kind: "prompt" }
  | {
      kind: "block-id";
      blockId: string;
      cardType?: ConversationSearchCardType;
    };

export type TurnJumpSource =
  | "memory"
  | "skill-invocations"
  | "search-dialog"
  | "markdown-link"
  | "subagent-return"
  | "legacy-prop";

export interface TurnJumpRequest {
  recordKind: ConversationRecordKind;
  sessionId: string;
  turn?: TurnLocator | null;
  block?: BlockLocator | null;
  returnOrigin?: ConversationReturnOrigin;
  returnOriginMode?: "replace" | "push";
  source?: TurnJumpSource;
  /** 可选调用方去重凭证（主要用于兼容旧 `navigationTarget.nonce`）。 */
  nonce?: string;
}

export type TurnJumpStatus =
  "pending" | "loading_session" | "settled" | "failed" | "cancelled";

export type TurnJumpErrorReason = "session_missing" | "turn_missing";

export interface TurnJumpTransaction {
  txId: number;
  nonce: string;
  request: TurnJumpRequest;
  status: TurnJumpStatus;
  resolvedSessionId: string | null;
  resolvedTurnId: string | null;
  resolvedBlockId: string | null;
  resolvedCardType: ConversationSearchCardType | null;
  errorReason: TurnJumpErrorReason | null;
}

export interface ActiveJumpHighlight {
  txId: number;
  sessionId: string;
  turnId: string;
  blockId: string;
}

export interface ResolvedTurnJumpTarget {
  turnId: string;
  blockId: string;
  cardType: ConversationSearchCardType | null;
  semanticRole?: string | null;
  blockFound: boolean;
}
