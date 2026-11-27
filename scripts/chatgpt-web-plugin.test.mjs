import assert from "node:assert/strict";
import crypto from "node:crypto";
import fs from "node:fs";
import http from "node:http";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { spawn } from "node:child_process";
import test from "node:test";

const repositoryRoot = path.resolve(import.meta.dirname, "..");
const adapterDir = path.join(repositoryRoot, "builtin-assets", "adapters", "chatgpt-web");
const pluginPath = path.join(adapterDir, "web-plugin.cjs");
const sdkPath = path.join(repositoryRoot, "builtin-assets", "adapters", "common", "web-plugin-sdk.cjs");

const SESSION_COOKIE = {
  name: "sid",
  value: "good-cookie",
  domain: "127.0.0.1",
  path: "/",
  http_only: true,
  secure: false,
};

function runPlugin(input) {
  return new Promise((resolve) => {
    const child = spawn(process.execPath, [pluginPath], {
      env: { ...process.env, ASSETIWEAVE_WEB_PLUGIN_SDK: sdkPath },
    });
    let stdout = "";
    let stderr = "";
    const timer = setTimeout(() => child.kill("SIGKILL"), 30_000);
    child.stdout.on("data", (chunk) => {
      stdout += chunk.toString("utf8");
    });
    child.stderr.on("data", (chunk) => {
      stderr += chunk.toString("utf8");
    });
    child.on("close", (status) => {
      clearTimeout(timer);
      const events = stdout
        .trim()
        .split("\n")
        .filter(Boolean)
        .map((line) => JSON.parse(line));
      resolve({ result: { status, stderr }, events });
    });
    child.stdin.end(`${JSON.stringify({ protocol_version: 2, ...input })}\n`);
  });
}

function firstEvent(events, type) {
  return events.find((event) => event.type === type);
}

function lastEvent(events, type) {
  return [...events].reverse().find((event) => event.type === type);
}

function conversationFixture({ id, title, updatedAt, prompt, answer }) {
  return {
    id,
    title,
    create_time: updatedAt - 60,
    update_time: updatedAt,
    current_node: `${id}-answer`,
    default_model_slug: "gpt-4o",
    mapping: {
      [`${id}-root`]: { id: `${id}-root`, parent: null, message: null },
      [`${id}-prompt`]: {
        id: `${id}-prompt`,
        parent: `${id}-root`,
        message: {
          id: `${id}-prompt`,
          author: { role: "user" },
          create_time: updatedAt - 30,
          content: { content_type: "text", parts: [prompt] },
        },
      },
      [`${id}-answer`]: {
        id: `${id}-answer`,
        parent: `${id}-prompt`,
        message: {
          id: `${id}-answer`,
          author: { role: "assistant" },
          create_time: updatedAt - 20,
          update_time: updatedAt,
          content: { content_type: "text", parts: [answer] },
          metadata: { model_slug: "gpt-4o" },
        },
      },
    },
  };
}

async function withHttpStub(handler, run) {
  const server = http.createServer(handler);
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  const baseUrl = `http://127.0.0.1:${port}`;
  try {
    return await run(baseUrl);
  } finally {
    server.closeAllConnections?.();
    await new Promise((resolve) => server.close(resolve));
  }
}

function makeTempDir(tag) {
  return mkdtempSync(path.join(tmpdir(), `assetiweave-chatgpt-${tag}-`));
}

