import clsx from "clsx";
import { Terminal } from "lucide-react";
import type { Translator } from "../../i18n/I18nProvider";
import type { CliToolsStatus } from "../../services/cliTools";
import { abbreviateHomePath } from "../../utils/path";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";
import { SettingRow } from "./GlobalSettingsDialog";

export interface CliToolsInstallRowProps {
  installing: boolean;
  onInstall: () => void;
  status: CliToolsStatus | null;
  t: Translator;
}

export function CliToolsInstallRow({
  installing,
  onInstall,
  status,
  t,
}: CliToolsInstallRowProps) {
  const shadowed = Boolean(
    status?.bundled && status.installed && status.shadowed_by,
  );
  const needsUpdate = Boolean(
    status?.bundled && status.installed && status.update_available && !shadowed,
  );
  const needsPath = Boolean(
    status?.bundled &&
    status.installed &&
    !status.path_configured &&
    !shadowed &&
    !needsUpdate,
  );
  const ready = Boolean(
    status?.bundled &&
    status.installed &&
    status.path_configured &&
    !status.update_available &&
    !status.shadowed_by,
  );

  const versionSuffix = status?.installed_version
    ? ` · v${status.installed_version}`
    : "";
  const statusText = !status
    ? t("settings.cli.loading")
    : shadowed
      ? t("settings.cli.shadowedTitle")
      : needsUpdate
        ? t("settings.cli.updateAvailable")
        : ready
          ? `${t("settings.cli.ready")}${versionSuffix}`
          : status.installed
            ? t("settings.cli.needsTerminalRestart")
            : status.bundled
              ? t("settings.cli.notInstalled")
              : t("settings.cli.notBundled");

  const installLabel = !status?.installed
    ? t("settings.cli.install")
    : shadowed
      ? t("settings.cli.repair")
      : needsUpdate
        ? t("settings.cli.syncUpdate")
        : needsPath
          ? t("settings.cli.repairPath")
          : t("settings.cli.repair");

  const versionDiff =
    needsUpdate && status?.installed_version && status?.bundled_version
      ? `v${status.installed_version} → v${status.bundled_version}`
      : null;
  const detail = versionDiff || status?.message || t("settings.cli.loading");

  return (
    <SettingRow icon={<Terminal size={18} />} label={t("settings.cli.title")}>
      <div className="flex w-[min(38rem,52vw)] min-w-0 items-center gap-2">
        <div className="min-w-0 flex-1 rounded-xl border border-theme-control-border bg-theme-control px-3 py-2">
          <div className="flex min-w-0 items-center gap-2">
            <span
              className={clsx(
                "size-2 shrink-0 rounded-full",
                ready ? "bg-status-create" : "bg-status-update",
              )}
              aria-hidden="true"
            />
            <TruncatedText className="text-body-sm font-semibold text-on-surface">
              {statusText}
            </TruncatedText>
          </div>
          <TruncatedText
            as="p"
            className="mt-1 text-body-sm text-on-surface-variant"
          >
            {detail}
          </TruncatedText>
          {shadowed && status?.shadowed_by && (
            <TruncatedText
              as="p"
              className="mt-1 text-body-sm text-status-update"
            >
              {t("settings.cli.shadowedHint", {
                path: abbreviateHomePath(status.shadowed_by),
              })}
            </TruncatedText>
          )}
          {status?.install_dir && (
            <TruncatedText
              as="code"
              className="mt-1 text-code-md text-on-surface-variant"
            >
              {abbreviateHomePath(status.install_dir)}
            </TruncatedText>
          )}
        </div>
        <Button
          disabled={installing || status?.bundled === false}
          onClick={onInstall}
          type="button"
          variant="outline"
        >
          <Terminal size={15} />
          <span>
            {installing ? t("settings.cli.installing") : installLabel}
          </span>
        </Button>
      </div>
    </SettingRow>
  );
}
