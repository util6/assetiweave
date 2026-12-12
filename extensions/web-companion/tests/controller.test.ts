import { describe, expect, it, vi } from "vitest";
import { createController } from "@/background/controller";
import type { BrowserApi, StorageArea } from "@/shared/browser";

function memoryStorage(): StorageArea {
  const data: Record<string, unknown> = {};
  return {
    async get(keys) {
      if (keys === null) return { ...data };
      const list = Array.isArray(keys) ? keys : [keys];
      const result: Record<string, unknown> = {};
      for (const key of list) if (key in data) result[key] = data[key];
      return result;
    },
    async set(items) {
      Object.assign(data, items);
    },
    async remove(keys) {
      for (const key of Array.isArray(keys) ? keys : [keys]) delete data[key];
    },
  };
}

function fakeBrowser(): BrowserApi {
  return {
    alarms: { create: vi.fn(), clear: vi.fn(async () => true), onAlarm: { addListener: vi.fn() } },
    storage: { local: memoryStorage() },
    runtime: {
      getManifest: () => ({ version: "0.1.0" }),
      sendMessage: vi.fn(async () => null),
      onMessage: { addListener: vi.fn() },
    },
    tabs: { query: vi.fn(async () => []) },
  };
}

function jsonFetch(handler: (url: string, body: unknown) => unknown): typeof fetch {
  return (async (url: string, init: RequestInit) => {
    const payload = handler(String(url), JSON.parse(String(init.body ?? "{}")));
    if (payload === null) return new Response(null, { status: 204 });
    return new Response(JSON.stringify(payload), {
      status: 200,
      headers: { "Content-Type": "application/json" },
    });
  }) as unknown as typeof fetch;
}

const NOT_LOGGED_IN_HTML = "<html><body>anonymous</body></html>";

function siteFetch(): typeof fetch {
  return (async () =>
    new Response(NOT_LOGGED_IN_HTML, { status: 200 })) as unknown as typeof fetch;
}

