#!/usr/bin/env node
/**
 * @file web-plugin-sdk.cjs — AssetIWeave Web Plugin v2 共享轻量 SDK
 *
 * 封装：
 *   1. stdin JSON 上下文读取与校验（protocol_version = 2）
 *   2. stdout NDJSON 事件发射（identity / credentials_updated / need_interactive / progress / result）
 *   3. 标准 Cookie Jar 归一化、合并、域过滤与 CDP Cookie 转换
 *   4. 轻量级 CDP WebSocket 客户端与页面探测/等待工具
 *
 * 零第三方 npm 依赖，仅使用 Node >= 20 内置模块。
 */
"use strict";

const crypto = require("node:crypto");
const fs = require("node:fs");
const net = require("node:net");

const WEB_PLUGIN_PROTOCOL_VERSION = 2;
const DEFAULT_CDP_TIMEOUT_MS = 15_000;
const DEFAULT_POLL_INTERVAL_MS = 350;

function readPluginInput() {
  const raw = fs.readFileSync(0, "utf8").trim();
  if (!raw) {
    throw new Error("web plugin v2 stdin payload is empty");
  }
  const input = JSON.parse(raw);
  if (input.protocol_version !== WEB_PLUGIN_PROTOCOL_VERSION) {
    throw new Error(
      `unsupported web_plugin protocol_version: ${String(input.protocol_version)}`
    );
  }
  return input;
}

function emit(event) {
  process.stdout.write(`${JSON.stringify(event)}\n`);
}

function emitIdentity(identity = {}) {
  emit({
    type: "identity",
    account_identifier: optionalString(identity.account_identifier),
    display_name: optionalString(identity.display_name),
    avatar_url: optionalString(identity.avatar_url),
    expires_at: optionalString(identity.expires_at),
  });
}

function emitCredentialsUpdated(payload = {}) {
  const defaultDomain = optionalString(payload.default_domain);
  const cookies = normalizeCookieJar(payload.cookies || [], defaultDomain);
  emit({
    type: "credentials_updated",
    cookies,
    user_agent: optionalString(payload.user_agent),
    extra: payload.extra === undefined ? null : payload.extra,
  });
}

function emitNeedInteractive(payload = {}) {
  const reason = payload.reason === "login_required" ? "login_required" : "challenge";
  emit({
    type: "need_interactive",
    reason,
    target_url: optionalString(payload.target_url),
    message: optionalString(payload.message),
  });
}

function emitProgress(progress = {}) {
  emit({
    type: "progress",
    stage: optionalString(progress.stage),
    message: optionalString(progress.message),
    current: typeof progress.current === "number" ? progress.current : null,
    total: typeof progress.total === "number" ? progress.total : null,
  });
}

function emitResult(result = {}) {
  const status = result.status === "error" ? "error" : "ok";
  emit({
    type: "result",
    status,
    sessions: Array.isArray(result.sessions) ? result.sessions : undefined,
    sessions_file: optionalString(result.sessions_file),
    cursor: result.cursor === undefined ? null : result.cursor,
    error_code: optionalString(result.error_code),
    error_message: optionalString(result.error_message),
    diagnostics: Array.isArray(result.diagnostics) ? result.diagnostics : undefined,
  });
}

async function runPlugin(handler) {
  try {
    const input = readPluginInput();
    const outcome = await handler(input, sdkApi);
    if (outcome && typeof outcome === "object" && outcome.emittedResult !== true) {
      emitResult({ status: "ok", ...outcome });
    }
  } catch (error) {
    const code = optionalString(error && error.code) || "plugin_error";
    const message = error instanceof Error ? error.message : String(error);
    emitResult({
      status: "error",
      error_code: code,
      error_message: message,
    });
  }
}

