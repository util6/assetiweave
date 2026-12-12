import { useCallback, useEffect, useState } from "react";
import { Download, RefreshCw } from "lucide-react";

import { DialogFrame } from "../foundation/DialogFrame";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";
import { Input } from "../ui/input";
import { notify } from "../../store/notifications/notificationStore";
import {
  applyAccountImport,
  previewAccountImport,
} from "../../services/agentProviders";
import type {
  AccountImportItemStatus,
  AccountImportItemView,
  AccountImportPreviewView,
} from "../../types/accountImport";

const STATUS_LABEL: Record<AccountImportItemStatus, string> = {
  new: "新增",
  refreshable: "可无损刷新",
  already_up_to_date: "已是最新",
  conflict: "冲突",
};

const STATUS_TONE: Record<AccountImportItemStatus, string> = {
  new: "border-primary/45 bg-primary/10 text-primary",
  refreshable: "border-theme-warning/45 bg-theme-warning/10 text-theme-warning",
  already_up_to_date: "border-theme-card-border bg-theme-control text-on-surface-variant",
  conflict: "border-theme-danger/45 bg-theme-danger/10 text-theme-danger",
};

const ORIGIN_LABEL: Record<string, string> = {
  explicit: "手动选择的目录",
  environment: "环境变量指定",
  pointer_file: "数据根指针文件",
  default_directory: "默认目录",
  legacy_directory: "历史兼容目录",
};

export interface ExternalImportDialogProps {
  onClose: () => void;
  onImported: () => void;
}

/**
 * 「外部导入」预览向导（工单 418）。
 *
 * 全程只读：预览与执行都不向外部源目录写一个字节。反馈一律走全局通知站，
 * 弹窗内不渲染错误横幅。
 */
export function ExternalImportDialog({
  onClose,
  onImported,
}: ExternalImportDialogProps) {
  const [path, setPath] = useState("");
  const [preview, setPreview] = useState<AccountImportPreviewView | null>(null);
  const [loading, setLoading] = useState(false);
  const [applying, setApplying] = useState(false);

  const load = useCallback(async (target: string) => {
    setLoading(true);
    try {
      setPreview(await previewAccountImport(target.trim() || null));
    } catch (error) {
      notify.error(
        error instanceof Error ? error.message : "读取外部账号库失败",
      );
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load("");
  }, [load]);

  const apply = useCallback(async () => {
    setApplying(true);
    try {
      const report = await applyAccountImport(path.trim() || null);
      notify.success(
        `导入完成：新增 ${report.imported.length}，刷新 ${report.refreshed.length}，跳过 ${report.skipped}`,
      );
      if (report.failed.length > 0) {
        notify.warning(
          `${report.failed.length} 个账号未能导入：${report.failed[0]?.[1] ?? ""}`,
        );
      }
      onImported();
      onClose();
    } catch (error) {
      notify.error(error instanceof Error ? error.message : "导入失败");
    } finally {
      setApplying(false);
    }
  }, [onClose, onImported, path]);

  const actionable = preview
    ? preview.newCount + preview.refreshableCount
    : 0;

  return (
    <DialogFrame
      busy={applying}
      closeLabel="关闭外部导入"
      description="全程 100% 只读：不写入外部源目录，不触碰系统钥匙串，不会出现任何授权弹窗。"
      footer={
        <>
          <Button
            disabled={applying}
            onClick={onClose}
            size="default"
            variant="outline"
          >
            取消
          </Button>
          <Button
            disabled={applying || loading || actionable === 0}
            onClick={() => void apply()}
            size="default"
            variant="default"
          >
            {applying ? "导入中…" : `导入 ${actionable} 个账号`}
          </Button>
        </>
      }
      icon={<Download size={18} />}
      onClose={onClose}
      size="xl"
      title="从外部账号库导入"
    >
      <div className="flex flex-col gap-4">
        <div className="flex items-end gap-2">
          <label className="flex min-w-0 flex-1 flex-col gap-1.5">
            <span className="text-body-sm text-on-surface-variant">
              外部数据目录（留空则按优先级自动探测）
            </span>
            <Input
              onChange={(event) => setPath(event.target.value)}
              placeholder="~/.cockpit_tools"
              value={path}
            />
          </label>
          <Button
            disabled={loading}
            onClick={() => void load(path)}
            size="default"
            variant="outline"
          >
            <RefreshCw aria-hidden className="mr-1.5 size-4" />
            重新探测
          </Button>
        </div>

        {preview?.root ? (
          <p className="text-body-sm text-on-surface-variant">
            已定位数据根：{preview.root}（{ORIGIN_LABEL[preview.rootOrigin ?? ""] ?? "自动探测"}）
          </p>
        ) : null}

        {preview && preview.items.length === 0 && preview.unreadable.length === 0 ? (
          <p className="text-body-sm text-on-surface-variant">
            未发现可导入的账号。
          </p>
        ) : null}

        <ul className="flex flex-col gap-2">
          {preview?.items.map((item) => (
            <ImportRow item={item} key={`${item.sourceKind}-${item.instanceId}`} />
          ))}
        </ul>

        {preview && preview.unreadable.length > 0 ? (
          <div className="flex flex-col gap-2">
            <h3 className="text-body-sm font-semibold text-on-surface">
              只读无法解码的账号（已跳过）
            </h3>
            <ul className="flex flex-col gap-1.5">
              {preview.unreadable.map((entry, index) => (
                <li
                  className="text-body-sm text-on-surface-variant"
                  key={`${entry.source}-${index}`}
                >
                  {entry.accountIdentifier ?? entry.source}：{entry.reason}
                </li>
              ))}
            </ul>
          </div>
        ) : null}
      </div>
    </DialogFrame>
  );
}

function ImportRow({ item }: { item: AccountImportItemView }) {
  return (
    <li className="flex items-center gap-3 rounded-xl border border-theme-card-border/55 bg-theme-control/55 px-3 py-2">
      <span
        className={`shrink-0 rounded-full border px-2.5 py-0.5 text-body-xs ${STATUS_TONE[item.status]}`}
      >
        {STATUS_LABEL[item.status]}
      </span>
      <TruncatedText className="min-w-0 flex-1 text-body-sm text-on-surface">
        {item.displayName ?? item.accountIdentifier ?? item.instanceId}
      </TruncatedText>
      {item.region ? (
        <span className="shrink-0 rounded-full border border-theme-card-border px-2.5 py-0.5 text-body-xs text-on-surface-variant">
          {item.region === "china" ? "国内" : "国际"}
        </span>
      ) : null}
      {item.planLabel ? (
        <span className="shrink-0 rounded-full border border-theme-card-border px-2.5 py-0.5 text-body-xs text-on-surface-variant">
          {item.planLabel}
        </span>
      ) : null}
      <span className="shrink-0 text-body-xs text-on-surface-variant">
        {item.driver}
      </span>
    </li>
  );
}
