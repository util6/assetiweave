import { describe, expect, it } from "vitest";
import { listConversations } from "@/drivers/gemini-web/list";
import type { SlotContext } from "@/drivers/gemini-web/site";
import { ok, recordingExecutor, type RecordingExecutor } from "./support/fixtures";

function contextFor(slot: number): SlotContext {
  return {
    slot,
    token: `tok-${slot}`,
    sid: `sid-${slot}`,
    bl: `bl-${slot}`,
    endpointBase: "/_/BardChatUi",
    language: "en",
    email: `${slot}@x.com`,
    displayName: null,
    avatarUrl: null,
  };
}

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

function routedExecutor(
  pages: (request: { flag: number; cursor: string | null }) => string,
): RecordingExecutor {
  return recordingExecutor((request) => {
    const params = new URL(request.url).searchParams;
    expect(params.get("rpcids")).toBe("MaZiqc");
    const payload = JSON.parse(
      JSON.parse(new URLSearchParams(request.body ?? "").get("f.req") ?? "[]")[0][0][1],
    ) as [number, string | null, [number, null, number]];
    return ok(request, pages({ flag: payload[2][0], cursor: payload[1] }));
  });
}

const WATERMARK = new Date(1700000000 * 1000).toISOString();

describe("listConversations", () => {
  it("scans every pinned page and stops history paging at the watermark page", async () => {
    const executor = routedExecutor(({ flag, cursor }) => {
      if (flag === 1) {
        return cursor === null
          ? listFrame([["c_pin1", "Pinned", 1700000500]], "pin-next")
          : listFrame([["c_pin2", "Pinned 2", 1700000400]], null);
      }
      return cursor === null
        ? listFrame(
            [
              ["c_new", "New", 1700000900],
              ["c_old", "Old", 1700000100],
            ],
            "page-2",
          )
        : listFrame([["c_older", "Older", 1699999000]], "page-3");
    });

    const result = await listConversations(contextFor(1), executor, { maxUpdatedAt: WATERMARK });

    expect(result.items.map((item) => item.cid)).toEqual([
      "c_pin1",
      "c_pin2",
      "c_new",
      "c_old",
      "c_older",
    ]);
    expect(result.truncated).toBe(true);
  });

  it("keeps paging history while the current page is newer than the watermark", async () => {
    const executor = routedExecutor(({ flag, cursor }) => {
      if (flag === 1) return listFrame([], null);
      return cursor === null
        ? listFrame([["c_a", "A", 1700000900]], "p2")
        : listFrame([["c_b", "B", 1700000800]], null);
    });

    const result = await listConversations(contextFor(0), executor, {
      maxUpdatedAt: new Date(1699999999 * 1000).toISOString(),
    });

    expect(result.items.map((item) => item.cid)).toEqual(["c_a", "c_b"]);
    expect(result.truncated).toBe(false);
  });

  it("stops paging as soon as a page sits at or below the watermark", async () => {
    const executor = routedExecutor(({ flag, cursor }) => {
      if (flag === 1) return listFrame([], null);
      return cursor === null
        ? listFrame([["c_eq", "Equal", 1700000000]], "p2")
        : listFrame([["c_never", "Never", 1699000000]], null);
    });

    const result = await listConversations(contextFor(0), executor, { maxUpdatedAt: WATERMARK });

    expect(result.items.map((item) => item.cid)).toEqual(["c_eq"]);
    expect(result.truncated).toBe(true);
  });

  it("scans all history pages when no watermark is known", async () => {
    const executor = routedExecutor(({ flag, cursor }) => {
      if (flag === 1) return listFrame([], null);
      return cursor === null
        ? listFrame([["c_a", "A", 1700000900]], "p2")
        : listFrame([["c_b", "B", 1700000800]], null);
    });

    const result = await listConversations(contextFor(0), executor, { maxUpdatedAt: null });

    expect(result.items.map((item) => item.cid)).toEqual(["c_a", "c_b"]);
    expect(result.truncated).toBe(false);
  });

  it("caps paging at 20 pages per flag", async () => {
    const executor = routedExecutor(({ flag }) =>
      flag === 1 ? listFrame([], null) : listFrame([["c_x", "X", 1700000900]], "always-more"),
    );

    const result = await listConversations(contextFor(0), executor, { maxUpdatedAt: null });

    expect(result.pages).toBe(21);
  });

  it("dedupes conversations that appear in both pinned and history lists", async () => {
    const executor = routedExecutor(({ flag }) =>
      flag === 1
        ? listFrame([["c_dup", "Pinned", 1700000900]], null)
        : listFrame([["c_dup", "History", 1700000900]], null),
    );

    const result = await listConversations(contextFor(0), executor, { maxUpdatedAt: null });

    expect(result.items).toHaveLength(1);
    expect(result.items[0].title).toBe("Pinned");
    expect(result.items[0].pinned).toBe(true);
  });

  it("routes every request to the bound slot", async () => {
    const executor = routedExecutor(() => listFrame([], null));

    await listConversations(contextFor(4), executor, { maxUpdatedAt: null });

    expect(
      executor.calls.every((call) => new URL(call.url).pathname.startsWith("/u/4/")),
    ).toBe(true);
    expect(
      executor.calls.every(
        (call) => new URL(call.url).searchParams.get("source-path") === "/u/4/app",
      ),
    ).toBe(true);
  });

  it("marks items with an ISO updated timestamp", async () => {
    const executor = routedExecutor(() => listFrame([["c_1", "One", 1700000000]], null));

    const result = await listConversations(contextFor(0), executor, { maxUpdatedAt: null });

    expect(result.items[0].updatedAt).toBe(WATERMARK);
  });
});
