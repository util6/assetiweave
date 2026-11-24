import type { Translator } from "../../i18n/I18nProvider";
import { ShortIdChip, type ShortIdKind } from "../common/ShortIdChip";

/**
 * 会话短 ID 胶囊：展示可直接在 Agent 侧使用的 8 位短 ID，点击即复制。
 * 短 ID 与 CLI / Outline 使用的片段保持一致（conversationIdFragment）。
 */
export function SessionShortIdChip({
  className = "",
  idKind = "session",
  sessionId,
  size = "default",
  stopPropagation = false,
  t,
}: {
  className?: string;
  idKind?: ShortIdKind;
  sessionId: string;
  size?: "default" | "sm";
  stopPropagation?: boolean;
  t: Translator;
}) {
  return (
    <ShortIdChip
      className={className}
      id={sessionId}
      idKind={idKind}
      size={size}
      stopPropagation={stopPropagation}
      t={t}
    />
  );
}
