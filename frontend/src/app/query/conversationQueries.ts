import {
  infiniteQueryOptions,
  keepPreviousData,
  queryOptions,
} from "@tanstack/react-query";
import {
  getConversationSession,
  getWebRecordSession,
  listConversationAdapterPackages,
  listConversationAdapters,
  listConversationSessions,
  listWebRecordSessions,
  type ConversationAdapterPackageCatalogEntry,
  type ConversationSessionListParams,
} from "../../services/conversations";
import { listModelTags } from "../../services/usage";
import type {
  ConversationAdapter,
  ConversationRecordKind,
  ConversationSessionDetail,
  ConversationSessionListItem,
  ModelTagDefinition,
} from "../../types";
import {
  CONVERSATION_DETAIL_STALE_TIME_MS,
  HEAVY_QUERY_GC_TIME_MS,
  LOCAL_GC_TIME_MS,
  LOCAL_READ_STALE_TIME_MS,
} from "./cachePolicy";

/**
 * 模型标签筛选进入缓存键与请求参数前统一去空白、去空、去重并排序，
 * 避免同一组选中标签因顺序或重复产生分裂缓存。
 */
function normalizeModelTagIds(modelTagIds: readonly string[] = []): string[] {
  const uniqueIds = new Set<string>();
  for (const id of modelTagIds) {
    const trimmed = id.trim();
    if (trimmed) uniqueIds.add(trimmed);
  }
  return [...uniqueIds].sort();
}

export const conversationKeys = {
  root: () => ["conversations"] as const,
  adaptersPrefix: () => [...conversationKeys.root(), "adapters"] as const,
  adapters: (recordKind: ConversationRecordKind) =>
    [...conversationKeys.adaptersPrefix(), recordKind] as const,
  adapterPackages: () =>
    [...conversationKeys.adaptersPrefix(), "packages"] as const,
  modelTags: () => [...conversationKeys.root(), "model-tags"] as const,
  sessions: (
    recordKind: ConversationRecordKind,
    search: string,
    page = 1,
    pageSize = 100,
    sourceId: string | null = null,
    modelTagIds: readonly string[] = [],
  ) =>
    [
      ...conversationKeys.root(),
      "sessions",
      recordKind,
      search,
      page,
      pageSize,
      sourceId ?? null,
      normalizeModelTagIds(modelTagIds),
    ] as const,
  detailPrefix: () => [...conversationKeys.root(), "detail"] as const,
  detail: (recordKind: ConversationRecordKind, sessionId: string) =>
    [...conversationKeys.detailPrefix(), recordKind, sessionId] as const,
};

const DEFAULT_CONVERSATION_STALE_TIME = LOCAL_READ_STALE_TIME_MS;
export const SESSION_PAGE_SIZE = 100;

export type ListConversationSessionPage = (
  params: ConversationSessionListParams,
) => Promise<ConversationSessionListItem[]>;

export async function loadConversationSessionPage(
  listSessions: ListConversationSessionPage,
  query: string | null,
  pageSize = SESSION_PAGE_SIZE,
  offset = 0,
  sourceId: string | null = null,
  modelTagIds: readonly string[] = [],
): Promise<ConversationSessionListItem[]> {
  const normalizedModelTagIds = normalizeModelTagIds(modelTagIds);
  return listSessions({
    query,
    ...(sourceId ? { source_id: sourceId } : {}),
    ...(normalizedModelTagIds.length > 0
      ? { model_tag_ids: normalizedModelTagIds }
      : {}),
    limit: pageSize,
    offset,
  });
}

export function flattenConversationSessionPages(
  pages?: readonly (readonly ConversationSessionListItem[])[],
): ConversationSessionListItem[] {
  if (!pages || pages.length === 0) return [];
  const seen = new Set<string>();
  const items: ConversationSessionListItem[] = [];
  for (const page of pages) {
    for (const session of page) {
      if (seen.has(session.id)) continue;
      seen.add(session.id);
      items.push(session);
    }
  }
  return items;
}

const CONVERSATION_SESSION_SYNC_SUBKEYS: ReadonlySet<unknown> = new Set([
  "sessions",
  "detail",
]);

