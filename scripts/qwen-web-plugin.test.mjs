import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import http from "node:http";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";

const repositoryRoot = path.resolve(import.meta.dirname, "..");
const pluginPath = path.join(repositoryRoot, "builtin-assets/adapters/qwen-web/plugin.js");
const sdkPath = path.join(repositoryRoot, "builtin-assets/adapters/common/web-plugin-sdk.cjs");
const adapterDir = path.join(repositoryRoot, "builtin-assets/adapters/qwen-web");

test("qwen-web manifest declares the v2 plugin protocol and drops legacy probe scripts", () => {
  const manifest = JSON.parse(fs.readFileSync(path.join(adapterDir, "conversation-adapter.json"), "utf8"));
  assert.equal(manifest.web_plugin_protocol, 2);
  assert.equal(manifest.web_runtime?.entry, "plugin.js");
  assert.equal(manifest.site_url, "https://www.qianwen.com/");
  assert.ok(manifest.target_domains.includes("qianwen.com"));
  assert.deepEqual([...manifest.web_capabilities].sort(), ["login", "sync", "whoami"]);
  assert.deepEqual([...manifest.web_modes].sort(), ["headless", "http", "interactive"]);
  assert.equal(fs.existsSync(path.join(adapterDir, "scripts/auth-refresh.cjs")), false);
  assert.equal(fs.existsSync(path.join(adapterDir, "scripts/harvest.js")), false);
  assert.equal(fs.existsSync(path.join(adapterDir, "requests")), false);
});

test("qwen-web whoami reports identity and writes back the complete cookie jar", async () => {
  const stub = await startHttpStub({
    identity: {
      data: {
        userInfo: {
          userId: "uid-qwen-001",
          nickname: "千问测试用户",
          avatarUrl: "https://example.test/avatar.png",
        },
      },
    },
  });
  try {
    const result = await runQwenPlugin(stub.baseUrl, {
      action: "whoami",
      mode: "http",
      credentials: credentialsFixture(),
    });
    assert.equal(result.status, 0, result.stderr);
    const events = parseEvents(result.stdout);
    const identity = events.find((event) => event.type === "identity");
    assert.equal(identity.account_identifier, "uid-qwen-001");
    assert.equal(identity.display_name, "千问测试用户");
    assert.equal(identity.avatar_url, "https://example.test/avatar.png");

    const credentials = events.find((event) => event.type === "credentials_updated");
    assert.ok(credentials, "credentials_updated event is required");
    assert.ok(credentials.cookies.some((cookie) => cookie.name === "tongyi_sso_ticket"));
    assert.ok(credentials.cookies.some((cookie) => cookie.name === "cna"));
    assert.equal(credentials.user_agent, "Mozilla/5.0 test");

    const final = events.find((event) => event.type === "result");
    assert.equal(final.status, "ok");
    assert.equal(events.some((event) => event.type === "need_interactive"), false);
  } finally {
    await stub.close();
  }
});