describe("background controller", () => {
  it("pairs with an 8 digit code and exposes the paired snapshot", async () => {
    const browser = fakeBrowser();
    const fetchImpl = jsonFetch((url) => {
      if (url.endsWith("/v1/pair")) {
        return { ok: true, data: { instance_id: "i1", token: "t1", server_id: "s1" } };
      }
      return { ok: true, data: {} };
    });
    const controller = createController({ browser, fetchImpl });

    const reply = await controller.handleMessage({ type: "pair", code: "1234-5678" });

    expect(reply.ok).toBe(true);
    expect(reply.snapshot.paired).toBe(true);
    expect(reply.snapshot.connection).toBe("online");
    controller.dispose();
  });

  it("reports the bridge error when pairing fails", async () => {
    const browser = fakeBrowser();
    const fetchImpl = jsonFetch((url) =>
      url.endsWith("/v1/pair")
        ? { ok: false, error: { code: "invalid_code", message: "expired" } }
        : { ok: true, data: {} },
    );
    const controller = createController({ browser, fetchImpl });

    const reply = await controller.handleMessage({ type: "pair", code: "0000-0000" });

    expect(reply.ok).toBe(false);
    expect(reply.message).toContain("invalid_code");
    expect(reply.snapshot.paired).toBe(false);
  });

  it("unbinds, clears periodic alarm, and clears the discovered accounts", async () => {
    const browser = fakeBrowser();
    const fetchImpl = jsonFetch(() => ({ ok: true, data: {} }));
    const controller = createController({ browser, fetchImpl });
    await controller.handleMessage({ type: "pair", code: "1234-5678" });

    const reply = await controller.handleMessage({ type: "unpair" });

    expect(browser.alarms.clear).toHaveBeenCalledWith("assetiweave-web-companion-periodic");
    expect(reply.snapshot.paired).toBe(false);
    expect(reply.snapshot.connection).toBe("unpaired");
    expect(reply.snapshot.discoveredAccounts).toEqual([]);
  });

  it("persists a custom bridge port", async () => {
    const browser = fakeBrowser();
    const controller = createController({
      browser,
      fetchImpl: jsonFetch(() => ({ ok: true, data: {} })),
    });

    const reply = await controller.handleMessage({
      type: "save-settings",
      settings: { port: 50000, intervalMinutes: 0 },
    });

    expect(reply.snapshot.settings).toEqual({ port: 50000, intervalMinutes: 0 });
  });

  it("marks the desktop offline when a manual sync cannot reach the bridge", async () => {
    const browser = fakeBrowser();
    const failing = (async (url: string) => {
      if (String(url).endsWith("/v1/pair")) {
        return new Response(
          JSON.stringify({ ok: true, data: { instance_id: "i1", token: "t1", server_id: "s1" } }),
          { status: 200, headers: { "Content-Type": "application/json" } },
        );
      }
      throw new TypeError("Failed to fetch");
    }) as unknown as typeof fetch;
    const controller = createController({ browser, fetchImpl: failing });
    await controller.handleMessage({ type: "pair", code: "1234-5678" });

    const reply = await controller.handleMessage({ type: "sync-now" });

    expect(reply.ok).toBe(false);
    expect(reply.snapshot.lastError).toContain("bridge_offline");
    controller.dispose();
  });

  it("rebuilds the scheduler so a saved port takes effect without a worker restart", async () => {
    const browser = fakeBrowser();
    const seenPorts: string[] = [];
    const fetchImpl = (async (url: string, init: RequestInit) => {
      seenPorts.push(new URL(String(url)).port);
      const body = JSON.parse(String(init.body ?? "{}")) as { code?: string };
      if (String(url).endsWith("/v1/pair")) {
        return new Response(
          JSON.stringify({ ok: true, data: { instance_id: "i1", token: "t1", server_id: "s1" } }),
          { status: 200, headers: { "Content-Type": "application/json" } },
        );
      }
      if (String(url).endsWith("/v1/ext/poll") && body) {
        return new Response(null, { status: 204 });
      }
      return new Response(JSON.stringify({ ok: true, data: {} }), {
        status: 200,
        headers: { "Content-Type": "application/json" },
      });
    }) as unknown as typeof fetch;
    const controller = createController({ browser, fetchImpl });

    await controller.handleMessage({ type: "pair", code: "1234-5678" });
    await controller.handleMessage({
      type: "save-settings",
      settings: { port: 50000, intervalMinutes: 0 },
    });
    const reply = await controller.handleMessage({ type: "sync-now" });

    expect(reply.snapshot.settings).toEqual({ port: 50000, intervalMinutes: 0 });
    // 「立即同步」必须打到新端口，而不是 bootstrap/配对时锁定的旧端口。
    expect(seenPorts[seenPorts.length - 1]).toBe("50000");
    controller.dispose();
  });

  it("registers the periodic alarm on bootstrap without opening tabs", async () => {
    const browser = fakeBrowser();
    const controller = createController({ browser, fetchImpl: siteFetch() });

    await controller.bootstrap();

    expect(browser.alarms.create).toHaveBeenCalledWith("assetiweave-web-companion-periodic", {
      periodInMinutes: 30,
    });
    expect(browser.tabs.query).not.toHaveBeenCalled();
  });

  it("refreshes discovered accounts and includes them in manual sync-now polls", async () => {
    const browser = fakeBrowser();
    const pollBodies: Array<Record<string, unknown>> = [];
    const htmlWithAccount =
      '<html><body><div aria-label="Google Account: Alice (alice@gmail.com)"></div>' +
      '<script>window.WIZ_global_data={"SNlM0e":"tok","oPEP7c":"alice@gmail.com"};</script></body></html>';
    const fetchImpl = (async (url: string, init: RequestInit) => {
      const target = String(url);
      if (target.startsWith("https://gemini.google.com/u/0/app")) {
        return new Response(htmlWithAccount, { status: 200 });
      }
      if (target.startsWith("https://gemini.google.com/u/")) {
        return new Response(NOT_LOGGED_IN_HTML, { status: 200 });
      }
      if (target.endsWith("/v1/pair")) {
        return new Response(
          JSON.stringify({ ok: true, data: { instance_id: "i1", token: "t1", server_id: "s1" } }),
          { status: 200, headers: { "Content-Type": "application/json" } },
        );
      }
      if (target.endsWith("/v1/ext/poll")) {
        const body = JSON.parse(String(init.body ?? "{}")) as Record<string, unknown>;
        if (body.poll_mode === "immediate") {
          pollBodies.push(body);
          return new Response(null, { status: 204 });
        }
        return new Response(null, { status: 204 });
      }
      return new Response(JSON.stringify({ ok: true, data: {} }), {
        status: 200,
        headers: { "Content-Type": "application/json" },
      });
    }) as unknown as typeof fetch;
    const controller = createController({ browser, fetchImpl });

    await controller.handleMessage({ type: "pair", code: "1234-5678" });
    const reply = await controller.handleMessage({ type: "sync-now" });

    expect(reply.ok).toBe(true);
    expect(reply.snapshot.discoveredAccounts).toEqual([
      {
        site_id: "gemini-web",
        account_identifier: "alice@gmail.com",
        display_name: "Alice",
        avatar_url: null,
      },
    ]);
    expect(pollBodies[0]?.discovered_accounts).toEqual(reply.snapshot.discoveredAccounts);
    controller.dispose();
  });
});
