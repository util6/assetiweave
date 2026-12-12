import { useMemo } from "react";
import { Globe, Settings2 } from "lucide-react";

import { useQueryScope } from "../../app/query/QueryScopeProvider";
import { useWebAccountWorkspace } from "../../hooks/conversations/useWebAccountWorkspace";
import { useI18n } from "../../i18n/I18nProvider";
import { WebAccountToolbarControl } from "../conversations/webAccounts/WebAccountToolbarControl";
import { WebAccountWorkspace } from "../conversations/webAccounts/WebAccountWorkspace";
import { RenderSafeScrollSurface } from "../common/rendering/RenderSafeScrollSurface";
import { Panel } from "../foundation/Panel";

/**
 * 一级「账号 → 网页同步账号」次视图（工单 417）。
 *
 * **同源嵌入**：状态层只有 `useWebAccountWorkspace` 一份，面板层只有
 * `WebAccountWorkspace` / `WebAccountToolbarControl` 一份。这里不复制第二套账号状态、
 * 不自建同步任务，也不触碰控制面专库 —— 网页账号域始终留在主库。
 */
export function WebAccountsPanel() {
  const { t } = useI18n();
  const queryScope = useQueryScope();
  const activeScope = useMemo(
    () => queryScope ?? { tenantId: "default", epoch: 1 },
    [queryScope],
  );
  const workspace = useWebAccountWorkspace({
    activeScope,
    conversationSyncRunning: false,
    enabled: true,
  });

  return (
    <>
      <RenderSafeScrollSurface
        aria-label="网页同步账号"
        className="min-h-0 flex-1 overflow-y-auto pr-1"
        scrollRole="primary"
        tabIndex={0}
      >
        <div className="flex flex-col gap-3 pb-6">
          <Panel padding="md" variant="muted">
            <div className="flex flex-wrap items-start gap-2">
              <Globe
                aria-hidden
                className="mt-0.5 size-4 shrink-0 text-primary"
              />
              <p className="text-body-sm text-on-surface-variant">
                网页同步账号属于主库账号域：浏览器伴侣配对与站点账号管理都在这里完成，
                与控制面专库的 Agent 账号零跨库耦合。
              </p>
            </div>
          </Panel>

          <div className="flex flex-wrap items-center gap-3">
            <WebAccountToolbarControl
              accounts={workspace.accounts}
              className="h-10"
              loading={workspace.accountsLoading}
              onManageAccounts={workspace.openManage}
              onSelectAccount={workspace.selectAccount}
              onSyncAccount={(account) => void workspace.syncAccount(account)}
              onSyncAll={() => void workspace.syncAll()}
              onVerifyAccount={workspace.verifyAccount}
              selectedSourceId={workspace.selectedSourceId}
              syncRunning={workspace.syncRunning}
              t={t}
            />
            <span className="flex items-center gap-1 text-label-caps text-on-surface-variant">
              <Settings2 aria-hidden className="size-3.5" />
              共 {workspace.accounts.length} 个站点账号
            </span>
          </div>
        </div>
      </RenderSafeScrollSurface>

      <WebAccountWorkspace t={t} workspace={workspace} />
    </>
  );
}
