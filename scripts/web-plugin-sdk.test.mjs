import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import crypto from "node:crypto";
import { createRequire } from "node:module";
import http from "node:http";
import net from "node:net";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const sdk = require("../builtin-assets/adapters/common/web-plugin-sdk.cjs");

test("normalizeCookieJar enforces __Host- and __Secure- prefix rules and deduplicates", () => {
  const jar = sdk.normalizeCookieJar(
    [
      {
        name: "__Host-session",
        value: "v1",
        domain: "chatgpt.com",
        path: "/chat",
        secure: false,
        httpOnly: true,
        expires: 1_900_000_000,
      },
      {
        name: "__Host-session",
        value: "v2",
        domain: "chatgpt.com",
        path: "/other",
        secure: false,
        httpOnly: true,
      },
      {
        name: "__Secure-token",
        value: "t1",
        domain: ".chatgpt.com",
        secure: false,
      },
    ],
    "chatgpt.com",
  );

  assert.equal(jar.length, 2);
  const hostCookie = jar.find((c) => c.name === "__Host-session");
  assert.equal(hostCookie.value, "v2");
  assert.equal(hostCookie.path, "/");
  assert.equal(hostCookie.secure, true);
  assert.equal(hostCookie.http_only, true);

  const secureCookie = jar.find((c) => c.name === "__Secure-token");
  assert.equal(secureCookie.secure, true);

  const header = sdk.toCookieHeader(jar, "https://chatgpt.com/backend-api/me");
  assert.match(header, /__Host-session=v2/);
  assert.match(header, /__Secure-token=t1/);

  const cdpCookies = sdk.toCdpCookies(jar, "https://chatgpt.com/");
  assert.equal(cdpCookies.length, 2);
  assert.equal(cdpCookies[0].httpOnly, true);
});

test("connectCdp reassembles fragmented WebSocket responses", async () => {
  const sockets = new Set();
  const server = http.createServer((req, res) => {
    if (req.url === "/json/list") {
      const addr = server.address();
      res.writeHead(200, { "content-type": "application/json" });
      res.end(
        JSON.stringify([
          {
            id: "page-1",
            type: "page",
            url: "https://example.com/",
            webSocketDebuggerUrl: `ws://127.0.0.1:${addr.port}/devtools/page/1`,
          },
        ]),
      );
      return;
    }
    res.writeHead(404);
    res.end();
  });

  server.on("upgrade", (req, socket) => {
    sockets.add(socket);
    socket.on("close", () => sockets.delete(socket));
    const key = req.headers["sec-websocket-key"];
    const accept = crypto
      .createHash("sha1")
      .update(`${key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`)
      .digest("base64");
    socket.write(
      [
        "HTTP/1.1 101 Switching Protocols",
        "Upgrade: websocket",
        "Connection: Upgrade",
        `Sec-WebSocket-Accept: ${accept}`,
        "\r\n",
      ].join("\r\n"),
    );

    let buf = Buffer.alloc(0);
    socket.on("data", (chunk) => {
      buf = Buffer.concat([buf, chunk]);
      while (buf.length >= 6) {
        const opcode = buf[0] & 0x0f;
        const masked = (buf[1] & 0x80) !== 0;
        let len = buf[1] & 0x7f;
        let offset = 2;
        if (len === 126) {
          if (buf.length < 4) return;
          len = buf.readUInt16BE(2);
          offset = 4;
        }
        const maskOffset = masked ? 4 : 0;
        if (buf.length < offset + maskOffset + len) return;
        const raw = Buffer.from(buf.subarray(offset + maskOffset, offset + maskOffset + len));
        if (masked) {
          const mask = buf.subarray(offset, offset + 4);
          for (let i = 0; i < len; i += 1) raw[i] ^= mask[i % 4];
        }
        buf = buf.subarray(offset + maskOffset + len);
        if (opcode === 0x08) {
          socket.end();
          return;
        }
        const msg = JSON.parse(raw.toString("utf8"));
        const responseJson = JSON.stringify({
          id: msg.id,
          result: { result: { value: "fragmented-ok-payload" } },
        });
        const payload = Buffer.from(responseJson, "utf8");
        const mid = Math.floor(payload.length / 2);
        socket.write(makeServerFrame(0x01, false, payload.subarray(0, mid)));
        socket.write(makeServerFrame(0x00, true, payload.subarray(mid)));
      }
    });
  });

  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  try {
    const addr = server.address();
    const { client } = await sdk.connectCdp(`http://127.0.0.1:${addr.port}`);
    try {
      const value = await sdk.evaluateInPage(client, "1+1");
      assert.equal(value, "fragmented-ok-payload");
    } finally {
      client.close();
    }
  } finally {
    for (const s of sockets) s.destroy();
    await new Promise((resolve) => server.close(resolve));
  }
});

