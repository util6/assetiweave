import {
  ArrowUpCircle,
  CheckCircle2,
  Download,
  GitBranch,
  Globe2,
  Loader2,
  RefreshCw,
  ShieldAlert,
  Trash2,
} from "lucide-react";
import { useState } from "react";
import type {
  AcpDistributionKind,
  AcpMarketEntryView,
} from "../../../types/agentProviders";
import type { TaskView } from "../../../types/taskCenter";
import { Badge } from "../../foundation/Badge";
import { Panel } from "../../foundation/Panel";
import { TruncatedText } from "../../foundation/TruncatedText";
import { Button } from "../../ui/button";
import { formatTaskStageSummary } from "../useProviderTaskProgress";
import { RuntimeMarketIcon } from "./RuntimeMarketIcon";
import {
  distributionLabel,
  isDistributionUsable,
  isMarketEntryUpdatable,
  marketEntryBadge,
  pickPreferredDistribution,
  toAcpDistributionKind,
  usableDistributions,
} from "./runtimeMarketModel";

/**
 * 「ACP 市场」右侧详情与操作面板：
 * 展示代理元数据、四态版本比对、平台/分发形态切换、ADR-0017 多阶段进度，
 * 以及安装 / 一键升级 / 单项检查更新 / 安全卸载操作（仅对当前存在维护锁冲突的
 * 目标按钮做局部禁用）。
 */