function normalizeExpiresAt(raw) {
  if (raw === null || raw === undefined || raw === "" || raw === -1 || raw === 0) {
    return null;
  }
  if (typeof raw === "number") {
    if (!Number.isFinite(raw) || raw <= 0) return null;
    const ms = raw > 10_000_000_000 ? raw : raw * 1000;
    const date = new Date(ms);
    return Number.isNaN(date.getTime()) ? null : date.toISOString();
  }
  if (typeof raw === "string") {
    const trimmed = raw.trim();
    if (!trimmed) return null;
    if (/^\d+(?:\.\d+)?$/.test(trimmed)) {
      return normalizeExpiresAt(Number(trimmed));
    }
    const date = new Date(trimmed);
    return Number.isNaN(date.getTime()) ? trimmed : date.toISOString();
  }
  return null;
}

function normalizeCookie(raw, defaultDomain = null) {
  if (!raw || typeof raw !== "object") return null;
  const name = typeof raw.name === "string" ? raw.name.trim() : "";
  if (!name || raw.value === undefined || raw.value === null) return null;
  const value = String(raw.value);
  let domain = typeof raw.domain === "string" ? raw.domain.trim() : "";
  if (!domain && defaultDomain) domain = String(defaultDomain).trim();
  let path = typeof raw.path === "string" && raw.path.trim() ? raw.path.trim() : "/";
  let secure = Boolean(raw.secure);
  const httpOnly = Boolean(raw.http_only ?? raw.httpOnly);
  if (name.startsWith("__Host-")) {
    secure = true;
    path = "/";
  } else if (name.startsWith("__Secure-")) {
    secure = true;
  }
  const expiresAt = normalizeExpiresAt(raw.expires_at ?? raw.expiresAt ?? raw.expires);
  return {
    name,
    value,
    domain,
    path,
    expires_at: expiresAt,
    http_only: httpOnly,
    secure,
  };
}

function normalizeCookieJar(cookies, defaultDomain = null) {
  if (!Array.isArray(cookies)) return [];
  const map = new Map();
  for (const raw of cookies) {
    const cookie = normalizeCookie(raw, defaultDomain);
    if (!cookie) continue;
    const key = `${cookie.name}\0${cookie.domain.toLowerCase()}\0${cookie.path || "/"}`;
    map.set(key, cookie);
  }
  return Array.from(map.values());
}

function mergeCookies(existingCookies, incomingCookies, defaultDomain = null) {
  return normalizeCookieJar(
    [...(Array.isArray(existingCookies) ? existingCookies : []), ...(Array.isArray(incomingCookies) ? incomingCookies : [])],
    defaultDomain
  );
}

function cookieMatchesHost(cookie, targetUrlOrHost) {
  if (!targetUrlOrHost) return true;
  let host = String(targetUrlOrHost).trim().toLowerCase();
  let pathname = "/";
  let isHttps = true;
  if (host.includes("://")) {
    try {
      const parsed = new URL(host);
      host = parsed.hostname.toLowerCase();
      pathname = parsed.pathname || "/";
      isHttps = parsed.protocol === "https:";
    } catch {
      return false;
    }
  }
  if (cookie.secure && !isHttps) return false;
  if (cookie.expires_at) {
    const ts = Date.parse(cookie.expires_at);
    if (!Number.isNaN(ts) && ts <= Date.now()) return false;
  }
  const domain = (cookie.domain || "").toLowerCase().replace(/^\./, "");
  if (domain && host !== domain && !host.endsWith(`.${domain}`)) {
    return false;
  }
  const cookiePath = cookie.path || "/";
  return pathname.startsWith(cookiePath);
}

function toCookieHeader(cookies, targetUrlOrHost = null) {
  const normalized = normalizeCookieJar(cookies);
  return normalized
    .filter((cookie) => cookieMatchesHost(cookie, targetUrlOrHost))
    .map((cookie) => `${cookie.name}=${cookie.value}`)
    .join("; ");
}