function makeServerFrame(opcode, fin, payload) {
  const header = Buffer.alloc(2);
  header[0] = (fin ? 0x80 : 0x00) | opcode;
  header[1] = payload.length;
  return Buffer.concat([header, payload]);
}

test("__Host- cookies never leak to subdomains, emit url in CDP, and paths follow RFC 6265", () => {
  const jar = sdk.normalizeCookieJar([
    {
      name: "__Host-auth",
      value: "host-secret",
      domain: ".chatgpt.com",
      path: "/ignored",
      sameSite: "lax",
    },
    {
      name: "chat_pref",
      value: "p1",
      domain: "example.com",
      path: "/chat",
      same_site: "no_restriction",
      secure: true,
    },
    {
      name: "dir_pref",
      value: "d1",
      domain: "example.com",
      path: "/chat/",
      sameSite: "Strict",
      secure: true,
    },
  ]);

  const hostCookie = jar.find((c) => c.name === "__Host-auth");
  assert.equal(hostCookie.domain, "chatgpt.com");
  assert.equal(hostCookie.path, "/");
  assert.equal(hostCookie.secure, true);
  assert.equal(hostCookie.host_only, true);
  assert.equal(hostCookie.same_site, "Lax");

  assert.equal(sdk.toCookieHeader(jar, "https://chatgpt.com/app"), "__Host-auth=host-secret");
  assert.equal(sdk.toCookieHeader(jar, "https://sub.chatgpt.com/app"), "");

  assert.equal(sdk.toCookieHeader(jar, "https://example.com/chatbot"), "");
  assert.equal(sdk.toCookieHeader(jar, "https://example.com/chat"), "chat_pref=p1");
  assert.equal(
    sdk.toCookieHeader(jar, "https://example.com/chat/123"),
    "chat_pref=p1; dir_pref=d1",
  );
  assert.equal(sdk.toCookieHeader(jar, "https://example.com/other"), "");

  const cdpCookies = sdk.toCdpCookies(jar, "https://chatgpt.com/");
  const cdpHost = cdpCookies.find((c) => c.name === "__Host-auth");
  assert.equal(cdpHost.url, "https://chatgpt.com/");
  assert.equal("domain" in cdpHost, false);
  assert.equal(cdpHost.sameSite, "Lax");

  const cdpChat = cdpCookies.find((c) => c.name === "chat_pref");
  assert.equal(cdpChat.domain, "example.com");
  assert.equal(cdpChat.sameSite, "None");

  const cdpDir = cdpCookies.find((c) => c.name === "dir_pref");
  assert.equal(cdpDir.sameSite, "Strict");
});

test("normalizeExpiresAt rejects non-positive numeric strings and invalid dates", () => {
  assert.equal(sdk.normalizeExpiresAt("-1"), null);
  assert.equal(sdk.normalizeExpiresAt("0"), null);
  assert.equal(sdk.normalizeExpiresAt(-1), null);
  assert.equal(sdk.normalizeExpiresAt(0), null);
  assert.equal(sdk.normalizeExpiresAt("not-a-date"), null);
  assert.equal(sdk.normalizeExpiresAt("2027-01-01T00:00:00Z"), "2027-01-01T00:00:00.000Z");
  assert.equal(sdk.normalizeExpiresAt("1900000000"), "2030-03-17T17:46:40.000Z");
});