test("qwen-web sync skips unchanged sessions and writes normalized sessions", async () => {
  const workDir = mkdtempSync(path.join(tmpdir(), "assetiweave-qwen-sync-"));
  try {
    fs.mkdirSync(path.join(workDir, "output", "normalized"), { recursive: true });
    fs.writeFileSync(
      path.join(workDir, "output", "normalized", "sessions.json"),
      JSON.stringify({
        sessions: [{
          external_id: "s-unchanged",
          title: "Cached title",
          updated_at: "2026-01-01T00:00:00Z",
          turns: [{ turn_index: 0, user_text: "cached", parts: [] }],
        }],
      })
    );
    const stub = await startHttpStub({
      list: [
        {
          session_id: "s-unchanged",
          title: "Remote title must be ignored",
          update_time: "2026-01-01T00:00:00Z",
          create_time: "2025-12-31T00:00:00Z",
        },
        {
          session_id: "s-new",
          title: "New session",
          update_time: "2026-02-02T00:00:00Z",
          create_time: "2026-02-01T00:00:00Z",
        },
      ],
      details: {
        "s-new": [{
          req_id: "round-new",
          create_time: "2026-02-01T00:00:00Z",
          update_time: "2026-02-02T00:00:00Z",
          request_messages: [{ content: "新问题" }],
          qwen_response_messages: [
            { role: "assistant", contentType: "text", content: "新回答" },
          ],
        }],
      },
    });
    try {
      const result = await runQwenPlugin(stub.baseUrl, {
        action: "sync",
        mode: "http",
        work_dir: workDir,
        credentials: credentialsFixture(),
      });
      assert.equal(result.status, 0, result.stderr);
      const events = parseEvents(result.stdout);
      assert.equal(stub.state.detailCalls["s-unchanged"] || 0, 0);
      assert.equal(stub.state.detailCalls["s-new"], 1);

      const final = events.find((event) => event.type === "result");
      assert.equal(final.status, "ok");
      assert.equal(final.sessions, undefined, "result must stay lightweight and omit inline sessions");
      assert.equal(final.sessions_file, "output/normalized/sessions.json");
      assert.equal(final.cursor.session_count, 2);

      const written = JSON.parse(
        fs.readFileSync(path.join(workDir, final.sessions_file), "utf8")
      );
      assert.equal(written.sessions.length, 2);
      assert.equal(written.sessions[0].external_id, "s-unchanged");
      assert.equal(written.sessions[0].title, "Cached title");
      assert.equal(written.sessions[1].turns[0].user_text, "新问题");
      assert.equal(written.sessions[1].turns[0].parts[0].text, "新回答");
      assert.match(written.sessions[1].source_fingerprint, /^[0-9a-f]{64}$/);
      assert.deepEqual(
        JSON.parse(written.sessions[1].turns[0].parts[0].metadata_json).content_card,
        { type: "answer", format: "markdown" }
      );
    } finally {
      await stub.close();
    }
  } finally {
    rmSync(workDir, { force: true, recursive: true });
  }
});

test("qwen-web sync falls back to the v1 session list endpoint", async () => {
  const workDir = mkdtempSync(path.join(tmpdir(), "assetiweave-qwen-v1-"));
  try {
    const stub = await startHttpStub({
      disableV2List: true,
      list: [{
        session_id: "s-v1",
        title: "Legacy API",
        update_time: "2026-03-01T00:00:00Z",
      }],
      details: {
        "s-v1": [{
          req_id: "round-v1",
          request_messages: [{ content: "v1 question" }],
          qwen_response_messages: [{ role: "assistant", contentType: "text", content: "v1 answer" }],
        }],
      },
    });
    try {
      const result = await runQwenPlugin(stub.baseUrl, {
        action: "sync",
        mode: "http",
        work_dir: workDir,
        credentials: credentialsFixture(),
      });
      assert.equal(result.status, 0, result.stderr);
      const final = parseEvents(result.stdout).find((event) => event.type === "result");
      assert.equal(final.status, "ok");
      const written = JSON.parse(
        fs.readFileSync(path.join(workDir, final.sessions_file), "utf8")
      );
      assert.equal(written.sessions[0].external_id, "s-v1");
      assert.equal(written.sessions[0].turns[0].parts[0].text, "v1 answer");
      assert.match(written.sessions[0].source_fingerprint, /^[0-9a-f]{64}$/);
    } finally {
      await stub.close();
    }
  } finally {
    rmSync(workDir, { force: true, recursive: true });
  }
});

test("qwen-web sync reports challenge without writing sessions", async () => {
  const workDir = mkdtempSync(path.join(tmpdir(), "assetiweave-qwen-challenge-"));
  try {
    const stub = await startHttpStub({ challenge: true });
    try {
      const result = await runQwenPlugin(stub.baseUrl, {
        action: "sync",
        mode: "http",
        work_dir: workDir,
        credentials: credentialsFixture(),
      });
      assert.equal(result.status, 0, result.stderr);
      const events = parseEvents(result.stdout);
      const need = events.find((event) => event.type === "need_interactive");
      assert.equal(need.reason, "challenge");
      const final = events.find((event) => event.type === "result");
      assert.equal(final.status, "error");
      assert.equal(final.error_code, "challenge_required");
      assert.equal(fs.existsSync(path.join(workDir, "output", "normalized", "sessions.json")), false);
    } finally {
      await stub.close();
    }
  } finally {
    rmSync(workDir, { force: true, recursive: true });
  }
});

