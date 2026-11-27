/**
 * @file site.cjs — ChatGPT Web 站点协议常量、请求头、身份与风控识别。
 *
 * 站点特定知识完全收敛在这个插件包内，Rust 控制面不感知任何域名或 API 路径。
 */
"use strict";

const DEFAULT_BASE_URL = "https://chatgpt.com";
const SITE_ID = "chatgpt-web";
const TARGET_DOMAINS = ["chatgpt.com", "chat.openai.com", "auth.openai.com", "openai.com"];
const DEFAULT_USER_AGENT =
  "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 " +
  "(KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

class AuthRequiredError extends Error {
  constructor(reason, message, targetUrl) {
    super(message || reason);
    this.name = "AuthRequiredError";
    this.code = "auth_required";
    this.reason = reason === "login_required" ? "login_required" : "challenge";
    this.targetUrl = targetUrl || null;
  }
}

function optionalString(value) {
  if (typeof value !== "string") return null;
  const trimmed = value.trim();
  return trimmed.length > 0 ? trimmed : null;
}

function normalizeBaseUrl(targetUrl) {
  const raw = optionalString(targetUrl);
  if (!raw) return DEFAULT_BASE_URL;
  try {
    const parsed = new URL(raw);
    if (parsed.protocol !== "https:" && parsed.protocol !== "http:") return DEFAULT_BASE_URL;
    if (/(^|\.)chat\.openai\.com$/i.test(parsed.hostname)) return "https://chatgpt.com";
    return parsed.origin;
  } catch {
    return DEFAULT_BASE_URL;
  }
}

function hostOf(baseUrl) {
  try {
    return new URL(baseUrl).hostname.toLowerCase();
  } catch {
    return "chatgpt.com";
  }
}

function resolveUserAgent(credentials) {
  return optionalString(credentials && credentials.user_agent) || DEFAULT_USER_AGENT;
}

function buildHeaders(sdk, credentials, baseUrl, accessToken) {
  const headers = {
    Accept: "application/json",
    Referer: `${baseUrl}/`,
    "User-Agent": resolveUserAgent(credentials),
    "oai-language": "en-US",
  };
  const cookie = sdk.toCookieHeader(
    credentials && Array.isArray(credentials.cookies) ? credentials.cookies : [],
    baseUrl
  );
  if (cookie) headers.Cookie = cookie;
  if (optionalString(accessToken)) headers.Authorization = `Bearer ${accessToken.trim()}`;
  return headers;
}

function isChallengeMarkers(status, headers, bodyText) {
  const headerMap = headers || {};
  const mitigated = headerMap["cf-mitigated"] || headerMap["cf-mitigated-reason"];
  if (optionalString(mitigated)) return true;
  const server = String(headerMap.server || "").toLowerCase();
  if (status === 403 && server.includes("cloudflare")) return true;
  const text = String(bodyText || "").toLowerCase();
  return (
    text.includes("just a moment") ||
    text.includes("attention required") ||
    text.includes("cf-chl") ||
    text.includes("challenge-platform") ||
    text.includes("turnstile") ||
    text.includes("verify you are human")
  );
}

/**
 * 区分「会话彻底过期」与「Cloudflare / 风控挑战」。
 * 返回 { kind: "ok" | "challenge" | "login_required" | "error", ... }。
 */
function classifySessionResponse(status, headers, bodyText, json) {
  if (status >= 200 && status < 300) {
    if (isChallengeMarkers(status, headers, bodyText)) {
      return { kind: "challenge", message: "Cloudflare challenge detected" };
    }
    const user = json && typeof json === "object" ? json.user : null;
    const token = json && typeof json === "object" ? json.accessToken : null;
    if (optionalString(token) || optionalString(user && user.email)) {
      return { kind: "ok" };
    }
    return { kind: "login_required", message: "no authenticated session" };
  }
  if (status === 401 || status === 404) {
    return { kind: "login_required", message: `ChatGPT session expired (${status})` };
  }
  if (status >= 300 && status < 400) {
    return { kind: "login_required", message: `ChatGPT redirected to login (${status})` };
  }
  if (status === 403 || status === 429 || isChallengeMarkers(status, headers, bodyText)) {
    return { kind: "challenge", message: `Cloudflare challenge detected (${status})` };
  }
  if (status === 0) {
    return { kind: "login_required", message: "session probe failed without a response" };
  }
  return { kind: "error", message: `unexpected session response status ${status}` };
}

