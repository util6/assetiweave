import assert from "node:assert/strict";
import crypto from "node:crypto";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import http from "node:http";
import { tmpdir } from "node:os";
import path from "node:path";
import { spawn, spawnSync } from "node:child_process";
import test from "node:test";

const repositoryRoot = path.resolve(import.meta.dirname, "..");
const adapterDir = path.join(repositoryRoot, "builtin-assets", "adapters", "gemini-web");
const pluginPath = path.join(adapterDir, "web-plugin.cjs");
const adapterPath = path.join(adapterDir, "adapter.js");
const sdkPath = path.join(repositoryRoot, "builtin-assets", "adapters", "common", "web-plugin-sdk.cjs");

function parseNdjson(stdout) {
  return stdout
    .trim()
    .split(/\r?\n/)
    .filter(Boolean)
    .map((line) => JSON.parse(line));
}

function runPluginAsync(payload) {
  return new Promise((resolve, reject) => {
    const child = spawn(process.execPath, [pluginPath], {
      env: {
        ...process.env,
        ASSETIWEAVE_WEB_PLUGIN_SDK: sdkPath,
        ASSETIWEAVE_HARVESTER_DIR: payload.work_dir,
      },
      stdio: ["pipe", "pipe", "pipe"],
    });
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", (chunk) => {
      stdout += chunk.toString("utf8");
    });
    child.stderr.on("data", (chunk) => {
      stderr += chunk.toString("utf8");
    });
    child.on("error", reject);
    child.on("close", (code) => {
      if (code !== 0) {
        reject(new Error(`plugin exited ${code}: ${stderr}`));
        return;
      }
      resolve(parseNdjson(stdout));
    });
    child.stdin.end(JSON.stringify(payload));
  });
}

function batchexecuteEnvelope(rpcid, innerPayload) {
  const innerStr = JSON.stringify(innerPayload);
  const frame = JSON.stringify([["wrb.fr", rpcid, innerStr, null, null, null, "generic"]]);
  return `)]}'\n\n${frame.length}\n${frame}\n`;
}

function startGeminiHttpStub(options = {}) {
  let detailHits = 0;
  let listHits = 0;
  const server = http.createServer((req, res) => {
    const url = new URL(req.url, "http://127.0.0.1");
    if (url.pathname === "/app") {
      if (typeof options.onApp === "function") {
        options.onApp(req, res);
        return;
      }
      res.writeHead(200, {
        "Content-Type": "text/html; charset=utf-8",
        "Set-Cookie":
          "__Secure-1PSIDTS=rotated-ts-1; Domain=.google.com; Path=/; Secure; HttpOnly; SameSite=None",
      });
      res.end(`<!doctype html><html><body>
        <a aria-label="Google Account: Alice Wang (alice@gmail.com)">
          <img src="https://lh3.googleusercontent.com/a/avatar123" />
        </a>
        <script>
          window.WIZ_global_data = {
            "SNlM0e": "at-token-123",
            "FdrFJe": "sid-456",
            "cfb2h": "boq_assistant-bard-web-server_20261125",
            "eptZe": "/_/BardChatUi",
            "oPEP7c": "alice@gmail.com"
          };
        </script>
      </body></html>`);
      return;
    }

    if (url.pathname === "/_/BardChatUi/data/batchexecute") {
      let body = "";
      req.on("data", (chunk) => {
        body += chunk.toString("utf8");
      });
      req.on("end", () => {
        const rpcid = url.searchParams.get("rpcids");
        const params = new URLSearchParams(body);
        const fReq = JSON.parse(params.get("f.req"));
        const rpcPayload = JSON.parse(fReq[0][0][1]);

        if (rpcid === "MaZiqc") {
          listHits += 1;
          const flag = rpcPayload[2][0];
          const items =
            flag === 1
              ? [
                  ["c_1", "First Gemini Chat", null, null, null, [1732500000, 0]],
                  ["c_2", "Second Gemini Chat", null, null, null, [1732500100, 0]],
                ]
              : [];
          res.writeHead(200, { "Content-Type": "application/json" });
          res.end(batchexecuteEnvelope("MaZiqc", [null, null, items]));
          return;
        }

        if (rpcid === "hNvQHb") {
          detailHits += 1;
          const cid = rpcPayload[0];
          const detailBody = [
            [
              [
                [cid, `${cid}-turn-1`],
                null,
                [[`Hello from ${cid}`]],
                [[[[null, null, null], [`Answer for ${cid}`]]]],
              ],
            ],
          ];
          res.writeHead(200, { "Content-Type": "application/json" });
          res.end(batchexecuteEnvelope("hNvQHb", detailBody));
          return;
        }

        res.writeHead(404);
        res.end("unknown rpcid");
      });
      return;
    }

    res.writeHead(404);
    res.end("not found");
  });

  return new Promise((resolve) => {
    server.listen(0, "127.0.0.1", () => {
      const addr = server.address();
      resolve({
        baseUrl: `http://127.0.0.1:${addr.port}/app`,
        getDetailHits: () => detailHits,
        getListHits: () => listHits,
        close: () => new Promise((r) => server.close(r)),
      });
    });
  });
}