export function RuntimeMarketDetailPanel({
  activeTask,
  checkingMarket,
  entry,
  failureDiagnostic,
  onCheckUpdate,
  onInstall,
  onRequestUninstall,
  onUpgrade,
}: {
  activeTask: TaskView | null;
  checkingMarket: boolean;
  entry: AcpMarketEntryView;
  failureDiagnostic: string | null;
  onCheckUpdate: () => void;
  onInstall: (distribution: AcpDistributionKind) => void;
  onRequestUninstall: () => void;
  onUpgrade: (distribution: AcpDistributionKind) => void;
}) {
  const usable = usableDistributions(entry);
  const defaultDist = pickPreferredDistribution(entry);
  const [selectedDist, setSelectedDist] = useState<AcpDistributionKind | null>(
    defaultDist,
  );
  const effectiveDist =
    selectedDist && usable.some((dist) => dist.kind === selectedDist)
      ? selectedDist
      : defaultDist;
  const installedDistKind = toAcpDistributionKind(entry.installedForm);
  const statusBadge = marketEntryBadge(entry);
  const updatable = isMarketEntryUpdatable(entry);
  const targetLocked = activeTask !== null;

  return (
    <div className="flex h-full min-h-0 flex-col gap-3 overflow-y-auto pr-1">
      <Panel className="shrink-0" padding="md">
        <div className="flex items-start gap-3">
          <RuntimeMarketIcon
            iconUrl={entry.iconUrl}
            id={entry.id}
            installed={entry.installed}
            variant="detail"
          />
          <div className="min-w-0 flex-1">
            <div className="flex min-w-0 flex-wrap items-center gap-2">
              <TruncatedText className="text-body-md font-semibold text-on-surface">
                {entry.name}
              </TruncatedText>
              <Badge tone="neutral">{entry.id}</Badge>
              <Badge tone={statusBadge.tone}>{statusBadge.label}</Badge>
              {entry.installed && !entry.managed ? (
                <Badge tone="neutral">外部手动维护</Badge>
              ) : null}
            </div>
            <p className="mt-1 text-body-sm text-on-surface-variant">
              {entry.description || "官方 ACP 注册表代理条目"}
            </p>
          </div>
        </div>

        <div className="mt-3 flex flex-wrap items-center gap-2 text-label-caps text-on-surface-variant">
          <Badge tone="neutral">市场版本 v{entry.version}</Badge>
          <Badge tone="neutral">
            本地版本 {entry.localVersion ? `v${entry.localVersion}` : "未安装"}
          </Badge>
          {installedDistKind ? (
            <Badge tone="neutral">
              当前形态 · {distributionLabel(installedDistKind)}
            </Badge>
          ) : null}
        </div>

        {entry.repositoryUrl ||
        entry.websiteUrl ||
        entry.license ||
        entry.authors.length > 0 ? (
          <div className="mt-3 flex flex-wrap items-center gap-x-3 gap-y-1.5 text-label-caps text-on-surface-variant">
            {entry.repositoryUrl ? (
              <a
                className="inline-flex items-center gap-1 hover:text-on-surface"
                href={entry.repositoryUrl}
                rel="noreferrer"
                target="_blank"
              >
                <GitBranch aria-hidden className="size-3.5" />
                仓库
              </a>
            ) : null}
            {entry.websiteUrl ? (
              <a
                className="inline-flex items-center gap-1 hover:text-on-surface"
                href={entry.websiteUrl}
                rel="noreferrer"
                target="_blank"
              >
                <Globe2 aria-hidden className="size-3.5" />
                官网
              </a>
            ) : null}
            {entry.license ? (
              entry.licenseUrl ? (
                <a
                  className="hover:text-on-surface"
                  href={entry.licenseUrl}
                  rel="noreferrer"
                  target="_blank"
                >
                  许可证 · {entry.license}
                </a>
              ) : (
                <span>许可证 · {entry.license}</span>
              )
            ) : null}
            {entry.authors.length > 0 ? (
              <span>作者 · {entry.authors.join("、")}</span>
            ) : null}
          </div>
        ) : null}

        <div className="mt-4 flex flex-wrap items-center gap-2">
          {!entry.installed ? (
            <Button
              disabled={targetLocked || !effectiveDist}
              onClick={() => effectiveDist && onInstall(effectiveDist)}
              size="sm"
              variant="default"
            >
              {targetLocked ? (
                <Loader2 aria-hidden className="mr-1.5 size-4 animate-spin" />
              ) : (
                <Download aria-hidden className="mr-1.5 size-4" />
              )}
              {effectiveDist
                ? `安装（${distributionLabel(effectiveDist)}）`
                : "当前平台无可用安装包"}
            </Button>
          ) : null}

          {entry.installed && entry.managed && updatable ? (
            <Button
              disabled={targetLocked || !effectiveDist}
              onClick={() => effectiveDist && onUpgrade(effectiveDist)}
              size="sm"
              variant="default"
            >
              {targetLocked ? (
                <Loader2 aria-hidden className="mr-1.5 size-4 animate-spin" />
              ) : (
                <ArrowUpCircle aria-hidden className="mr-1.5 size-4" />
              )}
              升级到 v{entry.version}
            </Button>
          ) : null}

          <Button
            disabled={targetLocked || checkingMarket}
            onClick={onCheckUpdate}
            size="sm"
            variant="outline"
          >
            {checkingMarket ? (
              <Loader2 aria-hidden className="mr-1.5 size-4 animate-spin" />
            ) : (
              <RefreshCw aria-hidden className="mr-1.5 size-4" />
            )}
            检查更新
          </Button>

          {entry.installed && entry.managed ? (
            <Button
              disabled={targetLocked}
              onClick={onRequestUninstall}
              size="sm"
              variant="destructive"
            >
              <Trash2 aria-hidden className="mr-1.5 size-4" />
              安全卸载
            </Button>
          ) : null}
        </div>

        {activeTask ? (
          <div className="mt-3 rounded-xl border border-primary/30 bg-primary/10 px-3 py-2.5">
            <div className="flex items-center gap-2 text-body-sm font-medium text-primary">
              <Loader2 aria-hidden className="size-4 animate-spin" />
              <span>后台任务：{formatTaskStageSummary(activeTask)}</span>
            </div>
            {activeTask.stages.length > 0 ? (
              <div className="mt-2 flex flex-wrap gap-1.5">
                {activeTask.stages.map((stage) => (
                  <Badge
                    key={stage.id}
                    tone={
                      stage.status === "succeeded"
                        ? "create"
                        : stage.status === "running"
                          ? "primary"
                          : stage.status === "failed"
                            ? "remove"
                            : "neutral"
                    }
                  >
                    {stage.name}
                  </Badge>
                ))}
              </div>
            ) : null}
          </div>
        ) : null}

        {failureDiagnostic ? (
          <div className="mt-3 flex items-start gap-2 rounded-xl border border-status-remove/35 bg-status-remove/10 px-3 py-2.5 text-body-sm text-status-remove">
            <ShieldAlert aria-hidden className="mt-0.5 size-4 shrink-0" />
            <p className="min-w-0 flex-1">{failureDiagnostic}</p>
          </div>
        ) : null}
      </Panel>

      <Panel className="shrink-0" padding="md">
        <h3 className="text-label-caps uppercase text-on-surface-variant">
          分发形态与平台兼容性
        </h3>
        <p className="mt-1 text-label-caps text-on-surface-variant">
          支持按分发方式选择安装来源；安装后应用会在受管目录隔离落盘，并在卸装时校验活跃会话租约。
        </p>

        <div className="mt-3 flex flex-col gap-2">
          {entry.distributions.map((dist) => {
            const available = isDistributionUsable(dist);
            const selected = effectiveDist === dist.kind;
            return (
              <div
                key={dist.kind}
                className="flex items-center justify-between gap-3 rounded-xl border border-theme-card-border/70 bg-theme-control/40 px-3 py-2.5"
              >
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="text-body-sm font-semibold text-on-surface">
                      {distributionLabel(dist.kind)}
                    </span>
                    <Badge tone={available ? "create" : "neutral"}>
                      {available ? "当前平台可用" : "当前平台不可用"}
                    </Badge>
                    {dist.kind === "binary_archive" ? (
                      <Badge tone="neutral">
                        {dist.hasSha256 ? "SHA-256 强校验" : "HTTPS 受控校验"}
                      </Badge>
                    ) : null}
                  </div>
                  <div className="mt-1 text-label-caps text-on-surface-variant">
                    <TruncatedText className="font-mono">
                      {dist.package ?? dist.command ?? "—"}
                      {dist.args.length > 0 ? ` ${dist.args.join(" ")}` : ""}
                    </TruncatedText>
                  </div>
                  {dist.availablePlatforms.length > 0 ? (
                    <p className="mt-0.5 text-label-caps text-on-surface-variant">
                      支持平台：{dist.availablePlatforms.join(", ")}
                    </p>
                  ) : null}
                </div>

                {available ? (
                  <Button
                    disabled={targetLocked}
                    onClick={() => setSelectedDist(dist.kind)}
                    size="sm"
                    variant={selected ? "default" : "outline"}
                  >
                    {selected ? (
                      <>
                        <CheckCircle2 aria-hidden className="mr-1 size-3.5" />
                        已选定
                      </>
                    ) : (
                      "选用此形态"
                    )}
                  </Button>
                ) : null}
              </div>
            );
          })}
        </div>
      </Panel>
    </div>
  );
}