function extractIdentity(sessionJson) {
  const body = sessionJson && typeof sessionJson === "object" ? sessionJson : {};
  const user = body.user && typeof body.user === "object" ? body.user : {};
  return {
    account_identifier: optionalString(user.email),
    display_name: optionalString(user.name) || optionalString(user.email),
    avatar_url: optionalString(user.image),
    expires_at: optionalString(body.expires),
  };
}

function extractAccessToken(sessionJson) {
  return optionalString(sessionJson && sessionJson.accessToken);
}

function filterSiteCookies(cookies, baseUrl, domains = TARGET_DOMAINS) {
  if (!Array.isArray(cookies)) return [];
  const baseHost = hostOf(baseUrl).replace(/^\.+/, "");
  return cookies.filter((cookie) => {
    if (!cookie || typeof cookie.name !== "string" || !cookie.name.trim()) return false;
    const domain = String(cookie.domain || "").toLowerCase().replace(/^\.+/, "");
    if (!domain) return true;
    if (domain === baseHost || baseHost === domain || baseHost.endsWith(`.${domain}`)) return true;
    return domains.some((candidate) => domain === candidate || domain.endsWith(`.${candidate}`));
  });
}

function parseSetCookie(text, defaultDomain) {
  if (typeof text !== "string" || !text.trim()) return null;
  const parts = text.split(";");
  const pair = parts.shift() || "";
  const eq = pair.indexOf("=");
  if (eq <= 0) return null;
  const cookie = {
    name: pair.slice(0, eq).trim(),
    value: pair.slice(eq + 1).trim(),
    domain: defaultDomain,
    path: "/",
  };
  for (const rawAttr of parts) {
    const attr = rawAttr.trim();
    if (!attr) continue;
    const idx = attr.indexOf("=");
    const key = (idx === -1 ? attr : attr.slice(0, idx)).trim().toLowerCase();
    const value = idx === -1 ? "" : attr.slice(idx + 1).trim();
    if (key === "domain" && value) cookie.domain = value.replace(/^\.+/, "");
    else if (key === "path" && value) cookie.path = value;
    else if (key === "secure") cookie.secure = true;
    else if (key === "httponly") cookie.http_only = true;
    else if (key === "samesite" && value) cookie.same_site = value;
    else if (key === "expires" && value) {
      const parsed = Date.parse(value);
      if (!Number.isNaN(parsed)) cookie.expires_at = new Date(parsed).toISOString();
    } else if (key === "max-age" && value) {
      const seconds = Number(value);
      if (Number.isFinite(seconds)) {
        cookie.expires_at = new Date(Date.now() + seconds * 1000).toISOString();
      }
    }
  }
  return cookie.name ? cookie : null;
}

function mergeSetCookies(sdk, credentials, setCookies, baseUrl) {
  const existing = credentials && Array.isArray(credentials.cookies) ? credentials.cookies : [];
  if (!Array.isArray(setCookies) || setCookies.length === 0) {
    return sdk.normalizeCookieJar(existing, hostOf(baseUrl));
  }
  const incoming = setCookies
    .map((raw) => parseSetCookie(raw, hostOf(baseUrl)))
    .filter(Boolean);
  return sdk.mergeCookies(existing, incoming, hostOf(baseUrl));
}

module.exports = {
  DEFAULT_BASE_URL,
  SITE_ID,
  TARGET_DOMAINS,
  DEFAULT_USER_AGENT,
  AuthRequiredError,
  normalizeBaseUrl,
  hostOf,
  optionalString,
  resolveUserAgent,
  buildHeaders,
  isChallengeMarkers,
  classifySessionResponse,
  extractIdentity,
  extractAccessToken,
  filterSiteCookies,
  parseSetCookie,
  mergeSetCookies,
};