function sendWsText(socket, text) {
  const payload = Buffer.from(text, "utf8");
  let header;
  if (payload.length < 126) {
    header = Buffer.from([0x81, payload.length]);
  } else if (payload.length < 65536) {
    header = Buffer.alloc(4);
    header[0] = 0x81;
    header[1] = 126;
    header.writeUInt16BE(payload.length, 2);
  } else {
    header = Buffer.alloc(10);
    header[0] = 0x81;
    header[1] = 127;
    header.writeBigUInt64BE(BigInt(payload.length), 2);
  }
  socket.write(Buffer.concat([header, payload]));
}

function attachWsFrameParser(socket, onMessage) {
  let buffer = Buffer.alloc(0);
  socket.on("data", (chunk) => {
    buffer = Buffer.concat([buffer, chunk]);
    while (buffer.length >= 2) {
      const b0 = buffer[0];
      const b1 = buffer[1];
      const opcode = b0 & 0x0f;
      const masked = (b1 & 0x80) !== 0;
      let len = b1 & 0x7f;
      let offset = 2;
      if (len === 126) {
        if (buffer.length < 4) return;
        len = buffer.readUInt16BE(2);
        offset = 4;
      } else if (len === 127) {
        if (buffer.length < 10) return;
        len = Number(buffer.readBigUInt64BE(2));
        offset = 10;
      }
      const maskLen = masked ? 4 : 0;
      if (buffer.length < offset + maskLen + len) return;
      let payload = buffer.subarray(offset + maskLen, offset + maskLen + len);
      if (masked) {
        const key = buffer.subarray(offset, offset + 4);
        const out = Buffer.allocUnsafe(len);
        for (let i = 0; i < len; i += 1) out[i] = payload[i] ^ key[i % 4];
        payload = out;
      }
      buffer = buffer.subarray(offset + maskLen + len);
      if (opcode === 0x08) {
        socket.end();
        return;
      }
      if (opcode === 0x01) {
        onMessage(JSON.parse(payload.toString("utf8")));
      }
    }
  });
}

function startCdpStub(handler) {
  let port = 0;
  const server = http.createServer((req, res) => {
    if (req.url === "/json/list") {
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(
        JSON.stringify([
          {
            id: "page-1",
            type: "page",
            url: "https://gemini.google.com/app",
            webSocketDebuggerUrl: `ws://127.0.0.1:${port}/devtools/page/1`,
          },
        ])
      );
      return;
    }
    res.writeHead(404);
    res.end();
  });

  server.on("upgrade", (req, socket) => {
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
      ].join("\r\n")
    );
    attachWsFrameParser(socket, (msg) => {
      Promise.resolve(handler(msg.method, msg.params || {}))
        .then((result) => {
          sendWsText(socket, JSON.stringify({ id: msg.id, result: result ?? {} }));
        })
        .catch((err) => {
          sendWsText(
            socket,
            JSON.stringify({ id: msg.id, error: { message: err.message || String(err) } })
          );
        });
    });
  });

  return new Promise((resolve) => {
    server.listen(0, "127.0.0.1", () => {
      port = server.address().port;
      resolve({
        endpoint: `http://127.0.0.1:${port}`,
        close: () => new Promise((r) => server.close(r)),
      });
    });
  });
}