/** 结构化判定：该 QueryKey 是否属于 web recordKind 的会话或适配器视图。 */
export function isWebConversationQueryKey(key: readonly unknown[]): boolean {
  return key[0] === "conversations" && key[2] === "web";
}

/** 结构化判定：该 QueryKey 是否属于会话同步需刷新的目录/详情子资源（不含 model-tags）。 */
export function isConversationSessionSyncKey(
  key: readonly unknown[],
): boolean {
  return (
    key[0] === "conversations" && CONVERSATION_SESSION_SYNC_SUBKEYS.has(key[1])
  );
}

export function isWebRecordAdapter(
  adapter: Pick<ConversationAdapter, "id" | "capabilities">,
): boolean {
  return (
    adapter.capabilities.includes("web_records") || adapter.id.endsWith("-web")
  );
}

export function conversationAdapterPackagesQueryOptions() {
  return queryOptions({
    queryKey: conversationKeys.adapterPackages(),
    queryFn: (): Promise<ConversationAdapterPackageCatalogEntry[]> =>
      listConversationAdapterPackages(),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: DEFAULT_CONVERSATION_STALE_TIME,
  });
}

export function conversationAdaptersQueryOptions(
  recordKind: ConversationRecordKind,
) {
  return queryOptions({
    queryKey: conversationKeys.adapters(recordKind),
    queryFn: async (): Promise<ConversationAdapter[]> => {
      const isWeb = recordKind === "web";
      const adapters = await listConversationAdapters();
      return adapters.filter(
        (adapter) => isWebRecordAdapter(adapter) === isWeb,
      );
    },
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: DEFAULT_CONVERSATION_STALE_TIME,
  });
}

export function modelTagsQueryOptions() {
  return queryOptions({
    queryKey: conversationKeys.modelTags(),
    queryFn: async (): Promise<ModelTagDefinition[]> => {
      try {
        return await listModelTags();
      } catch {
        // 标签查询失败不得阻断会话浏览主流程（例如未注册命令的旧运行时）。
        return [];
      }
    },
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: DEFAULT_CONVERSATION_STALE_TIME,
  });
}

export function conversationSessionsInfiniteQueryOptions(
  recordKind: ConversationRecordKind,
  search: string,
  sourceId: string | null = null,
  modelTagIds: readonly string[] = [],
  pageSize = SESSION_PAGE_SIZE,
) {
  const normalizedSourceId = sourceId?.trim() || null;
  const normalizedModelTagIds = normalizeModelTagIds(modelTagIds);
  return infiniteQueryOptions({
    queryKey: conversationKeys.sessions(
      recordKind,
      search,
      1,
      pageSize,
      normalizedSourceId,
      normalizedModelTagIds,
    ),
    initialPageParam: 0,
    queryFn: async ({
      pageParam,
    }): Promise<ConversationSessionListItem[]> => {
      const listSessions =
        recordKind === "web" ? listWebRecordSessions : listConversationSessions;
      return loadConversationSessionPage(
        listSessions,
        search.trim() || null,
        pageSize,
        pageParam,
        normalizedSourceId,
        normalizedModelTagIds,
      );
    },
    getNextPageParam: (lastPage, allPages) =>
      lastPage.length < pageSize ? undefined : allPages.length * pageSize,
    networkMode: "always",
    retry: false,
    // 搜索/筛选切换时保留上一批结果，避免整页骨架闪烁。
    placeholderData: keepPreviousData,
    gcTime: HEAVY_QUERY_GC_TIME_MS,
    staleTime: DEFAULT_CONVERSATION_STALE_TIME,
  });
}

export function conversationSessionDetailQueryOptions(
  recordKind: ConversationRecordKind,
  sessionId: string,
) {
  return queryOptions({
    queryKey: conversationKeys.detail(recordKind, sessionId),
    queryFn: async (): Promise<ConversationSessionDetail> => {
      const getSession =
        recordKind === "web" ? getWebRecordSession : getConversationSession;
      return getSession(sessionId);
    },
    networkMode: "always",
    retry: false,
    // 详情切换必须立刻清空上一会话内容，绝不能开 keepPreviousData。
    gcTime: HEAVY_QUERY_GC_TIME_MS,
    staleTime: CONVERSATION_DETAIL_STALE_TIME_MS,
  });
}
