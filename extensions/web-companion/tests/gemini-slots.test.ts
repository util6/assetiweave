import { describe, expect, it } from "vitest";
import { discoverSlotContexts, parseSlotContext } from "@/drivers/gemini-web/site";
import { htmlForSlot, ok, recordingExecutor, slotOf } from "./support/fixtures";

describe("parseSlotContext", () => {
  it("extracts token, sid, build label, endpoint base, language and identity", () => {
    const context = parseSlotContext(htmlForSlot(2, "Alice@Gmail.com"));
    expect(context).toEqual({
      slot: null,
      token: "tok-2",
      sid: "sid-2",
      bl: "bl-2",
      endpointBase: "/_/BardChatUi",
      language: "zh-CN",
      email: "alice@gmail.com",
      displayName: "User 2",
      avatarUrl: "https://lh3.googleusercontent.com/a/avatar2",
    });
  });

  it("reports an anonymous slot when the CSRF token is missing", () => {
    const html = htmlForSlot(0, null).replace('"SNlM0e":"tok-0",', "");
    expect(parseSlotContext(html)).toBeNull();
  });

  it("reports an anonymous slot when no signed-in email is published", () => {
    expect(parseSlotContext(htmlForSlot(1, null))).toBeNull();
  });
});

describe("discoverSlotContexts", () => {
  it("probes /u/0 through /u/5 and dedupes by normalized email", async () => {
    const pages: Record<number, string> = {
      0: htmlForSlot(0, "alice@gmail.com"),
      1: htmlForSlot(1, "ALICE@gmail.com"),
      2: htmlForSlot(2, "bob@company.com"),
      3: htmlForSlot(3, null),
      4: htmlForSlot(4, "carol@company.com"),
      5: htmlForSlot(5, "bob@company.com"),
    };
    const executor = recordingExecutor((request) =>
      ok(request, pages[slotOf(request.url)] ?? ""),
    );

    const contexts = await discoverSlotContexts(executor);

    expect(contexts.map((entry) => [entry.slot, entry.email])).toEqual([
      [0, "alice@gmail.com"],
      [2, "bob@company.com"],
      [4, "carol@company.com"],
    ]);
  });

  it("skips slots that redirect to the Google login page", async () => {
    const executor = recordingExecutor((request) =>
      slotOf(request.url) === 0
        ? ok(request, htmlForSlot(0, "alice@gmail.com"))
        : { status: 302, url: "https://accounts.google.com/ServiceLogin", body: "" },
    );

    const contexts = await discoverSlotContexts(executor);

    expect(contexts.map((entry) => entry.email)).toEqual(["alice@gmail.com"]);
  });

  it("locks each email to the slot that actually served it", async () => {
    const executor = recordingExecutor((request) => {
      const slot = slotOf(request.url);
      return ok(request, htmlForSlot(slot, `${slot}@x.com`));
    });

    const contexts = await discoverSlotContexts(executor);

    expect(contexts[1]).toMatchObject({ slot: 1, email: "1@x.com" });
  });

  it("binds the slot index to the probed URL, not to the served page", async () => {
    const executor = recordingExecutor((request) => {
      const slot = slotOf(request.url);
      const served = slot === 0 ? 3 : slot;
      return ok(request, htmlForSlot(served, `${served}@x.com`));
    });

    const contexts = await discoverSlotContexts(executor);

    expect(contexts[0]).toMatchObject({ slot: 0, email: "3@x.com" });
  });
});
