import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type MouseEvent,
} from "react";
import { Check, Copy } from "lucide-react";
import type { Translator } from "../../i18n/I18nProvider";
import { conversationIdFragment } from "../../utils/conversationIds";
import { Tooltip, TooltipContent, TooltipTrigger } from "../ui/tooltip";

const COPY_FEEDBACK_MS = 1600;

export type ShortIdKind = "session" | "block";

export interface ShortIdChipProps {
  className?: string;
  id?: string;
  idKind?: ShortIdKind;
  shortId?: string | null;
  size?: "default" | "sm";
  stopPropagation?: boolean;
  t: Translator;
}

/**
 * 统一短 ID 胶囊：优先直接展示并复制后端下发的变长 short_id（8/9/10/12 位），
 * 缺失时回退到本地 conversationIdFragment(id)。
 */
export function ShortIdChip({
  className = "",
  id = "",
  idKind = "session",
  shortId: providedShortId,
  size = "default",
  stopPropagation = false,
  t,
}: ShortIdChipProps) {
  const shortId =
    providedShortId?.trim() || (id ? conversationIdFragment(id) : "");
  const [copied, setCopied] = useState(false);
  const resetTimerRef = useRef<number | null>(null);

  useEffect(
    () => () => {
      if (resetTimerRef.current !== null) {
        window.clearTimeout(resetTimerRef.current);
      }
    },
    [],
  );

  const handleCopy = useCallback(
    (event: MouseEvent<HTMLButtonElement>) => {
      if (stopPropagation) {
        event.stopPropagation();
      }
      if (
        !shortId ||
        typeof navigator === "undefined" ||
        typeof navigator.clipboard?.writeText !== "function"
      ) {
        return;
      }
      void navigator.clipboard
        .writeText(shortId)
        .then(() => {
          setCopied(true);
          if (resetTimerRef.current !== null) {
            window.clearTimeout(resetTimerRef.current);
          }
          resetTimerRef.current = window.setTimeout(() => {
            setCopied(false);
            resetTimerRef.current = null;
          }, COPY_FEEDBACK_MS);
        })
        .catch(() => undefined);
    },
    [shortId, stopPropagation],
  );

  if (!shortId) return null;

  const copyPromptKey =
    idKind === "block"
      ? "conversation.content.copyShortId"
      : "conversation.session.copyShortId";
  const label = copied
    ? t("conversation.content.copied")
    : t(copyPromptKey, { id: shortId });

  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <button
          aria-label={label}
          className={`inline-flex shrink-0 items-center rounded-full border border-theme-control-border bg-theme-control/80 text-on-surface-variant shadow-[var(--theme-shadow-control-inset)] transition-colors hover:bg-theme-control hover:text-on-surface ${
            size === "sm" ? "h-6 gap-1 px-2" : "h-7 gap-1.5 px-2.5"
          } ${copied ? "text-on-surface" : ""} ${className}`}
          onClick={handleCopy}
          type="button"
        >
          <span
            className={
              size === "sm"
                ? "font-mono text-caption leading-none"
                : "font-mono text-body-sm leading-none"
            }
          >
            {shortId}
          </span>
          {copied ? (
            <Check className="size-3 text-status-create" />
          ) : (
            <Copy className="size-3 opacity-60" />
          )}
        </button>
      </TooltipTrigger>
      <TooltipContent>{label}</TooltipContent>
    </Tooltip>
  );
}