test("gemini-web L1 HTTP whoami extracts Google identity and rotated cookies", async () => {
  const workDir = mkdtempSync(path.join(tmpdir(), "aiw-gemini-whoami-"));
  const stub = await startGeminiHttpStub();
  try {
    const events = await runPluginAsync({
      protocol_version: 2,
      action: "whoami",
      mode: "http",
      account_id: "acc-1",
      site_id: "gemini-web",
      target_url: stub.baseUrl,
      work_dir: workDir,
      credentials: {
        cookies: [{ name: "__Secure-1PSID", value: "psid-1", domain: ".google.com", secure: true }],
      },
    });

    const identity = events.find((e) => e.type === "identity");
    assert.equal(identity.account_identifier, "alice@gmail.com");
    assert.equal(identity.display_name, "Alice Wang");
    assert.equal(identity.avatar_url, "https://lh3.googleusercontent.com/a/avatar123");

    const creds = events.find((e) => e.type === "credentials_updated");
    assert.ok(creds);
    const rotated = creds.cookies.find((c) => c.name === "__Secure-1PSIDTS");
    assert.equal(rotated.value, "rotated-ts-1");
    assert.equal(rotated.http_only, true);
    assert.equal(rotated.secure, true);
    assert.equal(rotated.same_site, "None");

    const result = events.find((e) => e.type === "result");
    assert.equal(result.status, "ok");
  } finally {
    await stub.close();
    rmSync(workDir, { force: true, recursive: true });
  }
});

test("gemini-web L1 HTTP sync performs incremental skip and emits web_record_sessions compatible output", async () => {
  const workDir = mkdtempSync(path.join(tmpdir(), "aiw-gemini-sync-"));
  const stub = await startGeminiHttpStub();
  try {
    const firstEvents = await runPluginAsync({
      protocol_version: 2,
      action: "sync",
      mode: "http",
      account_id: "acc-1",
      site_id: "gemini-web",
      target_url: stub.baseUrl,
      work_dir: workDir,
      credentials: {
        cookies: [{ name: "__Secure-1PSID", value: "psid-1", domain: ".google.com", secure: true }],
      },
    });

    const firstResult = firstEvents.find((e) => e.type === "result");
    assert.equal(firstResult.status, "ok");
    assert.equal(firstResult.sessions_file, "output/normalized/sessions.json");
    assert.equal(firstResult.cursor.listed_sessions, 2);
    assert.equal(firstResult.cursor.changed_sessions, 2);
    assert.equal(stub.getDetailHits(), 2);

    const saved = JSON.parse(readFileSync(path.join(workDir, firstResult.sessions_file), "utf8"));
    assert.equal(saved.sessions.length, 2);
    assert.equal(saved.sessions[0].external_id, "c_1");
    assert.equal(saved.sessions[0].turns[0].user_text, "Hello from c_1");

    // Verify adapter.js can read the generated sessions.json
    const adapterOut = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({
        method: "read_session",
        source: { location: workDir },
        params: { session_id: "c_1" },
      }),
    });
    assert.equal(adapterOut.status, 0, adapterOut.stderr);
    const adapterEvents = parseNdjson(adapterOut.stdout);
    const readSession = adapterEvents.find((e) => e.type === "item")?.item?.session;
    assert.equal(readSession.external_id, "c_1");
    assert.equal(readSession.turns[0].parts[0].content_card.kind, "gemini-web.answer");

    // Second sync should skip all details by updated_at watermark
    const secondEvents = await runPluginAsync({
      protocol_version: 2,
      action: "sync",
      mode: "http",
      account_id: "acc-1",
      site_id: "gemini-web",
      target_url: stub.baseUrl,
      work_dir: workDir,
      credentials: {
        cookies: [{ name: "__Secure-1PSID", value: "psid-1", domain: ".google.com", secure: true }],
      },
    });
    const secondResult = secondEvents.find((e) => e.type === "result");
    assert.equal(secondResult.status, "ok");
    assert.equal(secondResult.cursor.changed_sessions, 0);
    assert.equal(stub.getDetailHits(), 2);
  } finally {
    await stub.close();
    rmSync(workDir, { force: true, recursive: true });
  }
});