test("connectCdp rejects cleanly on malformed WebSocket JSON and handshake timeout", async () => {
  // 1. Hanging WS upgrade respects timeoutMs
  const hangSockets = new Set();
  const hangServer = http.createServer((req, res) => {
    if (req.url === "/json/list") {
      const addr = hangServer.address();
      res.writeHead(200, { "content-type": "application/json" });
      res.end(
        JSON.stringify([
          {
            id: "page-1",
            type: "page",
            url: "https://example.com/",
            webSocketDebuggerUrl: `ws://127.0.0.1:${addr.port}/devtools/page/1`,
          },
        ]),
      );
      return;
    }
    res.writeHead(404);
    res.end();
  });
  hangServer.on("upgrade", (_req, socket) => {
    hangSockets.add(socket);
    socket.on("close", () => hangSockets.delete(socket));
    // Intentionally never send HTTP 101
  });
  await new Promise((resolve) => hangServer.listen(0, "127.0.0.1", resolve));
  try {
    const addr = hangServer.address();
    await assert.rejects(
      () => sdk.connectCdp(`http://127.0.0.1:${addr.port}`, { timeoutMs: 120 }),
      /timed out/i,
    );
  } finally {
    for (const s of hangSockets) s.destroy();
    await new Promise((resolve) => hangServer.close(resolve));
  }

  // 2. Malformed WS JSON rejects pending RPC without crashing Node
  const badSockets = new Set();
  const badServer = http.createServer((req, res) => {
    if (req.url === "/json/list") {
      const addr = badServer.address();
      res.writeHead(200, { "content-type": "application/json" });
      res.end(
        JSON.stringify([
          {
            id: "page-1",
            type: "page",
            url: "https://example.com/",
            webSocketDebuggerUrl: `ws://127.0.0.1:${addr.port}/devtools/page/1`,
          },
        ]),
      );
      return;
    }
    res.writeHead(404);
    res.end();
  });
  badServer.on("upgrade", (req, socket) => {
    badSockets.add(socket);
    socket.on("close", () => badSockets.delete(socket));
    const key = req.headers["sec-websocket-key"];
    const accept = crypto
      .createHash("sha1")
      .update(`${key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`)
      .digest("base64");
    socket.write(
      [
        "HTTP/1.1 101 Switching Protocols",
        "Upgrade: websocket",
        "Connection: Upgrade",
        `Sec-WebSocket-Accept: ${accept}`,
        "\r\n",
      ].join("\r\n"),
    );
    socket.once("data", () => {
      socket.write(makeServerFrame(0x01, true, Buffer.from("{bad-json", "utf8")));
    });
  });
  await new Promise((resolve) => badServer.listen(0, "127.0.0.1", resolve));
  try {
    const addr = badServer.address();
    const { client } = await sdk.connectCdp(`http://127.0.0.1:${addr.port}`, { timeoutMs: 500 });
    try {
      await assert.rejects(() => sdk.evaluateInPage(client, "1+1"), /invalid CDP WebSocket JSON/i);
    } finally {
      client.close();
    }
  } finally {
    for (const s of badSockets) s.destroy();
    await new Promise((resolve) => badServer.close(resolve));
  }

  // 3. Hanging RPC send respects timeoutMs
  const rpcHangSockets = new Set();
  const rpcHangServer = http.createServer((req, res) => {
    if (req.url === "/json/list") {
      const addr = rpcHangServer.address();
      res.writeHead(200, { "content-type": "application/json" });
      res.end(
        JSON.stringify([
          {
            id: "page-1",
            type: "page",
            url: "https://example.com/",
            webSocketDebuggerUrl: `ws://127.0.0.1:${addr.port}/devtools/page/1`,
          },
        ]),
      );
      return;
    }
    res.writeHead(404);
    res.end();
  });
  rpcHangServer.on("upgrade", (req, socket) => {
    rpcHangSockets.add(socket);
    socket.on("close", () => rpcHangSockets.delete(socket));
    const key = req.headers["sec-websocket-key"];
    const accept = crypto
      .createHash("sha1")
      .update(`${key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`)
      .digest("base64");
    socket.write(
      [
        "HTTP/1.1 101 Switching Protocols",
        "Upgrade: websocket",
        "Connection: Upgrade",
        `Sec-WebSocket-Accept: ${accept}`,
        "\r\n",
      ].join("\r\n"),
    );
    // Deliberately ignore incoming RPC frames so send times out
  });
  await new Promise((resolve) => rpcHangServer.listen(0, "127.0.0.1", resolve));
  try {
    const addr = rpcHangServer.address();
    const { client } = await sdk.connectCdp(`http://127.0.0.1:${addr.port}`, { timeoutMs: 120 });
    try {
      await assert.rejects(() => sdk.evaluateInPage(client, "1+1"), /timed out/i);
    } finally {
      client.close();
    }
  } finally {
    for (const s of rpcHangSockets) s.destroy();
    await new Promise((resolve) => rpcHangServer.close(resolve));
  }
});

test("runPlugin does not emit a duplicate result line when handler throws after emitResult", () => {
  const testDir = path.dirname(fileURLToPath(import.meta.url));
  const sdkPath = path.resolve(testDir, "../builtin-assets/adapters/common/web-plugin-sdk.cjs");
  const script = `
    const sdk = require(${JSON.stringify(sdkPath)});
    sdk.runPlugin(async () => {
      sdk.emitResult({ status: "ok", sessions: [] });
      throw new Error("boom_after_emit");
    });
  `;
  const proc = spawnSync(process.execPath, ["-e", script], {
    input: JSON.stringify({
      protocol_version: 2,
      action: "whoami",
      mode: "http",
      account_id: "acc-1",
      site_id: "chatgpt-web",
      work_dir: testDir,
    }),
    encoding: "utf8",
  });
  assert.equal(proc.status, 0);
  const events = proc.stdout
    .trim()
    .split("\n")
    .filter(Boolean)
    .map((line) => JSON.parse(line));
  const resultEvents = events.filter((e) => e.type === "result");
  assert.equal(resultEvents.length, 1);
  assert.equal(resultEvents[0].status, "ok");
});
