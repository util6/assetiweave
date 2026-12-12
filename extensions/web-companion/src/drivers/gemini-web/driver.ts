/**
 * @file driver.ts — `gemini-web` 多账号增量站点驱动（`SiteDriver` 实现）。
 *
 * 槽位强绑定防串号：每次同步前重新探测并校验「该邮箱当前由哪个槽位提供」，
 * 若槽位顺序漂移则重新绑定到真实槽位；若该邮箱在任何槽位都不再出现则 fail-closed。
 */

import { buildBatchRequest, parseDetailSnapshot, parseFrames } from "@/drivers/gemini-web/batchexecute";
import { listConversations, type ListedConversation } from "@/drivers/gemini-web/list";
import { parseDetailBody, type NormalizedTurn } from "@/drivers/gemini-web/normalize";
import {
  discoverSlotContexts,
  slotAppBase,
  type SlotContext,
} from "@/drivers/gemini-web/site";
import {
  createMemorySkipCache,
  type EmptyDraftSkipCache,
} from "@/drivers/gemini-web/skip-cache";
import type {
  AccountCursor,
  AccountSyncResult,
  DiscoveredAccount,
  RequestExecutor,
  SiteDriver,
} from "@/drivers/types";

export const GEMINI_WEB_SITE_ID = "gemini-web";
const DETAIL_RPCID = "hNvQHb";

export interface NormalizedWebSession {
  external_id: string;
  title: string | null;
  project_path: string | null;
  started_at: string | null;
  updated_at: string | null;
  source_locator: string;
  source_fingerprint: string;
  turns: NormalizedTurn[];
}

export interface GeminiWebDriverOptions {
  executor: RequestExecutor;
  skipCache?: EmptyDraftSkipCache;
  startReqid?: number;
}

interface AccountHandle {
  slot: number;
}

async function sha256Hex(input: string): Promise<string> {
  const bytes = new TextEncoder().encode(input);
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  return [...new Uint8Array(digest)].map((byte) => byte.toString(16).padStart(2, "0")).join("");
}

function maxUpdatedAt(values: Array<string | null>): string | null {
  let latest: string | null = null;
  for (const value of values) {
    if (typeof value === "string" && value && (!latest || value > latest)) latest = value;
  }
  return latest;
}

function emptyResult(account: DiscoveredAccount, errorCode: string | null, message: string | null): AccountSyncResult {
  return {
    account,
    sessions: [],
    cursor: null,
    listed_sessions: 0,
    changed_sessions: 0,
    skipped_sessions: 0,
    error_code: errorCode,
    error_message: message,
  };
}

/** 重新探测并锁定该邮箱当前真实槽位；找不到则返回 `null`（调用方 fail-closed）。 */
async function rebindSlot(
  executor: RequestExecutor,
  email: string,
  signal?: AbortSignal,
): Promise<SlotContext | null> {
  const contexts = await discoverSlotContexts(executor, signal);
  return contexts.find((context) => context.email === email) ?? null;
}

export function createGeminiWebDriver(options: GeminiWebDriverOptions): SiteDriver {
  const skipCache = options.skipCache ?? createMemorySkipCache();
  let reqid = options.startReqid ?? 100000;

  return {
    siteId: GEMINI_WEB_SITE_ID,

    async discoverAccounts(signal?: AbortSignal): Promise<DiscoveredAccount[]> {
      const contexts = await discoverSlotContexts(options.executor, signal);
      return contexts.map((context) => ({
        site_id: GEMINI_WEB_SITE_ID,
        account_identifier: context.email,
        display_name: context.displayName,
        avatar_url: context.avatarUrl,
        handle: { slot: context.slot ?? 0 } satisfies AccountHandle,
      }));
    },

    async syncAccountIncremental(
      account: DiscoveredAccount,
      cursor: AccountCursor | null,
      signal?: AbortSignal,
    ): Promise<AccountSyncResult> {
      const email = account.account_identifier.toLowerCase();
      const context = await rebindSlot(options.executor, email, signal);
      if (!context || context.slot === null) {
        return emptyResult(
          account,
          "account_slot_unavailable",
          `No Gemini slot currently serves ${email}; refusing to fall back to the default account.`,
        );
      }

      await skipCache.load();
      const watermark = typeof cursor?.max_updated_at === "string" ? cursor.max_updated_at : null;
      const listed = await listConversations(context, options.executor, {
        maxUpdatedAt: watermark,
        signal,
        startReqid: reqid,
      });
      reqid += 100000 * (listed.pages + 1);

      const sessions: NormalizedWebSession[] = [];
      let changed = 0;
      let skipped = 0;
      const syncedUpdatedAt: Array<string | null> = [];

      for (const item of listed.items) {
        if (watermark && item.updatedAt !== null && item.updatedAt <= watermark) {
          skipped += 1;
          continue;
        }
        if (skipCache.has(item.cid, item.updatedAt)) {
          skipped += 1;
          continue;
        }
        reqid += 100000;
        const request = buildBatchRequest(
          context,
          DETAIL_RPCID,
          [item.cid, 1000, null, 1, [1], [4], null, 1],
          reqid,
          signal,
        );
        const response = await options.executor.fetch(request);
        const detail = parseDetailSnapshot(parseFrames(response.body));
        const turns = parseDetailBody(item.cid, detail);
        if (turns.length === 0) {
          skipCache.add(item.cid, item.updatedAt);
          skipped += 1;
          continue;
        }
        sessions.push(await buildSession(context, item, turns));
        syncedUpdatedAt.push(item.updatedAt);
        changed += 1;
      }

      const advanced = maxUpdatedAt(syncedUpdatedAt);
      const nextWatermark =
        advanced && (!watermark || advanced > watermark) ? advanced : watermark;

      return {
        account,
        sessions,
        cursor: { max_updated_at: nextWatermark },
        listed_sessions: listed.items.length,
        changed_sessions: changed,
        skipped_sessions: skipped,
        error_code: null,
        error_message: null,
      };
    },
  };
}

async function buildSession(
  context: SlotContext,
  item: ListedConversation,
  turns: NormalizedTurn[],
): Promise<NormalizedWebSession> {
  const slot = context.slot ?? 0;
  return {
    external_id: item.cid,
    title: item.title,
    project_path: null,
    started_at: null,
    updated_at: item.updatedAt,
    source_locator: `${slotAppBase(slot)}/${encodeURIComponent(item.cid)}`,
    source_fingerprint: await sha256Hex(
      JSON.stringify({ cid: item.cid, updatedAt: item.updatedAt, turns }),
    ),
    turns,
  };
}
