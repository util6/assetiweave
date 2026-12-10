import type { RequestExecutor, SiteRequest, SiteResponse } from "@/drivers/types";

export function htmlForSlot(slot: number, email: string | null, token = `tok-${slot}`): string {
  const wiz: Record<string, string> = {
    SNlM0e: token,
    FdrFJe: `sid-${slot}`,
    cfb2h: `bl-${slot}`,
    eptZe: "/_/BardChatUi",
    TuX5cc: "zh-CN",
  };
  if (email) wiz.oPEP7c = email;
  const label = `Google Account: User ${slot} (${email ?? "none"})`;
  const avatar = `https://lh3.googleusercontent.com/a/avatar${slot}`;
  return [
    "<html><head><script>window.WIZ_global_data = ",
    JSON.stringify(wiz),
    `;</script></head><body><div aria-label="${label}"></div>`,
    `<img src="${avatar}"></body></html>`,
  ].join("");
}

export type RecordingExecutor = RequestExecutor & { calls: SiteRequest[] };

export function recordingExecutor(
  handler: (request: SiteRequest) => SiteResponse | Promise<SiteResponse>,
): RecordingExecutor {
  const calls: SiteRequest[] = [];
  return {
    kind: "background",
    calls,
    async fetch(request) {
      calls.push(request);
      return handler(request);
    },
  };
}

export function ok(request: SiteRequest, body: string): SiteResponse {
  return { status: 200, url: request.url, body };
}

export function slotOf(url: string): number {
  return Number(new URL(url).pathname.slice(3, 4));
}
