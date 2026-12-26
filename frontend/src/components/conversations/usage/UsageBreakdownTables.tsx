import React, { useState, useEffect } from "react";
import type {
  UsageDateBreakdown,
  UsageModelBreakdown,
  UsageProjectBreakdown,
  UsageSourceBreakdown,
} from "../../../types/usage";
import {
  formatChineseTokens,
  formatDisplayMoney,
  formatUsageCosts,
} from "../../../types/usage";
import { cn } from "../../../lib/utils";
import { abbreviateHomePath } from "../../../utils/path";
import { TruncatedText } from "../../foundation/TruncatedText";
import { findAppShortcut } from "../../../config/appIdentity";
import { AppBrandBadge } from "../../apps/AppBrandBadge";
import type { AppShortcut } from "../../../types";
import { Button } from "../../ui/button";
import {
  ChevronLeft,
  ChevronRight,
  FolderGit2,
  FolderArchive,
} from "lucide-react";

export function formatInstanceDisplayName(name: string): string {
  if (!name) return "";
  return (
    name.replace(/[\s\-_(]*local\s+sessions?[\s\-_)]*$/i, "").trim() || name
  );
}

export function findMatchedAppShortcut(
  source: UsageSourceBreakdown,
  appShortcuts?: AppShortcut[],
): AppShortcut | null {
  return (
    findAppShortcut(appShortcuts, {
      appKind: source.appKind || source.adapterId || source.appName,
      displayName: source.appName || source.sourceName,
      profileId: source.sourceId,
      profileName: source.appName || source.sourceName,
    }) ?? null
  );
}

interface UsageBreakdownTablesProps {
  models: UsageModelBreakdown[];
  sources: UsageSourceBreakdown[];
  projects?: UsageProjectBreakdown[];
  dates: UsageDateBreakdown[];
  selectedProject?: string;
  onSelectProject?: (projectPath: string) => void;
  appShortcuts?: AppShortcut[];
  className?: string;
}

const DATES_PAGE_SIZE = 10;
const PROJECTS_PAGE_SIZE = 10;

