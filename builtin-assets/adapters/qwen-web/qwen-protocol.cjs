/**
 * @file qwen-protocol.cjs — 通义千问 (Qwen) 站点协议层
 *
 * 只负责站点特定事实：API 路径、签名查询参数、Cookie/User-Agent 请求头、
 * 风控与票据失效识别、用户身份探测与提取。浏览器与进程生命周期由共享
 * web-plugin-sdk 托管，本模块保持零第三方依赖。
 */
"use strict";

const DEFAULT_SITE_URL = "https://www.qianwen.com/";
const DEFAULT_API_BASE = "https://chat2-api.qianwen.com";
const DEFAULT_PROBE_BASE = "https://api.qianwen.com";
const DEFAULT_USER_AGENT =
  "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 " +
  "(KHTML, like Gecko) Chrome/145.0.0.0 Safari/537.36";
const REQUEST_TIMEOUT_MS = 20_000;
const LOGIN_TICKET_COOKIE = "tongyi_sso_ticket";
const DEVICE_COOKIE = "cna";
const COOKIE_DOMAIN = "qianwen.com";

const COMMON_QUERY = {
  biz_id: "ai_qwen",
  fe_version: "1.0.0",
  chat_client: "h5",
  device: "pc",
  fr: "pc",
  pr: "qwen",
  la: "zh-CN",
  wv: "2.11.6",
  sign_type: "2",
};

const CHALLENGE_MARKERS = [
  "baxia",
  "_____tmd_____",
  "fail_sys_user_validate",
  "rgv587_error",
  "punish",
  "nocaptcha",
  "nc_1_n1z",
];
const CHALLENGE_HTML_MARKERS = ["滑块", "验证码", "captcha"];
const LOGIN_MARKERS = [
  "loginrequired",
  "login_required",
  "notlogin",
  "not login",
  "未登录",
  "登录已过期",
  "登录失效",
  "session expired",
  "session_expired",
];

function resolveConfig(input) {
  const credentials = input && input.credentials;
  const extra = credentials && credentials.extra;
  const qwenExtra =
    extra && typeof extra === "object" && extra.qwen && typeof extra.qwen === "object"
      ? extra.qwen
      : {};
  return {
    apiBase: stripTrailingSlash(
      firstEnv(["ASSETIWEAVE_QWEN_API_BASE"]) || stringValue(qwenExtra.api_base) || DEFAULT_API_BASE
    ),
    probeBase: stripTrailingSlash(
      firstEnv(["ASSETIWEAVE_QWEN_PROBE_BASE"]) ||
        stringValue(qwenExtra.probe_base) ||
        DEFAULT_PROBE_BASE
    ),
    siteUrl:
      firstEnv(["ASSETIWEAVE_QWEN_SITE_URL"]) || stringValue(qwenExtra.site_url) || DEFAULT_SITE_URL,
  };
}

function resolveCredentialContext(sdk, input, config) {
  const credentials = (input && input.credentials) || {};
  const cookies = sdk.normalizeCookieJar(credentials.cookies || [], COOKIE_DOMAIN);
  return {
    cookies,
    userAgent: stringValue(credentials.user_agent) || DEFAULT_USER_AGENT,
    extra: credentials.extra === undefined ? null : credentials.extra,
    cna: cookieValue(cookies, DEVICE_COOKIE),
    config,
  };
}

function buildCommonParams(context, overrides = {}) {
  const params = new URLSearchParams({
    ...COMMON_QUERY,
    tz: Intl.DateTimeFormat().resolvedOptions().timeZone || "Asia/Shanghai",
  });
  if (context.cna) params.set("ut", context.cna);
  for (const [key, value] of Object.entries(overrides)) {
    if (value === undefined || value === null || value === "") continue;
    params.set(key, String(value));
  }
  return params;
}

