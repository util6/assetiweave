import { useEffect, useRef, type ReactNode } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { useQueryScope } from "../query/QueryScopeProvider";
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
 * - 严格租户校验：事件租户与当前活跃租户不一致时整条丢弃（含切租户竞态，
 *   因为每个事件到达时都会重新读取当前 scope）。
 * - 逐域一次前缀失效，绝不调用无参 `invalidateQueries()`。
 * - 不新建任何任务事件轨道（ADR-0017）。
 */
export function StateInvalidationBridge({
  subscribe = subscribeStateInvalidated,
}: StateInvalidationBridgeProps = {}): ReactNode {
  const queryClient = useQueryClient();
  const scope = useQueryScope();
  // 事件比渲染更晚到达：用 ref 持有最新 scope，让订阅只建立一次。
  const scopeRef = useRef(scope);

  useEffect(() => {
    scopeRef.current = scope;
  }, [scope]);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;

    const handleInvalidated = (event: StateInvalidatedEvent) => {
      const activeScope = scopeRef.current;
      if (!activeScope || !event || event.tenantId !== activeScope.tenantId) {
        return;
      }
      for (const domain of resolveStateDomains(event.domains)) {
        const target = stateDomainTarget(domain, activeScope);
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