export const UsageBreakdownTables: React.FC<UsageBreakdownTablesProps> = ({
  models,
  sources,
  projects = [],
  dates,
  selectedProject,
  onSelectProject,
  appShortcuts = [],
  className,
}) => {
  const [datePage, setDatePage] = useState<number>(1);
  const [projectPage, setProjectPage] = useState<number>(1);
  const [expandedModelKey, setExpandedModelKey] = useState<string | null>(null);

  // Reset to page 1 whenever dates dataset changes
  useEffect(() => {
    setDatePage(1);
  }, [dates]);

  // Reset to page 1 whenever projects dataset changes
  useEffect(() => {
    setProjectPage(1);
  }, [projects]);

  useEffect(() => {
    setExpandedModelKey(null);
  }, [models]);

  const totalDatePages = Math.max(1, Math.ceil(dates.length / DATES_PAGE_SIZE));
  const validDatePage = Math.min(Math.max(1, datePage), totalDatePages);
  const pagedDates = dates.slice(
    (validDatePage - 1) * DATES_PAGE_SIZE,
    validDatePage * DATES_PAGE_SIZE,
  );

  const totalProjectPages = Math.max(
    1,
    Math.ceil(projects.length / PROJECTS_PAGE_SIZE),
  );
  const validProjectPage = Math.min(
    Math.max(1, projectPage),
    totalProjectPages,
  );
  const pagedProjects = projects.slice(
    (validProjectPage - 1) * PROJECTS_PAGE_SIZE,
    validProjectPage * PROJECTS_PAGE_SIZE,
  );

  return (
    <div className={cn("flex flex-col gap-4", className)}>
      {/* Table 1: Full-width By Model (按模型) */}
      <div className="flex flex-col rounded-2xl border border-theme-card-border/75 bg-[linear-gradient(145deg,rgb(var(--theme-card-bg)/0.82),rgb(var(--theme-card-header)/0.74))] p-5 sm:p-6 shadow-[var(--theme-shadow-card),inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.14)] backdrop-blur-xl transition-all">
        <div className="mb-3.5 flex items-center justify-between">
          <div className="flex items-center gap-2.5">
            <h3 className="text-body-md font-bold text-on-surface">按模型</h3>
            {models.length > 0 && (
              <span className="rounded-full bg-theme-control/70 border border-theme-control-border/60 px-2 py-0.5 text-[11px] font-mono text-on-surface-variant">
                {models.length} 款模型
              </span>
            )}
          </div>
        </div>
        <div
          tabIndex={0}
          role="region"
          aria-label="按模型用量明细"
          className="overflow-x-auto -mx-1 px-1 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary-strong/55 rounded-xl"
        >
          <table className="w-full text-left text-body-sm">
            <thead>
              <tr className="border-b border-theme-card-border/40 text-caption font-semibold text-on-surface-variant">
                <th scope="col" className="pb-2.5 pl-2 pr-3">
                  模型
                </th>
                <th scope="col" className="pb-2.5 pr-3">
                  原始模型
                </th>
                <th scope="col" className="pb-2.5 pr-3 text-right">
                  输入 Tokens
                </th>
                <th scope="col" className="pb-2.5 pr-3 text-right">
                  缓存 Tokens
                </th>
                <th scope="col" className="pb-2.5 pr-3 text-right">
                  输出 Tokens
                </th>
                <th scope="col" className="pb-2.5 pr-3 text-right">
                  自定义单价
                </th>
                <th scope="col" className="pb-2.5 pr-3 text-right">
                  API 单价
                </th>
                <th
                  scope="col"
                  className="pb-2.5 pr-3 text-right font-bold text-primary"
                >
                  自定义费用
                </th>
                <th
                  scope="col"
                  className="pb-2.5 pr-2 text-right font-semibold text-on-surface-variant"
                >
                  API 费用
                </th>
              </tr>
            </thead>
            <tbody className="divide-y divide-theme-card-border/20">
              {models.length === 0 ? (
                <tr>
                  <td
                    colSpan={9}
                    className="py-6 text-center text-caption text-on-surface-variant"
                  >
                    暂无模型用量记录
                  </td>
                </tr>
              ) : (
                models.map((m) => {
                  const rowKey = `${m.provider}-${m.model}`;
                  const rawModels =
                    m.rawModels && m.rawModels.length > 0 ? m.rawModels : [];
                  const primaryRaw = rawModels[0] ?? "-";
                  const extraCount = Math.max(0, rawModels.length - 1);
                  const isExpanded = expandedModelKey === rowKey;
                  const showUnitPrice =
                    typeof m.unitPricePerMillion === "number" &&
                    (m.unitPricePerMillion > 0 ||
                      (m.unitPricePerMillion === 0 && m.costBasis !== "none"));
                  const showApiUnitPrice =
                    typeof m.apiUnitPricePerMillion === "number" &&
                    (m.apiUnitPricePerMillion > 0 ||
                      (m.apiUnitPricePerMillion === 0 &&
                        m.apiCostBasis !== undefined &&
                        m.apiCostBasis !== "none"));
                  const showCost =
                    typeof m.cost === "number" &&
                    (m.cost > 0 || m.costBasis !== "none");
                  const showApiCost =
                    typeof m.apiCost === "number" &&
                    (m.apiCost > 0 ||
                      (m.apiCostBasis !== undefined &&
                        m.apiCostBasis !== "none"));

                  return (
                    <tr
                      key={rowKey}
                      className="hover:bg-theme-control/35 transition-colors"
                    >
                      <td className="py-2.5 pl-2 pr-3 font-mono text-caption text-on-surface font-medium max-w-[200px] align-top">
                        <TruncatedText>{m.model}</TruncatedText>
                      </td>
                      <td className="py-2.5 pr-3 font-mono text-caption text-on-surface-variant align-top">
                        <div className="flex flex-wrap items-center gap-1.5">
                          <TruncatedText className="max-w-[220px]">
                            {primaryRaw}
                          </TruncatedText>
                          {extraCount > 0 && (
                            <Button
                              type="button"
                              variant="ghost"
                              size="sm"
                              title={rawModels.join(", ")}
                              aria-expanded={isExpanded}
                              aria-label={`+${extraCount} 个原始模型（点击${isExpanded ? "收起" : "展开"}全部 ${rawModels.length} 个变体）`}
                              onClick={() =>
                                setExpandedModelKey((prev) =>
                                  prev === rowKey ? null : rowKey,
                                )
                              }
                              className="h-auto rounded-full border border-theme-control-border/70 bg-theme-control/70 px-2 py-0.5 text-[11px] font-mono font-medium text-on-surface-variant shadow-[var(--theme-shadow-control-inset)] hover:-translate-y-px hover:border-primary/45 hover:bg-theme-control-hover/70 hover:text-primary active:translate-y-0"
                            >
                              +{extraCount}
                            </Button>
                          )}
                        </div>
                        {isExpanded && extraCount > 0 && (
                          <div className="mt-2 flex flex-wrap gap-1.5">
                            {rawModels.map((raw) => (
                              <span
                                key={raw}
                                className="inline-flex items-center rounded-full border border-theme-control-border/55 bg-theme-control/55 px-2.5 py-0.5 text-[11px] font-mono text-on-surface"
                              >
                                {raw}
                              </span>
                            ))}
                          </div>
                        )}
                      </td>
                      <td className="py-2.5 pr-3 text-right font-mono text-caption text-on-surface align-top">
                        {formatChineseTokens(m.inputTokens)}
                      </td>
                      <td className="py-2.5 pr-3 text-right font-mono text-caption text-on-surface align-top">
                        {formatChineseTokens(m.cacheTokens)}
                      </td>
                      <td className="py-2.5 pr-3 text-right font-mono text-caption text-on-surface align-top">
                        {formatChineseTokens(m.outputTokens)}
                      </td>
                      <td className="py-2.5 pr-3 text-right font-mono text-caption text-on-surface-variant align-top">
                        {showUnitPrice
                          ? `¥${formatDisplayMoney(m.unitPricePerMillion!)}/M`
                          : "-"}
                      </td>
                      <td className="py-2.5 pr-3 text-right font-mono text-caption text-on-surface-variant align-top">
                        {showApiUnitPrice
                          ? `¥${formatDisplayMoney(m.apiUnitPricePerMillion!)}/M`
                          : "-"}
                      </td>
                      <td className="py-2.5 pr-3 text-right font-mono text-caption font-bold text-primary align-top">
                        {showCost ? `¥${formatDisplayMoney(m.cost!)}` : "-"}
                      </td>
                      <td className="py-2.5 pr-2 text-right font-mono text-caption font-medium text-on-surface-variant align-top">
                        {showApiCost
                          ? `¥${formatDisplayMoney(m.apiCost!)}`
                          : "-"}
                      </td>
                    </tr>
                  );
                })
              )}
            </tbody>
          </table>
        </div>
      </div>

      {/* Table 2: Full-width By Instance (按实例) */}
      <div className="flex flex-col justify-between rounded-2xl border border-theme-card-border/75 bg-[linear-gradient(145deg,rgb(var(--theme-card-bg)/0.82),rgb(var(--theme-card-header)/0.74))] p-5 sm:p-6 shadow-[var(--theme-shadow-card),inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.14)] backdrop-blur-xl transition-all">
        <div>
          <div className="mb-3.5 flex items-center justify-between">
            <div className="flex items-center gap-2.5">
              <h3 className="text-body-md font-bold text-on-surface">按实例</h3>
              {sources.length > 0 && (
                <span className="rounded-full bg-theme-control/70 border border-theme-control-border/60 px-2 py-0.5 text-[11px] font-mono text-on-surface-variant">
                  {sources.length} 个实例
                </span>
              )}
            </div>
          </div>
          <div className="overflow-x-auto -mx-1 px-1">
            <table className="w-full text-left text-body-sm">
              <thead>
                <tr className="border-b border-theme-card-border/40 text-caption font-semibold text-on-surface-variant">
                  <th className="pb-3 pl-2 pr-3">实例</th>
                  <th className="pb-3 pr-3 text-right">输入 Tokens</th>
                  <th className="pb-3 pr-3 text-right">缓存 Tokens</th>
                  <th className="pb-3 pr-3 text-right">输出 Tokens</th>
                  <th className="pb-3 pr-3 text-right font-bold">
                    合计 Tokens
                  </th>
                  <th className="pb-3 pr-3 text-right font-bold text-primary">
                    预估费用
                  </th>
                  <th className="pb-3 pr-2 text-right font-semibold text-on-surface-variant">
                    API 费用
                  </th>
                </tr>
              </thead>
              <tbody className="divide-y divide-theme-card-border/20">
                {sources.length === 0 ? (
                  <tr>
                    <td
                      colSpan={7}
                      className="py-10 text-center text-caption text-on-surface-variant"
                    >
                      暂无实例用量记录
                    </td>
                  </tr>
                ) : (
                  sources.map((s) => {
                    const matchedShortcut = findMatchedAppShortcut(
                      s,
                      appShortcuts,
                    );
                    const displayName = formatInstanceDisplayName(
                      s.sourceName || s.appName,
                    );

                    return (
                      <tr
                        key={s.sourceId}
                        className="hover:bg-theme-control/35 transition-colors group"
                      >
                        <td className="py-4.5 sm:py-5 pl-2 pr-3 align-middle">
                          <div className="flex items-center gap-3">
                            <AppBrandBadge
                              appKind={s.appKind || s.adapterId || s.appName}
                              className="size-10 shrink-0 shadow-xs transition-transform duration-200 group-hover:scale-105"
                              displayName={displayName}
                              iconClassName="size-5"
                              profileId={s.sourceId}
                              profileName={s.appName || s.sourceName}
                              shortcut={matchedShortcut}
                            />
                            <div className="flex flex-col min-w-0">
                              <TruncatedText
                                className="font-bold text-body-sm text-on-surface max-w-[140px]"
                                tooltip={s.sourceName || s.appName}
                              >
                                {displayName}
                              </TruncatedText>
                              <TruncatedText className="font-mono text-[11px] text-on-surface-variant/70 max-w-[140px]">
                                {s.appName &&
                                s.appName.toLowerCase() !==
                                  displayName.toLowerCase()
                                  ? s.appName
                                  : s.adapterId &&
                                      s.adapterId.toLowerCase() !==
                                        displayName.toLowerCase()
                                    ? s.adapterId
                                    : "本地会话"}
                              </TruncatedText>
                            </div>
                          </div>
                        </td>
                        <td className="py-4.5 sm:py-5 pr-3 text-right font-mono text-body-sm font-semibold text-on-surface align-middle">
                          {formatChineseTokens(s.inputTokens)}
                        </td>
                        <td className="py-4.5 sm:py-5 pr-3 text-right font-mono text-body-sm font-semibold text-on-surface align-middle">
                          {formatChineseTokens(s.cacheTokens)}
                        </td>
                        <td className="py-4.5 sm:py-5 pr-3 text-right font-mono text-body-sm font-semibold text-on-surface align-middle">
                          {formatChineseTokens(s.outputTokens)}
                        </td>
                        <td className="py-4.5 sm:py-5 pr-3 text-right font-mono text-body-sm font-bold text-on-surface align-middle">
                          {formatChineseTokens(s.totalTokens)}
                        </td>
                        <td className="py-4.5 sm:py-5 pr-3 text-right font-mono text-body-md font-extrabold text-primary align-middle">
                          {formatUsageCosts(s.costsByCurrency)}
                        </td>
                        <td className="py-4.5 sm:py-5 pr-2 text-right font-mono text-body-sm font-semibold text-on-surface-variant align-middle">
                          {formatUsageCosts(s.apiCostsByCurrency ?? [])}
                        </td>
                      </tr>
                    );
                  })
                )}
              </tbody>
            </table>
          </div>
        </div>

        {/* Bottom metadata banner to fill natural vertical space */}
        {sources.length > 0 && (
          <div className="mt-4 pt-3.5 border-t border-theme-card-border/20 flex flex-wrap items-center justify-between gap-2 text-caption text-on-surface-variant">
            <span className="flex items-center gap-1.5 font-medium">
              <span className="size-2 rounded-full bg-status-create animate-pulse" />
              <span>已连接 {sources.length} 个本地活跃会话来源</span>
            </span>
            <span className="font-mono text-[11px] text-on-surface-variant/65">
              同步自本地会话原始存储
            </span>
          </div>
        )}
      </div>

      {/* Middle Row: Full-width Table for Projects (按项目) */}
      <div className="flex flex-col rounded-2xl border border-theme-card-border/75 bg-[linear-gradient(145deg,rgb(var(--theme-card-bg)/0.82),rgb(var(--theme-card-header)/0.74))] p-5 sm:p-6 shadow-[var(--theme-shadow-card),inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.14)] backdrop-blur-xl transition-all">
        <div className="mb-3.5 flex items-center justify-between">
          <div className="flex items-center gap-2.5">
            <h3 className="text-body-md font-bold text-on-surface">按项目</h3>
            {projects.length > 0 && (
              <span className="rounded-full bg-theme-control/70 border border-theme-control-border/60 px-2 py-0.5 text-[11px] font-mono text-on-surface-variant">
                共 {projects.length} 个项目
              </span>
            )}
          </div>
          {selectedProject && selectedProject !== "all" && (
            <Button
              variant="ghost"
              size="sm"
              onClick={() => onSelectProject?.("all")}
              className="h-7 text-xs text-primary hover:text-primary/80 px-2 rounded-lg cursor-pointer"
            >
              清除项目过滤
            </Button>
          )}
        </div>
        <div className="overflow-x-auto -mx-1 px-1">
          <table className="w-full text-left text-body-sm">
            <thead>
              <tr className="border-b border-theme-card-border/40 text-caption font-semibold text-on-surface-variant">
                <th className="pb-2.5 pl-2 pr-4">项目</th>
                <th className="pb-2.5 pr-4 text-right">输入 Tokens</th>
                <th className="pb-2.5 pr-4 text-right">缓存 Tokens</th>
                <th className="pb-2.5 pr-4 text-right">输出 Tokens</th>
                <th className="pb-2.5 pr-4 text-right font-bold">
                  合计 Tokens
                </th>
                <th className="pb-2.5 pr-4 text-right font-bold text-primary">
                  预估费用
                </th>
                <th className="pb-2.5 pr-4 text-right font-semibold text-on-surface-variant">
                  API 费用
                </th>
                <th className="pb-2.5 pr-2 text-right font-semibold text-on-surface-variant">
                  请求数
                </th>
              </tr>
            </thead>
            <tbody className="divide-y divide-theme-card-border/20">
              {projects.length === 0 ? (
                <tr>
                  <td
                    colSpan={8}
                    className="py-6 text-center text-caption text-on-surface-variant"
                  >
                    暂无项目用量记录
                  </td>
                </tr>
              ) : (
                pagedProjects.map((p) => {
                  const isSelected = selectedProject === p.projectPath;
                  return (
                    <tr
                      key={p.projectPath}
                      onClick={() => {
                        if (onSelectProject) {
                          onSelectProject(isSelected ? "all" : p.projectPath);
                        }
                      }}
                      aria-label={
                        isSelected ? "点击取消项目过滤" : "点击过滤该项目"
                      }
                      className={cn(
                        "hover:bg-theme-control/35 transition-colors cursor-pointer group",
                        isSelected && "bg-primary/10 hover:bg-primary/15",
                      )}
                    >
                      <td className="py-2.5 pl-2 pr-4 font-mono text-caption text-on-surface">
                        <div className="flex items-center gap-2 max-w-[280px] sm:max-w-[360px]">
                          {p.isUnassigned ? (
                            <FolderArchive className="size-4 shrink-0 text-on-surface-variant/60" />
                          ) : (
                            <FolderGit2 className="size-4 shrink-0 text-primary/70 group-hover:text-primary transition-colors" />
                          )}
                          <div className="flex flex-col min-w-0">
                            <TruncatedText
                              className={cn(
                                "text-caption font-semibold",
                                isSelected
                                  ? "text-primary font-bold"
                                  : "text-on-surface",
                              )}
                            >
                              {p.displayName}
                            </TruncatedText>
                            {!p.isUnassigned &&
                              p.projectPath !== p.displayName && (
                                <TruncatedText className="text-[11px] font-mono text-on-surface-variant/70">
                                  {abbreviateHomePath(p.projectPath)}
                                </TruncatedText>
                              )}
                          </div>
                          {isSelected && (
                            <span className="ml-auto shrink-0 rounded-full bg-primary/20 text-primary text-[10px] px-1.5 py-0.5 font-medium">
                              已筛选
                            </span>
                          )}
                        </div>
                      </td>
                      <td className="py-2.5 pr-4 text-right font-mono text-caption text-on-surface">
                        {formatChineseTokens(p.inputTokens)}
                      </td>
                      <td className="py-2.5 pr-4 text-right font-mono text-caption text-on-surface">
                        {formatChineseTokens(p.cacheTokens)}
                      </td>
                      <td className="py-2.5 pr-4 text-right font-mono text-caption text-on-surface">
                        {formatChineseTokens(p.outputTokens)}
                      </td>
                      <td className="py-2.5 pr-4 text-right font-mono text-caption font-bold text-on-surface">
                        {formatChineseTokens(p.totalTokens)}
                      </td>
                      <td className="py-2.5 pr-4 text-right font-mono text-caption font-bold text-primary">
                        {formatUsageCosts(p.costsByCurrency)}
                      </td>
                      <td className="py-2.5 pr-4 text-right font-mono text-caption font-semibold text-on-surface-variant">
                        {formatUsageCosts(p.apiCostsByCurrency ?? [])}
                      </td>
                      <td className="py-2.5 pr-2 text-right font-mono text-caption text-on-surface-variant">
                        {p.requestsCount.toLocaleString()}
                      </td>
                    </tr>
                  );
                })
              )}
            </tbody>
          </table>
        </div>

        {/* Pagination Bar for Projects Table */}
        {totalProjectPages > 1 && (
          <div className="mt-4 flex flex-wrap items-center justify-between gap-3 border-t border-theme-card-border/30 pt-3 text-caption text-on-surface-variant">
            <div className="flex items-center gap-1.5 font-medium">
              <span className="font-mono text-on-surface font-semibold">
                第 {validProjectPage} / {totalProjectPages} 页
              </span>
              <span className="text-on-surface-variant/50">·</span>
              <span>共 {projects.length} 个项目</span>
            </div>
            <div className="flex items-center gap-2">
              <Button
                variant="outline"
                size="sm"
                onClick={() => setProjectPage((p) => Math.max(1, p - 1))}
                disabled={validProjectPage <= 1}
                className="h-8 gap-1 rounded-xl border-theme-control-border/80 bg-theme-control/60 px-2.5 text-caption text-theme-control-fg shadow-[var(--theme-shadow-control-inset)] transition-all hover:border-theme-nav-active-border/60 hover:text-on-surface disabled:opacity-40 cursor-pointer"
              >
                <ChevronLeft className="size-3.5" />
                <span>上一页</span>
              </Button>
              <Button
                variant="outline"
                size="sm"
                onClick={() =>
                  setProjectPage((p) => Math.min(totalProjectPages, p + 1))
                }
                disabled={validProjectPage >= totalProjectPages}
                className="h-8 gap-1 rounded-xl border-theme-control-border/80 bg-theme-control/60 px-2.5 text-caption text-theme-control-fg shadow-[var(--theme-shadow-control-inset)] transition-all hover:border-theme-nav-active-border/60 hover:text-on-surface disabled:opacity-40 cursor-pointer"
              >
                <span>下一页</span>
                <ChevronRight className="size-3.5" />
              </Button>
            </div>
          </div>
        )}
      </div>

      {/* Bottom Row: Full-width Table for Dates (按日期) */}
      <div className="flex flex-col rounded-2xl border border-theme-card-border/75 bg-[linear-gradient(145deg,rgb(var(--theme-card-bg)/0.82),rgb(var(--theme-card-header)/0.74))] p-5 sm:p-6 shadow-[var(--theme-shadow-card),inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.14)] backdrop-blur-xl transition-all">
        <div className="mb-3.5 flex items-center justify-between">
          <div className="flex items-center gap-2.5">
            <h3 className="text-body-md font-bold text-on-surface">按日期</h3>
            {dates.length > 0 && (
              <span className="rounded-full bg-theme-control/70 border border-theme-control-border/60 px-2 py-0.5 text-[11px] font-mono text-on-surface-variant">
                共 {dates.length} 天
              </span>
            )}
          </div>
        </div>
        <div className="overflow-x-auto -mx-1 px-1">
          <table className="w-full text-left text-body-sm">
            <thead>
              <tr className="border-b border-theme-card-border/40 text-caption font-semibold text-on-surface-variant">
                <th className="pb-2.5 pl-2 pr-4">日期</th>
                <th className="pb-2.5 pr-4 text-right">输入 Tokens</th>
                <th className="pb-2.5 pr-4 text-right">缓存 Tokens</th>
                <th className="pb-2.5 pr-4 text-right">输出 Tokens</th>
                <th className="pb-2.5 pr-4 text-right font-bold">
                  合计 Tokens
                </th>
                <th className="pb-2.5 pr-4 text-right font-bold text-primary">
                  预估费用
                </th>
                <th className="pb-2.5 pr-4 text-right font-semibold text-on-surface-variant">
                  API 费用
                </th>
                <th className="pb-2.5 pr-2 text-right font-semibold text-on-surface-variant">
                  请求数
                </th>
              </tr>
            </thead>
            <tbody className="divide-y divide-theme-card-border/20">
              {dates.length === 0 ? (
                <tr>
                  <td
                    colSpan={8}
                    className="py-6 text-center text-caption text-on-surface-variant"
                  >
                    暂无每日用量记录
                  </td>
                </tr>
              ) : (
                pagedDates.map((d) => (
                  <tr
                    key={d.date}
                    className="hover:bg-theme-control/35 transition-colors"
                  >
                    <td className="py-2.5 pl-2 pr-4 font-mono text-caption text-on-surface">
                      {d.date}
                    </td>
                    <td className="py-2.5 pr-4 text-right font-mono text-caption text-on-surface">
                      {formatChineseTokens(d.inputTokens)}
                    </td>
                    <td className="py-2.5 pr-4 text-right font-mono text-caption text-on-surface">
                      {formatChineseTokens(d.cacheTokens)}
                    </td>
                    <td className="py-2.5 pr-4 text-right font-mono text-caption text-on-surface">
                      {formatChineseTokens(d.outputTokens)}
                    </td>
                    <td className="py-2.5 pr-4 text-right font-mono text-caption font-bold text-on-surface">
                      {formatChineseTokens(d.totalTokens)}
                    </td>
                    <td className="py-2.5 pr-4 text-right font-mono text-caption font-bold text-primary">
                      {formatUsageCosts(d.costsByCurrency)}
                    </td>
                    <td className="py-2.5 pr-4 text-right font-mono text-caption font-semibold text-on-surface-variant">
                      {formatUsageCosts(d.apiCostsByCurrency ?? [])}
                    </td>
                    <td className="py-2.5 pr-2 text-right font-mono text-caption text-on-surface-variant">
                      {d.requestsCount.toLocaleString()}
                    </td>
                  </tr>
                ))
              )}
            </tbody>
          </table>
        </div>

        {/* Pagination Bar for Dates Table */}
        {totalDatePages > 1 && (
          <div className="mt-4 flex flex-wrap items-center justify-between gap-3 border-t border-theme-card-border/30 pt-3 text-caption text-on-surface-variant">
            <div className="flex items-center gap-1.5 font-medium">
              <span className="font-mono text-on-surface font-semibold">
                第 {validDatePage} / {totalDatePages} 页
              </span>
              <span className="text-on-surface-variant/50">·</span>
              <span>共 {dates.length} 条记录</span>
            </div>
            <div className="flex items-center gap-2">
              <Button
                variant="outline"
                size="sm"
                onClick={() => setDatePage((p) => Math.max(1, p - 1))}
                disabled={validDatePage <= 1}
                className="h-8 gap-1 rounded-xl border-theme-control-border/80 bg-theme-control/60 px-2.5 text-caption text-theme-control-fg shadow-[var(--theme-shadow-control-inset)] transition-all hover:border-theme-nav-active-border/60 hover:text-on-surface disabled:opacity-40"
              >
                <ChevronLeft className="size-3.5" />
                <span>上一页</span>
              </Button>
              <Button
                variant="outline"
                size="sm"
                onClick={() =>
                  setDatePage((p) => Math.min(totalDatePages, p + 1))
                }
                disabled={validDatePage >= totalDatePages}
                className="h-8 gap-1 rounded-xl border-theme-control-border/80 bg-theme-control/60 px-2.5 text-caption text-theme-control-fg shadow-[var(--theme-shadow-control-inset)] transition-all hover:border-theme-nav-active-border/60 hover:text-on-surface disabled:opacity-40"
              >
                <span>下一页</span>
                <ChevronRight className="size-3.5" />
              </Button>
            </div>
          </div>
        )}
      </div>
    </div>
  );
};