function toCdpCookies(cookies, fallbackUrl = null) {
  const fallbackDomain = fallbackUrl ? safeHostname(fallbackUrl) : "";
  return normalizeCookieJar(cookies, fallbackDomain).map((cookie) => {
    const out = {
      name: cookie.name,
      value: cookie.value,
      domain: cookie.domain || fallbackDomain,
      path: cookie.path || "/",
      secure: Boolean(cookie.secure),
      httpOnly: Boolean(cookie.http_only),
    };
    if (cookie.expires_at) {
      const ms = Date.parse(cookie.expires_at);
      if (!Number.isNaN(ms)) out.expires = Math.floor(ms / 1000);
    }
    return out;
  });
}

function safeHostname(rawUrl) {
  try {
    return new URL(rawUrl).hostname;
  } catch {
    return "";
  }
}

function optionalString(value) {
  if (typeof value !== "string") return null;
  const trimmed = value.trim();
  return trimmed.length > 0 ? trimmed : null;
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

async function discoverCdpTargets(cdpEndpoint, timeoutMs = DEFAULT_CDP_TIMEOUT_MS) {
  const base = String(cdpEndpoint || "").replace(/\/+$/, "");
  if (!base) throw new Error("cdp_endpoint is required");
  const deadline = Date.now() + timeoutMs;
  let lastError = null;
  while (Date.now() < deadline) {
    try {
      const response = await fetch(`${base}/json/list`);
      if (response.ok) {
        const targets = await response.json();
        if (Array.isArray(targets)) return targets;
      }
    } catch (error) {
      lastError = error;
    }
    await sleep(200);
  }
  throw new Error(
    `CDP endpoint unreachable at ${base}: ${lastError ? lastError.message : "timeout"}`
  );
}

function openRawWebSocket(wsUrl) {
  if (typeof globalThis.WebSocket === "function") {
    return new globalThis.WebSocket(wsUrl);
  }
  return createNodeWebSocket(wsUrl);
}

function createNodeWebSocket(wsUrl) {
  const parsed = new URL(wsUrl);
  const port = Number(parsed.port || (parsed.protocol === "wss:" ? 443 : 80));
  const path = `${parsed.pathname}${parsed.search}`;
  const key = crypto.randomBytes(16).toString("base64");
  const listeners = { open: null, message: null, error: null, close: null };
  let buffer = Buffer.alloc(0);
  let handshakeDone = false;
  let fragmentedChunks = null;
  let fragmentedOpcode = 0;

  const socket = net.createConnection({ host: parsed.hostname, port }, () => {
    const req = [
      `GET ${path} HTTP/1.1`,
      `Host: ${parsed.host}`,
      "Upgrade: websocket",
      "Connection: Upgrade",
      `Sec-WebSocket-Key: ${key}`,
      "Sec-WebSocket-Version: 13",
      "\r\n",
    ].join("\r\n");
    socket.write(req);
  });

  socket.on("error", (err) => {
    if (listeners.error) listeners.error(err);
  });
  socket.on("close", () => {
    if (listeners.close) listeners.close();
  });
  socket.on("data", (chunk) => {
    buffer = Buffer.concat([buffer, chunk]);
    if (!handshakeDone) {
      const idx = buffer.indexOf("\r\n\r\n");
      if (idx === -1) return;
      const headerText = buffer.subarray(0, idx).toString("utf8");
      if (!headerText.startsWith("HTTP/1.1 101")) {
        const err = new Error(`WebSocket handshake failed: ${headerText.split("\r\n")[0]}`);
        if (listeners.error) listeners.error(err);
        socket.destroy();
        return;
      }
      handshakeDone = true;
      buffer = buffer.subarray(idx + 4);
      if (listeners.open) listeners.open();
    }
    while (buffer.length >= 2) {
      const b0 = buffer[0];
      const b1 = buffer[1];
      const fin = (b0 & 0x80) !== 0;
      const opcode = b0 & 0x0f;
      const masked = (b1 & 0x80) !== 0;
      let payloadLen = b1 & 0x7f;
      let offset = 2;
      if (payloadLen === 126) {
        if (buffer.length < 4) return;
        payloadLen = buffer.readUInt16BE(2);
        offset = 4;
      } else if (payloadLen === 127) {
        if (buffer.length < 10) return;
        payloadLen = Number(buffer.readBigUInt64BE(2));
        offset = 10;
      }
      const maskOffset = masked ? 4 : 0;
      if (buffer.length < offset + maskOffset + payloadLen) return;
      let payload = buffer.subarray(offset + maskOffset, offset + maskOffset + payloadLen);
      if (masked) {
        const maskKey = buffer.subarray(offset, offset + 4);
        const unmasked = Buffer.allocUnsafe(payloadLen);
        for (let i = 0; i < payloadLen; i += 1) {
          unmasked[i] = payload[i] ^ maskKey[i % 4];
        }
        payload = unmasked;
      }
      buffer = buffer.subarray(offset + maskOffset + payloadLen);
      if (opcode === 0x08) {
        socket.end();
        return;
      }
      if (opcode === 0x09) {
        sendFrame(socket, 0x0a, payload);
        continue;
      }
      if (opcode === 0x0a) {
        continue;
      }
      if (opcode === 0x01 || opcode === 0x02) {
        if (fin) {
          if (listeners.message) listeners.message({ data: payload.toString("utf8") });
        } else {
          fragmentedOpcode = opcode;
          fragmentedChunks = [payload];
        }
        continue;
      }
      if (opcode === 0x00 && fragmentedChunks) {
        fragmentedChunks.push(payload);
        if (fin) {
          const full = Buffer.concat(fragmentedChunks);
          const doneOpcode = fragmentedOpcode;
          fragmentedChunks = null;
          fragmentedOpcode = 0;
          if ((doneOpcode === 0x01 || doneOpcode === 0x02) && listeners.message) {
            listeners.message({ data: full.toString("utf8") });
          }
        }
      }
    }
  });

  return {
    set onopen(fn) { listeners.open = fn; },
    set onmessage(fn) { listeners.message = fn; },
    set onerror(fn) { listeners.error = fn; },
    set onclose(fn) { listeners.close = fn; },
    send(text) {
      sendFrame(socket, 0x01, Buffer.from(String(text), "utf8"));
    },
    close() {
      try {
        sendFrame(socket, 0x08, Buffer.alloc(0));
      } catch {
        // ignore close write errors
      }
      socket.end();
    },
  };
}

function sendFrame(socket, opcode, payload) {
  const mask = crypto.randomBytes(4);
  const len = payload.length;
  let header;
  if (len < 126) {
    header = Buffer.alloc(6);
    header[0] = 0x80 | opcode;
    header[1] = 0x80 | len;
    mask.copy(header, 2);
  } else if (len < 65536) {
    header = Buffer.alloc(8);
    header[0] = 0x80 | opcode;
    header[1] = 0x80 | 126;
    header.writeUInt16BE(len, 2);
    mask.copy(header, 4);
  } else {
    header = Buffer.alloc(14);
    header[0] = 0x80 | opcode;
    header[1] = 0x80 | 127;
    header.writeBigUInt64BE(BigInt(len), 2);
    mask.copy(header, 10);
  }
  const masked = Buffer.allocUnsafe(len);
  for (let i = 0; i < len; i += 1) {
    masked[i] = payload[i] ^ mask[i % 4];
  }
  socket.write(Buffer.concat([header, masked]));
}

function createCdpClient(webSocketDebuggerUrl) {
  let nextId = 1;
  const pending = new Map();
  const eventListeners = new Map();
  const ws = openRawWebSocket(webSocketDebuggerUrl);
  const opened = new Promise((resolve, reject) => {
    ws.onopen = resolve;
    ws.onerror = (err) => reject(err instanceof Error ? err : new Error("CDP WebSocket failed"));
  });
  ws.onmessage = (event) => {
    const message = JSON.parse(event.data);
    if (message.id && pending.has(message.id)) {
      const { resolve, reject } = pending.get(message.id);
      pending.delete(message.id);
      if (message.error) {
        reject(new Error(message.error.message || JSON.stringify(message.error)));
      } else {
        resolve(message.result);
      }
      return;
    }
    if (message.method && eventListeners.has(message.method)) {
      for (const handler of eventListeners.get(message.method)) {
        handler(message.params || {});
      }
    }
  };
  ws.onclose = () => {
    for (const { reject } of pending.values()) {
      reject(new Error("CDP WebSocket closed"));
    }
    pending.clear();
  };
  return {
    async send(method, params = {}) {
      await opened;
      const id = nextId++;
      return new Promise((resolve, reject) => {
        pending.set(id, { resolve, reject });
        ws.send(JSON.stringify({ id, method, params }));
      });
    },
    on(method, handler) {
      if (!eventListeners.has(method)) eventListeners.set(method, new Set());
      eventListeners.get(method).add(handler);
      return () => eventListeners.get(method)?.delete(handler);
    },
    close() {
      ws.close();
    },
  };
}

async function connectCdp(cdpEndpoint, options = {}) {
  const timeoutMs = options.timeoutMs ?? DEFAULT_CDP_TIMEOUT_MS;
  const targets = await discoverCdpTargets(cdpEndpoint, timeoutMs);
  const pageTargets = targets.filter((t) => t.type === "page" && t.webSocketDebuggerUrl);
  let target = null;
  if (options.urlPattern instanceof RegExp) {
    target = pageTargets.find((t) => options.urlPattern.test(String(t.url || "")));
  }
  if (!target) {
    target = pageTargets[0] || targets.find((t) => Boolean(t.webSocketDebuggerUrl));
  }
  if (!target || !target.webSocketDebuggerUrl) {
    throw new Error(`no debuggable CDP page target at ${cdpEndpoint}`);
  }
  const client = createCdpClient(target.webSocketDebuggerUrl);
  return { client, target };
}

async function injectCookiesIntoCdp(cdp, cookies, fallbackUrl = null) {
  const cdpCookies = toCdpCookies(cookies, fallbackUrl);
  if (cdpCookies.length === 0) return;
  await cdp.send("Network.enable");
  await cdp.send("Network.setCookies", { cookies: cdpCookies });
}

async function collectCookiesFromCdp(cdp, defaultDomain = null) {
  await cdp.send("Network.enable");
  const result = await cdp.send("Network.getAllCookies");
  return normalizeCookieJar(result && result.cookies ? result.cookies : [], defaultDomain);
}

async function evaluateInPage(cdp, expression) {
  const result = await cdp.send("Runtime.evaluate", {
    expression,
    awaitPromise: true,
    returnByValue: true,
  });
  if (result && result.exceptionDetails) {
    const desc =
      result.exceptionDetails.exception?.description ||
      result.exceptionDetails.text ||
      "page evaluation failed";
    throw new Error(desc);
  }
  return result?.result?.value;
}

async function waitForCondition(checkFn, options = {}) {
  const intervalMs = options.intervalMs ?? DEFAULT_POLL_INTERVAL_MS;
  const timeoutMs = options.timeoutMs ?? 180_000;
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const value = await checkFn();
    if (value) return value;
    await sleep(intervalMs);
  }
  throw new Error("timed out waiting for interactive condition");
}

const sdkApi = {
  WEB_PLUGIN_PROTOCOL_VERSION,
  readPluginInput,
  emit,
  emitIdentity,
  emitCredentialsUpdated,
  emitNeedInteractive,
  emitProgress,
  emitResult,
  runPlugin,
  normalizeExpiresAt,
  normalizeCookie,
  normalizeCookieJar,
  mergeCookies,
  cookieMatchesHost,
  toCookieHeader,
  toCdpCookies,
  discoverCdpTargets,
  createCdpClient,
  connectCdp,
  injectCookiesIntoCdp,
  collectCookiesFromCdp,
  evaluateInPage,
  waitForCondition,
  sleep,
};

module.exports = sdkApi;
