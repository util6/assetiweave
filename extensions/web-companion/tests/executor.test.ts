import { describe, expect, it, vi } from "vitest";
import {
  createBackgroundExecutor,
  createReservedTabExecutor,
} from "@/drivers/executor";
import { ExecutorUnavailableError } from "@/drivers/types";

describe("background executor", () => {
  it("sends same-origin credentialed requests and returns the final URL", async () => {
    const fetchImpl = vi.fn(async (_url: string, _init: RequestInit) => {
      return new Response("body", { status: 200, headers: { "X-Test": "1" } });
    });
    const executor = createBackgroundExecutor({ fetchImpl: fetchImpl as unknown as typeof fetch });

    const response = await executor.fetch({
      url: "https://gemini.google.com/u/0/app",
      method: "GET",
      headers: { Accept: "text/html" },
    });

    expect(response).toEqual({
      status: 200,
      url: "https://gemini.google.com/u/0/app",
      body: "body",
    });
    const init = fetchImpl.mock.calls[0][1];
    expect(init.credentials).toBe("include");
    expect(init.method).toBe("GET");
  });
});

describe("reserved tab executor", () => {
  const request = { url: "https://gemini.google.com/u/0/app", method: "GET" as const };

  it("refuses to run until a page transport is wired", async () => {
    const tabs = { query: vi.fn(async () => []) };
    const executor = createReservedTabExecutor({ tabs, transport: null });

    await expect(executor.fetch(request)).rejects.toBeInstanceOf(ExecutorUnavailableError);
    expect(tabs.query).not.toHaveBeenCalled();
  });

  it("never opens a tab when no same-origin tab is already open", async () => {
    const tabs = { query: vi.fn(async () => []) };
    const transport = { execute: vi.fn() };
    const executor = createReservedTabExecutor({ tabs, transport });

    await expect(executor.fetch(request)).rejects.toThrow(/never opens tabs/);
    expect(tabs.query).toHaveBeenCalledWith({ url: ["https://gemini.google.com/*"] });
    expect(transport.execute).not.toHaveBeenCalled();
  });

  it("borrows an already-open same-origin tab when a transport exists", async () => {
    const tabs = { query: vi.fn(async () => [{ id: 7, url: "https://gemini.google.com/app" }]) };
    const transport = {
      execute: vi.fn(async () => ({ status: 200, url: request.url, body: "ok" })),
    };
    const executor = createReservedTabExecutor({ tabs, transport });

    const response = await executor.fetch(request);

    expect(response.body).toBe("ok");
    expect(transport.execute).toHaveBeenCalledWith(7, request);
  });
});
