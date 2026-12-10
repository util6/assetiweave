/**
 * @file executor.ts — 请求执行器实现。
 *
 * - `background`：后台 service worker 带凭据同源请求（原生支持）。
 * - `tab`：**预留**的「借用已打开同源标签页执行请求」抽象，供后续强签名站点复用。
 *   预留实现只在存在可用页内传输时工作，**绝不新建或弹出任何浏览器标签页**。
 */

import type { RequestExecutor, SiteRequest, SiteResponse } from "@/drivers/types";
import { ExecutorUnavailableError } from "@/drivers/types";
import type { TabsApi } from "@/shared/browser";

export interface BackgroundExecutorOptions {
  fetchImpl: typeof fetch;
  credentials?: RequestCredentials;
}

/** 后台执行器：同源带凭据请求。 */
export function createBackgroundExecutor(options: BackgroundExecutorOptions): RequestExecutor {
  const credentials = options.credentials ?? "include";
  return {
    kind: "background",
    async fetch(request: SiteRequest): Promise<SiteResponse> {
      const response = await options.fetchImpl(request.url, {
        method: request.method,
        headers: request.headers,
        body: request.body,
        credentials,
        signal: request.signal,
        redirect: "follow",
      });
      return {
        status: response.status,
        url: response.url || request.url,
        body: await response.text(),
      };
    },
  };
}

export interface TabTransport {
  /** 在已存在的同源标签页内执行一次请求；未提供时预留执行器不可用。 */
  execute(tabId: number, request: SiteRequest): Promise<SiteResponse>;
}

export interface TabExecutorOptions {
  tabs: TabsApi;
  transport: TabTransport | null;
}

/**
 * 预留的标签页执行器：只查询**已打开**的同源标签页，从不调用 `tabs.create` / `windows.create`。
 * 未注入页内传输时直接抛 `ExecutorUnavailableError`，由驱动回退到后台执行器。
 */
export function createReservedTabExecutor(options: TabExecutorOptions): RequestExecutor {
  return {
    kind: "tab",
    async fetch(request: SiteRequest): Promise<SiteResponse> {
      if (!options.transport) {
        throw new ExecutorUnavailableError(
          "Tab request transport is reserved for future strong-signature sites and is not wired yet",
        );
      }
      const origin = new URL(request.url).origin;
      const matches = await options.tabs.query({ url: [`${origin}/*`] });
      const tab = matches.find((candidate) => typeof candidate.id === "number");
      if (!tab || typeof tab.id !== "number") {
        throw new ExecutorUnavailableError(
          `No already-open ${origin} tab is available; the companion never opens tabs`,
        );
      }
      return options.transport.execute(tab.id, request);
    },
  };
}
