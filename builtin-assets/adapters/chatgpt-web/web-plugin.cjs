#!/usr/bin/env node
/**
 * @file web-plugin.cjs — ChatGPT Web 对话适配器 v2 纯协议插件入口。
 *
 * 只消费 Rust 控制面通过 stdin 注入的上下文，只通过 stdout NDJSON 上报
 * identity / credentials_updated / need_interactive / progress / result。
 * 浏览器拉起、Profile 隔离、端口分配与接管窗口全部由 Rust 控制面负责。
 */
"use strict";

const fs = require("node:fs");
const path = require("node:path");
const { createRequire } = require("node:module");

// The packaged SDK copy is authoritative so the released .zip is self-contained.
// ASSETIWEAVE_WEB_PLUGIN_SDK remains a compatibility fallback for unpackaged hosts.
function loadWebPluginSdk() {
  if (fs.existsSync(path.join(__dirname, "web-plugin-sdk.cjs"))) {
    return require("./web-plugin-sdk.cjs");
  }
  const legacy = process.env.ASSETIWEAVE_WEB_PLUGIN_SDK;
  if (legacy && legacy.trim()) {
    return createRequire(__filename)(legacy.trim());
  }
  process.stderr.write("web-plugin-sdk.cjs is missing from the chatgpt-web package; set ASSETIWEAVE_WEB_PLUGIN_SDK for unpackaged use\n");
  process.exit(1);
}

const sdk = loadWebPluginSdk();
const site = require("./lib/site.cjs");
const http = require("./lib/http.cjs");
const cdp = require("./lib/cdp.cjs");
const { runSyncFlow } = require("./lib/sync.cjs");

function workDirOf(input) {
  const raw = typeof input.work_dir === "string" && input.work_dir.trim()
    ? input.work_dir.trim()
    : process.env.ASSETIWEAVE_HARVESTER_DIR;
  return raw && raw.trim() ? raw : process.cwd();
}

function credentialsOf(input) {
  const value = input.credentials && typeof input.credentials === "object" ? input.credentials : {};
  return {
    cookies: Array.isArray(value.cookies) ? value.cookies : [],
    user_agent: typeof value.user_agent === "string" ? value.user_agent : null,
    extra: value.extra === undefined ? null : value.extra,
  };
}

function emitAuthRequired(reason, message, baseUrl) {
  const normalized = reason === "login_required" ? "login_required" : "challenge";
  sdk.emitNeedInteractive({
    reason: normalized,
    target_url: `${baseUrl}/`,
    message,
  });
  sdk.emitResult({
    status: "error",
    error_code: normalized === "challenge" ? "challenge_required" : "session_expired",
    error_message: message,
  });
}

function emitFailure(error, baseUrl) {
  if (error && error.code === "auth_required") {
    emitAuthRequired(error.reason, error.message, baseUrl);
    return;
  }
  sdk.emitResult({
    status: "error",
    error_code: (error && error.code) || "plugin_error",
    error_message: error instanceof Error ? error.message : String(error || "plugin failed"),
  });
}

function emitIdentityOnly(identity, cookies, credentials) {
  sdk.emitIdentity(identity || {});
  sdk.emitCredentialsUpdated({
    cookies,
    user_agent: site.resolveUserAgent(credentials),
  });
  sdk.emitResult({
    status: "ok",
    cursor: { version: 1, updated_at: identity ? identity.expires_at : null },
  });
}

