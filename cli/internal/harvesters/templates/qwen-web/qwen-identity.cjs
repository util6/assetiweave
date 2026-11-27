/**
 * @file qwen-identity.cjs — 通义千问用户身份探测与提取
 *
 * Qwen 没有稳定公开的统一用户信息接口，因此按多个候选端点与 JWT 票据
 * 载荷做宽松但有序的字段提取，避免依赖单一未文档化响应结构。
 */
"use strict";

const crypto = require("node:crypto");
const protocol = require("./qwen-protocol.cjs");

const ID_KEYS = [
  "uid",
  "userid",
  "user_id",
  "accountid",
  "account_id",
  "memberid",
  "member_id",
  "loginid",
  "login_id",
];
const NAME_KEYS = [
  "nickname",
  "nick_name",
  "displayname",
  "display_name",
  "username",
  "user_name",
  "membername",
  "member_name",
  "name",
];
const AVATAR_KEYS = [
  "avatarurl",
  "avatar_url",
  "avatar",
  "headimg",
  "head_img",
  "headurl",
  "head_url",
  "portrait",
  "useravatar",
  "user_avatar",
];
const IDENTIFIER_KEYS = [
  "maskedphone",
  "masked_phone",
  "maskedmobile",
  "masked_mobile",
  "email",
  "mail",
  "mobile",
  "phone",
  "loginname",
  "login_name",
];
const EXPIRES_KEYS = [
  "expiresat",
  "expires_at",
  "expiretime",
  "expire_time",
  "expiredat",
  "expired_at",
  "memberexpiretime",
  "member_expire_time",
  "endtime",
  "end_time",
];

async function probeIdentity(sdk, context) {
  let lastFailure = null;
  for (const candidate of identityCandidates(context)) {
    let response;
    try {
      response = await protocol.request(sdk, context, candidate);
    } catch (error) {
      lastFailure = { reason: "transient", message: error.message };
      continue;
    }
    const failure = protocol.classifyAuthFailure(response, context.config);
    if (failure && failure.reason === "challenge") return { failure };
    if (failure) {
      lastFailure = failure;
      continue;
    }
    if (response.status >= 200 && response.status < 300) {
      const identity = extractIdentity(response.json);
      if (identity) {
        identity.expires_at =
          identity.expires_at || protocol.isoOrNull(protocol.loginTicketExpiresAt(context.cookies));
        return { identity, setCookies: response.setCookies };
      }
    }
  }
  const ticketIdentity = identityFromTicket(context.cookies);
  if (ticketIdentity) return { identity: ticketIdentity, setCookies: [] };
  return {
    failure: lastFailure || {
      reason: "login_required",
      message: "Qwen 身份接口未返回可识别用户，请重新登录",
      target_url: context.config.siteUrl,
    },
  };
}

function identityCandidates(context) {
  const params = protocol.buildCommonParams(context);
  const api = context.config.apiBase;
  return [
    {
      method: "POST",
      url: `${context.config.probeBase}/growth/user/benefit/user/member/info`,
      body: { clientChannel: "PC" },
    },
    { method: "GET", url: `${api}/api/v1/user/info?${params.toString()}` },
    { method: "GET", url: `${api}/api/v2/user/info?${params.toString()}` },
    { method: "GET", url: `${api}/api/v1/user/current?${params.toString()}` },
  ];
}

function extractIdentity(payload) {
  const candidates = [];
  collectIdentityCandidates(payload, [], candidates);
  candidates.sort((left, right) => right.score - left.score);
  for (const candidate of candidates) {
    if (candidate.score <= 0) continue;
    const identity = identityFromObject(candidate.node);
    if (identity) return identity;
  }
  return null;
}

function collectIdentityCandidates(value, path, out) {
  if (!value || typeof value !== "object" || Array.isArray(value)) return;
  out.push({ node: value, score: scoreIdentityNode(value, path) });
  for (const [key, child] of Object.entries(value)) {
    collectIdentityCandidates(child, path.concat(key), out);
  }
}

function scoreIdentityNode(node, path) {
  const keys = new Set(Object.keys(node).map((key) => key.toLowerCase()));
  let score = 0;
  if (ID_KEYS.some((key) => keys.has(key))) score += 4;
  if (keys.has("nickname") || keys.has("nick_name")) score += 6;
  if (keys.has("displayname") || keys.has("display_name")) score += 3;
  if (AVATAR_KEYS.some((key) => keys.has(key))) score += 2;
  if (IDENTIFIER_KEYS.some((key) => keys.has(key))) score += 2;
  const joined = path.join(".").toLowerCase();
  if (/user|profile|account|member/.test(joined)) score += 3;
  if (/plan|benefit|package|order|sku|rights|quota/.test(joined)) score -= 5;
  return score;
}

function identityFromObject(node) {
  const uid = protocol.pickValue(node, ID_KEYS);
  const name = protocol.pickValue(node, NAME_KEYS);
  const avatar = protocol.pickValue(node, AVATAR_KEYS);
  const identifier = protocol.pickValue(node, IDENTIFIER_KEYS);
  const expires = protocol.pickValue(node, EXPIRES_KEYS);
  const accountIdentifier = protocol.stringValue(uid) || protocol.stringValue(identifier);
  if (!accountIdentifier && !name) return null;
  return {
    account_identifier: accountIdentifier || null,
    display_name: protocol.stringValue(name) || null,
    avatar_url: protocol.stringValue(avatar) || null,
    expires_at: protocol.isoOrNull(protocol.normalizeDate(expires)),
  };
}

function identityFromTicket(cookies) {
  const ticket = protocol.cookieValue(cookies, protocol.LOGIN_TICKET_COOKIE);
  if (!ticket) return null;
  const payload = protocol.decodeJwtPayload(ticket);
  if (payload) {
    const identity = identityFromObject(payload);
    if (identity && identity.account_identifier) {
      identity.expires_at =
        identity.expires_at ||
        protocol.isoOrNull(protocol.jwtExpiryDate(payload)) ||
        protocol.isoOrNull(protocol.loginTicketExpiresAt(cookies));
      return identity;
    }
  }
  return {
    account_identifier: `qwen:${crypto.createHash("sha256").update(ticket).digest("hex").slice(0, 16)}`,
    display_name: "Qwen 用户",
    avatar_url: null,
    expires_at: protocol.isoOrNull(protocol.loginTicketExpiresAt(cookies)),
  };
}

module.exports = {
  probeIdentity,
  identityCandidates,
  extractIdentity,
  identityFromObject,
  identityFromTicket,
};
