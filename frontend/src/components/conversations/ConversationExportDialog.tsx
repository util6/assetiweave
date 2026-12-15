import { useState } from "react";
import { Download, X } from "lucide-react";
import type { ConversationExportMode } from "../../hooks/conversations/useConversationsController";
import type { Translator } from "../../i18n/I18nProvider";
import type { ConversationCardDefaultVisibility } from "../../store/settings/contentCardPreferences";
import type { ConversationContentCardColorSettings } from "../../store/settings/settingsSchema";
import type { ConversationContentVisibility } from "../../types";
import { abbreviateHomePath } from "../../utils/path";
import { ToolbarActionButton, ToolbarTextButton } from "../common/DataToolbar";
import { PathPickerInput } from "../common/PathPickerInput";
import { DialogFrame } from "../foundation/DialogFrame";
import type { ConversationContentType } from "./ConversationContentCards";
import { ConversationContentFilterPanelForm } from "./ConversationContentFilterPanelForm";

export function ConversationExportDialog({
  availableTypes = [],
  contentCardColors,
  contentCardDefaultVisibility,
  contentCardOrder,
  contentTypeCounts,
  defaultVisibility,
  exporting,
  mode,
  onClose,
  onConfirm,
  onOutputRootChange,
  onPickOutputRoot,
  onVisibilityChange,
  outputRoot,
  turnCount,
  t,
  visibility,
}: {
  availableTypes?: readonly ConversationContentType[];
  contentCardColors: ConversationContentCardColorSettings;
  contentCardDefaultVisibility?: Readonly<ConversationCardDefaultVisibility> | null;
  contentCardOrder?: readonly string[] | null;
  contentTypeCounts?: Readonly<Record<string, number>>;
  defaultVisibility?: Readonly<ConversationCardDefaultVisibility> | null;
  exporting: boolean;
  mode: ConversationExportMode;
  onClose: () => void;
  onConfirm: () => Promise<void>;
  onOutputRootChange: (value: string) => void;
  onPickOutputRoot: () => Promise<string | null>;
  onVisibilityChange: (
    type: keyof ConversationContentVisibility,
    checked: boolean,
  ) => void;
  outputRoot: string;
  turnCount: number;
  t: Translator;
  visibility: ConversationContentVisibility;
}) {
  const [pickingOutputRoot, setPickingOutputRoot] = useState(false);
  const resolvedDefaultVisibility =
    defaultVisibility ?? contentCardDefaultVisibility;
  const hasContentTypes =
    availableTypes.length > 0 ||
    Object.values(contentTypeCounts ?? {}).some((count) => count > 0);
  const scopeLabel =
    mode === "turns"
      ? t("conversation.export.scopeTurns", { count: turnCount })
      : t("conversation.export.scopeSession", { count: turnCount });

  async function handlePickOutputRoot() {
    setPickingOutputRoot(true);
    try {
      const selected = await onPickOutputRoot();
      if (selected) {
        onOutputRootChange(abbreviateHomePath(selected));
      }
    } finally {
      setPickingOutputRoot(false);
    }
  }

  return (
    <DialogFrame
      busy={exporting}
      closeLabel={t("conversation.export.close")}
      description={t("conversation.export.description")}
      footer={
        <>
          <ToolbarTextButton
            disabled={exporting}
            icon={<X size={16} />}
            label={t("toolbar.cancel")}
            onClick={onClose}
          />
          <ToolbarActionButton
            disabled={exporting}
            icon={<Download size={17} />}
            label={
              exporting
                ? t("conversation.export.exporting")
                : t("conversation.export.confirm")
            }
            onClick={() => void onConfirm()}
            primary
            text={
              exporting
                ? t("conversation.export.exporting")
                : t("conversation.export.confirm")
            }
          />
        </>
      }
      icon={<Download size={18} />}
      onClose={onClose}
      size="lg"
      title={t("conversation.export.title")}
    >
      <div className="grid gap-4">
        <div className="grid gap-2 rounded-xl border border-theme-card-border bg-theme-control/55 px-3 py-3">
          <span className="text-label-caps text-on-surface-muted">
            {t("conversation.export.scope")}
          </span>
          <strong className="text-body-sm text-on-surface">{scopeLabel}</strong>
        </div>
        <div className="grid gap-2">
          <span className="text-label-caps text-on-surface-muted">
            {t("conversation.session.outputRoot")}
          </span>
          <PathPickerInput
            aria-label={t("conversation.session.outputRoot")}
            disabled={exporting}
            onChange={(event) => onOutputRootChange(event.target.value)}
            onPick={() => void handlePickOutputRoot()}
            pickLabel={t("conversation.export.pickOutputRoot")}
            picking={pickingOutputRoot}
            value={outputRoot}
          />
        </div>
        {hasContentTypes ? (
          <section
            aria-label={t("conversation.content.filterAria")}
            className="grid gap-2 rounded-xl border border-theme-card-border/70 bg-theme-control/35 px-3 py-3"
          >
            <ConversationContentFilterPanelForm
              availableTypes={availableTypes}
              colors={contentCardColors}
              contentCardOrder={contentCardOrder}
              contentTypeCounts={contentTypeCounts}
              defaultVisibility={resolvedDefaultVisibility}
              onVisibilityChange={onVisibilityChange}
              t={t}
              visibility={visibility}
            />
            <p className="text-caption text-on-surface-variant">
              {t("conversation.export.contentFilterHint")}
            </p>
          </section>
        ) : null}
      </div>
    </DialogFrame>
  );
}