function buildHeaders(sdk, context, jsonBody = false) {
  const headers = {
    Accept: "application/json, text/plain, */*",
    "Accept-Language": "zh-CN,zh;q=0.9",
    Origin: originOf(context.config.siteUrl),
    Referer: context.config.siteUrl,
    "User-Agent": context.userAgent,
    "X-Platform": "pc_tongyi",
  };
  if (context.cna) headers["X-DeviceId"] = context.cna;
  const cookieHeader = sdk.toCookieHeader(context.cookies);
  if (cookieHeader) headers.Cookie = cookieHeader;
  if (jsonBody) headers["Content-Type"] = "application/json";
  return headers;
}

async function request(sdk, context, options) {
  const timeoutMs = options.timeoutMs || REQUEST_TIMEOUT_MS;
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  try {
    const response = await fetch(options.url, {
      method: options.method || "GET",
      headers: buildHeaders(sdk, context, Boolean(options.body)),
      body: options.body === undefined ? undefined : JSON.stringify(options.body),
      redirect: "manual",
      signal: controller.signal,
    });
    const bodyText = await response.text();
    const setCookies = readSetCookieHeaders(response);
    const parsed = parseSetCookieHeaders(sdk, setCookies, COOKIE_DOMAIN);
    if (parsed.length > 0) {
      context.cookies = sdk.mergeCookies(context.cookies, parsed, COOKIE_DOMAIN);
      context.cna = cookieValue(context.cookies, DEVICE_COOKIE);
    }
    let json = null;
    try {
      json = bodyText ? JSON.parse(bodyText) : null;
    } catch {
      json = null;
    }
    return {
      status: response.status,
      headers: response.headers,
      bodyText,
      json,
      setCookies,
      location: response.headers.get("location") || "",
    };
  } catch (error) {
    const wrapped = new Error(
      `Qwen request failed: ${error instanceof Error ? error.message : String(error)}`
    );
    wrapped.code = "network_error";
    throw wrapped;
  } finally {
    clearTimeout(timer);
  }
}

function classifyAuthFailure(response, config) {
  const location = String(response.location || "").toLowerCase();
  const text = String(response.bodyText || "").slice(0, 4000).toLowerCase();
  const haystack = `${text}\n${location}`;
  const strongChallenge = CHALLENGE_MARKERS.some((marker) => haystack.includes(marker));
  const weakChallenge =
    (response.status < 200 || response.status >= 300) &&
    CHALLENGE_HTML_MARKERS.some((marker) => haystack.includes(marker));
  if (strongChallenge || weakChallenge) {
    return {
      reason: "challenge",
      message: "Qwen 触发阿里风控滑块，需要交互验证后继续",
      target_url: challengeTargetUrl(response, config),
    };
  }
  const loginRedirect =
    response.status >= 300 &&
    response.status < 400 &&
    /login|passport|signin|sign_in/.test(location);
  if (response.status === 401 || response.status === 403 || loginRedirect) {
    return {
      reason: "login_required",
      message: `Qwen 登录状态已失效 (HTTP ${response.status})`,
      target_url: config.siteUrl,
    };
  }
  const loginMarker = LOGIN_MARKERS.some((marker) => haystack.includes(marker));
  const payload = response.json;
  const code = payload && pickValue(payload, ["code", "error_code", "errorCode", "errCode"]);
  const success = payload && payload.success;
  const failed =
    response.status < 200 || response.status >= 300 || success === false || payload === null;
  if (failed && (loginMarker || isLoginCode(code))) {
    return {
      reason: "login_required",
      message: "Qwen 登录票据已过期，需要重新登录",
      target_url: config.siteUrl,
    };
  }
  return null;
}

function challengeTargetUrl(response, config) {
  const payload = response.json;
  const candidate =
    payload &&
    pickValue(payload, ["punishUrl", "punish_url", "challenge_url", "challengeUrl", "url"]);
  if (typeof candidate === "string" && /^https?:\/\//i.test(candidate)) {
    return candidate;
  }
  return config.siteUrl;
}

function isLoginCode(code) {
  if (code === undefined || code === null) return false;
  const normalized = String(code).toLowerCase();
  return [
    "401",
    "403",
    "1001",
    "loginrequired",
    "login_required",
    "not_login",
    "notlogin",
    "session_expired",
    "token_expired",
  ].includes(normalized);
}

function hasLoginTicket(cookies) {
  const value = cookieValue(cookies, LOGIN_TICKET_COOKIE);
  return Boolean(value);
}

