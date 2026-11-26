import assert from "node:assert/strict";
import crypto from "node:crypto";
import { createRequire } from "node:module";
import http from "node:http";
import net from "node:net";
import test from "node:test";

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