test("http whoami reports identity and refreshes cookie jar", async () => {
  await withHttpStub(async (request, response) => {
    assert.equal(request.url, "/api/auth/session");
    response.writeHead(200, {
      "content-type": "application/json",
      "set-cookie": "cf_clearance=fresh-clearance; Path=/; HttpOnly; SameSite=None",
    });
    response.end(
      JSON.stringify({
        accessToken: "access-token-1",
        expires: "2026-12-31T00:00:00.000Z",
        user: {
          email: "alice@example.com",
          name: "Alice",
          image: "https://cdn.example.com/alice.png",
        },
      })
    );
  }, async (baseUrl) => {
    const workDir = makeTempDir("whoami");
    try {
      const { result, events } = await runPlugin({
        action: "whoami",
        mode: "http",
        target_url: `${baseUrl}/`,
        account_id: "acc-1",
        site_id: "chatgpt-web",
        work_dir: workDir,
        credentials: { cookies: [SESSION_COOKIE] },
      });
      assert.equal(result.status, 0, result.stderr);
      assert.deepEqual(firstEvent(events, "identity"), {
        type: "identity",
        account_identifier: "alice@example.com",
        display_name: "Alice",
        avatar_url: "https://cdn.example.com/alice.png",
        expires_at: "2026-12-31T00:00:00.000Z",
      });
      const credentials = firstEvent(events, "credentials_updated");
      assert.ok(credentials);
      assert.ok(credentials.cookies.some((cookie) => cookie.name === "cf_clearance"));
      assert.ok(credentials.cookies.some((cookie) => cookie.name === "sid"));
      assert.equal(lastEvent(events, "result").status, "ok");
    } finally {
      rmSync(workDir, { force: true, recursive: true });
    }
  });
});

test("http sync skips unchanged cached conversations and writes normalized sessions", async () => {
  const updatedOne = 1_700_000_100;
  const updatedTwo = 1_700_000_200;
  const detailCalls = [];
  await withHttpStub(async (request, response) => {
    if (request.url === "/api/auth/session") {
      response.writeHead(200, { "content-type": "application/json" });
      response.end(JSON.stringify({ accessToken: "token", user: { email: "alice@example.com" } }));
      return;
    }
    if (request.url.startsWith("/backend-api/conversations?")) {
      response.writeHead(200, { "content-type": "application/json" });
      response.end(
        JSON.stringify({
          total: 2,
          items: [
            { id: "s1", title: "One (list)", update_time: updatedOne, create_time: updatedOne - 60 },
            { id: "s2", title: "Two", update_time: updatedTwo, create_time: updatedTwo - 60 },
          ],
        })
      );
      return;
    }
    if (request.url.startsWith("/backend-api/conversation/")) {
      const id = decodeURIComponent(request.url.split("/").pop());
      detailCalls.push(id);
      response.writeHead(200, { "content-type": "application/json" });
      response.end(
        JSON.stringify(
          conversationFixture({
            id,
            title: `Title ${id}`,
            updatedAt: id === "s1" ? updatedOne : updatedTwo,
            prompt: `prompt ${id}`,
            answer: `answer ${id}`,
          })
        )
      );
      return;
    }
    response.writeHead(404);
    response.end("not found");
  }, async (baseUrl) => {
    const workDir = makeTempDir("sync");
    try {
      writeFileSync(
        path.join(workDir, "sessions.json"),
        JSON.stringify({
          sessions: [{
            external_id: "s1",
            title: "Cached One",
            updated_at: new Date(updatedOne * 1000).toISOString(),
            turns: [{
              turn_index: 0,
              user_text: "cached prompt",
              parts: [{ role: "assistant", kind: "text", text: "cached answer" }],
            }],
          }],
        })
      );

      const { result, events } = await runPlugin({
        action: "sync",
        mode: "http",
        target_url: `${baseUrl}/`,
        account_id: "acc-1",
        site_id: "chatgpt-web",
        work_dir: workDir,
        credentials: { cookies: [SESSION_COOKIE] },
      });
      assert.equal(result.status, 0, result.stderr);
      assert.deepEqual(detailCalls, ["s2"], "unchanged s1 must not refetch details");

      const output = lastEvent(events, "result");
      assert.equal(output.status, "ok");
      assert.equal(output.sessions_file, "sessions.json");
      assert.equal(output.cursor.changed_sessions, 1);

      const persisted = JSON.parse(fs.readFileSync(path.join(workDir, "sessions.json"), "utf8"));
      assert.equal(persisted.sessions.length, 2);
      const cached = persisted.sessions.find((session) => session.external_id === "s1");
      const refreshed = persisted.sessions.find((session) => session.external_id === "s2");
      assert.equal(cached.title, "Cached One");
      assert.equal(refreshed.title, "Title s2");
      assert.equal(refreshed.turns[0].user_text, "prompt s2");
      assert.equal(refreshed.turns[0].parts[0].text, "answer s2");
      assert.match(refreshed.source_fingerprint, /^[0-9a-f]{64}$/);
    } finally {
      rmSync(workDir, { force: true, recursive: true });
    }
  });
});

