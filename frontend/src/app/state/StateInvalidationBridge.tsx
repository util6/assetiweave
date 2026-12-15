import { useEffect, type ReactNode } from "react";
import { useQueryClient } from "@tanstack/react-query";
import {
  queryKeyMatchesStateDomain,
  resolveStateDomains,
  stateDomainTarget,
} from "../query/stateDomains";
import { subscribeStateInvalidated } from "../../services/stateInvalidation";
import type { StateInvalidatedEvent } from "../../types/stateInvalidation";

/** 订阅函数形状：返回卸载函数，与 `services/stateInvalidation` 一致。 */
export type StateInvalidatedSubscribe = (
  listener: (event: StateInvalidatedEvent) => void,
) => Promise<() => void>;

export interface StateInvalidationBridgeProps {
  /** 仅供测试注入；生产环境固定走 Tauri `listen`。 */
  subscribe?: StateInvalidatedSubscribe;
}

/**
 * 全局状态失效桥（#353）：把宿主聚合的 `state-invalidated` 事件翻译成精准的
 * TanStack Query 失效，只挂一次，不整页刷新、不请求风暴。
 *
 * - 逐域一次前缀失效，绝不调用无参 `invalidateQueries()`。
 * - 忽略过渡期事件载荷中的 `tenantId`，仅消费 `domains`。
 * - 不新建任何任务事件轨道（ADR-0017）。
 */
export function StateInvalidationBridge({
  subscribe = subscribeStateInvalidated,
}: StateInvalidationBridgeProps = {}): ReactNode {
  const queryClient = useQueryClient();

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;

    const handleInvalidated = (event: StateInvalidatedEvent) => {
      if (!event || !Array.isArray(event.domains)) {
        return;
      }
      for (const domain of resolveStateDomains(event.domains)) {
        const target = stateDomainTarget(domain);
        void queryClient
          .invalidateQueries({
            predicate: (query) =>
              queryKeyMatchesStateDomain(query.queryKey, target),
          })
          .catch((error: unknown) => {
            console.error(
              `[StateInvalidationBridge] failed to invalidate "${domain}":`,
              error,
            );
          });
      }
    };

    void subscribe(handleInvalidated)
      .then((release) => {
        if (disposed) {
          release();
          return;
        }
        unlisten = release;
      })
      .catch((error: unknown) => {
        console.error("[StateInvalidationBridge] failed to subscribe:", error);
      });

    return () => {
      disposed = true;
      unlisten?.();
      unlisten = undefined;
    };
  }, [queryClient, subscribe]);

  return null;
}
