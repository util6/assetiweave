import { describe, expect, it, vi } from "vitest";
import { createBridgeClient, BridgeError } from "@/bridge/client";

type FetchStub = ReturnType<typeof makeFetch>;

function makeFetch(respond: (url: string, init: RequestInit) => Response | Promise<Response>) {
  return vi.fn(async (url: string, init: RequestInit) => respond(url, init));
}

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

function clientWith(fetchStub: FetchStub, token: string | null = "tok") {
  return createBridgeClient({
    fetchImpl: fetchStub as unknown as typeof fetch,
    port: 47329,
    extensionVersion: "0.1.0",
    browser: "chrome",
    getToken: () => token,
  });
}

function callOf(fetchStub: FetchStub, index = 0): { url: string; init: RequestInit } {
  const call = fetchStub.mock.calls[index];
  return { url: call[0], init: call[1] };
}

describe("bridge client hello", () => {
  it("posts the locked hello request and unwraps the envelope", async () => {
    const fetchStub = makeFetch(() =>
      jsonResponse({
        ok: true,
        data: { server_id: "s1", server_version: "0.7.0", protocol_version: 1, paired: false },
      }),
    );

    const hello = await clientWith(fetchStub).hello();

    expect(hello).toEqual({
      server_id: "s1",
      server_version: "0.7.0",
      protocol_version: 1,
      paired: false,
    });
    const { url, init } = callOf(fetchStub);
    expect(url).toBe("http://127.0.0.1:47329/v1/hello");
    expect(init.method).toBe("POST");
    expect(JSON.parse(String(init.body))).toEqual({
      client: "web-companion",
      extension_version: "0.1.0",
      protocol_version: 1,
    });
  });

  it("surfaces the bridge error code and message", async () => {
    const fetchStub = makeFetch(() =>
      jsonResponse({ ok: false, error: { code: "bad_origin", message: "nope" } }, 403),
    );

    await expect(clientWith(fetchStub).hello()).rejects.toMatchObject({
      code: "bad_origin",
      message: "nope",
    });
  });
});

describe("bridge client pair", () => {
  it("sends the pairing code and returns the token", async () => {
    const fetchStub = makeFetch(() =>
      jsonResponse({ ok: true, data: { instance_id: "i1", token: "t1", server_id: "s1" } }),
    );

    const paired = await clientWith(fetchStub, null).pair("1234-5678");

    expect(paired.token).toBe("t1");
    const { url, init } = callOf(fetchStub);
    expect(url).toBe("http://127.0.0.1:47329/v1/pair");
    expect(JSON.parse(String(init.body))).toEqual({
      code: "1234-5678",
      browser: "chrome",
      extension_version: "0.1.0",
    });
  });
});

describe("bridge client poll", () => {
  it("attaches the bearer token and returns sync_config with the task", async () => {
    const fetchStub = makeFetch(() =>
      jsonResponse({
        ok: true,
        data: {
          sync_config: { enabled_sites: ["gemini-web"], disabled_accounts: [], cursors: [] },
          task: { task_id: "t1", site_ids: ["gemini-web"], mode: "incremental" },
        },
      }),
    );

    const polled = await clientWith(fetchStub).poll({
      poll_mode: "wait",
      supported_sites: ["gemini-web"],
      inflight_task_ids: [],
    });

    expect(polled?.task?.task_id).toBe("t1");
    const { url, init } = callOf(fetchStub);
    expect(url).toBe("http://127.0.0.1:47329/v1/ext/poll");
    expect((init.headers as Record<string, string>).Authorization).toBe("Bearer tok");
  });

  it("returns null on the HTTP 204 long-poll idle timeout", async () => {
    const fetchStub = makeFetch(() => new Response(null, { status: 204 }));

    const polled = await clientWith(fetchStub).poll({
      poll_mode: "wait",
      supported_sites: ["gemini-web"],
      inflight_task_ids: [],
    });

    expect(polled).toBeNull();
  });
});

describe("bridge client ingest", () => {
  it("posts the locked ingest payload", async () => {
    const fetchStub = makeFetch(() =>
      jsonResponse({
        ok: true,
        data: { account_id: "a1", imported_sessions: 2, changed_sessions: 2, skipped_sessions: 0 },
      }),
    );

    const result = await clientWith(fetchStub).ingest({
      task_id: "t1",
      site_id: "gemini-web",
      account: { account_identifier: "alice@x.com" },
      sessions: [{ external_id: "c_1" }],
      cursor: { max_updated_at: "2023-11-14T22:13:20.000Z" },
    });

    expect(result.imported_sessions).toBe(2);
    const { url, init } = callOf(fetchStub);
    expect(url).toBe("http://127.0.0.1:47329/v1/ext/ingest");
    expect(JSON.parse(String(init.body))).toEqual({
      task_id: "t1",
      site_id: "gemini-web",
      account: { account_identifier: "alice@x.com" },
      sessions: [{ external_id: "c_1" }],
      cursor: { max_updated_at: "2023-11-14T22:13:20.000Z" },
    });
  });
});

describe("bridge client task result", () => {
  it("settles the task at the task scoped path", async () => {
    const fetchStub = makeFetch(() => jsonResponse({ ok: true, data: { settled: true } }));

    const settled = await clientWith(fetchStub).reportTaskResult("t 1", {
      status: "succeeded",
      site_reports: [
        { site_id: "gemini-web", discovered_accounts: 1, synced_accounts: 1, imported_sessions: 3 },
      ],
    });

    expect(settled).toEqual({ settled: true });
    expect(callOf(fetchStub).url).toBe("http://127.0.0.1:47329/v1/ext/tasks/t%201/result");
  });
});

describe("bridge client transport failures", () => {
  it("reports an offline desktop as a bridge_offline error", async () => {
    const fetchStub = makeFetch(() => {
      throw new TypeError("Failed to fetch");
    });

    const error = await clientWith(fetchStub)
      .hello()
      .catch((caught: unknown) => caught);

    expect(error).toBeInstanceOf(BridgeError);
    expect((error as BridgeError).code).toBe("bridge_offline");
  });

  it("rejects when no token is stored for an authenticated endpoint", async () => {
    const fetchStub = makeFetch(() => jsonResponse({ ok: true, data: {} }));

    await expect(
      clientWith(fetchStub, null).poll({ supported_sites: [], inflight_task_ids: [] }),
    ).rejects.toMatchObject({ code: "not_paired" });
    expect(fetchStub).not.toHaveBeenCalled();
  });
});
