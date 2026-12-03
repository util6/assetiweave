import { useEffect, useState } from "react";
import {
  ClipboardPaste,
  Download,
  LogIn,
  type LucideIcon,
} from "lucide-react";
import type { Translator } from "../../../i18n/I18nProvider";
import { PillTabs } from "../../common/PillTabs";
import { DialogFrame } from "../../foundation/DialogFrame";
import { Button } from "../../ui/button";
import { WebAccountBrowserImportTab } from "./WebAccountBrowserImportTab";
import { WebAccountLoginTab } from "./WebAccountLoginTab";
import { WebAccountManualImportTab } from "./WebAccountManualImportTab";

export interface WebAccountAddWizardProps {
  open: boolean;
  onClose: () => void;
  onCompleted: () => void | Promise<void>;
  onNotify?: (message: string) => void;
  onNotifyError: (message: string) => void;
  t: Translator;
  initialSiteId?: string | null;
}

type WizardTabId = "login" | "import" | "manual";

interface WizardTabDefinition {
  id: WizardTabId;
  labelKey:
    | "conversation.webAccounts.wizard.tab.login"
    | "conversation.webAccounts.wizard.tab.import"
    | "conversation.webAccounts.wizard.tab.manual";
  icon: LucideIcon;
}

const WIZARD_TABS: WizardTabDefinition[] = [
  {
    id: "login",
    labelKey: "conversation.webAccounts.wizard.tab.login",
    icon: LogIn,
  },
  {
    id: "import",
    labelKey: "conversation.webAccounts.wizard.tab.import",
    icon: Download,
  },
  {
    id: "manual",
    labelKey: "conversation.webAccounts.wizard.tab.manual",
    icon: ClipboardPaste,
  },
];

export function WebAccountAddWizard({
  open,
  onClose,
  onCompleted,
  onNotify,
  onNotifyError,
  t,
  initialSiteId = null,
}: WebAccountAddWizardProps) {
  const [activeTab, setActiveTab] = useState<WizardTabId>("login");
  const [mountedTabs, setMountedTabs] = useState<WizardTabId[]>(["login"]);

  useEffect(() => {
    setMountedTabs((current) =>
      current.includes(activeTab) ? current : [...current, activeTab],
    );
  }, [activeTab]);

  if (!open) {
    return null;
  }

  return (
    <DialogFrame
      closeLabel={t("conversation.webAccounts.wizard.close")}
      footer={
        <Button
          className="h-10"
          onClick={onClose}
          type="button"
          variant="outline"
        >
          {t("conversation.webAccounts.wizard.cancel")}
        </Button>
      }
      layer="nested"
      onClose={onClose}
      size="lg"
      title={t("conversation.webAccounts.wizard.title")}
    >
      <div className="grid gap-4">
        <PillTabs
          activeId={activeTab}
          ariaLabel={t("conversation.webAccounts.wizard.title")}
          className="max-w-full"
          fullWidth
          items={WIZARD_TABS.map((tab) => {
            const Icon = tab.icon;
            return {
              id: tab.id,
              label: t(tab.labelKey),
              icon: <Icon aria-hidden="true" className="size-3.5" />,
            };
          })}
          onSelect={(id) => setActiveTab(id)}
          size="sm"
        />

        {mountedTabs.includes("login") ? (
          <div hidden={activeTab !== "login"}>
            <WebAccountLoginTab
              initialSiteId={initialSiteId}
              onCompleted={onCompleted}
              onNotifyError={onNotifyError}
              t={t}
            />
          </div>
        ) : null}

        {mountedTabs.includes("import") ? (
          <div hidden={activeTab !== "import"}>
            <WebAccountBrowserImportTab
              onCompleted={onCompleted}
              onNotifyError={onNotifyError}
              t={t}
            />
          </div>
        ) : null}

        {mountedTabs.includes("manual") ? (
          <div hidden={activeTab !== "manual"}>
            <WebAccountManualImportTab
              initialSiteId={initialSiteId}
              onCompleted={onCompleted}
              onNotify={onNotify}
              t={t}
            />
          </div>
        ) : null}
      </div>
    </DialogFrame>
  );
}
