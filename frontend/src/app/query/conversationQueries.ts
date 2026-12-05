import { keepPreviousData, queryOptions } from "@tanstack/react-query";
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
import type { QueryScope } from "./catalogQueries";
import {
  CONVERSATION_DETAIL_STALE_TIME_MS,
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
  root: (scope: QueryScope) =>
    ["tenant", scope.tenantId, scope.epoch, "conversations"] as const,
  adaptersPrefix: (scope: QueryScope) =>
    [...conversationKeys.root(scope), "adapters"] as const,
  adapters: (scope: QueryScope, recordKind: ConversationRecordKind) =>
    [...conversationKeys.adaptersPrefix(scope), recordKind] as const,
  adapterPackages: (scope: QueryScope) =>
    [...conversationKeys.adaptersPrefix(scope), "packages"] as const,
  modelTags: (scope: QueryScope) =>
    [...conversationKeys.root(scope), "model-tags"] as const,
  sessions: (
    scope: QueryScope,
    recordKind: ConversationRecordKind,
    search: string,
    page = 1,
    pageSize = 100,
    sourceId: string | null = null,
    modelTagIds: readonly string[] = [],
  ) =>
    [
      ...conversationKeys.root(scope),
      "sessions",
      recordKind,
      search,
      page,
      pageSize,
      sourceId ?? null,
      normalizeModelTagIds(modelTagIds),
    ] as const,
  detail: (
    scope: QueryScope,
    recordKind: ConversationRecordKind,
    sessionId: string,
  ) =>
    [...conversationKeys.root(scope), "detail", recordKind, sessionId] as const,
};

const DEFAULT_CONVERSATION_STALE_TIME = LOCAL_READ_STALE_TIME_MS;
export const SESSION_PAGE_SIZE = 100;

export type ListConversationSessionPage = (
  params: ConversationSessionListParams,
) => Promise<ConversationSessionListItem[]>;

export async function loadAllConversationSessionPages(
  listSessions: ListConversationSessionPage,
  query: string | null,
  pageSize = SESSION_PAGE_SIZE,
  sourceId: string | null = null,
  modelTagIds: readonly string[] = [],
): Promise<ConversationSessionListItem[]> {
  const normalizedModelTagIds = normalizeModelTagIds(modelTagIds);
  const sessions: ConversationSessionListItem[] = [];
  for (let offset = 0; ; offset += pageSize) {
    const page = await listSessions({
      query,
      ...(sourceId ? { source_id: sourceId } : {}),
      ...(normalizedModelTagIds.length > 0
        ? { model_tag_ids: normalizedModelTagIds }
        : {}),
      limit: pageSize,
      offset,
    });
    sessions.push(...page);
    if (page.length < pageSize) {
      return sessions;
    }
  }
}

const CONVERSATION_SESSION_SYNC_SUBKEYS: ReadonlySet<unknown> = new Set([
  "sessions",
  "detail",
]);

/** 结构化判定：该 QueryKey 是否属于 web recordKind 的会话或适配器视图。 */
export function isWebConversationQueryKey(key: readonly unknown[]): boolean {
  return key[3] === "conversations" && key[5] === "web";
}

/** 结构化判定：该 QueryKey 是否属于会话同步需刷新的目录/详情子资源（不含 model-tags）。 */
export function isConversationSessionSyncKey(
  key: readonly unknown[],
): boolean {
  return (
    key[3] === "conversations" && CONVERSATION_SESSION_SYNC_SUBKEYS.has(key[4])
  );
}

export function isWebRecordAdapter(
  adapter: Pick<ConversationAdapter, "id" | "capabilities">,
): boolean {
  return (
    adapter.capabilities.includes("web_records") || adapter.id.endsWith("-web")
  );
}

export function conversationAdapterPackagesQueryOptions(scope: QueryScope) {
  return queryOptions({
    queryKey: conversationKeys.adapterPackages(scope),
    queryFn: (): Promise<ConversationAdapterPackageCatalogEntry[]> =>
      listConversationAdapterPackages(),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: DEFAULT_CONVERSATION_STALE_TIME,
  });
}

export function conversationAdaptersQueryOptions(
  scope: QueryScope,
  recordKind: ConversationRecordKind,
) {
  return queryOptions({
    queryKey: conversationKeys.adapters(scope, recordKind),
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

export function modelTagsQueryOptions(scope: QueryScope) {
  return queryOptions({
    queryKey: conversationKeys.modelTags(scope),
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

export function conversationSessionsQueryOptions(
  scope: QueryScope,
  recordKind: ConversationRecordKind,
  search: string,
  sourceId: string | null = null,
  modelTagIds: readonly string[] = [],
) {
  const normalizedSourceId = sourceId?.trim() || null;
  const normalizedModelTagIds = normalizeModelTagIds(modelTagIds);
  return queryOptions({
    queryKey: conversationKeys.sessions(
      scope,
      recordKind,
      search,
      1,
      SESSION_PAGE_SIZE,
      normalizedSourceId,
      normalizedModelTagIds,
    ),
    queryFn: async (): Promise<ConversationSessionListItem[]> => {
      const listSessions =
        recordKind === "web" ? listWebRecordSessions : listConversationSessions;
      return loadAllConversationSessionPages(
        listSessions,
        search.trim() || null,
        SESSION_PAGE_SIZE,
        normalizedSourceId,
        normalizedModelTagIds,
      );
    },
    networkMode: "always",
    retry: false,
    // 搜索/筛选切换时保留上一批结果，避免整页骨架闪烁。
    placeholderData: keepPreviousData,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: DEFAULT_CONVERSATION_STALE_TIME,
  });
}

export function conversationSessionDetailQueryOptions(
  scope: QueryScope,
  recordKind: ConversationRecordKind,
  sessionId: string,
) {
  return queryOptions({
    queryKey: conversationKeys.detail(scope, recordKind, sessionId),
    queryFn: async (): Promise<ConversationSessionDetail> => {
      const getSession =
        recordKind === "web" ? getWebRecordSession : getConversationSession;
      return getSession(sessionId);
    },
    networkMode: "always",
    retry: false,
    // 详情切换必须立刻清空上一会话内容，绝不能开 keepPreviousData。
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: CONVERSATION_DETAIL_STALE_TIME_MS,
  });
}