test("gemini-web L1 HTTP classifies login_required and challenge accurately", async () => {
  const workDir = mkdtempSync(path.join(tmpdir(), "aiw-gemini-auth-"));
  const redirectStub = await startGeminiHttpStub({
    onApp: (_req, res) => {
      res.writeHead(302, { Location: "https://accounts.google.com/ServiceLogin?continue=https://gemini.google.com/app" });
      res.end();
    },
  });
  const challengeStub = await startGeminiHttpStub({
    onApp: (_req, res) => {
      res.writeHead(200, { "Content-Type": "text/html" });
      res.end("<html><title>Verify it's you</title><body>Please complete recaptcha</body></html>");
    },
  });

  try {
    const loginEvents = await runPluginAsync({
      protocol_version: 2,
      action: "whoami",
      mode: "http",
      account_id: "acc-1",
      site_id: "gemini-web",
      target_url: redirectStub.baseUrl,
      work_dir: workDir,
      credentials: { cookies: [{ name: "__Secure-1PSID", value: "expired", domain: ".google.com" }] },
    });
    assert.equal(loginEvents.find((e) => e.type === "need_interactive")?.reason, "login_required");
    assert.equal(loginEvents.find((e) => e.type === "result")?.error_code, "session_expired");

    const challengeEvents = await runPluginAsync({
      protocol_version: 2,
      action: "whoami",
      mode: "http",
      account_id: "acc-1",
      site_id: "gemini-web",
      target_url: challengeStub.baseUrl,
      work_dir: workDir,
      credentials: { cookies: [{ name: "__Secure-1PSID", value: "challenged", domain: ".google.com" }] },
    });
    assert.equal(challengeEvents.find((e) => e.type === "need_interactive")?.reason, "challenge");
    assert.equal(challengeEvents.find((e) => e.type === "result")?.error_code, "challenge_required");
  } finally {
    await redirectStub.close();
    await challengeStub.close();
    rmSync(workDir, { force: true, recursive: true });
  }
});

test("gemini-web L2 headless CDP refreshes rotating cookies and syncs sessions", async () => {
  const workDir = mkdtempSync(path.join(tmpdir(), "aiw-gemini-cdp-"));
  const cdpStub = await startCdpStub((method, params) => {
    if (method === "Runtime.evaluate") {
      const expr = String(params.expression || "");
      if (expr.includes("document.readyState")) return { result: { value: "complete" } };
      if (expr.includes("/*AIW:gemini-probe*/")) {
        return {
          result: {
            value: {
              href: "https://gemini.google.com/app",
              title: "Gemini",
              textBody: "Hello",
              wiz: {
                SNlM0e: "cdp-at-token",
                FdrFJe: "cdp-sid",
                cfb2h: "cdp-bl",
                eptZe: "/_/BardChatUi",
                oPEP7c: "bob@gmail.com",
              },
              ariaLabel: "Google Account: Bob Chen (bob@gmail.com)",
              avatarUrl: "https://lh3.googleusercontent.com/a/bob",
            },
          },
        };
      }
      if (expr.includes("/*AIW:gemini-batch*/")) {
        if (expr.includes('"MaZiqc"') && expr.includes("[1,null,1]")) {
          const items = [["c_cdp_1", "CDP Chat", null, null, null, [1732500500, 0]]];
          return { result: { value: { status: 200, url: "https://gemini.google.com", body: batchexecuteEnvelope("MaZiqc", [null, null, items]) } } };
        }
        if (expr.includes('"MaZiqc"')) {
          return { result: { value: { status: 200, url: "https://gemini.google.com", body: batchexecuteEnvelope("MaZiqc", [null, null, []]) } } };
        }
        if (expr.includes('"hNvQHb"')) {
          const detailBody = [[[["c_cdp_1", "t-1"], null, [["Prompt via CDP"]], [[[[null, null, null], ["Reply via CDP"]]]]]]];
          return { result: { value: { status: 200, url: "https://gemini.google.com", body: batchexecuteEnvelope("hNvQHb", detailBody) } } };
        }
      }
    }
    if (method === "Network.getAllCookies") {
      return {
        cookies: [
          { name: "__Secure-1PSID", value: "psid-cdp", domain: ".google.com", path: "/", secure: true, httpOnly: true },
          { name: "__Secure-1PSIDTS", value: "rotated-cdp-ts", domain: ".google.com", path: "/", secure: true, httpOnly: true },
        ],
      };
    }
    return {};
  });

  try {
    const events = await runPluginAsync({
      protocol_version: 2,
      action: "sync",
      mode: "headless",
      account_id: "acc-2",
      site_id: "gemini-web",
      target_url: "https://gemini.google.com/app",
      cdp_endpoint: cdpStub.endpoint,
      work_dir: workDir,
      credentials: { cookies: [] },
    });

    const identity = events.find((e) => e.type === "identity");
    assert.equal(identity.account_identifier, "bob@gmail.com");
    assert.equal(identity.display_name, "Bob Chen");

    const creds = events.find((e) => e.type === "credentials_updated");
    assert.equal(creds.cookies.find((c) => c.name === "__Secure-1PSIDTS")?.value, "rotated-cdp-ts");

    const result = events.find((e) => e.type === "result");
    assert.equal(result.status, "ok");
    assert.equal(result.cursor.listed_sessions, 1);
    assert.equal(result.cursor.changed_sessions, 1);
  } finally {
    await cdpStub.close();
    rmSync(workDir, { force: true, recursive: true });
  }
});

