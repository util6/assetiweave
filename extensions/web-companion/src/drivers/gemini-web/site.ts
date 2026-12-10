/**
 * @file site.ts — Gemini 多槽位（`/u/0..N`）上下文枚举与身份提取。
 *
 * 槽位强绑定原则：每个槽位上下文只由「探测该槽位 URL 得到的 HTML」产出，
 * 后续 batchexecute 的路由前缀、`source-path` 与 `at` 令牌必须复用同一份上下文，
 * 绝不跨槽位复用令牌，也绝不回退到默认账号路由。
 */

import type { RequestExecutor, SiteResponse } from "@/drivers/types";

export const GEMINI_ORIGIN = "https://gemini.google.com";
export const MAX_SLOT = 5;
const DEFAULT_ENDPOINT_BASE = "/_/BardChatUi";
const DEFAULT_LANGUAGE = "en";

export interface SlotContext {
  /** 探测该上下文时使用的槽位序号；`parseSlotContext` 阶段尚未绑定。 */
  slot: number | null;
  token: string;
  sid: string | null;
  bl: string | null;
  endpointBase: string;
  language: string;
  email: string;
  displayName: string | null;
  avatarUrl: string | null;
}

function text(value: unknown): string {
  return typeof value === "string" ? value.trim() : "";
}

function match(source: string, pattern: RegExp): string | null {
  const found = source.match(pattern);
  return found && found[1] ? found[1] : null;
}

function decodeJsonStringLiteral(raw: string | null): string | null {
  if (typeof raw !== "string") return null;
  try {
    return JSON.parse(`"${raw}"`);
  } catch {
    return raw;
  }
}

export function normalizeEmail(value: unknown): string {
  return text(value).toLowerCase();
}

function extractDisplayName(html: string, email: string): string | null {
  const aria = html.match(
    /aria-label=["'](?:Google Account|Google 账号|Google 帳戶)[:：\s]+([^"'\n(]+?)(?:\s*\([^)"']*@[^)"']*\))?["']/i,
  );
  if (aria && text(aria[1])) return text(aria[1]);
  const escaped = email.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const tuple = html.match(new RegExp(`\\[\\s*"([^"\\\\]{1,80})"\\s*,\\s*"${escaped}"`, "i"));
  if (tuple && text(tuple[1])) return text(tuple[1]);
  return email ? email.split("@")[0] : null;
}

function extractAvatarUrl(html: string): string | null {
  const found =
    html.match(/https:\/\/lh3\.googleusercontent\.com\/a\/[A-Za-z0-9_=-]+[^\s"'<>\\]*/i) ||
    html.match(/https:\/\/lh3\.googleusercontent\.com\/ogw\/[A-Za-z0-9_=-]+[^\s"'<>\\]*/i);
  return found ? found[0].replace(/\\u003d/g, "=") : null;
}

/**
 * 从槽位页面 HTML 解析 `WIZ_global_data` 上下文。
 * 缺少 CSRF 令牌（`SNlM0e`）或缺少真实邮箱（`oPEP7c`）时视为未登录槽位，返回 `null`。
 */
export function parseSlotContext(html: string): SlotContext | null {
  const source = typeof html === "string" ? html : "";
  const token = text(decodeJsonStringLiteral(match(source, /"SNlM0e"\s*:\s*"(.*?)"/)));
  if (!token) return null;
  const email = normalizeEmail(
    decodeJsonStringLiteral(match(source, /"oPEP7c"\s*:\s*"(.*?)"/)),
  );
  if (!email) return null;

  return {
    slot: null,
    token,
    sid: text(decodeJsonStringLiteral(match(source, /"FdrFJe"\s*:\s*"(.*?)"/))) || null,
    bl: text(decodeJsonStringLiteral(match(source, /"cfb2h"\s*:\s*"(.*?)"/))) || null,
    endpointBase:
      text(decodeJsonStringLiteral(match(source, /"eptZe"\s*:\s*"(.*?)"/))) || DEFAULT_ENDPOINT_BASE,
    language:
      text(decodeJsonStringLiteral(match(source, /"TuX5cc"\s*:\s*"(.*?)"/))) || DEFAULT_LANGUAGE,
    email,
    displayName: extractDisplayName(source, email),
    avatarUrl: extractAvatarUrl(source),
  };
}

export function slotAppUrl(slot: number): string {
  return `${GEMINI_ORIGIN}/u/${slot}/app`;
}

/** 该槽位的会话定位链接前缀（`source_locator` 使用）。 */
export function slotAppBase(slot: number): string {
  return `${GEMINI_ORIGIN}/u/${slot}/app`;
}

function isUsableSlotResponse(response: SiteResponse): boolean {
  if (response.status < 200 || response.status >= 300) return false;
  try {
    return new URL(response.url).origin === GEMINI_ORIGIN;
  } catch {
    return false;
  }
}

/**
 * 遍历探测 `/u/0..MAX_SLOT`，过滤未登录槽位并按规范化邮箱去重，
 * 每个邮箱锁定到**实际提供该邮箱页面**的槽位序号。
 */
export async function discoverSlotContexts(
  executor: RequestExecutor,
  signal?: AbortSignal,
): Promise<SlotContext[]> {
  const contexts: SlotContext[] = [];
  const seenEmails = new Set<string>();

  for (let slot = 0; slot <= MAX_SLOT; slot += 1) {
    if (signal?.aborted) break;
    const response = await executor.fetch({
      url: slotAppUrl(slot),
      method: "GET",
      headers: { Accept: "text/html,application/xhtml+xml" },
      signal,
    });
    if (!isUsableSlotResponse(response)) continue;
    const parsed = parseSlotContext(response.body);
    if (!parsed || seenEmails.has(parsed.email)) continue;
    seenEmails.add(parsed.email);
    contexts.push({ ...parsed, slot });
  }

  return contexts;
}