test("http cloudflare 403 reports need_interactive challenge", async () => {
  await withHttpStub(async (_request, response) => {
    response.writeHead(403, {
      "content-type": "text/html",
      "cf-mitigated": "challenge",
      server: "cloudflare",
    });
    response.end("<html><title>Just a moment...</title></html>");
  }, async (baseUrl) => {
    const workDir = makeTempDir("challenge");
    try {
      const { result, events } = await runPlugin({
        action: "sync",
        mode: "http",
        target_url: `${baseUrl}/`,
        account_id: "acc-1",
        site_id: "chatgpt-web",
        work_dir: workDir,
        credentials: { cookies: [SESSION_COOKIE] },
      });
      assert.equal(result.status, 0, result.stderr);
      assert.equal(firstEvent(events, "need_interactive").reason, "challenge");
      assert.equal(lastEvent(events, "result").error_code, "challenge_required");
    } finally {
      rmSync(workDir, { force: true, recursive: true });
    }
  });
});

test("http 401 reports need_interactive login_required", async () => {
  await withHttpStub(async (_request, response) => {
    response.writeHead(401, { "content-type": "application/json" });
    response.end(JSON.stringify({ detail: "unauthorized" }));
  }, async (baseUrl) => {
    const workDir = makeTempDir("login-required");
    try {
      const { result, events } = await runPlugin({
        action: "whoami",
        mode: "http",
        target_url: `${baseUrl}/`,
        account_id: "acc-1",
        site_id: "chatgpt-web",
        work_dir: workDir,
        credentials: { cookies: [SESSION_COOKIE] },
      });
      assert.equal(result.status, 0, result.stderr);
      assert.equal(firstEvent(events, "need_interactive").reason, "login_required");
      assert.equal(lastEvent(events, "result").error_code, "session_expired");
    } finally {
      rmSync(workDir, { force: true, recursive: true });
    }
  });
});

function encodeServerFrame(text) {
  const payload = Buffer.from(text, "utf8");
  if (payload.length < 126) {
    return Buffer.concat([Buffer.from([0x81, payload.length]), payload]);
  }
  const header = Buffer.alloc(4);
  header[0] = 0x81;
  header[1] = 126;
  header.writeUInt16BE(payload.length, 2);
  return Buffer.concat([header, payload]);
}

function decodeClientFrames(buffer, onText, onClose) {
  let rest = buffer;
  while (rest.length >= 2) {
    const opcode = rest[0] & 0x0f;
    const masked = (rest[1] & 0x80) !== 0;
    let length = rest[1] & 0x7f;
    let offset = 2;
    if (length === 126) {
      if (rest.length < 4) return rest;
      length = rest.readUInt16BE(2);
      offset = 4;
    } else if (length === 127) {
      if (rest.length < 10) return rest;
      length = Number(rest.readBigUInt64BE(2));
      offset = 10;
    }
    const maskOffset = masked ? 4 : 0;
    if (rest.length < offset + maskOffset + length) return rest;
    let payload = rest.subarray(offset + maskOffset, offset + maskOffset + length);
    if (masked) {
      const mask = rest.subarray(offset, offset + 4);
      const decoded = Buffer.alloc(length);
      for (let index = 0; index < length; index += 1) decoded[index] = payload[index] ^ mask[index % 4];
      payload = decoded;
    }
    rest = rest.subarray(offset + maskOffset + length);
    if (opcode === 0x08) {
      onClose?.();
      return Buffer.alloc(0);
    }
    if (opcode === 0x01) onText(payload.toString("utf8"));
  }
  return rest;
}