function loginTicketExpiresAt(cookies) {
  const ticket = cookieValue(cookies, LOGIN_TICKET_COOKIE);
  const cookie = (cookies || []).find(
    (item) => String(item.name || "").toLowerCase() === LOGIN_TICKET_COOKIE
  );
  const cookieExpiry = cookie ? normalizeDate(cookie.expires_at) : null;
  const jwt = decodeJwtPayload(ticket);
  const jwtExpiry = jwt ? jwtExpiryDate(jwt) : null;
  if (cookieExpiry && jwtExpiry) {
    return cookieExpiry.getTime() <= jwtExpiry.getTime() ? cookieExpiry : jwtExpiry;
  }
  return cookieExpiry || jwtExpiry;
}

function ticketExpiryFailure(cookies, config) {
  const expiresAt = loginTicketExpiresAt(cookies);
  if (expiresAt && expiresAt.getTime() <= Date.now()) {
    return {
      reason: "login_required",
      message: "Qwen 登录票据已达到有效期上限，需要重新登录",
      target_url: config.siteUrl,
    };
  }
  return null;
}

function decodeJwtPayload(token) {
  const parts = String(token || "").split(".");
  if (parts.length < 2) return null;
  try {
    const normalized = parts[1].replace(/-/g, "+").replace(/_/g, "/");
    return JSON.parse(Buffer.from(normalized, "base64").toString("utf8"));
  } catch {
    return null;
  }
}

function jwtExpiryDate(payload) {
  const value = payload && (payload.exp ?? payload.expires_at ?? payload.expire_time);
  return normalizeDate(value);
}

function readSetCookieHeaders(response) {
  if (typeof response.headers.getSetCookie === "function") {
    return response.headers.getSetCookie();
  }
  const combined = response.headers.get("set-cookie");
  return combined ? [combined] : [];
}

function parseSetCookieHeaders(sdk, headers, defaultDomain) {
  const cookies = [];
  for (const header of headers || []) {
    const parsed = parseSetCookie(String(header || ""), defaultDomain);
    if (parsed) cookies.push(parsed);
  }
  return sdk.normalizeCookieJar(cookies, defaultDomain);
}

function parseSetCookie(header, defaultDomain) {
  const segments = String(header || "")
    .split(";")
    .map((segment) => segment.trim())
    .filter(Boolean);
  if (segments.length === 0) return null;
  const first = segments[0];
  const separator = first.indexOf("=");
  if (separator <= 0) return null;
  const cookie = {
    name: first.slice(0, separator).trim(),
    value: first.slice(separator + 1),
    domain: defaultDomain,
    path: "/",
  };
  for (const segment of segments.slice(1)) {
    const index = segment.indexOf("=");
    const key = (index === -1 ? segment : segment.slice(0, index)).trim().toLowerCase();
    const value = index === -1 ? "" : segment.slice(index + 1).trim();
    if (key === "domain") cookie.domain = value;
    else if (key === "path") cookie.path = value || "/";
    else if (key === "expires") cookie.expires_at = value;
    else if (key === "max-age" && /^-?\d+$/.test(value)) {
      cookie.expires_at = new Date(Date.now() + Number(value) * 1000).toISOString();
    } else if (key === "httponly") cookie.http_only = true;
    else if (key === "secure") cookie.secure = true;
    else if (key === "samesite") cookie.same_site = value;
  }
  return cookie;
}

function cookieValue(cookies, name) {
  const target = String(name || "").toLowerCase();
  const cookie = (cookies || []).find((item) => String(item.name || "").toLowerCase() === target);
  return cookie ? String(cookie.value || "") : "";
}

function pickValue(node, keys) {
  if (!node || typeof node !== "object") return null;
  const normalized = new Map(
    Object.entries(node).map(([key, value]) => [key.toLowerCase(), value])
  );
  for (const key of keys) {
    const value = normalized.get(key);
    if (value !== undefined && value !== null && value !== "") return value;
  }
  return null;
}