async function runHttp(input, action, baseUrl) {
  const credentials = credentialsOf(input);
  if (action !== "sync" && credentials.cookies.length === 0) {
    throw new site.AuthRequiredError("login_required", "no cookie snapshot stored for chatgpt.com");
  }
  const auth = await http.readSessionHttp({ sdk, credentials, baseUrl });

  if (action === "whoami" || action === "login") {
    emitIdentityOnly(auth.identity, auth.cookies, credentials);
    return;
  }

  const activeCredentials = { ...credentials, cookies: auth.cookies };
  const updateCookies = (cookies) => {
    if (Array.isArray(cookies) && cookies.length > 0) {
      auth.cookies = cookies;
      activeCredentials.cookies = cookies;
    }
  };
  const result = await runSyncFlow({
    sdk,
    workDir: workDirOf(input),
    baseUrl,
    credentials: activeCredentials,
    auth,
    cursor: input.cursor,
    listConversations: (accessToken) =>
      http.listConversationsHttp({
        sdk,
        credentials: activeCredentials,
        baseUrl,
        accessToken,
        onCookies: updateCookies,
      }),
    fetchConversation: (sessionId, accessToken) =>
      http.fetchConversationHttp({
        sdk,
        credentials: activeCredentials,
        baseUrl,
        accessToken,
        sessionId,
        onCookies: updateCookies,
      }),
  });
  sdk.emitResult({
    status: "ok",
    sessions_file: result.sessions_file,
    cursor: result.cursor,
  });
}

async function runCdp(input, action, baseUrl, mode, cdpEndpoint) {
  const credentials = credentialsOf(input);
  const client = await cdp.openPageSession({ sdk, cdpEndpoint, baseUrl, credentials });
  try {
    let session;
    if (mode === "interactive") {
      session = await cdp.waitForSessionInPage(client, sdk);
    } else {
      const page = await cdp.probePage(client, sdk);
      session = await cdp.probeSessionInPage(client, sdk);
      const combined = `${page.title || ""}\n${page.text || ""}`;
      const outcome = site.classifySessionResponse(
        session.status,
        session.headers,
        `${session.body || ""}\n${combined}`,
        session.json
      );
      if (outcome.kind === "challenge" || outcome.kind === "login_required") {
        throw new site.AuthRequiredError(outcome.kind, outcome.message, `${baseUrl}/`);
      }
      if (outcome.kind === "error") {
        throw new Error(outcome.message || "session probe failed");
      }
    }

    const identity = site.extractIdentity(session.json);
    const accessToken = site.extractAccessToken(session.json);

    if (action === "whoami" || action === "login") {
      const cookies = await cdp.collectCredentials(sdk, client, baseUrl);
      emitIdentityOnly(identity, cookies, credentials);
      return;
    }

    const result = await runSyncFlow({
      sdk,
      workDir: workDirOf(input),
      baseUrl,
      credentials,
      auth: { identity, accessToken, cookies: [] },
      cursor: input.cursor,
      listConversations: (token) => cdp.listConversationsInPage(client, sdk, token),
      fetchConversation: (sessionId, token) =>
        cdp.fetchConversationInPage(client, sdk, sessionId, token),
      collectCredentials: () => cdp.collectCredentials(sdk, client, baseUrl),
    });
    sdk.emitResult({
      status: "ok",
      sessions_file: result.sessions_file,
      cursor: result.cursor,
    });
  } finally {
    try {
      client.close();
    } catch {
      // Closing an already-closed CDP socket is harmless.
    }
  }
}

async function dispatch(input) {
  const action = String(input.action || "").trim();
  const mode = String(input.mode || "").trim();
  if (!["login", "whoami", "sync"].includes(action)) {
    throw new Error(`unsupported action: ${action}`);
  }
  if (!["http", "headless", "interactive"].includes(mode)) {
    throw new Error(`unsupported mode: ${mode}`);
  }
  const baseUrl = site.normalizeBaseUrl(input.target_url);
  sdk.emitProgress({ stage: "auth_verify", message: `chatgpt-web ${action} via ${mode}` });

  if (mode === "http") {
    await runHttp(input, action, baseUrl);
    return;
  }
  const cdpEndpoint = typeof input.cdp_endpoint === "string" ? input.cdp_endpoint.trim() : "";
  if (!cdpEndpoint) {
    throw new Error(`${mode} mode requires cdp_endpoint`);
  }
  await runCdp(input, action, baseUrl, mode, cdpEndpoint);
}

sdk.runPlugin(async (input) => {
  const baseUrl = site.normalizeBaseUrl(input.target_url);
  try {
    await dispatch(input);
  } catch (error) {
    emitFailure(error, baseUrl);
  }
});
