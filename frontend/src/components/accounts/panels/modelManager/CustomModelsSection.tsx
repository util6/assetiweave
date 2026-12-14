import { Plus, Save, Trash2 } from "lucide-react";

import { Button } from "../../../ui/button";
import { Input } from "../../../ui/input";
import {
  buildCustomModels,
  customModelPlaceholders,
  type CustomDraft,
} from "./modelManagerDrafts";
import type { ProviderCustomModelInput } from "../../../../types/agentProviders";

/** 自定义补充模型维护：接入内置清单与动态发现之外的私有模型。 */
export function CustomModelsSection({
  busy,
  driver,
  nextKey,
  onChange,
  onSave,
  rows,
  runtimeDriver,
}: {
  busy: boolean;
  driver: string;
  nextKey: () => string;
  onChange: (next: CustomDraft[]) => void;
  onSave: (models: ProviderCustomModelInput[]) => void;
  rows: CustomDraft[];
  runtimeDriver: string;
}) {
  const placeholders = customModelPlaceholders(driver, runtimeDriver);

  return (
    <div className="mt-4 border-t border-theme-card-border/60 pt-3">
      <div className="flex items-center justify-between">
        <h4 className="text-label-caps uppercase text-on-surface-variant">
          自定义补充模型
        </h4>
        <Button
          disabled={busy}
          onClick={() =>
            onChange([
              ...rows,
              { key: nextKey(), slug: "", displayName: "" },
            ])
          }
          size="sm"
          variant="ghost"
        >
          <Plus aria-hidden className="mr-1.5 size-4" />
          新增模型
        </Button>
      </div>
      <p className="mt-1 text-label-caps text-on-surface-variant">
        接入内置清单与动态发现之外的私有模型：模型 Slug + 显示名称。
      </p>
      <div className="mt-2 flex flex-col gap-2">
        {rows.length === 0 ? (
          <p className="text-body-sm text-on-surface-variant">
            还没有自定义模型。
          </p>
        ) : (
          rows.map((entry) => (
            <div className="flex flex-wrap items-center gap-2" key={entry.key}>
              <Input
                aria-label="模型 Slug"
                onChange={(event) =>
                  onChange(
                    rows.map((row) =>
                      row.key === entry.key
                        ? { ...row, slug: event.target.value }
                        : row,
                    ),
                  )
                }
                placeholder={placeholders.slug}
                spellCheck={false}
                value={entry.slug}
              />
              <Input
                aria-label="显示名称"
                onChange={(event) =>
                  onChange(
                    rows.map((row) =>
                      row.key === entry.key
                        ? { ...row, displayName: event.target.value }
                        : row,
                    ),
                  )
                }
                placeholder={placeholders.displayName}
                spellCheck={false}
                value={entry.displayName}
              />
              <Button
                aria-label={`删除自定义模型 ${entry.slug || "未命名"}`}
                disabled={busy}
                onClick={() => onChange(rows.filter((row) => row.key !== entry.key))}
                size="icon-sm"
                variant="ghost"
              >
                <Trash2 aria-hidden className="size-3.5" />
              </Button>
            </div>
          ))
        )}
      </div>
      <div className="mt-2 flex justify-end">
        <Button
          disabled={busy}
          onClick={() => onSave(buildCustomModels(rows))}
          size="sm"
          variant="default"
        >
          <Save aria-hidden className="mr-1.5 size-4" />
          保存自定义模型
        </Button>
      </div>
    </div>
  );
}
