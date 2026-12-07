import { useCallback, useRef } from "react";

/**
 * 为草稿行发放稳定 key。
 *
 * 不能用模块级可变计数器：草稿构造函数既在 `useState` 惰性初始化里跑，也会在实例切换
 * 时于 render 期重算，StrictMode 双渲染会让计数器多走几步并产生重复 key。ref 只在
 * 本组件实例内递增，且只在真正新增一行时调用。
 */
export function useRowKeys(prefix: string): () => string {
  const sequence = useRef(0);
  return useCallback(() => {
    sequence.current += 1;
    return `${prefix}-${sequence.current}`;
  }, [prefix]);
}
