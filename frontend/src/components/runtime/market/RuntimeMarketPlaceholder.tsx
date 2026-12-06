import { Store } from "lucide-react";
import { EmptyState } from "../../foundation/EmptyState";

/**
 * 「ACP 市场」视图占位（Issue 380 接手）。
 *
 * 这里刻意保持空壳：市场目录、分发形态筛选、离线缓存态与受管安装/升级/卸载
 * 流水线都由 Issue 380 一次性落地，避免本单先造一套随后被推翻的读模型。
 */
export function RuntimeMarketPlaceholder() {
  return (
    <EmptyState
      description="ACP 市场（注册表目录、分发形态筛选、受管安装 / 升级 / 安全卸载）将在后续工单中接入。当前请使用运行时列表管理已装引擎。"
      icon={<Store className="size-5" />}
      title="ACP 市场尚未接入"
    />
  );
}
