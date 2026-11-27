/**
 * @file http.cjs — Gemini Web L1 纯 HTTP 直连协议（上下文提取 + batchexecute）。
 */
"use strict";

const {
  AuthRequiredError,
  classifyGeminiResponse,
  extractAppContextFromHtml,
  nested,
  originOf,
  parseDetailSnapshot,
  parseFrames,
  parseListSnapshot,
  parseSetCookieHeaders,
  resolveUserAgent,
  text,
  timestampFromProto,
} = require("./site.cjs");

const MAX_REDIRECTS = 3;
const MAX_LIST_PAGES = 20;

function baseHeaders(userAgent, cookieHeader, extra = {}) {
  const headers = {
    "User-Agent": userAgent,
    ...extra,
  };
  if (cookieHeader) {
    headers.Cookie = cookieHeader;
  }
  return headers;
}

async function fetchAppContextHttp({ sdk, baseUrl, credentials }) {
  const userAgent = resolveUserAgent(credentials);
  let cookies = Array.isArray(credentials && credentials.cookies) ? [...credentials.cookies] : [];
  let currentUrl = baseUrl;

  for (let hop = 0; hop <= MAX_REDIRECTS; hop += 1) {
    const cookieHeader = sdk.toCookieHeader(cookies, currentUrl);
    const response = await fetch(currentUrl, {
      method: "GET",
      redirect: "manual",
      headers: baseHeaders(userAgent, cookieHeader, {
        Accept: "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
      }),
    });

    const setCookies = parseSetCookieHeaders(response.headers, "gemini.google.com");
    if (setCookies.length > 0) {
      cookies = sdk.mergeCookies(cookies, setCookies, "gemini.google.com");
    }

    if (response.status >= 300 && response.status < 400) {
      const location = response.headers.get("location") || "";
      const outcome = classifyGeminiResponse({
        status: response.status,
        url: currentUrl,
        location,
      });
      if (outcome.kind !== "ok") {
        throw new AuthRequiredError(outcome.reason, outcome.message, baseUrl);
      }
      if (!location || hop === MAX_REDIRECTS) {
        throw new AuthRequiredError("login_required", "Gemini app redirect failed without session", baseUrl);
      }
      currentUrl = new URL(location, currentUrl).toString();
      continue;
    }

    const html = await response.text();
    const outcome = classifyGeminiResponse({
      status: response.status,
      url: response.url || currentUrl,
      body: html,
    });
    if (outcome.kind !== "ok") {
      throw new AuthRequiredError(outcome.reason, outcome.message, baseUrl);
    }
    if (response.status < 200 || response.status >= 300) {
      throw new Error(`Gemini app request failed with status ${response.status}`);
    }

    const ctx = extractAppContextFromHtml(html);
    if (!ctx.token) {
      throw new AuthRequiredError(
        "login_required",
        "Gemini CSRF token SNlM0e was not found; rotating cookie may require refresh",
        baseUrl
      );
    }

    return {
      ctx,
      identity: ctx.identity,
      cookies,
    };
  }

  throw new AuthRequiredError("login_required", "Gemini app redirect limit exceeded", baseUrl);
}

async function batchHttp({ sdk, baseUrl, ctx, state, rpcid, payload }) {
  state.reqid += 100000;
  const origin = originOf(baseUrl);
  const endpointBase = ctx.endpointBase || "/_/BardChatUi";
  const endpointPath = endpointBase.endsWith("/")
    ? `${endpointBase}data/batchexecute`
    : `${endpointBase}/data/batchexecute`;

  const params = new URLSearchParams({
    rpcids: rpcid,
    hl: "en",
    _reqid: String(state.reqid),
    rt: "c",
    "source-path": "/app",
  });
  if (ctx.bl) params.set("bl", ctx.bl);
  if (ctx.sid) params.set("f.sid", ctx.sid);

  const url = `${new URL(endpointPath, origin).toString()}?${params.toString()}`;
  const body = new URLSearchParams({
    at: ctx.token,
    "f.req": JSON.stringify([[[rpcid, JSON.stringify(payload), null, "generic"]]]),
  });

  const cookieHeader = sdk.toCookieHeader(state.cookies, url);
  const response = await fetch(url, {
    method: "POST",
    redirect: "manual",
    headers: baseHeaders(state.userAgent, cookieHeader, {
      Origin: origin,
      Referer: `${origin}/`,
      "Content-Type": "application/x-www-form-urlencoded;charset=utf-8",
      "X-Same-Domain": "1",
      "x-goog-ext-525001261-jspb": "[1,null,null,null,null,null,null,null,[4]]",
      "x-goog-ext-73010989-jspb": "[0]",
    }),
    body,
  });

  const setCookies = parseSetCookieHeaders(response.headers, "gemini.google.com");
  if (setCookies.length > 0) {
    state.cookies = sdk.mergeCookies(state.cookies, setCookies, "gemini.google.com");
  }

  const location = response.headers.get("location") || "";
  const responseBody = await response.text();
  const outcome = classifyGeminiResponse({
    status: response.status,
    url,
    location,
    body: responseBody,
  });
  if (outcome.kind !== "ok") {
    throw new AuthRequiredError(outcome.reason, outcome.message, baseUrl);
  }
  if (response.status < 200 || response.status >= 300) {
    throw new Error(`Gemini batchexecute ${rpcid} failed with status ${response.status}`);
  }

  return parseFrames(responseBody);
}

async function listConversationsHttp({ sdk, baseUrl, ctx, state }) {
  const items = [];
  const seenIds = new Set();

  for (const flag of [1, 0]) {
    let cursor = null;
    for (let page = 1; page <= MAX_LIST_PAGES; page += 1) {
      const frames = await batchHttp({
        sdk,
        baseUrl,
        ctx,
        state,
        rpcid: "MaZiqc",
        payload: [100, cursor, [flag, null, 1]],
      });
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

async function fetchConversationHttp({ sdk, baseUrl, ctx, state, cid }) {
  const frames = await batchHttp({
    sdk,
    baseUrl,
    ctx,
    state,
    rpcid: "hNvQHb",
    payload: [cid, 1000, null, 1, [1], [4], null, 1],
  });
  return parseDetailSnapshot(frames);
}

module.exports = {
  fetchAppContextHttp,
  listConversationsHttp,
  fetchConversationHttp,
};