test("qwen-web sync reports login_required for an expired hard-TTL ticket", async () => {
  const workDir = mkdtempSync(path.join(tmpdir(), "assetiweave-qwen-ttl-"));
  try {
    const stub = await startHttpStub({});
    try {
      const credentials = credentialsFixture();
      credentials.cookies[0].expires_at = "2020-01-01T00:00:00Z";
      const result = await runQwenPlugin(stub.baseUrl, {
        action: "sync",
        mode: "http",
        work_dir: workDir,
        credentials,
      });
      assert.equal(result.status, 0, result.stderr);
      const events = parseEvents(result.stdout);
      const need = events.find((event) => event.type === "need_interactive");
      assert.equal(need.reason, "login_required");
      assert.equal(stub.state.listCalls, 0);
    } finally {
      await stub.close();
    }
  } finally {
    rmSync(workDir, { force: true, recursive: true });
  }
});

test("qwen-web sync reports login_required on HTTP 401", async () => {
  const workDir = mkdtempSync(path.join(tmpdir(), "assetiweave-qwen-401-"));
  try {
    const stub = await startHttpStub({ loginRequired: true });
    try {
      const result = await runQwenPlugin(stub.baseUrl, {
        action: "sync",
        mode: "http",
        work_dir: workDir,
        credentials: credentialsFixture(),
      });
      assert.equal(result.status, 0, result.stderr);
      const need = parseEvents(result.stdout).find((event) => event.type === "need_interactive");
      assert.equal(need.reason, "login_required");
    } finally {
      await stub.close();
    }
  } finally {
    rmSync(workDir, { force: true, recursive: true });
  }
});

test("qwen-web interactive sync resumes after the slider challenge is cleared", async () => {
  const workDir = mkdtempSync(path.join(tmpdir(), "assetiweave-qwen-interactive-"));
  const stub = await startHttpStub({
    challengeUntilX5sec: true,
    list: [{
      session_id: "s-interactive",
      title: "After challenge",
      update_time: "2026-04-01T00:00:00Z",
    }],
    details: {
      "s-interactive": [{
        req_id: "round-interactive",
        request_messages: [{ content: "challenge question" }],
        qwen_response_messages: [{ role: "assistant", contentType: "text", content: "challenge answer" }],
      }],
    },
  });
  const cdp = await startCdpStub(() => {
    if (Date.now() < cdp.x5secAt) return [];
    return [{ name: "x5sec", value: "cleared", domain: "qianwen.com", path: "/", secure: true }];
  });
  cdp.x5secAt = Date.now() + 250;
  try {
    const result = await runQwenPlugin(stub.baseUrl, {
      action: "sync",
      mode: "interactive",
      work_dir: workDir,
      cdp_endpoint: cdp.endpoint,
      credentials: credentialsFixture(),
    });
    assert.equal(result.status, 0, result.stderr);
    const events = parseEvents(result.stdout);
    const final = events.find((event) => event.type === "result");
    assert.equal(final.status, "ok");
    const written = JSON.parse(fs.readFileSync(path.join(workDir, final.sessions_file), "utf8"));
    assert.equal(written.sessions[0].external_id, "s-interactive");
    const credentials = events.find((event) => event.type === "credentials_updated");
    assert.ok(credentials.cookies.some((cookie) => cookie.name === "x5sec"));
    assert.equal(events.some((event) => event.type === "need_interactive"), false);
  } finally {
    await cdp.close();
    await stub.close();
    rmSync(workDir, { force: true, recursive: true });
  }
});

