import type { ConversationSearchIndexStatus } from "../../services/conversations";
import type { PageMetric } from "../../components/common/PageMetrics";
import type { Translator } from "../../i18n/types";

/**
 * 索引磁盘实占超过活跃代体积的倍数即视为空间膨胀。
 *
 * 与后端 `conversation_search_index` 诊断日志的告警阈值保持一致：
 * 正常状态下最多只有「活跃代 + 上一代」两份，比值不会超过 2。
 */
export const SEARCH_INDEX_BLOAT_RATIO = 2;

const BYTE_UNITS = ["B", "KB", "MB", "GB", "TB", "PB"] as const;

/** 把字节数格式化为紧凑可读文本（1024 进制，最多一位小数）。 */
export function formatByteSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) {
    return "0 B";
  }
  let value = bytes;
  let unitIndex = 0;
  while (value >= 1024 && unitIndex < BYTE_UNITS.length - 1) {
    value /= 1024;
    unitIndex += 1;
  }
  const rounded =
    unitIndex === 0 ? Math.round(value) : Math.round(value * 10) / 10;
  return `${rounded} ${BYTE_UNITS[unitIndex]}`;
}

/** 是否只报活跃代体积、却实际占用远超其上的磁盘空间。 */
export function isSearchIndexBloated(
  status: ConversationSearchIndexStatus,
): boolean {
  // 没有任何活跃代却占着磁盘，是"全是孤儿"的最坏情况：比值判据会假阴性，单独判真。
  if (status.active_size_bytes <= 0) {
    return status.total_disk_bytes > 0;
  }
  return (
    status.total_disk_bytes >
    status.active_size_bytes * SEARCH_INDEX_BLOAT_RATIO
  );
}

type Translate = Translator;

/**
 * 由索引状态派生诊断指标卡片。
 *
 * 设计约定：
 * - 主口径永远是磁盘实占（`total_disk_bytes`），不是自报的活跃代体积；
 * - 膨胀时把活跃代体积写进标签，避免用户误以为整个目录都是有效索引；
 * - 只有真正存在孤儿代时才追加「可回收代」卡片，不制造常驻噪音。
 */
export function buildSearchIndexStorageMetrics(
  status: ConversationSearchIndexStatus | null,
  t: Translate,
): PageMetric[] {
  if (!status || status.health !== "ready") {
    return [];
  }

  const metrics: PageMetric[] = [];
  const bloated = isSearchIndexBloated(status);
  metrics.push({
    label: bloated
      ? t("conversation.searchIndex.diskBloat", {
          active: formatByteSize(status.active_size_bytes),
        })
      : t("conversation.searchIndex.disk"),
    value: formatByteSize(status.total_disk_bytes),
  });

  // 膨胀时把次级口径（活跃代体积）单列出来，避免用户把整目录当成有效索引。
  if (bloated && status.active_size_bytes > 0) {
    metrics.push({
      label: t("conversation.searchIndex.active"),
      value: formatByteSize(status.active_size_bytes),
    });
  }

  if (status.orphan_generation_count > 0) {
    metrics.push({
      label: t("conversation.searchIndex.orphans"),
      value: status.orphan_generation_count,
    });
  }
  return metrics;
}

/** 构造对话页头部的索引状态与磁盘占用指标卡片列表。 */
export function buildSearchIndexHeaderMetrics(
  status: ConversationSearchIndexStatus | null,
  searchIndexRunning: boolean,
  t: Translate,
): PageMetric[] {
  return [
    {
      label: t("conversation.searchIndex.metric"),
      value: searchIndexRunning
        ? t("conversation.searchIndex.building")
        : (status?.health ?? t("common.loading")),
    },
    ...buildSearchIndexStorageMetrics(status, t),
  ];
}
