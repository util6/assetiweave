import { describe, expect, it } from "vitest";
import { createGeminiWebDriver } from "@/drivers/gemini-web/driver";
import { createMemorySkipCache } from "@/drivers/gemini-web/skip-cache";
import { htmlForSlot, ok, recordingExecutor, slotOf } from "./support/fixtures";
import type { SiteRequest, SiteResponse } from "@/drivers/types";

function frame(rpcid: string, inner: unknown): string {
  const body = JSON.stringify([
    ["wrb.fr", rpcid, JSON.stringify(inner), null, null, null, "generic"],
  ]);
  return `)]}'\n${body.length}\n${body}\n`;
}

function listFrame(items: Array<[string, string, number]>, cursor: string | null): string {
  return frame("MaZiqc", [
    null,
    cursor,
    items.map(([cid, title, seconds]) => [cid, title, null, null, null, [seconds, 0]]),
  ]);
}

function detailFrame(turns: Array<{ rid: string; user: string; answer: string }>): string {
  return frame("hNvQHb", [
    turns.map((turn) => [
      ["c_1", turn.rid],
      null,
      [[turn.user]],
      [[[[null, null, null], [turn.answer]]]],
    ]),
  ]);
}

interface StubOptions {
  slots: Record<number, string | null>;
  list?: (flag: number) => string;
  detail?: (cid: string) => string;
}

function stubExecutor(options: StubOptions) {
  const detailHits: string[] = [];
  const listHits: number[] = [];
  const executor = recordingExecutor((request: SiteRequest): SiteResponse => {
    const url = new URL(request.url);
    if (url.pathname.endsWith("/app")) {
      const body = options.slots[slotOf(request.url)];
      return body ? ok(request, body) : { status: 404, url: request.url, body: "" };
    }
    const params = url.searchParams;
    const payload = JSON.parse(
      JSON.parse(new URLSearchParams(request.body ?? "").get("f.req") ?? "[]")[0][0][1],
    ) as unknown[];
    if (params.get("rpcids") === "MaZiqc") {
      const flag = (payload[2] as number[])[0];
      listHits.push(flag);
      return ok(request, (options.list ?? (() => listFrame([], null)))(flag));
    }
    detailHits.push(String(payload[0]));
    return ok(request, (options.detail ?? ((cid) => detailFrame([
      { rid: `r-${cid}`, user: `q-${cid}`, answer: `a-${cid}` },
    ])))(String(payload[0])));
  });
  return { executor, detailHits, listHits };
}

