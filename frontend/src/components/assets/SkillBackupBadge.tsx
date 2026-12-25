import { useI18n } from "../../i18n/I18nProvider";
import type { TranslationKey } from "../../i18n/messages";
import type { Asset } from "../../types";
import { Badge } from "../foundation/Badge";

export function SkillBackupBadge({ asset }: { asset: Asset }) {
  const { t } = useI18n();
  const state = asset.backup_status?.state;
  if (!state) {
    return null;
  }

  const labelKey = (
    state === "downloaded" ? "backup.badge.downloaded" : "backup.badge.backedUp"
  ) as TranslationKey;
  return <Badge tone="update">{t(labelKey)}</Badge>;
}
