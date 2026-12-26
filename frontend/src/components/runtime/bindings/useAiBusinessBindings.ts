/**
 * 「AI 业务绑定」读模型的共享查询（Issue 407）。
 *
 * 绑定视图与全局设置里的只读摘要卡片读同一份数据，因此共用一个 query key，
 * 任何一处写绑定后 invalidate 即可让两处同时刷新。
 *
 * 摘要卡片会被嵌进一些没有 `QueryClientProvider` 的测试与宿主里渲染，所以这里像
 * `useAppSettings` 一样对缺失的 Provider 降级为「禁用查询」而不是抛错。
 */
import {
  QueryClient,
  QueryClientContext,
  queryOptions,
  useQuery,
  type UseQueryResult,
} from "@tanstack/react-query";
import { useContext } from "react";
import { listAiBusinessBindings } from "../../../services/aiBindings";
import {
  aiBusinessBindingsKey,
  type AiBusinessBindingsView,
} from "../../../store/settings/aiBindings";

export { aiBusinessBindingsKey };

export function aiBusinessBindingsQueryOptions() {
  return queryOptions<AiBusinessBindingsView>({
    queryKey: aiBusinessBindingsKey,
    networkMode: "always",
    queryFn: listAiBusinessBindings,
  });
}

const fallbackQueryClient = new QueryClient({
  defaultOptions: { queries: { enabled: false, retry: false } },
});

export function useAiBusinessBindings(): UseQueryResult<AiBusinessBindingsView> {
  const contextClient = useContext(QueryClientContext);
  const queryClient = contextClient ?? fallbackQueryClient;
  return useQuery(
    {
      ...aiBusinessBindingsQueryOptions(),
      enabled: Boolean(contextClient),
    },
    queryClient,
  );
}