test("gemini-web L3 interactive CDP waits for login completion and emits identity + credentials", async () => {
  const workDir = mkdtempSync(path.join(tmpdir(), "aiw-gemini-interactive-"));
  let probeCount = 0;
  const cdpStub = await startCdpStub((method, params) => {
    if (method === "Runtime.evaluate") {
      const expr = String(params.expression || "");
      if (expr.includes("document.readyState")) return { result: { value: "complete" } };
      if (expr.includes("/*AIW:gemini-probe*/")) {
        probeCount += 1;
        if (probeCount < 2) {
          return {
            result: {
              value: {
                href: "https://accounts.google.com/ServiceLogin",
                title: "Sign in - Google Accounts",
                textBody: "Sign in",
                wiz: { SNlM0e: "", FdrFJe: "", cfb2h: "", eptZe: "", oPEP7c: "" },
                ariaLabel: "",
                avatarUrl: "",
              },
            },
          };
        }
        return {
          result: {
            value: {
              href: "https://gemini.google.com/app",
              title: "Gemini",
              textBody: "Welcome",
              wiz: { SNlM0e: "interactive-at", FdrFJe: "sid", cfb2h: "bl", eptZe: "/_/BardChatUi", oPEP7c: "carol@gmail.com" },
              ariaLabel: "Google Account: Carol Lin (carol@gmail.com)",
              avatarUrl: "https://lh3.googleusercontent.com/a/carol",
            },
          },
        };
      }
    }
    if (method === "Network.getAllCookies") {
      return {
        cookies: [
          { name: "__Secure-1PSID", value: "psid-carol", domain: ".google.com", path: "/", secure: true, httpOnly: true },
        ],
      };
    }
    return {};
  });

  try {
    const events = await runPluginAsync({
      protocol_version: 2,
      action: "login",
      mode: "interactive",
      account_id: "acc-3",
      site_id: "gemini-web",
      target_url: "https://gemini.google.com/app",
      cdp_endpoint: cdpStub.endpoint,
      work_dir: workDir,
      credentials: { cookies: [] },
    });

    assert.ok(probeCount >= 2);
    assert.equal(events.find((e) => e.type === "identity")?.account_identifier, "carol@gmail.com");
    assert.equal(events.find((e) => e.type === "credentials_updated")?.cookies.length, 1);
    assert.equal(events.find((e) => e.type === "result")?.status, "ok");
  } finally {
    await cdpStub.close();
    rmSync(workDir, { force: true, recursive: true });
  }
});
