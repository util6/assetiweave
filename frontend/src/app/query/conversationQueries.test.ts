import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  conversationAdaptersQueryOptions,
  conversationKeys,
  conversationSessionDetailQueryOptions,
  conversationSessionsInfiniteQueryOptions,
  flattenConversationSessionPages,
  isWebRecordAdapter,
  loadConversationSessionPage,
  modelTagsQueryOptions,
} from "./conversationQueries";
import { HEAVY_QUERY_GC_TIME_MS } from "./cachePolicy";
import * as conversationService from "../../services/conversations";
import { listModelTags } from "../../services/usage";
import type {
  ConversationAdapter,
  ConversationSessionDetail,
} from "../../types";

vi.mock("../../services/usage", async (importOriginal) => {
  const actual =
    await importOriginal<typeof import("../../services/usage")>();
  return { ...actual, listModelTags: vi.fn() };
});

describe("conversationQueries", () => {
  beforeEach(() => {
    vi.mocked(listModelTags).mockReset();
  });

  it("会话缓存按记录类型与搜索隔离", () => {
    expect(conversationKeys.sessions("session", "alpha")).not.toEqual(
      conversationKeys.sessions("session", "beta"),
    );
    expect(conversationKeys.sessions("session", "alpha")).not.toEqual(
      conversationKeys.sessions("web", "alpha"),
    );
  });

  it("会话详情缓存按记录类型与会话标识隔离", () => {
    expect(conversationKeys.detail("session", "s-1")).not.toEqual(
      conversationKeys.detail("session", "s-2"),
    );
    expect(conversationKeys.detail("session", "s-1")).not.toEqual(
      conversationKeys.detail("web", "s-1"),
    );
  });

  it("conversationSessionDetailQueryOptions 按记录类型调用对应详情服务", async () => {
    const detail = {
      turns: [],
      session: { id: "s-1" },
    } as unknown as ConversationSessionDetail;
    const getSessionSpy = vi
      .spyOn(conversationService, "getConversationSession")
      .mockResolvedValue(detail);
    const getWebSessionSpy = vi
      .spyOn(conversationService, "getWebRecordSession")
      .mockResolvedValue(detail);

    const sessionOptions = conversationSessionDetailQueryOptions(
      "session",
      "s-1",
    );
    expect(sessionOptions.queryKey).toEqual(
      conversationKeys.detail("session", "s-1"),
    );
    await expect((sessionOptions.queryFn as () => unknown)()).resolves.toBe(
      detail,
    );
    expect(getSessionSpy).toHaveBeenCalledWith("s-1");
    expect(getWebSessionSpy).not.toHaveBeenCalled();

    const webOptions = conversationSessionDetailQueryOptions("web", "s-1");
    await expect((webOptions.queryFn as () => unknown)()).resolves.toBe(detail);
    expect(getWebSessionSpy).toHaveBeenCalledWith("s-1");
  });

  it("isWebRecordAdapter 正确识别网页记录适配器", () => {
    expect(
      isWebRecordAdapter({
        id: "chatgpt-web",
        capabilities: ["web_records", "read_session"],
      }),
    ).toBe(true);
    expect(
      isWebRecordAdapter({
        id: "custom-site-web",
        capabilities: ["read_session"],
      }),
    ).toBe(true);
    expect(
      isWebRecordAdapter({ id: "antigravity", capabilities: ["read_session"] }),
    ).toBe(false);
  });

  it("conversationAdaptersQueryOptions 根据 recordKind 隔离会话与网页记录", async () => {
    const mockAdapters: ConversationAdapter[] = [
      {
        id: "antigravity",
        name: "Antigravity",
        capabilities: ["read_session"],
        created_at: "2026-01-01",
        enabled: true,
        input_kinds: ["directory"],
        kind: "external",
        protocol_version: 1,
        trust_state: "trusted",
        updated_at: "2026-01-01",
        version: "1.0",
      },
      {
        id: "chatgpt-web",
        name: "ChatGPT Web",
        capabilities: ["read_session", "web_records"],
        created_at: "2026-01-01",
        enabled: true,
        input_kinds: ["directory"],
        kind: "external",
        protocol_version: 1,
        trust_state: "trusted",
        updated_at: "2026-01-01",
        version: "1.0",
      },
      {
        id: "gemini-web",
        name: "Gemini Web",
        capabilities: ["read_session", "web_records"],
        created_at: "2026-01-01",
        enabled: true,
        input_kinds: ["directory"],
        kind: "external",
        protocol_version: 1,
        trust_state: "trusted",
        updated_at: "2026-01-01",
        version: "1.0",
      },
      {
        id: "claude-code",
        name: "Claude Code",
        capabilities: ["read_session"],
        created_at: "2026-01-01",
        enabled: true,
        input_kinds: ["directory"],
        kind: "external",
        protocol_version: 1,
        trust_state: "trusted",
        updated_at: "2026-01-01",
        version: "1.0",
      },
    ];

    vi.spyOn(conversationService, "listConversationAdapters").mockResolvedValue(
      mockAdapters,
    );

    const sessionOptions = conversationAdaptersQueryOptions("session");
    const sessionResult = await (sessionOptions.queryFn as any)();
    expect(sessionResult.map((a: ConversationAdapter) => a.id)).toEqual([
      "antigravity",
      "claude-code",
    ]);

    const webOptions = conversationAdaptersQueryOptions("web");
    const webResult = await (webOptions.queryFn as any)();
    expect(webResult.map((a: ConversationAdapter) => a.id)).toEqual([
      "chatgpt-web",
      "gemini-web",
    ]);
  });

  it("会话列表缓存对模型标签筛选去空、去重、排序后保持稳定", () => {
    expect(
      conversationKeys.sessions("session", "alpha", 1, 100, null, [
        "beta",
        "",
        "alpha",
        "beta",
        " ",
      ]),
    ).toEqual(
      conversationKeys.sessions("session", "alpha", 1, 100, null, [
        "alpha",
        "beta",
      ]),
    );
    expect(
      conversationKeys.sessions("session", "alpha", 1, 100, null, ["alpha"]),
    ).not.toEqual(
      conversationKeys.sessions("session", "alpha", 1, 100, null, []),
    );
  });

  it("loadConversationSessionPage 将规范化后的模型标签透传为单页请求参数", async () => {
    const listSessions = vi.fn().mockResolvedValue([]);

    await loadConversationSessionPage(
      listSessions,
      null,
      100,
      200,
      null,
      [" beta ", "alpha", "beta", ""],
    );

    expect(listSessions).toHaveBeenCalledTimes(1);
    expect(listSessions).toHaveBeenCalledWith({
      query: null,
      limit: 100,
      offset: 200,
      model_tag_ids: ["alpha", "beta"],
    });
  });

  it("loadConversationSessionPage 在无模型标签筛选时不发送空参数", async () => {
    const listSessions = vi.fn().mockResolvedValue([]);

    await loadConversationSessionPage(listSessions, null, 100, 0, null, []);

    expect(listSessions).toHaveBeenCalledWith({
      query: null,
      limit: 100,
      offset: 0,
    });
  });

  it("conversationSessionsInfiniteQueryOptions 仅拉取单页并正确计算下一页偏移与 gcTime", async () => {
    const makeItem = (id: string) =>
      ({ id, turn_count: 1 }) as unknown as conversationService.ConversationSessionListParams extends never
        ? never
        : import("../../types").ConversationSessionListItem;
    const page1 = Array.from({ length: 100 }, (_, i) => makeItem(`s-${i}`));
    const listSessionsSpy = vi
      .spyOn(conversationService, "listConversationSessions")
      .mockResolvedValueOnce(page1)
      .mockResolvedValueOnce([makeItem("s-99"), makeItem("s-100")]);

    const options = conversationSessionsInfiniteQueryOptions(
      "session",
      " alpha ",
      null,
      ["beta", "alpha", "beta"],
    );

    expect(options.queryKey).toEqual(
      conversationKeys.sessions("session", " alpha ", 1, 100, null, [
        "alpha",
        "beta",
      ]),
    );
    expect(options.gcTime).toBe(HEAVY_QUERY_GC_TIME_MS);
    expect(options.initialPageParam).toBe(0);

    const fetched1 = await (options.queryFn as (ctx: { pageParam: number }) => Promise<unknown[]>)({
      pageParam: 0,
    });
    expect(listSessionsSpy).toHaveBeenCalledTimes(1);
    expect(listSessionsSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        query: "alpha",
        limit: 100,
        offset: 0,
        model_tag_ids: ["alpha", "beta"],
      }),
    );
    expect(
      options.getNextPageParam?.(
        fetched1 as import("../../types").ConversationSessionListItem[],
        [fetched1 as import("../../types").ConversationSessionListItem[]],
        0,
        [0],
      ),
    ).toBe(100);

    const fetched2 = await (options.queryFn as (ctx: { pageParam: number }) => Promise<unknown[]>)({
      pageParam: 100,
    });
    expect(
      options.getNextPageParam?.(
        fetched2 as import("../../types").ConversationSessionListItem[],
        [
          fetched1 as import("../../types").ConversationSessionListItem[],
          fetched2 as import("../../types").ConversationSessionListItem[],
        ],
        100,
        [0, 100],
      ),
    ).toBeUndefined();

    const merged = flattenConversationSessionPages([
      fetched1 as import("../../types").ConversationSessionListItem[],
      fetched2 as import("../../types").ConversationSessionListItem[],
    ]);
    expect(merged).toHaveLength(101);
  });

  it("conversationSessionDetailQueryOptions uses HEAVY_QUERY_GC_TIME_MS", () => {
    const options = conversationSessionDetailQueryOptions("session", "s-1");
    expect(options.gcTime).toBe(HEAVY_QUERY_GC_TIME_MS);
  });

  it("modelTagsQueryOptions 在查询失败时安全降级", async () => {
    const tags = [
      { id: "planning", name: "规划", colorTone: "primary" as const },
    ];
    vi.mocked(listModelTags).mockResolvedValue(tags);

    const options = modelTagsQueryOptions();

    expect(options.queryKey).toEqual(conversationKeys.modelTags());
    await expect(
      (options.queryFn as () => Promise<unknown>)(),
    ).resolves.toEqual(tags);

    vi.mocked(listModelTags).mockRejectedValue(
      new Error("command not registered"),
    );
    await expect(
      (options.queryFn as () => Promise<unknown>)(),
    ).resolves.toEqual([]);
  });
});
