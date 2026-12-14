import { useCallback, useEffect, useMemo, useState } from "react";
import { ArrowLeft, Download, RefreshCw } from "lucide-react";

import { Badge, type BadgeProps } from "../foundation/Badge";
import { DialogFrame } from "../foundation/DialogFrame";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";
import { Input } from "../ui/input";
import { Switch } from "../ui/switch";
import { abbreviateHomePath } from "../../utils/path";
import { notify } from "../../store/notifications/notificationStore";
import {
  applyAccountImport,
  listAccountImportAdapters,
  previewAccountImport,
} from "../../services/agentProviders";
import type {
  AccountImportAdapterView,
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

const STATUS_BADGE_TONE: Record<
  AccountImportItemStatus,
  NonNullable<BadgeProps["tone"]>
> = {
  new: "primary",
  refreshable: "update",
  already_up_to_date: "neutral",
  conflict: "conflict",
};

const ORIGIN_LABEL: Record<string, string> = {
  explicit: "手动选择的目录",
  environment: "环境变量指定",
  pointer_file: "数据根指针文件",
  default_directory: "默认目录",
  legacy_directory: "历史兼容目录",
};

/** Statuses an apply can actually act on, and therefore the ones ticked by default. */
const ACTIONABLE_STATUSES: AccountImportItemStatus[] = ["new", "refreshable"];

type WizardStep = "adapter" | "candidates";

export interface ExternalImportDialogProps {
  onClose: () => void;
  onImported: () => void;
}

function defaultSelection(items: AccountImportItemView[]): Set<string> {
  return new Set(
    items
      .filter((item) => ACTIONABLE_STATUSES.includes(item.status))
      .map((item) => item.instanceId),
  );
}

/** Groups candidates by target engine, keeping engines in first-seen order. */
function groupByDriver(
  items: AccountImportItemView[],
): [string, AccountImportItemView[]][] {
  const groups = new Map<string, AccountImportItemView[]>();
  for (const item of items) {
    const existing = groups.get(item.driver);
    if (existing) {
      existing.push(item);
    } else {
      groups.set(item.driver, [item]);
    }
  }
  return [...groups.entries()];
}

/**
 * 「外部导入」两步向导（工单 429）。
 *
 * Step 1 始终先停在「选择导入来源」列表页，**即便当前只注册了一个适配器也不自动跳过**：
 * 「只有一个来源」是当前构建的事实而不是用户的选择，把这一步吞掉等于让用户在不知道
 * 自己正在读哪个外部账号库的情况下点下导入。
 *
 * Step 2 展示所选适配器专属的目录输入框与按引擎分组的可勾选候选清单，默认只勾选
 * `new` 与 `refreshable`。「导入后自动探活」默认关闭——批量拉起厂商子进程既卡顿又容易
 * 触发上游风控。
 *
 * 全程只读：预览与执行都不向外部源目录写一个字节。反馈一律走全局通知站，
 * 弹窗内不渲染错误横幅。
 */
export function ExternalImportDialog({
  onClose,
  onImported,
}: ExternalImportDialogProps) {
  const [step, setStep] = useState<WizardStep>("adapter");
  const [adapters, setAdapters] = useState<AccountImportAdapterView[]>([]);
  const [adapterId, setAdapterId] = useState<string | null>(null);
  const [path, setPath] = useState("");
  const [preview, setPreview] = useState<AccountImportPreviewView | null>(
    null,
  );
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [autoProbe, setAutoProbe] = useState(false);
  const [loading, setLoading] = useState(false);
  const [applying, setApplying] = useState(false);

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const found = await listAccountImportAdapters();
        if (!cancelled) setAdapters(found);
      } catch (error) {
        notify.error(
          error instanceof Error ? error.message : "读取导入来源失败",
        );
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  const load = useCallback(async (target: string, id: string) => {
    setLoading(true);
    try {
      const result = await previewAccountImport(id, target.trim() || null);
      setPreview(result);
      setSelected(defaultSelection(result.items));
    } catch (error) {
      notify.error(
        error instanceof Error ? error.message : "读取外部账号库失败",
      );
    } finally {
      setLoading(false);
    }
  }, []);

  const chooseAdapter = useCallback(
    async (id: string) => {
      setAdapterId(id);
      setPath("");
      setStep("candidates");
      await load("", id);
    },
    [load],
  );

  const backToAdapters = useCallback(() => {
    setStep("adapter");
    setAdapterId(null);
    setPreview(null);
    setSelected(new Set());
    setPath("");
  }, []);

  const apply = useCallback(async () => {
    if (!adapterId) return;
    setApplying(true);
    try {
      const report = await applyAccountImport(
        adapterId,
        path.trim() || null,
        [...selected],
        autoProbe,
      );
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
  }, [adapterId, autoProbe, onClose, onImported, path, selected]);

  const groups = useMemo(
    () => groupByDriver(preview?.items ?? []),
    [preview?.items],
  );

  const toggleItem = useCallback((instanceId: string) => {
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(instanceId)) {
        next.delete(instanceId);
      } else {
        next.add(instanceId);
      }
      return next;
    });
  }, []);

  const toggleGroup = useCallback((items: AccountImportItemView[]) => {
    setSelected((current) => {
      const next = new Set(current);
      const actionable = items.filter((item) =>
        ACTIONABLE_STATUSES.includes(item.status),
      );
      const allSelected = actionable.every((item) =>
        next.has(item.instanceId),
      );
      for (const item of actionable) {
        if (allSelected) {
          next.delete(item.instanceId);
        } else {
          next.add(item.instanceId);
        }
      }
      return next;
    });
  }, []);

  const selectedCount = selected.size;

  return (
    <DialogFrame
      busy={applying}
      closeLabel="关闭外部导入"
      description="全程 100% 只读：不写入外部源目录，不触碰系统钥匙串，不会出现任何授权弹窗。"
      footer={
        step === "adapter" ? (
          <Button disabled={applying} onClick={onClose} size="default" variant="outline">
            取消
          </Button>
        ) : (
          <>
            <Button
              disabled={applying}
              onClick={backToAdapters}
              size="default"
              variant="outline"
            >
              <ArrowLeft aria-hidden className="mr-1.5 size-4" />
              返回选择来源
            </Button>
            <Button
              disabled={applying || loading || selectedCount === 0}
              onClick={() => void apply()}
              size="default"
              variant="default"
            >
              {applying ? "导入中…" : `导入 ${selectedCount} 个账号`}
            </Button>
          </>
        )
      }
      icon={<Download size={18} />}
      onClose={onClose}
      size="xl"
      title="从外部账号库导入"
    >
      {step === "adapter" ? (
        <AdapterStep adapters={adapters} onChoose={(id) => void chooseAdapter(id)} />
      ) : (
        <CandidateStep
          autoProbe={autoProbe}
          groups={groups}
          loading={loading}
          onPathChange={setPath}
          onReload={() => void load(path, adapterId ?? "")}
          onToggleAutoProbe={setAutoProbe}
          onToggleGroup={toggleGroup}
          onToggleItem={toggleItem}
          path={path}
          preview={preview}
          selected={selected}
        />
      )}
    </DialogFrame>
  );
}

