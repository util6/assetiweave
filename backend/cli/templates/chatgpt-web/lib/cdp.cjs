/**
 * @file cdp.cjs — 基于共享 SDK 的 CDP 页面上下文抓取（L2 headless / L3 interactive）。
 *
 * 插件不自行拉起浏览器、不扫描端口、不依赖固定 9222；只消费 Rust 控制面注入的
 * `cdp_endpoint` 与隔离 Profile，因此站点逻辑可随插件热更新。
 */
"use strict";

const { filterSiteCookies } = require("./site.cjs");

const PAGE_READY_TIMEOUT_MS = 30_000;
const INTERACTIVE_TIMEOUT_MS = 170_000;
const INTERACTIVE_POLL_MS = 1_000;

async function openPageSession({ sdk, cdpEndpoint, baseUrl, credentials }) {
  const { client, target } = await sdk.connectCdp(cdpEndpoint);
  await client.send("Page.enable");
  const cookies = credentials && Array.isArray(credentials.cookies) ? credentials.cookies : [];
  if (cookies.length > 0) {
    await sdk.injectCookiesIntoCdp(client, cookies, `${baseUrl}/`);
  }
  const current = String((target && target.url) || "");
  if (!/^https?:/i.test(current)) {
    await client.send("Page.navigate", { url: `${baseUrl}/` });
  }
  await sdk.waitForCondition(
    async () => {
      try {
        return (await sdk.evaluateInPage(client, "/*AIW:ready*/ document.readyState")) === "complete";
      } catch {
        return false;
      }
    },
    { timeoutMs: PAGE_READY_TIMEOUT_MS, intervalMs: 250 }
  );
  return client;
}

async function probePage(client, sdk) {
  const value = await sdk.evaluateInPage(
    client,
    `/*AIW:page*/(() => ({
      href: location.href,
      title: document.title || "",
      text: document.body ? String(document.body.innerText || "").slice(0, 600) : ""
    }))()`
  );
  return value || { href: "", title: "", text: "" };
}

async function probeSessionInPage(client, sdk) {
  const value = await sdk.evaluateInPage(
    client,
    `/*AIW:session*/(async () => {
      try {
        const response = await fetch("/api/auth/session", {
          credentials: "include",
          headers: { "Accept": "application/json" }
        });
        const body = await response.text();
        let json = null;
        try { json = JSON.parse(body); } catch {}
        const headers = {};
        response.headers.forEach((headerValue, headerName) => {
          headers[headerName] = headerValue;
        });
        return { status: response.status, headers, body, json };
      } catch (error) {
        return { status: 0, headers: {}, body: "", json: null, error: String(error && error.message || error) };
      }
    })()`
  );
  return value || { status: 0, headers: {}, body: "", json: null };
}

async function waitForSessionInPage(client, sdk, timeoutMs = INTERACTIVE_TIMEOUT_MS) {
  let lastProbe = null;
  return sdk.waitForCondition(
    async () => {
      try {
        lastProbe = await probeSessionInPage(client, sdk);
      } catch {
        return null;
      }
      const { classifySessionResponse } = require("./site.cjs");
      const outcome = classifySessionResponse(
        lastProbe.status,
        lastProbe.headers,
        lastProbe.body,
        lastProbe.json
      );
      return outcome.kind === "ok" ? lastProbe : null;
    },
    { timeoutMs, intervalMs: INTERACTIVE_POLL_MS }
  ).catch((error) => {
    error.lastProbe = lastProbe;
    throw error;
  });
}

async function listConversationsInPage(client, sdk, accessToken, onPage) {
  const token = typeof accessToken === "string" ? accessToken : "";
  const value = await sdk.evaluateInPage(
    client,
    `/*AIW:list*/(async (token) => {
      const limit = 100;
      const maxPages = 200;
      const headers = { "Accept": "application/json" };
      if (token) headers["Authorization"] = "Bearer " + token;
      const items = [];
      const seen = new Set();
      let total = null;
      for (let page = 1, offset = 0; page <= maxPages; page += 1, offset += limit) {
        const url = "/backend-api/conversations?offset=" + offset + "&limit=" + limit + "&order=updated";
        const response = await fetch(url, { credentials: "include", headers });
        const body = await response.text();
        if (response.status < 200 || response.status >= 300) {
          return { error_status: response.status, error_body: body.slice(0, 600) };
        }
        let json = null;
        try { json = JSON.parse(body); } catch {}
        const pageItems = json && Array.isArray(json.items)
          ? json.items
          : json && json.data && Array.isArray(json.data.items)
            ? json.data.items
            : json && Array.isArray(json.conversations)
              ? json.conversations
              : [];
        for (const item of pageItems) {
          const id = item && typeof item.id === "string" ? item.id.trim() : "";
          if (!id || seen.has(id)) continue;
          seen.add(id);
          items.push(item);
        }
        const candidateTotal = json && typeof json.total === "number"
          ? json.total
          : json && json.data && typeof json.data.total === "number"
            ? json.data.total
            : null;
        if (candidateTotal !== null) total = candidateTotal;
        if (pageItems.length < limit) break;
        if (typeof total === "number" && items.length >= total) break;
      }
      return { items, total };
    })(${JSON.stringify(token)})`
  );
  if (value && value.error_status) {
    const { AuthRequiredError, classifySessionResponse } = require("./site.cjs");
    const outcome = classifySessionResponse(value.error_status, {}, value.error_body, null);
    if (outcome.kind === "challenge" || outcome.kind === "login_required") {
      throw new AuthRequiredError(outcome.kind, outcome.message);
    }
    throw new Error(`conversation list failed with status ${value.error_status}`);
  }
  if (onPage) onPage({ items: (value && value.items ? value.items : []).length });
  return { items: (value && value.items) || [], total: (value && value.total) ?? null };
}

async function fetchConversationInPage(client, sdk, sessionId, accessToken) {
  const token = typeof accessToken === "string" ? accessToken : "";
  const value = await sdk.evaluateInPage(
    client,
    `/*AIW:detail:${String(sessionId).replace(/\*\//g, "")}*/(async (payload) => {
      const headers = { "Accept": "application/json" };
      if (payload.token) headers["Authorization"] = "Bearer " + payload.token;
      const response = await fetch("/backend-api/conversation/" + encodeURIComponent(payload.id), {
        credentials: "include",
        headers
      });
      const body = await response.text();
      let json = null;
      try { json = JSON.parse(body); } catch {}
      return { status: response.status, body: body.slice(0, 2000), json };
    })(${JSON.stringify({ id: sessionId, token })})`
  );
  if (value && value.status >= 200 && value.status < 300) {
    return value.json;
  }
  const { AuthRequiredError, classifySessionResponse } = require("./site.cjs");
  const outcome = classifySessionResponse(
    (value && value.status) || 0,
    {},
    (value && value.body) || "",
    null
  );
  if (outcome.kind === "challenge" || outcome.kind === "login_required") {
    throw new AuthRequiredError(outcome.kind, outcome.message);
  }
  throw new Error(
    `conversation ${sessionId} failed with status ${(value && value.status) || 0}`
  );
}

async function collectCredentials(sdk, client, baseUrl) {
  const cookies = await sdk.collectCookiesFromCdp(client, `${baseUrl}/`);
  return filterSiteCookies(cookies, baseUrl);
}

module.exports = {
  openPageSession,
  probePage,
  probeSessionInPage,
  waitForSessionInPage,
  listConversationsInPage,
  fetchConversationInPage,
  collectCredentials,
};
