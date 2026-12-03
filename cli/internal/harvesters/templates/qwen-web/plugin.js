#!/usr/bin/env node
/**
 * @file plugin.js — 通义千问 (Qwen) Web Plugin v2 纯协议入口
 *
 * 通过 stdin JSON 接收 action/mode/credentials，经 stdout NDJSON 上报
 * identity / credentials_updated / need_interactive / progress / result。
 * 浏览器生命周期与 CDP 连接由 Rust 控制面与共享 SDK 托管，本文件只负责
 * 千问站点协议编排。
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
  process.stderr.write("web-plugin-sdk.cjs is missing from the qwen-web package; set ASSETIWEAVE_WEB_PLUGIN_SDK for unpackaged use\n");
  process.exit(1);
}

const sdk = loadWebPluginSdk();
const identity = require("./qwen-identity.cjs");
const protocol = require("./qwen-protocol.cjs");
const sync = require("./qwen-sync.cjs");

const LOGIN_TIMEOUT_MS = 180_000;
const INTERACTIVE_TIMEOUT_MS = 170_000;

sdk.runPlugin(async (input) => {
  const config = protocol.resolveConfig(input);
  const context = protocol.resolveCredentialContext(sdk, input, config);
  if (input.action === "whoami") return runWhoami(sdk, input, config, context);
  if (input.action === "login") return runLogin(sdk, input, config, context);
  if (input.action === "sync") return runSync(sdk, input, config, context);
  throw pluginError("unsupported_action", `unsupported qwen-web action: ${input.action}`);
});

async function runWhoami(sdk, input, config, context) {
  let cdp = null;
  try {
    if (input.mode !== "http") cdp = await connectBrowser(sdk, input, context);
    if (!protocol.hasLoginTicket(context.cookies)) {
      return emitNeedInteractive(
        sdk,
        {
          reason: "login_required",
          message: "Qwen 登录票据缺失，请先登录",
          target_url: config.siteUrl,
        },
        config
      );
    }
    const expiryFailure = protocol.ticketExpiryFailure(context.cookies, config);
    if (expiryFailure) return emitNeedInteractive(sdk, expiryFailure, config);
    const probe = await identity.probeIdentity(sdk, context);
    if (probe.failure) return emitNeedInteractive(sdk, probe.failure, config);
    if (probe.identity) sdk.emitIdentity(enrichIdentity(probe.identity, context));
    emitCredentials(sdk, context);
    return { status: "ok" };
  } finally {
    if (cdp) cdp.close();
  }
}

async function runLogin(sdk, input, config, context) {
  let cdp = null;
  try {
    if (input.mode === "http") {
      return await completeLoginFromSnapshot(sdk, config, context);
    }
    cdp = await connectBrowser(sdk, input, context);
    const deadline = Date.now() + LOGIN_TIMEOUT_MS;
    let lastTicket = "";
    let lastProbeAt = 0;
    while (Date.now() < deadline) {
      await refreshCookiesFromBrowser(sdk, cdp, context);
      const ticket = protocol.cookieValue(context.cookies, protocol.LOGIN_TICKET_COOKIE);
      const shouldProbe =
        ticket &&
        !protocol.ticketExpiryFailure(context.cookies, config) &&
        (ticket !== lastTicket || Date.now() - lastProbeAt > 5_000);
      if (shouldProbe) {
        lastTicket = ticket;
        lastProbeAt = Date.now();
        const probe = await identity.probeIdentity(sdk, context);
        if (probe.identity && !probe.failure) {
          sdk.emitIdentity(enrichIdentity(probe.identity, context));
          emitCredentials(sdk, context);
          return { status: "ok" };
        }
      }
      sdk.emitProgress({ stage: "auth_verify", message: "等待千问登录完成" });
      await sdk.sleep(500);
    }
    throw pluginError("login_timeout", "等待千问登录超时，请重新打开登录窗口");
  } finally {
    if (cdp) cdp.close();
  }
}

async function completeLoginFromSnapshot(sdk, config, context) {
  if (!protocol.hasLoginTicket(context.cookies)) {
    return emitNeedInteractive(
      sdk,
      {
        reason: "login_required",
        message: "Qwen 登录票据缺失，请在浏览器窗口中登录",
        target_url: config.siteUrl,
      },
      config
    );
  }
  const expiryFailure = protocol.ticketExpiryFailure(context.cookies, config);
  if (expiryFailure) return emitNeedInteractive(sdk, expiryFailure, config);
  const probe = await identity.probeIdentity(sdk, context);
  if (probe.failure) return emitNeedInteractive(sdk, probe.failure, config);
  if (probe.identity) sdk.emitIdentity(enrichIdentity(probe.identity, context));
  emitCredentials(sdk, context);
  return { status: "ok" };
}

async function runSync(sdk, input, config, context) {
  let cdp = null;
  try {
    if (input.mode !== "http") cdp = await connectBrowser(sdk, input, context);
    if (input.mode !== "interactive") {
      if (!protocol.hasLoginTicket(context.cookies)) {
        return emitNeedInteractive(
          sdk,
          {
            reason: "login_required",
            message: "Qwen 登录票据缺失，请先登录",
            target_url: config.siteUrl,
          },
          config
        );
      }
      const expiryFailure = protocol.ticketExpiryFailure(context.cookies, config);
      if (expiryFailure) return emitNeedInteractive(sdk, expiryFailure, config);
    }

    const runOnce = () => {
      if (input.mode === "interactive") {
        if (!protocol.hasLoginTicket(context.cookies)) {
          return Promise.resolve({
            failure: {
              reason: "login_required",
              message: "Qwen 登录票据缺失，请先登录",
              target_url: config.siteUrl,
            },
          });
        }
        const expiryFailure = protocol.ticketExpiryFailure(context.cookies, config);
        if (expiryFailure) return Promise.resolve({ failure: expiryFailure });
      }
      return sync.syncSessions(sdk, context, {
        workDir: input.work_dir,
        full: process.env.ASSETIWEAVE_FULL_REPARSE === "1",
        progress: (progress) => sdk.emitProgress(progress),
      });
    };
    const result =
      input.mode === "interactive"
        ? await runInteractiveWithRetry(sdk, cdp, context, runOnce)
        : await runOnce();
    if (result.failure) return emitNeedInteractive(sdk, result.failure, config);
    if (cdp) await refreshCookiesFromBrowser(sdk, cdp, context);
    emitCredentials(sdk, context);
    return {
      status: "ok",
      sessions_file: sync.SESSIONS_FILE,
      cursor: result.cursor,
      diagnostics: result.diagnostics,
    };
  } finally {
    if (cdp) cdp.close();
  }
}

async function runInteractiveWithRetry(sdk, cdp, context, runOnce) {
  const deadline = Date.now() + INTERACTIVE_TIMEOUT_MS;
  let lastFailure = null;
  while (Date.now() < deadline) {
    const result = await runOnce();
    if (!result.failure) return result;
    lastFailure = result.failure;
    sdk.emitProgress({
      stage: "interactive",
      message: lastFailure.message || "等待完成风控验证",
    });
    if (cdp) await refreshCookiesFromBrowser(sdk, cdp, context);
    await sdk.sleep(700);
  }
  return {
    failure: lastFailure || {
      reason: "login_required",
      message: "交互验证超时，请重新登录",
      target_url: context.config.siteUrl,
    },
  };
}

async function connectBrowser(sdk, input, context) {
  if (!input.cdp_endpoint) {
    throw pluginError("cdp_endpoint_missing", "headless/interactive mode requires cdp_endpoint");
  }
  const { client } = await sdk.connectCdp(input.cdp_endpoint);
  try {
    await sdk.injectCookiesIntoCdp(client, context.cookies, context.config.siteUrl);
  } catch {
    // The isolated profile may already own the session; cookie injection is best effort.
  }
  await refreshCookiesFromBrowser(sdk, client, context);
  return client;
}

async function refreshCookiesFromBrowser(sdk, cdp, context) {
  const collected = await sdk.collectCookiesFromCdp(cdp, "qianwen.com");
  context.cookies = sdk.mergeCookies(context.cookies, collected, "qianwen.com");
  context.cna = protocol.cookieValue(context.cookies, "cna");
}

function emitCredentials(sdk, context) {
  sdk.emitCredentialsUpdated({
    cookies: context.cookies,
    user_agent: context.userAgent,
    extra: context.extra === null ? undefined : context.extra,
    default_domain: "qianwen.com",
  });
}

function emitNeedInteractive(sdk, failure, config) {
  const reason = failure.reason === "login_required" ? "login_required" : "challenge";
  const message =
    failure.message ||
    (reason === "challenge"
      ? "Qwen 触发风控验证，需要交互后继续"
      : "Qwen 登录已失效，需要重新登录");
  sdk.emitNeedInteractive({
    reason,
    target_url: failure.target_url || config.siteUrl,
    message,
  });
  sdk.emitResult({
    status: "error",
    error_code: reason === "challenge" ? "challenge_required" : "session_expired",
    error_message: message,
  });
  return { emittedResult: true };
}

function enrichIdentity(identity, context) {
  const expires = identity.expires_at || protocol.loginTicketExpiresAt(context.cookies);
  const expiresAt = expires ? new Date(expires) : null;
  return {
    ...identity,
    expires_at:
      expiresAt && !Number.isNaN(expiresAt.getTime()) ? expiresAt.toISOString() : null,
  };
}

function pluginError(code, message) {
  const error = new Error(message);
  error.code = code;
  return error;
}