test("qwen-web interactive sync recovers from an expired hard-TTL ticket via CDP login", async () => {
  const workDir = mkdtempSync(path.join(tmpdir(), "assetiweave-qwen-ttl-interactive-"));
  const stub = await startHttpStub({
    list: [{
      session_id: "s-relogin",
      title: "After relogin",
      update_time: "2026-04-02T00:00:00Z",
    }],
    details: {
      "s-relogin": [{
        req_id: "round-relogin",
        request_messages: [{ content: "expired ticket q" }],
        qwen_response_messages: [{ role: "assistant", contentType: "text", content: "expired ticket a" }],
      }],
    },
  });
  const cdp = await startCdpStub(() => {
    if (Date.now() < cdp.freshAt) return [];
    return [
      {
        name: "tongyi_sso_ticket",
        value: "fresh-ticket",
        domain: "qianwen.com",
        path: "/",
        secure: true,
        http_only: true,
        expires: Math.floor(Date.now() / 1000) + 86400,
      },
      { name: "cna", value: "fresh-cna", domain: "qianwen.com", path: "/", secure: true },
    ];
  });
  cdp.freshAt = Date.now() + 250;
  try {
    const expired = credentialsFixture();
    expired.cookies[0].expires_at = "2020-01-01T00:00:00Z";
    const result = await runQwenPlugin(stub.baseUrl, {
      action: "sync",
      mode: "interactive",
      work_dir: workDir,
      cdp_endpoint: cdp.endpoint,
      credentials: expired,
    });
    assert.equal(result.status, 0, result.stderr);
    const events = parseEvents(result.stdout);
    const final = events.find((event) => event.type === "result");
    assert.equal(final.status, "ok");
    const written = JSON.parse(fs.readFileSync(path.join(workDir, final.sessions_file), "utf8"));
    assert.equal(written.sessions[0].external_id, "s-relogin");
    const credentials = events.find((event) => event.type === "credentials_updated");
    assert.ok(credentials.cookies.some((c) => c.name === "tongyi_sso_ticket" && c.value === "fresh-ticket"));
    assert.equal(events.some((event) => event.type === "need_interactive"), false);
  } finally {
    await cdp.close();
    await stub.close();
    rmSync(workDir, { force: true, recursive: true });
  }
});

test("qwen-web login waits for the browser ticket and reports identity", async () => {
  const stub = await startHttpStub({
    identity: {
      data: {
        memberInfo: {
          memberId: "qwen-uid-login",
          nickName: "登录用户",
          headImg: "https://example.test/login.png",
        },
      },
    },
  });
  const cdp = await startCdpStub(() => {
    if (Date.now() < cdp.ticketAt) return [];
    return [
      { name: "tongyi_sso_ticket", value: "ticket-login", domain: "qianwen.com", path: "/", secure: true, http_only: true },
      { name: "cna", value: "cna-login", domain: "qianwen.com", path: "/", secure: true },
    ];
  });
  cdp.ticketAt = Date.now() + 250;
  try {
    const result = await runQwenPlugin(stub.baseUrl, {
      action: "login",
      mode: "interactive",
      cdp_endpoint: cdp.endpoint,
      credentials: { cookies: [], user_agent: "Mozilla/5.0 login test", extra: null },
    });
    assert.equal(result.status, 0, result.stderr);
    const events = parseEvents(result.stdout);
    const identity = events.find((event) => event.type === "identity");
    assert.equal(identity.account_identifier, "qwen-uid-login");
    assert.equal(identity.display_name, "登录用户");
    const credentials = events.find((event) => event.type === "credentials_updated");
    assert.ok(credentials.cookies.some((cookie) => cookie.name === "tongyi_sso_ticket"));
    assert.ok(credentials.cookies.some((cookie) => cookie.name === "cna"));
    assert.equal(events.find((event) => event.type === "result").status, "ok");
  } finally {
    await cdp.close();
    await stub.close();
  }
});

function credentialsFixture() {
  return {
    cookies: [
      {
        name: "tongyi_sso_ticket",
        value: "ticket-abc",
        domain: "qianwen.com",
        path: "/",
        secure: true,
        http_only: true,
        expires_at: "2030-01-01T00:00:00Z",
      },
      {
        name: "cna",
        value: "cna-123",
        domain: "qianwen.com",
        path: "/",
        secure: true,
      },
    ],
    user_agent: "Mozilla/5.0 test",
    extra: null,
  };
}