async function withCdpStub(state, run) {
  const sockets = new Set();
  const server = http.createServer(async (request, response) => {
    if (request.url === "/json/list") {
      const { port } = server.address();
      response.writeHead(200, { "content-type": "application/json" });
      response.end(JSON.stringify([{
        id: "page-1",
        type: "page",
        url: state.targetUrl || "about:blank",
        webSocketDebuggerUrl: `ws://127.0.0.1:${port}/devtools/page/page-1`,
      }]));
      return;
    }
    if (request.url === "/json/version") {
      response.writeHead(200, { "content-type": "application/json" });
      response.end(JSON.stringify({ Browser: "Chrome/Stub" }));
      return;
    }
    response.writeHead(404);
    response.end("not found");
  });

  server.on("upgrade", (request, socket) => {
    sockets.add(socket);
    socket.on("close", () => sockets.delete(socket));
    const accept = crypto
      .createHash("sha1")
      .update(`${request.headers["sec-websocket-key"]}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`)
      .digest("base64");
    socket.write(
      "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n" +
        `Sec-WebSocket-Accept: ${accept}\r\n\r\n`
    );
    let buffer = Buffer.alloc(0);
    const send = (value) => socket.write(encodeServerFrame(JSON.stringify(value)));
    socket.on("data", (chunk) => {
      buffer = Buffer.concat([buffer, chunk]);
      buffer = decodeClientFrames(
        buffer,
        (text) => {
          const message = JSON.parse(text);
          const result = handleCdpMessage(state, message);
          if (result !== undefined) send({ id: message.id, result });
        },
        () => {
          try {
            socket.write(Buffer.from([0x88, 0x00]));
          } catch {}
          socket.end();
        }
      );
    });
    socket.on("error", () => {});
  });

  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  try {
    return await run(`http://127.0.0.1:${port}`, `http://127.0.0.1:${port}`);
  } finally {
    for (const socket of sockets) socket.destroy();
    server.closeAllConnections?.();
    await new Promise((resolve) => server.close(resolve));
  }
}