function AdapterStep({
  adapters,
  onChoose,
}: {
  adapters: AccountImportAdapterView[];
  onChoose: (adapterId: string) => void;
}) {
  if (adapters.length === 0) {
    return (
      <p className="text-body-sm text-on-surface-variant">
        当前构建没有注册任何导入来源。
      </p>
    );
  }

  return (
    <div className="flex flex-col gap-3">
      <p className="text-body-sm text-on-surface-variant">
        选择要读取的外部账号库。每个来源只读自己的数据目录，互不写入。
      </p>
      <ul className="flex flex-col gap-2">
        {adapters.map((adapter) => (
          <li key={adapter.adapterId}>
            <Button
              className="flex h-auto w-full flex-col items-start gap-1.5 rounded-xl border border-theme-card-border/55 bg-theme-control/55 px-3 py-2.5 text-left transition-[background-color,border-color] duration-200 hover:border-primary-strong/45"
              onClick={() => onChoose(adapter.adapterId)}
              size="default"
              variant="outline"
            >
              <span className="flex w-full items-center gap-2">
                <TruncatedText className="min-w-0 flex-1 text-body-sm text-on-surface">
                  {adapter.displayName}
                </TruncatedText>
                <Badge
                  className="shrink-0 normal-case"
                  tone={adapter.detected ? "primary" : "neutral"}
                >
                  {adapter.detected ? "已探测到数据根" : "本机未发现"}
                </Badge>
              </span>
              <span className="text-body-xs text-on-surface-variant">
                {adapter.summary}
              </span>
              <span className="flex flex-wrap items-center gap-1.5">
                {adapter.supportedDrivers.map((driver) => (
                  <Badge className="shrink-0 normal-case" key={driver} tone="neutral">
                    {driver}
                  </Badge>
                ))}
                {adapter.readOnly ? (
                  <Badge className="shrink-0 normal-case" tone="neutral">
                    只读
                  </Badge>
                ) : null}
              </span>
            </Button>
          </li>
        ))}
      </ul>
    </div>
  );
}

