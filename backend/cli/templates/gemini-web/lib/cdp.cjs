/**
 * @file cdp.cjs — Gemini Web L2 无头与 L3 接管 CDP 页面上下文协议。
 */
"use strict";

const {
  AuthRequiredError,
  classifyGeminiResponse,
  filterSiteCookies,
  nested,
  originOf,
  parseDetailSnapshot,
  parseFrames,
  parseListSnapshot,
  text,
  timestampFromProto,
} = require("./site.cjs");

const PAGE_READY_TIMEOUT_MS = 30_000;
const HEADLESS_WIZ_TIMEOUT_MS = 6_000;
const INTERACTIVE_TIMEOUT_MS = 170_000;
const INTERACTIVE_POLL_MS = 1_000;
const MAX_LIST_PAGES = 20;

async function openPageSession({ sdk, cdpEndpoint, baseUrl, credentials }) {
  const { client, target } = await sdk.connectCdp(cdpEndpoint, {
    urlPattern: /gemini\.google\.com/,
  });
  await client.send("Page.enable");
  await client.send("Runtime.enable");

  const cookies = credentials && Array.isArray(credentials.cookies) ? credentials.cookies : [];
  if (cookies.length > 0) {
    await sdk.injectCookiesIntoCdp(client, cookies, baseUrl);
  }

  const origin = originOf(baseUrl);
  const current = String((target && target.url) || "");
  if (!current.startsWith(origin)) {
    await client.send("Page.navigate", { url: baseUrl });
  }

  await sdk.waitForCondition(
    async () => (await sdk.evaluateInPage(client, "/*AIW:ready*/ document.readyState")) === "complete",
    { timeoutMs: PAGE_READY_TIMEOUT_MS, intervalMs: 250 }
  );

  return client;
}

async function probePageState(client, sdk) {
  const value = await sdk.evaluateInPage(
    client,
    `/*AIW:gemini-probe*/(() => {
      const wiz = window.WIZ_global_data || {};
      const accountEl = document.querySelector(
        'a[aria-label*="Google Account"], a[aria-label*="Google 账号"], a[aria-label*="Google 帳戶"], button[aria-label*="Google Account"], button[aria-label*="Google 账号"]'
      );
      const avatarEl =
        (accountEl && accountEl.querySelector("img")) ||
        document.querySelector('img.gb_q, img[src*="lh3.googleusercontent.com/a/"], img[src*="lh3.googleusercontent.com/ogw/"]');
      return {
        href: location.href,
        title: document.title || "",
        textBody: document.body ? String(document.body.innerText || "").slice(0, 1200) : "",
        wiz: {
          SNlM0e: typeof wiz.SNlM0e === "string" ? wiz.SNlM0e.trim() : "",
          FdrFJe: typeof wiz.FdrFJe === "string" ? wiz.FdrFJe.trim() : "",
          cfb2h: typeof wiz.cfb2h === "string" ? wiz.cfb2h.trim() : "",
          eptZe: typeof wiz.eptZe === "string" ? wiz.eptZe.trim() : "",
          oPEP7c: typeof wiz.oPEP7c === "string" ? wiz.oPEP7c.trim() : "",
        },
        ariaLabel: accountEl ? String(accountEl.getAttribute("aria-label") || "") : "",
        avatarUrl: avatarEl ? String(avatarEl.getAttribute("src") || "") : "",
      };
    })()`
  );
  return (
    value || {
      href: "",
      title: "",
      textBody: "",
      wiz: { SNlM0e: "", FdrFJe: "", cfb2h: "", eptZe: "", oPEP7c: "" },
      ariaLabel: "",
      avatarUrl: "",
    }
  );
}

function buildIdentityFromPageState(state) {
  let email = text(state.wiz && state.wiz.oPEP7c) || null;
  let displayName = null;

  const aria = text(state.ariaLabel);
  if (aria) {
    const match = aria.match(
      /^(?:Google Account|Google 账号|Google 帳戶)[:：\s]+([^\n(]+?)(?:\s*\(([^)]+@[^)]+)\))?$/i
    );
    if (match) {
      displayName = text(match[1]) || null;
      if (!email && match[2]) email = text(match[2]) || null;
    }
  }

  if (!displayName && email) {
    displayName = email.split("@")[0];
  }

  return {
    account_identifier: email,
    display_name: displayName,
    avatar_url: text(state.avatarUrl) || null,
    expires_at: null,
  };
}

function hasSessionCookie(cookies) {
  return (Array.isArray(cookies) ? cookies : []).some((cookie) =>
    ["__Secure-1PSID", "SAPISID", "SSID", "SID"].includes(cookie && cookie.name)
  );
}

async function waitForAuthenticatedPage(client, sdk, baseUrl, timeoutMs = INTERACTIVE_TIMEOUT_MS) {
  return sdk.waitForCondition(
    async () => {
      const state = await probePageState(client, sdk);
      const outcome = classifyGeminiResponse({
        url: state.href,
        title: state.title,
        textBody: state.textBody,
      });
      if (outcome.kind !== "ok") return null;
      if (!state.href.includes("gemini.google.com")) return null;
      if (!state.wiz || !state.wiz.SNlM0e) return null;
      const cookies = await collectCredentials(sdk, client, baseUrl);
      if (!hasSessionCookie(cookies) && !state.wiz.oPEP7c) return null;
      return { state, cookies };
    },
    { timeoutMs, intervalMs: INTERACTIVE_POLL_MS }
  );
}

