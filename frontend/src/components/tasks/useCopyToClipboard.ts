import { useCallback, useEffect, useRef, useState } from "react";

const COPY_FEEDBACK_MS = 1500;

export interface UseCopyToClipboardResult {
  /** 最近一次成功复制的文本；未复制或反馈结束后为 null。 */
  copied: string | null;
  /** 复制文本并触发 1.5s 反馈；剪贴板不可用时静默忽略。 */
  copy: (value: string) => void;
}

/**
 * 统一复制 hook：任务中心三处复制（任务短 ID、失败 path/identity、worker path）共用。
 *
 * - 反馈 1.5s 后自动复位；
 * - 定时器在卸载时清理，避免卸载后 setState（修复旧 StageCard 无清理的债务）；
 * - 剪贴板 API 不可用时静默忽略，不抛错。
 */
export function useCopyToClipboard(): UseCopyToClipboardResult {
  const [copied, setCopied] = useState<string | null>(null);
  const timerRef = useRef<number | null>(null);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
        timerRef.current = null;
      }
    };
  }, []);

  const markCopied = useCallback((value: string) => {
    if (!mountedRef.current) return;
    setCopied(value);
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
    }
    timerRef.current = window.setTimeout(() => {
      if (!mountedRef.current) return;
      setCopied(null);
      timerRef.current = null;
    }, COPY_FEEDBACK_MS);
  }, []);

  const copy = useCallback(
    (value: string) => {
      if (!value) return;
      if (
        typeof navigator === "undefined" ||
        typeof navigator.clipboard?.writeText !== "function"
      ) {
        return;
      }
      const writeResult = navigator.clipboard.writeText(value);
      if (writeResult && typeof writeResult.then === "function") {
        void writeResult.then(
          () => markCopied(value),
          () => undefined,
        );
        return;
      }
      markCopied(value);
    },
    [markCopied],
  );

  return { copied, copy };
}
