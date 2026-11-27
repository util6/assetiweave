/**
 * @file site.cjs — Google Gemini 站点协议辅助工具（上下文解析、身份提取、风控/失效分类、Cookie 解析）。
 */
"use strict";

const DEFAULT_BASE_URL = "https://gemini.google.com/app";
const DEFAULT_USER_AGENT =
  "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

const TARGET_DOMAINS = [
  "gemini.google.com",
  "accounts.google.com",
  "google.com",
  "www.google.com",
  "ogs.google.com",
];

class AuthRequiredError extends Error {
  constructor(reason, message, targetUrl = DEFAULT_BASE_URL) {
    super(message);
    this.name = "AuthRequiredError";
    this.code = "auth_required";
    this.reason = reason === "login_required" ? "login_required" : "challenge";
    this.targetUrl = targetUrl;
  }
}

function normalizeBaseUrl(rawUrl) {
  const value = typeof rawUrl === "string" && rawUrl.trim() ? rawUrl.trim() : DEFAULT_BASE_URL;
  try {
    const parsed = new URL(value);
    if (!parsed.pathname || parsed.pathname === "/") {
      parsed.pathname = "/app";
    }
    return parsed.toString().replace(/\/+$/, "");
  } catch {
    return DEFAULT_BASE_URL;
  }
}

function originOf(rawUrl) {
  try {
    return new URL(normalizeBaseUrl(rawUrl)).origin;
  } catch {
    return "https://gemini.google.com";
  }
}

function resolveUserAgent(credentials) {
  if (credentials && typeof credentials.user_agent === "string" && credentials.user_agent.trim()) {
    return credentials.user_agent.trim();
  }
  return DEFAULT_USER_AGENT;
}

function text(value) {
  return typeof value === "string" ? value.trim() : "";
}

function match1(source, pattern) {
  if (typeof source !== "string") return null;
  const match = source.match(pattern);
  return match && match[1] ? match[1] : null;
}

function decodeJsonStringLiteral(raw) {
  if (typeof raw !== "string") return null;
  try {
    return JSON.parse(`"${raw}"`);
  } catch {
    return raw;
  }
}

function nested(value, path, fallback = undefined) {
  let current = value;
  for (const key of path) {
    if (Array.isArray(current) && Number.isInteger(key) && key >= 0 && key < current.length) {
      current = current[key];
    } else {
      return fallback;
    }
  }
  return current == null ? fallback : current;
}

function timestampFromProto(parts) {
  if (!Array.isArray(parts) || typeof parts[0] !== "number") return null;
  const nanos = typeof parts[1] === "number" ? parts[1] : 0;
  const date = new Date(parts[0] * 1000 + Math.floor(nanos / 1e6));
  return Number.isNaN(date.getTime()) ? null : date.toISOString();
}