function handleCdpMessage(state, message) {
  const method = message.method;
  if (method === "Page.enable" || method === "Runtime.enable" || method === "Network.enable") return {};
  if (method === "Page.navigate") {
    state.targetUrl = message.params.url;
    state.navigations.push(message.params.url);
    return { frameId: "frame-1" };
  }
  if (method === "Network.setCookies") {
    state.injectedCookies.push(...(message.params.cookies || []));
    return {};
  }
  if (method === "Network.getAllCookies") {
    return { cookies: state.cookies };
  }
  if (method !== "Runtime.evaluate") return {};
  const expression = String(message.params.expression || "");
  if (expression.includes("/*AIW:ready*/")) return { result: { value: "complete" } };
  if (expression.includes("/*AIW:page*/")) {
    return {
      result: {
        value: {
          href: state.targetUrl || "about:blank",
          title: state.pageTitle || "",
          text: state.pageText || "",
        },
      },
    };
  }
  if (expression.includes("/*AIW:session*/")) {
    state.sessionProbes += 1;
    const index = Math.min(state.sessionProbes - 1, state.sessionSequence.length - 1);
    const response = state.sessionSequence[index];
    return {
      result: {
        value: {
          status: response.status,
          headers: response.headers || {},
          body: response.body || "",
          json: response.json || null,
        },
      },
    };
  }
  if (expression.includes("/*AIW:list*/")) {
    state.listCalls += 1;
    return { result: { value: { items: state.listItems, total: state.listItems.length } } };
  }
  const detailMarker = expression.match(/\/\*AIW:detail:([^*]+)\*\//);
  if (detailMarker) {
    const id = detailMarker[1];
    state.detailCalls.push(id);
    return { result: { value: { status: 200, body: "", json: state.details[id] } } };
  }
  return { result: { value: null } };
}

function cdpState(overrides = {}) {
  const updated = 1_700_000_300;
  return {
    targetUrl: "about:blank",
    navigations: [],
    injectedCookies: [],
    sessionProbes: 0,
    listCalls: 0,
    detailCalls: [],
    pageTitle: "",
    pageText: "",
    sessionSequence: [{ status: 200, json: { accessToken: "token", user: { email: "alice@example.com" } } }],
    listItems: [{ id: "s1", title: "CDP One", update_time: updated, create_time: updated - 60 }],
    details: {
      s1: conversationFixture({
        id: "s1",
        title: "CDP One",
        updatedAt: updated,
        prompt: "cdp prompt",
        answer: "cdp answer",
      }),
    },
    cookies: [
      { name: "cf_clearance", value: "cdp-clearance", domain: ".chatgpt.com", path: "/" },
      { name: "sid", value: "cdp-session", domain: ".chatgpt.com", path: "/" },
    ],
    ...overrides,
  };
}

test("headless CDP cloudflare challenge escalates to interactive", async () => {
  const state = cdpState({
    pageTitle: "Just a moment...",
    pageText: "Verifying you are human",
    sessionSequence: [{ status: 403, headers: { "cf-mitigated": "challenge" }, body: "Just a moment..." }],
  });
  await withCdpStub(state, async (cdpEndpoint, baseUrl) => {
    const workDir = makeTempDir("cdp-challenge");
    try {
      const { result, events } = await runPlugin({
        action: "sync",
        mode: "headless",
        target_url: `${baseUrl}/`,
        cdp_endpoint: cdpEndpoint,
        account_id: "acc-1",
        site_id: "chatgpt-web",
        work_dir: workDir,
        credentials: { cookies: [SESSION_COOKIE] },
      });
      assert.equal(result.status, 0, result.stderr);
      assert.equal(firstEvent(events, "need_interactive").reason, "challenge");
      assert.equal(state.detailCalls.length, 0);
    } finally {
      rmSync(workDir, { force: true, recursive: true });
    }
  });
});

test("interactive CDP resumes seamlessly after challenge and writes fresh credentials", async () => {
  const state = cdpState({
    pageTitle: "Just a moment...",
    pageText: "Verifying you are human",
    sessionSequence: [
      { status: 403, headers: { "cf-mitigated": "challenge" }, body: "Just a moment..." },
      { status: 403, body: "Just a moment..." },
      { status: 200, json: { accessToken: "token", user: { email: "alice@example.com", name: "Alice" } } },
    ],
  });
  await withCdpStub(state, async (cdpEndpoint, baseUrl) => {
    const workDir = makeTempDir("cdp-interactive");
    try {
      const { result, events } = await runPlugin({
        action: "sync",
        mode: "interactive",
        target_url: `${baseUrl}/`,
        cdp_endpoint: cdpEndpoint,
        account_id: "acc-1",
        site_id: "chatgpt-web",
        work_dir: workDir,
        credentials: { cookies: [SESSION_COOKIE] },
      });
      assert.equal(result.status, 0, result.stderr);
      assert.ok(state.sessionProbes >= 3, "plugin must poll until challenge is cleared");
      assert.equal(state.detailCalls[0], "s1");
      const output = lastEvent(events, "result");
      assert.equal(output.status, "ok");
      assert.equal(output.sessions_file, "sessions.json");
      const credentials = firstEvent(events, "credentials_updated");
      assert.ok(credentials.cookies.some((cookie) => cookie.name === "cf_clearance"));
      const persisted = JSON.parse(fs.readFileSync(path.join(workDir, "sessions.json"), "utf8"));
      assert.equal(persisted.sessions[0].external_id, "s1");
      assert.equal(persisted.sessions[0].turns[0].parts[0].text, "cdp answer");
    } finally {
      rmSync(workDir, { force: true, recursive: true });
    }
  });
});

test("interactive CDP login reports identity and credentials", async () => {
  const state = cdpState({
    sessionSequence: [
      { status: 401, body: "unauthorized" },
      { status: 200, json: { accessToken: "token", expires: "2026-12-31T00:00:00Z", user: { email: "alice@example.com" } } },
    ],
  });
  await withCdpStub(state, async (cdpEndpoint, baseUrl) => {
    const workDir = makeTempDir("cdp-login");
    try {
      const { result, events } = await runPlugin({
        action: "login",
        mode: "interactive",
        target_url: `${baseUrl}/`,
        cdp_endpoint: cdpEndpoint,
        account_id: "acc-1",
        site_id: "chatgpt-web",
        work_dir: workDir,
        credentials: { cookies: [] },
      });
      assert.equal(result.status, 0, result.stderr);
      assert.equal(firstEvent(events, "identity").account_identifier, "alice@example.com");
      assert.equal(firstEvent(events, "identity").expires_at, "2026-12-31T00:00:00Z");
      assert.ok(firstEvent(events, "credentials_updated").cookies.length >= 2);
      assert.equal(lastEvent(events, "result").status, "ok");
      assert.equal(state.listCalls, 0);
    } finally {
      rmSync(workDir, { force: true, recursive: true });
    }
  });
});
