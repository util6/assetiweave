import { describe, expect, it } from "vitest";
import { buildBatchRequest, parseDetailSnapshot, parseFrames, parseListSnapshot } from "@/drivers/gemini-web/batchexecute";
import type { SlotContext } from "@/drivers/gemini-web/site";

function contextFor(slot: number, overrides: Partial<SlotContext> = {}): SlotContext {
  return {
    slot,
    token: `tok-${slot}`,
    sid: `sid-${slot}`,
    bl: `bl-${slot}`,
    endpointBase: "/_/BardChatUi",
    language: "zh-CN",
    email: `${slot}@x.com`,
    displayName: null,
    avatarUrl: null,
    ...overrides,
  };
}

describe("buildBatchRequest", () => {
  it("binds route prefix, source-path and at token to the same slot", () => {
    const request = buildBatchRequest(contextFor(3), "MaZiqc", [100, null, [1, null, 1]], 100000);

    const url = new URL(request.url);
    expect(url.origin).toBe("https://gemini.google.com");
    expect(url.pathname).toBe("/u/3/_/BardChatUi/data/batchexecute");
    expect(url.searchParams.get("source-path")).toBe("/u/3/app");
    expect(url.searchParams.get("rpcids")).toBe("MaZiqc");
    expect(url.searchParams.get("hl")).toBe("zh-CN");
    expect(url.searchParams.get("bl")).toBe("bl-3");
    expect(url.searchParams.get("f.sid")).toBe("sid-3");
    expect(url.searchParams.get("rt")).toBe("c");
    expect(url.searchParams.get("_reqid")).toBe("100000");

    const body = new URLSearchParams(request.body ?? "");
    expect(body.get("at")).toBe("tok-3");
    expect(JSON.parse(body.get("f.req") ?? "null")).toEqual([
      [["MaZiqc", "[100,null,[1,null,1]]", null, "generic"]],
    ]);
    expect(request.headers?.Referer).toBe("https://gemini.google.com/u/3/app");
    expect(request.headers?.Origin).toBe("https://gemini.google.com");
  });

  it("refuses to build a request for an unbound slot context", () => {
    expect(() => buildBatchRequest(contextFor(0, { slot: null }), "MaZiqc", [], 1)).toThrow(
      /slot/i,
    );
  });

  it("never falls back to the default /app route when the slot is known", () => {
    const request = buildBatchRequest(contextFor(5), "hNvQHb", [], 1);
    expect(new URL(request.url).pathname.startsWith("/u/5/")).toBe(true);
    expect(new URL(request.url).searchParams.get("source-path")).toBe("/u/5/app");
  });
});

describe("parseFrames", () => {
  it("strips the anti-XSSI prefix and length markers", () => {
    const body = [")]}'", "42", JSON.stringify([["wrb.fr", "MaZiqc", "[]", null, null, null, "generic"]]), ""].join("\n");
    expect(parseFrames(body)).toEqual([["wrb.fr", "MaZiqc", "[]", null, null, null, "generic"]]);
  });
});

describe("parseListSnapshot", () => {
  it("reads items and the next page cursor", () => {
    const inner = JSON.stringify([null, "next-cursor", [["c_1", "Title 1", null, null, null, [1700000000, 0]]]]);
    const frames = [["wrb.fr", "MaZiqc", inner, null, null, null, "generic"]];

    expect(parseListSnapshot(frames)).toEqual({
      cursor: "next-cursor",
      items: [["c_1", "Title 1", null, null, null, [1700000000, 0]]],
    });
  });

  it("returns an empty snapshot when no frame carries a list body", () => {
    expect(parseListSnapshot([["wrb.fr", "MaZiqc", null, null]])).toEqual({ cursor: null, items: [] });
  });
});

describe("parseDetailSnapshot", () => {
  it("decodes the first frame body string", () => {
    const frames = [["wrb.fr", "hNvQHb", JSON.stringify([["turn"]]), null, null, null, "generic"]];
    expect(parseDetailSnapshot(frames)).toEqual([["turn"]]);
  });

  it("returns null when no frame carries a body", () => {
    expect(parseDetailSnapshot([])).toBeNull();
  });
});