function normalizeDate(value) {
  if (value === null || value === undefined || value === "" || value === -1 || value === 0) {
    return null;
  }
  if (typeof value === "number") {
    if (!Number.isFinite(value) || value <= 0) return null;
    const ms = value > 10_000_000_000 ? value : value * 1000;
    const date = new Date(ms);
    return Number.isNaN(date.getTime()) ? null : date;
  }
  if (typeof value === "string") {
    const trimmed = value.trim();
    if (!trimmed) return null;
    if (/^[+-]?\d+(?:\.\d+)?$/.test(trimmed)) return normalizeDate(Number(trimmed));
    const date = new Date(trimmed);
    return Number.isNaN(date.getTime()) ? null : date;
  }
  return null;
}

function isoOrNull(date) {
  return date instanceof Date && !Number.isNaN(date.getTime()) ? date.toISOString() : null;
}

function listContainer(payload) {
  const candidates = [
    payload && payload.data && payload.data.list,
    payload && payload.data && payload.data.sessions,
    payload && payload.data && payload.data.sessionList,
    payload && payload.data && payload.data.records,
    payload && payload.data && payload.data.items,
    payload && payload.data && payload.data.dataList,
    payload && payload.data && payload.data.result && payload.data.result.list,
    payload && payload.data && payload.data.result && payload.data.result.records,
    payload && payload.data && payload.data.pageData && payload.data.pageData.list,
    payload && payload.data && payload.data.pageData && payload.data.pageData.records,
    payload && payload.list,
    payload && payload.sessions,
  ];
  for (const candidate of candidates) {
    if (Array.isArray(candidate)) return candidate;
  }
  return null;
}

function nextCursor(payload) {
  const data = payload && payload.data;
  if (!data || typeof data !== "object") return null;
  return data.nextCursor ?? data.next_cursor ?? data.cursor ?? null;
}

function hasMore(payload) {
  const data = payload && payload.data;
  if (!data || typeof data !== "object") return false;
  return Boolean(
    data.hasMore ?? data.has_more ?? (data.page && data.page.hasMore) ?? (data.result && data.result.hasMore)
  );
}

function sessionIdOf(item) {
  return (
    stringValue(item && (item.session_id ?? item.sessionId ?? item.id)) ||
    stringValue(item && item.session && item.session.id)
  );
}

function sessionTitleOf(item) {
  return stringValue(item && (item.title ?? item.session_name ?? item.name ?? item.subject));
}

function sessionUpdatedAtOf(item) {
  return stringValue(
    item && (item.update_time ?? item.updated_at ?? item.updateTime ?? item.gmt_modified)
  );
}

function sessionStartedAtOf(item) {
  return stringValue(
    item && (item.create_time ?? item.created_at ?? item.createTime ?? item.gmt_create)
  );
}

function stringValue(value) {
  if (typeof value === "string") {
    const trimmed = value.trim();
    return trimmed.length > 0 ? trimmed : null;
  }
  if (typeof value === "number" && Number.isFinite(value)) return String(value);
  return null;
}

function firstEnv(names) {
  for (const name of names) {
    const value = process.env[name];
    if (typeof value === "string" && value.trim()) return value.trim();
  }
  return null;
}

function stripTrailingSlash(value) {
  return String(value || "").replace(/\/+$/, "");
}

function originOf(value) {
  try {
    return new URL(value).origin;
  } catch {
    return DEFAULT_SITE_URL.replace(/\/$/, "");
  }
}

module.exports = {
  DEFAULT_SITE_URL,
  DEFAULT_USER_AGENT,
  LOGIN_TICKET_COOKIE,
  resolveConfig,
  resolveCredentialContext,
  buildCommonParams,
  request,
  classifyAuthFailure,
  hasLoginTicket,
  loginTicketExpiresAt,
  ticketExpiryFailure,
  decodeJwtPayload,
  jwtExpiryDate,
  normalizeDate,
  isoOrNull,
  stringValue,
  pickValue,
  parseSetCookieHeaders,
  cookieValue,
  listContainer,
  nextCursor,
  hasMore,
  sessionIdOf,
  sessionTitleOf,
  sessionUpdatedAtOf,
  sessionStartedAtOf,
};
