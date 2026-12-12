/**
 * @file batchexecute.ts — Gemini `BardChatUi/data/batchexecute` 线协议（槽位强绑定）。
 *
 * 所有请求的路由前缀（`/u/<n>/_/BardChatUi/data/batchexecute`）、`source-path`（`/u/<n>/app`）、
 * `Referer` 与 `at` 令牌都来自同一份已校验的槽位上下文，杜绝默认账号漂移引起的跨账号串写。
 */

import { GEMINI_ORIGIN, slotAppBase, type SlotContext } from "@/drivers/gemini-web/site";
import type { SiteRequest } from "@/drivers/types";

export type JsonValue = unknown;

function trimText(value: unknown): string {
  return typeof value === "string" ? value.trim() : "";
}

function nested(value: unknown, path: number[], fallback: unknown = undefined): unknown {
  let current: unknown = value;
  for (const key of path) {
    if (!Array.isArray(current) || key < 0 || key >= current.length) return fallback;
    current = current[key];
  }
  return current === null || current === undefined ? fallback : current;
}

/** 槽位上下文必须已绑定槽位序号，否则拒绝构造任何 batchexecute 请求。 */
function assertBoundSlot(context: SlotContext): number {
  if (typeof context.slot !== "number" || !Number.isInteger(context.slot) || context.slot < 0) {
    throw new Error("Gemini batchexecute requires a slot-bound context; refusing default route");
  }
  return context.slot;
}

export function buildBatchRequest(
  context: SlotContext,
  rpcid: string,
  payload: unknown,
  reqid: number,
  signal?: AbortSignal,
): SiteRequest {
  const slot = assertBoundSlot(context);
  const endpointBase = context.endpointBase.endsWith("/")
    ? context.endpointBase.slice(0, -1)
    : context.endpointBase;
  const path = `/u/${slot}${endpointBase}/data/batchexecute`;

  const params = new URLSearchParams({
    rpcids: rpcid,
    hl: context.language,
    _reqid: String(reqid),
    rt: "c",
    "source-path": `/u/${slot}/app`,
  });
  if (context.bl) params.set("bl", context.bl);
  if (context.sid) params.set("f.sid", context.sid);

  const body = new URLSearchParams({
    at: context.token,
    "f.req": JSON.stringify([[[rpcid, JSON.stringify(payload), null, "generic"]]]),
  });

  return {
    url: `${GEMINI_ORIGIN}${path}?${params.toString()}`,
    method: "POST",
    headers: {
      Origin: GEMINI_ORIGIN,
      Referer: slotAppBase(slot),
      "Content-Type": "application/x-www-form-urlencoded;charset=utf-8",
      "X-Same-Domain": "1",
      "x-goog-ext-525001261-jspb": "[1,null,null,null,null,null,null,null,[4]]",
      "x-goog-ext-73010989-jspb": "[0]",
    },
    body: body.toString(),
    signal,
  };
}

/** 剥 `)]}'` 前缀并按行解析 JSON 帧，跳过纯数字长度行。 */
export function parseFrames(body: string): unknown[] {
  if (typeof body !== "string") return [];
  const content = body.startsWith(")]}'") ? body.slice(4) : body;
  const frames: unknown[] = [];
  for (const line of content.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed || /^\d+$/.test(trimmed) || !trimmed.startsWith("[")) continue;
    try {
      const parsed = JSON.parse(trimmed);
      if (Array.isArray(parsed)) frames.push(...parsed);
      else frames.push(parsed);
    } catch {
      // 忽略尾部残帧。
    }
  }
  return frames;
}

export interface ListSnapshot {
  cursor: string | null;
  items: unknown[][];
}

export function parseListSnapshot(frames: unknown[]): ListSnapshot {
  for (const frame of Array.isArray(frames) ? frames : []) {
    const bodyString = nested(frame, [2], null);
    if (typeof bodyString !== "string") continue;
    try {
      const body = JSON.parse(bodyString);
      const items = nested(body, [2], []);
      if (Array.isArray(items)) {
        return {
          cursor: typeof body[1] === "string" ? body[1] : null,
          items: items as unknown[][],
        };
      }
    } catch {
      // 尝试下一帧。
    }
  }
  return { cursor: null, items: [] };
}

export function parseDetailSnapshot(frames: unknown[]): unknown {
  for (const frame of Array.isArray(frames) ? frames : []) {
    const bodyString = nested(frame, [2], null);
    if (typeof bodyString !== "string") continue;
    try {
      return JSON.parse(bodyString);
    } catch {
      // 尝试下一帧。
    }
  }
  return null;
}

export { nested, trimText };
