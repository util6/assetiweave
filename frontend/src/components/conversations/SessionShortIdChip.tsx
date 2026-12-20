import type { Translator } from "../../i18n/I18nProvider";
import { ShortIdChip, type ShortIdKind } from "../common/ShortIdChip";

/**
 * 会话短 ID 胶囊：优先展示后端下发的变长短 ID（8/9/10/12 位），缺失时回退 conversationIdFragment。
 */
export function SessionShortIdChip({
  className = "",
  idKind = "session",
  sessionId,
  shortId,
  size = "default",
  stopPropagation = false,
  t,
}: {
  className?: string;
  idKind?: ShortIdKind;
  sessionId: string;
  shortId?: string | null;
  size?: "default" | "sm";
  stopPropagation?: boolean;
  t: Translator;
}) {
  return (
    <ShortIdChip
      className={className}
      id={sessionId}
      idKind={idKind}
      shortId={shortId}
      size={size}
      stopPropagation={stopPropagation}
      t={t}
    />
  );
}
