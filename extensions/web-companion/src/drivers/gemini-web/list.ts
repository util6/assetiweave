/**
 * @file list.ts — `MaZiqc` 会话列表拉取（置顶全扫 + 历史触达水位当页提前截断）。
 */

import {
  buildBatchRequest,
  parseFrames,
  parseListSnapshot,
  nested,
} from "@/drivers/gemini-web/batchexecute";
import type { SlotContext } from "@/drivers/gemini-web/site";
import type { RequestExecutor } from "@/drivers/types";

export const MAX_LIST_PAGES = 20;
const LIST_RPCID = "MaZiqc";
const PINNED_FLAG = 1;
const HISTORY_FLAG = 0;

export interface ListedConversation {
  cid: string;
  title: string | null;
  updatedAt: string | null;
  pinned: boolean;
}

export interface ListResult {
  items: ListedConversation[];
  pages: number;
  /** 历史列表是否因触达水位而提前停止翻页。 */
  truncated: boolean;
}

export interface ListOptions {
  maxUpdatedAt: string | null;
  signal?: AbortSignal;
  startReqid?: number;
}

export function timestampFromProto(parts: unknown): string | null {
  if (!Array.isArray(parts) || typeof parts[0] !== "number") return null;
  const nanos = typeof parts[1] === "number" ? parts[1] : 0;
  const date = new Date(parts[0] * 1000 + Math.floor(nanos / 1e6));
  return Number.isNaN(date.getTime()) ? null : date.toISOString();
}

function trim(value: unknown): string {
  return typeof value === "string" ? value.trim() : "";
}

function pageReachedWatermark(items: ListedConversation[], maxUpdatedAt: string | null): boolean {
  if (!maxUpdatedAt || items.length === 0) return false;
  return items.every(
    (item) => item.updatedAt !== null && item.updatedAt <= maxUpdatedAt,
  );
}

/**
 * 置顶列表（`flag = 1`）全扫；常规历史（`flag = 0`，按更新时间倒序）在
 * 当前页全部会话更新时间早于或等于水位时立即停止后续翻页，保留 20 页硬上限。
 */
export async function listConversations(
  context: SlotContext,
  executor: RequestExecutor,
  options: ListOptions,
): Promise<ListResult> {
  const items: ListedConversation[] = [];
  const seenIds = new Set<string>();
  let reqid = options.startReqid ?? 100000;
  let pages = 0;
  let truncated = false;

  for (const flag of [PINNED_FLAG, HISTORY_FLAG]) {
    let cursor: string | null = null;
    for (let page = 1; page <= MAX_LIST_PAGES; page += 1) {
      reqid += 100000;
      const request = buildBatchRequest(
        context,
        LIST_RPCID,
        [100, cursor, [flag, null, 1]],
        reqid,
        options.signal,
      );
      const response = await executor.fetch(request);
      pages += 1;
      const snapshot = parseListSnapshot(parseFrames(response.body));

      const pageItems: ListedConversation[] = [];
      for (const raw of snapshot.items) {
        const cid = trim(nested(raw, [0], ""));
        if (!cid || seenIds.has(cid)) continue;
        seenIds.add(cid);
        const item: ListedConversation = {
          cid,
          title: trim(nested(raw, [1], "")) || null,
          updatedAt: timestampFromProto(nested(raw, [5], null)),
          pinned: flag === PINNED_FLAG,
        };
        pageItems.push(item);
        items.push(item);
      }

      if (flag === HISTORY_FLAG && pageReachedWatermark(pageItems, options.maxUpdatedAt)) {
        truncated = true;
        break;
      }
      if (!snapshot.cursor || snapshot.items.length === 0) break;
      cursor = snapshot.cursor;
    }
  }

  return { items, pages, truncated };
}