function runQwenPlugin(baseUrl, overrides) {
  const workDir = overrides.work_dir || mkdtempSync(path.join(tmpdir(), "assetiweave-qwen-work-"));
  const input = {
    protocol_version: 2,
    site_id: "qwen-web",
    account_id: "acc-qwen",
    target_url: "https://www.qianwen.com/",
    cursor: null,
    work_dir: workDir,
    ...overrides,
  };
  return new Promise((resolve, reject) => {
    const child = spawn(process.execPath, [pluginPath], {
      env: {
        ...process.env,
        ASSETIWEAVE_WEB_PLUGIN_SDK: sdkPath,
        ASSETIWEAVE_QWEN_API_BASE: baseUrl,
        ASSETIWEAVE_QWEN_PROBE_BASE: baseUrl,
        ASSETIWEAVE_QWEN_SITE_URL: "https://www.qianwen.com/",
      },
      stdio: ["pipe", "pipe", "pipe"],
    });
    let stdout = "";
    let stderr = "";
    child.stdout.setEncoding("utf8");
    child.stderr.setEncoding("utf8");
    child.stdout.on("data", (chunk) => {
      stdout += chunk;
    });
    child.stderr.on("data", (chunk) => {
      stderr += chunk;
    });
    const timer = setTimeout(() => child.kill("SIGKILL"), 25_000);
    child.on("error", (error) => {
      clearTimeout(timer);
      reject(error);
    });
    child.on("close", (status) => {
      clearTimeout(timer);
      resolve({ status, stdout, stderr });
    });
    child.stdin.end(`${JSON.stringify(input)}\n`);
  });
}

function parseEvents(stdout) {
  return String(stdout || "")
    .trim()
    .split("\n")
    .filter(Boolean)
    .map((line) => JSON.parse(line));
}