async function probeAuthenticatedContext(client, sdk, baseUrl, mode) {
  if (mode === "interactive") {
    const { state, cookies } = await waitForAuthenticatedPage(client, sdk, baseUrl);
    return {
      config: {
        token: state.wiz.SNlM0e,
        sid: state.wiz.FdrFJe || null,
        bl: state.wiz.cfb2h || null,
        endpointBase: state.wiz.eptZe || "/_/BardChatUi",
      },
      identity: buildIdentityFromPageState(state),
      cookies,
    };
  }

  const deadline = Date.now() + HEADLESS_WIZ_TIMEOUT_MS;
  let lastState = await probePageState(client, sdk);
  while (Date.now() < deadline) {
    const outcome = classifyGeminiResponse({
      url: lastState.href,
      title: lastState.title,
      textBody: lastState.textBody,
    });
    if (outcome.kind !== "ok") {
      throw new AuthRequiredError(outcome.reason, outcome.message, baseUrl);
    }
    if (lastState.wiz && lastState.wiz.SNlM0e) {
      break;
    }
    await sdk.sleep(250);
    lastState = await probePageState(client, sdk);
  }

  const finalOutcome = classifyGeminiResponse({
    url: lastState.href,
    title: lastState.title,
    textBody: lastState.textBody,
  });
  if (finalOutcome.kind !== "ok") {
    throw new AuthRequiredError(finalOutcome.reason, finalOutcome.message, baseUrl);
  }
  if (!lastState.wiz || !lastState.wiz.SNlM0e) {
    throw new AuthRequiredError(
      "login_required",
      "Gemini headless page did not expose WIZ_global_data.SNlM0e",
      baseUrl
    );
  }

  const cookies = await collectCredentials(sdk, client, baseUrl);
  return {
    config: {
      token: lastState.wiz.SNlM0e,
      sid: lastState.wiz.FdrFJe || null,
      bl: lastState.wiz.cfb2h || null,
      endpointBase: lastState.wiz.eptZe || "/_/BardChatUi",
    },
    identity: buildIdentityFromPageState(lastState),
    cookies,
  };
}

async function collectCredentials(sdk, client) {
  const all = await sdk.collectCookiesFromCdp(client, "gemini.google.com");
  return filterSiteCookies(all);
}

async function batchInPage(client, sdk, config, state, rpcid, payload) {
  state.reqid += 100000;
  const result = await sdk.evaluateInPage(
    client,
    `/*AIW:gemini-batch*/(async (cfg, rpcid, payload, reqid) => {
      const base = cfg.endpointBase && cfg.endpointBase.trim() ? cfg.endpointBase.trim() : "/_/BardChatUi";
      const path = base.endsWith("/") ? base + "data/batchexecute" : base + "/data/batchexecute";
      const url = new URL(path, location.origin);
      url.searchParams.set("rpcids", rpcid);
      url.searchParams.set("hl", document.documentElement.lang || navigator.language || "en");
      url.searchParams.set("_reqid", String(reqid));
      url.searchParams.set("rt", "c");
      url.searchParams.set("source-path", location.pathname || "/app");
      if (cfg.bl) url.searchParams.set("bl", cfg.bl);
      if (cfg.sid) url.searchParams.set("f.sid", cfg.sid);
      const body = new URLSearchParams({
        at: cfg.token,
        "f.req": JSON.stringify([[[rpcid, JSON.stringify(payload), null, "generic"]]])
      });
      const response = await fetch(url.toString(), {
        method: "POST",
        credentials: "same-origin",
        headers: {
          "Content-Type": "application/x-www-form-urlencoded;charset=UTF-8",
          "X-Same-Domain": "1"
        },
        body
      });
      const text = await response.text();
      return { status: response.status, url: response.url || url.toString(), body: text };
    })(${JSON.stringify(config)}, ${JSON.stringify(rpcid)}, ${JSON.stringify(payload)}, ${state.reqid})`
  );

  const outcome = classifyGeminiResponse({
    status: result && result.status,
    url: (result && result.url) || "",
    body: (result && result.body) || "",
  });
  if (outcome.kind !== "ok") {
    throw new AuthRequiredError(outcome.reason, outcome.message);
  }
  if (!result || result.status < 200 || result.status >= 300) {
    throw new Error(`Gemini browser batchexecute ${rpcid} failed with status ${result && result.status}`);
  }
  return parseFrames(result.body);
}

async function listConversationsInPage(client, sdk, config, state) {
  const items = [];
  const seenIds = new Set();

  for (const flag of [1, 0]) {
    let cursor = null;
    for (let page = 1; page <= MAX_LIST_PAGES; page += 1) {
      const frames = await batchInPage(client, sdk, config, state, "MaZiqc", [100, cursor, [flag, null, 1]]);
      const parsed = parseListSnapshot(frames);
      for (const raw of parsed.items) {
        const cid = text(nested(raw, [0], ""));
        if (!cid || seenIds.has(cid)) continue;
        seenIds.add(cid);
        items.push({
          cid,
          title: text(nested(raw, [1], "")) || null,
          updatedAt: timestampFromProto(nested(raw, [5], null)),
        });
      }
      if (!parsed.cursor || parsed.items.length === 0) break;
      cursor = parsed.cursor;
    }
  }

  return { items };
}

async function fetchConversationInPage(client, sdk, config, state, cid) {
  const frames = await batchInPage(client, sdk, config, state, "hNvQHb", [
    cid,
    1000,
    null,
    1,
    [1],
    [4],
    null,
    1,
  ]);
  return parseDetailSnapshot(frames);
}

module.exports = {
  openPageSession,
  probeAuthenticatedContext,
  collectCredentials,
  listConversationsInPage,
  fetchConversationInPage,
};
