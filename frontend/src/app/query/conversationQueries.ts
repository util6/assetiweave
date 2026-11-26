import { queryOptions } from "@tanstack/react-query";
import {
  getConversationSession,
  getWebRecordSession,
  listConversationAdapters,
  listConversationSessions,
  listWebRecordSessions,
  type ConversationSessionListParams,
} from "../../services/conversations";
import type {
  ConversationAdapter,
  ConversationRecordKind,
  ConversationSessionDetail,
  ConversationSessionListItem,
} from "../../types";
import type { QueryScope } from "./catalogQueries";

export const conversationKeys = {
  root: (scope: QueryScope) =>
    ["tenant", scope.tenantId, scope.epoch, "conversations"] as const,
  adapters: (scope: QueryScope, recordKind: ConversationRecordKind) =>
    [...conversationKeys.root(scope), "adapters", recordKind] as const,
  sessions: (
    scope: QueryScope,
    recordKind: ConversationRecordKind,
    search: string,
    page = 1,
    pageSize = 100,
    sourceId: string | null = null,
  ) =>
    [
      ...conversationKeys.root(scope),
      "sessions",
      recordKind,
      search,
      page,
      pageSize,
      sourceId ?? null,
    ] as const,
  detail: (
    scope: QueryScope,
    recordKind: ConversationRecordKind,
    sessionId: string,
  ) =>
    [...conversationKeys.root(scope), "detail", recordKind, sessionId] as const,
};

const DEFAULT_CONVERSATION_STALE_TIME = 1000 * 60;
export const SESSION_PAGE_SIZE = 100;

export type ListConversationSessionPage = (
  params: ConversationSessionListParams,
) => Promise<ConversationSessionListItem[]>;

export async function loadAllConversationSessionPages(
  listSessions: ListConversationSessionPage,
  query: string | null,
  pageSize = SESSION_PAGE_SIZE,
  sourceId: string | null = null,
): Promise<ConversationSessionListItem[]> {
  const sessions: ConversationSessionListItem[] = [];
  for (let offset = 0; ; offset += pageSize) {
    const page = await listSessions({
      query,
      ...(sourceId ? { source_id: sourceId } : {}),
      limit: pageSize,
      offset,
    });
    sessions.push(...page);
    if (page.length < pageSize) {
      return sessions;
    }
  }
}

export function isWebRecordAdapter(
  adapter: Pick<ConversationAdapter, "id" | "capabilities">,
): boolean {
  return (
    adapter.capabilities.includes("web_records") || adapter.id.endsWith("-web")
  );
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
    staleTime: DEFAULT_CONVERSATION_STALE_TIME,
  });
}

export function conversationSessionsQueryOptions(
  scope: QueryScope,
  recordKind: ConversationRecordKind,
  search: string,
  sourceId: string | null = null,
) {
  const normalizedSourceId = sourceId?.trim() || null;
  return queryOptions({
    queryKey: conversationKeys.sessions(
      scope,
      recordKind,
      search,
      1,
      SESSION_PAGE_SIZE,
      normalizedSourceId,
    ),
    queryFn: async (): Promise<ConversationSessionListItem[]> => {
      const listSessions =
        recordKind === "web" ? listWebRecordSessions : listConversationSessions;
      return loadAllConversationSessionPages(
        listSessions,
        search.trim() || null,
        SESSION_PAGE_SIZE,
        normalizedSourceId,
      );
    },
    networkMode: "always",
    retry: false,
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
    staleTime: DEFAULT_CONVERSATION_STALE_TIME,
  });
}