async function startHttpStub(state) {
  const store = {
    identity: null,
    list: [],
    details: {},
    challenge: false,
    challengeUntilX5sec: false,
    loginRequired: false,
    disableV2List: false,
    listCalls: 0,
    detailCalls: {},
    ...state,
  };
  const server = http.createServer(async (request, response) => {
    const url = new URL(request.url, "http://127.0.0.1");
    const cookie = String(request.headers.cookie || "");
    if (url.pathname === "/growth/user/benefit/user/member/info" || url.pathname === "/api/v1/user/info") {
      if (store.loginRequired || !cookie.includes("tongyi_sso_ticket=")) {
        return sendJson(response, 401, { success: false, code: "LoginRequired", msg: "登录已过期" });
      }
      return sendJson(response, 200, store.identity || { data: {} });
    }
    if (url.pathname === "/api/v2/user/info" || url.pathname === "/api/v1/user/current") {
      return sendJson(response, 404, { success: false });
    }
    if (url.pathname === "/api/v2/session/page/list" && !store.disableV2List) {
      store.listCalls += 1;
      if (store.loginRequired) {
        return sendJson(response, 401, { success: false, code: "LoginRequired", msg: "登录已过期" });
      }
      if (store.challenge || (store.challengeUntilX5sec && !cookie.includes("x5sec="))) {
        return sendJson(response, 200, { success: false, baxia: true, data: { list: [] } });
      }
      return sendJson(response, 200, { success: true, data: { list: store.list, nextCursor: null, hasMore: false } });
    }
    if (url.pathname === "/api/v1/session/list") {
      store.listCalls += 1;
      if (store.loginRequired) {
        return sendJson(response, 401, { success: false, code: "LoginRequired" });
      }
      if (store.challenge || (store.challengeUntilX5sec && !cookie.includes("x5sec="))) {
        return sendJson(response, 200, { success: false, baxia: true, data: { list: [] } });
      }
      return sendJson(response, 200, { success: true, data: { list: store.list } });
    }
    if (url.pathname === "/api/v1/session/msg/list") {
      const sessionId = url.searchParams.get("session_id");
      store.detailCalls[sessionId] = (store.detailCalls[sessionId] || 0) + 1;
      if (store.loginRequired) {
        return sendJson(response, 401, { success: false, code: "LoginRequired" });
      }
      return sendJson(response, 200, {
        success: true,
        data: { list: store.details[sessionId] || [] },
      });
    }
    return sendJson(response, 404, { success: false });
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const address = server.address();
  return {
    baseUrl: `http://127.0.0.1:${address.port}`,
    state: store,
    close: () => new Promise((resolve) => server.close(resolve)),
  };
}

function sendJson(response, status, payload) {
  response.writeHead(status, { "content-type": "application/json" });
  response.end(JSON.stringify(payload));
}

async function startCdpStub(cookiesProvider) {
  const sockets = new Set();
  const server = http.createServer((request, response) => {
    if (request.url === "/json/list") {
      const address = server.address();
      response.writeHead(200, { "content-type": "application/json" });
      response.end(JSON.stringify([{
        id: "page-qwen",
        type: "page",
        url: "https://www.qianwen.com/",
        webSocketDebuggerUrl: `ws://127.0.0.1:${address.port}/devtools/page/qwen`,
      }]));
      return;
    }
    response.writeHead(404);
    response.end();
  });
  server.on("upgrade", (request, socket) => {
    sockets.add(socket);
    socket.on("close", () => sockets.delete(socket));
    const key = request.headers["sec-websocket-key"];
    const accept = crypto
      .createHash("sha1")
      .update(`${key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`)
      .digest("base64");
    socket.write([
      "HTTP/1.1 101 Switching Protocols",
      "Upgrade: websocket",
      "Connection: Upgrade",
      `Sec-WebSocket-Accept: ${accept}`,
      "\r\n",
    ].join("\r\n"));
    let buffer = Buffer.alloc(0);
    socket.on("data", (chunk) => {
      buffer = Buffer.concat([buffer, chunk]);
      const parsed = drainClientFrames(buffer);
      buffer = parsed.remaining;
      for (const frame of parsed.frames) {
        if (frame.opcode === 0x08) {
          socket.end();
          return;
        }
        if (frame.opcode !== 0x01) continue;
        const message = JSON.parse(frame.payload.toString("utf8"));
        const result = cdpResult(message.method, cookiesProvider);
        socket.write(makeServerFrame(
          0x01,
          true,
          Buffer.from(JSON.stringify({ id: message.id, result }), "utf8")
        ));
      }
    });
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const address = server.address();
  return {
    endpoint: `http://127.0.0.1:${address.port}`,
    x5secAt: 0,
    ticketAt: 0,
    close: () => {
      for (const socket of sockets) socket.destroy();
      return new Promise((resolve) => server.close(resolve));
    },
  };
}

function cdpResult(method, cookiesProvider) {
  if (method === "Network.getAllCookies") {
    return { cookies: cookiesProvider() };
  }
  return {};
}

function drainClientFrames(input) {
  let buffer = input;
  const frames = [];
  while (buffer.length >= 2) {
    const b0 = buffer[0];
    const b1 = buffer[1];
    const opcode = b0 & 0x0f;
    const masked = (b1 & 0x80) !== 0;
    let length = b1 & 0x7f;
    let offset = 2;
    if (length === 126) {
      if (buffer.length < 4) break;
      length = buffer.readUInt16BE(2);
      offset = 4;
    } else if (length === 127) {
      if (buffer.length < 10) break;
      length = Number(buffer.readBigUInt64BE(2));
      offset = 10;
    }
    const maskOffset = masked ? 4 : 0;
    if (buffer.length < offset + maskOffset + length) break;
    let payload = Buffer.from(buffer.subarray(offset + maskOffset, offset + maskOffset + length));
    if (masked) {
      const mask = buffer.subarray(offset, offset + 4);
      for (let index = 0; index < payload.length; index += 1) {
        payload[index] ^= mask[index % 4];
      }
    }
    buffer = buffer.subarray(offset + maskOffset + length);
    frames.push({ opcode, payload });
  }
  return { frames, remaining: buffer };
}

function makeServerFrame(opcode, fin, payload) {
  const header = Buffer.alloc(2);
  header[0] = (fin ? 0x80 : 0x00) | opcode;
  if (payload.length < 126) {
    header[1] = payload.length;
    return Buffer.concat([header, payload]);
  }
  if (payload.length < 65536) {
    header[1] = 126;
    const extended = Buffer.alloc(2);
    extended.writeUInt16BE(payload.length, 0);
    return Buffer.concat([header, extended, payload]);
  }
  header[1] = 127;
  const extended = Buffer.alloc(8);
  extended.writeBigUInt64BE(BigInt(payload.length), 0);
  return Buffer.concat([header, extended, payload]);
}