function CandidateStep({
  autoProbe,
  groups,
  loading,
  onPathChange,
  onReload,
  onToggleAutoProbe,
  onToggleGroup,
  onToggleItem,
  path,
  preview,
  selected,
}: {
  autoProbe: boolean;
  groups: [string, AccountImportItemView[]][];
  loading: boolean;
  onPathChange: (value: string) => void;
  onReload: () => void;
  onToggleAutoProbe: (value: boolean) => void;
  onToggleGroup: (items: AccountImportItemView[]) => void;
  onToggleItem: (instanceId: string) => void;
  path: string;
  preview: AccountImportPreviewView | null;
  selected: Set<string>;
}) {
  return (
    <div className="flex flex-col gap-4">
      <div className="flex items-end gap-2">
        <label className="flex min-w-0 flex-1 flex-col gap-1.5">
          <span className="text-body-sm text-on-surface-variant">
            外部数据目录（留空则按该来源的优先级自动探测）
          </span>
          <Input
            onChange={(event) => onPathChange(event.target.value)}
            placeholder="~/.cockpit_tools"
            value={path}
          />
        </label>
        <Button
          disabled={loading}
          onClick={onReload}
          size="default"
          variant="outline"
        >
          <RefreshCw aria-hidden className="mr-1.5 size-4" />
          重新探测
        </Button>
      </div>

      {preview?.root ? (
        <p className="text-body-sm text-on-surface-variant">
          已定位数据根：{abbreviateHomePath(preview.root)}（
          {ORIGIN_LABEL[preview.rootOrigin ?? ""] ?? "自动探测"}）
        </p>
      ) : null}

      <label className="flex cursor-pointer items-center justify-between gap-3 rounded-xl border border-theme-card-border/55 bg-theme-control/55 px-3 py-2">
        <span className="flex min-w-0 flex-col gap-0.5">
          <span className="text-body-sm text-on-surface">导入后自动探活</span>
          <span className="text-body-xs text-on-surface-variant">
            默认关闭：批量拉起厂商子进程会卡顿，也可能触发上游风控。
          </span>
        </span>
        <Switch
          checked={autoProbe}
          onCheckedChange={onToggleAutoProbe}
          aria-label="导入后自动探活"
        />
      </label>

      {preview && preview.items.length === 0 && preview.unreadable.length === 0 ? (
        <p className="text-body-sm text-on-surface-variant">
          未发现可导入的账号。
        </p>
      ) : null}

      {groups.map(([driver, items]) => {
        const actionable = items.filter((item) =>
          ACTIONABLE_STATUSES.includes(item.status),
        );
        const allSelected =
          actionable.length > 0 &&
          actionable.every((item) => selected.has(item.instanceId));
        return (
          <section className="flex flex-col gap-2" key={driver}>
            <div className="flex items-center gap-2">
              <h3 className="min-w-0 flex-1 text-body-sm font-semibold text-on-surface">
                {driver}
              </h3>
              <Button
                disabled={loading || actionable.length === 0}
                onClick={() => onToggleGroup(items)}
                size="default"
                variant="outline"
              >
                {allSelected ? "反选本组" : "全选本组"}
              </Button>
            </div>
            <ul className="flex flex-col gap-2">
              {items.map((item) => (
                <ImportRow
                  checked={selected.has(item.instanceId)}
                  item={item}
                  key={`${item.sourceKind}-${item.instanceId}`}
                  onToggle={() => onToggleItem(item.instanceId)}
                />
              ))}
            </ul>
          </section>
        );
      })}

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
  );
}

function ImportRow({
  checked,
  item,
  onToggle,
}: {
  checked: boolean;
  item: AccountImportItemView;
  onToggle: () => void;
}) {
  const actionable = ACTIONABLE_STATUSES.includes(item.status);
  return (
    <li>
      <label className="flex cursor-pointer items-center gap-3 rounded-xl border border-theme-card-border/55 bg-theme-control/55 px-3 py-2">
        <input
          checked={checked}
          className="size-4 rounded border-theme-control-border accent-primary"
          disabled={!actionable}
          onChange={onToggle}
          type="checkbox"
        />
        <Badge
          className="shrink-0 normal-case"
          tone={STATUS_BADGE_TONE[item.status]}
        >
          {STATUS_LABEL[item.status]}
        </Badge>
        <TruncatedText className="min-w-0 flex-1 text-body-sm text-on-surface">
          {item.displayName ?? item.accountIdentifier ?? item.instanceId}
        </TruncatedText>
        {item.region ? (
          <Badge className="shrink-0 normal-case" tone="neutral">
            {item.region === "china" ? "国内" : "国际"}
          </Badge>
        ) : null}
        {item.planLabel ? (
          <Badge className="shrink-0 normal-case" tone="neutral">
            {item.planLabel}
          </Badge>
        ) : null}
        <span className="shrink-0 text-body-xs text-on-surface-variant">
          {item.driver}
        </span>
      </label>
    </li>
  );
}