describe("gemini-web driver", () => {
  it("discovers every signed-in slot as a distinct account", async () => {
    const { executor } = stubExecutor({
      slots: {
        0: htmlForSlot(0, "alice@gmail.com"),
        1: htmlForSlot(1, "bob@company.com"),
      },
    });
    const driver = createGeminiWebDriver({ executor });

    const accounts = await driver.discoverAccounts();

    expect(accounts.map((account) => account.account_identifier)).toEqual([
      "alice@gmail.com",
      "bob@company.com",
    ]);
    expect(accounts[0]).toMatchObject({ site_id: "gemini-web", display_name: "User 0" });
  });

  it("produces projector-compatible normalized sessions bound to the account slot", async () => {
    const { executor } = stubExecutor({
      slots: { 2: htmlForSlot(2, "carol@company.com") },
      list: (flag) =>
        flag === 1 ? listFrame([], null) : listFrame([["c_1", "Hello", 1700000000]], null),
      detail: () => detailFrame([{ rid: "r1", user: "hi", answer: "hello" }]),
    });
    const driver = createGeminiWebDriver({ executor });
    const [account] = await driver.discoverAccounts();

    const result = await driver.syncAccountIncremental(account, null);

    expect(result.sessions).toHaveLength(1);
    expect(result.sessions[0]).toMatchObject({
      external_id: "c_1",
      title: "Hello",
      project_path: null,
      started_at: null,
      updated_at: new Date(1700000000 * 1000).toISOString(),
      source_locator: "https://gemini.google.com/u/2/app/c_1",
    });
    expect(typeof (result.sessions[0] as { source_fingerprint: string }).source_fingerprint).toBe(
      "string",
    );
    expect(result.cursor).toEqual({ max_updated_at: new Date(1700000000 * 1000).toISOString() });
    expect(result.changed_sessions).toBe(1);
  });

  it("records empty drafts in the skip cache and never re-requests them", async () => {
    const skipCache = createMemorySkipCache();
    const { executor, detailHits } = stubExecutor({
      slots: { 0: htmlForSlot(0, "alice@gmail.com") },
      list: (flag) =>
        flag === 1 ? listFrame([], null) : listFrame([["c_draft", "Draft", 1700000000]], null),
      detail: () => frame("hNvQHb", [[]]),
    });
    const driver = createGeminiWebDriver({ executor, skipCache });
    const [account] = await driver.discoverAccounts();

    const first = await driver.syncAccountIncremental(account, null);
    const second = await driver.syncAccountIncremental(account, null);

    expect(first.sessions).toEqual([]);
    expect(first.skipped_sessions).toBe(1);
    expect(second.skipped_sessions).toBe(1);
    expect(detailHits).toEqual(["c_draft"]);
    expect(skipCache.entries()).toEqual([["c_draft", new Date(1700000000 * 1000).toISOString()]]);
  });

  it("re-requests an empty draft once its updated_at changes", async () => {
    const skipCache = createMemorySkipCache();
    let updated = 1700000000;
    const { executor, detailHits } = stubExecutor({
      slots: { 0: htmlForSlot(0, "alice@gmail.com") },
      list: (flag) =>
        flag === 1 ? listFrame([], null) : listFrame([["c_draft", "Draft", updated]], null),
      detail: () => frame("hNvQHb", [[]]),
    });
    const driver = createGeminiWebDriver({ executor, skipCache });
    const [account] = await driver.discoverAccounts();

    await driver.syncAccountIncremental(account, null);
    updated = 1700000900;
    await driver.syncAccountIncremental(account, null);

    expect(detailHits).toEqual(["c_draft", "c_draft"]);
  });

  it("rebinds to the new slot when slot order drifts between discovery and sync", async () => {
    let drift = false;
    const { executor } = stubExecutor({
      slots: {},
    });
    const drifted = recordingExecutor((request) => {
      const slot = slotOf(request.url);
      if (request.url.endsWith("/app")) {
        const email = drift ? (slot === 0 ? "bob@x.com" : "alice@x.com") : slot === 0 ? "alice@x.com" : "bob@x.com";
        return ok(request, htmlForSlot(slot, email));
      }
      return executor.fetch(request);
    });
    const driver = createGeminiWebDriver({ executor: drifted });
    const [alice] = await driver.discoverAccounts();

    drift = true;
    const result = await driver.syncAccountIncremental(alice, null);

    const batchCalls = drifted.calls.filter((call) => call.url.includes("batchexecute"));
    expect(batchCalls.length).toBeGreaterThan(0);
    expect(
      batchCalls.every((call) => new URL(call.url).pathname.startsWith("/u/1/")),
    ).toBe(true);
    expect(result.error_code).toBeNull();
  });

  it("fails closed when the account slot no longer serves that email anywhere", async () => {
    const executor = recordingExecutor((request) => {
      if (request.url.endsWith("/app")) {
        return ok(request, htmlForSlot(slotOf(request.url), "someone-else@x.com"));
      }
      return ok(request, listFrame([], null));
    });
    const driver = createGeminiWebDriver({ executor });

    const result = await driver.syncAccountIncremental(
      {
        site_id: "gemini-web",
        account_identifier: "alice@x.com",
        display_name: null,
        avatar_url: null,
        handle: { slot: 0 },
      },
      null,
    );

    expect(result.sessions).toEqual([]);
    expect(result.error_code).toBe("account_slot_unavailable");
  });

  it("never advances the watermark past an empty draft", async () => {
    const { executor } = stubExecutor({
      slots: { 0: htmlForSlot(0, "alice@gmail.com") },
      list: (flag) =>
        flag === 1 ? listFrame([], null) : listFrame([["c_draft", "Draft", 1700000000]], null),
      detail: () => frame("hNvQHb", [[]]),
    });
    const driver = createGeminiWebDriver({ executor });
    const [account] = await driver.discoverAccounts();

    const result = await driver.syncAccountIncremental(account, {
      max_updated_at: "2020-01-01T00:00:00.000Z",
    });

    expect(result.cursor).toEqual({ max_updated_at: "2020-01-01T00:00:00.000Z" });
  });

  it("passes the server watermark into history paging", async () => {
    const { executor, listHits } = stubExecutor({
      slots: { 0: htmlForSlot(0, "alice@gmail.com") },
      list: (flag) =>
        flag === 1
          ? listFrame([], null)
          : listFrame([["c_old", "Old", 1699000000]], "more"),
    });
    const driver = createGeminiWebDriver({ executor });
    const [account] = await driver.discoverAccounts();

    const result = await driver.syncAccountIncremental(account, {
      max_updated_at: new Date(1700000000 * 1000).toISOString(),
    });

    expect(result.listed_sessions).toBe(1);
    expect(listHits.filter((flag) => flag === 0)).toHaveLength(1);
  });

  it("skips fetching details for sessions at or below the server watermark", async () => {
    const { executor, detailHits } = stubExecutor({
      slots: { 0: htmlForSlot(0, "alice@gmail.com") },
      list: (flag) =>
        flag === 1
          ? listFrame([], null)
          : listFrame(
              [
                ["c_new", "New", 1700000900],
                ["c_eq", "Equal", 1700000000],
                ["c_old", "Old", 1699000000],
              ],
              null,
            ),
    });
    const driver = createGeminiWebDriver({ executor });
    const [account] = await driver.discoverAccounts();

    const result = await driver.syncAccountIncremental(account, {
      max_updated_at: new Date(1700000000 * 1000).toISOString(),
    });

    expect(detailHits).toEqual(["c_new"]);
    expect(result.sessions).toHaveLength(1);
    expect(result.sessions[0]).toMatchObject({ external_id: "c_new" });
    expect(result.skipped_sessions).toBe(2);
    expect(result.cursor).toEqual({
      max_updated_at: new Date(1700000900 * 1000).toISOString(),
    });
  });
});