function extractIdentityFromText(source, fallbackEmail = null) {
  const html = typeof source === "string" ? source : "";
  const emailMatch =
    decodeJsonStringLiteral(match1(html, /"oPEP7c"\s*:\s*"([^"]+)"/)) ||
    match1(html, /([A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,})/);
  const email = text(emailMatch) || text(fallbackEmail) || null;

  let displayName = null;
  let avatarUrl = null;

  const ariaMatch = html.match(
    /aria-label=["'](?:Google Account|Google 账号|Google 帳戶)[:：\s]+([^"'\n(]+?)(?:\s*\(([^)"']+@[^)"']+)\))?["']/i
  );
  if (ariaMatch) {
    displayName = text(ariaMatch[1]) || null;
  }
  if (!displayName && email) {
    const tupleMatch = html.match(
      new RegExp(`\\[\\s*"([^"\\\\]{1,80})"\\s*,\\s*"${email.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}"`, "i")
    );
    if (tupleMatch) {
      displayName = text(tupleMatch[1]) || null;
    }
  }

  const avatarMatch =
    html.match(/https:\/\/lh3\.googleusercontent\.com\/a\/[A-Za-z0-9_=-]+[^\s"'<>\\]*/i) ||
    html.match(/https:\/\/lh3\.googleusercontent\.com\/ogw\/[A-Za-z0-9_=-]+[^\s"'<>\\]*/i);
  if (avatarMatch) {
    avatarUrl = avatarMatch[0].replace(/\\u003d/g, "=");
  }

  return {
    account_identifier: email,
    display_name: displayName || (email ? email.split("@")[0] : null),
    avatar_url: avatarUrl,
    expires_at: null,
  };
}

function extractAppContextFromHtml(html) {
  const source = typeof html === "string" ? html : "";
  const token = decodeJsonStringLiteral(match1(source, /"SNlM0e"\s*:\s*"(.*?)"/));
  const sid = decodeJsonStringLiteral(match1(source, /"FdrFJe"\s*:\s*"(.*?)"/));
  const bl = decodeJsonStringLiteral(match1(source, /"cfb2h"\s*:\s*"(.*?)"/));
  const endpointBase = decodeJsonStringLiteral(match1(source, /"eptZe"\s*:\s*"(.*?)"/)) || "/_/BardChatUi";
  const email = decodeJsonStringLiteral(match1(source, /"oPEP7c"\s*:\s*"(.*?)"/));
  const identity = extractIdentityFromText(source, email);

  return {
    token: text(token) || null,
    sid: text(sid) || null,
    bl: text(bl) || null,
    endpointBase: text(endpointBase) || "/_/BardChatUi",
    identity,
  };
}

function classifyGeminiResponse({ status = 200, url = "", location = "", body = "", title = "", textBody = "" }) {
  const target = `${url}\n${location}`.toLowerCase();
  const content = `${title}\n${textBody}\n${String(body || "").slice(0, 4000)}`.toLowerCase();

  if (
    target.includes("sorry.google.com") ||
    target.includes("/challenge/") ||
    content.includes("recaptcha") ||
    content.includes("cf-turnstile") ||
    content.includes("unusual traffic") ||
    content.includes("verify it's you") ||
    content.includes("verify it\u2019s you") ||
    content.includes("confirm it's you") ||
    content.includes("确认是您本人") ||
    content.includes("人机验证")
  ) {
    return {
      kind: "challenge",
      reason: "challenge",
      message: "Google 触发安全验证或账号确认，请在接管窗口完成验证。",
    };
  }

  if (
    status === 401 ||
    status === 403 ||
    target.includes("accounts.google.com/servicelogin") ||
    target.includes("accounts.google.com/v3/signin") ||
    target.includes("accounts.google.com/interactive") ||
    target.includes("accounts.google.com/rotatecookies") ||
    target.includes("consent.google.com") ||
    content.includes("servicelogin") ||
    content.includes("sign in - google accounts")
  ) {
    return {
      kind: "login_required",
      reason: "login_required",
      message: "Google / Gemini 登录态已失效或需要重新登录。",
    };
  }

  return { kind: "ok" };
}

function parseSetCookieHeaders(headers, defaultDomain = "gemini.google.com") {
  if (!headers) return [];
  let rawList = [];
  if (typeof headers.getSetCookie === "function") {
    rawList = headers.getSetCookie();
  } else if (typeof headers.get === "function") {
    const single = headers.get("set-cookie");
    if (single) rawList = [single];
  } else if (Array.isArray(headers["set-cookie"])) {
    rawList = headers["set-cookie"];
  } else if (typeof headers["set-cookie"] === "string") {
    rawList = [headers["set-cookie"]];
  }

  const cookies = [];
  for (const line of rawList) {
    if (typeof line !== "string" || !line.trim()) continue;
    const segments = line.split(";").map((part) => part.trim()).filter(Boolean);
    if (segments.length === 0) continue;
    const eqIdx = segments[0].indexOf("=");
    if (eqIdx <= 0) continue;
    const name = segments[0].slice(0, eqIdx).trim();
    const value = segments[0].slice(eqIdx + 1).trim();
    const cookie = {
      name,
      value,
      domain: defaultDomain,
      path: "/",
      http_only: false,
      secure: false,
      same_site: null,
      expires_at: null,
    };
    for (const attr of segments.slice(1)) {
      const idx = attr.indexOf("=");
      const key = (idx >= 0 ? attr.slice(0, idx) : attr).trim().toLowerCase();
      const val = idx >= 0 ? attr.slice(idx + 1).trim() : "";
      if (key === "domain" && val) cookie.domain = val;
      else if (key === "path" && val) cookie.path = val;
      else if (key === "httponly") cookie.http_only = true;
      else if (key === "secure") cookie.secure = true;
      else if (key === "samesite") cookie.same_site = val;
      else if (key === "expires" && val) cookie.expires_at = val;
      else if (key === "max-age" && /^\d+$/.test(val)) {
        cookie.expires_at = new Date(Date.now() + Number(val) * 1000).toISOString();
      }
    }
    cookies.push(cookie);
  }
  return cookies;
}

function filterSiteCookies(cookies) {
  if (!Array.isArray(cookies)) return [];
  return cookies.filter((cookie) => {
    const domain = String((cookie && cookie.domain) || "").toLowerCase().replace(/^\.+/, "");
    if (!domain) return true;
    return TARGET_DOMAINS.some((allowed) => domain === allowed || domain.endsWith(`.${allowed}`) || allowed.endsWith(`.${domain}`));
  });
}

function parseFrames(body) {
  if (typeof body !== "string") return [];
  const content = body.startsWith(")]}'") ? body.slice(4) : body;
  const frames = [];
  for (const line of content.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed || /^\d+$/.test(trimmed) || !trimmed.startsWith("[")) continue;
    try {
      const parsed = JSON.parse(trimmed);
      if (Array.isArray(parsed)) frames.push(...parsed);
      else frames.push(parsed);
    } catch {
      // Ignore malformed trailing chunk frames.
    }
  }
  return frames;
}

function parseListSnapshot(frames) {
  for (const frame of Array.isArray(frames) ? frames : []) {
    const bodyString = nested(frame, [2], null);
    if (typeof bodyString !== "string") continue;
    try {
      const body = JSON.parse(bodyString);
      const items = nested(body, [2], []);
      if (Array.isArray(items)) {
        return {
          cursor: typeof body[1] === "string" ? body[1] : null,
          items,
        };
      }
    } catch {
      // Try next frame.
    }
  }
  return { cursor: null, items: [] };
}

function parseDetailSnapshot(frames) {
  for (const frame of Array.isArray(frames) ? frames : []) {
    const bodyString = nested(frame, [2], null);
    if (typeof bodyString !== "string") continue;
    try {
      return JSON.parse(bodyString);
    } catch {
      // Try next frame.
    }
  }
  return null;
}

module.exports = {
  DEFAULT_BASE_URL,
  DEFAULT_USER_AGENT,
  TARGET_DOMAINS,
  AuthRequiredError,
  normalizeBaseUrl,
  originOf,
  resolveUserAgent,
  text,
  nested,
  timestampFromProto,
  extractIdentityFromText,
  extractAppContextFromHtml,
  classifyGeminiResponse,
  parseSetCookieHeaders,
  filterSiteCookies,
  parseFrames,
  parseListSnapshot,
  parseDetailSnapshot,
};
