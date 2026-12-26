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
  listConversationSkillInvocationOverview,
  listConversationSkillInvocationSessions,
  listWebRecordSessions,
  type ConversationAdapterPackageCatalogEntry,
  type ConversationSessionListParams,
} from "../../services/conversations";
import type {
  ConversationSkillInvocationSessionHit,
  ConversationSkillInvocationSessionsPage,
  SkillInvocationOverviewFilter,
} from "../../types/skillInvocations";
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
function normalizeStringFilterIds(ids: readonly string[] = []): string[] {
  const uniqueIds = new Set<string>();
  for (const id of ids) {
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
  skillInvocationsPrefix: () =>
    [...conversationKeys.root(), "skill-invocations"] as const,
  skillInvocationStats: () =>
    [...conversationKeys.skillInvocationsPrefix(), "stats"] as const,
  skillInvocationOverview: (
    query = "",
    filter: SkillInvocationOverviewFilter = "all",
  ) =>
    [
      ...conversationKeys.skillInvocationsPrefix(),
      "overview",
      query.trim(),
      filter,
    ] as const,
  skillInvocationSessions: (
    skillId: string | null,
    rawPathKey: string | null,
    query = "",
    includeAmbiguous = true,
  ) =>
    [
      ...conversationKeys.skillInvocationsPrefix(),
      "sessions",
      skillId ?? null,
      rawPathKey ?? null,
      query.trim(),
      includeAmbiguous,
    ] as const,
  sessions: (
    recordKind: ConversationRecordKind,
    search: string,
    page = 1,
    pageSize = 100,
    sourceId: string | null = null,
    modelTagIds: readonly string[] = [],
    skillIds: readonly string[] = [],
  ) =>
    [
      ...conversationKeys.root(),
      "sessions",
      recordKind,
      search,
      page,
      pageSize,
      sourceId ?? null,
      normalizeStringFilterIds(modelTagIds),
      normalizeStringFilterIds(skillIds),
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
  skillIds: readonly string[] = [],
): Promise<ConversationSessionListItem[]> {
  const normalizedModelTagIds = normalizeStringFilterIds(modelTagIds);
  const normalizedSkillIds = normalizeStringFilterIds(skillIds);
  return listSessions({
    query,
    ...(sourceId ? { source_id: sourceId } : {}),
    ...(normalizedModelTagIds.length > 0
      ? { model_tag_ids: normalizedModelTagIds }
      : {}),
    ...(normalizedSkillIds.length > 0 ? { skill_ids: normalizedSkillIds } : {}),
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
  "skill-invocations",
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
  skillIds: readonly string[] = [],
) {
  const normalizedSourceId = sourceId?.trim() || null;
  const normalizedModelTagIds = normalizeStringFilterIds(modelTagIds);
  const normalizedSkillIds = normalizeStringFilterIds(skillIds);
  return infiniteQueryOptions({
    queryKey: conversationKeys.sessions(
      recordKind,
      search,
      1,
      pageSize,
      normalizedSourceId,
      normalizedModelTagIds,
      normalizedSkillIds,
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
        normalizedSkillIds,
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

export function conversationSkillInvocationOverviewQueryOptions(
  query = "",
  filter: SkillInvocationOverviewFilter = "all",
) {
  return queryOptions({
    queryKey: conversationKeys.skillInvocationOverview(query, filter),
    queryFn: () =>
      listConversationSkillInvocationOverview({
        query: query.trim() || null,
        filter,
      }),
    networkMode: "always",
    retry: false,
    placeholderData: keepPreviousData,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: DEFAULT_CONVERSATION_STALE_TIME,
  });
}

export const SKILL_INVOCATION_SESSIONS_PAGE_SIZE = 50;

export function flattenSkillInvocationSessionPages(
  pages?: readonly ConversationSkillInvocationSessionsPage[],
): ConversationSkillInvocationSessionHit[] {
  if (!pages || pages.length === 0) return [];
  const seen = new Set<string>();
  const items: ConversationSkillInvocationSessionHit[] = [];
  for (const page of pages) {
    for (const session of page.items) {
      if (seen.has(session.session_id)) continue;
      seen.add(session.session_id);
      items.push(session);
    }
  }
  return items;
}

export function conversationSkillInvocationSessionsInfiniteQueryOptions(
  skillId: string | null,
  rawPathKey: string | null,
  query = "",
  includeAmbiguous = true,
  pageSize = SKILL_INVOCATION_SESSIONS_PAGE_SIZE,
) {
  return infiniteQueryOptions({
    queryKey: conversationKeys.skillInvocationSessions(
      skillId,
      rawPathKey,
      query,
      includeAmbiguous,
    ),
    initialPageParam: 0,
    queryFn: ({
      pageParam,
    }): Promise<ConversationSkillInvocationSessionsPage> =>
      listConversationSkillInvocationSessions({
        skill_id: skillId,
        raw_path_key: rawPathKey,
        query: query.trim() || null,
        include_ambiguous: includeAmbiguous,
        limit: pageSize,
        offset: pageParam,
      }),
    getNextPageParam: (lastPage) =>
      lastPage.has_more ? (lastPage.next_offset ?? undefined) : undefined,
    enabled: Boolean(skillId || rawPathKey),
    networkMode: "always",
    retry: false,
    placeholderData: keepPreviousData,
    gcTime: LOCAL_GC_TIME_MS,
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
