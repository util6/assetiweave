/**
 * @file http.cjs — ChatGPT Web 凭据快照直连（L1 HTTP）实现。
 *
 * 不依赖浏览器、不写明文探针文件；所有请求只使用调用方传入的凭据快照。
 */
"use strict";

const {
  AuthRequiredError,
  buildHeaders,
  classifySessionResponse,
  extractAccessToken,
  extractIdentity,
  mergeSetCookies,
} = require("./site.cjs");

const DEFAULT_TIMEOUT_MS = 20_000;
const PAGE_LIMIT = 100;
const MAX_PAGES = 200;

async function requestJson(url, headers, timeoutMs = DEFAULT_TIMEOUT_MS) {
  const response = await fetch(url, {
    headers,
    redirect: "manual",
    signal: AbortSignal.timeout(timeoutMs),
  });
  const body = await response.text();
  let json = null;
  try {
    json = JSON.parse(body);
  } catch {
    // Non-JSON bodies are expected for Cloudflare challenges.
  }
  const setCookies =
    typeof response.headers.getSetCookie === "function" ? response.headers.getSetCookie() : [];
  return {
    status: response.status,
    headers: Object.fromEntries(response.headers.entries()),
    body,
    json,
    setCookies,
  };
}

function authErrorFromResponse(response, baseUrl, fallbackMessage) {
  const outcome = classifySessionResponse(
    response.status,
    response.headers,
    response.body,
    response.json
  );
  if (outcome.kind === "challenge" || outcome.kind === "login_required") {
    return new AuthRequiredError(
      outcome.kind,
      outcome.message || fallbackMessage,
      `${baseUrl}/`
    );
  }
  return new Error(fallbackMessage || `request failed with status ${response.status}`);
}

function assertOk(response, baseUrl, action) {
  if (response.status >= 200 && response.status < 300) return;
  throw authErrorFromResponse(response, baseUrl, `${action} failed with status ${response.status}`);
}

function listItemsFromBody(body) {
  if (!body || typeof body !== "object") return [];
  if (Array.isArray(body.items)) return body.items;
  if (body.data && Array.isArray(body.data.items)) return body.data.items;
  if (Array.isArray(body.conversations)) return body.conversations;
  return [];
}

function totalFromBody(body) {
  if (!body || typeof body !== "object") return null;
  if (typeof body.total === "number") return body.total;
  if (body.data && typeof body.data.total === "number") return body.data.total;
  return null;
}

async function readSessionHttp({ sdk, credentials, baseUrl }) {
  const headers = buildHeaders(sdk, credentials, baseUrl, null);
  const response = await requestJson(`${baseUrl}/api/auth/session`, headers);
  const outcome = classifySessionResponse(
    response.status,
    response.headers,
    response.body,
    response.json
  );
  if (outcome.kind !== "ok") {
    throw authErrorFromResponse(response, baseUrl, outcome.message);
  }
  return {
    identity: extractIdentity(response.json),
    accessToken: extractAccessToken(response.json),
    cookies: mergeSetCookies(sdk, credentials, response.setCookies, baseUrl),
  };
}

async function listConversationsHttp({ sdk, credentials, baseUrl, accessToken, onPage, onCookies }) {
  let latestCookies = Array.isArray(credentials?.cookies) ? credentials.cookies : [];
  const items = [];
  const seen = new Set();
  let total = null;
  for (let page = 1, offset = 0; page <= MAX_PAGES; page += 1, offset += PAGE_LIMIT) {
    const headers = buildHeaders(sdk, { ...credentials, cookies: latestCookies }, baseUrl, accessToken);
    const params = new URLSearchParams({
      offset: String(offset),
      limit: String(PAGE_LIMIT),
      order: "updated",
    });
    const response = await requestJson(`${baseUrl}/backend-api/conversations?${params}`, headers);
    assertOk(response, baseUrl, `conversation list page ${page}`);
    if (Array.isArray(response.setCookies) && response.setCookies.length > 0) {
      latestCookies = mergeSetCookies(sdk, { ...credentials, cookies: latestCookies }, response.setCookies, baseUrl);
      if (typeof onCookies === "function") onCookies(latestCookies);
    }
    const pageItems = listItemsFromBody(response.json);
    for (const item of pageItems) {
      const id = item && typeof item.id === "string" ? item.id.trim() : "";
      if (!id || seen.has(id)) continue;
      seen.add(id);
      items.push(item);
    }
    total = totalFromBody(response.json) ?? total;
    if (typeof onPage === "function") onPage({ page, offset, items: items.length, total });
    if (pageItems.length < PAGE_LIMIT) break;
    if (typeof total === "number" && items.length >= total) break;
  }
  return { items, total, cookies: latestCookies };
}

async function fetchConversationHttp({ sdk, credentials, baseUrl, accessToken, sessionId, onCookies }) {
  const headers = buildHeaders(sdk, credentials, baseUrl, accessToken);
  const response = await requestJson(
    `${baseUrl}/backend-api/conversation/${encodeURIComponent(sessionId)}`,
    headers
  );
  if (response.status >= 200 && response.status < 300) {
    if (Array.isArray(response.setCookies) && response.setCookies.length > 0 && typeof onCookies === "function") {
      onCookies(mergeSetCookies(sdk, credentials, response.setCookies, baseUrl));
    }
    return response.json;
  }
  throw authErrorFromResponse(
    response,
    baseUrl,
    `conversation ${sessionId} failed with status ${response.status}`
  );
}

module.exports = {
  readSessionHttp,
  listConversationsHttp,
  fetchConversationHttp,
};
